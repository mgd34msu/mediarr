//! qBittorrent, through its Web API (version 2, qBittorrent 4.1 and later).
//!
//! Behaviour follows upstream `Download/Clients/QBittorrent`: a category per media type,
//! a post-import category, moving recent or older releases to the top of the queue, the
//! initial state (started, force started, stopped), sequential download, first and last
//! pieces first, the content layout, and seed limits from the indexer.

use std::sync::Arc;
use std::time::Duration;

use mediarr_http::{ReadAllowlist, Request, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use tokio::sync::Mutex;
use tokio::time::Instant;

use super::{
    ClientKind, Context, DownloadClient, QUEUE_PRIORITIES, priority_for, usual_host, usual_service_url,
};
use crate::connection::{Multipart, base_url, basic_auth, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "qbittorrent",
        name: "qBittorrent",
        protocol: Protocol::Torrent,
        description: "A free BitTorrent client with a web interface.",
        info_url: "https://www.qbittorrent.org/",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build,
    }
}

fn allowlist() -> ReadAllowlist {
    mediarr_http::allowlist::services::qbittorrent()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(8080),
        fields::use_ssl(),
        fields::url_base(
            "Adds a prefix to the qBittorrent address, such as http://[host]:[port]/[urlBase]/api.",
            "",
        ),
        Field::password(
            "apiKey",
            "API key",
            "An API key of qBittorrent 5.2 or later. When it is set, the user name and password are not used and must be left empty.",
        ),
        fields::username(),
        fields::password(),
        fields::category(
            scopes,
            "A category of its own keeps Mediarr's downloads apart from everything else in qBittorrent. Mediarr creates it when it tests the client.",
        ),
        fields::imported_category(scopes),
        fields::recent_priority(scopes, &QUEUE_PRIORITIES, "last"),
        fields::older_priority(scopes, &QUEUE_PRIORITIES, "last"),
        Field::select(
            "initialState",
            "Initial state",
            "The state torrents are in when they are added to qBittorrent.",
            &[("start", "Started"), ("forceStart", "Force started"), ("stop", "Stopped")],
            "start",
        ),
        Field::checkbox(
            "sequentialOrder",
            "Sequential order",
            "Download the pieces in order (qBittorrent 4.1.0 and later).",
            false,
        ),
        Field::checkbox(
            "firstAndLast",
            "First and last first",
            "Download the first and last pieces first (qBittorrent 4.1.0 and later).",
            false,
        ),
        Field::select(
            "contentLayout",
            "Content layout",
            "Whether to use qBittorrent's configured content layout, the original layout from the torrent, or always create a subfolder (qBittorrent 4.3.2 and later).",
            &[("default", "Default"), ("original", "Original"), ("subfolder", "Create subfolder")],
            "default",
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
    api_key: String,
    username: String,
    password: String,
    category: PerMedia<String>,
    imported_category: PerMedia<String>,
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
    initial_state: String,
    sequential_order: bool,
    first_and_last: bool,
    content_layout: String,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    for category in settings.category.values().chain(settings.imported_category.values()) {
        if category.contains('\\')
            || category.contains("//")
            || category.starts_with('/')
            || category.ends_with('/')
        {
            return Err(Error::invalid(format!(
                "the category {category} cannot contain '\\' or '//', or start or end with '/'"
            )));
        }
    }
    if !settings.api_key.is_empty() && (!settings.username.is_empty() || !settings.password.is_empty()) {
        return Err(Error::invalid("the user name and password must be empty when an API key is used"));
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(QBittorrent { context, settings, base, session: Mutex::new(Session::default()) }))
}

/// How long the API version is believed: qBittorrent can be upgraded while Mediarr runs, and
/// what it is sent depends on the version.
const VERSION_LIFE: Duration = Duration::from_secs(10 * 60);

#[derive(Debug, Default)]
struct Session {
    logged_in: bool,
    api_version: Option<(Version, Instant)>,
}

/// An API version such as 2.8.3.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
struct Version(u32, u32, u32);

impl Version {
    fn parse(text: &str) -> Option<Self> {
        let mut parts = text.trim().trim_start_matches('v').split('.').map(|p| p.parse::<u32>().ok());
        let major = parts.next()??;
        let minor = parts.next().flatten().unwrap_or(0);
        let patch = parts.next().flatten().unwrap_or(0);
        Some(Self(major, minor, patch))
    }
}

struct QBittorrent {
    context: Context,
    settings: Settings,
    base: String,
    session: Mutex<Session>,
}

#[derive(Debug, Deserialize)]
struct Torrent {
    hash: String,
    name: String,
    #[serde(default)]
    size: i64,
    #[serde(default)]
    progress: f64,
    /// Read as it comes: qBittorrent can report numbers no integer holds, and one of them
    /// must not make the whole list unreadable.
    #[serde(default)]
    eta: Value,
    #[serde(default)]
    state: String,
    #[serde(default)]
    label: Option<String>,
    #[serde(default)]
    category: Option<String>,
    #[serde(default)]
    save_path: String,
    #[serde(default)]
    content_path: String,
    #[serde(default)]
    root_path: Option<String>,
    #[serde(default)]
    ratio: f64,
    #[serde(default = "minus_two")]
    ratio_limit: f64,
    #[serde(default = "minus_two_int")]
    seeding_time_limit: i64,
    #[serde(default = "minus_two_int")]
    inactive_seeding_time_limit: i64,
    #[serde(default)]
    seeding_time: Option<i64>,
    #[serde(default)]
    last_activity: i64,
    #[serde(default)]
    num_seeds: Option<i64>,
    #[serde(default)]
    num_leechs: Option<i64>,
}

fn minus_two() -> f64 {
    -2.0
}

fn minus_two_int() -> i64 {
    -2
}

#[derive(Debug, Default, Deserialize)]
struct Preferences {
    #[serde(default)]
    save_path: String,
    #[serde(default)]
    max_ratio_enabled: bool,
    #[serde(default)]
    max_ratio: f64,
    #[serde(default)]
    max_seeding_time_enabled: bool,
    #[serde(default)]
    max_seeding_time: i64,
    #[serde(default)]
    max_inactive_seeding_time_enabled: bool,
    #[serde(default)]
    max_inactive_seeding_time: i64,
    /// 0 pause, 1 remove, 2 enable super seeding, 3 remove with files.
    #[serde(default)]
    max_ratio_act: i64,
    #[serde(default)]
    queueing_enabled: bool,
    #[serde(default = "yes")]
    dht: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Deserialize)]
