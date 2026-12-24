//! NZBGet, through its JSON-RPC API (`/jsonrpc`).
//!
//! Behaviour follows upstream `Download/Clients/Nzbget`: a category per media type, a
//! priority for recent and for older releases, adding paused, the queue and the history read
//! together, the category folders from NZBGet's configuration, and removal from the queue or
//! the history. A download is known by a `drone` post-processing parameter Mediarr sets when
//! adding it, so that it is found again whatever NZBGet calls it.

use std::sync::Arc;

use base64::Engine;
use mediarr_http::ReadAllowlist;
use mediarr_http::Request;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::folder;
use super::{ClientKind, Context, DownloadClient, priority_for, usual_host};
use crate::connection::{base_url, basic_auth, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

const PRIORITIES: [(&str, &str); 6] = [
    ("veryLow", "Very low"),
    ("low", "Low"),
    ("normal", "Normal"),
    ("high", "High"),
    ("veryHigh", "Very high"),
    ("force", "Force"),
];

/// Statuses of a history entry that mean all went well.
const SUCCESS: [&str; 2] = ["SUCCESS", "NONE"];

/// Delete statuses that mean the download failed.
const DELETE_FAILED: [&str; 5] = ["HEALTH", "DUPE", "SCAN", "COPY", "BAD"];

pub fn kind() -> ClientKind {
    ClientKind {
        id: "nzbget",
        name: "NZBGet",
        protocol: Protocol::Usenet,
        description: "An efficient usenet downloader with a web interface.",
        info_url: "https://nzbget.com/",
        fields: settings_fields,
        allowlist,
        service_url: super::usual_service_url,
        host: usual_host,
        build,
    }
}

fn allowlist() -> ReadAllowlist {
    mediarr_http::allowlist::services::nzbget()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    let mut password = fields::password();
    password.default = Value::from("tegbzn6789");
    vec![
        fields::host(),
        fields::port(6789),
        fields::use_ssl(),
        fields::url_base(
            "Adds a prefix to the NZBGet address, such as http://[host]:[port]/[urlBase]/jsonrpc.",
            "",
        ),
        Field::text(
            "username",
            "Username",
            "The user name to sign in to NZBGet with (ControlUsername).",
            "nzbget",
        ),
        password,
        fields::category(
            scopes,
            "A category of its own keeps Mediarr's downloads apart. Create it in NZBGet's Settings › Categories first.",
        ),
        fields::recent_priority(scopes, &PRIORITIES, "normal"),
        fields::older_priority(scopes, &PRIORITIES, "normal"),
        Field::checkbox(
            "addPaused",
            "Add paused",
            "Add downloads paused. Needs NZBGet 16.0 or later.",
            false,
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
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
    add_paused: bool,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    if settings.username.trim().is_empty() != settings.password.is_empty() {
        return Err(Error::invalid("NZBGet needs both a user name and a password, or neither"));
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(Nzbget { context, settings, base, version: Mutex::new(None), calls: Default::default() }))
}

struct Nzbget {
    context: Context,
    settings: Settings,
    base: String,
    /// NZBGet's version, once asked.
    version: Mutex<Option<String>>,
    calls: std::sync::atomic::AtomicU64,
}

fn priority_number(name: &str) -> i64 {
    match name {
        "veryLow" => -100,
        "low" => -50,
        "high" => 50,
        "veryHigh" => 100,
        "force" => 900,
        _ => 0,
    }
}

/// A member of a JSON object by name, in any case: NZBGet writes `NZBID`, `NZBName`.
pub(super) fn member<'a>(value: &'a Value, key: &str) -> &'a Value {
    static NULL: Value = Value::Null;
    match value {
        Value::Object(map) => map
            .get(key)
            .or_else(|| map.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v))
            .unwrap_or(&NULL),
        _ => &NULL,
    }
}

pub(super) fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}

pub(super) fn int(value: &Value) -> i64 {
    match value {
        Value::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)).unwrap_or(0),
        Value::String(s) => s.trim().parse().unwrap_or(0),
        Value::Bool(b) => i64::from(*b),
        _ => 0,
    }
}

