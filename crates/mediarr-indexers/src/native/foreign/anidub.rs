//! Anidub: the tracker of the Russian anime voice-over group. Its search lists release pages;
//! each page holds one torrent per quality, so every page listed is read.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::UTF_8;
use mediarr_http::Url;
use regex::Regex;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, cat::*, regex};
use crate::categories::Category;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, session_in_client};
use crate::parse_util;
use crate::search::SearchQuery;

const META: Meta = Meta {
    name: "Anidub",
    description: "Anidub is RUSSIAN anime voiceover group and eponymous anime tracker.",
    language: "ru-RU",
    privacy: Privacy::SemiPrivate,
    links: &["https://tr.anidub.com/"],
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
    (2, TV_ANIME, "Аниме TV"),
    (3, MOVIES, "Аниме Фильмы"),
    (4, TV_ANIME, "Аниме OVA"),
    (5, TV_ANIME, "Аниме OVA |- Аниме ONA"),
    (6, TV, "Дорамы / Японские Сериалы и Фильмы"),
    (7, TV, "Дорамы / Корейские Сериалы и Фильмы"),
    (8, TV, "Дорамы / Китайские Сериалы и Фильмы"),
    (9, TV, "Дорамы"),
    (10, TV_ANIME, "Аниме TV / Аниме Ongoing"),
    (11, TV_ANIME, "Аниме TV / Многосерийный сёнэн"),
    (12, OTHER, "Аниме Ongoing Анонсы"),
    (13, ADULT, "18+"),
    (14, TV_ANIME, "Аниме TV / Законченные сериалы"),
    (15, BOOKS_COMICS, "Манга"),
    (16, AUDIO, "OST"),
    (17, AUDIO, "Подкасты"),
];

/// The section a release page's path starts with, and its category; the first match wins.
const SECTIONS: &[(&str, &str)] = &[
    ("/anime_tv/full", "14"),
    ("/anime_tv/anime_ongoing", "10"),
    ("/anime_tv/shonen", "11"),
    ("/anime_tv", "2"),
    ("/xxx", "13"),
    ("/manga", "15"),
    ("/ost", "16"),
    ("/podcast", "17"),
    ("/anime_movie", "3"),
    ("/anime_ova/anime_ona", "5"),
    ("/anime_ova", "4"),
    ("/dorama/japan_dorama", "6"),
    ("/dorama/korea_dorama", "7"),
    ("/dorama/china_dorama", "8"),
    ("/dorama", "9"),
    ("/anons_ongoing", "12"),
];

/// The mark of a page seen while logged in.
const LOGGED_IN: &str = "index.php?action=logout";

/// The pause between two release pages, as between any two requests to the site.
const RATE_LIMIT: Duration = Duration::from_secs(2);

/// Moscow time, which the site's dates are in, is UTC+3 all year.
const MOSCOW_OFFSET_HOURS: i64 = 3;

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

/// A season and episode at the end of the term (`S01E02`, `05`) breaks the site's search.
static EPISODE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:[SsEe]?\d{1,4}){1,2}$"));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "Anidub",
        info: || INFO.clone(),
        fields: common::credential_fields,
        validate: common::validate_credentials,
        build,
    }
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Anidub {
        base_url: settings.base_url.clone(),
        username: settings.text("username"),
        password: settings.text("password"),
    }))
}

struct Anidub {
    base_url: String,
    username: String,
    password: String,
}

