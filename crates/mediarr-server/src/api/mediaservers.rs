//! Media servers: Plex, Jellyfin and Emby, their libraries, syncing what they have, and
//! scanning.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::{Command, Priority, Trigger};
use mediarr_mediaservers::MediaServers;
use mediarr_mediaservers::model::{
    MediaServerAccount, MediaServerInput, MediaServerTest, MediaServerView, PlexDevice,
};
use mediarr_mediaservers::tasks::{FULL_SYNC, RECENT_SYNC};

use super::auth::{Forbidden, Unauthorized, Unavailable};
use super::{ApiError, ApiResult, Body, Path, Query, answers};
use crate::auth::Caller;

fn servers(core: &Core) -> Result<Arc<MediaServers>, ApiError> {
    core.service::<MediaServers>()
        .ok_or_else(|| mediarr_core::Error::Internal("the media server service is not running".into()).into())
}

/// `safe_mode`: safe mode is on, and this would change something on a media server.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 403)]
pub struct SafeMode(pub super::ErrorBody);

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct MediaServerSaveQuery {
    /// For a Plex server: use the token of the Plex account the caller signed in with.
    pub use_plex_account: bool,
}

/// The caller's Plex token, decrypted; none when they did not sign in with Plex.
async fn plex_token_of(core: &Core, me: &mediarr_users::Identity) -> Result<Option<String>, ApiError> {
    let stored = me.user.plex_token.as_deref().filter(|t| !t.is_empty());
    Ok(core.tokens().open_optional(stored).await?)
}

/// The input with the caller's Plex token when they asked for it.
async fn with_plex_token(
    core: &Core,
    mut input: MediaServerInput,
    query: &MediaServerSaveQuery,
    me: &mediarr_users::Identity,
) -> Result<MediaServerInput, ApiError> {
    if query.use_plex_account {
        let token = plex_token_of(core, me).await?;
        input.token = Some(token.ok_or_else(|| {
            ApiError::invalid("you did not sign in with Plex, so there is no Plex token to use")
        })?);
    }
    Ok(input)
}

/// Every media server, tokens never shown.
#[utoipa::path(
    get,
    path = "/mediaserver",
    operation_id = "listMediaServers",
    tag = "Media servers",
    responses((status = 200, description = "The servers", body = Vec<MediaServerView>), Unauthorized, Forbidden, answers::Internal)
)]
pub async fn list(State(core): State<Core>) -> ApiResult<Vec<MediaServerView>> {
    Ok(Json(servers(&core)?.list().await?))
}

/// Adds a media server. It is asked about itself and its libraries at once; a server that
/// cannot be reached is still saved, with the error.
#[utoipa::path(
    post,
    path = "/mediaserver",
    operation_id = "createMediaServer",
    tag = "Media servers",
    params(MediaServerSaveQuery),
    request_body = MediaServerInput,
    responses(
        (status = 201, description = "The server", body = MediaServerView),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::Internal
    )
)]
pub async fn create(
    State(core): State<Core>,
    Caller(me): Caller,
    Query(query): Query<MediaServerSaveQuery>,
    Body(input): Body<MediaServerInput>,
) -> Result<(StatusCode, Json<MediaServerView>), ApiError> {
    let input = with_plex_token(&core, input, &query, &me).await?;
    Ok((StatusCode::CREATED, Json(servers(&core)?.create(input).await?)))
}

