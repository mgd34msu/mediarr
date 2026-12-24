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
//! empty guards nothing, and says so once in the log. While such services are listed, private
//! destinations the files do not list are not contacted (see [`policy`]), and where there is a
//! folder `evidence` beside the file, every request the client makes is written to
//! `evidence/live-guard.jsonl` in it. A machine that hosts one of those services cannot be
//! opened by anything registered in code. A record that cannot be written is logged as an
//! error and counted ([`audit::unrecorded`]).
//!
//! # Safe mode
//!
//! In safe mode a request is sent only to a registered service, within that service's read
//! allowlist, or with GET or HEAD to a host registered as web content
//! ([`Policy::allow_web_content`]). Nothing else is contacted, on this machine, on a private
//! network or on the public internet: a download client changes state on GET, and a host
//! nobody registered may be one. A host name that no registration names is not even looked
//! up. A client that was given no registrations therefore sends nothing at all in safe mode.
//! What is sent goes through the general proxy, if one is set, whose own name is looked up
//! without a registration.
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
//! redirect to another origin carries none of the caller's headers but the harmless ones. A
//! redirect from `http` to `https` on the same host and their usual ports is not one.
//!
//! # Cookies
//!
//! A client keeps the cookies it is given, in a store its clones share ([`cookies`]). A login
//! made with one client is therefore not seen by a client with a store of its own
//! ([`HttpClient::with_own_cookies`], [`HttpClient::for_service`]).
//!
//! # Answers
//!
//! [`Response::bytes`], [`Response::text`] and [`Response::json`] hold the whole answer in
//! memory, unpacked, and refuse one larger than [`LARGEST_ANSWER`] (or what the request allows,
//! [`Request::largest_answer`]): a broken or hostile server can send a few kilobytes that
//! unpack to gigabytes. [`Response::chunk`] hands over a part at a time and sets no limit.
//!
//! # Proxies
//!
//! A client can be given an HTTP, SOCKS4 or SOCKS5 proxy the user configured
//! ([`HttpClient::via_proxy`]). Every hop is still judged by the policy on its own address
//! before it is handed over; the proxy's own address is resolved through the policy like any
//! other connection, and the target's name is resolved by the proxy (`socks4a`, `socks5h`). It
//! is looked up on this machine as well only while destinations are restricted: in safe mode,
//! while real services are protected, or with a guarded host. The general proxy
//! ([`set_general_proxy`]) carries requests in safe mode too; a client is given no other proxy
//! there.
//!
//! A refused request cannot be sent: the one place where a request is handed to the transport
//! ([`HttpClient::hand_over`]) takes a value that only exists for a hop the policy let pass.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // This crate is the gate the lints point everyone else to.

pub mod allowlist;
mod ambient;
pub mod audit;
pub mod cert;
pub mod cookies;
pub mod disposable;
pub mod live_env;
pub mod mail;
pub mod network;
pub mod ntp;
pub mod policy;

use std::net::IpAddr;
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
pub use cert::{CertificateValidation, certificate_validation, set_certificate_validation};
pub use cookies::Cookies;
pub use live_env::LiveEnv;
pub use network::{
    DnsCacheBounds, DnsEntry, NetworkOptions, api_request_timeout, dns_entries, flush_dns, network_options,
    set_network_options,
};
pub use policy::{
    Decision, DefaultAccess, GuardError, NameResolver, Policy, SERVARR_DOMAINS, SERVARR_GUARD,
    WEB_LOGIN_BODY_LIMIT, WebContent, servarr_domain,
};

/// How large an answer may be that is read as a whole, unless the request says otherwise. A
/// listing of a very large library is well over a hundred megabytes.
pub const LARGEST_ANSWER: usize = 256 * 1024 * 1024;

/// Why a request came to nothing.
///
/// These texts reach people: they are answers of the API, notifications and rows of the
/// database. Of an address they name the scheme, the host and the port and nothing else,
/// because the rest of it is where many services expect their key.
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
    /// The answer was larger than is read into memory. `url` is the address without its path.
    #[error("the answer of {url} is larger than {} MB and was not read", .limit >> 20)]
    TooLarge { url: String, limit: usize },
    /// The live environment file exists but cannot be turned into guards. No client is built.
    #[error("live environment file: {0}")]
    LiveEnv(String),
    /// A proxy that cannot be used.
    #[error("proxy not used: {0}")]
    ProxyRefused(String),
    #[error(transparent)]
    Transport(reqwest::Error),
}

