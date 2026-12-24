//! BroadcasTheNet: a TV tracker searched through its JSON-RPC API (`getTorrents`).

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use super::common::{
    Modes, OrderedMap, category_map, daily_episode, field, int, int32, secret_textbox, text, torrent_info,
    validate_torrent,
};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{IndexerFlag, Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const PAGE_SIZE: u32 = 100;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "BroadcastheNet", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let categories = category_map(&[
        ("SD", 5030, Some("SD")),
        ("720p", 5040, Some("720p")),
        ("1080p", 5040, Some("1080p")),
        ("1080i", 5040, Some("1080i")),
        ("2160p", 5045, Some("2160p")),
        ("Portable Device", 5030, Some("Portable Device")),
    ]);
    let mut info = torrent_info(
        "BroadcasTheNet",
        "BroadcasTheNet (BTN) is an invite-only torrent tracker focused on TV shows",
        Privacy::Private,
        &["https://api.broadcasthe.net/"],
        &["http://api.broadcasthe.net/"],
        Modes { tv: &[P::Q, P::Season, P::Ep, P::TvdbId, P::ImdbId, P::RId], ..Modes::default() },
        categories,
    );
    info.capabilities.limits_default = Some(100);
    info.capabilities.limits_max = Some(1000);
    info.supports_pagination = true;
    info
}

fn fields() -> Vec<SchemaField> {
    vec![secret_textbox("apiKey", "ApiKey", "")]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("apiKey", "ApiKey")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(BroadcastheNet {
        info: info(),
        api_key: settings.text("apiKey"),
        base_url: settings.base_url,
    }))
}

/// The BroadcasTheNet indexer.
pub struct BroadcastheNet {
    info: IndexerInfo,
    base_url: String,
    api_key: String,
}

impl std::fmt::Debug for BroadcastheNet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("BroadcastheNet").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

/// The filter of a `getTorrents` call; members not set are left out.
#[derive(Debug, Clone, Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct TorrentQuery {
    #[serde(skip_serializing_if = "Option::is_none")]
    category: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    search: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tvdb: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    imdb: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    tvrage: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RpcResponse {
    #[serde(default, alias = "Result")]
    result: Option<RpcResult>,
    #[serde(default, alias = "Error")]
    error: Option<Value>,
}

#[derive(Debug, Deserialize)]
struct RpcResult {
    #[serde(default, alias = "Results")]
    results: Value,
    #[serde(default, alias = "Torrents")]
    torrents: OrderedMap,
}

/// An id for a JSON-RPC call: eight hex digits, as a GUID's first eight. The same call has the
/// same one, by which two searches are seen to ask for the same.
fn call_id(params: &Value) -> String {
    use std::hash::{Hash, Hasher};
    let mut hasher = std::hash::DefaultHasher::new();
    params.to_string().hash(&mut hasher);
    format!("{:08x}", hasher.finish() as u32)
}

impl BroadcastheNet {
    fn request(&self, query: &TorrentQuery, results: u32, offset: u32) -> Vec<IndexerRequest> {
        let params = serde_json::json!([self.api_key, query, results, offset]);
        let id = call_id(&params);
        let body = serde_json::json!({
            "jsonrpc": "2.0",
            "method": "getTorrents",
            "params": params,
            "id": id,
        });
        let req =
            HttpRequest::post(self.base_url.clone()).body("application/json", body.to_string().into_bytes());
        vec![IndexerRequest::new(req)]
    }

    fn title(torrent: &Value) -> String {
        static H265: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\b(H\.?265)\b").unwrap_or_else(|e| panic!("{e}")));
        static H264: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\b(H\.?264)\b").unwrap_or_else(|e| panic!("{e}")));
        let mut name = text(torrent, "ReleaseName").unwrap_or_default().replace('\\', "");
        let container = text(torrent, "Container").unwrap_or_default().to_uppercase();
        if container == "M2TS" || container == "ISO" {
            name = H265.replace_all(&name, "HEVC").into_owned();
            name = H264.replace_all(&name, "AVC").into_owned();
        }
        name
    }
}

#[async_trait]
impl Indexer for BroadcastheNet {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> std::time::Duration {
        std::time::Duration::from_secs(5)
    }

