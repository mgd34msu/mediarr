//! RevolutionTT: a general private tracker with a classic `browse.php` listing.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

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

const META: Meta = Meta {
    name: "RevolutionTT",
    description: "The Revolution has begun",
    language: "en-US",
    links: &["https://revott.me/"],
    legacy_links: &["https://revolutiontt.me/"],
    pagination: false,
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q, P::ImdbId], music: &[P::Q], book: &[P::Q] };

fn categories() -> CategoryMap {
    common::category_map(&[
        ("23", cat::TV_ANIME, None),
        ("22", cat::PC_0DAY, None),
        ("1", cat::PC_ISO, None),
        ("36", cat::BOOKS, None),
        ("36", cat::BOOKS_EBOOK, None),
        ("4", cat::PC_GAMES, None),
        ("21", cat::PC_GAMES, None),
        ("16", cat::CONSOLE_PS3, None),
        ("40", cat::CONSOLE_WII, None),
        ("39", cat::CONSOLE_XBOX360, None),
        ("35", cat::CONSOLE_NDS, None),
        ("34", cat::CONSOLE_PSP, None),
        ("2", cat::PC_MAC, None),
        ("10", cat::MOVIES_BLURAY, None),
        ("20", cat::MOVIES_DVD, None),
        ("12", cat::MOVIES_HD, None),
        ("44", cat::MOVIES_OTHER, None),
        ("11", cat::MOVIES_SD, None),
        ("19", cat::MOVIES_SD, None),
        ("6", cat::AUDIO, None),
        ("8", cat::AUDIO_LOSSLESS, None),
        ("46", cat::AUDIO_OTHER, None),
        ("29", cat::AUDIO_VIDEO, None),
        ("43", cat::TV_OTHER, None),
        ("42", cat::TV_HD, None),
        ("45", cat::TV_OTHER, None),
        ("41", cat::TV_SD, None),
        ("7", cat::TV_SD, None),
        ("9", cat::ADULT, None),
        ("49", cat::ADULT, None),
        ("47", cat::ADULT_DVD, None),
        ("48", cat::ADULT, None),
    ])
}

fn info() -> IndexerInfo {
    common::torrent_info(META, PARAMS, categories())
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "RevolutionTT",
        info,
        fields: common::user_pass_fields,
        validate: common::validate_user_pass,
        build: |settings| Ok(Arc::new(RevolutionTT::new(&settings))),
    }
}

/// The RevolutionTT indexer.
#[derive(Debug)]
pub struct RevolutionTT {
    base_url: String,
    credentials: Credentials,
    info: IndexerInfo,
}

impl RevolutionTT {
    fn new(settings: &NativeSettings) -> Self {
        Self { base_url: settings.base_url.clone(), credentials: Credentials::of(settings), info: info() }
    }

    fn request(&self, term: &str, categories: &[u32], imdb: Option<String>) -> IndexerRequest {
        let mut qc: Vec<(String, String)> = vec![("incldead".into(), "1".into())];
        match imdb.filter(|i| !i.trim().is_empty()) {
            Some(imdb) => {
                qc.push(("titleonly".into(), "0".into()));
                qc.push(("search".into(), imdb));
            }
            None => {
                qc.push(("titleonly".into(), "1".into()));
                qc.push(("search".into(), term.to_string()));
            }
        }
        for c in self.info.categories.to_tracker(categories, false) {
            qc.push((format!("c{c}"), "1".into()));
        }
        let mut req = common::html_get(format!("{}browse.php?{}", self.base_url, common::query_string(&qc)));
        req.follow_redirects = false;
        IndexerRequest::new(req)
    }

    fn release(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Result<Option<Release>, IndexerError> {
        let Some(details) = page.find(row, ".br_right > a")? else { return Ok(None) };
        let info_url = format!("{}{}", self.base_url, page.attr(details, "href").unwrap_or_default());
        let mut title = page.text_of(details, "b")?.unwrap_or_default();
        // Fulfilled requests carry an automatic "[REQ] " tag.
        if let Some(rest) = title.strip_prefix("[REQ] ") {
            title = rest.to_string();
        }
        let Some(link) = page.find(row, "td:nth-child(4) > a")? else { return Ok(None) };
        let download_url = format!("{}{}", self.base_url, page.attr(link, "href").unwrap_or_default());
        // "2015-04-25<br>23:38:12" reads as "2015-04-2523:38:12".
        let date = page.text_of(row, "td:nth-child(6) nobr")?.unwrap_or_default();
        let publish_date = dates::parse_dotnet_exact(date.trim(), "yyyy-MM-ddHH:mm:ss", now);
        let size = match page.find(row, "td:nth-child(7)")? {
            Some(td) => parse_util::bytes(page.leading_text(td).trim()),
            None => None,
        };
        let files = parse_util::long_from_string(page.text_of(row, "td:nth-child(7) > a")?.as_deref());
        let grabs = parse_util::long_from_string(page.text_of(row, "td:nth-child(8)")?.as_deref());
        let seeders =
            page.text_of(row, "td:nth-child(9)")?.and_then(|t| parse_util::coerce_int(&t)).unwrap_or(0);
        let leechers =
            page.text_of(row, "td:nth-child(10)")?.and_then(|t| parse_util::coerce_int(&t)).unwrap_or(0);
        let category =
            page.attr_of(row, ".br_type > a", "href")?.unwrap_or_default().replace("browse.php?cat=", "");
        let imdb = page
            .attr_of(row, "a[href*=\"www.imdb.com/\"]", "href")?
            .and_then(|href| parse_util::imdb_id(href.trim_end_matches('/').rsplit('/').next()))
            .unwrap_or(0);
        Ok(Some(Release {
            guid: Some(info_url.clone()),
            info_url: Some(info_url),
            title: Some(title),
            download_url: Some(download_url),
            publish_date,
            size,
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            grabs: grabs.and_then(|g| i32::try_from(g).ok()),
            files: files.and_then(|f| i32::try_from(f).ok()),
            categories: self.info.categories.from_tracker(&category),
            imdb_id: i64::from(imdb),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(172_800),
            upload_volume_factor: Some(1.0),
            download_volume_factor: Some(1.0),
            ..Release::default()
        }))
    }
}

#[async_trait]
impl Indexer for RevolutionTT {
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
        let page = Page::parse(&response.text(encoding_rs::UTF_8));
        let mut out = Vec::new();
        for row in page.find_all(page.root(), "#torrents-table > tbody > tr")?.into_iter().skip(1) {
            if let Some(release) = self.release(&page, row, now)? {
                out.push(release);
            }
        }
        Ok(out)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response)
            && (response.redirected() || !response.text(encoding_rs::UTF_8).contains("/logout.php"))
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
        ];
        let post =
            HttpRequest::post(format!("{}takelogin.php", self.base_url)).form(&pairs, encoding_rs::UTF_8);
        let post = common::auth_request(post, self.rate_limit(), session);
        let response = common::send_auth(session, &post, &mut jar).await?;
        if !response.text(encoding_rs::UTF_8).contains("/logout.php") {
            return Err(IndexerError::Auth("RevolutionTT authentication failed".into()));
        }
        Ok(jar.session())
    }
}
