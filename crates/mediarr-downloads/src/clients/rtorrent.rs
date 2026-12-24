//! rTorrent, through its XML-RPC interface (directly, or through a web server such as the one
//! of ruTorrent), with basic or digest authentication.
//!
//! Behaviour follows upstream `Download/Clients/rTorrent`: a label (`d.custom1`) per media
//! type, a post-import label and the `mediarr_imported` view, a directory and a priority per
//! media type, and adding stopped. The indexer's seed goals are kept on the torrent itself
//! (`d.custom` keys `mediarr_seed_ratio` and `mediarr_seed_time`), so that Mediarr knows when
//! an imported torrent is done seeding even after a restart.

use std::sync::Arc;
use std::time::Duration;

use mediarr_http::{Request, Response, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;

use super::xmlrpc::{self, DigestChallenge, XmlValue};
use super::{ClientKind, Context, DownloadClient, local_files, priority_for, usual_host, usual_service_url};
use crate::connection::{base_url, basic_auth, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

/// The view imported torrents are put in.
const IMPORTED_VIEW: &str = "mediarr_imported";
const SEED_RATIO_KEY: &str = "mediarr_seed_ratio";
const SEED_TIME_KEY: &str = "mediarr_seed_time";

const PRIORITIES: [(&str, &str); 4] = [("0", "Don't download"), ("1", "Low"), ("2", "Normal"), ("3", "High")];

pub fn kind() -> ClientKind {
    ClientKind {
        id: "rtorrent",
        name: "rTorrent",
        protocol: Protocol::Torrent,
        description: "A text-based BitTorrent client, reached through its XML-RPC interface. Imported torrents are put in the mediarr_imported view.",
        info_url: "https://github.com/rakshasa/rtorrent",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build,
    }
}

/// The reads. rTorrent runs the parameters of `d.multicall2` as commands, so that one is known
/// by the whole call.
fn allowlist() -> mediarr_http::ReadAllowlist {
    mediarr_http::ReadAllowlist::builder("rtorrent")
        .post_xml_rpc(
            "xmlrpc",
            ".*",
            &["system.client_version", "directory.default"],
            vec![xmlrpc::call("d.multicall2", &list_params())],
        )
        .build()
}

/// What the list of torrents is asked for with.
fn list_params() -> Vec<XmlValue> {
    ["", ""].into_iter().chain(FIELDS).map(XmlValue::str).collect()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(8080),
        fields::use_ssl(),
        Field::text(
            "urlBase",
            "URL path",
            "The path of the XML-RPC endpoint, as in http(s)://[host]:[port]/[urlPath]. With ruTorrent this is usually RPC2 or plugins/rpc/rpc.php.",
            "RPC2",
        ),
        fields::username(),
        fields::password(),
        fields::category(
            scopes,
            "The label Mediarr's downloads get in rTorrent. A label of its own keeps them apart from everything else.",
        ),
        fields::imported_category(scopes),
        fields::directory(
            scopes,
            "Where rTorrent puts the downloads, as a path on the machine rTorrent runs on. Left empty, rTorrent's own default is used.",
        ),
        fields::recent_priority(scopes, &PRIORITIES, "2"),
        fields::older_priority(scopes, &PRIORITIES, "2"),
        Field::checkbox(
            "addStopped",
            "Add stopped",
            "Torrents are added stopped; they have to be started in rTorrent. Magnet links then wait to be resolved until they are started.",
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
    imported_category: PerMedia<String>,
    directory: PerMedia<String>,
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
    add_stopped: bool,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    for label in settings.category.values().chain(settings.imported_category.values()) {
        if label.contains(',') {
            return Err(Error::invalid(format!("the label {label} cannot contain a comma")));
        }
    }
    let url = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(RTorrent { context, settings, url, auth: Mutex::new(Auth::default()) }))
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
enum Scheme {
    #[default]
    Unknown,
    Basic,
    Digest,
}

#[derive(Debug, Default)]
struct Auth {
    scheme: Scheme,
    challenge: Option<DigestChallenge>,
    count: u32,
}

struct RTorrent {
    context: Context,
    settings: Settings,
    url: String,
    auth: Mutex<Auth>,
}

/// One torrent, from `d.multicall2`.
#[derive(Debug, Clone)]
struct Torrent {
    name: String,
    hash: String,
    path: String,
    label: String,
    total_size: i64,
    remaining_size: i64,
    down_rate: i64,
    /// Times 1000.
    ratio: i64,
    is_active: bool,
    is_finished: bool,
    finished_time: i64,
    seed_ratio: Option<f64>,
    seed_time: Option<i64>,
}

const FIELDS: [&str; 14] = [
    "d.name=",
    "d.hash=",
    "d.base_path=",
    "d.custom1=",
    "d.size_bytes=",
    "d.left_bytes=",
    "d.down.rate=",
    "d.ratio=",
    "d.is_open=",
    "d.is_active=",
    "d.complete=",
    "d.timestamp.finished=",
    "d.custom=mediarr_seed_ratio",
    "d.custom=mediarr_seed_time",
];

impl Torrent {
    fn read(row: &XmlValue) -> Option<Self> {
        let values = row.as_array()?;
        let text = |i: usize| values.get(i).map(XmlValue::text).unwrap_or_default();
        let number = |i: usize| values.get(i).and_then(XmlValue::as_i64).unwrap_or(0);
        Some(Self {
            name: text(0),
            hash: text(1).to_uppercase(),
            path: text(2),
            label: percent_decode(&text(3)),
            total_size: number(4),
            remaining_size: number(5),
            down_rate: number(6),
            ratio: number(7),
            is_active: number(9) != 0,
            is_finished: number(10) != 0,
            finished_time: number(11),
            seed_ratio: text(12).trim().parse().ok(),
            seed_time: text(13).trim().parse().ok(),
        })
    }
}

/// Labels as ruTorrent writes them: percent-encoded.
fn percent_decode(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && let Some(value) = text.get(i + 1..i + 3).and_then(|h| u8::from_str_radix(h, 16).ok())
        {
            out.push(value);
            i += 3;
            continue;
        }
        out.push(if bytes[i] == b'+' { b' ' } else { bytes[i] });
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| text.to_string())
}

/// A version such as 0.9.8, compared part by part.
fn version_parts(text: &str) -> Vec<u32> {
    text.trim().split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

impl RTorrent {
    fn authorize(&self, auth: &mut Auth, request: Request) -> Result<Request> {
        match auth.scheme {
            Scheme::Unknown => Ok(request),
            Scheme::Basic => request
                .header("Authorization", &basic_auth(&self.settings.username, &self.settings.password))
                .map_err(request_error),
            Scheme::Digest => {
                let Some(challenge) = auth.challenge.clone() else { return Ok(request) };
                auth.count += 1;
                let uri = match request.url.query() {
                    Some(query) => format!("{}?{query}", request.url.path()),
                    None => request.url.path().to_string(),
                };
                let value = challenge.authorization(
                    &self.settings.username,
                    &self.settings.password,
                    request.method.as_str(),
                    &uri,
                    auth.count,
                );
                request.header("Authorization", &value).map_err(request_error)
            }
        }
    }

    /// Sends a request, answering the server's authentication challenge when it makes one.
    async fn execute(&self, request: Request, change: Option<&str>) -> Result<Response> {
        let connection = &self.context.connection;
        let go = |request: Request| async move {
            match change {
                Some(what) => connection.change_raw(what, request).await,
                None => connection.read_raw(request).await,
            }
        };
        if self.settings.username.is_empty() {
            return go(request).await;
        }
        let mut auth = self.auth.lock().await;
        let first = self.authorize(&mut auth, request.clone())?;
        let response = go(first).await?;
        if response.status() != StatusCode::UNAUTHORIZED {
            return Ok(response);
        }
        let offered: Vec<String> = response
            .headers()
            .get_all("www-authenticate")
            .iter()
            .filter_map(|v| v.to_str().ok())
            .map(str::to_string)
            .collect();
        if let Some(challenge) = DigestChallenge::find(offered.iter().map(String::as_str)) {
            auth.scheme = Scheme::Digest;
            auth.challenge = Some(challenge);
            auth.count = 0;
        } else if offered.iter().any(|h| h.trim().get(..5).is_some_and(|s| s.eq_ignore_ascii_case("basic"))) {
            if auth.scheme == Scheme::Basic {
                return Ok(response);
            }
            auth.scheme = Scheme::Basic;
        } else {
            return Ok(response);
        }
        let retry = self.authorize(&mut auth, request)?;
        go(retry).await
    }

    /// Calls `method`; `change` names what it changes, or is none for a read.
    async fn call(&self, method: &str, params: &[XmlValue], change: Option<&str>) -> Result<XmlValue> {
        let body = xmlrpc::call(method, params);
        let request =
            Request::post(&self.url).map_err(request_error)?.body("text/xml", body).map_err(request_error)?;
        let connection = &self.context.connection;
        let response = self.execute(request, change).await?;
        let response = connection.check(response).await?;
        let text = connection.text(response).await?;
        xmlrpc::result(connection.name(), &text)
    }

    async fn version(&self) -> Result<String> {
        let answer = self.call("system.client_version", &[], None).await?;
        Ok(answer.as_str().map(str::to_string).unwrap_or_else(|| "0.0.0".into()))
    }

    async fn torrents(&self) -> Result<Vec<Torrent>> {
        let answer = self.call("d.multicall2", &list_params(), None).await?;
        Ok(answer.as_array().map(|rows| rows.iter().filter_map(Torrent::read).collect()).unwrap_or_default())
    }

    async fn has_torrent(&self, hash: &str) -> bool {
        match self.call("d.name", &[XmlValue::str(hash)], None).await {
            Ok(answer) => {
                let name = answer.text();
                !name.trim().is_empty() && name != format!("{hash}.meta")
            }
            Err(_) => false,
        }
    }

    async fn wait_for(&self, hash: &str) -> bool {
        for _ in 0..10 {
            if self.has_torrent(hash).await {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        false
    }

    fn commands(&self, request: &AddRequest<'_>) -> Vec<XmlValue> {
        let mut out = Vec::new();
        let label = self.settings.category.text(request.media_type);
        if !label.is_empty() {
            out.push(XmlValue::str(format!("d.custom1.set={label}")));
        }
        let priority = priority_for(&self.settings.recent_priority, &self.settings.older_priority, request);
        if priority != "2" && !priority.is_empty() {
            out.push(XmlValue::str(format!("d.priority.set={priority}")));
        }
        let directory = self.settings.directory.text(request.media_type);
        if !directory.trim().is_empty() {
            out.push(XmlValue::str(format!("d.directory.set={}", directory.trim())));
        }
        let seed = request.seed();
        if let Some(ratio) = seed.ratio {
            out.push(XmlValue::str(format!("d.custom.set={SEED_RATIO_KEY},{ratio}")));
        }
        if let Some(minutes) = seed.seed_time {
            out.push(XmlValue::str(format!("d.custom.set={SEED_TIME_KEY},{minutes}")));
        }
        out
    }

    fn scope_of(&self, label: &str) -> Option<String> {
        self.settings.category.scope_of(label).map(str::to_string)
    }

    fn done_seeding(&self, torrent: &Torrent) -> bool {
        if !torrent.is_finished || (torrent.seed_ratio.is_none() && torrent.seed_time.is_none()) {
            return false;
        }
        if torrent.seed_ratio.is_some_and(|goal| torrent.ratio as f64 / 1000.0 >= goal) {
            return true;
        }
        match torrent.seed_time {
            Some(minutes) if torrent.finished_time > 0 => {
                chrono::Utc::now().timestamp() - torrent.finished_time >= minutes * 60
            }
            _ => false,
        }
    }
}

#[async_trait::async_trait]
impl DownloadClient for RTorrent {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let stopped = self.settings.add_stopped;
        let (method, payload, hash, is_file) = match &request.payload {
            Payload::Magnet { uri, hash } => (
                if stopped { "load.normal" } else { "load.start" },
                XmlValue::str(uri.clone()),
                hash.clone(),
                false,
            ),
            Payload::TorrentFile { bytes, hash, .. } => (
                if stopped { "load.raw" } else { "load.raw_start" },
                XmlValue::Base64(bytes.to_vec()),
                hash.clone(),
                true,
            ),
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported("rTorrent does not download from usenet".into()));
            }
        };
        let mut params = vec![XmlValue::str(""), payload];
        params.extend(self.commands(request));
        let answer = self.call(method, &params, Some("adding a torrent")).await?;
        if answer.as_i64() != Some(0) {
            return Err(self
                .context
                .connection
                .error(format!("could not add the torrent {}", request.release.title)));
        }
        let hash = hash.to_uppercase();
        if !self.wait_for(&hash).await {
            if is_file {
                return Err(self.context.connection.error(format!(
                    "did not show the torrent {} within 5 seconds of adding it",
                    request.release.title
                )));
            }
            tracing::warn!(client = %self.context.name(), %hash, "rTorrent did not resolve the magnet link within 5 seconds; the download may stay stuck");
        }
        Ok(hash)
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let torrents = self.torrents().await?;
        let mut out = Vec::new();
        for torrent in torrents {
            if !self.settings.category.takes(&torrent.label) {
                continue;
            }
            if torrent.path.trim().is_empty() {
                tracing::warn!(torrent = %torrent.name, "the torrent has an empty download path in rTorrent and is not handled; give it a full path");
                continue;
            }
            if torrent.path.starts_with('.') {
                tracing::warn!(torrent = %torrent.name, "the torrent's download path in rTorrent starts with '.' and is not handled; give it a full path");
                continue;
            }
            let mut item =
                ClientItem::new(torrent.hash.clone(), torrent.name.clone(), ItemStatus::Downloading);
            item.category = Some(torrent.label.clone()).filter(|l| !l.is_empty());
            item.output_path = self.context.local_path(&self.settings.host, &torrent.path);
            item.total_size = torrent.total_size;
            item.remaining_size = torrent.remaining_size;
            item.seed_ratio = Some(torrent.ratio as f64 / 1000.0);
            item.remaining_time = if torrent.down_rate > 0 {
                Some(torrent.remaining_size / torrent.down_rate)
            } else if torrent.is_finished {
                Some(0)
            } else {
                None
            };
            item.status = if torrent.is_finished {
                ItemStatus::Completed
            } else if torrent.is_active {
                ItemStatus::Downloading
            } else {
                ItemStatus::Paused
            };
            let removable = self.context.definition.remove_completed && self.done_seeding(&torrent);
            item.can_be_removed = removable;
            item.can_move_files = removable;
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        self.context.connection.may_change("removing a torrent")?;
        if delete_data {
            let shared = self.status().await?.output_root_folders;
            local_files::delete_output(&self.context, item, &shared).await?;
        }
        let answer = self
            .call("d.erase", &[XmlValue::str(item.download_id.to_uppercase())], Some("removing a torrent"))
            .await?;
        if answer.as_i64() != Some(0) {
            return Err(self
                .context
                .connection
                .error(format!("could not remove the torrent {}", item.title)));
        }
        Ok(())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let mut folders: Vec<String> = self
            .settings
            .directory
            .values()
            .map(|d| d.trim())
            .filter(|d| !d.is_empty())
            .map(|d| self.context.remap.to_local(&self.settings.host, d))
            .collect();
        if folders.len() < self.settings.directory.values().count() || folders.is_empty() {
            let default = self.call("directory.default", &[], None).await?.text();
            if !default.trim().is_empty() {
                folders.push(self.context.remap.to_local(&self.settings.host, default.trim()));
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
        let hash = item.download_id.to_uppercase();
        let scope = item.category.as_deref().and_then(|c| self.scope_of(c));
        let mut outcome = Ok(());
        if let Some(scope) = scope {
            let imported = self.settings.imported_category.text(Some(&scope));
            let label = self.settings.category.text(Some(&scope));
            if !imported.is_empty() && imported != label {
                let answer = self
                    .call(
                        "d.custom1.set",
                        &[XmlValue::str(hash.clone()), XmlValue::str(imported)],
                        Some("setting the post-import label"),
                    )
                    .await;
                outcome = match answer {
                    Ok(value) if value.text() == imported => Ok(()),
                    Ok(_) => Err(self.context.connection.error(format!(
                        "did not set the post-import label {imported} on {} (does the label exist?)",
                        item.title
                    ))),
                    Err(error) => Err(error),
                };
            }
        }
        match self
            .call(
                "d.views.push_back_unique",
                &[XmlValue::str(hash), XmlValue::str(IMPORTED_VIEW)],
                Some("putting an imported torrent in the imported view"),
            )
            .await
        {
            Ok(value) if value.as_i64() == Some(0) => {}
            Ok(_) => {
                tracing::warn!(torrent = %item.title, "rTorrent did not put the torrent in the {IMPORTED_VIEW} view")
            }
            Err(error) => {
                tracing::warn!(torrent = %item.title, %error, "the torrent could not be put in the {IMPORTED_VIEW} view")
            }
        }
        outcome
    }

    async fn test(&self) -> Vec<TestFailure> {
        let mut failures = Vec::new();
        match self.version().await {
            Ok(version) => {
                if version_parts(&version) < vec![0, 9, 0] {
                    return vec![TestFailure::error(
                        None,
                        format!("rTorrent 0.9.0 or later is needed; this one is {version}"),
                    )];
                }
            }
            Err(error) => {
                let field = if matches!(error, Error::Authentication { .. }) { "username" } else { "host" };
                return vec![
                    TestFailure::error(
                        Some(field),
                        format!("Mediarr could not connect to rTorrent: {error}"),
                    )
                    .detail("Check the host, port, URL path and credentials."),
                ];
            }
        }
        if let Err(error) = self.torrents().await {
            failures
                .push(TestFailure::error(None, format!("The list of torrents could not be read: {error}")));
        }
        if self.settings.category.set_values().is_empty() {
            failures.push(
                TestFailure::warning(Some("category"), "A category is recommended")
                    .detail("Without a label Mediarr sees, and may import, everything in rTorrent."),
            );
        }
        if is_localhost(&self.settings.host) {
            for directory in self.settings.directory.values().map(|d| d.trim()).filter(|d| !d.is_empty()) {
                if !paths::is_local(directory) {
                    failures.push(TestFailure::error(
                        Some("directory"),
                        format!("{directory} is not a full path on this machine"),
                    ));
                } else if !self.context.fs.exists(std::path::Path::new(directory)).await {
                    failures.push(TestFailure::error(
                        Some("directory"),
                        format!("The folder {directory} does not exist"),
                    ));
                }
            }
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
