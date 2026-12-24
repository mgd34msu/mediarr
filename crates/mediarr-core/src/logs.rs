//! Logs: what the application reports about itself, kept in a file and in the database.
//!
//! Everything reported through `tracing` is captured by a [`LogLayer`], queued, and written by
//! one background task to two places:
//!
//! - `logs/mediarr.log` in the data directory, one line per record, set aside as
//!   `mediarr.1.log`, `mediarr.2.log`, … when it reaches a size limit;
//! - the `log` table, for records at or above a level of its own, which is what the log
//!   viewer pages through and searches.
//!
//! Three properties shape the design.
//!
//! **Logging never waits.** The queue is bounded and the layer only ever tries to put a record
//! on it. When records arrive faster than they can be written, the surplus is counted and
//! dropped, and the count is written as a record of its own once there is room.
//!
//! **Writing a record never produces a record.** Writing to the database and to the disk can
//! itself report events. If those were queued, every record would bring the next one with it.
//! Anything reported from inside the writer task is therefore not captured at all (the writer
//! says what went wrong with a sink through the other sink instead), and events of the
//! database libraries and of this module are never stored in the database, whichever task
//! they come from.
//!
//! **Secrets are removed first.** An event becomes a record on the thread that reports it, and
//! becoming a record means passing through [`cleanse`]. Nothing that leaves that thread, to
//! the queue, to a file, to the database or to the console, has seen anything else. The
//! console of the running program is fed by [`ProcessLog`], which hands the same cleansed
//! record to the console and to the stored log.

mod cleanse;
mod process;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, SecondsFormat, TimeDelta, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::LikeExpr;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect};
use mediarr_fs::Fs;
use serde_json::{Map, Value};
use tokio::sync::{mpsc, oneshot};
use tracing::field::{Field, Visit};
use tracing_subscriber::layer::{Context, Layer};

pub use self::cleanse::{REMOVED, cleanse};
pub use self::process::{Console, ConsoleFilter, ProcessLog};
use crate::commands::{CommandContext, CommandHandler, Exclusivity};
use crate::config::LogLevel;
use crate::entity::log;
use crate::error::{Error, Result};
use crate::events::{Action, EventBus, Received, Subscription};
use crate::paging::{Page, Paging};
use crate::settings::{Section, SettingsStore};

/// Name of the directory inside the data directory that holds the log files.
pub const DIRECTORY: &str = "logs";
/// Name of the log file being written.
pub const FILE_NAME: &str = "mediarr.log";
/// How many records may wait to be written before new ones are dropped.
pub const DEFAULT_QUEUE_CAPACITY: usize = 8192;
/// Logger name of the records the writer adds itself: how many records were dropped, and a
/// sink that stopped or resumed working. These are not captured events and never pass through
/// the queue.
pub const NOTICE_LOGGER: &str = "mediarr::logs";
/// Name of the command that deletes database records older than the configured retention.
pub const TRIM_LOGS: &str = "TrimLogs";

/// The target of events reported by this module.
const OWN_TARGET: &str = module_path!();
/// Resource name under which the settings store announces a change to [`LogSettings`].
const SETTINGS_RESOURCE: &str = "settings/logs";
/// Most records written to the sinks in one go.
const BATCH: usize = 256;
/// Longest message, in bytes, that is kept whole. A single record should not be able to fill
/// a log file or make a page of the log viewer unusable.
const MAX_MESSAGE: usize = 32 * 1024;
/// Longest text value of a field, in bytes, that is kept whole.
const MAX_FIELD: usize = 8 * 1024;
/// Width of the `logger` column.
const MAX_LOGGER: usize = 255;
/// Longest search text accepted; well below what either database accepts as a pattern.
const MAX_SEARCH: usize = 200;

tokio::task_local! {
    /// Set for the writer task. Events reported while it is set come from writing a record.
    static WRITING: ();
}

// ----- settings -----------------------------------------------------------------------------------

/// Log settings that can be changed while the application runs.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(default, rename_all = "camelCase")]
#[schema(default)]
pub struct LogSettings {
    /// Lowest level written to the log file.
    pub file_level: LogLevel,
    /// Lowest level stored in the database.
    pub database_level: LogLevel,
    /// Size in bytes at which the log file is set aside and a new one is started.
    pub rotate_size_bytes: u64,
    /// How many log files exist at most, counting the one being written.
    pub files_kept: u32,
    /// Age in days at which database records are deleted by the `TrimLogs` command.
    pub database_retention_days: u32,
    /// Lowest level shown on the console; `None` keeps the level Mediarr was started with.
    pub console_level: Option<LogLevel>,
    /// Whether the statements sent to the database are logged too (at the debug level).
    pub log_sql: bool,
    /// Whether the answers of indexers are logged (at the debug level), to find out why a
    /// search found nothing.
    pub log_indexer_response: bool,
    /// The Logs page shows only records whose message contains this text, when it is set.
    pub view_include_filter: String,
    /// The Logs page leaves out records whose message contains this text, when it is set.
    pub view_exclude_filter: String,
    /// Whether the two filters are regular expressions.
    pub view_use_regex: bool,
    /// Whether the two filters ignore case.
    pub view_ignore_case: bool,
}

impl Default for LogSettings {
    fn default() -> Self {
        Self {
            file_level: LogLevel::Info,
            database_level: LogLevel::Info,
            rotate_size_bytes: 1024 * 1024,
            files_kept: 50,
            database_retention_days: 7,
            console_level: None,
            log_sql: false,
            log_indexer_response: false,
            view_include_filter: String::new(),
            view_exclude_filter: String::new(),
            view_use_regex: false,
            view_ignore_case: true,
        }
    }
}

impl Section for LogSettings {
    const KEY: &'static str = "logs";

