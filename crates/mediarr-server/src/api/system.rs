//! System endpoints.

use axum::Json;
use axum::extract::{Request, State};
use axum::http::Method;
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::events::RestartRequired;
use mediarr_core::health::HealthIssue;
use mediarr_core::media::MediaTypeDescriptor;

use super::{ApiError, ApiResult, answers};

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
    /// What this installation is called (host settings).
    pub instance_name: String,
    /// The address it is reached at, when the host settings give one.
    pub application_url: Option<String>,
    /// How it is run: `tray` with an icon in the desktop's system tray, `service` under a
    /// service manager, `docker` in a container, `console` otherwise.
    pub runtime_mode: &'static str,
    /// The process id.
    pub process_id: u32,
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
    /// Set when the application has to be restarted before it changes anything again, with
    /// the reason: a backup was restored into the database it runs on (PostgreSQL). While it
    /// is set the command queue and the scheduler are stopped, and every request that would
    /// change something is answered with `409`, code `conflict`, and a message that says so;
    /// restarting, shutting down, signing in and signing out still work.
    /// The moment it becomes set is announced on the realtime channel as an event for the
    /// resource `system`, whose body is this value.
    // Written as null when no restart is required, never left out.
    #[schema(required = true)]
    pub restart_required: Option<RestartRequired>,
}

/// Refuses every request that would change something while changes are not accepted: while
/// a backup is being loaded into the database, and from then until the application is
/// restarted. Reading goes on. The services refuse the same on their own; this is the one
/// place that holds for every operation there is and will be.
///
/// While a restart is what everything waits for, the way to it stays open; see
/// [`leads_to_a_restart`].
pub async fn refuse_changes_when_none_are_accepted(
    State(core): State<Core>,
    request: Request,
    next: Next,
) -> Response {
    let reads = matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    if !reads
        && let Err(refusal) = core.events().allow_change()
        && !(core.events().restart_required().is_some() && leads_to_a_restart(request.uri().path()))
    {
        return ApiError::from(refusal).into_response();
    }
    next.run(request).await
}

/// Whether a request to this address is needed to restart the application, or to stop it: the
/// two themselves, and signing in and out. A restored backup brought the sessions of its own
/// moment with it, so whoever restored it may have to sign in again before they can restart.
fn leads_to_a_restart(path: &str) -> bool {
    matches!(path, "/system/restart" | "/system/shutdown" | "/auth/logout" | "/auth/plex/pin")
        || path.starts_with("/auth/login/")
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
    let host: mediarr_core::host::HostSettings = core.settings().get();
    Ok(Json(SystemStatus {
        app_name: "Mediarr",
        instance_name: host.instance_name().to_string(),
        application_url: host.application_url().map(str::to_string),
        runtime_mode: crate::runtime_mode(),
        process_id: std::process::id(),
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
        restart_required: core.events().restart_required(),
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

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StopAccepted {
    /// `shutdown` or `restart`.
    pub what: mediarr_core::host::StopRequest,
}

/// Restarts Mediarr: requests in flight are finished, running commands get a moment to end,
/// the database is closed and the program starts again with the same arguments.
#[utoipa::path(
    post,
    path = "/system/restart",
    operation_id = "restartSystem",
    tag = "System",
    responses((status = 202, description = "Mediarr is restarting", body = StopAccepted), answers::Internal)
)]
pub async fn restart(State(core): State<Core>) -> (axum::http::StatusCode, Json<StopAccepted>) {
    core.lifecycle().request(mediarr_core::host::StopRequest::Restart);
    (axum::http::StatusCode::ACCEPTED, Json(StopAccepted { what: mediarr_core::host::StopRequest::Restart }))
}

/// Shuts Mediarr down. It does not start again by itself unless a service manager starts it.
#[utoipa::path(
    post,
    path = "/system/shutdown",
    operation_id = "shutdownSystem",
    tag = "System",
    responses((status = 202, description = "Mediarr is shutting down", body = StopAccepted), answers::Internal)
)]
pub async fn shutdown(State(core): State<Core>) -> (axum::http::StatusCode, Json<StopAccepted>) {
    core.lifecycle().request(mediarr_core::host::StopRequest::Shutdown);
    (axum::http::StatusCode::ACCEPTED, Json(StopAccepted { what: mediarr_core::host::StopRequest::Shutdown }))
}

