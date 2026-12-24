//! How a media server is talked to: through the outbound HTTP gate, and never with a request
//! that changes anything while safe mode is on.
//!
//! Every server gets an HTTP client of its own, made from the application's one. In safe mode
//! the server is registered with it as a guarded service under its kind's read allowlist, so
//! only the reads listed there leave the process; on top of that every request that changes
//! something (a scan, a refresh) goes through [`Http::change`], which refuses it in safe mode
//! before anything is sent.

use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_http::{HttpClient, ReadAllowlist, Request, Response, StatusCode};

use crate::error::{Error, Result};
use crate::model::{FoundLibrary, MediaServerAccount, MediaServerIdentity, MediaServerLibraryKind};

/// How long one request to a server may take. Whole libraries are listed in pages, so no
/// single answer is very large.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(90);

/// The address of a server's API.
pub fn base_url(use_ssl: bool, host: &str, port: u16, url_base: &str) -> String {
    let scheme = if use_ssl { "https" } else { "http" };
    let host = host.trim();
    let host =
        if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
    let base = url_base.trim().trim_matches('/');
    if base.is_empty() {
        format!("{scheme}://{host}:{port}")
    } else {
        format!("{scheme}://{host}:{port}/{base}")
    }
}

/// The way to one server or one plex.tv service.
#[derive(Debug, Clone)]
pub struct Http {
    http: HttpClient,
    /// The name the user gave the server, for messages.
    name: String,
    base: String,
}

impl Http {
    /// The way to the service called `name` at `base`. In safe mode only `allow` is let
    /// through to it.
    pub fn open(
        name: &str,
        label: &str,
        base: &str,
        allow: ReadAllowlist,
        http: &HttpClient,
    ) -> Result<Self> {
        let http = http
            .for_service(label, base, allow)
            .map_err(|error| Error::invalid(format!("the address of {name} cannot be used: {error}")))?;
        Ok(Self { http, name: name.to_string(), base: base.trim_end_matches('/').to_string() })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn base(&self) -> &str {
        &self.base
    }

    /// The full address of `path` on the service.
    pub fn url(&self, path: &str) -> String {
        format!("{}{}", self.base, path)
    }

    pub fn safe_mode(&self) -> bool {
        self.http.policy().safe_mode()
    }

    /// Refuses, in safe mode, what would change something on the server.
    pub fn may_change(&self, what: &str) -> Result<()> {
        if self.safe_mode() {
            tracing::warn!(target: "mediarr::safe_mode", server = %self.name, %what, "media server change refused");
            return Err(Error::SafeMode(format!("{what} on {}", self.name)));
        }
        Ok(())
    }

    fn failed(&self, error: mediarr_http::Error) -> Error {
        match error {
            mediarr_http::Error::Refused { reason, .. } if self.safe_mode() => {
                Error::SafeMode(format!("a request to {} that is not a known read ({reason})", self.name))
            }
            mediarr_http::Error::Refused { guard, reason, .. } => Error::server(
                &self.name,
                format!("the request was refused by the outbound guard {guard}: {reason}"),
            ),
            mediarr_http::Error::InvalidUrl(url) => {
                Error::invalid(format!("{url} is not a usable address for {}", self.name))
            }
            other => Error::Unreachable { server: self.name.clone(), message: other.to_string() },
        }
    }

    fn timed(request: Request) -> Request {
        if request.timeout.is_some() { request } else { request.timeout(REQUEST_TIMEOUT) }
    }

    /// Sends a request that only reads; an answer that is not a success is an error.
    pub async fn read(&self, request: Request) -> Result<Response> {
        let response = self.http.execute(Self::timed(request)).await.map_err(|error| self.failed(error))?;
        self.check(response).await
    }

    /// Sends a request that changes something, after asking safe mode.
    pub async fn change(&self, what: &str, request: Request) -> Result<Response> {
        self.may_change(what)?;
        let response = self.http.execute(Self::timed(request)).await.map_err(|error| self.failed(error))?;
        self.check(response).await
    }

    /// Sends a sign-in, which the read allowlists name as the handshakes they let through.
    pub async fn sign_in(&self, request: Request) -> Result<Response> {
        let response = self.http.execute(Self::timed(request)).await.map_err(|error| self.failed(error))?;
        self.check(response).await
    }

    async fn check(&self, response: Response) -> Result<Response> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let body = response.text().await.unwrap_or_default();
        let said: String = body.trim().chars().take(300).collect();
        let message =
            if said.is_empty() { format!("answered {status}") } else { format!("answered {status}: {said}") };
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(Error::Authentication { server: self.name.clone(), message });
        }
        if status == StatusCode::NOT_FOUND {
            return Err(Error::NotFound(format!("{} at {}", message, self.name)));
        }
        Err(Error::Server { server: self.name.clone(), message })
    }

    /// Reads a JSON answer.
    pub async fn json(&self, response: Response) -> Result<serde_json::Value> {
        let text = response.text().await.map_err(|error| self.failed(error))?;
        serde_json::from_str(&text).map_err(|error| {
            let start: String = text.trim().chars().take(200).collect();
            Error::server(
                &self.name,
                format!("answered with something that could not be read ({error}): {start}"),
            )
        })
    }

    /// A request for `path` on the service.
    pub fn request(&self, method: &str, path: &str) -> Result<Request> {
        let url = self.url(path);
        let built = match method {
            "POST" => Request::post(&url),
            "PUT" => Request::put(&url),
            "DELETE" => Request::delete(&url),
            _ => Request::get(&url),
        };
        built.map_err(request_error)
    }
}

