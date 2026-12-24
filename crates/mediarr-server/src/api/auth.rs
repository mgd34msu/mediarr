//! Signing in and out, the first owner, and what the signed-in user does with their own
//! account: profile, password, sessions, API keys and watchlist.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_mediaservers::model::MediaServerKind;
use mediarr_users::auth::SignedIn;
use mediarr_users::model::{
    AuthLocalLogin, AuthMe, AuthMediaServerLogin, AuthPlexLogin, AuthPlexPin, AuthSessionView, AuthSetup,
    AuthStatus, UserApiKeyCreated, UserApiKeyInput, UserApiKeyView, UserDetail, UserPasswordChange,
    UserProfileChange, UserWatchlistEntry, UserWatchlistInput,
};
use mediarr_users::{Error, Users};

use super::{ApiError, ApiResult, Body, Path, answers};
use crate::auth::{Caller, Client, MaybeCaller, session_cookie};

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        let message = error.to_string();
        let with = |status: StatusCode, code: &'static str| Self { status, code, message: message.clone() };
        match error {
            Error::NotFound(_) => Self::not_found(message),
            Error::Invalid(_) => Self::invalid(message),
            Error::Conflict(_) => with(StatusCode::CONFLICT, "conflict"),
            Error::Unauthorized(_) => with(StatusCode::UNAUTHORIZED, "unauthorized"),
            Error::Forbidden(_) => with(StatusCode::FORBIDDEN, "forbidden"),
            Error::QuotaExceeded(_) => with(StatusCode::FORBIDDEN, "quota_exceeded"),
            Error::SafeMode(_) => with(StatusCode::FORBIDDEN, "safe_mode"),
            Error::Unavailable(_) => with(StatusCode::SERVICE_UNAVAILABLE, "unavailable"),
            Error::MediaServer(inner) => inner.into(),
            Error::Metadata(inner) => inner.into(),
            Error::Core(inner) => inner.into(),
            Error::Db(inner) => mediarr_core::Error::Query(inner).into(),
            Error::Internal(inner) => mediarr_core::Error::Internal(inner).into(),
        }
    }
}

impl From<mediarr_mediaservers::Error> for ApiError {
    fn from(error: mediarr_mediaservers::Error) -> Self {
        use mediarr_mediaservers::Error as E;
        let message = error.to_string();
        match error {
            E::NotFound(_) => Self::not_found(message),
            E::Invalid(_) => Self::invalid(message),
            E::Conflict(_) => Self { status: StatusCode::CONFLICT, code: "conflict", message },
            E::SafeMode(_) => Self { status: StatusCode::FORBIDDEN, code: "safe_mode", message },
            E::Unreachable { .. } | E::Authentication { .. } | E::Server { .. } => {
                Self { status: StatusCode::SERVICE_UNAVAILABLE, code: "unavailable", message }
            }
            E::Core(inner) => inner.into(),
            E::Db(inner) => mediarr_core::Error::Query(inner).into(),
            E::Internal(inner) => mediarr_core::Error::Internal(inner).into(),
        }
    }
}

/// `unauthorized`: nobody is signed in, or the credentials are not accepted. With
/// `setup_required` instead, no owner exists yet.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 401)]
pub struct Unauthorized(pub super::ErrorBody);

/// `forbidden`: the signed-in user lacks the permission this needs; `quota_exceeded`: they
/// have used up what they may request.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 403)]
pub struct Forbidden(pub super::ErrorBody);

/// `unavailable`: a service this needs (plex.tv, a media server, a metadata provider) could
/// not be reached or answered with an error.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 503)]
pub struct Unavailable(pub super::ErrorBody);

pub(crate) fn users(core: &Core) -> Result<Arc<Users>, ApiError> {
    core.service::<Users>()
        .ok_or_else(|| mediarr_core::Error::Internal("the users service is not running".into()).into())
}

async fn me_of(users: &Users, identity: &mediarr_users::Identity) -> Result<AuthMe, ApiError> {
    let detail = users.user_detail(identity.id()).await?;
    Ok(AuthMe { user: detail.user, preferences: detail.preferences, via: identity.via.to_string() })
}

