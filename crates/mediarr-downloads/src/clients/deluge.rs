//! Deluge, through the JSON-RPC interface of its web UI (`/json`).
//!
//! Behaviour follows upstream `Download/Clients/Deluge`: signing in with the web UI password,
//! connecting the web UI to the daemon on this machine when it is not connected, labels of
//! the Label plugin as categories (and the post-import label), moving recent or older
//! releases to the top of the queue, adding paused, the download and completed folders, and
//! the seed ratio from the indexer.

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

use mediarr_http::{Request, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{ClientKind, Context, DownloadClient, QUEUE_PRIORITIES, priority_for, usual_host};
use crate::connection::{base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "deluge",
        name: "Deluge",
        protocol: Protocol::Torrent,
        description: "A free BitTorrent client, reached through its web UI.",
        info_url: "https://deluge-torrent.org/",
        fields: settings_fields,
        allowlist,
        service_url: super::usual_service_url,
        host: usual_host,
        build,
    }
}

/// The calls Mediarr makes that only read; `auth.login` is the sign-in.
fn allowlist() -> mediarr_http::ReadAllowlist {
    mediarr_http::ReadAllowlist::builder("deluge")
        .post_json_field(
            "json",
            r"/json",
            "method",
            &[
                "auth.login",
                "web.connected",
                "web.get_hosts",
                "web.update_ui",
                "system.listMethods",
                "daemon.info",
                "daemon.get_version",
                "core.get_config",
                "label.get_labels",
                "label.get_options",
            ],
            &["method", "params", "id"],
        )
        .build()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    let mut password = fields::password();
    password.help = "The password of Deluge's web UI.".into();
    password.default = Value::from("deluge");
    vec![
        fields::host(),
        fields::port(8112),
        fields::use_ssl(),
        fields::url_base("Adds a prefix to the Deluge address, such as http://[host]:[port]/[urlBase]/json.", ""),
        password,
        fields::category(
            scopes,
            "A label of its own keeps Mediarr's downloads apart from everything else in Deluge. It needs the Label plugin; Mediarr creates the label when it tests the client. Only a to z, 0 to 9 and -.",
        ),
        fields::imported_category(scopes),
        fields::recent_priority(scopes, &QUEUE_PRIORITIES, "last"),
        fields::older_priority(scopes, &QUEUE_PRIORITIES, "last"),
        Field::checkbox("addPaused", "Add paused", "Add torrents to Deluge paused.", false),
        Field::path(
            "downloadDirectory",
            "Download folder",
            "The folder on the Deluge machine downloads go to. Left empty, Deluge's own is used.",
        )
        .advanced()
        .per_media_same(scopes),
        Field::path(
            "completedDirectory",
            "Move completed to",
            "The folder on the Deluge machine finished downloads are moved to. Left empty, Deluge's own setting is used.",
        )
        .advanced()
        .per_media_same(scopes),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    use_ssl: bool,
    url_base: String,
    password: String,
    category: PerMedia<String>,
    imported_category: PerMedia<String>,
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
    add_paused: bool,
    download_directory: PerMedia<String>,
    completed_directory: PerMedia<String>,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    for category in settings.category.values().chain(settings.imported_category.values()) {
        if !category.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') {
            return Err(Error::invalid(format!(
                "the label {category} may only contain the letters a to z, the digits 0 to 9 and -"
            )));
        }
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(Deluge {
        context,
        settings,
        base,
        session: Mutex::new(false),
        next_id: AtomicU64::new(1),
        reconnected: AtomicBool::new(false),
    }))
}

struct Deluge {
    context: Context,
    settings: Settings,
    base: String,
    /// Signed in, with the web UI connected to the daemon.
    session: Mutex<bool>,
    next_id: AtomicU64,
    /// The web UI was told to reconnect to the daemon after it gave torrents without names.
    reconnected: AtomicBool,
}

