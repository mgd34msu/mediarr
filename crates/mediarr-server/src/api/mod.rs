//! JSON API.
//!
//! Every endpoint answers with JSON. Errors have one shape, [`ErrorBody`], with a stable
//! `code` for programs and a `message` for people.

pub mod backups;
pub mod commands;
pub mod events;
pub mod library;
pub mod logs;
pub mod resources;
pub mod system;

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post, put};
use axum::{Json, Router};
use mediarr_core::Core;

pub fn router() -> Router<Core> {
    Router::new()
        .route("/ping", get(system::ping))
        .route("/system/status", get(system::status))
        .route("/mediatype", get(system::media_types))
        .route("/health", get(system::health))
        .route("/diskspace", get(resources::disk_space))
        .route("/events", get(events::connect))
        .route("/tag", get(resources::list_tags).post(resources::create_tag))
        .route("/tag/detail", get(resources::tag_details))
        .route("/tag/{id}", get(resources::get_tag).put(resources::rename_tag).delete(resources::delete_tag))
        .route("/rootfolder", get(resources::list_root_folders).post(resources::add_root_folder))
        .route("/rootfolder/{id}", get(resources::get_root_folder).delete(resources::delete_root_folder))
        .route("/settings", get(resources::settings_sections))
        .route("/settings/{section}", get(resources::get_settings).put(resources::put_settings))
        .route("/command", get(commands::list).post(commands::push))
        .route("/command/names", get(commands::names))
        .route("/command/{id}", get(commands::get).delete(commands::cancel))
        .route("/task", get(commands::tasks))
        .route("/task/{name}", get(commands::task).put(commands::set_task))
        .route("/task/{name}/run", post(commands::run_task))
        .route("/backup", get(backups::list).post(backups::upload))
        .route("/backup/restore", get(backups::pending_restore).delete(backups::cancel_restore))
        .route("/backup/{id}", get(backups::get).delete(backups::delete))
        .route("/backup/{id}/download", get(backups::download))
        .route("/backup/{id}/restore", post(backups::restore))
        .route("/log", get(logs::list).delete(logs::clear))
        .route("/log/file", get(logs::files))
        .route("/log/file/{name}", get(logs::file))
        .route("/library/counts", get(library::counts))
        .route("/library/{media_type}", get(library::list))
        .route("/title", post(library::add_title))
        .route("/title/{id}", get(library::get_title).delete(library::delete_title))
        .route("/title/{id}/tags", put(library::set_tags))
        .route("/title/{id}/version", post(library::add_version))
        .route("/title/{id}/items", post(library::add_items))
        .route("/version/{id}", put(library::update_version).delete(library::delete_version))
        .route("/version/{id}/monitored", put(library::set_monitored))
        .method_not_allowed_fallback(method_not_allowed)
        .fallback(not_found)
}

/// Error body returned by every API endpoint.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    /// Stable identifier of the kind of error: `not_found`, `invalid`, `conflict`,
    /// `safe_mode`, `refused` or `internal`.
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn not_found(message: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, code: "not_found", message: message.into() }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, code: "invalid", message: message.into() }
    }
}

impl From<mediarr_core::Error> for ApiError {
    fn from(error: mediarr_core::Error) -> Self {
        use mediarr_core::Error;
        match &error {
            Error::NotFound(_) => Self::not_found(error.to_string()),
            Error::Invalid(_) => Self::invalid(error.to_string()),
            Error::Conflict(_) => {
                Self { status: StatusCode::CONFLICT, code: "conflict", message: error.to_string() }
            }
            Error::Fs(e) if e.is_safe_mode() => Self {
                status: StatusCode::FORBIDDEN,
                code: "safe_mode",
                message: format!("Safe mode is on, so this was not done: {error}"),
            },
            Error::Http(e) if e.is_refused() => {
                Self { status: StatusCode::FORBIDDEN, code: "refused", message: error.to_string() }
            }
            _ => {
                // What went wrong inside is for the log, not for whoever is asking.
                tracing::error!(error = %error, "request failed with an internal error");
                Self {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    code: "internal",
                    message: "Something went wrong on the server; the log has the details".to_string(),
                }
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(ErrorBody { code: self.code.to_string(), message: self.message })).into_response()
    }
}

pub type ApiResult<T> = Result<Json<T>, ApiError>;

/// A JSON request body; anything that does not fit is answered in the API's error shape.
#[derive(Debug, FromRequest)]
#[from_request(via(Json), rejection(ApiError))]
pub struct Body<T>(pub T);

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        let status = rejection.status();
        Self { status, code: "invalid", message: rejection.body_text() }
    }
}

/// Query parameters; anything that does not fit is answered in the API's error shape.
#[derive(Debug, FromRequestParts)]
#[from_request(via(axum::extract::Query), rejection(ApiError))]
pub struct Query<T>(pub T);

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::invalid(rejection.body_text())
    }
}

/// A path parameter; one that does not parse names something that does not exist.
#[derive(Debug, FromRequestParts)]
#[from_request(via(axum::extract::Path), rejection(ApiError))]
pub struct Path<T>(pub T);

impl From<PathRejection> for ApiError {
    fn from(_: PathRejection) -> Self {
        Self::not_found("nothing has that id")
    }
}

async fn not_found(uri: axum::http::Uri) -> ApiError {
    ApiError::not_found(format!("no API endpoint at {}", uri.path()))
}

async fn method_not_allowed(method: axum::http::Method, uri: axum::http::Uri) -> ApiError {
    ApiError {
        status: StatusCode::METHOD_NOT_ALLOWED,
        code: "invalid",
        message: format!("{} does not accept {method}", uri.path()),
    }
}
