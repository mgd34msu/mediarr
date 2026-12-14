//! SceneTime: a private general tracker, searched through its browse page with a browser
//! cookie.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::json;

use super::common::{
    ACCEPT_HTML, Describe, Modes, Page, Q, Q_IMDB, QueryString, Secret, TV_Q_SEASON_EP_IMDB, category_map,
    cookie_field, imdb_of, must, page_request, peers, time_ago, torrent_info, tv_search_string,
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
        ("10", 6000, Some("Movies Adult")),
        ("47", 2000, Some("Movie Packs")),
        ("57", 2030, Some("Movies SD")),
        ("59", 2040, Some("Movies HD")),
        ("64", 2060, Some("Movies 3D")),
        ("82", 2020, Some("Movies CAM/TS")),
        ("16", 2045, Some("Movies UHD")),
        ("2", 5045, Some("TV UHD")),
        ("43", 5000, Some("TV Packs")),
        ("9", 5040, Some("TV HD")),
        ("77", 5030, Some("TV SD")),
        ("1", 5070, Some("TV ANIME")),
        ("6", 4050, Some("Games PC-ISO")),
        ("48", 1040, Some("Games XBOX")),
        ("51", 1030, Some("Games Wii")),
        ("55", 1010, Some("Games Nintendo")),
        ("12", 1180, Some("Games PS")),
        ("15", 1090, Some("Games Dreamcast")),
        ("52", 4030, Some("Mac/Linux")),
        ("53", 4010, Some("Apps")),
        ("24", 4040, Some("Mobile Apps")),
        ("7", 7000, Some("Books and Magazines")),
        ("65", 7030, Some("Books Comics")),
        ("4", 3000, Some("Music")),
        ("116", 3000, Some("Music Packs")),
    ])
}

fn info() -> IndexerInfo {
    torrent_info(Describe {
        name: "SceneTime",
        description: "Always on time",
        language: "en-US",
        links: &["https://www.scenetime.com/"],
        modes: Modes { tv: TV_Q_SEASON_EP_IMDB, movie: Q_IMDB, music: Q, book: Q },
        categories: categories(),
        pagination: false,
    })
}

fn fields() -> Vec<SchemaField> {
    vec![
        cookie_field(),
        SchemaField::new("freeLeechOnly", "FreeLeech Only", "checkbox", json!(false))
            .help("Search FreeLeech torrents only"),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("cookie", "Cookie")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(SceneTime {
        info: info(),
        cookie: Secret(settings.text("cookie")),
        free_leech_only: settings.bool("freeLeechOnly"),
        base_url: settings.base_url,
    }))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "SceneTime", info, fields, validate, build }
}

#[derive(Debug)]
struct SceneTime {
    info: IndexerInfo,
    base_url: String,
    cookie: Secret,
    free_leech_only: bool,
}

impl SceneTime {
    fn search_request(&self, term: &str, categories: &[u32], imdb: Option<&str>) -> IndexerRequest {
        let mut qc = QueryString::new();
        qc.add("cata", "yes");
        for cat in self.info.categories.to_tracker(categories, false) {
            qc.set(&format!("c{cat}"), "1");
        }
        if let Some(imdb) = imdb.filter(|i| !i.trim().is_empty()) {
            qc.set("imdb", imdb);
        }
        if !term.trim().is_empty() {
            qc.set("search", term);
        }
        if self.free_leech_only {
            qc.set("freeleech", "on");
        }
        let url = format!("{}browse.php?{}", self.base_url, qc.encode());
        IndexerRequest::new(page_request(&url, ACCEPT_HTML))
    }

    fn parse_page(&self, text: &str, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        let page = Page::parse(text);
        let Some(table) = page.first(page.root(), "table#torrenttable")? else {
            tracing::error!("No results, table element is not present in page.");
            return Ok(Vec::new());
        };
        let mut headers = Vec::new();
        for th in page.all(table, "thead > tr > th")? {
            let title = match page.attr(th, "title") {
                Some(t) => t.to_string(),
                None => match page.first_attr(th, "a[title]", "title")? {
                    Some(t) => t,
                    None => page.text(th),
                },
            };
            headers.push(title);
        }
        let column = |name: &str| headers.iter().position(|h| h.eq_ignore_ascii_case(name));
        let (category_index, name_index, size_index) = (column("Type"), column("Name"), column("Size"));
        let (seeders_index, leechers_index) = (column("Seeders"), column("Leechers"));

        let mut releases = Vec::new();
        for row in page.all(table, "tbody > tr")? {
            let cells = page.children(row);
            let cell = |index: Option<usize>, name: &str| -> Result<usize, IndexerError> {
                let index = must(index, &format!("The {name} column"))?;
                must(cells.get(index).copied(), &format!("The {name} column"))
            };
            let desc_col = cell(name_index, "Name")?;
            let link = must(page.first(desc_col, "a")?, "The details link")?;
            let title =
                must(page.first_text(link, "span.bw-torrent-name")?, "The torrent name")?.trim().to_string();
            let info_url =
                format!("{}{}", self.base_url, page.attr(link, "href").unwrap_or("").trim_start_matches('/'));
            let torrent_id = query_argument(&info_url, "id").unwrap_or_default();
            let seeders = coerce_int(page.text(cell(seeders_index, "Seeders")?).trim());
            let leechers = coerce_int(page.text(cell(leechers_index, "Leechers")?).trim());
            let category_link = page.first_attr(cell(category_index, "Type")?, "a", "href")?;
            let cat = match category_link {
                Some(href) => query_argument(&href, "cat").unwrap_or_default(),
                None => "82".to_string(),
            };

            let added = page.first_attr(desc_col, "span[class=\"elapsedDate\"]", "title")?;
            let publish_date = match added
                .and_then(|d| parse_dotnet_exact(d.trim(), "dddd, MMMM d, yyyy \\a\\t h:mmtt", now))
            {
                Some(date) => date,
                None => time_ago(
                    must(page.first_text(desc_col, "span[class=\"elapsedDate\"]")?, "The date added")?.trim(),
                    now,
                )?,
            };

            releases.push(Release {
                guid: Some(info_url.clone()),
                info_url: Some(info_url),
                download_url: Some(format!("{}download.php/{torrent_id}/download.torrent", self.base_url)),
                title: Some(title),
                categories: self.info.categories.from_tracker(&cat),
                publish_date: Some(publish_date),
                size: bytes(&page.text(cell(size_index, "Size")?)),
                seeders,
                peers: peers(seeders, leechers),
                download_volume_factor: Some(if page.first(row, "span.tag.free")?.is_some() {
                    0.0
                } else {
                    1.0
                }),
                upload_volume_factor: Some(1.0),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(259_200),
                ..Release::default()
            });
        }
        Ok(releases)
    }
}

#[async_trait]
impl Indexer for SceneTime {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let request = match query.kind {
            SearchType::Movie => {
                self.search_request(&query.sanitized_term(), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Tv => {
                self.search_request(&tv_search_string(query), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Search | SearchType::Music | SearchType::Book => {
                self.search_request(&query.sanitized_term(), &query.categories, None)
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
        let text = response.text(encoding_rs::UTF_8);
        if !text.contains("logout.php") {
            return Err(IndexerError::Auth("SceneTime authentication with cookies failed.".into()));
        }
        self.parse_page(&text, now)
    }

    fn cookies(&self) -> Option<String> {
        Some(self.cookie.0.clone()).filter(|c| !c.trim().is_empty())
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }
}
