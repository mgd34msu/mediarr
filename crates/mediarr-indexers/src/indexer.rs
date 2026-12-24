//! What every indexer implements, and the search loop they share: pages and tiers of
//! requests, logging in when the site asks for it, retries, and cleaning up what came back.

use std::collections::HashSet;
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_http::Url;

use crate::cardigann::template::Variables;
use crate::categories::{self, CategoryMap};
use crate::http::{HttpError, HttpRequest, HttpResponse, IndexerHttp};
use crate::model::{Capabilities, IndexerFlag, Privacy, Protocol, Release};
use crate::search::SearchQuery;

/// A request for one page of results.
#[derive(Debug, Clone)]
pub struct IndexerRequest {
    pub http: HttpRequest,
    /// The template variables a Cardigann request was made with; its parser reads them.
    pub variables: Option<Variables>,
    /// Which of a Cardigann definition's search paths made the request.
    pub path_index: Option<usize>,
}

impl IndexerRequest {
    pub fn new(http: HttpRequest) -> Self {
        Self { http, variables: None, path_index: None }
    }
}

/// Requests for a search: tiers, each a list of paged requests. A tier is only asked when the
/// ones before it found nothing.
pub type RequestTiers = Vec<Vec<Vec<IndexerRequest>>>;

/// Why an indexer could not answer.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum IndexerError {
    #[error(transparent)]
    Http(#[from] HttpError),
    #[error("the indexer answered with status {status}: {message}")]
    Status { status: u16, message: String },
    #[error("the indexer limits requests; try again in {} minutes", retry_after.as_secs().div_ceil(60))]
    TooManyRequests { retry_after: Duration },
    #[error("the indexer's request limit is reached: {0}")]
    RequestLimit(String),
    #[error("the indexer refused the credentials: {0}")]
    Auth(String),
    #[error(
        "the site is behind a Cloudflare or DDoS-Guard challenge; an indexer proxy such as FlareSolverr is needed"
    )]
    Cloudflare,
    #[error("the indexer's answer could not be read: {0}")]
    Parse(String),
    #[error("{0}")]
    Config(String),
    #[error("not supported: {0}")]
    Unsupported(String),
    #[error("the release no longer exists on the indexer")]
    ReleaseUnavailable,
    #[error("download failed: {0}")]
    Download(String),
}

impl IndexerError {
    pub fn parse(e: impl std::fmt::Display) -> Self {
        IndexerError::Parse(e.to_string())
    }
}

/// How an indexer presents itself.
#[derive(Debug, Clone, PartialEq)]
pub struct IndexerInfo {
    pub name: String,
    pub description: String,
    pub language: String,
    pub protocol: Protocol,
    pub privacy: Privacy,
    pub links: Vec<String>,
    pub legacy_links: Vec<String>,
    pub capabilities: Capabilities,
    pub categories: CategoryMap,
    pub supports_rss: bool,
    pub supports_search: bool,
    pub supports_pagination: bool,
    pub supports_redirect: bool,
}

/// What an indexer needs while it works: the HTTP client, the time, and cookies it keeps.
#[derive(Debug, Clone)]
pub struct Session {
    pub http: IndexerHttp,
    pub now: DateTime<Utc>,
    /// Cookies stored for the indexer since its last login.
    pub cookies: Option<String>,
    /// Requests that are not answered within this time fail.
    pub timeout: Duration,
}

/// What a login or a changed session leaves for the indexer's record.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SessionUpdate {
    /// New cookies to keep, or `Some(None)` to forget them.
    pub cookies: Option<Option<String>>,
}

