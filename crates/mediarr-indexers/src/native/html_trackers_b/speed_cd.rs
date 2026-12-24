//! SpeedCD: a general private tracker whose searches are paths (`/browse/43/q/term`).

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;

use super::common::{self, CookieJar, Credentials, Meta, Page, Params, cat};
use crate::cardigann::encoding;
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

/// The login token, in the answer of the first login step: `name=\"a\" value=\"…\"`.
static TOKEN: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r#"name=\\"a\\" value=\\"([^"]+)\\""#).unwrap_or_else(|e| panic!("{e}")));
static REQUEST_TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)\[REQ(UEST)?\]").unwrap_or_else(|e| panic!("{e}")));

const META: Meta = Meta {
    name: "SpeedCD",
    description: "Your home now!",
    language: "en-US",
    links: &["https://speed.cd/", "https://speed.click/", "https://speeders.me/"],
    legacy_links: &[],
    pagination: true,
};

const PARAMS: Params = Params {
    tv: &[P::Q, P::Season, P::Ep, P::ImdbId],
    movie: &[P::Q, P::ImdbId],
    music: &[P::Q],
    book: &[P::Q],
};

fn categories() -> CategoryMap {
    common::category_map(&[
        ("1", cat::MOVIES_OTHER, Some("Movies/XviD")),
        ("42", cat::MOVIES, Some("Movies/Packs")),
        ("32", cat::MOVIES, Some("Movies/Kids")),
        ("43", cat::MOVIES_HD, Some("Movies/HD")),
        ("47", cat::MOVIES, Some("Movies/DiVERSiTY")),
        ("28", cat::MOVIES_BLURAY, Some("Movies/B-Ray")),
        ("48", cat::MOVIES_3D, Some("Movies/3D")),
        ("40", cat::MOVIES_DVD, Some("Movies/DVD-R")),
        ("56", cat::MOVIES, Some("Movies/Anime")),
        ("50", cat::TV_SPORT, Some("TV/Sports")),
        ("52", cat::TV_HD, Some("TV/B-Ray")),
        ("53", cat::TV_SD, Some("TV/DVD-R")),
        ("41", cat::TV, Some("TV/Packs")),
        ("55", cat::TV, Some("TV/Kids")),
        ("57", cat::TV, Some("TV/DiVERSiTY")),
        ("49", cat::TV_HD, Some("TV/HD")),
        ("2", cat::TV_SD, Some("TV/Episodes")),
        ("30", cat::TV_ANIME, Some("TV/Anime")),
        ("25", cat::PC_ISO, Some("Games/PC ISO")),
        ("39", cat::CONSOLE_WII, Some("Games/Wii")),
        ("45", cat::CONSOLE_PS3, Some("Games/PS3")),
        ("35", cat::CONSOLE, Some("Games/Nintendo")),
        ("33", cat::CONSOLE_XBOX360, Some("Games/XboX360")),
        ("46", cat::PC_MOBILE_OTHER, Some("Mobile")),
        ("24", cat::PC_0DAY, Some("Apps/0DAY")),
        ("51", cat::PC_MAC, Some("Mac")),
        ("54", cat::BOOKS, Some("Educational")),
        ("27", cat::BOOKS, Some("Books-Mags")),
        ("26", cat::AUDIO, Some("Music/Audio")),
        ("3", cat::AUDIO, Some("Music/Flac")),
        ("44", cat::AUDIO, Some("Music/Pack")),
        ("29", cat::AUDIO_VIDEO, Some("Music/Video")),
    ])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

fn fields() -> Vec<SchemaField> {
    let mut out = common::user_pass_fields();
    out.push(common::checkbox("freeleechOnly", "Freeleech Only", "Search freeleech torrents only"));
    out.push(common::checkbox(
        "excludeArchives",
        "Exclude Archives",
        "Exclude torrents containing RAR files from results",
    ));
    out
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "SpeedCD",
        info,
        fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(SpeedCd::new(&settings))),
    }
}

/// The SpeedCD indexer.
#[derive(Debug)]
pub struct SpeedCd {
    base_url: String,
    credentials: Credentials,
    freeleech_only: bool,
    exclude_archives: bool,
    info: IndexerInfo,
}

fn logged_in(text: &str) -> bool {
    text.contains("/browse.php")
}

fn clean_title(title: &str) -> String {
    REQUEST_TAG.replace_all(title, "").trim_matches([' ', '.']).to_string()
}

