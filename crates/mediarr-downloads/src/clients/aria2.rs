//! Aria2, through its XML-RPC interface with the secret token.
//!
//! Behaviour follows upstream `Download/Clients/Aria2`: torrents and magnet links are added
//! with the directory of their media type, everything Aria2 downloads by torrent is listed
//! (Aria2 has no categories), metadata downloads of magnet links are left out, and Aria2
//! cannot delete files, so a download's files are deleted here when it is removed with them.

use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use mediarr_http::Request;
use serde::Deserialize;
use serde_json::Value;

use super::xmlrpc::{self, XmlValue};
use super::{ClientKind, Context, DownloadClient, local_files, usual_host};
use crate::connection::{base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

/// How many waiting and stopped downloads are read.
const LIST_LIMIT: i64 = 10 * 1024;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "aria2",
        name: "Aria2",
        protocol: Protocol::Torrent,
        description: "A command-line download utility that downloads torrents too, reached through its XML-RPC interface.",
        info_url: "https://aria2.github.io/",
        fields: settings_fields,
        allowlist,
        service_url,
        host: usual_host,
        build,
    }
}

/// The reads: the version, the settings and the three lists of downloads.
fn allowlist() -> mediarr_http::ReadAllowlist {
    mediarr_http::ReadAllowlist::builder("aria2")
        .post_xml_rpc(
            "xmlrpc",
            ".*",
            &[
                "aria2.getVersion",
                "aria2.getGlobalOption",
                "aria2.tellActive",
                "aria2.tellWaiting",
                "aria2.tellStopped",
            ],
            Vec::new(),
        )
        .build()
}

/// The address of Aria2's XML-RPC interface.
fn service_url(settings: &Value) -> Option<String> {
    let host = settings.get("host")?.as_str()?;
    let port = u16::try_from(settings.get("port")?.as_i64()?).ok()?;
    let ssl = settings.get("useSsl").and_then(Value::as_bool).unwrap_or(false);
    let path = settings.get("rpcPath").and_then(Value::as_str).unwrap_or("");
    Some(base_url(ssl, host, port, path))
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(6800),
        Field::text("rpcPath", "XML-RPC path", "The path of Aria2's XML-RPC interface.", "/rpc"),
        fields::use_ssl(),
        Field::password("secretToken", "Secret token", "The secret Aria2 was started with (--rpc-secret)."),
        fields::directory(
            scopes,
            "Where Aria2 puts the downloads, as a path on the machine Aria2 runs on. Left empty, Aria2's own default is used.",
        ),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    rpc_path: String,
    use_ssl: bool,
    secret_token: String,
    directory: PerMedia<String>,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    let url = base_url(settings.use_ssl, &settings.host, settings.port, &settings.rpc_path);
    Ok(Arc::new(Aria2 { context, settings, url }))
}

struct Aria2 {
    context: Context,
    settings: Settings,
    url: String,
}

/// One download, from `aria2.tellStatus` and the lists.
#[derive(Debug, Clone, Default)]
struct Status {
    gid: String,
    info_hash: Option<String>,
    name: String,
    status: String,
    total: i64,
    completed: i64,
    uploaded: i64,
    speed: i64,
    files: Vec<String>,
    /// The folder downloads are put in.
    dir: String,
    error: Option<String>,
}

impl Status {
    fn read(value: &XmlValue) -> Self {
        let text = |name: &str| value.member(name).map(XmlValue::text).unwrap_or_default();
        let number = |name: &str| value.member(name).and_then(XmlValue::as_i64).unwrap_or(0);
        Self {
            gid: text("gid"),
            info_hash: Some(text("infoHash")).filter(|h| !h.is_empty()),
            name: value
                .member("bittorrent")
                .and_then(|b| b.member("info"))
                .and_then(|i| i.member("name"))
                .map(XmlValue::text)
                .unwrap_or_default(),
            status: text("status"),
            total: number("totalLength"),
            completed: number("completedLength"),
            uploaded: number("uploadLength"),
            speed: number("downloadSpeed"),
            files: value
                .member("files")
                .and_then(XmlValue::as_array)
                .map(|files| {
                    files
                        .iter()
                        .filter_map(|f| f.member("path").map(XmlValue::text))
                        .filter(|p| !p.is_empty())
                        .collect()
                })
                .unwrap_or_default(),
            dir: text("dir"),
            error: Some(text("errorMessage")).filter(|m| !m.is_empty()),
        }
    }

