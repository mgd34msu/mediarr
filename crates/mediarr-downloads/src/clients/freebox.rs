//! Freebox, the router of the French provider Free, through the Freebox OS API.
//!
//! Behaviour follows upstream `Download/Clients/FreeboxDownload`. The Freebox does not take a
//! password: an application is registered once on the box (`login/authorize`), which needs
//! someone to press a button on the Freebox itself, and is given an app token. Each session
//! is then opened with an HMAC-SHA1 of a fresh challenge keyed with that token. Mediarr does
//! not register itself: the app id and app token are entered in the settings. Downloads go to
//! a directory per media type, or to a folder named after the category below the Freebox's
//! download directory, each release in a folder of its own; directories travel base64
//! encoded. Recent or older releases can be put at the front of the queue, torrents can be
//! added stopped, and the indexer's seed ratio is passed on.

use std::sync::Arc;

use base64::Engine;
use hmac::{Hmac, KeyInit, Mac};
use mediarr_http::{ReadAllowlist, Request, Response, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use sha1::Sha1;
use tokio::sync::Mutex;

use super::{ClientKind, Context, DownloadClient, QUEUE_PRIORITIES, priority_for, usual_host};
use crate::connection::{Multipart, base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "freebox",
        name: "Freebox Download",
        protocol: Protocol::Torrent,
        description: "The download manager of a Freebox, through the Freebox OS API.",
        info_url: "https://dev.freebox.fr/sdk/os/",
        fields: settings_fields,
        allowlist,
        service_url,
        host: usual_host,
        build,
    }
}

/// What safe mode lets through to the Freebox: the login challenge, opening a session, the
/// list of downloads and the download configuration. Adding, changing and removing
/// downloads are refused.
fn allowlist() -> ReadAllowlist {
    const BASE: &str = r"(/[A-Za-z0-9_.-]+)*";
    ReadAllowlist::builder("freebox")
        .post_auth("session", &format!("{BASE}/login/session/?"))
        .get("login", &format!("{BASE}/login/?"))
        .get("downloads", &format!("{BASE}/downloads/?"))
        .get("config", &format!("{BASE}/downloads/config/?"))
        .build()
}

/// The address of the Freebox API, with its base and version.
fn service_url(settings: &Value) -> Option<String> {
    let host = settings.get("host")?.as_str()?;
    let port = u16::try_from(settings.get("port")?.as_i64()?).ok()?;
    let ssl = settings.get("useSsl").and_then(Value::as_bool).unwrap_or(true);
    let api = settings.get("apiUrl").and_then(Value::as_str).unwrap_or("");
    Some(base_url(ssl, host, port, api))
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        Field::text(
            "host",
            "Host",
            "The name or address of the Freebox, mafreebox.freebox.fr on the Freebox's own network.",
            "mafreebox.freebox.fr",
        )
        .required(),
        Field::number(
            "port",
            "Port",
            "The port of the Freebox API, 443 on the Freebox's own network.",
            1..=65535,
            443,
        ),
        Field::checkbox("useSsl", "Use SSL", "Connect to the Freebox API over HTTPS.", true),
        Field::text(
            "apiUrl",
            "API URL",
            "The base address of the API with its version, http://[host]:[port]/[api_base_url]/[api_version]/. Usually /api/v1/.",
            "/api/v1/",
        )
        .advanced()
        .required(),
        Field::text(
            "appId",
            "App ID",
            "The app id given when Mediarr's access to the Freebox API was registered.",
            "",
        )
        .required(),
        Field::password(
            "appToken",
            "App token",
            "The app token the Freebox gave when the registration was confirmed on the box.",
        )
        .required(),
        Field::path(
            "destinationDirectory",
            "Destination",
            "A folder on the Freebox to download into. Leave empty to use the Freebox's download directory; cannot be used together with a category.",
        )
        .advanced()
        .per_media_same(scopes),
        Field::text(
            "category",
            "Category",
            "Puts downloads in a folder of this name below the Freebox's download directory. Letters and - only; leave empty for none.",
            "",
        )
        .per_media(scopes, |_| Value::from("")),
        fields::recent_priority(scopes, &QUEUE_PRIORITIES, "last"),
        fields::older_priority(scopes, &QUEUE_PRIORITIES, "last"),
        Field::checkbox("addPaused", "Add paused", "Add torrents stopped.", false),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    use_ssl: bool,
    api_url: String,
    app_id: String,
    app_token: String,
    destination_directory: PerMedia<String>,
    category: PerMedia<String>,
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
    add_paused: bool,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    if settings.api_url.trim().is_empty() {
        return Err(Error::invalid("the API URL must not be empty"));
    }
    if settings.app_id.trim().is_empty() {
        return Err(Error::invalid("the app id must not be empty"));
    }
    if settings.app_token.trim().is_empty() {
        return Err(Error::invalid("the app token must not be empty"));
    }
    for (scope, category) in settings.category.iter() {
        let name = category.strip_prefix('.').unwrap_or(category);
        if !name.chars().all(|c| c.is_ascii_alphabetic() || c == '-') {
            return Err(Error::invalid(format!(
                "the category {category} may only hold the letters a to z and -"
            )));
        }
        if !category.is_empty() && !settings.destination_directory.text(Some(scope)).trim().is_empty() {
            return Err(Error::invalid(format!(
                "{scope} has both a category and a destination; use one of them"
            )));
        }
    }
    for directory in settings.destination_directory.values() {
        if !directory.trim().is_empty() && paths::kind(directory.trim()) == paths::PathKind::Unknown {
            return Err(Error::invalid(format!("the destination {directory} must be a full path")));
        }
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.api_url);
    Ok(Arc::new(Freebox { context, settings, base, token: Mutex::new(None) }))
}

