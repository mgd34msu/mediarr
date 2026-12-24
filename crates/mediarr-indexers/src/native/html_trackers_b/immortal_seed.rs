//! ImmortalSeed: a private tracker for movies, TV and general content.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;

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
use crate::service::SchemaField;

static SEPARATORS: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"[ -._]+").unwrap_or_else(|e| panic!("{e}")));
static DATE_ADDED: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"\d{4}-\d{2}-\d{2} \d{2}:\d{2} [AaPp][Mm]").unwrap_or_else(|e| panic!("{e}"))
});

const META: Meta = Meta {
    name: "ImmortalSeed",
    description: "ImmortalSeed (iS) is a Private Torrent Tracker for MOVIES / TV / GENERAL",
    language: "en-US",
    links: &["https://immortalseed.me/"],
    legacy_links: &[],
    pagination: false,
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[P::Q], book: &[P::Q] };

fn categories() -> CategoryMap {
    common::category_map(&[
        ("3", cat::OTHER, Some("Nuked")),
        ("32", cat::TV_ANIME, Some("Anime")),
        ("23", cat::PC, Some("Apps")),
        ("35", cat::AUDIO_AUDIOBOOK, Some("Audiobooks")),
        ("31", cat::TV, Some("Childrens/Cartoons")),
        ("54", cat::TV_DOCUMENTARY, Some("Documentary - HD")),
        ("53", cat::TV_DOCUMENTARY, Some("Documentary - SD")),
        ("22", cat::BOOKS_EBOOK, Some("Ebooks")),
        ("41", cat::BOOKS_COMICS, Some("Comics")),
        ("46", cat::BOOKS_MAGS, Some("Magazines")),
        ("25", cat::PC_GAMES, Some("Games")),
        ("61", cat::CONSOLE_NDS, Some("Games Nintendo")),
        ("26", cat::PC_GAMES, Some("Games-PC ISO")),
        ("28", cat::CONSOLE_PS4, Some("Games-PSx")),
        ("29", cat::CONSOLE_XBOX, Some("Games Xbox")),
        ("49", cat::PC_MOBILE_OTHER, Some("Mobile")),
        ("51", cat::PC_MOBILE_ANDROID, Some("Android")),
        ("50", cat::PC_MOBILE_IOS, Some("IOS")),
        ("52", cat::PC_0DAY, Some("Windows")),
        ("59", cat::MOVIES_UHD, Some("Movies-4k")),
        ("60", cat::MOVIES_FOREIGN, Some("Non-English 4k Movies")),
        ("16", cat::MOVIES_HD, Some("Movies HD")),
        ("18", cat::MOVIES_FOREIGN, Some("Movies HD Non-English")),
        ("17", cat::MOVIES_SD, Some("TS/CAM/PPV")),
        ("34", cat::MOVIES_FOREIGN, Some("Movies Low Def Non-English")),
        ("62", cat::MOVIES, Some("Movies-Packs")),
        ("14", cat::MOVIES_SD, Some("Movies-SD")),
        ("33", cat::MOVIES_FOREIGN, Some("Movies SD Non-English")),
        ("30", cat::AUDIO_OTHER, Some("Music")),
        ("37", cat::AUDIO_LOSSLESS, Some("FLAC")),
        ("36", cat::AUDIO_MP3, Some("MP3")),
        ("39", cat::AUDIO_OTHER, Some("Music Other")),
        ("38", cat::AUDIO_VIDEO, Some("Music Video")),
        ("45", cat::OTHER, Some("Other")),
        ("7", cat::TV_SPORT, Some("Sports Tv")),
        ("44", cat::TV_SPORT, Some("Sports Fitness-Instructional")),
        ("58", cat::TV_SPORT, Some("Olympics")),
        ("67", cat::TV_SPORT, Some("World Cup")),
        ("47", cat::TV_SD, Some("TV - 480p")),
        ("64", cat::TV_UHD, Some("TV - 4K")),
        ("8", cat::TV_HD, Some("TV - High Definition")),
        ("48", cat::TV_SD, Some("TV - Standard Definition - x264")),
        ("9", cat::TV_SD, Some("TV - Standard Definition - XviD")),
        ("63", cat::TV_UHD, Some("TV Season Packs - 4K")),
        ("4", cat::TV_HD, Some("TV Season Packs - HD")),
        ("6", cat::TV_SD, Some("TV Season Packs - SD")),
    ])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

fn fields() -> Vec<SchemaField> {
    let mut out = common::user_pass_fields();
    out.push(common::checkbox("freeleechOnly", "Freeleech Only", "Show freeleech releases only"));
    out
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "ImmortalSeed",
        info,
        fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(ImmortalSeed::new(&settings))),
    }
}

/// The ImmortalSeed indexer.
#[derive(Debug)]
pub struct ImmortalSeed {
    base_url: String,
    credentials: Credentials,
    freeleech_only: bool,
    info: IndexerInfo,
}

