//! XSpeeds: a private tracker for movies, TV and general content.

use std::sync::{Arc, LazyLock};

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
static DATE_ADDED: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\d{2}-\d{2}-\d{4} \d{2}:\d{2}").unwrap_or_else(|e| panic!("{e}")));

const META: Meta = Meta {
    name: "XSpeeds",
    description: "XSpeeds (XS) is a Private Torrent Tracker for MOVIES / TV / GENERAL",
    language: "en-US",
    links: &["https://www.xspeeds.eu/"],
    legacy_links: &[],
    pagination: false,
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[P::Q], book: &[P::Q] };

fn categories() -> CategoryMap {
    common::category_map(&[
        ("70", cat::TV_ANIME, Some("Anime")),
        ("113", cat::TV_ANIME, Some("Anime Boxsets")),
        ("112", cat::MOVIES_OTHER, Some("Anime Movies")),
        ("111", cat::MOVIES_OTHER, Some("Anime TV")),
        ("150", cat::PC, Some("Apps")),
        ("153", cat::BOOKS, Some("Books")),
        ("154", cat::AUDIO_AUDIOBOOK, Some("Books Audiobooks")),
        ("155", cat::BOOKS, Some("Books eBooks & Magazines")),
        ("68", cat::MOVIES_OTHER, Some("Cams/TS")),
        ("140", cat::TV_DOCUMENTARY, Some("Documentary")),
        ("10", cat::MOVIES_DVD, Some("DVDR")),
        ("109", cat::MOVIES_BLURAY, Some("DVDR Bluray Disc")),
        ("131", cat::TV_SPORT, Some("Fighting")),
        ("134", cat::TV_SPORT, Some("Fighting Boxing")),
        ("133", cat::TV_SPORT, Some("Fighting MMA")),
        ("132", cat::TV_SPORT, Some("Fighting Wrestling")),
        ("72", cat::MOVIES_FOREIGN, Some("Foreign")),
        ("116", cat::TV_FOREIGN, Some("Foreign Boxsets")),
        ("114", cat::MOVIES_FOREIGN, Some("Foreign Movies")),
        ("115", cat::TV_FOREIGN, Some("Foreign TV")),
        ("103", cat::CONSOLE_OTHER, Some("Games Console")),
        ("105", cat::CONSOLE_OTHER, Some("Games Console Nintendo")),
        ("104", cat::CONSOLE_PS4, Some("Games Console Playstation")),
        ("106", cat::CONSOLE_XBOX, Some("Games Console XBOX")),
        ("6", cat::PC_GAMES, Some("Games PC")),
        ("108", cat::PC, Some("Games PC Linux")),
        ("107", cat::PC_MAC, Some("Games PC Mac")),
        ("11", cat::MOVIES, Some("Movie Boxsets")),
        ("118", cat::MOVIES_UHD, Some("Movie Boxsets 4K")),
        ("162", cat::MOVIES_HD, Some("Movie Boxsets AV1")),
        ("143", cat::MOVIES_HD, Some("Movie Boxsets HD")),
        ("119", cat::MOVIES_HD, Some("Movie Boxsets HEVC")),
        ("144", cat::MOVIES_SD, Some("Movie Boxsets SD")),
        ("12", cat::MOVIES, Some("Movies")),
        ("117", cat::MOVIES_UHD, Some("Movies 4K")),
        ("163", cat::MOVIES_HD, Some("Movies AV1")),
        ("145", cat::MOVIES_HD, Some("Movies HD")),
        ("100", cat::MOVIES_HD, Some("Movies HEVC")),
        ("146", cat::MOVIES_SD, Some("Movies SD")),
        ("13", cat::AUDIO, Some("Music")),
        ("135", cat::AUDIO_LOSSLESS, Some("Music FLAC")),
        ("151", cat::AUDIO, Some("Music Karaoke")),
        ("136", cat::AUDIO, Some("Music Boxset")),
        ("148", cat::AUDIO_VIDEO, Some("Music Videos")),
        ("9", cat::OTHER, Some("Other")),
        ("125", cat::OTHER, Some("Other Pictures")),
        ("54", cat::TV_OTHER, Some("Other Soaps")),
        ("83", cat::TV_OTHER, Some("Other Specials")),
        ("166", cat::PC_MAC, Some("Apps MacOS")),
        ("167", cat::MOVIES, Some("Weekend Deluxe 4K pack")),
        ("139", cat::TV, Some("TOTM (Freeleech)")),
        ("138", cat::TV, Some("TOTW (x2 upload)")),
        ("139", cat::MOVIES, Some("TOTM (Freeleech)")),
        ("138", cat::MOVIES, Some("TOTW (x2 upload)")),
        ("20", cat::TV_SPORT, Some("Sports")),
        ("88", cat::TV_SPORT, Some("Sports/Football")),
        ("86", cat::TV_SPORT, Some("Sports/MotorSports")),
        ("89", cat::TV_SPORT, Some("Sports/Olympics")),
        ("126", cat::TV, Some("TV")),
        ("127", cat::TV_UHD, Some("TV 4K")),
        ("164", cat::TV_HD, Some("TV AV1")),
        ("129", cat::TV_HD, Some("TV HD")),
        ("130", cat::TV_HD, Some("TV HEVC")),
        ("128", cat::TV_SD, Some("TV SD")),
        ("149", cat::TV, Some("TV Specials")),
        ("21", cat::TV_SD, Some("TV Boxsets")),
        ("120", cat::TV_UHD, Some("TV Boxset 4K")),
        ("165", cat::TV_UHD, Some("TV Boxset AV1")),
        ("76", cat::TV_HD, Some("TV Boxset HD")),
        ("97", cat::TV_HD, Some("TV Boxset HEVC")),
        ("147", cat::TV_SD, Some("TV Boxset SD")),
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
        implementation: "XSpeeds",
        info,
        fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(XSpeeds::new(&settings))),
    }
}