#[async_trait]
pub trait Indexer: Send + Sync + 'static {
    fn info(&self) -> &IndexerInfo;

    /// What the indexer can search for at the moment. An indexer that reports it itself says
    /// it once [`Self::prepare`] has asked.
    fn capabilities(&self) -> Capabilities {
        self.info().capabilities.clone()
    }

    /// The indexer as `Any`, to reach what only one implementation has.
    fn as_any(&self) -> &dyn std::any::Any;

    /// The shortest time between two requests to the site.
    fn rate_limit(&self) -> Duration {
        Duration::from_secs(2)
    }

    /// Results per page; 0 for an indexer that does not page.
    fn page_size(&self) -> usize {
        0
    }

    /// Loads what the indexer needs before it can make requests (its capabilities).
    async fn prepare(&self, _session: &Session) -> Result<(), IndexerError> {
        Ok(())
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError>;

    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError>;

    /// Completes the releases parsed from one page with what needs more requests (pages of a
    /// show, details pages). Called after `parse`, with the session the search runs in.
    async fn complete(
        &self,
        _session: &Session,
        _request: &IndexerRequest,
        releases: Vec<Release>,
    ) -> Result<Vec<Release>, IndexerError> {
        Ok(releases)
    }

    /// Cookies the indexer sends of its own accord (from its settings).
    fn cookies(&self) -> Option<String> {
        None
    }

    /// Puts the indexer's current credentials (a token it got by logging in) on a request. It
    /// is called before each request of a search is sent, and again before the request is sent
    /// a second time after a login, so a renewed token is the one used.
    fn authorize(&self, _request: &mut HttpRequest) {}

    fn login_needed(&self, response: &HttpResponse) -> bool {
        response.status == 401
    }

    async fn login(&self, _session: &Session) -> Result<SessionUpdate, IndexerError> {
        Ok(SessionUpdate::default())
    }

    /// Looks at an answer for a session the site renewed on its own. Returns the cookies to
    /// store for the next start, when there are any.
    fn renewed_session(&self, _response: &HttpResponse) -> Option<String> {
        None
    }

    /// A server error status that this indexer reads itself, such as a limit the site reports
    /// with 503.
    fn claims_status(&self, _status: u16) -> bool {
        false
    }

    /// The request that fetches a release's file.
    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut req = HttpRequest::get(link.as_str());
        req.cookies = self.cookies().or_else(|| session.cookies.clone());
        self.authorize(&mut req);
        Ok(req)
    }

    /// Sends the request for a release's file. An indexer that has to see the answer to know what
    /// to ask next does that here.
    async fn send_download(
        &self,
        session: &Session,
        request: &HttpRequest,
    ) -> Result<HttpResponse, IndexerError> {
        Ok(session.http.send(request).await?)
    }

    /// Checks a downloaded file.
    fn validate_download(&self, _data: &[u8]) -> Result<(), IndexerError> {
        Ok(())
    }

    /// Final touches on the releases of a search.
    fn cleanup(&self, releases: Vec<Release>, _query: &SearchQuery) -> Vec<Release> {
        cleanup(self.info().protocol, releases)
    }
}

/// Fills in guids and flags and drops duplicates, as every indexer does.
pub fn cleanup(protocol: Protocol, releases: Vec<Release>) -> Vec<Release> {
    let mut out: Vec<Release> = Vec::with_capacity(releases.len());
    let mut seen: Vec<Option<String>> = Vec::new();
    for mut r in releases {
        if r.guid.as_deref().is_none_or(|g| g.trim().is_empty()) {
            r.guid = r
                .download_url
                .clone()
                .filter(|s| !s.trim().is_empty())
                .or_else(|| {
                    r.magnet_url.clone().filter(|s| !s.trim().is_empty() && protocol == Protocol::Torrent)
                })
                .or_else(|| r.info_url.clone().filter(|s| !s.trim().is_empty()));
        }
        if protocol == Protocol::Torrent {
            match r.download_volume_factor {
                Some(0.0) => r.add_flag(IndexerFlag::FreeLeech),
                Some(0.5) => r.add_flag(IndexerFlag::HalfLeech),
                _ => {}
            }
            match r.upload_volume_factor {
                Some(0.0) => r.add_flag(IndexerFlag::NeutralLeech),
                Some(2.0) => r.add_flag(IndexerFlag::DoubleUpload),
                _ => {}
            }
            if r.scene == Some(true) {
                r.add_flag(IndexerFlag::Scene);
            }
        }
        if seen.contains(&r.guid) {
            continue;
        }
        seen.push(r.guid.clone());
        out.push(r);
    }
    out
}

