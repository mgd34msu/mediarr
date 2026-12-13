//! The stored log through the API, and the real program storing what it reports.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests inspect files with std::fs, start the program and talk to it over a local socket.

mod common;

use std::process::Stdio;
use std::time::{Duration, Instant};

use axum::http::StatusCode;
use common::App;
use mediarr_db::{Backend, DbConfig};
use mediarr_testkit::TestDb;
use serde_json::{Value, json};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tracing_subscriber::layer::SubscriberExt;

/// Reports through the application's stored log, as the running program's logging does.
fn reporting(app: &App, report: impl FnOnce()) {
    let subscriber = tracing_subscriber::registry().with(app.core.log_layer());
    tracing::subscriber::with_default(subscriber, report);
}

fn messages(page: &Value) -> Vec<&str> {
    page["records"].as_array().unwrap().iter().map(|r| r["message"].as_str().unwrap()).collect()
}

#[tokio::test]
async fn the_log_is_listed_filtered_searched_and_cleared() {
    let app = App::start().await;
    reporting(&app, || {
        tracing::info!(target: "mediarr::import", title = "Heat", "Imported a film");
        tracing::warn!(target: "mediarr::indexer", "The indexer answered slowly");
        tracing::error!(target: "mediarr::download", client = "qbit", "The download client refused the login");
        tracing::debug!(target: "mediarr::import", "Below the stored level");
    });

    let all = app.get("/api/v1/log").await.expect(StatusCode::OK);
    assert_eq!(
        messages(&all),
        ["The download client refused the login", "The indexer answered slowly", "Imported a film"],
        "newest first, and nothing below the stored level"
    );
    assert_eq!(all["total"], 3);
    let first = &all["records"][0];
    assert_eq!(first["level"], "error");
    assert_eq!(first["logger"], "mediarr::download");
    assert_eq!(first["fields"]["client"], "qbit");
    assert!(first["time"].as_str().is_some_and(|t| t.ends_with('Z')), "{first}");

    let warnings = app.get("/api/v1/log?minLevel=warn").await.expect(StatusCode::OK);
    assert_eq!(messages(&warnings), ["The download client refused the login", "The indexer answered slowly"]);
    let found = app.get("/api/v1/log?search=INDEXER").await.expect(StatusCode::OK);
    assert_eq!(messages(&found), ["The indexer answered slowly"]);
    let paged = app.get("/api/v1/log?page=2&pageSize=2").await.expect(StatusCode::OK);
    assert_eq!(messages(&paged), ["Imported a film"]);
    assert_eq!(paged["total"], 3);

    assert_eq!(app.get("/api/v1/log?minLevel=loud").await.error(StatusCode::BAD_REQUEST), "invalid");
    assert_eq!(app.get("/api/v1/log?page=zero").await.error(StatusCode::BAD_REQUEST), "invalid");

    assert_eq!(app.delete("/api/v1/log").await.expect(StatusCode::OK), json!({"removed": 3}));
    assert_eq!(app.get("/api/v1/log").await.expect(StatusCode::OK)["total"], 0);
    app.stop().await;
}

#[tokio::test]
async fn log_files_are_listed_and_read_and_nothing_else_is() {
    let app = App::start().await;
    std::fs::write(app.dir.path().join("secret.txt"), "not a log").unwrap();
    reporting(&app, || tracing::info!(target: "mediarr::import", "A line for the file"));

    let files = app.get("/api/v1/log/file").await.expect(StatusCode::OK);
    let names: Vec<&str> = files.as_array().unwrap().iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["mediarr.log"]);
    assert!(files[0]["size"].as_u64().unwrap() > 0);

    let file = app.get("/api/v1/log/file/mediarr.log").await;
    assert_eq!(file.status, StatusCode::OK);
    assert_eq!(file.headers["content-type"], "text/plain; charset=utf-8");
    assert!(file.text().contains("A line for the file"), "{}", file.text());

    for name in
        ["nothing.log", "..%2F..%2Fsecret.txt", "..%2Fconfig.toml", "%2Fetc%2Fhostname", "mediarr.log%00"]
    {
        assert_eq!(
            app.get(&format!("/api/v1/log/file/{name}")).await.error(StatusCode::NOT_FOUND),
            "not_found",
            "{name}"
        );
    }
    app.stop().await;
}

#[tokio::test]
async fn secrets_do_not_come_out_of_the_log() {
    let app = App::start().await;
    reporting(&app, || {
        tracing::warn!(target: "mediarr::indexer", "Request failed: http://indexer.test/api?apikey=0123456789abcdef0123456789abcdef&t=search");
    });
    let page = app.get("/api/v1/log").await;
    assert_eq!(page.status, StatusCode::OK);
    assert!(!page.text().contains("0123456789abcdef"), "{}", page.text());
    assert!(page.text().contains("t=search"));
    let file = app.get("/api/v1/log/file/mediarr.log").await.text();
    assert!(!file.contains("0123456789abcdef"), "{file}");
    app.stop().await;
}

