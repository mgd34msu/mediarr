//! Flood, the web interface for rTorrent, qBittorrent and Transmission, through its REST API.
//!
//! Behaviour follows upstream `Download/Clients/Flood`: torrents are tagged instead of put in
//! a category (Mediarr's tags per media type, and optionally the quality, languages and
//! indexer of the release), get post-import tags, can be added paused and to a destination,
//! and are removed through Flood with or without their files. The indexer's seed goals are
//! kept by Mediarr for the torrents it added while it runs.

use std::collections::BTreeMap;
use std::sync::Arc;

use base64::Engine;
use mediarr_http::{Method, Request, Response, StatusCode};
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::sync::Mutex;

use super::local_files::SeedGoals;
use super::{ClientKind, Context, DownloadClient, usual_host, usual_service_url};
use crate::connection::{base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "flood",
        name: "Flood",
        protocol: Protocol::Torrent,
        description: "A web interface for rTorrent, qBittorrent and Transmission. Flood removes torrents once they are done seeding only when Mediarr is set to remove completed downloads.",
        info_url: "https://flood.js.org/",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build,
    }
}

/// The reads: signing in, the list of torrents and their contents, and Flood's settings.
fn allowlist() -> mediarr_http::ReadAllowlist {
    mediarr_http::ReadAllowlist::builder("flood")
        .post_auth("login", r"(?:/[A-Za-z0-9._~-]+)*/api/auth/authenticate")
        .get("auth", r"(?:/[A-Za-z0-9._~-]+)*/api/auth/verify")
        .get("torrents", r"(?:/[A-Za-z0-9._~-]+)*/api/torrents")
        .get("contents", r"(?:/[A-Za-z0-9._~-]+)*/api/torrents/[0-9A-Fa-f]+/contents")
        .get("settings", r"(?:/[A-Za-z0-9._~-]+)*/api/client/settings")
        .build()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(3000),
        fields::use_ssl(),
        fields::url_base("Adds a prefix to the Flood API, such as [protocol]://[host]:[port]/[urlBase]/api.", ""),
        fields::username(),
        fields::password(),
        Field::path(
            "destination",
            "Destination",
            "Where Flood puts the downloads, as a path on the machine Flood runs on. Left empty, Flood's own default is used.",
        )
        .per_media_same(scopes),
        Field::text_list(
            "tags",
            "Tags",
            "The tags Mediarr's downloads get. A torrent is only taken for Mediarr's when it has all of a media type's tags.",
            &[],
        )
        .per_media(scopes, |scope| json!([scope.default_category])),
        Field::text_list(
            "postImportTags",
            "Post-import tags",
            "Tags added to a torrent once Mediarr imported it. Mediarr leaves a torrent with all of them alone: it is not listed, imported again or removed.",
            &[],
        )
            .advanced()
            .per_media_same(scopes),
        Field::checkbox("tagQuality", "Tag with the quality", "Also tag torrents with the quality of the release.", false)
            .advanced(),
        Field::checkbox(
            "tagLanguages",
            "Tag with the languages",
            "Also tag torrents with the languages of the release.",
            false,
        )
        .advanced(),
        Field::checkbox("tagIndexer", "Tag with the indexer", "Also tag torrents with the indexer they came from.", false)
            .advanced(),
        Field::checkbox("addPaused", "Add paused", "Torrents are added without being started.", false),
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
    destination: PerMedia<String>,
    tags: PerMedia<Vec<String>>,
    post_import_tags: PerMedia<Vec<String>>,
    tag_quality: bool,
    tag_languages: bool,
    tag_indexer: bool,
    add_paused: bool,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    let api =
        format!("{}/api", base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base));
    Ok(Arc::new(Flood { context, settings, api, cookie: Mutex::new(None), seeds: SeedGoals::default() }))
}