/// A request builder error as this crate's error.
pub fn request_error(error: mediarr_http::Error) -> Error {
    Error::Internal(format!("a request could not be made: {error}"))
}

/// One title, season, artist or album as a server lists it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SyncedItem {
    pub external_id: String,
    pub parent_external_id: Option<String>,
    /// `movie`, `show`, `season`, `artist` or `album`.
    pub kind: &'static str,
    pub title: String,
    pub year: Option<i32>,
    pub tmdb_id: Option<String>,
    pub tvdb_id: Option<String>,
    pub imdb_id: Option<String>,
    pub musicbrainz_id: Option<String>,
    pub season_number: Option<i32>,
    pub child_count: i32,
    pub viewed_child_count: i32,
    /// There is a copy in 4K: of the film, or of an episode of the season or series.
    pub is_4k: bool,
    /// There is a copy that is not in 4K. A title can have both.
    pub has_standard: bool,
    /// For a season or series: how many of its episodes are there in a form other than 4K, and
    /// how many in 4K. An episode with a copy of each counts in both.
    pub standard_count: i32,
    pub four_k_count: i32,
    pub play_count: i32,
    pub last_played_at: Option<DateTime<Utc>>,
    pub added_at: Option<DateTime<Utc>>,
}

impl SyncedItem {
    /// Keeps in which forms the episodes of a season or series are there. Where the server
    /// told of none of them in particular, all of them count as not in 4K.
    pub(crate) fn set_episodes(&mut self, standard: i32, four_k: i32) {
        self.standard_count = if standard == 0 && four_k == 0 { self.child_count } else { standard };
        self.four_k_count = four_k;
        self.is_4k = four_k > 0;
        self.has_standard = standard > 0 || four_k == 0;
    }
}

/// The most series or artists a read of what is new reads again one by one; with more, reading
/// the whole library is less work.
pub(crate) const MOST_REREAD: usize = 50;

/// What one account of a server watched of one film or series.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct UserWatch {
    /// The account's id at the server.
    pub account_id: String,
    /// The server's id of the film or series.
    pub item_external_id: String,
    /// Times the film, or episodes of the series, were played.
    pub plays: i32,
    /// For a series: how many different episodes were watched.
    pub watched_children: i32,
    pub last_played_at: Option<DateTime<Utc>>,
}

/// What every kind of media server can be asked.
#[async_trait::async_trait]
pub trait ServerApi: Send + Sync + std::fmt::Debug {
    async fn identity(&self) -> Result<MediaServerIdentity>;

    async fn libraries(&self) -> Result<Vec<FoundLibrary>>;

