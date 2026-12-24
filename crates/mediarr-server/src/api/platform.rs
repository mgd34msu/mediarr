//! The rest of the request platform: Jellyfin Quick Connect, password resets by email,
//! linked accounts, the pictures of media server accounts and of the sign-in page, whole
//! collections on the blocklist, statuses set by hand, and Tautulli watch history.

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_mediaservers::model::MediaServerKind;
use mediarr_metadata::discover::{DiscoverList, DiscoverQuery};
use mediarr_metadata::model::ImageKind;
use mediarr_users::model::{
    AuthPasswordResetFinish, AuthPasswordResetRequest, AuthQuickConnect, AuthQuickConnectLogin,
    AuthQuickConnectState, MediaAvailability, MediaRequestBlockBatch, MediaStatusInput, MediaStatusMark,
    MediaTitleRef, UserDetail, UserLinkMediaServer, UserLinkPlex, UserLinkPlexResult, UserLinkQuickConnect,
};
use mediarr_users::permissions as p;
use mediarr_users::tautulli::{TautulliSettings, TautulliTest, UserWatchData};

use super::auth::{Forbidden, Unauthorized, Unavailable, signed_in, users};
use super::{ApiError, ApiResult, Body, Path, Query, answers};
use crate::auth::{Caller, Client};

// ---- Quick Connect ----

/// Starts a Jellyfin Quick Connect sign-in: the code to enter in Jellyfin, and the secret to
/// ask about it with.
#[utoipa::path(
    post,
    path = "/auth/login/quickconnect/initiate",
    operation_id = "startQuickConnect",
    tag = "Auth",
    responses(
        (status = 200, description = "The code and secret", body = AuthQuickConnect),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::Internal
    )
)]
pub async fn quick_connect_start(State(core): State<Core>, client: Client) -> ApiResult<AuthQuickConnect> {
    Ok(Json(users(&core)?.quick_connect_start(&client.info).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct SecretQuery {
    /// The secret of the Quick Connect sign-in.
    pub secret: String,
}

/// Whether the code of a Quick Connect sign-in was entered in Jellyfin yet.
#[utoipa::path(
    get,
    path = "/auth/login/quickconnect/check",
    operation_id = "checkQuickConnect",
    tag = "Auth",
    params(SecretQuery),
    responses(
        (status = 200, description = "Whether it was accepted", body = AuthQuickConnectState),
        answers::Invalid,
        Forbidden,
        Unavailable,
        answers::Internal
    )
)]
pub async fn quick_connect_check(
    State(core): State<Core>,
    Query(query): Query<SecretQuery>,
) -> ApiResult<AuthQuickConnectState> {
    Ok(Json(users(&core)?.quick_connect_state(&query.secret).await?))
}

/// Signs in with a Quick Connect sign-in that was accepted.
#[utoipa::path(
    post,
    path = "/auth/login/quickconnect",
    operation_id = "loginQuickConnect",
    tag = "Auth",
    request_body = AuthQuickConnectLogin,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = mediarr_users::model::AuthMe),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn quick_connect_login(
    State(core): State<Core>,
    client: Client,
    Body(input): Body<AuthQuickConnectLogin>,
) -> Result<Response, ApiError> {
    let users = users(&core)?;
    let signed = users.login_quick_connect(input, &client.info).await?;
    signed_in(&core, &users, signed, &client).await
}

// ---- password resets ----

/// The address the application is reached at, for links in mail. It comes only from the
/// configured application URL, or, when none is set, from the address the server listens on,
/// exactly as notifications build their links. A request header never decides where a reset
/// link points: anyone may ask for a reset, so a host taken from the request would let the
/// caller aim the mailed link at a server of their own.
fn public_base(core: &Core) -> String {
    let settings = core.settings();
    if let Some(url) = settings.get::<mediarr_core::host::HostSettings>().application_url() {
        return url.to_string();
    }
    let ui = settings.get::<mediarr_core::ui::UiSettings>();
    let configured = ui.application_url.trim().trim_end_matches('/');
    if !configured.is_empty() {
        return configured.to_string();
    }
    let config = core.config();
    let host = if config.bind.is_unspecified() { "localhost".to_string() } else { config.bind.to_string() };
    let host = if host.contains(':') { format!("[{host}]") } else { host };
    format!("http://{host}:{}{}", config.port, config.url_base.trim_end_matches('/'))
}

