//! One process per data directory and per database, and the safe-mode mark as a property of
//! the data: it follows the database to another data directory and into backups, and only the
//! user's own `lift-safe-mode` command takes it away. On the database under test.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs, start the program and open local sockets.

mod program;

use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::time::Duration;

use clap::Parser;
use mediarr_core::backups::BackupKind;
use mediarr_core::config::Overrides;
use mediarr_db::{Backend, DbConfig};
use mediarr_server::{Cli, StartError, lift_safe_mode, media_modules};
use mediarr_testkit::TestDb;
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const GRACE: Duration = Duration::from_secs(5);

/// A folder for one test, under its real name (temporary folders may be reached through a link).
struct Place {
    _dir: tempfile::TempDir,
    root: PathBuf,
    /// On PostgreSQL, the test's schema, which lives as long as this.
    database: Option<TestDb>,
}

impl Place {
    async fn new() -> Self {
        let dir = mediarr_testkit::scratch();
        let root = std::fs::canonicalize(dir.path()).unwrap();
        let database = match mediarr_testkit::backend_under_test() {
            Backend::Sqlite => None,
            Backend::Postgres => Some(TestDb::empty().await),
        };
        Self { _dir: dir, root, database }
    }

    fn folder(&self, name: &str) -> PathBuf {
        let path = self.root.join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    /// Options for a data directory here, on the test's database: on SQLite the file in the
    /// data directory, unless `sqlite` names another.
    fn overrides(&self, data: &Path, sqlite: Option<PathBuf>) -> Overrides {
        let mut overrides = Overrides { data_dir: Some(data.to_path_buf()), ..Default::default() };
        match &self.database {
            None => overrides.sqlite_path = sqlite,
            Some(database) => {
                let DbConfig::Postgres { url, schema } = database.config().clone() else {
                    panic!("the PostgreSQL test database has a PostgreSQL configuration")
                };
                overrides.postgres_url = Some(url);
                overrides.postgres_schema = schema;
            }
        }
        overrides
    }
}

fn mark(data: &Path) {
    std::fs::create_dir_all(data).unwrap();
    std::fs::write(data.join(mediarr_server::SAFE_MODE_MARKER), b"").unwrap();
}

#[track_caller]
fn refused_for_safe_mode(opened: Result<mediarr_core::Core, StartError>) -> String {
    match opened {
        Err(StartError::Core(mediarr_core::Error::SafeModeRequired(message))) => message,
        Err(other) => panic!("expected a refusal because the data is marked, got {other}"),
        Ok(core) => {
            let safe = core.fs().safe_mode();
            panic!("marked data was opened (safe mode {safe})")
        }
    }
}

#[track_caller]
fn refused_as_running(opened: Result<impl std::fmt::Debug, StartError>) -> String {
    match opened {
        Err(StartError::Core(mediarr_core::Error::AlreadyRunning(message))) => message,
        other => panic!("expected a refusal because another process has the data, got {other:?}"),
    }
}

/// Port of audit C's start-up probe. Data imported into a marked data directory is reached
/// from another, unmarked one: through the same database (on SQLite, `--sqlite-path` into the
/// marked directory; on PostgreSQL the same URL and schema). It is not opened outside safe
/// mode, nothing outside is written, and nothing in the database changes.
#[tokio::test]
async fn marked_data_is_not_opened_outside_safe_mode_from_another_data_directory() {
    let place = Place::new().await;
    let (marked, other, library) =
        (place.root.join("marked"), place.folder("other"), place.folder("library"));
    mark(&marked);
    let film = library.join("film.mkv");
    std::fs::write(&film, b"original").unwrap();

    // The marked directory, opened as itself: safe mode, as the mark says, and the database
    // takes the mark too.
    let first = place.overrides(&marked, None);
    let core = mediarr_server::open(&first, media_modules()).await.unwrap();
    assert!(core.fs().safe_mode() && core.config().safe_mode);
    let tag = core.tags().create("imported").await.unwrap();
    assert!(core.db().safe_mode_marked().await.unwrap());
    let migrations = core.db().applied_migrations().await.unwrap();
    core.shutdown(GRACE).await;

    let second = place.overrides(&other, Some(marked.join("mediarr.db")));
    let message = refused_for_safe_mode(mediarr_server::open(&second, media_modules()).await);
    assert!(message.contains("safe mode") && message.contains("Nothing was changed"), "{message}");
    assert!(message.contains("lift-safe-mode"), "{message}");
    assert_eq!(std::fs::read(&film).unwrap(), b"original");

    // In safe mode the same data opens, unchanged.
    let core = mediarr_server::open(&Overrides { safe_mode: Some(true), ..first.clone() }, media_modules())
        .await
        .unwrap();
    assert_eq!(core.tags().get(tag.id).await.unwrap().label, "imported");
    assert_eq!(core.db().applied_migrations().await.unwrap(), migrations);
    core.shutdown(GRACE).await;

    // On SQLite the database file carries the mark by itself, too: a copy of it, put where
    // nothing marks the folder, is refused all the same.
    if place.database.is_none() {
        let elsewhere = place.folder("elsewhere");
        std::fs::copy(marked.join("mediarr.db"), elsewhere.join("copy.db")).unwrap();
        let before = std::fs::read(elsewhere.join("copy.db")).unwrap();
        let third = place.overrides(&place.folder("third"), Some(elsewhere.join("copy.db")));
        let message = refused_for_safe_mode(mediarr_server::open(&third, media_modules()).await);
        assert!(message.contains("carries the safe-mode mark"), "{message}");
        assert_eq!(
            std::fs::read(elsewhere.join("copy.db")).unwrap(),
            before,
            "the refused database was changed"
        );
    }
}

/// A backup made from a marked instance carries the mark: restored into an instance that was
/// never marked, that instance from then on refuses to start outside safe mode. Through the
/// real backup and restore code.
#[tokio::test]
async fn a_backup_of_marked_data_carries_the_mark_into_the_instance_it_is_restored_into() {
    let marked_place = Place::new().await;
    let marked = marked_place.root.join("marked");
    mark(&marked);
    let core = mediarr_server::open(&marked_place.overrides(&marked, None), media_modules()).await.unwrap();
    core.tags().create("imported").await.unwrap();
    let made = core.backups().create(BackupKind::Manual).await.unwrap();
    let (_, mut archive) = core.backups().open(made.id).await.unwrap();
    let mut bytes = Vec::new();
    archive.read_to_end(&mut bytes).await.unwrap();
    core.shutdown(GRACE).await;

    let place = Place::new().await;
    let data = place.root.join("data");
    let overrides = place.overrides(&data, None);
    let core = mediarr_server::open(&overrides, media_modules()).await.unwrap();
    assert!(!core.fs().safe_mode() && !core.db().safe_mode_marked().await.unwrap());
    let copied = core.backups().import("from-the-marked-one.zip", &bytes[..]).await.unwrap();
    core.backups().restore(copied.id).await.unwrap();
    core.shutdown(GRACE).await;

    for attempt in 0..2 {
        let message = refused_for_safe_mode(mediarr_server::open(&overrides, media_modules()).await);
        assert!(message.contains("carries the safe-mode mark"), "attempt {attempt}: {message}");
    }
    assert!(
        !data.join(mediarr_server::SAFE_MODE_MARKER).exists(),
        "the data directory itself was never marked"
    );
    let core = mediarr_server::open(&Overrides { safe_mode: Some(true), ..overrides }, media_modules())
        .await
        .unwrap();
    assert!(core.fs().safe_mode());
    assert_eq!(core.tags().list().await.unwrap()[0].label, "imported");
    core.shutdown(GRACE).await;
}

/// The one way out of safe mode: the `lift-safe-mode` command, on a stopped application. It
/// refuses while the application runs, and then takes the mark off the data directory and the
/// database both.
#[tokio::test]
async fn only_the_lift_command_on_a_stopped_application_takes_the_mark_away() {
    let place = Place::new().await;
    let data = place.root.join("data");
    mark(&data);
    let overrides = place.overrides(&data, None);
    let core = mediarr_server::open(&overrides, media_modules()).await.unwrap();
    assert!(core.fs().safe_mode());

    let message = refused_as_running(lift_safe_mode(&overrides).await);
    assert!(message.contains("stop it first"), "{message}");
    assert!(data.join(mediarr_server::SAFE_MODE_MARKER).exists());
    assert!(core.db().safe_mode_marked().await.unwrap());
    core.shutdown(GRACE).await;

    // Removing the file by hand does not turn safe mode off: the database still says so.
    std::fs::remove_file(data.join(mediarr_server::SAFE_MODE_MARKER)).unwrap();
    refused_for_safe_mode(mediarr_server::open(&overrides, media_modules()).await);
    mark(&data);

    let lifted = lift_safe_mode(&overrides).await.unwrap();
    assert_eq!((lifted.data_dir, lifted.database, lifted.beside_database), (true, true, false), "{lifted:?}");
    let core = mediarr_server::open(&overrides, media_modules()).await.unwrap();
    assert!(!core.fs().safe_mode() && !core.config().safe_mode);
    assert!(!core.db().safe_mode_marked().await.unwrap());
    core.shutdown(GRACE).await;
    // Lifting what is not marked changes nothing and says so.
    let again = lift_safe_mode(&overrides).await.unwrap();
    assert_eq!((again.data_dir, again.database, again.beside_database), (false, false, false));
}

/// The command must be asked for in so many words, and nothing but the program's `main` can
/// reach it: not the API, not the application.
#[test]
fn lifting_safe_mode_needs_its_flag_and_is_reachable_from_main_alone() {
    assert!(Cli::try_parse_from(["mediarr", "lift-safe-mode"]).is_err());
    let asked =
        Cli::try_parse_from(["mediarr", "--data-dir", "/srv/m", "lift-safe-mode", "--real-data-may-change"])
            .unwrap();
    assert!(matches!(asked.command, Some(mediarr_server::cli::Command::LiftSafeMode(_))));

    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            rust_sources(&src, &mut sources);
        }
    }
    let mut calls: Vec<(String, String)> = Vec::new();
    for path in &sources {
        let text = std::fs::read_to_string(path).unwrap();
        let shown = path.strip_prefix(crates).unwrap().display().to_string();
        for (needle, name) in
            [("lift_safe_mode_mark(", "lift_safe_mode_mark"), ("lift_safe_mode(", "lift_safe_mode")]
        {
            for (at, _) in text.match_indices(needle) {
                // The definitions themselves, and the longer name inside the shorter one.
                let before = &text[..at];
                if before.ends_with("fn ")
                    || (name == "lift_safe_mode" && text[at..].starts_with("lift_safe_mode_mark"))
                {
                    continue;
                }
                calls.push((shown.clone(), name.to_string()));
            }
        }
    }
    calls.sort();
    assert_eq!(
        calls,
        [
            ("mediarr-server/src/lib.rs".to_string(), "lift_safe_mode_mark".to_string()),
            ("mediarr-server/src/lib.rs".to_string(), "lift_safe_mode_mark".to_string()),
            ("mediarr-server/src/lib.rs".to_string(), "lift_safe_mode_mark".to_string()),
            ("mediarr-server/src/main.rs".to_string(), "lift_safe_mode".to_string()),
        ],
        "who calls the functions that lift safe mode"
    );
}