/// The version that runs, how it is updated, and the changelog the build carries. Updating
/// in place is under `/system/update`.
#[utoipa::path(
    get,
    path = "/system/updates",
    operation_id = "getSystemUpdates",
    tag = "System",
    responses((status = 200, description = "The installed version and its changelog", body = mediarr_core::host::VersionInfo))
)]
pub async fn updates() -> Json<mediarr_core::host::VersionInfo> {
    Json(mediarr_core::host::version_info())
}

/// What the installation has to say once: what changed in each version since the one it was
/// updated from. Dismissed ones are listed too, marked.
#[utoipa::path(
    get,
    path = "/system/announcements",
    operation_id = "listAnnouncements",
    tag = "System",
    responses((status = 200, description = "The announcements, newest first", body = [mediarr_core::host::Announcement]))
)]
pub async fn announcements(State(core): State<Core>) -> Json<Vec<mediarr_core::host::Announcement>> {
    Json(mediarr_core::host::announcements(core.settings()))
}

/// Which announcement to dismiss.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AnnouncementDismissal {
    pub hash: String,
}

/// Dismisses an announcement.
#[utoipa::path(
    post,
    path = "/system/announcements",
    operation_id = "dismissAnnouncement",
    tag = "System",
    request_body = AnnouncementDismissal,
    responses(
        (status = 204, description = "It is dismissed"),
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn dismiss_announcement(
    State(core): State<Core>,
    super::Body(input): super::Body<AnnouncementDismissal>,
) -> Result<axum::http::StatusCode, ApiError> {
    mediarr_core::host::dismiss_announcement(core.settings(), input.hash.trim()).await?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}

/// One address of the API.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ApiRoute {
    pub method: String,
    pub path: String,
    pub operation_id: Option<String>,
    pub summary: Option<String>,
}

/// Every address of the API with its method, from the API's own description.
#[utoipa::path(
    get,
    path = "/system/routes",
    operation_id = "listApiRoutes",
    tag = "System",
    responses((status = 200, description = "The routes, by path", body = [ApiRoute]))
)]
pub async fn routes() -> Json<Vec<ApiRoute>> {
    Json(api_routes())
}

fn api_routes() -> Vec<ApiRoute> {
    let document = serde_json::to_value(super::openapi()).unwrap_or_default();
    let mut routes = Vec::new();
    if let Some(paths) = document.get("paths").and_then(serde_json::Value::as_object) {
        for (path, operations) in paths {
            let Some(operations) = operations.as_object() else { continue };
            for (method, operation) in operations {
                if !matches!(
                    method.as_str(),
                    "get" | "put" | "post" | "delete" | "patch" | "head" | "options"
                ) {
                    continue;
                }
                let text =
                    |key: &str| operation.get(key).and_then(serde_json::Value::as_str).map(str::to_string);
                routes.push(ApiRoute {
                    method: method.to_ascii_uppercase(),
                    path: path.clone(),
                    operation_id: text("operationId"),
                    summary: text("summary"),
                });
            }
        }
    }
    routes
}