/// Keeps releases whose title or description has the words searched for (two of them when
/// more than one was asked for), for sites that ignore part of a query.
pub fn filter_by_query(releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
    if query.is_rss() || query.is_id_search() {
        return releases;
    }
    let common = ["and", "the", "an", "of"];
    let terms: Vec<String> = query
        .term()
        .split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .filter(|t| t.chars().count() > 1 && !common.iter().any(|w| w.eq_ignore_ascii_case(t)))
        .map(str::to_lowercase)
        .collect();
    releases
        .into_iter()
        .filter(|r| {
            let title = r.title.as_deref().unwrap_or("").to_lowercase();
            let description = r.description.as_deref().unwrap_or("").to_lowercase();
            let matches = terms
                .iter()
                .filter(|t| {
                    (!title.trim().is_empty() && title.contains(t.as_str()))
                        || (!description.trim().is_empty() && description.contains(t.as_str()))
                })
                .count();
            if terms.len() > 1 { matches > 1 } else { matches > 0 }
        })
        .collect()
}

/// Whether a release is complete enough to offer: a title always; size and categories unless a
/// person searched.
pub fn is_valid_release(release: &Release, interactive: bool) -> bool {
    if release.title.as_deref().is_none_or(|t| t.trim().is_empty()) {
        return false;
    }
    interactive || (release.size.is_some() && !release.categories.is_empty())
}

/// One request of a search and how it went.
#[derive(Debug, Clone, PartialEq)]
pub struct QueryRecord {
    pub url: String,
    pub status: Option<u16>,
    pub elapsed: Duration,
    pub releases: usize,
}

/// The outcome of a search on one indexer.
#[derive(Debug, Clone, Default)]
pub struct FetchResult {
    pub releases: Vec<Release>,
    pub queries: Vec<QueryRecord>,
    pub error: Option<IndexerError>,
    pub session: SessionUpdate,
    /// Why the indexer was not asked, when nothing was sent to it.
    pub skipped: Option<String>,
    /// How far a check for new releases got.
    pub feed: Option<FeedProgress>,
}

/// A place in an indexer's list of new releases: the newest one a check saw.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedPosition {
    pub published_at: DateTime<Utc>,
    pub guid: Option<String>,
}

/// How far a check for new releases got.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedProgress {
    /// Where the next check has to read back to.
    pub newest: FeedPosition,
    /// The time between the last check's newest release and this one's oldest, when releases of
    /// that time were not read.
    pub missed: Option<(DateTime<Utc>, DateTime<Utc>)>,
}

/// The reason for leaving out an indexer that cannot answer a search.
pub const UNSUPPORTED_SEARCH: &str = "it cannot search by what was asked for";
/// The reason for leaving out an indexer that has one page of results, when another is wanted.
pub const NO_MORE_PAGES: &str = "it has no further pages";
/// The reason for leaving out an indexer that has none of the categories searched in.
pub const NO_SUCH_CATEGORY: &str = "it has none of the categories searched in";

impl FetchResult {
    fn skipped(why: &str) -> Self {
        Self { skipped: Some(why.into()), ..Self::default() }
    }
}

