//! The command queue: background work with priorities, exclusivity, status and history.
//!
//! Anything that takes time or must not run twice at once is a command: a scan, a search, a
//! backup. Commands are stored in the database, so the queue and its history survive a
//! restart. A command that was running when the process went away is marked orphaned at the
//! next start; commands that were still waiting run.
//!
//! Every change to a command's row is conditional on the state the change starts from, so the
//! rules hold for any number of dispatchers on one database: a waiting command is taken by
//! exactly one of them, a command is ended only by the dispatcher that runs it and only while
//! its row still says so, and a row that has an end keeps it.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use tokio::sync::Notify;

use crate::entity::command;
use crate::error::{Error, Result};
use crate::events::{Action, EventBus, Received, Standing};

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    Default,
    utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Priority {
    High,
    #[default]
    Normal,
    Low,
}

impl Priority {
    fn stored(self) -> i16 {
        match self {
            Priority::High => 0,
            Priority::Normal => 1,
            Priority::Low => 2,
        }
    }

    fn from_stored(n: i16) -> Self {
        match n {
            0 => Priority::High,
            1 => Priority::Normal,
            _ => Priority::Low,
        }
    }
}

/// Where a command is in its life.
///
/// A command only ever moves forward: from `queued` to `started` to one of the final values,
/// or from `queued` straight to `cancelled`. Nothing moves it back.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Queued,
    Started,
    /// The work was done.
    Completed,
    Failed,
    /// Stopped because a person asked for that: before it started, or while it ran.
    Cancelled,
    /// Stopped while it ran because the application was shutting down. The work is not done;
    /// a scheduled task that ended this way is due again at the next start.
    Stopped,
    /// Was still running when the application went away without stopping it.
    Orphaned,
}

impl Status {
    pub fn as_str(self) -> &'static str {
        match self {
            Status::Queued => "queued",
            Status::Started => "started",
            Status::Completed => "completed",
            Status::Failed => "failed",
            Status::Cancelled => "cancelled",
            Status::Stopped => "stopped",
            Status::Orphaned => "orphaned",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "queued" => Status::Queued,
            "started" => Status::Started,
            "completed" => Status::Completed,
            "cancelled" => Status::Cancelled,
            "stopped" => Status::Stopped,
            "orphaned" => Status::Orphaned,
            _ => Status::Failed,
        }
    }

    /// Whether the command will not change any more.
    pub fn is_final(self) -> bool {
        !matches!(self, Status::Queued | Status::Started)
    }

    /// Whether the command ran and ended in a way that counts as a run of its scheduled task:
    /// it did its work, failed at it, or was stopped by a person. A run cut short by the
    /// application stopping does not count, so that it is made up for.
    pub fn counts_as_run(self) -> bool {
        matches!(self, Status::Completed | Status::Failed | Status::Cancelled)
    }
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, Default, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Trigger {
    #[default]
    Manual,
    Scheduled,
    /// Started by the application itself in reaction to something.
    System,
}

impl Trigger {
    fn as_str(self) -> &'static str {
        match self {
            Trigger::Manual => "manual",
            Trigger::Scheduled => "scheduled",
            Trigger::System => "system",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "scheduled" => Trigger::Scheduled,
            "system" => Trigger::System,
            _ => Trigger::Manual,
        }
    }
}

/// What may run at the same time as a command.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exclusivity {
    /// Any number may run together.
    None,
    /// One command of this name at a time.
    Type,
    /// One command of this group at a time, across names (for example everything that moves
    /// files).
    Group(&'static str),
    /// Runs alone: it waits for everything running to finish, and nothing starts until it is
    /// done.
    Global,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub id: i64,
    pub name: String,
    pub label: String,
    pub body: serde_json::Value,
    pub priority: Priority,
    pub status: Status,
    pub trigger: Trigger,
    pub queued_at: DateTime<Utc>,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub started_at: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub ended_at: Option<DateTime<Utc>>,
    /// Milliseconds between start and end, once ended.
    #[schema(required = true)]
    pub duration_ms: Option<i64>,
    #[schema(required = true)]
    pub message: Option<String>,
}

/// What a running command is given.
#[derive(Debug, Clone)]
pub struct CommandContext {
    pub id: i64,
    pub trigger: Trigger,
    cancel: Arc<CancelState>,
    queue: CommandQueue,
}

/// Who asked a running command to stop.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopCause {
    /// A person cancelled the command.
    User,
    /// The application is shutting down.
    Shutdown,
}

/// A request to a running command to stop, and whether the command has seen it.
#[derive(Debug, Default)]
struct CancelState {
    /// 0 while nobody has asked; otherwise who asked first.
    cause: AtomicU8,
    /// Whether the command has been told, by asking or by waiting for it.
    observed: AtomicBool,
    notify: Notify,
}

impl CancelState {
    /// Asks the command to stop. The first cause stays: a command a person cancelled is not
    /// turned into one the shutdown stopped.
    fn request(&self, cause: StopCause) {
        let code = match cause {
            StopCause::User => 1,
            StopCause::Shutdown => 2,
        };
        let _ = self.cause.compare_exchange(0, code, Ordering::SeqCst, Ordering::SeqCst);
        self.notify.notify_waiters();
    }

    fn cause(&self) -> Option<StopCause> {
        match self.cause.load(Ordering::SeqCst) {
            0 => None,
            1 => Some(StopCause::User),
            _ => Some(StopCause::Shutdown),
        }
    }

    /// The cause of the stop the command has seen, if it has seen one.
    fn observed(&self) -> Option<StopCause> {
        if self.observed.load(Ordering::SeqCst) { self.cause() } else { None }
    }
}

impl CommandContext {
    /// Whether the command was asked to stop. Long-running commands check this between steps.
    /// A command that is told yes and returns is recorded as stopped on request, whatever it
    /// returns.
    pub fn is_cancelled(&self) -> bool {
        let asked = self.cancel.cause().is_some();
        if asked {
            self.cancel.observed.store(true, Ordering::SeqCst);
        }
        asked
    }

    /// Completes when the command is asked to stop.
    pub async fn cancelled(&self) {
        loop {
            let waiting = self.cancel.notify.notified();
            if self.is_cancelled() {
                return;
            }
            waiting.await;
        }
    }

    /// Reports progress; shown next to the running command.
    pub async fn progress(&self, message: impl Into<String>) {
        let _ = self.queue.set_message(self.id, message.into()).await;
    }
}