fn rust_sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            into.push(path);
        }
    }
}

/// A second process on the same data directory, or on the same database from another data
/// directory, stops before it changes anything: it does not apply the restore the first one
/// has waiting, and the first one goes on working on its data.
#[tokio::test]
async fn a_second_process_on_the_same_data_stops_before_changing_anything() {
    let place = Place::new().await;
    let data = place.root.join("data");
    let overrides = place.overrides(&data, None);
    let first = mediarr_server::open(&overrides, media_modules()).await.unwrap();
    let tag = first.tags().create("before").await.unwrap();
    let made = first.backups().create(BackupKind::Manual).await.unwrap();
    first.tags().create("after").await.unwrap();
    let outcome = first.backups().restore(made.id).await.unwrap();
    let migrations = first.db().applied_migrations().await.unwrap();

    let message = refused_as_running(mediarr_server::open(&overrides, media_modules()).await.map(drop));
    assert!(message.contains("in use by another Mediarr process"), "{message}");
    let elsewhere = place.overrides(&place.folder("elsewhere"), Some(data.join("mediarr.db")));
    let message = refused_as_running(mediarr_server::open(&elsewhere, media_modules()).await.map(drop));
    assert!(message.contains("in use by another Mediarr process"), "{message}");

    // The first is untouched: on SQLite its restore is still waiting for its next start.
    assert_eq!(first.backups().pending_restore().await.unwrap().is_some(), outcome.pending);
    assert_eq!(first.db().applied_migrations().await.unwrap(), migrations);
    assert_eq!(first.tags().get(tag.id).await.unwrap().label, "before");
    // On SQLite it goes on working until its next start. On PostgreSQL the restore was applied
    // at once, and the first takes no change until it is restarted.
    let still = first.tags().create("still-working").await;
    if outcome.pending {
        still.unwrap();
    } else {
        let refused = still.unwrap_err().to_string();
        assert!(refused.contains("until Mediarr is restarted"), "{refused}");
    }
    first.shutdown(GRACE).await;

    // Once the first has stopped, the next one starts, with the restored data either way.
    let next = mediarr_server::open(&overrides, media_modules()).await.unwrap();
    let labels: Vec<String> = next.tags().list().await.unwrap().into_iter().map(|t| t.label).collect();
    assert_eq!(labels, ["before"]);
    next.shutdown(GRACE).await;
}