impl From<reqwest::Error> for Error {
    fn from(mut error: reqwest::Error) -> Self {
        // It names the whole address it was sent to.
        if let Some(url) = error.url_mut() {
            *url = audit::address_of(url);
        }
        Error::Transport(error)
    }
}

impl Error {
    pub fn is_refused(&self) -> bool {
        matches!(self, Error::Refused { .. })
    }

    /// Whether the proxy on the way did not take the user name and password it was given, or
    /// wants some. For a site without HTTPS an HTTP proxy says so with the status 407 instead.
    pub fn is_proxy_sign_in(&self) -> bool {
        let Error::Transport(error) = self else { return false };
        let mut cause = std::error::Error::source(error);
        while let Some(error) = cause {
            let text = error.to_string();
            if PROXY_SIGN_IN.iter().any(|said| text.ends_with(said)) {
                return true;
            }
            cause = error.source();
        }
        false
    }
}

/// What the transport says when a proxy does not take its user, of an HTTP proxy and of a SOCKS
/// one. It has no kind of its own for that.
const PROXY_SIGN_IN: [&str; 4] = [
    "proxy authorization required",
    "credentials not accepted",
    "server does not support user/pass authentication",
    "server implements authentication incorrectly",
];

/// How long a proxy may take to accept a connection.
const PROXY_CONNECT: Duration = Duration::from_secs(10);

pub type Result<T> = std::result::Result<T, Error>;

/// An outbound request. The body is held in memory so the guard can inspect it.
#[derive(Debug, Clone)]
pub struct Request {
    pub method: Method,
    pub url: Url,
    pub headers: HeaderMap,
    pub body: Option<Bytes>,
    pub timeout: Option<Duration>,
    /// Whether [`HttpClient::execute`] follows redirects (it does unless told otherwise).
    pub follow_redirects: bool,
    /// How large an answer may be that is read as a whole ([`LARGEST_ANSWER`] unless told
    /// otherwise).
    pub largest_answer: usize,
}

impl Request {
    pub fn new(method: Method, url: &str) -> Result<Self> {
        let invalid = || Error::InvalidUrl(audit::address_in(url));
        let url = Url::parse(url).map_err(|_| invalid())?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err(invalid());
        }
        Ok(Self {
            method,
            url,
            headers: HeaderMap::new(),
            body: None,
            timeout: None,
            follow_redirects: true,
            largest_answer: LARGEST_ANSWER,
        })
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

    /// Allows an answer of up to `bytes` to be read as a whole, for a download that is known
    /// to be large.
    pub fn largest_answer(mut self, bytes: usize) -> Self {
        self.largest_answer = bytes;
        self
    }

    /// Hands back a redirect as it is instead of following it, for callers that must read
    /// what the redirect itself says (its cookies, where it points).
    pub fn without_redirects(mut self) -> Self {
        self.follow_redirects = false;
        self
    }
}

/// A response whose body has not been read yet.
#[derive(Debug)]
pub struct Response {
    inner: reqwest::Response,
    limit: usize,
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

    /// The whole body; an error when it is larger than the request allows.
    pub async fn bytes(mut self) -> Result<Bytes> {
        let limit = self.limit;
        let too_large = Error::TooLarge { url: audit::address_of(self.inner.url()).to_string(), limit };
        // Told beforehand, when the answer is not packed.
        if self.inner.content_length().is_some_and(|length| length > limit as u64) {
            return Err(too_large);
        }
        let mut body = Vec::new();
        while let Some(part) = self.inner.chunk().await? {
            if part.len() > limit - body.len() {
                return Err(too_large);
            }
            body.extend_from_slice(&part);
        }
        Ok(body.into())
    }

