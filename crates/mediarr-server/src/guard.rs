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

use std::net::IpAddr;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, HeaderValue, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;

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

fn refuse(status: StatusCode, message: String) -> Response {
    ApiError { status, code: "refused", message }.into_response()
}

pub async fn check(State(core): State<Core>, request: Request, next: Next) -> Response {
    let Some(host) = request_host(&request) else {
        return refuse(StatusCode::BAD_REQUEST, "the request does not say which host it is for".into());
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
    let reads = matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS);
    let upgrades = request.headers().contains_key(header::UPGRADE);
    if (!reads || upgrades) && !same_origin(request.headers(), &host, port_of(&request)) {
        return refuse(StatusCode::FORBIDDEN, "requests from other sites are not accepted".into());
    }
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.entry(header::X_CONTENT_TYPE_OPTIONS).or_insert(HeaderValue::from_static("nosniff"));
    headers.entry(header::REFERRER_POLICY).or_insert(HeaderValue::from_static("same-origin"));
    headers.entry(header::X_FRAME_OPTIONS).or_insert(HeaderValue::from_static("DENY"));
    response
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(pairs: &[(&'static str, &'static str)]) -> HeaderMap {
        let mut map = HeaderMap::new();
        for (name, value) in pairs {
            map.insert(*name, value.parse().unwrap());
        }
        map
    }

    #[test]
    fn host_names_are_read_without_port_brackets_or_case() {
        for (raw, host) in [
            ("localhost", "localhost"),
            ("LocalHost:7979", "localhost"),
            ("127.0.0.1:7979", "127.0.0.1"),
            ("[::1]:7979", "::1"),
            ("[::1]", "::1"),
            ("media.example.", "media.example"),
        ] {
            assert_eq!(host_name(raw).as_deref(), Some(host), "{raw}");
        }
        for raw in
            ["", " ", "a b", "user@host", "host/path", "host:port", "[::1", "[::1]x", "[::1]:x", ":80", "."]
        {
            assert_eq!(host_name(raw), None, "{raw:?}");
        }
    }

    #[test]
    fn addresses_and_localhost_are_answered_and_names_only_when_listed() {
        let listed = vec!["media.example".to_string()];
        for host in ["localhost", "127.0.0.1", "192.168.1.20", "::1", "media.example"] {
            assert!(host_allowed(host, &listed), "{host}");
        }
        for host in [
            "evil.example",
            "media.example.evil.example",
            "localhost.evil.example",
            "127.0.0.1.nip.io",
            "xmedia.example",
        ] {
            assert!(!host_allowed(host, &listed), "{host}");
        }
        assert!(host_allowed("anything.example", &["*".to_string()]));
        assert!(!host_allowed("anything.example", &[]));
    }

    #[test]
    fn only_this_servers_own_pages_and_programs_count_as_same_origin() {
        let own = |pairs: &[(&'static str, &'static str)]| {
            same_origin(&headers(pairs), "media.example", Some(7979))
        };
        assert!(own(&[]));
        assert!(own(&[("origin", "http://media.example:7979")]));
        assert!(own(&[("origin", "http://MEDIA.example:7979")]));
        assert!(own(&[("sec-fetch-site", "same-origin")]));
        assert!(own(&[("sec-fetch-site", "none")]));
        // What the browser says about the site wins over an Origin that happens to fit.
        assert!(!own(&[("sec-fetch-site", "cross-site"), ("origin", "http://media.example:7979")]));
        assert!(!own(&[("sec-fetch-site", "same-site")]));
        for origin in [
            "http://evil.example",
            "http://media.example",
            "http://media.example:7980",
            "http://media.example:7979.evil.example",
            "http://evil.example/media.example:7979",
            "null",
            "file://",
            "ws://media.example:7979",
            "",
        ] {
            assert!(!own(&[("origin", origin)]), "{origin:?}");
        }
        // Default ports are the same port whether written or not.
        assert!(same_origin(&headers(&[("origin", "https://media.example")]), "media.example", Some(443)));
        assert!(same_origin(&headers(&[("origin", "http://media.example:80")]), "media.example", None));
        assert!(!same_origin(&headers(&[("origin", "https://media.example")]), "media.example", Some(7979)));
    }
}
