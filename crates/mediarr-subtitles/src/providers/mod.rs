//! Subtitle providers: Bazarr's (custom_libs/subliminal_patch/providers), each with its
//! settings, its sign-in where it has one, its search (by file hash, by IMDb, TMDB or TVDB
//! id, or by name) and its download.
//!
//! A provider is a [`Provider`]: it says what it is ([`ProviderInfo`]), searches for a video
//! in some languages and downloads what it found. It works through a [`Cx`], which holds its
//! settings, its own HTTP client (cookies are kept per provider) and what it keeps between
//! calls (tokens). Every request goes through the application's outbound HTTP gate.

pub mod util;

mod addic7ed;
mod altyazidb;
mod animekalesi;
mod animesubinfo;
mod animetosho;
mod assrt;
mod avistaz;
mod baltic;
mod betaseries;
mod bsplayer;
mod bulgarian;
pub mod captcha;
mod chinese;
mod classic;
mod embedded;
mod french;
mod greek;
mod hdbits;
mod hebrew;
mod hungarian;
mod jimaku;
mod karagarga;
mod names;
mod opensubtitlescom;
mod polish;
mod portuguese;
mod prijevodionline;
mod romanian;
mod subdl;
mod subf2m;
mod subsarr;
mod subsdump;
mod subsource;
mod subsro;
mod subtis;
mod subtitlecat;
mod subtitulamostv;
mod subvault;
mod subx;
mod titlovi;
mod titulky;
mod tsukihime;
mod turkish;
mod whisperai;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mediarr_fs::Fs;
use mediarr_http::{HttpClient, Method, ReadAllowlist, Request, Response, StatusCode};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use utoipa::ToSchema;

use crate::error::{ProviderError, ProviderErrorKind};
use crate::language::{Language, SubLang};
use crate::media::MediaKind;
use crate::score::Matches;
use crate::settings::{SubtitleSecrets, SubtitleSettings};
use crate::video::Video;

pub type PResult<T> = std::result::Result<T, ProviderError>;

/// The kinds of setting field a provider has, as the settings screen shows them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleProviderFieldKind)]
pub enum FieldKind {
    Text,
    Password,
    Switch,
    Number,
    Select,
    /// A list of words.
    Chips,
}

/// One setting of a provider.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProviderField {
    pub key: String,
    pub label: String,
    pub kind: FieldKind,
    #[schema(value_type = Object)]
    pub default: Value,
    /// The choices of a select field: value and label.
    pub options: Vec<(String, String)>,
    #[serde(default)]
    pub help: String,
}

impl SubtitleProviderField {
    pub fn text(key: &str, label: &str) -> Self {
        Self {
            key: key.into(),
            label: label.into(),
            kind: FieldKind::Text,
            default: Value::String(String::new()),
            options: Vec::new(),
            help: String::new(),
        }
    }

    pub fn password(key: &str, label: &str) -> Self {
        Self { kind: FieldKind::Password, ..Self::text(key, label) }
    }

    pub fn switch(key: &str, label: &str, default: bool) -> Self {
        Self { kind: FieldKind::Switch, default: Value::Bool(default), ..Self::text(key, label) }
    }

    pub fn number(key: &str, label: &str, default: i64) -> Self {
        Self { kind: FieldKind::Number, default: Value::from(default), ..Self::text(key, label) }
    }

    pub fn chips(key: &str, label: &str) -> Self {
        Self { kind: FieldKind::Chips, default: Value::Array(Vec::new()), ..Self::text(key, label) }
    }

    pub fn select(key: &str, label: &str, options: &[(&str, &str)], default: &str) -> Self {
        Self {
            kind: FieldKind::Select,
            default: Value::String(default.into()),
            options: options.iter().map(|(v, l)| (v.to_string(), l.to_string())).collect(),
            ..Self::text(key, label)
        }
    }

    pub fn with_default(mut self, value: Value) -> Self {
        self.default = value;
        self
    }