/// Routes that two operations claim: the same method on the same path. Empty when the API is
/// sound.
#[utoipa::path(
    get,
    path = "/system/routes/duplicate",
    operation_id = "listDuplicateApiRoutes",
    tag = "System",
    responses((status = 200, description = "Routes listed more than once", body = [ApiRoute]))
)]
pub async fn duplicate_routes() -> Json<Vec<ApiRoute>> {
    let mut seen = std::collections::BTreeMap::<(String, String), usize>::new();
    let routes = api_routes();
    for route in &routes {
        // Paths that differ only in the names of their parameters are the same route.
        let shape: String = route
            .path
            .split('/')
            .map(|segment| if segment.starts_with('{') { "{}" } else { segment })
            .collect::<Vec<_>>()
            .join("/");
        *seen.entry((route.method.clone(), shape)).or_default() += 1;
    }
    Json(
        routes
            .into_iter()
            .filter(|route| {
                let shape: String = route
                    .path
                    .split('/')
                    .map(|segment| if segment.starts_with('{') { "{}" } else { segment })
                    .collect::<Vec<_>>()
                    .join("/");
                seen.get(&(route.method.clone(), shape)).copied().unwrap_or(0) > 1
            })
            .collect(),
    )
}

/// Whether a password is kept for an encrypted HTTPS key. The password itself is never
/// given out.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct KeyPasswordState {
    pub set: bool,
}

/// A new password for the HTTPS key; empty forgets it.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct KeyPasswordChange {
    pub password: String,
}

/// Whether a password is kept for an encrypted HTTPS private key.
#[utoipa::path(
    get,
    path = "/system/tls/password",
    operation_id = "getTlsKeyPassword",
    tag = "System",
    responses((status = 200, description = "Whether one is set", body = KeyPasswordState), answers::Internal)
)]
pub async fn tls_password(State(core): State<Core>) -> ApiResult<KeyPasswordState> {
    let secrets = core.settings().get::<mediarr_core::host::HostSecrets>();
    Ok(Json(KeyPasswordState { set: !secrets.ssl_key_password.is_empty() }))
}

/// Keeps the password an encrypted HTTPS private key is opened with (upstream's
/// `SslCertPassword`); empty forgets it. Takes effect at the next start.
#[utoipa::path(
    put,
    path = "/system/tls/password",
    operation_id = "setTlsKeyPassword",
    tag = "System",
    request_body = KeyPasswordChange,
    responses(
        (status = 200, description = "Whether one is set", body = KeyPasswordState),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_tls_password(
    State(core): State<Core>,
    super::Body(change): super::Body<KeyPasswordChange>,
) -> ApiResult<KeyPasswordState> {
    let secrets = mediarr_core::host::HostSecrets { ssl_key_password: change.password };
    core.settings().set(&secrets).await?;
    Ok(Json(KeyPasswordState { set: !secrets.ssl_key_password.is_empty() }))
}

/// Whether a client secret is kept for single sign-on. The secret itself is never given out.
#[utoipa::path(
    get,
    path = "/system/oidc/secret",
    operation_id = "getOidcClientSecret",
    tag = "System",
    responses((status = 200, description = "Whether one is set", body = KeyPasswordState), answers::Internal)
)]
pub async fn oidc_secret(State(core): State<Core>) -> ApiResult<KeyPasswordState> {
    let secrets = core.settings().get::<mediarr_users::settings::AuthSecrets>();
    Ok(Json(KeyPasswordState { set: !secrets.oidc_client_secret.is_empty() }))
}

/// Keeps the client secret Mediarr gives the OpenID Connect provider (upstream's
/// `OidcClientSecret`); empty forgets it.
#[utoipa::path(
    put,
    path = "/system/oidc/secret",
    operation_id = "setOidcClientSecret",
    tag = "System",
    request_body = KeyPasswordChange,
    responses(
        (status = 200, description = "Whether one is set", body = KeyPasswordState),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_oidc_secret(
    State(core): State<Core>,
    super::Body(change): super::Body<KeyPasswordChange>,
) -> ApiResult<KeyPasswordState> {
    let secrets =
        mediarr_users::settings::AuthSecrets { oidc_client_secret: change.password.trim().to_string() };
    core.settings().set(&secrets).await?;
    Ok(Json(KeyPasswordState { set: !secrets.oidc_client_secret.is_empty() }))
}

/// The host names whose lookups are cached now, with their addresses (Seerr's DNS cache list).
#[utoipa::path(
    get,
    path = "/system/dns",
    operation_id = "listDnsCache",
    tag = "System",
    responses((status = 200, description = "The cached lookups, by host name", body = [mediarr_http::DnsEntry]))
)]
pub async fn dns_cache() -> Json<Vec<mediarr_http::DnsEntry>> {
    Json(mediarr_http::dns_entries())
}

