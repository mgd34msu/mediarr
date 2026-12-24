//! Who is asking, and whether they may: every request to the API, and to the Newznab and
//! Torznab addresses, passes through [`authenticate`].
//!
//! A request is recognised by an API key (`X-Api-Key`, or the `apikey` query parameter that
//! Newznab clients send), the session cookie, HTTP Basic credentials, or the user header of a
//! trusted proxy, as the sign-in settings say. What each address needs is in [`rule_for`]: a
//! few are open to anyone, some to anyone signed in, the rest to the permissions they name.

use std::net::{IpAddr, SocketAddr};

use axum::extract::{ConnectInfo, FromRequestParts, Request, State};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_users::auth::{ClientInfo, Credentials};
use mediarr_users::permissions as p;
use mediarr_users::settings::AuthMethod;
use mediarr_users::{Identity, Users};

use crate::api::ApiError;

/// The cookie a browser's session is kept in.
pub const SESSION_COOKIE: &str = "mediarr_session";

/// What an address needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Rule {
    /// Anyone, signed in or not.
    Open,
    /// Anyone signed in.
    SignedIn,
    /// Someone holding one of these permissions.
    Any(&'static [i64]),
}

const SETTINGS: Rule = Rule::Any(&[p::MANAGE_SETTINGS]);
const LIBRARY_READ: Rule = Rule::Any(&[p::MANAGE_SETTINGS, p::MANAGE_REQUESTS]);
const CHOICES: Rule =
    Rule::Any(&[p::MANAGE_SETTINGS, p::MANAGE_REQUESTS, p::REQUEST_ADVANCED, p::MANAGE_USERS]);
const USERS: Rule = Rule::Any(&[p::MANAGE_USERS]);

/// Percent-decodes one path segment the way the router does before it matches a handler, so a
/// rule cannot be slipped past by writing a letter of a segment as `%xx`: without this
/// `settings/%75pdates` would miss the administrator-only rule for `settings/updates` and fall
/// to the weaker default. Only `%xx` is decoded, and `+` is left as is, exactly as in a path;
/// bytes that are not valid UTF-8 become the replacement character, which matches no keyword.
fn decode_segment(segment: &str) -> std::borrow::Cow<'_, str> {
    if !segment.contains('%') {
        return std::borrow::Cow::Borrowed(segment);
    }
    let bytes = segment.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    let hex = |b: u8| (b as char).to_digit(16).map(|d| d as u8);
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 3 <= bytes.len()
            && let (Some(h), Some(l)) = (hex(bytes[i + 1]), hex(bytes[i + 2]))
        {
            out.push(h << 4 | l);
            i += 3;
        } else {
            out.push(bytes[i]);
            i += 1;
        }
    }
    std::borrow::Cow::Owned(String::from_utf8_lossy(&out).into_owned())
}

