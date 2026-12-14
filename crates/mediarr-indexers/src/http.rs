//! Requests to indexers: through Mediarr's guarded HTTP client, at most one at a time per site
//! within the indexer's rate limit, never to a host the Servarr projects run, and in the text
//! encoding of the site.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use mediarr_http::{HttpClient, Method, Request, Url};
use tokio::time::Instant;

use crate::cardigann::encoding::{self, Encoding};

/// Hosts run by the Servarr projects (Sonarr, Radarr, Lidarr, Prowlarr). Nothing Mediarr does
/// for indexers is sent to them, the definition servers included.
pub const SERVARR_DOMAINS: &[&str] =
    &["sonarr.tv", "radarr.video", "lidarr.audio", "servarr.com", "prowlarr.com"];

/// Whether a host is one of the Servarr projects' or below one.
pub fn is_servarr_host(host: &str) -> bool {
    let host = host.trim_end_matches('.').to_ascii_lowercase();
    SERVARR_DOMAINS.iter().any(|d| host == *d || host.ends_with(&format!(".{d}")))
}

/// Why a request to an indexer did not get an answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum HttpError {
    #[error("refused: {0}")]
    Refused(String),
    #[error("invalid request: {0}")]
    Invalid(String),
    #[error("cannot connect: {0}")]
    Connect(String),
    #[error("timed out: {0}")]
    Timeout(String),
    #[error("{0}")]
    Transport(String),
}

impl HttpError {
    /// A failure to reach the site at all, as opposed to one of the site's answers.
    pub fn is_connection(&self) -> bool {
        matches!(self, HttpError::Connect(_))
    }
}

/// A request to an indexer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: Method,
    pub url: String,
    pub headers: Vec<(String, String)>,
    /// Cookies to send instead of the ones the client keeps for the site.
    pub cookies: Option<String>,
    pub body: Option<(String, Vec<u8>)>,
    pub timeout: Option<Duration>,
    pub rate_limit: Duration,
    /// Whether the indexer follows redirects of this request (the client always does; a
    /// request that does not expect one reports it).
    pub follow_redirects: bool,
}

impl HttpRequest {
    pub fn get(url: impl Into<String>) -> Self {
        Self {
            method: Method::GET,
            url: url.into(),
            headers: Vec::new(),
            cookies: None,
            body: None,
            timeout: None,
            rate_limit: Duration::ZERO,
            follow_redirects: false,
        }
    }

    pub fn post(url: impl Into<String>) -> Self {
        Self { method: Method::POST, ..Self::get(url) }
    }

    pub fn header(mut self, name: &str, value: &str) -> Self {
        self.set_header(name, value);
        self
    }

    /// Sets a header, replacing one of the same name.
    pub fn set_header(&mut self, name: &str, value: &str) {
        self.headers.retain(|(k, _)| !k.eq_ignore_ascii_case(name));
        self.headers.push((name.to_string(), value.to_string()));
    }

    /// A form body, its values in the site's encoding.
    pub fn form(mut self, pairs: &[(String, String)], encoding: &'static Encoding) -> Self {
        let body: Vec<String> = pairs
            .iter()
            .map(|(k, v)| {
                format!("{}={}", encoding::url_encode(k, encoding), encoding::url_encode(v, encoding))
            })
            .collect();
        self.body = Some(("application/x-www-form-urlencoded".into(), body.join("&").into_bytes()));
        self
    }

    pub fn body(mut self, content_type: &str, body: Vec<u8>) -> Self {
        self.body = Some((content_type.to_string(), body));
        self
    }
}

/// An indexer's answer.
#[derive(Debug, Clone)]
pub struct HttpResponse {
    pub status: u16,
    /// The address asked for.
    pub request_url: Url,
    /// The address that answered, after redirects.
    pub url: Url,
    pub headers: Vec<(String, String)>,
    pub body: Bytes,
    pub elapsed: Duration,
}