    /// The download's file, or the folder all its files are in. None when that folder is the
    /// one all downloads are put in: others' files are in it too.
    fn output_path(&self) -> Option<String> {
        match self.files.as_slice() {
            [] => None,
            [one] => Some(one.clone()),
            many => {
                let mut common = paths::parent(&many[0])?;
                while !many.iter().all(|f| paths::contains(&common, f)) {
                    common = paths::parent(&common)?;
                }
                (!paths::contains(&common, &self.dir)).then_some(common)
            }
        }
    }
}

/// A version such as 1.36.0, compared part by part.
fn version_parts(text: &str) -> Vec<u32> {
    text.trim().split('.').map(|p| p.trim().parse().unwrap_or(0)).collect()
}

impl Aria2 {
    fn token(&self) -> XmlValue {
        XmlValue::str(format!("token:{}", self.settings.secret_token))
    }

    /// Calls `method` with the token first; `change` names what it changes, or is none.
    async fn call(&self, method: &str, params: Vec<XmlValue>, change: Option<&str>) -> Result<XmlValue> {
        let mut all = vec![self.token()];
        all.extend(params);
        let body = xmlrpc::call(method, &all);
        let request =
            Request::post(&self.url).map_err(request_error)?.body("text/xml", body).map_err(request_error)?;
        let connection = &self.context.connection;
        let response = match change {
            Some(what) => connection.change(what, request).await?,
            None => connection.read(request).await?,
        };
        let text = connection.text(response).await?;
        xmlrpc::result(connection.name(), &text)
    }

    async fn version(&self) -> Result<String> {
        let answer = self.call("aria2.getVersion", Vec::new(), None).await?;
        Ok(answer.member("version").map(XmlValue::text).unwrap_or_default())
    }

    async fn list(&self, method: &str, params: Vec<XmlValue>) -> Result<Vec<Status>> {
        let answer = self.call(method, params, None).await?;
        Ok(answer.as_array().map(|items| items.iter().map(Status::read).collect()).unwrap_or_default())
    }

    /// Every torrent Aria2 has, once. Aria2 keeps what became of earlier downloads beside the
    /// running ones, so a torrent that was added again is there more than once: the running one
    /// counts, else the one that ended last. One that was removed in Aria2 is gone.
    async fn downloads(&self) -> Result<Vec<Status>> {
        let mut all = self.list("aria2.tellActive", Vec::new()).await?;
        all.extend(self.list("aria2.tellWaiting", vec![XmlValue::Int(0), XmlValue::Int(LIST_LIMIT)]).await?);
        let stopped =
            self.list("aria2.tellStopped", vec![XmlValue::Int(0), XmlValue::Int(LIST_LIMIT)]).await?;
        // Aria2 lists the one that stopped first at the start.
        all.extend(stopped.into_iter().rev().filter(|d| d.status != "removed"));
        let mut known = HashSet::new();
        all.retain(|d| d.info_hash.as_ref().is_none_or(|hash| known.insert(hash.to_lowercase())));
        Ok(all)
    }

    fn options(&self, request: &AddRequest<'_>) -> XmlValue {
        let directory = self.settings.directory.text(request.media_type).trim().to_string();
        if directory.is_empty() {
            XmlValue::Struct(Vec::new())
        } else {
            XmlValue::string_struct(&[("dir", &directory)])
        }
    }