    fn validate(&self) -> std::result::Result<(), String> {
        if !(1024..=100 * 1024 * 1024).contains(&self.rotate_size_bytes) {
            return Err("the log file size limit must be between 1 KiB and 100 MiB".into());
        }
        if !(1..=1000).contains(&self.files_kept) {
            return Err("the number of log files kept must be between 1 and 1000".into());
        }
        if !(1..=3650).contains(&self.database_retention_days) {
            return Err("log records must be kept in the database for 1 to 3650 days".into());
        }
        for (what, filter) in [("include", &self.view_include_filter), ("exclude", &self.view_exclude_filter)]
        {
            if filter.chars().count() > MAX_SEARCH {
                return Err(format!("the {what} filter can be at most {MAX_SEARCH} characters"));
            }
            if self.view_use_regex && !filter.is_empty() {
                regex::RegexBuilder::new(filter)
                    .case_insensitive(self.view_ignore_case)
                    .build()
                    .map_err(|e| format!("the {what} filter is not a regular expression: {e}"))?;
            }
        }
        Ok(())
    }
}

impl LogSettings {
    /// The lowest level either sink takes. Logging database statements needs the debug
    /// level to reach the writer, which keeps only the statements of it.
    fn lowest(&self) -> u8 {
        let lowest = self.file_level.min(self.database_level);
        let lowest =
            if self.log_sql || self.log_indexer_response { lowest.min(LogLevel::Debug) } else { lowest };
        rank(lowest) as u8
    }

    /// Whether a record goes to a sink that takes `level` and above.
    fn keeps(&self, entry: &Entry, level: LogLevel) -> bool {
        if entry.logger == INDEXER_RESPONSE_LOGGER {
            // Indexer responses are written only when asked for, whatever the levels.
            return self.log_indexer_response;
        }
        // The database's own detail is written when it is asked for, and then whatever the
        // levels are; without that a low level does not fill the log with statements.
        if is_sql(&entry.logger) && entry.level < LogLevel::Info {
            return self.log_sql && entry.level >= LogLevel::Debug;
        }
        entry.notice || entry.level >= level
    }

    /// The Logs page's filters, ready to use; `None` when neither is set.
    fn view_filter(&self) -> Option<ViewFilter> {
        let include = self.view_include_filter.trim();
        let exclude = self.view_exclude_filter.trim();
        if include.is_empty() && exclude.is_empty() {
            return None;
        }
        let matcher = |text: &str| -> Option<Matcher> {
            if text.is_empty() {
                return None;
            }
            if self.view_use_regex {
                regex::RegexBuilder::new(text)
                    .case_insensitive(self.view_ignore_case)
                    .build()
                    .ok()
                    .map(Matcher::Regex)
            } else if self.view_ignore_case {
                Some(Matcher::Folded(text.to_lowercase()))
            } else {
                Some(Matcher::Plain(text.to_string()))
            }
        };
        Some(ViewFilter { include: matcher(include), exclude: matcher(exclude) })
    }
}

/// The logger (tracing target) indexer responses are written under, at the debug level; they
/// are kept only when [`LogSettings::log_indexer_response`] is on.
pub const INDEXER_RESPONSE_LOGGER: &str = "mediarr_indexers::response";

/// Whether a logger is the database driver's statement log.
fn is_sql(logger: &str) -> bool {
    logger.starts_with("sqlx") || logger.starts_with("sea_orm")
}

/// Whether a record is a PostgreSQL server's answer to the driver ending a transaction that the
/// server has ended already. That happens whenever two writes collide and one of them is made
/// again; nothing is wrong then, although the server calls it a warning.
fn is_second_rollback(logger: &str, message: &str) -> bool {
    logger == "sqlx::postgres::notice" && message == "there is no transaction in progress"
}

enum Matcher {
    Regex(regex::Regex),
    Folded(String),
    Plain(String),
}

impl Matcher {
    fn finds(&self, text: &str) -> bool {
        match self {
            Matcher::Regex(regex) => regex.is_match(text),
            Matcher::Folded(needle) => text.to_lowercase().contains(needle.as_str()),
            Matcher::Plain(needle) => text.contains(needle.as_str()),
        }
    }
}

/// What the Logs page leaves out, as the settings say.
struct ViewFilter {
    include: Option<Matcher>,
    exclude: Option<Matcher>,
}

impl ViewFilter {
    fn shows(&self, record: &LogRecord) -> bool {
        let text = format!("{} {}", record.logger, record.message);
        self.include.as_ref().is_none_or(|m| m.finds(&text))
            && self.exclude.as_ref().is_none_or(|m| !m.finds(&text))
    }
}

/// The most recent records the Logs page's filters look through.
const VIEW_FILTER_WINDOW: u64 = 20_000;

fn rank(level: LogLevel) -> i16 {
    match level {
        LogLevel::Trace => 0,
        LogLevel::Debug => 1,
        LogLevel::Info => 2,
        LogLevel::Warn => 3,
        LogLevel::Error => 4,
    }
}

fn level_of_rank(rank: i16) -> LogLevel {
    match rank {
        i16::MIN..=0 => LogLevel::Trace,
        1 => LogLevel::Debug,
        2 => LogLevel::Info,
        3 => LogLevel::Warn,
        _ => LogLevel::Error,
    }
}

fn label(level: LogLevel) -> &'static str {
    match level {
        LogLevel::Trace => "Trace",
        LogLevel::Debug => "Debug",
        LogLevel::Info => "Info",
        LogLevel::Warn => "Warn",
        LogLevel::Error => "Error",
    }
}

// ----- what callers see ---------------------------------------------------------------------------

/// A log record as stored in the database.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogRecord {
    pub id: i64,
    pub time: DateTime<Utc>,
    pub level: LogLevel,
    /// Where the record came from: the `tracing` target, normally a module path.
    pub logger: String,
    pub message: String,
    /// The event's named values other than the message.
    #[schema(value_type = std::collections::BTreeMap<String, Value>)]
    pub fields: Map<String, Value>,
}