    pub fn help(mut self, help: &str) -> Self {
        self.help = help.into();
        self
    }
}

/// Settings that are keys or sessions. Once saved they are not shown again, so they are
/// password fields however a provider declares them.
const SECRET_SETTINGS: &[&str] = &["api_key", "apikey", "token", "passkey", "cookies", "hashed_password"];

/// The providers whose sites say which subtitles are forced (foreign parts only).
const TELLS_FORCED: &[&str] = &[
    "altyazidb",
    "animetosho",
    "animetosho_net",
    "embeddedsubtitles",
    "legendasnet",
    "opensubtitlescom",
    "subdl",
    "subsource",
    "supersubtitles",
    "tsukihime",
];
/// The providers whose sites say which subtitles are for the hearing impaired.
const TELLS_HEARING_IMPAIRED: &[&str] = &[
    "addic7ed",
    "altyazidb",
    "embeddedsubtitles",
    "opensubtitlescom",
    "prijevodionline",
    "subdl",
    "subsarr",
    "subscenter",
    "subsdump",
    "subsource",
    "subvault",
    "tsukihime",
    "turkcealtyaziorg",
    "yifysubtitles",
];

/// What a provider is.
#[derive(Debug, Clone)]
pub struct ProviderInfo {
    pub key: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    /// Shown below its settings.
    pub message: &'static str,
    /// The two-letter codes of the languages it has; empty for any language.
    pub languages: Vec<&'static str>,
    /// Whether it has subtitles for films, for episodes, or both.
    pub kinds: &'static [MediaKind],
    pub fields: Vec<SubtitleProviderField>,
    /// The file hashes it searches by.
    pub hashes: &'static [&'static str],
    /// The integration it needs set up (`anidb`).
    pub integration: Option<&'static str>,
    /// Its hash matches can be checked against the other matches.
    pub hash_verifiable: bool,
    /// It says reliably whether a subtitle is for the hearing impaired.
    pub hi_verifiable: bool,
    /// Its address.
    pub url: &'static str,
    /// It needs one of these settings filled in before it can be used.
    pub required: &'static [&'static str],
    /// Paths (regular expressions) of POST requests that only read or sign in: searches sent
    /// as forms, logins. Safe mode sends no other POST.
    pub read_posts: &'static [&'static str],
}

pub const BOTH: &[MediaKind] = &[MediaKind::Movie, MediaKind::Episode];
pub const MOVIES: &[MediaKind] = &[MediaKind::Movie];
pub const EPISODES: &[MediaKind] = &[MediaKind::Episode];

impl ProviderInfo {
    pub fn new(key: &'static str, name: &'static str, url: &'static str) -> Self {
        Self {
            key,
            name,
            description: "",
            message: "",
            languages: Vec::new(),
            kinds: BOTH,
            fields: Vec::new(),
            hashes: &[],
            integration: None,
            hash_verifiable: false,
            hi_verifiable: false,
            url,
            required: &[],
            read_posts: &[],
        }
    }