    /// The whole body as text; an error when it is larger than the request allows.
    pub async fn text(self) -> Result<String> {
        Ok(self.read().await?.text().await?)
    }

    /// The whole body read as JSON; an error when it is larger than the request allows.
    pub async fn json<T: serde::de::DeserializeOwned>(self) -> Result<T> {
        let asked = self.inner.url().clone();
        self.read().await?.json().await.map_err(|mut error| {
            // The answer that was put together for decoding has no address of its own.
            if let Some(url) = error.url_mut() {
                *url = asked;
            }
            error.into()
        })
    }

    /// The answer with its body read, within the limit, for the transport to decode.
    async fn read(self) -> Result<reqwest::Response> {
        let mut answer = http::Response::new(Bytes::new());
        *answer.status_mut() = self.inner.status();
        *answer.headers_mut() = self.inner.headers().clone();
        *answer.body_mut() = self.bytes().await?;
        Ok(answer.into())
    }

    /// Next chunk of the body, or `None` at the end.
    pub async fn chunk(&mut self) -> Result<Option<Bytes>> {
        Ok(self.inner.chunk().await?)
    }
}

/// The kind of proxy requests are sent through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ProxyKind {
    Http,
    Socks4,
    Socks5,
}

/// A proxy the user configured.
#[derive(Clone, PartialEq, Eq)]
pub struct OutboundProxy {
    pub kind: ProxyKind,
    pub host: String,
    pub port: u16,
    pub username: Option<String>,
    pub password: Option<String>,
    /// Hosts reached directly: names (a leading `*.` or `.` matches subdomains), addresses or
    /// networks in CIDR notation.
    pub bypass: Vec<String>,
    /// Whether addresses on this machine and private networks are reached directly.
    pub bypass_local: bool,
    /// An HTTP proxy is reached over TLS (`https://`).
    pub use_ssl: bool,
}

impl std::fmt::Debug for OutboundProxy {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("OutboundProxy")
            .field("kind", &self.kind)
            .field("host", &self.host)
            .field("port", &self.port)
            .field("username", &self.username.as_ref().map(|_| "<set>"))
            .field("bypass", &self.bypass)
            .field("bypass_local", &self.bypass_local)
            .field("use_ssl", &self.use_ssl)
            .finish_non_exhaustive()
    }
}

impl OutboundProxy {
    /// The proxy's address as the transport takes it.
    fn url(&self) -> String {
        let scheme = match self.kind {
            ProxyKind::Http if self.use_ssl => "https",
            ProxyKind::Http => "http",
            ProxyKind::Socks4 => "socks4a",
            ProxyKind::Socks5 => "socks5h",
        };
        let host = self.host.trim();
        let host =
            if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
        format!("{scheme}://{host}:{}", self.port)
    }

    fn no_proxy(&self) -> Option<reqwest::NoProxy> {
        let mut list: Vec<String> = self
            .bypass
            .iter()
            .map(|b| b.trim().trim_start_matches('*').to_string())
            .filter(|b| !b.is_empty())
            .collect();
        if self.bypass_local {
            list.extend(
                [
                    "localhost",
                    "127.0.0.0/8",
                    "::1",
                    "10.0.0.0/8",
                    "172.16.0.0/12",
                    "192.168.0.0/16",
                    "169.254.0.0/16",
                    "fc00::/7",
                    "fe80::/10",
                ]
                .map(str::to_string),
            );
        }
        reqwest::NoProxy::from_string(&list.join(","))
    }

    /// Whether `url` names a host of the local network that is to be reached directly. Local
    /// addresses are on the list of [`OutboundProxy::no_proxy`], which cannot say "every name
    /// without a dot".
    fn keeps_local_name(&self, url: &Url) -> bool {
        matches!(url.host(), Some(url::Host::Domain(name)) if self.bypass_local && is_local_name(name))
    }

    /// Whether `url` has a host name that the proxy is left to look up: one that is neither
    /// kept local nor on the bypass list, matched as the transport matches it.
    fn carries_name(&self, url: &Url) -> bool {
        let Some(url::Host::Domain(name)) = url.host() else { return false };
        let bypassed = self.bypass.iter().any(|entry| {
            let entry = entry.trim().trim_start_matches('*').trim_start_matches('.').to_ascii_lowercase();
            !entry.is_empty() && (name == entry || name.ends_with(&format!(".{entry}")))
        });
        !bypassed && !self.keeps_local_name(url)
    }

