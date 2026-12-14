//! Headphones VIP: a private Usenet indexer for music with a Newznab API, reached with the
//! site's account and the API key every Headphones user shares.

use std::sync::Arc;

use async_trait::async_trait;
use base64::Engine as _;
use chrono::{DateTime, Utc};
use mediarr_http::Url;
use serde_json::json;

use super::common::{self, category};
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::newznab::{FeedParser, validate_nzb};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const API_PATH: &str = "/api";
const API_KEY: &str = "964d601959918a578a670984bdee9357";

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "Headphones", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let mut map = CategoryMap::new();
    map.add("3000", category(3000), None);
    map.add("3010", category(3010), None);
    map.add("3040", category(3040), None);
    IndexerInfo {
        capabilities: common::capabilities(&[], &[], &[P::Q], &[], &map),
        categories: map,
        supports_pagination: true,
        ..common::info(
            "Headphones VIP",
            "A Private Usenet indexer for music",
            Protocol::Usenet,
            Privacy::Private,
            &["https://indexer.codeshy.com"],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("username", "Username", "textbox", json!("")).help("Site Username"),
        SchemaField::new("password", "Password", "password", json!("")).help("Site Password").secret(),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("username", "Username"), ("password", "Password")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(Headphones {
        info: info(),
        base_url: settings.base_url.trim_end_matches('/').to_string(),
        username: settings.text("username"),
        password: settings.text("password"),
    }))
}

/// The Headphones VIP indexer.
pub struct Headphones {
    info: IndexerInfo,
    /// The site address without its final `/`.
    base_url: String,
    username: String,
    password: String,
}

impl std::fmt::Debug for Headphones {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Headphones")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// `NewsnabifyTitle`: a `+` in the term is sent as `%20`.
fn newsnabify(title: &str) -> String {
    title.replace('+', "%20")
}

impl Headphones {
    /// The account, as HTTP basic authentication.
    fn authorization(&self) -> String {
        let credentials =
            base64::engine::general_purpose::STANDARD.encode(format!("{}:{}", self.username, self.password));
        format!("Basic {credentials}")
    }
}

#[async_trait]
impl Indexer for Headphones {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        if !matches!(query.kind, SearchType::Search | SearchType::Music) {
            return Ok(Vec::new());
        }
        let caps = &self.info.capabilities;
        let mut params: Vec<(&str, String)> = Vec::new();
        if query.kind == SearchType::Music {
            if let Some(artist) = query
                .artist
                .as_deref()
                .filter(|a| !a.trim().is_empty() && caps.music_search.contains(&P::Artist))
            {
                params.push(("artist", artist.to_string()));
            }
            if let Some(album) = query
                .album
                .as_deref()
                .filter(|a| !a.trim().is_empty() && caps.music_search.contains(&P::Album))
            {
                params.push(("album", album.to_string()));
            }
        }
        let term = query.term();
        // Without artist or album the search falls back to a basic one, as Sphinx search returns
        // garbage otherwise.
        let kind = if params.is_empty() { SearchType::Search } else { SearchType::Music };
        let mode_available =
            if params.is_empty() { !caps.search.is_empty() } else { caps.music_search_available() };
        if !term.trim().is_empty() && mode_available {
            params.push(("q", newsnabify(term)));
        }
        let mut url =
            format!("{}{}?t={}&extended=1", self.base_url, API_PATH.trim_end_matches('/'), kind.as_str());
        let mut categories: Vec<String> = Vec::new();
        for c in &query.categories {
            let c = c.to_string();
            if !categories.contains(&c) {
                categories.push(c);
            }
        }
        if !categories.is_empty() {
            url.push_str(&format!("&cat={}", categories.join(",")));
        }
        url.push_str(&format!("&apikey={API_KEY}"));
        if let Some(limit) = query.limit.filter(|l| *l > 0) {
            params.push(("limit", limit.to_string()));
        }
        if let Some(offset) = query.offset {
            params.push(("offset", offset.to_string()));
        }
        let url = format!("{url}&{}", common::query_string(&params));
        let req = HttpRequest::get(url)
            .header("Accept", common::ACCEPT_RSS)
            .header("Authorization", &self.authorization());
        Ok(vec![vec![vec![IndexerRequest::new(req)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        FeedParser { protocol: Protocol::Usenet, categories: &self.info.categories }.parse(response)
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut req = HttpRequest::get(link.as_str()).header("Authorization", &self.authorization());
        req.cookies = session.cookies.clone();
        Ok(req)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_nzb(data)
    }
}