/// NZBGet gives sizes as two 32-bit halves, for JavaScript's sake.
fn size(item: &Value, name: &str) -> i64 {
    let high = int(member(item, &format!("{name}Hi"))) as u64 & 0xFFFF_FFFF;
    let low = int(member(item, &format!("{name}Lo"))) as u64 & 0xFFFF_FFFF;
    ((high << 32) | low) as i64
}

/// The `drone` parameter Mediarr set on a download.
fn drone(item: &Value) -> Option<String> {
    match member(item, "Parameters") {
        Value::Array(parameters) => parameters
            .iter()
            .find(|p| text(member(p, "Name")) == "drone")
            .map(|p| text(member(p, "Value")))
            .filter(|v| !v.is_empty()),
        _ => None,
    }
}

/// The major version of a version text such as `21.1` or `12.0-r1`.
fn major(version: &str) -> Option<u32> {
    version.split(['.', '-']).next()?.trim().parse().ok()
}

#[derive(Debug, Clone)]
struct Category {
    name: String,
    dest_dir: String,
}

type Config = std::collections::HashMap<String, String>;

impl Nzbget {
    /// Calls a method of the API. `change` says what the call changes, for safe mode; none
    /// for a call that only reads.
    async fn call(&self, method: &str, params: Vec<Value>, change: Option<&str>) -> Result<Value> {
        let id = self.calls.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let body = json!({ "jsonrpc": "2.0", "method": method, "params": params, "id": id });
        let mut request = Request::post(&format!("{}/jsonrpc", self.base))
            .map_err(request_error)?
            .json(&body)
            .map_err(request_error)?;
        if !self.settings.username.trim().is_empty() {
            request = request
                .header("Authorization", &basic_auth(self.settings.username.trim(), &self.settings.password))
                .map_err(request_error)?;
        }
        let connection = &self.context.connection;
        let response = match change {
            Some(what) => connection.change(what, request).await,
            None => connection.read(request).await,
        };
        let response = response.map_err(|error| match error {
            Error::Authentication { client, .. } => {
                Error::Authentication { client, message: "NZBGet refused the user name and password".into() }
            }
            other => other,
        })?;
        let answer: Value = connection.json(response).await?;
        let error = member(&answer, "error");
        if !error.is_null() {
            let message = match error {
                Value::Object(_) => text(member(error, "message")),
                other => text(other),
            };
            return Err(connection.error(format!("reported an error: {message}")));
        }
        Ok(member(&answer, "result").clone())
    }

    async fn version(&self) -> Result<String> {
        let mut cached = self.version.lock().await;
        if let Some(version) = cached.as_ref() {
            return Ok(version.clone());
        }
        let version = text(&self.call("version", Vec::new(), None).await?);
        *cached = Some(version.clone());
        Ok(version)
    }

    async fn has_version(&self, minimum: u32) -> Result<bool> {
        Ok(major(&self.version().await?).is_some_and(|v| v >= minimum))
    }

    async fn config(&self) -> Result<Config> {
        let mut out = Config::new();
        if let Value::Array(items) = self.call("config", Vec::new(), None).await? {
            for item in items {
                out.insert(text(member(&item, "Name")), text(member(&item, "Value")));
            }
        }
        Ok(out)
    }

    fn categories_of(config: &Config) -> Vec<Category> {
        let mut out = Vec::new();
        for i in 1..100 {
            let Some(name) = config.get(&format!("Category{i}.Name")) else { break };
            let mut dest_dir = config.get(&format!("Category{i}.DestDir")).cloned().unwrap_or_default();
            if dest_dir.trim().is_empty() {
                let main_dir = config.get("MainDir").cloned().unwrap_or_default();
                dest_dir =
                    config.get("DestDir").cloned().unwrap_or_default().replace("${MainDir}", &main_dir);
                if config.get("AppendCategoryDir").map(String::as_str).unwrap_or("yes") == "yes" {
                    dest_dir = paths::join(&dest_dir, name);
                }
            }
            out.push(Category { name: name.clone(), dest_dir });
        }
        out
    }

    async fn queue_raw(&self) -> Result<Vec<Value>> {
        match self.call("listgroups", Vec::new(), None).await? {
            Value::Array(items) => Ok(items),
            _ => Ok(Vec::new()),
        }
    }

    async fn history_raw(&self) -> Result<Vec<Value>> {
        match self.call("history", Vec::new(), None).await? {
            Value::Array(items) => Ok(items),
            _ => Ok(Vec::new()),
        }
    }

