//! TorrentBytes: a general private tracker, its pages in ISO-8859-1.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::Encoding;

use super::common::{self, CookieJar, Credentials, Meta, Page, Params, cat};
use crate::cardigann::is_torrent;
use crate::categories::CategoryMap;
use crate::dates;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};

/// The site's encoding; `iso-8859-1` is read as browsers read it, as windows-1252.
const ENCODING: &Encoding = encoding_rs::WINDOWS_1252;

const META: Meta = Meta {
    name: "Torrent Bytes",
    description: "A decade of TorrentBytes",
    language: "en-US",
    links: &["https://www.torrentbytes.net/"],
    legacy_links: &[],
    pagination: false,
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep, P::ImdbId], movie: &[P::Q, P::ImdbId], music: &[P::Q], book: &[] };

fn categories() -> CategoryMap {
    common::category_map(&[
        ("23", cat::TV_ANIME, Some("Anime")),
        ("52", cat::PC_MAC, Some("Apple/All")),
        ("22", cat::PC, Some("Apps/misc")),
        ("1", cat::PC, Some("Apps/PC")),
        ("28", cat::TV_FOREIGN, Some("Foreign Titles")),
        ("50", cat::CONSOLE, Some("Games/Consoles")),
        ("42", cat::PC_GAMES, Some("Games/Pack")),
        ("4", cat::PC_GAMES, Some("Games/PC")),
        ("51", cat::PC, Some("Linux/All")),
        ("31", cat::OTHER_MISC, Some("Misc")),
        ("20", cat::MOVIES_DVD, Some("Movies/DVD-R")),
        ("12", cat::MOVIES_BLURAY, Some("Movies/Full Blu-ray")),
        ("5", cat::MOVIES_HD, Some("Movies/HD")),
        ("40", cat::MOVIES, Some("Movies/Pack")),
        ("19", cat::MOVIES_SD, Some("Movies/SD")),
        ("49", cat::MOVIES_UHD, Some("Movies/UHD")),
        ("25", cat::AUDIO, Some("Music/DVDR")),
        ("48", cat::AUDIO_LOSSLESS, Some("Music/Flac")),
        ("6", cat::AUDIO_MP3, Some("Music/MP3")),
        ("43", cat::AUDIO, Some("Music/Pack")),
        ("34", cat::AUDIO_VIDEO, Some("Music/Videos")),
        ("45", cat::MOVIES_BLURAY, Some("NonScene/BRrip")),
        ("46", cat::MOVIES_HD, Some("NonScene/x264")),
        ("44", cat::MOVIES_SD, Some("NonScene/Xvid")),
        ("37", cat::TV_HD, Some("TV/BRrip")),
        ("38", cat::TV_HD, Some("TV/HD")),
        ("41", cat::TV, Some("TV/Pack")),
        ("33", cat::TV_SD, Some("TV/SD")),
        ("32", cat::TV_UHD, Some("TV/UHD")),
        ("39", cat::ADULT_X264, Some("\u{58}XX/HD")),
        ("24", cat::ADULT_IMAGESET, Some("\u{58}XX/IMGSET")),
        ("21", cat::ADULT_PACK, Some("\u{58}XX/Pack")),
        ("9", cat::ADULT_XVID, Some("\u{58}XX/SD")),
        ("29", cat::ADULT, Some("\u{58}XX/Web")),
    ])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "TorrentBytes",
        info,
        fields: common::user_pass_fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(TorrentBytes::new(&settings))),
    }
}

/// The TorrentBytes indexer.
#[derive(Debug)]
pub struct TorrentBytes {
    base_url: String,
    credentials: Credentials,
    info: IndexerInfo,
}

fn logged_in(text: &str) -> bool {
    text.contains("my.php")
}

impl TorrentBytes {
    fn new(settings: &NativeSettings) -> Self {
        Self { base_url: settings.base_url.clone(), credentials: Credentials::of(settings), info: info() }
    }

    fn request(&self, term: &str, categories: &[u32], imdb: Option<String>) -> IndexerRequest {
        let mut qc: Vec<(String, String)> = vec![("incldead".into(), "1".into())];
        match imdb.filter(|i| !i.trim().is_empty()) {
            Some(imdb) => {
                qc.push(("search".into(), imdb));
                // Searched in the descriptions.
                qc.push(("sc".into(), "2".into()));
            }
            None => {
                qc.push(("search".into(), term.to_string()));
                // Searched in the titles.
                qc.push(("sc".into(), "1".into()));
            }
        }
        for c in self.info.categories.to_tracker(categories, false) {
            qc.push((format!("c{c}"), "1".into()));
        }
        let url = format!("{}/browse.php?{}", self.base_url.trim_end_matches('/'), common::query_string(&qc));
        IndexerRequest::new(common::html_get(url))
    }

