//! Transmission, through its RPC interface, and the clients that speak the same protocol
//! (Vuze, see [`super::vuze`]).
//!
//! Behaviour follows upstream `Download/Clients/Transmission` (`TransmissionBase`,
//! `TransmissionProxy`): the `X-Transmission-Session-Id` handshake (the client answers 409
//! with the id to use), labels as categories from Transmission 4.0 on and a category
//! subfolder of the download folder before that, a folder per media type, moving recent or
//! older releases to the top of the queue, adding stopped, and seed limits from the indexer
//! (the seed time as Transmission's idle limit, as upstream does).

use std::collections::BTreeSet;
use std::sync::Arc;

use mediarr_http::{Request, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::{ClientKind, Context, DownloadClient, QUEUE_PRIORITIES, priority_for, usual_host};
use crate::connection::{base_url, basic_auth, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "transmission",
        name: "Transmission",
        protocol: Protocol::Torrent,
        description: "A free, lightweight BitTorrent client with a web interface and an RPC API.",
        info_url: "https://transmissionbt.com/",
        fields: transmission_fields,
        allowlist: mediarr_http::allowlist::services::transmission,
        service_url: super::usual_service_url,
        host: usual_host,
        build: build_transmission,
    }
}

/// Which client is behind the Transmission protocol.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Flavor {
    Transmission,
    Vuze,
}

impl Flavor {
    fn name(self) -> &'static str {
        match self {
            Flavor::Transmission => "Transmission",
            Flavor::Vuze => "Vuze",
        }
    }
}

fn transmission_fields(scopes: &[Scope]) -> Vec<Field> {
    fields_for(scopes, Flavor::Transmission)
}

pub(crate) fn fields_for(scopes: &[Scope], flavor: Flavor) -> Vec<Field> {
    let name = flavor.name();
    vec![
        fields::host(),
        fields::port(9091),
        fields::use_ssl(),
        fields::url_base(
            &format!(
                "Adds a prefix to the {name} RPC address, such as http://[host]:[port]/[urlBase]/rpc. {name} uses /transmission/ unless told otherwise."
            ),
            "/transmission/",
        ),
        fields::username(),
        fields::password(),
        fields::category(
            scopes,
            match flavor {
                Flavor::Transmission => {
                    "A label of its own keeps Mediarr's downloads apart from everything else (Transmission 4.0 and later). Before 4.0 it is a subfolder of the download folder instead. Only letters and -."
                }
                Flavor::Vuze => {
                    "A subfolder of the download folder that keeps Mediarr's downloads apart from everything else. Only letters and -."
                }
            },
        ),
        fields::imported_category(scopes),
        fields::directory(
            scopes,
            &format!(
                "The folder on the {name} machine downloads go to. Left empty, {name}'s own download folder is used."
            ),
        ),
        fields::recent_priority(scopes, &QUEUE_PRIORITIES, "last"),
        fields::older_priority(scopes, &QUEUE_PRIORITIES, "last"),
        Field::checkbox("addPaused", "Add paused", &format!("Add torrents to {name} stopped."), false),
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
    add_paused: bool,
}

fn build_transmission(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    build(context, settings, Flavor::Transmission)
}

pub(crate) fn build(context: Context, settings: &Value, flavor: Flavor) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    for category in settings.category.values() {
        let rest = category.strip_prefix('.').unwrap_or(category);
        if !rest.chars().all(|c| c.is_ascii_alphabetic() || c == '-') {
            return Err(Error::invalid(format!(
                "the category {category} may only contain the letters a to z and -"
            )));
        }
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(Transmission { context, settings, base, flavor, session: Mutex::new(Session::default()) }))
}

#[derive(Debug, Default)]
struct Session {
    id: Option<String>,
    version: Option<String>,
}

pub(crate) struct Transmission {
    context: Context,
    settings: Settings,
    base: String,
    flavor: Flavor,
    session: Mutex<Session>,
}

/// Torrent states of the RPC protocol.
const STOPPED: i64 = 0;
const CHECK_WAIT: i64 = 1;
const CHECK: i64 = 2;
const QUEUED: i64 = 3;
const SEEDING_WAIT: i64 = 5;
const SEEDING: i64 = 6;

