//! System endpoints.

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::health::HealthIssue;
use mediarr_core::media::MediaTypeDescriptor;

use super::{ApiResult, answers};

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Pong {
    /// Always `OK`.
    pub status: &'static str,
}

/// Answers when the server is up.
#[utoipa::path(
    get,
    path = "/ping",
    operation_id = "ping",
    tag = "System",
    responses((status = 200, description = "The server is up", body = Pong))
)]
pub async fn ping() -> Json<Pong> {
    Json(Pong { status: "OK" })
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SystemStatus {
    pub app_name: &'static str,
    pub version: &'static str,
    pub safe_mode: bool,
    /// Services that are read-only for this process whatever its settings say (the live
    /// environment file).
    pub read_only_services: Vec<String>,
    pub started_at: DateTime<Utc>,
    pub os: &'static str,
    pub arch: &'static str,
    /// `sqlite` or `postgres`.
    pub database_engine: &'static str,
    pub database_version: String,
    pub data_dir: String,
    /// Path the application is served under; empty when it is served at the root.
    pub url_base: String,
    pub media_types: Vec<MediaTypeDescriptor>,
}

/// What is running: version, platform, database, safe mode and the media types.
#[utoipa::path(
    get,
    path = "/system/status",
    operation_id = "getSystemStatus",
    tag = "System",
    responses((status = 200, description = "The running application", body = SystemStatus), answers::Internal)
)]
pub async fn status(State(core): State<Core>) -> ApiResult<SystemStatus> {
    let database_engine = match core.db().backend() {
        mediarr_db::Backend::Sqlite => "sqlite",
        mediarr_db::Backend::Postgres => "postgres",
    };
    Ok(Json(SystemStatus {
        app_name: "Mediarr",
        version: env!("CARGO_PKG_VERSION"),
        safe_mode: core.fs().safe_mode(),
        read_only_services: core.http().policy().guard_labels().into_iter().map(str::to_string).collect(),
        started_at: core.started_at(),
        os: std::env::consts::OS,
        arch: std::env::consts::ARCH,
        database_engine,
        database_version: core.db().server_version().await.map_err(mediarr_core::Error::from)?,
        data_dir: core.fs().app_data().display().to_string(),
        url_base: core.config().url_base.clone(),
        media_types: core.media_types().descriptors(),
    }))
}

/// The media types this server knows, each with what the interface needs to give it an area.
#[utoipa::path(
    get,
    path = "/mediatype",
    operation_id = "listMediaTypes",
    tag = "System",
    responses((status = 200, description = "The media types, in a fixed order", body = [MediaTypeDescriptor]))
)]
pub async fn media_types(State(core): State<Core>) -> Json<Vec<MediaTypeDescriptor>> {
    Json(core.media_types().descriptors())
}

/// The issues found by the most recent run of each health check.
#[utoipa::path(
    get,
    path = "/health",
    operation_id = "listHealthIssues",
    tag = "System",
    responses((status = 200, description = "What needs attention, most severe first; empty when all is well", body = [HealthIssue]))
)]
pub async fn health(State(core): State<Core>) -> Json<Vec<HealthIssue>> {
    Json(core.health().issues())
}

/// This description of the API, as an OpenAPI 3.1 document.
#[utoipa::path(
    get,
    path = "/openapi.json",
    operation_id = "getOpenApi",
    tag = "System",
    responses((status = 200, description = "The OpenAPI document", body = std::collections::BTreeMap<String, serde_json::Value>))
)]
pub async fn openapi_document() -> Json<&'static utoipa::openapi::OpenApi> {
    Json(super::openapi())
}