/// A port that is free now.
fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// Whether the program answers on `port`, asked as a browser on this machine would.
async fn answers(port: u16) -> bool {
    let Ok(mut stream) = tokio::net::TcpStream::connect(("127.0.0.1", port)).await else { return false };
    let request = format!("GET /api/v1/ping HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n");
    if stream.write_all(request.as_bytes()).await.is_err() {
        return false;
    }
    let mut reply = Vec::new();
    let _ = tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut reply)).await;
    reply.starts_with(b"HTTP/1.1 200")
}

/// The program with the options of `overrides` as environment variables, nothing else from
/// this environment, on `port`.
fn program(overrides: &Overrides, port: u16) -> tokio::process::Command {
    let mut command = tokio::process::Command::from(program::program());
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MEDIARR_") && name != mediarr_db::CONNECT_LOG {
            command.env_remove(name);
        }
    }
    command.env("MEDIARR_PORT", port.to_string()).env("MEDIARR_LOG_LEVEL", "warn");
    let data = overrides.data_dir.as_ref().unwrap();
    command.env("MEDIARR_DATA_DIR", data);
    if let Some(url) = &overrides.postgres_url {
        command.env("MEDIARR_POSTGRES_URL", url);
    }
    if let Some(schema) = &overrides.postgres_schema {
        command.env("MEDIARR_POSTGRES_SCHEMA", schema);
    }
    command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::piped()).kill_on_drop(true);
    command
}