    fn page_size(&self) -> usize {
        PAGE_SIZE as usize
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    /// The site answers 503 when the hour's requests are used up.
    fn claims_status(&self, status: u16) -> bool {
        status == 503
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let results = query
            .limit
            .filter(|l| *l > 0)
            .unwrap_or_else(|| self.info.capabilities.limits_default.unwrap_or(PAGE_SIZE));
        let offset = query.offset.unwrap_or(0);
        let term = query.term().to_string();
        let mut params = TorrentQuery::default();
        if !term.trim().is_empty() {
            params.search = Some(term.replace(' ', "%"));
        }
        match query.kind {
            SearchType::Search => Ok(vec![vec![self.request(&params, results, offset)]]),
            SearchType::Tv => {
                let imdb = query.full_imdb_id();
                let tvdb = query.tvdb_id.filter(|i| *i > 0);
                let rage = query.rage_id.filter(|i| *i > 0);
                if let Some(id) = tvdb {
                    params.tvdb = Some(id.to_string());
                } else if let Some(id) = imdb.clone() {
                    params.imdb = Some(id);
                } else if let Some(id) = rage {
                    params.tvrage = Some(id.to_string());
                }
                let season = query.season.unwrap_or(0);
                let episode = query.episode.as_deref().unwrap_or("").trim();
                let mut tiers = Vec::new();
                if query.season_is_year() {
                    // The episodes of a daily show are named by their date.
                    let mut days = params.clone();
                    days.category = Some("Episode".into());
                    days.name = Some(format!("{season}%"));
                    tiers.push(vec![self.request(&days, results, offset)]);
                }
                let mut pageables = Vec::new();
                if season > 0 && episode.is_empty() {
                    // A whole season: the season packs, then its single episodes.
                    params.category = Some("Season".into());
                    params.name = Some(format!("Season {season}%"));
                    pageables.push(self.request(&params, results, offset));
                    let mut episodes = params.clone();
                    episodes.category = Some("Episode".into());
                    episodes.name = Some(format!("S{season:02}E%"));
                    pageables.push(self.request(&episodes, results, offset));
                } else if let Some(date) = daily_episode(query) {
                    params.name = Some(format!("{}%", date.format("%Y.%m.%d")));
                    params.category = Some("Episode".into());
                    pageables.push(self.request(&params, results, offset));
                } else if let Some(number) = episode.parse::<i32>().ok().filter(|e| season > 0 && *e > 0) {
                    params.name = Some(if number < 100 {
                        format!("S{season:02}E%{number:02}%")
                    } else {
                        format!("S{season:02}E{number:02}%")
                    });
                    params.category = Some("Episode".into());
                    pageables.push(self.request(&params, results, offset));
                } else if !term.trim().is_empty()
                    && term.trim().parse::<i32>().is_ok()
                    && (tvdb.is_some() || imdb.is_some() || rage.is_some())
                {
                    // An absolute episode number cannot be searched for by id.
                    return Ok(Vec::new());
                } else {
                    pageables.push(self.request(&params, results, offset));
                }
                tiers.push(pageables);
                Ok(tiers)
            }
            SearchType::Movie | SearchType::Music | SearchType::Book => Ok(Vec::new()),
        }
    }

    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        static PROTOCOL: LazyLock<Regex> =
            LazyLock::new(|| Regex::new("^https?:").unwrap_or_else(|e| panic!("{e}")));
        match response.status {
            401 => return Err(IndexerError::Auth("API Key invalid or not authorized".into())),
            404 => {
                return Err(IndexerError::Status {
                    status: 404,
                    message: "Indexer API call returned NotFound, the Indexer API may have changed.".into(),
                });
            }
            503 => {
                return Err(IndexerError::RequestLimit(
                    "Cannot do more than 150 API requests per hour.".into(),
                ));
            }
            200 => {}
            other => {
                return Err(IndexerError::Status {
                    status: other,
                    message: format!("Indexer API call returned an unexpected StatusCode [{other}]"),
                });
            }
        }
        if response.content_type().is_some_and(|c| c.contains("text/html")) {
            return Err(IndexerError::Parse(
                "Indexer responded with html content. Site is likely blocked or unavailable.".into(),
            ));
        }
        let content = response.text(encoding_rs::UTF_8);
        if content.to_lowercase().contains("call limit exceeded") {
            return Err(IndexerError::RequestLimit("Cannot do more than 150 API requests per hour.".into()));
        }
        if content == "Query execution was interrupted" {
            return Err(IndexerError::Parse("Indexer API returned an internal server error".into()));
        }
        let rpc: RpcResponse = serde_json::from_str(&content)
            .map_err(|e| IndexerError::Parse(format!("the answer is not JSON-RPC: {e}")))?;
        let result = match (rpc.error.filter(|e| !e.is_null()), rpc.result) {
            (None, Some(result)) => result,
            (error, _) => {
                let error = error.map(|e| e.to_string()).unwrap_or_default();
                return Err(IndexerError::Parse(format!("Indexer API call returned an error [{error}]")));
            }
        };
        let count = match &result.results {
            Value::Number(n) => n.as_i64().unwrap_or(0),
            Value::String(s) => s.trim().parse().unwrap_or(0),
            _ => 0,
        };
        let mut releases = Vec::new();
        if count == 0 || result.torrents.0.is_empty() {
            return Ok(releases);
        }

        let scheme = url::Url::parse(&request.http.url)
            .map(|u| u.scheme().to_string())
            .unwrap_or_else(|_| "https".into());
        let protocol = format!("{scheme}:");
        for (_, torrent) in &result.torrents.0 {
            let origin = text(torrent, "Origin").unwrap_or_default().to_uppercase();
            let torrent_id = int(torrent, "TorrentID").unwrap_or(0);
            let group_id = int(torrent, "GroupID").unwrap_or(0);
            let seeders = int32(torrent, "Seeders").unwrap_or(0);
            let leechers = int32(torrent, "Leechers").unwrap_or(0);
            let category = text(torrent, "Category").unwrap_or_default().to_uppercase();
            let resolution = text(torrent, "Resolution").unwrap_or_default();
            let mut release = Release {
                guid: Some(format!("BTN-{torrent_id}")),
                info_url: Some(format!(
                    "{protocol}//broadcasthe.net/torrents.php?id={group_id}&torrentid={torrent_id}"
                )),
                download_url: Some(
                    PROTOCOL
                        .replace(&text(torrent, "DownloadURL").unwrap_or_default(), protocol.as_str())
                        .into_owned(),
                ),
                title: Some(Self::title(torrent)),
                categories: self.info.categories.from_tracker(&resolution),
                info_hash: text(torrent, "InfoHash"),
                size: Some(int(torrent, "Size").unwrap_or(0)),
                grabs: int32(torrent, "Snatched"),
                seeders: Some(seeders),
                peers: Some(leechers + seeders),
                publish_date: crate::dates::from_unix(int(torrent, "Time").unwrap_or(0)),
                scene: Some(origin == "SCENE"),
                container: text(torrent, "Container"),
                download_volume_factor: Some(0.0),
                upload_volume_factor: Some(1.0),
                minimum_ratio: Some(1.0),
                // Five days for a season, a day for an episode.
                minimum_seed_time: Some(if category == "SEASON" { 432_000 } else { 86_400 }),
                ..Release::default()
            };
            if origin == "INTERNAL" {
                release.add_flag(IndexerFlag::Internal);
            }
            if let Some(id) = int(torrent, "TvdbID").filter(|i| *i > 0) {
                release.tvdb_id = id;
            }
            if let Some(id) = int(torrent, "TvrageID").filter(|i| *i > 0) {
                release.tv_rage_id = id;
            }
            if let Some(id) = field(torrent, "ImdbID").and_then(|v| match v {
                Value::String(s) => s.trim().parse::<i32>().ok(),
                Value::Number(n) => n.as_i64().and_then(|n| i32::try_from(n).ok()),
                _ => None,
            }) {
                release.imdb_id = i64::from(id);
            }
            if release.categories.is_empty() {
                release.categories = vec![super::common::cat(5000)];
            }
            releases.push(release);
        }
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