/// Answers a sign-in with the user and the session cookie.
pub(crate) async fn signed_in(
    core: &Core,
    users: &Users,
    signed: SignedIn,
    client: &Client,
) -> Result<Response, ApiError> {
    let me = me_of(users, &signed.identity).await?;
    let mut headers = HeaderMap::new();
    headers
        .insert(header::SET_COOKIE, session_cookie(core, Some(&signed.token), signed.max_age, client.secure));
    Ok((StatusCode::OK, headers, Json(me)).into_response())
}

/// What the sign-in page needs: whether an owner is to be set up, and the ways to sign in.
#[utoipa::path(
    get,
    path = "/auth/status",
    operation_id = "getAuthStatus",
    tag = "Auth",
    responses((status = 200, description = "How to sign in", body = AuthStatus), answers::Internal)
)]
pub async fn status(State(core): State<Core>, MaybeCaller(caller): MaybeCaller) -> ApiResult<AuthStatus> {
    let mut status = users(&core)?.status(caller.is_some()).await?;
    if let Some(notifications) = core.service::<mediarr_notifications::Notifications>() {
        status.email_enabled = notifications.email_enabled().await.unwrap_or(false);
        status.enable_push_registration = notifications.web_push_enabled().await.unwrap_or(false);
        status.vapid_public = notifications.ctx().vapid.public_key().to_string();
    }
    status.password_reset = status.password_reset && status.email_enabled;
    Ok(Json(status))
}

/// The signed-in user.
#[utoipa::path(
    get,
    path = "/auth/me",
    operation_id = "getAuthMe",
    tag = "Auth",
    responses((status = 200, description = "The user", body = AuthMe), Unauthorized, answers::Internal)
)]
pub async fn me(State(core): State<Core>, Caller(identity): Caller) -> ApiResult<AuthMe> {
    let users = users(&core)?;
    Ok(Json(me_of(&users, &identity).await?))
}

/// Makes the owner on first run, with a password, and signs them in.
#[utoipa::path(
    post,
    path = "/auth/setup",
    operation_id = "setupOwner",
    tag = "Auth",
    request_body = AuthSetup,
    responses(
        (status = 200, description = "The owner, signed in; the session cookie is set", body = AuthMe),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn setup(
    State(core): State<Core>,
    client: Client,
    Body(input): Body<AuthSetup>,
) -> Result<Response, ApiError> {
    let users = users(&core)?;
    let signed = users.setup(input, &client.info).await?;
    signed_in(&core, &users, signed, &client).await
}

/// Signs in with a user name (or email) and password.
#[utoipa::path(
    post,
    path = "/auth/login/local",
    operation_id = "loginLocal",
    tag = "Auth",
    request_body = AuthLocalLogin,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = AuthMe),
        answers::OtherSite,
        Unauthorized,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn login_local(
    State(core): State<Core>,
    client: Client,
    Body(input): Body<AuthLocalLogin>,
) -> Result<Response, ApiError> {
    let users = users(&core)?;
    let signed = users.login_local(input, &client.info).await?;
    signed_in(&core, &users, signed, &client).await
}

/// Signs in with an account of the Jellyfin server set up here.
#[utoipa::path(
    post,
    path = "/auth/login/jellyfin",
    operation_id = "loginJellyfin",
    tag = "Auth",
    request_body = AuthMediaServerLogin,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = AuthMe),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn login_jellyfin(
    State(core): State<Core>,
    client: Client,
    Body(input): Body<AuthMediaServerLogin>,
) -> Result<Response, ApiError> {
    let users = users(&core)?;
    let signed = users.login_media_server(MediaServerKind::Jellyfin, input, &client.info).await?;
    signed_in(&core, &users, signed, &client).await
}

/// Signs in with an account of the Emby server set up here.
#[utoipa::path(
    post,
    path = "/auth/login/emby",
    operation_id = "loginEmby",
    tag = "Auth",
    request_body = AuthMediaServerLogin,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = AuthMe),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn login_emby(
    State(core): State<Core>,
    client: Client,
    Body(input): Body<AuthMediaServerLogin>,
) -> Result<Response, ApiError> {
    let users = users(&core)?;
    let signed = users.login_media_server(MediaServerKind::Emby, input, &client.info).await?;
    signed_in(&core, &users, signed, &client).await
}

