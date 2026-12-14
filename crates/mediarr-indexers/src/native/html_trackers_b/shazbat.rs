//! Shazbat: a private tracker of curated TV. A search finds shows; the torrents of the first
//! few are read from their show pages, fetched while the search answer is read.

use std::future::Future;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::json;

use super::common::{self, Credentials, CookieJar, Meta, Page, Params, cat, escape_data_string};
use crate::categories::{Category, CategoryMap};
use crate::dates;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate};
use crate::model::{Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

static EPISODE_MARK: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(?i)\b[S|E]\d+\b").unwrap_or_else(|e| panic!("{e}")));
static TRAILING_DATE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"(.+)\b\d{4}(\.\d{2}\.\d{2})?\b").unwrap_or_else(|e| panic!("{e}")));
static PUNCTUATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[\.\s\(\)\[\]]+").unwrap_or_else(|e| panic!("{e}")));
static TORRENT_INFO: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\((?<size>\d+)\)\s*:(?<seeders>\d+) / :(?<leechers>\d+)$").unwrap_or_else(|e| panic!("{e}"))
});

const RATE_LIMIT: Duration = Duration::from_millis(5100);
const DEFAULT_SHOW_PAGES: i64 = 2;
const HD_RESOLUTIONS: [&str; 3] = ["1080p", "1080i", "720p"];
const GLOBAL_FREELEECH: &str = "span:contains(\"Freeleech until:\"):has(span.datetime)";

const META: Meta = Meta {
    name: "Shazbat",
    description: "Shazbat is a PRIVATE Torrent Tracker with highly curated TV content",
    language: "en-US",
    links: &["https://www.shazbat.tube/"],
    legacy_links: &["https://www.shazbat.tv/"],
    pagination: false,
};

const PARAMS: Params = Params { tv: &[P::Q, P::Season, P::Ep], movie: &[], music: &[], book: &[] };

fn categories() -> CategoryMap {
    common::category_map(&[("1", cat::TV, None), ("2", cat::TV_SD, None), ("3", cat::TV_HD, None), ("4", cat::TV_UHD, None)])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

fn fields() -> Vec<SchemaField> {
    let mut out = common::user_pass_fields();
    out.push(
        SchemaField::new("showPagesFetchLimit", "Show Pages Fetch Limit", "number", json!(null))
            .help("The number of show pages should Mediarr fetch when searching. Default: 2."),
    );
    out
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    let mut out = common::validate_user_pass(settings);
    if let Some(limit) = settings.int("showPagesFetchLimit") {
        if limit <= 0 {
            out.push(("showPagesFetchLimit".into(), "Should be greater than zero".into()));
        }
        if limit > 5 {
            out.push(("showPagesFetchLimit".into(), "Should be less than or equal to 5".into()));
        }
    }
    out
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "Shazbat",
        info,
        fields,
        validate,
        build: |settings| Ok(Arc::new(Shazbat::new(&settings))),
    }
}

/// The Shazbat indexer.
pub struct Shazbat {
    base_url: String,
    credentials: Credentials,
    show_pages_fetch_limit: Option<i64>,
    info: IndexerInfo,
    /// The session of the current search, for the show pages fetched while it is read.
    session: Mutex<Option<Session>>,
}

impl std::fmt::Debug for Shazbat {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Shazbat").field("base_url", &self.base_url).field("credentials", &self.credentials).finish_non_exhaustive()
    }
}

/// Whether an answer is, or sends to, the login page.
fn is_login_page(response: &HttpResponse, text: &str) -> bool {
    (response.redirected() && response.url.as_str().to_lowercase().contains("login")) || text.to_lowercase().contains("sign in now")
}

/// The search term as the site matches shows: no episode marks, years or dates, punctuation.
fn fix_search_term(term: &str) -> String {
    let term = EPISODE_MARK.replace_all(term, "");
    let term = TRAILING_DATE.replace_all(&term, "${1}");
    let term = PUNCTUATION.replace_all(&term, " ");
    term.to_lowercase().trim().to_string()
}

fn release_categories(title: &str) -> Vec<Category> {
    let quality = if HD_RESOLUTIONS.iter().any(|r| title.contains(r)) {
        cat::TV_HD
    } else if title.contains("2160p") {
        cat::TV_UHD
    } else {
        cat::TV_SD
    };
    vec![common::standard(cat::TV), common::standard(quality)]
}