    pub fn read_posts(mut self, paths: &'static [&'static str]) -> Self {
        self.read_posts = paths;
        self
    }

    pub fn describe(mut self, description: &'static str) -> Self {
        self.description = description;
        self
    }

    pub fn message(mut self, message: &'static str) -> Self {
        self.message = message;
        self
    }

    pub fn languages(mut self, codes: &[&'static str]) -> Self {
        self.languages = codes.to_vec();
        self
    }

    pub fn kinds(mut self, kinds: &'static [MediaKind]) -> Self {
        self.kinds = kinds;
        self
    }

    pub fn fields(mut self, mut fields: Vec<SubtitleProviderField>) -> Self {
        for field in &mut fields {
            if SECRET_SETTINGS.contains(&field.key.as_str()) {
                field.kind = FieldKind::Password;
            }
        }
        self.fields = fields;
        self
    }

    pub fn hashes(mut self, hashes: &'static [&'static str]) -> Self {
        self.hashes = hashes;
        self
    }

    pub fn integration(mut self, name: &'static str) -> Self {
        self.integration = Some(name);
        self
    }

    pub fn hash_verifiable(mut self) -> Self {
        self.hash_verifiable = true;
        self
    }

    pub fn hi_verifiable(mut self) -> Self {
        self.hi_verifiable = true;
        self
    }

    pub fn required(mut self, keys: &'static [&'static str]) -> Self {
        self.required = keys;
        self
    }

    /// Whether it has the language.
    pub fn has_language(&self, language: &Language) -> bool {
        self.languages.is_empty() || self.languages.contains(&language.code2)
    }

    /// Whether it can be asked for this kind of subtitle. Any provider has plain ones. A site
    /// that does not say which are forced or for the hearing impaired is not asked for those:
    /// its ordinary subtitle would be saved under the mark.
    pub fn has_variant(&self, wanted: &SubLang) -> bool {
        (!wanted.forced || TELLS_FORCED.contains(&self.key))
            && (!wanted.hi || TELLS_HEARING_IMPAIRED.contains(&self.key))
    }

    /// Whether it is asked for this language with its marks.
    pub fn has(&self, wanted: &SubLang) -> bool {
        self.has_language(&wanted.language) && self.has_variant(wanted)
    }
}

/// A subtitle a provider found.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Found {
    pub provider: String,
    /// The provider's id of it.
    pub id: String,
    /// The language code.
    pub language: String,
    pub forced: bool,
    pub hearing_impaired: bool,
    /// The release names it was made for.
    pub releases: Vec<String>,
    pub page_link: Option<String>,
    pub uploader: Option<String>,
    /// What the provider itself says it matches (`hash`, `imdb_id`, `series`, `season`...).
    pub matches: Matches,
    pub hash_verifiable: bool,
    pub hi_verifiable: bool,
    pub fps: Option<f64>,
    /// What the provider needs to download it.
    pub data: Value,
    /// Made by a machine (AI translation, speech recognition).
    #[serde(default)]
    pub machine: bool,
    /// The provider worked out all the matches itself: its release names are only shown.
    #[serde(default)]
    pub own_matches: bool,
}

impl Found {
    pub fn new(provider: &str, id: impl Into<String>, lang: SubLang) -> Self {
        Self {
            provider: provider.to_string(),
            id: id.into(),
            language: lang.language.code2.to_string(),
            forced: lang.forced,
            hearing_impaired: lang.hi,
            releases: Vec::new(),
            page_link: None,
            uploader: None,
            matches: Matches::new(),
            hash_verifiable: false,
            hi_verifiable: false,
            fps: None,
            data: Value::Null,
            machine: false,
            own_matches: false,
        }
    }

    pub fn lang(&self) -> Option<SubLang> {
        Some(SubLang {
            language: Language::from_code2(&self.language)?,
            forced: self.forced,
            hi: self.hearing_impaired,
        })
    }

    pub fn release(mut self, release: impl Into<String>) -> Self {
        let release = release.into();
        if !release.trim().is_empty() {
            self.releases.push(release.trim().to_string());
        }
        self
    }

    pub fn releases<I: IntoIterator<Item = S>, S: Into<String>>(mut self, releases: I) -> Self {
        for r in releases {
            self = self.release(r);
        }
        self
    }

    pub fn link(mut self, link: impl Into<String>) -> Self {
        self.page_link = Some(link.into());
        self
    }

    pub fn uploader(mut self, uploader: impl Into<String>) -> Self {
        let u = uploader.into();
        if !u.trim().is_empty() {
            self.uploader = Some(u);
        }
        self
    }

    pub fn matched(mut self, keys: &[&str]) -> Self {
        self.matches.extend(keys.iter().map(|k| k.to_string()));
        self
    }

    pub fn data(mut self, data: Value) -> Self {
        self.data = data;
        self
    }

    pub fn fps(mut self, fps: Option<f64>) -> Self {
        self.fps = fps;
        self
    }