/// What an address below `/api/v1` needs, by method and path.
pub fn rule_for(method: &Method, path: &str) -> Rule {
    let reads = matches!(*method, Method::GET | Method::HEAD);
    let segments: Vec<std::borrow::Cow<'_, str>> =
        path.trim_matches('/').split('/').map(decode_segment).collect();
    let first = segments.first().map(|s| s.as_ref()).unwrap_or_default();
    let second = segments.get(1).map(|s| s.as_ref()).unwrap_or_default();
    match first {
        "ping" | "openapi.json" => Rule::Open,
        // The words of the interface are those of the web pages, which anyone may load.
        "localization" => Rule::Open,
        "auth" => match second {
            // The sign-in page's pictures and a forgotten password are for people not signed in.
            "status" | "login" | "setup" | "plex" | "oidc" | "backdrops" | "password" => Rule::Open,
            _ => Rule::SignedIn,
        },
        "me" | "discover" | "request" | "issue" | "events" | "avatarproxy" => Rule::SignedIn,
        "media" => Rule::Any(&[p::MANAGE_REQUESTS]),
        // A backup holds the whole database, password hashes and the configuration file's
        // secrets included, and restoring one replaces every account. Only an administrator may
        // read, create or restore one.
        "backup" => Rule::Any(&[p::ADMIN]),
        "user" => match second {
            "permissions" | "roles" => Rule::SignedIn,
            _ => USERS,
        },
        // Those who manage users import them from the servers: they see the list of servers
        // (never their tokens) and their accounts.
        "mediaserver"
            if reads && (second.is_empty() || segments.get(2).map(|s| s.as_ref()) == Some("accounts")) =>
        {
            Rule::Any(&[p::MANAGE_SETTINGS, p::MANAGE_USERS])
        }
        "mediaserver" => SETTINGS,
        "system" if second == "status" => Rule::SignedIn,
        // Updating runs programs and replaces the program itself; choosing where the update
        // comes from decides what code runs. Both are for administrators.
        "system" if second == "update" => Rule::Any(&[p::ADMIN]),
        // The single sign-on client secret is as sensitive as the sign-in settings it belongs
        // to: a wrong or removed secret stops everyone signing in through the provider, so only
        // an administrator may read or set it, matching /settings/auth and /settings/authSecrets.
        "system" if second == "oidc" => Rule::Any(&[p::ADMIN]),
        "settings" if second == "updates" => Rule::Any(&[p::ADMIN]),
        // The sign-in settings decide who reaches the server and as whom: the method, whether
        // sign-in is waived, the trusted proxies, and the single sign-on secret. Turning
        // sign-in off, or editing these, crosses into owning the instance, so only an
        // administrator may read or change them.
        "settings" if matches!(second, "auth" | "authSecrets") => Rule::Any(&[p::ADMIN]),
        // How dates and lists are shown is read by every page.
        "settings" if reads && second == "ui" => Rule::SignedIn,
        "mediatype" => Rule::SignedIn,
        "metadata" => {
            let third = segments.get(2).map(|s| s.as_ref()).unwrap_or_default();
            let lookup = matches!(third, "search" | "lookup" | "title" | "album" | "credits" | "artwork");
            if reads && (second == "image" || second == "mediatype" || lookup) {
                Rule::SignedIn
            } else {
                SETTINGS
            }
        }
        "library" | "title" | "version" | "item" if reads => LIBRARY_READ,
        // The list of quality profiles is a choice-list like tags and root folders: people who
        // make requests choose a profile by name, and those who manage users set a user's
        // default profile. A single profile and every change stay with the settings.
        "qualityprofile" if reads && second.is_empty() => CHOICES,
        "tag" | "rootfolder" if reads => CHOICES,
        _ => SETTINGS,
    }
}

/// The signed-in user, put into the request by [`authenticate`].
#[derive(Debug, Clone)]
pub struct Caller(pub Identity);

/// Who asks, if anyone: what [`authenticate`] found, for the handlers that serve anyone.
#[derive(Debug, Clone)]
pub struct MaybeCaller(pub Option<Identity>);

/// Where a request comes from, for the sessions that sign-in makes.
#[derive(Debug, Clone, Default)]
pub struct Client {
    pub info: ClientInfo,
    /// Whether the browser reached the server over HTTPS (said by a trusted proxy).
    pub secure: bool,
}

impl<S: Send + Sync> FromRequestParts<S> for Caller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        match parts.extensions.get::<MaybeCaller>() {
            Some(MaybeCaller(Some(identity))) => Ok(Caller(identity.clone())),
            _ => Err(unauthorized("sign in first")),
        }
    }
}

impl<S: Send + Sync> FromRequestParts<S> for MaybeCaller {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(parts.extensions.get::<MaybeCaller>().cloned().unwrap_or(MaybeCaller(None)))
    }
}

impl<S: Send + Sync> FromRequestParts<S> for Client {
    type Rejection = ApiError;

    async fn from_request_parts(parts: &mut Parts, _state: &S) -> Result<Self, Self::Rejection> {
        Ok(parts.extensions.get::<Client>().cloned().unwrap_or_default())
    }
}

pub fn unauthorized(message: impl Into<String>) -> ApiError {
    ApiError { status: StatusCode::UNAUTHORIZED, code: "unauthorized", message: message.into() }
}

pub fn forbidden(message: impl Into<String>) -> ApiError {
    ApiError { status: StatusCode::FORBIDDEN, code: "forbidden", message: message.into() }
}

fn header_text(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get(name)
        .and_then(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .map(str::to_string)
}

/// Every line of a forwarding header, joined in the order it arrives into one comma-separated
/// value. A proxy that adds its own line (HAProxy's `X-Forwarded-For`, used by pfSense and
/// OPNsense) leaves any line the visitor sent in place; reading only the first line would let
/// the visitor's forged line win, so each line is kept and the whole chain is weighed.
pub(crate) fn forwarded_header(headers: &HeaderMap, name: &str) -> Option<String> {
    let joined = headers
        .get_all(name)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .map(str::trim)
        .filter(|v| !v.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    (!joined.is_empty()).then_some(joined)
}

/// The value of one cookie.
pub fn cookie(headers: &HeaderMap, name: &str) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|v| v.to_str().ok())
        .flat_map(|v| v.split(';'))
        .find_map(|pair| {
            let (key, value) = pair.trim().split_once('=')?;
            (key == name).then(|| value.trim().to_string())
        })
}

