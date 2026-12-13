//! The stored log: records kept in the database, and the log files.

use axum::Json;
use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_core::logs::{LogFile, LogQuery, LogRecord};
use mediarr_core::media::library::Page;

use super::{ApiError, ApiResult, Path, Query, answers};

/// A page of log records, under one name for the description.
type LogRecordPage = Page<LogRecord>;

/// One page of the records in the database, newest first.
#[utoipa::path(
    get,
    path = "/log",
    operation_id = "listLogRecords",
    tag = "Logs",
    params(LogQuery),
    responses(
        (status = 200, description = "One page of records", body = LogRecordPage),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn list(State(core): State<Core>, Query(query): Query<LogQuery>) -> ApiResult<Page<LogRecord>> {
    // What was reported just before asking is part of the answer.
    core.logs().flush().await;
    Ok(Json(core.logs().list(&query).await?))
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Cleared {
    /// How many records were deleted.
    pub removed: u64,
}

/// Deletes every record from the database.
///
/// The log files are kept.
#[utoipa::path(
    delete,
    path = "/log",
    operation_id = "clearLogRecords",
    tag = "Logs",
    responses(
        (status = 200, description = "How much was deleted", body = Cleared),
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn clear(State(core): State<Core>) -> ApiResult<Cleared> {
    Ok(Json(Cleared { removed: core.logs().clear().await? }))
}

/// The log files, newest first.
#[utoipa::path(
    get,
    path = "/log/file",
    operation_id = "listLogFiles",
    tag = "Logs",
    responses((status = 200, description = "The log files", body = [LogFile]), answers::Internal)
)]
pub async fn files(State(core): State<Core>) -> ApiResult<Vec<LogFile>> {
    core.logs().flush().await;
    Ok(Json(core.logs().files().await?))
}

/// One log file, as text.
///
/// Only a name from the list of log files is accepted.
#[utoipa::path(
    get,
    path = "/log/file/{name}",
    operation_id = "getLogFile",
    tag = "Logs",
    params(("name", description = "Name of the file, exactly as the list of log files gives it")),
    responses(
        (status = 200, description = "The file's contents", body = String, content_type = "text/plain"),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn file(State(core): State<Core>, Path(name): Path<String>) -> Result<Response, ApiError> {
    core.logs().flush().await;
    let text = core.logs().read_file(&name).await?;
    Ok(([(header::CONTENT_TYPE, "text/plain; charset=utf-8")], text).into_response())
}