/// Audit B's two-process scenario, with the real program. A second one on the same data
/// directory stops with a clear message before it has done anything, and the first keeps
/// answering. A second one on the first one's port stops before it creates its data
/// directory: the socket comes before everything else.
#[tokio::test]
async fn a_second_program_on_the_same_data_or_port_stops_and_the_first_keeps_answering() {
    let place = Place::new().await;
    let data = place.root.join("data");
    let overrides = place.overrides(&data, None);
    let port = free_port();
    let mut first = program(&overrides, port).spawn().unwrap();
    let mut waited = 0;
    while !answers(port).await {
        assert!(waited < 600, "the first program did not answer within a minute");
        if let Some(status) = first.try_wait().unwrap() {
            let mut said = String::new();
            first.stderr.take().unwrap().read_to_string(&mut said).await.unwrap();
            panic!("the first program ended with {status}: {said}");
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
        waited += 1;
    }

    let second = program(&overrides, free_port()).output();
    let second = tokio::time::timeout(Duration::from_secs(60), second).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&second.stderr);
    assert!(!second.status.success(), "the second program ran: {said}");
    assert!(said.contains("in use by another Mediarr process"), "{said}");
    assert!(answers(port).await, "the first program stopped answering");

    let fresh = place.root.join("never-made");
    let taken = program(&place.overrides(&fresh, None), port).output();
    let taken = tokio::time::timeout(Duration::from_secs(60), taken).await.unwrap().unwrap();
    let said = String::from_utf8_lossy(&taken.stderr);
    assert!(!taken.status.success() && said.contains("could not listen"), "{said}");
    assert!(!fresh.exists(), "the data directory was made before the port was known to be free");
    assert!(answers(port).await, "the first program stopped answering");

    first.start_kill().unwrap();
    first.wait().await.unwrap();
}