/// Starts signing in with Plex: a PIN, and the plex.tv address to send the visitor to.
#[utoipa::path(
    post,
    path = "/auth/plex/pin",
    operation_id = "createPlexPin",
    tag = "Auth",
    responses(
        (status = 200, description = "The PIN", body = AuthPlexPin),
        answers::OtherSite,
        Forbidden,
        Unavailable,
        answers::Internal
    )
)]
pub async fn plex_pin(State(core): State<Core>) -> ApiResult<AuthPlexPin> {
    Ok(Json(users(&core)?.plex_pin().await?))
}

/// Finishes signing in with Plex once the visitor signed in at plex.tv. `202` while they have
/// not yet: ask again.
#[utoipa::path(
    post,
    path = "/auth/login/plex",
    operation_id = "loginPlex",
    tag = "Auth",
    request_body = AuthPlexLogin,
    responses(
        (status = 200, description = "Signed in; the session cookie is set", body = AuthMe),
        (status = 202, description = "The visitor has not finished at plex.tv yet"),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn login_plex(
    State(core): State<Core>,
    client: Client,
    Body(input): Body<AuthPlexLogin>,
) -> Result<Response, ApiError> {
    let users = users(&core)?;
    match users.login_plex(input.pin_id, input.remember, &client.info).await? {
        Some(signed) => signed_in(&core, &users, signed, &client).await,
        None => Ok(StatusCode::ACCEPTED.into_response()),
    }
}

/// The cookie that binds a single sign-on under way to the browser that started it.
const OIDC_COOKIE: &str = "mediarr_oidc";

fn base_path(core: &Core) -> String {
    core.config().url_base.trim_end_matches('/').to_string()
}

fn oidc_cookie(core: &Core, state: Option<&str>, secure: bool) -> Option<axum::http::HeaderValue> {
    let base = base_path(core);
    let path = if base.is_empty() { "/".to_string() } else { base };
    let mut value = match state {
        Some(state) => format!("{OIDC_COOKIE}={state}; Path={path}; HttpOnly; SameSite=Lax; Max-Age=600"),
        None => format!("{OIDC_COOKIE}=; Path={path}; HttpOnly; SameSite=Lax; Max-Age=0"),
    };
    if secure {
        value.push_str("; Secure");
    }
    axum::http::HeaderValue::from_str(&value).ok()
}

/// Back to the sign-in page, saying why single sign-on did not work.
fn sso_failed(core: &Core, message: &str) -> Response {
    let query: String =
        url::form_urlencoded::Serializer::new(String::new()).append_pair("ssoError", message).finish();
    let mut headers = HeaderMap::new();
    if let Ok(location) = axum::http::HeaderValue::from_str(&format!("{}/?{query}", base_path(core))) {
        headers.insert(header::LOCATION, location);
    }
    headers.insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    (StatusCode::FOUND, headers).into_response()
}

/// Where single sign-on starts.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct OidcStartQuery {
    /// The path inside Mediarr to go on to once signed in.
    #[param(value_type = String, required = false)]
    pub return_url: Option<String>,
    /// Whether the session outlasts the browser.
    #[param(value_type = bool, required = false)]
    pub remember: Option<bool>,
}

/// Starts single sign-on: sends the browser to the OpenID Connect provider (upstream's
/// `/login/sso`). When it cannot start, back to the sign-in page with `ssoError`.
#[utoipa::path(
    get,
    path = "/auth/oidc/start",
    operation_id = "startOidcLogin",
    tag = "Auth",
    params(OidcStartQuery),
    responses((status = 302, description = "To the provider, or back to the sign-in page with why not"))
)]
pub async fn oidc_start(
    State(core): State<Core>,
    client: Client,
    super::Query(query): super::Query<OidcStartQuery>,
) -> Response {
    let users = match users(&core) {
        Ok(users) => users,
        Err(error) => return sso_failed(&core, &error.message),
    };
    let start = match users
        .oidc_start(query.return_url.as_deref().unwrap_or("/"), query.remember.unwrap_or(true))
        .await
    {
        Ok(start) => start,
        Err(error) => {
            tracing::warn!(%error, "single sign-on could not start");
            return sso_failed(&core, &error.to_string());
        }
    };
    let mut headers = HeaderMap::new();
    match axum::http::HeaderValue::from_str(&start.url) {
        Ok(location) => headers.insert(header::LOCATION, location),
        Err(_) => return sso_failed(&core, "the provider's address cannot be sent to a browser"),
    };
    if let Some(cookie) = oidc_cookie(&core, Some(&start.state), client.secure) {
        headers.insert(header::SET_COOKIE, cookie);
    }
    headers.insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
    headers.insert(header::REFERRER_POLICY, axum::http::HeaderValue::from_static("no-referrer"));
    (StatusCode::FOUND, headers).into_response()
}

