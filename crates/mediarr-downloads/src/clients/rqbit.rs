//! rqbit, through its HTTP API (version 8 and later).
//!
//! Behaviour follows upstream `Download/Clients/RQBit`: torrents and magnet links are posted
//! to `/torrents`, the list is read with its statistics, and torrents are removed with
//! `/delete` (files too) or `/forget`. rqbit has no categories, so every torrent in it is
//! listed. The indexer's seed goals are kept by Mediarr for the torrents it added while it
//! runs.

use std::sync::Arc;

use mediarr_http::Request;
use serde::Deserialize;
use serde_json::Value;

use super::local_files::SeedGoals;
use super::{ClientKind, Context, DownloadClient, usual_host, usual_service_url};
use crate::connection::{base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "rqbit",
        name: "rqbit",
        protocol: Protocol::Torrent,
        description: "A BitTorrent client written in Rust, with an HTTP API.",
        info_url: "https://github.com/ikatson/rqbit",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build,
    }
}

/// The reads: the version and the list of torrents. Only without a URL base: with one, the
/// address of the version could not be told from the others.
fn allowlist() -> mediarr_http::ReadAllowlist {
    mediarr_http::ReadAllowlist::builder("rqbit").get("root", r"/?").get("torrents", r"/torrents").build()
}

fn settings_fields(_scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(3030),
        fields::use_ssl(),
        fields::url_base("Adds a prefix to the rqbit address, such as http://[host]:[port]/[urlBase].", "/"),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    use_ssl: bool,
    url_base: String,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(RQBit { context, settings, base, seeds: SeedGoals::default() }))
}

struct RQBit {
    context: Context,
    settings: Settings,
    base: String,
    seeds: SeedGoals,
}

#[derive(Debug, Deserialize)]
struct Root {
    #[serde(default)]
    version: String,
}

#[derive(Debug, Default, Deserialize)]
struct TorrentList {
    #[serde(default)]
    torrents: Vec<TorrentWithStats>,
}

#[derive(Debug, Deserialize)]
struct TorrentWithStats {
    #[serde(default)]
    info_hash: String,
    #[serde(default)]
    name: Option<String>,
    #[serde(default)]
    output_folder: String,
    #[serde(default)]
    stats: Option<Stats>,
}

#[derive(Debug, Default, Deserialize)]
struct Stats {
    /// A name such as `live`, or the number of one in older versions.
    #[serde(default)]
    state: Value,
    #[serde(default)]
    error: Option<String>,
    #[serde(default)]
    progress_bytes: i64,
    #[serde(default)]
    uploaded_bytes: i64,
    #[serde(default)]
    total_bytes: i64,
    #[serde(default)]
    finished: bool,
    #[serde(default)]
    live: Option<Live>,
}

#[derive(Debug, Default, Deserialize)]
struct Live {
    #[serde(default)]
    download_speed: Option<Speed>,
    #[serde(default)]
    time_remaining: Option<TimeRemaining>,
}

#[derive(Debug, Default, Deserialize)]
struct Speed {
    /// Mebibytes a second.
    #[serde(default)]
    mbps: f64,
}

#[derive(Debug, Default, Deserialize)]
struct TimeRemaining {
    #[serde(default)]
    duration: Option<DurationValue>,
}

#[derive(Debug, Default, Deserialize)]
struct DurationValue {
    #[serde(default)]
    secs: i64,
}

#[derive(Debug, Default, Deserialize)]
struct Added {
    #[serde(default)]
    details: Option<AddedDetails>,
}

#[derive(Debug, Default, Deserialize)]
struct AddedDetails {
    #[serde(default)]
    info_hash: String,
}

/// The states rqbit has, by name: initializing, paused, live, error, invalid.
fn state_name(state: &Value) -> String {
    match state {
        Value::String(name) => name.to_ascii_lowercase(),
        Value::Number(n) => match n.as_i64() {
            Some(0) => "initializing",
            Some(1) => "paused",
            Some(2) => "live",
            Some(3) => "error",
            _ => "invalid",
        }
        .to_string(),
        _ => String::new(),
    }
}

/// A version such as 8.0.0 in a longer text.
fn version_of(text: &str) -> Option<(u32, u32, u32)> {
    let re = regex::Regex::new(r"(\d+)\.(\d+)\.(\d+)").ok()?;
    let found = re.captures(text)?;
    Some((found[1].parse().ok()?, found[2].parse().ok()?, found[3].parse().ok()?))
}