/// The work behind a command name.
#[async_trait::async_trait]
pub trait CommandHandler: Send + Sync + 'static {
    /// Stable name used to queue the command, for example `CheckHealth`.
    fn name(&self) -> &'static str;

    /// Name shown to people.
    fn label(&self) -> String {
        split_words(self.name())
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    /// Whether the command usually runs for a long time. While one that does is running, a
    /// waiting command that must run alone is passed over instead of holding the queue.
    fn long_running(&self) -> bool {
        false
    }

    /// Rejects a body the command cannot work with, before it is queued.
    fn validate(&self, _body: &serde_json::Value) -> std::result::Result<(), String> {
        Ok(())
    }

    /// Does the work. `Ok` carries an optional closing message; `Err` the reason it failed.
    async fn run(
        &self,
        ctx: &CommandContext,
        body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String>;
}

/// `RefreshMonitoredDownloads` becomes `Refresh Monitored Downloads`.
pub fn split_words(name: &str) -> String {
    let mut out = String::with_capacity(name.len().saturating_add(8));
    let chars: Vec<char> = name.chars().collect();
    for (i, c) in chars.iter().enumerate() {
        let boundary = i > 0
            && c.is_uppercase()
            && (chars[i - 1].is_lowercase() || chars.get(i + 1).is_some_and(|n| n.is_lowercase()));
        if boundary {
            out.push(' ');
        }
        out.push(*c);
    }
    out
}

/// Canonical text of a JSON value: object keys sorted, so equal bodies compare equal.
fn canonical(value: &serde_json::Value) -> String {
    fn sorted(value: &serde_json::Value) -> serde_json::Value {
        match value {
            serde_json::Value::Object(map) => {
                let mut keys: Vec<&String> = map.keys().collect();
                keys.sort();
                serde_json::Value::Object(keys.into_iter().map(|k| (k.clone(), sorted(&map[k]))).collect())
            }
            serde_json::Value::Array(items) => serde_json::Value::Array(items.iter().map(sorted).collect()),
            other => other.clone(),
        }
    }
    sorted(value).to_string()
}

/// Longest command name stored.
const MAX_NAME_CHARS: usize = 190;
/// Longest progress or closing message stored; anything longer is cut.
const MAX_MESSAGE_CHARS: usize = 2000;
/// How many waiting commands the dispatcher reads at a time.
const PAGE: u64 = 200;
/// How long running commands get to end once a restart is required.
const RESTART_GRACE: Duration = Duration::from_secs(30);
/// The closing message of a command that was unfinished in a backup that was restored.
pub const FROM_BACKUP: &str = "This was unfinished in the backup that was restored; it was not carried on";
/// How often the last update of a command that has ended is tried before it is left for the
/// next look at the queue.
const FINISH_ATTEMPTS: u32 = 3;

/// What may be stored of a command: a name of sensible length and a body the database takes.
fn validate_command(name: &str, body: &serde_json::Value) -> Result<()> {
    crate::text::check("a command name", name, MAX_NAME_CHARS)?;
    crate::text::check_json("a command body", body)
}

/// A command that is running here.
#[derive(Debug)]
struct Running {
    name: String,
    exclusivity: Exclusivity,
    long_running: bool,
    cancel: Arc<CancelState>,
}

/// The end of a command that could not be written yet.
#[derive(Debug, Clone)]
struct Ending {
    id: i64,
    status: Status,
    message: Option<String>,
    ended_at: DateTime<Utc>,
}

struct Inner {
    db: Db,
    events: EventBus,
    handlers: RwLock<HashMap<&'static str, Arc<dyn CommandHandler>>>,
    running: Mutex<HashMap<i64, Running>>,
    /// Serializes queueing and dispatch decisions, so two callers cannot both claim a command
    /// or both queue the same work.
    gate: tokio::sync::Mutex<()>,
    wake: Notify,
    workers: usize,
    /// Written into every command this dispatcher starts. A command is this dispatcher's to
    /// end exactly while the row says `started` under this name.
    run_id: String,
    /// Ends that could not be written; tried again at every look at the queue.
    unrecorded: Mutex<Vec<Ending>>,
    /// Set when a command may be marked as started here without running here: taking it
    /// failed in a way that leaves that open. Looked into at the next look at the queue.
    doubt: AtomicBool,
    started: AtomicBool,
    stopping: AtomicBool,
}

#[derive(Clone)]
pub struct CommandQueue {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for CommandQueue {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CommandQueue").field("workers", &self.inner.workers).finish_non_exhaustive()
    }
}

/// A name no other dispatcher has, in this process or another, now or after a restart.
fn new_run_id() -> String {
    use std::hash::{BuildHasher, Hasher};
    static SERIAL: AtomicU64 = AtomicU64::new(0);
    // Seeded from the operating system's randomness, once per call.
    let mut hasher = std::collections::hash_map::RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_i64(Utc::now().timestamp_nanos_opt().unwrap_or_default());
    format!("{:016x}-{:x}-{:x}", hasher.finish(), std::process::id(), SERIAL.fetch_add(1, Ordering::Relaxed))
}

fn unfinished() -> [&'static str; 2] {
    [Status::Queued.as_str(), Status::Started.as_str()]
}

impl CommandQueue {
    /// `workers` is how many commands may run at once.
    pub fn new(db: Db, events: EventBus, workers: usize) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                events,
                handlers: RwLock::new(HashMap::new()),
                running: Mutex::new(HashMap::new()),
                gate: tokio::sync::Mutex::new(()),
                wake: Notify::new(),
                workers: workers.max(1),
                run_id: new_run_id(),
                unrecorded: Mutex::new(Vec::new()),
                doubt: AtomicBool::new(false),
                started: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
            }),
        }
    }

    /// Makes a command available. Registering a second handler under the same name is an error.
    pub fn register(&self, handler: Arc<dyn CommandHandler>) -> Result<()> {
        let mut handlers = self.inner.handlers.write().unwrap_or_else(|e| e.into_inner());
        let name = handler.name();
        if handlers.contains_key(name) {
            return Err(Error::invalid(format!("the command {name} is registered twice")));
        }
        handlers.insert(name, handler);
        Ok(())
    }

    fn handler(&self, name: &str) -> Option<Arc<dyn CommandHandler>> {
        self.inner.handlers.read().unwrap_or_else(|e| e.into_inner()).get(name).cloned()
    }

    /// Names of the commands that can be queued, sorted.
    pub fn names(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> =
            self.inner.handlers.read().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
        names.sort_unstable();
        names
    }

    fn view(&self, row: command::Model) -> Command {
        let label = self.handler(&row.name).map(|h| h.label()).unwrap_or_else(|| split_words(&row.name));
        let duration_ms = match (row.started_at, row.ended_at) {
            (Some(start), Some(end)) => Some(end.signed_duration_since(start).num_milliseconds().max(0)),
            _ => None,
        };
        Command {
            id: row.id,
            label,
            name: row.name,
            body: row.body,
            priority: Priority::from_stored(row.priority),
            status: Status::parse(&row.status),
            trigger: Trigger::parse(&row.trigger),
            queued_at: row.queued_at,
            started_at: row.started_at,
            ended_at: row.ended_at,
            duration_ms,
            message: row.message,
        }
    }

    fn announce(&self, action: Action, command: &Command) {
        self.inner.events.publish("command", action, Some(command.id), command);
    }

    /// Announces the command as it is in the database now, after a change to it.
    async fn announce_row(&self, id: i64) -> Option<Command> {
        match command::Entity::find_by_id(id).one(self.inner.db.conn()).await {
            Ok(Some(row)) => {
                let command = self.view(row);
                self.announce(Action::Updated, &command);
                Some(command)
            }
            Ok(None) => None,
            Err(error) => {
                // The change is made; only its announcement is lost. Listeners that poll, as
                // `wait` does, still see it.
                tracing::warn!(%error, id, "a changed command could not be read back to announce it");
                None
            }
        }
    }

    /// Queues a command. If the same command with the same body is already waiting or running,
    /// that one is returned instead of queueing the work twice.
    pub async fn push(
        &self,
        name: &str,
        body: serde_json::Value,
        priority: Priority,
        trigger: Trigger,
    ) -> Result<Command> {
        self.inner.events.allow_change()?;
        let body = if body.is_null() { serde_json::json!({}) } else { body };
        validate_command(name, &body)?;
        let handler = self.handler(name).ok_or_else(|| {
            Error::invalid(format!("unknown command {name:?}; known commands: {}", self.names().join(", ")))
        })?;
        handler.validate(&body).map_err(Error::Invalid)?;
        let key = canonical(&body);
        let created = {
            let _gate = self.inner.gate.lock().await;
            let existing = command::Entity::find()
                .filter(command::Column::Name.eq(name))
                .filter(command::Column::Status.is_in(unfinished()))
                .order_by_asc(command::Column::Id)
                .all(self.inner.db.conn())
                .await?;
            if let Some(same) = existing.into_iter().find(|c| c.body_key == key) {
                return Ok(self.view(same));
            }
            command::ActiveModel {
                name: Set(name.to_string()),
                body: Set(body),
                body_key: Set(key),
                priority: Set(priority.stored()),
                status: Set(Status::Queued.as_str().to_string()),
                trigger: Set(trigger.as_str().to_string()),
                queued_at: Set(mediarr_db::now()),
                started_at: Set(None),
                ended_at: Set(None),
                message: Set(None),
                run_id: Set(None),
                ..Default::default()
            }
            .insert(self.inner.db.conn())
            .await?
        };
        let command = self.view(created);
        self.announce(Action::Created, &command);
        self.inner.wake.notify_one();
        Ok(command)
    }

    pub async fn get(&self, id: i64) -> Result<Command> {
        command::Entity::find_by_id(id)
            .one(self.inner.db.conn())
            .await?
            .map(|row| self.view(row))
            .ok_or_else(|| Error::not_found(format!("command {id}")))
    }

    /// Commands waiting or running, in the order they will run, followed by the most recently
    /// finished ones, newest first.
    pub async fn list(&self, finished_limit: u64) -> Result<Vec<Command>> {
        let conn = self.inner.db.conn();
        // One read for everything unfinished: read separately, a command that starts between
        // the two reads would be in neither.
        let mut rows =
            command::Entity::find().filter(command::Column::Status.is_in(unfinished())).all(conn).await?;
        rows.sort_by(|a, b| {
            let running = |row: &command::Model| row.status == Status::Started.as_str();
            running(b).cmp(&running(a)).then_with(|| match running(a) {
                true => a.started_at.cmp(&b.started_at).then(a.id.cmp(&b.id)),
                false => a.priority.cmp(&b.priority).then(a.id.cmp(&b.id)),
            })
        });
        if finished_limit > 0 {
            rows.extend(
                command::Entity::find()
                    .filter(command::Column::Status.is_not_in(unfinished()))
                    .order_by_desc(command::Column::EndedAt)
                    .order_by_desc(command::Column::Id)
                    .limit(finished_limit)
                    .all(conn)
                    .await?,
            );
        }
        Ok(rows.into_iter().map(|r| self.view(r)).collect())
    }

    /// Moves a command from one status to a final one, if it still has the first. Returns
    /// whether it did: no other writer can have ended the same command.
    async fn end_if(&self, id: i64, from: Status, to: Status, message: &str) -> Result<bool> {
        let changed = command::Entity::update_many()
            .col_expr(command::Column::Status, Expr::value(to.as_str()))
            .col_expr(command::Column::EndedAt, Expr::value(Some(mediarr_db::now())))
            .col_expr(command::Column::Message, Expr::value(Some(message.to_string())))
            .filter(command::Column::Id.eq(id))
            .filter(command::Column::Status.eq(from.as_str()))
            .exec(self.inner.db.conn())
            .await?;
        Ok(changed.rows_affected == 1)
    }

    /// Cancels a command. A waiting command is cancelled at once. A running one is asked to
    /// stop and is returned as it is: it ends as `cancelled` if it stops because it was asked,
    /// and as `completed` if it finishes its work without looking at the request.
    pub async fn cancel(&self, id: i64) -> Result<Command> {
        let _gate = self.inner.gate.lock().await;
        // Twice at most: a waiting command can be started by someone else between being read
        // and being cancelled, and is then a running one.
        for _ in 0..2 {
            let row = command::Entity::find_by_id(id)
                .one(self.inner.db.conn())
                .await?
                .ok_or_else(|| Error::not_found(format!("command {id}")))?;
            match Status::parse(&row.status) {
                Status::Queued => {
                    if self
                        .end_if(id, Status::Queued, Status::Cancelled, "Cancelled before it started")
                        .await?
                    {
                        return self.announce_row(id).await.map(Ok).unwrap_or_else(|| Ok(self.view(row)));
                    }
                }
                Status::Started => {
                    if let Some(running) =
                        self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).get(&id)
                    {
                        running.cancel.request(StopCause::User);
                    }
                    return Ok(self.view(row));
                }
                _ => return Err(Error::conflict(format!("command {id} has already ended"))),
            }
        }
        Err(Error::conflict(format!("command {id} changed while it was being cancelled; try again")))
    }

    async fn set_message(&self, id: i64, message: String) -> Result<()> {
        // Only while it runs here: progress reported late never lands on a command that ended.
        let changed = command::Entity::update_many()
            .col_expr(
                command::Column::Message,
                Expr::value(Some(crate::text::fitted(&message, MAX_MESSAGE_CHARS))),
            )
            .filter(command::Column::Id.eq(id))
            .filter(command::Column::Status.eq(Status::Started.as_str()))
            .filter(command::Column::RunId.eq(self.inner.run_id.clone()))
            .exec(self.inner.db.conn())
            .await?;
        if changed.rows_affected == 1 {
            self.announce_row(id).await;
        }
        Ok(())
    }

    /// Waits until the command has ended and returns it.
    pub async fn wait(&self, id: i64, timeout: Duration) -> Result<Command> {
        let mut events = self.inner.events.subscribe();
        // A time limit too long to add to the clock is no limit.
        let deadline = tokio::time::Instant::now().checked_add(timeout);
        loop {
            let command = self.get(id).await?;
            if command.status.is_final() {
                return Ok(command);
            }
            // Wake on the next event about this command, or poll in case events were skipped.
            let step = tokio::time::sleep(Duration::from_millis(200));
            tokio::pin!(step);
            loop {
                tokio::select! {
                    () = &mut step => break,
                    received = events.recv() => match received {
                        Received::Event(e) if e.resource == "command" && e.id == Some(id) => break,
                        Received::Closed => break,
                        _ => {}
                    },
                    () = until(deadline) => {
                        return Err(Error::Internal(format!("command {id} did not finish within {timeout:?}")));
                    }
                }
            }
        }
    }

    /// Queues a command and waits for it to end.
    pub async fn run(&self, name: &str, body: serde_json::Value, timeout: Duration) -> Result<Command> {
        let command = self.push(name, body, Priority::High, Trigger::Manual).await?;
        self.wait(command.id, timeout).await
    }

    /// Starts executing. Commands a previous process left marked as running are marked
    /// orphaned; commands left waiting run.
    pub async fn start(&self) -> Result<()> {
        if self.inner.started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let interrupted = command::Entity::find()
            .filter(command::Column::Status.eq(Status::Started.as_str()))
            .all(self.inner.db.conn())
            .await?;
        for row in interrupted {
            // Only if it is still marked as running: one that has ended since it was read
            // keeps the end it has.
            if self
                .end_if(
                    row.id,
                    Status::Started,
                    Status::Orphaned,
                    "The application stopped while this was running",
                )
                .await?
            {
                self.announce_row(row.id).await;
            }
        }
        let queue = self.clone();
        tokio::spawn(async move { queue.dispatch_loop().await });
        let queue = self.clone();
        let mut standing = self.inner.events.watch_standing();
        tokio::spawn(async move {
            loop {
                match &*standing.borrow_and_update() {
                    // The data was replaced under the running commands: they are asked to
                    // stop, and nothing starts again.
                    Standing::RestartRequired(_) => break,
                    // Changes may be accepted again; whatever waited can start.
                    Standing::Open => queue.inner.wake.notify_one(),
                    Standing::Held(_) => {}
                }
                if queue.inner.stopping.load(Ordering::SeqCst) || standing.changed().await.is_err() {
                    return;
                }
            }
            queue.shutdown(RESTART_GRACE).await;
        });
        Ok(())
    }

    /// Ends every command that is waiting or marked as running, as left behind. This is for
    /// the rows a restored backup brought with it: they describe work of the moment the backup
    /// was made, which nothing here will run or end, and left as they are they would answer
    /// every later request for the same work. Returns how many there were.
    pub async fn end_unfinished_from_backup(db: &Db) -> Result<u64> {
        let changed = command::Entity::update_many()
            .col_expr(command::Column::Status, Expr::value(Status::Orphaned.as_str()))
            .col_expr(command::Column::EndedAt, Expr::value(Some(mediarr_db::now())))
            .col_expr(command::Column::Message, Expr::value(Some(FROM_BACKUP.to_string())))
            .filter(command::Column::Status.is_in(unfinished()))
            .exec(db.conn())
            .await?;
        Ok(changed.rows_affected)
    }

    /// Stops starting new commands, asks running ones to stop and waits for them up to `grace`.
    /// A command that stops because of this ends as `stopped`; one that finishes its work in
    /// that time without looking at the request ends as `completed`.
    pub async fn shutdown(&self, grace: Duration) {
        {
            // Under the gate, so that no decision to start a command is half made while the
            // queue stops: whatever was started before this point is in `running` below.
            let _gate = self.inner.gate.lock().await;
            self.inner.stopping.store(true, Ordering::SeqCst);
        }
        self.inner.wake.notify_waiters();
        {
            let running = self.inner.running.lock().unwrap_or_else(|e| e.into_inner());
            for run in running.values() {
                run.cancel.request(StopCause::Shutdown);
            }
        }
        let deadline = tokio::time::Instant::now().checked_add(grace);
        while deadline.is_none_or(|deadline| tokio::time::Instant::now() < deadline) {
            if self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
        // The last chance to write down an end that could not be written when it happened.
        self.record_unrecorded().await;
    }

    /// Deletes finished commands that ended before `before`. Returns how many were removed.
    pub async fn trim_history(&self, before: DateTime<Utc>) -> Result<u64> {
        let result = command::Entity::delete_many()
            .filter(command::Column::Status.is_not_in(unfinished()))
            .filter(command::Column::EndedAt.lt(before))
            .exec(self.inner.db.conn())
            .await?;
        if result.rows_affected > 0 {
            // The history the queue page shows is shorter now.
            self.inner.events.publish("command", Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(result.rows_affected)
    }

    /// The most recently ended run of a command in its plain form (queued without parameters)
    /// that counts as a run: it completed, failed or was cancelled by a person. Runs cut short
    /// by the application stopping do not count.
    pub async fn last_ended(&self, name: &str) -> Result<Option<Command>> {
        let row = command::Entity::find()
            .filter(command::Column::Name.eq(name))
            .filter(command::Column::BodyKey.eq("{}"))
            .filter(command::Column::Status.is_in([
                Status::Completed.as_str(),
                Status::Failed.as_str(),
                Status::Cancelled.as_str(),
            ]))
            .order_by_desc(command::Column::EndedAt)
            .order_by_desc(command::Column::Id)
            .one(self.inner.db.conn())
            .await?;
        Ok(row.map(|r| self.view(r)))
    }

    /// Number of commands waiting or running.
    pub async fn pending_count(&self) -> Result<u64> {
        Ok(command::Entity::find()
            .filter(command::Column::Status.is_in(unfinished()))
            .count(self.inner.db.conn())
            .await?)
    }

    async fn dispatch_loop(self) {
        loop {
            if self.inner.stopping.load(Ordering::SeqCst) {
                return;
            }
            let waiting = self.inner.wake.notified();
            match self.start_runnable().await {
                // Started something: look again straight away, more may be runnable.
                Ok(true) => continue,
                Ok(false) => {}
                Err(e) => tracing::error!(error = %e, "command queue could not read its queue"),
            }
            tokio::select! {
                () = waiting => {}
                // A safety net in case a wake-up was missed.
                () = tokio::time::sleep(Duration::from_secs(5)) => {}
            }
        }
    }

    fn running_now(&self) -> Vec<Occupied> {
        self.inner
            .running
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .values()
            .map(|r| Occupied {
                name: r.name.clone(),
                exclusivity: r.exclusivity,
                long_running: r.long_running,
            })
            .collect()
    }

    /// Starts the first waiting command that may run now. Returns whether one was started.
    ///
    /// The whole queue is looked through, a page at a time, in the order commands run: however
    /// many commands at its head cannot start right now, one behind them that can is found.
    async fn start_runnable(&self) -> Result<bool> {
        let _gate = self.inner.gate.lock().await;
        if self.inner.stopping.load(Ordering::SeqCst) || self.inner.events.standing() != Standing::Open {
            return Ok(false);
        }
        self.record_unrecorded().await;
        self.settle_doubt().await;
        // The place in the queue of the last command looked at.
        let mut after: Option<(i16, i64)> = None;
        loop {
            let mut find =
                command::Entity::find().filter(command::Column::Status.eq(Status::Queued.as_str()));
            if let Some((priority, id)) = after {
                find = find.filter(
                    Condition::any().add(command::Column::Priority.gt(priority)).add(
                        Condition::all()
                            .add(command::Column::Priority.eq(priority))
                            .add(command::Column::Id.gt(id)),
                    ),
                );
            }
            let page = find
                .order_by_asc(command::Column::Priority)
                .order_by_asc(command::Column::Id)
                .limit(PAGE)
                .all(self.inner.db.conn())
                .await?;
            let last_page = (page.len() as u64) < PAGE;
            for row in page {
                after = Some((row.priority, row.id));
                let Some(handler) = self.handler(&row.name) else {
                    if self
                        .end_if(
                            row.id,
                            Status::Queued,
                            Status::Failed,
                            "This version of the application does not know this command",
                        )
                        .await?
                    {
                        self.announce_row(row.id).await;
                    }
                    continue;
                };
                let exclusivity = handler.exclusivity();
                match judge(&self.running_now(), self.inner.workers, &row.name, exclusivity) {
                    Decision::Hold => return Ok(false),
                    Decision::Skip => continue,
                    Decision::Run => {}
                }
                if self.claim(row, handler).await? {
                    return Ok(true);
                }
                // Someone else took it in the meantime; the next one may still be free.
            }
            if last_page {
                return Ok(false);
            }
        }
    }

    /// Takes a waiting command and runs it. Returns false when it was no longer waiting.
    ///
    /// Taking is one conditional update: of any number of dispatchers that try, on this
    /// database, exactly one changes the row and runs the command.
    async fn claim(&self, row: command::Model, handler: Arc<dyn CommandHandler>) -> Result<bool> {
        let id = row.id;
        let cancel = Arc::new(CancelState::default());
        // Before the update, so that a shutdown that comes right after it finds the command.
        self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).insert(
            id,
            Running {
                name: row.name.clone(),
                exclusivity: handler.exclusivity(),
                long_running: handler.long_running(),
                cancel: cancel.clone(),
            },
        );
        let started_at = mediarr_db::now();
        let taken = command::Entity::update_many()
            .col_expr(command::Column::Status, Expr::value(Status::Started.as_str()))
            .col_expr(command::Column::StartedAt, Expr::value(Some(started_at)))
            .col_expr(command::Column::RunId, Expr::value(Some(self.inner.run_id.clone())))
            .filter(command::Column::Id.eq(id))
            .filter(command::Column::Status.eq(Status::Queued.as_str()))
            .exec(self.inner.db.conn())
            .await;
        let taken = match taken {
            Ok(result) => result.rows_affected == 1,
            Err(e) => {
                self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                // The update may have been made all the same; see `settle_doubt`.
                self.inner.doubt.store(true, Ordering::SeqCst);
                return Err(e.into());
            }
        };
        if !taken {
            self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
            return Ok(false);
        }
        let body = row.body.clone();
        let trigger = Trigger::parse(&row.trigger);
        let command = self.view(command::Model {
            status: Status::Started.as_str().to_string(),
            started_at: Some(started_at),
            run_id: Some(self.inner.run_id.clone()),
            ..row
        });
        self.announce(Action::Updated, &command);

        let queue = self.clone();
        tokio::spawn(async move {
            let ctx = CommandContext { id, trigger, cancel: cancel.clone(), queue: queue.clone() };
            // The handler runs in its own task so that a panic in it is caught here
            // instead of taking the queue down.
            let work = tokio::spawn(async move { handler.run(&ctx, body).await });
            let returned = match work.await {
                Ok(returned) => Returned::Value(returned),
                Err(join) if join.is_panic() => Returned::Panicked,
                Err(_) => Returned::Dropped,
            };
            let (status, message) = outcome(returned, cancel.observed());
            queue.finish(id, status, message).await;
        });
        Ok(true)
    }

    /// Writes the end of a command, if it is still this dispatcher's to end. Returns whether
    /// the row was changed.
    async fn record_end(&self, ending: &Ending) -> Result<bool> {
        let mut update = command::Entity::update_many()
            .col_expr(command::Column::Status, Expr::value(ending.status.as_str()))
            .col_expr(command::Column::EndedAt, Expr::value(Some(ending.ended_at)));
        // Without a closing message the last progress message stays.
        if let Some(message) = &ending.message {
            update = update.col_expr(
                command::Column::Message,
                Expr::value(Some(crate::text::fitted(message, MAX_MESSAGE_CHARS))),
            );
        }
        let changed = update
            .filter(command::Column::Id.eq(ending.id))
            .filter(command::Column::Status.eq(Status::Started.as_str()))
            .filter(command::Column::RunId.eq(self.inner.run_id.clone()))
            .exec(self.inner.db.conn())
            .await?;
        Ok(changed.rows_affected == 1)
    }

    /// Says what became of an end that was written or found to be no longer wanted.
    async fn ended(&self, ending: &Ending, written: bool) {
        if !written {
            // Marked orphaned by a later start, or removed: that stands.
            tracing::warn!(
                id = ending.id,
                status = ending.status.as_str(),
                "a command ended here after it was no longer marked as running here; its record was left as it is"
            );
            return;
        }
        if let Some(command) = self.announce_row(ending.id).await
            && ending.status == Status::Failed
        {
            tracing::warn!(command = %command.name, id = ending.id, message = command.message.as_deref().unwrap_or(""), "command failed");
        }
    }

    async fn finish(&self, id: i64, status: Status, message: Option<String>) {
        let ending = Ending { id, status, message, ended_at: mediarr_db::now() };
        let mut recorded = None;
        for attempt in 1..=FINISH_ATTEMPTS {
            match self.record_end(&ending).await {
                Ok(written) => {
                    recorded = Some(written);
                    break;
                }
                Err(e) => {
                    tracing::warn!(error = %e, id, attempt, "could not record the end of a command");
                    if attempt < FINISH_ATTEMPTS {
                        tokio::time::sleep(Duration::from_millis(100 * u64::from(attempt))).await;
                    }
                }
            }
        }
        match recorded {
            Some(written) => self.ended(&ending, written).await,
            // Kept, and written at the next look at the queue: the row does not stay marked
            // as running for good.
            None => self.inner.unrecorded.lock().unwrap_or_else(|e| e.into_inner()).push(ending),
        }
        self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        self.inner.wake.notify_one();
    }

    /// Writes the ends that could not be written when they happened.
    async fn record_unrecorded(&self) {
        let waiting: Vec<Ending> =
            std::mem::take(&mut *self.inner.unrecorded.lock().unwrap_or_else(|e| e.into_inner()));
        for ending in waiting {
            match self.record_end(&ending).await {
                Ok(written) => self.ended(&ending, written).await,
                Err(e) => {
                    tracing::warn!(error = %e, id = ending.id, "the end of a command still cannot be recorded");
                    self.inner.unrecorded.lock().unwrap_or_else(|e| e.into_inner()).push(ending);
                }
            }
        }
    }

    /// Puts back in the queue any command that is marked as started by this dispatcher and is
    /// not running here: the update that took it reported an error and was made all the same.
    async fn settle_doubt(&self) {
        if !self.inner.doubt.swap(false, Ordering::SeqCst) {
            return;
        }
        let outcome = async {
            let mine = command::Entity::find()
                .filter(command::Column::Status.eq(Status::Started.as_str()))
                .filter(command::Column::RunId.eq(self.inner.run_id.clone()))
                .all(self.inner.db.conn())
                .await?;
            for row in mine {
                let here = self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&row.id)
                    || self
                        .inner
                        .unrecorded
                        .lock()
                        .unwrap_or_else(|e| e.into_inner())
                        .iter()
                        .any(|ending| ending.id == row.id);
                if here {
                    continue;
                }
                // It never ran, so nothing here will ever end it: waiting again is the one
                // change that does not go against the order of a command's life.
                let back = command::Entity::update_many()
                    .col_expr(command::Column::Status, Expr::value(Status::Queued.as_str()))
                    .col_expr(command::Column::StartedAt, Expr::value(None::<DateTime<Utc>>))
                    .col_expr(command::Column::RunId, Expr::value(None::<String>))
                    .filter(command::Column::Id.eq(row.id))
                    .filter(command::Column::Status.eq(Status::Started.as_str()))
                    .filter(command::Column::RunId.eq(self.inner.run_id.clone()))
                    .exec(self.inner.db.conn())
                    .await?;
                if back.rows_affected == 1 {
                    tracing::warn!(id = row.id, command = %row.name, "a command was marked as started but never ran; it waits again");
                    self.announce_row(row.id).await;
                }
            }
            Ok::<(), Error>(())
        };
        if let Err(error) = outcome.await {
            tracing::warn!(%error, "could not look for commands that were taken but never ran");
            self.inner.doubt.store(true, Ordering::SeqCst);
        }
    }
}

