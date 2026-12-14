//! Anidex: a public tracker for English anime fansubs, read from its search page.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, NaiveDateTime, Utc};
use scraper::{Html, Selector};
use serde_json::json;

use super::common::{self, category, first, selector, text};
use crate::categories::CategoryMap;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::parse_util::{bytes, coerce_int, query_argument};
use crate::search::{SearchQuery, SearchType};
use crate::service::{FieldOption, SchemaField};

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "Anidex", info, fields, validate: no_validation, build }
}

/// The languages the site can be limited to, by its numbers.
const LANGUAGES: &[(u32, &str)] = &[
    (1, "English"),
    (2, "Japanese"),
    (3, "Polish"),
    (4, "Serbo-Croatian"),
    (5, "Dutch"),
    (6, "Italian"),
    (7, "Russian"),
    (8, "German"),
    (9, "Hungarian"),
    (10, "French"),
    (11, "Finnish"),
    (12, "Vietnamese"),
    (13, "Greek"),
    (14, "Bulgarian"),
    (15, "Spanish (Spain)"),
    (16, "Portuguese (Brazil)"),
    (17, "Portuguese (Portugal)"),
    (18, "Swedish"),
    (19, "Arabic"),
    (20, "Danish"),
    (21, "Chinese (Simplified)"),
    (22, "Bengali"),
    (23, "Romanian"),
    (24, "Czech"),
    (25, "Mongolian"),
    (26, "Turkish"),
    (27, "Indonesian"),
    (28, "Korean"),
    (29, "Spanish (LATAM)"),
    (30, "Persian"),
    (31, "Malaysian"),
];

fn category_map() -> CategoryMap {
    let mut map = CategoryMap::new();
    for (id, cat, desc) in [
        ("1", 5070, "Anime - Sub"),
        ("2", 5070, "Anime - Raw"),
        ("3", 5070, "Anime - Dub"),
        ("4", 5070, "LA - Sub"),
        ("5", 5070, "LA - Raw"),
        ("6", 7020, "Light Novel"),
        ("7", 7030, "Manga - TLed"),
        ("8", 7030, "Manga - Raw"),
        ("9", 3010, "\u{266B} - Lossy"),
        ("10", 3040, "\u{266B} - Lossless"),
        ("11", 3020, "\u{266B} - Video"),
        ("12", 4050, "Games"),
        ("13", 4010, "Applications"),
        ("14", 6060, "Pictures"),
        ("15", 6000, "Adult Video"),
        ("16", 8000, "Other"),
    ] {
        map.add(id, category(cat), Some(desc));
    }
    map
}