/// One media server.
#[utoipa::path(
    get,
    path = "/mediaserver/{id}",
    operation_id = "getMediaServer",
    tag = "Media servers",
    params(("id", description = "Id of the server")),
    responses((status = 200, description = "The server", body = MediaServerView), Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<MediaServerView> {
    Ok(Json(servers(&core)?.get(id).await?))
}

/// Changes a media server. A token left out keeps the saved one.
#[utoipa::path(
    put,
    path = "/mediaserver/{id}",
    operation_id = "updateMediaServer",
    tag = "Media servers",
    params(("id", description = "Id of the server"), MediaServerSaveQuery),
    request_body = MediaServerInput,
    responses(
        (status = 200, description = "The server", body = MediaServerView),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Query(query): Query<MediaServerSaveQuery>,
    Body(input): Body<MediaServerInput>,
) -> ApiResult<MediaServerView> {
    let input = with_plex_token(&core, input, &query, &me).await?;
    Ok(Json(servers(&core)?.update(id, input).await?))
}

/// Removes a media server with what was synced from it.
#[utoipa::path(
    delete,
    path = "/mediaserver/{id}",
    operation_id = "deleteMediaServer",
    tag = "Media servers",
    params(("id", description = "Id of the server")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn delete(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    servers(&core)?.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tries a media server before it is saved: who it is and which libraries it has. For a
/// saved server, name it to use its saved token when none is given.
#[utoipa::path(
    post,
    path = "/mediaserver/test",
    operation_id = "testNewMediaServer",
    tag = "Media servers",
    params(MediaServerTestQuery),
    request_body = MediaServerInput,
    responses(
        (status = 200, description = "What the server said", body = MediaServerTest),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn test_new(
    State(core): State<Core>,
    Caller(me): Caller,
    Query(query): Query<MediaServerTestQuery>,
    Body(input): Body<MediaServerInput>,
) -> ApiResult<MediaServerTest> {
    let input = with_plex_token(
        &core,
        input,
        &MediaServerSaveQuery { use_plex_account: query.use_plex_account },
        &me,
    )
    .await?;
    Ok(Json(servers(&core)?.test_input(&input, query.id).await?))
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct MediaServerTestQuery {
    /// The saved server whose token is used when none is given.
    pub id: Option<i64>,
    pub use_plex_account: bool,
}

/// Tries a saved media server.
#[utoipa::path(
    post,
    path = "/mediaserver/{id}/test",
    operation_id = "testMediaServer",
    tag = "Media servers",
    params(("id", description = "Id of the server")),
    responses((status = 200, description = "What the server said", body = MediaServerTest), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn test(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<MediaServerTest> {
    Ok(Json(servers(&core)?.test(id).await?))
}

/// Reads the server's libraries again.
#[utoipa::path(
    post,
    path = "/mediaserver/{id}/library/refresh",
    operation_id = "refreshMediaServerLibraries",
    tag = "Media servers",
    params(("id", description = "Id of the server")),
    responses(
        (status = 200, description = "The server", body = MediaServerView),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn refresh_libraries(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<MediaServerView> {
    Ok(Json(servers(&core)?.refresh_libraries(id).await?))
}

/// Whether a library is synced (and scanned after imports).
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaServerLibraryChange {
    pub enabled: bool,
}

/// Turns syncing of one library on or off.
#[utoipa::path(
    put,
    path = "/mediaserver/{id}/library/{libraryId}",
    operation_id = "setMediaServerLibrary",
    tag = "Media servers",
    params(("id", description = "Id of the server"), ("libraryId", description = "Id of the library")),
    request_body = MediaServerLibraryChange,
    responses(
        (status = 200, description = "The server", body = MediaServerView),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Invalid,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_library(
    State(core): State<Core>,
    Path((id, library_id)): Path<(i64, i64)>,
    Body(change): Body<MediaServerLibraryChange>,
) -> ApiResult<MediaServerView> {
    Ok(Json(servers(&core)?.set_library_enabled(id, library_id, change.enabled).await?))
}

/// Asks the server to scan one of its libraries. Refused in safe mode.
#[utoipa::path(
    post,
    path = "/mediaserver/{id}/library/{libraryId}/scan",
    operation_id = "scanMediaServerLibrary",
    tag = "Media servers",
    params(("id", description = "Id of the server"), ("libraryId", description = "Id of the library")),
    responses(
        (status = 204, description = "Asked"),
        answers::OtherSite,
        Unauthorized,
        SafeMode,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn scan_library(
    State(core): State<Core>,
    Path((id, library_id)): Path<(i64, i64)>,
) -> Result<StatusCode, ApiError> {
    servers(&core)?.scan_library(id, library_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct MediaServerSyncQuery {
    /// Only what was added since the last sync, rather than everything.
    pub recent: bool,
}

/// Starts a sync of one server: the command is queued and its progress shows with the
/// other commands.
#[utoipa::path(
    post,
    path = "/mediaserver/{id}/sync",
    operation_id = "syncMediaServer",
    tag = "Media servers",
    params(("id", description = "Id of the server"), MediaServerSyncQuery),
    responses((status = 201, description = "The queued command", body = Command), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn sync(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(query): Query<MediaServerSyncQuery>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    servers(&core)?.get(id).await?;
    let name = if query.recent { RECENT_SYNC } else { FULL_SYNC };
    let command = core
        .commands()
        .push(name, serde_json::json!({ "serverId": id }), Priority::Normal, Trigger::Manual)
        .await?;
    Ok((StatusCode::CREATED, Json(command)))
}

/// The accounts of a server: Jellyfin's and Emby's users, or the Plex owner's friends.
#[utoipa::path(
    get,
    path = "/mediaserver/{id}/accounts",
    operation_id = "listMediaServerAccounts",
    tag = "Media servers",
    params(("id", description = "Id of the server")),
    responses(
        (status = 200, description = "The accounts", body = Vec<MediaServerAccount>),
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn accounts(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Vec<MediaServerAccount>> {
    Ok(Json(servers(&core)?.accounts(id).await?))
}

/// The Plex servers the caller's Plex account can reach, to pick one from.
#[utoipa::path(
    get,
    path = "/mediaserver/plex/devices",
    operation_id = "listPlexDevices",
    tag = "Media servers",
    responses(
        (status = 200, description = "The servers", body = Vec<PlexDevice>),
        answers::Invalid,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::Internal
    )
)]
pub async fn plex_devices(State(core): State<Core>, Caller(me): Caller) -> ApiResult<Vec<PlexDevice>> {
    let token = plex_token_of(&core, &me)
        .await?
        .ok_or_else(|| ApiError::invalid("sign in with Plex to list the Plex servers of your account"))?;
    Ok(Json(servers(&core)?.plex_tv()?.servers(&token).await?))
}

/// Encrypts the tokens that were stored before tokens were encrypted at rest: those of the
/// media servers and the Plex tokens of users. Tokens stored since are encrypted already. The
/// run is recorded in the `tokenEncryption` settings, whose switch also turns off doing this
/// by itself at start-up.
#[utoipa::path(
    post,
    path = "/mediaserver/encrypt-tokens",
    operation_id = "encryptStoredTokens",
    tag = "Media servers",
    responses(
        (status = 200, description = "What was encrypted, and the record of runs", body = crate::tokens::TokenEncryptionResult),
        Unauthorized,
        Forbidden,
        answers::Internal
    )
)]
pub async fn encrypt_tokens(State(core): State<Core>) -> ApiResult<crate::tokens::TokenEncryptionResult> {
    Ok(Json(crate::tokens::encrypt_stored(&core).await?))
}