    async fn queue(&self) -> Result<Vec<ClientItem>> {
        let status = self.call("status", Vec::new(), None).await?;
        let rate = int(member(&status, "DownloadRate"));
        let paused = matches!(member(&status, "DownloadPaused"), Value::Bool(true));
        let mut ahead: i64 = 0;
        let mut out = Vec::new();
        for item in self.queue_raw().await? {
            let total = size(&item, "FileSize");
            let paused_size = size(&item, "PausedSize");
            let remaining = size(&item, "RemainingSize");
            let id = drone(&item).unwrap_or_else(|| text(member(&item, "NZBID")));
            let mut entry = ClientItem::new(id, text(member(&item, "NZBName")), ItemStatus::Downloading);
            entry.total_size = total;
            entry.category = Some(text(member(&item, "Category")));
            entry.can_move_files = true;
            entry.can_be_removed = true;
            if paused || (remaining == paused_size && remaining != 0) {
                entry.status = ItemStatus::Paused;
                entry.remaining_size = remaining;
            } else {
                if int(member(&item, "ActiveDownloads")) == 0 && remaining != 0 {
                    entry.status = ItemStatus::Queued;
                }
                entry.remaining_size = remaining - paused_size;
                if rate > 0 {
                    entry.remaining_time = Some((ahead + entry.remaining_size) / rate);
                    ahead += entry.remaining_size;
                }
            }
            out.push(entry);
        }
        Ok(out)
    }

    async fn history(&self) -> Result<Vec<ClientItem>> {
        let limit = self.context.handling.download_client_history_limit as usize;
        let mut out = Vec::new();
        for item in self.history_raw().await?.into_iter().take(limit) {
            let id = drone(&item).unwrap_or_else(|| text(member(&item, "ID")));
            let mut entry = ClientItem::new(id, text(member(&item, "Name")), ItemStatus::Completed);
            let final_dir = text(member(&item, "FinalDir"));
            let dir = if final_dir.trim().is_empty() { text(member(&item, "DestDir")) } else { final_dir };
            entry.output_path = self.context.local_path(&self.settings.host, &dir);
            entry.total_size = size(&item, "FileSize");
            entry.category = Some(text(member(&item, "Category")));
            entry.remaining_time = Some(0);
            entry.can_move_files = true;
            entry.can_be_removed = true;
            let par = text(member(&item, "ParStatus"));
            let unpack = text(member(&item, "UnpackStatus"));
            let moved = text(member(&item, "MoveStatus"));
            let script = text(member(&item, "ScriptStatus"));
            let delete = text(member(&item, "DeleteStatus"));
            let mark = text(member(&item, "MarkStatus"));
            entry.message = Some(format!(
                "PAR status: {par} - Unpack status: {unpack} - Move status: {moved} - Script status: {script} - Delete status: {delete} - Mark status: {mark}"
            ));
            if delete == "MANUAL" {
                // Deleted by hand in NZBGet: gone, unless it was marked bad.
                if mark == "BAD" {
                    entry.status = ItemStatus::Failed;
                    out.push(entry);
                }
                continue;
            }
            let ok = |status: &str| SUCCESS.contains(&status);
            if !ok(&par) {
                entry.status = ItemStatus::Failed;
            }
            if unpack == "SPACE" {
                entry.status = ItemStatus::Warning;
            } else if !ok(&unpack) {
                entry.status = ItemStatus::Failed;
            }
            if !ok(&moved) {
                entry.status = ItemStatus::Warning;
            }
            if !ok(&script) {
                entry.status = ItemStatus::Failed;
            }
            if !ok(&delete) && !delete.trim().is_empty() {
                entry.status = if DELETE_FAILED.contains(&delete.as_str()) {
                    ItemStatus::Failed
                } else {
                    ItemStatus::Warning
                };
            }
            out.push(entry);
        }
        Ok(out)
    }

    async fn edit_queue(&self, command: &str, text: &str, id: i64, what: &str) -> Result<bool> {
        let result = self
            .call("editqueue", vec![json!(command), json!(0), json!(text), json!(id)], Some(what))
            .await?;
        Ok(matches!(result, Value::Bool(true)))
    }

