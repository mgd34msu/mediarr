//! Every option of the program, given on the command line, in the environment and in the
//! configuration file, has its effect on the running program; the command line wins over the
//! environment and the environment over the file; and what the program reports reaches its
//! console and its stored log, cleansed, from the first line to the last.
//!
//! The options are taken from what the program declares: its command line and the keys its
//! configuration file accepts. An option added to either without a case here fails the test.
//! On the database under test.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests start the program, lay out its files and talk to it on this machine.

use std::collections::{BTreeMap, BTreeSet};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::process::{Command, Output, Stdio};
use std::time::{Duration, Instant};

use mediarr_db::{Backend, DbConfig};
use mediarr_server::Cli;
use mediarr_testkit::TestDb;

mod program;

/// One run of the program: its folder and its options.
struct Setup {
    _dir: tempfile::TempDir,
    root: PathBuf,
    args: Vec<String>,
    env: Vec<(String, String)>,
    file: Option<String>,
}

/// The test database, given to the program by the environment on PostgreSQL.
struct Engine {
    database: Option<TestDb>,
}

impl Engine {
    async fn new() -> Self {
        let database = match mediarr_testkit::backend_under_test() {
            Backend::Sqlite => None,
            Backend::Postgres => Some(TestDb::empty().await),
        };
        Self { database }
    }

    /// URL and schema of the PostgreSQL test database.
    fn postgres(&self) -> Option<(String, String)> {
        let DbConfig::Postgres { url, schema } = self.database.as_ref()?.config().clone() else {
            return None;
        };
        Some((url, schema.unwrap()))
    }
}

fn free_port() -> u16 {
    std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port()
}

/// The program, with nothing of this test's environment but what it is given.
fn program(setup: &Setup) -> Command {
    let mut command = program::program();
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MEDIARR_") && name != mediarr_db::CONNECT_LOG {
            command.env_remove(name);
        }
    }
    if let Some(file) = &setup.file {
        std::fs::create_dir_all(setup.root.join("data")).unwrap();
        std::fs::write(setup.root.join("data").join("config.toml"), file).unwrap();
    }
    command.current_dir(&setup.root).args(&setup.args).envs(setup.env.iter().map(|(k, v)| (k, v)));
    command.stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::piped());
    command
}

/// A request on this machine: status and body, put back together if it came in pieces.
fn ask(port: u16, path: &str, host: &str) -> Option<(u16, String)> {
    let mut stream = std::net::TcpStream::connect(("127.0.0.1", port)).ok()?;
    stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
    write!(stream, "GET {path} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\n\r\n").ok()?;
    let mut reply = String::new();
    stream.read_to_string(&mut reply).ok()?;
    let status = reply.get(9..12)?.parse().ok()?;
    let (head, body) = reply.split_once("\r\n\r\n").unwrap_or((&reply, ""));
    let chunked = head.to_ascii_lowercase().contains("transfer-encoding: chunked");
    Some((status, if chunked { unchunked(body) } else { body.to_string() }))
}

/// A body sent in pieces, put back together.
fn unchunked(body: &str) -> String {
    let mut out = String::new();
    let mut rest = body;
    while let Some((size, after)) = rest.split_once("\r\n") {
        let size = usize::from_str_radix(size.trim(), 16).expect("the size of a piece");
        if size == 0 {
            break;
        }
        out.push_str(&after[..size]);
        rest = &after[size + 2..];
    }
    out
}

/// What a run that started showed: the status it reported, its console, and its stored log.
struct Ran {
    status: serde_json::Value,
    console: String,
    stored: String,
}

