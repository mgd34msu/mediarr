//! UniOtaku: a Brazilian semi-private anime tracker. Its torrent list answers in JSON whose
//! cells hold HTML; the torrent file is linked from each release's details page.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use encoding_rs::UTF_8;
use mediarr_http::Url;
use regex::Regex;
use serde_json::Value;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, cat::*, regex};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::parse_util;
use crate::search::SearchQuery;
use crate::service::SchemaField;

const META: Meta = Meta {
    name: "UniOtaku",
    description: "UniOtaku is a BRAZILIAN Semi-Private Torrent Tracker for ANIME",
    language: "pt-BR",
    privacy: Privacy::SemiPrivate,
    links: &["https://tracker.uniotaku.com/"],
};

const PARAMS: Params = Params {
    tv: &[P::Q, P::Season, P::Ep],
    movie: &[P::Q],
    music: &[P::Q],
    book: &[P::Q],
    raw_search: false,
};

/// Category id, standard category, category name.
const CATEGORIES: &[(u32, u32, &str)] = &[
    (28, TV_ANIME, "Anime"),
    (47, MOVIES_OTHER, "Filme"),
    (48, TV_ANIME, "OVA"),
    (49, BOOKS_COMICS, "Mangá"),
    (50, TV_OTHER, "Dorama"),
    (51, AUDIO, "OST"),
    (52, TV_ANIME, "Anime Completo"),
    (53, BOOKS_COMICS, "Mangá Completo"),
    (54, TV_OTHER, "Dorama Completo"),
    (55, ADULT, "Hentai"),
    (56, ADULT_OTHER, "H Doujinshi"),
    (57, TV_OTHER, "Tokusatsu"),
    (58, TV_OTHER, "Live Action"),
];

/// The page the torrent list is asked from.
const LIST: &str = "torrents_.php";
/// The page the login form is sent to, and guests are sent to.
const LOGIN_PAGE: &str = "account-login.php";

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

/// Spaces and punctuation between words become the site's `%` wildcard.
static WORD_BREAKS: LazyLock<Regex> = LazyLock::new(|| regex("[ -._]+"));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "Uniotaku",
        info: || INFO.clone(),
        fields,
        validate: common::validate_credentials,
        build,
    }
}

fn fields() -> Vec<SchemaField> {
    let mut fields = common::credential_fields();
    fields.push(common::checkbox(
        "freeleechOnly",
        "Freeleech Only",
        false,
        Some("Search Freeleech torrents only"),
    ));
    fields
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Uniotaku {
        base_url: settings.base_url.clone(),
        username: settings.text("username"),
        password: settings.text("password"),
        freeleech_only: settings.bool("freeleechOnly"),
        logged_in: AtomicBool::new(false),
    }))
}

struct Uniotaku {
    base_url: String,
    username: String,
    password: String,
    freeleech_only: bool,
    /// Whether the client holds the member cookies (`uid` and `pass`), from the stored session
    /// or a login since.
    logged_in: AtomicBool,
}

impl std::fmt::Debug for Uniotaku {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Uniotaku")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("freeleech_only", &self.freeleech_only)
            .finish_non_exhaustive()
    }
}

/// Whether cookies hold both member cookies.
fn has_member_cookies(cookies: &[(String, String)]) -> bool {
    cookies.iter().any(|(n, _)| n == "uid") && cookies.iter().any(|(n, _)| n == "pass")
}

/// Whether the site answered with its login page, or sends the reader there.
fn at_login(response: &HttpResponse) -> bool {
    response.url.path().ends_with(LOGIN_PAGE)
        || response.header("location").is_some_and(|l| l.contains(LOGIN_PAGE))
}

/// A cell as a whole number, whether the JSON holds it as a number or as text.
fn cell_int(cell: Option<&Value>) -> Option<i32> {
    match cell? {
        Value::Number(n) => n.as_i64().and_then(|n| i32::try_from(n).ok()),
        Value::String(s) => s.trim().parse().ok(),
        _ => None,
    }
}

fn cell_text(cell: Option<&Value>) -> String {
    match cell {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Number(n)) => n.to_string(),
        _ => String::new(),
    }
}

impl Uniotaku {
    /// The link to the torrent file on a release's details page, which shows it to members only.
    async fn download_link(
        &self,
        session: &Session,
        details: &Url,
        cookies: Option<String>,
    ) -> Result<Option<String>, IndexerError> {
        let mut req = HttpRequest::get(details.as_str()).header("Accept", ACCEPT_HTML);
        req.cookies = cookies;
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        common::check_status(&response, details.as_str())?;
        let page = Page::parse(&response.text(UTF_8));
        Ok(page.attr_of(page.root(), "a[href^=\"download.php?id=\"]", "href").map(|h| h.trim().to_string()))
    }
}