const TORRENT_FIELDS: &[&str] = &[
    "id",
    "hashString",
    "name",
    "downloadDir",
    "totalSize",
    "leftUntilDone",
    "isFinished",
    "eta",
    "status",
    "secondsDownloading",
    "secondsSeeding",
    "errorString",
    "uploadedEver",
    "downloadedEver",
    "seedRatioLimit",
    "seedRatioMode",
    "seedIdleLimit",
    "seedIdleMode",
    "fileCount",
    "file-count",
    "labels",
    "peersSendingToUs",
    "peersGettingFromUs",
    "metadataPercentComplete",
];

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct Torrent {
    hash_string: String,
    name: String,
    download_dir: String,
    total_size: i64,
    left_until_done: i64,
    is_finished: bool,
    eta: i64,
    status: i64,
    seconds_seeding: i64,
    error_string: String,
    uploaded_ever: i64,
    downloaded_ever: i64,
    seed_ratio_limit: f64,
    seed_ratio_mode: i64,
    seed_idle_limit: i64,
    seed_idle_mode: i64,
    file_count: Option<i64>,
    #[serde(rename = "file-count")]
    transmission_file_count: Option<i64>,
    labels: Vec<String>,
    peers_sending_to_us: Option<i64>,
    peers_getting_from_us: Option<i64>,
    metadata_percent_complete: Option<f64>,
}

impl Torrent {
    fn files(&self) -> i64 {
        self.transmission_file_count.or(self.file_count).unwrap_or(0)
    }
}

#[derive(Debug, Default, Deserialize)]
#[serde(default)]
struct Config {
    #[serde(rename = "rpc-version", alias = "rpc_version")]
    rpc_version: Value,
    version: String,
    #[serde(rename = "download-dir", alias = "download_dir")]
    download_dir: String,
    #[serde(rename = "seedRatioLimit", alias = "seed_ratio_limit")]
    seed_ratio_limit: f64,
    #[serde(rename = "seedRatioLimited", alias = "seed_ratio_limited")]
    seed_ratio_limited: bool,
    #[serde(rename = "idle-seeding-limit-enabled", alias = "idle_seeding_limit_enabled")]
    idle_seeding_limit_enabled: bool,
}

#[derive(Debug, Deserialize)]
struct RpcAnswer {
    #[serde(default)]
    result: String,
    #[serde(default)]
    arguments: Value,
}

/// The first run of digits and dots in a version text, as major and minor.
fn version_of(text: &str) -> Option<(u32, u32)> {
    let start = text.find(|c: char| c.is_ascii_digit())?;
    let run: String = text[start..].chars().take_while(|c| c.is_ascii_digit() || *c == '.').collect();
    let mut parts = run.split('.').filter(|p| !p.is_empty()).map(|p| p.parse::<u32>().ok());
    let major = parts.next()??;
    let minor = parts.next().flatten().unwrap_or(0);
    Some((major, minor))
}

impl Transmission {
    fn url(&self) -> String {
        format!("{}/rpc", self.base)
    }

