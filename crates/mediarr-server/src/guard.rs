//! Checks applied to every request before it reaches a handler.
//!
//! A browser will happily send requests to this server on behalf of any web page its user
//! happens to visit. Two checks keep other sites out:
//!
//! * The `Host` a request names must be one the server answers to. A hostile site can point a
//!   name of its own at this machine's address ("DNS rebinding"), which would make its pages
//!   same-origin with this server; it cannot make the browser name an address or a name the
//!   operator configured.
//! * A request that changes something, or opens the realtime channel, must not come from a
//!   page of another origin.
//!
//! Behind a reverse proxy the browser's host is the one the proxy names in `X-Forwarded-Host`
//! (and `X-Forwarded-Port`). Those headers are believed only from a trusted proxy; from anyone
//! else they are ignored and the `Host` header counts.

use std::net::IpAddr;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_core::host::HostSettings;
use mediarr_users::Users;

use crate::api::ApiError;

/// The host part of a `Host` header or of an origin's authority: no port, lower case, IPv6
/// brackets removed.
fn host_name(authority: &str) -> Option<String> {
    let authority = authority.trim();
    if authority.is_empty() || authority.contains(['/', '@', ' ']) {
        return None;
    }
    let host = if let Some(rest) = authority.strip_prefix('[') {
        let (address, after) = rest.split_once(']')?;
        if !(after.is_empty() || after.strip_prefix(':').is_some_and(|p| p.parse::<u16>().is_ok())) {
            return None;
        }
        address
    } else {
        match authority.rsplit_once(':') {
            Some((host, port)) if port.parse::<u16>().is_ok() => host,
            Some(_) => return None,
            None => authority,
        }
    };
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    (!host.is_empty()).then_some(host)
}

/// Whether the server answers to this host name.
pub fn host_allowed(host: &str, allowed: &[String]) -> bool {
    host == "localhost" || host.parse::<IpAddr>().is_ok() || allowed.iter().any(|a| a == "*" || a == host)
}

/// What the request says about where it comes from.
fn request_host(request: &Request) -> Option<String> {
    // HTTP/2 carries the name in the request target instead of a Host header.
    let raw = match request.headers().get(header::HOST) {
        Some(value) => value.to_str().ok()?.to_string(),
        None => request.uri().authority()?.as_str().to_string(),
    };
    host_name(&raw)
}

/// Whether the request was made by a page of this server, or by a program rather than a page.
///
/// Browsers do not apply the same-origin rule to WebSockets or to sending simple requests, so
/// the server applies it.
pub fn same_origin(headers: &HeaderMap, host: &str, port: Option<u16>) -> bool {
    if let Some(site) = headers.get("sec-fetch-site") {
        // Sent by every current browser and impossible for a page to forge.
        return matches!(site.to_str(), Ok("same-origin" | "none"));
    }
    let Some(origin) = headers.get(header::ORIGIN) else { return true };
    let Ok(origin) = origin.to_str() else { return false };
    let Some((scheme, authority)) = origin.split_once("://") else { return false };
    if !matches!(scheme, "http" | "https") {
        return false;
    }
    let origin_port = authority.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok());
    let default_port = if scheme == "https" { 443 } else { 80 };
    host_name(authority).as_deref() == Some(host)
        && origin_port.unwrap_or(default_port) == port.unwrap_or(default_port)
}

fn port_of(request: &Request) -> Option<u16> {
    let raw = match request.headers().get(header::HOST) {
        Some(value) => value.to_str().ok()?.to_string(),
        None => request.uri().authority()?.as_str().to_string(),
    };
    raw.rsplit_once(':').and_then(|(_, p)| p.parse().ok())
}

/// The host and port a trusted proxy says the browser asked for, from `X-Forwarded-Host` and
/// `X-Forwarded-Port`. With a chain of proxies the first entry is the browser's.
fn forwarded_authority(core: &Core, request: &Request) -> Option<(String, Option<u16>)> {
    let headers = request.headers();
    // Every line is joined before the first entry is taken, so a line a proxy adds cannot be
    // slipped past by a visitor sending a line of their own (see `crate::auth::forwarded_header`).
    let forwarded_host = crate::auth::forwarded_header(headers, "x-forwarded-host")?;
    let raw = forwarded_host.split(',').next()?.trim().to_string();
    // The peer address of either socket: on the HTTPS port the connection carries a
    // `ConnectInfo<TlsPeer>`, not a `ConnectInfo<SocketAddr>`, so looking only for the latter
    // would make a trusted proxy go unrecognised over HTTPS and its forwarded host be ignored.
    let peer = crate::auth::peer(request);
    if !core.service::<Users>().is_some_and(|users| users.trusted_proxy(peer)) {
        return None;
    }
    let host = host_name(&raw)?;
    let port = raw.rsplit_once(':').and_then(|(_, p)| p.parse::<u16>().ok()).or_else(|| {
        crate::auth::forwarded_header(headers, "x-forwarded-port")
            .and_then(|v| v.split(',').next().map(str::to_string))
            .and_then(|v| v.trim().parse().ok())
    });
    Some((host, port))
}