    /// Whether a request for `url` goes through the proxy, and not directly past it.
    pub fn carries(&self, url: &Url) -> bool {
        let address = match url.host() {
            Some(url::Host::Domain(_)) => return self.carries_name(url),
            Some(url::Host::Ipv4(ip)) => IpAddr::V4(ip),
            Some(url::Host::Ipv6(ip)) => IpAddr::V6(ip),
            None => return false,
        };
        let listed = self.bypass.iter().any(|entry| in_network(address, entry.trim()));
        !listed && !(self.bypass_local && cert::is_local(address))
    }
}

/// Whether an address is the one written, or in the network written in CIDR notation.
fn in_network(address: IpAddr, written: &str) -> bool {
    let (network, length) = match written.split_once('/') {
        Some((network, length)) => (network, Some(length)),
        None => (written, None),
    };
    let Ok(network) = network.trim_matches(['[', ']']).parse::<IpAddr>() else { return false };
    let bits = |ip: IpAddr| match ip {
        IpAddr::V4(ip) => (u128::from(ip.to_bits()) << 96, 32),
        IpAddr::V6(ip) => (ip.to_bits(), 128),
    };
    let ((address, width), (network, other)) = (bits(address), bits(network));
    let length = length.map_or(Some(width), |l| l.parse::<u32>().ok()).filter(|l| *l <= width);
    // The first bits are the network's; none at all is every address.
    width == other && length.is_some_and(|l| l == 0 || (address ^ network) >> (128 - l) == 0)
}

/// Whether a host name is one of the local network by how it is written: a name without a dot,
/// as containers and machines are called there, or one in a domain that is used for local
/// networks only.
fn is_local_name(name: &str) -> bool {
    let name = name.trim_end_matches('.');
    !name.contains('.')
        || [".localhost", ".local", ".lan", ".home.arpa", ".internal"].iter().any(|end| name.ends_with(end))
}

static GENERAL_PROXY: std::sync::RwLock<Option<OutboundProxy>> = std::sync::RwLock::new(None);

/// Sets the proxy every client sends through from the next request on, unless it was made
/// with one of its own ([`HttpClient::via_proxy`]) or to read the installs data is imported
/// from ([`HttpClient::for_import_sources`]): the application's proxy setting, as upstream
/// applies it to all of its outbound requests. Safe mode uses it too: what may be sent is
/// judged before the way it takes is chosen. `None` sends directly.
pub fn set_general_proxy(proxy: Option<OutboundProxy>) {
    *GENERAL_PROXY.write().unwrap_or_else(|e| e.into_inner()) = proxy;
}

/// The proxy set with [`set_general_proxy`], if any.
pub fn general_proxy() -> Option<OutboundProxy> {
    GENERAL_PROXY.read().unwrap_or_else(|e| e.into_inner()).clone()
}

/// Whether `name` is the host of the general proxy. The person named it, so safe mode looks it
/// up although nothing registers it; no request is judged by that.
fn is_general_proxy(name: &str) -> bool {
    general_proxy().is_some_and(|p| p.host.trim().trim_end_matches('.').eq_ignore_ascii_case(name))
}

/// What the transport of a client was built with, kept to build it again with a proxy.
#[derive(Debug, Clone)]
struct Transport {
    user_agent: String,
    timeout: Duration,
    accept_invalid_certs: bool,
}