    pub fn data_str(&self, key: &str) -> String {
        match self.data.get(key) {
            Some(Value::String(s)) => s.clone(),
            Some(Value::Null) | None => String::new(),
            Some(other) => other.to_string(),
        }
    }

    /// The releases joined, as Bazarr shows them.
    pub fn release_info(&self) -> String {
        self.releases.join("\n")
    }
}

/// The programs the embedded-subtitle and speech providers use.
#[derive(Debug, Clone, Default)]
pub struct Tools {
    pub ffprobe: Option<std::path::PathBuf>,
    pub ffmpeg: Option<std::path::PathBuf>,
    pub mediainfo: Option<std::path::PathBuf>,
}

/// What a provider works with.
#[derive(Debug)]
pub struct Cx {
    pub key: &'static str,
    /// The application's client; each host gets a client of its own made from it.
    pub http: HttpClient,
    /// Each host's client, with whether safe mode was on when it was made.
    pub clients: std::sync::Mutex<HashMap<String, (bool, HttpClient)>>,
    pub read_posts: &'static [&'static str],
    pub values: Map<String, Value>,
    pub fs: Fs,
    pub settings: SubtitleSettings,
    pub secrets: SubtitleSecrets,
    pub tools: Tools,
    /// What the provider keeps between calls: tokens, chosen servers.
    pub state: tokio::sync::Mutex<HashMap<String, String>>,
    /// Where the provider may keep files it extracts.
    pub scratch: std::path::PathBuf,
    /// When the provider was last called, for the providers that must be called slowly.
    pub last_call: tokio::sync::Mutex<Option<std::time::Instant>>,
}

/// The user agent sent to providers that do not need a browser's.
pub const USER_AGENT: &str = concat!("Mediarr/", env!("CARGO_PKG_VERSION"));
/// A browser's user agent, for sites that refuse anything else.
pub const BROWSER_AGENT: &str = "Mozilla/5.0 (X11; Linux x86_64; rv:133.0) Gecko/20100101 Firefox/133.0";

impl Cx {
    pub fn err(&self, kind: ProviderErrorKind, message: impl std::fmt::Display) -> ProviderError {
        ProviderError::new(self.key, kind, message)
    }

    pub fn parse_error(&self, message: impl std::fmt::Display) -> ProviderError {
        self.err(ProviderErrorKind::ParseResponseError, message)
    }

    pub fn config_error(&self, message: impl std::fmt::Display) -> ProviderError {
        self.err(ProviderErrorKind::Configuration, message)
    }

    /// A text setting, trimmed.
    pub fn text(&self, key: &str) -> String {
        match self.values.get(key) {
            Some(Value::String(s)) => s.trim().to_string(),
            Some(Value::Number(n)) => n.to_string(),
            _ => String::new(),
        }
    }

    pub fn flag(&self, key: &str) -> bool {
        match self.values.get(key) {
            Some(Value::Bool(b)) => *b,
            Some(Value::String(s)) => matches!(s.as_str(), "true" | "True" | "1"),
            _ => false,
        }
    }

    pub fn number(&self, key: &str, default: f64) -> f64 {
        match self.values.get(key) {
            Some(Value::Number(n)) => n.as_f64().unwrap_or(default),
            Some(Value::String(s)) => s.trim().parse().unwrap_or(default),
            _ => default,
        }
    }

