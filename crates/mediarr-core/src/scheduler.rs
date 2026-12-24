//! Scheduled tasks: commands that run at an interval.
//!
//! A task is a named command with an interval. The scheduler queues the command when it is due;
//! the command queue runs it. When and how long each task last ran is stored, so intervals are
//! kept across restarts.
//!
//! Intervals have limits, and every sum of a time and an interval is checked: no value that a
//! request sends or that a row holds can make the scheduler stop or the application fail to
//! start. A stored interval outside its limits is read as the nearest limit, and a last run
//! that lies in the future (the clock was ahead) is read as now.
//!
//! When the next run is counted from and when the task last ran are kept apart, because the
//! first can be moved: `last_execution` is the one, `last_start` with the duration the other.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use chrono::{DateTime, TimeDelta, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter};

use crate::commands::{Command, CommandQueue, Priority, Trigger};
use crate::entity::scheduled_task;
use crate::error::{Error, Result};
use crate::events::{Action, EventBus, Received, Standing};

/// No task runs less often than this, whatever its definition says: ten years. A time plus
/// this many seconds is always a time, by a margin of some hundred thousand years.
pub const LONGEST_INTERVAL: Duration = Duration::from_secs(3650 * 24 * 3600);

/// The longest interval a task can be given unless its definition says otherwise: thirty
/// days. The longest interval any of the applications this one replaces lets a user set is a
/// week (their backup task); a month leaves room above that.
pub const DEFAULT_LONGEST_INTERVAL: Duration = Duration::from_secs(30 * 24 * 3600);

/// A duration as whole seconds, at most [`LONGEST_INTERVAL`].
fn seconds(duration: Duration) -> i64 {
    i64::try_from(duration.as_secs().min(LONGEST_INTERVAL.as_secs())).unwrap_or(i64::MAX)
}

/// A task as a module declares it.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskDefinition {
    /// Name of the command to queue; also the task's identity.
    pub command: &'static str,
    /// Interval used until the user changes it.
    pub interval: Duration,
    /// Shortest interval the user may set.
    pub min_interval: Duration,
    /// Longest interval the user may set; never more than [`LONGEST_INTERVAL`].
    pub max_interval: Duration,
    /// Whether the task also runs once at every start of the application.
    pub run_at_start: bool,
    /// Where the queued command stands among those that wait.
    pub priority: Priority,
}

impl TaskDefinition {
    /// A task that runs every `interval` and can be set to anything from a minute to
    /// [`DEFAULT_LONGEST_INTERVAL`] (or to `interval`, if that is longer).
    pub fn every(command: &'static str, interval: Duration) -> Self {
        Self {
            command,
            interval,
            min_interval: Duration::from_secs(60),
            max_interval: DEFAULT_LONGEST_INTERVAL.max(interval),
            run_at_start: false,
            priority: Priority::Low,
        }
    }

    /// For a task others wait on, so that it is not the last in line.
    pub fn priority(mut self, priority: Priority) -> Self {
        self.priority = priority;
        self
    }

    pub fn at_start(mut self) -> Self {
        self.run_at_start = true;
        self
    }

    pub fn min(mut self, min_interval: Duration) -> Self {
        self.min_interval = min_interval;
        self
    }

    pub fn max(mut self, max_interval: Duration) -> Self {
        self.max_interval = max_interval;
        self
    }

    /// The shortest and longest interval the task takes, in seconds.
    fn limits(&self) -> (i64, i64) {
        let longest = seconds(self.max_interval).max(1);
        (seconds(self.min_interval).clamp(1, longest), longest)
    }

    /// The interval to act on for a stored one: 0 (off) and anything within the limits as it
    /// is, anything else as the nearest limit.
    fn within_limits(&self, stored: i64) -> i64 {
        let (shortest, longest) = self.limits();
        if stored == 0 { 0 } else { stored.clamp(shortest, longest) }
    }
}

/// When a task that last ran at `last` runs next, seen at `now`. A last run in the future is
/// counted as now. `None` when the task is off or the time cannot be expressed.
fn next_run(last: Option<DateTime<Utc>>, interval_secs: i64, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
    if interval_secs <= 0 {
        return None;
    }
    last?.min(now).checked_add_signed(TimeDelta::try_seconds(interval_secs)?)
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub name: String,
    pub label: String,
    /// Seconds between runs; 0 when the task only runs by hand.
    pub interval_secs: i64,
    /// The fewest seconds between runs the task can be set to.
    pub min_interval_secs: i64,
    /// The most seconds between runs the task can be set to.
    pub max_interval_secs: i64,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub last_execution: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_start: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_duration_ms: Option<i64>,
    #[schema(required = true)]
    pub next_execution: Option<DateTime<Utc>>,
}

