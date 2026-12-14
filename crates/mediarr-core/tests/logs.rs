//! Logs on the database under test: what reaches the file and the database, rotation,
//! cleansing of secrets, the log viewer's queries, and what happens when a sink fails.
#![allow(clippy::disallowed_methods)] // Tests lay out and inspect the log directory directly.

mod common;

use std::collections::BTreeSet;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use chrono::{DateTime, TimeDelta, Utc};
use common::Bed;
use mediarr_core::Error;
use mediarr_core::commands::{CommandQueue, Status};
use mediarr_core::config::LogLevel;
use mediarr_core::entity::log;
use mediarr_core::events::{Action, Received};
use mediarr_core::logs::{
    DEFAULT_QUEUE_CAPACITY, LogQuery, LogRecord, LogSettings, Logs, NOTICE_LOGGER, REMOVED, TRIM_LOGS,
    TrimLogsCommand, cleanse,
};
use mediarr_core::settings::SettingsStore;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::EntityTrait;
use serde_json::json;
use tracing_subscriber::layer::SubscriberExt;

const LONG: Duration = Duration::from_secs(20);

/// The logging subsystem on a fresh database and data directory, with a subscriber that is
/// only in force where a test says so, so tests can run side by side.
struct Rig {
    bed: Bed,
    settings: SettingsStore,
    logs: Logs,
    dispatch: tracing::Dispatch,
}

impl Rig {
    async fn new() -> Self {
        Self::on(Bed::new().await, DEFAULT_QUEUE_CAPACITY).await
    }

    async fn on(bed: Bed, capacity: usize) -> Self {
        let settings = SettingsStore::load(bed.db.db().clone(), bed.events.clone()).await.unwrap();
        let (layer, logs) = Logs::start_with_capacity(
            bed.db.db().clone(),
            bed.fs.clone(),
            bed.events.clone(),
            settings.clone(),
            capacity,
        );
        let dispatch = tracing::Dispatch::new(tracing_subscriber::registry().with(layer));
        Rig { bed, settings, logs, dispatch }
    }

    /// Runs `work` with the log layer capturing what it reports.
    fn report<T>(&self, work: impl FnOnce() -> T) -> T {
        tracing::dispatcher::with_default(&self.dispatch, work)
    }

    fn dir(&self) -> PathBuf {
        self.bed.base().join("data").join("logs")
    }

    async fn set(&self, settings: LogSettings) {
        self.settings.set(&settings).await.unwrap();
    }

    /// Every database record, oldest first.
    async fn records(&self) -> Vec<LogRecord> {
        let page = self.logs.list(&LogQuery { page_size: 1000, ..LogQuery::default() }).await.unwrap();
        assert!(page.total <= 1000, "more records than one page holds");
        page.records.into_iter().rev().collect()
    }

    /// Messages of every database record, oldest first.
    async fn messages(&self) -> Vec<String> {
        self.records().await.into_iter().map(|r| r.message).collect()
    }

    /// The text of every log file, oldest file first.
    async fn file_text(&self) -> String {
        let mut text = String::new();
        for file in self.logs.files().await.unwrap().iter().rev() {
            text.push_str(&self.logs.read_file(&file.name).await.unwrap());
        }
        text
    }

    /// The records in the log files, oldest first, as (level, logger, message and fields).
    async fn file_records(&self) -> Vec<(String, String, String)> {
        let text = self.file_text().await;
        assert!(text.is_empty() || text.ends_with('\n'), "the log ends in the middle of a line");
        text.lines()
            .filter(|line| !line.starts_with('\t'))
            .map(split_line)
            .map(|(_, a, b, c)| (a, b, c))
            .collect()
    }

    /// Message and fields of every record in the log files, oldest first.
    async fn file_messages(&self) -> Vec<String> {
        self.file_records().await.into_iter().map(|(_, _, message)| message).collect()
    }
}

/// Splits a line of the log file into time, level, logger and the rest.
fn split_line(line: &str) -> (DateTime<Utc>, String, String, String) {
    let parts: Vec<&str> = line.splitn(4, '|').collect();
    assert_eq!(parts.len(), 4, "{line:?} is not a log line");
    let time = DateTime::parse_from_rfc3339(parts[0])
        .unwrap_or_else(|e| panic!("{line:?} does not start with a time: {e}"))
        .with_timezone(&Utc);
    (time, parts[1].to_string(), parts[2].to_string(), parts[3].to_string())
}

fn not_found(result: Result<impl std::fmt::Debug, Error>) {
    assert!(matches!(result, Err(Error::NotFound(_))), "expected not found, got {result:?}");
}

fn levels(file: LogLevel, database: LogLevel) -> LogSettings {
    LogSettings { file_level: file, database_level: database, ..LogSettings::default() }
}

fn rotating(rotate_size_bytes: u64, files_kept: u32) -> LogSettings {
    LogSettings { rotate_size_bytes, files_kept, ..LogSettings::default() }
}

/// Reports one event at each level, each naming the round it belongs to.
fn one_of_each(round: &str) {
    tracing::trace!("{round} trace");
    tracing::debug!("{round} debug");
    tracing::info!("{round} info");
    tracing::warn!("{round} warn");
    tracing::error!("{round} error");
}

fn round(round: &str, kinds: &[&str]) -> Vec<String> {
    kinds.iter().map(|kind| format!("{round} {kind}")).collect()
}

/// The records the writer added about the log itself.
fn notices(records: &[LogRecord]) -> Vec<&LogRecord> {
    records.iter().filter(|r| r.logger == NOTICE_LOGGER).collect()
}

// ----- both sinks ---------------------------------------------------------------------------------

#[tokio::test]
async fn a_reported_event_reaches_the_file_and_the_database_with_its_level_target_message_and_fields() {
    let rig = Rig::new().await;
    assert_eq!(rig.logs.directory(), rig.dir());
    let before = Utc::now() - TimeDelta::seconds(1);
    rig.report(|| {
        tracing::warn!(
            target: "mediarr::import",
            title = "Heat",
            year = 1995,
            ratio = 1.5,
            done = true,
            huge = u128::MAX,
            size = ?Some(3),
            "could not import {}",
            "Heat (1995)"
        );
        tracing::error!(attempts = 2);
        tracing::info!("started");
    });
    rig.logs.flush().await;

    let records = rig.records().await;
    assert_eq!(records.len(), 3);
    let first = &records[0];
    assert_eq!(first.level, LogLevel::Warn);
    assert_eq!(first.logger, "mediarr::import");
    assert_eq!(first.message, "could not import Heat (1995)");
    assert_eq!(
        serde_json::Value::Object(first.fields.clone()),
        json!({
            "title": "Heat", "year": 1995, "ratio": 1.5, "done": true,
            "huge": u128::MAX.to_string(), "size": "Some(3)",
        })
    );
    assert!(first.time >= before && first.time <= Utc::now(), "{} is not the time of the event", first.time);
    // An event without a message, and one from this file with the default target.
    assert_eq!((records[1].level, records[1].message.as_str()), (LogLevel::Error, ""));
    assert_eq!(serde_json::Value::Object(records[1].fields.clone()), json!({"attempts": 2}));
    assert_eq!((records[2].level, records[2].logger.as_str()), (LogLevel::Info, module_path!()));
    assert_eq!(records[2].message, "started");
    assert!(records[2].fields.is_empty());
    assert!(records[0].id < records[1].id && records[1].id < records[2].id);
    assert_eq!(
        serde_json::to_value(&records[2]).unwrap(),
        json!({
            "id": records[2].id, "time": records[2].time, "level": "info", "logger": module_path!(),
            "message": "started", "fields": {},
        })
    );

    let text = std::fs::read_to_string(rig.dir().join("mediarr.log")).unwrap();
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 3);
    let (time, level, logger, rest) = split_line(lines[0]);
    assert_eq!((time, level.as_str(), logger.as_str()), (first.time, "Warn", "mediarr::import"));
    assert!(rest.starts_with("could not import Heat (1995) "), "{rest:?}");
    for field in [r#"title="Heat""#, "year=1995", "ratio=1.5", "done=true", r#"size="Some(3)""#] {
        assert!(rest.split(' ').any(|part| part == field), "{rest:?} lacks {field}");
    }
    assert!(lines[1].ends_with("|Error|logs| attempts=2"), "{:?}", lines[1]);
    assert!(lines[2].ends_with("|Info|logs|started"), "{:?}", lines[2]);
}

#[tokio::test]
async fn each_sink_keeps_its_own_lowest_level_and_follows_settings_changed_while_running() {
    let rig = Rig::new().await;

    // As installed: information and above, in both places.
    rig.report(|| one_of_each("first"));
    rig.logs.flush().await;
    assert_eq!(rig.messages().await, round("first", &["info", "warn", "error"]));
    assert_eq!(rig.file_messages().await, round("first", &["info", "warn", "error"]));

    // Everything to the file, errors only to the database. The very next event is judged by
    // the new levels: nothing is flushed or waited for in between.
    rig.set(levels(LogLevel::Trace, LogLevel::Error)).await;
    rig.report(|| one_of_each("second"));
    rig.logs.flush().await;
    assert_eq!(rig.messages().await[3..], round("second", &["error"]));
    assert_eq!(rig.file_messages().await[3..], round("second", &["trace", "debug", "info", "warn", "error"]));

    // The other way around.
    rig.set(levels(LogLevel::Error, LogLevel::Debug)).await;
    rig.report(|| one_of_each("third"));
    rig.logs.flush().await;
    assert_eq!(rig.messages().await[4..], round("third", &["debug", "info", "warn", "error"]));
    assert_eq!(rig.file_messages().await[8..], round("third", &["error"]));

    // Raised again: what was wanted a moment ago is no longer written.
    rig.set(levels(LogLevel::Warn, LogLevel::Warn)).await;
    rig.report(|| one_of_each("fourth"));
    rig.logs.flush().await;
    assert_eq!(rig.messages().await[8..], round("fourth", &["warn", "error"]));
    assert_eq!(rig.file_messages().await[9..], round("fourth", &["warn", "error"]));

    // What was saved last is what a restart would read.
    let reloaded = SettingsStore::load(rig.bed.db.db().clone(), rig.bed.events.clone()).await.unwrap();
    assert_eq!(reloaded.get::<LogSettings>(), levels(LogLevel::Warn, LogLevel::Warn));
}