fn query_value(query: Option<&str>, name: &str) -> Option<String> {
    query?.split('&').find_map(|pair| {
        let (key, value) = pair.split_once('=')?;
        if !key.eq_ignore_ascii_case(name) {
            return None;
        }
        let value = url::form_urlencoded::parse(format!("v={value}").as_bytes())
            .next()
            .map(|(_, v)| v.into_owned())?;
        (!value.is_empty()).then_some(value)
    })
}

fn basic(headers: &HeaderMap) -> Option<(String, String)> {
    use base64::Engine as _;
    let value = header_text(headers, header::AUTHORIZATION.as_str())?;
    let encoded = value.strip_prefix("Basic ").or_else(|| value.strip_prefix("basic "))?;
    let decoded = base64::engine::general_purpose::STANDARD.decode(encoded.trim()).ok()?;
    let text = String::from_utf8(decoded).ok()?;
    let (name, password) = text.split_once(':')?;
    Some((name.to_string(), password.to_string()))
}

/// The address a request came in on, whichever socket carried it: the plain HTTP port gives
/// a `ConnectInfo<SocketAddr>`, the HTTPS port a `ConnectInfo<TlsPeer>`. Both are checked, so
/// code that decides trust by the peer address works the same over HTTP and HTTPS.
pub(crate) fn peer(request: &Request) -> Option<IpAddr> {
    request.extensions().get::<ConnectInfo<SocketAddr>>().map(|ConnectInfo(address)| address.ip()).or_else(
        || {
            request
                .extensions()
                .get::<ConnectInfo<crate::tls::TlsPeer>>()
                .map(|ConnectInfo(peer)| peer.0.ip())
        },
    )
}

/// Recognises who sends a request and lets it through if the address allows them.
pub async fn authenticate(State(core): State<Core>, mut request: Request, next: Next) -> Response {
    let Some(users) = core.service::<Users>() else {
        return ApiError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "unavailable",
            message: "the users service is not running".into(),
        }
        .into_response();
    };
    let rule = rule_for(request.method(), request.uri().path());
    let headers = request.headers();
    let settings = users.auth_settings();
    let peer = peer(&request);
    let forwarded_for = forwarded_header(headers, "x-forwarded-for");
    let credentials = Credentials {
        api_key: header_text(headers, "x-api-key").or_else(|| query_value(request.uri().query(), "apikey")),
        session: cookie(headers, SESSION_COOKIE),
        basic: basic(headers),
        external_user: header_text(headers, settings.external_user_header.trim()),
        peer,
        forwarded_for: forwarded_for.clone(),
    };
    let trusted = users.trusted_proxy(peer);
    let client = Client {
        info: ClientInfo {
            address: users.client_address(peer, forwarded_for.as_deref()),
            user_agent: header_text(headers, header::USER_AGENT.as_str()),
        },
        secure: request.extensions().get::<ConnectInfo<crate::tls::TlsPeer>>().is_some()
            || (trusted
                && header_text(headers, "x-forwarded-proto")
                    .is_some_and(|p| p.eq_ignore_ascii_case("https"))),
    };
    let identity = match users.authenticate(&credentials).await {
        Ok(identity) => identity,
        Err(error) if rule == Rule::Open => {
            tracing::debug!(%error, "credentials on an open address were not accepted");
            None
        }
        Err(error) => return challenge(ApiError::from(error), settings.method),
    };
    // Across origins, under CORS, only a real API key may act. A page of another site can set
    // the key header only after the browser's preflight, and cannot make the browser attach
    // the session cookie for a read; a waiver or the cookie must never stand in for a key here.
    let cross_site = request.extensions().get::<crate::guard::CrossSite>().is_some();
    let identity = identity.filter(|identity| !cross_site || identity.via == "apiKey");
    let key_authorised = cross_site && identity.is_some();
    match (rule, &identity) {
        (Rule::Open, _) => {}
        (_, None) => {
            let setup = users.user_count().await.unwrap_or(0) == 0;
            let error = if setup {
                ApiError {
                    status: StatusCode::UNAUTHORIZED,
                    code: "setup_required",
                    message: "Mediarr has no owner yet: set one up first".into(),
                }
            } else {
                unauthorized("sign in first")
            };
            return challenge(error, settings.method);
        }
        (Rule::SignedIn, Some(_)) => {}
        (Rule::Any(wanted), Some(identity)) => {
            if !identity.has_any(wanted) {
                return forbidden("you do not have the permission this needs").into_response();
            }
        }
    }
    // A remembered session is extended on each use; re-send its cookie with the session's own
    // remaining life so the browser keeps it as long as the server does, instead of dropping it
    // at the time of the original sign-in. A short, browser-session cookie keeps no Max-Age.
    let refreshed_cookie =
        if let (Some(identity), Some(token)) = (identity.as_ref(), credentials.session.as_deref()) {
            users
                .session_max_age(identity)
                .await
                .ok()
                .flatten()
                .map(|age| session_cookie(&core, Some(token), Some(age), client.secure))
        } else {
            None
        };
    request.extensions_mut().insert(MaybeCaller(identity));
    request.extensions_mut().insert(client);
    // Kept for the realtime channel, which outlives this request: it re-resolves who holds the
    // socket from these so that a sign-out, a disabled account or lowered permissions take
    // effect on a connection that is already open (see `crate::api::events`).
    request.extensions_mut().insert(credentials);
    // The API key was read above; take it out of the address so that a handler whose query
    // refuses fields it does not know does not turn the request away for the `apikey` parameter
    // that Newznab-style clients put there.
    if let Some(address) = without_api_key(request.uri()) {
        *request.uri_mut() = address;
    }
    let mut response = next.run(request).await;
    // Re-send the refreshed cookie only when the handler did not set the session cookie itself.
    // A browser keeps the last cookie of a name, so appending the remembered cookie after a
    // sign-in, a single sign-on or a sign-out would undo the cookie the handler just set and
    // leave the browser as whoever it was before.
    if let Some(cookie) = refreshed_cookie {
        let prefix = format!("{SESSION_COOKIE}=");
        let handler_set_session = response
            .headers()
            .get_all(header::SET_COOKIE)
            .iter()
            .any(|value| value.as_bytes().starts_with(prefix.as_bytes()));
        if !handler_set_session {
            response.headers_mut().append(header::SET_COOKIE, cookie);
        }
    }
    // Let the guard send the cross-origin headers for this answer: a valid key authorised it.
    if key_authorised {
        response.extensions_mut().insert(crate::guard::ApiKeyCors);
    }
    response
}