fn encode(text: &str) -> String {
    base64::engine::general_purpose::STANDARD.encode(text.as_bytes())
}

fn decode(text: &str) -> String {
    base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
        .unwrap_or_default()
}

/// What an error code of the API means.
fn api_error(code: &str) -> String {
    let said = match code {
        "invalid_request" => "Your request is invalid.",
        "invalid_api_version" => "Invalid API base url or unknown API version.",
        "internal_error" => "Internal error.",
        "auth_required" => "Invalid session token, or no session token sent.",
        "invalid_token" => "The app token you are trying to use is invalid or has been revoked.",
        "pending_token" => "The app token you are trying to use has not been validated by user yet.",
        "insufficient_rights" => "Your app permissions does not allow accessing this API.",
        "denied_from_external_ip" => "You are trying to get an app_token from a remote IP.",
        "ratelimited" => "Too many auth error have been made from your IP.",
        "new_apps_denied" => "New application token request has been disabled.",
        "apps_denied" => "API access from apps has been disabled.",
        "task_not_found" => "No task was found with the given id.",
        "invalid_operation" => "Attempt to perform an invalid operation.",
        "invalid_file" => "Error with the download file (invalid format ?).",
        "invalid_url" => "URL is invalid.",
        "not_implemented" => "Method not implemented.",
        "out_of_memory" => "No more memory available to perform the requested action.",
        "invalid_task_type" => "The task type is invalid.",
        "hibernating" => "The downloader is hibernating.",
        "need_bt_stopped_done" => "This action is only valid for Bittorrent task in stopped or done state.",
        "bt_tracker_not_found" => "Attempt to access an invalid tracker object.",
        "too_many_tasks" => "Too many tasks.",
        "invalid_address" => "Invalid peer address.",
        "port_conflict" => "Port conflict when setting config.",
        "invalid_priority" => "Invalid priority.",
        "ctx_file_error" => "Failed to initialize task context file (need to check disk).",
        "exists" => "Same task already exists.",
        "port_outside_range" => "Incoming port is not available for this customer.",
        other => return format!("{other} - Unknown error"),
    };
    said.to_string()
}

/// What an error of a task means.
fn task_error(code: &str) -> String {
    let said = match code {
        "internal" => "Internal error.",
        "disk_full" => "The disk is full.",
        "unknown" => "Unknown error.",
        "parse_error" => "Parse error.",
        "unknown_host" => "Unknown host.",
        "timeout" => "Timeout.",
        "bad_authentication" => "Invalid credentials.",
        "connection_refused" => "Remote host refused connection.",
        "bt_tracker_error" => "Unable to announce on tracker.",
        "bt_missing_files" => "Missing torrent files.",
        "bt_file_error" => "Error accessing torrent files.",
        "missing_ctx_file" => "Error accessing task context file.",
        other => return format!("{other} - Unknown error"),
    };
    said.to_string()
}

/// How a request goes to the box.
#[derive(Clone, Copy)]
enum Way<'a> {
    Read,
    Change(&'a str),
}