impl From<log::Model> for LogRecord {
    fn from(row: log::Model) -> Self {
        LogRecord {
            id: row.id,
            time: row.time,
            level: level_of_rank(row.level),
            logger: row.logger,
            message: row.message,
            fields: match row.fields {
                Value::Object(fields) => fields,
                _ => Map::new(),
            },
        }
    }
}

/// Which records to list.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct LogQuery {
    /// Page to return, counted from 1; 0 counts as 1. There is no page above the maximum.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "crate::paging::count")]
    pub page: u64,
    /// Records per page. 0 counts as 1, and anything above 1000 as 1000.
    #[serde(deserialize_with = "crate::paging::count")]
    pub page_size: u64,
    /// Only records at this level or above.
    // An address has no way to say null: a parameter is given or it is not.
    #[param(value_type = LogLevel, inline, required = false)]
    pub min_level: Option<LogLevel>,
    /// Text the message or the logger must contain, in any case.
    #[param(value_type = String, required = false)]
    pub search: Option<String>,
}

impl Default for LogQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 50, min_level: None, search: None }
    }
}

/// A log file in the log directory.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LogFile {
    pub name: String,
    /// Size in bytes.
    pub size: u64,
    pub modified: DateTime<Utc>,
}

// ----- capture ------------------------------------------------------------------------------------

/// An event as captured, before it is cleansed.
#[derive(Debug)]
struct Raw {
    time: DateTime<Utc>,
    level: LogLevel,
    logger: String,
    message: String,
    fields: Map<String, Value>,
}

#[derive(Debug)]
enum Message {
    Record(Entry),
    /// Answered once everything queued before it has been written.
    Flush(oneshot::Sender<()>),
    /// As `Flush`, after which the writer stops.
    Shutdown(oneshot::Sender<()>),
}

/// State shared by the layer and the writer.
struct Shared {
    /// Records that found the queue full since the count was last written out.
    dropped: AtomicU64,
    /// Rank of the lowest level either sink takes. Events below it are not even formatted.
    gate: AtomicU8,
    /// Whether the settings ask for the database's own detail; the console goes by it, too.
    sql: AtomicBool,
    settings: SettingsStore,
    /// Announcements of changed settings, read when an event is about to be turned away, so a
    /// lowered level applies to the very next event. Also held while the gate is recomputed.
    changes: Mutex<Subscription>,
}

impl Shared {
    /// The settings in force, with the gate brought in line with them.
    fn current(&self) -> LogSettings {
        let _recomputing = self.changes.lock().unwrap_or_else(|e| e.into_inner());
        self.follow()
    }

    /// Reads the settings and goes by them from here on.
    fn follow(&self) -> LogSettings {
        let settings = self.settings.get::<LogSettings>();
        self.gate.store(settings.lowest(), Ordering::Relaxed);
        self.sql.store(settings.log_sql, Ordering::Relaxed);
        settings
    }

    /// Whether any sink takes events of this rank.
    fn wants(&self, rank: u8) -> bool {
        if rank >= self.gate.load(Ordering::Relaxed) {
            return true;
        }
        // Before turning the event away, see whether the levels were changed. If another
        // thread holds the lock it is doing this very check, and the gate it leaves is used.
        if let Ok(mut changes) = self.changes.try_lock() {
            let mut changed = false;
            loop {
                match changes.try_recv() {
                    Some(Received::Event(event)) => changed |= event.resource == SETTINGS_RESOURCE,
                    // Announcements were missed; one of them may have been about the levels.
                    Some(Received::Skipped(_)) => changed = true,
                    Some(Received::Closed) | None => break,
                }
            }
            if changed {
                self.follow();
            }
        }
        rank >= self.gate.load(Ordering::Relaxed)
    }
}

/// The `tracing` layer that captures events for the log file and the database.
///
/// Add it to the application's subscriber. It takes every event at or above the lowest level
/// a sink is set to, whatever other layers do with it, and never blocks the reporting thread.
#[derive(Clone)]
pub struct LogLayer {
    queue: mpsc::Sender<Message>,
    shared: Arc<Shared>,
}

impl std::fmt::Debug for LogLayer {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LogLayer").field("free", &self.queue.capacity()).finish_non_exhaustive()
    }
}

impl<S: tracing::Subscriber> Layer<S> for LogLayer {
    fn on_event(&self, event: &tracing::Event<'_>, _ctx: Context<'_, S>) {
        // Reported while a record was being written: capturing it would queue a record for
        // every record written, without end if the report is about the write failing.
        if WRITING.try_with(|_| ()).is_ok() {
            return;
        }
        if !self.wants(level_of(event.metadata().level())) {
            return;
        }
        self.take(Entry::of(event));
    }
}

impl LogLayer {
    /// Whether a sink takes records of this level at the moment.
    fn wants(&self, level: LogLevel) -> bool {
        self.shared.wants(rank(level) as u8)
    }

    /// Whether the database's own detail is to be logged.
    fn takes_sql(&self) -> bool {
        self.shared.sql.load(Ordering::Relaxed)
    }

    /// Queues a record for the writer without waiting. A record that finds the queue full is
    /// counted and dropped.
    fn take(&self, entry: Entry) {
        match self.queue.try_send(Message::Record(entry)) {
            Ok(()) => {}
            Err(mpsc::error::TrySendError::Full(_)) => self.count_dropped(1),
            // The writer has been shut down; nothing is written any more.
            Err(mpsc::error::TrySendError::Closed(_)) => {}
        }
    }

    /// Adds to the number of records that were not written, which the writer reports.
    fn count_dropped(&self, records: u64) {
        self.shared.dropped.fetch_add(records, Ordering::Relaxed);
    }

