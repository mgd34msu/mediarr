//! BIT-HDTV: a private high definition tracker, searched through its torrents page with a
//! browser cookie.

use std::collections::HashSet;
use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::common::{
    ACCEPT_HTML, Describe, Modes, Page, Q_IMDB, QueryString, Secret, TV_Q_SEASON_EP_IMDB, absolute,
    category_map, cookie_field, imdb_of, must, page_request, peers, torrent_info, tv_search_string,
};
use crate::categories::CategoryMap;
use crate::dates::parse_dotnet_exact;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::Release;
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util::{bytes, coerce_int, query_argument};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

fn categories() -> CategoryMap {
    category_map(&[
        ("1", 5070, Some("Anime")),
        ("2", 2050, Some("Movies/Blu-ray")),
        ("4", 5080, Some("Documentaries")),
        ("6", 3040, Some("HQ Audio")),
        ("7", 2000, Some("Movies")),
        ("8", 3020, Some("Music Videos")),
        ("9", 8000, Some("Other")),
        ("5", 5060, Some("Sports")),
        ("10", 5000, Some("TV")),
        ("12", 5000, Some("TV/Seasonpack")),
        ("11", 6000, Some("\u{58}XX")),
    ])
}

fn info() -> IndexerInfo {
    torrent_info(Describe {
        name: "BitHDTV",
        description: "BIT-HDTV - Home of High Definition",
        language: "en-US",
        links: &["https://www.bit-hdtv.com/"],
        modes: Modes { tv: TV_Q_SEASON_EP_IMDB, movie: Q_IMDB, ..Modes::default() },
        categories: categories(),
        pagination: false,
    })
}

fn fields() -> Vec<SchemaField> {
    vec![cookie_field()]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("cookie", "Cookie")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(BitHdtv {
        info: info(),
        cookie: Secret(settings.text("cookie")),
        base_url: settings.base_url,
    }))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "BitHDTV", info, fields, validate, build }
}

/// The site's pages are in Latin-1.
const ENCODING: &encoding_rs::Encoding = encoding_rs::WINDOWS_1252;

#[derive(Debug)]
struct BitHdtv {
    info: IndexerInfo,
    base_url: String,
    cookie: Secret,
}

impl BitHdtv {
    fn search_requests(&self, term: &str, categories: &[u32], imdb: Option<&str>) -> Vec<IndexerRequest> {
        let cats = self.info.categories.to_tracker(categories, true);
        let cat = if cats.len() == 1 { cats[0].clone() } else { "0".to_string() };
        let mut qc = QueryString::new();
        qc.add("cat", &cat);
        let request = |qc: &QueryString| {
            IndexerRequest::new(page_request(
                &format!("{}torrents.php?{}", self.base_url, qc.encode()),
                ACCEPT_HTML,
            ))
        };
        match imdb.filter(|i| !i.trim().is_empty()) {
            Some(imdb) => {
                qc.add("search", imdb);
                // Searches the IMDb link field first, then title and description.
                qc.add("options", "4");
                let first = request(&qc);
                qc.set("Options", "1");
                vec![first, request(&qc)]
            }
            None => {
                qc.add("search", term);
                // Title only.
                qc.add("options", "0");
                vec![request(&qc)]
            }
        }
    }

    fn resolve(&self, href: &str) -> String {
        url::Url::parse(&self.base_url)
            .and_then(|base| base.join(href))
            .map(|u| u.to_string())
            .unwrap_or_else(|_| absolute(href))
    }

    fn parse_page(&self, text: &str, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        let mut page = Page::parse(text);
        for node in page.all(page.root(), "#needseed")? {
            page.dom.remove(node);
        }
        let Some(table) = page.first(page.root(), "table[align=center] + br + table > tbody")? else {
            return Ok(Vec::new());
        };

        let mut releases: Vec<Release> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        for row in page.children(table).into_iter().skip(1) {
            let link = must(page.first(page.child(row, 2)?, "a")?, "The details link")?;
            let details = self.resolve(page.attr(link, "href").unwrap_or(""));
            // The page repeats some torrents.
            if !seen.insert(details.clone()) {
                continue;
            }
            let download =
                must(page.first_attr(row, "a[href^=\"download.php\"]", "href")?, "The download link")?;
            let category_href = page
                .first_element_child(page.child(row, 1)?)
                .and_then(|a| page.attr(a, "href"))
                .unwrap_or("");
            let cat = query_argument(&format!("{}{category_href}", self.base_url), "cat").unwrap_or_default();
            let date_text = page.text(page.child(row, 5)?).trim().to_string();
            let publish_date =
                parse_dotnet_exact(&date_text, "yyyy-MM-ddHH:mm:ss", now).ok_or_else(|| {
                    IndexerError::Parse(format!("{date_text:?} is not a date of the form yyyy-MM-ddHH:mm:ss"))
                })?;
            let seeders = coerce_int(page.text(page.child(row, 8)?).trim());
            let leechers = coerce_int(page.text(page.child(row, 9)?).trim());
            let (download_factor, upload_factor) = match page.attr(row, "bgcolor") {
                Some("#DDDDDD") => (1.0, 2.0),
                Some("#FFFF99") => (0.0, 1.0),
                Some("#CCFF99") => (0.0, 2.0),
                _ => (1.0, 1.0),
            };
            releases.push(Release {
                title: page.attr(link, "title").map(str::to_string),
                guid: Some(details.clone()),
                info_url: Some(details),
                download_url: Some(absolute(&format!("{}{download}", self.base_url))),
                files: coerce_int(&page.text(page.child(row, 3)?)),
                grabs: coerce_int(&page.text(page.child(row, 7)?)),
                categories: self.info.categories.from_tracker(&cat),
                publish_date: Some(publish_date),
                size: bytes(&page.text(page.child(row, 6)?)),
                seeders,
                peers: peers(seeders, leechers),
                download_volume_factor: Some(download_factor),
                upload_volume_factor: Some(upload_factor),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(172_800),
                ..Release::default()
            });
        }
        Ok(releases)
    }
}

#[async_trait]
impl Indexer for BitHdtv {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let requests = match query.kind {
            SearchType::Movie => {
                self.search_requests(&query.sanitized_term(), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Tv => {
                self.search_requests(&tv_search_string(query), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Search | SearchType::Music | SearchType::Book => {
                self.search_requests(&query.sanitized_term(), &query.categories, None)
            }
        };
        Ok(vec![vec![requests]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        // A blocked account or address is answered with a page that has no rows.
        if response.is_error() {
            return Err(IndexerError::Status {
                status: response.status,
                message: "the site refused the search".into(),
            });
        }
        self.parse_page(&response.text(ENCODING), now)
    }

    fn cookies(&self) -> Option<String> {
        Some(self.cookie.0.clone()).filter(|c| !c.trim().is_empty())
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }
}