/// Where the OpenID Connect provider sends the browser back to: signs in and goes on to the
/// page the sign-in started from, or back to the sign-in page with `ssoError`.
#[utoipa::path(
    get,
    path = "/auth/oidc/callback",
    operation_id = "finishOidcLogin",
    tag = "Auth",
    params(mediarr_users::oidc::OidcCallback),
    responses((status = 302, description = "Signed in and on to Mediarr, or back to the sign-in page with why not"))
)]
pub async fn oidc_callback(
    State(core): State<Core>,
    client: Client,
    request_headers: HeaderMap,
    super::Query(callback): super::Query<mediarr_users::oidc::OidcCallback>,
) -> Response {
    let users = match users(&core) {
        Ok(users) => users,
        Err(error) => return sso_failed(&core, &error.message),
    };
    let browser = crate::auth::cookie(&request_headers, OIDC_COOKIE);
    let mut response = match users.oidc_finish(&callback, browser.as_deref(), &client.info).await {
        Ok((signed, return_to)) => {
            let mut headers = HeaderMap::new();
            if let Ok(location) =
                axum::http::HeaderValue::from_str(&format!("{}{return_to}", base_path(&core)))
            {
                headers.insert(header::LOCATION, location);
            }
            headers.append(
                header::SET_COOKIE,
                session_cookie(&core, Some(&signed.token), signed.max_age, client.secure),
            );
            headers.insert(header::CACHE_CONTROL, axum::http::HeaderValue::from_static("no-store"));
            (StatusCode::FOUND, headers).into_response()
        }
        Err(error) => sso_failed(&core, &error.to_string()),
    };
    if let Some(cookie) = oidc_cookie(&core, None, client.secure) {
        response.headers_mut().append(header::SET_COOKIE, cookie);
    }
    response
        .headers_mut()
        .insert(header::REFERRER_POLICY, axum::http::HeaderValue::from_static("no-referrer"));
    response
}

/// Signs out: the session ends and the cookie is removed.
#[utoipa::path(
    post,
    path = "/auth/logout",
    operation_id = "logout",
    tag = "Auth",
    responses((status = 204, description = "Signed out"), answers::OtherSite, Unauthorized, answers::Internal)
)]
pub async fn logout(
    State(core): State<Core>,
    client: Client,
    Caller(identity): Caller,
) -> Result<Response, ApiError> {
    users(&core)?.logout(&identity).await?;
    let mut headers = HeaderMap::new();
    headers.insert(header::SET_COOKIE, session_cookie(&core, None, None, client.secure));
    Ok((StatusCode::NO_CONTENT, headers).into_response())
}

// ----- the signed-in user's own account --------------------------------------------------------

/// The signed-in user with their settings and quotas.
#[utoipa::path(
    get,
    path = "/me/profile",
    operation_id = "getMyProfile",
    tag = "Auth",
    responses((status = 200, description = "The user", body = UserDetail), Unauthorized, answers::Internal)
)]
pub async fn profile(State(core): State<Core>, Caller(identity): Caller) -> ApiResult<UserDetail> {
    Ok(Json(users(&core)?.user_detail(identity.id()).await?))
}

