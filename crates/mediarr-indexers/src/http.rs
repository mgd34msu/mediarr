//! Requests to indexers: through Mediarr's guarded HTTP client, each indexer's one after the
//! other within its rate limit, never to a host the Servarr projects run, and in the text
//! encoding of the site.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bytes::Bytes;
use cookie_store::CookieStore;
use mediarr_http::{HttpClient, Method, OutboundProxy, ProxyKind, ReadAllowlist, Request, Url};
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

/// When each indexer may next ask at a host. Many can stand behind one address, as those of
/// Jackett and Prowlarr do: each is a site of its own and waits for its own requests only.
#[derive(Debug, Default)]
struct Pace {
    /// By host and saved indexer; without an indexer, what settings that are not saved asked.
    next: Mutex<HashMap<(String, Option<i64>), Instant>>,
}

impl Pace {
    /// Waits until the indexer may ask at the host, and books its next turn. The settings of an
    /// indexer that is not saved can be those of any other: they and all others wait for each
    /// other.
    async fn wait(&self, host: &str, indexer: Option<i64>, interval: Duration) {
        if interval.is_zero() {
            return;
        }
        let at = {
            let Ok(mut next) = self.next.lock() else { return };
            let now = Instant::now();
            next.retain(|_, free| *free > now);
            let at = next
                .iter()
                .filter(|((at, by), _)| at == host && (indexer.is_none() || by.is_none() || *by == indexer))
                .map(|(_, free)| *free)
                .max()
                .unwrap_or(now);
            next.insert((host.to_string(), indexer), at + interval);
            at
        };
        tokio::time::sleep_until(at).await;
    }
}

/// A FlareSolverr service, which gets past Cloudflare challenges with a browser of its own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FlareSolverr {
    pub host: String,
    pub timeout: Duration,
    /// The proxy the indexer's own requests go through. The browser has to use it too: a site
    /// gives its clearance to the address it sees.
    pub proxy: Option<OutboundProxy>,
}

impl FlareSolverr {
    /// The request that has FlareSolverr open the address of `req`.
    pub fn wrap(&self, req: &HttpRequest) -> Result<HttpRequest, HttpError> {
        let endpoint = Url::parse(self.host.trim())
            .and_then(|u| u.join("v1"))
            .map_err(|_| HttpError::Invalid(format!("{:?} is not the address of FlareSolverr", self.host)))?;
        let max_timeout = self.timeout.as_millis().min(u128::from(u32::MAX)) as u64;
        let mut body = serde_json::json!({ "cmd": "request.get", "url": req.url, "maxTimeout": max_timeout });
        if req.method == Method::POST
            && let Some((_, form)) =
                req.body.as_ref().filter(|(ct, _)| ct.starts_with("application/x-www-form-urlencoded"))
        {
            body["cmd"] = "request.post".into();
            body["postData"] = String::from_utf8_lossy(form).into_owned().into();
        }
        let site = Url::parse(&req.url).ok();
        if let Some(proxy) = self.proxy.as_ref().filter(|p| site.as_ref().is_none_or(|s| p.carries(s))) {
            body["proxy"] = proxy_json(proxy);
        }
        let mut out =
            HttpRequest::post(endpoint.as_str()).body("application/json", body.to_string().into_bytes());
        out.timeout = Some(self.timeout + Duration::from_secs(10));
        Ok(out)
    }

    /// The solution in FlareSolverr's answer.
    pub fn unwrap(&self, answer: &HttpResponse) -> Result<serde_json::Value, HttpError> {
        let mut parsed: serde_json::Value = serde_json::from_slice(&answer.body).map_err(|e| {
            HttpError::Transport(format!("FlareSolverr answered with something that is not JSON: {e}"))
        })?;
        if parsed["status"].as_str() != Some("ok") {
            let message = parsed["message"].as_str().unwrap_or("no reason given");
            return Err(HttpError::Transport(format!("FlareSolverr could not fetch the page: {message}")));
        }
        Ok(parsed["solution"].take())
    }