/// The XSpeeds indexer.
#[derive(Debug)]
pub struct XSpeeds {
    base_url: String,
    credentials: Credentials,
    freeleech_only: bool,
    info: IndexerInfo,
}

fn logged_in(text: &str) -> bool {
    text.contains("logout.php")
}

impl XSpeeds {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            freeleech_only: settings.bool("freeleechOnly"),
            info: info(),
        }
    }

    fn request(&self, term: &str, categories: &[u32]) -> IndexerRequest {
        // The site searches one category at a time; more than one searches all of them.
        let cats = self.info.categories.to_tracker(categories, false);
        let category = if cats.len() == 1 { cats[0].clone() } else { "0".to_string() };
        let mut qc: Vec<(String, String)> = vec![
            ("category".into(), category),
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
        let details = page.find(row, "div > a[href*=\"details.php?id=\"]")?;
        let title = details.map(|d| page.text(d).trim().to_string());
        let info_url =
            details.and_then(|d| page.attr(d, "href")).map(|h| common::resolve(&self.base_url, &h));
        let download_url = page
            .attr_of(row, "a[href*=\"download.php\"]", "href")?
            .map(|h| common::resolve(&self.base_url, &h));
        let description = page
            .text_of(row, ".tooltip-content > div:nth-of-type(2)")?
            .map(|d| d.replace('|', ",").replace(' ', "").trim().to_string());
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
            .and_then(|m| dates::parse_dotnet_exact(m.as_str(), "dd-MM-yyyy HH:mm", now));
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
            minimum_seed_time: Some(259_200),
            publish_date,
            ..Release::default()
        }))
    }
}

#[async_trait]
impl Indexer for XSpeeds {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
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
        !is_torrent(response) && !logged_in(&response.text(encoding_rs::UTF_8))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = CookieJar::default();
        let landing_url = format!("{}login.php", self.base_url);
        let landing =
            common::auth_request(HttpRequest::get(landing_url.as_str()), self.rate_limit(), session);
        common::send_auth(session, &landing, &mut jar).await?;
        let pairs = vec![
            ("username".to_string(), self.credentials.username.clone()),
            ("password".to_string(), self.credentials.password.clone()),
        ];
        let post = HttpRequest::post(format!("{}takelogin.php", self.base_url))
            .form(&pairs, encoding_rs::UTF_8)
            .header("Referer", &landing_url);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        let text = response.text(encoding_rs::UTF_8);
        if !logged_in(&text) {
            let clean = |m: String| m.replace("\n\t", " ");
            let message = common::page_message(&text, ".left_side table:nth-of-type(1) tr:nth-of-type(2)")
                .map(clean)
                .or_else(|| common::page_message(&text, "div.notification-body").map(clean));
            return Err(common::auth_failed(message));
        }
        Ok(jar.session())
    }
}