/// One install data is imported from, as [`HttpClient::for_import_sources`] guards it.
#[derive(Debug, Clone)]
pub struct ImportSource {
    /// The name the guard is known by in the record of requests, such as `RADARR_4K`.
    pub label: String,
    /// The address of the install, with its URL base.
    pub url: String,
    /// What may be read from it.
    pub allow: ReadAllowlist,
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
                self.audit.extend(live.audit.clone());
            }
        }
        let policy = Arc::new(self.policy);
        let transport = Transport {
            user_agent: self.user_agent,
            timeout: self.timeout,
            accept_invalid_certs: self.accept_invalid_certs,
        };
        let cookies = Cookies::new();
        let inner = transport_client(&transport, &policy, None, &cookies)?;
        Ok(HttpClient {
            inner,
            policy,
            audit: self.audit,
            max_redirects: self.max_redirects,
            transport,
            proxy: None,
            uses_general_proxy: true,
            cookies,
            lenient: Arc::default(),
            general: Arc::default(),
            direct: Arc::default(),
        })
    }
}

/// Where a service at an `http` address on the usual port is spoken to over `https`.
fn secured_address(service_url: &str) -> Option<Url> {
    let mut url = Url::parse(service_url).ok()?;
    if (url.scheme(), url.port_or_known_default()) != ("http", Some(80)) {
        return None;
    }
    url.set_scheme("https").ok()?;
    Some(url)
}

/// The transport of a client: redirects left to [`HttpClient::execute`], names resolved
/// through the policy, no proxy but the one given, and the cookies of the client it is for.
fn transport_client(
    transport: &Transport,
    policy: &Arc<Policy>,
    proxy: Option<&OutboundProxy>,
    cookies: &Cookies,
) -> Result<reqwest::Client> {
    let mut builder = reqwest::Client::builder()
        .user_agent(transport.user_agent.clone())
        .timeout(transport.timeout)
        // Redirects are followed by `HttpClient::execute` so each hop passes the guard.
        .redirect(reqwest::redirect::Policy::none())
        // A proxy from the environment would resolve names itself and connect wherever it
        // likes, behind the guard's back.
        .no_proxy()
        // Connections go to the addresses the guard checked.
        .dns_resolver(Arc::new(CheckedResolver { policy: policy.clone() }))
        .cookie_provider(cookies.jar())
        .danger_accept_invalid_certs(transport.accept_invalid_certs);
    if let Some(proxy) = proxy {
        let mut p = reqwest::Proxy::all(proxy.url())?.no_proxy(proxy.no_proxy());
        if let Some(user) = proxy.username.as_deref().filter(|u| !u.is_empty()) {
            p = p.basic_auth(user, proxy.password.as_deref().unwrap_or(""));
        }
        builder = builder.proxy(p);
    }
    Ok(builder.build()?)
}

/// Proof that the policy let one hop of a request pass. [`HttpClient::admit`] is the only
/// place that makes one, and it makes none for a request it refuses.
struct Cleared(());

/// The address a `Location` header gives. A server may write letters outside ASCII into it
/// unencoded; their bytes are encoded as they came, in whatever character set that was.
fn address_in_header(value: &[u8]) -> String {
    let mut address = String::with_capacity(value.len());
    for &byte in value {
        if byte.is_ascii() {
            address.push(char::from(byte));
        } else {
            address.push_str(&format!("%{byte:02X}"));
        }
    }
    address
}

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
    proxy: Option<OutboundProxy>,
    /// False for the client that reads the installs of an import, which goes to them directly.
    uses_general_proxy: bool,
    /// The store every transport of this client uses, those made later included.
    cookies: Cookies,
    /// The same transport accepting certificates it cannot verify, made the first time the
    /// application's certificate validation setting asks for it. Shared by clones.
    lenient: Arc<std::sync::OnceLock<reqwest::Client>>,
    /// Transports through the general proxy, made when it is first used and again when it
    /// changes: the strict one and the one accepting any certificate. Shared by clones.
    general: Arc<std::sync::Mutex<Option<GeneralTransports>>>,
    /// For a client with a proxy of its own, the transports that go around it to local names:
    /// the strict one and the one accepting any certificate. Shared by clones.
    direct: Arc<[std::sync::OnceLock<reqwest::Client>; 2]>,
}

#[derive(Debug)]
struct GeneralTransports {
    proxy: OutboundProxy,
    strict: reqwest::Client,
    lenient: Option<reqwest::Client>,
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

    /// The cookies this client keeps and sends.
    pub fn cookies(&self) -> &Cookies {
        &self.cookies
    }