/// Sends a request, retrying twice on server errors and timeouts, as the indexers do.
pub async fn send_with_retry(
    indexer: &dyn Indexer,
    session: &Session,
    req: &HttpRequest,
) -> Result<HttpResponse, IndexerError> {
    let mut delay = indexer.rate_limit().max(Duration::from_millis(500));
    let mut attempt = 0;
    loop {
        let outcome = session.http.send(req).await;
        let retry = match &outcome {
            Ok(r) => !indexer.claims_status(r.status) && (r.is_server_error() || r.status == 408),
            Err(HttpError::Timeout(_)) => true,
            Err(_) => false,
        };
        if !retry || attempt >= 2 {
            return outcome.map_err(IndexerError::from);
        }
        attempt += 1;
        // Not the address: keys are in its query, and some sites put them into its path.
        let site = Url::parse(&req.url).ok().map(|u| u.origin().ascii_serialization()).unwrap_or_default();
        tracing::warn!(kind = %indexer.info().name, %site, attempt, "indexer request failed; retrying");
        tokio::time::sleep(delay).await;
        delay *= 2;
    }
}

fn retry_after(response: &HttpResponse) -> Duration {
    response
        .header("retry-after")
        .and_then(|v| v.trim().parse::<u64>().ok())
        .map(Duration::from_secs)
        .unwrap_or(Duration::from_secs(3600))
}

/// Fetches one page: logs in when the site asks for it, and turns error answers into errors.
pub async fn fetch_response(
    indexer: &dyn Indexer,
    session: &mut Session,
    update: &mut SessionUpdate,
    request: &IndexerRequest,
) -> Result<HttpResponse, IndexerError> {
    let mut http = request.http.clone();
    http.rate_limit = http.rate_limit.max(indexer.rate_limit());
    if http.timeout.is_none() {
        http.timeout = Some(session.timeout);
    }
    if http.cookies.is_none() {
        http.cookies = indexer.cookies().or_else(|| session.cookies.clone());
    }
    indexer.authorize(&mut http);
    let mut response = send_with_retry(indexer, session, &http).await?;
    if indexer.login_needed(&response) {
        let login = indexer.login(session).await?;
        if let Some(cookies) = &login.cookies {
            session.cookies = cookies.clone();
            update.cookies = Some(cookies.clone());
        }
        let mut again = request.http.clone();
        again.rate_limit = again.rate_limit.max(indexer.rate_limit());
        again.timeout = again.timeout.or(Some(session.timeout));
        again.cookies = indexer.cookies().or_else(|| session.cookies.clone());
        indexer.authorize(&mut again);
        response = session.http.send(&again).await?;
    }
    if let Some(cookies) = indexer.renewed_session(&response)
        && session.cookies.as_deref() != Some(cookies.as_str())
    {
        session.cookies = Some(cookies.clone());
        update.cookies = Some(Some(cookies));
    }
    if tracing::enabled!(target: "mediarr_indexers::response", tracing::Level::DEBUG) {
        let body: &[u8] = &response.body;
        let shown = String::from_utf8_lossy(&body[..body.len().min(RESPONSE_LOG_BYTES)]);
        tracing::debug!(
            target: "mediarr_indexers::response",
            indexer = %indexer.info().name,
            status = response.status,
            "{}: {}",
            redacted_url(&response.url),
            shown
        );
    }
    if response.is_cloudflare_challenge() {
        return Err(IndexerError::Cloudflare);
    }
    if response.status == 429 {
        return Err(IndexerError::TooManyRequests { retry_after: retry_after(&response) });
    }
    if response.is_server_error() && !indexer.claims_status(response.status) {
        return Err(IndexerError::Status {
            status: response.status,
            message: "the indexer's server failed".into(),
        });
    }
    Ok(response)
}

/// The most of a response written to the log when indexer responses are logged.
const RESPONSE_LOG_BYTES: usize = 64 * 1024;

/// A request's address without the values of its query, which may hold keys.
fn redacted_url(url: &url::Url) -> String {
    let mut shown = url.clone();
    let names: Vec<String> = shown.query_pairs().map(|(k, _)| k.into_owned()).collect();
    if !names.is_empty() {
        shown.set_query(Some(&names.iter().map(|k| format!("{k}=…")).collect::<Vec<_>>().join("&")));
    }
    let _ = shown.set_password(None);
    shown.to_string()
}