/// Set in the environment of the copy of this test program that plays a test which starts the
/// program and is then killed: the file it writes its own process id and the program's to.
const PLAYS_A_KILLED_TEST: &str = "MEDIARR_HARNESS_PLAYS_A_KILLED_TEST";

/// A program a test started cannot outlive it, and holds nothing the test process was given.
/// A copy of this test program is started under a lock taken with `flock`, as the builds on
/// this machine take theirs, and starts the program; it is then killed outright, so that no
/// code of it runs to clean up. The program has not held the lock at any time, ends with the
/// test, and the lock is free. And every test that starts the program starts it that way.
#[test]
fn a_started_program_ends_with_a_killed_test_and_never_holds_its_lock() {
    let name = "a_started_program_ends_with_a_killed_test_and_never_holds_its_lock";
    if let Some(file) = std::env::var_os(PLAYS_A_KILLED_TEST) {
        // The test that is killed: it starts the program and waits to be killed.
        let file = PathBuf::from(file);
        let dir = file.parent().unwrap();
        let port = std::fs::read_to_string(dir.join("port")).unwrap();
        let mut command = program::program();
        for (name, _) in std::env::vars_os() {
            let kept = [mediarr_db::CONNECT_LOG, "MEDIARR_POSTGRES_URL", "MEDIARR_POSTGRES_SCHEMA"];
            if name.to_string_lossy().starts_with("MEDIARR_") && !kept.iter().any(|k| name == *k) {
                command.env_remove(name);
            }
        }
        let mut started = command
            .args([
                "--data-dir",
                dir.join("data").to_str().unwrap(),
                "--bind",
                "127.0.0.1",
                "--port",
                port.trim(),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn()
            .unwrap();
        std::fs::write(&file, format!("{} {}", std::process::id(), started.id())).unwrap();
        std::thread::sleep(Duration::from_secs(120));
        // Not reached when the test passes: the outer test kills this process long before.
        let _ = started.kill();
        let _ = started.wait();
        panic!("this copy was not killed");
    }

    let dir = mediarr_testkit::scratch();
    let lock = dir.path().join("lock");
    let ids = dir.path().join("ids");
    let port = free_port();
    std::fs::write(&lock, "").unwrap();
    std::fs::write(dir.path().join("port"), port.to_string()).unwrap();
    let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
    let mut copy = std::process::Command::new("flock");
    copy.arg(&lock).arg(std::env::current_exe().unwrap()).args(["--exact", name, "--nocapture"]);
    copy.env(PLAYS_A_KILLED_TEST, &ids).stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    // The program runs on the database under test.
    let _database = match mediarr_testkit::backend_under_test() {
        Backend::Sqlite => None,
        Backend::Postgres => {
            let database = runtime.block_on(TestDb::empty());
            let DbConfig::Postgres { url, schema } = database.config().clone() else {
                panic!("the PostgreSQL test database has a PostgreSQL configuration")
            };
            let schema = schema.expect("a test database has a schema of its own");
            copy.env("MEDIARR_POSTGRES_URL", url).env("MEDIARR_POSTGRES_SCHEMA", schema);
            Some(database)
        }
    };
    let mut copy = copy.spawn().unwrap();
    let mut held = KillOnDrop(Vec::new());

    let deadline = std::time::Instant::now() + Duration::from_secs(60);
    let (test, program) = loop {
        if let Ok(text) = std::fs::read_to_string(&ids)
            && let Some((test, program)) = text.split_once(' ')
        {
            break (test.to_string(), program.to_string());
        }
        assert!(std::time::Instant::now() < deadline, "the copy of the test did not start the program");
        std::thread::sleep(Duration::from_millis(50));
    };
    held.0.extend([test.clone(), program.clone()]);
    while !runtime.block_on(answers(port)) {
        assert!(alive(&program), "the program ended before it answered");
        assert!(std::time::Instant::now() < deadline, "the program did not answer within a minute");
        std::thread::sleep(Duration::from_millis(100));
    }

    // The program holds no descriptor of the lock file (nor of anything else in the folder).
    let lock = lock.canonicalize().unwrap();
    let open: Vec<PathBuf> = std::fs::read_dir(format!("/proc/{program}/fd"))
        .unwrap()
        .filter_map(|fd| std::fs::read_link(fd.unwrap().path()).ok())
        .collect();
    assert!(!open.contains(&lock), "the program holds the test's lock: {open:?}");

    let killed = std::process::Command::new("kill").args(["-KILL", &test]).status().unwrap();
    assert!(killed.success());
    copy.wait().unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(10);
    while alive(&program) {
        assert!(std::time::Instant::now() < deadline, "the program outlived the killed test by ten seconds");
        std::thread::sleep(Duration::from_millis(50));
    }
    let free =
        std::process::Command::new("flock").args(["--nonblock"]).arg(&lock).arg("true").status().unwrap();
    assert!(free.success(), "the lock is still held after the test and its program ended");

    // Every test that starts the program goes through the harness above.
    let tests = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(tests).unwrap() {
        let path = entry.unwrap().path();
        for part in ["src", "tests", "benches", "examples"] {
            if path.join(part).is_dir() {
                rust_sources(&path.join(part), &mut sources);
            }
        }
    }
    let starting: Vec<String> = sources
        .iter()
        .filter(|path| std::fs::read_to_string(path).unwrap().contains(concat!("CARGO_BIN_", "EXE_")))
        .map(|path| path.strip_prefix(tests).unwrap().display().to_string())
        .collect();
    assert_eq!(starting, ["mediarr-server/tests/program/mod.rs"], "where tests name a program of the build");
}

/// Whether the process `id` is running: not ended, and not ended and waiting to be reaped.
fn alive(id: &str) -> bool {
    std::fs::read_to_string(format!("/proc/{id}/stat"))
        .is_ok_and(|stat| stat.rsplit_once(") ").is_some_and(|(_, rest)| !rest.starts_with('Z')))
}

/// Processes that are killed when the test ends, also when it fails before it killed them.
struct KillOnDrop(Vec<String>);

impl Drop for KillOnDrop {
    fn drop(&mut self) {
        for id in &self.0 {
            if alive(id) {
                let _ = std::process::Command::new("kill").args(["-KILL", id]).status();
            }
        }
    }
}
