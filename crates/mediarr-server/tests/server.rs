//! How the server starts and what it lets in: configuration, safe mode, the web interface, the
//! URL base, and the checks every request passes.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs.

use axum::http::{Method, StatusCode, header};
use clap::Parser;
use mediarr_apptest::{App, shown};
use mediarr_core::config::{LogLevel, Overrides};
use mediarr_server::{Cli, StartError};
use serde_json::json;

#[test]
fn every_option_can_be_given_on_the_command_line() {
    let cli = Cli::try_parse_from([
        "mediarr",
        "--config",
        "/etc/mediarr.toml",
        "--bind",
        "::1",
        "--port",
        "9000",
        "--url-base",
        "/mediarr",
        "--allowed-host",
        "media.example,nas.lan",
        "--allowed-host",
        "other.example",
        "--data-dir",
        "/srv/mediarr",
        "--postgres-url",
        "postgres://u:p@db/mediarr",
        "--postgres-schema",
        "app",
        "--sqlite-path",
        "x.db",
        "--log-level",
        "debug",
        "--safe-mode",
        "--workers",
        "2",
    ])
    .unwrap();
    let overrides = cli.overrides();
    assert_eq!(overrides.config_file.as_deref(), Some(std::path::Path::new("/etc/mediarr.toml")));
    assert_eq!(overrides.bind, Some("::1".parse().unwrap()));
    assert_eq!((overrides.port, overrides.workers, overrides.safe_mode), (Some(9000), Some(2), Some(true)));
    assert_eq!(overrides.url_base.as_deref(), Some("/mediarr"));
    assert_eq!(
        overrides.allowed_hosts,
        Some(vec!["media.example".into(), "nas.lan".into(), "other.example".into()])
    );
    assert_eq!(overrides.data_dir.as_deref(), Some(std::path::Path::new("/srv/mediarr")));
    assert_eq!(overrides.postgres_url.as_deref(), Some("postgres://u:p@db/mediarr"));
    assert_eq!(overrides.postgres_schema.as_deref(), Some("app"));
    assert_eq!(overrides.sqlite_path.as_deref(), Some(std::path::Path::new("x.db")));
    assert_eq!(overrides.log_level, Some(LogLevel::Debug));

    // Nothing given means nothing overridden: the file and the defaults decide.
    assert_eq!(Cli::try_parse_from(["mediarr"]).unwrap().overrides(), Overrides::default());
    for (flags, expected) in [
        (&["--safe-mode"][..], Some(true)),
        (&["--safe-mode", "true"][..], Some(true)),
        (&["--safe-mode=false"][..], Some(false)),
    ] {
        let mut args = vec!["mediarr"];
        args.extend_from_slice(flags);
        assert_eq!(Cli::try_parse_from(args).unwrap().overrides().safe_mode, expected, "{flags:?}");
    }
    for bad in [
        &["--port", "70000"][..],
        &["--bind", "everywhere"][..],
        &["--log-level", "loud"][..],
        &["--workers", "-1"][..],
    ] {
        let mut args = vec!["mediarr"];
        args.extend_from_slice(bad);
        assert!(Cli::try_parse_from(args).is_err(), "{bad:?}");
    }
    // The connection URL holds a password; help and errors never print what the environment holds.
    let help = <Cli as clap::CommandFactory>::command().render_long_help().to_string();
    assert!(help.contains("MEDIARR_POSTGRES_URL") && help.contains("MEDIARR_SAFE_MODE"), "{help}");
}