/// What the library adds to a search of its own.
#[derive(Debug, Clone, Default)]
pub struct LibrarySearch {
    /// The categories the media type is searched in. An indexer that turns out to have none of
    /// them is not asked.
    pub categories: Vec<u32>,
    /// Where the last check for new releases ended.
    pub position: Option<FeedPosition>,
    /// How many requests the indexer's query limit still allows, when it has one.
    pub requests_left: Option<u64>,
}

/// The most pages one check for new releases reads.
const FEED_PAGES: u32 = 30;
/// A check for new releases that has this many of them stops at those of the day before.
const FEED_RELEASES: usize = 1000;

/// Runs a search on one indexer as it is asked for, or not at all when it asks by something the
/// indexer does not know.
pub async fn fetch(indexer: &dyn Indexer, session: &mut Session, query: &SearchQuery) -> FetchResult {
    let mut result = FetchResult::default();
    search_as_asked(indexer, session, query, &mut result).await;
    result
}

/// [`fetch`], or for the library a search with what the indexer can be asked by, one way after
/// the other until one finds something. It is given up after `limit`; what was sent to the
/// indexer by then is still in the result.
pub async fn fetch_within(
    indexer: &dyn Indexer,
    session: &mut Session,
    query: &SearchQuery,
    library: Option<&LibrarySearch>,
    limit: Duration,
) -> FetchResult {
    let mut result = FetchResult::default();
    let search = async {
        match library {
            Some(library) => search_library(indexer, session, query, library, &mut result).await,
            None => search_as_asked(indexer, session, query, &mut result).await,
        }
    };
    let finished = tokio::time::timeout(limit, search).await.is_ok();
    if !finished {
        result.error = Some(IndexerError::Http(HttpError::Timeout("the search took too long".into())));
        result.skipped = None;
    }
    result
}

/// Whether the site is asked something else by one search than by the other.
fn differ(indexer: &dyn Indexer, one: &SearchQuery, other: &SearchQuery) -> bool {
    let sent = |query: &SearchQuery| -> Option<Vec<HttpRequest>> {
        let tiers = indexer.requests(query).ok()?;
        Some(tiers.into_iter().flatten().flatten().map(|request| request.http).collect())
    };
    // What cannot be made into requests is asked, for the error that says why.
    let (Some(one), Some(other)) = (sent(one), sent(other)) else { return true };
    one != other
}

/// Whether a search by id, or by artist and album, reaches the site with these in it. Some
/// definitions list an id that they send only with a certain setting, or never; without it the
/// site answers with its newest releases, whatever their title.
fn sends_title(indexer: &dyn Indexer, query: &SearchQuery) -> bool {
    differ(indexer, query, &query.for_another_title())
}

async fn search_as_asked(
    indexer: &dyn Indexer,
    session: &mut Session,
    query: &SearchQuery,
    result: &mut FetchResult,
) {
    if !ready(indexer, session, query, result).await {
        return;
    }
    let by_id_alone = query.is_id_search() && query.term().trim().is_empty();
    if !query.supported_by(&indexer.capabilities()) || (by_id_alone && !sends_title(indexer, query)) {
        *result = FetchResult::skipped(UNSUPPORTED_SEARCH);
        return;
    }
    result.releases = ask(indexer, session, query, result).await;
    // Newznab clients ask for a year of a daily series and for a season that has the year as its
    // number in the same way. Only the season is named `S2024`, so that is looked for first.
    if query.season_is_year() && !query.daily && result.releases.is_empty() && result.error.is_none() {
        let daily = SearchQuery { daily: true, ..query.clone() };
        if differ(indexer, query, &daily) {
            result.releases = ask(indexer, session, &daily, result).await;
        }
    }
    result.skipped = not_asked(result);
}