    fn release(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Result<Option<Release>, IndexerError> {
        let Some(link) = page.find(row, "td:nth-of-type(2) a:nth-of-type(2)")? else { return Ok(None) };
        let info_url = format!("{}{}", self.base_url, page.attr(link, "href").unwrap_or_default());
        // The title attribute holds the name when the text of the link is cut short.
        let title = page
            .attr(link, "title")
            .filter(|t| !t.trim().is_empty())
            .or_else(|| page.first_child_text(link).map(|t| t.trim().to_string()))
            .unwrap_or_default();
        if title.trim().is_empty() {
            return Ok(None);
        }
        let categories = match page.attr_of(row, "td:nth-of-type(1) a", "href")? {
            Some(href) => self.info.categories.from_tracker(href.get(15..).unwrap_or("")),
            None => Vec::new(),
        };
        let download_url = format!(
            "{}{}",
            self.base_url,
            page.attr_of(row, "td:nth-of-type(2) a", "href")?.unwrap_or_default()
        );
        let added = page.text_of(row, "td:nth-of-type(5)")?.unwrap_or_default();
        let publish_date = dates::parse_dotnet_exact(added.trim(), "yyyy-MM-ddHH:mm:ss", now);
        let size = page.text_of(row, "td:nth-of-type(7)")?.and_then(|t| parse_util::bytes(t.trim()));
        let seeders = page
            .text_of(row, "td:nth-of-type(9)")?
            .and_then(|t| parse_util::coerce_int(t.trim()))
            .unwrap_or(0);
        let leechers = page
            .text_of(row, "td:nth-of-type(10)")?
            .and_then(|t| parse_util::coerce_int(t.trim()))
            .unwrap_or(0);
        let files = page.text_of(row, "td:nth-child(3)")?.and_then(|t| parse_util::coerce_int(&t));
        let grabs = page
            .text_of(row, "td:nth-child(8)")?
            .filter(|g| g != "----")
            .and_then(|g| parse_util::coerce_int(&g));
        let freeleech = page.find(row, "font[color=\"green\"]:contains(\"F\"):contains(\"L\")")?.is_some();
        Ok(Some(Release {
            guid: Some(info_url.clone()),
            info_url: Some(info_url),
            description: Some(title.clone()),
            title: Some(title),
            categories,
            download_url: Some(download_url),
            publish_date,
            size,
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            files,
            grabs,
            download_volume_factor: Some(if freeleech { 0.0 } else { 1.0 }),
            upload_volume_factor: Some(1.0),
            ..Release::default()
        }))
    }
}

#[async_trait]
impl Indexer for TorrentBytes {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = query.sanitized_term();
        let request = match query.kind {
            SearchType::Movie => self.request(&term, &query.categories, query.full_imdb_id()),
            SearchType::Tv => {
                let tv = format!("{term} {}", query.episode_search_string()).trim().to_string();
                self.request(&tv, &query.categories, query.full_imdb_id())
            }
            SearchType::Music | SearchType::Search => self.request(&term, &query.categories, None),
            SearchType::Book => return Ok(Vec::new()),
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
        let page = Page::parse(&response.text(ENCODING));
        let mut out = Vec::new();
        for row in
            page.find_all(page.root(), "table > tbody:has(tr > td.colhead) > tr:not(:has(td.colhead))")?
        {
            // A search without results still has a table, with an empty row.
            let Some(release) = self.release(&page, row, now)? else { break };
            out.push(release);
        }
        Ok(out)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response) && !logged_in(&response.text(ENCODING))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = CookieJar::default();
        let login_url = format!("{}takelogin.php", self.base_url);
        let pairs = vec![
            ("username".to_string(), self.credentials.username.clone()),
            ("password".to_string(), self.credentials.password.clone()),
            ("returnto".to_string(), "/".to_string()),
            ("login".to_string(), "Log in!".to_string()),
        ];
        let post = HttpRequest::post(login_url.as_str()).form(&pairs, ENCODING).header("Referer", &login_url);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        let text = response.text(ENCODING);
        if !logged_in(&text) {
            return Err(common::auth_failed(common::page_message(&text, "td.embedded")));
        }
        Ok(jar.session())
    }
}