#[derive(Debug, Deserialize)]
struct Task {
    #[serde(deserialize_with = "id_text")]
    id: String,
    #[serde(default)]
    name: String,
    #[serde(default)]
    download_dir: String,
    #[serde(default)]
    status: String,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    error: String,
    #[serde(default, rename = "type")]
    kind: String,
    #[serde(default)]
    stop_ratio: i64,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    rx_pct: i64,
}

/// The box numbers tasks; ids are kept as text like every other client's.
fn id_text<'de, D: serde::Deserializer<'de>>(deserializer: D) -> std::result::Result<String, D::Error> {
    let value = Value::deserialize(deserializer)?;
    match value {
        Value::String(s) => Ok(s),
        Value::Number(n) => Ok(n.to_string()),
        other => Err(serde::de::Error::custom(format!("a task id cannot be {other}"))),
    }
}

struct Freebox {
    context: Context,
    settings: Settings,
    base: String,
    /// The session token, while it is good.
    token: Mutex<Option<String>>,
}

impl Freebox {
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// Reads an answer: the result when the box says it succeeded.
    async fn result(&self, response: Response) -> Result<Value> {
        let connection = &self.context.connection;
        let status = response.status();
        if status == StatusCode::NOT_FOUND {
            return Err(connection.error(
                "Unable to reach the Freebox API. Check the API URL setting for the base address and version.",
            ));
        }
        let unauthorized = matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN);
        if !unauthorized && !status.is_success() {
            return Err(connection.error(format!("answered {status}")));
        }
        let text = connection.text(response).await?;
        let body: Value = serde_json::from_str(&text).map_err(|e| {
            connection.error(format!(
                "answered with something that could not be read ({e}): {}",
                crate::connection::snippet(&text)
            ))
        })?;
        let code = body.get("error_code").and_then(Value::as_str).unwrap_or("");
        if unauthorized {
            return Err(
                connection.refused(format!("Authentication to the Freebox API failed: {}", api_error(code)))
            );
        }
        if body.get("success").and_then(Value::as_bool) == Some(true) {
            return Ok(body.get("result").cloned().unwrap_or(Value::Null));
        }
        Err(connection.error(format!("The Freebox API returned an error: {}", api_error(code))))
    }

    /// Opens a session: the challenge of the moment, signed with the app token.
    async fn open_session(&self) -> Result<String> {
        let connection = &self.context.connection;
        let request = Request::get(&self.url("/login/")).map_err(request_error)?;
        let login = self.result(connection.read_raw(request).await?).await?;
        let challenge = login.get("challenge").and_then(Value::as_str).unwrap_or("");
        if challenge.is_empty() {
            return Err(connection.error("gave no login challenge"));
        }
        let mut mac = <Hmac<Sha1> as KeyInit>::new_from_slice(self.settings.app_token.as_bytes())
            .map_err(|e| Error::Internal(format!("the app token cannot sign: {e}")))?;
        mac.update(challenge.as_bytes());
        let password = hex::encode(mac.finalize().into_bytes());
        let request = Request::post(&self.url("/login/session/"))
            .map_err(request_error)?
            .json(&serde_json::json!({ "app_id": self.settings.app_id, "password": password }))
            .map_err(request_error)?;
        let session = self.result(connection.read_raw(request).await?).await?;
        let token = session.get("session_token").and_then(Value::as_str).unwrap_or("").to_string();
        if token.is_empty() {
            return Err(connection.refused("the Freebox opened no session for this app id and app token"));
        }
        Ok(token)
    }

    /// Sends a request with the session token, opening a session first when there is none and
    /// once more when the box no longer takes the one there is.
    async fn send(&self, request: Request, how: Way<'_>) -> Result<Value> {
        let connection = &self.context.connection;
        if let Way::Change(what) = how {
            connection.may_change(what)?;
        }
        let mut token = self.token.lock().await;
        let mut tried_again = false;
        loop {
            let session = match token.clone() {
                Some(session) => session,
                None => {
                    let session = self.open_session().await?;
                    *token = Some(session.clone());
                    session
                }
            };
            let signed = request.clone().header("X-Fbx-App-Auth", &session).map_err(request_error)?;
            let response = match how {
                Way::Read => connection.read_raw(signed).await?,
                Way::Change(what) => connection.change_raw(what, signed).await?,
            };
            match self.result(response).await {
                Err(Error::Authentication { .. }) if !tried_again => {
                    *token = None;
                    tried_again = true;
                }
                Err(error @ Error::Authentication { .. }) => {
                    *token = None;
                    return Err(error);
                }
                other => return other,
            }
        }
    }

    async fn get(&self, path: &str) -> Result<Value> {
        let request = Request::get(&self.url(path)).map_err(request_error)?;
        self.send(request, Way::Read).await
    }

    async fn tasks(&self) -> Result<Vec<Task>> {
        let result = self.get("/downloads/").await?;
        if result.is_null() {
            return Ok(Vec::new());
        }
        let tasks: Vec<Task> = serde_json::from_value(result).map_err(|e| {
            self.context
                .connection
                .error(format!("listed its downloads in a form that could not be read: {e}"))
        })?;
        Ok(tasks.into_iter().filter(|t| t.kind.eq_ignore_ascii_case("bt")).collect())
    }

    /// The Freebox's own download directory.
    async fn default_directory(&self) -> Result<String> {
        let config = self.get("/downloads/config/").await?;
        Ok(decode(config.get("download_dir").and_then(Value::as_str).unwrap_or("")))
    }

    /// Where downloads of `media_type` go, without the folder of the release.
    async fn download_directory(&self, media_type: Option<&str>) -> Result<String> {
        let destination = self.settings.destination_directory.text(media_type).trim();
        if !destination.is_empty() {
            return Ok(destination.trim_end_matches('/').to_string());
        }
        let default = self.default_directory().await?;
        let default = default.trim_end_matches('/');
        let category = self.settings.category.text(media_type).trim();
        Ok(if category.is_empty() { default.to_string() } else { format!("{default}/{category}") })
    }

    /// The scope category of a task that is Mediarr's, or none for one that is not.
    fn ours(&self, directory: &str) -> Option<Option<String>> {
        for (scope, category) in self.settings.category.iter() {
            let destination = self.settings.destination_directory.text(Some(scope)).trim();
            if !destination.is_empty() {
                if paths::contains(destination, directory) {
                    return Some(Some(destination.to_string()));
                }
            } else if !category.is_empty() {
                if directory.split(['/', '\\']).any(|part| part == category) {
                    return Some(Some(category.clone()));
                }
            } else {
                return Some(None);
            }
        }
        None
    }

    /// Applies what cannot be given when adding: stopped, first in the queue, seed ratio.
    async fn set_task(&self, id: &str, request: &AddRequest<'_>) -> Result<()> {
        let mut body = serde_json::Map::new();
        if self.settings.add_paused {
            body.insert("status".into(), Value::from("stopped"));
        }
        if priority_for(&self.settings.recent_priority, &self.settings.older_priority, request) == "first" {
            body.insert("queue_pos".into(), Value::from("1"));
        }
        if let Some(ratio) = request.seed().ratio {
            // In hundredths; 0 seeds without end.
            body.insert("stop_ratio".into(), Value::from(ratio * 100.0));
        }
        if body.is_empty() {
            return Ok(());
        }
        let request = Request::put(&self.url(&format!("/downloads/{id}")))
            .map_err(request_error)?
            .json(&Value::Object(body))
            .map_err(request_error)?;
        self.send(request, Way::Change("changing a download")).await.map(|_| ())
    }
}

