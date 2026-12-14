//! The server's own client under a live environment file. A process finds its files once, when
//! it builds its first client, so the server is built in a copy of this program that is started
//! with a file of the test's own.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // The test starts a copy of this program with another environment, and writes the file it is to find.

use mediarr_core::config::Overrides;

/// Not a test of its own: the server state built by a process whose live environment file
/// lists the service at the address in `MEDIARR_TEST_SERVER_LIVE_PROBE`. Run by the test below
/// in a copy of this program.
#[tokio::test]
async fn server_state_probe() {
    let Ok(service) = std::env::var("MEDIARR_TEST_SERVER_LIVE_PROBE") else { return };
    // The server as it starts by default, and in safe mode. Neither was given a policy.
    for flags in [None, Some(true)] {
        let dir = mediarr_testkit::scratch();
        let mut overrides =
            Overrides { data_dir: Some(dir.path().join("data")), safe_mode: flags, ..Default::default() };
        let _database = on_the_engine_under_test(&mut overrides).await;
        let state = mediarr_server::open(&overrides, mediarr_server::media_modules()).await.unwrap();
        assert!(state.http().policy().protects_live(), "{flags:?}");
        for request in [
            mediarr_http::Request::delete(&format!("{service}/api/v3/series/1")).unwrap(),
            mediarr_http::Request::post(&format!("{service}/api/v3/command")).unwrap().json(&1).unwrap(),
        ] {
            match state.http().execute(request).await {
                Err(mediarr_http::Error::Refused { guard, .. }) => assert_eq!(guard, "SONARR", "{flags:?}"),
                other => panic!("{flags:?}: a write to a listed service must be refused: {other:?}"),
            }
        }
        // A read of the listed service is sent, in safe mode as well: the file registered it.
        let read = state.http().get(&format!("{service}/api/v3/series")).await.unwrap();
        assert!(read.status().is_success(), "{flags:?}");
        state.shutdown(std::time::Duration::from_secs(5)).await;
    }
}

#[tokio::test]
async fn the_servers_client_guards_the_services_of_the_live_environment_file() {
    let sonarr = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(wiremock::ResponseTemplate::new(200))
        .mount(&sonarr)
        .await;
    let dir = mediarr_testkit::scratch();
    let file = dir.path().join("services.env");
    std::fs::write(&file, format!("SONARR_URL={}\n", sonarr.uri())).unwrap();
    std::fs::create_dir(dir.path().join("evidence")).unwrap();

    let (file_path, service) = (file.display().to_string(), sonarr.uri());
    let output = tokio::task::spawn_blocking(move || {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "server_state_probe", "--test-threads=1", "--nocapture"])
            .env("MEDIARR_LIVE_ENV", file_path)
            .env("MEDIARR_TEST_SERVER_LIVE_PROBE", service)
            .env_remove("MEDIARR_DISPOSABLE")
            .output()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(
        output.status.success(),
        "{}\n{}",
        String::from_utf8_lossy(&output.stdout),
        String::from_utf8_lossy(&output.stderr)
    );
    assert!(String::from_utf8_lossy(&output.stdout).contains("test server_state_probe ... ok"));

    // What arrived at the service: the two reads, one from each server state, and no write.
    let arrived: Vec<(String, String)> = sonarr
        .received_requests()
        .await
        .unwrap()
        .iter()
        .map(|r| (r.method.to_string(), r.url.path().to_string()))
        .collect();
    let read = ("GET".to_string(), "/api/v3/series".to_string());
    assert_eq!(arrived, [read.clone(), read]);

    // And the record beside the file says the same: four refusals that were not sent, two
    // reads that were.
    let log = std::fs::read_to_string(dir.path().join("evidence").join("live-guard.jsonl")).unwrap();
    let records: Vec<mediarr_http::AuditRecord> =
        log.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(records.len(), 6, "{log}");
    assert!(records.iter().all(|r| r.guard == "SONARR"), "{log}");
    assert_eq!(records.iter().filter(|r| r.outcome == "rejected" && !r.sent).count(), 4, "{log}");
    assert_eq!(records.iter().filter(|r| r.outcome == "allowed" && r.sent).count(), 2, "{log}");
}

/// Puts `overrides` on the database under test: on PostgreSQL the test's own schema, given as
/// the environment would give it, so that no run opens a database of the other engine. The
/// returned database has to be held for as long as it is used.
async fn on_the_engine_under_test(overrides: &mut Overrides) -> Option<mediarr_testkit::TestDb> {
    match mediarr_testkit::backend_under_test() {
        mediarr_db::Backend::Sqlite => None,
        mediarr_db::Backend::Postgres => {
            let database = mediarr_testkit::TestDb::empty().await;
            let mediarr_db::DbConfig::Postgres { url, schema } = database.config().clone() else {
                panic!("the PostgreSQL test database has a PostgreSQL configuration")
            };
            (overrides.postgres_url, overrides.postgres_schema) = (Some(url), schema);
            Some(database)
        }
    }
}