    /// The way the browser and the indexer's requests reach a site, to tell clearances apart.
    fn way(&self) -> String {
        self.proxy.as_ref().map(|p| format!("{:?} {}:{}", p.kind, p.host.trim(), p.port)).unwrap_or_default()
    }
}

/// A proxy as FlareSolverr takes it.
fn proxy_json(proxy: &OutboundProxy) -> serde_json::Value {
    let scheme = match proxy.kind {
        ProxyKind::Http if proxy.use_ssl => "https",
        ProxyKind::Http => "http",
        ProxyKind::Socks4 => "socks4",
        ProxyKind::Socks5 => "socks5",
    };
    let host = proxy.host.trim();
    let host =
        if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
    let mut out = serde_json::json!({ "url": format!("{scheme}://{host}:{}", proxy.port) });
    if let Some(user) = proxy.username.as_deref().filter(|u| !u.is_empty()) {
        out["username"] = user.into();
        out["password"] = proxy.password.as_deref().unwrap_or("").into();
    }
    out
}

/// What sites gave the browser of FlareSolverr and set since: their cookies, and the browser's
/// name, which a clearance is only good with.
#[derive(Debug, Default)]
struct Clearances {
    cookies: CookieStore,
    user_agents: HashMap<String, String>,
}

/// Whether a cookie is one Cloudflare or DDoS-Guard gives a browser that passed.
fn is_clearance(name: &str) -> bool {
    ["cf_", "__cf", "__ddg"].iter().any(|prefix| name.starts_with(prefix))
}

impl Clearances {
    /// Keeps a solution: its cookies, and the browser's name for the hosts it was asked at.
    fn solved(&mut self, solution: &serde_json::Value, asked: &HttpResponse) {
        let opened = solution["url"].as_str().and_then(|u| Url::parse(u).ok());
        let opened = opened.as_ref().unwrap_or(&asked.url);
        for cookie in solution["cookies"].as_array().into_iter().flatten() {
            let (Some(name), Some(value)) = (cookie["name"].as_str(), cookie["value"].as_str()) else {
                continue;
            };
            // The browser is a visitor without a login: a session the site has given Mediarr
            // is not replaced by the browser's.
            if !is_clearance(name) && self.cookies.get_request_values(opened).any(|(known, _)| known == name)
            {
                continue;
            }
            let mut set = format!("{name}={value}; Path={}", cookie["path"].as_str().unwrap_or("/"));
            if let Some(domain) = cookie["domain"].as_str().filter(|d| d.starts_with('.')) {
                set.push_str("; Domain=");
                set.push_str(domain);
            }
            self.keep(&set, opened);
        }
        if let Some(agent) = solution["userAgent"].as_str().filter(|a| !a.trim().is_empty()) {
            for host in [opened, &asked.url, &asked.request_url].into_iter().filter_map(Url::host_str) {
                self.user_agents.insert(host.to_string(), agent.to_string());
            }
        }
    }

    /// Keeps a cookie as a site sets it; one it takes back is dropped.
    fn keep(&mut self, set_cookie: &str, url: &Url) {
        if let Err(error) = self.cookies.parse(set_cookie, url) {
            tracing::debug!(host = url.host_str().unwrap_or(""), %error, "a cookie was not kept");
        }
    }

    /// The request with what is kept for its address. The cookies the indexer sends of its own
    /// accord stay as they are, but for an old clearance among them.
    fn applied(&self, req: &HttpRequest, url: &Url) -> HttpRequest {
        let mut cookies: Vec<(String, String)> = req
            .cookies
            .as_deref()
            .unwrap_or("")
            .split(';')
            .filter_map(|pair| pair.split_once('='))
            .map(|(name, value)| (name.trim().to_string(), value.trim().to_string()))
            .collect();
        for (name, value) in self.cookies.get_request_values(url) {
            match cookies.iter_mut().find(|(given, _)| given == name) {
                Some(given) if is_clearance(name) => given.1 = value.to_string(),
                Some(_) => {}
                None => cookies.push((name.to_string(), value.to_string())),
            }
        }
        let mut out = req.clone();
        if !cookies.is_empty() {
            out.cookies =
                Some(cookies.iter().map(|(n, v)| format!("{n}={v}")).collect::<Vec<_>>().join("; "));
        }
        if let Some(agent) = url.host_str().and_then(|host| self.user_agents.get(host)) {
            out.set_header("User-Agent", agent);
        }
        out
    }
}

