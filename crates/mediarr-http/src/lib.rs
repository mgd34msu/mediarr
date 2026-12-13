//! The only outbound HTTP path in Mediarr.
//!
//! Every request the application sends goes through [`HttpClient`]. Constructing a `reqwest`
//! client anywhere else is rejected by clippy (see `clippy.toml`).
//!
//! # Guarded hosts
//!
//! A [`Policy`] lists hosts that are read-only: the user's real services during development and
//! migration, and every download client and media server when the application runs in safe mode.
//! Requests to a guarded host are refused before any byte is sent unless they are on that
//! service's [`ReadAllowlist`]. Redirects are followed manually so each hop is checked again.

#![allow(clippy::disallowed_methods)] // This crate is the gate the lint points everyone else to.

pub mod allowlist;
pub mod audit;
pub mod live_env;
pub mod policy;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::header::{
    AUTHORIZATION, CONTENT_LENGTH, CONTENT_TYPE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION,
};
pub use http::{Method, StatusCode};
pub use url::Url;

pub use allowlist::{Access, ReadAllowlist};
pub use audit::{AuditRecord, AuditSink, FileAudit, MemoryAudit};
pub use live_env::LiveEnv;
pub use policy::{Decision, Policy};

#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// The request targets a guarded host and is not on its read allowlist. Nothing was sent.
    #[error("refused by guard {guard}: {method} {url}: {reason}")]
    Refused { guard: String, method: Method, url: String, reason: String },
    #[error("invalid url {0:?}")]
    InvalidUrl(String),
    #[error("invalid header {0:?}")]
    InvalidHeader(String),
    #[error("too many redirects from {0}")]
    TooManyRedirects(String),
    #[error("cannot encode request body: {0}")]
    Encode(String),
    #[error(transparent)]
    Transport(#[from] reqwest::Error),
}

impl Error {
    pub fn is_refused(&self) -> bool {
        matches!(self, Error::Refused { .. })
    }
}

pub type Result<T> = std::result::Result<T, Error>;

/// An outbound request. The body is held in memory so the guard can inspect it.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Option<Bytes>,
    pub timeout: Option<Duration>,
}

impl Request {
    pub fn new(method: Method, url: &str) -> Result<Self> {
        let url = Url::parse(url).map_err(|_| Error::InvalidUrl(url.to_string()))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(Error::InvalidUrl(url.to_string()));
        }
        Ok(Self { method, url, headers: HeaderMap::new(), body: None, timeout: None })
    }

    pub fn get(url: &str) -> Result<Self> {
        Self::new(Method::GET, url)
    }

    pub fn post(url: &str) -> Result<Self> {
        Self::new(Method::POST, url)
    }

    pub fn put(url: &str) -> Result<Self> {
        Self::new(Method::PUT, url)
    }

    pub fn delete(url: &str) -> Result<Self> {
        Self::new(Method::DELETE, url)
    }

    pub fn header(mut self, name: &str, value: &str) -> Result<Self> {
        let n = HeaderName::try_from(name).map_err(|_| Error::InvalidHeader(name.to_string()))?;
        let v = HeaderValue::try_from(value).map_err(|_| Error::InvalidHeader(name.to_string()))?;
        self.headers.insert(n, v);
        Ok(self)
    }

    /// Appends query parameters.
    pub fn query<K: AsRef<str>, V: AsRef<str>>(mut self, pairs: &[(K, V)]) -> Self {
        {
            let mut q = self.url.query_pairs_mut();
            for (k, v) in pairs {
                q.append_pair(k.as_ref(), v.as_ref());
            }
        }
        self
    }

    pub fn body(mut self, content_type: &str, body: impl Into<Bytes>) -> Result<Self> {
        self.body = Some(body.into());
        self.header(CONTENT_TYPE.as_str(), content_type)
    }

    pub fn json<T: serde::Serialize + ?Sized>(self, value: &T) -> Result<Self> {
        let bytes = serde_json::to_vec(value).map_err(|e| Error::Encode(e.to_string()))?;
        self.body("application/json", bytes)
    }

    pub fn form<K: AsRef<str>, V: AsRef<str>>(self, pairs: &[(K, V)]) -> Result<Self> {
        let mut ser = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in pairs {
            ser.append_pair(k.as_ref(), v.as_ref());
        }
        self.body("application/x-www-form-urlencoded", ser.finish())
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }
}

/// A response whose body has not been read yet.
#[derive(Debug)]
pub struct Response {
    inner: reqwest::Response,
}

impl Response {
    pub fn status(&self) -> StatusCode {
        self.inner.status()
    }

    pub fn headers(&self) -> &HeaderMap {
        self.inner.headers()
    }

    /// Final URL after redirects.
    pub fn url(&self) -> &Url {
        self.inner.url()
    }

    pub async fn bytes(self) -> Result<Bytes> {
        Ok(self.inner.bytes().await?)
    }

    pub async fn text(self) -> Result<String> {
        Ok(self.inner.text().await?)
    }

    pub async fn json<T: serde::de::DeserializeOwned>(self) -> Result<T> {
        Ok(self.inner.json().await?)
    }

    /// Next chunk of the body, or `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<Bytes>> {
        Ok(self.inner.chunk().await?)
    }
}