    /// Returns once every record taken before the call has been written to the sinks, or at
    /// once when the writer has been shut down.
    pub async fn flush(&self) {
        let (done, written) = oneshot::channel();
        if self.queue.send(Message::Flush(done)).await.is_ok() {
            let _ = written.await;
        }
    }
}

fn level_of(level: &tracing::Level) -> LogLevel {
    if *level == tracing::Level::ERROR {
        LogLevel::Error
    } else if *level == tracing::Level::WARN {
        LogLevel::Warn
    } else if *level == tracing::Level::INFO {
        LogLevel::Info
    } else if *level == tracing::Level::DEBUG {
        LogLevel::Debug
    } else {
        LogLevel::Trace
    }
}

/// Collects an event's message and named values.
#[derive(Default)]
struct Capture {
    message: String,
    fields: Map<String, Value>,
    /// The event came through the `log` crate, which carries the real target as a field.
    bridged: bool,
    logger: Option<String>,
}

impl Capture {
    fn put(&mut self, field: &Field, value: Value) {
        match field.name() {
            "message" => {
                self.message = match value {
                    Value::String(text) => text,
                    other => other.to_string(),
                }
            }
            "log.target" if self.bridged => self.logger = value.as_str().map(str::to_string),
            // Where in the source the `log` call is; not something the event says.
            name if self.bridged && name.starts_with("log.") => {}
            name => {
                self.fields.insert(name.to_string(), value);
            }
        }
    }
}

impl Visit for Capture {
    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        self.put(field, Value::String(format!("{value:?}")));
    }

    fn record_str(&mut self, field: &Field, value: &str) {
        self.put(field, Value::String(value.to_string()));
    }

    fn record_bool(&mut self, field: &Field, value: bool) {
        self.put(field, Value::Bool(value));
    }

    fn record_i64(&mut self, field: &Field, value: i64) {
        self.put(field, Value::from(value));
    }

    fn record_u64(&mut self, field: &Field, value: u64) {
        self.put(field, Value::from(value));
    }

    fn record_i128(&mut self, field: &Field, value: i128) {
        // JSON numbers this large do not survive every reader; text does.
        self.put(field, i64::try_from(value).map_or_else(|_| Value::String(value.to_string()), Value::from));
    }

    fn record_u128(&mut self, field: &Field, value: u128) {
        self.put(field, u64::try_from(value).map_or_else(|_| Value::String(value.to_string()), Value::from));
    }

    fn record_f64(&mut self, field: &Field, value: f64) {
        // Not-a-number and the infinities are not JSON numbers.
        let number = serde_json::Number::from_f64(value).map(Value::Number);
        self.put(field, number.unwrap_or_else(|| Value::String(value.to_string())));
    }

    fn record_error(&mut self, field: &Field, value: &(dyn std::error::Error + 'static)) {
        // An error often says only what failed; its sources say why.
        let mut text = value.to_string();
        let mut source = value.source();
        while let Some(cause) = source {
            let cause_text = cause.to_string();
            if !text.contains(&cause_text) {
                text.push_str(": ");
                text.push_str(&cause_text);
            }
            source = cause.source();
        }
        self.put(field, Value::String(text));
    }
}

// ----- records on their way to the sinks ----------------------------------------------------------

/// A record ready to be written: cleansed, and in a form every target accepts. This is the
/// only thing a target is ever given, so no target can show what cleansing removes.
#[derive(Debug)]
struct Entry {
    time: DateTime<Utc>,
    level: LogLevel,
    logger: String,
    message: String,
    fields: Map<String, Value>,
    /// Written by the writer itself about the log; goes to every working sink whatever its
    /// level, because it says what is missing from the log.
    notice: bool,
}

impl Entry {
    /// The record of an event: what it says, cleansed.
    fn of(event: &tracing::Event<'_>) -> Self {
        let metadata = event.metadata();
        let mut capture = Capture { bridged: metadata.target() == "log", ..Capture::default() };
        event.record(&mut capture);
        Self::from_raw(Raw {
            time: mediarr_db::now(),
            level: level_of(metadata.level()),
            logger: capture.logger.unwrap_or_else(|| metadata.target().to_string()),
            message: capture.message,
            fields: capture.fields,
        })
    }

    fn from_raw(raw: Raw) -> Self {
        let fields = raw
            .fields
            .into_iter()
            .map(|(name, value)| {
                let value = storable_value(cleanse::cleanse_field(&name, value));
                (storable(name, MAX_LOGGER), value)
            })
            .collect();
        let mut logger = storable(raw.logger, usize::MAX);
        if logger.chars().count() > MAX_LOGGER {
            logger = logger.chars().take(MAX_LOGGER).collect();
        }
        let level = if is_second_rollback(&logger, &raw.message) { LogLevel::Debug } else { raw.level };
        Entry {
            time: raw.time,
            level,
            logger,
            message: storable(cleanse(&raw.message), MAX_MESSAGE),
            fields,
            notice: false,
        }
    }

    fn notice(level: LogLevel, message: String) -> Self {
        Entry {
            time: mediarr_db::now(),
            level,
            logger: NOTICE_LOGGER.to_string(),
            // The reason a sink failed names paths.
            message: storable(cleanse(&message), MAX_MESSAGE),
            fields: Map::new(),
            notice: true,
        }
    }

    /// The record as one line of the log file: time, level, logger and message separated by
    /// `|`, then the fields as `name=value` with values in JSON.
    ///
    /// A record is one line. A line break inside a message is followed by a tab, so no part
    /// of a message can pass for the start of another record.
    fn line(&self) -> String {
        let mut line = String::with_capacity(64 + self.logger.len() + self.message.len());
        line.push_str(&self.time.to_rfc3339_opts(SecondsFormat::Micros, true));
        line.push('|');
        line.push_str(label(self.level));
        line.push('|');
        line.extend(self.logger.chars().map(|c| if c.is_control() || c == '|' { '_' } else { c }));
        line.push('|');
        self.push_message_and_fields(&mut line);
        line.push('\n');
        line
    }