    /// The same client (policy, audit, settings, proxy, certificate rules) with an empty
    /// cookie store that nobody else uses, for one account at a site: it is signed in nowhere,
    /// and what it signs in to stays its own. It makes connections of its own too, so it is
    /// made once per account and kept, not for each request.
    pub fn with_own_cookies(&self) -> Result<HttpClient> {
        self.with_cookies(&Cookies::new())
    }

    /// The same client (policy, audit, settings, proxy, certificate rules) with the cookies of
    /// another one: a client that reaches a site another way, such as one made by
    /// [`HttpClient::via_proxy`], goes on with the session of the client it stands in for.
    pub fn with_cookies(&self, cookies: &Cookies) -> Result<HttpClient> {
        self.sibling(self.policy.clone(), self.transport.clone(), self.proxy.clone(), cookies.clone())
    }

    /// A client with the audit and the settings of this one, and connections of its own.
    fn sibling(
        &self,
        policy: Arc<Policy>,
        transport: Transport,
        proxy: Option<OutboundProxy>,
        cookies: Cookies,
    ) -> Result<HttpClient> {
        let inner = transport_client(&transport, &policy, proxy.as_ref(), &cookies)?;
        Ok(HttpClient {
            inner,
            policy,
            audit: self.audit.clone(),
            max_redirects: self.max_redirects,
            transport,
            proxy,
            uses_general_proxy: self.uses_general_proxy,
            cookies,
            lenient: Arc::default(),
            general: Arc::default(),
            direct: Arc::default(),
        })
    }

    /// The same client (policy, audit, settings) sending its requests through a proxy. Every
    /// hop is judged by the policy as before. In safe mode the only proxy used is the general
    /// one ([`set_general_proxy`]): another one is refused. Cookies and connections are its
    /// own; give it those of this client with [`HttpClient::with_cookies`] to go on with its
    /// sessions.
    pub fn via_proxy(&self, proxy: &OutboundProxy) -> Result<HttpClient> {
        self.check_proxy(proxy)?;
        self.sibling(self.policy.clone(), self.transport.clone(), Some(proxy.clone()), Cookies::new())
    }

    fn check_proxy(&self, proxy: &OutboundProxy) -> Result<()> {
        if self.policy.safe_mode() && general_proxy().as_ref() != Some(proxy) {
            return Err(Error::ProxyRefused("in safe mode only the general proxy is used".into()));
        }
        if proxy.host.trim().is_empty() || proxy.port == 0 {
            return Err(Error::ProxyRefused("a proxy needs a host and a port".into()));
        }
        Ok(())
    }

    /// Whether a proxy accepts connections, which tells a proxy that is down from a site that
    /// is. Nothing is sent to it. The error says why it does not.
    pub async fn reach_proxy(&self, proxy: &OutboundProxy) -> std::result::Result<(), String> {
        self.check_proxy(proxy).map_err(|e| e.to_string())?;
        let host = proxy.host.trim().trim_matches(['[', ']']);
        let addresses: Vec<IpAddr> = match host.parse() {
            Ok(ip) => vec![ip],
            Err(_) => self.policy.connect_addresses(host).await?.iter().map(|a| a.ip()).collect(),
        };
        let mut why = "it has no address".to_string();
        for ip in addresses {
            let connection = tokio::net::TcpStream::connect((ip, proxy.port));
            match tokio::time::timeout(PROXY_CONNECT, connection).await {
                Ok(Ok(_)) => return Ok(()),
                Ok(Err(error)) => why = error.to_string(),
                Err(_) => why = "timed out".into(),
            }
        }
        Err(why)
    }

