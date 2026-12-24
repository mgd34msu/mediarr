//! Libble: a private music tracker on Gazelle, read from its HTML pages.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::json;

use super::common::{self, CookieJar, Credentials, Meta, Page, Params, cat};
use crate::cardigann::is_torrent;
use crate::categories::{Category, CategoryMap};
use crate::dates;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

static ALBUM_YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(.+)\b\d{4}$").unwrap_or_else(|e| panic!("{e}")));
static RELEASE_YEAR: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[(\d{4})\]$").unwrap_or_else(|e| panic!("{e}")));
static CATEGORY_CLASS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\bcats_(.*?)\b").unwrap_or_else(|e| panic!("{e}")));

const PAGE_SIZE: usize = 50;

const META: Meta = Meta {
    name: "Libble",
    description: "Libble is a Private Torrent Tracker for MUSIC",
    language: "en-US",
    links: &["https://libble.me/"],
    legacy_links: &[],
    pagination: true,
};

const PARAMS: Params = Params {
    tv: &[],
    movie: &[],
    music: &[P::Q, P::Artist, P::Album, P::Label, P::Year, P::Genre],
    book: &[],
};

fn categories() -> CategoryMap {
    common::category_map(&[
        ("1", cat::AUDIO, Some("Music")),
        ("2", cat::AUDIO, Some("Libble Mixtapes")),
        ("7", cat::AUDIO_VIDEO, Some("Music Videos")),
    ])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

fn fields() -> Vec<SchemaField> {
    let mut out = common::user_pass_fields();
    out.push(
        SchemaField::new("twoFactorAuthCode", "2FA code", "textbox", json!(""))
            .help("Only fill in the 2FA code box if you have enabled 2FA on the Libble Web Site. Otherwise just leave it empty."),
    );
    out
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "Libble",
        info,
        fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(Libble::new(&settings))),
    }
}

/// The Libble indexer.
pub struct Libble {
    base_url: String,
    credentials: Credentials,
    two_factor_code: String,
    info: IndexerInfo,
}

impl std::fmt::Debug for Libble {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Libble")
            .field("base_url", &self.base_url)
            .field("credentials", &self.credentials)
            .finish_non_exhaustive()
    }
}

fn logged_in(text: &str) -> bool {
    text.contains("logout.php")
}

/// The category of a group, from the class of its icon (`cats_music`).
fn group_categories(page: &Page, group: usize) -> Result<Vec<Category>, IndexerError> {
    let class = page
        .attr_of(group, "td.cats_col div.cat_icon", "class")?
        .map(|c| c.trim().to_string())
        .unwrap_or_default();
    let name =
        CATEGORY_CLASS.captures(&class).and_then(|c| c.get(1)).map_or(class.as_str(), |m| m.as_str()).trim();
    let id = match name {
        "music" | "libblemixtapes" => cat::AUDIO,
        "musicvideos" => cat::AUDIO_VIDEO,
        _ => cat::OTHER,
    };
    Ok(vec![common::standard(id)])
}