    /// The record as one line of the console: time, level and logger, then the message and
    /// the fields exactly as the log file has them.
    fn console_line(&self) -> String {
        let mut line = String::with_capacity(64 + self.logger.len() + self.message.len());
        line.push_str(&self.time.to_rfc3339_opts(SecondsFormat::Micros, true));
        line.push(' ');
        line.push_str(match self.level {
            LogLevel::Trace => "TRACE",
            LogLevel::Debug => "DEBUG",
            LogLevel::Info => " INFO",
            LogLevel::Warn => " WARN",
            LogLevel::Error => "ERROR",
        });
        line.push(' ');
        line.extend(self.logger.chars().map(|c| if c.is_control() { '_' } else { c }));
        line.push_str(": ");
        self.push_message_and_fields(&mut line);
        line.push('\n');
        line
    }

    /// Adds the message and then the fields as `name=value`, values in JSON. A line break
    /// inside the message is followed by a tab.
    fn push_message_and_fields(&self, line: &mut String) {
        for c in self.message.chars() {
            match c {
                '\n' => line.push_str("\n\t"),
                '\r' => {}
                c => line.push(c),
            }
        }
        for (name, value) in &self.fields {
            line.push(' ');
            line.extend(name.chars().map(|c| if c.is_control() || c.is_whitespace() { '_' } else { c }));
            line.push('=');
            line.push_str(&value.to_string());
        }
    }

    fn row(&self) -> log::ActiveModel {
        log::ActiveModel {
            time: Set(self.time),
            level: Set(rank(self.level)),
            logger: Set(self.logger.clone()),
            message: Set(self.message.clone()),
            fields: Set(Value::Object(self.fields.clone())),
            search: Set(format!("{}\n{}", fold(&self.logger), fold(&self.message))),
            ..Default::default()
        }
    }
}

/// Lower case, character by character, so that text and search text are folded the same way
/// whatever surrounds a character.
fn fold(text: &str) -> String {
    text.chars().flat_map(char::to_lowercase).collect()
}

/// Makes text acceptable to both databases and of bounded size. PostgreSQL refuses the NUL
/// character in text and in JSON; one such character would lose the whole batch it is in.
fn storable(mut text: String, limit: usize) -> String {
    if text.contains('\0') {
        text = text.replace('\0', "\u{fffd}");
    }
    if text.len() > limit {
        let mut cut = limit;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        let rest = text.len() - cut;
        text.truncate(cut);
        text.push_str(&format!(" … ({rest} more bytes)"));
    }
    text
}

fn storable_value(value: Value) -> Value {
    match value {
        Value::String(text) => Value::String(storable(text, MAX_FIELD)),
        Value::Array(items) => Value::Array(items.into_iter().map(storable_value).collect()),
        Value::Object(members) => Value::Object(
            members
                .into_iter()
                .map(|(name, member)| (storable(name, MAX_LOGGER), storable_value(member)))
                .collect(),
        ),
        other => other,
    }
}

/// Whether events of this logger come from writing log records to the database. Storing them
/// there would make every stored record produce another.
fn feeds_itself(logger: &str) -> bool {
    logger.starts_with("sqlx") || logger.starts_with("sea_orm") || logger.starts_with(OWN_TARGET)
}

fn records(count: u64) -> String {
    if count == 1 { "1 log record was".to_string() } else { format!("{count} log records were") }
}

// ----- the log files ------------------------------------------------------------------------------

/// Name of the log file with the given position: 0 is the one being written, 1 the one set
/// aside last.
fn file_name(index: u32) -> String {
    if index == 0 { FILE_NAME.to_string() } else { format!("mediarr.{index}.log") }
}

/// The position of a log file, or `None` when the name is not exactly a log file's name.
fn file_index(name: &str) -> Option<u32> {
    if name == FILE_NAME {
        return Some(0);
    }
    let digits = name.strip_prefix("mediarr.")?.strip_suffix(".log")?;
    if digits.is_empty() || digits.starts_with('0') || !digits.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    digits.parse().ok()
}

/// The file sink.
struct Files {
    dir: PathBuf,
    /// Whether the directory is known to exist.
    ready: bool,
    /// Bytes in the file being written, once measured.
    size: Option<u64>,
}

impl Files {
    /// Appends the lines, setting the file aside whenever the next line would take it over
    /// the size limit. Returns how many lines were not written, and what went wrong if
    /// anything did. A file that cannot be set aside keeps being written to: an oversized
    /// log is better than a missing one.
    async fn write(
        &mut self,
        fs: &Fs,
        lines: &[String],
        settings: &LogSettings,
    ) -> (u64, std::result::Result<(), String>) {
        let mut written = 0;
        let mut trouble = None;
        match self.append(fs, lines, settings, &mut written, &mut trouble).await {
            Ok(()) => (0, trouble.map_or(Ok(()), Err)),
            Err(error) => {
                // Whatever is wrong may be gone by the next batch; start from what is on disk.
                self.ready = false;
                self.size = None;
                ((lines.len() - written) as u64, Err(error.to_string()))
            }
        }
    }

