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
//! service's [`ReadAllowlist`]. Redirects are followed manually so each hop is checked again,
//! and connections are made to the addresses the check looked at.
//!
//! # Hosts that are always guarded
//!
//! Every client built in this process also guards the services listed in the live environment
//! files it can find: a `.env.live` in the working directory, the directory of the executable,
//! the source tree the executable was built from, or any directory above those, plus the file
//! named by `MEDIARR_LIVE_ENV`. Every file found counts; none replaces another. There is no way
//! to build a client without those guards. If something by that name is present and is not a
//! file that can be read, or has a line that is not understood, no client can be built at all:
//! the error names the file and the line, never a value. A file whose values are all still
//! empty guards nothing, and says so once in the log. While such services are listed, every request the client makes
//! is written to `evidence/live-guard.jsonl` beside the file, and private destinations the
//! files do not list are not contacted (see [`policy`]). A machine that hosts one of those
//! services cannot be opened by anything registered in code. A record that cannot be written
//! is logged as an error and counted ([`audit::unrecorded`]).
//!
//! # Safe mode
//!
//! In safe mode a request is sent only to a registered service, within that service's read
//! allowlist, or with GET or HEAD to a host registered as web content
//! ([`Policy::allow_web_content`]). Nothing else is contacted, on this machine, on a private
//! network or on the public internet: a download client changes state on GET, and a host
//! nobody registered may be one. A host name that no registration names is not even looked
//! up. A client that was given no registrations therefore sends nothing at all in safe mode.
//!
//! Safe mode is on for a client built with [`HttpClientBuilder::safe_mode`], and for every
//! client in the process, however and whenever it was built, from the moment the process is
//! held to safe mode (`mediarr_fs::Fs::hold_process_to_safe_mode`). Each request asks again,
//! so a client built before the hold is held with the rest.
//!
//! # Test services
//!
//! Tests that need to write to a server they started while real services are protected
//! declare it (see [`disposable`]). That switch is compiled only with the `disposable`
//! feature, which only `[dev-dependencies]` turn on; a build of the application does not
//! have it and ignores the `MEDIARR_DISPOSABLE` variable.
//!
//! # What a request cannot do
//!
//! A request cannot name its own `Host`, proxies from the environment are not used, and a
//! redirect to another origin carries none of the caller's headers but the harmless ones.
//!
//! A refused request cannot be sent: the one place where a request is handed to the transport
//! ([`HttpClient::hand_over`]) takes a value that only exists for a hop the policy let pass.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // This crate is the gate the lints point everyone else to.

pub mod allowlist;
mod ambient;
pub mod audit;
pub mod disposable;
pub mod live_env;
pub mod policy;

use std::sync::Arc;
use std::time::Duration;

use bytes::Bytes;
use http::header::{
    ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, CONTENT_LENGTH, CONTENT_TYPE, HOST, HeaderMap, HeaderName,
    HeaderValue, LOCATION, USER_AGENT,
};
pub use http::{Method, StatusCode};
pub use url::Url;

pub use allowlist::{Access, ReadAllowlist};
pub use audit::{AuditRecord, AuditSink, FileAudit, MemoryAudit};
pub use live_env::LiveEnv;
pub use policy::{
    Decision, DefaultAccess, GuardError, NameResolver, Policy, SERVARR_DOMAINS, SERVARR_GUARD,
    WEB_LOGIN_BODY_LIMIT, WebContent, servarr_domain,
};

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
    /// The live environment file exists but cannot be turned into guards. No client is built.
    #[error("live environment file: {0}")]
    LiveEnv(String),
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
        // The host is always the one in the URL: that is the one the guard judged.
        if n == HOST {
            return Err(Error::InvalidHeader(name.to_string()));
        }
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
    policy: Policy,
    audit: Vec<Arc<dyn AuditSink>>,
    user_agent: String,
    timeout: Duration,
    max_redirects: usize,
    accept_invalid_certs: bool,
}

impl HttpClientBuilder {
    /// The hosts this client treats as guarded, in addition to the live environment file.
    pub fn policy(mut self, policy: Policy) -> Self {
        let default = self.policy.default_access();
        self.policy = policy;
        if default == DefaultAccess::RegisteredOnly {
            self.policy.set_default(DefaultAccess::RegisteredOnly);
        }
        self
    }

    /// In safe mode nothing is sent to a host that is not registered: only registered
    /// services, within their read allowlists, and registered web content, with GET and HEAD.
    ///
    /// Passing `false` does not take a client out of safe mode: one whose policy asks for it
    /// stays in it, and so does every client of a process that is held to safe mode.
    pub fn safe_mode(mut self, on: bool) -> Self {
        if on {
            self.policy.set_default(DefaultAccess::RegisteredOnly);
        }
        self
    }