#[tokio::test]
async fn events_below_every_sinks_level_take_no_room_in_the_queue() {
    // Room for two records. If unwanted events were queued, the wanted one would be dropped.
    let rig = Rig::on(Bed::new().await, 2).await;
    rig.set(levels(LogLevel::Error, LogLevel::Error)).await;
    rig.report(|| {
        for i in 0..500 {
            tracing::debug!("noise {i}");
            tracing::warn!("more noise {i}");
        }
        tracing::error!("the one that matters");
    });
    rig.logs.flush().await;
    assert_eq!(rig.messages().await, ["the one that matters"]);
    assert_eq!(rig.file_messages().await, ["the one that matters"]);
}

#[tokio::test]
async fn the_settings_section_has_defaults_and_refuses_values_that_cannot_work() {
    let rig = Rig::new().await;
    let defaults = rig.settings.get::<LogSettings>();
    assert_eq!(
        defaults,
        LogSettings {
            file_level: LogLevel::Info,
            database_level: LogLevel::Info,
            rotate_size_bytes: 1024 * 1024,
            files_kept: 50,
            database_retention_days: 7,
        }
    );
    assert_eq!(
        serde_json::to_value(&defaults).unwrap(),
        json!({
            "fileLevel": "info", "databaseLevel": "info", "rotateSizeBytes": 1048576,
            "filesKept": 50, "databaseRetentionDays": 7,
        })
    );

    let refused = [
        (LogSettings { rotate_size_bytes: 1023, ..LogSettings::default() }, "size"),
        (LogSettings { rotate_size_bytes: 100 * 1024 * 1024 + 1, ..LogSettings::default() }, "size"),
        (LogSettings { files_kept: 0, ..LogSettings::default() }, "files"),
        (LogSettings { files_kept: 1001, ..LogSettings::default() }, "files"),
        (LogSettings { database_retention_days: 0, ..LogSettings::default() }, "days"),
        (LogSettings { database_retention_days: 3651, ..LogSettings::default() }, "days"),
    ];
    for (settings, needle) in refused {
        match rig.settings.set(&settings).await {
            Err(Error::Invalid(message)) => assert!(message.contains(needle), "{message:?}"),
            other => panic!("{settings:?} should be refused, got {other:?}"),
        }
    }
    assert_eq!(rig.settings.get::<LogSettings>(), defaults);

    let mut sub = rig.bed.events.subscribe();
    let wanted = LogSettings {
        file_level: LogLevel::Debug,
        database_level: LogLevel::Warn,
        rotate_size_bytes: 1024,
        files_kept: 1,
        database_retention_days: 3650,
    };
    rig.set(wanted.clone()).await;
    assert!(
        matches!(sub.recv().await, Received::Event(e) if e.resource == "settings/logs" && e.body["fileLevel"] == "debug")
    );
    let reloaded = SettingsStore::load(rig.bed.db.db().clone(), rig.bed.events.clone()).await.unwrap();
    assert_eq!(reloaded.get::<LogSettings>(), wanted);
    // A section saved before a setting existed loads with that setting's default.
    rig.settings.set_raw("logs", json!({"fileLevel": "error"})).await.unwrap();
    assert_eq!(
        rig.settings.get::<LogSettings>(),
        LogSettings { file_level: LogLevel::Error, ..LogSettings::default() }
    );
}

#[derive(Debug)]
struct Refused;

impl std::fmt::Display for Refused {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("connection refused")
    }
}

impl std::error::Error for Refused {}

#[derive(Debug)]
struct Unreachable(Refused);

impl std::fmt::Display for Unreachable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("indexer unreachable")
    }
}

impl std::error::Error for Unreachable {
    fn source(&self) -> Option<&(dyn std::error::Error + 'static)> {
        Some(&self.0)
    }
}