/// Runs a request's future to its end from the reading of an answer, which is not async.
fn block_on<F>(future: F) -> Result<F::Output, IndexerError>
where
    F: Future + Send,
    F::Output: Send,
{
    use tokio::runtime::{Handle, RuntimeFlavor};
    if let Ok(handle) = Handle::try_current()
        && handle.runtime_flavor() == RuntimeFlavor::MultiThread
    {
        return Ok(tokio::task::block_in_place(|| handle.block_on(future)));
    }
    // A single-threaded runtime cannot be blocked from inside; a runtime of its own on another
    // thread runs the request.
    std::thread::scope(|scope| {
        scope
            .spawn(|| {
                tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()
                    .map(|rt| rt.block_on(future))
                    .map_err(|e| IndexerError::Config(format!("the show pages could not be fetched: {e}")))
            })
            .join()
            .map_err(|_| IndexerError::Config("the show pages could not be fetched".into()))?
    })
}

fn retry_after(response: &HttpResponse) -> Duration {
    response.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()).map_or(Duration::from_secs(3600), Duration::from_secs)
}

impl Shazbat {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            show_pages_fetch_limit: settings.int("showPagesFetchLimit"),
            info: info(),
            session: Mutex::new(None),
        }
    }

    fn request(&self, term: &str) -> IndexerRequest {
        let term = fix_search_term(term);
        let mut req = if term.is_empty() {
            common::html_get(format!("{}torrents", self.base_url))
        } else {
            common::html_get(format!("{}search?search={}&portlet=true", self.base_url, escape_data_string(&term))).header("X-Requested-With", "XMLHttpRequest")
        };
        req.set_header("Referer", &self.base_url);
        IndexerRequest::new(req)
    }

    fn results(&self, text: &str, global_freeleech: bool, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        let page = Page::parse(text);
        let global_freeleech = global_freeleech || page.find(page.root(), GLOBAL_FREELEECH)?.is_some();
        // Rows without a time follow the one before them, a minute older.
        let mut publish_date = now;
        let mut out = Vec::new();
        for row in page.find_all(page.root(), "#torrent-table tr.eprow, table tr.eprow")? {
            let download_url = format!("{}{}", self.base_url, page.attr_of(row, "td:nth-of-type(5) a[href^=\"load_torrent?\"]", "href")?.unwrap_or_default());
            let info_url = format!("{}{}", self.base_url, page.attr_of(row, "td:nth-of-type(5) [href^=\"torrent_info?\"]", "href")?.unwrap_or_default());
            let title = page.find(row, "td:nth-of-type(3)")?.and_then(|td| page.first_text_child(td));
            let info_text = page.text_of(row, "td:nth-of-type(4)")?.map(|t| t.trim().to_string()).unwrap_or_default();
            let info = TORRENT_INFO.captures(&info_text);
            let group = |name: &str| info.as_ref().and_then(|c| c.name(name)).map(|m| m.as_str().to_string());
            let size = group("size").and_then(|s| s.parse::<i64>().ok()).unwrap_or(0);
            let seeders = group("seeders").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let leechers = group("leechers").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            publish_date = page
                .attr_of(row, ".datetime[data-timestamp]", "data-timestamp")?
                .and_then(|t| parse_util::coerce_long(&t))
                .and_then(dates::from_unix)
                .unwrap_or_else(|| publish_date - chrono::Duration::minutes(1));
            let genres = page.find_all(row, "label.label-tag")?.into_iter().map(|t| page.text(t).trim().to_string()).collect();
            out.push(Release {
                guid: Some(info_url.clone()),
                info_url: Some(info_url),
                download_url: Some(download_url),
                categories: release_categories(title.as_deref().unwrap_or("")),
                title,
                size: Some(size),
                seeders: Some(seeders),
                peers: Some(seeders + leechers),
                publish_date: Some(publish_date),
                scene: Some(true),
                genres,
                download_volume_factor: Some(if global_freeleech { 0.0 } else { 1.0 }),
                upload_volume_factor: Some(1.0),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(172_800),
                ..Release::default()
            });
        }
        Ok(out)
    }

    /// Fetches the torrents tab of a show.
    fn show_page(&self, session: &Session, jar: &CookieJar, id: &str) -> Result<String, IndexerError> {
        let id = escape_data_string(id);
        let show_url = format!("{}show?id={id}", self.base_url);
        let mut req = common::html_get(format!("{}show?id={id}&show_mode=torrents&portlet=true&tab=true", self.base_url))
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Referer", &show_url);
        req.cookies = jar.header();
        req.rate_limit = RATE_LIMIT;
        req.timeout = Some(session.timeout);
        tracing::debug!(url = %req.url, "downloading a Shazbat show page");
        let response = block_on(session.http.send(&req))??;
        let text = response.text(encoding_rs::UTF_8);
        if is_login_page(&response, &text) {
            if let Ok(mut slot) = self.session.lock()
                && let Some(kept) = slot.as_mut()
            {
                kept.cookies = None;
            }
            return Err(IndexerError::Auth(
                "We are being redirected to the Shazbat login page. Most likely your session expired or was killed.".into(),
            ));
        }
        if response.status == 429 {
            return Err(IndexerError::TooManyRequests { retry_after: retry_after(&response) });
        }
        if response.is_error() {
            return Err(IndexerError::Status { status: response.status, message: format!("HTTP Error - {}. {}", response.status, req.url) });
        }
        Ok(text)
    }
}

