//! Hadouken, through its JSON-RPC API (`/api`) with HTTP basic authentication.
//!
//! Behaviour follows upstream `Download/Clients/Hadouken`: a label per media type set when a
//! torrent is added, the list of the web UI read as rows, and removal with or without the
//! data. Hadouken 5.1 or later is needed.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use mediarr_http::{Request, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};

use super::{ClientKind, Context, DownloadClient, usual_host};
use crate::connection::{base_url, basic_auth, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "hadouken",
        name: "Hadouken",
        protocol: Protocol::Torrent,
        description: "A BitTorrent client for Windows that runs as a service, with a JSON-RPC API.",
        info_url: "https://github.com/hadouken/hadouken",
        fields: settings_fields,
        allowlist,
        service_url: super::usual_service_url,
        host: usual_host,
        build,
    }
}

/// The calls Mediarr makes that only read.
fn allowlist() -> mediarr_http::ReadAllowlist {
    mediarr_http::ReadAllowlist::builder("hadouken")
        .post_json_field(
            "api",
            r"/api",
            "method",
            &["core.getSystemInfo", "webui.list", "webui.getSettings"],
            &["jsonrpc", "method", "params", "id"],
        )
        .build()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(7070),
        fields::use_ssl(),
        fields::url_base(
            "Adds a prefix to the Hadouken address, such as http://[host]:[port]/[urlBase]/api.",
            "",
        ),
        fields::username().required(),
        fields::password().required(),
        fields::category(
            scopes,
            "A label of its own keeps Mediarr's downloads apart from everything else in Hadouken.",
        ),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    use_ssl: bool,
    url_base: String,
    username: String,
    password: String,
    category: PerMedia<String>,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    if settings.username.trim().is_empty() || settings.password.is_empty() {
        return Err(Error::invalid("Hadouken needs a user name and a password"));
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(Hadouken { context, settings, base, next_id: AtomicU64::new(1) }))
}

struct Hadouken {
    context: Context,
    settings: Settings,
    base: String,
    next_id: AtomicU64,
}

/// One torrent, from a row of `webui.list`.
#[derive(Debug, Default)]
struct Torrent {
    hash: String,
    state: i64,
    name: String,
    total_size: i64,
    progress: f64,
    downloaded: i64,
    uploaded: i64,
    download_rate: i64,
    label: String,
    error: String,
    save_path: String,
}

impl Torrent {
    fn from_row(row: &[Value]) -> Option<Self> {
        let text = |i: usize| row.get(i).map(|v| v.as_str().map(str::to_string).unwrap_or_default());
        let int = |i: usize| row.get(i).and_then(|v| v.as_i64().or_else(|| v.as_f64().map(|f| f as i64)));
        Some(Self {
            hash: text(0)?,
            state: int(1)?,
            name: text(2)?,
            total_size: int(3).unwrap_or(0),
            progress: row.get(4).and_then(Value::as_f64).unwrap_or(0.0),
            downloaded: int(5).unwrap_or(0),
            uploaded: int(6).unwrap_or(0),
            download_rate: int(9).unwrap_or(0),
            label: text(11).unwrap_or_default(),
            error: text(21).unwrap_or_default(),
            save_path: text(26).unwrap_or_default(),
        })
    }

    /// Progress is counted in tenths of a percent.
    fn is_finished(&self) -> bool {
        self.progress >= 1000.0
    }

    fn downloading(&self) -> bool {
        self.state & 1 == 1
    }

    fn checking(&self) -> bool {
        !self.downloading() && self.state & 2 == 2
    }

    fn paused(&self) -> bool {
        !self.downloading() && !self.checking() && self.state & 32 == 32
    }

    fn queued_for_checking(&self) -> bool {
        !self.downloading() && !self.checking() && !self.paused() && self.state & 64 == 64
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct SystemInfo {
    versions: BTreeMap<String, String>,
}

impl Hadouken {
    fn url(&self) -> String {
        format!("{}/api", self.base)
    }

    async fn call(&self, method: &str, params: Value, change: Option<&str>) -> Result<Value> {
        let connection = &self.context.connection;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({ "jsonrpc": "2.0", "method": method, "params": params, "id": id });
        let request = Request::post(&self.url())
            .map_err(request_error)?
            .header("Authorization", &basic_auth(&self.settings.username, &self.settings.password))
            .map_err(request_error)?
            .header("Accept", "application/json-rpc, application/json")
            .map_err(request_error)?
            .json(&body)
            .map_err(request_error)?;
        let response = match change {
            Some(what) => connection.change_raw(what, request).await?,
            None => connection.read_raw(request).await?,
        };
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(connection.refused("the user name or password was not accepted"));
        }
        let response = connection.check(response).await?;
        let answer: Value = connection.json(response).await?;
        if let Some(error) = answer.get("error").filter(|e| !e.is_null()) {
            return Err(connection.error(format!("{method} failed: {error}")));
        }
        Ok(answer.get("result").cloned().unwrap_or(Value::Null))
    }

    async fn torrents(&self) -> Result<Vec<Torrent>> {
        let value = self.call("webui.list", json!([]), None).await?;
        let rows = value.get("torrents").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            match row.as_array().and_then(|r| Torrent::from_row(r)) {
                Some(torrent) => out.push(torrent),
                None => {
                    tracing::warn!(client = %self.context.name(), "a torrent of Hadouken could not be read")
                }
            }
        }
        Ok(out)
    }

