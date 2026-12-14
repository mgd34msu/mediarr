//! PiXELHD: a ratioless private tracker for HD MP4 movies, searched through its torrents page
//! with a browser cookie and the user agent it was taken with.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_http::Url;

use super::common::{
    ACCEPT_HTML, Describe, Modes, Page, Q_IMDB, QueryString, Secret, category_map, cookie_field, imdb_of,
    must, page_request, peers, standard, time_ago, torrent_info, user_agent_field,
};
use crate::dates::parse_dotnet_exact;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::Release;
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util::{bytes, coerce_int, imdb_id};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

fn info() -> IndexerInfo {
    torrent_info(Describe {
        name: "PiXELHD",
        description: "PixelHD (PxHD) is a ratioless Private Torrent Tracker for HD .MP4 MOVIES / TV",
        language: "en-US",
        links: &["https://pixelhd.me/"],
        modes: Modes { movie: Q_IMDB, ..Modes::default() },
        categories: category_map(&[("1", 2040, None)]),
        pagination: false,
    })
}

fn fields() -> Vec<SchemaField> {
    vec![cookie_field(), user_agent_field()]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("cookie", "Cookie"), ("userAgent", "Cookie User-Agent")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(PixelHd {
        info: info(),
        cookie: Secret(settings.text("cookie")),
        user_agent: settings.opt_text("userAgent"),
        base_url: settings.base_url,
    }))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "PixelHD", info, fields, validate, build }
}

#[derive(Debug)]
struct PixelHd {
    info: IndexerInfo,
    base_url: String,
    cookie: Secret,
    user_agent: Option<String>,
}

impl PixelHd {
    fn search_request(&self, term: &str, imdb: Option<&str>) -> IndexerRequest {
        let mut qc = QueryString::new();
        qc.add("order_by", "time");
        qc.add("order_way", "desc");
        if let Some(imdb) = imdb.filter(|i| !i.trim().is_empty()) {
            qc.set("imdbid", imdb);
        }
        if !term.trim().is_empty() {
            qc.set("groupname", term);
        }
        let url = format!("{}torrents.php?{}", self.base_url, qc.encode());
        let mut req = page_request(&url, ACCEPT_HTML);
        if let Some(ua) = &self.user_agent {
            req.set_header("User-Agent", ua);
        }
        IndexerRequest::new(req)
    }

    fn parse_page(&self, text: &str, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        let page = Page::parse(text);
        let mut releases = Vec::new();
        for group in page.all(page.root(), "div.browsePoster")? {
            let group_name = page
                .first_text(group, "strong:has(a[title=\"View Torrent\"])")?
                .map(|n| n.replace(" ]", "]"))
                .unwrap_or_default();
            let imdb = page
                .first_attr(group, "a[href*=\"imdb.com/title/tt\"]", "href")?
                .and_then(|href| href.trim_end_matches('/').rsplit('/').next().map(str::to_string))
                .and_then(|id| imdb_id(Some(&id)))
                .map_or(0, i64::from);

            for row in page.all(group, "tr.group_torrent:has(a[href^=\"torrents.php?id=\"])")? {
                let download = page
                    .first_attr(row, "a[href^=\"torrents.php?action=download\"]", "href")?
                    .unwrap_or_default();
                let details_link = page.first(row, "a[href^=\"torrents.php?id=\"]")?;
                let details = details_link.and_then(|a| page.attr(a, "href")).unwrap_or("");
                let info_url = format!("{}{details}", self.base_url);
                let title = details_link.map(|a| page.text(a).trim().to_string()).unwrap_or_default();
                let seeders = page.first_text(row, "td:nth-child(7)")?.and_then(|t| coerce_int(&t));
                let leechers = page.first_text(row, "td:nth-child(8)")?.and_then(|t| coerce_int(t.trim()));

                let shown = page.first_attr(row, "td:nth-child(3) span[class=\"time\"]", "title")?;
                let publish_date =
                    match shown.and_then(|t| parse_dotnet_exact(t.trim(), "MMM dd yyyy, HH:mm", now)) {
                        Some(date) => date,
                        None => time_ago(
                            must(page.first_text(row, "td:nth-child(3)")?, "The upload time")?.trim(),
                            now,
                        )?,
                    };

                releases.push(Release {
                    guid: Some(info_url.clone()),
                    info_url: Some(info_url),
                    download_url: Some(format!("{}{download}", self.base_url)),
                    title: Some(format!("{group_name} {title}").trim().to_string()),
                    categories: vec![standard(2000), standard(2040)],
                    seeders,
                    peers: peers(seeders, leechers),
                    size: page.first_text(row, "td:nth-child(4)")?.and_then(|t| bytes(t.trim())),
                    grabs: page.first_text(row, "td:nth-child(6)")?.and_then(|t| coerce_int(&t)),
                    publish_date: Some(publish_date),
                    download_volume_factor: Some(0.0),
                    upload_volume_factor: Some(1.0),
                    imdb_id: imdb,
                    minimum_ratio: Some(1.0),
                    minimum_seed_time: Some(259_200),
                    ..Release::default()
                });
            }
        }
        Ok(releases)
    }
}

#[async_trait]
impl Indexer for PixelHd {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let request = match query.kind {
            SearchType::Movie => self.search_request(&query.sanitized_term(), imdb_of(query).as_deref()),
            SearchType::Search => self.search_request(&query.sanitized_term(), None),
            // The site has movies only; other searches ask it nothing.
            SearchType::Tv | SearchType::Music | SearchType::Book => return Ok(Vec::new()),
        };
        Ok(vec![vec![vec![request]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.status != 200 {
            return Err(IndexerError::Status {
                status: response.status,
                message: format!(
                    "Search returned unexpected result. Expected 200 OK but got {}.",
                    response.status
                ),
            });
        }
        self.parse_page(&response.text(encoding_rs::UTF_8), now)
    }

    fn cookies(&self) -> Option<String> {
        Some(self.cookie.0.clone()).filter(|c| !c.trim().is_empty())
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut req = HttpRequest::get(link.as_str());
        req.cookies = self.cookies().or_else(|| session.cookies.clone());
        if let Some(ua) = &self.user_agent {
            req.set_header("User-Agent", ua);
        }
        Ok(req)
    }
}