    /// Adds a destination for the record of requests to guarded hosts.
    pub fn audit(mut self, sink: Arc<dyn AuditSink>) -> Self {
        self.audit.push(sink);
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
        self.build_with(ambient::get())
    }

    /// Builds a client apart from the live environment files of this machine: it guards what
    /// it was given and nothing else. Only this crate's own tests can do that. They do it so
    /// that each of them says the same thing on every machine, filled-in file or not. (In those
    /// tests the process has no live environment guards at all, see `ambient::get`; this says
    /// so where a client is built.)
    fn build_with(
        mut self,
        ambient: &std::result::Result<Option<ambient::Ambient>, String>,
    ) -> Result<HttpClient> {
        match ambient {
            Err(message) => return Err(Error::LiveEnv(message.clone())),
            Ok(None) => {}
            // This is what makes every client guard the user's real services: whatever
            // policy it was given, the live environment files are added to it.
            Ok(Some(live)) => {
                self.policy.merge(&live.policy);
                self.audit.push(live.audit.clone());
            }
        }
        let policy = Arc::new(self.policy);
        let settings = Transport {
            user_agent: self.user_agent,
            timeout: self.timeout,
            accept_invalid_certs: self.accept_invalid_certs,
        };
        let inner = settings.client(&policy)?;
        Ok(HttpClient {
            inner,
            policy,
            audit: self.audit,
            max_redirects: self.max_redirects,
            transport: settings,
        })
    }
}

/// How the transport of a client is set up; kept so that a client made from another one is set
/// up the same way.
#[derive(Debug, Clone)]
struct Transport {
    user_agent: String,
    timeout: Duration,
    accept_invalid_certs: bool,
}

impl Transport {
    fn client(&self, policy: &Arc<Policy>) -> Result<reqwest::Client> {
        Ok(reqwest::Client::builder()
            .user_agent(self.user_agent.clone())
            .timeout(self.timeout)
            // Redirects are followed by `HttpClient::execute` so each hop passes the guard.
            .redirect(reqwest::redirect::Policy::none())
            // A proxy from the environment would resolve names itself and connect wherever it
            // likes, behind the guard's back.
            .no_proxy()
            // Connections go to the addresses the guard checked.
            .dns_resolver(Arc::new(CheckedResolver { policy: policy.clone() }))
            .cookie_store(true)
            .danger_accept_invalid_certs(self.accept_invalid_certs)
            .build()?)
    }
}

/// Proof that the policy let one hop of a request pass. [`HttpClient::admit`] is the only
/// place that makes one, and it makes none for a request it refuses.
struct Cleared(());

/// Resolves host names for connections through the policy, so a connection is made to the
/// addresses the guard decision was based on.
struct CheckedResolver {
    policy: Arc<Policy>,
}

impl reqwest::dns::Resolve for CheckedResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        let policy = self.policy.clone();
        Box::pin(async move {
            let addrs = policy.connect_addresses(name.as_str()).await?;
            if addrs.is_empty() {
                return Err(format!("cannot resolve {}", name.as_str()).into());
            }
            let addrs: reqwest::dns::Addrs = Box::new(addrs.into_iter());
            Ok(addrs)
        })
    }
}

/// Outbound HTTP client. Cheap to clone; clones share connections, cookies and policy.
#[derive(Debug, Clone)]
pub struct HttpClient {
    inner: reqwest::Client,
    policy: Arc<Policy>,
    audit: Vec<Arc<dyn AuditSink>>,
    max_redirects: usize,
    transport: Transport,
}

impl HttpClient {
    pub fn builder() -> HttpClientBuilder {
        HttpClientBuilder {
            policy: Policy::new(),
            audit: Vec::new(),
            user_agent: concat!("Mediarr/", env!("CARGO_PKG_VERSION")).to_string(),
            timeout: Duration::from_secs(100),
            max_redirects: 10,
            accept_invalid_certs: false,
        }
    }

    pub fn policy(&self) -> &Policy {
        &self.policy
    }

    /// A client for one service the user set up, such as a download client. It guards and
    /// refuses everything this client does, in the same safe mode, and records to the same
    /// places. In safe mode the service at `service_url` is also registered as a guarded host
    /// under `label` with `allow`, its read allowlist: only the requests listed there are sent
    /// to it. Outside safe mode nothing more is restricted. The new client has connections and
    /// cookies of its own, so that a session with the service is kept apart from all others.
    pub fn for_service(&self, label: &str, service_url: &str, allow: ReadAllowlist) -> Result<HttpClient> {
        let mut policy = Policy::new().with_default(self.policy.default_access());
        policy.merge(&self.policy);
        if policy.safe_mode() {
            policy.guard_service(label, service_url, allow).map_err(|_| {
                Error::InvalidUrl(Url::parse(service_url).map(|url| audit::redact(&url)).unwrap_or_default())
            })?;
        }
        let policy = Arc::new(policy);
        let inner = self.transport.client(&policy)?;
        Ok(HttpClient {
            inner,
            policy,
            audit: self.audit.clone(),
            max_redirects: self.max_redirects,
            transport: self.transport.clone(),
        })
    }