/// Starts the program, waits until `path_base` answers on `port`, asks for the status, runs
/// `while_running`, then stops it as an operator would and collects what it said.
fn run(setup: &Setup, port: u16, base: &str, while_running: impl FnOnce()) -> Ran {
    let mut started = Started(Some(program(setup).spawn().unwrap()));
    let child = started.child();
    let deadline = Instant::now() + Duration::from_secs(60);
    let ping = format!("{base}/api/v1/ping");
    loop {
        if ask(port, &ping, "localhost").is_some_and(|(status, _)| status == 200) {
            break;
        }
        if let Some(status) = child.try_wait().unwrap() {
            let mut said = String::new();
            child.stderr.take().unwrap().read_to_string(&mut said).unwrap();
            panic!("the program ended with {status} before it answered: {said}");
        }
        assert!(Instant::now() < deadline, "the program did not answer within a minute");
        std::thread::sleep(Duration::from_millis(50));
    }
    let (code, body) = ask(port, &format!("{base}/api/v1/system/status"), "localhost").unwrap();
    assert_eq!(code, 200, "{body}");
    let status: serde_json::Value = serde_json::from_str(&body).unwrap_or_else(|e| panic!("{e}: {body}"));
    while_running();
    // As an operator stops it: the termination signal, then waiting for it to end.
    let stopped = Command::new("kill").args(["-TERM", &child.id().to_string()]).status().unwrap();
    assert!(stopped.success());
    let output = started.wait_with_output();
    assert!(output.status.success(), "{:?}", output.status);
    let console = String::from_utf8_lossy(&output.stderr).into_owned();
    let data = status["dataDir"].as_str().map(PathBuf::from).unwrap_or_else(|| setup.root.join("data"));
    let stored = std::fs::read_to_string(data.join("logs").join("mediarr.log")).unwrap_or_default();
    Ran { status, console, stored }
}

/// Runs the program to its end without waiting for it to answer.
fn finish(setup: &Setup) -> Output {
    let mut started = Started(Some(program(setup).spawn().unwrap()));
    let id = started.child().id();
    // Read while it runs, so that a program with much to say is never stopped by a full pipe.
    let (sender, received) = std::sync::mpsc::channel();
    std::thread::spawn(move || sender.send(started.wait_with_output()));
    match received.recv_timeout(Duration::from_secs(60)) {
        Ok(output) => output,
        Err(_) => {
            let _ = Command::new("kill").args(["-KILL", &id.to_string()]).status();
            let output = received.recv().unwrap();
            panic!("the program with {:?} did not end within a minute: {}", setup.args, said(&output));
        }
    }
}

/// A started program that is killed and waited for when it goes out of scope, also when the
/// test fails before it has stopped the program itself.
struct Started(Option<std::process::Child>);

impl Started {
    fn child(&mut self) -> &mut std::process::Child {
        self.0.as_mut().expect("the program has not been waited for")
    }

    fn wait_with_output(mut self) -> Output {
        self.0.take().expect("the program has not been waited for").wait_with_output().unwrap()
    }
}

impl Drop for Started {
    fn drop(&mut self) {
        if let Some(mut child) = self.0.take() {
            let _ = child.kill();
            let _ = child.wait();
        }
    }
}

/// How an option is given.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    CommandLine,
    Environment,
    File,
}

/// The option `long`, declared with `env` and found in the file at `key` (`section.name`),
/// given with `value` the way `way` says.
fn give(setup: &mut Setup, way: Way, long: &str, env: &str, key: Option<&str>, value: &str) {
    match way {
        Way::CommandLine => setup.args.extend([format!("--{long}"), value.to_string()]),
        Way::Environment => setup.env.push((env.to_string(), value.to_string())),
        Way::File => {
            let key = key.unwrap_or_else(|| panic!("--{long} has no key in the configuration file"));
            let toml_value = match value.parse::<i64>() {
                Ok(_) => value.to_string(),
                Err(_) if value == "true" || value == "false" => value.to_string(),
                Err(_) if long == "allowed-host" => format!("[{value:?}]"),
                Err(_) => format!("{value:?}"),
            };
            let line = match key.split_once('.') {
                Some((section, name)) => format!("[{section}]\n{name} = {toml_value}\n"),
                None => format!("{key} = {toml_value}\n"),
            };
            // Keys outside a section come first in the file.
            let file = setup.file.get_or_insert_with(String::new);
            if key.contains('.') {
                file.push_str(&line);
            } else {
                file.insert_str(0, &line);
            }
        }
    }
}