#[derive(Debug)]
pub struct HttpClientBuilder {
    policy: Arc<Policy>,
    audit: Option<Arc<dyn AuditSink>>,
    user_agent: String,
    timeout: Duration,
    max_redirects: usize,
    accept_invalid_certs: bool,
}

impl HttpClientBuilder {
    pub fn policy(mut self, policy: Arc<Policy>) -> Self {
        self.policy = policy;
        self
    }

    pub fn audit(mut self, sink: Arc<dyn AuditSink>) -> Self {
        self.audit = Some(sink);
        self
    }

    pub fn user_agent(mut self, ua: impl Into<String>) -> Self {
        self.user_agent = ua.into();
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = timeout;
        self
    }

    pub fn max_redirects(mut self, n: usize) -> Self {
        self.max_redirects = n;
        self
    }

    pub fn accept_invalid_certs(mut self, yes: bool) -> Self {
        self.accept_invalid_certs = yes;
        self
    }

    pub fn build(self) -> Result<HttpClient> {
        let inner = reqwest::Client::builder()
            .user_agent(self.user_agent)
            .timeout(self.timeout)
            // Redirects are followed by `HttpClient::execute` so each hop passes the guard.
            .redirect(reqwest::redirect::Policy::none())
            .cookie_store(true)
            .danger_accept_invalid_certs(self.accept_invalid_certs)
            .build()?;
        Ok(HttpClient { inner, policy: self.policy, audit: self.audit, max_redirects: self.max_redirects })
    }
}

/// Outbound HTTP client. Cheap to clone; clones share connections, cookies and policy.
#[derive(Debug, Clone)]
pub struct HttpClient {
    inner: reqwest::Client,
    policy: Arc<Policy>,
    audit: Option<Arc<dyn AuditSink>>,
    max_redirects: usize,
}

impl HttpClient {
    pub fn builder() -> HttpClientBuilder {
        HttpClientBuilder {
            policy: Arc::new(Policy::new()),
            audit: None,
            user_agent: concat!("Mediarr/", env!("CARGO_PKG_VERSION")).to_string(),
            timeout: Duration::from_secs(100),
            max_redirects: 10,
            accept_invalid_certs: false,
        }
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    fn audit(&self, guard: &str, req: &Request, outcome: &str, detail: &str, sent: bool) {
        if let Some(sink) = &self.audit {
            sink.record(AuditRecord {
                at: audit::now(),
                guard: guard.to_string(),
                method: req.method.to_string(),
                url: audit::redact(&req.url),
                outcome: outcome.to_string(),
                detail: detail.to_string(),
                sent,
            });
        }
    }

    /// Checks a request against the policy without sending it.
    pub async fn check(&self, req: &Request) -> Decision {
        self.policy.check(&req.method, &req.url, req.body.as_deref()).await
    }

    /// Sends a request, following redirects. Each hop is checked against the policy first.
    pub async fn execute(&self, mut req: Request) -> Result<Response> {
        let origin = audit::redact(&req.url);
        for _ in 0..=self.max_redirects {
            match self.check(&req).await {
                Decision::Unrestricted => {}
                Decision::Allowed { guard, rule, .. } => self.audit(&guard, &req, "allowed", rule, true),
                Decision::Rejected { guard, reason } => {
                    self.audit(&guard, &req, "rejected", &reason, false);
                    tracing::warn!(target: "mediarr::guard", %guard, method = %req.method, url = %audit::redact(&req.url), %reason, "outbound request refused");
                    return Err(Error::Refused {
                        guard,
                        method: req.method,
                        url: audit::redact(&req.url),
                        reason,
                    });
                }
            }

            let mut builder =
                self.inner.request(req.method.clone(), req.url.clone()).headers(req.headers.clone());
            if let Some(body) = &req.body {
                builder = builder.body(body.clone());
            }
            if let Some(t) = req.timeout {
                builder = builder.timeout(t);
            }
            let response = builder.send().await?;

            let status = response.status();
            let location = response.headers().get(LOCATION).and_then(|v| v.to_str().ok()).map(str::to_string);
            let (true, Some(location)) = (status.is_redirection(), location) else {
                return Ok(Response { inner: response });
            };
            let Ok(next) = req.url.join(&location) else {
                return Ok(Response { inner: response });
            };
            if !matches!(next.scheme(), "http" | "https") {
                return Ok(Response { inner: response });
            }

            // 303 always becomes GET; 301/302 become GET unless the request was GET/HEAD already.
            let to_get = status == StatusCode::SEE_OTHER
                || (matches!(status, StatusCode::MOVED_PERMANENTLY | StatusCode::FOUND)
                    && req.method != Method::GET
                    && req.method != Method::HEAD);
            if to_get {
                req.method = Method::GET;
                req.body = None;
                req.headers.remove(CONTENT_TYPE);
                req.headers.remove(CONTENT_LENGTH);
            }
            let same_origin = next.scheme() == req.url.scheme()
                && next.host_str() == req.url.host_str()
                && next.port_or_known_default() == req.url.port_or_known_default();
            if !same_origin {
                req.headers.remove(AUTHORIZATION);
                req.headers.remove(COOKIE);
                req.headers.remove("x-api-key");
                req.headers.remove("x-plex-token");
                req.headers.remove("x-emby-token");
            }
            req.url = next;
        }
        Err(Error::TooManyRedirects(origin))
    }

    pub async fn get(&self, url: &str) -> Result<Response> {
        self.execute(Request::get(url)?).await
    }
}