/// Forgets the cached lookup of a host name: the next request to it looks it up again.
#[utoipa::path(
    post,
    path = "/system/dns/{host}/flush",
    operation_id = "flushDnsEntry",
    tag = "System",
    params(("host" = String, Path, description = "The host name")),
    responses((status = 204, description = "Forgotten"), answers::NotFound)
)]
pub async fn flush_dns_entry(
    axum::extract::Path(host): axum::extract::Path<String>,
) -> Result<axum::http::StatusCode, ApiError> {
    if mediarr_http::flush_dns(&host) {
        Ok(axum::http::StatusCode::NO_CONTENT)
    } else {
        Err(ApiError::not_found(format!("no lookup of {host} is cached")))
    }
}

fn updater(core: &Core) -> Result<std::sync::Arc<crate::update::Updater>, ApiError> {
    core.service::<crate::update::Updater>().ok_or_else(|| ApiError::internal("the updater is not attached"))
}

/// The state of updating: the version that runs, a new one ready to install, and how the
/// last update ended.
#[utoipa::path(
    get,
    path = "/system/update",
    operation_id = "getUpdateStatus",
    tag = "System",
    responses((status = 200, description = "The state of updating", body = crate::update::UpdateStatus), answers::Internal)
)]
pub async fn update_status(State(core): State<Core>) -> ApiResult<crate::update::UpdateStatus> {
    Ok(Json(updater(&core)?.status().await))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLogQuery {
    /// The lines after this many are returned.
    #[serde(default)]
    pub after: usize,
}

/// What the preparation of an update printed, from the line asked for on.
#[utoipa::path(
    get,
    path = "/system/update/log",
    operation_id = "getUpdateLog",
    tag = "System",
    params(UpdateLogQuery),
    responses((status = 200, description = "The lines", body = crate::update::UpdateLog), answers::Internal)
)]
pub async fn update_log(
    State(core): State<Core>,
    super::Query(query): super::Query<UpdateLogQuery>,
) -> ApiResult<crate::update::UpdateLog> {
    Ok(Json(updater(&core)?.log(query.after)))
}