    fn name(&self) -> &'static str {
        self.flavor.name()
    }

    fn request(&self, body: &Value, session: Option<&str>) -> Result<Request> {
        let mut request = Request::post(&self.url())
            .map_err(request_error)?
            .header("Accept", "application/json")
            .map_err(request_error)?
            .json(body)
            .map_err(request_error)?;
        if !self.settings.username.is_empty() || !self.settings.password.is_empty() {
            request = request
                .header("Authorization", &basic_auth(&self.settings.username, &self.settings.password))
                .map_err(request_error)?;
        }
        if let Some(id) = session {
            request = request.header("X-Transmission-Session-Id", id).map_err(request_error)?;
        }
        Ok(request)
    }

    async fn send(&self, body: &Value, change: Option<&str>) -> Result<Response> {
        let connection = &self.context.connection;
        match change {
            Some(what) => connection.change_raw(what, self.request(body, None)?).await,
            None => connection.read_raw(self.request(body, None)?).await,
        }
    }

    /// Calls an RPC method. `change` names what it changes, or is none for a read. A request
    /// without a valid session id is answered 409 with the id to use, before anything is done,
    /// and sent again with it.
    async fn call(&self, method: &str, arguments: Option<Value>, change: Option<&str>) -> Result<Value> {
        let connection = &self.context.connection;
        let mut body = json!({ "method": method });
        if let Some(arguments) = arguments {
            body["arguments"] = arguments;
        }
        let mut session = self.session.lock().await;
        let mut response = match session.id.clone() {
            Some(id) => {
                let request = self.request(&body, Some(&id))?;
                match change {
                    Some(what) => connection.change_raw(what, request).await?,
                    None => connection.read_raw(request).await?,
                }
            }
            None => self.send(&body, change).await?,
        };
        if response.status() == StatusCode::CONFLICT {
            let id = response
                .headers()
                .get("X-Transmission-Session-Id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_string)
                .ok_or_else(|| connection.error("answered 409 without a session id"))?;
            session.id = Some(id.clone());
            let request = self.request(&body, Some(&id))?;
            response = match change {
                Some(what) => connection.change_raw(what, request).await?,
                None => connection.read_raw(request).await?,
            };
        }
        drop(session);
        match response.status() {
            StatusCode::UNAUTHORIZED => {
                return Err(connection.refused("the user name or password was not accepted"));
            }
            StatusCode::FORBIDDEN => {
                return Err(connection.refused(format!(
                    "{} refused the request. It may be necessary to add Mediarr's address to the RPC whitelist",
                    self.name()
                )));
            }
            status if status.is_redirection() => {
                let to = response
                    .headers()
                    .get("location")
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("")
                    .to_string();
                return Err(connection.error(format!("redirected to {to}; check the URL base")));
            }
            _ => {}
        }
        let response = connection.check(response).await?;
        let answer: RpcAnswer = connection.json(response).await?;
        if answer.result != "success" {
            return Err(connection.error(format!("{method} failed: {}", answer.result)));
        }
        Ok(answer.arguments)
    }

    async fn config(&self) -> Result<Config> {
        let arguments = self.call("session-get", None, None).await?;
        let config: Config = serde_json::from_value(arguments).map_err(|error| {
            self.context.connection.error(format!("gave settings that could not be read: {error}"))
        })?;
        self.session.lock().await.version = Some(config.version.clone());
        Ok(config)
    }

    async fn client_version(&self) -> Result<String> {
        if let Some(version) = self.session.lock().await.version.clone() {
            return Ok(version);
        }
        Ok(self.config().await?.version)
    }

    /// Whether the client keeps labels: Transmission 4.0 and later.
    async fn supports_labels(&self) -> Result<bool> {
        if self.flavor == Flavor::Vuze {
            return Ok(false);
        }
        let version = self.client_version().await?;
        Ok(version_of(&version).is_some_and(|v| v >= (4, 0)))
    }

    async fn torrents(&self, hashes: Option<&[String]>) -> Result<Vec<Torrent>> {
        let mut arguments = json!({ "fields": TORRENT_FIELDS });
        if let Some(hashes) = hashes {
            arguments["ids"] = json!(hashes);
        }
        let answer = self.call("torrent-get", Some(arguments), None).await?;
        let list = answer.get("torrents").cloned().unwrap_or_else(|| json!([]));
        serde_json::from_value(list).map_err(|error| {
            self.context.connection.error(format!("gave torrents that could not be read: {error}"))
        })
    }

    /// The folder a scope's downloads go to: its directory, or before labels a subfolder of
    /// the download folder named after its category; none when the client's own is used.
    fn download_dir(&self, scope: Option<&str>, labels: bool, config_dir: &str) -> Option<String> {
        let directory = self.settings.directory.text(scope).trim();
        if !directory.is_empty() {
            return Some(directory.to_string());
        }
        let category = self.settings.category.text(scope);
        if labels || category.is_empty() || config_dir.is_empty() {
            return None;
        }
        Some(format!("{}/{category}", config_dir.trim_end_matches('/')))
    }

    /// Every scope's own download folder, with the scope.
    fn download_dirs(&self, labels: bool, config_dir: &str) -> Vec<(String, String)> {
        self.settings
            .category
            .iter()
            .map(|(scope, _)| scope.clone())
            .chain(self.settings.directory.iter().map(|(scope, _)| scope.clone()))
            .collect::<BTreeSet<_>>()
            .into_iter()
            .filter_map(|scope| self.download_dir(Some(&scope), labels, config_dir).map(|dir| (scope, dir)))
            .collect()
    }

    /// Whether a torrent can belong to a scope without a category: it lies in the scope's own
    /// folder, or the scope has none and uses the client's.
    fn without_category(&self, torrent: &Torrent, dirs: &[(String, String)]) -> bool {
        self.settings.category.iter().filter(|(_, category)| category.is_empty()).any(|(scope, _)| {
            dirs.iter()
                .find(|(s, _)| s == scope)
                .is_none_or(|(_, dir)| paths::contains(dir, &torrent.download_dir))
        })
    }

    /// The scope a torrent of `category` belongs to, going by its folder. Several media types
    /// can share a category and keep folders of their own; one without a folder takes any.
    /// None when the torrent lies in none of them.
    fn scope_in_folder(&self, category: &str, torrent: &Torrent, dirs: &[(String, String)]) -> Option<&str> {
        self.settings
            .category
            .iter()
            .filter(|(_, value)| value.eq_ignore_ascii_case(category))
            .filter_map(|(scope, _)| match dirs.iter().find(|(s, _)| s == scope) {
                Some((_, dir)) => {
                    paths::contains(dir, &torrent.download_dir).then_some((dir.len(), scope.as_str()))
                }
                None => Some((0, scope.as_str())),
            })
            // The folder closest to the torrent, when one lies in another.
            .min_by_key(|(length, _)| std::cmp::Reverse(*length))
            .map(|(_, scope)| scope)
    }

    /// Whether a torrent is Mediarr's, and if so the category it is filed under.
    fn owner(&self, torrent: &Torrent, labels: bool, dirs: &[(String, String)]) -> Option<Option<String>> {
        let categories = self.settings.category.set_values();
        let mut matched_scope: Option<String> = None;
        if labels && !categories.is_empty() {
            let found = if torrent.labels.is_empty() {
                // Torrents from before Transmission 4 are still matched by their subfolder.
                let parts: Vec<&str> = torrent.download_dir.split(['/', '\\']).collect();
                categories.iter().find(|c| parts.contains(c)).copied()
            } else {
                categories.iter().find(|c| torrent.labels.iter().any(|l| l.eq_ignore_ascii_case(c))).copied()
            };
            let Some(category) = found else {
                return (torrent.labels.is_empty() && self.without_category(torrent, dirs)).then_some(None);
            };
            self.scope_in_folder(category, torrent, dirs)?;
            return Some(Some(category.to_string()));
        }
        if !dirs.is_empty() {
            matched_scope = dirs
                .iter()
                .find(|(_, dir)| paths::contains(dir, &torrent.download_dir))
                .map(|(scope, _)| scope.clone());
            if matched_scope.is_none() && !self.without_category(torrent, dirs) {
                return None;
            }
        }
        Some(
            matched_scope
                .map(|scope| self.settings.category.text(Some(&scope)).to_string())
                .filter(|c| !c.is_empty()),
        )
    }

    fn output_path(&self, torrent: &Torrent) -> Option<String> {
        let name = torrent.name.replace(':', "_");
        if torrent.download_dir.trim().is_empty() || !paths::is_name(&name) {
            return None;
        }
        let local = self.context.remap.to_local(&self.settings.host, &torrent.download_dir);
        match self.flavor {
            Flavor::Transmission => Some(paths::join(&local, &name)),
            // Vuze puts a torrent of several files in a folder of its own and names that
            // folder as the download folder; a single file lies in the download folder.
            Flavor::Vuze => {
                if paths::file_name(&local) == torrent.name || torrent.files() > 1 {
                    Some(local)
                } else {
                    Some(paths::join(&local, &torrent.name))
                }
            }
        }
    }

    fn reached_seed_limit(torrent: &Torrent, ratio: f64, config: &Config) -> bool {
        let stopped = torrent.status == STOPPED;
        let seeding = torrent.status == SEEDING;
        match torrent.seed_ratio_mode {
            1 if stopped && ratio >= torrent.seed_ratio_limit => return true,
            0 if stopped && config.seed_ratio_limited && ratio >= config.seed_ratio_limit => return true,
            _ => {}
        }
        // Transmission has no seed time limit; the idle limit set per torrent stands in for it.
        match torrent.seed_idle_mode {
            1 => (stopped || seeding) && torrent.seconds_seeding > torrent.seed_idle_limit * 60,
            0 => stopped && config.idle_seeding_limit_enabled,
            _ => false,
        }
    }

    async fn add_torrent(&self, mut arguments: Value, request: &AddRequest<'_>, labels: bool) -> Result<()> {
        let scope = request.media_type;
        arguments["paused"] = json!(self.settings.add_paused);
        let config_dir = if self.settings.directory.text(scope).trim().is_empty()
            && !labels
            && !self.settings.category.text(scope).is_empty()
        {
            self.config().await?.download_dir
        } else {
            String::new()
        };
        if let Some(dir) = self.download_dir(scope, labels, &config_dir) {
            arguments["download-dir"] = json!(dir);
        }
        let category = self.settings.category.text(scope);
        if labels && !category.is_empty() {
            arguments["labels"] = json!([category]);
        }
        let answer = self.call("torrent-add", Some(arguments), Some("adding a torrent")).await?;
        if answer.get("torrent-added").is_none() && answer.get("torrent-duplicate").is_none() {
            return Err(self.context.connection.error("did not say it added the torrent"));
        }
        Ok(())
    }

    fn id_of(&self, download_id: &str) -> String {
        match self.flavor {
            Flavor::Transmission => download_id.to_lowercase(),
            Flavor::Vuze => download_id.to_string(),
        }
    }
}