/// A PostgreSQL database given the way `way` says. The program takes its database as a whole
/// from the most specific place that names one, so the URL and the schema go to one place.
fn give_database(setup: &mut Setup, way: Way, url: &str, schema: &str) {
    match way {
        Way::CommandLine => {
            setup.args.extend(["--postgres-url", url, "--postgres-schema", schema].map(str::to_string))
        }
        Way::Environment => setup.env.extend([
            ("MEDIARR_POSTGRES_URL".to_string(), url.to_string()),
            ("MEDIARR_POSTGRES_SCHEMA".to_string(), schema.to_string()),
        ]),
        Way::File => {
            let section = format!("[database]\npostgres-url = {url:?}\npostgres-schema = {schema:?}\n");
            setup.file.get_or_insert_with(String::new).push_str(&section);
        }
    }
}

/// The keys the configuration file takes, as the program declares them: it names them when
/// it refuses one it does not know.
fn declared_keys() -> BTreeSet<String> {
    fn named_in(error: &str) -> Vec<String> {
        // serde names the fields it expects after "expected one of", or the only one after
        // "expected".
        let list = error.split_once("unknown field").and_then(|(_, rest)| rest.split_once("expected"));
        let list = list.map(|(_, rest)| rest).unwrap_or("");
        list.split('`').skip(1).step_by(2).map(str::to_string).collect()
    }
    let parse =
        |text: &str| toml::from_str::<mediarr_core::config::FileConfig>(text).unwrap_err().to_string();
    let mut keys = BTreeSet::new();
    for key in named_in(&parse("not-a-key = 1\n")) {
        let inside = named_in(&parse(&format!("[{key}]\nnot-a-key = 1\n")));
        if inside.is_empty() {
            keys.insert(key);
        } else {
            keys.extend(inside.into_iter().map(|name| format!("{key}.{name}")));
        }
    }
    keys
}

/// Every option the command line declares, with the variable that also gives it.
fn declared_options() -> BTreeMap<String, Option<String>> {
    let command = <Cli as clap::CommandFactory>::command();
    let mut options = BTreeMap::new();
    for arg in command.get_arguments() {
        let Some(long) = arg.get_long() else { continue };
        if ["help", "version"].contains(&long) {
            continue;
        }
        options.insert(long.to_string(), arg.get_env().map(|e| e.to_string_lossy().into_owned()));
    }
    for sub in command.get_subcommands() {
        for arg in sub.get_arguments() {
            let Some(long) = arg.get_long() else { continue };
            if long != "help" {
                options.insert(format!("{} --{long}", sub.get_name()), None);
            }
        }
    }
    options
}

/// The base of every run: its folder, a data directory and a port on the command line, and on
/// PostgreSQL the test database in the environment.
fn setup(engine: &Engine, skip: &[&str]) -> (Setup, u16) {
    let dir = mediarr_testkit::scratch();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let port = free_port();
    let mut setup = Setup { _dir: dir, root: root.clone(), args: Vec::new(), env: Vec::new(), file: None };
    if !skip.contains(&"data-dir") {
        setup.args.extend(["--data-dir".to_string(), root.join("data").display().to_string()]);
    }
    if !skip.contains(&"port") {
        setup.args.extend(["--port".to_string(), port.to_string()]);
    }
    if let Some((url, schema)) = engine.postgres() {
        if !skip.contains(&"postgres-url") {
            setup.env.push(("MEDIARR_POSTGRES_URL".into(), url));
        }
        if !skip.contains(&"postgres-schema") {
            setup.env.push(("MEDIARR_POSTGRES_SCHEMA".into(), schema));
        }
    }
    (setup, port)
}

