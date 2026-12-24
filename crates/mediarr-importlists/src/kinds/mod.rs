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
use mediarr_http::{HttpClient, ReadAllowlist, Request, StatusCode};
use mediarr_metadata::Gateway;
use serde_json::{Map, Value};

use crate::error::{Error, Result};
use crate::fields::Field;
use crate::model::{ListItem, ListKind, ListType};

pub mod anilist;
pub mod couchpotato;
pub mod custom;
pub mod headphones;
pub mod imdb;
pub mod lastfm;
pub mod mal;
pub mod musicbrainz;
pub mod plex;
pub mod radarr;
pub mod rss;
pub mod signin;
pub mod simkl;
pub mod spotify;
pub mod stevenlu;
pub mod tmdb;
pub mod trakt;
pub mod util;

/// After how many titles a service that answers in pages is asked for no further page
/// (upstream `MaxNumResultsPerQuery`). What an answer holds is kept whole.
pub const MAX_ITEMS: usize = 1000;

/// How long one request to a service may take.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// The largest answer that is read. Another Radarr answers with all it knows of each of its
/// movies, a few ten thousand bytes for one.
const LARGEST_BODY: usize = 256 * 1024 * 1024;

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
    /// The saved list this is for; none for a list that is still a form.
    pub saved: Option<signin::SavedList>,
    /// Held while a sign-in is renewed.
    pub renewing: Arc<tokio::sync::Mutex<()>>,
    /// Where the answers of sign-ins that come back to Mediarr's address wait.
    pub callbacks: Callbacks,
}

impl Context {
    /// The error of a request that did not get through. In safe mode a refused request was
    /// refused for that reason.
    pub fn failed(&self, what: &str, error: mediarr_http::Error) -> Error {
        match error {
            mediarr_http::Error::Refused { reason, .. } if self.safe_mode => {
                Error::SafeMode(format!("a request to {what} that is not allowed here ({reason})"))
            }
            error => Error::from_http(what, error),
        }
    }
}

/// How long a sign-in that comes back to Mediarr's address is waited for.
const CALLBACK_LIFETIME: Duration = Duration::from_secs(15 * 60);

/// What a service sent back to Mediarr's address at the end of a sign-in.
#[derive(Debug, Clone, Default)]
pub struct Callback {
    pub code: Option<String>,
    pub error: Option<String>,
}

/// The sign-ins that come back to Mediarr's address (an OAuth authorization code flow), by
/// the random `state` each was started with. Only states Mediarr started are taken.
#[derive(Debug, Clone, Default)]
pub struct Callbacks(Arc<std::sync::Mutex<Waiting>>);

/// The sign-ins being waited for: when each started, and what came back.
type Waiting = std::collections::HashMap<String, (std::time::Instant, Option<Callback>)>;

impl Callbacks {
    fn pruned(&self) -> std::sync::MutexGuard<'_, Waiting> {
        let mut waiting = self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        waiting.retain(|_, (at, _)| at.elapsed() < CALLBACK_LIFETIME);
        waiting
    }

    /// A new random state, waited for from now on.
    pub fn expect(&self) -> Result<String> {
        let mut bytes = [0u8; 24];
        getrandom::fill(&mut bytes)
            .map_err(|e| Error::Internal(format!("no randomness from the system: {e}")))?;
        let state = hex::encode(bytes);
        self.pruned().insert(state.clone(), (std::time::Instant::now(), None));
        Ok(state)
    }

    /// Takes what a service sent back; false when the state is not one being waited for.
    pub fn arrive(&self, state: &str, callback: Callback) -> bool {
        match self.pruned().get_mut(state) {
            Some((_, slot @ None)) => {
                *slot = Some(callback);
                true
            }
            _ => false,
        }
    }

    /// What came back for a state, once it came; it is then forgotten.
    pub fn take(&self, state: &str) -> Option<Callback> {
        let mut waiting = self.pruned();
        if waiting.get(state).is_some_and(|(_, c)| c.is_some()) {
            return waiting.remove(state).and_then(|(_, c)| c);
        }
        None
    }

    /// Whether a state is still being waited for.
    pub fn waiting(&self, state: &str) -> bool {
        self.pruned().contains_key(state)
    }
}

impl Context {
    pub fn gateway(&self) -> Result<&Arc<Gateway>> {
        self.gateway.as_ref().ok_or_else(|| Error::Internal("the metadata gateway is not running".into()))
    }

    /// A client for an address that a person typed in. Safe mode sends nothing to a host it was
    /// not told of; with this one what is at the address is read there too, and that is all.
    pub fn typed(&self, url: &str) -> Result<HttpClient> {
        let allow = ReadAllowlist::builder("list").get("list", ".*").build();
        let register = |http: &HttpClient, address: &str| {
            http.for_service("import list", address, allow.clone()).map_err(|e| self.failed(&host_of(url), e))
        };
        let http = register(&self.http, url)?;
        // The address can lead on to another place on its host. It is registered by itself all
        // the same: so its own path is taken as it was typed, where others have to be plain.
        match url::Url::parse(url).and_then(|address| address.join("/")) {
            Ok(host) if self.safe_mode => register(&http, host.as_str()),
            _ => Ok(http),
        }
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
        self.post_json_with(&self.http, url, headers, body).await
    }