#[async_trait::async_trait]
impl DownloadClient for Transmission {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let labels = self.supports_labels().await?;
        let hash = match &request.payload {
            Payload::Magnet { uri, hash } => {
                self.add_torrent(json!({ "filename": uri }), request, labels).await?;
                hash.clone()
            }
            Payload::TorrentFile { bytes, hash, .. } => {
                use base64::Engine;
                let metainfo = base64::engine::general_purpose::STANDARD.encode(bytes);
                self.add_torrent(json!({ "metainfo": metainfo }), request, labels).await?;
                hash.clone()
            }
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported(format!("{} does not download from usenet", self.name())));
            }
        };
        // Vuze compares ids letter by letter and writes hashes in capitals.
        let id = self.id_of(&hash.to_uppercase());
        let seed = request.seed();
        if seed.is_set() {
            let mut arguments = json!({ "ids": [id] });
            if let Some(ratio) = seed.ratio {
                arguments["seedRatioLimit"] = json!(ratio);
                arguments["seedRatioMode"] = json!(1);
            }
            if let Some(minutes) = seed.seed_time {
                arguments["seedIdleLimit"] = json!(minutes);
                arguments["seedIdleMode"] = json!(1);
            }
            self.call("torrent-set", Some(arguments), Some("setting seed limits")).await?;
        }
        if priority_for(&self.settings.recent_priority, &self.settings.older_priority, request) == "first" {
            self.call("queue-move-top", Some(json!({ "ids": [id] })), Some("moving a torrent to the top"))
                .await?;
        }
        Ok(hash.to_uppercase())
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let config = self.config().await?;
        let labels = self.supports_labels().await?;
        let torrents = self.torrents(None).await?;
        let dirs = self.download_dirs(labels, &config.download_dir);
        let mut out = Vec::with_capacity(torrents.len());
        for torrent in torrents {
            let Some(category) = self.owner(&torrent, labels, &dirs) else { continue };
            let mut item = ClientItem::new(
                torrent.hash_string.to_uppercase(),
                torrent.name.clone(),
                ItemStatus::Downloading,
            );
            item.category = category;
            item.output_path = self.output_path(&torrent);
            item.total_size = torrent.total_size;
            item.remaining_size = torrent.left_until_done;
            let ratio = if torrent.downloaded_ever <= 0 {
                0.0
            } else {
                torrent.uploaded_ever as f64 / torrent.downloaded_ever as f64
            };
            item.seed_ratio = Some(ratio);
            item.seeds = torrent.peers_sending_to_us;
            item.peers = torrent.peers_getting_from_us;
            item.fetching_metadata = torrent.metadata_percent_complete.is_some_and(|m| m < 1.0);
            if torrent.eta >= 0 {
                // Some versions give milliseconds. As seconds, a number this large would be
                // more than three thousand years.
                item.remaining_time =
                    Some(if torrent.eta > 100_000_000_000 { torrent.eta / 1000 } else { torrent.eta });
            }
            item.status = if !torrent.error_string.trim().is_empty() {
                item.message =
                    Some(format!("{} is reporting an error: {}", self.name(), torrent.error_string.trim()));
                ItemStatus::Warning
            } else if torrent.total_size == 0 {
                ItemStatus::Queued
            } else if (torrent.left_until_done == 0
                && matches!(torrent.status, STOPPED | SEEDING | SEEDING_WAIT))
                || (torrent.is_finished && !matches!(torrent.status, CHECK | CHECK_WAIT))
            {
                ItemStatus::Completed
            } else if torrent.status == QUEUED {
                ItemStatus::Queued
            } else if torrent.status == STOPPED && torrent.left_until_done > 0 {
                ItemStatus::Paused
            } else {
                ItemStatus::Downloading
            };
            item.can_be_removed = self.context.definition.remove_completed
                && Self::reached_seed_limit(&torrent, ratio, &config);
            item.can_move_files = item.can_be_removed && torrent.status == STOPPED;
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let id = self.id_of(&item.download_id);
        self.call(
            "torrent-remove",
            Some(json!({ "ids": [id], "delete-local-data": delete_data })),
            Some("removing a torrent"),
        )
        .await
        .map(|_| ())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let config = self.config().await?;
        let labels = self.supports_labels().await?;
        let mut folders: Vec<String> = self
            .download_dirs(labels, &config.download_dir)
            .into_iter()
            .map(|(_, dir)| self.context.remap.to_local(&self.settings.host, &dir))
            .collect();
        if folders.is_empty() && !config.download_dir.is_empty() {
            folders.push(self.context.remap.to_local(&self.settings.host, &config.download_dir));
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
        if !self.supports_labels().await? {
            return Err(Error::Unsupported(format!(
                "{} has no labels to mark imported downloads with",
                self.name()
            )));
        }
        let Some(category) = item.category.as_deref() else { return Ok(()) };
        let Some(first) = self.settings.category.scope_of(category) else { return Ok(()) };
        // Media types that share a category can have different ones to move to.
        let none_to_move = self
            .settings
            .category
            .iter()
            .filter(|(_, value)| value.eq_ignore_ascii_case(category))
            .all(|(scope, _)| self.settings.imported_category.text(Some(scope)).is_empty());
        if none_to_move {
            return Ok(());
        }
        let hash = item.download_id.to_lowercase();
        let Some(torrent) = self.torrents(Some(std::slice::from_ref(&hash))).await?.into_iter().next() else {
            tracing::warn!(client = %self.context.name(), %hash, "the torrent to mark as imported was not found");
            return Ok(());
        };
        let dirs = self.download_dirs(true, "");
        let scope = self.scope_in_folder(category, &torrent, &dirs).unwrap_or(first);
        let imported = self.settings.imported_category.text(Some(scope));
        let category = self.settings.category.text(Some(scope));
        if imported.is_empty() || imported == category {
            return Ok(());
        }
        let mut labels: Vec<String> = torrent
            .labels
            .into_iter()
            .filter(|l| category.is_empty() || !l.eq_ignore_ascii_case(category))
            .collect();
        if !labels.iter().any(|l| l.eq_ignore_ascii_case(imported)) {
            labels.push(imported.to_string());
        }
        self.call(
            "torrent-set",
            Some(json!({ "ids": [hash], "labels": labels })),
            Some("setting the post-import label"),
        )
        .await
        .map(|_| ())
    }

    async fn test(&self) -> Vec<TestFailure> {
        let config = match self.config().await {
            Ok(config) => config,
            Err(error) => {
                let field = match error {
                    Error::Authentication { .. } => Some("username"),
                    Error::Unreachable { .. } => Some("host"),
                    _ => None,
                };
                return vec![TestFailure::error(field, error.to_string())];
            }
        };
        match self.flavor {
            Flavor::Transmission => match version_of(&config.version) {
                Some(version) if version < (2, 40) => {
                    return vec![TestFailure::error(
                        None,
                        format!("Transmission 2.40 or later is needed; this one is {}", config.version),
                    )];
                }
                Some(_) => {}
                None => {
                    return vec![TestFailure::error(
                        None,
                        format!("Transmission gave a version that could not be read: {}", config.version),
                    )];
                }
            },
            Flavor::Vuze => {
                let protocol = match &config.rpc_version {
                    Value::Number(n) => n.as_i64(),
                    Value::String(s) => s.trim().parse().ok(),
                    _ => None,
                };
                if protocol.is_none_or(|p| p < 14) {
                    return vec![TestFailure::error(
                        None,
                        "Vuze with the Web Remote plugin and RPC protocol version 14 or later is needed",
                    )];
                }
            }
        }
        let mut failures = Vec::new();
        let labels = self.supports_labels().await.unwrap_or(false);
        if !labels {
            let both = self.settings.category.iter().any(|(scope, category)| {
                !category.is_empty() && !self.settings.directory.text(Some(scope)).trim().is_empty()
            });
            if both {
                failures.push(
                    TestFailure::error(Some("category"), "Cannot use a category and a directory together")
                        .detail(format!(
                            "{} keeps categories as subfolders of the download folder; set either the category or the directory for each media type.",
                            self.name()
                        )),
                );
            }
        }
        if let Err(error) = self.torrents(None).await {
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