/// The request a redirect asks for, as the HTTP client makes it; `None` for any other answer.
fn redirect(req: &HttpRequest, url: &Url, response: &HttpResponse) -> Option<HttpRequest> {
    if !(300..400).contains(&response.status) {
        return None;
    }
    let next = url.join(response.header("location")?).ok()?;
    if !matches!(next.scheme(), "http" | "https") {
        return None;
    }
    let mut out = HttpRequest { url: next.to_string(), rate_limit: Duration::ZERO, ..req.clone() };
    let read_only = matches!(req.method, Method::GET | Method::HEAD);
    if response.status == 303 || (matches!(response.status, 301 | 302) && !read_only) {
        out.method = Method::GET;
        out.body = None;
    }
    if next.origin() != url.origin() {
        let harmless = ["accept", "accept-encoding", "accept-language", "user-agent"];
        out.cookies = None;
        out.headers.retain(|(name, _)| harmless.iter().any(|h| name.eq_ignore_ascii_case(h)));
    }
    Some(out)
}

const MAX_REDIRECTS: usize = 10;

/// How requests go out: directly, or through a proxy.
#[derive(Debug, Clone)]
struct Route {
    client: HttpClient,
    /// The clients made from it in safe mode, by the address each is for.
    registered: Arc<Mutex<HashMap<String, HttpClient>>>,
}

impl Route {
    fn new(client: HttpClient) -> Self {
        Self { client, registered: Arc::default() }
    }

    /// The client for an address. Safe mode contacts registered addresses only, so the one an
    /// indexer is asked at is registered there, for reading, searching and signing in.
    fn client_for(&self, url: &Url) -> Result<HttpClient, HttpError> {
        if !self.client.policy().safe_mode() {
            return Ok(self.client.clone());
        }
        let origin = url.origin().ascii_serialization();
        let mut registered = self.registered.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(known) = registered.get(&origin) {
            return Ok(known.clone());
        }
        let allow =
            ReadAllowlist::builder("indexer").get("read", ".*").post_auth("search or sign in", ".*").build();
        let own = self.client.for_service("indexer", &origin, allow).map_err(classify)?;
        registered.insert(origin, own.clone());
        Ok(own)
    }
}

/// What the clients of one indexer share.
#[derive(Debug, Clone, Default)]
struct Shared {
    /// The one thing the clients of all indexers share: a new client of an indexer, as after a
    /// change of its password, keeps to the turns of the one before.
    pace: Arc<Pace>,
    /// What FlareSolverr's browser got, and in safe mode every cookie: they belong to one
    /// indexer's account like the cookies its client keeps.
    clearances: Arc<Mutex<HashMap<String, Clearances>>>,
}

/// How long a page is held for the login whose captcha was read from it.
const PAGE_HELD: Duration = Duration::from_secs(10 * 60);

/// A page that answers the next request for it. A captcha belongs to the login page it was
/// read from, so the login that sends the answer has to read that page again, not fetch a new
/// one with another captcha.
#[derive(Debug, Default)]
enum Held {
    #[default]
    Nothing,
    /// The next page fetched is held.
    Next,
    Page(Box<HttpResponse>, Instant),
}

/// Sends indexer requests.
#[derive(Debug, Clone)]
pub struct IndexerHttp {
    route: Route,
    /// The route without a proxy of the indexer's own; FlareSolverr is asked on it.
    plain: Route,
    shared: Shared,
    held: Arc<Mutex<Held>>,
    via: Option<FlareSolverr>,
    /// The saved indexer whose requests these are, whose turns they take.
    indexer: Option<i64>,
}