impl std::fmt::Debug for Anidub {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Anidub")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

impl Anidub {
    /// The torrents of one release page.
    fn parse_release(&self, url: &Url, response: &HttpResponse, now: DateTime<Utc>) -> Vec<Release> {
        let page = Page::parse(&response.text(UTF_8));
        let root = page.root();
        let base_title = page.text_of(root, "#news-title").map(|t| t.trim().to_string()).unwrap_or_default();
        let categories = categories_of_path(url.path());
        let publish_date = publish_date(&page, now);
        let info_url = url.as_str().to_string();
        page.find_all(root, "#tabs .torrent_c > div")
            .into_iter()
            .map(|tab| {
                let quality =
                    page.dom.parent_element(tab).and_then(|p| page.attr(p, "id")).and_then(|id| quality(&id));
                let title = match quality {
                    Some(q) => format!("{base_title} [{q}]"),
                    None => base_title.clone(),
                };
                let id = page.attr(tab, "id").unwrap_or_default();
                let torrent_id = id.replace("torrent_", "").replace("_info", "");
                let seeders = common::try_int(page.text_of(tab, ".list.down > .li_distribute_m").as_deref());
                let leechers = common::try_int(page.text_of(tab, ".list.down > .li_swing_m").as_deref());
                Release {
                    title: Some(title),
                    info_url: Some(info_url.clone()),
                    guid: Some(format!("{info_url}{id}")),
                    download_volume_factor: Some(0.0),
                    upload_volume_factor: Some(1.0),
                    seeders: Some(seeders),
                    peers: Some(seeders + leechers),
                    grabs: Some(common::try_int(page.text_of(tab, ".list.down > .li_download_m").as_deref())),
                    categories: categories.clone(),
                    publish_date: Some(publish_date),
                    download_url: Some(format!("{}engine/download.php?id={torrent_id}", self.base_url)),
                    size: page.text_of(tab, ".list.down > .red").and_then(|s| parse_util::bytes(&s)),
                    ..Release::default()
                }
            })
            .collect()
    }
}

/// The quality a torrent's block is named after.
fn quality(id: &str) -> Option<String> {
    let id = id.trim();
    if id.is_empty() {
        return None;
    }
    Some(
        match id.to_lowercase().as_str() {
            "tv720" => "HDTV 720p",
            "tv1080" => "HDTV 1080p",
            "bd720" => "BDRip 720p",
            "bd1080" => "BDRip 1080p",
            "hwp" => "SDTV",
            _ => return Some(id.to_uppercase()),
        }
        .to_string(),
    )
}

fn categories_of_path(path: &str) -> Vec<Category> {
    SECTIONS
        .iter()
        .find(|(prefix, _)| path.starts_with(prefix))
        .map(|(_, id)| INFO.categories.from_tracker(id))
        .unwrap_or_default()
}

/// The page's date, in Moscow time, with "yesterday" and "today" as the site writes them; the
/// time of the search when there is none.
fn publish_date(page: &Page, now: DateTime<Utc>) -> DateTime<Utc> {
    let text = page
        .find(page.root(), ".story_inf > li:nth-child(2)")
        .and_then(|li| page.last_text_child(li))
        .unwrap_or_default();
    let local_now = now + chrono::Duration::hours(MOSCOW_OFFSET_HOURS);
    let text = text
        .trim()
        .replace("Вчера", &(local_now - chrono::Duration::days(1)).format("%-d-%m-%Y").to_string())
        .replace("Сегодня", &local_now.format("%-d-%m-%Y").to_string());
    crate::dates::parse_dotnet_exact(&text, "d-MM-yyyy, HH:mm", now)
        .map(|d| d - chrono::Duration::hours(MOSCOW_OFFSET_HOURS))
        .unwrap_or(now)
}

#[async_trait]
impl Indexer for Anidub {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = common::search_string(query);
        let request = if term.trim().is_empty() {
            HttpRequest::get(&self.base_url).header("Accept", ACCEPT_HTML)
        } else {
            let story = EPISODE_SUFFIX.replace(&term, "").trim_end().to_string();
            let form = [
                ("do", "search".to_string()),
                ("subaction", "search".to_string()),
                ("search_start", "1".to_string()),
                ("full_search", "1".to_string()),
                ("result_from", "1".to_string()),
                ("story", story),
                ("titleonly", "3".to_string()),
                ("searchuser", String::new()),
                ("replyless", "0".to_string()),
                ("replylimit", "0".to_string()),
                ("searchdate", "0".to_string()),
                ("beforeafter", "after".to_string()),
                ("sortby", String::new()),
                ("resorder", "desc".to_string()),
                ("showposts", "1".to_string()),
                ("catlist[]", "0".to_string()),
            ];
            HttpRequest::post(format!("{}index.php?do=search", self.base_url))
                .header("Accept", ACCEPT_HTML)
                .body("application/x-www-form-urlencoded", common::query_string(&form).into_bytes())
        };
        Ok(vec![vec![vec![IndexerRequest::new(request)]]])
    }

    /// The release pages the answer lists, each as a release holding only its address; the
    /// torrents on them are read in [`Indexer::complete`].
    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        // A blocked account or address is answered with a page that has no rows.
        common::check_status(response, &request.http.url)?;
        let page = Page::parse(&response.text(UTF_8));
        let base = Url::parse(&self.base_url).map_err(IndexerError::parse)?;
        page.find_all(
            page.root(),
            ".searchitem > h3 > a[href], #dle-content > .story > .story_h > .lcol > h2 > a[href]",
        )
        .into_iter()
        .map(|link| {
            let href = page.attr(link, "href").unwrap_or_default();
            let url = base.join(&href).map_err(IndexerError::parse)?;
            Ok(Release { info_url: Some(url.to_string()), ..Release::default() })
        })
        .collect()
    }

    async fn complete(
        &self,
        session: &Session,
        _request: &IndexerRequest,
        pages: Vec<Release>,
    ) -> Result<Vec<Release>, IndexerError> {
        let mut releases = Vec::new();
        for listed in pages {
            let Some(url) = listed.info_url.as_deref().and_then(|u| Url::parse(u).ok()) else { continue };
            let mut req = HttpRequest::get(url.as_str())
                .header("Referer", &self.base_url)
                .header("Accept", ACCEPT_HTML);
            req.rate_limit = RATE_LIMIT;
            let release_page = common::fetch_page(session, req).await?;
            releases.extend(self.parse_release(&url, &release_page, session.now));
        }
        Ok(releases)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        common::is_page(response) && !response.text(UTF_8).contains(LOGGED_IN)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut main = HttpRequest::get(&self.base_url);
        main.follow_redirects = true;
        main.timeout = Some(session.timeout);
        session.http.send(&main).await?;
        let form = [
            ("login_name".to_string(), self.username.clone()),
            ("login_password".to_string(), self.password.clone()),
            ("login".to_string(), "submit".to_string()),
        ];
        let mut req = HttpRequest::post(format!("{}index.php", self.base_url)).form(&form, UTF_8);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        let text = response.text(UTF_8);
        if !text.contains(LOGGED_IN) {
            let page = Page::parse(&text);
            let message = page
                .text_of(page.root(), "#content .berror .berror_c")
                .map(|m| m.trim().to_string())
                .unwrap_or_else(|| "Unknown error message, please report.".to_string());
            return Err(IndexerError::Auth(message));
        }
        Ok(session_in_client())
    }
}