    /// A client for one service the user set up, such as a download client. It guards and
    /// refuses everything this client does, in the same safe mode, and records to the same
    /// places. In safe mode the service at `service_url` is also registered as a guarded host
    /// under `label` with `allow`, its read allowlist: only the requests listed there are sent
    /// to it. One at an `http` address on the usual port may ask to be spoken to over `https`
    /// ([`HttpClient::execute`] takes that for the same service), so it is registered there too.
    /// Outside safe mode nothing more is restricted. The new client has connections and
    /// cookies of its own, so that a session with the service is kept apart from all others.
    pub fn for_service(&self, label: &str, service_url: &str, allow: ReadAllowlist) -> Result<HttpClient> {
        let mut policy = Policy::new().with_default(self.policy.default_access());
        policy.merge(&self.policy);
        if policy.safe_mode() {
            let invalid = |_| Error::InvalidUrl(audit::address_in(service_url));
            if let Some(secured) = secured_address(service_url) {
                policy.guard_service(label, secured.as_str(), allow.clone()).map_err(invalid)?;
            }
            policy.guard_service(label, service_url, allow).map_err(invalid)?;
        }
        self.sibling(Arc::new(policy), self.transport.clone(), self.proxy.clone(), Cookies::new())
    }

    /// A client for reading the installs data is imported from (Sonarr, Radarr, Lidarr,
    /// Prowlarr, Bazarr, Jellyseerr, Overseerr). Each source is guarded as one of the user's
    /// real services, with its read allowlist, whether or not a live environment file lists
    /// it, and the client is in safe mode: nothing is sent anywhere else, and nothing that is
    /// not on a source's read allowlist is sent to it. The guards of the live environment
    /// files are added as for every client, and its requests are recorded in the same place.
    /// No proxy is used.
    pub fn for_import_sources(&self, sources: &[ImportSource]) -> Result<HttpClient> {
        let mut policy = Policy::new().with_default(DefaultAccess::RegisteredOnly);
        for source in sources {
            policy
                .guard_live_service(source.label.clone(), &source.url, source.allow.clone())
                .map_err(|_| Error::InvalidUrl(audit::address_in(&source.url)))?;
        }
        let client = HttpClient::builder()
            .policy(policy)
            .safe_mode(true)
            .user_agent(self.transport.user_agent.clone())
            .timeout(Duration::from_secs(120))
            .max_redirects(self.max_redirects)
            .build()?;
        Ok(HttpClient { uses_general_proxy: false, ..client })
    }

    /// The same client (policy, audit, proxy) accepting certificates it cannot verify, for a
    /// service the user said has a broken certificate. Cookies and connections are its own.
    pub fn accepting_invalid_certs(&self) -> Result<HttpClient> {
        let transport = Transport { accept_invalid_certs: true, ..self.transport.clone() };
        self.sibling(self.policy.clone(), transport, self.proxy.clone(), Cookies::new())
    }

    /// The transport for a hop to `url`: the strict one, unless the application's
    /// certificate validation setting waives the check for this destination.
    async fn transport_for(&self, url: &Url) -> Result<reqwest::Client> {
        let general = match self.proxy {
            None if self.uses_general_proxy => general_proxy(),
            _ => None,
        };
        let proxy = self.proxy.as_ref().or(general.as_ref());
        let local = proxy.is_some_and(|p| p.keeps_local_name(url));
        let waived = self.waives_certificate(url, proxy.is_some_and(|p| p.carries_name(url))).await;
        match general {
            Some(proxy) if !local => return self.general_transport(proxy, waived),
            // Otherwise the client's own transports have no proxy, unless it has one.
            _ if local && self.proxy.is_some() => return self.direct_transport(waived),
            _ => {}
        }
        if !waived {
            return Ok(self.inner.clone());
        }
        if let Some(client) = self.lenient.get() {
            return Ok(client.clone());
        }
        let transport = Transport { accept_invalid_certs: true, ..self.transport.clone() };
        let client = transport_client(&transport, &self.policy, self.proxy.as_ref(), &self.cookies)?;
        Ok(self.lenient.get_or_init(|| client).clone())
    }

    /// The transport that goes around the client's own proxy.
    fn direct_transport(&self, waived: bool) -> Result<reqwest::Client> {
        let slot = &self.direct[usize::from(waived)];
        if let Some(client) = slot.get() {
            return Ok(client.clone());
        }
        let accept_invalid_certs = self.transport.accept_invalid_certs || waived;
        let transport = Transport { accept_invalid_certs, ..self.transport.clone() };
        let client = transport_client(&transport, &self.policy, None, &self.cookies)?;
        Ok(slot.get_or_init(|| client).clone())
    }