impl Libble {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            two_factor_code: settings.text("twoFactorAuthCode"),
            info: info(),
        }
    }

    fn request(&self, query: &SearchQuery, mut qc: Vec<(String, String)>) -> IndexerRequest {
        let term = query.sanitized_term().trim().to_string();
        common::set_param(&mut qc, "action", "advanced");
        common::set_param(&mut qc, "order_by", "time");
        common::set_param(&mut qc, "order_way", "desc");
        if !term.is_empty() {
            common::set_param(&mut qc, "searchstr", term);
        }
        for c in self.info.categories.to_tracker(&query.categories, false) {
            common::set_param(&mut qc, &format!("filter_cat[{c}]"), "1");
        }
        if let Some(page) = common::page_number(query.limit, query.offset) {
            common::set_param(&mut qc, "page", page.to_string());
        }
        let url =
            format!("{}/torrents.php?{}", self.base_url.trim_end_matches('/'), common::query_string(&qc));
        IndexerRequest::new(common::html_get(url))
    }

    fn music_params(query: &SearchQuery) -> Vec<(String, String)> {
        let present =
            |s: &Option<String>| s.as_deref().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string);
        let mut qc: Vec<(String, String)> = Vec::new();
        if let Some(artist) = present(&query.artist).filter(|a| a != "VA") {
            common::set_param(&mut qc, "artistname", artist);
        }
        if let Some(album) = present(&query.album) {
            // The year at the end of an album name is left out.
            let album = ALBUM_YEAR.replace(&album, "$1");
            common::set_param(&mut qc, "groupname", album.trim());
        }
        if let Some(label) = present(&query.label) {
            common::set_param(&mut qc, "recordlabel", label);
        }
        if let Some(year) = query.year {
            common::set_param(&mut qc, "year", year.to_string());
        }
        if let Some(genre) = present(&query.genre) {
            common::set_param(&mut qc, "taglist", genre);
            common::set_param(&mut qc, "tags_type", "0");
        }
        qc
    }

    fn group_releases(
        &self,
        page: &Page,
        group: usize,
        now: DateTime<Utc>,
        out: &mut Vec<Release>,
    ) -> Result<(), IndexerError> {
        let Some(album_link) = page.find(group, "strong > a[href*=\"torrents.php?id=\"]")? else {
            return Ok(());
        };
        let group_id = page
            .attr(album_link, "href")
            .and_then(|h| parse_util::query_argument(&h, "id"))
            .unwrap_or_default();
        if group_id.is_empty() || !group_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Ok(());
        }
        let artists: Vec<String> = page
            .find_all(group, "strong > a[href*=\"artist.php?id=\"]")?
            .into_iter()
            .map(|a| page.text(a).trim().to_string())
            .collect();
        let artist = if artists.is_empty() { "Various Artists".to_string() } else { artists.join(", ") };
        let album = page.text(album_link).trim().to_string();
        let group_title = page
            .text_of(group, "td:nth-child(4) > strong")?
            .map(|t| t.trim().to_string())
            .unwrap_or_default();
        let year = RELEASE_YEAR.find(&group_title).map(|m| m.as_str().to_string()).unwrap_or_default();
        let description = page.text_of(group, "div.tags")?.map(|t| t.trim().to_string());
        let poster_url = page.attr_of(group, ".thumbnail", "title")?.map(|t| t.trim().to_string());
        let genres: Vec<String> = description
            .as_deref()
            .map(|d| d.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect())
            .unwrap_or_default();
        let categories = group_categories(page, group)?;
        let selector = format!(
            "table#torrent_table > tbody > tr.group_torrent.groupid_{group_id}:has(a[href*=\"torrents.php?id=\"])"
        );
        for row in page.find_all(page.root(), &selector)? {
            let Some(details) = page.find(row, "a[href^=\"torrents.php?id=\"]")? else { continue };
            let info_url =
                format!("{}{}", self.base_url, page.attr(details, "href").unwrap_or_default().trim());
            let download_url = page
                .attr_of(row, "a[href^=\"torrents.php?action=download&id=\"]", "href")?
                .map(|h| format!("{}{}", self.base_url, h.trim()));
            let tags = page
                .first_child_text(details)
                .map(|t| t.trim_matches([' ', '/']).to_string())
                .unwrap_or_default();
            let seeders =
                page.text_of(row, "td:nth-child(6)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
            let leechers =
                page.text_of(row, "td:nth-child(7)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
            let title = format!("{artist} - {album} {year} {tags}").trim_matches([' ', '-']).to_string();
            let publish_date = page
                .attr_of(row, "td:nth-child(3) > span[title]", "title")?
                .and_then(|d| dates::parse_dotnet_exact(d.trim(), "MMM dd yyyy, HH:mm", now))
                .or_else(|| {
                    page.text_of(row, "td:nth-child(3)")
                        .ok()
                        .flatten()
                        .and_then(|t| dates::from_time_ago(t.trim(), now).ok())
                });
            let flag = page
                .text_of(row, "a[href^=\"torrents.php?id=\"] strong")?
                .map(|t| t.to_lowercase().trim_matches([' ', '!']).to_string())
                .unwrap_or_default();
            let (download_volume_factor, upload_volume_factor) = match flag.as_str() {
                "neutral" => (0.0, 0.0),
                "freeleech" => (0.0, 1.0),
                _ => (1.0, 1.0),
            };
            out.push(Release {
                guid: Some(info_url.clone()),
                info_url: Some(info_url),
                download_url,
                title: Some(title),
                artist: Some(artist.clone()),
                album: Some(album.clone()),
                categories: categories.clone(),
                description: description.clone(),
                size: page.text_of(row, "td:nth-child(4)")?.and_then(|s| parse_util::bytes(s.trim())),
                files: page.text_of(row, "td:nth-child(2)")?.and_then(|f| parse_util::coerce_int(&f)),
                grabs: page.text_of(row, "td:nth-child(5)")?.and_then(|g| parse_util::coerce_int(&g)),
                seeders: Some(seeders),
                peers: Some(seeders + leechers),
                download_volume_factor: Some(download_volume_factor),
                upload_volume_factor: Some(upload_volume_factor),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(259_200),
                genres: genres.clone(),
                poster_url: poster_url.clone(),
                publish_date,
                ..Release::default()
            });
        }
        Ok(())
    }
}

#[async_trait]
impl Indexer for Libble {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let request = match query.kind {
            SearchType::Music => self.request(query, Self::music_params(query)),
            SearchType::Search => self.request(query, Vec::new()),
            SearchType::Movie | SearchType::Tv | SearchType::Book => return Ok(Vec::new()),
        };
        Ok(vec![vec![vec![request]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        common::check_status(response)?;
        let page = Page::parse(&response.text(encoding_rs::UTF_8));
        let mut out = Vec::new();
        for group in page.find_all(
            page.root(),
            "table#torrent_table > tbody > tr.group:has(strong > a[href*=\"torrents.php?id=\"])",
        )? {
            self.group_releases(&page, group, now, &mut out)?;
        }
        Ok(out)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response) && !logged_in(&response.text(encoding_rs::UTF_8))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = CookieJar::default();
        let login_url = format!("{}login.php", self.base_url);
        let pairs = vec![
            ("username".to_string(), self.credentials.username.clone()),
            ("password".to_string(), self.credentials.password.clone()),
            ("code".to_string(), self.two_factor_code.clone()),
            ("keeplogged".to_string(), "1".to_string()),
            ("login".to_string(), "Login".to_string()),
        ];
        let post = HttpRequest::post(login_url.as_str())
            .form(&pairs, encoding_rs::UTF_8)
            .header("Referer", &login_url);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        let text = response.text(encoding_rs::UTF_8);
        if !logged_in(&text) {
            return Err(common::auth_failed(common::page_message(&text, "#loginform > .warning")));
        }
        Ok(jar.session())
    }
}