/// What one look for due tasks did.
#[derive(Debug, Default)]
pub struct Tick {
    /// Names of the tasks whose command was queued.
    pub queued: Vec<String>,
    /// Tasks that could not be dealt with, each with the reason. The others were.
    pub failed: Vec<(String, Error)>,
}

struct Inner {
    db: Db,
    events: EventBus,
    commands: CommandQueue,
    definitions: RwLock<HashMap<&'static str, TaskDefinition>>,
    /// Tasks whose stored interval was reported as outside its limits, so that each is
    /// reported once and not at every look.
    reported: Mutex<HashSet<String>>,
    started: AtomicBool,
    stopping: AtomicBool,
}

#[derive(Clone)]
pub struct Scheduler {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Scheduler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Scheduler").finish_non_exhaustive()
    }
}

impl Scheduler {
    pub fn new(db: Db, events: EventBus, commands: CommandQueue) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                events,
                commands,
                definitions: RwLock::new(HashMap::new()),
                reported: Mutex::new(HashSet::new()),
                started: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
            }),
        }
    }

    /// Adds a task. Its limits must make sense: the shortest interval no longer than the
    /// longest, the longest no longer than [`LONGEST_INTERVAL`], its own interval between them.
    pub fn register(&self, definition: TaskDefinition) -> Result<()> {
        let name = definition.command;
        if definition.max_interval > LONGEST_INTERVAL
            || definition.min_interval > definition.max_interval
            || definition.interval < definition.min_interval
            || definition.interval > definition.max_interval
            || definition.min_interval.as_secs() == 0
        {
            return Err(Error::invalid(format!(
                "the task {name} must run every {:?}, which is not between its limits of {:?} and {:?} (at least a second, at most {:?})",
                definition.interval, definition.min_interval, definition.max_interval, LONGEST_INTERVAL
            )));
        }
        let mut definitions = self.inner.definitions.write().unwrap_or_else(|e| e.into_inner());
        if definitions.contains_key(name) {
            return Err(Error::invalid(format!("the task {name} is registered twice")));
        }
        definitions.insert(name, definition);
        Ok(())
    }

    fn definitions(&self) -> Vec<TaskDefinition> {
        let mut list: Vec<TaskDefinition> =
            self.inner.definitions.read().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        // By name, on the key every list of names is sorted on.
        list.sort_by_cached_key(|d| (crate::text::order_key(d.command), d.command));
        list
    }

    fn definition(&self, name: &str) -> Option<TaskDefinition> {
        self.inner.definitions.read().unwrap_or_else(|e| e.into_inner()).get(name).cloned()
    }

    /// The interval to act on for a stored row. A value outside the task's limits is not
    /// trusted: it is read as the nearest limit, and that is said in the log, once.
    fn interval_of(&self, definition: &TaskDefinition, row: &scheduled_task::Model) -> i64 {
        let interval = definition.within_limits(row.interval_secs);
        if interval != row.interval_secs
            && self.inner.reported.lock().unwrap_or_else(|e| e.into_inner()).insert(row.name.clone())
        {
            tracing::warn!(
                task = %row.name,
                stored = row.interval_secs,
                used = interval,
                "the stored interval of a task is outside its limits; the nearest limit is used instead"
            );
        }
        interval
    }

    fn view(&self, definition: &TaskDefinition, row: &scheduled_task::Model, now: DateTime<Utc>) -> Task {
        let interval_secs = self.interval_of(definition, row);
        let (min_interval_secs, max_interval_secs) = definition.limits();
        // The clock was ahead when this was written; now is the latest it can have been.
        let counted_from = row.last_execution.map(|last| last.min(now));
        // The next run may have been moved ([`Scheduler::set_next_run`]), and a new task counts
        // from when it was added; what is shown as the last run is when the task really ran.
        let last_execution = row.last_start.and_then(|start| {
            let took = TimeDelta::try_milliseconds(row.last_duration_ms.unwrap_or(0))?;
            Some(start.checked_add_signed(took)?.min(now))
        });
        Task {
            name: row.name.clone(),
            label: crate::commands::split_words(definition.command),
            interval_secs,
            min_interval_secs,
            max_interval_secs,
            last_execution,
            last_start: row.last_start.map(|start| start.min(now)),
            last_duration_ms: row.last_duration_ms,
            next_execution: next_run(counted_from, interval_secs, now),
        }
    }

    /// Brings the stored tasks in line with the registered ones: new tasks are added, tasks
    /// that no longer exist are removed. A new task counts from now, so that a fresh install
    /// does not run everything at once.
    pub async fn sync(&self, now: DateTime<Utc>) -> Result<()> {
        let conn = self.inner.db.conn();
        let definitions = self.definitions();
        let stored = scheduled_task::Entity::find().all(conn).await?;
        let mut changed = false;
        for row in &stored {
            if !definitions.iter().any(|d| d.command == row.name) {
                scheduled_task::Entity::delete_by_id(row.name.clone()).exec(conn).await?;
                changed = true;
            }
        }
        for definition in &definitions {
            if stored.iter().any(|r| r.name == definition.command) {
                continue;
            }
            scheduled_task::ActiveModel {
                name: Set(definition.command.to_string()),
                interval_secs: Set(definition.within_limits(seconds(definition.interval))),
                last_execution: Set(Some(now)),
                last_start: Set(None),
                last_duration_ms: Set(None),
            }
            .insert(conn)
            .await?;
            changed = true;
        }
        if changed {
            self.inner.events.publish("task", Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(())
    }

    /// The tasks as they are at `now`.
    async fn list_at(&self, now: DateTime<Utc>) -> Result<Vec<Task>> {
        let stored = scheduled_task::Entity::find().all(self.inner.db.conn()).await?;
        let mut out = Vec::new();
        for definition in self.definitions() {
            if let Some(row) = stored.iter().find(|r| r.name == definition.command) {
                out.push(self.view(&definition, row, now));
            }
        }
        Ok(out)
    }

    /// Every task, by name.
    pub async fn list(&self) -> Result<Vec<Task>> {
        self.list_at(mediarr_db::now()).await
    }

    pub async fn get(&self, name: &str) -> Result<Task> {
        self.list()
            .await?
            .into_iter()
            .find(|t| t.name == name)
            .ok_or_else(|| Error::not_found(format!("task {name}")))
    }

    /// Changes how often a task runs. 0 turns scheduling off for the task; anything else must
    /// lie between the task's shortest and longest interval.
    pub async fn set_interval(&self, name: &str, interval_secs: i64) -> Result<Task> {
        self.inner.events.allow_change()?;
        let definition = self.definition(name).ok_or_else(|| Error::not_found(format!("task {name}")))?;
        let (shortest, longest) = definition.limits();
        if interval_secs != 0 && interval_secs < shortest {
            return Err(Error::invalid(format!(
                "{} cannot run more often than every {shortest} seconds",
                definition.command
            )));
        }
        if interval_secs > longest {
            return Err(Error::invalid(format!(
                "{} cannot run less often than every {longest} seconds (0 turns its schedule off)",
                definition.command
            )));
        }
        // The next run must be a time the clock can name.
        let reachable = chrono::Duration::try_seconds(interval_secs)
            .and_then(|interval| chrono::Utc::now().checked_add_signed(interval))
            .is_some();
        if !reachable {
            return Err(Error::invalid(format!(
                "{interval_secs} seconds is longer than any interval a task can have"
            )));
        }
        let row = scheduled_task::Entity::find_by_id(name.to_string())
            .one(self.inner.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("task {name}")))?;
        let mut active = row.into_active_model();
        active.interval_secs = Set(interval_secs);
        let row = active.update(self.inner.db.conn()).await?;
        let task = self.view(&definition, &row, mediarr_db::now());
        self.inner.events.publish("task", Action::Updated, None, &task);
        Ok(task)
    }

    /// Moves a task's next run to `next`: it is counted as if from a run one interval before.
    /// The interval stays. `next` must be no further away than one interval.
    pub async fn set_next_run(&self, name: &str, next: DateTime<Utc>) -> Result<Task> {
        self.inner.events.allow_change()?;
        let definition = self.definition(name).ok_or_else(|| Error::not_found(format!("task {name}")))?;
        let row = scheduled_task::Entity::find_by_id(name.to_string())
            .one(self.inner.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("task {name}")))?;
        let interval = TimeDelta::try_seconds(row.interval_secs)
            .filter(|_| row.interval_secs > 0)
            .ok_or_else(|| Error::invalid(format!("{} is not scheduled", definition.command)))?;
        let now = mediarr_db::now();
        let last =
            next.checked_sub_signed(interval).ok_or_else(|| Error::invalid("that time cannot be named"))?;
        if last > now {
            return Err(Error::invalid(format!(
                "{} cannot be put off by more than its interval",
                definition.command
            )));
        }
        let mut active = row.into_active_model();
        active.last_execution = Set(Some(last));
        let row = active.update(self.inner.db.conn()).await?;
        let task = self.view(&definition, &row, now);
        self.inner.events.publish("task", Action::Updated, None, &task);
        Ok(task)
    }

    /// Queues a task's command now, whatever its schedule says.
    pub async fn run_now(&self, name: &str) -> Result<Command> {
        self.get(name).await?;
        self.inner.commands.push(name, serde_json::json!({}), Priority::Normal, Trigger::Manual).await
    }

    /// Takes one task's last run from the command history, if it is newer than what is stored.
    async fn reconcile_one(&self, definition: &TaskDefinition) -> Result<()> {
        match self.inner.commands.last_ended(definition.command).await? {
            Some(command) => self.record(&command).await,
            None => Ok(()),
        }
    }

    /// Brings every task's last run in line with the command history. Runs are recorded as
    /// their commands end; this catches the ones whose end went unnoticed, for example because
    /// the application stopped at that moment, so that the work is not done again at once.
    /// Every task is dealt with; the first failure, if there was one, is returned.
    pub async fn reconcile(&self) -> Result<()> {
        let mut first = Ok(());
        for definition in self.definitions() {
            if let Err(error) = self.reconcile_one(&definition).await
                && first.is_ok()
            {
                first = Err(error);
            }
        }
        first
    }

    /// Queues every task that is due at `now`. Returns the names queued.
    pub async fn tick(&self, now: DateTime<Utc>) -> Result<Vec<String>> {
        Ok(self.tick_report(now).await?.queued)
    }

    /// Queues every task that is due at `now` and says what became of each. One task that
    /// cannot be dealt with does not keep the others from their turn: it is listed as failed.
    /// An error is returned only when the tasks could not be read at all.
    pub async fn tick_report(&self, now: DateTime<Utc>) -> Result<Tick> {
        let mut tick = Tick::default();
        let stored = scheduled_task::Entity::find().all(self.inner.db.conn()).await?;
        for definition in self.definitions() {
            let Some(row) = stored.iter().find(|r| r.name == definition.command) else { continue };
            match self.look_at(&definition, row.clone(), now).await {
                Ok(true) => tick.queued.push(row.name.clone()),
                Ok(false) => {}
                Err(error) => tick.failed.push((row.name.clone(), error)),
            }
        }
        Ok(tick)
    }

    /// Deals with one task at `now`: records a run that went unnoticed, sets right a last run
    /// that lies in the future, and queues the task's command if it is due. Returns whether
    /// it was queued.
    async fn look_at(
        &self,
        definition: &TaskDefinition,
        mut row: scheduled_task::Model,
        now: DateTime<Utc>,
    ) -> Result<bool> {
        // The command history is read only when its answer can change something: a run that
        // went unnoticed only ever puts the next one off. It is long, and there are many tasks.
        let due = |row: &scheduled_task::Model| {
            self.view(definition, row, now).next_execution.is_some_and(|next| next <= now)
        };
        if due(&row) || row.last_execution.is_some_and(|last| last > now) {
            self.reconcile_one(definition).await?;
            if let Some(fresh) =
                scheduled_task::Entity::find_by_id(row.name.clone()).one(self.inner.db.conn()).await?
            {
                row = fresh;
            }
        }
        // The row was read after `now` was taken, and a run that ended in between is not one
        // that lies in the future.
        let latest = now.max(mediarr_db::now());
        if row.last_execution.is_some_and(|last| last > latest) {
            // Written while the clock was ahead. Left alone, the task would not be due until
            // the clock caught up, however long that takes.
            tracing::warn!(task = %row.name, last = ?row.last_execution, "the last run of a task lies in the future; it is counted as now");
            let mut active = row.into_active_model();
            active.last_execution = Set(Some(now));
            row = active.update(self.inner.db.conn()).await?;
            self.inner.events.publish("task", Action::Updated, None, &self.view(definition, &row, now));
        }
        let task = self.view(definition, &row, now);
        if !task.next_execution.is_some_and(|next| next <= now) {
            return Ok(false);
        }
        // The queue returns the waiting or running command if there already is one, so a
        // slow task is never queued twice.
        self.inner
            .commands
            .push(&task.name, serde_json::json!({}), definition.priority, Trigger::Scheduled)
            .await?;
        Ok(true)
    }

    /// Records the end of a task's command so the next run is counted from it. A run a person
    /// cancelled counts as well, or it would start again at the next look. A run cut short by
    /// the application stopping, whether it was asked to stop or was simply left behind, does
    /// not count: the task stays due and runs again after the next start.
    async fn record(&self, command: &Command) -> Result<()> {
        if !command.status.counts_as_run() {
            return Ok(());
        }
        let Some(ended_at) = command.ended_at else {
            return Ok(());
        };
        let Some(definition) = self.definition(&command.name) else {
            return Ok(());
        };
        // Only the plain form of the command is the scheduled task; the same command queued
        // with parameters (for one title, say) is different work.
        if command.body.as_object().is_some_and(|o| !o.is_empty()) {
            return Ok(());
        }
        let Some(row) = scheduled_task::Entity::find()
            .filter(scheduled_task::Column::Name.eq(command.name.clone()))
            .one(self.inner.db.conn())
            .await?
        else {
            return Ok(());
        };
        // What tells this run from others; one cancelled while it waited never started.
        let started_at = command.started_at.unwrap_or(ended_at);
        // Already recorded. The history is read again at every look, and recording the same
        // run again would undo a next run that was moved since.
        if row.last_start == Some(started_at) {
            return Ok(());
        }
        // Older than what is recorded. A recorded run that lies in the future is no record of
        // anything: a run that really ended replaces it.
        let now = mediarr_db::now();
        if row.last_execution.is_some_and(|last| last <= now && last >= ended_at) {
            return Ok(());
        }
        let mut active = row.into_active_model();
        // A run that ended by a clock that was ahead ended now at the latest.
        active.last_execution = Set(Some(ended_at.min(now)));
        active.last_start = Set(Some(started_at));
        active.last_duration_ms = Set(command.duration_ms);
        let row = active.update(self.inner.db.conn()).await?;
        self.inner.events.publish("task", Action::Updated, None, &self.view(&definition, &row, now));
        Ok(())
    }

    /// Starts scheduling: syncs the stored tasks, queues the tasks that run at start, then
    /// checks for due tasks every `tick`.
    pub async fn start(&self, tick: Duration) -> Result<()> {
        if self.inner.started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        self.sync(mediarr_db::now()).await?;
        for definition in self.definitions() {
            if !definition.run_at_start {
                continue;
            }
            // One task that cannot be queued is no reason not to start.
            if let Err(error) = self
                .inner
                .commands
                .push(definition.command, serde_json::json!({}), definition.priority, Trigger::System)
                .await
            {
                tracing::error!(%error, task = definition.command, "a task that runs at start could not be queued");
            }
        }

        let recorder = self.clone();
        let mut events = self.inner.events.subscribe();
        tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Received::Event(event)
                        if event.resource == "command" && event.action == Action::Updated =>
                    {
                        if let Ok(command) = serde_json::from_value::<Command>(event.body.clone())
                            && let Err(e) = recorder.record(&command).await
                        {
                            tracing::error!(error = %e, task = %command.name, "could not record a task run");
                        }
                    }
                    Received::Event(_) | Received::Skipped(_) => {}
                    Received::Closed => return,
                }
                if recorder.inner.stopping.load(Ordering::SeqCst) {
                    return;
                }
            }
        });

        let ticker = self.clone();
        // Between a twentieth of a second and an hour, whatever was asked for.
        let every = tick.clamp(Duration::from_millis(50), Duration::from_secs(3600));
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(every);
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                // Also when a restart is required: nothing is queued on data that was replaced.
                if ticker.inner.stopping.load(Ordering::SeqCst)
                    || ticker.inner.events.restart_required().is_some()
                {
                    return;
                }
                if ticker.inner.events.standing() != Standing::Open {
                    continue;
                }
                match ticker.tick_report(mediarr_db::now()).await {
                    Ok(tick) => {
                        for (task, error) in tick.failed {
                            tracing::error!(%error, %task, "a task could not be looked at; the others were");
                        }
                    }
                    Err(e) => tracing::error!(error = %e, "scheduler could not read its tasks"),
                }
            }
        });
        Ok(())
    }

    pub fn shutdown(&self) {
        self.inner.stopping.store(true, Ordering::SeqCst);
    }

    /// Records a finished command by hand; the running scheduler does this from events.
    pub async fn record_finished(&self, command: &Command) -> Result<()> {
        self.record(command).await
    }
}