    async fn system_info(&self) -> Result<SystemInfo> {
        let value = self.call("core.getSystemInfo", json!([]), None).await?;
        serde_json::from_value(value).map_err(|error| {
            self.context.connection.error(format!("gave system information that could not be read: {error}"))
        })
    }
}

#[async_trait::async_trait]
impl DownloadClient for Hadouken {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let label = self.settings.category.text(request.media_type);
        match &request.payload {
            Payload::Magnet { uri, hash } => {
                self.call(
                    "webui.addTorrent",
                    json!(["url", uri, { "label": label }]),
                    Some("adding a torrent"),
                )
                .await?;
                Ok(hash.to_uppercase())
            }
            Payload::TorrentFile { bytes, hash, .. } => {
                use base64::Engine;
                let data = base64::engine::general_purpose::STANDARD.encode(bytes);
                let added = self
                    .call(
                        "webui.addTorrent",
                        json!(["file", data, { "label": label }]),
                        Some("adding a torrent"),
                    )
                    .await?;
                Ok(added.as_str().filter(|h| !h.trim().is_empty()).unwrap_or(hash).to_uppercase())
            }
            Payload::Nzb { .. } => Err(Error::Unsupported("Hadouken does not download from usenet".into())),
        }
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let categories = self.settings.category.set_values();
        let torrents = self.torrents().await?;
        let mut out = Vec::with_capacity(torrents.len());
        for torrent in torrents {
            let category = categories.iter().find(|c| torrent.label == **c).map(|c| c.to_string());
            if !categories.is_empty() && category.is_none() {
                continue;
            }
            let mut item =
                ClientItem::new(torrent.hash.to_uppercase(), torrent.name.clone(), ItemStatus::Downloading);
            item.category = category;
            if !torrent.save_path.trim().is_empty() {
                let local = self.context.remap.to_local(&self.settings.host, &torrent.save_path);
                item.output_path = Some(paths::join(&local, &torrent.name));
            }
            item.total_size = torrent.total_size;
            item.remaining_size = (torrent.total_size - torrent.downloaded).max(0);
            item.remaining_time =
                (torrent.download_rate > 0).then(|| item.remaining_size / torrent.download_rate);
            item.seed_ratio = Some(if torrent.downloaded <= 0 {
                0.0
            } else {
                torrent.uploaded as f64 / torrent.downloaded as f64
            });
            item.status = if !torrent.error.trim().is_empty() {
                item.message = Some(torrent.error.clone());
                ItemStatus::Warning
            } else if torrent.is_finished() && !torrent.checking() {
                ItemStatus::Completed
            } else if torrent.queued_for_checking() {
                ItemStatus::Queued
            } else if torrent.paused() {
                ItemStatus::Paused
            } else {
                ItemStatus::Downloading
            };
            let done = self.context.definition.remove_completed && torrent.is_finished() && torrent.paused();
            item.can_be_removed = done;
            item.can_move_files = done;
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let action = if delete_data { "removedata" } else { "remove" };
        self.call("webui.perform", json!([action, [item.download_id]]), Some("removing a torrent"))
            .await
            .map(|_| ())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let config: BTreeMap<String, Value> =
            serde_json::from_value(self.call("webui.getSettings", json!([]), None).await?)
                .unwrap_or_default();
        let save = config.get("bittorrent.defaultSavePath").and_then(Value::as_str).unwrap_or("").trim();
        let output_root_folders = if save.is_empty() {
            Vec::new()
        } else {
            vec![self.context.remap.to_local(&self.settings.host, save)]
        };
        Ok(ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            sorting_mode: None,
            removes_completed_downloads: false,
            output_root_folders,
        })
    }

    async fn test(&self) -> Vec<TestFailure> {
        match self.system_info().await {
            Ok(info) => {
                let version = info.versions.get("hadouken").cloned().unwrap_or_default();
                let parsed: Vec<u32> = version.split('.').map_while(|p| p.trim().parse().ok()).collect();
                let at_least = parsed.first().copied().unwrap_or(0) > 5
                    || (parsed.first() == Some(&5) && parsed.get(1).copied().unwrap_or(0) >= 1);
                if !at_least {
                    return vec![TestFailure::error(
                        None,
                        format!(
                            "Hadouken 5.1 or later is needed; this one is {}",
                            if version.is_empty() { "unknown" } else { &version }
                        ),
                    )];
                }
            }
            Err(error) => {
                let field = match error {
                    Error::Authentication { .. } => Some("password"),
                    _ => Some("host"),
                };
                return vec![TestFailure::error(field, error.to_string())];
            }
        }
        match self.torrents().await {
            Ok(_) => Vec::new(),
            Err(error) => {
                vec![TestFailure::error(None, format!("The list of torrents could not be read: {error}"))]
            }
        }
    }

    fn configured_categories(&self) -> Vec<(String, String)> {
        self.settings
            .category
            .iter()
            .filter(|(_, c)| !c.is_empty())
            .map(|(s, c)| (s.clone(), c.clone()))
            .collect()
    }
}