    async fn append(
        &mut self,
        fs: &Fs,
        lines: &[String],
        settings: &LogSettings,
        written: &mut usize,
        trouble: &mut Option<String>,
    ) -> mediarr_fs::Result<()> {
        if !self.ready {
            fs.create_dir_all(&self.dir).await?;
            self.ready = true;
        }
        let path = self.dir.join(FILE_NAME);
        let mut size = match self.size {
            Some(size) => size,
            None => match fs.metadata(&path).await {
                Ok(metadata) => metadata.len(),
                Err(error) if error.io_kind() == Some(std::io::ErrorKind::NotFound) => 0,
                Err(error) => return Err(error),
            },
        };
        let limit = settings.rotate_size_bytes.max(1);
        let mut pending = String::new();
        let mut pending_lines = 0;
        for line in lines {
            let filled = size + pending.len() as u64;
            if filled > 0 && filled + line.len() as u64 > limit && trouble.is_none() {
                // What belongs in the full file goes into it before it is set aside.
                if !pending.is_empty() {
                    fs.append(&path, &pending).await?;
                    *written += pending_lines;
                    size += pending.len() as u64;
                    pending.clear();
                    pending_lines = 0;
                    self.size = Some(size);
                }
                match self.rotate(fs, settings.files_kept.max(1)).await {
                    Ok(()) => size = 0,
                    Err(error) => *trouble = Some(format!("log files could not be set aside: {error}")),
                }
                self.size = Some(size);
            }
            pending.push_str(line);
            pending_lines += 1;
        }
        if !pending.is_empty() {
            fs.append(&path, &pending).await?;
            *written += pending_lines;
            size += pending.len() as u64;
        }
        self.size = Some(size);
        Ok(())
    }

    /// Sets the current file aside as number 1, moving every earlier file one number up and
    /// removing those beyond the number kept.
    async fn rotate(&self, fs: &Fs, keep: u32) -> mediarr_fs::Result<()> {
        let mut numbered: Vec<u32> = fs
            .read_dir(&self.dir)
            .await?
            .iter()
            .filter_map(|entry| entry.file_name.to_str().and_then(file_index))
            .filter(|index| *index > 0)
            .collect();
        // Highest first, so that no file is moved onto one that is still waiting to move.
        numbered.sort_unstable_by(|a, b| b.cmp(a));
        for index in numbered {
            let from = self.dir.join(file_name(index));
            if index.saturating_add(1) >= keep {
                fs.remove_file(&from).await?;
            } else {
                fs.rename(&from, &self.dir.join(file_name(index + 1))).await?;
            }
        }
        let current = self.dir.join(FILE_NAME);
        if keep <= 1 {
            fs.remove_file(&current).await
        } else {
            fs.rename(&current, &self.dir.join(file_name(1))).await
        }
    }
}

// ----- the writer ---------------------------------------------------------------------------------

/// Whether a sink works, and what it missed while it did not.
#[derive(Default)]
struct Health {
    failing: bool,
    lost: u64,
}

enum Change {
    Failed(String),
    /// Working again, after this many records were not written.
    Recovered(u64),
}

impl Health {
    /// Takes the outcome of one write and says whether the sink started or stopped failing.
    /// Only those two moments are reported, not every failed batch in between.
    fn note(&mut self, outcome: std::result::Result<(), String>, lost: u64) -> Option<Change> {
        self.lost += lost;
        match outcome {
            Err(_) if self.failing => None,
            Err(reason) => {
                self.failing = true;
                Some(Change::Failed(reason))
            }
            Ok(()) if self.failing => {
                self.failing = false;
                Some(Change::Recovered(std::mem::take(&mut self.lost)))
            }
            Ok(()) => None,
        }
    }
}

struct Writer {
    queue: mpsc::Receiver<Message>,
    db: Db,
    fs: Fs,
    shared: Arc<Shared>,
    files: Files,
    file_health: Health,
    database_health: Health,
}

impl Writer {
    async fn run(mut self) {
        let mut batch: Vec<Entry> = Vec::with_capacity(BATCH);
        while let Some(first) = self.queue.recv().await {
            let mut stopped = Vec::new();
            let mut next = Some(first);
            while let Some(message) = next {
                match message {
                    Message::Record(entry) => {
                        batch.push(entry);
                        if batch.len() >= BATCH {
                            self.write(&mut batch).await;
                        }
                    }
                    Message::Flush(done) => {
                        self.write(&mut batch).await;
                        let _ = done.send(());
                    }
                    Message::Shutdown(done) => {
                        // Nothing more is accepted; what is already queued is still written.
                        self.queue.close();
                        stopped.push(done);
                    }
                }
                next = self.queue.try_recv().ok();
            }
            self.write(&mut batch).await;
            if !stopped.is_empty() {
                for done in stopped {
                    let _ = done.send(());
                }
                return;
            }
        }
    }

    /// Writes a batch to both sinks. Never fails: a sink that does not work is reported
    /// through the other one.
    async fn write(&mut self, batch: &mut Vec<Entry>) {
        let settings = self.shared.current();
        let mut entries: Vec<Entry> = std::mem::take(batch);
        let dropped = self.shared.dropped.swap(0, Ordering::Relaxed);
        if dropped > 0 {
            entries.push(Entry::notice(
                LogLevel::Warn,
                format!(
                    "{} dropped because they arrived faster than they could be written",
                    records(dropped)
                ),
            ));
        }
        if entries.is_empty() {
            return;
        }

        let lines: Vec<String> = entries
            .iter()
            .filter(|entry| settings.keeps(entry, settings.file_level))
            .map(Entry::line)
            .collect();
        let mut rows: Vec<log::ActiveModel> = entries
            .iter()
            .filter(|entry| settings.keeps(entry, settings.database_level) && !feeds_itself(&entry.logger))
            .map(Entry::row)
            .collect();
        // What is learned about a sink after the batch went to it.
        let mut late_lines = Vec::new();
        let mut late_rows = Vec::new();

        // The file first: what happens to it is news for the database.
        if !lines.is_empty() {
            let (lost, outcome) = self.files.write(&self.fs, &lines, &settings).await;
            match self.file_health.note(outcome, lost) {
                Some(Change::Failed(reason)) => rows.push(
                    Entry::notice(LogLevel::Error, format!("the log file could not be written: {reason}"))
                        .row(),
                ),
                Some(Change::Recovered(lost)) => {
                    let news = Entry::notice(
                        LogLevel::Warn,
                        match lost {
                            0 => "the log file is being written normally again".to_string(),
                            lost => format!(
                                "the log file is being written again; {} not written to it",
                                records(lost)
                            ),
                        },
                    );
                    rows.push(news.row());
                    late_lines.push(news.line());
                }
                None => {}
            }
        }
        if !rows.is_empty() {
            let count = rows.len() as u64;
            let outcome = self.store(rows).await;
            let lost = if outcome.is_err() { count } else { 0 };
            match self.database_health.note(outcome, lost) {
                Some(Change::Failed(reason)) => late_lines.push(
                    Entry::notice(
                        LogLevel::Error,
                        format!("log records could not be stored in the database: {reason}"),
                    )
                    .line(),
                ),
                Some(Change::Recovered(lost)) => {
                    let news = Entry::notice(
                        LogLevel::Warn,
                        format!(
                            "log records are being stored in the database again; {} not stored",
                            records(lost)
                        ),
                    );
                    late_lines.push(news.line());
                    late_rows.push(news.row());
                }
                None => {}
            }
        }
        // Best effort: if a sink fails now, the next batch reports it.
        if !late_lines.is_empty() && !self.file_health.failing {
            let _ = self.files.write(&self.fs, &late_lines, &settings).await;
        }
        if !late_rows.is_empty() {
            let _ = self.store(late_rows).await;
        }
    }

