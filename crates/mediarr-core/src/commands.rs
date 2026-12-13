//! The command queue: background work with priorities, exclusivity, status and history.
//!
//! Anything that takes time or must not run twice at once is a command: a scan, a search, a
//! backup. Commands are stored in the database, so the queue and its history survive a
//! restart. A command that was running when the process stopped is marked orphaned at the next
//! start; commands that were still waiting run.

use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use tokio::sync::Notify;

use crate::entity::command;
use crate::error::{Error, Result};
use crate::events::{Action, EventBus, Received};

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

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Status {
    Queued,
    Started,
    Completed,
    Failed,
    Cancelled,
    /// Was running when the application stopped.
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
            Status::Orphaned => "orphaned",
        }
    }

    fn parse(s: &str) -> Self {
        match s {
            "queued" => Status::Queued,
            "started" => Status::Started,
            "completed" => Status::Completed,
            "cancelled" => Status::Cancelled,
            "orphaned" => Status::Orphaned,
            _ => Status::Failed,
        }
    }

    /// Whether the command will not change any more.
    pub fn is_final(self) -> bool {
        !matches!(self, Status::Queued | Status::Started)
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

#[derive(Debug, Default)]
struct CancelState {
    flag: AtomicBool,
    notify: Notify,
}

impl CommandContext {
    /// Whether cancellation was requested. Long-running commands check this between steps.
    pub fn is_cancelled(&self) -> bool {
        self.cancel.flag.load(Ordering::SeqCst)
    }

    /// Completes when cancellation is requested.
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
    let mut out = String::with_capacity(name.len() + 8);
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

#[derive(Debug)]
struct Running {
    name: String,
    exclusivity: Exclusivity,
    cancel: Arc<CancelState>,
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
            (Some(start), Some(end)) => Some((end - start).num_milliseconds().max(0)),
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

    /// Queues a command. If the same command with the same body is already waiting or running,
    /// that one is returned instead of queueing the work twice.
    pub async fn push(
        &self,
        name: &str,
        body: serde_json::Value,
        priority: Priority,
        trigger: Trigger,
    ) -> Result<Command> {
        let handler = self.handler(name).ok_or_else(|| {
            Error::invalid(format!("unknown command {name:?}; known commands: {}", self.names().join(", ")))
        })?;
        let body = if body.is_null() { serde_json::json!({}) } else { body };
        handler.validate(&body).map_err(Error::Invalid)?;
        let key = canonical(&body);
        let created = {
            let _gate = self.inner.gate.lock().await;
            let existing = command::Entity::find()
                .filter(command::Column::Name.eq(name))
                .filter(command::Column::Status.is_in([Status::Queued.as_str(), Status::Started.as_str()]))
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
        let mut rows = command::Entity::find()
            .filter(command::Column::Status.is_in([Status::Queued.as_str(), Status::Started.as_str()]))
            .all(conn)
            .await?;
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
                    .filter(
                        command::Column::Status
                            .is_not_in([Status::Queued.as_str(), Status::Started.as_str()]),
                    )
                    .order_by_desc(command::Column::EndedAt)
                    .order_by_desc(command::Column::Id)
                    .limit(finished_limit)
                    .all(conn)
                    .await?,
            );
        }
        Ok(rows.into_iter().map(|r| self.view(r)).collect())
    }

    /// Cancels a command. A waiting command is cancelled at once; a running one is asked to
    /// stop and reports `cancelled` when it does.
    pub async fn cancel(&self, id: i64) -> Result<Command> {
        let _gate = self.inner.gate.lock().await;
        let row = command::Entity::find_by_id(id)
            .one(self.inner.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("command {id}")))?;
        match Status::parse(&row.status) {
            Status::Queued => {
                let mut active = row.into_active_model();
                active.status = Set(Status::Cancelled.as_str().to_string());
                active.ended_at = Set(Some(mediarr_db::now()));
                active.message = Set(Some("Cancelled before it started".to_string()));
                let command = self.view(active.update(self.inner.db.conn()).await?);
                self.announce(Action::Updated, &command);
                Ok(command)
            }
            Status::Started => {
                if let Some(running) = self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).get(&id) {
                    running.cancel.flag.store(true, Ordering::SeqCst);
                    running.cancel.notify.notify_waiters();
                }
                Ok(self.view(row))
            }
            _ => Err(Error::conflict(format!("command {id} has already ended"))),
        }
    }

    async fn set_message(&self, id: i64, message: String) -> Result<()> {
        let Some(row) = command::Entity::find_by_id(id).one(self.inner.db.conn()).await? else {
            return Ok(());
        };
        if Status::parse(&row.status) != Status::Started {
            return Ok(());
        }
        let mut active = row.into_active_model();
        active.message = Set(Some(message));
        let command = self.view(active.update(self.inner.db.conn()).await?);
        self.announce(Action::Updated, &command);
        Ok(())
    }

    /// Waits until the command has ended and returns it.
    pub async fn wait(&self, id: i64, timeout: Duration) -> Result<Command> {
        let mut events = self.inner.events.subscribe();
        let deadline = tokio::time::Instant::now() + timeout;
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
                    () = tokio::time::sleep_until(deadline) => {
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

    /// Starts executing. Commands left running by a previous process are marked orphaned;
    /// commands left waiting run.
    pub async fn start(&self) -> Result<()> {
        if self.inner.started.swap(true, Ordering::SeqCst) {
            return Ok(());
        }
        let interrupted = command::Entity::find()
            .filter(command::Column::Status.eq(Status::Started.as_str()))
            .all(self.inner.db.conn())
            .await?;
        for row in interrupted {
            let mut active = row.into_active_model();
            active.status = Set(Status::Orphaned.as_str().to_string());
            active.ended_at = Set(Some(mediarr_db::now()));
            active.message = Set(Some("The application stopped while this was running".to_string()));
            let command = self.view(active.update(self.inner.db.conn()).await?);
            self.announce(Action::Updated, &command);
        }
        let queue = self.clone();
        tokio::spawn(async move { queue.dispatch_loop().await });
        Ok(())
    }

    /// Stops starting new commands, asks running ones to stop and waits for them up to `grace`.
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
                run.cancel.flag.store(true, Ordering::SeqCst);
                run.cancel.notify.notify_waiters();
            }
        }
        let deadline = tokio::time::Instant::now() + grace;
        while tokio::time::Instant::now() < deadline {
            if self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).is_empty() {
                return;
            }
            tokio::time::sleep(Duration::from_millis(20)).await;
        }
    }

    /// Deletes finished commands that ended before `before`. Returns how many were removed.
    pub async fn trim_history(&self, before: DateTime<Utc>) -> Result<u64> {
        let result = command::Entity::delete_many()
            .filter(command::Column::Status.is_not_in([Status::Queued.as_str(), Status::Started.as_str()]))
            .filter(command::Column::EndedAt.lt(before))
            .exec(self.inner.db.conn())
            .await?;
        Ok(result.rows_affected)
    }

    /// The most recently ended run of a command in its plain form (queued without parameters),
    /// whether it completed, failed or was cancelled. Interrupted runs do not count.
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
            .filter(command::Column::Status.is_in([Status::Queued.as_str(), Status::Started.as_str()]))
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

    /// Starts the first waiting command that may run now. Returns whether one was started.
    async fn start_runnable(&self) -> Result<bool> {
        let _gate = self.inner.gate.lock().await;
        if self.inner.stopping.load(Ordering::SeqCst) {
            return Ok(false);
        }
        let queued = command::Entity::find()
            .filter(command::Column::Status.eq(Status::Queued.as_str()))
            .order_by_asc(command::Column::Priority)
            .order_by_asc(command::Column::Id)
            .limit(200)
            .all(self.inner.db.conn())
            .await?;
        for row in queued {
            let Some(handler) = self.handler(&row.name) else {
                let mut active = row.into_active_model();
                active.status = Set(Status::Failed.as_str().to_string());
                active.ended_at = Set(Some(mediarr_db::now()));
                active.message =
                    Set(Some("This version of the application does not know this command".to_string()));
                let command = self.view(active.update(self.inner.db.conn()).await?);
                self.announce(Action::Updated, &command);
                continue;
            };
            let exclusivity = handler.exclusivity();
            let decision = {
                let running = self.inner.running.lock().unwrap_or_else(|e| e.into_inner());
                if running.len() >= self.inner.workers
                    || running.values().any(|r| r.exclusivity == Exclusivity::Global)
                {
                    Decision::Stop
                } else {
                    match exclusivity {
                        // Keeps its place: nothing behind it starts until it has run.
                        Exclusivity::Global if !running.is_empty() => Decision::Stop,
                        Exclusivity::Type if running.values().any(|r| r.name == row.name) => Decision::Skip,
                        Exclusivity::Group(group)
                            if running.values().any(|r| r.exclusivity == Exclusivity::Group(group)) =>
                        {
                            Decision::Skip
                        }
                        _ => Decision::Run,
                    }
                }
            };
            match decision {
                Decision::Stop => return Ok(false),
                Decision::Skip => continue,
                Decision::Run => {}
            }

            let id = row.id;
            let body = row.body.clone();
            let trigger = Trigger::parse(&row.trigger);
            let cancel = Arc::new(CancelState::default());
            self.inner
                .running
                .lock()
                .unwrap_or_else(|e| e.into_inner())
                .insert(id, Running { name: row.name.clone(), exclusivity, cancel: cancel.clone() });
            let mut active = row.into_active_model();
            active.status = Set(Status::Started.as_str().to_string());
            active.started_at = Set(Some(mediarr_db::now()));
            let started = match active.update(self.inner.db.conn()).await {
                Ok(row) => row,
                Err(e) => {
                    self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
                    return Err(e.into());
                }
            };
            let command = self.view(started);
            self.announce(Action::Updated, &command);

            let queue = self.clone();
            tokio::spawn(async move {
                let ctx = CommandContext { id, trigger, cancel: cancel.clone(), queue: queue.clone() };
                // The handler runs in its own task so that a panic in it is caught here
                // instead of taking the queue down.
                let work = tokio::spawn(async move { handler.run(&ctx, body).await });
                let outcome = match work.await {
                    Ok(Ok(message)) if cancel.flag.load(Ordering::SeqCst) => (Status::Cancelled, message),
                    Ok(Ok(message)) => (Status::Completed, message),
                    Ok(Err(_)) if cancel.flag.load(Ordering::SeqCst) => {
                        (Status::Cancelled, Some("Cancelled".to_string()))
                    }
                    Ok(Err(reason)) => (Status::Failed, Some(reason)),
                    Err(join) if join.is_panic() => (
                        Status::Failed,
                        Some("The command stopped unexpectedly (internal error)".to_string()),
                    ),
                    Err(_) => (Status::Cancelled, Some("Cancelled".to_string())),
                };
                queue.finish(id, outcome.0, outcome.1).await;
            });
            return Ok(true);
        }
        Ok(false)
    }

    async fn finish(&self, id: i64, status: Status, message: Option<String>) {
        let update = async {
            let Some(row) = command::Entity::find_by_id(id).one(self.inner.db.conn()).await? else {
                return Ok::<_, Error>(None);
            };
            let mut active = row.clone().into_active_model();
            active.status = Set(status.as_str().to_string());
            active.ended_at = Set(Some(mediarr_db::now()));
            // Keep the last progress message when the command ends without a closing one.
            if message.is_some() || status != Status::Completed {
                active.message = Set(message.or(row.message));
            }
            Ok(Some(active.update(self.inner.db.conn()).await?))
        };
        let result = update.await;
        self.inner.running.lock().unwrap_or_else(|e| e.into_inner()).remove(&id);
        match result {
            Ok(Some(row)) => {
                let command = self.view(row);
                if status == Status::Failed {
                    tracing::warn!(command = %command.name, id, message = command.message.as_deref().unwrap_or(""), "command failed");
                }
                self.announce(Action::Updated, &command);
            }
            Ok(None) => {}
            Err(e) => tracing::error!(error = %e, id, "could not record the end of a command"),
        }
        self.inner.wake.notify_one();
    }
}

enum Decision {
    Run,
    Skip,
    Stop,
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
}