    /// Everything in one library. With `since`, what was added after it: of a series or
    /// artist that got something new, all of it, so that its counts are whole.
    async fn items(
        &self,
        key: &str,
        kind: MediaServerLibraryKind,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<SyncedItem>>;

    /// The server's own accounts, for importing users. Plex's accounts are at plex.tv.
    async fn accounts(&self) -> Result<Vec<MediaServerAccount>>;

    /// Asks the server to look at one folder of a library, or at the whole library.
    async fn scan(&self, key: &str, path: Option<&str>) -> Result<()>;

    /// Every account of the server that watch status is known for, and what each of them
    /// watched of films and series.
    async fn watches(&self) -> Result<(Vec<MediaServerAccount>, Vec<UserWatch>)>;

    /// Takes an item out of every collection of the library that holds it. Says the names of
    /// the collections it was taken out of.
    async fn remove_from_collections(&self, key: &str, external_id: &str) -> Result<Vec<String>>;

    /// Makes a film, or an episode (`season`, `number`) of a series, count as added at `at`,
    /// so that it shows among what was added recently.
    async fn mark_added(
        &self,
        key: &str,
        external_id: &str,
        episode: Option<(i32, i32)>,
        at: DateTime<Utc>,
    ) -> Result<()> {
        let _ = (key, external_id, episode, at);
        Err(crate::error::Error::Invalid(
            "this kind of media server cannot change when an item was added".into(),
        ))
    }

    /// Where an item is opened in the server's own pages.
    fn link(&self, external_url: Option<&str>, server_id: Option<&str>, external_id: &str) -> Option<String>;
}

/// The id of a provider in a guid such as `tmdb://603`, `imdb://tt0133093` or
/// `com.plexapp.agents.themoviedb://603?lang=en`. The guid of Plex's old Last.fm agent is not
/// one: it holds the artist's name.
pub fn guid_id(guid: &str) -> Option<(&'static str, String)> {
    let (scheme, rest) = guid.split_once("://")?;
    let value: String = rest.split(['?', '/']).next()?.trim().to_string();
    if value.is_empty() {
        return None;
    }
    let scheme = scheme.rsplit('.').next().unwrap_or(scheme);
    let name = match scheme {
        "tmdb" | "themoviedb" => "tmdb",
        "tvdb" | "thetvdb" => "tvdb",
        "imdb" => "imdb",
        "mbid" | "musicbrainz" => "musicbrainz",
        _ => return None,
    };
    Some((name, value))
}

/// Whether `id` is written like the ids MusicBrainz gives out.
pub(crate) fn is_mbid(id: &str) -> bool {
    id.len() == 36
        && id.char_indices().all(|(at, c)| match at {
            8 | 13 | 18 | 23 => c == '-',
            _ => c.is_ascii_hexdigit(),
        })
}

/// Seconds since 1970 as a time.
pub fn from_epoch(seconds: Option<i64>) -> Option<DateTime<Utc>> {
    seconds.and_then(|s| DateTime::from_timestamp(s, 0))
}

/// A text field that is present and not empty.
pub(crate) fn text(value: &serde_json::Value, name: &str) -> Option<String> {
    match value.get(name)? {
        serde_json::Value::String(s) if !s.trim().is_empty() => Some(s.trim().to_string()),
        serde_json::Value::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

/// A whole number, written as a number or as text.
pub(crate) fn int(value: &serde_json::Value, name: &str) -> Option<i64> {
    match value.get(name)? {
        serde_json::Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        serde_json::Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

pub(crate) fn small(value: &serde_json::Value, name: &str) -> Option<i32> {
    int(value, name).and_then(|n| i32::try_from(n).ok())
}

/// The elements of an array field.
pub(crate) fn each<'a>(
    value: &'a serde_json::Value,
    name: &str,
) -> impl Iterator<Item = &'a serde_json::Value> {
    value.get(name).and_then(serde_json::Value::as_array).into_iter().flatten()
}

/// A time written in RFC 3339.
pub(crate) fn time(value: &serde_json::Value, name: &str) -> Option<DateTime<Utc>> {
    let written = value.get(name)?.as_str()?;
    DateTime::parse_from_rfc3339(written).ok().map(|t| t.with_timezone(&Utc))
}