struct Flood {
    context: Context,
    settings: Settings,
    api: String,
    cookie: Mutex<Option<String>>,
    seeds: SeedGoals,
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Torrent {
    #[serde(default)]
    bytes_done: i64,
    #[serde(default)]
    directory: String,
    #[serde(default)]
    eta: i64,
    #[serde(default)]
    message: Option<String>,
    #[serde(default)]
    name: String,
    #[serde(default)]
    ratio: f64,
    #[serde(default)]
    size_bytes: i64,
    #[serde(default)]
    status: Vec<String>,
    #[serde(default)]
    tags: Vec<String>,
    #[serde(default)]
    date_finished: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct TorrentList {
    #[serde(default)]
    torrents: BTreeMap<String, Torrent>,
}

#[derive(Debug, Deserialize)]
struct Content {
    path: String,
}

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ClientSettings {
    #[serde(default)]
    directory_default: String,
}

impl Flood {
    fn url(&self, path: &str) -> String {
        format!("{}{path}", self.api)
    }

    async fn authenticate(&self) -> Result<String> {
        let connection = &self.context.connection;
        let request = Request::post(&self.url("/auth/authenticate"))
            .map_err(request_error)?
            .json(&json!({ "username": self.settings.username, "password": self.settings.password }))
            .map_err(request_error)?;
        let response = connection.read_raw(request).await?;
        if matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(connection.refused("Flood did not accept the user name and password"));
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
        connection.check(response).await?;
        Ok(cookies.join("; "))
    }

    /// Sends a request, signing in first and once more when the session ran out. `change`
    /// names what it changes, or is none for a read.
    async fn send(&self, request: Request, change: Option<&str>) -> Result<Response> {
        let connection = &self.context.connection;
        if let Some(what) = change {
            connection.may_change(what)?;
        }
        let mut cookie = self.cookie.lock().await;
        if cookie.is_none() {
            *cookie = Some(self.authenticate().await?);
        }
        let go = |request: Request, cookie: String| async move {
            let request = if cookie.is_empty() {
                request
            } else {
                request.header("Cookie", &cookie).map_err(request_error)?
            };
            match change {
                Some(what) => connection.change_raw(what, request).await,
                None => connection.read_raw(request).await,
            }
        };
        let response = go(request.clone(), cookie.clone().unwrap_or_default()).await?;
        if matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            *cookie = Some(self.authenticate().await?);
            let response = go(request, cookie.clone().unwrap_or_default()).await?;
            if matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
                *cookie = None;
                return Err(connection.refused("Flood refused the session"));
            }
            return connection.check(response).await;
        }
        connection.check(response).await
    }

    async fn get<T: serde::de::DeserializeOwned>(&self, path: &str) -> Result<T> {
        let request = Request::get(&self.url(path)).map_err(request_error)?;
        let response = self.send(request, None).await?;
        self.context.connection.json(response).await
    }

    async fn send_json(&self, what: &str, method: Method, path: &str, body: &Value) -> Result<()> {
        let request = Request::new(method, &self.url(path))
            .map_err(request_error)?
            .json(body)
            .map_err(request_error)?;
        self.send(request, Some(what)).await.map(|_| ())
    }

    async fn torrents(&self) -> Result<BTreeMap<String, Torrent>> {
        Ok(self.get::<TorrentList>("/torrents").await?.torrents)
    }

    /// The scope whose tags the torrent carries all of, or the one that has none; with no tags
    /// set anywhere, every torrent is Mediarr's.
    fn scope_of(&self, tags: &[String]) -> Option<(String, Option<String>)> {
        let configured: Vec<(&String, &Vec<String>)> =
            self.settings.tags.iter().filter(|(_, wanted)| !wanted.is_empty()).collect();
        if configured.is_empty() {
            return Some((fields::OTHER.to_string(), tags.first().cloned()));
        }
        let found = configured
            .into_iter()
            .find(|(_, wanted)| wanted.iter().all(|w| tags.iter().any(|t| t == w)))
            .map(|(scope, wanted)| (scope.clone(), wanted.first().cloned()));
        // A scope without tags of its own adds its torrents with none, but for those that say
        // what the release is, which can be anything.
        let described = self.settings.tag_quality || self.settings.tag_languages || self.settings.tag_indexer;
        found.or_else(|| {
            let (scope, _) = self.settings.tags.iter().find(|(_, wanted)| wanted.is_empty())?;
            (tags.is_empty() || described).then(|| (scope.clone(), None))
        })
    }

