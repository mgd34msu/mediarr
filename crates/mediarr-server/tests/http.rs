//! The HTTP surface: API routes, error shape and the embedded web interface.

#![allow(clippy::disallowed_methods)] // Tests build fixtures with std::fs directly.

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use clap::Parser;
use http_body_util::BodyExt;
use mediarr_server::{AppState, Settings, router};
use tower::ServiceExt;

fn app(extra: &[&str]) -> (axum::Router, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut args = vec!["mediarr", "--data-dir", dir.path().to_str().unwrap()];
    args.extend_from_slice(extra);
    let settings = Settings::try_parse_from(args).unwrap();
    (router(AppState::new(settings).unwrap()), dir)
}

fn state(extra: &[&str]) -> (AppState, tempfile::TempDir) {
    let dir = tempfile::tempdir().unwrap();
    let mut args = vec!["mediarr", "--data-dir", dir.path().to_str().unwrap()];
    args.extend_from_slice(extra);
    (AppState::new(Settings::try_parse_from(args).unwrap()).unwrap(), dir)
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

/// Safe mode is one switch: the same flag closes the filesystem gate and the outbound client.
#[tokio::test]
async fn safe_mode_closes_the_filesystem_and_outbound_writes_together() {
    let (elsewhere, _declared) = witness().await;
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("library-file.mkv");
    std::fs::write(&file, b"original").unwrap();
    let post =
        || mediarr_http::Request::post(&format!("{}/command", elsewhere.uri())).unwrap().json(&1).unwrap();

    let (safe, _dir) = state(&["--safe-mode"]);
    assert!(safe.fs().write(&file, b"changed").await.unwrap_err().is_safe_mode());
    assert!(safe.fs().remove_file(&file).await.unwrap_err().is_safe_mode());
    refused_by_safe_mode(safe.http().execute(post()).await);
    for method in ["PUT", "PATCH", "DELETE"] {
        let request = mediarr_http::Request::new(method.parse().unwrap(), &elsewhere.uri()).unwrap();
        refused_by_safe_mode(safe.http().execute(request).await);
    }
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    // A service on this machine that nobody registered is not even read: download clients
    // change state on GET.
    refused_by_safe_mode(safe.http().get(&format!("{}/api?mode=pause", elsewhere.uri())).await);
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
    // The application can still write its own data.
    safe.fs().write(&safe.fs().app_data().join("own.txt"), b"ok").await.unwrap();
    assert_eq!(std::fs::read(safe.fs().app_data().join("own.txt")).unwrap(), b"ok");

    let (normal, _dir) = state(&[]);
    normal.http().execute(post()).await.unwrap();
    let arrived = elsewhere.received_requests().await.unwrap();
    assert_eq!(arrived.len(), 1, "without safe mode the same request is sent");
    assert_eq!((arrived[0].method.as_str(), arrived[0].url.path()), ("POST", "/command"));
    normal.fs().write(&file, b"changed").await.unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), b"changed");
}

async fn get(app: &axum::Router, path: &str) -> (StatusCode, axum::http::HeaderMap, Vec<u8>) {
    let response = app.clone().oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
    let (parts, body) = response.into_parts();
    (parts.status, parts.headers, body.collect().await.unwrap().to_bytes().to_vec())
}

#[tokio::test]
async fn ping_answers() {
    let (app, _dir) = app(&[]);
    let (status, _, body) = get(&app, "/api/v1/ping").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap(),
        serde_json::json!({ "status": "OK" })
    );
}