/// Completes at `deadline`; never, when there is none.
async fn until(deadline: Option<tokio::time::Instant>) {
    match deadline {
        Some(deadline) => tokio::time::sleep_until(deadline).await,
        None => std::future::pending().await,
    }
}

/// How a handler's run came back.
#[derive(Debug)]
enum Returned {
    Value(std::result::Result<Option<String>, String>),
    Panicked,
    /// The task was dropped before it ended, which only happens when the runtime goes away.
    Dropped,
}

/// What a run is recorded as.
///
/// The status says what happened. A command is recorded as stopped on request (`cancelled`
/// for a person's request, `stopped` for a shutdown) only when it saw the request before it
/// returned: one that never looked did its work, and is `completed` or `failed` like any other.
fn outcome(returned: Returned, observed: Option<StopCause>) -> (Status, Option<String>) {
    let asked = |cause: StopCause, message: Option<String>| match cause {
        StopCause::User => (Status::Cancelled, message.or_else(|| Some("Cancelled".to_string()))),
        StopCause::Shutdown => (
            Status::Stopped,
            message.or_else(|| Some("Stopped because the application was shutting down".to_string())),
        ),
    };
    match (returned, observed) {
        (Returned::Value(Ok(message)), None) => (Status::Completed, message),
        (Returned::Value(Ok(message)), Some(cause)) => asked(cause, message),
        // The reason it gives for stopping is the request; the status and its message say so.
        (Returned::Value(Err(_)), Some(cause)) => asked(cause, None),
        (Returned::Value(Err(reason)), None) => (Status::Failed, Some(reason)),
        (Returned::Panicked, _) => {
            (Status::Failed, Some("The command stopped unexpectedly (internal error)".to_string()))
        }
        (Returned::Dropped, _) => asked(StopCause::Shutdown, None),
    }
}

