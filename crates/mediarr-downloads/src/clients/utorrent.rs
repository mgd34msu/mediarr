//! µTorrent, through its Web UI (µTorrent 3.0 and later).
//!
//! Behaviour follows upstream `Download/Clients/uTorrent`: the token from `token.html` with
//! the session cookie that comes with it, a label per media type and a post-import label,
//! moving recent or older releases to the top of the queue, the initial state, and the
//! indexer's seed goals set on the torrent. The list of torrents is read in full once and then
//! only as changes (`cid`).

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use mediarr_http::{Request, Response, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;

use super::{
    ClientKind, Context, DownloadClient, QUEUE_PRIORITIES, priority_for, usual_host, usual_service_url,
};
use crate::connection::{Multipart, base_url, basic_auth, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

/// How long a list read as changes is trusted before it is read in full again.
const LIST_LIFE: Duration = Duration::from_secs(15 * 60);

/// The first µTorrent build with everything Mediarr reads (3.0).
const MINIMUM_BUILD: i64 = 25406;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "utorrent",
        name: "µTorrent",
        protocol: Protocol::Torrent,
        description: "A BitTorrent client for Windows and macOS, reached through its Web UI. Newer versions bundle unwanted software; take care when installing it.",
        info_url: "https://www.utorrent.com/",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build,
    }
}

