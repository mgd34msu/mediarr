//! Scheduled tasks: commands that run at an interval.
//!
//! A task is a named command with an interval. The scheduler queues the command when it is due;
//! the command queue runs it. When and how long each task last ran is stored, so intervals are
//! kept across restarts.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter};

use crate::commands::{Command, CommandQueue, Priority, Status, Trigger};
use crate::entity::scheduled_task;
use crate::error::{Error, Result};
use crate::events::{Action, EventBus, Received};

/// A task as a module declares it.
#[derive(Debug, Clone, PartialEq)]
pub struct TaskDefinition {
    /// Name of the command to queue; also the task's identity.
    pub command: &'static str,
    /// Interval used until the user changes it.
    pub interval: Duration,
    /// Shortest interval the user may set.
    pub min_interval: Duration,
    /// Whether the task also runs once at every start of the application.
    pub run_at_start: bool,
}

impl TaskDefinition {
    pub fn every(command: &'static str, interval: Duration) -> Self {
        Self { command, interval, min_interval: Duration::from_secs(60), run_at_start: false }
    }

    pub fn at_start(mut self) -> Self {
        self.run_at_start = true;
        self
    }

    pub fn min(mut self, min_interval: Duration) -> Self {
        self.min_interval = min_interval;
        self
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Task {
    pub name: String,
    pub label: String,
    /// Seconds between runs; 0 when the task only runs by hand.
    pub interval_secs: i64,
    pub min_interval_secs: i64,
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

struct Inner {
    db: Db,
    events: EventBus,
    commands: CommandQueue,
    definitions: RwLock<HashMap<&'static str, TaskDefinition>>,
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
                started: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
            }),
        }
    }

    pub fn register(&self, definition: TaskDefinition) -> Result<()> {
        let mut definitions = self.inner.definitions.write().unwrap_or_else(|e| e.into_inner());
        if definitions.contains_key(definition.command) {
            return Err(Error::invalid(format!("the task {} is registered twice", definition.command)));
        }
        definitions.insert(definition.command, definition);
        Ok(())
    }

    fn definitions(&self) -> Vec<TaskDefinition> {
        let mut list: Vec<TaskDefinition> =
            self.inner.definitions.read().unwrap_or_else(|e| e.into_inner()).values().cloned().collect();
        list.sort_by_key(|d| d.command);
        list
    }

    fn view(&self, definition: &TaskDefinition, row: &scheduled_task::Model) -> Task {
        let label = crate::commands::split_words(definition.command);
        let next_execution = (row.interval_secs > 0)
            .then(|| {
                let interval = chrono::Duration::try_seconds(row.interval_secs);
                row.last_execution
                    .and_then(|last| interval.and_then(|interval| last.checked_add_signed(interval)))
            })
            .flatten();
        Task {
            name: row.name.clone(),
            label,
            interval_secs: row.interval_secs,
            min_interval_secs: definition.min_interval.as_secs() as i64,
            last_execution: row.last_execution,
            last_start: row.last_start,
            last_duration_ms: row.last_duration_ms,
            next_execution,
        }
    }

    /// Brings the stored tasks in line with the registered ones: new tasks are added, tasks
    /// that no longer exist are removed. A new task counts from now, so that a fresh install
    /// does not run everything at once.
    pub async fn sync(&self, now: DateTime<Utc>) -> Result<()> {
        let conn = self.inner.db.conn();
        let definitions = self.definitions();
        let stored = scheduled_task::Entity::find().all(conn).await?;
        for row in &stored {
            if !definitions.iter().any(|d| d.command == row.name) {
                scheduled_task::Entity::delete_by_id(row.name.clone()).exec(conn).await?;
            }
        }
        for definition in &definitions {
            if stored.iter().any(|r| r.name == definition.command) {
                continue;
            }
            scheduled_task::ActiveModel {
                name: Set(definition.command.to_string()),
                interval_secs: Set(definition.interval.as_secs() as i64),
                last_execution: Set(Some(now)),
                last_start: Set(None),
                last_duration_ms: Set(None),
            }
            .insert(conn)
            .await?;
        }
        Ok(())
    }

    pub async fn list(&self) -> Result<Vec<Task>> {
        let stored = scheduled_task::Entity::find().all(self.inner.db.conn()).await?;
        let mut out = Vec::new();
        for definition in self.definitions() {
            if let Some(row) = stored.iter().find(|r| r.name == definition.command) {
                out.push(self.view(&definition, row));
            }
        }
        Ok(out)
    }

    pub async fn get(&self, name: &str) -> Result<Task> {
        self.list()
            .await?
            .into_iter()
            .find(|t| t.name == name)
            .ok_or_else(|| Error::not_found(format!("task {name}")))
    }

    /// Changes how often a task runs. 0 turns scheduling off for the task.
    pub async fn set_interval(&self, name: &str, interval_secs: i64) -> Result<Task> {
        let definition = self
            .definitions()
            .into_iter()
            .find(|d| d.command == name)
            .ok_or_else(|| Error::not_found(format!("task {name}")))?;
        let min = definition.min_interval.as_secs() as i64;
        if interval_secs != 0 && interval_secs < min {
            return Err(Error::invalid(format!(
                "{} cannot run more often than every {min} seconds",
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
        let task = self.view(&definition, &row);
        self.inner.events.publish("task", Action::Updated, None, &task);
        Ok(task)
    }

    /// Queues a task's command now, whatever its schedule says.
    pub async fn run_now(&self, name: &str) -> Result<Command> {
        self.get(name).await?;
        self.inner.commands.push(name, serde_json::json!({}), Priority::Normal, Trigger::Manual).await
    }

    /// Brings every task's last run in line with the command history. Runs are recorded as
    /// their commands end; this catches the ones whose end went unnoticed, for example because
    /// the application stopped at that moment, so that the work is not done again at once.
    pub async fn reconcile(&self) -> Result<()> {
        for definition in self.definitions() {
            if let Some(command) = self.inner.commands.last_ended(definition.command).await? {
                self.record(&command).await?;
            }
        }
        Ok(())
    }

    /// Queues every task that is due at `now`. Returns the names queued.
    pub async fn tick(&self, now: DateTime<Utc>) -> Result<Vec<String>> {
        self.reconcile().await?;
        let mut queued = Vec::new();
        for task in self.list().await? {
            let due = task.next_execution.is_some_and(|next| next <= now);
            if !due {
                continue;
            }
            // The queue returns the waiting or running command if there already is one, so a
            // slow task is never queued twice.
            self.inner
                .commands
                .push(&task.name, serde_json::json!({}), Priority::Low, Trigger::Scheduled)
                .await?;
            queued.push(task.name);
        }
        Ok(queued)
    }

    /// Records the end of a task's command so the next run is counted from it. A run the user
    /// cancelled counts as well, or it would start again at the next look; a run interrupted by
    /// the application stopping does not, so that it is made up for.
    async fn record(&self, command: &Command) -> Result<()> {
        if !matches!(command.status, Status::Completed | Status::Failed | Status::Cancelled) {
            return Ok(());
        }
        let Some(ended_at) = command.ended_at else {
            return Ok(());
        };
        let Some(definition) = self.definitions().into_iter().find(|d| d.command == command.name) else {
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
        // Already recorded, or older than what is recorded.
        if row.last_execution.is_some_and(|last| last >= ended_at) {
            return Ok(());
        }
        let mut active = row.into_active_model();
        active.last_execution = Set(Some(ended_at));
        active.last_start = Set(command.started_at);
        active.last_duration_ms = Set(command.duration_ms);
        let row = active.update(self.inner.db.conn()).await?;
        self.inner.events.publish("task", Action::Updated, None, &self.view(&definition, &row));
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
            if definition.run_at_start {
                self.inner
                    .commands
                    .push(definition.command, serde_json::json!({}), Priority::Low, Trigger::System)
                    .await?;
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
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(tick.max(Duration::from_millis(50)));
            interval.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
            loop {
                interval.tick().await;
                if ticker.inner.stopping.load(Ordering::SeqCst) {
                    return;
                }
                if let Err(e) = ticker.tick(mediarr_db::now()).await {
                    tracing::error!(error = %e, "scheduler could not queue due tasks");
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