/// What the dispatcher needs to know about a running command to place the next one.
#[derive(Debug, Clone)]
struct Occupied {
    name: String,
    exclusivity: Exclusivity,
    long_running: bool,
}

#[derive(Debug, PartialEq, Eq)]
enum Decision {
    /// Start it.
    Run,
    /// Not now; look at the next one in the queue.
    Skip,
    /// Not now, and nothing behind it either.
    Hold,
}

/// Whether a waiting command may start, given what is running. This is the whole rule, and it
/// is the one Sonarr and Radarr use (`CommandQueue.TryGet`), with a group where they have
/// "requires disk access":
///
/// 1. With every worker busy, or a command that runs alone running, nothing starts.
/// 2. A command of a group is passed over while another of its group runs, and a command that
///    allows one of its name at a time while one of its name runs. Commands behind it may start.
/// 3. A command that runs alone is passed over while a long-running command runs: it could not
///    start for a long time, and the commands behind it need not wait for that.
/// 4. Otherwise a command that runs alone keeps its place while anything runs: it waits, and
///    nothing behind it starts, so that it runs when its turn comes.
fn judge(running: &[Occupied], workers: usize, name: &str, exclusivity: Exclusivity) -> Decision {
    if running.len() >= workers || running.iter().any(|r| r.exclusivity == Exclusivity::Global) {
        return Decision::Hold;
    }
    match exclusivity {
        Exclusivity::None => Decision::Run,
        Exclusivity::Type if running.iter().any(|r| r.name == name) => Decision::Skip,
        Exclusivity::Type => Decision::Run,
        Exclusivity::Group(group) if running.iter().any(|r| r.exclusivity == Exclusivity::Group(group)) => {
            Decision::Skip
        }
        Exclusivity::Group(_) => Decision::Run,
        Exclusivity::Global if running.iter().any(|r| r.long_running) => Decision::Skip,
        Exclusivity::Global if !running.is_empty() => Decision::Hold,
        Exclusivity::Global => Decision::Run,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn command_names_read_as_words() {
        assert_eq!(split_words("CheckHealth"), "Check Health");
        assert_eq!(split_words("RefreshMonitoredDownloads"), "Refresh Monitored Downloads");
        assert_eq!(split_words("RSSSync"), "RSS Sync");
        assert_eq!(split_words("Backup"), "Backup");
    }

    #[test]
    fn equal_bodies_have_equal_keys_whatever_the_key_order() {
        let a = serde_json::json!({"b": [1, {"y": 1, "x": 2}], "a": null});
        let b = serde_json::json!({"a": null, "b": [1, {"x": 2, "y": 1}]});
        assert_eq!(canonical(&a), canonical(&b));
        assert_ne!(canonical(&a), canonical(&serde_json::json!({"a": null, "b": [1, {"x": 2, "y": 2}]})));
    }

    #[test]
    fn dispatchers_have_names_of_their_own() {
        let names: std::collections::HashSet<String> = (0..1000).map(|_| new_run_id()).collect();
        assert_eq!(names.len(), 1000);
        assert!(names.iter().all(|name| name.chars().count() <= 64), "the column holds 64 characters");
    }

    #[test]
    fn a_run_is_recorded_as_what_happened() {
        use Returned::{Dropped, Panicked, Value};
        let done = || Value(Ok(Some("done".to_string())));
        let silent = || Value(Ok(None));
        let gave_up = || Value(Err("stopped on request".to_string()));
        let text = |m: &str| Some(m.to_string());
        let shutting_down = "Stopped because the application was shutting down";
        let table = [
            // Never saw a request to stop: it did its work, or failed at it.
            (done(), None, Status::Completed, text("done")),
            (silent(), None, Status::Completed, None),
            (gave_up(), None, Status::Failed, text("stopped on request")),
            // Saw a person's request.
            (done(), Some(StopCause::User), Status::Cancelled, text("done")),
            (silent(), Some(StopCause::User), Status::Cancelled, text("Cancelled")),
            (gave_up(), Some(StopCause::User), Status::Cancelled, text("Cancelled")),
            // Saw the shutdown's request.
            (done(), Some(StopCause::Shutdown), Status::Stopped, text("done")),
            (silent(), Some(StopCause::Shutdown), Status::Stopped, text(shutting_down)),
            (gave_up(), Some(StopCause::Shutdown), Status::Stopped, text(shutting_down)),
            // A crash is a failure whatever was asked.
            (Panicked, None, Status::Failed, text("The command stopped unexpectedly (internal error)")),
            (
                Panicked,
                Some(StopCause::User),
                Status::Failed,
                text("The command stopped unexpectedly (internal error)"),
            ),
            (Dropped, None, Status::Stopped, text(shutting_down)),
        ];
        let mut checked = 0;
        for (returned, observed, status, message) in table {
            let shown = format!("{returned:?} having seen {observed:?}");
            assert_eq!(outcome(returned, observed), (status, message), "{shown}");
            checked += 1;
        }
        assert_eq!(checked, 12);
    }

    #[test]
    fn a_request_to_stop_is_only_seen_when_the_command_looks() {
        let state = CancelState::default();
        assert_eq!((state.cause(), state.observed()), (None, None));
        state.request(StopCause::Shutdown);
        assert_eq!((state.cause(), state.observed()), (Some(StopCause::Shutdown), None));
        // Who asked first stays.
        state.request(StopCause::User);
        assert_eq!(state.cause(), Some(StopCause::Shutdown));
        state.observed.store(true, Ordering::SeqCst);
        assert_eq!(state.observed(), Some(StopCause::Shutdown));
    }

    /// A command that ends at once, with a closing message.
    struct Quick;

    #[async_trait::async_trait]
    impl CommandHandler for Quick {
        fn name(&self) -> &'static str {
            "Quick"
        }

        async fn run(
            &self,
            _ctx: &CommandContext,
            _body: serde_json::Value,
        ) -> std::result::Result<Option<String>, String> {
            Ok(Some("quick".into()))
        }
    }

    async fn queue_on_test_db() -> (mediarr_testkit::TestDb, CommandQueue) {
        let db = mediarr_testkit::TestDb::empty().await;
        db.migrate(mediarr_db::MigrationSet::new().extend(crate::migrations::all()).unwrap()).await.unwrap();
        let queue = CommandQueue::new(db.db().clone(), EventBus::default(), 2);
        queue.register(Arc::new(Quick)).unwrap();
        (db, queue)
    }

    /// Marks a waiting command as started by `queue`, as a claim does, without running it.
    async fn taken_by(queue: &CommandQueue, id: i64) {
        let changed = command::Entity::update_many()
            .col_expr(command::Column::Status, Expr::value(Status::Started.as_str()))
            .col_expr(command::Column::StartedAt, Expr::value(Some(mediarr_db::now())))
            .col_expr(command::Column::RunId, Expr::value(Some(queue.inner.run_id.clone())))
            .filter(command::Column::Id.eq(id))
            .exec(queue.inner.db.conn())
            .await
            .unwrap();
        assert_eq!(changed.rows_affected, 1);
    }

    /// The end of a command that could not be written when it happened (the database did not
    /// answer, three times) is written at the next look at the queue: the row does not stay
    /// marked as running for good.
    #[tokio::test]
    async fn an_end_that_could_not_be_written_is_written_at_the_next_look_at_the_queue() {
        let (_db, queue) = queue_on_test_db().await;
        let command =
            queue.push("Quick", serde_json::json!({}), Priority::Normal, Trigger::Manual).await.unwrap();
        taken_by(&queue, command.id).await;
        // What `finish` keeps when its last attempt failed.
        let ended_at = mediarr_db::now();
        queue.inner.unrecorded.lock().unwrap().push(Ending {
            id: command.id,
            status: Status::Completed,
            message: Some("quick".into()),
            ended_at,
        });
        assert_eq!(queue.get(command.id).await.unwrap().status, Status::Started);
        assert!(!queue.start_runnable().await.unwrap());
        let ended = queue.get(command.id).await.unwrap();
        assert_eq!(
            (ended.status, ended.message.as_deref(), ended.ended_at),
            (Status::Completed, Some("quick"), Some(ended_at))
        );
        assert!(queue.inner.unrecorded.lock().unwrap().is_empty());
    }

    /// A claim whose update reported an error may have been made all the same. The command it
    /// took is then marked as started here though nothing here runs it; the next look at the
    /// queue puts it back, and it runs.
    #[tokio::test]
    async fn a_command_taken_but_never_run_waits_again_and_runs() {
        let (_db, queue) = queue_on_test_db().await;
        let command =
            queue.push("Quick", serde_json::json!({}), Priority::Normal, Trigger::Manual).await.unwrap();
        taken_by(&queue, command.id).await;
        // Without doubt nothing is looked for: a command that runs here is never put back.
        assert!(!queue.start_runnable().await.unwrap());
        assert_eq!(queue.get(command.id).await.unwrap().status, Status::Started);
        queue.inner.doubt.store(true, Ordering::SeqCst);
        assert!(queue.start_runnable().await.unwrap(), "it was put back and started");
        let ended = queue.wait(command.id, Duration::from_secs(20)).await.unwrap();
        assert_eq!((ended.status, ended.message.as_deref()), (Status::Completed, Some("quick")));
        // A command started by another dispatcher is that dispatcher's: it is left alone.
        let other = queue
            .push("Quick", serde_json::json!({ "n": 2 }), Priority::Normal, Trigger::Manual)
            .await
            .unwrap();
        let elsewhere = CommandQueue::new(queue.inner.db.clone(), EventBus::default(), 1);
        taken_by(&elsewhere, other.id).await;
        queue.inner.doubt.store(true, Ordering::SeqCst);
        assert!(!queue.start_runnable().await.unwrap());
        assert_eq!(queue.get(other.id).await.unwrap().status, Status::Started);
    }

    fn occupied(name: &str, exclusivity: Exclusivity, long_running: bool) -> Occupied {
        Occupied { name: name.to_string(), exclusivity, long_running }
    }

    /// The first of the waiting commands that starts, as the dispatcher walks them.
    fn next<'a>(running: &[Occupied], waiting: &[(&'a str, Exclusivity)]) -> Option<&'a str> {
        for (name, exclusivity) in waiting {
            match judge(running, 3, name, *exclusivity) {
                Decision::Run => return Some(name),
                Decision::Skip => continue,
                Decision::Hold => return None,
            }
        }
        None
    }

    /// The cases of upstream's `CommandQueueFixture`, with their names, and the two cases its
    /// comments describe. Upstream's "disk access" is the group `disk` here; its
    /// `ProcessMonitoredDownloads` both needs the disk and is long-running.
    #[test]
    fn the_next_command_is_chosen_as_upstream_chooses_it() {
        const DISK: Exclusivity = Exclusivity::Group("disk");
        let downloads = || occupied("ProcessMonitoredDownloads", DISK, true);
        let import_lists = || occupied("ImportListSync", Exclusivity::Type, false);
        let update = || occupied("ApplicationUpdate", Exclusivity::Global, false);
        let rename = || occupied("RenameFiles", DISK, false);

        // should_not_return_disk_access_command_if_another_running
        assert_eq!(next(&[downloads()], &[("ProcessMonitoredDownloads", DISK)]), None);
        assert_eq!(next(&[downloads()], &[("RenameFiles", DISK)]), None, "across names of the group");
        // should_not_return_type_exclusive_command_if_another_and_disk_access_command_running
        assert_eq!(next(&[import_lists(), downloads()], &[("ImportListSync", Exclusivity::Type)]), None);
        // should_not_return_type_exclusive_command_if_another_running
        assert_eq!(next(&[import_lists()], &[("ImportListSync", Exclusivity::Type)]), None);
        // should_return_type_exclusive_command_if_another_not_running
        assert_eq!(next(&[downloads()], &[("ImportListSync", Exclusivity::Type)]), Some("ImportListSync"));
        // should_return_regular_command_if_type_exclusive_command_running
        assert_eq!(next(&[import_lists()], &[("RefreshMovie", Exclusivity::None)]), Some("RefreshMovie"));
        // should_not_return_exclusive_command_if_any_running
        assert_eq!(next(&[downloads()], &[("ApplicationUpdate", Exclusivity::Global)]), None);
        assert_eq!(next(&[rename()], &[("ApplicationUpdate", Exclusivity::Global)]), None);
        // should_not_return_any_command_if_exclusive_running
        assert_eq!(next(&[update()], &[("RefreshMovie", Exclusivity::None)]), None);
        // should_return_null_if_nothing_queued
        assert_eq!(next(&[downloads()], &[]), None);

        // "If an executing command is long running then skip any exclusive commands until they
        // complete. A lower priority or later queued task could be returned instead."
        let waiting = [("ApplicationUpdate", Exclusivity::Global), ("RefreshMovie", Exclusivity::None)];
        assert_eq!(next(&[downloads()], &waiting), Some("RefreshMovie"));
        // "If the next command to execute is exclusive wait for executing commands to complete.
        // This will prevent other tasks from starting so the exclusive task executes in the
        // order it should."
        assert_eq!(next(&[rename()], &waiting), None);
        // With nothing running the one that runs alone takes its turn.
        assert_eq!(next(&[], &waiting), Some("ApplicationUpdate"));
        // A command passed over for its group or name does not hold back what is behind it.
        assert_eq!(
            next(&[rename()], &[("RenameFiles", DISK), ("RefreshMovie", Exclusivity::None)]),
            Some("RefreshMovie")
        );
        // Every worker busy: nothing starts, whatever it is.
        let busy = [import_lists(), rename(), occupied("RefreshMovie", Exclusivity::None, false)];
        assert_eq!(next(&busy, &[("CheckHealth", Exclusivity::None)]), None);
    }
}