    async fn store(&self, rows: Vec<log::ActiveModel>) -> std::result::Result<(), String> {
        log::Entity::insert_many(rows)
            .exec_without_returning(self.db.conn())
            .await
            .map(drop)
            .map_err(|error| error.to_string())
    }
}

// ----- the service --------------------------------------------------------------------------------

/// Reads the logs and controls the writer.
#[derive(Clone)]
pub struct Logs {
    db: Db,
    fs: Fs,
    events: EventBus,
    settings: SettingsStore,
    queue: mpsc::Sender<Message>,
    dir: PathBuf,
}

impl std::fmt::Debug for Logs {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Logs").field("dir", &self.dir).finish_non_exhaustive()
    }
}

impl Logs {
    /// Starts the writer and returns the layer that feeds it together with the service.
    ///
    /// The layer is not installed anywhere: the caller adds it to its subscriber. Must be
    /// called from within a Tokio runtime, which the writer task runs on. The log files live
    /// in [`DIRECTORY`] inside the filesystem gate's data directory, so they stay writable in
    /// safe mode.
    pub fn start(db: Db, fs: Fs, events: EventBus, settings: SettingsStore) -> (LogLayer, Logs) {
        Self::start_with_capacity(db, fs, events, settings, DEFAULT_QUEUE_CAPACITY)
    }

    /// As [`Logs::start`], with room for `capacity` records waiting to be written.
    pub fn start_with_capacity(
        db: Db,
        fs: Fs,
        events: EventBus,
        settings: SettingsStore,
        capacity: usize,
    ) -> (LogLayer, Logs) {
        let (queue, receiver) = mpsc::channel(capacity.max(1));
        let shared = Arc::new(Shared {
            dropped: AtomicU64::new(0),
            gate: AtomicU8::new(0),
            sql: AtomicBool::new(false),
            settings: settings.clone(),
            changes: Mutex::new(events.subscribe()),
        });
        shared.current();
        let dir = fs.app_data().join(DIRECTORY);
        let writer = Writer {
            queue: receiver,
            db: db.clone(),
            fs: fs.clone(),
            shared: shared.clone(),
            files: Files { dir: dir.clone(), ready: false, size: None },
            file_health: Health::default(),
            database_health: Health::default(),
        };
        tokio::spawn(WRITING.scope((), writer.run()));
        (LogLayer { queue: queue.clone(), shared }, Logs { db, fs, events, settings, queue, dir })
    }

    /// The directory the log files are in.
    pub fn directory(&self) -> &Path {
        &self.dir
    }

    /// Returns once every record captured before the call has been written to the sinks.
    pub async fn flush(&self) {
        let (done, written) = oneshot::channel();
        if self.queue.send(Message::Flush(done)).await.is_ok() {
            let _ = written.await;
        }
    }

    /// Writes everything captured so far and stops the writer. Events reported afterwards are
    /// not logged. Safe to call more than once.
    pub async fn shutdown(&self) {
        let (done, written) = oneshot::channel();
        if self.queue.send(Message::Shutdown(done)).await.is_ok() {
            let _ = written.await;
        }
    }

