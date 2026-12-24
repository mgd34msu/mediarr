//! BakaBT: a private anime tracker. Its listing links to details pages, which hold the link
//! to the torrent file.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Duration, Utc};
use mediarr_http::Url;
use regex::Regex;

use super::common::{self, CookieJar, Credentials, Meta, Page, Params, cat};
use crate::cardigann::is_torrent;
use crate::cardigann::template::url_encode;
use crate::categories::{Category, CategoryMap};
use crate::dates;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::parse_util;
use crate::search::SearchQuery;
use crate::service::SchemaField;

/// A search ending in an episode number (`Title E05`, `Title 05`) is sent without it.
static EPISODE_SUFFIX: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(.*)\s(?:[Ee]\d+|\d+)$").unwrap_or_else(|e| panic!("{e}")));

const META: Meta = Meta {
    name: "BakaBT",
    description: "Anime Community",
    language: "en-US",
    links: &["https://bakabt.me/"],
    legacy_links: &[],
    pagination: false,
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[P::Q], book: &[P::Q] };

fn categories() -> CategoryMap {
    common::category_map(&[
        ("1", cat::TV_ANIME, Some("Anime Series")),
        ("2", cat::TV_ANIME, Some("OVA")),
        ("3", cat::AUDIO_OTHER, Some("Soundtrack")),
        ("4", cat::BOOKS_COMICS, Some("Manga")),
        ("5", cat::MOVIES, Some("Anime Movie")),
        ("6", cat::TV_OTHER, Some("Live Action")),
        ("7", cat::BOOKS_OTHER, Some("Artbook")),
        ("8", cat::AUDIO_VIDEO, Some("Music Video")),
        ("9", cat::BOOKS_EBOOK, Some("Light Novel")),
    ])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

fn fields() -> Vec<SchemaField> {
    let mut out = common::user_pass_fields();
    out.push(common::checkbox("freeleechOnly", "Freeleech Only", "Show freeleech torrents only"));
    out.push(common::checkbox("addRomajiTitle", "Add Romaji Title", "Add releases for Romaji Title"));
    out.push(common::checkbox("appendSeason", "Append Season", "Append Season for Sonarr Compatibility"));
    out.push(common::checkbox(
        "adultContent",
        "Adult Content",
        "Allow Adult Content (Must be enabled in BakaBT settings)",
    ));
    out
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "BakaBT",
        info,
        fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(BakaBt::new(&settings))),
    }
}

/// The BakaBT indexer.
#[derive(Debug)]
pub struct BakaBt {
    base_url: String,
    credentials: Credentials,
    freeleech_only: bool,
    add_romaji_title: bool,
    append_season: bool,
    adult_content: bool,
    info: IndexerInfo,
}

fn logged_in(text: &str) -> bool {
    !text.contains("loginForm")
}

/// Where the release details start in a title: its first `(` or `[`.
fn details_start(title: &str) -> usize {
    let round = title.find('(').unwrap_or(title.len());
    let square = title.find('[').unwrap_or(title.len());
    round.min(square)
}