    async fn wait_for(&self, gid: &str, hash: &str) -> bool {
        for _ in 0..10 {
            if let Ok(answer) = self.call("aria2.tellStatus", vec![XmlValue::str(gid)], None).await
                && Status::read(&answer).info_hash.is_some_and(|h| h.eq_ignore_ascii_case(hash))
            {
                return true;
            }
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
        false
    }
}

#[async_trait::async_trait]
impl DownloadClient for Aria2 {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let options = self.options(request);
        let (answer, hash) = match &request.payload {
            Payload::Magnet { uri, hash } => (
                self.call("aria2.addUri", vec![XmlValue::strings(&[uri]), options], Some("adding a torrent"))
                    .await?,
                hash.clone(),
            ),
            Payload::TorrentFile { bytes, hash, .. } => (
                // The list of addresses has to be there, empty, for the options to be read.
                self.call(
                    "aria2.addTorrent",
                    vec![XmlValue::Base64(bytes.to_vec()), XmlValue::Array(Vec::new()), options],
                    Some("adding a torrent"),
                )
                .await?,
                hash.clone(),
            ),
            Payload::Nzb { .. } => return Err(Error::Unsupported("Aria2 is used for torrents only".into())),
        };
        let gid = answer.text();
        if gid.is_empty() {
            return Err(self.context.connection.error(format!("gave no id for {}", request.release.title)));
        }
        if !self.wait_for(&gid, &hash).await {
            tracing::warn!(client = %self.context.name(), %hash, "Aria2 did not show the torrent within 5 seconds; the download may stay stuck");
        }
        Ok(hash.to_uppercase())
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let mut out = Vec::new();
        for download in self.downloads().await? {
            let Some(hash) = download.info_hash.clone() else { continue };
            // The download of a magnet link's metadata.
            if download.files.first().is_some_and(|f| f.contains("[METADATA]")) {
                continue;
            }
            let status = match download.status.as_str() {
                "active" if download.total > 0 && download.completed == download.total => {
                    ItemStatus::Completed
                }
                "active" => ItemStatus::Downloading,
                "waiting" => ItemStatus::Queued,
                "paused" => ItemStatus::Paused,
                "complete" => ItemStatus::Completed,
                _ => ItemStatus::Failed,
            };
            let title = if download.name.is_empty() {
                download
                    .output_path()
                    .map(|p| paths::file_name(&p).to_string())
                    .unwrap_or_else(|| hash.clone())
            } else {
                download.name.clone()
            };
            let mut item = ClientItem::new(hash.to_uppercase(), title, status);
            item.message = download.error.clone();
            item.output_path =
                download.output_path().and_then(|p| self.context.local_path(&self.settings.host, &p));
            item.total_size = download.total;
            item.remaining_size = download.total - download.completed;
            item.remaining_time =
                (download.speed > 0).then(|| (download.total - download.completed).max(0) / download.speed);
            item.seed_ratio =
                Some(if download.total > 0 { download.uploaded as f64 / download.total as f64 } else { 0.0 });
            item.can_be_removed = self.context.definition.remove_completed && download.status == "complete";
            item.can_move_files = false;
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        self.context.connection.may_change("removing a torrent")?;
        let hash = item.download_id.to_lowercase();
        let Some(found) = self
            .downloads()
            .await?
            .into_iter()
            .find(|d| d.info_hash.as_deref().is_some_and(|h| h.to_lowercase() == hash))
        else {
            tracing::warn!(client = %self.context.name(), %hash, "Aria2 has no download with this info hash to remove");
            return Ok(());
        };
        // Asked first: without the answer nothing is removed, and it can be tried again.
        let shared = if delete_data { self.status().await?.output_root_folders } else { Vec::new() };
        if matches!(found.status.as_str(), "complete" | "error" | "removed") {
            let answer = self
                .call(
                    "aria2.removeDownloadResult",
                    vec![XmlValue::str(found.gid.clone())],
                    Some("removing a torrent"),
                )
                .await?;
            if answer.text() != "OK" {
                return Err(self.context.connection.error(format!("did not remove {}", item.title)));
            }
        } else {
            let answer = self
                .call("aria2.forceRemove", vec![XmlValue::str(found.gid.clone())], Some("removing a torrent"))
                .await?;
            if answer.text() != found.gid {
                return Err(self.context.connection.error(format!("did not remove {}", item.title)));
            }
        }
        if delete_data {
            local_files::delete_output(&self.context, item, &shared).await?;
        }
        Ok(())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let globals = self.call("aria2.getGlobalOption", Vec::new(), None).await?;
        let mut folders: Vec<String> = self
            .settings
            .directory
            .values()
            .map(|d| d.trim().to_string())
            .filter(|d| !d.is_empty())
            .collect();
        if let Some(dir) = globals.member("dir").map(XmlValue::text).filter(|d| !d.is_empty()) {
            folders.push(dir);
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

    async fn test(&self) -> Vec<TestFailure> {
        match self.version().await {
            Ok(version) if version_parts(&version) < vec![1, 34, 0] => {
                vec![TestFailure::error(
                    None,
                    format!("Aria2 1.34.0 or later is needed; this one is {version}"),
                )]
            }
            Ok(_) => Vec::new(),
            Err(error) => {
                let field = if error.to_string().contains("Unauthorized") { "secretToken" } else { "host" };
                vec![
                    TestFailure::error(Some(field), format!("Mediarr could not connect to Aria2: {error}"))
                        .detail("Check the host, port, XML-RPC path and secret token."),
                ]
            }
        }
    }
}