/// The address without the API key in it, when it has one. The key was read; an operation that
/// refuses parameters it does not know would refuse it too.
fn without_api_key(address: &Uri) -> Option<Uri> {
    let query = address.query()?;
    let is_key = |pair: &&str| {
        let name = pair.split_once('=').map_or(*pair, |(name, _)| name);
        name.eq_ignore_ascii_case("apikey")
    };
    query.split('&').find(is_key)?;
    let kept: Vec<&str> = query.split('&').filter(|pair| !is_key(pair)).collect();
    let path = address.path();
    let without = if kept.is_empty() { path.to_string() } else { format!("{path}?{}", kept.join("&")) };
    without.parse().ok()
}

/// The Newznab and Torznab addresses: a program with an API key of a user who manages the
/// settings.
pub async fn authenticate_feed(State(core): State<Core>, request: Request, next: Next) -> Response {
    let Some(users) = core.service::<Users>() else {
        return unauthorized("the users service is not running").into_response();
    };
    let credentials = Credentials {
        api_key: header_text(request.headers(), "x-api-key")
            .or_else(|| query_value(request.uri().query(), "apikey")),
        session: cookie(request.headers(), SESSION_COOKIE),
        peer: peer(&request),
        forwarded_for: forwarded_header(request.headers(), "x-forwarded-for"),
        ..Credentials::default()
    };
    match users.authenticate(&credentials).await {
        Ok(Some(identity)) if identity.has(p::MANAGE_SETTINGS) => next.run(request).await,
        Ok(Some(_)) => forbidden("the API key's user does not manage the settings").into_response(),
        Ok(None) => unauthorized("give the API key as apikey").into_response(),
        Err(error) => ApiError::from(error).into_response(),
    }
}

/// An answer that, with the Basic method, asks the browser for a name and password.
fn challenge(error: ApiError, method: AuthMethod) -> Response {
    let ask = error.status == StatusCode::UNAUTHORIZED && method == AuthMethod::Basic;
    let mut response = error.into_response();
    if ask {
        response.headers_mut().insert(
            header::WWW_AUTHENTICATE,
            HeaderValue::from_static("Basic realm=\"Mediarr\", charset=\"UTF-8\""),
        );
    }
    response
}