    /// Whether a torrent carries all of its scope's post-import tags. Tags the scope's torrents
    /// are added with anyway do not tell an imported one from the others.
    fn is_done_with(&self, scope: &str, tags: &[String]) -> bool {
        let Some(after) = self.settings.post_import_tags.get(Some(scope)).filter(|t| !t.is_empty()) else {
            return false;
        };
        let own = self.settings.tags.get(Some(scope));
        after.iter().all(|t| tags.contains(t))
            && !after.iter().all(|t| own.is_some_and(|own| own.contains(t)))
    }

    fn tags_for(&self, request: &AddRequest<'_>) -> Vec<String> {
        let mut tags: Vec<String> = self.settings.tags.get(request.media_type).cloned().unwrap_or_default();
        let release = request.release;
        if self.settings.tag_quality
            && let Some(quality) = &release.quality
        {
            tags.push(quality.clone());
        }
        if self.settings.tag_languages {
            tags.extend(release.languages.iter().cloned());
        }
        if self.settings.tag_indexer
            && let Some(indexer) = &release.indexer
        {
            tags.push(indexer.clone());
        }
        let mut seen = Vec::new();
        tags.retain(|t| {
            !t.trim().is_empty() && !seen.contains(t) && {
                seen.push(t.clone());
                true
            }
        });
        tags
    }

    fn add_body(&self, key: &str, value: Value, request: &AddRequest<'_>) -> Value {
        let mut body = json!({ key: value, "tags": self.tags_for(request) });
        let destination = self.settings.destination.text(request.media_type).trim();
        if !destination.is_empty() {
            body["destination"] = json!(destination);
        }
        if !self.settings.add_paused {
            body["start"] = json!(true);
        }
        body
    }
}