impl ImmortalSeed {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            freeleech_only: settings.bool("freeleechOnly"),
            info: info(),
        }
    }

    fn request(&self, term: &str, categories: &[u32]) -> IndexerRequest {
        let mut qc: Vec<(String, String)> = vec![
            ("category".into(), "0".into()),
            ("include_dead_torrents".into(), "yes".into()),
            ("sort".into(), "added".into()),
            ("order".into(), "desc".into()),
        ];
        let term = SEPARATORS.replace_all(term, " ").trim().to_string();
        if !term.is_empty() {
            common::set_param(&mut qc, "do", "search");
            common::set_param(&mut qc, "keywords", term);
            common::set_param(&mut qc, "search_type", "t_name");
        }
        let cats = self.info.categories.to_tracker(categories, false);
        if !cats.is_empty() {
            common::set_param(&mut qc, "selectedcats2", cats.join(","));
        }
        IndexerRequest::new(common::html_get(format!(
            "{}browse.php?{}",
            self.base_url,
            common::query_string(&qc)
        )))
    }

    fn release(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Result<Option<Release>, IndexerError> {
        let download_volume_factor = if page
            .find(row, "img[title^=\"Free Torrent\"], img[title^=\"Sitewide Free Torrent\"]")?
            .is_some()
        {
            0.0
        } else if page.find(row, "img[title^=\"Silver Torrent\"]")?.is_some() {
            0.5
        } else {
            1.0
        };
        if self.freeleech_only && download_volume_factor != 0.0 {
            return Ok(None);
        }
        // The details link has the name cut short when it is long; the tooltip has it whole.
        let details = page.find(row, "div > a[href*=\"details.php?id=\"]")?;
        let title_node = page.find(row, ".tooltip-content > div:nth-of-type(1)")?.or(details);
        let title = title_node.map(|n| page.text(n).trim().to_string());
        let description = page
            .text_of(row, ".tooltip-content > div:nth-of-type(2)")?
            .map(|d| d.replace('|', ",").replace(' ', "").trim().to_string());
        let info_url =
            details.and_then(|d| page.attr(d, "href")).map(|h| common::resolve(&self.base_url, &h));
        let download_url = page
            .attr_of(row, "a[href*=\"download.php\"]", "href")?
            .map(|h| common::resolve(&self.base_url, &h));
        let seeders =
            page.text_of(row, "td:nth-of-type(7)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
        let leechers = page
            .text_of(row, "td:nth-of-type(8)")?
            .and_then(|s| parse_util::coerce_int(s.trim()))
            .unwrap_or(0);
        let category = page
            .attr_of(row, "td:nth-of-type(1) a", "href")?
            .and_then(|href| parse_util::query_argument(&href, "category"))
            .unwrap_or_default();
        let added = page.text_of(row, "td:nth-of-type(2) > div:last-child")?.unwrap_or_default();
        let publish_date = DATE_ADDED
            .find(added.trim())
            .and_then(|m| dates::parse_dotnet_exact(m.as_str(), "yyyy-MM-dd hh:mm tt", now));
        let double_upload = page.find(row, "img[title^=\"x2 Torrent\"]")?.is_some();
        Ok(Some(Release {
            guid: info_url.clone(),
            info_url,
            download_url,
            title,
            description,
            categories: self.info.categories.from_tracker(&category),
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            size: page.text_of(row, "td:nth-of-type(5)")?.and_then(|s| parse_util::bytes(s.trim())),
            grabs: page.text_of(row, "td:nth-child(6)")?.and_then(|g| parse_util::coerce_int(&g)),
            download_volume_factor: Some(download_volume_factor),
            upload_volume_factor: Some(if double_upload { 2.0 } else { 1.0 }),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(86_400),
            publish_date,
            ..Release::default()
        }))
    }
}

#[async_trait]
impl Indexer for ImmortalSeed {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        Duration::from_secs(5)
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = query.sanitized_term();
        let term = match query.kind {
            SearchType::Tv => format!("{term} {}", query.episode_search_string()).trim().to_string(),
            SearchType::Movie | SearchType::Music | SearchType::Book | SearchType::Search => term,
        };
        Ok(vec![vec![vec![self.request(&term, &query.categories)]]])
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
        for row in
            page.find_all(page.root(), "table#sortabletable > tbody > tr:has(a[href*=\"details.php?id=\"])")?
        {
            if let Some(release) = self.release(&page, row, now)? {
                out.push(release);
            }
        }
        Ok(out)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response) && !response.text(encoding_rs::UTF_8).contains("logout.php")
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = CookieJar::default();
        let pairs = vec![
            ("username".to_string(), self.credentials.username.clone()),
            ("password".to_string(), self.credentials.password.clone()),
        ];
        let post =
            HttpRequest::post(format!("{}takelogin.php", self.base_url)).form(&pairs, encoding_rs::UTF_8);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        if !response.text(encoding_rs::UTF_8).contains("logout.php") {
            return Err(IndexerError::Auth("ImmortalSeed Auth Failed".into()));
        }
        Ok(jar.session())
    }
}
