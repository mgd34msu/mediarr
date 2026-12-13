//! The HTTP surface: API routes, error shape and the embedded web interface.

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
    (router(AppState::new(settings)), dir)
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