struct CategoryInfo {
    #[serde(default, rename = "savePath")]
    save_path: String,
}

#[derive(Debug, Deserialize)]
struct Properties {
    #[serde(default)]
    save_path: String,
    #[serde(default)]
    seeding_time: i64,
}

#[derive(Debug, Deserialize)]
struct TorrentFile {
    name: String,
}

impl QBittorrent {
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.base)
    }

    /// The API key, or else the user name and password for a proxy in front of qBittorrent
    /// that asks for them: qBittorrent itself signs in with the login form and ignores them.
    fn authorize(&self, request: Request) -> Result<Request> {
        let value = if !self.settings.api_key.is_empty() {
            format!("Bearer {}", self.settings.api_key)
        } else if self.uses_login() {
            basic_auth(&self.settings.username, &self.settings.password)
        } else {
            return Ok(request);
        };
        request.header("Authorization", &value).map_err(request_error)
    }

    fn uses_login(&self) -> bool {
        self.settings.api_key.is_empty()
            && !(self.settings.username.is_empty() && self.settings.password.is_empty())
    }

    async fn login(&self, session: &mut Session) -> Result<()> {
        let request = Request::post(&self.url("/api/v2/auth/login"))
            .map_err(request_error)?
            .form(&[
                ("username", self.settings.username.as_str()),
                ("password", self.settings.password.as_str()),
            ])
            .map_err(request_error)?;
        let connection = &self.context.connection;
        let response = connection.read_raw(self.authorize(request)?).await?;
        if matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(connection.refused(
                "qBittorrent refused the sign-in (too many failed attempts block the address for a while)",
            ));
        }
        let response = connection.check(response).await?;
        let text = connection.text(response).await?;
        if !text.trim().is_empty() && text.trim() != "Ok." {
            return Err(connection.refused("qBittorrent did not accept the user name and password"));
        }
        session.logged_in = true;
        Ok(())
    }

    /// Sends a request, signing in first when needed and once more when the session ran out.
    /// `change` names what it changes, or is none for a read.
    async fn send(&self, request: Request, change: Option<&str>) -> Result<mediarr_http::Response> {
        let connection = &self.context.connection;
        let request = self.authorize(request)?;
        let mut session = self.session.lock().await;
        if self.uses_login() && !session.logged_in {
            self.login(&mut session).await?;
        }
        let go = |request: Request| async move {
            match change {
                Some(what) => connection.change_raw(what, request).await,
                None => connection.read_raw(request).await,
            }
        };
        let response = go(request.clone()).await?;
        if response.status() == StatusCode::FORBIDDEN && self.uses_login() {
            session.logged_in = false;
            self.login(&mut session).await?;
            let response = go(request).await?;
            return connection.check(response).await;
        }
        if matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(connection.refused("qBittorrent refused the credentials"));
        }
        connection.check(response).await
    }

    async fn get_json<T: serde::de::DeserializeOwned>(
        &self,
        path: &str,
        query: &[(&str, &str)],
    ) -> Result<T> {
        let request = Request::get(&self.url(path)).map_err(request_error)?.query(query);
        let response = self.send(request, None).await?;
        self.context.connection.json(response).await
    }

    async fn post_form(&self, what: &str, path: &str, form: &[(&str, &str)]) -> Result<()> {
        let request =
            Request::post(&self.url(path)).map_err(request_error)?.form(form).map_err(request_error)?;
        self.send(request, Some(what)).await.map(|_| ())
    }

    async fn api_version(&self) -> Result<Version> {
        if let Some((version, asked)) = self.session.lock().await.api_version
            && asked.elapsed() < VERSION_LIFE
        {
            return Ok(version);
        }
        let request = Request::get(&self.url("/api/v2/app/webapiVersion")).map_err(request_error)?;
        let response = self.send(request, None).await?;
        let text = self.context.connection.text(response).await?;
        let version = Version::parse(&text).ok_or_else(|| {
            self.context.connection.error(format!("gave an API version that could not be read: {text}"))
        })?;
        self.session.lock().await.api_version = Some((version, Instant::now()));
        Ok(version)
    }

    async fn preferences(&self) -> Result<Preferences> {
        self.get_json("/api/v2/app/preferences", &[]).await
    }

    async fn labels(&self) -> Result<std::collections::BTreeMap<String, CategoryInfo>> {
        self.get_json("/api/v2/torrents/categories", &[]).await
    }

    /// Torrents in Mediarr's categories, or all of them when no category is set.
    async fn torrents(&self) -> Result<Vec<Torrent>> {
        let categories = self.settings.category.set_values();
        if categories.is_empty() {
            return self.get_json("/api/v2/torrents/info", &[]).await;
        }
        let mut out = Vec::new();
        for category in categories {
            let mut some: Vec<Torrent> =
                self.get_json("/api/v2/torrents/info", &[("category", category)]).await?;
            out.append(&mut some);
        }
        if self.settings.category.any_blank() {
            // An empty category asks for the torrents without one.
            out.append(&mut self.get_json("/api/v2/torrents/info", &[("category", "")]).await?);
        }
        Ok(out)
    }

    fn removes_completed(config: &Preferences) -> bool {
        // Fourteen days, in minutes.
        let minimum_retention = 60 * 24 * 14;
        (config.max_ratio_enabled
            || (config.max_seeding_time_enabled && config.max_seeding_time < minimum_retention))
            && matches!(config.max_ratio_act, 1 | 3)
    }

    async fn reached_seed_limit(&self, torrent: &Torrent, config: &Preferences) -> bool {
        if torrent.ratio_limit >= 0.0 {
            if torrent.ratio_limit - torrent.ratio <= 0.001 {
                return true;
            }
        } else if torrent.ratio_limit == -2.0
            && config.max_ratio_enabled
            && config.max_ratio - torrent.ratio <= 0.001
        {
            return true;
        }
        let limit = if torrent.seeding_time_limit >= 0 {
            Some(torrent.seeding_time_limit * 60)
        } else if torrent.seeding_time_limit == -2 && config.max_seeding_time_enabled {
            Some(config.max_seeding_time * 60)
        } else {
            None
        };
        if let Some(limit) = limit {
            let seeding = match torrent.seeding_time {
                Some(seconds) => Some(seconds),
                None => self
                    .get_json::<Properties>(
                        "/api/v2/torrents/properties",
                        &[("hash", &torrent.hash.to_lowercase())],
                    )
                    .await
                    .ok()
                    .map(|p| p.seeding_time),
            };
            if seeding.is_some_and(|seconds| seconds >= limit) {
                return true;
            }
        }
        let inactive = if torrent.inactive_seeding_time_limit >= 0 {
            Some(torrent.inactive_seeding_time_limit * 60)
        } else if torrent.inactive_seeding_time_limit == -2 && config.max_inactive_seeding_time_enabled {
            Some(config.max_inactive_seeding_time * 60)
        } else {
            None
        };
        inactive.is_some_and(|limit| chrono::Utc::now().timestamp() - torrent.last_activity > limit)
    }

    async fn wait_for(&self, hash: &str) -> bool {
        for _ in 0..10 {
            let found = self
                .get_json::<Value>("/api/v2/torrents/properties", &[("hash", &hash.to_lowercase())])
                .await
                .is_ok();
            if found {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        tracing::warn!(client = %self.context.name(), %hash, "the torrent did not show up in qBittorrent in time; its extra settings were not applied");
        false
    }

    fn add_form(
        &self,
        form: Multipart,
        request: &AddRequest<'_>,
        version: Version,
        with_limits: bool,
    ) -> Multipart {
        let mut form = form;
        let category = self.settings.category.text(request.media_type);
        if !category.is_empty() {
            form = form.text("category", category);
        }
        // Said either way: qBittorrent has a setting of its own for what is not said. Force start
        // is set after adding.
        let stopped = if version >= Version(2, 11, 0) { "stopped" } else { "paused" };
        match self.settings.initial_state.as_str() {
            "stop" => form = form.text(stopped, "true"),
            _ => form = form.text(stopped, "false"),
        }
        if self.settings.sequential_order {
            form = form.text("sequentialDownload", "true");
        }
        if self.settings.first_and_last {
            form = form.text("firstLastPiecePrio", "true");
        }
        match self.settings.content_layout.as_str() {
            "original" => form = form.text("contentLayout", "Original"),
            "subfolder" => form = form.text("contentLayout", "Subfolder"),
            _ => {}
        }
        let seed = request.seed();
        if with_limits {
            if let Some(ratio) = seed.ratio {
                form = form.text("ratioLimit", &ratio.to_string());
            }
            if let Some(minutes) = seed.seed_time {
                form = form.text("seedingTimeLimit", &minutes.to_string());
            }
        }
        form
    }
}

#[async_trait::async_trait]
impl DownloadClient for QBittorrent {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let version = self.api_version().await?;
        let seed = request.seed();
        let set_limits = seed.is_set();
        let limits_on_add = set_limits && version >= Version(2, 8, 1);
        let (form, hash) = match &request.payload {
            Payload::Magnet { uri, hash } => {
                let config = self.preferences().await?;
                if !config.dht && !uri.contains("&tr=") {
                    return Err(Error::Unsupported(
                        "magnet links without trackers cannot be added while DHT is off in qBittorrent"
                            .into(),
                    ));
                }
                (
                    self.add_form(Multipart::new().text("urls", uri), request, version, limits_on_add),
                    hash.clone(),
                )
            }
            Payload::TorrentFile { file_name, bytes, hash } => (
                self.add_form(
                    Multipart::new().file("torrents", file_name, "application/x-bittorrent", bytes),
                    request,
                    version,
                    limits_on_add,
                ),
                hash.clone(),
            ),
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported("qBittorrent does not download from usenet".into()));
            }
        };
        let http = form.attach(Request::post(&self.url("/api/v2/torrents/add")).map_err(request_error)?)?;
        match self.send(http, Some("adding a torrent")).await {
            Ok(response) => {
                let text = self.context.connection.text(response).await.unwrap_or_default();
                // Said of one torrent, such as a broken one or one it has: nothing against
                // qBittorrent itself.
                if text.trim() == "Fails." {
                    return Err(Error::ReleaseRejected(format!(
                        "{} refused to add the torrent",
                        self.context.name()
                    )));
                }
            }
            Err(Error::Client { message, .. }) if message.contains("409") => {
                return Err(Error::ReleaseRejected(format!(
                    "qBittorrent refused the torrent as a conflict: {message}"
                )));
            }
            Err(error) => return Err(error),
        }

        let lower = hash.to_lowercase();
        let move_to_top =
            priority_for(&self.settings.recent_priority, &self.settings.older_priority, request) == "first";
        let force_start = self.settings.initial_state == "forceStart";
        if ((!limits_on_add && set_limits) || move_to_top || force_start) && self.wait_for(&hash).await {
            if !limits_on_add && set_limits {
                let ratio = seed.ratio.map_or("-2".to_string(), |r| r.to_string());
                let time = seed.seed_time.map_or("-2".to_string(), |t| t.to_string());
                if let Err(error) = self
                    .post_form(
                        "setting seed limits",
                        "/api/v2/torrents/setShareLimits",
                        &[
                            ("hashes", &lower),
                            ("ratioLimit", &ratio),
                            ("seedingTimeLimit", &time),
                            ("inactiveSeedingTimeLimit", "-2"),
                        ],
                    )
                    .await
                {
                    tracing::warn!(%error, %hash, "the seed limits could not be set in qBittorrent");
                }
            }
            if move_to_top
                && let Err(error) = self
                    .post_form(
                        "moving a torrent to the top",
                        "/api/v2/torrents/topPrio",
                        &[("hashes", &lower)],
                    )
                    .await
            {
                tracing::warn!(%error, %hash, "the torrent could not be moved to the top of qBittorrent's queue");
            }
            if force_start
                && let Err(error) = self
                    .post_form(
                        "force starting a torrent",
                        "/api/v2/torrents/setForceStart",
                        &[("hashes", &lower), ("value", "true")],
                    )
                    .await
            {
                tracing::warn!(%error, %hash, "the torrent could not be force started in qBittorrent");
            }
        }
        Ok(hash)
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let version = self.api_version().await?;
        let config = self.preferences().await?;
        let torrents = self.torrents().await?;
        let mut out = Vec::with_capacity(torrents.len());
        for torrent in torrents {
            let category = torrent.category.clone().filter(|c| !c.is_empty()).or(torrent.label.clone());
            let mut item =
                ClientItem::new(torrent.hash.to_uppercase(), torrent.name.clone(), ItemStatus::Downloading);
            item.category = category;
            item.total_size = torrent.size;
            item.remaining_size = (torrent.size as f64 * (1.0 - torrent.progress)) as i64;
            item.remaining_time =
                torrent.eta.as_i64().filter(|&s| (0..=365 * 24 * 3600).contains(&s) && s != 8_640_000);
            item.seed_ratio = Some(torrent.ratio);
            item.seeds = torrent.num_seeds;
            item.peers = torrent.num_leechs;
            item.fetching_metadata = matches!(torrent.state.as_str(), "metaDL" | "forcedMetaDL");
            // Removal needs the torrent stopped as well: a ratio set on the torrent itself is
            // not always given out by the API.
            let done_seeding = matches!(torrent.state.as_str(), "pausedUP" | "stoppedUP")
                && self.reached_seed_limit(&torrent, &config).await;
            item.can_be_removed = self.context.definition.remove_completed && done_seeding;
            item.can_move_files = item.can_be_removed;
            match torrent.state.as_str() {
                "error" => {
                    item.status = ItemStatus::Warning;
                    item.message = Some("qBittorrent is reporting an error".into());
                }
                "stoppedDL" | "pausedDL" => item.status = ItemStatus::Paused,
                "queuedDL" | "checkingDL" | "checkingUP" | "checkingResumeData" => {
                    item.status = ItemStatus::Queued
                }
                "pausedUP" | "stoppedUP" | "uploading" | "stalledUP" | "queuedUP" | "forcedUP" => {
                    item.status = ItemStatus::Completed;
                    item.remaining_time = Some(0);
                }
                "stalledDL" => {
                    item.status = ItemStatus::Warning;
                    item.message = Some("The download is stalled with no connections".into());
                }
                "missingFiles" => {
                    item.status = ItemStatus::Warning;
                    item.message = Some("The download is missing files".into());
                }
                "metaDL" | "forcedMetaDL" => {
                    if config.dht {
                        item.status = ItemStatus::Queued;
                        item.message = Some("qBittorrent is downloading the metadata".into());
                    } else {
                        item.status = ItemStatus::Warning;
                        item.message = Some("qBittorrent cannot resolve the magnet link with DHT off".into());
                    }
                }
                "forcedDL" | "moving" | "downloading" => item.status = ItemStatus::Downloading,
                other => {
                    tracing::info!(state = %other, "unknown qBittorrent torrent state");
                    item.status = ItemStatus::Unknown;
                    item.message = Some(format!("Unknown download state: {other}"));
                }
            }
            if version >= Version(2, 6, 1) && item.status == ItemStatus::Completed {
                let root = torrent.root_path.as_deref().filter(|r| !r.is_empty() && *r != torrent.save_path);
                let host = &self.settings.host;
                if version >= Version(2, 11, 2) && root.is_some() {
                    item.output_path = root.and_then(|r| self.context.local_path(host, r));
                } else if torrent.content_path != torrent.save_path {
                    item.output_path = self.context.local_path(host, &torrent.content_path);
                } else {
                    item.status = ItemStatus::Warning;
                    item.message = Some(
                        "The download's content path is its save path: Mediarr cannot import it. Set the content layout so torrents get a folder of their own".into(),
                    );
                }
            }
            out.push(item);
        }
        Ok(out)
    }

    async fn import_item(&self, item: &ClientItem, _previous: Option<&ClientItem>) -> Result<ClientItem> {
        if item.output_path.is_some() {
            return Ok(item.clone());
        }
        let hash = item.download_id.to_lowercase();
        let files: Vec<TorrentFile> = self.get_json("/api/v2/torrents/files", &[("hash", &hash)]).await?;
        let Some(first) = files.first() else {
            return Ok(item.clone());
        };
        let properties: Properties = self.get_json("/api/v2/torrents/properties", &[("hash", &hash)]).await?;
        // The first folder of the first file, or the file itself.
        let top = first.name.split(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(&first.name);
        let remote = paths::join(&properties.save_path, top);
        let mut out = item.clone();
        out.output_path = self.context.local_path(&self.settings.host, &remote);
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let hash = item.download_id.to_lowercase();
        let mut form = vec![("hashes", hash.as_str())];
        if delete_data {
            form.push(("deleteFiles", "true"));
        } else {
            form.push(("deleteFiles", "false"));
        }
        self.post_form("removing a torrent", "/api/v2/torrents/delete", &form).await
    }

    async fn status(&self) -> Result<ClientStatus> {
        let version = self.api_version().await?;
        let config = self.preferences().await?;
        let mut folders = Vec::new();
        let save = config.save_path.clone();
        let labels = if version >= Version(2, 0, 0) {
            self.labels().await.unwrap_or_default()
        } else {
            Default::default()
        };
        let mut any = false;
        for category in self.settings.category.set_values() {
            if let Some(label) = labels.get(category).filter(|l| !l.save_path.is_empty()) {
                let mut path = label.save_path.clone();
                if path.starts_with("//") {
                    path = path.replace('/', "\\");
                }
                let dir = if paths::kind(&path) == paths::PathKind::Unknown {
                    paths::join(&save, &path)
                } else {
                    path
                };
                folders.push(self.context.remap.to_local(&self.settings.host, &dir));
                any = true;
            }
        }
        if (!any || self.settings.category.any_blank()) && !save.is_empty() {
            folders.push(self.context.remap.to_local(&self.settings.host, &save));
        }
        folders.dedup();
        Ok(ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            sorting_mode: None,
            removes_completed_downloads: Self::removes_completed(&config),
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
        self.post_form(
            "setting the post-import category",
            "/api/v2/torrents/setCategory",
            &[("hashes", &hash), ("category", imported)],
        )
        .await
        .map_err(|error| match error {
            Error::Client { client, message } => Error::Client {
                client,
                message: format!(
                    "the post-import category {imported} could not be set (does it exist?): {message}"
                ),
            },
            other => other,
        })
    }

    async fn test(&self) -> Vec<TestFailure> {
        let mut failures = Vec::new();
        let version = match self.api_version().await {
            Ok(version) => version,
            Err(Error::Client { message, .. }) if message.contains("404") => {
                return vec![TestFailure::error(
                    Some("host"),
                    "qBittorrent 4.1 or later is needed: this one has no Web API version 2",
                )];
            }
            Err(error) => {
                let field = if matches!(error, Error::Authentication { .. }) {
                    Some(if self.settings.api_key.is_empty() { "username" } else { "apiKey" })
                } else {
                    Some("host")
                };
                return vec![TestFailure::error(field, error.to_string())];
            }
        };
        if self.settings.category.set_values().is_empty() {
            failures.push(
                TestFailure::warning(Some("category"), "A category is recommended")
                    .detail("Mediarr will not try to import downloads that are not in a category; without one it sees everything in qBittorrent."),
            );
        }
        match self.preferences().await {
            Ok(config) => {
                if Self::removes_completed(&config) {
                    failures.push(
                        TestFailure::error(None, "qBittorrent is set to remove torrents when they reach their share ratio limit")
                            .detail("Mediarr may not get to import them. Set qBittorrent to pause torrents at the limit instead; Mediarr removes them once they are imported and seeded."),
                    );
                }
                let wants_queue = self
                    .settings
                    .recent_priority
                    .values()
                    .chain(self.settings.older_priority.values())
                    .any(|p| p == "first");
                if wants_queue && !config.queueing_enabled {
                    failures.push(
                        TestFailure::error(Some("recentPriority"), "Queueing is not enabled in qBittorrent")
                            .detail("Torrent queueing must be on in qBittorrent's BitTorrent settings for priorities to have an effect."),
                    );
                }
            }
            Err(error) => failures.push(TestFailure::from_error(&error)),
        }
        if version >= Version(2, 0, 0) {
            let wanted: Vec<String> = self
                .settings
                .category
                .set_values()
                .into_iter()
                .chain(self.settings.imported_category.set_values())
                .map(str::to_string)
                .collect();
            match self.labels().await {
                Ok(labels) => {
                    for category in wanted.iter().filter(|c| !labels.contains_key(c.as_str())) {
                        let created = self
                            .post_form(
                                "creating a category",
                                "/api/v2/torrents/createCategory",
                                &[("category", category)],
                            )
                            .await;
                        let present =
                            self.labels().await.map(|l| l.contains_key(category.as_str())).unwrap_or(false);
                        if !present {
                            let why = created.err().map(|e| e.to_string()).unwrap_or_default();
                            failures.push(
                                TestFailure::error(
                                    Some("category"),
                                    format!("The category {category} could not be created in qBittorrent"),
                                )
                                .detail(format!(
                                    "Create it in qBittorrent, or check that the user may. {why}"
                                )),
                            );
                        }
                    }
                }
                Err(error) => failures.push(TestFailure::from_error(&error)),
            }
        }
        if let Err(error) = self.torrents().await {
            failures
                .push(TestFailure::error(None, format!("The list of torrents could not be read: {error}")));
        }
        failures
    }

    async fn categories(&self) -> Result<Option<Vec<String>>> {
        if self.api_version().await? < Version(2, 0, 0) {
            return Ok(None);
        }
        Ok(Some(self.labels().await?.into_keys().collect()))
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