fn refuse(status: StatusCode, message: String) -> Response {
    ApiError { status, code: "refused", message }.into_response()
}

/// The trimmed `X-Api-Key` header, empty when it is absent or blank.
fn api_key(headers: &HeaderMap) -> &str {
    headers.get("x-api-key").and_then(|v| v.to_str().ok()).map(str::trim).unwrap_or_default()
}

/// Marks a request the guard judged to come from another origin while cross-origin calls are
/// allowed. [`crate::auth::authenticate`] reads it: across origins only a real API key may act.
#[derive(Debug, Clone, Copy)]
pub struct CrossSite;

/// Marks an answer a real API key authorised. The guard sends the cross-origin headers only
/// for these answers and for preflights, so a page of another site can read an answer only
/// when it presented a valid key, never by riding a sign-in waiver or the session cookie.
#[derive(Debug, Clone, Copy)]
pub struct ApiKeyCors;

pub async fn check(State(core): State<Core>, mut request: Request, next: Next) -> Response {
    let (host, port) = match forwarded_authority(&core, &request) {
        Some(forwarded) => forwarded,
        None => match request_host(&request) {
            Some(host) => (host, port_of(&request)),
            None => {
                return refuse(
                    StatusCode::BAD_REQUEST,
                    "the request does not say which host it is for".into(),
                );
            }
        },
    };
    if !host_allowed(&host, &core.config().allowed_hosts) {
        tracing::warn!(%host, "refused a request for a host name that is not in allowed-hosts");
        return refuse(
            StatusCode::MISDIRECTED_REQUEST,
            format!(
                "This server does not answer to the name {host}. Add it to allowed-hosts in the configuration to use it."
            ),
        );
    }
    let host_settings: HostSettings = core.settings().get();
    let reads = matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let upgrades = request.headers().contains_key(header::UPGRADE);
    let cross_site = !same_origin(request.headers(), &host, port);
    // With cross-origin requests allowed, another site's page may call the API with an API key
    // in a header: a header a page can only send after the browser asked first, and that no
    // page can make the browser add by itself, unlike the sign-in cookie. An empty header does
    // not count: it is not a key, and `authenticate` must not fall back to a waiver for it.
    let keyed = host_settings.cors_enabled && !api_key(request.headers()).is_empty();
    let preflight = host_settings.cors_enabled
        && cross_site
        && request.method() == Method::OPTIONS
        && request.headers().contains_key(header::ACCESS_CONTROL_REQUEST_METHOD);
    if preflight {
        let mut response = StatusCode::NO_CONTENT.into_response();
        cors_headers(response.headers_mut());
        return response;
    }
    if (!reads || upgrades) && cross_site && !(keyed && !upgrades) {
        return refuse(StatusCode::FORBIDDEN, "requests from other sites are not accepted".into());
    }
    // Tell `authenticate` this is a cross-origin request under CORS, so it grants access only
    // to a real API key and never to the waived, session, Basic or proxy identity.
    if host_settings.cors_enabled && cross_site {
        request.extensions_mut().insert(CrossSite);
    }
    let mut response = next.run(request).await;
    // A cross-origin answer is readable by the calling page only when a real key authorised
    // it: `authenticate` marks those, and only then are the cross-origin headers sent.
    let key_authorised = response.extensions().get::<ApiKeyCors>().is_some();
    let headers = response.headers_mut();
    if host_settings.cors_enabled && cross_site && key_authorised {
        cors_headers(headers);
    }
    headers.entry(header::X_CONTENT_TYPE_OPTIONS).or_insert(HeaderValue::from_static("nosniff"));
    headers.entry(header::REFERRER_POLICY).or_insert(HeaderValue::from_static("same-origin"));
    if host_settings.allow_iframe_embedding {
        // The pages' own policy forbids framing too; it is relaxed for that one rule.
        let relaxed = headers
            .get(header::CONTENT_SECURITY_POLICY)
            .and_then(|policy| policy.to_str().ok())
            .map(|policy| policy.replace("frame-ancestors 'none'", "frame-ancestors *"))
            .and_then(|policy| HeaderValue::from_str(&policy).ok());
        if let Some(relaxed) = relaxed {
            headers.insert(header::CONTENT_SECURITY_POLICY, relaxed);
        }
    } else {
        headers.entry(header::X_FRAME_OPTIONS).or_insert(HeaderValue::from_static("DENY"));
    }
    response
}

/// What a browser needs to let another site's page read the answer of a request made with
/// an API key. Credentials (cookies) are never allowed across sites.
fn cors_headers(headers: &mut HeaderMap) {
    headers.insert(header::ACCESS_CONTROL_ALLOW_ORIGIN, HeaderValue::from_static("*"));
    headers.insert(
        header::ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PUT, DELETE, OPTIONS"),
    );
    headers.insert(header::ACCESS_CONTROL_ALLOW_HEADERS, HeaderValue::from_static("X-Api-Key, Content-Type"));
    headers.insert(header::ACCESS_CONTROL_MAX_AGE, HeaderValue::from_static("600"));
}