/// Changes the signed-in user's name, email and settings.
#[utoipa::path(
    put,
    path = "/me/profile",
    operation_id = "updateMyProfile",
    tag = "Auth",
    request_body = UserProfileChange,
    responses(
        (status = 200, description = "The user", body = UserDetail),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_profile(
    State(core): State<Core>,
    Caller(identity): Caller,
    Body(change): Body<UserProfileChange>,
) -> ApiResult<UserDetail> {
    Ok(Json(users(&core)?.update_profile(&identity, change).await?))
}

/// Changes the signed-in user's password. Their other sessions end.
#[utoipa::path(
    put,
    path = "/me/password",
    operation_id = "changeMyPassword",
    tag = "Auth",
    request_body = UserPasswordChange,
    responses(
        (status = 204, description = "Changed"),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn change_password(
    State(core): State<Core>,
    Caller(identity): Caller,
    Body(change): Body<UserPasswordChange>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.change_password(&identity, change).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The signed-in user's sessions.
#[utoipa::path(
    get,
    path = "/me/session",
    operation_id = "listMySessions",
    tag = "Auth",
    responses((status = 200, description = "The sessions", body = Vec<AuthSessionView>), Unauthorized, answers::Internal)
)]
pub async fn sessions(State(core): State<Core>, Caller(identity): Caller) -> ApiResult<Vec<AuthSessionView>> {
    Ok(Json(users(&core)?.sessions(identity.id(), identity.session.as_deref()).await?))
}

/// Ends one of the signed-in user's sessions.
#[utoipa::path(
    delete,
    path = "/me/session/{id}",
    operation_id = "revokeMySession",
    tag = "Auth",
    params(("id", description = "The session's id as listed")),
    responses((status = 204, description = "Ended"), answers::Invalid, answers::OtherSite, Unauthorized, answers::NotFound, answers::Internal)
)]
pub async fn revoke_session(
    State(core): State<Core>,
    Caller(identity): Caller,
    Path(id): Path<String>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.revoke_session(identity.id(), &id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The signed-in user's API keys; the keys themselves are not shown again.
#[utoipa::path(
    get,
    path = "/me/apikey",
    operation_id = "listMyApiKeys",
    tag = "Auth",
    responses((status = 200, description = "The keys", body = Vec<UserApiKeyView>), Unauthorized, answers::Internal)
)]
pub async fn api_keys(State(core): State<Core>, Caller(identity): Caller) -> ApiResult<Vec<UserApiKeyView>> {
    Ok(Json(users(&core)?.api_keys(identity.id()).await?))
}

/// Makes an API key for the signed-in user. The key is in this answer only.
#[utoipa::path(
    post,
    path = "/me/apikey",
    operation_id = "createMyApiKey",
    tag = "Auth",
    request_body = UserApiKeyInput,
    responses(
        (status = 201, description = "The key", body = UserApiKeyCreated),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_api_key(
    State(core): State<Core>,
    Caller(identity): Caller,
    Body(input): Body<UserApiKeyInput>,
) -> Result<(StatusCode, Json<UserApiKeyCreated>), ApiError> {
    Ok((StatusCode::CREATED, Json(users(&core)?.create_api_key(identity.id(), &input.name).await?)))
}

/// Removes one of the signed-in user's API keys.
#[utoipa::path(
    delete,
    path = "/me/apikey/{id}",
    operation_id = "deleteMyApiKey",
    tag = "Auth",
    params(("id", description = "Id of the key")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, answers::NotFound, answers::Internal)
)]
pub async fn delete_api_key(
    State(core): State<Core>,
    Caller(identity): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.delete_api_key(identity.id(), id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The signed-in user's watchlist.
#[utoipa::path(
    get,
    path = "/me/watchlist",
    operation_id = "listMyWatchlist",
    tag = "Auth",
    responses((status = 200, description = "The watchlist", body = Vec<UserWatchlistEntry>), Unauthorized, answers::Internal)
)]
pub async fn watchlist(
    State(core): State<Core>,
    Caller(identity): Caller,
) -> ApiResult<Vec<UserWatchlistEntry>> {
    Ok(Json(users(&core)?.watchlist(identity.id(), &identity).await?))
}

/// Puts a title on the signed-in user's watchlist.
#[utoipa::path(
    post,
    path = "/me/watchlist",
    operation_id = "addToMyWatchlist",
    tag = "Auth",
    request_body = UserWatchlistInput,
    responses(
        (status = 200, description = "The entry", body = UserWatchlistEntry),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn add_watchlist(
    State(core): State<Core>,
    Caller(identity): Caller,
    Body(input): Body<UserWatchlistInput>,
) -> ApiResult<UserWatchlistEntry> {
    Ok(Json(users(&core)?.add_watchlist(&identity, input).await?))
}

/// Takes a title off the signed-in user's watchlist.
#[utoipa::path(
    delete,
    path = "/me/watchlist/{id}",
    operation_id = "removeFromMyWatchlist",
    tag = "Auth",
    params(("id", description = "Id of the entry")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, answers::NotFound, answers::Internal)
)]
pub async fn remove_watchlist(
    State(core): State<Core>,
    Caller(identity): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.remove_watchlist(&identity, id).await?;
    Ok(StatusCode::NO_CONTENT)
}