impl IndexerHttp {
    pub fn new(client: HttpClient) -> Self {
        let route = Route::new(client);
        Self {
            plain: route.clone(),
            route,
            shared: Shared::default(),
            held: Arc::default(),
            via: None,
            indexer: None,
        }
    }

    /// A client for one indexer: it sends with `client`, which has a cookie store of its own,
    /// and keeps to the turns all clients have booked.
    pub fn for_account(&self, client: HttpClient) -> Self {
        let route = Route::new(client);
        let shared = Shared { pace: self.shared.pace.clone(), ..Shared::default() };
        Self { plain: route.clone(), route, shared, held: Arc::default(), via: None, indexer: None }
    }

    /// The same client, taking the turns of a saved indexer; those of nobody in particular
    /// without one.
    pub fn of_indexer(&self, indexer: Option<i64>) -> Self {
        Self { indexer, ..self.clone() }
    }

    /// The same client, asking FlareSolverr to get past a site's challenge.
    pub fn with_flaresolverr(&self, solver: FlareSolverr) -> Self {
        Self { via: Some(solver), ..self.clone() }
    }

    /// The same pacing over another client (one that sends through a proxy).
    pub fn with_client(&self, client: HttpClient) -> Self {
        Self { route: Route::new(client), ..self.clone() }
    }

    pub fn client(&self) -> &HttpClient {
        &self.route.client
    }

    pub fn safe_mode(&self) -> bool {
        self.route.client.policy().safe_mode()
    }

    /// Holds the next page fetched, to answer the next request for it.
    pub fn hold_next_page(&self) {
        *self.held() = Held::Next;
    }

    /// Whether a page is held that was not asked for again yet.
    pub fn holds_page(&self) -> bool {
        matches!(&*self.held(), Held::Page(_, since) if since.elapsed() < PAGE_HELD)
    }

    fn held(&self) -> std::sync::MutexGuard<'_, Held> {
        self.held.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The held page, when it is the one asked for; it answers once.
    fn take_held(&self, req: &HttpRequest) -> Option<HttpResponse> {
        if req.method != Method::GET {
            return None;
        }
        let url = Url::parse(&req.url).ok()?;
        let mut held = self.held();
        match &*held {
            Held::Page(page, since) if page.request_url == url && since.elapsed() < PAGE_HELD => {}
            _ => return None,
        }
        match std::mem::take(&mut *held) {
            Held::Page(page, _) => Some(*page),
            _ => None,
        }
    }