/// Prepares an update from the repository or the source folder set under the update
/// settings, or from an archive on this machine: the source is fetched and built, or the
/// program in the archive taken, and the new program is put aside, ready to install.
#[utoipa::path(
    post,
    path = "/system/update/prepare",
    operation_id = "prepareUpdate",
    tag = "System",
    request_body = crate::update::PrepareRequest,
    responses(
        (status = 201, description = "The command that prepares it", body = mediarr_core::commands::Command),
        answers::Invalid,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn prepare_update(
    State(core): State<Core>,
    super::Body(request): super::Body<crate::update::PrepareRequest>,
) -> Result<(axum::http::StatusCode, Json<mediarr_core::commands::Command>), ApiError> {
    if let Some(reason) = updater(&core)?.blocked() {
        return Err(ApiError::conflict(reason));
    }
    let body = serde_json::to_value(&request).map_err(|e| ApiError::invalid(e.to_string()))?;
    let command = core
        .commands()
        .push(
            crate::update::PREPARE,
            body,
            mediarr_core::commands::Priority::Normal,
            mediarr_core::commands::Trigger::Manual,
        )
        .await?;
    Ok((axum::http::StatusCode::CREATED, Json(command)))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
pub struct UpdateArchiveQuery {
    /// The file's name on the sender's side, to show.
    pub name: String,
    /// The SHA-256 the archive must have, in hex.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// Most bytes an uploaded update archive may have.
const MAX_UPDATE_ARCHIVE: u64 = 8 * 1024 * 1024 * 1024;

/// Takes an update archive (zip, tar, tar.gz, tar.xz or tar.zst: a built program, or source)
/// as the request's body and prepares the update from it.
#[utoipa::path(
    post,
    path = "/system/update/archive",
    operation_id = "uploadUpdateArchive",
    tag = "System",
    params(UpdateArchiveQuery),
    request_body(content = Vec<u8>, content_type = "application/octet-stream", description = "The archive"),
    responses(
        (status = 201, description = "The command that prepares it", body = mediarr_core::commands::Command),
        answers::Invalid,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn upload_update_archive(
    State(core): State<Core>,
    super::Query(query): super::Query<UpdateArchiveQuery>,
    body: axum::body::Body,
) -> Result<(axum::http::StatusCode, Json<mediarr_core::commands::Command>), ApiError> {
    use futures_util::StreamExt;
    use tokio::io::AsyncWriteExt;
    let updater = updater(&core)?;
    let path = updater.archive_slot().await.map_err(ApiError::conflict)?;
    let mut file = core.fs().create(&path).await.map_err(|e| ApiError::internal(e.to_string()))?;
    let mut stream = body.into_data_stream();
    let mut written: u64 = 0;
    while let Some(block) = stream.next().await {
        let block = block.map_err(|e| ApiError::invalid(format!("the upload broke off: {e}")))?;
        written += block.len() as u64;
        if written > MAX_UPDATE_ARCHIVE {
            drop(file);
            let _ = core.fs().remove_file(&path).await;
            return Err(ApiError::invalid("an update archive is at most 8 GiB"));
        }
        file.write_all(&block).await.map_err(|e| ApiError::internal(e.to_string()))?;
    }
    file.flush().await.map_err(|e| ApiError::internal(e.to_string()))?;
    drop(file);
    let request = crate::update::PrepareRequest {
        source: "archive".into(),
        path: Some(path.to_string_lossy().into_owned()),
        name: Some(query.name),
        sha256: query.sha256,
    };
    let body = serde_json::to_value(&request).map_err(|e| ApiError::invalid(e.to_string()))?;
    let command = core
        .commands()
        .push(
            crate::update::PREPARE,
            body,
            mediarr_core::commands::Priority::Normal,
            mediarr_core::commands::Trigger::Manual,
        )
        .await?;
    Ok((axum::http::StatusCode::CREATED, Json(command)))
}

#[derive(Debug, Default, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct InstallUpdate {
    /// Install even when the prepared version is older than the one that runs.
    pub allow_older: bool,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStarted {
    pub message: String,
}

/// Installs the prepared update: a backup is made, and Mediarr restarts with the new program.
/// If the new version does not come up, the previous one is put back by itself.
#[utoipa::path(
    post,
    path = "/system/update/install",
    operation_id = "installUpdate",
    tag = "System",
    request_body = InstallUpdate,
    responses(
        (status = 202, description = "Mediarr is restarting with the new version", body = UpdateStarted),
        answers::Conflict,
        answers::Invalid,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn install_update(
    State(core): State<Core>,
    super::Body(request): super::Body<InstallUpdate>,
) -> Result<(axum::http::StatusCode, Json<UpdateStarted>), ApiError> {
    let message = updater(&core)?.install(request.allow_older).await.map_err(ApiError::conflict)?;
    Ok((axum::http::StatusCode::ACCEPTED, Json(UpdateStarted { message })))
}

/// Throws away the prepared update.
#[utoipa::path(
    delete,
    path = "/system/update/staged",
    operation_id = "discardUpdate",
    tag = "System",
    responses((status = 204, description = "It was thrown away"), answers::Conflict, answers::Internal)
)]
pub async fn discard_update(State(core): State<Core>) -> Result<axum::http::StatusCode, ApiError> {
    updater(&core)?.discard().await.map_err(ApiError::conflict)?;
    Ok(axum::http::StatusCode::NO_CONTENT)
}
