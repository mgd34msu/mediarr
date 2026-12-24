//! HD-Space: a private tracker for HD movies and TV (upstream marks it obsolete).

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::common::{self, CookieJar, Credentials, Meta, Page, Params, cat};
use crate::cardigann::filters::html_decode;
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

const META: Meta = Meta {
    name: "HD-Space",
    description: "HD-Space (HDS) is a Private Torrent Tracker for HD MOVIES / TV",
    language: "en-US",
    links: &["https://hd-space.org/"],
    legacy_links: &[],
    pagination: false,
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep, P::ImdbId], movie: &[P::Q, P::ImdbId], music: &[P::Q], book: &[] };

fn categories() -> CategoryMap {
    common::category_map(&[
        ("15", cat::MOVIES_BLURAY, Some("Movie / Blu-ray")),
        ("19", cat::MOVIES_HD, Some("Movie / 1080p")),
        ("18", cat::MOVIES_HD, Some("Movie / 720p")),
        ("46", cat::MOVIES_UHD, Some("Movie / 2160p")),
        ("40", cat::MOVIES_HD, Some("Movie / Remux")),
        ("16", cat::MOVIES_HD, Some("Movie / HD-DVD")),
        ("41", cat::MOVIES_UHD, Some("Movie / 4K UHD")),
        ("21", cat::TV_HD, Some("TV Show / 720p HDTV")),
        ("22", cat::TV_HD, Some("TV Show / 1080p HDTV")),
        ("45", cat::TV_UHD, Some("TV Show / 2160p HDTV")),
        ("24", cat::TV_DOCUMENTARY, Some("Documentary / 720p")),
        ("25", cat::TV_DOCUMENTARY, Some("Documentary / 1080p")),
        ("47", cat::TV_DOCUMENTARY, Some("Documentary / 2160p")),
        ("27", cat::TV_ANIME, Some("Animation / 720p")),
        ("28", cat::TV_ANIME, Some("Animation / 1080p")),
        ("48", cat::TV_ANIME, Some("Animation / 2160p")),
        ("30", cat::AUDIO_LOSSLESS, Some("Music / HQ Audio")),
        ("31", cat::AUDIO_VIDEO, Some("Music / Videos")),
        ("33", cat::ADULT, Some("\u{58}XX / 720p")),
        ("34", cat::ADULT, Some("\u{58}XX / 1080p")),
        ("49", cat::ADULT, Some("\u{58}XX / 2160p")),
        ("36", cat::MOVIES_OTHER, Some("Trailers")),
        ("37", cat::PC, Some("Software")),
        ("38", cat::OTHER, Some("Others")),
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
        implementation: "HDSpace",
        info,
        fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(HdSpace::new(&settings))),
    }
}

/// The HD-Space indexer.
#[derive(Debug)]
pub struct HdSpace {
    base_url: String,
    credentials: Credentials,
    freeleech_only: bool,
    info: IndexerInfo,
}

fn logged_in(text: &str) -> bool {
    text.contains("logout.php") || text.contains("Rank: Parked")
}

impl HdSpace {
    fn new(settings: &NativeSettings) -> Self {
        Self {
            base_url: settings.base_url.clone(),
            credentials: Credentials::of(settings),
            freeleech_only: settings.bool("freeleechOnly"),
            info: info(),
        }
    }

    fn request(&self, term: &str, categories: &[u32], imdb: Option<String>) -> IndexerRequest {
        let mut qc: Vec<(String, String)> =
            vec![("page".into(), "torrents".into()), ("active".into(), "0".into())];
        let cats = self.info.categories.to_tracker(categories, false);
        if !cats.is_empty() {
            common::set_param(&mut qc, "category", cats.join(";"));
        }
        match imdb.filter(|i| !i.trim().is_empty()) {
            Some(imdb) => {
                common::set_param(&mut qc, "options", "2");
                common::set_param(&mut qc, "search", imdb);
            }
            None => {
                common::set_param(&mut qc, "options", "0");
                common::set_param(&mut qc, "search", term.replace('.', " "));
            }
        }
        let url = format!("{}/index.php?{}", self.base_url.trim_end_matches('/'), common::query_string(&qc));
        IndexerRequest::new(common::html_get(url))
    }

