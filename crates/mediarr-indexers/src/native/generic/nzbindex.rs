//! NZBIndex: a public Usenet indexer, searched through its JSON API.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value as Json, json};

use super::common::{self, category};
use crate::categories::CategoryMap;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::newznab::validate_nzb;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "NzbIndex", info, fields, validate: no_validation, build }
}

fn info() -> IndexerInfo {
    let map = CategoryMap::new();
    IndexerInfo {
        capabilities: common::capabilities(&[P::Q, P::Season, P::Ep], &[P::Q], &[P::Q], &[P::Q], &map),
        categories: map,
        supports_pagination: true,
        ..common::info(
            "NZBIndex",
            "A Usenet Indexer",
            Protocol::Usenet,
            Privacy::Public,
            &["https://nzbindex.com/"],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    vec![SchemaField::new("apiKey", "API Key", "textbox", json!("")).help("Site API Key").secret()]
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(NzbIndex {
        info: info(),
        base_url: settings.base_url.trim_end_matches('/').to_string(),
        api_key: settings.opt_text("apiKey"),
    }))
}

/// The NZBIndex indexer.
pub struct NzbIndex {
    info: IndexerInfo,
    /// The site address without its final `/`.
    base_url: String,
    api_key: Option<String>,
}

impl std::fmt::Debug for NzbIndex {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NzbIndex").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

/// A JSON value as text, numbers written out.
fn json_text(value: &Json) -> Option<String> {
    match value {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        _ => None,
    }
}

fn json_i64(value: &Json) -> i64 {
    match value {
        Json::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Json::String(s) => s.trim().parse().unwrap_or(0),
        _ => 0,
    }
}

impl NzbIndex {
    fn request(&self, term: &str, query: &SearchQuery) -> RequestTiers {
        let limit = query.limit.filter(|l| *l > 0).unwrap_or(100);
        let offset = query.offset.unwrap_or(0);
        let mut params = vec![("max", limit.to_string())];
        if let Some(key) = &self.api_key {
            params.push(("key", key.clone()));
        }
        if !term.trim().is_empty() {
            params.push(("q", term.to_string()));
        }
        let page = offset / limit;
        if page > 0 {
            params.push(("p", page.to_string()));
        }
        let url = format!("{}/api/search?{}", self.base_url, common::query_string(&params));
        vec![vec![vec![common::get(url, common::ACCEPT_JSON)]]]
    }
}

#[async_trait]
impl Indexer for NzbIndex {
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
        Ok(self.request(&term, query))
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        static PARSE_TITLE: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r#""(?P<title>[^:/]*?)(?:\.(rar|nfo|mkv|par2|001|nzb|url|zip|r[0-9]{2}))?""#)
                .unwrap_or_else(|e| panic!("{e}"))
        });
        if response.status != 200 {
            return Err(common::unexpected_status(response.status));
        }
        common::expect_json(response.content_type())?;
        let content: Json = serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
        if content.get("error").and_then(Json::as_bool).unwrap_or(false) {
            let message = content.get("errorMessage").and_then(json_text).unwrap_or_default();
            return Err(IndexerError::Parse(format!("NZBIndex API error: {message}")));
        }
        let Some(rows) = content.get("data").and_then(|d| d.get("content")).and_then(Json::as_array) else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for row in rows {
            let Some(id) = row.get("id").and_then(json_text).filter(|i| !i.trim().is_empty()) else {
                continue;
            };
            let name = row.get("name").and_then(json_text).unwrap_or_default();
            let Some(title) = PARSE_TITLE
                .captures(&name)
                .and_then(|c| c.name("title"))
                .map(|t| t.as_str().to_string())
                .filter(|t| !t.trim().is_empty())
            else {
                continue;
            };
            let details = format!("{}/collection/{id}", self.base_url);
            out.push(Release {
                guid: Some(details.clone()),
                info_url: Some(details),
                download_url: Some(format!("{}/api/download/{id}.nzb", self.base_url)),
                title: Some(title),
                categories: vec![category(8000)],
                publish_date: crate::dates::from_unix(row.get("posted").map_or(0, json_i64)),
                size: Some(row.get("size").map_or(0, json_i64)),
                files: i32::try_from(row.get("fileCount").map_or(0, json_i64)).ok(),
                ..Release::default()
            });
        }
        Ok(out)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_nzb(data)
    }
}