#[tokio::test]
async fn the_configuration_file_in_the_data_directory_is_used() {
    let dir = mediarr_testkit::scratch();
    std::fs::write(
        dir.path().join("config.toml"),
        "safe-mode = true\nworkers = 2\n[server]\nurl-base = \"apps/mediarr/\"\n",
    )
    .unwrap();
    let mut overrides = Overrides { data_dir: Some(dir.path().to_path_buf()), ..Default::default() };
    // On the database under test: on PostgreSQL the test's own, given as the environment
    // would give it, so that no run opens a database of the other engine.
    let _database = match mediarr_testkit::backend_under_test() {
        mediarr_db::Backend::Sqlite => None,
        mediarr_db::Backend::Postgres => {
            let database = mediarr_testkit::TestDb::empty().await;
            let mediarr_db::DbConfig::Postgres { url, schema } = database.config().clone() else {
                panic!("the PostgreSQL test database has a PostgreSQL configuration")
            };
            (overrides.postgres_url, overrides.postgres_schema) = (Some(url), schema);
            Some(database)
        }
    };
    let core = mediarr_server::open(&overrides, mediarr_server::media_modules()).await.unwrap();
    assert!(core.config().safe_mode && core.fs().safe_mode());
    assert_eq!((core.config().workers, core.config().url_base.as_str()), (2, "/apps/mediarr"));
    core.shutdown(std::time::Duration::from_secs(5)).await;

    std::fs::write(dir.path().join("config.toml"), "sfe-mode = true\n").unwrap();
    let refused = mediarr_server::open(&overrides, mediarr_server::media_modules()).await.unwrap_err();
    assert!(refused.to_string().contains("sfe-mode"), "{refused}");
}

/// Panics unless `outcome` is a refusal by safe mode of a destination nobody registered.
#[track_caller]
fn refused_by_safe_mode(outcome: Result<mediarr_http::Response, mediarr_http::Error>) {
    match outcome {
        Err(mediarr_http::Error::Refused { guard, reason, .. }) => {
            assert_eq!(guard, "safe-mode", "refused by another guard, because: {reason}");
            assert!(reason.contains("only registered services are contacted on this machine"), "{reason}");
        }
        other => panic!("must be refused by safe mode: {other:?}"),
    }
}

/// A server on this machine that answers everything and remembers what arrived. It is
/// declared a disposable test service for as long as the second value is held, so that the
/// rule protecting the user's real services has nothing to say about it and what the tests
/// see is safe mode's doing alone.
async fn witness() -> (wiremock::MockServer, mediarr_http::disposable::Declared) {
    let server = wiremock::MockServer::start().await;
    wiremock::Mock::given(wiremock::matchers::any())
        .respond_with(wiremock::ResponseTemplate::new(200))
        .mount(&server)
        .await;
    let declared = mediarr_http::disposable::declare(*server.address()).unwrap();
    (server, declared)
}

/// Safe mode is one switch: the same setting closes the filesystem gate and the outbound client.
#[tokio::test]
async fn safe_mode_closes_the_filesystem_and_outbound_writes_together() {
    let (elsewhere, _declared) = witness().await;
    let outside = mediarr_testkit::scratch();
    let file = outside.path().join("library-file.mkv");
    std::fs::write(&file, b"original").unwrap();
    let post =
        || mediarr_http::Request::post(&format!("{}/command", elsewhere.uri())).unwrap().json(&1).unwrap();

    let safe = App::safe_mode().await;
    let (fs, http) = (safe.core.fs(), safe.core.http());
    assert!(fs.write(&file, b"changed").await.unwrap_err().is_safe_mode());
    assert!(fs.remove_file(&file).await.unwrap_err().is_safe_mode());
    refused_by_safe_mode(http.execute(post()).await);
    for method in ["PUT", "PATCH", "DELETE"] {
        let request = mediarr_http::Request::new(method.parse().unwrap(), &elsewhere.uri()).unwrap();
        refused_by_safe_mode(http.execute(request).await);
    }
    // A service on this machine that nobody registered is not even read: download clients
    // change state on GET.
    refused_by_safe_mode(http.get(&format!("{}/api?mode=pause", elsewhere.uri())).await);
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    // The application can still write its own data.
    fs.write(&fs.app_data().join("own.txt"), b"ok").await.unwrap();
    assert_eq!(std::fs::read(fs.app_data().join("own.txt")).unwrap(), b"ok");

    // The interface is told, the health page says so, and a library folder can be added
    // without the usual write test touching it.
    assert_eq!(safe.get("/api/v1/system/status").await.expect(StatusCode::OK)["safeMode"], true);
    let health = safe.until("/api/v1/health", |h| !h.as_array().unwrap().is_empty()).await;
    assert!(health[0]["message"].as_str().unwrap().to_lowercase().contains("safe mode"), "{health}");
    let library = safe.folder("library");
    std::fs::write(library.join("film.mkv"), b"film").unwrap();
    safe.post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": shown(&library) }))
        .await
        .expect(StatusCode::CREATED);
    let names: Vec<_> = std::fs::read_dir(&library).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert_eq!(names, vec![std::ffi::OsString::from("film.mkv")]);
    safe.stop().await;

    let normal = App::start().await;
    normal.core.http().execute(post()).await.unwrap();
    let arrived = elsewhere.received_requests().await.unwrap();
    assert_eq!(arrived.len(), 1, "without safe mode the same request is sent");
    assert_eq!((arrived[0].method.as_str(), arrived[0].url.path()), ("POST", "/command"));
    normal.core.fs().write(&file, b"changed").await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"changed");
    normal.stop().await;
}