    fn prepare(&self, req: &HttpRequest) -> Result<Request, HttpError> {
        // Errors do not repeat the address: it can hold a key, and they are kept in the history.
        let url = Url::parse(&req.url)
            .map_err(|_| HttpError::Invalid("the address to ask is not an address".into()))?;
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

    /// Sends a request and reads the whole answer. A site that answers with a challenge is
    /// opened by FlareSolverr, when the indexer has one, and asked again with the clearance it
    /// got, which is kept for the requests that follow.
    pub async fn send(&self, req: &HttpRequest) -> Result<HttpResponse, HttpError> {
        if let Some(page) = self.take_held(req) {
            return Ok(page);
        }
        let response = self.fetch(req).await?;
        let mut held = self.held();
        if matches!(*held, Held::Next) && req.method == Method::GET {
            *held = Held::Page(Box::new(response.clone()), Instant::now());
        }
        Ok(response)
    }

    async fn fetch(&self, req: &HttpRequest) -> Result<HttpResponse, HttpError> {
        // In safe mode a redirect can lead to an address that is not registered yet.
        if self.via.is_none() && !self.safe_mode() {
            return self.transmit(&self.route, self.prepare(req)?, req.rate_limit).await;
        }
        let way = self.via.as_ref().map(FlareSolverr::way).unwrap_or_default();
        let first = self.follow(&way, req).await?;
        let Some(solver) = self.via.as_ref().filter(|_| first.is_cloudflare_challenge()) else {
            return Ok(first);
        };
        let wrapped = self.prepare(&solver.wrap(req)?)?;
        let answer = self.transmit(&self.plain, wrapped, Duration::ZERO).await.map_err(|e| match e {
            // A request that ran out of time is sent once more; this one took long enough.
            HttpError::Timeout(e) => HttpError::Transport(format!("FlareSolverr did not answer: {e}")),
            HttpError::Connect(e) => HttpError::Connect(format!("FlareSolverr does not answer: {e}")),
            other => other,
        })?;
        let solution = solver.unwrap(&answer)?;
        self.with_clearances(&way, |kept| kept.solved(&solution, &first));
        let second = self.follow(&way, req).await?;
        if second.is_cloudflare_challenge() {
            return Err(HttpError::Transport(
                "the site still asks for a browser after FlareSolverr passed its challenge; FlareSolverr has to reach the site from the same address as Mediarr"
                    .into(),
            ));
        }
        Ok(second)
    }

    fn with_clearances<T>(&self, way: &str, act: impl FnOnce(&mut Clearances) -> T) -> T {
        let mut kept = self.shared.clearances.lock().unwrap_or_else(|e| e.into_inner());
        act(kept.entry(way.to_string()).or_default())
    }

    /// Sends a request with the cookies kept here, and keeps those the site sets. The client
    /// sends none of its own next to given ones, and does not show the ones set on the way of
    /// a redirect, so redirects are followed here.
    async fn follow(&self, way: &str, req: &HttpRequest) -> Result<HttpResponse, HttpError> {
        let mut hop = req.clone();
        let mut asked: Option<Url> = None;
        let mut elapsed = Duration::ZERO;
        for _ in 0..=MAX_REDIRECTS {
            let url = self.prepare(&hop)?.url;
            let sent = self.prepare(&self.with_clearances(way, |kept| kept.applied(&hop, &url)))?;
            let response = self.transmit(&self.route, sent.without_redirects(), hop.rate_limit).await?;
            self.with_clearances(way, |kept| {
                for (_, set) in response.headers.iter().filter(|(k, _)| k.eq_ignore_ascii_case("set-cookie"))
                {
                    kept.keep(set, &url);
                }
            });
            elapsed += response.elapsed;
            let request_url = asked.get_or_insert_with(|| url.clone()).clone();
            match redirect(&hop, &url, &response) {
                Some(next) => hop = next,
                None => return Ok(HttpResponse { request_url, elapsed, ..response }),
            }
        }
        let site = asked.map(|url| url.origin().ascii_serialization()).unwrap_or_default();
        Err(HttpError::Transport(format!("too many redirects from {site}")))
    }

    async fn transmit(
        &self,
        route: &Route,
        prepared: Request,
        rate_limit: Duration,
    ) -> Result<HttpResponse, HttpError> {
        let request_url = prepared.url.clone();
        let host = request_url.host_str().unwrap_or("").to_string();
        self.shared.pace.wait(&host, self.indexer, rate_limit).await;
        let client = route.client_for(&request_url)?;
        let started = Instant::now();
        let response = client.execute(prepared).await.map_err(classify)?;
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

/// What a request fails with when the proxy on its way does not take the user it was given.
pub(crate) const PROXY_SIGN_IN: &str = "the proxy refused the username and password";

fn classify(e: mediarr_http::Error) -> HttpError {
    match e {
        _ if e.is_proxy_sign_in() => HttpError::Connect(PROXY_SIGN_IN.into()),
        mediarr_http::Error::Refused { .. } => HttpError::Refused(e.to_string()),
        mediarr_http::Error::InvalidUrl(_)
        | mediarr_http::Error::InvalidHeader(_)
        | mediarr_http::Error::Encode(_) => HttpError::Invalid(e.to_string()),
        mediarr_http::Error::Transport(ref t) if t.is_timeout() => HttpError::Timeout(e.to_string()),
        mediarr_http::Error::Transport(ref t) if t.is_connect() => HttpError::Connect(e.to_string()),
        other => HttpError::Transport(other.to_string()),
    }
}