fn said(output: &Output) -> String {
    format!("{}{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// Each option, each way it can be given, with its effect on the running program.
#[tokio::test(flavor = "multi_thread")]
async fn every_option_has_its_effect_each_way_it_can_be_given() {
    let engine = Engine::new().await;
    let options = declared_options();
    let keys = declared_keys();
    // The configuration file key of each option that has one.
    let key_of = |long: &str| -> Option<&'static str> {
        Some(match long {
            "bind" => "server.bind",
            "port" => "server.port",
            "url-base" => "server.url-base",
            "allowed-host" => "server.allowed-hosts",
            "data-dir" => "data-dir",
            "postgres-url" => "database.postgres-url",
            "postgres-schema" => "database.postgres-schema",
            "sqlite-path" => "database.sqlite-path",
            "log-level" => "log.level",
            "safe-mode" => "safe-mode",
            "workers" => "workers",
            _ => return None,
        })
    };
    let covered: BTreeSet<&str> = options.keys().filter_map(|long| key_of(long)).collect();
    assert_eq!(
        keys.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        covered,
        "every key of the configuration file is an option, and every option with a key is here"
    );

    let mut checked: BTreeMap<String, Vec<Way>> = BTreeMap::new();
    for (long, env) in &options {
        let env = env.as_deref().unwrap_or("");
        let mut ways = vec![Way::CommandLine];
        if !env.is_empty() {
            ways.push(Way::Environment);
        }
        if key_of(long).is_some() {
            ways.push(Way::File);
        }
        for way in ways {
            let what = format!("--{long} by {way:?}");
            let key = key_of(long);
            match long.as_str() {
                "config" => {
                    let (mut s, port) = setup(&engine, &[]);
                    let other = s.root.join("elsewhere.toml");
                    std::fs::write(&other, "[server]\nurl-base = \"from-other-file\"\n").unwrap();
                    give(&mut s, way, long, env, key, &other.display().to_string());
                    let ran = run(&s, port, "/from-other-file", || {});
                    assert_eq!(ran.status["urlBase"], "/from-other-file", "{what}");
                }
                "bind" => {
                    // An address of no interface here: the program must try to listen on
                    // it and say it could not. Nothing is sent anywhere.
                    let (mut s, _) = setup(&engine, &[]);
                    give(&mut s, way, long, env, key, "192.0.2.1");
                    let output = finish(&s);
                    assert!(!output.status.success(), "{what}");
                    assert!(
                        said(&output).contains("could not listen on 192.0.2.1"),
                        "{what}: {}",
                        said(&output)
                    );
                }
                "port" => {
                    let (mut s, _) = setup(&engine, &["port"]);
                    let port = free_port();
                    give(&mut s, way, long, env, key, &port.to_string());
                    run(&s, port, "", || {});
                }
                "url-base" => {
                    let (mut s, port) = setup(&engine, &[]);
                    give(&mut s, way, long, env, key, "/media/arr");
                    let ran = run(&s, port, "/media/arr", || {
                        assert_eq!(ask(port, "/api/v1/ping", "localhost").unwrap().0, 404);
                    });
                    assert_eq!(ran.status["urlBase"], "/media/arr", "{what}");
                }
                "allowed-host" => {
                    let (mut s, port) = setup(&engine, &[]);
                    give(&mut s, way, long, env, key, "media.example");
                    run(&s, port, "", || {
                        let host = format!("media.example:{port}");
                        assert_eq!(ask(port, "/api/v1/ping", &host).unwrap().0, 200, "{what}");
                        let other = format!("other.example:{port}");
                        assert_eq!(ask(port, "/api/v1/ping", &other).unwrap().0, 421, "{what}");
                    });
                }
                "data-dir" => {
                    let (mut s, port) = setup(&engine, &["data-dir"]);
                    let data = s.root.join("chosen");
                    give(&mut s, way, long, env, key, &data.display().to_string());
                    if way == Way::File {
                        // Found in the default data directory, a file cannot move it...
                        let refused = finish(&s);
                        assert!(!refused.status.success(), "{what}");
                        assert!(
                            said(&refused).contains("found in the data directory"),
                            "{what}: {}",
                            said(&refused)
                        );
                        // ...but named with --config, it can.
                        let file = s.root.join("mediarr.toml");
                        std::fs::write(&file, s.file.take().unwrap()).unwrap();
                        std::fs::remove_file(s.root.join("data").join("config.toml")).unwrap();
                        s.args.extend(["--config".to_string(), file.display().to_string()]);
                    }
                    let ran = run(&s, port, "", || {});
                    assert_eq!(ran.status["dataDir"], data.display().to_string(), "{what}");
                    assert!(data.join("logs").is_dir(), "{what}");
                }
                "postgres-url" => match engine.postgres() {
                    Some((url, schema)) => {
                        let (mut s, port) = setup(&engine, &["postgres-url", "postgres-schema"]);
                        give_database(&mut s, way, &url, &schema);
                        let ran = run(&s, port, "", || {});
                        assert_eq!(ran.status["databaseEngine"], "postgres", "{what}");
                        assert!(!s.root.join("data").join("mediarr.db").exists(), "{what}");
                    }
                    None => {
                        // Nothing listens on port 1 of this machine: the program must try
                        // PostgreSQL there and say it could not, without the password.
                        let (mut s, _) = setup(&engine, &[]);
                        give(&mut s, way, long, env, key, "postgres://mediarr:hunter2@127.0.0.1:1/mediarr");
                        let output = finish(&s);
                        let text = said(&output);
                        assert!(!output.status.success() && text.contains("127.0.0.1:1"), "{what}: {text}");
                        assert!(!text.contains("hunter2"), "{what}: the password is shown: {text}");
                    }
                },
                "postgres-schema" => {
                    let (mut s, _) = setup(&engine, &["postgres-url", "postgres-schema"]);
                    let url = engine
                        .postgres()
                        .map_or("postgres://mediarr@127.0.0.1:1/mediarr".into(), |(url, _)| url);
                    let schema = format!("absent_{}", std::process::id());
                    give_database(&mut s, way, &url, &schema);
                    let output = finish(&s);
                    let text = said(&output);
                    assert!(!output.status.success(), "{what}");
                    // On PostgreSQL the schema is looked for and missed; without a server the
                    // name is at least the one used for the attempt.
                    match engine.postgres() {
                        Some(_) => assert!(
                            text.contains(&format!("the schema {schema} does not exist")),
                            "{what}: {text}"
                        ),
                        None => assert!(text.contains("127.0.0.1:1"), "{what}: {text}"),
                    }
                }
                "sqlite-path" => {
                    // A SQLite file is the database only where no PostgreSQL URL is given, so
                    // this runs without the PostgreSQL database under test.
                    let (mut s, port) = setup(&engine, &["postgres-url", "postgres-schema"]);
                    let file = s.root.join("db").join("library.sqlite");
                    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
                    give(&mut s, way, long, env, key, &file.display().to_string());
                    // The program records its connections in a record of this case's own:
                    // it opens SQLite on purpose, also in a run of the other engine, and this
                    // record is what shows it did.
                    let record = s.root.join("connections.log");
                    s.env.push((mediarr_fs::CONNECT_RECORD.to_string(), record.display().to_string()));
                    let ran = run(&s, port, "", || {});
                    assert!(file.exists(), "{what}");
                    assert_eq!(ran.status["databaseEngine"], "sqlite", "{what}");
                    let recorded = std::fs::read_to_string(&record).unwrap();
                    assert!(
                        !recorded.is_empty() && recorded.lines().all(|l| l.starts_with("mediarr\tsqlite\t")),
                        "{what}: {recorded}"
                    );
                    assert!(!s.root.join("data").join("mediarr.db").exists(), "{what}");
                }
                "log-level" => {
                    let (mut s, port) = setup(&engine, &[]);
                    give(&mut s, way, long, env, key, "debug");
                    let ran = run(&s, port, "", || {});
                    assert!(ran.console.contains(" DEBUG "), "{what}: {}", ran.console);
                    let (mut s, port) = setup(&engine, &[]);
                    give(&mut s, way, long, env, key, "warn");
                    let ran = run(&s, port, "", || {});
                    assert!(
                        !ran.console.contains(" INFO ") && !ran.console.contains("mediarr listening"),
                        "{what}: {}",
                        ran.console
                    );
                }
                "safe-mode" => {
                    let (mut s, port) = setup(&engine, &[]);
                    give(&mut s, way, long, env, key, "true");
                    let ran = run(&s, port, "", || {});
                    assert_eq!(ran.status["safeMode"], true, "{what}");
                }
                "workers" => {
                    let (mut s, port) = setup(&engine, &[]);
                    give(&mut s, way, long, env, key, "3");
                    let ran = run(&s, port, "", || {});
                    assert!(ran.console.contains("workers=3"), "{what}: {}", ran.console);
                }
                "openapi" => {
                    let (mut s, _) = setup(&engine, &[]);
                    s.args.push("--openapi".into());
                    let output = finish(&s);
                    let document: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
                    assert!(document["paths"].is_object(), "{what}");
                    assert!(!s.root.join("data").exists(), "{what}: --openapi made the data directory");
                }
                "lift-safe-mode --real-data-may-change" => {
                    let (mut s, _) = setup(&engine, &["port"]);
                    std::fs::create_dir_all(s.root.join("data")).unwrap();
                    let marker = s.root.join("data").join(mediarr_server::SAFE_MODE_MARKER);
                    std::fs::write(&marker, b"").unwrap();
                    s.args.push("lift-safe-mode".into());
                    let refused = finish(&s);
                    assert!(
                        !refused.status.success() && said(&refused).contains("--real-data-may-change"),
                        "{what}"
                    );
                    assert!(marker.exists(), "{what}: the mark went without the flag");
                    s.args.push("--real-data-may-change".into());
                    let lifted = finish(&s);
                    assert!(lifted.status.success(), "{what}: {}", said(&lifted));
                    assert!(
                        said(&lifted).contains("taken off the data directory"),
                        "{what}: {}",
                        said(&lifted)
                    );
                    assert!(!marker.exists(), "{what}");
                }
                other => {
                    panic!("--{other} is declared, but nothing here shows that it has an effect: add a case")
                }
            }
            checked.entry(long.clone()).or_default().push(way);
        }
    }
    // Every option with a variable was given by it, and every key in the file was used.
    for (long, env) in &options {
        let ways = &checked[long];
        assert_eq!(ways.contains(&Way::Environment), env.is_some(), "--{long}");
        assert_eq!(ways.contains(&Way::File), key_of(long).is_some(), "--{long}");
    }
    assert!(checked.len() >= 14, "{checked:?}");
}

/// The command line wins over the environment, and the environment over the file, on the
/// running program.
#[tokio::test(flavor = "multi_thread")]
async fn the_command_line_wins_over_the_environment_and_the_environment_over_the_file() {
    let engine = Engine::new().await;
    let mut seen = Vec::new();
    for (command_line, environment) in [(true, true), (false, true), (false, false)] {
        let (mut s, port) = setup(&engine, &[]);
        s.file = Some("[server]\nurl-base = \"/file\"\n".into());
        if environment {
            s.env.push(("MEDIARR_URL_BASE".into(), "/environment".into()));
        }
        if command_line {
            s.args.extend(["--url-base".into(), "/command-line".into()]);
        }
        let base = match (command_line, environment) {
            (true, _) => "/command-line",
            (false, true) => "/environment",
            (false, false) => "/file",
        };
        let ran = run(&s, port, base, || {});
        seen.push(ran.status["urlBase"].as_str().unwrap().to_string());
    }
    assert_eq!(seen, ["/command-line", "/environment", "/file"]);
}

/// Levels for single components in MEDIARR_LOG are used, and a value the program cannot read
/// stops it before it does anything, instead of being passed over.
#[tokio::test(flavor = "multi_thread")]
async fn the_log_filter_variable_is_used_and_a_wrong_one_refused() {
    let engine = Engine::new().await;
    let (mut s, port) = setup(&engine, &[]);
    s.args.extend(["--log-level".into(), "error".into()]);
    s.env.push(("MEDIARR_LOG".into(), "error,mediarr_server=info".into()));
    let ran = run(&s, port, "", || {});
    assert!(ran.console.contains("mediarr_server: mediarr listening"), "{}", ran.console);
    assert!(!ran.console.contains(" INFO mediarr_db"), "{}", ran.console);

    for wrong in ["mediarr_server=loud", "=info", "info,,mediarr"] {
        let (mut s, _) = setup(&engine, &[]);
        s.env.push(("MEDIARR_LOG".into(), wrong.into()));
        let output = finish(&s);
        let text = said(&output);
        assert!(!output.status.success(), "{wrong:?} was accepted: {text}");
        assert!(text.contains("MEDIARR_LOG"), "{wrong:?}: {text}");
        assert!(!s.root.join("data").exists(), "{wrong:?}: the program went on to make its data directory");
    }
}

/// The stored log holds what the program said before its database was open and its very
/// last line, and neither the console nor the stored log shows a secret or an account name.
#[tokio::test(flavor = "multi_thread")]
async fn the_stored_log_has_the_whole_run_and_nothing_shows_what_is_removed() {
    let engine = Engine::new().await;
    let (mut s, port) = setup(&engine, &["data-dir"]);
    // A data directory whose path names an account, as one under a home directory does.
    let data = s.root.join("home").join("jeanne").join("data");
    s.args.extend(["--data-dir".into(), data.display().to_string()]);
    let ran = run(&s, port, "", || {});
    let stored = &ran.stored;
    // Said while the database was being opened, before the stored log existed.
    assert!(stored.contains("applying database migration"), "{stored}");
    // Said as the program stopped, after it had stopped answering.
    let last = stored.lines().last().unwrap_or_default();
    assert!(last.contains("mediarr stopped"), "the last stored line is {last:?}");
    assert!(ran.console.contains("mediarr stopped"), "{}", ran.console);
    for (place, text) in [("console", &ran.console), ("stored log", stored)] {
        assert!(!text.contains("jeanne"), "the {place} shows the account name: {text}");
        assert!(text.contains("/home/(removed)/data"), "the {place} lost the rest of the path: {text}");
    }
}

#[test]
fn the_option_table_is_read_from_what_the_program_declares() {
    let options = declared_options();
    for expected in ["config", "data-dir", "log-level", "openapi", "lift-safe-mode --real-data-may-change"] {
        assert!(options.contains_key(expected), "{expected}: {options:?}");
    }
    assert_eq!(options["log-level"].as_deref(), Some("MEDIARR_LOG_LEVEL"));
    let keys = declared_keys();
    assert!(
        keys.contains("log.level") && keys.contains("server.url-base") && keys.contains("workers"),
        "{keys:?}"
    );
}

/// The program keeps its data in the database it was given: on PostgreSQL the schema under
/// test, on SQLite the file in its data directory. Opened again after the program has
/// stopped, that database holds every migration of the core.
#[tokio::test(flavor = "multi_thread")]
#[allow(clippy::disallowed_methods)] // Opens, after the program stopped, the database it used.
async fn the_program_keeps_its_data_in_the_database_it_was_given() {
    let engine = Engine::new().await;
    let (s, port) = setup(&engine, &[]);
    let ran = run(&s, port, "", || {});
    let expected = match engine.database.as_ref() {
        Some(_) => "postgres",
        None => "sqlite",
    };
    assert_eq!(ran.status["databaseEngine"], expected);

    let reopened = match engine.database.as_ref() {
        Some(database) => database.db().clone(),
        None => {
            let file = s.root.join("data").join("mediarr.db");
            assert!(file.is_file(), "the program made no database in its data directory");
            mediarr_db::Db::connect(&DbConfig::Sqlite { path: file }, &mediarr_testkit::fs()).await.unwrap()
        }
    };
    let applied = reopened.applied_migrations().await.unwrap();
    for migration in mediarr_core::migrations::all() {
        let name = migration.name().to_string();
        assert!(applied.contains(&name), "{name} was not applied: {applied:?}");
    }
}