/// A data directory that holds imported data stays in safe mode whatever the command line says.
#[tokio::test]
async fn a_marked_data_directory_is_always_in_safe_mode() {
    let outside = mediarr_testkit::scratch();
    let file = outside.path().join("library-file.mkv");
    std::fs::write(&file, b"original").unwrap();
    let (elsewhere, _declared) = witness().await;

    for asked in [None, Some(false)] {
        let app = App::with(
            |o| {
                o.safe_mode = asked;
                let data = o.data_dir.clone().unwrap();
                std::fs::create_dir_all(&data).unwrap();
                std::fs::write(data.join(mediarr_server::SAFE_MODE_MARKER), b"").unwrap();
            },
            mediarr_server::media_modules(),
        )
        .await;
        assert!(app.core.fs().safe_mode() && app.core.config().safe_mode, "{asked:?}");
        assert!(app.core.fs().write(&file, b"changed").await.unwrap_err().is_safe_mode(), "{asked:?}");
        let post = mediarr_http::Request::post(&format!("{}/command", elsewhere.uri())).unwrap();
        refused_by_safe_mode(app.core.http().execute(post).await);
        refused_by_safe_mode(app.core.http().get(&format!("{}/", elsewhere.uri())).await);
        assert_eq!(
            app.get("/api/v1/system/status").await.expect(StatusCode::OK)["safeMode"],
            true,
            "{asked:?}"
        );
        app.stop().await;
    }
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    // The server that would have answered saw none of the four requests.
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

/// A configuration file named at start is the one a backup holds a copy of, with its secrets
/// removed: not a `config.toml` that happens to lie in the data directory.
#[tokio::test]
async fn a_backup_holds_the_configuration_file_the_application_was_started_with() {
    let dir = mediarr_testkit::scratch();
    let (data, file) = (dir.path().join("data"), dir.path().join("elsewhere.toml"));
    std::fs::create_dir(&data).unwrap();
    std::fs::write(&file, "workers = 2\n").unwrap();
    std::fs::write(data.join("config.toml"), "workers = 3\n").unwrap();
    let mut overrides =
        Overrides { data_dir: Some(data.clone()), config_file: Some(file), ..Default::default() };
    let _database = on_the_engine_under_test(&mut overrides).await;
    let core = mediarr_server::open(&overrides, mediarr_server::media_modules()).await.unwrap();
    assert_eq!(core.config().workers, 2);
    let backup = core.backups().create(mediarr_core::backups::BackupKind::Manual).await.unwrap();
    let manifest = core.backups().manifest(backup.id).await.unwrap();
    assert_eq!(manifest.config, mediarr_core::backups::ConfigCopy::SecretsRemoved);
    core.shutdown(std::time::Duration::from_secs(5)).await;

    // Started without one named, the file in the data directory is the one.
    let mut overrides = Overrides { data_dir: Some(data), ..Default::default() };
    let _other = on_the_engine_under_test(&mut overrides).await;
    let core = mediarr_server::open(&overrides, mediarr_server::media_modules()).await.unwrap();
    assert_eq!(core.config().workers, 3);
    let backup = core.backups().create(mediarr_core::backups::BackupKind::Manual).await.unwrap();
    assert_eq!(
        core.backups().manifest(backup.id).await.unwrap().config,
        mediarr_core::backups::ConfigCopy::SecretsRemoved
    );
    core.shutdown(std::time::Duration::from_secs(5)).await;
}

/// In safe mode the data directory may be made, and nothing else outside it: a data directory
/// whose parent is missing is refused with a message that says so, and nothing is created.
#[tokio::test]
async fn in_safe_mode_a_data_directory_whose_parent_is_missing_is_refused_and_nothing_is_made() {
    let root = mediarr_testkit::scratch();
    let data = root.path().join("missing").join("data");
    let overrides = Overrides { data_dir: Some(data.clone()), safe_mode: Some(true), ..Default::default() };
    let refused = mediarr_server::open(&overrides, mediarr_server::media_modules()).await.unwrap_err();
    assert!(
        matches!(&refused, StartError::DataDirParentMissing(at) if at.ends_with("missing/data")),
        "{refused:?}"
    );
    assert!(refused.to_string().contains("the directory that is to hold it does not exist"), "{refused}");
    assert_eq!(std::fs::read_dir(root.path()).unwrap().count(), 0);
}

#[tokio::test]
async fn a_filesystem_root_is_not_accepted_as_data_directory() {
    let overrides = Overrides { data_dir: Some("/".into()), ..Default::default() };
    let refused = mediarr_server::open(&overrides, mediarr_server::media_modules()).await.unwrap_err();
    assert!(matches!(refused, StartError::DataDirIsRoot(_)), "{refused}");
}

#[tokio::test]
async fn the_web_interface_is_served_at_the_root_and_for_client_routes() {
    let app = App::start().await;
    for path in ["/", "/movies", "/settings/indexers", "/index.html"] {
        let reply = app.get(path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        assert!(reply.headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"), "{path}");
        assert_eq!(reply.headers[header::CACHE_CONTROL], "no-cache");
        // Pages load nothing from anywhere else and cannot be framed by another site.
        let policy = reply.headers[header::CONTENT_SECURITY_POLICY].to_str().unwrap();
        assert!(
            policy.contains("default-src 'self'") && policy.contains("frame-ancestors 'none'"),
            "{policy}"
        );
        assert_eq!(reply.headers[header::X_FRAME_OPTIONS], "DENY");
        assert_eq!(reply.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");
        let page = reply.text();
        assert!(page.contains(r#"<div id="root">"#), "{path}");
        assert!(page.contains(r#"<meta name="mediarr-url-base" content="" />"#), "{path}");
    }

    let index = app.get("/").await.text();
    let start = index.find("/assets/").expect("the page references a built asset");
    let end = index[start..].find('"').unwrap() + start;
    let asset = app.get(&index[start..end]).await;
    assert_eq!(asset.status, StatusCode::OK);
    assert!(!asset.body.is_empty());
    assert!(asset.headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));
    assert_eq!(asset.headers[header::X_CONTENT_TYPE_OPTIONS], "nosniff");

    assert_eq!(app.get("/assets/missing-file.js").await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/robots.txt").await.status, StatusCode::NOT_FOUND);
    app.stop().await;
}

#[tokio::test]
async fn under_a_url_base_everything_lives_below_it() {
    let app = App::with(|o| o.url_base = Some("apps/mediarr/".into()), mediarr_server::media_modules()).await;
    assert_eq!(app.get("/apps/mediarr/api/v1/ping").await.expect(StatusCode::OK), json!({ "status": "OK" }));
    assert_eq!(
        app.get("/apps/mediarr/api/v1/system/status").await.expect(StatusCode::OK)["urlBase"],
        "/apps/mediarr"
    );
    assert_eq!(app.get("/apps/mediarr/api/v1/nothing").await.error(StatusCode::NOT_FOUND), "not_found");

    // Outside the base there is nothing, except a pointer from the bare address.
    assert_eq!(app.get("/api/v1/ping").await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/movies").await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/apps/mediarrx/api/v1/ping").await.status, StatusCode::NOT_FOUND);
    assert_eq!(app.get("/apps/api/v1/ping").await.status, StatusCode::NOT_FOUND);
    // Query strings survive the trip, and so do the checks every request passes.
    assert_eq!(app.get("/apps/mediarr/api/v1/command?finished=0").await.status, StatusCode::OK);
    assert_eq!(
        app.get("/apps/mediarr/api/v1/command?finished=many").await.error(StatusCode::BAD_REQUEST),
        "invalid"
    );
    let foreign = app
        .send(with_headers(
            Method::POST,
            "/apps/mediarr/api/v1/tag",
            Some(&json!({ "label": "x" })),
            &[("origin", "http://evil.example")],
        ))
        .await;
    assert_eq!(foreign.error(StatusCode::FORBIDDEN), "refused");
    let renamed = app
        .send(with_headers(Method::GET, "/apps/mediarr/api/v1/ping", None, &[("host", "evil.example")]))
        .await;
    assert_eq!(renamed.error(StatusCode::MISDIRECTED_REQUEST), "refused");
    let home = app.get("/").await;
    assert_eq!(home.status, StatusCode::TEMPORARY_REDIRECT);
    assert_eq!(home.headers[header::LOCATION], "/apps/mediarr/");

    for path in ["/apps/mediarr", "/apps/mediarr/", "/apps/mediarr/movies/12"] {
        let reply = app.get(path).await;
        assert_eq!(reply.status, StatusCode::OK, "{path}");
        let page = reply.text();
        assert!(page.contains(r#"<meta name="mediarr-url-base" content="/apps/mediarr" />"#), "{path}");
        assert!(!page.contains("=\"./") && !page.contains("=\"/assets/"), "{path}: {page}");
        let start =
            page.find("/apps/mediarr/assets/").expect("the page references a built asset below the base");
        let end = page[start..].find('"').unwrap() + start;
        assert_eq!(app.get(&page[start..end]).await.status, StatusCode::OK, "{path}");
    }
    app.stop().await;
}

fn with_headers(
    method: Method,
    path: &str,
    body: Option<&serde_json::Value>,
    headers: &[(&'static str, &str)],
) -> axum::http::Request<axum::body::Body> {
    let mut request = App::request(method, path, body);
    for (name, value) in headers {
        if value.is_empty() {
            request.headers_mut().remove(*name);
        } else {
            request.headers_mut().insert(*name, value.parse().unwrap());
        }
    }
    request
}

/// A site that points a name of its own at this server's address would be same-origin with it.
/// The server answers only to addresses, `localhost` and the names it was given.
#[tokio::test]
async fn the_server_answers_only_to_its_own_names() {
    let app =
        App::with(|o| o.allowed_hosts = Some(vec!["Media.Example".into()]), mediarr_server::media_modules())
            .await;
    for host in [
        "localhost",
        "localhost:7979",
        "127.0.0.1:7979",
        "192.168.1.20",
        "[::1]:7979",
        "media.example",
        "MEDIA.example:443",
    ] {
        let reply = app.send(with_headers(Method::GET, "/api/v1/ping", None, &[("host", host)])).await;
        assert_eq!(reply.status, StatusCode::OK, "{host}");
    }
    for host in [
        "evil.example",
        "evil.example:7979",
        "media.example.evil.example",
        "localhost.evil.example",
        "127.0.0.1.nip.io",
    ] {
        for path in ["/api/v1/ping", "/api/v1/tag", "/", "/assets/x.js"] {
            let reply = app.send(with_headers(Method::GET, path, None, &[("host", host)])).await;
            assert_eq!(reply.error(StatusCode::MISDIRECTED_REQUEST), "refused", "{host} {path}");
            assert!(reply.json()["message"].as_str().unwrap().contains("allowed-hosts"), "{host}");
        }
        let created = app
            .send(with_headers(
                Method::POST,
                "/api/v1/tag",
                Some(&json!({ "label": "x" })),
                &[("host", host)],
            ))
            .await;
        assert_eq!(created.error(StatusCode::MISDIRECTED_REQUEST), "refused", "{host}");
    }
    for host in ["", "a b", "user@localhost"] {
        let reply = app.send(with_headers(Method::GET, "/api/v1/ping", None, &[("host", host)])).await;
        assert_eq!(reply.error(StatusCode::BAD_REQUEST), "refused", "{host:?}");
    }
    assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK), json!([]));
    app.stop().await;

    let open = App::with(|o| o.allowed_hosts = Some(vec!["*".into()]), mediarr_server::media_modules()).await;
    let reply =
        open.send(with_headers(Method::GET, "/api/v1/ping", None, &[("host", "anything.example")])).await;
    assert_eq!(reply.status, StatusCode::OK);
    open.stop().await;
}

/// Browsers send requests wherever a page tells them to. A request that changes something is
/// only taken from this server's own pages or from a program.
#[tokio::test]
async fn pages_of_other_sites_cannot_change_anything() {
    let app = App::start().await;
    let tag = json!({ "label": "x" });
    for headers in [
        &[("origin", "http://evil.example")][..],
        &[("origin", "http://localhost:9999")][..],
        &[("origin", "https://localhost:7979"), ("sec-fetch-site", "cross-site")][..],
        &[("origin", "null")][..],
        &[("sec-fetch-site", "cross-site")][..],
        &[("sec-fetch-site", "same-site")][..],
    ] {
        let post = app.send(with_headers(Method::POST, "/api/v1/tag", Some(&tag), headers)).await;
        assert_eq!(post.error(StatusCode::FORBIDDEN), "refused", "{headers:?}");
        let delete = app.send(with_headers(Method::DELETE, "/api/v1/tag/1", None, headers)).await;
        assert_eq!(delete.error(StatusCode::FORBIDDEN), "refused", "{headers:?}");
        // The form a page can send without the browser asking first.
        let mut simple = with_headers(Method::POST, "/api/v1/command", None, headers);
        simple.headers_mut().insert(header::CONTENT_TYPE, "text/plain".parse().unwrap());
        *simple.body_mut() = axum::body::Body::from(r#"{"name":"Housekeeping"}"#);
        assert_eq!(app.send(simple).await.error(StatusCode::FORBIDDEN), "refused", "{headers:?}");
    }
    assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK), json!([]));
    assert!(
        app.get("/api/v1/command")
            .await
            .expect(StatusCode::OK)
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["name"] != "Housekeeping")
    );

    // Its own pages, and programs, can.
    for headers in [
        &[("origin", "http://localhost:7979")][..],
        &[("origin", "http://localhost:7979"), ("sec-fetch-site", "same-origin")][..],
        &[][..],
    ] {
        let created = app
            .send(with_headers(Method::POST, "/api/v1/tag", Some(&tag), headers))
            .await
            .expect(StatusCode::CREATED);
        app.delete(&format!("/api/v1/tag/{}", created["id"])).await.expect(StatusCode::NO_CONTENT);
    }
    // Reading is not refused by this check: without permission from the server, the browser
    // does not let a page of another site see the answer.
    let read =
        app.send(with_headers(Method::GET, "/api/v1/tag", None, &[("origin", "http://evil.example")])).await;
    assert_eq!(read.status, StatusCode::OK);
    assert!(!read.headers.contains_key(header::ACCESS_CONTROL_ALLOW_ORIGIN));
    app.stop().await;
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
