//! PreToMe: a ratioless 0day and general tracker, with a PIN besides the password. Its
//! categories are a category and a tag (`cat[]=7&tags=x264`).

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::Encoding;
use serde_json::json;

use super::common::{self, CookieJar, Credentials, Meta, Page, Params, cat};
use crate::cardigann::is_torrent;
use crate::categories::CategoryMap;
use crate::dates;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

/// The site's encoding; `iso-8859-1` is read as browsers read it, as windows-1252.
const ENCODING: &Encoding = encoding_rs::WINDOWS_1252;

/// More tags than this in one search strain the site; they are left out then.
const MAX_TAGS: usize = 7;

const META: Meta = Meta {
    name: "PreToMe",
    description: "PreToMe is a ratioless 0Day/General tracker.",
    language: "en-US",
    links: &["https://pretome.info/"],
    legacy_links: &[],
    pagination: false,
};

const PARAMS: Params = Params {
    tv: &[P::Q, P::Season, P::Ep, P::ImdbId],
    movie: &[P::Q, P::ImdbId],
    music: &[P::Q],
    book: &[P::Q],
};

fn categories() -> CategoryMap {
    common::category_map(&[
        ("cat[]=22", cat::PC, Some("Applications")),
        ("cat[]=22&tags=Windows", cat::PC_0DAY, Some("Applications/Windows")),
        ("cat[]=22&tags=MAC", cat::PC_MAC, Some("Applications/MAC")),
        ("cat[]=22&tags=Linux", cat::PC, Some("Applications/Linux")),
        ("cat[]=27", cat::BOOKS_EBOOK, Some("Ebooks")),
        ("cat[]=4", cat::CONSOLE, Some("Games")),
        ("cat[]=4&tags=PC", cat::PC_GAMES, Some("Games/PC")),
        ("cat[]=4&tags=RIP", cat::PC_GAMES, Some("Games/RIP")),
        ("cat[]=4&tags=ISO", cat::PC_GAMES, Some("Games/ISO")),
        ("cat[]=4&tags=XBOX360", cat::CONSOLE_XBOX360, Some("Games/XBOX360")),
        ("cat[]=4&tags=PS3", cat::CONSOLE_PS3, Some("Games/PS3")),
        ("cat[]=4&tags=Wii", cat::CONSOLE_WII, Some("Games/Wii")),
        ("cat[]=4&tags=PSP", cat::CONSOLE_PSP, Some("Games/PSP")),
        ("cat[]=4&tags=GAMES-NSW", cat::CONSOLE_OTHER, Some("Games/NSW")),
        ("cat[]=4&tags=NDS", cat::CONSOLE_NDS, Some("Games/NDS")),
        ("cat[]=4&tags=Xbox", cat::CONSOLE_XBOX, Some("Games/Xbox")),
        ("cat[]=4&tags=NSW", cat::CONSOLE_OTHER, Some("Games/NSW")),
        ("cat[]=4&tags=PS2", cat::CONSOLE_OTHER, Some("Games/PS2")),
        ("cat[]=31", cat::OTHER, Some("Miscellaneous")),
        ("cat[]=31&tags=Ebook", cat::BOOKS_EBOOK, Some("Miscellaneous/Ebook")),
        ("cat[]=31&tags=RARFiX", cat::OTHER, Some("Miscellaneous/RARFiX")),
        ("cat[]=19", cat::MOVIES, Some("Movies")),
        ("cat[]=19&tags=x264", cat::MOVIES_HD, Some("Movies/x264")),
        ("cat[]=19&tags=720p", cat::MOVIES_HD, Some("Movies/720p")),
        ("cat[]=19&tags=XviD", cat::MOVIES_SD, Some("Movies/XviD")),
        ("cat[]=19&tags=BluRay", cat::MOVIES_HD, Some("Movies/BluRay")),
        ("cat[]=19&tags=DVDRiP", cat::MOVIES_SD, Some("Movies/DVDRiP")),
        ("cat[]=19&tags=1080p", cat::MOVIES_HD, Some("Movies/1080p")),
        ("cat[]=19&tags=DVD", cat::MOVIES_SD, Some("Movies/DVD")),
        ("cat[]=19&tags=DVDR", cat::MOVIES_SD, Some("Movies/DVDR")),
        ("cat[]=19&tags=WMV", cat::MOVIES, Some("Movies/WMV")),
        ("cat[]=19&tags=CAM", cat::MOVIES, Some("Movies/CAM")),
        ("cat[]=19&tags=2160p", cat::MOVIES_UHD, Some("Movies/2160p")),
        ("cat[]=19&tags=DolbyVision", cat::MOVIES, Some("Movies/DolbyVision")),
        ("cat[]=19&tags=x265", cat::MOVIES_HD, Some("Movies/x265")),
        ("cat[]=6", cat::AUDIO, Some("Music")),
        ("cat[]=6&tags=MP3", cat::AUDIO_MP3, Some("Music/MP3")),
        ("cat[]=6&tags=V2", cat::AUDIO_MP3, Some("Music/V2")),
        ("cat[]=6&tags=FLAC", cat::AUDIO_LOSSLESS, Some("Music/FLAC")),
        ("cat[]=6&tags=320kbps", cat::AUDIO_MP3, Some("Music/320kbps")),
        ("cat[]=52", cat::TV_SPORT, Some("Sport")),
        ("cat[]=52&tags=1080p", cat::TV_SPORT, Some("Sport/1080p")),
        ("cat[]=52&tags=720p", cat::TV_SPORT, Some("Sport/720p")),
        ("cat[]=52&tags=2160p", cat::TV_SPORT, Some("Sport/2160p")),
        ("cat[]=7", cat::TV, Some("TV")),
        ("cat[]=7&tags=x264", cat::TV_HD, Some("TV/x264")),
        ("cat[]=7&tags=720p", cat::TV_HD, Some("TV/720p")),
        ("cat[]=7&tags=HDTV", cat::TV_HD, Some("TV/HDTV")),
        ("cat[]=7&tags=XviD", cat::TV_SD, Some("TV/XviD")),
        ("cat[]=7&tags=BluRay", cat::TV_HD, Some("TV/BluRay")),
        ("cat[]=7&tags=DVDRiP", cat::TV_SD, Some("TV/DVDRiP")),
        ("cat[]=7&tags=DVD", cat::TV_SD, Some("TV/DVD")),
        ("cat[]=7&tags=Documentary", cat::TV_DOCUMENTARY, Some("TV/Documentary")),
        ("cat[]=7&tags=PDTV", cat::TV_SD, Some("TV/PDTV")),
        ("cat[]=7&tags=HD-DVD", cat::TV_SD, Some("TV/HD-DVD")),
        ("cat[]=7&tags=1080p", cat::TV_HD, Some("TV/1080p")),
        ("cat[]=7&tags=2160p", cat::TV_UHD, Some("TV/2160p")),
        ("cat[]=7&tags=DolbyVision", cat::TV_UHD, Some("TV/DolbyVision")),
        ("cat[]=7&tags=x265", cat::TV_HD, Some("TV/x265")),
        ("cat[]=51", cat::ADULT, Some("\u{58}XX")),
        ("cat[]=51&tags=XviD", cat::ADULT_XVID, Some("\u{58}XX/XviD")),
        ("cat[]=51&tags=DVDRiP", cat::ADULT_DVD, Some("\u{58}XX/DVDRiP")),
        ("cat[]=51&tags=1080p", cat::ADULT_X264, Some("\u{58}XX/1080p")),
        ("cat[]=51&tags=2160p", cat::ADULT_UHD, Some("\u{58}XX/2160p")),
        ("cat[]=51&tags=720p", cat::ADULT_X264, Some("\u{58}XX/720p")),
        ("cat[]=51&tags=VR180", cat::ADULT_OTHER, Some("\u{58}XX/VR180")),
        ("cat[]=51&tags=x264", cat::ADULT_X264, Some("\u{58}XX/x264")),
        ("cat[]=51&tags=x265", cat::ADULT_X264, Some("\u{58}XX/x265")),
        ("cat[]=51&tags=\u{58}XX-VR180", cat::ADULT_OTHER, Some("\u{58}XX/VR180")),
    ])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

fn fields() -> Vec<SchemaField> {
    let mut out = common::user_pass_fields();
    out.push(SchemaField::new("pin", "Pin", "password", json!("")).help("Site Pin").secret());
    out
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    let mut out = common::validate_user_pass(settings);
    out.extend(required(settings, &[("pin", "Pin")]));
    out
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "PreToMe",
        info,
        fields,
        validate,
        build: |settings| Ok(Arc::new(PreToMe::new(&settings))),
    }
}

