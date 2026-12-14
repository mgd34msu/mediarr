//! BinSearch: a public binary Usenet search engine, read from its result pages. Prowlarr marks
//! it obsolete since the site shut down.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use scraper::{Html, Selector};

use super::common::{self, category, first, selector, text};
use crate::categories::CategoryMap;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::newznab::validate_nzb;
use crate::parse_util::bytes;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "BinSearch", info, fields, validate: no_validation, build }
}

fn info() -> IndexerInfo {
    let map = CategoryMap::new();
    IndexerInfo {
        capabilities: common::capabilities(&[P::Q, P::Season, P::Ep], &[P::Q], &[P::Q], &[P::Q], &map),
        categories: map,
        supports_rss: false,
        supports_pagination: true,
        ..common::info(
            "BinSearch",
            "The binary Usenet search engine",
            Protocol::Usenet,
            Privacy::Public,
            &["https://binsearch.info/"],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    Vec::new()
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(BinSearch { info: info(), base_url: settings.base_url.trim_end_matches('/').to_string() }))
}

/// The BinSearch indexer.
#[derive(Debug)]
pub struct BinSearch {
    info: IndexerInfo,
    /// The site address without its final `/`.
    base_url: String,
}

impl BinSearch {
    fn row(&self, row: scraper::ElementRef<'_>, now: DateTime<Utc>) -> Option<Release> {
        static TITLE: LazyLock<Selector> = LazyLock::new(|| selector("td > span.s"));
        static CHECKBOX: LazyLock<Selector> = LazyLock::new(|| selector("input[type=checkbox]"));
        static DATE: LazyLock<Selector> = LazyLock::new(|| selector("td:nth-child(6)"));
        static SIZE: LazyLock<Selector> = LazyLock::new(|| selector("td > span.d"));
        static LINK: LazyLock<Selector> = LazyLock::new(|| selector("a"));
        static PARSE_TITLE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#""(?P<title>.*)(?:\.(rar|nfo|mkv|par2|001|nzb|url|zip|r[0-9]{2}))""#)
                .unwrap_or_else(|e| panic!("{e}"))
        });
        static PARSE_SIZE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"size: (?P<size>[0-9]+(\.[0-9]+)?).(?P<unit>(GB|MB|KB|B))")
                .unwrap_or_else(|e| panic!("{e}"))
        });

        let title_text = text(first(row, &TITLE)?);
        let title = PARSE_TITLE
            .captures(&title_text)?
            .name("title")
            .map(|t| t.as_str().to_string())
            .filter(|t| !t.trim().is_empty())?;
        let guid = first(row, &CHECKBOX).and_then(|c| c.value().attr("name")).map(str::to_string);
        let Some(guid) = guid else {
            tracing::warn!(title, "a BinSearch result has no id; left out");
            return None;
        };
        let publish_date = first(row, &DATE).and_then(|d| crate::dates::from_unknown(&text(d), now).ok());
        let size = first(row, &SIZE).and_then(|s| {
            let size_text = text(s);
            let caps = PARSE_SIZE.captures(&size_text)?;
            bytes(&format!("{} {}", &caps["size"], &caps["unit"]))
        });
        let info_url = first(row, &LINK)
            .and_then(|a| a.value().attr("href"))
            .map(|href| format!("{}{href}", self.base_url));
        Some(Release {
            download_url: Some(format!("{}/?action=nzb&{guid}=1", self.base_url)),
            guid: Some(guid),
            title: Some(title),
            size,
            publish_date,
            categories: vec![category(8000)],
            info_url,
            ..Release::default()
        })
    }
}

#[async_trait]
impl Indexer for BinSearch {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = match query.kind {
            SearchType::Tv => common::tv_search_string(query),
            SearchType::Search | SearchType::Movie | SearchType::Music | SearchType::Book => {
                query.sanitized_term()
            }
        };
        let params = [
            ("adv_col", "on".to_string()),
            ("postdate", "date".to_string()),
            ("adv_sort", "date".to_string()),
            ("q", term),
            ("m", query.offset.map(|o| o.to_string()).unwrap_or_default()),
            ("max", query.limit.map_or_else(|| "100".to_string(), |l| l.to_string())),
        ];
        let url = format!("{}/?{}", self.base_url, common::query_string(&params));
        Ok(vec![vec![vec![common::get(url, common::ACCEPT_JSON)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        static ROWS: LazyLock<Selector> = LazyLock::new(|| selector("table.xMenuT > tbody > tr"));
        let html = Html::parse_document(&response.text(encoding_rs::UTF_8));
        Ok(html.select(&ROWS).skip(1).filter_map(|row| self.row(row, now)).collect())
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_nzb(data)
    }
}
