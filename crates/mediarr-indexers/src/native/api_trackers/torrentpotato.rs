//! TorrentPotato: the JSON torrent provider API once made for CouchPotato, at an address the
//! user gives.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::Value;

use super::common::{
    ACCEPT_JSON, Modes, Params, cat, category_map, field, int, int32, json_datetime, password, text, textbox,
    torrent_info, validate_torrent,
};
use crate::cardigann::filters::html_decode;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const DEFAULT_URL: &str = "http://127.0.0.1";

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "TorrentPotato", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    torrent_info(
        "TorrentPotato",
        "A JSON based torrent provider previously developed for CouchPotato",
        Privacy::Private,
        &[],
        &[],
        Modes { movie: &[P::Q, P::ImdbId], ..Modes::default() },
        category_map(&[("1", 2000, None)]),
    )
}

fn fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("baseUrl", "API URL", "textbox", Value::String(DEFAULT_URL.into()))
            .help("URL to TorrentPotato API"),
        textbox("user", "Username", "Indexer Username"),
        password("passkey", "Passkey", "Indexer Passkey"),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    let mut out = required(settings, &[("user", "Username"), ("passkey", "Passkey")]);
    match settings.opt_text("baseUrl").map(|u| url::Url::parse(&u)) {
        Some(Ok(u)) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
        _ => out.push(("baseUrl".into(), "must be a valid http or https address".into())),
    }
    out
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    let api_url = settings.opt_text("baseUrl").unwrap_or_else(|| DEFAULT_URL.into());
    let mut info = info();
    info.links = vec![api_url.clone()];
    Ok(Arc::new(TorrentPotato {
        info,
        api_url,
        user: settings.text("user"),
        passkey: settings.text("passkey"),
    }))
}

/// The TorrentPotato indexer.
pub struct TorrentPotato {
    info: IndexerInfo,
    api_url: String,
    user: String,
    passkey: String,
}

impl std::fmt::Debug for TorrentPotato {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TorrentPotato")
            .field("api_url", &self.api_url)
            .field("user", &self.user)
            .finish_non_exhaustive()
    }
}

impl TorrentPotato {
    fn request(&self, term: &str, imdb: Option<String>) -> RequestTiers {
        let mut params = Params::new();
        params.set("passkey", &self.passkey);
        params.set("user", &self.user);
        if let Some(imdb) = imdb {
            params.set("imdbid", imdb);
        }
        params.set("search", if term.trim().is_empty() { " " } else { term });
        let separator = if self.api_url.contains('?') { '&' } else { '?' };
        let url = format!("{}{separator}{}", self.api_url, params.query());
        vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_JSON))]]]
    }
}

#[async_trait]
impl Indexer for TorrentPotato {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        Ok(match query.kind {
            SearchType::Movie => self.request(query.term(), query.full_imdb_id()),
            SearchType::Search => self.request(query.term(), None),
            SearchType::Tv | SearchType::Music | SearchType::Book => Vec::new(),
        })
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        static GUID: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new(r"^magnet:\?xt=urn:btih:([a-f0-9]+)").unwrap_or_else(|e| panic!("{e}"))
        });
        if response.status != 200 {
            return Err(IndexerError::Status {
                status: response.status,
                message: format!("Indexer API call returned an unexpected StatusCode [{}]", response.status),
            });
        }
        let json: Value = serde_json::from_slice(&response.body)
            .map_err(|e| IndexerError::Parse(format!("the answer is not JSON: {e}")))?;
        if let Some(error) = field(&json, "error") {
            let error = match error {
                Value::String(s) => s.clone(),
                other => other.to_string(),
            };
            return Err(IndexerError::Parse(format!("Indexer API call returned an error [{error}]")));
        }
        let Some(results) = field(&json, "results").and_then(Value::as_array) else { return Ok(Vec::new()) };
        let mut releases = Vec::new();
        for torrent in results {
            let download = text(torrent, "download_url").unwrap_or_default();
            let guid = match GUID.captures(&download) {
                Some(c) => format!("potato-{}", &c[1]),
                None => format!("potato-{download}"),
            };
            let seeders = int32(torrent, "seeders").unwrap_or(0);
            releases.push(Release {
                guid: Some(guid),
                title: text(torrent, "release_name").map(|t| html_decode(&t)),
                categories: vec![cat(2000)],
                size: Some(int(torrent, "size").unwrap_or(0).saturating_mul(1000 * 1000)),
                download_url: Some(download),
                info_url: text(torrent, "details_url"),
                imdb_id: crate::parse_util::imdb_id(text(torrent, "imdb_id").as_deref()).map_or(0, i64::from),
                publish_date: text(torrent, "publish_date").and_then(|d| json_datetime(&d, now)),
                seeders: Some(seeders),
                peers: Some(int32(torrent, "leechers").unwrap_or(0) + seeders),
                ..Release::default()
            });
        }
        releases.sort_by_key(|r| std::cmp::Reverse(r.publish_date));
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
