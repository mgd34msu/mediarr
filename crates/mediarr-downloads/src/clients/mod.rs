//! Every download client Mediarr can use, behind one interface.
//!
//! A client kind ([`ClientKind`]) says what the client is called, which protocol it
//! downloads, which settings it has ([`crate::fields`]), what may be read from it in safe
//! mode, and how to make a working client ([`DownloadClient`]) from settings. Everything
//! else (choosing a client for a release, fetching the release, tracking what was grabbed,
//! importing, removing, health) is shared and lives outside this module.

use std::sync::Arc;

use mediarr_fs::Fs;
use mediarr_http::ReadAllowlist;
use serde_json::Value;

use crate::connection::Connection;
use crate::error::{Error, Result};
use crate::fields::{Field, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, Protocol, TestFailure};
use crate::paths::Remap;

pub mod aria2;
pub mod deluge;
pub mod download_station;
pub mod flood;
pub mod folder;
pub mod freebox;
pub mod hadouken;
pub mod local_files;
pub mod nzbget;
pub mod nzbvortex;
pub mod pneumatic;
pub mod qbittorrent;
pub mod rqbit;
pub mod rtorrent;
pub mod sabnzbd;
pub mod torrent_blackhole;
pub mod transmission;
pub mod usenet_blackhole;
pub mod utorrent;
pub mod vuze;
pub mod xmlrpc;

/// What the shared code knows of the client definition a working client was made from.
#[derive(Debug, Clone)]
pub struct Definition {
    pub id: i64,
    /// The name the user gave it.
    pub name: String,
    /// The kind's id.
    pub implementation: String,
    pub protocol: Protocol,
    /// Mediarr removes downloads from the client once they are imported.
    pub remove_completed: bool,
}

/// What a working client is made with.
#[derive(Debug, Clone)]
pub struct Context {
    pub definition: Definition,
    /// The way to the client over HTTP. Clients that are not reached over the network
    /// (blackholes) have one too and never use it.
    pub connection: Connection,
    /// The filesystem gate, for clients that hand releases over through folders.
    pub fs: Fs,
    /// The remote path mappings as they are now.
    pub remap: Remap,
    /// The media types, and other grabs, that per-media-type settings have values for.
    pub scopes: Vec<Scope>,
    /// The download handling settings as they are now: the history limit, the names of
    /// working folders.
    pub handling: crate::settings::DownloadHandling,
    /// The database, for what a client must look up in the grabs Mediarr recorded, such as
    /// the seed goals of a torrent added before a restart.
    pub db: mediarr_db::Db,
    /// The library's folders, which a client that deletes files itself must leave alone.
    pub root_folders: mediarr_core::root_folders::RootFolders,
}

impl Context {
    pub fn name(&self) -> &str {
        &self.definition.name
    }

    /// The path on this machine of a path on the client host `host`.
    pub fn local_path(&self, host: &str, remote: &str) -> Option<String> {
        let remote = remote.trim();
        if remote.is_empty() {
            return None;
        }
        Some(self.remap.to_local(host, remote))
    }
}

/// A download client, ready to be used.
#[async_trait::async_trait]
pub trait DownloadClient: Send + Sync + 'static {
    /// Adds a release. Gives back the client's id for the download, which is how it is found
    /// in the client's list afterwards.
    async fn add(&self, request: &AddRequest<'_>) -> Result<String>;

    /// Every download of Mediarr's in the client: those in its categories, or all of them
    /// for a client without categories.
    async fn items(&self) -> Result<Vec<ClientItem>>;

    /// [`Self::items`], and those of `sent` that are not filed where they were sent. `sent` are
    /// the ids of the downloads Mediarr waits for.
    async fn items_and(&self, _sent: &[String]) -> Result<Vec<ClientItem>> {
        self.items().await
    }

    /// The download as it is to be imported. Some clients only say where a finished download
    /// is when asked about it alone.
    async fn import_item(&self, item: &ClientItem, _previous: Option<&ClientItem>) -> Result<ClientItem> {
        Ok(item.clone())
    }

    /// Removes a download from the client, and its files when `delete_data` is true.
    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()>;

    /// What the client says about itself: where finished downloads go, whether it removes
    /// them by itself.
    async fn status(&self) -> Result<ClientStatus>;

    /// Tells the client the download was imported: moves it to the post-import category.
    async fn mark_imported(&self, _item: &ClientItem) -> Result<()> {
        Err(Error::Unsupported("this client has no post-import category".into()))
    }

    /// Checks the settings against the client: reaches it, signs in, looks for the category.
    /// Says nothing when all is well.
    async fn test(&self) -> Vec<TestFailure>;

    /// Torrent clients: fetch the torrent file even when a magnet link is known.
    fn prefers_torrent_file(&self) -> bool {
        false
    }

    /// The categories the client has, for clients that have them and can list them.
    async fn categories(&self) -> Result<Option<Vec<String>>> {
        Ok(None)
    }

    /// Whether everything the client lists is there for Mediarr, as in a folder it watches. Such
    /// downloads need no category to be looked at.
    fn is_ours_alone(&self) -> bool {
        false
    }

    /// The categories Mediarr's downloads are filed under in this client, by scope.
    fn configured_categories(&self) -> Vec<(String, String)> {
        Vec::new()
    }
}