impl SpeedCd {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            freeleech_only: settings.bool("freeleechOnly"),
            exclude_archives: settings.bool("excludeArchives"),
            info: info(),
        }
    }

    fn request(&self, term: &str, query: &SearchQuery, deep: bool) -> IndexerRequest {
        let mut parts: Vec<String> = self.info.categories.to_tracker(&query.categories, false);
        if self.freeleech_only {
            parts.push("freeleech".into());
        }
        if self.exclude_archives {
            parts.push("norar".into());
        }
        if deep {
            parts.push("deep".into());
        }
        if !term.trim().is_empty() {
            parts.push("q".into());
            parts.push(encoding::url_encode(term, encoding_rs::UTF_8));
        }
        if let Some(page) = common::page_number(query.limit, query.offset) {
            parts.push("p".into());
            parts.push(page.to_string());
        }
        let url = format!("{}/browse/{}", self.base_url.trim_end_matches('/'), parts.join("/"));
        IndexerRequest::new(common::html_get(url))
    }

    fn release(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Result<Option<Release>, IndexerError> {
        let Some(details) = page.find(row, "td:nth-child(2) > div > a[href^=\"/t/\"]")? else {
            return Ok(None);
        };
        let title = clean_title(&page.text(details));
        let info_url = format!(
            "{}{}",
            self.base_url,
            page.attr(details, "href").unwrap_or_default().trim_start_matches('/')
        );
        let download_url = page
            .attr_of(row, "td:nth-child(4) a[href^=\"/download/\"]", "href")?
            .map(|h| format!("{}{}", self.base_url, h.trim_start_matches('/')));
        let seeders =
            page.text_of(row, "td:nth-child(8)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
        let leechers =
            page.text_of(row, "td:nth-child(9)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
        // "Monday, January 1, 2024 at 1:23pm"
        let publish_date = page
            .attr_of(row, "td:nth-child(2) span[class^=\"elapsedDate\"]", "title")?
            .and_then(|d| dates::parse_dotnet_exact(&d.replace(" at", ""), "dddd, MMMM d, yyyy h:mmtt", now));
        let category = page
            .attr_of(row, "td:nth-child(1) a", "href")?
            .and_then(|href| href.rsplit('/').next().map(str::to_string))
            .unwrap_or_default();
        let freeleech = page.find(row, "td:nth-child(2) span:contains(\"[Freeleech]\")")?.is_some();
        Ok(Some(Release {
            guid: Some(info_url.clone()),
            info_url: Some(info_url),
            download_url,
            title: Some(title),
            categories: self.info.categories.from_tracker(&category),
            publish_date,
            size: page.text_of(row, "td:nth-child(6)")?.and_then(|s| parse_util::bytes(&s)),
            grabs: page.text_of(row, "td:nth-child(7)")?.and_then(|g| parse_util::coerce_int(&g)),
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            download_volume_factor: Some(if freeleech { 0.0 } else { 1.0 }),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(259_200),
            ..Release::default()
        }))
    }
}

#[async_trait]
impl Indexer for SpeedCd {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = query.sanitized_term();
        let imdb = query.full_imdb_id();
        let request = match query.kind {
            SearchType::Movie => {
                let term = imdb.clone().unwrap_or(term);
                self.request(term.trim(), query, imdb.is_some())
            }
            SearchType::Tv => {
                let episode = query.episode_search_string();
                let term = match &imdb {
                    Some(id) => {
                        let mut term = id.clone();
                        if !episode.is_empty() {
                            term.push(' ');
                            term.push_str(&episode);
                            // A whole season: everything that starts with it.
                            if query.season.is_some()
                                && query.episode.as_deref().is_none_or(|e| e.trim().is_empty())
                            {
                                term.push('*');
                            }
                        }
                        term
                    }
                    None => format!("{term} {episode}").trim().to_string(),
                };
                self.request(term.trim(), query, imdb.is_some())
            }
            SearchType::Music | SearchType::Book | SearchType::Search => self.request(&term, query, false),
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
        for row in page.find_all(page.root(), "div.boxContent > table > tbody > tr")? {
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
        let base = self.base_url.trim_end_matches('/');
        let mut jar = CookieJar::default();
        let first = HttpRequest::post(format!("{base}/checkpoint/API"))
            .form(&[("username".to_string(), self.credentials.username.clone())], encoding_rs::UTF_8);
        let first = common::auth_request(first, self.rate_limit(), session);
        let answer = common::send_auth(session, &first, &mut jar).await?;
        let text = answer.text(encoding_rs::UTF_8);
        let token = TOKEN
            .captures(&text)
            .and_then(|c| c.get(1))
            .map(|m| m.as_str().to_string())
            .ok_or_else(|| IndexerError::Auth("Error parsing the login form".into()))?;
        let pairs = vec![("pwd".to_string(), self.credentials.password.clone()), ("a".to_string(), token)];
        let post = HttpRequest::post(format!("{base}/checkpoint/")).form(&pairs, encoding_rs::UTF_8);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        let text = response.text(encoding_rs::UTF_8);
        if !logged_in(&text) {
            let message = if text.contains("Wrong Captcha!") {
                Some("Captcha required due to a failed login attempt. Login via a browser to whitelist your IP and then reconfigure Mediarr.".to_string())
            } else {
                common::page_message(&text, "h5")
            };
            return Err(common::auth_failed(message));
        }
        Ok(jar.session())
    }
}