    /// Adds an NZB the way NZBGet 13 to 15 take it, and tags it afterwards.
    async fn add_legacy(
        &self,
        file_name: &str,
        data: &str,
        category: &str,
        priority: i64,
        v13: bool,
    ) -> Result<String> {
        let drone_id = folder::fresh_id(file_name);
        let target = if v13 {
            let id = int(&self
                .call(
                    "append",
                    vec![
                        json!(file_name),
                        json!(data),
                        json!(category),
                        json!(priority),
                        json!(false),
                        json!(false),
                        json!(""),
                        json!(0),
                        json!("all"),
                    ],
                    Some("adding an NZB"),
                )
                .await?);
            if id <= 0 {
                return Err(Error::ReleaseRejected("NZBGet refused the NZB without saying why".into()));
            }
            self.queue_raw().await?.into_iter().find(|q| int(member(q, "NZBID")) == id).map(|_| id)
        } else {
            let added = self
                .call(
                    "append",
                    vec![json!(file_name), json!(category), json!(priority), json!(false), json!(data)],
                    Some("adding an NZB"),
                )
                .await?;
            if !matches!(added, Value::Bool(true)) {
                return Err(Error::ReleaseRejected("NZBGet refused the NZB without saying why".into()));
            }
            let name = file_name.strip_suffix(".nzb").unwrap_or(file_name);
            self.queue_raw()
                .await?
                .into_iter()
                .find(|q| text(member(q, "NZBName")) == name)
                .map(|q| int(member(&q, "LastID")))
        };
        let Some(target) = target else {
            return Err(Error::ReleaseRejected("NZBGet took the NZB but it is not in its queue".into()));
        };
        if !self
            .edit_queue("GroupSetParameter", &format!("drone={drone_id}"), target, "tagging a download")
            .await?
        {
            tracing::debug!(client = %self.context.name(), "NZBGet did not take the drone parameter");
        }
        Ok(drone_id)
    }

    fn wanted_categories(&self) -> Vec<&str> {
        self.settings.category.set_values()
    }
}