#[async_trait::async_trait]
impl DownloadClient for Flood {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let hash = match &request.payload {
            Payload::Magnet { uri, hash } => {
                let body = self.add_body("urls", json!([uri]), request);
                self.send_json("adding a torrent", Method::POST, "/torrents/add-urls", &body).await?;
                hash.to_uppercase()
            }
            Payload::TorrentFile { bytes, hash, .. } => {
                let file = base64::engine::general_purpose::STANDARD.encode(bytes);
                let body = self.add_body("files", json!([file]), request);
                self.send_json("adding a torrent", Method::POST, "/torrents/add-files", &body).await?;
                hash.to_uppercase()
            }
            Payload::Nzb { .. } => {
                return Err(Error::Unsupported("Flood does not download from usenet".into()));
            }
        };
        self.seeds.remember(&hash, request.seed());
        Ok(hash)
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let mut out = Vec::new();
        for (hash, torrent) in self.torrents().await? {
            let Some((scope, category)) = self.scope_of(&torrent.tags) else { continue };
            if self.is_done_with(&scope, &torrent.tags) {
                continue;
            }
            let hash = hash.to_uppercase();
            let mut item = ClientItem::new(hash.clone(), torrent.name.clone(), ItemStatus::Queued);
            item.output_path = self.context.local_path(&self.settings.host, &torrent.directory);
            item.category = category;
            item.remaining_size = torrent.size_bytes - torrent.bytes_done;
            item.total_size = torrent.size_bytes;
            item.seed_ratio = Some(torrent.ratio);
            item.message = torrent.message.clone().filter(|m| !m.is_empty());
            if torrent.eta > 0 {
                item.remaining_time = Some(torrent.eta);
            }
            let has = |state: &str| torrent.status.iter().any(|s| s == state);
            if has("seeding") || has("complete") {
                item.status = ItemStatus::Completed;
            } else if has("stopped") {
                item.status = ItemStatus::Paused;
            } else if has("error") {
                item.status = ItemStatus::Warning;
            } else if has("downloading") {
                item.status = ItemStatus::Downloading;
            }
            if self.context.definition.remove_completed && item.status == ItemStatus::Completed {
                let finished = torrent
                    .date_finished
                    .filter(|t| *t > 0)
                    .and_then(|t| chrono::DateTime::<chrono::Utc>::from_timestamp(t, 0));
                let done = self.seeds.reached(&self.context, &hash, torrent.ratio, finished).await;
                item.can_be_removed = done;
                item.can_move_files = done;
            }
            out.push(item);
        }
        Ok(out)
    }

    async fn import_item(&self, item: &ClientItem, _previous: Option<&ClientItem>) -> Result<ClientItem> {
        let mut out = item.clone();
        let contents: Vec<Content> = self.get(&format!("/torrents/{}/contents", item.download_id)).await?;
        let Some(base) = item.output_path.clone() else { return Ok(out) };
        match contents.as_slice() {
            [] => {
                return Err(self.context.connection.error(format!("listed no contents for {}", item.title)));
            }
            [one] => out.output_path = Some(paths::join(&base, &one.path)),
            many => {
                let firsts: Vec<&str> = many
                    .iter()
                    .map(|c| c.path.split(['/', '\\']).find(|p| !p.is_empty()).unwrap_or(""))
                    .collect();
                if firsts.iter().all(|f| *f == firsts[0] && !f.is_empty()) {
                    out.output_path = Some(paths::join(&base, firsts[0]));
                }
            }
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        self.send_json(
            "removing a torrent",
            Method::POST,
            "/torrents/delete",
            &json!({ "hashes": [item.download_id], "deleteData": delete_data }),
        )
        .await
    }

    async fn status(&self) -> Result<ClientStatus> {
        let mut folders: Vec<String> = self
            .settings
            .destination
            .values()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect();
        if folders.len() < self.settings.destination.values().count() || folders.is_empty() {
            let client: ClientSettings = self.get("/client/settings").await?;
            if !client.directory_default.is_empty() {
                folders.push(client.directory_default);
            }
        }
        let mut folders: Vec<String> =
            folders.iter().map(|f| self.context.remap.to_local(&self.settings.host, f)).collect();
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
        let torrents = self.torrents().await?;
        let Some((hash, torrent)) = torrents.iter().find(|(h, _)| h.eq_ignore_ascii_case(&item.download_id))
        else {
            return Ok(());
        };
        let Some((scope, _)) = self.scope_of(&torrent.tags) else { return Ok(()) };
        let extra = self.settings.post_import_tags.get(Some(&scope)).cloned().unwrap_or_default();
        if extra.is_empty() {
            return Ok(());
        }
        let mut tags = torrent.tags.clone();
        for tag in extra {
            if !tags.contains(&tag) {
                tags.push(tag);
            }
        }
        self.send_json(
            "setting the post-import tags",
            Method::PATCH,
            "/torrents/tags",
            &json!({ "hashes": [hash], "tags": tags }),
        )
        .await
    }

    async fn test(&self) -> Vec<TestFailure> {
        let request = match Request::get(&self.url("/auth/verify")) {
            Ok(request) => request,
            Err(error) => return vec![TestFailure::error(Some("host"), error.to_string())],
        };
        match self.send(request, None).await {
            Ok(_) => {}
            Err(error @ Error::Authentication { .. }) => {
                return vec![TestFailure::error(Some("password"), error.to_string())];
            }
            Err(error) => return vec![TestFailure::error(Some("host"), error.to_string())],
        }
        match self.torrents().await {
            Ok(_) => Vec::new(),
            Err(error) => {
                vec![TestFailure::error(None, format!("The list of torrents could not be read: {error}"))]
            }
        }
    }
}
