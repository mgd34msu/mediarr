//! The kinds of import list: one module per service, each described by its settings
//! ([`crate::fields`]) and able to read the list ([`Source`]).
//!
//! Where upstream Radarr reads a list through a Servarr-operated host (Trakt and Simkl
//! sign-in, the IMDb and StevenLu lists, TMDb), Mediarr goes to the service itself: TMDb
//! through the metadata gateway and the user's own key, Trakt and Simkl with the application
//! credentials the user registered with them, signing in with their device code flows.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_http::{HttpClient, Request, StatusCode};
use mediarr_metadata::Gateway;
use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::fields::Field;
use crate::model::{ListItem, ListKind, ListType};

pub mod anilist;
pub mod couchpotato;
pub mod custom;
pub mod mal;
pub mod imdb;
pub mod plex;
pub mod radarr;
pub mod rss;
pub mod simkl;
pub mod stevenlu;
pub mod tmdb;
pub mod trakt;
pub mod util;

/// The most titles one list gives (upstream `MaxNumResultsPerQuery`).
pub const MAX_ITEMS: usize = 1000;

/// How long one request to a service may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// The largest answer that is read.
const LARGEST_BODY: usize = 32 * 1024 * 1024;

/// What a list needs to read itself.
#[derive(Debug, Clone)]
pub struct Context {
    pub http: HttpClient,
    pub gateway: Option<Arc<Gateway>>,
    /// The name of the list, for messages.
    pub name: String,
    pub media_type: String,
    /// What the media type's titles are.
    pub kind: ListKind,
    /// When the list was last read in full.
    pub last_sync: Option<DateTime<Utc>>,
    pub safe_mode: bool,
}

impl Context {
    pub fn gateway(&self) -> Result<&Arc<Gateway>> {
        self.gateway.as_ref().ok_or_else(|| Error::Internal("the metadata gateway is not running".into()))
    }

    /// A GET, answered with the body as text.
    pub async fn text(&self, url: &str, headers: &[(&str, &str)]) -> Result<String> {
        self.text_with(&self.http, url, headers).await
    }

    /// As [`Context::text`], through another client (one registered for a service).
    pub async fn text_with(&self, http: &HttpClient, url: &str, headers: &[(&str, &str)]) -> Result<String> {
        let (status, retry, body) = self.send(http, Request::get(url), url, headers, None).await?;
        check_status(url, status, retry, &body)?;
        Ok(body)
    }

    pub async fn json(&self, url: &str, headers: &[(&str, &str)]) -> Result<Value> {
        self.json_with(&self.http, url, headers).await
    }

    pub async fn json_with(&self, http: &HttpClient, url: &str, headers: &[(&str, &str)]) -> Result<Value> {
        let body = self.text_with(http, url, headers).await?;
        parse_json(url, &body)
    }

    /// A POST of JSON, answered with the status and the body parsed, whatever the status:
    /// sign-in flows answer "not yet" with a status.
    pub async fn post_json(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        body: &Value,
    ) -> Result<(StatusCode, Value)> {
        let (status, retry, text) =
            self.send(&self.http, Request::post(url), url, headers, Some(body)).await?;
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::RateLimited { retry_after: retry });
        }
        let value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok((status, value))
    }

    /// A GET of JSON, answered with the status and the body parsed, whatever the status.
    pub async fn get_json_status(&self, url: &str, headers: &[(&str, &str)]) -> Result<(StatusCode, Value)> {
        let (status, retry, text) = self.send(&self.http, Request::get(url), url, headers, None).await?;
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::RateLimited { retry_after: retry });
        }
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
    }

    async fn send(
        &self,
        http: &HttpClient,
        request: mediarr_http::Result<Request>,
        url: &str,
        headers: &[(&str, &str)],
        json: Option<&Value>,
    ) -> Result<(StatusCode, Duration, String)> {
        let what = host_of(url);
        let mut request = request.map_err(|e| Error::from_http(&what, e))?.timeout(REQUEST_TIMEOUT);
        for (name, value) in headers {
            request = request.header(name, value).map_err(|e| Error::from_http(&what, e))?;
        }
        if let Some(body) = json {
            request = request.json(body).map_err(|e| Error::from_http(&what, e))?;
        }
        let mut response = http.execute(request).await.map_err(|e| Error::from_http(&what, e))?;
        let status = response.status();
        let retry = response
            .headers()
            .get("retry-after")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.trim().parse::<u64>().ok())
            .map(Duration::from_secs)
            .unwrap_or(Duration::from_secs(3600));
        let mut bytes: Vec<u8> = Vec::new();
        loop {
            match response.chunk().await {
                Ok(Some(chunk)) => {
                    if bytes.len() + chunk.len() > LARGEST_BODY {
                        return Err(Error::fetch(format!("{what} sent more than a list can be")));
                    }
                    bytes.extend_from_slice(&chunk);
                }
                Ok(None) => break,
                Err(error) => return Err(Error::from_http(&what, error)),
            }
        }
        Ok((status, retry, String::from_utf8_lossy(&bytes).into_owned()))
    }
}