impl HttpResponse {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers.iter().find(|(k, _)| k.eq_ignore_ascii_case(name)).map(|(_, v)| v.as_str())
    }

    pub fn content_type(&self) -> Option<&str> {
        self.header("content-type")
    }

    /// Whether the answer came from another address than the one asked for.
    pub fn redirected(&self) -> bool {
        let strip = |u: &Url| {
            let mut u = u.clone();
            u.set_fragment(None);
            u
        };
        strip(&self.url) != strip(&self.request_url)
    }

    pub fn is_success(&self) -> bool {
        (200..300).contains(&self.status)
    }

    pub fn is_error(&self) -> bool {
        self.status >= 400
    }

    pub fn is_server_error(&self) -> bool {
        self.status >= 500
    }

    /// The body as text in the given encoding, unless the answer names another.
    pub fn text(&self, fallback: &'static Encoding) -> String {
        let named = self
            .content_type()
            .and_then(|ct| ct.split(';').map(str::trim).find_map(|p| p.strip_prefix("charset=")))
            .and_then(|c| encoding::lookup(c.trim_matches('"')));
        let encoding = if fallback != encoding_rs::UTF_8 { fallback } else { named.unwrap_or(fallback) };
        encoding::decode(&self.body, encoding)
    }

    /// The cookies the answer sets, as `name=value` pairs.
    pub fn set_cookies(&self) -> Vec<(String, String)> {
        self.headers
            .iter()
            .filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
            .filter_map(|(_, v)| {
                let first = v.split(';').next()?;
                let (name, value) = first.split_once('=')?;
                Some((name.trim().to_string(), value.trim().to_string()))
            })
            .collect()
    }

    /// Whether the answer is a Cloudflare or DDoS-Guard challenge.
    pub fn is_cloudflare_challenge(&self) -> bool {
        let server = self.header("server").map(str::to_ascii_lowercase);
        if !matches!(server.as_deref(), Some("cloudflare" | "cloudflare-nginx" | "ddos-guard")) {
            return false;
        }
        let text = String::from_utf8_lossy(&self.body);
        if matches!(self.status, 503 | 403)
            && (text.contains("<title>Just a moment...</title>")
                || text.contains("<title>Access denied</title>")
                || text.contains("<title>Attention Required! | Cloudflare</title>")
                || text.trim() == "error code: 1020"
                || text.to_lowercase().contains("<title>ddos-guard</title>"))
        {
            return true;
        }
        self.header("vary") == Some("Accept-Encoding,User-Agent")
            && self.header("content-encoding").is_none_or(|e| e.trim().is_empty())
            && text.to_lowercase().contains("ddos")
    }
}

/// When each site may next be asked.
#[derive(Debug, Default)]
struct Pace {
    next: Mutex<HashMap<String, Instant>>,
}