#[async_trait]
impl Indexer for Shazbat {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        RATE_LIMIT
    }

    async fn prepare(&self, session: &Session) -> Result<(), IndexerError> {
        if let Ok(mut slot) = self.session.lock() {
            *slot = Some(session.clone());
        }
        Ok(())
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        match query.kind {
            SearchType::Tv | SearchType::Search => Ok(vec![vec![vec![self.request(&query.sanitized_term())]]]),
            SearchType::Movie | SearchType::Music | SearchType::Book => Ok(Vec::new()),
        }
    }

    fn parse(&self, _request: &IndexerRequest, response: &HttpResponse, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        common::check_status(response)?;
        let text = response.text(encoding_rs::UTF_8);
        let page = Page::parse(&text);
        let global_freeleech = page.find(page.root(), GLOBAL_FREELEECH)?.is_some();
        let mut out = self.results(&text, global_freeleech, now)?;
        let shows: Vec<String> = page.find_all(page.root(), "div.show[data-id]")?.into_iter().filter_map(|s| page.attr(s, "data-id")).collect();
        if shows.is_empty() {
            return Ok(out);
        }
        let limit = self.show_pages_fetch_limit.unwrap_or(DEFAULT_SHOW_PAGES);
        if !(1..=5).contains(&limit) {
            return Err(IndexerError::Config(format!("Value for Show Pages Fetch Limit should be between 1 and 5. Current value: {limit}.")));
        }
        if shows.len() as i64 > limit {
            tracing::debug!(shows = shows.len(), "Your search returned {} shows. Use a more specific search term for more relevant results.", shows.len());
        }
        let session = self
            .session
            .lock()
            .ok()
            .and_then(|s| s.clone())
            .ok_or_else(|| IndexerError::Config("the Shazbat session is not ready; search again".into()))?;
        let mut jar = CookieJar::from_header(session.cookies.as_deref());
        jar.take_from(response);
        for id in shows.iter().take(usize::try_from(limit).unwrap_or(0)) {
            let show = self.show_page(&session, &jar, id)?;
            out.extend(self.results(&show, global_freeleech, now)?);
        }
        Ok(out)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        let text = response.text(encoding_rs::UTF_8);
        let lower = text.to_lowercase();
        is_login_page(response, &text) || (lower.contains("fullredirect") && lower.contains("login"))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = CookieJar::default();
        let login_url = format!("{}login", self.base_url);
        let pairs = vec![
            ("referer".to_string(), String::new()),
            ("query".to_string(), String::new()),
            ("tv_timezone".to_string(), "0".to_string()),
            ("username".to_string(), self.credentials.username.clone()),
            ("password".to_string(), self.credentials.password.clone()),
        ];
        let post = HttpRequest::post(login_url.as_str()).form(&pairs, encoding_rs::UTF_8).header("Referer", &login_url);
        let post = common::auth_request(post, self.rate_limit(), session, &jar);
        let response = common::send_auth(session, &post, &mut jar).await?;
        if self.login_needed(&response) {
            return Err(common::auth_failed(common::page_message(&response.text(encoding_rs::UTF_8), "div#fail .modal-body")));
        }
        let update = jar.session();
        if let Ok(mut slot) = self.session.lock() {
            let mut kept = session.clone();
            if let Some(cookies) = &update.cookies {
                kept.cookies = cookies.clone();
            }
            *slot = Some(kept);
        }
        Ok(update)
    }
}