    /// Writes the record of one hop. `sent` says whether the hop is about to be handed to the
    /// transport; see [`AuditRecord::sent`].
    async fn audit(&self, guard: &str, req: &Request, outcome: &str, detail: &str, sent: bool) {
        if self.audit.is_empty() {
            return;
        }
        let record = AuditRecord {
            at: audit::now(),
            guard: guard.to_string(),
            method: req.method.to_string(),
            url: audit::redact(&req.url),
            target: self.policy.target_of(&req.url).await,
            outcome: outcome.to_string(),
            detail: detail.to_string(),
            sent,
        };
        for sink in &self.audit {
            if let Err(problem) = sink.record(&record) {
                audit::lost(sink.as_ref(), &record, &problem);
            }
        }
    }

    /// Checks a request against the policy without sending it.
    pub async fn check(&self, req: &Request) -> Decision {
        self.policy.check(&req.method, &req.url, &req.headers, req.body.as_deref()).await
    }

    /// Judges one hop of a request and records the outcome. The record is written here, before
    /// the hop is handed to the transport, so that nothing can leave without a record.
    ///
    /// Only a hop the policy lets pass yields a [`Cleared`]; a refused one yields the refusal.
    async fn admit(&self, req: &mut Request) -> Result<Cleared> {
        match self.check(req).await {
            // While real services are protected the record must show everything that was
            // sent, so that a refused request can be shown never to have gone out some
            // other way.
            Decision::Unrestricted if self.policy.protects_live() => {
                self.audit("none", req, "unrestricted", "not a protected destination", true).await;
                Ok(Cleared(()))
            }
            Decision::Unrestricted => Ok(Cleared(())),
            Decision::Allowed { guard, rule, body, .. } => {
                // Send the bytes the guard judged, not a second reading of the caller's.
                if let Some(body) = body {
                    req.body = Some(Bytes::from(body));
                    req.headers.remove(CONTENT_LENGTH);
                }
                self.audit(&guard, req, "allowed", rule, true).await;
                Ok(Cleared(()))
            }
            Decision::Rejected { guard, reason } => {
                self.audit(&guard, req, "rejected", &reason, false).await;
                tracing::warn!(target: "mediarr::guard", %guard, method = %req.method, url = %audit::redact(&req.url), %reason, "outbound request refused");
                Err(Error::Refused {
                    guard,
                    method: req.method.clone(),
                    url: audit::redact(&req.url),
                    reason,
                })
            }
        }
    }

    /// Hands one hop to the transport. This is the only place a request leaves the process,
    /// and it cannot be called without the proof that the policy let the hop pass.
    async fn hand_over(&self, _cleared: Cleared, hop: reqwest::RequestBuilder) -> Result<reqwest::Response> {
        Ok(hop.send().await?)
    }

    /// Sends a request, following redirects. Each hop is checked against the policy first.
    pub async fn execute(&self, mut req: Request) -> Result<Response> {
        let origin = audit::redact(&req.url);
        for _ in 0..=self.max_redirects {
            if req.headers.contains_key(HOST) {
                return Err(Error::InvalidHeader(HOST.to_string()));
            }
            let cleared = self.admit(&mut req).await?;

            let mut builder =
                self.inner.request(req.method.clone(), req.url.clone()).headers(req.headers.clone());
            if let Some(body) = &req.body {
                builder = builder.body(body.clone());
            }
            if let Some(t) = req.timeout {
                builder = builder.timeout(t);
            }
            let response = self.hand_over(cleared, builder).await?;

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
                // Services carry credentials in headers of their own invention; rather than
                // know them all, another origin gets only the headers that say nothing.
                let harmless = [ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, USER_AGENT, CONTENT_TYPE];
                let mut kept = HeaderMap::new();
                for name in harmless {
                    for value in req.headers.get_all(&name) {
                        kept.append(name.clone(), value.clone());
                    }
                }
                req.headers = kept;
            }
            req.url = next;
        }
        Err(Error::TooManyRedirects(origin))
    }

    pub async fn get(&self, url: &str) -> Result<Response> {
        self.execute(Request::get(url)?).await
    }
}