/// One kind of download client.
#[derive(Clone, Copy)]
pub struct ClientKind {
    /// Stored with every client of this kind, for example `qbittorrent`.
    pub id: &'static str,
    /// What the client is called.
    pub name: &'static str,
    pub protocol: Protocol,
    /// A sentence on what it is.
    pub description: &'static str,
    /// The client's own site.
    pub info_url: &'static str,
    /// The settings, with a value per scope where a field has one.
    pub fields: fn(&[Scope]) -> Vec<Field>,
    /// The requests that only read, which are all that is sent to it in safe mode.
    pub allowlist: fn() -> ReadAllowlist,
    /// The address it is reached at, from complete settings; none for one that is not
    /// reached over the network.
    pub service_url: fn(&Value) -> Option<String>,
    /// The host remote path mappings are looked up by, from complete settings.
    pub host: fn(&Value) -> String,
    /// Makes a working client from complete, checked settings.
    pub build: fn(Context, &Value) -> Result<Arc<dyn DownloadClient>>,
}

impl std::fmt::Debug for ClientKind {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ClientKind").field("id", &self.id).finish_non_exhaustive()
    }
}

/// The address of a client from the usual settings: `useSsl`, `host`, `port`, `urlBase`.
pub fn usual_service_url(settings: &Value) -> Option<String> {
    let host = settings.get("host")?.as_str()?;
    let port = u16::try_from(settings.get("port")?.as_i64()?).ok()?;
    let ssl = settings.get("useSsl").and_then(Value::as_bool).unwrap_or(false);
    let base = settings.get("urlBase").and_then(Value::as_str).unwrap_or("");
    Some(crate::connection::base_url(ssl, host, port, base))
}

/// Not reached over the network.
pub fn no_service(_: &Value) -> Option<String> {
    None
}

/// Lets nothing through: for clients that are not reached over the network.
pub fn nothing_allowed(name: &'static str) -> ReadAllowlist {
    ReadAllowlist::builder(name).build()
}

/// The host from the usual `host` setting.
pub fn usual_host(settings: &Value) -> String {
    settings.get("host").and_then(Value::as_str).unwrap_or("").trim().to_string()
}

/// No host: the client is a folder on this machine.
pub fn no_host(_: &Value) -> String {
    String::new()
}

/// Every kind of download client, usenet clients first.
pub fn kinds() -> Vec<ClientKind> {
    vec![
        // Usenet
        sabnzbd::kind(),
        nzbget::kind(),
        nzbvortex::kind(),
        download_station::usenet_kind(),
        pneumatic::kind(),
        usenet_blackhole::kind(),
        // Torrents
        qbittorrent::kind(),
        transmission::kind(),
        deluge::kind(),
        rtorrent::kind(),
        utorrent::kind(),
        vuze::kind(),
        aria2::kind(),
        flood::kind(),
        hadouken::kind(),
        download_station::torrent_kind(),
        freebox::kind(),
        rqbit::kind(),
        torrent_blackhole::kind(),
    ]
}

/// The kind with `id`.
pub fn kind(id: &str) -> Option<ClientKind> {
    kinds().into_iter().find(|kind| kind.id == id)
}

/// Priorities as most torrent clients offer them: last or first in the queue.
pub const QUEUE_PRIORITIES: [(&str, &str); 2] = [("last", "Last"), ("first", "First")];

/// The value of a per-media-type priority for a request: recent or older.
pub fn priority_for<'a>(
    recent: &'a crate::fields::PerMedia<String>,
    older: &'a crate::fields::PerMedia<String>,
    request: &AddRequest<'_>,
) -> &'a str {
    if request.recent { recent.text(request.media_type) } else { older.text(request.media_type) }
}