    /// One page of database records, newest first.
    pub async fn list(&self, query: &LogQuery) -> Result<Page<LogRecord>> {
        let paging = Paging::new(query.page, query.page_size)?;
        let mut find = log::Entity::find();
        if let Some(level) = query.min_level {
            find = find.filter(log::Column::Level.gte(rank(level)));
        }
        if let Some(search) = query.search.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            if search.chars().count() > MAX_SEARCH {
                return Err(Error::invalid(format!("search text can be at most {MAX_SEARCH} characters")));
            }
            // The search column is stored folded the same way, so this ignores case on every
            // database. `%` and `_` in the text stand for themselves, and a NUL stands for what
            // a stored NUL became (PostgreSQL refuses it in text).
            let search = search.replace('\0', "\u{fffd}");
            let needle = fold(&search).replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
            find = find.filter(log::Column::Search.like(LikeExpr::new(format!("%{needle}%")).escape('\\')));
        }
        find = find.order_by_desc(log::Column::Time).order_by_desc(log::Column::Id);
        if let Some(view) = self.settings.get::<LogSettings>().view_filter() {
            // The filters can be regular expressions, which no database runs alike: the
            // most recent records are filtered here, and the page is cut from what is left.
            let rows = find.limit(VIEW_FILTER_WINDOW).all(self.db.conn()).await?;
            let shown: Vec<LogRecord> =
                rows.into_iter().map(LogRecord::from).filter(|record| view.shows(record)).collect();
            let total = shown.len() as u64;
            let start = usize::try_from(paging.offset()).unwrap_or(usize::MAX);
            let size = usize::try_from(paging.page_size()).unwrap_or(usize::MAX);
            let page = shown.into_iter().skip(start).take(size).collect();
            return Ok(paging.page_of(total, page));
        }
        let total = find.clone().count(self.db.conn()).await?;
        let rows = find.offset(paging.offset()).limit(paging.page_size()).all(self.db.conn()).await?;
        Ok(paging.page_of(total, rows.into_iter().map(LogRecord::from).collect()))
    }

    /// The log files, newest first: the one being written, then those set aside, most recent
    /// first. Only regular files with a log file's name count; anything else in the directory,
    /// links included, is not a log file.
    pub async fn files(&self) -> Result<Vec<LogFile>> {
        let entries = match self.fs.read_dir(&self.dir).await {
            Ok(entries) => entries,
            // Nothing has been logged yet.
            Err(error) if error.io_kind() == Some(std::io::ErrorKind::NotFound) => return Ok(Vec::new()),
            Err(error) => return Err(error.into()),
        };
        let mut files = Vec::new();
        for entry in entries {
            let Some(name) = entry.file_name.to_str() else { continue };
            let Some(index) = file_index(name) else { continue };
            // Asked about the entry itself: a link put in the file's place is not followed.
            let Ok(metadata) = self.fs.symlink_metadata(&entry.path).await else { continue };
            if !metadata.is_file() {
                continue;
            }
            let modified = metadata.modified().map(DateTime::<Utc>::from).unwrap_or(DateTime::UNIX_EPOCH);
            files.push((index, LogFile { name: name.to_string(), size: metadata.len(), modified }));
        }
        files.sort_by_key(|(index, _)| *index);
        Ok(files.into_iter().map(|(_, file)| file).collect())
    }

    /// The contents of a log file. `name` must be the name of one of the files [`Logs::files`]
    /// lists, exactly as listed; a path, or the name of anything else, is not found.
    pub async fn read_file(&self, name: &str) -> Result<String> {
        let not_found = || Error::not_found(format!("log file {name:?}"));
        // The name is only ever compared with names read from the directory. It is used to
        // open a file once it equals one of them, so it cannot lead anywhere else.
        if !self.files().await?.iter().any(|file| file.name == name) {
            return Err(not_found());
        }
        match self.fs.read(&self.dir.join(name)).await {
            Ok(bytes) => Ok(String::from_utf8_lossy(&bytes).into_owned()),
            // Set aside or removed between the listing and the read.
            Err(error) if error.io_kind() == Some(std::io::ErrorKind::NotFound) => Err(not_found()),
            Err(error) => Err(error.into()),
        }
    }

    /// Deletes the log files that were set aside; the one being written stays. Returns how
    /// many were deleted.
    pub async fn delete_files(&self) -> Result<usize> {
        let mut deleted = 0;
        for file in self.files().await? {
            if file.name == FILE_NAME {
                continue;
            }
            match self.fs.remove_file(&self.dir.join(&file.name)).await {
                Ok(()) => deleted += 1,
                Err(error) if error.io_kind() == Some(std::io::ErrorKind::NotFound) => {}
                Err(error) => return Err(error.into()),
            }
        }
        self.events.publish("logFile", Action::Sync, None, &Value::Null);
        tracing::info!(deleted, "log files were deleted");
        Ok(deleted)
    }

    /// Deletes every database record, including those captured but not yet written. The log
    /// files are not touched. Returns how many records were removed.
    pub async fn clear(&self) -> Result<u64> {
        self.flush().await;
        let removed = log::Entity::delete_many().exec(self.db.conn()).await?.rows_affected;
        self.events.publish("log", Action::Sync, None, &Value::Null);
        tracing::info!(removed, "log records in the database were cleared");
        Ok(removed)
    }

    /// Deletes database records older than `before`. Returns how many were removed.
    pub async fn trim(&self, before: DateTime<Utc>) -> Result<u64> {
        let removed = log::Entity::delete_many()
            .filter(log::Column::Time.lt(before))
            .exec(self.db.conn())
            .await?
            .rows_affected;
        if removed > 0 {
            self.events.publish("log", Action::Sync, None, &Value::Null);
        }
        Ok(removed)
    }

    /// Deletes database records older than the configured retention. Returns how many were
    /// removed.
    pub async fn trim_expired(&self) -> Result<u64> {
        let days = self.settings.get::<LogSettings>().database_retention_days.max(1);
        self.trim(mediarr_db::now() - TimeDelta::days(i64::from(days))).await
    }
}

pub const DELETE_LOG_FILES: &str = "DeleteLogFiles";

/// The command that deletes the log files set aside.
#[derive(Debug)]
pub struct DeleteLogFilesCommand(pub Logs);

#[async_trait::async_trait]
impl CommandHandler for DeleteLogFilesCommand {
    fn name(&self) -> &'static str {
        DELETE_LOG_FILES
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(
        &self,
        _ctx: &CommandContext,
        _body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let deleted = self.0.delete_files().await.map_err(|error| error.to_string())?;
        Ok(Some(match deleted {
            1 => "1 log file deleted".to_string(),
            n => format!("{n} log files deleted"),
        }))
    }
}

/// The command that deletes database records older than the configured retention; meant to
/// be scheduled, and available by hand.
#[derive(Debug)]
pub struct TrimLogsCommand(pub Logs);

#[async_trait::async_trait]
impl CommandHandler for TrimLogsCommand {
    fn name(&self) -> &'static str {
        TRIM_LOGS
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(
        &self,
        _ctx: &CommandContext,
        _body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let removed = self.0.trim_expired().await.map_err(|error| error.to_string())?;
        Ok(Some(match removed {
            0 => "No records removed".to_string(),
            1 => "1 record removed".to_string(),
            n => format!("{n} records removed"),
        }))
    }
}