    pub fn list(&self, key: &str) -> Vec<String> {
        match self.values.get(key) {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|v| v.as_str().map(|s| s.trim().to_string()))
                .filter(|s| !s.is_empty())
                .collect(),
            Some(Value::String(s)) => {
                s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect()
            }
            _ => Vec::new(),
        }
    }

    pub async fn remember(&self, key: &str, value: impl Into<String>) {
        self.state.lock().await.insert(key.to_string(), value.into());
    }

    pub async fn recall(&self, key: &str) -> Option<String> {
        self.state.lock().await.get(key).cloned()
    }

    /// Waits until at least `gap` has gone by since the last call that waited here.
    pub async fn pace(&self, gap: Duration) {
        let mut last = self.last_call.lock().await;
        if let Some(at) = *last {
            let wait = gap.saturating_sub(at.elapsed());
            if !wait.is_zero() {
                tokio::time::sleep(wait).await;
            }
        }
        *last = Some(std::time::Instant::now());
    }

    /// A value kept between calls that is younger than `ttl`.
    pub async fn recall_fresh(&self, key: &str, ttl: Duration) -> Option<String> {
        let state = self.state.lock().await;
        let at: u64 = state.get(&format!("{key}@"))?.parse().ok()?;
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        if now.saturating_sub(at) > ttl.as_secs() {
            return None;
        }
        state.get(key).cloned()
    }

    /// Keeps a value with the time it was kept, for [`Cx::recall_fresh`].
    pub async fn remember_fresh(&self, key: &str, value: impl Into<String>) {
        let now = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0);
        let mut state = self.state.lock().await;
        state.insert(key.to_string(), value.into());
        state.insert(format!("{key}@"), now.to_string());
    }

    pub async fn forget(&self, key: &str) {
        self.state.lock().await.remove(key);
    }

    /// A request with the provider's user agent.
    pub fn request(&self, method: Method, url: &str) -> PResult<Req> {
        let request =
            Request::new(method, url).map_err(|e| self.config_error(e))?.timeout(Duration::from_secs(30));
        Ok(Req { inner: request, key: self.key }.header("User-Agent", USER_AGENT))
    }

    pub fn get(&self, url: &str) -> PResult<Req> {
        self.request(Method::GET, url)
    }

    pub fn post(&self, url: &str) -> PResult<Req> {
        self.request(Method::POST, url)
    }

    /// The client for the host a URL names: its own cookies, and in safe mode its own read
    /// allowlist (any GET, and the POSTs the provider lists as reads).
    fn client_for(&self, url: &mediarr_http::Url) -> PResult<HttpClient> {
        let origin = url.origin().ascii_serialization();
        // A client made outside safe mode registers no guarded service: it would be refused
        // once safe mode is on, as after an import.
        let safe = self.http.policy().safe_mode() || self.fs.safe_mode();
        let mut clients = self.clients.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((made_in_safe_mode, client)) = clients.get(&origin)
            && *made_in_safe_mode == safe
        {
            return Ok(client.clone());
        }
        let mut allow = ReadAllowlist::builder("subtitle provider").get("read", ".*");
        for path in self.read_posts {
            allow = allow.post_auth("search or sign in", path);
        }
        let client = self
            .http
            .for_service(&format!("subtitles:{}", self.key), &origin, allow.build())
            .map_err(|e| self.config_error(e))?;
        // Certificates go unchecked when the user said so for all providers or for this one.
        let client = if self.settings.disable_ssl_verify
            || self.values.get("verify_ssl").and_then(Value::as_bool) == Some(false)
        {
            client.accepting_invalid_certs().map_err(|e| self.config_error(e))?
        } else {
            client
        };
        clients.insert(origin, (safe, client.clone()));
        Ok(client)
    }

    /// Sends a request; an answer that is not a success is turned into the error its status
    /// stands for.
    pub async fn send(&self, req: Req) -> PResult<Response> {
        let response = self.send_any(req).await?;
        let status = response.status();
        if status.is_success() || status.is_redirection() {
            return Ok(response);
        }
        Err(self.status_error(status, response).await)
    }

    /// Sends a request and gives back the answer whatever its status.
    pub async fn send_any(&self, req: Req) -> PResult<Response> {
        let client = self.client_for(&req.inner.url)?;
        client.execute(req.inner).await.map_err(|e| self.transport_error(e))
    }

    pub fn transport_error(&self, error: mediarr_http::Error) -> ProviderError {
        let refused = error.is_refused();
        // The request library puts the whole address into its message, with the key some
        // sites take in it, and the message is stored and shown.
        let text = match error {
            mediarr_http::Error::Transport(failure) => {
                let address = failure.url().map(mediarr_http::audit::redact);
                let what = failure.without_url().to_string();
                match address {
                    Some(address) => format!("{what} for url ({address})"),
                    None => what,
                }
            }
            other => other.to_string(),
        };
        if refused {
            return self.err(ProviderErrorKind::Configuration, text);
        }
        let lower = text.to_lowercase();
        if lower.contains("timed out") || lower.contains("timeout") {
            self.err(ProviderErrorKind::Timeout, text)
        } else {
            self.err(ProviderErrorKind::Connection, text)
        }
    }

    pub async fn status_error(&self, status: StatusCode, response: Response) -> ProviderError {
        let body = response.text().await.unwrap_or_default();
        let snippet: String = body.chars().take(200).collect();
        let kind = match status.as_u16() {
            429 => ProviderErrorKind::TooManyRequests,
            401 => ProviderErrorKind::Authentication,
            403 => ProviderErrorKind::Forbidden,
            404 => ProviderErrorKind::Other,
            400..=499 => ProviderErrorKind::Other,
            _ => ProviderErrorKind::ServiceUnavailable,
        };
        self.err(kind, format!("answered {status}: {}", snippet.trim()))
    }

    pub async fn text_of(&self, req: Req) -> PResult<String> {
        let response = self.send(req).await?;
        response.text().await.map_err(|e| self.transport_error(e))
    }

    pub async fn bytes_of(&self, req: Req) -> PResult<Vec<u8>> {
        let response = self.send(req).await?;
        Ok(response.bytes().await.map_err(|e| self.transport_error(e))?.to_vec())
    }

    pub async fn json_of(&self, req: Req) -> PResult<Value> {
        let text = self.text_of(req).await?;
        serde_json::from_str(&text).map_err(|e| self.parse_error(format!("the answer is not JSON: {e}")))
    }
}

