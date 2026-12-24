//! Animedia: the public tracker of the Russian anime voice-over group. Its search lists show
//! pages; each page holds a tab per season or episode range, read one by one. Upstream marks it
//! obsolete.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::UTF_8;
use mediarr_http::Url;
use regex::Regex;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, cat::*, regex};
use crate::cardigann::dom::NodeId;
use crate::categories::Category;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const META: Meta = Meta {
    name: "Animedia",
    description: "Animedia is RUSSIAN anime voiceover group and eponymous anime tracker.",
    language: "ru-RU",
    privacy: Privacy::Public,
    links: &["https://tt.animedia.tv/"],
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[], book: &[], raw_search: false };

/// Category id, standard category, category name.
const CATEGORIES: &[(u32, u32, &str)] =
    &[(1, TV_ANIME, "TV Anime"), (2, TV_ANIME, "OVA/ONA/Special"), (3, TV, "Dorama"), (4, MOVIES, "Movies")];

/// The pause between two show pages, as between any two requests to the site.
const RATE_LIMIT: Duration = Duration::from_secs(2);

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

/// A season and episode at the end of the term (`S01E02`, `05`) breaks the site's search.
static EPISODE_SUFFIX: LazyLock<Regex> = LazyLock::new(|| regex(r"(?:[SsEe]?\d{1,4}){1,2}$"));
static EPISODES: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)сери[ия] (\d+)(?:-(\d+))? из.*"));
static RESOLUTION: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)качество (\d+)"));
static SIZE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)размер:(.*)\n"));
static ADDED: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)добавлен:(.*)\n"));
static MOVIE: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)Фильм"));
static OVA: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)ОВА|OVA|ОНА|ONA|Special"));
static DORAMA: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)Дорама"));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "Animedia",
        info: || INFO.clone(),
        fields,
        validate: no_validation,
        build,
    }
}

fn fields() -> Vec<SchemaField> {
    Vec::new()
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Animedia { base_url: settings.base_url.clone() }))
}

#[derive(Debug)]
struct Animedia {
    base_url: String,
}

/// The first group of a pattern's first match, empty when there is none.
fn capture(re: &Regex, text: &str) -> String {
    re.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_string()).unwrap_or_default()
}

impl Animedia {
    /// The torrents of one show page, a tab each.
    fn parse_release(&self, url: &Url, response: &HttpResponse, now: DateTime<Utc>) -> Vec<Release> {
        let page = Page::parse(&response.text(UTF_8));
        let root = page.root();
        let mut releases = Vec::new();
        for tab in page.find_all(root, "ul.media__tabs__nav > li > a") {
            let tr_id = page.attr(tab, "href").unwrap_or_default();
            let Some(tr) = page.find(root, &format!("div{tr_id}")) else { continue };
            let info =
                page.text_of(tr, "div.tracker_info_left").map(|t| t.trim().to_string()).unwrap_or_default();
            let seeders = common::try_int(page.text_of(tr, "div.circle_green_text_top").as_deref());
            let leechers = common::try_int(page.text_of(tr, "div.circle_red_text_top").as_deref());
            let added = capture(&ADDED, &info);
            releases.push(Release {
                title: Some(compose_title(&page, tab, tr)),
                info_url: Some(url.to_string()),
                download_volume_factor: Some(0.0),
                upload_volume_factor: Some(1.0),
                guid: Some(format!("{url}{tr_id}")),
                seeders: Some(seeders),
                peers: Some(seeders + leechers),
                grabs: Some(common::try_int(page.text_of(tr, "div.circle_grey_text_top").as_deref())),
                categories: categories(&page, tab, tr),
                publish_date: crate::dates::from_unknown(added.trim(), now).ok(),
                download_url: page.attr_of(tr, "div.download_tracker > a.btn__green", "href"),
                magnet_url: page.attr_of(tr, "div.download_tracker > a.btn__d-gray", "href"),
                size: parse_util::bytes(capture(&SIZE, &info).trim()),
                ..Release::default()
            });
        }
        releases
    }
}