#[tokio::test]
async fn the_log_has_settings_a_trim_task_and_works_in_safe_mode() {
    let app = App::safe_mode().await;
    let settings = app.get("/api/v1/settings/logs").await.expect(StatusCode::OK);
    assert_eq!(settings["databaseLevel"], "info");
    assert_eq!(settings["databaseRetentionDays"], 7);

    // Lowering the stored level takes effect for what is reported next.
    let mut changed = settings.clone();
    changed["databaseLevel"] = json!("debug");
    app.put("/api/v1/settings/logs", changed).await.expect(StatusCode::OK);
    reporting(&app, || tracing::debug!(target: "mediarr::import", "Now it is kept"));
    assert_eq!(messages(&app.get("/api/v1/log").await.expect(StatusCode::OK)), ["Now it is kept"]);
    // The file keeps its own level, and in safe mode the application still writes its own log.
    reporting(&app, || tracing::info!(target: "mediarr::import", "For the file as well"));
    let file = app.get("/api/v1/log/file/mediarr.log").await.text();
    assert!(file.contains("For the file as well") && !file.contains("Now it is kept"), "{file}");
    assert!(app.dir.path().join("data/logs/mediarr.log").is_file());

    let task = app.get("/api/v1/task/TrimLogs").await.expect(StatusCode::OK);
    assert_eq!(task["intervalSecs"], 24 * 3600, "{task}");
    let started = app.post("/api/v1/task/TrimLogs/run", json!({})).await.expect(StatusCode::CREATED);
    let id = started["id"].as_i64().unwrap();
    let finished = app
        .until(&format!("/api/v1/command/{id}"), |c| c["status"] == "completed" || c["status"] == "failed")
        .await;
    assert_eq!(finished["status"], "completed", "{finished}");
    assert_eq!(finished["message"], "No records removed");
    app.stop().await;
}

/// One request to the running program, answered with status line, headers and body.
async fn ask(port: u16, method: &str, path: &str) -> Option<String> {
    let mut stream = tokio::net::TcpStream::connect(("127.0.0.1", port)).await.ok()?;
    let request = format!("{method} {path} HTTP/1.1\r\nHost: localhost:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).await.ok()?;
    let mut answer = Vec::new();
    stream.read_to_end(&mut answer).await.ok()?;
    Some(String::from_utf8_lossy(&answer).into_owned())
}

/// The program as shipped: what it reports is in its stored log, with nobody plugging the
/// log in by hand.
#[tokio::test]
async fn the_running_program_stores_what_it_reports() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    let port = {
        let probe = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        probe.local_addr().unwrap().port()
    };
    let mut command = tokio::process::Command::new(env!("CARGO_BIN_EXE_mediarr"));
    command
        .env_remove("MEDIARR_CONFIG")
        .env_remove("MEDIARR_LOG")
        .args(["--data-dir", data.to_str().unwrap(), "--port", &port.to_string(), "--bind", "127.0.0.1"])
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let _database = match mediarr_testkit::backend_under_test() {
        Backend::Sqlite => None,
        Backend::Postgres => {
            let database = TestDb::empty().await;
            let DbConfig::Postgres { url, schema } = database.config().clone() else {
                panic!("the PostgreSQL test database has a PostgreSQL configuration")
            };
            command.env("MEDIARR_POSTGRES_URL", url);
            command.env("MEDIARR_POSTGRES_SCHEMA", schema.expect("a test database has a schema of its own"));
            Some(database)
        }
    };
    let mut program = command.spawn().unwrap();

    let deadline = Instant::now() + Duration::from_secs(60);
    let answer = loop {
        if let Some(answer) = ask(port, "GET", "/api/v1/log?search=listening").await
            && answer.starts_with("HTTP/1.1 200")
            && answer.contains("mediarr listening")
        {
            break answer;
        }
        if let Some(status) = program.try_wait().unwrap() {
            let mut said = String::new();
            program.stderr.take().unwrap().read_to_string(&mut said).await.unwrap();
            panic!("the program stopped ({status}): {said}");
        }
        assert!(Instant::now() < deadline, "the program never listed its own start in the log");
        tokio::time::sleep(Duration::from_millis(50)).await;
    };
    let body: Value =
        serde_json::from_str(answer.split_once("\r\n\r\n").unwrap().1.trim()).unwrap_or_else(|_| {
            // A chunked answer: the JSON is between the chunk sizes.
            let text = answer.split_once("\r\n\r\n").unwrap().1;
            let start = text.find('{').unwrap();
            let end = text.rfind('}').unwrap();
            serde_json::from_str(&text[start..=end]).unwrap()
        });
    let record = &body["records"][0];
    assert_eq!(record["message"], "mediarr listening");
    assert_eq!(record["level"], "info");
    assert_eq!(record["fields"]["version"], env!("CARGO_PKG_VERSION"));
    assert!(std::fs::read_to_string(data.join("logs/mediarr.log")).unwrap().contains("mediarr listening"));

    program.kill().await.unwrap();
}
