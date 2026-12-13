//! The stored log: records kept in the database, and the log files.

use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_core::logs::{LogFile, LogQuery, LogRecord};
use mediarr_core::media::library::Page;

use super::{ApiError, ApiResult, Path, Query};

/// Records, newest first.
pub async fn list(State(core): State<Core>, Query(query): Query<LogQuery>) -> ApiResult<Page<LogRecord>> {
    // What was reported just before asking is part of the answer.
    core.logs().flush().await;
    Ok(Json(core.logs().list(&query).await?))
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Cleared {
    pub removed: u64,
}

/// Deletes every record from the database. The log files are kept.
pub async fn clear(State(core): State<Core>) -> ApiResult<Cleared> {
    Ok(Json(Cleared { removed: core.logs().clear().await? }))
}

pub async fn files(State(core): State<Core>) -> ApiResult<Vec<LogFile>> {
    core.logs().flush().await;
    Ok(Json(core.logs().files().await?))
}

/// One log file, as text. Only a name from the list is accepted.
pub async fn file(State(core): State<Core>, Path(name): Path<String>) -> Result<Response, ApiError> {
    core.logs().flush().await;
    let text = core.logs().read_file(&name).await?;
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}