/// A request being put together for a provider.
#[derive(Debug, Clone)]
pub struct Req {
    inner: Request,
    key: &'static str,
}

impl Req {
    pub fn header(mut self, name: &str, value: &str) -> Self {
        if let Ok(next) = self.inner.clone().header(name, value) {
            self.inner = next;
        }
        self
    }

    pub fn query<K: AsRef<str>, V: AsRef<str>>(mut self, pairs: &[(K, V)]) -> Self {
        self.inner = self.inner.query(pairs);
        self
    }

    pub fn form<K: AsRef<str>, V: AsRef<str>>(mut self, pairs: &[(K, V)]) -> Self {
        if let Ok(next) = self.inner.clone().form(pairs) {
            self.inner = next;
        }
        self
    }

    pub fn json<T: Serialize + ?Sized>(mut self, value: &T) -> Self {
        if let Ok(next) = self.inner.clone().json(value) {
            self.inner = next;
        }
        self
    }

    pub fn body(mut self, content_type: &str, body: impl Into<bytes::Bytes>) -> Self {
        if let Ok(next) = self.inner.clone().body(content_type, body) {
            self.inner = next;
        }
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.inner = self.inner.timeout(timeout);
        self
    }

    /// The cookies a user pasted, sent as they are.
    pub fn cookies(self, text: &str) -> Self {
        let header = util::cookie_header(text);
        if header.is_empty() { self } else { self.header("Cookie", &header) }
    }

    /// Hands back a redirect as it is, for reading the cookies it sets.
    pub fn without_redirects(mut self) -> Self {
        self.inner = self.inner.without_redirects();
        self
    }

    pub fn browser(self) -> Self {
        self.header("User-Agent", BROWSER_AGENT)
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", "en-US,en;q=0.5")
    }

    pub fn provider(&self) -> &'static str {
        self.key
    }
}

/// A subtitle provider.
#[async_trait::async_trait]
pub trait Provider: Send + Sync {
    fn info(&self) -> ProviderInfo;