/// The `Set-Cookie` value for a session, or for ending one when `token` is none.
pub fn session_cookie(
    core: &Core,
    token: Option<&str>,
    max_age: Option<std::time::Duration>,
    secure: bool,
) -> HeaderValue {
    let base = core.config().url_base.clone();
    let path = if base.is_empty() { "/".to_string() } else { base };
    let mut value = match token {
        Some(token) => format!("{SESSION_COOKIE}={token}; Path={path}; HttpOnly; SameSite=Lax"),
        None => format!("{SESSION_COOKIE}=; Path={path}; HttpOnly; SameSite=Lax; Max-Age=0"),
    };
    if let (Some(token), Some(age)) = (token, max_age) {
        let _ = token;
        value.push_str(&format!("; Max-Age={}", age.as_secs()));
    }
    if secure {
        value.push_str("; Secure");
    }
    HeaderValue::from_str(&value).unwrap_or_else(|_| HeaderValue::from_static("mediarr_session=; Max-Age=0"))
}

/// Whether a user may see an event of the realtime channel.
pub fn visible(event: &mediarr_core::Event, identity: &Identity) -> bool {
    let body = &event.body;
    let id_at = |path: &[&str]| -> Option<i64> {
        let mut value = body;
        for key in path {
            value = value.get(key)?;
        }
        value.as_i64()
    };
    match event.resource.as_str() {
        "mediaRequest" => {
            body.is_null()
                || identity.has_any(&[p::MANAGE_REQUESTS, p::REQUEST_VIEW])
                || id_at(&["requestedBy", "id"]) == Some(identity.id())
        }
        "issue" => {
            body.is_null()
                || identity.has_any(&[p::MANAGE_ISSUES, p::VIEW_ISSUES])
                || id_at(&["createdBy", "id"]) == Some(identity.id())
        }
        // Two different things share this name. A personal notice to one or more users carries
        // a `recipients` list and goes only to those it names. The settings of a notification
        // (its configuration and its health) carry none; they are a settings resource and
        // follow the same rule their routes do, so a change reaches those who manage the
        // settings and nobody else, instead of being dropped for everyone for lack of a list.
        "notification" => match body.get("recipients").and_then(|r| r.as_array()) {
            Some(recipients) => recipients.iter().any(|id| id.as_i64() == Some(identity.id())),
            None => identity.has(p::MANAGE_SETTINGS),
        },
        "user" => identity.has(p::MANAGE_USERS) || event.id == Some(identity.id()),
        // The Discover sliders are the same for everyone, and every signed-in page reads them.
        "discoverSlider" => true,
        // A watchlist belongs to one user: its owner hears of changes to it, and anyone else
        // needs the permission to see the watchlists of others, exactly as the read route does.
        // The owner is read from the event's `userId`; a bulk sync carries no owner (and names
        // other users in its result), so it goes only to holders of that permission.
        "userWatchlist" => {
            identity.has(p::WATCHLIST_VIEW)
                || body.get("userId").and_then(|v| v.as_i64()) == Some(identity.id())
        }
        // The request blocklist and the request rules are read through routes that need these
        // permissions; the bodies carried here (the reason a title was blocked and by whom, a
        // rule's users, genres and profile) must not reach anyone those routes would refuse.
        "mediaRequestBlock" => identity.has_any(&[p::MANAGE_BLOCKLIST, p::VIEW_BLOCKLIST]),
        "mediaRequestRule" => identity.has_any(&[p::MANAGE_SETTINGS, p::MANAGE_REQUESTS]),
        "mediaServer" | "mediaServerItem" => identity.has_any(&[p::MANAGE_SETTINGS, p::MANAGE_REQUESTS]),
        // The library and what is available: delivered to whoever manages requests, as the
        // matching read routes allow them (see [`rule_for`]).
        "title" | "mediaStatusMark" => identity.has_any(&[p::MANAGE_SETTINGS, p::MANAGE_REQUESTS]),
        "tag" | "rootFolder" => {
            identity.has_any(&[p::MANAGE_SETTINGS, p::MANAGE_REQUESTS, p::REQUEST_ADVANCED])
        }
        // Everything else, the settings sections among it, is for those who manage the
        // settings. A request manager must not receive it: the matching routes need
        // MANAGE_SETTINGS, and some sections carry stored passwords and keys.
        _ => identity.has(p::MANAGE_SETTINGS),
    }
}