#[async_trait::async_trait]
impl DownloadClient for Freebox {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let folder = crate::paths::clean_file_name(&request.release.title);
        let directory = format!("{}/{folder}", self.download_directory(request.media_type).await?);
        let encoded = encode(&directory);
        let url = self.url("/downloads/add");
        let http = match &request.payload {
            Payload::Magnet { uri, .. } => Request::post(&url)
                .map_err(request_error)?
                .form(&[("download_url", uri.as_str()), ("download_dir", encoded.as_str())])
                .map_err(request_error)?,
            Payload::TorrentFile { file_name, bytes, .. } => Multipart::new()
                .file("download_file", file_name, "application/x-bittorrent", bytes)
                .text("download_dir", &encoded)
                .attach(Request::post(&url).map_err(request_error)?)?,
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported("Freebox Download is set up here for torrents only".into()));
            }
        };
        let result = self.send(http, Way::Change("adding a download")).await?;
        let id = result
            .get("id")
            .and_then(|v| v.as_i64().map(|n| n.to_string()).or_else(|| v.as_str().map(str::to_string)));
        let id =
            id.ok_or_else(|| self.context.connection.error("did not say the id of the download it added"))?;
        if let Err(error) = self.set_task(&id, request).await {
            tracing::warn!(%error, download = %id, "the settings of a download could not be applied on the Freebox");
        }
        Ok(id)
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let tasks = self.tasks().await?;
        let mut out = Vec::new();
        for task in tasks {
            let directory = decode(&task.download_dir);
            let Some(category) = self.ours(&directory) else { continue };
            let mut item = ClientItem::new(task.id.clone(), task.name.clone(), ItemStatus::Downloading);
            item.category = category;
            item.total_size = task.size;
            item.remaining_size = (task.size as f64 * (1.0 - task.rx_pct as f64 / 10000.0)) as i64;
            item.remaining_time = (task.eta > 0).then_some(task.eta);
            item.seed_ratio = Some(if task.stop_ratio <= 0 { 0.0 } else { task.stop_ratio as f64 / 100.0 });
            item.output_path = self.context.local_path(&self.settings.host, &directory);
            match task.status.as_str() {
                "stopped" | "stopping" => item.status = ItemStatus::Paused,
                "queued" => item.status = ItemStatus::Queued,
                "starting" | "downloading" | "retry" | "checking" => item.status = ItemStatus::Downloading,
                "error" => {
                    item.status = ItemStatus::Warning;
                    item.message = Some(task_error(&task.error));
                }
                "done" | "seeding" => item.status = ItemStatus::Completed,
                other => {
                    tracing::info!(state = %other, "unknown Freebox download state");
                    item.message = Some(format!("Unknown download state: {other}"));
                }
            }
            item.can_be_removed = self.context.definition.remove_completed && task.status == "done";
            item.can_move_files = item.can_be_removed;
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let path = if delete_data {
            format!("/downloads/{}/erase", item.download_id)
        } else {
            format!("/downloads/{}", item.download_id)
        };
        let request = Request::delete(&self.url(&path)).map_err(request_error)?;
        self.send(request, Way::Change("removing a download")).await.map(|_| ())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let mut folders = Vec::new();
        let scopes: Vec<String> = self.settings.category.iter().map(|(s, _)| s.clone()).collect();
        for scope in scopes {
            let directory = self.download_directory(Some(&scope)).await?;
            if directory.is_empty() {
                continue;
            }
            let local = self.context.remap.to_local(&self.settings.host, &directory);
            if !folders.contains(&local) {
                folders.push(local);
            }
        }
        Ok(ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            sorting_mode: None,
            removes_completed_downloads: false,
            output_root_folders: folders,
        })
    }

    async fn test(&self) -> Vec<TestFailure> {
        *self.token.lock().await = None;
        let login = match self.get("/login/").await {
            Ok(login) => login,
            Err(Error::Unreachable { message, .. }) => {
                return vec![
                    TestFailure::error(Some("host"), format!("Unable to reach the Freebox API: {message}"))
                        .detail("Check the host, port and SSL settings."),
                ];
            }
            Err(error @ Error::Authentication { .. }) => {
                return vec![
                    TestFailure::error(Some("appToken"), error.to_string()).detail(
                        "Mediarr needs an app id and app token registered on the Freebox. Register the app once from a machine on the Freebox's own network with a POST to /api/v8/login/authorize/ naming the app id, then press the button on the Freebox's display to accept it: the box gives the app token only after that confirmation, which Mediarr cannot do for you. Give the app the Downloads permission in Freebox OS, then enter the app id and app token here.",
                    ),
                ];
            }
            Err(error) => {
                let message = error.to_string();
                let field = if message.contains("API URL") { "apiUrl" } else { "host" };
                return vec![TestFailure::error(Some(field), message)];
            }
        };
        if login.get("logged_in").and_then(Value::as_bool) != Some(true) {
            return vec![
                TestFailure::error(Some("appId"), "The Freebox did not open a session for this app")
                    .detail("Check that the app id and app token belong together, and that the registration was confirmed on the Freebox."),
            ];
        }
        let mut failures = Vec::new();
        if let Err(error) = self.tasks().await {
            let detail = "Give the app the Downloads permission in Freebox OS (Settings › Access management › Applications).";
            failures.push(
                TestFailure::error(None, format!("The list of downloads could not be read: {error}"))
                    .detail(detail),
            );
        }
        failures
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