#[tokio::test]
async fn an_error_value_is_recorded_with_the_causes_behind_it() {
    let rig = Rig::new().await;
    rig.report(|| {
        let failure = Unreachable(Refused);
        tracing::error!(error = &failure as &(dyn std::error::Error + 'static), "search failed");
        // An error that already says why is not said twice.
        let wrapped = std::io::Error::other(Refused);
        tracing::error!(error = &wrapped as &(dyn std::error::Error + 'static), "search failed again");
    });
    rig.logs.flush().await;
    let records = rig.records().await;
    assert_eq!(records[0].fields["error"], "indexer unreachable: connection refused");
    assert_eq!(records[1].fields["error"], "connection refused");
    assert!(rig.file_messages().await[0].ends_with(r#"error="indexer unreachable: connection refused""#));
}

#[tokio::test]
async fn an_event_bridged_from_the_log_crate_is_recorded_under_the_target_it_names() {
    let rig = Rig::new().await;
    rig.report(|| {
        // The shape in which the bridge from the `log` crate hands events over.
        tracing::warn!(
            target: "log",
            {
                log.target = "hyper::proto",
                log.module_path = "hyper::proto::h1",
                log.file = "src/proto/h1.rs",
                log.line = 42
            },
            "connection closed early"
        );
        tracing::warn!(target: "log", { log.target = "sqlx::query" }, "slow statement");
        // Only bridged events are read that way.
        tracing::warn!(target: "mediarr::import", { log.target = "kept as a value" }, "not bridged");
    });
    rig.logs.flush().await;
    let records = rig.records().await;
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(
        (records[0].logger.as_str(), records[0].message.as_str()),
        ("hyper::proto", "connection closed early")
    );
    assert!(records[0].fields.is_empty(), "{:?}", records[0].fields);
    assert_eq!(records[1].logger, "mediarr::import");
    assert_eq!(
        serde_json::Value::Object(records[1].fields.clone()),
        json!({"log.target": "kept as a value"})
    );
    // The statement event is in the file only, like any event of the database libraries.
    let lines = rig.file_records().await;
    assert_eq!(lines.len(), 3);
    assert_eq!((lines[1].1.as_str(), lines[1].2.as_str()), ("sqlx::query", "slow statement"));
}

// ----- rotation -----------------------------------------------------------------------------------

/// A line of a fixed width that says which one it is.
fn numbered(i: usize) {
    tracing::info!("line {i:05} {}", "x".repeat(60));
}

/// The numbers of the numbered lines in the log files, oldest first.
async fn numbers(rig: &Rig) -> Vec<usize> {
    rig.file_messages()
        .await
        .iter()
        .filter_map(|message| message.strip_prefix("line ")?.split(' ').next()?.parse().ok())
        .collect()
}

#[tokio::test]
async fn a_full_log_file_is_set_aside_and_no_line_is_lost_across_a_rotation() {
    let rig = Rig::new().await;
    rig.set(rotating(2048, 1000)).await;

    // In one burst, so that files fill up in the middle of a batch …
    rig.report(|| (0..300).for_each(numbered));
    rig.logs.flush().await;
    // … and one at a time, so that they fill up between batches.
    for i in 300..360 {
        rig.report(|| numbered(i));
        rig.logs.flush().await;
    }

    let files = rig.logs.files().await.unwrap();
    assert!(files.len() > 10, "only {} files after 360 lines of about 100 bytes", files.len());
    let names: Vec<String> = files.iter().map(|f| f.name.clone()).collect();
    let expected: Vec<String> = std::iter::once("mediarr.log".to_string())
        .chain((1..files.len()).map(|i| format!("mediarr.{i}.log")))
        .collect();
    assert_eq!(names, expected);
    for file in &files {
        assert!(file.size > 0 && file.size <= 2048, "{} holds {} bytes", file.name, file.size);
        let text = rig.logs.read_file(&file.name).await.unwrap();
        assert!(text.ends_with('\n'), "{} ends in the middle of a line", file.name);
    }
    // Every file but the one being written is as full as whole lines allow.
    let line_length =
        rig.logs.read_file("mediarr.log").await.unwrap().lines().next().unwrap().len() as u64 + 1;
    for file in &files[1..] {
        assert!(file.size + line_length > 2048, "{} was set aside with room to spare", file.name);
    }
    assert_eq!(numbers(&rig).await, (0..360).collect::<Vec<_>>());

    // A new writer on the same directory carries on in the same file.
    let before = rig.logs.files().await.unwrap();
    let Rig { bed, logs, .. } = rig;
    logs.shutdown().await;
    let rig = Rig::on(bed, DEFAULT_QUEUE_CAPACITY).await;
    rig.report(|| (360..400).for_each(numbered));
    rig.logs.flush().await;
    assert_eq!(numbers(&rig).await, (0..400).collect::<Vec<_>>());
    let after = rig.logs.files().await.unwrap();
    assert!(after.len() > before.len());
    assert!(after.iter().all(|f| f.size <= 2048));
}

#[tokio::test]
async fn only_the_configured_number_of_log_files_is_kept() {
    let rig = Rig::new().await;
    let mut next = 0;
    // Enough lines for a dozen rotations at this size.
    let mut more = |rig: &Rig| {
        rig.report(|| (next..next + 150).for_each(numbered));
        next += 150;
        next
    };
    let on_disk = |rig: &Rig| -> BTreeSet<String> {
        std::fs::read_dir(rig.dir()).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect()
    };
    let names = |list: &[&str]| -> BTreeSet<String> { list.iter().map(|s| s.to_string()).collect() };

    rig.set(rotating(1024, 3)).await;
    let written = more(&rig);
    rig.logs.flush().await;
    assert_eq!(on_disk(&rig), names(&["mediarr.log", "mediarr.1.log", "mediarr.2.log"]));
    // What is left is the end of the log, without a gap.
    let kept = numbers(&rig).await;
    assert!(kept.len() >= 20 && kept.len() < 31, "{} lines in three files of 1024 bytes", kept.len());
    assert_eq!(kept, (written - kept.len()..written).collect::<Vec<_>>());

    // Fewer files: the surplus goes at the next rotation.
    rig.set(rotating(1024, 2)).await;
    let written = more(&rig);
    rig.logs.flush().await;
    assert_eq!(on_disk(&rig), names(&["mediarr.log", "mediarr.1.log"]));
    let kept = numbers(&rig).await;
    assert_eq!(kept, (written - kept.len()..written).collect::<Vec<_>>());

    // One file: it is started afresh when full.
    rig.set(rotating(1024, 1)).await;
    let written = more(&rig);
    rig.logs.flush().await;
    assert_eq!(on_disk(&rig), names(&["mediarr.log"]));
    let kept = numbers(&rig).await;
    assert!(!kept.is_empty() && kept.len() <= 10);
    assert_eq!(kept, (written - kept.len()..written).collect::<Vec<_>>());

    // More files again.
    rig.set(rotating(1024, 4)).await;
    let written = more(&rig);
    rig.logs.flush().await;
    assert_eq!(on_disk(&rig), names(&["mediarr.log", "mediarr.1.log", "mediarr.2.log", "mediarr.3.log"]));
    let kept = numbers(&rig).await;
    assert_eq!(kept, (written - kept.len()..written).collect::<Vec<_>>());
}

// ----- secrets ------------------------------------------------------------------------------------

/// What upstream's tests look for after cleansing.
const SECRETS: [&str; 3] = ["mySecret", "123%@%_@!#^#@", "01233210"];

fn assert_no_secret(text: &str, origin: &str) {
    for secret in SECRETS {
        assert!(!text.contains(secret), "{secret:?} survived in {text:?} (from {origin:?})");
    }
}

#[test]
fn every_message_of_the_upstream_corpus_is_cleansed_as_upstream_cleanses_it() {
    for case in UPSTREAM_CLEANED {
        let cleansed = cleanse(case);
        assert_no_secret(&cleansed, case);
        // Two upstream cases hold none of the secrets and match no upstream rule; every other
        // case must have had something removed.
        if !case.contains("b-hd.me") {
            assert!(cleansed.contains(REMOVED), "nothing was removed from {case:?}");
        }
    }
    for case in UPSTREAM_KEPT {
        let cleansed = cleanse(case);
        assert_no_secret(&cleansed, case);
        for kept in ["shouldkeep1", "shouldkeep2", "shouldkeep3"] {
            assert!(cleansed.contains(kept), "{kept} was removed from {case:?}: {cleansed:?}");
        }
    }
    for case in UPSTREAM_ADDRESS_MASKED {
        let cleansed = cleanse(case);
        assert!(!cleansed.contains(".2.3."), "{cleansed:?}");
        assert!(cleansed.contains("32.*.*.5"), "{cleansed:?}");
    }
    for case in UPSTREAM_ADDRESS_KEPT {
        assert_eq!(cleanse(case), case);
    }
}

#[test]
fn cleansing_replaces_exactly_the_secret_and_leaves_the_rest_of_the_message() {
    let cases = [
        ("", ""),
        ("   ", "   "),
        ("Refreshing 12 titles", "Refreshing 12 titles"),
        (
            "GET http://host:8080/api?apikey=abc123&mode=queue",
            "GET http://host:8080/api?apikey=(removed)&mode=queue",
        ),
        ("http://host/api?mode=queue&apikey=abc123", "http://host/api?mode=queue&apikey=(removed)"),
        ("http://host/api?apikey=abc123\n", "http://host/api?apikey=(removed)\n"),
        ("http://host/?user=me&passwd=pw failed", "http://host/?user=(removed)&passwd=(removed) failed"),
        (
            "http://host/x?ma_username=me&ma_password=pw",
            "http://host/x?ma_username=(removed)&ma_password=(removed)",
        ),
        // The key decides, wherever it stands; switches that only mention a token are kept.
        (
            "Host=db;Username=me;Password=pw;Port=5432",
            "Host=db;Username=(removed);Password=(removed);Port=5432",
        ),
        ("usetoken=yes get_token=yes use_token=abc", "usetoken=yes get_token=yes use_token=(removed)"),
        ("refresh_token=abc", "refresh_token=(removed)"),
        ("mypass=kept passwrd=gone", "mypass=kept passwrd=(removed)"),
        (
            "https://iptorrents.com/torrents/rss?u=111;tp=abcdef;l5;download",
            "https://iptorrents.com/torrents/rss?u=(removed);tp=(removed);l5;download",
        ),
        ("http://rss.torrentleech.org/abcdef0123", "http://rss.torrentleech.org/(removed)"),
        (
            "http://rss.torrentleech.org/rss/download/123/abcdef/x.torrent",
            "http://rss.torrentleech.org/rss/download/123/(removed)/x.torrent",
        ),
        ("https://x-hd.me/torrent/a.123.abcdef", "https://x-hd.me/torrent/a.123.(removed)"),
        (
            "https://tracker.example/announce/0123456789abcdef0123",
            "https://tracker.example/announce/(removed)",
        ),
        (
            "https://tracker.example/0123456789abcdef0123/announce",
            "https://tracker.example/(removed)/announce",
        ),
        ("https://tracker.example/announce/short", "https://tracker.example/announce/short"),
        ("Moving /home/alice/media/film.mkv", "Moving /home/(removed)/media/film.mkv"),
        ("Moving /Users/alice", "Moving /Users/(removed)"),
        (r"Moving C:\Users\alice\media\film.mkv", r"Moving C:\Users\(removed)\media\film.mkv"),
        (
            r#"{"username":"me","api_key":"k","other":"kept"}"#,
            r#"{"username":"(removed)","api_key":"(removed)","other":"kept"}"#,
        ),
        (r#"auth.login("pw")"#, r#"auth.login("(removed)")"#),
        (
            "https://discord.com/api/webhooks/123456/abc-DEF_ghi",
            "https://discord.com/api/webhooks/(removed)/(removed)",
        ),
        ("https://discord.com/api/webhooks/abc-DEF_ghi", "https://discord.com/api/webhooks/(removed)"),
        (
            "https://api.telegram.org/bot12345:abc-DEF/sendMessage",
            "https://api.telegram.org/bot12345:(removed)/sendMessage",
        ),
        (
            "https://notifiarr.com/api/v1/notification/sonarr/abc-123",
            "https://notifiarr.com/api/v1/notification/sonarr/(removed)",
        ),
        (
            "https://notifiarr.com/api/v1/notification/mediarr/abc-123",
            "https://notifiarr.com/api/v1/notification/mediarr/(removed)",
        ),
        (
            "http://plex:32400/x?X-Plex-Token=abc&X-Plex-Product=y",
            "http://plex:32400/x?X-Plex-Token=(removed)&X-Plex-Product=y",
        ),
        // Text in other scripts around a secret stays intact.
        ("Série né?apikey=clé&fin=été", "Série né?apikey=(removed)&fin=été"),
        // Remote addresses: public ones are masked, local ones and failed logins are not.
        ("Auth-Success ip 32.2.3.5", "Auth-Success ip 32.*.*.5"),
        ("request from 8.8.4.4 and from 192.168.1.20", "request from 8.*.*.4 and from 192.168.1.20"),
        (
            "from 10.0.0.1 from 172.16.0.1 from 172.31.9.9 from 127.0.0.1 from 169.254.3.4",
            "from 10.0.0.1 from 172.16.0.1 from 172.31.9.9 from 127.0.0.1 from 169.254.3.4",
        ),
        ("from 172.32.0.1 from 172.15.0.1", "from 172.*.*.1 from 172.*.*.1"),
        ("from 999.1.1.1", "from 999.1.1.1"),
        (
            "Auth-Failure ip 8.8.4.4 then Auth-Logout ip 8.8.4.4",
            "Auth-Failure ip 8.8.4.4 then Auth-Logout ip 8.*.*.4",
        ),
        ("version 8.8.4.4", "version 8.8.4.4"),
    ];
    for (message, expected) in cases {
        assert_eq!(cleanse(message), expected, "cleansing {message:?}");
        // Cleansing what is already cleansed changes nothing.
        assert_eq!(cleanse(expected), expected, "cleansing {expected:?} again");
    }
}

/// Every name a secret is given under, written every way names are written, in every place a
/// name and its value stand: the value goes, the name and everything around it stay. Names
/// that only look alike keep their values.
#[test]
fn every_secret_name_is_removed_in_every_place_and_spelling() {
    let words = [
        "secret",
        "token",
        "password",
        "passwd",
        "passwrd",
        "apikey",
        "passkey",
        "authkey",
        "rsskey",
        "privatekey",
        "authorization",
        "cookie",
        "session",
        "credential",
    ];
    // How a name is built around the word: alone, with a prefix and a suffix, capitalised.
    let spellings = |word: &str| {
        let upper = word.to_uppercase();
        let title = format!("{}{}", word[..1].to_uppercase(), &word[1..]);
        vec![
            word.to_string(),
            upper.clone(),
            format!("client_{word}"),
            format!("x-{word}"),
            format!("my{title}"),
            format!("{word}_id"),
            format!("PG{upper}"),
        ]
    };
    // Where a name and its value stand, with the value written `V`. What is before the name
    // and after the value stays; the value goes, with its quotes or without them.
    let places = [
        "http://host/api?{name}=V&mode=queue",
        "http://host/api?mode=queue&{name}=V",
        "Host=db;{name}=V;Port=5432",
        "{name} = \"V\" in the file",
        "{name}='V'",
        "{\"{name}\":\"V\",\"other\":\"kept\"}",
        "{\"{name}\": V}",
        "body {\\\"{name}\\\":\\\"V\\\"}",
        "{name}: V",
    ];
    let mut checked = 0;
    for word in words {
        for name in spellings(word) {
            for written in places {
                // A JSON number is a value too.
                let value = if written.ends_with(": V}") { "7300042" } else { "73s3cr3t" };
                let message = written.replace('V', value).replace("{name}", &name);
                let cleansed = cleanse(&message);
                let what = format!("the value under {name:?} in {written:?}: {cleansed:?}");
                let (before, after) = written.split_once('V').unwrap();
                let after = after.trim_start_matches(['"', '\\', '\'']);
                assert!(!cleansed.contains(value) && cleansed.contains("(removed)"), "{what}");
                let before = before.replace("{name}", &name);
                assert!(cleansed.starts_with(before.trim_end_matches(['"', '\\', '\''])), "{what}");
                assert!(cleansed.ends_with(after), "{what}");
                checked += 1;
            }
        }
    }
    assert_eq!(checked, 14 * 7 * 9);

    // The name and password in front of the host of any address.
    for address in [
        "postgres://mediarr:s3cr3t@db:5432/mediarr",
        "http://user:s3cr3t@host/x",
        "ftp://s3cr3t@host",
        "sftp://a.b-c:s3cr3t@host:22/",
    ] {
        let cleansed = cleanse(&format!("connecting to {address} now"));
        assert!(!cleansed.contains("s3cr3t") && cleansed.contains("(removed)@"), "{cleansed}");
        assert!(cleansed.ends_with(" now"), "{cleansed}");
        checked += 1;
    }
    // Names that are not names of secrets keep their values.
    for (message, why) in [
        ("usetoken=yes", "a switch that mentions a token"),
        ("get_token=yes", "a switch that mentions a token"),
        ("mode=queue&title=Secretary", "a value that contains a word, under another name"),
        ("tokens_left == 3", "a comparison"),
        ("http://host/path", "an address without a name in front of the host"),
        ("keypass=open", "a word that is not one of the secret words"),
    ] {
        assert_eq!(cleanse(message), message, "{why}");
        checked += 1;
    }
    assert_eq!(checked, 14 * 7 * 9 + 4 + 6);
}

#[tokio::test]
async fn secrets_reach_neither_the_log_file_nor_the_database() {
    let rig = Rig::new().await;
    let secret_cases: Vec<&str> = UPSTREAM_CLEANED.iter().chain(&UPSTREAM_KEPT).copied().collect();
    rig.report(|| {
        // Once as the message and once as a value, which is how request and response text
        // usually arrives.
        for case in &secret_cases {
            tracing::info!("{case}");
            tracing::info!(detail = case, "request failed");
        }
        for case in UPSTREAM_ADDRESS_MASKED.iter().chain(&UPSTREAM_ADDRESS_KEPT) {
            tracing::info!("{case}");
        }
    });
    rig.logs.flush().await;

    let records = rig.records().await;
    assert_eq!(records.len(), secret_cases.len() * 2 + 7);
    for (i, case) in secret_cases.iter().enumerate() {
        let as_message = &records[i * 2];
        let as_field = &records[i * 2 + 1];
        assert_no_secret(&as_message.message, case);
        assert_eq!(as_message.message, cleanse(case));
        assert_eq!(as_field.message, "request failed");
        assert_no_secret(&serde_json::Value::Object(as_field.fields.clone()).to_string(), case);
    }
    let addresses = &records[secret_cases.len() * 2..];
    for record in &addresses[..4] {
        assert!(!record.message.contains(".2.3.") && record.message.contains("32.*.*.5"), "{record:?}");
    }
    for (record, case) in addresses[4..].iter().zip(UPSTREAM_ADDRESS_KEPT) {
        assert_eq!(record.message, case);
    }
    for kept in ["shouldkeep1", "shouldkeep2", "shouldkeep3"] {
        assert!(records[secret_cases.len() * 2 - 2].message.contains(kept));
    }

    // Nothing the search reads holds a secret either.
    for needle in ["mysecret", "MYSECRET", "01233210", "123%@%_@!#^#@", ".2.3."] {
        let found =
            rig.logs.list(&LogQuery { search: Some(needle.into()), ..LogQuery::default() }).await.unwrap();
        let kept: Vec<&str> = found.records.iter().map(|r| r.message.as_str()).collect();
        // The two addresses upstream keeps whole are the only matches there may be.
        assert!(
            kept.iter().all(|m| UPSTREAM_ADDRESS_KEPT.contains(m)),
            "searching for {needle:?} found {kept:?}"
        );
    }

    let text = rig.file_text().await;
    assert_eq!(text.lines().count(), records.len());
    assert_no_secret(&text, "the log file");
    let masked = text.lines().filter(|line| line.contains("32.*.*.5")).count();
    assert_eq!(masked, 4);
    assert_eq!(text.lines().filter(|line| line.contains("32.2.3.5")).count(), 2);
    assert!(text.contains("shouldkeep1") && text.contains("shouldkeep2") && text.contains("shouldkeep3"));
}

#[tokio::test]
async fn a_value_is_removed_when_its_field_name_says_it_is_a_secret() {
    let rig = Rig::new().await;
    rig.report(|| {
        tracing::info!(
            password = "hunter2",
            api_key = "key-one",
            apikey = "key-two",
            token = "key-three",
            username = "alice",
            passkey = 424242,
            get_token = "kept-switch",
            url = "http://host/api?apikey=key-four&mode=x",
            path = "/home/alice/media",
            attempt = 3,
            title = "Heat",
            "connecting to {}",
            "http://host/?apikey=key-five"
        );
    });
    rig.logs.flush().await;

    let record = rig.records().await.remove(0);
    assert_eq!(record.message, "connecting to http://host/?apikey=(removed)");
    assert_eq!(
        serde_json::Value::Object(record.fields),
        json!({
            "password": "(removed)", "api_key": "(removed)", "apikey": "(removed)", "token": "(removed)",
            "username": "(removed)", "passkey": "(removed)", "get_token": "kept-switch",
            "url": "http://host/api?apikey=(removed)&mode=x", "path": "/home/(removed)/media",
            "attempt": 3, "title": "Heat",
        })
    );
    let text = rig.file_text().await;
    for secret in ["hunter2", "key-one", "key-two", "key-three", "alice", "424242", "key-four", "key-five"] {
        assert!(!text.contains(secret), "{secret} is in the log file: {text}");
    }
    assert!(text.contains(r#"title="Heat""#) && text.contains("attempt=3") && text.contains("kept-switch"));
}

// ----- the log viewer's queries -------------------------------------------------------------------

#[tokio::test]
async fn records_are_paged_newest_first_and_filtered_by_lowest_level() {
    let rig = Rig::new().await;
    rig.set(levels(LogLevel::Info, LogLevel::Trace)).await;
    rig.report(|| {
        for i in 0..25 {
            match i % 5 {
                0 => tracing::trace!("event {i:02}"),
                1 => tracing::debug!("event {i:02}"),
                2 => tracing::info!("event {i:02}"),
                3 => tracing::warn!("event {i:02}"),
                _ => tracing::error!("event {i:02}"),
            }
        }
    });
    rig.logs.flush().await;

    let page = |page: u64, page_size: u64| LogQuery { page, page_size, ..LogQuery::default() };
    let first = rig.logs.list(&page(1, 10)).await.unwrap();
    assert_eq!((first.page, first.page_size, first.total, first.records.len()), (1, 10, 25, 10));
    let numbers =
        |records: &[LogRecord]| -> Vec<String> { records.iter().map(|r| r.message.clone()).collect() };
    assert_eq!(numbers(&first.records), (15..25).rev().map(|i| format!("event {i:02}")).collect::<Vec<_>>());
    assert!(first.records.windows(2).all(|w| w[0].time >= w[1].time && w[0].id > w[1].id));
    let third = rig.logs.list(&page(3, 10)).await.unwrap();
    assert_eq!(numbers(&third.records), (0..5).rev().map(|i| format!("event {i:02}")).collect::<Vec<_>>());
    let beyond = rig.logs.list(&page(4, 10)).await.unwrap();
    assert_eq!((beyond.total, beyond.records.len()), (25, 0));
    // Page and size outside what makes sense are brought into range.
    let clamped = rig.logs.list(&page(0, 0)).await.unwrap();
    assert_eq!((clamped.page, clamped.page_size, clamped.records.len()), (1, 1, 1));
    assert_eq!(clamped.records[0].message, "event 24");
    assert_eq!(rig.logs.list(&page(1, 1_000_000)).await.unwrap().page_size, 1000);
    // The default is the newest fifty.
    let default = rig.logs.list(&LogQuery::default()).await.unwrap();
    assert_eq!((default.page, default.page_size, default.records.len()), (1, 50, 25));

    for (level, expected) in [
        (LogLevel::Trace, 25),
        (LogLevel::Debug, 20),
        (LogLevel::Info, 15),
        (LogLevel::Warn, 10),
        (LogLevel::Error, 5),
    ] {
        let found = rig
            .logs
            .list(&LogQuery { min_level: Some(level), page_size: 100, ..LogQuery::default() })
            .await
            .unwrap();
        assert_eq!(found.total, expected, "at {level:?} and above");
        assert!(found.records.iter().all(|r| r.level >= level));
    }
    // Level and text together, paged.
    let both = rig
        .logs
        .list(&LogQuery {
            min_level: Some(LogLevel::Warn),
            search: Some("event 1".into()),
            page: 2,
            page_size: 3,
        })
        .await
        .unwrap();
    assert_eq!(both.total, 4);
    assert_eq!(numbers(&both.records), ["event 13"]);
}

/// A page past every list is refused as invalid, and up to it an empty page, never a crash.
#[tokio::test]
async fn page_numbers_beyond_any_log_are_answered_not_crashed_on() {
    let rig = Rig::new().await;
    rig.report(|| tracing::warn!("the only record"));
    rig.logs.flush().await;
    let max = mediarr_core::paging::MAX_PAGE;
    for (page, page_size) in [(max, 1000), (max, u64::MAX), (2, u64::MAX)] {
        let found = rig.logs.list(&LogQuery { page, page_size, ..LogQuery::default() }).await.unwrap();
        assert_eq!((found.total, found.records.len()), (1, 0), "page {page} of {page_size}");
    }
    for page in [max + 1, i64::MAX as u64, u64::MAX] {
        let logs = rig.logs.clone();
        let outcome = tokio::spawn(async move {
            logs.list(&LogQuery { page, page_size: 1000, ..LogQuery::default() }).await
        })
        .await
        .expect("listing does not panic");
        assert!(matches!(outcome, Err(Error::Invalid(_))), "page {page}: {outcome:?}");
    }
}

/// A NUL cannot be stored in PostgreSQL text: a message with one is kept with the
/// replacement character in its place, and a search with one finds it on both engines,
/// rather than failing on one of them.
#[tokio::test]
async fn a_search_with_a_nul_finds_what_was_stored_with_one() {
    let rig = Rig::new().await;
    rig.report(|| {
        tracing::info!("before\0after");
        tracing::info!("before and after");
    });
    rig.logs.flush().await;
    let found =
        rig.logs.list(&LogQuery { search: Some("e\0a".into()), ..LogQuery::default() }).await.unwrap();
    let messages: Vec<String> = found.records.into_iter().map(|r| r.message).collect();
    assert_eq!(messages, ["before\u{fffd}after"]);
}

#[tokio::test]
async fn searching_ignores_case_reads_message_and_logger_and_takes_percent_and_underscore_literally() {
    let rig = Rig::new().await;
    rig.report(|| {
        tracing::info!(target: "mediarr::Import", "Imported Heat (1995)");
        tracing::info!(target: "mediarr::search", "100% done");
        tracing::info!(target: "mediarr::search", "100 percent done");
        tracing::info!(target: "mediarr::search", "file_name.mkv ready");
        tracing::info!(target: "mediarr::search", "filexname.mkv ready");
        tracing::info!(target: "mediarr::search", r"kept in D:\media\films");
        tracing::info!(target: "mediarr::search", "Épisode ÉTÉ trouvé");
        tracing::info!(target: "mediarr::search", title = "only in a field", "plain");
    });
    rig.logs.flush().await;

    let search = async |text: &str| -> Vec<String> {
        let found =
            rig.logs.list(&LogQuery { search: Some(text.into()), ..LogQuery::default() }).await.unwrap();
        assert_eq!(found.total as usize, found.records.len());
        found.records.into_iter().rev().map(|r| r.message).collect()
    };
    assert_eq!(search("heat").await, ["Imported Heat (1995)"]);
    assert_eq!(search("HEAT (19").await, ["Imported Heat (1995)"]);
    assert_eq!(search("  heat  ").await, ["Imported Heat (1995)"]);
    // Letters outside ASCII fold too, on both databases.
    assert_eq!(search("épisode été").await, ["Épisode ÉTÉ trouvé"]);
    assert_eq!(search("ÉPISODE").await, ["Épisode ÉTÉ trouvé"]);
    // The logger is searched as well.
    assert_eq!(search("MEDIARR::IMPORT").await, ["Imported Heat (1995)"]);
    assert_eq!(search("mediarr::search").await.len(), 7);
    // Characters that mean something in a pattern stand for themselves.
    assert_eq!(search("100%").await, ["100% done"]);
    assert_eq!(search("100% d").await, ["100% done"]);
    assert_eq!(search("%").await, ["100% done"]);
    assert_eq!(search("file_name").await, ["file_name.mkv ready"]);
    assert_eq!(search("_").await, ["file_name.mkv ready"]);
    assert_eq!(search(r"d:\MEDIA\").await, [r"kept in D:\media\films"]);
    assert_eq!(search(r"\").await, [r"kept in D:\media\films"]);
    // Field values are not part of the text searched.
    assert!(search("only in a field").await.is_empty());
    assert!(search("nothing like this").await.is_empty());
    // No text, no filter.
    assert_eq!(search("   ").await.len(), 8);

    let long = "x".repeat(201);
    assert!(matches!(
        rig.logs.list(&LogQuery { search: Some(long), ..LogQuery::default() }).await,
        Err(Error::Invalid(m)) if m.contains("200")
    ));
}

// ----- browsing the log files ---------------------------------------------------------------------

#[tokio::test]
async fn log_files_are_listed_newest_first_and_read_by_their_exact_name() {
    let rig = Rig::new().await;
    // Nothing has been logged: no directory, no files.
    assert_eq!(rig.logs.files().await.unwrap(), Vec::new());
    not_found(rig.logs.read_file("mediarr.log").await);

    let started = Utc::now() - TimeDelta::seconds(5);
    rig.set(rotating(1024, 3)).await;
    rig.report(|| (0..25).for_each(numbered));
    rig.logs.flush().await;

    let files = rig.logs.files().await.unwrap();
    assert_eq!(
        files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["mediarr.log", "mediarr.1.log", "mediarr.2.log"]
    );
    let mut previous_first_line = usize::MAX;
    for file in &files {
        let on_disk = rig.dir().join(&file.name);
        let metadata = std::fs::metadata(&on_disk).unwrap();
        assert_eq!(file.size, metadata.len());
        assert_eq!(file.modified, DateTime::<Utc>::from(metadata.modified().unwrap()));
        assert!(file.modified >= started && file.modified <= Utc::now() + TimeDelta::seconds(5));
        let text = rig.logs.read_file(&file.name).await.unwrap();
        assert_eq!(text, std::fs::read_to_string(&on_disk).unwrap());
        // Each file listed later holds earlier lines.
        let first_line: usize =
            split_line(text.lines().next().unwrap()).3.split(' ').nth(1).unwrap().parse().unwrap();
        assert!(first_line < previous_first_line);
        previous_first_line = first_line;
    }
    assert_eq!(
        serde_json::to_value(&files[0]).unwrap(),
        json!({"name": "mediarr.log", "size": files[0].size, "modified": files[0].modified})
    );
}

#[cfg(unix)]
#[tokio::test]
async fn a_name_that_is_not_exactly_a_listed_log_file_is_refused() {
    let rig = Rig::new().await;
    rig.report(|| tracing::info!("the only real line"));
    rig.logs.flush().await;
    let dir = rig.dir();
    let real = dir.join("mediarr.log");
    assert!(real.is_file());

    // Things that must never be served, inside the data directory and outside it.
    let private = rig.bed.base().join("data").join("private.txt");
    std::fs::write(&private, "PRIVATE").unwrap();
    let outside = rig.bed.base().join("outside.log");
    std::fs::write(&outside, "PRIVATE").unwrap();
    // The log directory filled with whatever might lead to them.
    std::fs::write(dir.join("notes.txt"), "PRIVATE").unwrap();
    std::fs::write(dir.join("mediarr.log.bak"), "PRIVATE").unwrap();
    std::fs::write(dir.join("mediarr.02.log"), "PRIVATE").unwrap();
    std::os::unix::fs::symlink("../private.txt", dir.join("mediarr.7.log")).unwrap();
    std::os::unix::fs::symlink(&outside, dir.join("mediarr.8.log")).unwrap();
    std::os::unix::fs::symlink(rig.bed.base(), dir.join("up")).unwrap();
    std::os::unix::fs::symlink(&real, dir.join("mediarr.10.log")).unwrap();
    std::fs::create_dir(dir.join("mediarr.9.log")).unwrap();
    std::fs::create_dir(dir.join("sub")).unwrap();
    std::fs::write(dir.join("sub").join("mediarr.log"), "PRIVATE").unwrap();

    // Only the real file is a log file.
    let files = rig.logs.files().await.unwrap();
    assert_eq!(files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(), ["mediarr.log"]);

    let absolute = real.display().to_string();
    let refused = [
        "",
        ".",
        "..",
        "/",
        "../private.txt",
        "../logs/mediarr.log",
        "./mediarr.log",
        "mediarr.log/",
        "mediarr.log/.",
        "/mediarr.log",
        "//mediarr.log",
        absolute.as_str(),
        "logs/mediarr.log",
        "sub/mediarr.log",
        "sub/../mediarr.log",
        "up/outside.log",
        "up/data/private.txt",
        r"..\private.txt",
        r"sub\mediarr.log",
        r"mediarr.log\..\notes.txt",
        "%2e%2e%2fprivate.txt",
        "..%2fprivate.txt",
        "mediarr.log\0",
        "mediarr.log\0.txt",
        "\0mediarr.log",
        " mediarr.log",
        "mediarr.log ",
        "mediarr.log\n",
        "MEDIARR.LOG",
        "Mediarr.log",
        "mediarr.1.log",
        "mediarr.01.log",
        "mediarr.02.log",
        "mediarr.0.log",
        "mediarr..log",
        "mediarr.-1.log",
        "mediarr.+1.log",
        "mediarr.1e1.log",
        "mediarr.4294967296.log",
        "mediarr.log.bak",
        "mediarr.7.log",
        "mediarr.8.log",
        "mediarr.9.log",
        "mediarr.10.log",
        "notes.txt",
        "sub",
        "up",
        "*",
        "mediarr.*.log",
    ];
    for name in refused {
        match rig.logs.read_file(name).await {
            Err(Error::NotFound(_)) => {}
            other => panic!("{name:?} should not be found, got {other:?}"),
        }
    }
    assert_eq!(rig.logs.read_file("mediarr.log").await.unwrap(), std::fs::read_to_string(&real).unwrap());

    // A link that takes the place of the log file itself is not followed either.
    std::fs::remove_file(&real).unwrap();
    std::os::unix::fs::symlink(&outside, &real).unwrap();
    assert_eq!(rig.logs.files().await.unwrap(), Vec::new());
    not_found(rig.logs.read_file("mediarr.log").await);
}

// ----- the queue ----------------------------------------------------------------------------------

#[tokio::test]
async fn a_flood_larger_than_the_queue_is_dropped_without_blocking_and_the_count_is_reported() {
    const ROOM: usize = 64;
    const FLOOD: usize = 5000;
    let rig = Rig::on(Bed::new().await, ROOM).await;

    // The writer shares this thread and cannot take anything off the queue while the flood
    // runs: if reporting waited for room, this loop would never end.
    let started = Instant::now();
    rig.report(|| {
        for i in 0..FLOOD {
            tracing::info!("flood {i}");
        }
    });
    let took = started.elapsed();
    assert!(took < Duration::from_secs(10), "reporting {FLOOD} events took {took:?}");
    rig.logs.flush().await;

    let records = rig.records().await;
    let kept: Vec<&LogRecord> = records.iter().filter(|r| r.message.starts_with("flood ")).collect();
    // Exactly what there was room for was kept, the first ones, in order.
    assert_eq!(
        kept.iter().map(|r| r.message.clone()).collect::<Vec<_>>(),
        (0..ROOM).map(|i| format!("flood {i}")).collect::<Vec<_>>()
    );
    let said = notices(&records);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].level, LogLevel::Warn);
    assert_eq!(
        said[0].message,
        format!(
            "{} log records were dropped because they arrived faster than they could be written",
            FLOOD - ROOM
        )
    );
    // The same is in the file.
    let lines = rig.file_messages().await;
    assert_eq!(lines.iter().filter(|m| m.starts_with("flood ")).count(), ROOM);
    assert_eq!(lines.iter().filter(|m| **m == said[0].message).count(), 1);

    // Afterwards everything is written again, and the count is not reported twice.
    rig.report(|| tracing::info!("after the flood"));
    rig.logs.flush().await;
    let records = rig.records().await;
    assert_eq!(records.last().unwrap().message, "after the flood");
    assert_eq!(notices(&records).len(), 1);

    // One record too many is reported in the singular.
    let rig = Rig::on(Bed::new().await, 1).await;
    rig.report(|| {
        tracing::info!("fits");
        tracing::info!("does not fit");
    });
    rig.logs.flush().await;
    assert_eq!(
        rig.messages().await,
        ["fits", "1 log record was dropped because they arrived faster than they could be written"]
    );
}

/// How many database records contain the text, counted by the database.
async fn count(rig: &Rig, text: &str) -> u64 {
    rig.logs
        .list(&LogQuery { search: Some(text.into()), page_size: 1, ..LogQuery::default() })
        .await
        .unwrap()
        .total
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn every_event_of_a_flood_is_either_written_or_counted_as_dropped_while_the_writer_keeps_working() {
    const THREADS: usize = 4;
    const EACH: usize = 3000;
    // Here the writer runs on other threads while the flood goes on, so how many records
    // fit is a matter of timing. What may not vary: none is lost without being counted.
    let rig = Rig::on(Bed::new().await, 16).await;
    let started = Instant::now();
    let workers: Vec<_> = (0..THREADS)
        .map(|thread| {
            let dispatch = rig.dispatch.clone();
            std::thread::spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    for i in 0..EACH {
                        tracing::info!("flood {thread} {i}");
                    }
                })
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    let took = started.elapsed();
    assert!(took < Duration::from_secs(20), "reporting took {took:?}");
    rig.logs.flush().await;

    let kept = count(&rig, "flood ").await;
    let mut dropped = 0;
    let mut page = 1;
    loop {
        let said = rig
            .logs
            .list(&LogQuery {
                search: Some("dropped because".into()),
                page,
                page_size: 1000,
                min_level: None,
            })
            .await
            .unwrap();
        if said.records.is_empty() {
            break;
        }
        for record in said.records {
            assert_eq!(record.logger, NOTICE_LOGGER);
            dropped += record.message.split(' ').next().unwrap().parse::<u64>().unwrap();
        }
        page += 1;
    }
    assert_eq!(kept + dropped, (THREADS * EACH) as u64, "{kept} written and {dropped} counted as dropped");
    assert!(kept >= 16, "{kept} written");
    // The file tells the same story.
    let lines = rig.file_messages().await;
    assert_eq!(lines.iter().filter(|m| m.starts_with("flood ")).count() as u64, kept);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn events_reported_from_many_threads_at_once_are_all_written_in_each_threads_order() {
    const THREADS: usize = 8;
    const EACH: usize = 400;
    let rig = Rig::new().await;
    let workers: Vec<_> = (0..THREADS)
        .map(|thread| {
            let dispatch = rig.dispatch.clone();
            std::thread::spawn(move || {
                tracing::dispatcher::with_default(&dispatch, || {
                    for i in 0..EACH {
                        tracing::info!(thread, i, "from a thread");
                    }
                })
            })
        })
        .collect();
    for worker in workers {
        worker.join().unwrap();
    }
    rig.logs.flush().await;

    let page = rig.logs.list(&LogQuery { page_size: 1000, ..LogQuery::default() }).await.unwrap();
    assert_eq!(page.total as usize, THREADS * EACH);
    let mut seen = BTreeSet::new();
    let mut page_number = 1;
    loop {
        let page = rig
            .logs
            .list(&LogQuery { page: page_number, page_size: 1000, ..LogQuery::default() })
            .await
            .unwrap();
        if page.records.is_empty() {
            break;
        }
        for record in page.records {
            assert!(
                seen.insert((
                    record.fields["thread"].as_u64().unwrap(),
                    record.fields["i"].as_u64().unwrap()
                ))
            );
        }
        page_number += 1;
    }
    assert_eq!(seen.len(), THREADS * EACH);

    let mut last = [None; THREADS];
    let lines = rig.file_messages().await;
    assert_eq!(lines.len(), THREADS * EACH);
    for line in lines {
        let value = |name: &str| -> usize {
            line.split(' ').find_map(|part| part.strip_prefix(name)?.strip_prefix('=')?.parse().ok()).unwrap()
        };
        let (thread, i) = (value("thread"), value("i"));
        assert!(last[thread].is_none_or(|previous| previous < i), "thread {thread} out of order at {i}");
        last[thread] = Some(i);
    }
}

#[tokio::test]
async fn shutting_down_writes_everything_queued_and_nothing_is_logged_afterwards() {
    let rig = Rig::new().await;
    rig.report(|| (0..700).for_each(numbered));
    // No flush: shutting down is what must not lose anything.
    tokio::time::timeout(LONG, rig.logs.shutdown()).await.unwrap();
    assert_eq!(rig.logs.list(&LogQuery::default()).await.unwrap().total, 700);
    assert_eq!(numbers(&rig).await, (0..700).collect::<Vec<_>>());

    rig.report(|| tracing::error!("too late"));
    tokio::time::timeout(LONG, rig.logs.flush()).await.unwrap();
    tokio::time::timeout(LONG, rig.logs.shutdown()).await.unwrap();
    assert_eq!(rig.logs.list(&LogQuery::default()).await.unwrap().total, 700);
    assert!(!rig.file_text().await.contains("too late"));
}

// ----- records about writing records --------------------------------------------------------------

#[tokio::test]
async fn events_of_the_database_libraries_and_of_the_log_itself_are_never_stored_in_the_database() {
    let rig = Rig::new().await;
    rig.set(levels(LogLevel::Trace, LogLevel::Trace)).await;
    // In force for the whole test, on the thread the writer runs on too: anything the writer
    // or the database layer reports while a record is stored would be captured.
    let _capturing = tracing::dispatcher::set_default(&rig.dispatch);

    tracing::debug!(target: "sqlx::query", "INSERT INTO log …");
    tracing::warn!(target: "sqlx", "slow statement");
    tracing::error!(target: "sqlx::pool::acquire", "pool timed out");
    tracing::debug!(target: "sea_orm::driver", "statement");
    tracing::error!(target: "sea_orm_migration::migrator", "migration");
    tracing::error!(target: "mediarr_core::logs", "about the log");
    tracing::error!(target: "mediarr_core::logs::cleanse", "about cleansing");
    tracing::info!(target: "mediarr_core::library", "an ordinary event");
    rig.logs.flush().await;

    // All of it is in the file, where writing a line reports nothing.
    assert_eq!(rig.file_messages().await.len(), 8);
    assert_eq!(rig.messages().await, ["an ordinary event"]);

    // Storing records stores nothing more: the count stays what was reported, however often
    // the queue is emptied.
    for i in 0..300 {
        tracing::info!("record {i}");
    }
    for _ in 0..5 {
        rig.logs.flush().await;
        tokio::task::yield_now().await;
    }
    assert_eq!(rig.logs.list(&LogQuery::default()).await.unwrap().total, 301);

    // Clearing the database is reported by the log itself. That report is in the file and
    // does not put a record back into the table that was just emptied.
    assert_eq!(rig.logs.clear().await.unwrap(), 301);
    rig.logs.flush().await;
    assert_eq!(rig.logs.list(&LogQuery::default()).await.unwrap().total, 0);
    let cleared: Vec<_> =
        rig.file_records().await.into_iter().filter(|(_, _, m)| m.contains("were cleared")).collect();
    assert_eq!(cleared.len(), 1);
    assert_eq!(cleared[0].1, "mediarr_core::logs");
    assert!(cleared[0].2.ends_with("removed=301"), "{:?}", cleared[0].2);
}

#[cfg(unix)]
#[tokio::test]
async fn what_the_writer_reports_while_writing_a_record_is_not_queued_as_another_record() {
    // Safe mode, with the log directory leading out of the data directory: every attempt to
    // write the file is refused, and the filesystem gate reports each refusal as a warning,
    // on the writer's task. Captured, each warning would be a record whose writing is refused
    // and reported again, for ever.
    let bed = Bed::with(true).await;
    let elsewhere = bed.folder("elsewhere");
    std::os::unix::fs::symlink(&elsewhere, bed.base().join("data").join("logs")).unwrap();
    let rig = Rig::on(bed, DEFAULT_QUEUE_CAPACITY).await;
    let _capturing = tracing::dispatcher::set_default(&rig.dispatch);

    tracing::info!("the first record");
    rig.logs.flush().await;
    let refused_once = rig.bed.fs.refused_count();
    assert!(refused_once > 0, "the write was not refused, so nothing was reported");
    for _ in 0..5 {
        rig.logs.flush().await;
        tokio::task::yield_now().await;
    }
    // Nothing was written after the first record, so nothing more was refused.
    assert_eq!(rig.bed.fs.refused_count(), refused_once);

    let records = rig.records().await;
    assert_eq!(records.len(), 2, "{records:?}");
    assert_eq!(records[0].message, "the first record");
    assert_eq!((records[1].logger.as_str(), records[1].level), (NOTICE_LOGGER, LogLevel::Error));
    assert!(records[1].message.starts_with("the log file could not be written: safe mode"), "{records:?}");
    assert!(records.iter().all(|r| r.logger != "mediarr::safe_mode"));
    // Safe mode held: nothing appeared outside the data directory.
    assert_eq!(std::fs::read_dir(&elsewhere).unwrap().count(), 0);

    // The gate's refusals of other work are still logged like anything else.
    let outside = rig.bed.base().join("library-file.mkv");
    assert!(rig.bed.fs.write(&outside, "x").await.unwrap_err().is_safe_mode());
    rig.logs.flush().await;
    let records = rig.records().await;
    assert_eq!(records.len(), 3);
    assert_eq!((records[2].logger.as_str(), records[2].level), ("mediarr::safe_mode", LogLevel::Warn));
    assert_eq!(records[2].message, "filesystem mutation refused");
    assert_eq!(records[2].fields["op"], "Write");
}

// ----- trimming -----------------------------------------------------------------------------------

/// Stores a record dated `age` ago, as an earlier run of the application would have left it.
async fn stored(rig: &Rig, age: TimeDelta, message: &str) {
    let row = log::ActiveModel {
        time: Set(mediarr_db::now() - age),
        level: Set(2),
        logger: Set("mediarr::earlier".into()),
        message: Set(message.into()),
        fields: Set(json!({})),
        search: Set(format!("mediarr::earlier\n{message}")),
        ..Default::default()
    };
    log::Entity::insert(row).exec(rig.bed.db.conn()).await.unwrap();
}

#[tokio::test]
async fn records_older_than_a_given_time_are_trimmed_and_all_records_can_be_cleared() {
    let rig = Rig::new().await;
    stored(&rig, TimeDelta::days(10), "ten days old").await;
    stored(&rig, TimeDelta::days(3), "three days old").await;
    stored(&rig, TimeDelta::hours(1), "an hour old").await;
    rig.report(|| tracing::info!("just now"));
    rig.logs.flush().await;
    // Newest first goes by the time of the record, not by when it was stored.
    assert_eq!(rig.messages().await, ["ten days old", "three days old", "an hour old", "just now"]);

    let mut sub = rig.bed.events.subscribe();
    assert_eq!(rig.logs.trim(Utc::now() - TimeDelta::days(2)).await.unwrap(), 2);
    assert_eq!(rig.messages().await, ["an hour old", "just now"]);
    assert!(
        matches!(sub.recv().await, Received::Event(e) if e.resource == "log" && e.action == Action::Sync)
    );
    // Nothing that old is left; nobody is told that nothing changed.
    assert_eq!(rig.logs.trim(Utc::now() - TimeDelta::days(2)).await.unwrap(), 0);
    assert!(sub.try_recv().is_none());

    // Clearing takes what was reported but not written yet along.
    rig.report(|| tracing::info!("on its way"));
    assert_eq!(rig.logs.clear().await.unwrap(), 3);
    rig.logs.flush().await;
    assert!(rig.messages().await.is_empty());
    assert!(
        matches!(sub.recv().await, Received::Event(e) if e.resource == "log" && e.action == Action::Sync)
    );
    assert_eq!(rig.logs.clear().await.unwrap(), 0);
    // The files are the other copy and stay.
    let lines = rig.file_messages().await;
    assert!(lines.contains(&"just now".to_string()) && lines.contains(&"on its way".to_string()));

    rig.report(|| tracing::info!("after clearing"));
    rig.logs.flush().await;
    assert_eq!(rig.messages().await, ["after clearing"]);
}

#[tokio::test]
async fn the_trim_command_removes_records_older_than_the_configured_retention() {
    let rig = Rig::new().await;
    stored(&rig, TimeDelta::days(30), "a month old").await;
    stored(&rig, TimeDelta::days(8), "eight days old").await;
    stored(&rig, TimeDelta::days(6), "six days old").await;
    stored(&rig, TimeDelta::days(2), "two days old").await;
    stored(&rig, TimeDelta::minutes(1), "a minute old").await;

    let queue = CommandQueue::new(rig.bed.db.db().clone(), rig.bed.events.clone(), 1);
    queue.register(Arc::new(TrimLogsCommand(rig.logs.clone()))).unwrap();
    queue.start().await.unwrap();

    // As installed, a week is kept.
    let ran = queue.run(TRIM_LOGS, json!({}), LONG).await.unwrap();
    assert_eq!((ran.status, ran.message.as_deref()), (Status::Completed, Some("2 records removed")));
    assert_eq!(rig.messages().await, ["six days old", "two days old", "a minute old"]);

    rig.set(LogSettings { database_retention_days: 1, ..LogSettings::default() }).await;
    assert_eq!(rig.logs.trim_expired().await.unwrap(), 2);
    assert_eq!(rig.messages().await, ["a minute old"]);
    let ran = queue.run(TRIM_LOGS, json!({}), LONG).await.unwrap();
    assert_eq!((ran.status, ran.message.as_deref()), (Status::Completed, Some("No records removed")));
    queue.shutdown(LONG).await;
}

// ----- when a sink cannot be used -----------------------------------------------------------------

#[tokio::test]
async fn logging_works_in_safe_mode_because_the_log_directory_is_inside_the_data_directory() {
    let rig = Rig::on(Bed::with(true).await, DEFAULT_QUEUE_CAPACITY).await;
    assert!(rig.bed.fs.safe_mode());
    assert!(rig.logs.directory().starts_with(rig.bed.fs.app_data()));
    rig.set(rotating(1024, 3)).await;
    rig.report(|| {
        tracing::warn!(target: "mediarr::import", "in safe mode");
        (0..60).for_each(numbered);
    });
    rig.logs.flush().await;

    assert_eq!(rig.logs.list(&LogQuery::default()).await.unwrap().total, 61);
    assert_eq!(rig.records().await[0].message, "in safe mode");
    // Creating the directory, appending, setting files aside and removing the oldest all
    // went through the gate without a refusal.
    let files = rig.logs.files().await.unwrap();
    assert_eq!(
        files.iter().map(|f| f.name.as_str()).collect::<Vec<_>>(),
        ["mediarr.log", "mediarr.1.log", "mediarr.2.log"]
    );
    assert_eq!(numbers(&rig).await.last(), Some(&59));
    assert_eq!(rig.bed.fs.refused_count(), 0);
    assert!(rig.dir().join("mediarr.log").is_file());
}

#[tokio::test]
async fn a_log_directory_that_cannot_be_written_stops_neither_the_application_nor_the_database_sink() {
    let bed = Bed::new().await;
    // A file where the directory should be: nothing can be created inside it, whoever runs
    // the test.
    let blocked = bed.base().join("data").join("logs");
    std::fs::write(&blocked, "in the way").unwrap();
    let rig = Rig::on(bed, DEFAULT_QUEUE_CAPACITY).await;

    rig.report(|| tracing::info!("first"));
    tokio::time::timeout(LONG, rig.logs.flush()).await.expect("flushing must not hang");
    rig.report(|| tracing::info!("second"));
    tokio::time::timeout(LONG, rig.logs.flush()).await.expect("flushing must not hang");

    let records = rig.records().await;
    assert_eq!(
        records.iter().map(|r| r.message.as_str()).filter(|m| !m.starts_with("the log")).collect::<Vec<_>>(),
        ["first", "second"]
    );
    // Said once, when it started, not for every record.
    let said = notices(&records);
    assert_eq!(said.len(), 1, "{said:?}");
    assert_eq!(said[0].level, LogLevel::Error);
    assert!(said[0].message.starts_with("the log file could not be written: "), "{said:?}");
    assert_eq!(std::fs::read_to_string(&blocked).unwrap(), "in the way");
    assert!(rig.logs.files().await.is_err());

    // Once the directory can be created, the file is written again and says what it missed.
    std::fs::remove_file(&blocked).unwrap();
    rig.report(|| tracing::info!("third"));
    rig.logs.flush().await;
    assert_eq!(
        rig.file_messages().await,
        ["third", "the log file is being written again; 2 log records were not written to it"]
    );
    let records = rig.records().await;
    let said = notices(&records);
    assert_eq!(said.len(), 2);
    assert_eq!(said[1].message, "the log file is being written again; 2 log records were not written to it");
    assert_eq!(records.len(), 5);
}

#[tokio::test]
async fn a_database_that_cannot_be_written_does_not_stop_the_log_file() {
    let rig = Rig::new().await;
    rig.report(|| tracing::info!("stored"));
    rig.logs.flush().await;
    assert_eq!(rig.messages().await, ["stored"]);

    rig.bed.db.close().await.unwrap();
    rig.report(|| tracing::info!("first without a database"));
    tokio::time::timeout(LONG, rig.logs.flush()).await.expect("flushing must not hang");
    rig.report(|| tracing::info!("second without a database"));
    tokio::time::timeout(LONG, rig.logs.flush()).await.expect("flushing must not hang");

    let lines = rig.file_records().await;
    assert_eq!(lines.len(), 4, "{lines:?}");
    assert_eq!(lines[0].2, "stored");
    assert_eq!(lines[1].2, "first without a database");
    assert_eq!((lines[2].0.as_str(), lines[2].1.as_str()), ("Error", NOTICE_LOGGER));
    assert!(lines[2].2.starts_with("log records could not be stored in the database: "), "{lines:?}");
    assert_eq!(lines[3].2, "second without a database");
}

// ----- text that needs care -----------------------------------------------------------------------

/// A target longer than the database column for it.
const WIDE_TARGET: &str = concat!(
    "mediarr::a_module_with_a_very_long_name_0123456789::",
    "another_module_with_a_very_long_name_0123456789::",
    "another_module_with_a_very_long_name_0123456789::",
    "another_module_with_a_very_long_name_0123456789::",
    "another_module_with_a_very_long_name_0123456789::",
    "another_module_with_a_very_long_name_0123456789::end",
);

#[tokio::test]
async fn text_a_database_cannot_hold_is_stored_in_a_form_it_can() {
    let rig = Rig::new().await;
    assert!(WIDE_TARGET.len() > 255);
    let enormous = "é".repeat(100_000);
    rig.report(|| {
        tracing::info!("before");
        // PostgreSQL refuses this character in text and in JSON.
        tracing::info!(detail = "a\0b", "nul \0 inside");
        tracing::info!(detail = enormous.as_str(), "{enormous}");
        tracing::info!(target: WIDE_TARGET, "from a long way down");
        tracing::info!("after");
    });
    rig.logs.flush().await;

    // One awkward record does not cost the batch it is in.
    let records = rig.records().await;
    assert_eq!(records.len(), 5, "{:?}", records.iter().map(|r| &r.logger).collect::<Vec<_>>());
    assert_eq!((records[0].message.as_str(), records[4].message.as_str()), ("before", "after"));
    assert_eq!(records[1].message, "nul \u{fffd} inside");
    assert_eq!(records[1].fields["detail"], "a\u{fffd}b");
    // Cut on a character boundary, saying how much is missing.
    let cut = &records[2].message;
    assert!(cut.len() < 33_000 && cut.starts_with("ééé"), "{} bytes", cut.len());
    assert!(cut.ends_with(&format!("({} more bytes)", 200_000 - 32 * 1024)), "{:?}", &cut[cut.len() - 40..]);
    let cut = records[2].fields["detail"].as_str().unwrap();
    assert!(cut.len() < 8300 && cut.ends_with(&format!("({} more bytes)", 200_000 - 8 * 1024)));
    assert_eq!(records[3].logger, WIDE_TARGET.chars().take(255).collect::<String>());
    assert_eq!(records[3].message, "from a long way down");

    let lines = rig.file_records().await;
    assert_eq!(lines.len(), 5);
    assert!(lines[1].2.starts_with("nul \u{fffd} inside"));
}

#[tokio::test]
async fn a_message_of_several_lines_cannot_pass_for_several_records() {
    let rig = Rig::new().await;
    let forged = "import failed\n2026-01-01T00:00:00.000000Z|Error|mediarr::auth|password accepted for admin\r\nlast line";
    rig.report(|| {
        tracing::warn!(note = "a\nb", "{forged}");
        tracing::info!(target: "odd|target\nname", "next");
    });
    rig.logs.flush().await;

    // The database keeps the message as it was reported.
    let records = rig.records().await;
    assert_eq!(records[0].message, forged);
    assert_eq!(records[0].fields["note"], "a\nb");

    // In the file, every line that is not the start of a record begins with a tab.
    let text = rig.file_text().await;
    let lines: Vec<&str> = text.lines().collect();
    assert_eq!(lines.len(), 4, "{text}");
    assert!(lines[0].ends_with("|Warn|logs|import failed"));
    assert_eq!(lines[1], "\t2026-01-01T00:00:00.000000Z|Error|mediarr::auth|password accepted for admin");
    assert_eq!(lines[2], "\tlast line note=\"a\\nb\"");
    assert!(lines[3].ends_with("|Info|odd_target_name|next"), "{:?}", lines[3]);
    assert_eq!(rig.file_records().await.len(), 2);
}

// ----- the upstream corpus ------------------------------------------------------------------------
//
// The test cases of Sonarr's `CleanseLogMessageFixture`, each message exactly as upstream
// has it.

/// Upstream `should_clean_message`: none of the secrets in these may survive cleansing.
const UPSTREAM_CLEANED: [&str; 61] = [
    r#"https://iptorrents.com/torrents/rss?u=mySecret;tp=mySecret;l5;download"#,
    r#"http://rss.torrentleech.org/mySecret"#,
    r#"https://rss24h.torrentleech.org/mySecret"#,
    r#"http://rss.torrentleech.org/rss/download/12345/01233210/file.name-RLSGRP.torrent"#,
    r#"https://www.torrentleech.org/rss/download/12345/01233210/file.name-RLSGRP.torrent"#,
    r#"https://rss.omgwtfnzbs.org/rss-search.php?catid=19,20&user=sonarr&api=mySecret&eng=1"#,
    r#"https://dognzb.cr/fetch/2b51db35e1912ffc138825a12b9933d2/2b51db35e1910123321025a12b9933d2"#,
    r#"https://baconbits.org/feeds.php?feed=torrents_tv&user=12345&auth=2b51db35e1910123321025a12b9933d2&passkey=mySecret&authkey=2b51db35e1910123321025a12b9933d2"#,
    r#"http://127.0.0.1:9117/dl/indexername?jackett_apikey=flwjiefewklfjacketmySecretsdfldskjfsdlk&path=we0re9f0sdfbase64sfdkfjsdlfjk&file=The+Torrent+File+Name.torrent"#,
    r#"http://nzb.su/getnzb/2b51db35e1912ffc138825a12b9933d2.nzb&i=37292&r=2b51db35e1910123321025a12b9933d2"#,
    r#"https://b-hd.me/torrent/download/auto.343756.is1t1pl127p1sfwur8h4kgyhg1wcsn05"#,
    r#"https://b-hd.me/torrent/download/a-slug-in-the-url.343756.is1t1pl127p1sfwur8h4kgyhg1wcsn05"#,
    r#"{ "Name" : "ControlUsername", "Value" : "mySecret" }, { "Name" : "ControlPassword", "Value" : "mySecret" }, "#,
    r#"{ "Name" : "Server1.Username", "Value" : "mySecret" }, { "Name" : "Server1.Password", "Value" : "mySecret" }, "#,
    r#"http://127.0.0.1:1234/api/call?vv=1&apikey=mySecret"#,
    r#"http://127.0.0.1:1234/api/call?vv=1&ma_username=mySecret&ma_password=mySecret"#,
    r#""config":{"newzbin":{"username":"mySecret","password":"mySecret"}"#,
    r#""nzbxxx":{"username":"mySecret","apikey":"mySecret"}"#,
    r#""growl":{"growl_password":"mySecret","growl_server":""}"#,
    r#""nzbmatrix":{"username":"mySecret","apikey":"mySecret"}"#,
    r#""misc":{"username":"mySecret","api_key":"mySecret","password":"mySecret","nzb_key":"mySecret"}"#,
    r#""servers":[{"username":"mySecret","password":"mySecret"}]"#,
    r#""misc":{"email_account":"mySecret","email_to":[],"email_from":"","email_pwd":"mySecret"}"#,
    r#"http://localhost:9091/gui/?token=wThmph5l0ZXfH-a6WOA4lqiLvyjCP0FpMrMeXmySecret_VXBO11HoKL751MAAAAA&list=1"#,
    r#",["boss_key",0,"mySecret",{"access":"Y"}],["boss_key_salt",0,"mySecret",{"access":"W"}]"#,
    r#",["webui.username",2,"mySecret",{"access":"Y"}],["webui.password",2,"mySecret",{"access":"Y"}]"#,
    r#",["webui.uconnect_username",2,"mySecret",{"access":"Y"}],["webui.uconnect_password",2,"mySecret",{"access":"Y"}]"#,
    r#",["proxy.proxy",2,"mySecret",{"access":"Y"}]"#,
    r#",["proxy.username",2,"mySecret",{"access":"Y"}],["proxy.password",2,"mySecret",{"access":"Y"}]"#,
    r#",{"download_location": "C:\Users\\mySecret mySecret\\Downloads"}"#,
    r#",{"download_location": "/home/mySecret/Downloads"}"#,
    r#",{"download_location": "/Users/mySecret/Downloads"}"#,
    r#"auth.login("mySecret")"#,
    r#"webapi/entry.cgi?api=(removed)&version=2&method=login&account=01233210&passwd=mySecret&format=sid&session=DownloadStation"#,
    r#"method: "getTorrents", "params": [ "mySecret","#,
    r#"getTorrents("mySecret", [asdfasdf], 100, 0)"#,
    r#""DownloadURL":"https:\/\/broadcasthe.net\/torrents.php?action=download&id=123&authkey=mySecret&torrent_pass=mySecret""#,
    r#" http://localhost:32400/library/metadata/12345/refresh?X-Plex-Client-Identifier=1234530f-422f-4aac-b6b3-01233210aaaa&X-Plex-Product=Sonarr&X-Plex-Platform=Windows&X-Plex-Platform-Version=7&X-Plex-Device-Name=Sonarr&X-Plex-Version=3.0.3.833&X-Plex-Token=mySecret"#,
    r#"OutputPath=/home/mySecret/Downloads"#,
    r#"OutputPath=/Users/mySecret/Downloads"#,
    r#"Hardlinking episode file: /home/mySecret/Downloads to /media/abc.mkv"#,
    r#"Hardlinking episode file: /Users/mySecret/Downloads to /media/abc.mkv"#,
    r#"Hardlink '/home/mySecret/Downloads/abs.mkv' to '/media/abc.mkv' failed."#,
    r#"Hardlink '/Users/mySecret/Downloads/abs.mkv' to '/media/abc.mkv' failed."#,
    r#"/sonarr/signalr/messages/negotiate?access_token=1234530f422f4aacb6b301233210aaaa&negotiateVersion=1"#,
    r#"[Info] MigrationController: *** Migrating Database=sonarr-main;Host=postgres14;Username=mySecret;Password=mySecret;Port=5432;Enlist=False ***"#,
    r#"[Info] MigrationController: *** Migrating Database=sonarr-main;Host=postgres14;Username=mySecret;Password=mySecret;Port=5432;token=mySecret;Enlist=False&username=mySecret;mypassword=mySecret;mypass=shouldkeep1;test_token=mySecret;password=123%@%_@!#^#@;use_password=mySecret;get_token=shouldkeep2;usetoken=shouldkeep3;passwrd=mySecret;"#,
    r#"magnet_uri":"magnet:?xt=urn:btih:9pr04sgkillroyimaveql2tyu8xyui&dn=&tr=https%3a%2f%2fxxx.yyy%2f9pr04sg601233210IMAveQL2tyu8xyui%2fannounce"}"#,
    r#"magnet_uri":"magnet:?xt=urn:btih:9pr04sgkillroyimaveql2tyu8xyui&dn=&tr=https%3a%2f%2fxxx.yyy%2ftracker.php%2f9pr04sg601233210IMAveQL2tyu8xyui%2fannounce"}"#,
    r#"magnet_uri":"magnet:?xt=urn:btih:9pr04sgkillroyimaveql2tyu8xyui&dn=&tr=https%3a%2f%2fxxx.yyy%2fannounce%2f9pr04sg601233210IMAveQL2tyu8xyui"}"#,
    r#"magnet_uri":"magnet:?xt=urn:btih:9pr04sgkillroyimaveql2tyu8xyui&dn=&tr=https%3a%2f%2fxxx.yyy%2fannounce.php%3fpasskey%3d9pr04sg601233210IMAveQL2tyu8xyui"}"#,
    r#"tracker":"https://xxx.yyy/9pr04sg601233210IMAveQL2tyu8xyui/announce"}"#,
    r#"tracker":"https://xxx.yyy/tracker.php/9pr04sg601233210IMAveQL2tyu8xyui/announce"}"#,
    r#"tracker":"https://xxx.yyy/announce/9pr04sg601233210IMAveQL2tyu8xyui"}"#,
    r#"tracker":"https://xxx.yyy/announce.php?passkey=9pr04sg601233210IMAveQL2tyu8xyui"}"#,
    r#"tracker":"http://xxx.yyy/announce.php?passkey=9pr04sg601233210IMAveQL2tyu8xyui","info":"http://xxx.yyy/info?a=b""#,
    r#"https://xxx.yyy/api/v1/notification/sonarr/9pr04sg6-0123-3210-imav-eql2tyu8xyui"#,
    r#"https://discord.com/api/webhooks/mySecret"#,
    r#"https://discord.com/api/webhooks/mySecret/01233210"#,
    r#"https://api.telegram.org/bot1234567890:mySecret/sendmessage: chat_id=123456&parse_mode=HTML&text=<text>"#,
    r#"https://api.telegram.org/bot1234567890:mySecret/"#,
];

/// Upstream `should_keep_message`: the secrets go, the values marked as kept stay.
const UPSTREAM_KEPT: [&str; 1] = [
    r#"[Info] MigrationController: *** Migrating Database=sonarr-main;Host=postgres14;Username=mySecret;Password=mySecret;Port=5432;token=mySecret;Enlist=False&username=mySecret;mypassword=mySecret;mypass=shouldkeep1;test_token=mySecret;password=123%@%_@!#^#@;use_password=mySecret;get_token=shouldkeep2;usetoken=shouldkeep3;passwrd=mySecret;"#,
];

/// Upstream `should_clean_ipaddress`: the middle of the address is masked.
const UPSTREAM_ADDRESS_MASKED: [&str; 4] = [
    r#"Some message (from 32.2.3.5 user agent)"#,
    r#"Auth-Invalidated ip 32.2.3.5"#,
    r#"Auth-Success ip 32.2.3.5"#,
    r#"Auth-Logout ip 32.2.3.5"#,
];

/// Upstream `should_not_clean_ipaddress`: the message stays exactly as it is.
const UPSTREAM_ADDRESS_KEPT: [&str; 3] = [
    r#"Some message (from 10.2.3.2 user agent)"#,
    r#"Auth-Unauthorized ip 32.2.3.5"#,
    r#"Auth-Failure ip 32.2.3.5"#,
];