/// The PreToMe indexer.
pub struct PreToMe {
    base_url: String,
    credentials: Credentials,
    pin: String,
    info: IndexerInfo,
}

impl std::fmt::Debug for PreToMe {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PreToMe")
            .field("base_url", &self.base_url)
            .field("credentials", &self.credentials)
            .finish_non_exhaustive()
    }
}

fn logged_in(text: &str) -> bool {
    text.contains("logout.php")
}

impl PreToMe {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            pin: settings.text("pin"),
            info: info(),
        }
    }

    fn request(&self, term: &str, categories: &[u32], imdb: Option<String>) -> IndexerRequest {
        // Searched in the titles.
        let mut pairs: Vec<(String, String)> = vec![("st".into(), "1".into())];
        match imdb.filter(|i| !i.trim().is_empty()) {
            Some(imdb) => {
                pairs.push(("search".into(), imdb));
                // And in the descriptions.
                pairs.push(("sd".into(), "1".into()));
            }
            None => pairs.push(("search".into(), term.to_string())),
        }
        let mut cat_groups: Vec<String> = Vec::new();
        let mut tag_groups: Vec<String> = Vec::new();
        for tracker in self.info.categories.to_tracker(categories, false) {
            let mut parts = tracker.split('&');
            if let Some(cat) = parts.next().and_then(|c| c.split('=').nth(1))
                && !cat_groups.iter().any(|c| c == cat)
            {
                cat_groups.push(cat.to_string());
            }
            if let Some(tag) = parts.next().and_then(|t| t.split('=').nth(1))
                && !tag_groups.iter().any(|t| t == tag)
            {
                tag_groups.push(tag.to_string());
            }
        }
        for cat in cat_groups {
            pairs.push(("cat[]".into(), cat));
        }
        if tag_groups.len() < MAX_TAGS {
            // With tags, any of them; without, all, as "any" of none gives random results.
            let match_mode = if tag_groups.is_empty() { "all" } else { "any" };
            pairs.push(("tags".into(), tag_groups.join(",")));
            pairs.push(("tf".into(), match_mode.into()));
        }
        let mut req =
            common::html_get(format!("{}browse.php?{}", self.base_url, common::query_string(&pairs)));
        req.follow_redirects = false;
        IndexerRequest::new(req)
    }

    fn release(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Result<Option<Release>, IndexerError> {
        let Some(details) = page.find(row, "a[href^=\"details.php?id=\"]")? else { return Ok(None) };
        let title = page.attr(details, "title");
        let info_url = format!("{}{}", self.base_url, page.attr(details, "href").unwrap_or_default());
        let download_url = format!(
            "{}{}",
            self.base_url,
            page.attr_of(row, "a[href^=\"download.php\"]", "href")?.unwrap_or_default()
        );
        let added = match page.find(row, "td:nth-of-type(6)")? {
            Some(td) => page.text_with_breaks(td).trim().to_string(),
            None => String::new(),
        };
        let seeders =
            page.text_of(row, "td:nth-of-type(10)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
        let leechers =
            page.text_of(row, "td:nth-of-type(11)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
        let category = page
            .attr_of(row, "td:nth-of-type(1) a[href^=\"browse.php\"]", "href")?
            .and_then(|href| href.rsplit('?').next().map(str::to_string))
            .unwrap_or_default();
        Ok(Some(Release {
            guid: Some(info_url.clone()),
            info_url: Some(info_url),
            download_url: Some(download_url),
            title,
            categories: self.info.categories.from_tracker(&category),
            publish_date: dates::from_time_ago(&added, now).ok(),
            size: page.text_of(row, "td:nth-of-type(8)")?.and_then(|s| parse_util::bytes(&s)),
            files: page.text_of(row, "td:nth-of-type(4)")?.and_then(|f| parse_util::coerce_int(&f)),
            grabs: page.text_of(row, "td:nth-of-type(9)")?.and_then(|g| parse_util::coerce_int(&g)),
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            // Ratioless.
            download_volume_factor: Some(0.0),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(0.75),
            minimum_seed_time: Some(216_000),
            ..Release::default()
        }))
    }
}

#[async_trait]
impl Indexer for PreToMe {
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
            SearchType::Music | SearchType::Book | SearchType::Search => {
                self.request(&term, &query.categories, None)
            }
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
        for row in page.find_all(page.root(), "table > tbody > tr.browse")? {
            if let Some(release) = self.release(&page, row, now)? {
                out.push(release);
            }
        }
        Ok(out)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response) && (response.redirected() || !logged_in(&response.text(ENCODING)))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = CookieJar::default();
        let landing = common::auth_request(
            HttpRequest::get(format!("{}login.php", self.base_url)),
            self.rate_limit(),
            session,
        );
        common::send_auth(session, &landing, &mut jar).await?;
        let pairs = vec![
            ("username".to_string(), self.credentials.username.clone()),
            ("password".to_string(), self.credentials.password.clone()),
            ("login_pin".to_string(), self.pin.clone()),
            ("returnto".to_string(), "%2F".to_string()),
            ("login".to_string(), "Login".to_string()),
        ];
        let post = HttpRequest::post(format!("{}takelogin.php", self.base_url)).form(&pairs, ENCODING);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        let text = response.text(ENCODING);
        if response.body.is_empty() {
            return Err(IndexerError::Auth("Authentication failed. Reason: empty response.".into()));
        }
        if !logged_in(&text) {
            return Err(common::auth_failed(common::page_message(
                &text,
                "table.body_table font[color~=\"red\"]",
            )));
        }
        Ok(jar.session())
    }
}