/// The fields of a torrent that are asked for.
const TORRENT_FIELDS: &[&str] = &[
    "hash",
    "name",
    "state",
    "progress",
    "eta",
    "message",
    "is_finished",
    "save_path",
    "total_size",
    "total_done",
    "time_added",
    "active_time",
    "ratio",
    "is_auto_managed",
    "stop_at_ratio",
    "remove_at_ratio",
    "stop_ratio",
    "num_seeds",
    "num_peers",
];

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Torrent {
    hash: Option<String>,
    name: Option<String>,
    state: String,
    eta: f64,
    message: Option<String>,
    is_finished: bool,
    save_path: String,
    total_size: i64,
    total_done: i64,
    ratio: f64,
    is_auto_managed: bool,
    stop_at_ratio: bool,
    stop_ratio: f64,
    num_seeds: Option<i64>,
    num_peers: Option<i64>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct UpdateUi {
    torrents: Option<BTreeMap<String, Torrent>>,
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct LabelOptions {
    apply_move_completed: bool,
    move_completed: bool,
    move_completed_path: String,
}

#[derive(Debug, Deserialize)]
struct RpcError {
    #[serde(default)]
    message: String,
    #[serde(default)]
    code: i64,
}

/// What one call came back with.
enum Answer {
    Result(Value),
    /// Code 1 is "not authenticated", code 2 "unknown method" (the daemon is not connected).
    Error(RpcError),
}

impl Deluge {
    fn url(&self) -> String {
        format!("{}/json", self.base)
    }

    async fn execute(&self, method: &str, params: Value, change: Option<&str>) -> Result<Answer> {
        let connection = &self.context.connection;
        let id = self.next_id.fetch_add(1, Ordering::Relaxed);
        let body = json!({ "method": method, "params": params, "id": id });
        let request = Request::post(&self.url())
            .map_err(request_error)?
            .json(&body)
            .map_err(request_error)?
            .timeout(std::time::Duration::from_secs(15));
        let response = match change {
            Some(what) => connection.change_raw(what, request).await?,
            None => connection.read_raw(request).await?,
        };
        if response.status() == StatusCode::REQUEST_TIMEOUT {
            return Ok(Answer::Error(RpcError { message: "the request timed out".into(), code: 2 }));
        }
        let response = connection.check(response).await?;
        let answer: Value = connection.json(response).await?;
        match answer.get("error") {
            Some(error) if !error.is_null() => {
                let error: RpcError = serde_json::from_value(error.clone())
                    .unwrap_or(RpcError { message: error.to_string(), code: 0 });
                Ok(Answer::Error(error))
            }
            _ => Ok(Answer::Result(answer.get("result").cloned().unwrap_or(Value::Null))),
        }
    }

    async fn checked(&self, method: &str, params: Value, change: Option<&str>) -> Result<Value> {
        match self.execute(method, params, change).await? {
            Answer::Result(value) => Ok(value),
            Answer::Error(error) => {
                Err(self.context.connection.error(format!("{method} failed: {}", error.message)))
            }
        }
    }

    /// Signs in and makes sure the web UI is connected to a daemon.
    async fn sign_in(&self) -> Result<()> {
        let connection = &self.context.connection;
        let accepted = self.checked("auth.login", json!([self.settings.password]), None).await?;
        if accepted.as_bool() != Some(true) {
            return Err(connection.refused("Deluge did not accept the password"));
        }
        self.connect_daemon().await
    }

    async fn connect_daemon(&self) -> Result<()> {
        if self.checked("web.connected", json!([]), None).await?.as_bool() == Some(true) {
            return Ok(());
        }
        let hosts = self.checked("web.get_hosts", json!([]), None).await?;
        let hosts = hosts.as_array().cloned().unwrap_or_default();
        // Each host is [id, address, port, status]; the daemon on the web UI's own machine is
        // the one meant, else the first there is.
        let chosen = hosts
            .iter()
            .find(|h| h.get(1).and_then(Value::as_str) == Some("127.0.0.1"))
            .or_else(|| hosts.first())
            .and_then(|h| h.get(0).cloned());
        let Some(id) = chosen else {
            return Err(self.context.connection.error("has no daemon to connect the web UI to"));
        };
        self.checked("web.connect", json!([id]), Some("connecting the web UI to the daemon")).await?;
        Ok(())
    }

    /// Calls a method, signing in first when needed and once more when the session ran out.
    async fn call(&self, method: &str, params: Value, change: Option<&str>) -> Result<Value> {
        let mut signed_in = self.session.lock().await;
        if !*signed_in {
            self.sign_in().await?;
            *signed_in = true;
        }
        match self.execute(method, params.clone(), change).await? {
            Answer::Result(value) => Ok(value),
            Answer::Error(error) if matches!(error.code, 1 | 2) => {
                *signed_in = false;
                self.sign_in().await?;
                *signed_in = true;
                match self.execute(method, params, change).await? {
                    Answer::Result(value) => Ok(value),
                    Answer::Error(error) => Err(self.context.connection.refused(error.message)),
                }
            }
            Answer::Error(error) => Err(self
                .context
                .connection
                .error(format!("{method} failed: {} (code {})", error.message, error.code))),
        }
    }

    async fn methods(&self) -> Result<Vec<String>> {
        let value = self.call("system.listMethods", json!([]), None).await?;
        Ok(serde_json::from_value(value).unwrap_or_default())
    }

    async fn has_labels(&self) -> Result<bool> {
        Ok(self.methods().await?.iter().any(|m| m.starts_with("label.")))
    }

    async fn labels(&self) -> Result<Vec<String>> {
        let value = self.call("label.get_labels", json!([]), None).await?;
        Ok(serde_json::from_value(value).unwrap_or_default())
    }

    async fn version(&self) -> Result<String> {
        let methods = self.methods().await?;
        let method = if methods.iter().any(|m| m == "daemon.get_version") {
            "daemon.get_version"
        } else {
            "daemon.info"
        };
        let value = self.call(method, json!([]), None).await?;
        Ok(value.as_str().unwrap_or_default().to_string())
    }

    async fn torrents_with(&self, filter: Value) -> Result<Vec<Torrent>> {
        let value = self.call("web.update_ui", json!([TORRENT_FIELDS, filter]), None).await?;
        let update: UpdateUi = serde_json::from_value(value).map_err(|error| {
            self.context.connection.error(format!("gave torrents that could not be read: {error}"))
        })?;
        Ok(update.torrents.unwrap_or_default().into_values().collect())
    }

    /// Torrents with Mediarr's labels, or all of them when no label is set.
    async fn torrents(&self) -> Result<Vec<(Option<String>, Torrent)>> {
        let categories = self.settings.category.set_values();
        if categories.is_empty() {
            return Ok(self.torrents_with(json!({})).await?.into_iter().map(|t| (None, t)).collect());
        }
        let mut out = Vec::new();
        for category in categories {
            for torrent in self.torrents_with(json!({ "label": category })).await? {
                out.push((Some(category.to_string()), torrent));
            }
        }
        if self.settings.category.any_blank() {
            out.extend(self.torrents_with(json!({ "label": "" })).await?.into_iter().map(|t| (None, t)));
        }
        Ok(out)
    }

    fn add_options(&self, request: &AddRequest<'_>) -> Value {
        let scope = request.media_type;
        let mut options = json!({ "add_paused": self.settings.add_paused, "remove_at_ratio": false });
        let download = self.settings.download_directory.text(scope).trim();
        if !download.is_empty() {
            options["download_location"] = json!(download);
        }
        let completed = self.settings.completed_directory.text(scope).trim();
        if !completed.is_empty() {
            options["move_completed_path"] = json!(completed);
            options["move_completed"] = json!(true);
        }
        options
    }
}

#[async_trait::async_trait]
impl DownloadClient for Deluge {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let options = self.add_options(request);
        // What Deluge says against one torrent is not held against Deluge itself.
        let one_release = |error| match error {
            Error::Client { client, message } if message.contains("already in session") => {
                Error::ReleaseRejected(format!("{client}: {message}"))
            }
            other => other,
        };
        let added = match &request.payload {
            Payload::Magnet { uri, .. } => self
                .call("core.add_torrent_magnet", json!([uri, options]), Some("adding a torrent"))
                .await
                .map_err(one_release)?,
            Payload::TorrentFile { file_name, bytes, .. } => {
                use base64::Engine;
                let dump = base64::engine::general_purpose::STANDARD.encode(bytes);
                self.call(
                    "core.add_torrent_file",
                    json!([file_name, dump, options]),
                    Some("adding a torrent"),
                )
                .await
                .map_err(one_release)?
            }
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported("Deluge does not download from usenet".into()));
            }
        };
        let Some(hash) = added.as_str().filter(|h| !h.trim().is_empty()).map(str::to_string) else {
            return Err(Error::ReleaseRejected(format!(
                "{} did not add the torrent {} (it may be in Deluge already)",
                self.context.name(),
                request.release.title
            )));
        };
        if let Some(ratio) = request.seed().ratio {
            self.call(
                "core.set_torrent_options",
                json!([[hash], { "stop_ratio": ratio, "stop_at_ratio": true }]),
                Some("setting the seed ratio"),
            )
            .await?;
        }
        let category = self.settings.category.text(request.media_type);
        if !category.is_empty() {
            self.call("label.set_torrent", json!([hash, category]), Some("setting the label")).await?;
        }
        if priority_for(&self.settings.recent_priority, &self.settings.older_priority, request) == "first" {
            self.call("core.queue_top", json!([[hash]]), Some("moving a torrent to the top")).await?;
        }
        Ok(hash.to_uppercase())
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let torrents = self.torrents().await?;
        let mut out = Vec::with_capacity(torrents.len());
        let mut ignored = 0usize;
        for (category, torrent) in torrents {
            let (Some(hash), Some(name)) = (
                torrent.hash.clone().filter(|h| !h.trim().is_empty()),
                torrent.name.clone().filter(|n| !n.trim().is_empty()),
            ) else {
                ignored += 1;
                continue;
            };
            let mut item = ClientItem::new(hash.to_uppercase(), name.clone(), ItemStatus::Downloading);
            item.category = category;
            if !torrent.save_path.trim().is_empty() {
                let local = self.context.remap.to_local(&self.settings.host, &torrent.save_path);
                item.output_path = Some(paths::join(&local, &name));
            }
            item.total_size = torrent.total_size;
            item.remaining_size = (torrent.total_size - torrent.total_done).max(0);
            item.seed_ratio = Some(torrent.ratio);
            item.seeds = torrent.num_seeds;
            item.peers = torrent.num_peers;
            item.fetching_metadata = torrent.state == "Downloading" && torrent.total_size == 0;
            if torrent.eta.is_finite() && torrent.eta >= 0.0 && torrent.eta < 365.0 * 24.0 * 3600.0 {
                item.remaining_time = Some(torrent.eta as i64);
            }
            item.status = match torrent.state.as_str() {
                "Error" => {
                    item.message = Some(match torrent.message.as_deref().filter(|m| !m.trim().is_empty()) {
                        Some(message) => format!("Deluge is reporting an error: {message}"),
                        None => "Deluge is reporting an error".into(),
                    });
                    ItemStatus::Warning
                }
                _ if torrent.is_finished && torrent.state != "Checking" => ItemStatus::Completed,
                "Queued" => ItemStatus::Queued,
                "Paused" => ItemStatus::Paused,
                _ => ItemStatus::Downloading,
            };
            // Deluge manages the torrent and stopped it at its ratio: it may go.
            let done = self.context.definition.remove_completed
                && torrent.is_auto_managed
                && torrent.stop_at_ratio
                && torrent.ratio >= torrent.stop_ratio
                && torrent.state == "Paused";
            item.can_be_removed = done;
            item.can_move_files = done;
            out.push(item);
        }
        if ignored > 0 {
            // Torrents without hash or name mean the web UI lost its daemon: reconnect once.
            if self.reconnected.swap(true, Ordering::Relaxed) {
                tracing::warn!(client = %self.context.name(), ignored, "Deluge gave torrents without a hash or name; check Deluge for broken torrents");
            } else if let Err(error) = async {
                self.call("web.disconnect", json!([]), Some("reconnecting the web UI to the daemon")).await?;
                self.connect_daemon().await
            }
            .await
            {
                tracing::warn!(client = %self.context.name(), %error, "Deluge could not be reconnected to its daemon");
            }
        } else {
            self.reconnected.store(false, Ordering::Relaxed);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let hash = item.download_id.to_lowercase();
        self.call("core.remove_torrent", json!([hash, delete_data]), Some("removing a torrent"))
            .await
            .map(|_| ())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let config: BTreeMap<String, Value> =
            serde_json::from_value(self.call("core.get_config", json!([]), None).await?).unwrap_or_default();
        let has_labels = self.has_labels().await.unwrap_or(false);
        let scopes: Vec<String> = self.settings.category.iter().map(|(s, _)| s.clone()).collect();
        let mut folders = Vec::new();
        for scope in scopes {
            let completed = self.settings.completed_directory.text(Some(&scope)).trim();
            let download = self.settings.download_directory.text(Some(&scope)).trim();
            let category = self.settings.category.text(Some(&scope));
            let label = if has_labels && !category.is_empty() {
                self.call("label.get_options", json!([category]), None)
                    .await
                    .ok()
                    .and_then(|v| serde_json::from_value::<LabelOptions>(v).ok())
            } else {
                None
            };
            let dir = if !completed.is_empty() {
                completed.to_string()
            } else if !download.is_empty() {
                download.to_string()
            } else if let Some(label) = label.filter(|l| l.apply_move_completed && l.move_completed) {
                label.move_completed_path
            } else if config.get("move_completed").and_then(Value::as_bool) == Some(true) {
                config.get("move_completed_path").and_then(Value::as_str).unwrap_or("").to_string()
            } else {
                config.get("download_location").and_then(Value::as_str).unwrap_or("").to_string()
            };
            if !dir.trim().is_empty() {
                folders.push(self.context.remap.to_local(&self.settings.host, &dir));
            }
        }
        folders.sort();
        folders.dedup();
        Ok(ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            sorting_mode: None,
            removes_completed_downloads: false,
            output_root_folders: folders,
        })
    }

    async fn mark_imported(&self, item: &ClientItem) -> Result<()> {
        let scope =
            item.category.as_deref().and_then(|c| self.settings.category.scope_of(c)).map(str::to_string);
        let Some(scope) = scope else { return Ok(()) };
        let imported = self.settings.imported_category.text(Some(&scope));
        let category = self.settings.category.text(Some(&scope));
        if imported.is_empty() || imported == category {
            return Ok(());
        }
        let hash = item.download_id.to_lowercase();
        self.call("label.set_torrent", json!([hash, imported]), Some("setting the post-import label"))
            .await
            .map_err(|error| match error {
                Error::Client { client, message } => Error::Client {
                    client,
                    message: format!(
                        "the post-import label {imported} could not be set (does it exist?): {message}"
                    ),
                },
                other => other,
            })?;
        Ok(())
    }

    async fn test(&self) -> Vec<TestFailure> {
        if let Err(error) = self.version().await {
            let field = match error {
                Error::Authentication { .. } => Some("password"),
                _ => Some("host"),
            };
            return vec![TestFailure::error(field, error.to_string())];
        }
        let mut failures = Vec::new();
        let wanted: Vec<(&str, String)> = self
            .settings
            .category
            .set_values()
            .into_iter()
            .map(|c| ("category", c.to_string()))
            .chain(
                self.settings
                    .imported_category
                    .set_values()
                    .into_iter()
                    .map(|c| ("importedCategory", c.to_string())),
            )
            .collect();
        if !wanted.is_empty() {
            match self.has_labels().await {
                Ok(false) => failures.push(
                    TestFailure::error(Some("category"), "The Label plugin is not enabled in Deluge")
                        .detail("Categories need the Label plugin. Enable it in Deluge, or leave the categories empty."),
                ),
                Ok(true) => match self.labels().await {
                    Ok(mut labels) => {
                        for (field, label) in wanted {
                            if labels.contains(&label) {
                                continue;
                            }
                            let created = self.call("label.add", json!([label]), Some("creating a label")).await;
                            labels = self.labels().await.unwrap_or_default();
                            if !labels.contains(&label) {
                                let why = created.err().map(|e| e.to_string()).unwrap_or_default();
                                failures.push(
                                    TestFailure::error(Some(field), format!("The label {label} could not be added to Deluge"))
                                        .detail(format!("Add it in Deluge's Label plugin. {why}")),
                                );
                            }
                        }
                    }
                    Err(error) => failures.push(TestFailure::from_error(&error)),
                },
                Err(error) => failures.push(TestFailure::from_error(&error)),
            }
        }
        if let Err(error) = self.torrents_with(json!({})).await {
            failures
                .push(TestFailure::error(None, format!("The list of torrents could not be read: {error}")));
        }
        failures
    }

    async fn categories(&self) -> Result<Option<Vec<String>>> {
        if !self.has_labels().await? {
            return Ok(None);
        }
        Ok(Some(self.labels().await?))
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
