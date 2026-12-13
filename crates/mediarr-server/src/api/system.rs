//! System endpoints.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};

use crate::AppState;

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Pong {
    pub status: &'static str,
}

pub async fn ping() -> Json<Pong> {
    Json(Pong { status: "OK" })
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    pub app_name: &'static str,
    pub version: &'static str,
    pub safe_mode: bool,
    pub started_at: DateTime<Utc>,
    pub os: &'static str,
    pub arch: &'static str,
}

pub async fn status(State(state): State<AppState>) -> Json<SystemStatus> {
    Json(SystemStatus {
        app_name: "Mediarr",
        version: env!("CARGO_PKG_VERSION"),
        safe_mode: state.fs().safe_mode(),
        started_at: state.started_at(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
    })
}