impl RQBit {
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base.trim_end_matches('/'))
    }

    async fn version(&self) -> Result<String> {
        let connection = &self.context.connection;
        let response = connection.read(Request::get(&self.url("/")).map_err(request_error)?).await?;
        let root: Root = connection.json(response).await?;
        Ok(root.version)
    }

    async fn torrents(&self) -> Result<Vec<TorrentWithStats>> {
        let connection = &self.context.connection;
        let request =
            Request::get(&self.url("/torrents")).map_err(request_error)?.query(&[("with_stats", "true")]);
        let response = connection.read(request).await?;
        Ok(connection.json::<TorrentList>(response).await?.torrents)
    }

    async fn post_torrent(&self, content_type: &str, body: Vec<u8>) -> Result<String> {
        let connection = &self.context.connection;
        let request = Request::post(&self.url("/torrents"))
            .map_err(request_error)?
            .query(&[("overwrite", "true")])
            .body(content_type, body)
            .map_err(request_error)?;
        let response = connection.change("adding a torrent", request).await?;
        let added: Added = connection.json(response).await?;
        Ok(added.details.map(|d| d.info_hash).unwrap_or_default())
    }
}

#[async_trait::async_trait]
impl DownloadClient for RQBit {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let (answered, hash) = match &request.payload {
            Payload::Magnet { uri, hash } => {
                (self.post_torrent("text/plain", uri.as_bytes().to_vec()).await?, hash)
            }
            Payload::TorrentFile { bytes, hash, .. } => {
                (self.post_torrent("application/x-bittorrent", bytes.to_vec()).await?, hash)
            }
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported("rqbit does not download from usenet".into()));
            }
        };
        let hash =
            if answered.trim().is_empty() { hash.to_uppercase() } else { answered.trim().to_uppercase() };
        self.seeds.remember(&hash, request.seed());
        Ok(hash)
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let mut out = Vec::new();
        for torrent in self.torrents().await? {
            let name = torrent.name.clone().unwrap_or_else(|| torrent.info_hash.clone());
            if torrent.output_folder.trim().is_empty() || torrent.output_folder.starts_with('.') {
                tracing::warn!(torrent = %name, "the torrent has no full download path in rqbit and is not handled");
                continue;
            }
            let stats = torrent.stats.unwrap_or_default();
            let path = if paths::file_name(&torrent.output_folder) == name {
                torrent.output_folder.clone()
            } else {
                paths::join(&torrent.output_folder, &name)
            };
            let hash = torrent.info_hash.to_uppercase();
            let state = state_name(&stats.state);
            let mut item = ClientItem::new(hash.clone(), name, ItemStatus::Paused);
            item.message = stats.error.clone().filter(|e| !e.is_empty());
            item.output_path = self.context.local_path(&self.settings.host, &path);
            item.total_size = stats.total_bytes;
            item.remaining_size = (stats.total_bytes - stats.progress_bytes).max(0);
            let ratio = if stats.progress_bytes > 0 {
                stats.uploaded_bytes as f64 / stats.progress_bytes as f64
            } else {
                0.0
            };
            item.seed_ratio = Some(ratio);
            let live = stats.live.as_ref();
            let rate = live
                .and_then(|l| l.download_speed.as_ref())
                .map(|s| (s.mbps * 1_048_576.0) as i64)
                .unwrap_or(0);
            item.remaining_time = live
                .and_then(|l| l.time_remaining.as_ref())
                .and_then(|t| t.duration.as_ref())
                .map(|d| d.secs)
                .or_else(|| (rate > 0).then(|| item.remaining_size / rate));
            item.status = if stats.finished {
                item.remaining_time = Some(0);
                ItemStatus::Completed
            } else if matches!(state.as_str(), "error" | "invalid") {
                ItemStatus::Warning
            } else if matches!(state.as_str(), "live" | "initializing") {
                ItemStatus::Downloading
            } else {
                ItemStatus::Paused
            };
            if self.context.definition.remove_completed && stats.finished {
                let done = self.seeds.reached(&self.context, &hash, ratio, None).await;
                item.can_be_removed = done;
                item.can_move_files = done;
            }
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let action = if delete_data { "delete" } else { "forget" };
        let request =
            Request::post(&self.url(&format!("/torrents/{}/{action}", item.download_id.to_lowercase())))
                .map_err(request_error)?;
        self.context.connection.change("removing a torrent", request).await.map(|_| ())
    }

    async fn status(&self) -> Result<ClientStatus> {
        Ok(ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            sorting_mode: None,
            removes_completed_downloads: false,
            output_root_folders: Vec::new(),
        })
    }

    async fn test(&self) -> Vec<TestFailure> {
        let version = match self.version().await {
            Ok(version) => version,
            Err(error) => {
                return vec![
                    TestFailure::error(Some("host"), format!("Mediarr could not connect to rqbit: {error}"))
                        .detail("Check the host, port and URL base, and that rqbit's HTTP API is on."),
                ];
            }
        };
        match version_of(&version) {
            None => vec![TestFailure::error(
                None,
                format!("The rqbit version '{version}' could not be read; is this rqbit's HTTP API?"),
            )],
            Some(found) if found < (8, 0, 0) => vec![TestFailure::error(
                None,
                format!("rqbit 8.0.0 or later is needed; this one is {}.{}.{}", found.0, found.1, found.2),
            )],
            Some(_) => match self.torrents().await {
                Ok(_) => Vec::new(),
                Err(error) => {
                    vec![TestFailure::error(None, format!("The list of torrents could not be read: {error}"))]
                }
            },
        }
    }
}