impl BakaBt {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            freeleech_only: settings.bool("freeleechOnly"),
            add_romaji_title: settings.bool("addRomajiTitle"),
            append_season: settings.bool("appendSeason"),
            adult_content: settings.bool("adultContent"),
            info: info(),
        }
    }

    fn request(&self, term: &str) -> IndexerRequest {
        let filters = if self.adult_content {
            "only=0&hentai=1&incomplete=1&lossless=1&hd=1&multiaudio=1&bonus=1&reorder=1"
        } else {
            "only=0&incomplete=1&lossless=1&hd=1&multiaudio=1&bonus=1&reorder=1"
        };
        let search = EPISODE_SUFFIX.captures(term).and_then(|c| c.get(1)).map_or(term, |m| m.as_str());
        let mut req =
            HttpRequest::get(format!("{}browse.php?{filters}&q={}", self.base_url, url_encode(search)));
        req.follow_redirects = true;
        IndexerRequest::new(req)
    }

    /// The categories of a row: those its category cell names, else those of the row before.
    fn next_categories(
        &self,
        page: &Page,
        row: usize,
        current: Vec<Category>,
    ) -> Result<Vec<Category>, IndexerError> {
        let name = page.attr_of(row, "td.category span", "title")?.filter(|t| !t.trim().is_empty());
        let Some(name) = name else { return Ok(current) };
        let mapped = self.info.categories.from_tracker_desc(&name);
        Ok(if mapped.is_empty() { vec![common::standard(cat::TV_ANIME)] } else { mapped })
    }

    fn publish_date(text: &str, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        // "22 Jul '15"
        let mut date = text.replace('\'', "").trim().to_string();
        if date.split(' ').next().is_some_and(|d| d.chars().count() == 1) {
            date = format!("0{date}");
        }
        if date.eq_ignore_ascii_case("yesterday") {
            return Some(now - Duration::days(1));
        }
        if date.eq_ignore_ascii_case("today") {
            return Some(now);
        }
        dates::parse_dotnet_exact(&date, "dd MMM yy", now)
    }

    fn row_releases(
        &self,
        page: &Page,
        row: usize,
        categories: &[Category],
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let Some(title_link) = page.find(row, "a.title, a.alt_title")? else { return Ok(Vec::new()) };
        let full_title = page.text(title_link).trim().to_string();
        let split = details_start(&full_title);
        let (series, release_info) = full_title.split_at(split);
        let mut names: Vec<&str> = series.split(" | ").filter(|n| !n.is_empty()).collect();
        if names.len() > 1 && !self.add_romaji_title {
            names.remove(0);
        }
        let info_url = format!("{}{}", self.base_url, page.attr(title_link, "href").unwrap_or_default());
        let download_url =
            format!("{}{}", self.base_url, page.attr_of(row, ".peers a", "href")?.unwrap_or_default());
        let description = page.text_of(row, "span.tags")?;
        let grabs = match page.find(row, ".peers")? {
            Some(peers) => page
                .first_text_node(peers)
                .map(|g| g.trim_end().trim_end_matches('/').trim_end().replace('k', "000"))
                .and_then(|g| g.trim().parse::<i32>().ok().or_else(|| parse_util::coerce_int(&g))),
            None => None,
        };
        let peer_links = page.find_all(row, ".peers a")?;
        let count = |i: usize| peer_links.get(i).and_then(|n| page.text(*n).trim().parse::<i32>().ok());
        let seeders = count(0);
        let leechers = count(1);
        let size = page.text_of(row, ".size")?.and_then(|s| parse_util::bytes(&s));
        let publish_date = page.text_of(row, ".added")?.and_then(|d| Self::publish_date(&d, now));
        let download_volume_factor = if page.find(row, "span.freeleech")?.is_some() { 0.0 } else { 1.0 };
        let mut out = Vec::new();
        for name in names {
            let mut title = format!("{name}{release_info}").trim().to_string();
            // The tracker only has whole seasons; the season is named for Sonarr.
            if self.append_season && !title.contains("Season") {
                let at = details_start(&title);
                title = format!("{} Season 1 {}", &title[..at], &title[at..]);
            }
            out.push(Release {
                guid: Some(info_url.clone()),
                info_url: Some(info_url.clone()),
                download_url: Some(download_url.clone()),
                title: Some(title),
                categories: categories.to_vec(),
                description: description.clone(),
                grabs,
                seeders,
                peers: seeders.map(|s| s + leechers.unwrap_or(0)),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(172_800),
                size,
                publish_date,
                download_volume_factor: Some(download_volume_factor),
                upload_volume_factor: Some(1.0),
                ..Release::default()
            });
        }
        Ok(out)
    }
}

#[async_trait]
impl Indexer for BakaBt {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        Ok(vec![vec![vec![self.request(&query.sanitized_term())]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        common::check_status(response)?;
        let page = Page::parse(&response.text(encoding_rs::UTF_8));
        let mut current = vec![common::standard(cat::TV_ANIME)];
        let mut out = Vec::new();
        for row in page.find_all(page.root(), ".torrents tr.torrent, .torrents tr.torrent_alt")? {
            let freeleech = page.find(row, "span.freeleech")?.is_some();
            if self.freeleech_only && !freeleech {
                continue;
            }
            if page.find(row, "a.title, a.alt_title")?.is_none() {
                continue;
            }
            current = self.next_categories(&page, row, current)?;
            out.extend(self.row_releases(&page, row, &current, now)?);
        }
        Ok(out)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response) && !logged_in(&response.text(encoding_rs::UTF_8))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = CookieJar::default();
        let login_url = format!("{}login.php", self.base_url);
        let landing = common::auth_request(HttpRequest::get(login_url.as_str()), self.rate_limit(), session);
        let landing = common::send_auth(session, &landing, &mut jar).await?;
        let mut pairs: Vec<(String, String)> = Vec::new();
        let landing_page = Page::parse(&landing.text(encoding_rs::UTF_8));
        if let Some(input) = landing_page.find(landing_page.root(), "input[name=\"loginKey\"]")? {
            pairs.push(("loginKey".into(), landing_page.attr(input, "value").unwrap_or_default()));
        }
        pairs.push(("username".into(), self.credentials.username.clone()));
        pairs.push(("password".into(), self.credentials.password.clone()));
        pairs.push(("returnto".into(), "/index.php".into()));
        let post = HttpRequest::post(login_url.as_str()).form(&pairs, encoding_rs::UTF_8);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        let text = response.text(encoding_rs::UTF_8);
        if !logged_in(&text) {
            return Err(common::auth_failed(common::page_message(&text, "#loginError, .error")));
        }
        Ok(jar.session())
    }

    /// The details page holds the link to the torrent file; that link is what is downloaded.
    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut details = HttpRequest::get(link.as_str());
        details.cookies = session.cookies.clone();
        details.timeout = Some(session.timeout);
        details.rate_limit = self.rate_limit();
        details.follow_redirects = true;
        let mut response = session.http.send(&details).await?;
        // The page shows the link to members only.
        if self.login_needed(&response) {
            details.cookies = self.login(session).await?.cookies.flatten();
            response = session.http.send(&details).await?;
        }
        common::check_status(&response)?;
        let page = Page::parse(&response.text(encoding_rs::UTF_8));
        let href = page
            .attr_of(page.root(), ".download_link", "href")?
            .filter(|h| !h.trim().is_empty())
            .ok_or_else(|| IndexerError::Download("Unable to find download link.".into()))?;
        let mut req = HttpRequest::get(format!("{}{}", self.base_url, href));
        req.cookies = details.cookies;
        Ok(req)
    }
}
