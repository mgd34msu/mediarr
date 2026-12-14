//! Torrents.csv: a self-hostable open source torrent search engine, searched through its JSON
//! service.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;

use super::common::{self, category};
use crate::cardigann::template::url_encode;
use crate::categories::CategoryMap;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::magnet;
use crate::model::{Privacy, Protocol, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, no_validation};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "TorrentsCSV", info, fields, validate: no_validation, build }
}

fn info() -> IndexerInfo {
    let mut map = CategoryMap::new();
    map.add("1", category(8000), None);
    IndexerInfo {
        legacy_links: common::strings(&["https://torrents-csv.ml/"]),
        capabilities: common::capabilities(&[P::Q, P::Season, P::Ep], &[P::Q], &[], &[], &map),
        categories: map,
        supports_rss: false,
        ..common::info(
            "TorrentsCSV",
            "Torrents.csv is a self-hostable open source torrent search engine and database",
            Protocol::Torrent,
            Privacy::Public,
            &["https://torrents-csv.com/"],
        )
    }
}

fn fields() -> Vec<SchemaField> {
    Vec::new()
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(TorrentsCsv { info: info(), base_url: settings.base_url.trim_end_matches('/').to_string() }))
}

/// The TorrentsCSV indexer.
#[derive(Debug)]
pub struct TorrentsCsv {
    info: IndexerInfo,
    /// The site address without its final `/`.
    base_url: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TorrentsCsvResponse {
    torrents: Option<Vec<Option<TorrentsCsvTorrent>>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct TorrentsCsvTorrent {
    infohash: Option<String>,
    name: Option<String>,
    size_bytes: Option<i64>,
    created_unix: Option<i64>,
    leechers: Option<i32>,
    seeders: Option<i32>,
    completed: Option<i32>,
}

#[async_trait]
impl Indexer for TorrentsCsv {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = match query.kind {
            SearchType::Music | SearchType::Book => return Ok(Vec::new()),
            SearchType::Tv => common::tv_search_string(query),
            SearchType::Search | SearchType::Movie => query.sanitized_term(),
        };
        // The service needs a term of three characters at least.
        if term.trim().is_empty() || term.chars().count() < 3 {
            return Ok(Vec::new());
        }
        let url = format!(
            "{}/service/search?{}",
            self.base_url,
            common::query_string(&[("size", "100".into()), ("q", term)])
        );
        Ok(vec![vec![vec![common::get(url, common::ACCEPT_JSON)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let parsed: TorrentsCsvResponse =
            serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
        let mut out = Vec::new();
        for torrent in parsed.torrents.unwrap_or_default().into_iter().flatten() {
            let hash = torrent.infohash.unwrap_or_default();
            let title = torrent.name.unwrap_or_default();
            let seeders = torrent.seeders.unwrap_or(0);
            let leechers = torrent.leechers.unwrap_or(0);
            out.push(Release {
                guid: Some(format!("magnet:?xt=urn:btih:{hash}")),
                // The site has no page of a torrent; a search for its name is the nearest.
                info_url: Some(format!("{}/search?q={}", self.base_url, url_encode(&title))),
                magnet_url: magnet::build_public(&hash, &title),
                info_hash: Some(hash),
                title: Some(title),
                categories: vec![category(8000)],
                publish_date: crate::dates::from_unix(torrent.created_unix.unwrap_or(0)),
                size: Some(torrent.size_bytes.unwrap_or(0)),
                grabs: Some(torrent.completed.unwrap_or(0)),
                seeders: Some(seeders),
                peers: Some(leechers + seeders),
                download_volume_factor: Some(0.0),
                upload_volume_factor: Some(1.0),
                ..Release::default()
            });
        }
        out.sort_by_key(|r| std::cmp::Reverse(r.publish_date));
        Ok(out)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        common::validate_torrent(data)
    }
}