/// `Russian / English [/ Original] - Season 2 E1-12 [1080p]`, as upstream names the tabs.
fn compose_title(page: &Page, tab: NodeId, tr: NodeId) -> String {
    let root = page.root();
    let text = |css: &str| page.text_of(root, css).map(|t| t.trim().to_string()).unwrap_or_default();
    let name_ru = text("div.media__post__header > h1");
    let name_en = text("div.media__panel > div:nth-of-type(1) > div.col-l:nth-of-type(1) > div > span");
    let name_orig = text("div.media__panel > div:nth-of-type(1) > div.col-l:nth-of-type(2) > div > span");
    let mut title = format!("{name_ru} / {name_en}");
    if name_en != name_orig {
        title.push_str(&format!(" / {name_orig}"));
    }
    let mut tab_name = page.text(tab).replace("Сезон", "Season");
    if tab_name.contains("Серии") {
        tab_name.clear();
    }
    let heading = page.text_of(tr, "h3.tracker_info_bold").map(|t| t.trim().to_string()).unwrap_or_default();
    let mut episodes = tab_name;
    if let Some(m) = EPISODES.captures(&heading) {
        let first = m.get(1).map_or("", |g| g.as_str());
        match m.get(2).map(|g| g.as_str()).filter(|g| !g.is_empty()) {
            Some(last) => episodes.push_str(&format!(" E{first}-{last}")),
            None => episodes.push_str(&format!(" E{first}")),
        }
    }
    let info = page.text_of(tr, "div.tracker_info_left").map(|t| t.trim().to_string()).unwrap_or_default();
    format!("{title} - {episodes} [{}p]", capture(&RESOLUTION, &info))
}

/// OVA first, as such releases otherwise look like series; then movies; then dorama.
fn categories(page: &Page, tab: NodeId, tr: NodeId) -> Vec<Category> {
    let name = page.text(tab);
    let desc = page.text_of(tr, "h3.tracker_info_bold").map(|t| t.trim().to_string()).unwrap_or_default();
    let kind = page
        .text_of(page.root(), "div.releases-date:contains('Тип:')")
        .map(|t| t.trim().to_string())
        .unwrap_or_default();
    let desc_name = if OVA.is_match(&name) || OVA.is_match(&desc) {
        "OVA/ONA/Special"
    } else if MOVIE.is_match(&name) || MOVIE.is_match(&desc) {
        "Movies"
    } else if DORAMA.is_match(&name) || DORAMA.is_match(&kind) {
        "Dorama"
    } else {
        "TV Anime"
    };
    INFO.categories.from_tracker_desc(desc_name)
}

#[async_trait]
impl Indexer for Animedia {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if matches!(query.kind, SearchType::Music | SearchType::Book) {
            return Ok(Vec::new());
        }
        let term = common::search_string(query);
        let url = if term.trim().is_empty() {
            self.base_url.clone()
        } else {
            let keywords = EPISODE_SUFFIX.replace(&term, "").trim_end().to_string();
            let params = [
                ("keywords", keywords),
                ("limit", "20".to_string()),
                ("orderby_sort", "entry_date|desc".to_string()),
            ];
            format!("{}ajax/search_result/P0?{}", self.base_url, common::query_string(&params))
        };
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_HTML))]]])
    }

    /// The show pages the answer lists, each as a release holding only its address; the tabs
    /// on them are read in [`Indexer::complete`].
    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        // A refused search is answered with a page that has no links.
        common::check_status(response, &request.http.url)?;
        let page = Page::parse(&response.text(UTF_8));
        let base = Url::parse(&self.base_url).map_err(IndexerError::parse)?;
        page.find_all(page.root(), "a.ads-list__item__title")
            .into_iter()
            .map(|link| {
                let mut href = page.attr(link, "href").unwrap_or_default();
                // Some links of the search are protocol-relative.
                if href.starts_with("//") {
                    href = format!("https:{href}");
                }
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
            let show_page = common::fetch_page(session, req).await?;
            releases.extend(self.parse_release(&url, &show_page, session.now));
        }
        Ok(releases)
    }
}