async fn search_library(
    indexer: &dyn Indexer,
    session: &mut Session,
    query: &SearchQuery,
    search: &LibrarySearch,
    result: &mut FetchResult,
) {
    let started = std::time::Instant::now();
    if !ready(indexer, session, query, result).await {
        return;
    }
    let capabilities = indexer.capabilities();
    if !capabilities.categories.is_empty() && !categories::serve(&capabilities.categories, &search.categories)
    {
        *result = FetchResult::skipped(NO_SUCH_CATEGORY);
        return;
    }
    if query.is_rss() {
        // The search as a whole is given up at the timeout, with everything read by then.
        let until = started + session.timeout * 9 / 10;
        read_feed(indexer, session, query, search, until, result).await;
    } else {
        for query in query.for_indexer(&capabilities, |one, other| differ(indexer, one, other)) {
            result.releases = ask(indexer, session, &query, result).await;
            if !result.releases.is_empty() || result.error.is_some() {
                break;
            }
        }
    }
    result.skipped = not_asked(result);
}

/// Reads the newest releases of an indexer, page by page back to where the last check ended.
/// The first check of an indexer reads one page. No further page is read that would go over
/// the indexer's query limit.
async fn read_feed(
    indexer: &dyn Indexer,
    session: &mut Session,
    query: &SearchQuery,
    search: &LibrarySearch,
    until: std::time::Instant,
    result: &mut FetchResult,
) {
    let last = search.position.as_ref();
    let page_size =
        if indexer.info().supports_pagination { indexer.page_size().try_into().unwrap_or(0) } else { 0u32 };
    let mut seen: HashSet<Option<String>> = HashSet::new();
    let mut complete = last.is_none();
    for page in 0..FEED_PAGES {
        let mut query = query.clone();
        if page_size > 0 {
            query.limit = Some(page_size);
            query.offset = Some(page * page_size);
        }
        let asked_before = result.queries.len();
        let found = if page == 0 {
            let found = ask(indexer, session, &query, result).await;
            if result.error.is_some() {
                result.releases = found;
                return;
            }
            found
        } else {
            // What the first pages brought is used even when a later one cannot be read. Only a
            // limit the site sets counts against the indexer then.
            let left = until.saturating_duration_since(std::time::Instant::now());
            let Ok(found) = tokio::time::timeout(left, ask(indexer, session, &query, result)).await else {
                break;
            };
            if let Some(error) = result.error.take_if(|e| {
                !matches!(e, IndexerError::TooManyRequests { .. } | IndexerError::RequestLimit(_))
            }) {
                tracing::debug!(indexer = %indexer.info().name, page = page + 1, %error, "a further page of new releases could not be read");
                break;
            }
            found
        };
        let listed: usize = result.queries[asked_before..].iter().map(|q| q.releases).sum();
        let oldest = found.iter().filter_map(|r| r.publish_date).min();
        complete |= last.is_some_and(|last| {
            oldest.is_some_and(|o| o < last.published_at)
                || last.guid.is_some() && found.iter().any(|r| r.guid == last.guid)
        });
        let known = result.releases.len();
        result.releases.extend(found.into_iter().filter(|r| seen.insert(r.guid.clone())));
        // Some sites answer every page with the first one.
        let nothing_new = result.releases.len() == known;
        let last_page = page_size == 0 || listed < page_size as usize || nothing_new;
        let enough = result.releases.len() >= FEED_RELEASES
            && oldest.is_some_and(|o| o < session.now - chrono::Duration::hours(24));
        // The next page takes as many requests as this one did; an indexer can need several.
        let sent = result.queries.len();
        let with_next = sent + (sent - asked_before);
        let used_up = search.requests_left.is_some_and(|left| with_next as u64 > left);
        if complete || last_page || enough || used_up || result.error.is_some() {
            break;
        }
    }
    // From the end: of several with one date, `max_by_key` then takes the one listed first, which
    // the next check meets first.
    let dated = || result.releases.iter().rev().filter_map(|r| Some((r.publish_date?, r)));
    // A date in the future is a mistake of the site; reading back to it would find nothing new.
    let newest = dated()
        .filter(|(date, _)| *date <= session.now)
        .max_by_key(|(date, _)| *date)
        .or_else(|| dated().max_by_key(|(date, _)| *date));
    result.feed = newest.map(|(date, release)| FeedProgress {
        newest: FeedPosition { published_at: date.min(session.now), guid: release.guid.clone() },
        missed: last
            .filter(|_| !complete)
            .zip(dated().map(|(date, _)| date).min())
            .map(|(last, oldest)| (last.published_at, oldest))
            .filter(|(from, to)| to > from),
    });
}