impl Pace {
    /// Waits until the site may be asked, and books the next turn.
    async fn wait(&self, host: &str, interval: Duration) {
        if interval.is_zero() {
            return;
        }
        let at = {
            let Ok(mut next) = self.next.lock() else { return };
            let now = Instant::now();
            let at = next.get(host).copied().filter(|t| *t > now).unwrap_or(now);
            next.insert(host.to_string(), at + interval);
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

/// A FlareSolverr service requests are sent through, to get past Cloudflare challenges.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlareSolverr {
    pub host: String,
    pub timeout: Duration,
}

impl FlareSolverr {
    /// The request FlareSolverr is sent to fetch `req` for us.
    pub fn wrap(&self, req: &HttpRequest) -> Result<HttpRequest, HttpError> {
        let endpoint = Url::parse(self.host.trim())
            .and_then(|u| u.join("v1"))
            .map_err(|_| HttpError::Invalid(format!("{:?} is not the address of FlareSolverr", self.host)))?;
        let max_timeout = self.timeout.as_millis().min(u128::from(u32::MAX)) as u64;
        let body = if req.method == Method::POST {
            let post_data = match &req.body {
                Some((ct, body)) if ct.starts_with("application/x-www-form-urlencoded") => {
                    String::from_utf8_lossy(body).into_owned()
                }
                Some(_) => return Err(HttpError::Invalid("FlareSolverr can only send form posts".into())),
                None => String::new(),
            };
            serde_json::json!({ "cmd": "request.post", "url": req.url, "postData": post_data, "maxTimeout": max_timeout })
        } else {
            serde_json::json!({ "cmd": "request.get", "url": req.url, "maxTimeout": max_timeout })
        };
        let mut out =
            HttpRequest::post(endpoint.as_str()).body("application/json", body.to_string().into_bytes());
        out.timeout = Some(self.timeout + Duration::from_secs(10));
        Ok(out)
    }

    /// The site's answer from FlareSolverr's.
    pub fn unwrap(&self, request_url: Url, answer: &HttpResponse) -> Result<HttpResponse, HttpError> {
        let parsed: serde_json::Value = serde_json::from_slice(&answer.body).map_err(|e| {
            HttpError::Transport(format!("FlareSolverr answered with something that is not JSON: {e}"))
        })?;
        if parsed["status"].as_str() != Some("ok") {
            let message = parsed["message"].as_str().unwrap_or("no reason given");
            return Err(HttpError::Transport(format!("FlareSolverr could not fetch the page: {message}")));
        }
        let solution = &parsed["solution"];
        let url =
            solution["url"].as_str().and_then(|u| Url::parse(u).ok()).unwrap_or_else(|| request_url.clone());
        let status = solution["status"].as_u64().and_then(|s| u16::try_from(s).ok()).unwrap_or(200);
        let mut headers: Vec<(String, String)> = solution["headers"]
            .as_object()
            .map(|h| h.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
            .unwrap_or_default();
        headers.retain(|(k, _)| {
            !k.eq_ignore_ascii_case("content-encoding") && !k.eq_ignore_ascii_case("content-length")
        });
        if let Some(cookies) = solution["cookies"].as_array() {
            for c in cookies {
                if let (Some(n), Some(v)) = (c["name"].as_str(), c["value"].as_str()) {
                    headers.push(("Set-Cookie".into(), format!("{n}={v}")));
                }
            }
        }
        let body = Bytes::from(solution["response"].as_str().unwrap_or("").as_bytes().to_vec());
        Ok(HttpResponse { status, request_url, url, headers, body, elapsed: answer.elapsed })
    }
}

/// Sends indexer requests.
#[derive(Debug, Clone)]
pub struct IndexerHttp {
    client: HttpClient,
    pace: Arc<Pace>,
    via: Option<FlareSolverr>,
}

impl IndexerHttp {
    pub fn new(client: HttpClient) -> Self {
        Self { client, pace: Arc::new(Pace::default()), via: None }
    }

    /// The same client, sending requests through FlareSolverr.
    pub fn with_flaresolverr(&self, proxy: FlareSolverr) -> Self {
        Self { client: self.client.clone(), pace: self.pace.clone(), via: Some(proxy) }
    }

    /// The same pacing over another client (one that sends through a proxy).
    pub fn with_client(&self, client: HttpClient) -> Self {
        Self { client, pace: self.pace.clone(), via: self.via.clone() }
    }

    pub fn client(&self) -> &HttpClient {
        &self.client
    }

    fn prepare(&self, req: &HttpRequest) -> Result<Request, HttpError> {
        let url = Url::parse(&req.url)
            .map_err(|_| HttpError::Invalid(format!("{:?} is not an address", req.url)))?;
        let host = url.host_str().unwrap_or("");
        if is_servarr_host(host) {
            return Err(HttpError::Refused(format!(
                "{host} is run by the Servarr projects; Mediarr does not contact it"
            )));
        }
        let mut out =
            Request::new(req.method.clone(), url.as_str()).map_err(|e| HttpError::Invalid(e.to_string()))?;
        for (k, v) in &req.headers {
            out = out.header(k, v).map_err(|e| HttpError::Invalid(e.to_string()))?;
        }
        if let Some(cookies) = req.cookies.as_deref().filter(|c| !c.trim().is_empty()) {
            out = out.header("Cookie", cookies).map_err(|e| HttpError::Invalid(e.to_string()))?;
        }
        if let Some((content_type, body)) = &req.body {
            out = out.body(content_type, body.clone()).map_err(|e| HttpError::Invalid(e.to_string()))?;
        }
        if let Some(t) = req.timeout {
            out = out.timeout(t);
        }
        Ok(out)
    }

    /// Sends a request and reads the whole answer.
    pub async fn send(&self, req: &HttpRequest) -> Result<HttpResponse, HttpError> {
        if let Some(proxy) = &self.via {
            // The checks a direct request passes are made on the site's address first.
            self.prepare(req)?;
            let target = Url::parse(&req.url)
                .map_err(|_| HttpError::Invalid(format!("{:?} is not an address", req.url)))?;
            self.pace.wait(target.host_str().unwrap_or(""), req.rate_limit).await;
            let wrapped = proxy.wrap(req)?;
            let answer = self.direct(&wrapped).await?;
            return proxy.unwrap(target, &answer);
        }
        self.direct(req).await
    }

    async fn direct(&self, req: &HttpRequest) -> Result<HttpResponse, HttpError> {
        let prepared = self.prepare(req)?;
        let request_url = prepared.url.clone();
        let host = request_url.host_str().unwrap_or("").to_string();
        self.pace.wait(&host, req.rate_limit).await;
        let started = Instant::now();
        let response = self.client.execute(prepared).await.map_err(classify)?;
        let status = response.status().as_u16();
        let url = response.url().clone();
        if is_servarr_host(url.host_str().unwrap_or("")) {
            return Err(HttpError::Refused(format!(
                "{} redirected to a Servarr host",
                request_url.host_str().unwrap_or("")
            )));
        }
        let headers = response
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        let body = response.bytes().await.map_err(classify)?;
        Ok(HttpResponse { status, request_url, url, headers, body, elapsed: started.elapsed() })
    }
}

fn classify(e: mediarr_http::Error) -> HttpError {
    match e {
        mediarr_http::Error::Refused { .. } => HttpError::Refused(e.to_string()),
        mediarr_http::Error::InvalidUrl(_)
        | mediarr_http::Error::InvalidHeader(_)
        | mediarr_http::Error::Encode(_) => HttpError::Invalid(e.to_string()),
        mediarr_http::Error::Transport(ref t) if t.is_timeout() => HttpError::Timeout(e.to_string()),
        mediarr_http::Error::Transport(ref t) if t.is_connect() => HttpError::Connect(e.to_string()),
        other => HttpError::Transport(other.to_string()),
    }
}