/// The host of an address, for messages (never the whole address: it can hold a key).
pub fn host_of(url: &str) -> String {
    url::Url::parse(url)
        .ok()
        .and_then(|u| u.host_str().map(str::to_string))
        .unwrap_or_else(|| "the service".into())
}

fn check_status(url: &str, status: StatusCode, retry: Duration, body: &str) -> Result<()> {
    if status.is_success() {
        return Ok(());
    }
    let host = host_of(url);
    if status == StatusCode::TOO_MANY_REQUESTS {
        return Err(Error::RateLimited { retry_after: retry });
    }
    if status == StatusCode::UNAUTHORIZED || status == StatusCode::FORBIDDEN {
        return Err(Error::fetch(format!(
            "{host} refused the request ({status}): check the key or sign in again"
        )));
    }
    let sample: String = body.chars().filter(|c| !c.is_control()).take(160).collect();
    Err(Error::fetch(format!(
        "{host} answered with an unexpected status {status}{}",
        if sample.is_empty() { String::new() } else { format!(": {sample}") }
    )))
}

pub fn parse_json(url: &str, body: &str) -> Result<Value> {
    serde_json::from_str(body).map_err(|_| {
        Error::fetch(format!(
            "{} did not answer with JSON; the site is likely blocked or unavailable",
            host_of(url)
        ))
    })
}

/// What reading a list gave.
#[derive(Debug, Clone, Default)]
pub struct Fetched {
    pub items: Vec<ListItem>,
    /// Settings that changed while reading (a token that was renewed), to be stored.
    pub settings: Option<Value>,
    /// Nothing changed at the service since the last time: the titles stored for the list
    /// are still right.
    pub unchanged: bool,
}

impl Fetched {
    pub fn of(items: Vec<ListItem>) -> Self {
        Self { items, settings: None, unchanged: false }
    }
}

/// The answer to an action of a list (signing in, choices the service offers).
#[derive(Debug, Clone, Default)]
pub struct ActionOutcome {
    /// What the interface shows or uses: a code to enter, an address to visit, choices.
    pub data: Value,
    /// Settings to put into the form (what a sign-in gave).
    pub settings: Map<String, Value>,
    /// The person has not finished yet: ask again after a while.
    pub pending: bool,
}

impl ActionOutcome {
    pub fn data(data: Value) -> Self {
        Self { data, ..Self::default() }
    }

    pub fn pending(data: Value) -> Self {
        Self { data, settings: Map::new(), pending: true }
    }

    pub fn signed_in(settings: Map<String, Value>) -> Self {
        Self { data: Value::Null, settings, pending: false }
    }
}

/// A list that can be read.
#[async_trait::async_trait]
pub trait Source: Send + Sync {
    /// Reads the list. `settings` are complete and valid for the kind.
    async fn fetch(&self, cx: &Context, settings: &Value) -> Result<Fetched>;

    /// What the settings lack or get wrong that the fields cannot say: field and message.
    fn validate(&self, _settings: &Value) -> Vec<(String, String)> {
        Vec::new()
    }

    /// An action of the list, such as `startAuth` and `finishAuth` of its sign-in, or a
    /// call that gives the choices of a multi-select field.
    async fn action(
        &self,
        _cx: &Context,
        name: &str,
        _settings: &Value,
        _query: &Value,
    ) -> Result<ActionOutcome> {
        Err(Error::invalid(format!("this kind of list has no action named {name}")))
    }
}

/// A kind of import list.
#[derive(Clone, Copy)]
pub struct Implementation {
    /// Stored with every list of this kind (upstream's implementation name).
    pub id: &'static str,
    pub name: &'static str,
    pub description: &'static str,
    pub info_url: &'static str,
    pub list_type: ListType,
    /// A list is not read more often than this, whatever the schedule.
    pub min_refresh: Duration,
    /// The kinds of media type it adds titles to.
    pub serves: &'static [ListKind],
    pub fields: fn() -> Vec<Field>,
    pub source: fn() -> Box<dyn Source>,
}

impl std::fmt::Debug for Implementation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Implementation").field("id", &self.id).finish()
    }
}

const HOUR: u64 = 3600;

/// Hours as a duration.
pub const fn hours(n: u64) -> Duration {
    Duration::from_secs(n * HOUR)
}

/// Every kind of list there is.
pub fn all() -> &'static [Implementation] {
    static ALL: &[Implementation] = &[
        tmdb::LIST,
        tmdb::USER,
        tmdb::PERSON,
        tmdb::COMPANY,
        tmdb::KEYWORD,
        tmdb::POPULAR,
        trakt::LIST,
        trakt::USER,
        trakt::POPULAR,
        trakt::SMART,
        plex::WATCHLIST,
        plex::RSS,
        simkl::USER,
        imdb::LISTS,
        rss::RSS,
        stevenlu::CUSTOM,
        stevenlu::STANDARD,
        custom::CUSTOM,
        custom::SERIES,
        radarr::RADARR,
        radarr::SONARR,
        anilist::ANILIST,
        mal::MAL,
        couchpotato::COUCHPOTATO,
    ];
    ALL
}

pub fn find(id: &str) -> Option<Implementation> {
    all().iter().find(|i| i.id == id).copied()
}