#[async_trait]
impl Indexer for Uniotaku {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    async fn prepare(&self, session: &Session) -> Result<(), IndexerError> {
        if has_member_cookies(&common::parse_cookies(session.cookies.as_deref())) {
            self.logged_in.store(true, Ordering::Relaxed);
        }
        Ok(())
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let mut term = query.sanitized_term();
        if !term.trim().is_empty() {
            term = format!("%{}%", WORD_BREAKS.replace_all(&term, "%").trim());
        }
        let categories = INFO.categories.to_tracker(&query.categories, false);
        let category = if categories.len() == 1 { categories[0].clone() } else { "0".to_string() };
        let params = [
            ("categoria", category),
            ("grupo", "0".to_string()),
            ("status", if self.freeleech_only { "1" } else { "0" }.to_string()),
            ("ordenar", "0".to_string()),
            ("start", "0".to_string()),
            ("length", "100".to_string()),
            ("search[value]", term),
            ("search[regex]", "false".to_string()),
        ];
        let url = format!("{}{LIST}?{}", self.base_url, common::query_string(&params));
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_HTML))]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let json: Value = serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
        let rows = json
            .get("data")
            .and_then(Value::as_array)
            .ok_or_else(|| IndexerError::Parse("the answer holds no data".into()))?;
        let mut publish_date = now;
        let mut releases = Vec::with_capacity(rows.len());
        for item in rows {
            let details = Page::parse(&cell_text(item.get(0)));
            let category = Page::parse(&cell_text(item.get(1)));
            let group = Page::parse(&cell_text(item.get(7)));
            let link = details.find(details.root(), "a[href^=\"torrents-details.php?id=\"]");
            let mut title = link.map(|l| details.text(l).trim().to_string()).unwrap_or_default();
            let info_url = format!(
                "{}{}",
                self.base_url,
                link.and_then(|l| details.attr(l, "href")).unwrap_or_default()
            );
            let category_name = category
                .attr_of(category.root(), "img[alt]", "alt")
                .map(|a| a.trim().to_string())
                .unwrap_or_else(|| "Anime".into());
            if let Some(release_group) = group
                .text_of(group.root(), "a[href*=\"teams-view.php?id=\"]")
                .map(|g| g.trim().to_string())
                .filter(|g| !g.is_empty())
            {
                title.push_str(&format!(" [{release_group}]"));
            }
            let seeders = cell_int(item.get(3));
            let leechers = cell_int(item.get(4));
            // The list has no dates; it is newest first, so each row is taken a minute older.
            publish_date -= Duration::minutes(1);
            let download_volume_factor =
                if details.find(details.root(), "img[src*=\"images/free.gif\"]").is_some() {
                    0.0
                } else if details.find(details.root(), "img[src*=\"images/silverdownload.gif\"]").is_some() {
                    0.5
                } else {
                    1.0
                };
            releases.push(Release {
                guid: Some(info_url.clone()),
                info_url: Some(info_url.clone()),
                download_url: Some(info_url),
                title: Some(title),
                categories: INFO.categories.from_tracker_desc(&category_name),
                size: parse_util::bytes(&cell_text(item.get(6))),
                grabs: cell_int(item.get(5)),
                seeders,
                peers: seeders.zip(leechers).map(|(s, l)| s + l),
                publish_date: Some(publish_date),
                download_volume_factor: Some(download_volume_factor),
                upload_volume_factor: Some(1.0),
                minimum_ratio: Some(0.7),
                ..Release::default()
            });
        }
        Ok(releases)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        // Members get the list in JSON; a page in its place is one for guests, however long ago
        // the login was.
        if at_login(response)
            || (response.is_success()
                && response.request_url.path().ends_with(LIST)
                && serde_json::from_slice::<Value>(&response.body).is_err())
        {
            return true;
        }
        if !common::is_page(response) || has_member_cookies(&response.set_cookies()) {
            return false;
        }
        !self.logged_in.load(Ordering::Relaxed)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        self.logged_in.store(false, Ordering::Relaxed);
        let form = [
            ("username".to_string(), self.username.clone()),
            ("password".to_string(), self.password.clone()),
            ("manter".to_string(), "1".to_string()),
        ];
        let mut req = HttpRequest::post(format!("{}{LOGIN_PAGE}", self.base_url))
            .form(&form, UTF_8)
            .header("Referer", &self.base_url);
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        let page = Page::parse(&response.text(UTF_8));
        let error = page.text_of(page.root(), ".login-content span.text-red").map(|m| m.trim().to_string());
        // The member cookies come with the login answer; after a redirect they are only in the
        // client's own jar, so the absence of the form's error stands for them.
        let set = response.set_cookies();
        let logged_in = has_member_cookies(&set) || (response.redirected() && error.is_none());
        if !logged_in {
            return Err(IndexerError::Auth(
                error.unwrap_or_else(|| "Unknown error message, please report.".into()),
            ));
        }
        self.logged_in.store(true, Ordering::Relaxed);
        Ok(SessionUpdate { cookies: common::login_cookies(&response) })
    }

    /// The download link is the details page; the torrent file is linked from it.
    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut cookies = session.cookies.clone();
        let mut href = self.download_link(session, link, cookies.clone()).await?;
        if href.is_none() {
            cookies = self.login(session).await?.cookies.flatten();
            href = self.download_link(session, link, cookies.clone()).await?;
        }
        let href =
            href.ok_or_else(|| IndexerError::Download(format!("Failed to fetch download link from {link}")))?;
        let mut req = HttpRequest::get(format!("{}{href}", self.base_url));
        req.cookies = cookies;
        Ok(req)
    }
}