#[tokio::test]
async fn status_reports_version_and_safe_mode_off_by_default() {
    let (app, _dir) = app(&[]);
    let (status, headers, body) = get(&app, "/api/v1/system/status").await;
    assert_eq!(status, StatusCode::OK);
    assert!(headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("application/json"));
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(json["appName"], "Mediarr");
    assert_eq!(json["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(json["safeMode"], false);
    assert!(json["startedAt"].as_str().unwrap().parse::<chrono::DateTime<chrono::Utc>>().is_ok());
}

#[tokio::test]
async fn status_reports_safe_mode_when_enabled() {
    for flag in [&["--safe-mode"][..], &["--safe-mode", "true"][..], &["--safe-mode=true"][..]] {
        let (app, _dir) = app(flag);
        let (_, _, body) = get(&app, "/api/v1/system/status").await;
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["safeMode"], true, "{flag:?}");
    }
}

#[tokio::test]
async fn unknown_api_path_is_a_json_404_not_the_web_interface() {
    let (app, _dir) = app(&[]);
    let (status, headers, body) = get(&app, "/api/v1/does/not/exist").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("application/json"));
    let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(json["message"].as_str().unwrap().contains("/does/not/exist"));
}

#[tokio::test]
async fn web_interface_is_served_at_root_and_for_client_routes() {
    let (app, _dir) = app(&[]);
    for path in ["/", "/movies", "/settings/indexers"] {
        let (status, headers, body) = get(&app, path).await;
        assert_eq!(status, StatusCode::OK, "{path}");
        assert!(headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("text/html"), "{path}");
        assert_eq!(headers[header::CACHE_CONTROL], "no-cache");
        assert!(String::from_utf8(body).unwrap().contains(r#"<div id="root">"#), "{path}");
    }
}

#[tokio::test]
async fn built_assets_are_served_with_long_cache_and_missing_assets_are_404() {
    let (app, _dir) = app(&[]);
    let (_, _, index) = get(&app, "/").await;
    let index = String::from_utf8(index).unwrap();
    let start = index.find("/assets/").expect("index.html references a built asset");
    let end = index[start..].find('"').unwrap() + start;
    let asset = &index[start..end];

    let (status, headers, body) = get(&app, asset).await;
    assert_eq!(status, StatusCode::OK, "{asset}");
    assert!(!body.is_empty());
    assert!(headers[header::CACHE_CONTROL].to_str().unwrap().contains("immutable"));

    let (status, _, _) = get(&app, "/assets/missing-file.js").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let (status, _, _) = get(&app, "/robots.txt").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
}

/// A data directory that holds imported data stays in safe mode whatever the command line says.
#[tokio::test]
async fn a_marked_data_directory_is_always_in_safe_mode() {
    let outside = tempfile::tempdir().unwrap();
    let file = outside.path().join("library-file.mkv");
    std::fs::write(&file, b"original").unwrap();
    let (elsewhere, _declared) = witness().await;

    for flags in [&[][..], &["--safe-mode=false"][..]] {
        let dir = tempfile::tempdir().unwrap();
        std::fs::write(dir.path().join(mediarr_server::SAFE_MODE_MARKER), b"").unwrap();
        let mut args = vec!["mediarr", "--data-dir", dir.path().to_str().unwrap()];
        args.extend_from_slice(flags);
        let state = AppState::new(Settings::try_parse_from(args).unwrap()).unwrap();
        assert!(state.fs().safe_mode(), "{flags:?}");
        assert!(state.settings().safe_mode, "{flags:?}");
        assert!(state.fs().write(&file, b"changed").await.unwrap_err().is_safe_mode(), "{flags:?}");
        let post = mediarr_http::Request::post(&format!("{}/command", elsewhere.uri())).unwrap();
        refused_by_safe_mode(state.http().execute(post).await);
        refused_by_safe_mode(state.http().get(&format!("{}/", elsewhere.uri())).await);
        let (_, _, body) = get(&router(state), "/api/v1/system/status").await;
        let json: serde_json::Value = serde_json::from_slice(&body).unwrap();
        assert_eq!(json["safeMode"], true, "{flags:?}");
    }
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    // The server that would have answered saw none of the four requests.
    assert!(elsewhere.received_requests().await.unwrap().is_empty());
}

#[test]
fn a_filesystem_root_is_not_accepted_as_data_directory() {
    let settings = Settings::try_parse_from(["mediarr", "--data-dir", "/", "--safe-mode"]).unwrap();
    assert!(matches!(AppState::new(settings), Err(mediarr_server::StartError::DataDirIsRoot(_))));
}