#[async_trait::async_trait]
impl DownloadClient for Nzbget {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let Payload::Nzb { file_name, bytes } = &request.payload else {
            return Err(Error::Unsupported("NZBGet downloads from usenet only".into()));
        };
        let category = self.settings.category.text(request.media_type);
        let priority = priority_number(priority_for(
            &self.settings.recent_priority,
            &self.settings.older_priority,
            request,
        ));
        let data = base64::engine::general_purpose::STANDARD.encode(bytes);
        if self.has_version(16).await? {
            let drone_id = folder::fresh_id(file_name);
            let appended = self
                .call(
                    "append",
                    vec![
                        json!(file_name),
                        json!(data),
                        json!(category),
                        json!(priority),
                        json!(false),
                        json!(self.settings.add_paused),
                        json!(""),
                        json!(0),
                        json!("all"),
                        json!(["drone", drone_id]),
                    ],
                    Some("adding an NZB"),
                )
                .await;
            let id = match appended {
                Ok(answer) => int(&answer),
                // NZBGet can take the NZB and answer too late: then it has the job.
                Err(error @ Error::Unreachable { .. }) => {
                    let mut jobs = self.queue_raw().await.unwrap_or_default();
                    jobs.extend(self.history_raw().await.unwrap_or_default());
                    let taken = jobs.iter().any(|job| drone(job).as_deref() == Some(drone_id.as_str()));
                    return if taken { Ok(drone_id) } else { Err(error) };
                }
                Err(error) => return Err(error),
            };
            if id <= 0 {
                return Err(Error::ReleaseRejected("NZBGet refused the NZB without saying why".into()));
            }
            return Ok(drone_id);
        }
        let v13 = self.has_version(13).await?;
        self.add_legacy(file_name, &data, category, priority, v13).await
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let mut all = self.queue().await?;
        all.extend(self.history().await?);
        Ok(all
            .into_iter()
            .filter(|item| self.settings.category.takes(item.category.as_deref().unwrap_or("")))
            .collect())
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        if delete_data {
            let shared = self.status().await?.output_root_folders;
            folder::delete_data(&self.context, item, &shared).await?;
        }
        let queue = self.queue_raw().await?;
        let history = self.history_raw().await?;
        let numeric = (item.download_id.len() < 10).then(|| item.download_id.parse::<i64>().ok()).flatten();
        let matches_queue = |q: &Value| match numeric {
            Some(id) => int(member(q, "NZBID")) == id,
            None => drone(q).as_deref() == Some(item.download_id.as_str()),
        };
        let matches_history = |h: &Value| match numeric {
            Some(id) => int(member(h, "ID")) == id,
            None => drone(h).as_deref() == Some(item.download_id.as_str()),
        };
        if let Some(found) = queue.iter().find(|q| matches_queue(q)) {
            let id = int(member(found, "NZBID"));
            if !self.edit_queue("GroupFinalDelete", "", id, "removing a download from the queue").await? {
                return Err(self
                    .context
                    .connection
                    .error(format!("did not remove {} from its queue", item.title)));
            }
            return Ok(());
        }
        if let Some(found) = history.iter().find(|h| matches_history(h)) {
            let id = int(member(found, "ID"));
            // With the files gone there is nothing to keep the entry for.
            let command = if delete_data && self.has_version(15).await? {
                "HistoryFinalDelete"
            } else {
                "HistoryDelete"
            };
            if !self.edit_queue(command, "", id, "removing a download from the history").await? {
                return Err(self
                    .context
                    .connection
                    .error(format!("did not remove {} from its history", item.title)));
            }
            return Ok(());
        }
        tracing::warn!(client = %self.context.name(), download = %item.title, "the download is not in NZBGet to remove");
        Ok(())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let config = self.config().await?;
        let categories = Self::categories_of(&config);
        let keep_history = config.get("KeepHistory").map(String::as_str).unwrap_or("7");
        let mut status = ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            removes_completed_downloads: keep_history.trim().parse::<i64>().map(|d| d == 0).unwrap_or(false),
            ..Default::default()
        };
        for name in self.wanted_categories() {
            if let Some(category) = categories.iter().find(|c| c.name == name) {
                let local = self.context.remap.to_local(&self.settings.host, &category.dest_dir);
                if !status.output_root_folders.contains(&local) {
                    status.output_root_folders.push(local);
                }
            }
        }
        Ok(status)
    }

    async fn test(&self) -> Vec<TestFailure> {
        let mut failures = Vec::new();
        let version = match self.version().await {
            Ok(version) => version,
            Err(error @ Error::Authentication { .. }) => {
                return vec![TestFailure::error(Some("username"), error.to_string())];
            }
            Err(error) => return vec![TestFailure::from_error(&error)],
        };
        let number = version.split('-').next().unwrap_or("").trim();
        match major(number) {
            Some(major) if major >= 12 => {}
            _ => {
                failures.push(TestFailure::error(
                    Some("host"),
                    format!("NZBGet 12.0 or later is needed; this is {version}"),
                ));
                return failures;
            }
        }
        let config = match self.config().await {
            Ok(config) => config,
            Err(error) => {
                failures.push(TestFailure::from_error(&error));
                return failures;
            }
        };
        let categories = Self::categories_of(&config);
        for name in self.wanted_categories() {
            if !categories.iter().any(|c| c.name == name) {
                failures.push(
                    TestFailure::error(
                        Some("category"),
                        format!("The category {name} does not exist in NZBGet"),
                    )
                    .detail("Create it in NZBGet's Settings › Categories."),
                );
            }
        }
        let keep_history = config.get("KeepHistory").cloned().unwrap_or_else(|| "7".into());
        match keep_history.trim().parse::<i64>() {
            Ok(days) if days > 25000 => failures.push(
                TestFailure::error(None, "NZBGet's KeepHistory is set too high")
                    .detail("Set KeepHistory in NZBGet's Settings › Logging to 25000 or less."),
            ),
            Ok(days) if days > 0 => {}
            _ => failures.push(
                TestFailure::error(None, "NZBGet's KeepHistory is set to 0, so finished downloads are not kept")
                    .detail("Set KeepHistory in NZBGet's Settings › Logging to more than 0, or Mediarr cannot see finished downloads to import them."),
            ),
        }
        failures
    }

    async fn categories(&self) -> Result<Option<Vec<String>>> {
        let config = self.config().await?;
        Ok(Some(Self::categories_of(&config).into_iter().map(|c| c.name).collect()))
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