/// The reads: the token handshake, the list of torrents and the settings. Every other `action`
/// on the same address changes something.
fn allowlist() -> mediarr_http::ReadAllowlist {
    mediarr_http::ReadAllowlist::builder("utorrent")
        .get("token", r"(?:/[A-Za-z0-9._~-]+)*/gui/token\.html")
        .get_with_query("list", r"(?:/[A-Za-z0-9._~-]+)*/gui/", "list", &["1"], &["token", "cid"])
        .get_with_query("settings", r"(?:/[A-Za-z0-9._~-]+)*/gui/", "action", &["getsettings"], &["token"])
        .build()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(8080),
        fields::use_ssl(),
        fields::url_base(
            "Adds a prefix to the µTorrent address, such as http://[host]:[port]/[urlBase]/gui.",
            "",
        ),
        fields::username(),
        fields::password(),
        fields::category(
            scopes,
            "The label Mediarr's downloads get in µTorrent. Mediarr only looks at torrents with this label.",
        ),
        fields::imported_category(scopes),
        fields::recent_priority(scopes, &QUEUE_PRIORITIES, "last"),
        fields::older_priority(scopes, &QUEUE_PRIORITIES, "last"),
        Field::select(
            "initialState",
            "Initial state",
            "The state torrents are in when they are added to µTorrent.",
            &[("start", "Start"), ("forcestart", "Force start"), ("pause", "Pause"), ("stop", "Stop")],
            "start",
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
    imported_category: PerMedia<String>,
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
    initial_state: String,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    if settings.category.values().any(|c| c.trim().is_empty()) {
        return Err(Error::invalid("µTorrent needs a label for every media type and for other grabs"));
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(UTorrent { context, settings, base, session: Mutex::new(Session::default()) }))
}

#[derive(Debug, Default)]
struct Session {
    token: Option<String>,
    cookie: Option<String>,
    list: Option<CachedList>,
}

#[derive(Debug, Clone)]
struct CachedList {
    cid: String,
    torrents: Vec<Torrent>,
    at: Instant,
}

struct UTorrent {
    context: Context,
    settings: Settings,
    base: String,
    session: Mutex<Session>,
}

/// Status flags of a torrent.
const STARTED: i64 = 1;
const CHECKED: i64 = 8;
const ERROR: i64 = 16;
const PAUSED: i64 = 32;
const QUEUED: i64 = 64;
const LOADED: i64 = 128;

/// One torrent, from the positional array µTorrent lists it as.
#[derive(Debug, Clone)]
struct Torrent {
    hash: String,
    status: i64,
    name: String,
    size: i64,
    /// Per mille.
    progress: i64,
    /// Per mille.
    ratio: i64,
    eta: i64,
    label: String,
    remaining: i64,
    status_message: String,
    root_download_path: String,
}

impl Torrent {
    fn read(row: &Value) -> Option<Self> {
        let values = row.as_array()?;
        let text = |i: usize| values.get(i).and_then(Value::as_str).unwrap_or("").to_string();
        let number = |i: usize| values.get(i).and_then(Value::as_i64).unwrap_or(0);
        Some(Self {
            hash: values.first()?.as_str()?.to_uppercase(),
            status: number(1),
            name: text(2),
            size: number(3),
            progress: number(4),
            ratio: number(7),
            eta: number(10),
            label: text(11),
            remaining: number(18),
            status_message: text(21),
            root_download_path: text(26),
        })
    }
}

#[derive(Debug, Default, Deserialize)]
struct ListResponse {
    #[serde(default)]
    build: i64,
    #[serde(default)]
    torrents: Option<Vec<Value>>,
    #[serde(default, rename = "torrentp")]
    changed: Option<Vec<Value>>,
    #[serde(default, rename = "torrentm")]
    removed: Option<Vec<String>>,
    #[serde(default, rename = "torrentc")]
    cid: Option<Value>,
    #[serde(default)]
    settings: Option<Vec<Vec<Value>>>,
}

fn setting_text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Bool(b) => b.to_string(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

impl UTorrent {
    fn gui(&self, path: &str) -> String {
        format!("{}/gui/{path}", self.base)
    }

    fn with_auth(&self, request: Request, cookie: Option<&str>) -> Result<Request> {
        let mut request = request
            .header("Authorization", &basic_auth(&self.settings.username, &self.settings.password))
            .map_err(request_error)?
            .header("Cache-Control", "no-cache")
            .map_err(request_error)?
            .header("Accept", "application/json")
            .map_err(request_error)?;
        if let Some(cookie) = cookie {
            request = request.header("Cookie", cookie).map_err(request_error)?;
        }
        Ok(request)
    }

    async fn authenticate(&self, session: &mut Session) -> Result<()> {
        session.token = None;
        session.cookie = None;
        let connection = &self.context.connection;
        let request = self.with_auth(Request::get(&self.gui("token.html")).map_err(request_error)?, None)?;
        let response = connection.read_raw(request).await?;
        if response.status() == StatusCode::UNAUTHORIZED {
            return Err(connection.refused("µTorrent did not accept the user name and password"));
        }
        let cookies: Vec<String> = response
            .headers()
            .get_all("set-cookie")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .filter_map(|v| v.split(';').next())
            .map(|v| v.trim().to_string())
            .filter(|v| !v.is_empty())
            .collect();
        let response = connection.check(response).await?;
        let html = connection.text(response).await?;
        let token = html
            .find("<div")
            .and_then(|start| html[start..].find('>').map(|end| start + end + 1))
            .and_then(|start| {
                html[start..].find("</div>").map(|end| html[start..start + end].trim().to_string())
            })
            .filter(|t| !t.is_empty())
            .ok_or_else(|| connection.error("gave no token: is this the µTorrent Web UI?"))?;
        session.token = Some(token);
        session.cookie = (!cookies.is_empty()).then(|| cookies.join("; "));
        Ok(())
    }

    /// Sends a request to the Web UI with `params` after the token; `change` names what it
    /// changes, or is none for a read. A file to upload comes as `upload`.
    async fn send(
        &self,
        params: &[(&str, String)],
        change: Option<&str>,
        upload: Option<Multipart>,
    ) -> Result<ListResponse> {
        let connection = &self.context.connection;
        if let Some(what) = change {
            connection.may_change(what)?;
        }
        let mut session = self.session.lock().await;
        if session.token.is_none() {
            self.authenticate(&mut session).await?;
        }
        let make = |token: &str, cookie: Option<&str>| -> Result<Request> {
            let mut pairs: Vec<(&str, &str)> = vec![("token", token)];
            pairs.extend(params.iter().map(|(k, v)| (*k, v.as_str())));
            let request = match &upload {
                Some(_) => Request::post(&self.gui("")),
                None => Request::get(&self.gui("")),
            }
            .map_err(request_error)?
            .query(&pairs);
            let request = self.with_auth(request, cookie)?;
            match &upload {
                Some(form) => form.clone().attach(request),
                None => Ok(request),
            }
        };
        let go = |request: Request| async move {
            match change {
                Some(what) => connection.change_raw(what, request).await,
                None => connection.read_raw(request).await,
            }
        };
        let token = session.token.clone().unwrap_or_default();
        let response = go(make(&token, session.cookie.as_deref())?).await?;
        let response: Response =
            if matches!(response.status(), StatusCode::BAD_REQUEST | StatusCode::UNAUTHORIZED) {
                self.authenticate(&mut session).await?;
                let token = session.token.clone().unwrap_or_default();
                go(make(&token, session.cookie.as_deref())?).await?
            } else {
                response
            };
        let response = connection.check(response).await?;
        let text = connection.text(response).await?;
        if text.trim().is_empty() {
            return Ok(ListResponse::default());
        }
        serde_json::from_str(&text).map_err(|error| {
            connection.error(format!(
                "answered with something that could not be read ({error}): {}",
                crate::connection::snippet(&text)
            ))
        })
    }

    async fn action(&self, what: &str, action: &str, hash: &str, extra: &[(&str, String)]) -> Result<()> {
        let mut params = vec![("action", action.to_string()), ("hash", hash.to_string())];
        params.extend(extra.iter().cloned());
        self.send(&params, Some(what), None).await.map(|_| ())
    }

    async fn settings_map(&self) -> Result<(i64, HashMap<String, String>)> {
        let response = self.send(&[("action", "getsettings".to_string())], None, None).await?;
        let mut map = HashMap::new();
        for entry in response.settings.unwrap_or_default() {
            if let (Some(name), Some(value)) = (entry.first().and_then(Value::as_str), entry.get(2)) {
                map.insert(name.to_string(), setting_text(value));
            }
        }
        Ok((response.build, map))
    }

    async fn torrents(&self) -> Result<Vec<Torrent>> {
        let cached = {
            let session = self.session.lock().await;
            session.list.clone().filter(|list| list.at.elapsed() < LIST_LIFE)
        };
        let mut params = vec![("list", "1".to_string())];
        if let Some(list) = &cached {
            params.push(("cid", list.cid.clone()));
        }
        let response = self.send(&params, None, None).await?;
        let torrents: Vec<Torrent> = match (response.torrents, cached) {
            (Some(all), _) => all.iter().filter_map(Torrent::read).collect(),
            (None, Some(list)) => {
                let changed: Vec<Torrent> =
                    response.changed.unwrap_or_default().iter().filter_map(Torrent::read).collect();
                let removed: Vec<String> =
                    response.removed.unwrap_or_default().iter().map(|h| h.to_uppercase()).collect();
                let mut out: Vec<Torrent> = list
                    .torrents
                    .into_iter()
                    .filter(|t| !removed.contains(&t.hash) && !changed.iter().any(|c| c.hash == t.hash))
                    .collect();
                out.extend(changed);
                out
            }
            (None, None) => response.changed.unwrap_or_default().iter().filter_map(Torrent::read).collect(),
        };
        let cid = response.cid.as_ref().map(setting_text).unwrap_or_default();
        let mut session = self.session.lock().await;
        session.list =
            (!cid.is_empty()).then(|| CachedList { cid, torrents: torrents.clone(), at: Instant::now() });
        Ok(torrents)
    }
}

#[async_trait::async_trait]
impl DownloadClient for UTorrent {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let hash = match &request.payload {
            Payload::Magnet { uri, hash } => {
                self.send(
                    &[("action", "add-url".to_string()), ("s", uri.clone())],
                    Some("adding a torrent"),
                    None,
                )
                .await?;
                hash.to_uppercase()
            }
            Payload::TorrentFile { file_name, bytes, hash } => {
                let form =
                    Multipart::new().file("torrent_file", file_name, "application/x-bittorrent", bytes);
                self.send(
                    &[("action", "add-file".to_string()), ("path", String::new())],
                    Some("adding a torrent"),
                    Some(form),
                )
                .await?;
                hash.to_uppercase()
            }
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported("µTorrent does not download from usenet".into()));
            }
        };
        let seed = request.seed();
        if seed.is_set() {
            let mut extra = vec![("s", "seed_override".to_string()), ("v", "1".to_string())];
            if let Some(ratio) = seed.ratio {
                extra.push(("s", "seed_ratio".into()));
                extra.push(("v", ((ratio * 1000.0).round() as i64).to_string()));
            }
            if let Some(minutes) = seed.seed_time {
                extra.push(("s", "seed_time".into()));
                extra.push(("v", (minutes * 60).to_string()));
            }
            self.action("setting seed goals", "setprops", &hash, &extra).await?;
        }
        let label = self.settings.category.text(request.media_type);
        if !label.is_empty() {
            self.action(
                "setting the label",
                "setprops",
                &hash,
                &[("s", "label".into()), ("v", label.to_string())],
            )
            .await?;
        }
        if priority_for(&self.settings.recent_priority, &self.settings.older_priority, request) == "first" {
            self.action("moving a torrent to the top", "queuetop", &hash, &[]).await?;
        }
        let state = match self.settings.initial_state.as_str() {
            "forcestart" | "pause" | "stop" => self.settings.initial_state.as_str(),
            _ => "start",
        };
        self.action("setting the state of a torrent", state, &hash, &[]).await?;
        Ok(hash)
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let labels = self.settings.category.set_values();
        let mut out = Vec::new();
        for torrent in self.torrents().await? {
            if !labels.contains(&torrent.label.as_str()) {
                continue;
            }
            let mut item = ClientItem::new(torrent.hash.clone(), torrent.name.clone(), ItemStatus::Queued);
            item.total_size = torrent.size;
            item.category = Some(torrent.label.clone());
            item.remaining_size = torrent.remaining;
            item.seed_ratio = Some(torrent.ratio as f64 / 1000.0);
            if torrent.eta != -1 {
                item.remaining_time = Some(torrent.eta.max(0));
            }
            if !torrent.root_download_path.is_empty() {
                let root = &torrent.root_download_path;
                let remote = if paths::file_name(root) == torrent.name {
                    root.clone()
                } else {
                    paths::join(root, &torrent.name)
                };
                item.output_path = self.context.local_path(&self.settings.host, &remote);
            }
            let flags = torrent.status;
            item.status = if flags & ERROR != 0 {
                item.message = Some(if torrent.status_message.is_empty() {
                    "µTorrent is reporting an error".into()
                } else {
                    torrent.status_message.clone()
                });
                ItemStatus::Warning
            } else if flags & LOADED != 0
                && flags & CHECKED != 0
                && torrent.remaining == 0
                && torrent.progress == 1000
            {
                ItemStatus::Completed
            } else if flags & PAUSED != 0 {
                ItemStatus::Paused
            } else if flags & STARTED != 0 {
                ItemStatus::Downloading
            } else {
                ItemStatus::Queued
            };
            // Started without queued is force seeding.
            let removable =
                self.context.definition.remove_completed && flags & QUEUED == 0 && flags & STARTED == 0;
            item.can_be_removed = removable;
            item.can_move_files = removable;
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let action = if delete_data { "removedata" } else { "remove" };
        self.action("removing a torrent", action, &item.download_id.to_uppercase(), &[]).await
    }

    async fn status(&self) -> Result<ClientStatus> {
        let (_, config) = self.settings_map().await?;
        let flag = |name: &str| config.get(name).is_some_and(|v| v == "true" || v == "1");
        let mut folders = Vec::new();
        if flag("dir_completed_download_flag") {
            let dir = config.get("dir_completed_download").cloned().unwrap_or_default();
            if !dir.is_empty() {
                if flag("dir_add_label") {
                    for label in self.settings.category.set_values() {
                        folders.push(paths::join(&dir, label));
                    }
                } else {
                    folders.push(dir);
                }
            }
        } else if flag("dir_active_download_flag") {
            let dir = config.get("dir_active_download").cloned().unwrap_or_default();
            if !dir.is_empty() {
                folders.push(dir);
            }
        }
        let mut folders: Vec<String> =
            folders.iter().map(|f| self.context.remap.to_local(&self.settings.host, f)).collect();
        folders.dedup();
        Ok(ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            sorting_mode: None,
            removes_completed_downloads: false,
            output_root_folders: folders,
        })
    }

    async fn mark_imported(&self, item: &ClientItem) -> Result<()> {
        let Some(scope) =
            item.category.as_deref().and_then(|c| self.settings.category.scope_of(c)).map(str::to_string)
        else {
            return Ok(());
        };
        let imported = self.settings.imported_category.text(Some(&scope));
        let label = self.settings.category.text(Some(&scope));
        if imported.is_empty() || imported == label {
            return Ok(());
        }
        let hash = item.download_id.to_uppercase();
        self.action(
            "setting the post-import label",
            "setprops",
            &hash,
            &[("s", "label".into()), ("v", imported.to_string())],
        )
        .await?;
        // The old label has to be taken away explicitly.
        if !label.is_empty() {
            self.action(
                "taking away the old label",
                "setprops",
                &hash,
                &[
                    ("s", "label".into()),
                    ("v", label.to_string()),
                    ("s", "label".into()),
                    ("v", String::new()),
                ],
            )
            .await?;
        }
        Ok(())
    }

    async fn test(&self) -> Vec<TestFailure> {
        match self.settings_map().await {
            Ok((build, _)) if build < MINIMUM_BUILD => {
                return vec![TestFailure::error(
                    None,
                    format!("µTorrent 3.0 or later is needed; this one is build {build}"),
                )];
            }
            Ok(_) => {}
            Err(Error::Authentication { message, .. }) => {
                return vec![
                    TestFailure::error(Some("username"), "Authentication failure")
                        .detail(format!("Check the user name and password. µTorrent said: {message}")),
                ];
            }
            Err(error) => {
                return vec![
                    TestFailure::error(
                        Some("host"),
                        format!("Mediarr could not connect to µTorrent: {error}"),
                    )
                    .detail("Check the host and port, and that the Web UI is on."),
                ];
            }
        }
        let mut failures = Vec::new();
        {
            self.session.lock().await.list = None;
        }
        if let Err(error) = self.torrents().await {
            failures
                .push(TestFailure::error(None, format!("The list of torrents could not be read: {error}")));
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