    /// As [`Context::post_json`], through another client (one registered for a service).
    pub async fn post_json_with(
        &self,
        http: &HttpClient,
        url: &str,
        headers: &[(&str, &str)],
        body: &Value,
    ) -> Result<(StatusCode, Value)> {
        let (status, retry, text) = self.send(http, Request::post(url), url, headers, Some(body)).await?;
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::RateLimited { retry_after: retry });
        }
        let value = serde_json::from_str(&text).unwrap_or(Value::Null);
        Ok((status, value))
    }

    /// A POST of a form, answered with the status and the body parsed, whatever the status
    /// (OAuth token endpoints take forms).
    pub async fn post_form(
        &self,
        url: &str,
        headers: &[(&str, &str)],
        form: &[(&str, &str)],
    ) -> Result<(StatusCode, Value)> {
        let what = host_of(url);
        let request = Request::post(url).and_then(|r| r.form(form));
        let request = request.map_err(|e| self.failed(&what, e))?;
        let (status, retry, text) = self.send_request(&self.http, request, url, headers, None).await?;
        if status == StatusCode::TOO_MANY_REQUESTS {
            return Err(Error::RateLimited { retry_after: retry });
        }
        Ok((status, serde_json::from_str(&text).unwrap_or(Value::Null)))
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
        let request = request.map_err(|e| self.failed(&what, e))?;
        self.send_request(http, request, url, headers, json).await
    }

    async fn send_request(
        &self,
        http: &HttpClient,
        request: Request,
        url: &str,
        headers: &[(&str, &str)],
        json: Option<&Value>,
    ) -> Result<(StatusCode, Duration, String)> {
        let what = host_of(url);
        let mut request = request.timeout(REQUEST_TIMEOUT);
        for (name, value) in headers {
            request = request.header(name, value).map_err(|e| self.failed(&what, e))?;
        }
        if let Some(body) = json {
            request = request.json(body).map_err(|e| self.failed(&what, e))?;
        }
        let mut response = http.execute(request).await.map_err(|e| self.failed(&what, e))?;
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
                Err(error) => return Err(self.failed(&what, error)),
            }
        }
        let body = String::from_utf8(bytes)
            .unwrap_or_else(|error| String::from_utf8_lossy(error.as_bytes()).into_owned());
        Ok((status, retry, body))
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
    let sample: String = match repeats_address(url, body) {
        true => String::new(),
        false => body.chars().filter(|c| !c.is_control()).take(160).collect(),
    };
    Err(Error::fetch(format!(
        "{host} answered with an unexpected status {status}{}",
        if sample.is_empty() { String::new() } else { format!(": {sample}") }
    )))
}

/// Whether an answer names something of the path or the query it was asked for, as many "not
/// found" pages do: either can hold a key. Compared by runs of letters and digits, which look
/// the same however the page writes the address.
fn repeats_address(url: &str, body: &str) -> bool {
    let Ok(address) = url::Url::parse(url) else { return true };
    let said = body.to_ascii_lowercase();
    url::form_urlencoded::parse(address.path().as_bytes())
        .flat_map(|(name, value)| [name, value])
        .chain(address.query_pairs().map(|(_, value)| value))
        .any(|part| {
            part.split(|c: char| !c.is_ascii_alphanumeric())
                .any(|run| run.len() >= 6 && said.contains(&run.to_ascii_lowercase()))
        })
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
    /// Nothing changed at the service since the last time: the titles stored for the list
    /// are still right.
    pub unchanged: bool,
    /// Why the titles read are not all the list holds, when they are not.
    pub incomplete: Option<String>,
}

impl Fetched {
    pub fn of(items: Vec<ListItem>) -> Self {
        Self { items, ..Self::default() }
    }

    /// As [`Fetched::of`], of a list that comes in pages, with whether there were more pages
    /// than are read.
    pub fn paged(items: Vec<ListItem>, more: bool) -> Self {
        let incomplete = more.then(|| format!("it is longer than the {} titles that were read", items.len()));
        Self { items, incomplete, ..Self::default() }
    }

    /// As [`Fetched::of`], of a list with `unusable` entries that lack the `id` its titles are
    /// known by.
    pub fn without(items: Vec<ListItem>, unusable: usize, id: &str) -> Self {
        let incomplete = match unusable {
            0 => None,
            1 => Some(format!("one of its entries has no {id}")),
            many => Some(format!("{many} of its entries have no {id}")),
        };
        Self { items, incomplete, ..Self::default() }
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
        radarr::LIDARR,
        lastfm::USER,
        lastfm::TAG,
        spotify::PLAYLIST,
        spotify::FOLLOWED_ARTISTS,
        spotify::SAVED_ALBUMS,
        musicbrainz::SERIES,
        headphones::HEADPHONES,
    ];
    ALL
}

pub fn find(id: &str) -> Option<Implementation> {
    all().iter().find(|i| i.id == id).copied()
}