    /// The transport through the general proxy, made again when the proxy changed.
    fn general_transport(&self, proxy: OutboundProxy, waived: bool) -> Result<reqwest::Client> {
        let mut slot = self.general.lock().unwrap_or_else(|e| e.into_inner());
        if slot.as_ref().is_none_or(|made| made.proxy != proxy) {
            let strict = transport_client(&self.transport, &self.policy, Some(&proxy), &self.cookies)?;
            *slot = Some(GeneralTransports { proxy, strict, lenient: None });
        }
        let Some(made) = slot.as_mut() else { unreachable!("filled above") };
        if !waived || self.transport.accept_invalid_certs {
            return Ok(made.strict.clone());
        }
        if made.lenient.is_none() {
            let transport = Transport { accept_invalid_certs: true, ..self.transport.clone() };
            made.lenient =
                Some(transport_client(&transport, &self.policy, Some(&made.proxy), &self.cookies)?);
        }
        Ok(made.lenient.clone().unwrap_or_else(|| made.strict.clone()))
    }

    /// Whether the application's certificate validation setting waives the check for a hop
    /// to `url` on a transport that otherwise checks it. `proxied` says that a proxy is left to
    /// look the host name up, so where it leads is told by how it is written.
    async fn waives_certificate(&self, url: &Url, proxied: bool) -> bool {
        if self.transport.accept_invalid_certs || url.scheme() != "https" {
            return false;
        }
        match certificate_validation() {
            CertificateValidation::Enabled => false,
            CertificateValidation::Disabled => true,
            CertificateValidation::DisabledForLocalAddresses => match url.host() {
                Some(url::Host::Ipv4(ip)) => cert::is_local(std::net::IpAddr::V4(ip)),
                Some(url::Host::Ipv6(ip)) => cert::is_local(std::net::IpAddr::V6(ip)),
                Some(url::Host::Domain(name)) if proxied => is_local_name(name),
                Some(url::Host::Domain(name)) => {
                    name.eq_ignore_ascii_case("localhost")
                        || match self.policy.connect_addresses(name).await {
                            Ok(addresses) => {
                                !addresses.is_empty() && addresses.iter().all(|a| cert::is_local(a.ip()))
                            }
                            Err(_) => false,
                        }
                }
                None => false,
            },
        }
    }

    /// The proxy this client sends through, if any.
    pub fn proxy(&self) -> Option<&OutboundProxy> {
        self.proxy.as_ref()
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
                    url: audit::address_of(&req.url).to_string(),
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
        let origin = audit::address_of(&req.url).to_string();
        for _ in 0..=self.max_redirects {
            if req.headers.contains_key(HOST) {
                return Err(Error::InvalidHeader(HOST.to_string()));
            }
            let cleared = self.admit(&mut req).await?;

            let mut builder = self
                .transport_for(&req.url)
                .await?
                .request(req.method.clone(), req.url.clone())
                .headers(req.headers.clone());
            if let Some(body) = &req.body {
                builder = builder.body(body.clone());
            }
            if let Some(t) = req.timeout {
                builder = builder.timeout(t);
            }
            let response = self.hand_over(cleared, builder).await?;

            let status = response.status();
            let location = response.headers().get(LOCATION).map(|value| address_in_header(value.as_bytes()));
            let limit = req.largest_answer;
            let (true, true, Some(location)) = (req.follow_redirects, status.is_redirection(), location)
            else {
                return Ok(Response { inner: response, limit });
            };
            let Ok(next) = req.url.join(&location) else {
                return Ok(Response { inner: response, limit });
            };
            if !matches!(next.scheme(), "http" | "https") {
                return Ok(Response { inner: response, limit });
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
            // The same host asking to be spoken to securely is the same service: without
            // the key an address entered with http would be answered as if the key were wrong.
            let secured = (req.url.scheme(), req.url.port_or_known_default()) == ("http", Some(80))
                && (next.scheme(), next.port_or_known_default()) == ("https", Some(443))
                && next.host_str() == req.url.host_str();
            if !same_origin && !secured {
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