    /// The subtitles it has for the video in the languages asked for (only those it has).
    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>>;

    /// The subtitle's file, or an archive holding it.
    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>>;

    /// Checks the settings: signs in where the provider has a sign-in. Returns what it found.
    async fn test(&self, cx: &Cx) -> PResult<String> {
        let _ = cx;
        Ok("This provider has nothing to sign in to; it is ready".into())
    }
}

/// Every provider.
pub fn all() -> Vec<Arc<dyn Provider>> {
    let mut list: Vec<Arc<dyn Provider>> = vec![
        Arc::new(addic7ed::Addic7ed),
        Arc::new(altyazidb::AltyaziDb),
        Arc::new(animekalesi::AnimeKalesi),
        Arc::new(animesubinfo::AnimeSubInfo),
        Arc::new(animetosho::ORG),
        Arc::new(animetosho::NET),
        Arc::new(assrt::Assrt),
        Arc::new(avistaz::AVISTAZ),
        Arc::new(avistaz::CINEMAZ),
        Arc::new(betaseries::BetaSeries),
        Arc::new(baltic::Nekur),
        Arc::new(baltic::Subclub),
        Arc::new(baltic::SubtitriId),
        Arc::new(bsplayer::BsPlayer),
        Arc::new(bulgarian::Bayflix),
        Arc::new(bulgarian::SubsSabBz),
        Arc::new(bulgarian::SubsUnacs),
        Arc::new(bulgarian::VladoonMooo),
        Arc::new(bulgarian::YavkaNet),
        Arc::new(embedded::Embedded),
        Arc::new(chinese::SubHd),
        Arc::new(chinese::Zimuku),
        Arc::new(classic::Shooter),
        Arc::new(classic::TvSubtitles),
        Arc::new(classic::YifySubtitles),
        Arc::new(french::SousTitresEu),
        Arc::new(french::Subsynchro),
        Arc::new(greek::GreekSubs),
        Arc::new(greek::GreekSubtitles),
        Arc::new(greek::XSubs),
        Arc::new(hdbits::HdBits),
        Arc::new(jimaku::Jimaku),
        Arc::new(karagarga::Karagarga),
        Arc::new(opensubtitlescom::OpenSubtitlesCom),
        Arc::new(prijevodionline::PrijevodiOnline),
        Arc::new(hebrew::Ktuvit),
        Arc::new(hebrew::SubsCenter),
        Arc::new(hebrew::Wizdom),
        Arc::new(hungarian::Hosszupuska),
        Arc::new(hungarian::SuperSubtitles),
        Arc::new(polish::NapiProjekt),
        Arc::new(polish::Napisy24),
        Arc::new(portuguese::LegendasDivx),
        Arc::new(portuguese::LegendasNet),
        Arc::new(portuguese::Pipocas),
        Arc::new(romanian::RegieLive),
        Arc::new(romanian::SubtitrariNoi),
        Arc::new(romanian::Titrari),
        Arc::new(subdl::SubDl),
        Arc::new(subsarr::Subsarr),
        Arc::new(subsdump::SubsDump),
        Arc::new(subsource::SubSource),
        Arc::new(subsro::SubsRo),
        Arc::new(subtis::Subtis),
        Arc::new(subf2m::Subf2m),
        Arc::new(subtitlecat::SubtitleCat),
        Arc::new(subvault::Subvault),
        Arc::new(subtitulamostv::SubtitulamosTv),
        Arc::new(subx::Subx),
        Arc::new(titlovi::Titlovi),
        Arc::new(titulky::Titulky),
        Arc::new(tsukihime::TsukiHime),
        Arc::new(turkish::TurkceAltyaziOrg),
        Arc::new(whisperai::WhisperAi),
    ];
    list.sort_by_key(|p| p.info().key);
    list
}

/// The provider with this key.
pub fn by_key(key: &str) -> Option<Arc<dyn Provider>> {
    all().into_iter().find(|p| p.info().key == key)
}