/// Mails a link that sets a new password to the user with this email, when there is one and
/// an email notification can send it. The answer is the same either way.
#[utoipa::path(
    post,
    path = "/auth/password/reset",
    operation_id = "requestPasswordReset",
    tag = "Auth",
    request_body = AuthPasswordResetRequest,
    responses(
        (status = 204, description = "If the address belongs to a user, a mail is on its way"),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn password_reset(
    State(core): State<Core>,
    client: Client,
    Body(input): Body<AuthPasswordResetRequest>,
) -> Result<StatusCode, ApiError> {
    let users = users(&core)?;
    if !users.auth_settings().password_reset {
        return Err(ApiError {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "resetting a password by email is turned off".into(),
        });
    }
    let Some(notifications) = core.service::<mediarr_notifications::Notifications>() else {
        return Err(mediarr_core::Error::Internal("the notification service is not running".into()).into());
    };
    if let Some(reset) = users.start_password_reset(&input.email, &client.info).await? {
        let app = core.settings().get::<mediarr_core::host::HostSettings>().instance_name().to_string();
        let link = format!("{}/reset-password/{}", public_base(&core), reset.token);
        let text = format!(
            "Hello {},\n\nSomeone asked to reset the password of your {app} account. Open this link within 24 hours to choose a new one:\n\n{link}\n\nIf it was not you, ignore this mail: your password stays as it is.",
            reset.username
        );
        let subject = format!("{app} - Reset your password");
        // The mail is sent after the answer has gone out, so the time the request takes is the
        // same whether or not the address belongs to a user; awaiting the send would otherwise
        // let a caller tell which addresses have an account. Whether the mail went out is not
        // told to whoever asked either, for the same reason.
        tokio::spawn(async move {
            if let Err(error) = notifications.send_account_mail(&reset.email, &subject, &text).await {
                tracing::warn!(%error, "a password reset mail could not be sent");
            }
        });
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Sets a new password with the secret of a reset link. Every session of the user ends.
#[utoipa::path(
    post,
    path = "/auth/password/reset/{token}",
    operation_id = "finishPasswordReset",
    tag = "Auth",
    params(("token", description = "The secret of the link")),
    request_body = AuthPasswordResetFinish,
    responses(
        (status = 204, description = "The password is set"),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn password_reset_finish(
    State(core): State<Core>,
    client: Client,
    Path(token): Path<String>,
    Body(input): Body<AuthPasswordResetFinish>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.finish_password_reset(&token, &input.password, &client.info).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The provider address of the best fanart of a title, the picture a backdrop is made from.
fn best_fanart_source(images: &[mediarr_metadata::model::Image]) -> Option<String> {
    images
        .iter()
        .filter(|image| image.kind == ImageKind::Fanart && image.season.is_none() && !image.url.is_empty())
        .max_by(|a, b| a.score.unwrap_or(0.0).total_cmp(&b.score.unwrap_or(0.0)))
        .map(|image| image.url.clone())
}

/// The provider addresses the sign-in backdrops are made from: the fanart of what is trending
/// this week. The list and each picture are worked out the same way, so that a number always
/// names the same address; the gateway's cached answer makes the repeat cheap.
async fn backdrop_sources(core: &Core) -> Vec<String> {
    let Some(gateway) = core.service::<mediarr_metadata::gateway::Gateway>() else {
        return Vec::new();
    };
    let query = DiscoverQuery::new(None, DiscoverList::Trending { week: true }, 1);
    // A gateway that cannot be reached leaves the page without pictures, not without a way in.
    let Ok((page, _)) = gateway.discover(&query).await else {
        return Vec::new();
    };
    page.results.iter().filter_map(|hit| best_fanart_source(&hit.images)).take(20).collect()
}

/// Pictures for the sign-in page: backdrops of what is popular this week. The addresses point
/// back here so that a signed-out browser loads them without reaching a metadata provider and
/// without the sign-in the picture proxy needs.
#[utoipa::path(
    get,
    path = "/auth/backdrops",
    operation_id = "listBackdrops",
    tag = "Auth",
    responses((status = 200, description = "Addresses of the pictures", body = Vec<String>), answers::Internal)
)]
pub async fn backdrops(State(core): State<Core>) -> ApiResult<Vec<String>> {
    let count = backdrop_sources(&core).await.len();
    Ok(Json((0..count).map(|index| format!("auth/backdrops/{index}")).collect()))
}

/// One backdrop, served from this installation: the sign-in page loads it before anyone signs
/// in, so it may not go through the picture proxy, which needs a sign-in.
#[utoipa::path(
    get,
    path = "/auth/backdrops/{index}",
    operation_id = "getBackdrop",
    tag = "Auth",
    params(("index", description = "Which backdrop, as numbered by GET /auth/backdrops")),
    responses(
        (status = 200, description = "The picture", content_type = "image/*"),
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn backdrop(State(core): State<Core>, Path(index): Path<usize>) -> Result<Response, ApiError> {
    let sources = backdrop_sources(&core).await;
    let Some(url) = sources.get(index) else {
        return Err(ApiError::not_found("there is no backdrop with this number"));
    };
    let gateway = core
        .service::<mediarr_metadata::gateway::Gateway>()
        .ok_or_else(|| mediarr_core::Error::Internal("the metadata gateway is not running".into()))?;
    let picture = match gateway.image_soon(url, Some(500)).await {
        Ok(picture) => picture,
        Err(error) => return Ok(super::metadata::without_picture(error)),
    };
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(picture.content_type).unwrap_or(HeaderValue::from_static("image/jpeg")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    headers.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    Ok((StatusCode::OK, headers, picture.bytes).into_response())
}

// ---- pictures of accounts ----

/// The picture of a Jellyfin or Emby account of a user here, read from the server (upstream's
/// avatar proxy), for browsers that cannot reach the server.
#[utoipa::path(
    get,
    path = "/avatarproxy/{externalId}",
    operation_id = "getMediaServerAvatar",
    tag = "Users",
    params(("externalId", description = "The account's id at the server")),
    responses(
        (status = 200, description = "The picture", content_type = "image/*"),
        Unauthorized,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn avatar(State(core): State<Core>, Path(external_id): Path<String>) -> Result<Response, ApiError> {
    let (kind, bytes) = users(&core)?.media_server_avatar(&external_id).await?;
    let mut headers = HeaderMap::new();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_str(&kind).unwrap_or(HeaderValue::from_static("image/jpeg")),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("private, max-age=86400"));
    headers.insert("x-content-type-options", HeaderValue::from_static("nosniff"));
    Ok((StatusCode::OK, headers, bytes).into_response())
}

/// A user by the id of their Jellyfin or Emby account.
#[utoipa::path(
    get,
    path = "/user/mediaserver/{externalId}",
    operation_id = "getUserByMediaServerId",
    tag = "Users",
    params(("externalId", description = "The account's id at the server")),
    responses((status = 200, description = "The user", body = UserDetail), Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn user_by_media_server_id(
    State(core): State<Core>,
    Path(external_id): Path<String>,
) -> ApiResult<UserDetail> {
    Ok(Json(users(&core)?.user_by_media_server_id(&external_id).await?))
}

// ---- linked accounts ----

fn server_kind(kind: &str) -> Result<MediaServerKind, ApiError> {
    match kind {
        "jellyfin" => Ok(MediaServerKind::Jellyfin),
        "emby" => Ok(MediaServerKind::Emby),
        _ => Err(ApiError::not_found(format!("there is no media server kind {kind}"))),
    }
}

/// Whose accounts are linked: one's own, or, for those who manage users, anyone's.
fn whose(me: &mediarr_users::Identity, id: Option<i64>) -> Result<i64, ApiError> {
    match id {
        None => Ok(me.id()),
        Some(id) if id == me.id() => Ok(id),
        Some(id) => {
            me.require(p::MANAGE_USERS, "link the accounts of others")?;
            Ok(id)
        }
    }
}

/// Links an account of the Jellyfin or Emby server to oneself, checked with its password.
#[utoipa::path(
    post,
    path = "/me/linked/{kind}",
    operation_id = "linkMyMediaServerAccount",
    tag = "Users",
    params(("kind", description = "`jellyfin` or `emby`")),
    request_body = UserLinkMediaServer,
    responses(
        (status = 200, description = "The user", body = UserDetail),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn link_mine(
    State(core): State<Core>,
    client: Client,
    Caller(me): Caller,
    Path(kind): Path<String>,
    Body(input): Body<UserLinkMediaServer>,
) -> ApiResult<UserDetail> {
    let kind = server_kind(&kind)?;
    Ok(Json(users(&core)?.link_media_server(me.id(), kind, input, &client.info).await?))
}

/// Links an account of the Jellyfin or Emby server to a user.
#[utoipa::path(
    post,
    path = "/user/{id}/linked/{kind}",
    operation_id = "linkMediaServerAccount",
    tag = "Users",
    params(("id", description = "Id of the user"), ("kind", description = "`jellyfin` or `emby`")),
    request_body = UserLinkMediaServer,
    responses(
        (status = 200, description = "The user", body = UserDetail),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn link_user(
    State(core): State<Core>,
    client: Client,
    Caller(me): Caller,
    Path((id, kind)): Path<(i64, String)>,
    Body(input): Body<UserLinkMediaServer>,
) -> ApiResult<UserDetail> {
    let id = whose(&me, Some(id))?;
    let kind = server_kind(&kind)?;
    let users = users(&core)?;
    users.ensure_can_take_over(&me, id).await?;
    Ok(Json(users.link_media_server(id, kind, input, &client.info).await?))
}

/// Unlinks one's Jellyfin or Emby account.
#[utoipa::path(
    delete,
    path = "/me/linked/{kind}",
    operation_id = "unlinkMyMediaServerAccount",
    tag = "Users",
    params(("kind", description = "`jellyfin`, `emby` or `plex`")),
    responses(
        (status = 200, description = "The user", body = UserDetail),
        answers::OtherSite,
        Unauthorized,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn unlink_mine(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(kind): Path<String>,
) -> ApiResult<UserDetail> {
    unlink(&core, me.id(), &kind).await
}

/// Unlinks the Jellyfin, Emby or Plex account of a user.
#[utoipa::path(
    delete,
    path = "/user/{id}/linked/{kind}",
    operation_id = "unlinkMediaServerAccount",
    tag = "Users",
    params(("id", description = "Id of the user"), ("kind", description = "`jellyfin`, `emby` or `plex`")),
    responses(
        (status = 200, description = "The user", body = UserDetail),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn unlink_user(
    State(core): State<Core>,
    Caller(me): Caller,
    Path((id, kind)): Path<(i64, String)>,
) -> ApiResult<UserDetail> {
    let id = whose(&me, Some(id))?;
    users(&core)?.ensure_can_manage(&me, id).await?;
    unlink(&core, id, &kind).await
}

async fn unlink(core: &Core, id: i64, kind: &str) -> ApiResult<UserDetail> {
    let users = users(core)?;
    if kind == "plex" {
        return Ok(Json(users.unlink_plex(id).await?));
    }
    server_kind(kind)?;
    Ok(Json(users.unlink_media_server(id).await?))
}

/// Links the Jellyfin account of a Quick Connect sign-in that was accepted to oneself.
#[utoipa::path(
    post,
    path = "/me/linked/jellyfin/quickconnect",
    operation_id = "linkMyQuickConnect",
    tag = "Users",
    request_body = UserLinkQuickConnect,
    responses(
        (status = 200, description = "The user", body = UserDetail),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::Conflict,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn link_quick_connect(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<UserLinkQuickConnect>,
) -> ApiResult<UserDetail> {
    Ok(Json(users(&core)?.link_quick_connect(me.id(), &input.secret).await?))
}

/// Starts a Quick Connect sign-in for linking a Jellyfin account (sign-in with Jellyfin need
/// not be on).
#[utoipa::path(
    post,
    path = "/me/linked/jellyfin/quickconnect/initiate",
    operation_id = "startLinkQuickConnect",
    tag = "Users",
    responses(
        (status = 200, description = "The code and secret", body = AuthQuickConnect),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::Internal
    )
)]
pub async fn link_quick_connect_start(
    State(core): State<Core>,
    client: Client,
    Caller(_me): Caller,
) -> ApiResult<AuthQuickConnect> {
    Ok(Json(users(&core)?.quick_connect_link_start(&client.info).await?))
}

/// Whether the code of a Quick Connect sign-in for linking was entered in Jellyfin yet.
#[utoipa::path(
    get,
    path = "/me/linked/jellyfin/quickconnect/check",
    operation_id = "checkLinkQuickConnect",
    tag = "Users",
    params(SecretQuery),
    responses(
        (status = 200, description = "Whether it was accepted", body = AuthQuickConnectState),
        answers::Invalid,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::Internal
    )
)]
pub async fn link_quick_connect_check(
    State(core): State<Core>,
    Caller(_me): Caller,
    Query(query): Query<SecretQuery>,
) -> ApiResult<AuthQuickConnectState> {
    Ok(Json(users(&core)?.quick_connect_state(&query.secret).await?))
}

/// Links the Plex account that claimed a PIN (from `POST /auth/plex/pin`) to oneself.
/// `linked` is false while the PIN is not claimed yet: ask again.
#[utoipa::path(
    post,
    path = "/me/plex/link",
    operation_id = "linkMyPlexAccount",
    tag = "Users",
    request_body = UserLinkPlex,
    responses(
        (status = 200, description = "Linked, or not yet", body = UserLinkPlexResult),
        answers::OtherSite,
        Unauthorized,
        answers::Conflict,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn link_plex(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<UserLinkPlex>,
) -> ApiResult<UserLinkPlexResult> {
    Ok(Json(users(&core)?.link_plex(me.id(), input).await?))
}

// ---- titles the request platform knows ----

/// The titles that were requested or whose status was set by hand, with their status now,
/// filtered and paged.
#[utoipa::path(
    get,
    path = "/media",
    operation_id = "listKnownMedia",
    tag = "Requests",
    params(mediarr_users::model::MediaListQuery),
    responses(
        (status = 200, description = "The titles", body = mediarr_users::model::MediaList),
        answers::Invalid,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::Internal
    )
)]
pub async fn known_media(
    State(core): State<Core>,
    Query(query): Query<mediarr_users::model::MediaListQuery>,
) -> ApiResult<mediarr_users::model::MediaList> {
    Ok(Json(users(&core)?.known_titles(query).await?))
}

// ---- what a request would get ----

/// What a request would get, without making it: the best fitting rule, the profile, root
/// folder and tags, and whether it is approved at once (upstream's advanced request
/// preview).
#[utoipa::path(
    post,
    path = "/request/preview",
    operation_id = "previewMediaRequest",
    tag = "Requests",
    request_body = mediarr_users::model::MediaRequestPreviewInput,
    responses(
        (status = 200, description = "What it would get", body = mediarr_users::model::MediaRequestPreview),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn preview_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<mediarr_users::model::MediaRequestPreviewInput>,
) -> ApiResult<mediarr_users::model::MediaRequestPreview> {
    Ok(Json(users(&core)?.preview_request(input, &me).await?))
}

// ---- collections on the blocklist ----

/// Puts every film of a collection on the request blocklist.
#[utoipa::path(
    post,
    path = "/request/blocklist/collection/{id}",
    operation_id = "blockCollection",
    tag = "Requests",
    params(("id", description = "The collection's id at the metadata provider")),
    responses(
        (status = 200, description = "How many were added", body = MediaRequestBlockBatch),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn block_collection(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<String>,
) -> ApiResult<MediaRequestBlockBatch> {
    me.require(p::MANAGE_BLOCKLIST, "change the blocklist")?;
    Ok(Json(users(&core)?.block_collection(&id, &me).await?))
}

/// Takes every film of a collection off the request blocklist.
#[utoipa::path(
    delete,
    path = "/request/blocklist/collection/{id}",
    operation_id = "unblockCollection",
    tag = "Requests",
    params(("id", description = "The collection's id at the metadata provider")),
    responses(
        (status = 200, description = "How many were removed", body = MediaRequestBlockBatch),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn unblock_collection(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<String>,
) -> ApiResult<MediaRequestBlockBatch> {
    me.require(p::MANAGE_BLOCKLIST, "change the blocklist")?;
    Ok(Json(users(&core)?.unblock_collection(&id).await?))
}

// ---- statuses set by hand ----

#[derive(Debug, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct MarkQuery {
    /// Only titles with this status.
    pub status: Option<MediaAvailability>,
}

/// The titles whose status was set by hand.
#[utoipa::path(
    get,
    path = "/media/status",
    operation_id = "listMediaStatusMarks",
    tag = "Requests",
    params(MarkQuery),
    responses((status = 200, description = "The titles", body = Vec<MediaStatusMark>), Unauthorized, Forbidden, answers::Internal)
)]
pub async fn list_marks(
    State(core): State<Core>,
    Query(query): Query<MarkQuery>,
) -> ApiResult<Vec<MediaStatusMark>> {
    Ok(Json(users(&core)?.status_marks(query.status).await?))
}

/// Sets the status of a title by hand (available, partly available, processing, pending,
/// deleted), or clears it with `unknown`. `204` when it was cleared.
#[utoipa::path(
    post,
    path = "/media/status",
    operation_id = "setMediaStatus",
    tag = "Requests",
    request_body = MediaStatusInput,
    responses(
        (status = 200, description = "The status set", body = MediaStatusMark),
        (status = 204, description = "The status set by hand was cleared"),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_mark(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<MediaStatusInput>,
) -> Result<Response, ApiError> {
    match users(&core)?.set_status_mark(input, &me).await? {
        Some(mark) => Ok(Json(mark).into_response()),
        None => Ok(StatusCode::NO_CONTENT.into_response()),
    }
}

/// Clears what the request platform knows of a title: its requests and the statuses set by
/// hand. The library and the blocklist stay.
#[utoipa::path(
    delete,
    path = "/media",
    operation_id = "clearMedia",
    tag = "Requests",
    params(MediaTitleRef),
    responses((status = 204, description = "Cleared"), answers::Invalid, answers::OtherSite, Unauthorized, Forbidden, answers::Internal)
)]
pub async fn clear_media(
    State(core): State<Core>,
    Query(target): Query<MediaTitleRef>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.clear_media(&target).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Deletes the files of one version of a title and stops tracking that version, then marks it
/// deleted: the 4K version when `is4k` is set, otherwise the standard one. When the title has
/// further versions they stay, with their files; when the choice names every version the whole
/// title is removed. Answers `404` when the title has no such version. Refused in safe mode.
#[utoipa::path(
    delete,
    path = "/media/file",
    operation_id = "deleteRequestedTitleFiles",
    tag = "Requests",
    params(MediaTitleRef),
    responses(
        (status = 204, description = "Deleted"),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_media_files(
    State(core): State<Core>,
    Caller(me): Caller,
    Query(target): Query<MediaTitleRef>,
) -> Result<StatusCode, ApiError> {
    let users = users(&core)?;
    let Some(title_id) = users.library_title_of(&target).await? else {
        return Err(ApiError::not_found("this title is not in the library"));
    };
    // A delete names one presence of the title: its 4K version, or the standard one. The library
    // keeps every version of a title together and can only remove them all at once, so work out
    // which versions the choice names before anything is deleted. When others would be left
    // behind, refuse rather than take their files along with the chosen version's.
    let four_k_name = users.request_settings().of(&target.media_type).four_k_version_name;
    let versions = core.library().get_title(title_id).await?.title.versions;
    let names: Vec<String> = versions.iter().map(|v| v.name.clone()).collect();
    match plan_version_deletion(&names, &four_k_name, target.is_4k) {
        VersionDeletion::None => {
            return Err(ApiError::not_found(if target.is_4k {
                "this title has no 4K version"
            } else {
                "this title has no standard version"
            }));
        }
        VersionDeletion::BesideOthers => {
            // The title keeps its other versions: delete the folders and stop tracking only the
            // versions the choice names, one at a time under the title's turn. The whole-title
            // path below is reached only when nothing of the title is left afterwards.
            let pipeline = core
                .service::<mediarr_import::Pipeline>()
                .ok_or_else(|| ApiError::internal("the import pipeline is not running"))?;
            for version in versions.iter().filter(|v| is_four_k_name(&v.name, &four_k_name) == target.is_4k) {
                pipeline.delete_version_folder(version.id).await?;
                core.library().delete_version(version.id).await?;
            }
            users
                .set_status_mark(
                    MediaStatusInput {
                        media_type: target.media_type.clone(),
                        source: target.source.clone(),
                        foreign_id: target.foreign_id.clone(),
                        status: MediaAvailability::Deleted,
                        is_4k: target.is_4k,
                    },
                    &me,
                )
                .await?;
            return Ok(StatusCode::NO_CONTENT);
        }
        VersionDeletion::WholeTitle => {}
    }
    match target.media_type.as_str() {
        mediarr_movies::MEDIA_TYPE => {
            let options =
                mediarr_movies::service::DeleteOptions { delete_files: true, add_import_exclusion: false };
            super::movies::movies(&core)?.delete(title_id, &options).await?;
        }
        mediarr_tv::MEDIA_TYPE => {
            let options = mediarr_tv::service::DeleteOptions { delete_files: true, ..Default::default() };
            super::tv::series(&core)?.delete(title_id, &options).await?;
        }
        mediarr_music::MEDIA_TYPE => {
            let options = mediarr_music::service::DeleteOptions { delete_files: true, ..Default::default() };
            super::artist::artists(&core)?.delete(title_id, &options).await?;
        }
        other => return Err(ApiError::invalid(format!("files of {other} titles are not deleted here"))),
    }
    users
        .set_status_mark(
            MediaStatusInput {
                media_type: target.media_type.clone(),
                source: target.source.clone(),
                foreign_id: target.foreign_id.clone(),
                status: MediaAvailability::Deleted,
                is_4k: target.is_4k,
            },
            &me,
        )
        .await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What a file-delete of a title names among its versions. The 4K version is told apart by its
/// name; `is_4k` names it, and otherwise every version that is not the 4K one is named.
enum VersionDeletion {
    /// No version of the title answers the choice.
    None,
    /// Every version answers it, so removing the whole title removes exactly those files.
    WholeTitle,
    /// The named versions sit beside others that the choice does not name.
    BesideOthers,
}

/// Whether a version's name marks it as the one 4K requests go to: compared without case and
/// surrounding space to the configured name, which when empty names no version.
fn is_four_k_name(name: &str, four_k_name: &str) -> bool {
    let four_k_name = four_k_name.trim();
    !four_k_name.is_empty() && name.trim().eq_ignore_ascii_case(four_k_name)
}

fn plan_version_deletion(version_names: &[String], four_k_name: &str, is_4k: bool) -> VersionDeletion {
    let mut named = 0usize;
    let mut kept = 0usize;
    for name in version_names {
        if is_four_k_name(name, four_k_name) == is_4k {
            named += 1;
        } else {
            kept += 1;
        }
    }
    if named == 0 {
        VersionDeletion::None
    } else if kept == 0 {
        VersionDeletion::WholeTitle
    } else {
        VersionDeletion::BesideOthers
    }
}

// ---- Tautulli ----

/// Where Tautulli is; the API key is masked.
#[utoipa::path(
    get,
    path = "/settings/tautulli",
    operation_id = "getTautulliSettings",
    tag = "Settings",
    responses((status = 200, description = "The settings", body = TautulliSettings), Unauthorized, Forbidden, answers::Internal)
)]
pub async fn tautulli(State(core): State<Core>) -> ApiResult<TautulliSettings> {
    Ok(Json(users(&core)?.tautulli_settings().masked()))
}

/// Saves where Tautulli is, after asking it for its version. Sending the mask back keeps the
/// stored API key; an empty host turns Tautulli off.
#[utoipa::path(
    put,
    path = "/settings/tautulli",
    operation_id = "saveTautulliSettings",
    tag = "Settings",
    request_body = TautulliSettings,
    responses(
        (status = 200, description = "The settings", body = TautulliSettings),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn save_tautulli(
    State(core): State<Core>,
    Body(input): Body<TautulliSettings>,
) -> ApiResult<TautulliSettings> {
    Ok(Json(users(&core)?.save_tautulli(input).await?))
}

/// Asks Tautulli, as set up or as given, for its version.
#[utoipa::path(
    post,
    path = "/settings/tautulli/test",
    operation_id = "testTautulli",
    tag = "Settings",
    request_body = TautulliSettings,
    responses(
        (status = 200, description = "Tautulli answered", body = TautulliTest),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn test_tautulli(
    State(core): State<Core>,
    Body(mut input): Body<TautulliSettings>,
) -> ApiResult<TautulliTest> {
    let users = users(&core)?;
    if input.api_key == mediarr_users::tautulli::KEY_MASK {
        input.api_key = users.tautulli_settings().api_key;
    }
    Ok(Json(users.tautulli_info(&input).await?))
}

/// What one watched, from Tautulli.
#[utoipa::path(
    get,
    path = "/me/watch-data",
    operation_id = "getMyWatchData",
    tag = "Users",
    responses(
        (status = 200, description = "Plays and the last titles watched", body = UserWatchData),
        answers::Invalid,
        Unauthorized,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn my_watch_data(State(core): State<Core>, Caller(me): Caller) -> ApiResult<UserWatchData> {
    Ok(Json(users(&core)?.watch_data(me.id()).await?))
}

/// What a user watched, from Tautulli.
#[utoipa::path(
    get,
    path = "/user/{id}/watch-data",
    operation_id = "getUserWatchData",
    tag = "Users",
    params(("id", description = "Id of the user")),
    responses(
        (status = 200, description = "Plays and the last titles watched", body = UserWatchData),
        answers::Invalid,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn user_watch_data(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<UserWatchData> {
    Ok(Json(users(&core)?.watch_data(id).await?))
}

pub fn routes() -> utoipa_axum::router::OpenApiRouter<Core> {
    use utoipa_axum::routes;
    utoipa_axum::router::OpenApiRouter::new()
        .routes(routes!(quick_connect_start))
        .routes(routes!(quick_connect_check))
        .routes(routes!(quick_connect_login))
        .routes(routes!(password_reset))
        .routes(routes!(password_reset_finish))
        .routes(routes!(backdrops))
        .routes(routes!(backdrop))
        .routes(routes!(avatar))
        .routes(routes!(user_by_media_server_id))
        .routes(routes!(link_mine, unlink_mine))
        .routes(routes!(link_user, unlink_user))
        .routes(routes!(link_quick_connect))
        .routes(routes!(link_quick_connect_start))
        .routes(routes!(link_quick_connect_check))
        .routes(routes!(link_plex))
        .routes(routes!(preview_request))
        .routes(routes!(block_collection, unblock_collection))
        .routes(routes!(list_marks, set_mark))
        .routes(routes!(known_media, clear_media))
        .routes(routes!(delete_media_files))
        .routes(routes!(tautulli, save_tautulli))
        .routes(routes!(test_tautulli))
        .routes(routes!(my_watch_data))
        .routes(routes!(user_watch_data))
}