fn info() -> IndexerInfo {
    let map = category_map();
    IndexerInfo {
        capabilities: common::capabilities(&[P::Q, P::Season, P::Ep], &[], &[P::Q], &[P::Q], &map),
        categories: map,
        ..common::info(
            "Anidex",
            "Anidex is a Public torrent tracker and indexer, primarily for English fansub groups of anime",
            Protocol::Torrent,
            Privacy::Public,
            &["https://anidex.info/"],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("authorisedOnly", "Authorised Only", "checkbox", json!(false))
            .help("Search authorised torrents only"),
        SchemaField::new("languagesOnly", "Languages Only", "multiselect", json!([]))
            .help("Search selected languages only. None ticked = ALL.")
            .options(
                LANGUAGES
                    .iter()
                    .map(|(v, n)| FieldOption { value: v.to_string(), name: (*n).to_string() })
                    .collect(),
            ),
    ]
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    let languages = settings
        .list("languagesOnly")
        .into_iter()
        .filter(|l| LANGUAGES.iter().any(|(v, _)| v.to_string() == *l))
        .collect();
    Ok(Arc::new(Anidex {
        info: info(),
        base_url: settings.base_url.clone(),
        authorised_only: settings.bool("authorisedOnly"),
        languages,
    }))
}

/// The Anidex indexer.
#[derive(Debug)]
pub struct Anidex {
    info: IndexerInfo,
    base_url: String,
    authorised_only: bool,
    languages: Vec<String>,
}

impl Anidex {
    fn link(&self, href: &str) -> String {
        format!("{}{}", self.base_url, href.trim_start_matches('/'))
    }

    fn row(&self, row: scraper::ElementRef<'_>) -> Result<Release, IndexerError> {
        static DOWNLOAD: LazyLock<Selector> = LazyLock::new(|| selector("a[href^=\"/dl/\"]"));
        static INFO: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(3) a"));
        static TITLE: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(3) span"));
        static LANGUAGE: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(1) img"));
        static CATEGORY: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(1) a"));
        static SEEDERS: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(9)"));
        static LEECHERS: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(10)"));
        static ADDED: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(8)"));
        static SIZE: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(7)"));
        static GRABS: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(11)"));
        static MAGNET: LazyLock<Selector> = LazyLock::new(|| selector("a[href^=\"magnet:?\"]"));

        let attr = |sel: &Selector, name: &str| {
            first(row, sel).and_then(|e| e.value().attr(name)).map(str::to_string)
        };
        let number = |sel: &Selector| first(row, sel).and_then(|e| coerce_int(text(e).trim())).unwrap_or(0);

        let download_url = attr(&DOWNLOAD, "href").map(|h| self.link(&h));
        let info_url = attr(&INFO, "href").map(|h| self.link(&h));
        let mut title = attr(&TITLE, "title").map(|t| t.trim().to_string()).unwrap_or_default();
        if let Some(language) =
            attr(&LANGUAGE, "title").map(|l| l.trim().to_string()).filter(|l| !l.is_empty())
        {
            title.push_str(&format!(" [{language}]"));
        }
        let category_link = attr(&CATEGORY, "href")
            .ok_or_else(|| IndexerError::Parse("a result row has no category link".into()))?;
        let categories = query_argument(&category_link, "id")
            .map(|c| self.info.categories.from_tracker(&c))
            .unwrap_or_default();
        let seeders = number(&SEEDERS);
        let leechers = number(&LEECHERS);
        let added =
            attr(&ADDED, "title").ok_or_else(|| IndexerError::Parse("a result row has no date".into()))?;
        let publish_date = NaiveDateTime::parse_from_str(added.trim(), "%Y-%m-%d %H:%M:%S UTC")
            .map(|d| DateTime::<Utc>::from_naive_utc_and_offset(d, Utc))
            .map_err(|e| IndexerError::Parse(format!("{added:?} is not a date: {e}")))?;

        Ok(Release {
            guid: info_url.clone(),
            info_url,
            download_url,
            magnet_url: attr(&MAGNET, "href"),
            title: Some(title),
            categories,
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            size: first(row, &SIZE).and_then(|e| bytes(text(e).trim())),
            grabs: Some(number(&GRABS)),
            publish_date: Some(publish_date),
            download_volume_factor: Some(0.0),
            upload_volume_factor: Some(1.0),
            ..Release::default()
        })
    }
}

#[async_trait]
impl Indexer for Anidex {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = match query.kind {
            SearchType::Movie => return Ok(Vec::new()),
            SearchType::Tv => common::tv_search_string(query),
            SearchType::Search | SearchType::Music | SearchType::Book => query.sanitized_term(),
        };
        let mut params = vec![
            ("page", "search".to_string()),
            ("s", "upload_timestamp".to_string()),
            ("o", "desc".to_string()),
            ("group_id", "0".to_string()),
            ("q", term),
        ];
        if self.authorised_only {
            params.push(("a", "1".into()));
        }
        let mut url = format!("{}?{}", self.base_url, common::query_string(&params));
        let map = &self.info.categories;
        let wanted = map.to_tracker(&query.categories, false);
        if !wanted.is_empty() && map.tracker_categories().iter().any(|c| !wanted.contains(c)) {
            url.push_str("&id=");
            url.push_str(&wanted.join(","));
        }
        if !self.languages.is_empty() {
            url.push_str("&lang_id=");
            url.push_str(&self.languages.join(","));
        }
        Ok(vec![vec![vec![common::get(url, common::ACCEPT_HTML)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        static ROWS: LazyLock<Selector> = LazyLock::new(|| selector("div#content table > tbody > tr"));
        if response.status != 200 {
            return Err(IndexerError::Status {
                status: response.status,
                message: format!(
                    "Anidex search returned unexpected result. Expected 200 OK but got {}.",
                    response.status
                ),
            });
        }
        let html = Html::parse_document(&response.text(encoding_rs::UTF_8));
        html.select(&ROWS).map(|row| self.row(row)).collect()
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        common::validate_torrent(data)
    }
}