/// Whether the indexer can be asked now. When it cannot, the result says why.
async fn ready(
    indexer: &dyn Indexer,
    session: &Session,
    query: &SearchQuery,
    result: &mut FetchResult,
) -> bool {
    let info = indexer.info();
    if !info.supports_search && !info.supports_rss {
        *result = FetchResult::skipped(UNSUPPORTED_SEARCH);
        return false;
    }
    if !info.supports_pagination && query.offset.is_some_and(|o| o > 0) {
        *result = FetchResult::skipped(NO_MORE_PAGES);
        return false;
    }
    if let Err(e) = indexer.prepare(session).await {
        result.error = Some(e);
        return false;
    }
    // What an indexer that reports its categories has is known only now.
    let has = indexer.capabilities().categories;
    if !query.categories.is_empty() && !has.is_empty() && !categories::serve(&has, &query.categories) {
        *result = FetchResult::skipped(NO_SUCH_CATEGORY);
        return false;
    }
    true
}

/// The reason to give when a search ended without a request.
fn not_asked(result: &FetchResult) -> Option<String> {
    (result.queries.is_empty() && result.error.is_none()).then(|| UNSUPPORTED_SEARCH.into())
}

/// Sends the requests of one search, page by page and tier by tier.
async fn ask(
    indexer: &dyn Indexer,
    session: &mut Session,
    query: &SearchQuery,
    result: &mut FetchResult,
) -> Vec<Release> {
    let tiers = match indexer.requests(query) {
        Ok(t) => t,
        Err(e) => {
            result.error = Some(e);
            return Vec::new();
        }
    };
    let mut releases: Vec<Release> = Vec::new();
    'tiers: for tier in &tiers {
        for pageable in tier {
            let mut paged: Vec<Release> = Vec::new();
            let mut page_size = indexer.page_size();
            for request in pageable {
                let started = std::time::Instant::now();
                // Recorded before it is sent: a search that is given up has still sent it.
                let sent = result.queries.len();
                result.queries.push(QueryRecord {
                    url: request.http.url.clone(),
                    status: None,
                    elapsed: Duration::ZERO,
                    releases: 0,
                });
                let response = match fetch_response(indexer, session, &mut result.session, request).await {
                    Ok(r) => r,
                    Err(e) => {
                        result.queries[sent].elapsed = started.elapsed();
                        result.error = Some(e);
                        break 'tiers;
                    }
                };
                result.queries[sent].status = Some(response.status);
                result.queries[sent].elapsed = response.elapsed;
                let parsed = match indexer.parse(request, &response, session.now) {
                    Ok(p) => indexer.complete(session, request, p).await,
                    Err(e) => Err(e),
                };
                let page = match parsed {
                    Ok(p) => p,
                    Err(e) => {
                        result.error = Some(e);
                        break 'tiers;
                    }
                };
                result.queries[sent].releases = page.len();
                if page_size == 1 {
                    page_size = page.len();
                }
                let full = page_size != 0 && page.len() >= page_size;
                paged.extend(page);
                if !full {
                    break;
                }
            }
            releases.extend(paged.into_iter().filter(|r| is_valid_release(r, query.interactive)));
        }
        if !releases.is_empty() {
            break;
        }
    }
    indexer.cleanup(releases, query)
}