    fn release(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Result<Option<Release>, IndexerError> {
        // The markup is poor: each result row follows a style element.
        let after_style = page
            .previous_element(row)
            .and_then(|p| page.name(p))
            .is_some_and(|n| n.eq_ignore_ascii_case("style"));
        if !after_style {
            return Ok(None);
        }
        let download_volume_factor = if page.find(row, "img[title=\"FreeLeech\"]")?.is_some()
            || page.find(row, "img[src=\"images/sf.png\"]")?.is_some()
        {
            0.0
        } else if page.find(row, "img[title=\"Half FreeLeech\"]")?.is_some() {
            0.5
        } else {
            1.0
        };
        if self.freeleech_only && download_volume_factor != 0.0 {
            return Ok(None);
        }
        let link = page.find(row, "td:nth-child(2) a[href^=\"index.php?page=torrent-details&id=\"]")?;
        let mut title = link.map(|l| page.text(l).trim().to_string());
        let info_url =
            format!("{}{}", self.base_url, link.and_then(|l| page.attr(l, "href")).unwrap_or_default());
        let download = page.attr_of(row, "td:nth-child(4) a[href^=\"download.php?id=\"]", "href")?;
        let download_url = format!("{}{}", self.base_url, download.clone().unwrap_or_default());
        // The name of the torrent file is the better title.
        if let Some(file) = download
            .as_deref()
            .and_then(|d| parse_util::query_argument(d, "f"))
            .map(|f| f.replace(".torrent", "").trim().to_string())
            .filter(|f| !f.is_empty())
        {
            title = Some(html_decode(&file));
        }
        let mut description = None;
        let mut genres = Vec::new();
        if let Some(text) = page.text_of(row, "td:nth-child(2) span[style=\"color: #000000 \"]")? {
            let text = text.split('\u{a0}').next_back().unwrap_or("").replace(' ', "");
            genres = text.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect();
            description = Some(text);
        }
        let imdb = page
            .attr_of(row, "td:nth-child(2) a[href*=imdb]", "href")?
            .and_then(|href| parse_util::imdb_id(href.trim_end_matches('/').rsplit('/').next()))
            .unwrap_or(0);
        // "July 11, 2015, 13:34:09", "Today at 20:04:23", "Yesterday at 20:04:23".
        let publish_date =
            page.text_of(row, "td:nth-child(5)")?.and_then(|d| dates::from_unknown(d.trim(), now).ok());
        let size = page.text_of(row, "td:nth-child(6)")?.and_then(|s| parse_util::bytes(s.trim()));
        let seeders =
            page.text_of(row, "td:nth-child(8)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
        let leechers =
            page.text_of(row, "td:nth-child(9)")?.and_then(|s| parse_util::coerce_int(&s)).unwrap_or(0);
        let grabs = page
            .text_of(row, "td:nth-child(10)")?
            .and_then(|g| parse_util::coerce_int(&g.trim().replace("---", "0")));
        let category = page
            .attr_of(row, "a[href^=\"index.php?page=torrents&category=\"]", "href")?
            .and_then(|href| parse_util::query_argument(&href, "category"))
            .unwrap_or_default();
        Ok(Some(Release {
            guid: Some(info_url.clone()),
            info_url: Some(info_url),
            title,
            download_url: Some(download_url),
            description,
            genres,
            imdb_id: i64::from(imdb),
            publish_date,
            size,
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            grabs,
            categories: self.info.categories.from_tracker(&category),
            download_volume_factor: Some(download_volume_factor),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(86_400),
            ..Release::default()
        }))
    }
}

#[async_trait]
impl Indexer for HdSpace {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = query.sanitized_term();
        // The site searches for the digits of an IMDb id, without the `tt`.
        let imdb = query.full_imdb_id().map(|id| id.trim_start_matches("tt").to_string());
        let request = match query.kind {
            SearchType::Movie => self.request(&term, &query.categories, imdb),
            SearchType::Tv => {
                let tv = format!("{term} {}", query.episode_search_string()).trim().to_string();
                self.request(&tv, &query.categories, imdb)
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
        let page = Page::parse(&response.text(encoding_rs::UTF_8));
        let rows = page.find_all(
            page.root(),
            "div#bodyarea table.lista:not(:contains(\"Our Team Recommend\")) > tbody > tr:has(a[href^=\"index.php?page=torrent-details&id=\"])",
        )?;
        let mut out = Vec::new();
        for row in rows {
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
        let login_url = format!("{}index.php?page=login", self.base_url);
        let landing = common::auth_request(HttpRequest::get(login_url.as_str()), self.rate_limit(), session);
        common::send_auth(session, &landing, &mut jar).await?;
        let pairs = vec![
            ("uid".to_string(), self.credentials.username.clone()),
            ("pwd".to_string(), self.credentials.password.clone()),
        ];
        let post = HttpRequest::post(login_url.as_str())
            .form(&pairs, encoding_rs::UTF_8)
            .header("Referer", &login_url);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        let text = response.text(encoding_rs::UTF_8);
        if !logged_in(&text) {
            let page = Page::parse(&text);
            let messages: Vec<String> = page
                .find_all(page.root(), "table.lista td.lista span[style*=\"#FF0000\"], table.lista td.header:contains(\"login attempts\")")?
                .into_iter()
                .map(|n| page.text(n).trim().to_string())
                .filter(|m| !m.is_empty())
                .collect();
            return Err(common::auth_failed(Some(messages.join(" ")).filter(|m| !m.is_empty())));
        }
        Ok(jar.session())
    }
}
