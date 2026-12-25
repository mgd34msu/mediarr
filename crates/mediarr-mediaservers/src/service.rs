//! The media servers the user set up: storing them, asking them what they have, keeping a
//! copy of that for availability and watch status, and asking them to look at a folder after
//! an import.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::Arc;

use chrono::{DateTime, Utc};
use mediarr_core::events::{Action, EventBus};
use mediarr_core::settings::{Section, SettingsStore};
use mediarr_core::tokens::TokenCipher;
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
};
use mediarr_http::HttpClient;

use crate::client::UserWatch;
use crate::client::{Http, ServerApi, SyncedItem, base_url, is_mbid};
use crate::entity::{account, item, library, server, watch};
use crate::error::{Error, Result};
use crate::jellyfin::Jellyfin;
use crate::model::{
    MediaServerAccount, MediaServerInput, MediaServerKind, MediaServerLibrary, MediaServerLibraryKind,
    MediaServerPresence, MediaServerScanResult, MediaServerSyncResult, MediaServerTest, MediaServerView,
    SeasonPresence,
};
use crate::plex::Plex;
use crate::plex_tv::PlexTv;

/// Rows inserted in one statement.
const CHUNK: usize = 300;

/// How far before the last sync a read of what is new looks: the server's clock need not agree
/// with this one, and it may still have been busy adding.
const OVERLAP_MINUTES: i64 = 10;

/// The identity of this installation towards Plex, Jellyfin and Emby.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MediaServerClient {
    /// The client identifier (Plex) and device id (Jellyfin, Emby) this installation uses.
    pub client_id: String,
}

impl Section for MediaServerClient {
    const KEY: &'static str = "mediaServerClient";

    fn validate(&self) -> std::result::Result<(), String> {
        if self.client_id.trim().is_empty() || self.client_id.len() > 100 {
            return Err("the client identifier is 1 to 100 characters".into());
        }
        Ok(())
    }
}

/// The ids a title is known by, for finding it on the servers.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleIds {
    pub tmdb: Option<String>,
    pub tvdb: Option<String>,
    pub imdb: Option<String>,
    pub musicbrainz: Option<String>,
}

/// A Plex server as other programs reach it.
#[derive(Clone)]
pub struct PlexTarget {
    pub name: String,
    pub url: String,
    pub token: String,
    /// The folders of its film libraries.
    pub movie_paths: Vec<String>,
    /// The folders of its series libraries.
    pub series_paths: Vec<String>,
}

impl std::fmt::Debug for PlexTarget {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("PlexTarget")
            .field("name", &self.name)
            .field("url", &self.url)
            .field("movie_paths", &self.movie_paths)
            .field("series_paths", &self.series_paths)
            .finish_non_exhaustive()
    }
}

/// What one account of a media server watched of a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountWatch {
    pub server_id: i64,
    pub server_name: String,
    pub account_id: String,
    pub account_name: String,
    pub plays: i32,
    /// For a series: the different episodes watched.
    pub watched_children: i32,
    /// The whole film, or every episode of the series, was watched.
    pub complete: bool,
    pub last_played_at: Option<DateTime<Utc>>,
}

/// What the accounts of the media servers watched of a title.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TitleWatches {
    /// The servers that have the title.
    pub on_servers: Vec<String>,
    /// What was watched on at least one of them was read, so `accounts` says something.
    pub watch_known: bool,
    /// The servers set to sync watch status whose accounts or history could not be read yet.
    /// The title may have been played there, so not being in `accounts` does not mean that
    /// nobody did.
    pub unread: Vec<String>,
    pub accounts: Vec<AccountWatch>,
    /// When the servers themselves last saw it played. This knows of what was started and not
    /// finished, which the accounts' history may not.
    pub last_played_at: Option<DateTime<Utc>>,
}

/// What the accounts of the media servers watched of the films, or of the series, as it was
/// when [`MediaServers::watch_history`] read it.
#[derive(Debug, Default)]
pub struct WatchHistory {
    /// As [`TitleWatches::unread`], for every title.
    unread: Vec<String>,
    /// The enabled servers.
    servers: HashMap<i64, ServerHistory>,
    items: Vec<item::Model>,
    /// Where in `items` an id is, by the kind of id and the id.
    by_id: HashMap<(usize, String), Vec<usize>>,
}

#[derive(Debug, Default)]
struct ServerHistory {
    name: String,
    /// It is set to sync watch status, and what was watched on it was read. Only then is
    /// there anything below.
    read: bool,
    accounts: Vec<account::Model>,
    /// By the server's id of the film or series, then by account.
    watches: HashMap<String, HashMap<String, watch::Model>>,
    /// The episodes of each series its seasons add up to.
    episodes: HashMap<String, i32>,
}

impl WatchHistory {
    /// What every account of the servers that have the title watched of it. Only servers set
    /// to sync watch status count; the rest are left out.
    pub fn of(&self, ids: &TitleIds) -> TitleWatches {
        // Such a server is named whether or not it is known to have the title: a server that
        // could not be read has titles nobody knows of.
        let mut out = TitleWatches { unread: self.unread.clone(), ..TitleWatches::default() };
        let found: BTreeSet<usize> = [&ids.tmdb, &ids.tvdb, &ids.imdb, &ids.musicbrainz]
            .into_iter()
            .enumerate()
            .filter_map(|(scheme, id)| self.by_id.get(&(scheme, id.clone()?)))
            .flatten()
            .copied()
            .collect();
        for entry in found.into_iter().filter_map(|at| self.items.get(at)) {
            let Some(server) = self.servers.get(&entry.server_id) else { continue };
            out.on_servers.push(server.name.clone());
            if !server.read {
                continue;
            }
            // A server that names nobody who could have watched has not said that nobody did.
            if server.accounts.is_empty() {
                out.unread.push(server.name.clone());
                continue;
            }
            out.watch_known = true;
            out.last_played_at = out.last_played_at.max(entry.last_played_at);
            let watches = server.watches.get(&entry.external_id);
            let episodes = server.episodes.get(&entry.external_id).copied().unwrap_or(0);
            for account in &server.accounts {
                let seen = watches.and_then(|w| w.get(&account.external_id));
                let plays = seen.map(|w| w.plays).unwrap_or(0);
                let children = seen.map(|w| w.watched_children).unwrap_or(0);
                let complete = if entry.kind == "show" {
                    let total = if episodes > 0 { episodes } else { entry.child_count };
                    total > 0 && children >= total
                } else {
                    plays > 0
                };
                out.accounts.push(AccountWatch {
                    server_id: entry.server_id,
                    server_name: server.name.clone(),
                    account_id: account.external_id.clone(),
                    account_name: account.name.clone(),
                    plays,
                    watched_children: children,
                    complete,
                    last_played_at: seen.and_then(|w| w.last_played_at),
                });
            }
        }
        out
    }
}

/// What the service is built from.
#[derive(Debug, Clone)]
pub struct Parts {
    pub db: Db,
    pub http: HttpClient,
    pub events: EventBus,
    pub settings: SettingsStore,
    /// Seals the tokens before they are stored and opens them when they are read.
    pub tokens: TokenCipher,
}

#[derive(Debug)]
struct Inner {
    db: Db,
    http: HttpClient,
    events: EventBus,
    settings: SettingsStore,
    tokens: TokenCipher,
    /// Held while a sync runs: one at a time.
    syncing: tokio::sync::Mutex<()>,
    /// When each server was last read whole without a problem, as far as this run of Mediarr
    /// knows.
    read_whole: std::sync::Mutex<HashMap<i64, DateTime<Utc>>>,
}

#[derive(Debug, Clone)]
pub struct MediaServers {
    inner: Arc<Inner>,
}

fn kind_of(row: &server::Model) -> Result<MediaServerKind> {
    MediaServerKind::parse(&row.kind)
        .ok_or_else(|| Error::Internal(format!("media server {} has the unknown kind {}", row.id, row.kind)))
}

fn library_view(row: library::Model) -> MediaServerLibrary {
    MediaServerLibrary {
        id: row.id,
        server_id: row.server_id,
        key: row.key,
        name: row.name,
        kind: MediaServerLibraryKind::parse(&row.kind),
        enabled: row.enabled,
        locations: serde_json::from_value(row.locations).unwrap_or_default(),
        item_count: row.item_count,
        last_scan_at: row.last_scan_at,
    }
}

fn view(row: server::Model, libraries: Vec<MediaServerLibrary>) -> Result<MediaServerView> {
    Ok(MediaServerView {
        id: row.id,
        kind: kind_of(&row)?,
        name: row.name,
        host: row.host,
        port: u16::try_from(row.port).unwrap_or(0),
        use_ssl: row.use_ssl,
        url_base: row.url_base,
        external_url: row.external_url,
        enabled: row.enabled,
        sync_watch_status: row.sync_watch_status,
        scan_on_import: row.scan_on_import,
        has_token: !row.token.is_empty(),
        server_id: row.server_id,
        server_name: row.server_name,
        version: row.version,
        last_sync_at: row.last_sync_at,
        last_error: row.last_error,
        libraries,
    })
}

/// Whether two settings of a server lead to the same server.
fn same_place(a: &server::Model, b: &server::Model) -> bool {
    a.kind == b.kind
        && a.host == b.host
        && a.port == b.port
        && a.use_ssl == b.use_ssl
        && a.url_base == b.url_base
}

/// A provider's id as the item table takes it. What is longer than the column is no id, and
/// cut short it would be another title's.
fn external(id: &Option<String>) -> Option<String> {
    id.as_ref().filter(|id| id.chars().count() <= 40).cloned()
}

/// Text of a server as a column of `length` characters takes it.
fn cut(text: &str, length: usize) -> String {
    text.chars().take(length).collect()
}

/// Whether `path` lies in the folder `location`, comparing as the server would.
fn inside(path: &str, location: &str) -> bool {
    let normal = |p: &str| p.replace('\\', "/").trim_end_matches('/').to_string();
    let (path, location) = (normal(path), normal(location));
    !location.is_empty() && (path == location || path.starts_with(&format!("{location}/")))
}

fn checked(input: &MediaServerInput) -> Result<()> {
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 200 {
        return Err(Error::invalid("a media server needs a name of at most 200 characters"));
    }
    let host = input.host.trim();
    if host.is_empty() || host.len() > 255 || host.contains(['/', ' ', '@', '?', '#']) {
        return Err(Error::invalid("the host is a name or an address, without a scheme or a path"));
    }
    if input.port == 0 {
        return Err(Error::invalid("the port is 1 to 65535"));
    }
    if input.url_base.len() > 200 {
        return Err(Error::invalid("the URL base is at most 200 characters"));
    }
    if let Some(url) = input.external_url.as_deref().filter(|u| !u.trim().is_empty()) {
        let parsed = url::Url::parse(url.trim()).map_err(|_| {
            Error::invalid(format!("{url} is not an address: give one like https://plex.example.org"))
        })?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(Error::invalid("the external address starts with http:// or https://"));
        }
    }
    Ok(())
}

impl MediaServers {
    pub fn new(parts: Parts) -> Self {
        Self {
            inner: Arc::new(Inner {
                db: parts.db,
                http: parts.http,
                events: parts.events,
                settings: parts.settings,
                tokens: parts.tokens,
                syncing: tokio::sync::Mutex::new(()),
                read_whole: std::sync::Mutex::default(),
            }),
        }
    }

    /// Makes sure this installation has a client identifier, made once and kept.
    pub async fn ensure_client_id(&self) -> Result<()> {
        if !self.inner.settings.get::<MediaServerClient>().client_id.is_empty() {
            return Ok(());
        }
        let mut bytes = [0u8; 16];
        getrandom::fill(&mut bytes)
            .map_err(|e| Error::Internal(format!("no randomness from the system: {e}")))?;
        let id: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        self.inner.settings.set(&MediaServerClient { client_id: format!("mediarr-{id}") }).await?;
        Ok(())
    }

    pub fn client_id(&self) -> String {
        let id = self.inner.settings.get::<MediaServerClient>().client_id;
        if id.is_empty() { "mediarr".into() } else { id }
    }

    pub fn safe_mode(&self) -> bool {
        self.inner.http.policy().safe_mode()
    }

    /// The plex.tv services.
    pub fn plex_tv(&self) -> Result<PlexTv> {
        PlexTv::new(&self.inner.http, &self.client_id())
    }

    fn http_for(&self, row: &server::Model, kind: MediaServerKind) -> Result<Http> {
        let base = base_url(row.use_ssl, &row.host, u16::try_from(row.port).unwrap_or(0), &row.url_base);
        let allow = match kind {
            MediaServerKind::Plex => mediarr_http::allowlist::services::plex(),
            MediaServerKind::Jellyfin | MediaServerKind::Emby => {
                mediarr_http::allowlist::services::jellyfin()
            }
        };
        Http::open(&row.name, &format!("media server {}", kind.as_str()), &base, allow, &self.inner.http)
    }

    /// A Jellyfin or Emby server as a client, for signing users in at it.
    pub fn jellyfin_of(&self, row: &server::Model) -> Result<Jellyfin> {
        let kind = kind_of(row)?;
        if kind == MediaServerKind::Plex {
            return Err(Error::invalid(format!("{} is a Plex server", row.name)));
        }
        Ok(Jellyfin {
            http: self.http_for(row, kind)?,
            token: row.token.clone(),
            emby: kind == MediaServerKind::Emby,
            device_id: self.client_id(),
            admin_user_id: row.admin_user_id.clone(),
        })
    }

    /// The token of a server, for what cannot be done without it.
    fn token(row: &server::Model) -> Result<&str> {
        if row.token.is_empty() {
            return Err(Error::invalid(format!(
                "the stored token of {} cannot be read; enter it again",
                row.name
            )));
        }
        Ok(&row.token)
    }

    /// The way to ask a server something.
    fn api(&self, row: &server::Model) -> Result<Box<dyn ServerApi>> {
        Self::token(row)?;
        self.api_of(row)
    }

    /// As [`Self::api`], also for a server whose token is not known: it can tell where its own
    /// pages are, but answers no question.
    fn api_of(&self, row: &server::Model) -> Result<Box<dyn ServerApi>> {
        let kind = kind_of(row)?;
        Ok(match kind {
            MediaServerKind::Plex => {
                Box::new(Plex { http: self.http_for(row, kind)?, token: row.token.clone() })
            }
            _ => Box::new(self.jellyfin_of(row)?),
        })
    }

    /// A stored row with its token decrypted. The token is only ever written back sealed:
    /// a row turned into an active model leaves the stored token as it is unless it is set.
    ///
    /// A token that cannot be opened is left empty, and the row says so as its error. Only what
    /// needs the token fails then: the servers can still be listed, changed and deleted, and
    /// the sign-in page still says which of them people can sign in with.
    async fn opened(&self, mut row: server::Model) -> server::Model {
        match self.inner.tokens.open(&row.token).await {
            Ok(token) => row.token = token,
            Err(error) => {
                row.token.clear();
                row.last_error = Some(match error {
                    // Backups do not hold the key, so a restored database can come without it.
                    mediarr_core::Error::Invalid(_) => {
                        "the stored token cannot be read; enter it again".to_string()
                    }
                    other => format!("the stored token cannot be read: {other}"),
                });
            }
        }
        row
    }

    async fn row(&self, id: i64) -> Result<server::Model> {
        let row = server::Entity::find_by_id(id)
            .one(self.inner.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("media server {id}")))?;
        Ok(self.opened(row).await)
    }

    /// The stored server rows, enabled or not, with their tokens decrypted.
    pub async fn rows(&self) -> Result<Vec<server::Model>> {
        let rows = server::Entity::find().order_by_asc(server::Column::Id).all(self.inner.db.conn()).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.opened(row).await);
        }
        Ok(out)
    }

    /// The first enabled server of a kind, for signing in with its accounts, with its token
    /// decrypted.
    pub async fn first_of_kind(&self, kind: MediaServerKind) -> Result<Option<server::Model>> {
        let row = server::Entity::find()
            .filter(server::Column::Kind.eq(kind.as_str()))
            .filter(server::Column::Enabled.eq(true))
            .order_by_asc(server::Column::Id)
            .one(self.inner.db.conn())
            .await?;
        match row {
            Some(row) => Ok(Some(self.opened(row).await)),
            None => Ok(None),
        }
    }

    /// Encrypts the tokens of the servers that were stored before tokens were encrypted, in
    /// one write. Says how many were.
    pub async fn seal_stored_tokens(&self) -> Result<usize> {
        let rows = server::Entity::find().all(self.inner.db.conn()).await?;
        let mut sealed: Vec<(i64, String)> = Vec::new();
        for row in rows.into_iter().filter(|r| !r.token.is_empty() && !TokenCipher::is_sealed(&r.token)) {
            sealed.push((row.id, self.inner.tokens.seal(&row.token).await?));
        }
        if sealed.is_empty() {
            return Ok(0);
        }
        let count = sealed.len();
        self.inner
            .db
            .write(|txn| {
                let sealed = sealed.clone();
                async move {
                    for (id, token) in sealed {
                        server::Entity::update_many()
                            .col_expr(server::Column::Token, Expr::value(token))
                            .filter(server::Column::Id.eq(id))
                            .exec(&*txn)
                            .await?;
                    }
                    Ok::<_, Error>(())
                }
            })
            .await?;
        Ok(count)
    }

    async fn libraries_of(&self, server_id: i64) -> Result<Vec<MediaServerLibrary>> {
        Ok(library::Entity::find()
            .filter(library::Column::ServerId.eq(server_id))
            .order_by_asc(library::Column::Name)
            .all(self.inner.db.conn())
            .await?
            .into_iter()
            .map(library_view)
            .collect())
    }

    pub async fn list(&self) -> Result<Vec<MediaServerView>> {
        let mut out = Vec::new();
        for row in self.rows().await? {
            let libraries = self.libraries_of(row.id).await?;
            out.push(view(row, libraries)?);
        }
        Ok(out)
    }

    pub async fn get(&self, id: i64) -> Result<MediaServerView> {
        let row = self.row(id).await?;
        let libraries = self.libraries_of(id).await?;
        view(row, libraries)
    }

    fn announce(&self, view: &MediaServerView, action: Action) {
        self.inner.events.publish("mediaServer", action, Some(view.id), view);
    }

    /// The server as `input` describes it, for trying it before it is saved.
    fn draft(
        &self,
        input: &MediaServerInput,
        token: String,
        existing: Option<&server::Model>,
    ) -> server::Model {
        let now = mediarr_db::now();
        server::Model {
            id: existing.map(|e| e.id).unwrap_or(0),
            name: input.name.trim().to_string(),
            kind: input.kind.as_str().into(),
            host: input.host.trim().to_string(),
            port: i32::from(input.port),
            use_ssl: input.use_ssl,
            url_base: input.url_base.trim().to_string(),
            token,
            external_url: input
                .external_url
                .as_deref()
                .map(str::trim)
                .filter(|u| !u.is_empty())
                .map(str::to_string),
            enabled: input.enabled,
            sync_watch_status: input.sync_watch_status,
            scan_on_import: input.scan_on_import,
            server_id: existing.and_then(|e| e.server_id.clone()),
            server_name: existing.and_then(|e| e.server_name.clone()),
            version: existing.and_then(|e| e.version.clone()),
            admin_user_id: existing.and_then(|e| e.admin_user_id.clone()),
            last_sync_at: existing.and_then(|e| e.last_sync_at),
            watch_synced_at: existing.and_then(|e| e.watch_synced_at),
            last_error: existing.and_then(|e| e.last_error.clone()),
            created_at: existing.map(|e| e.created_at).unwrap_or(now),
            updated_at: now,
        }
    }

    async fn name_taken(&self, name: &str, except: Option<i64>) -> Result<bool> {
        let key = name.trim().to_lowercase();
        Ok(self.rows().await?.iter().any(|row| row.name.to_lowercase() == key && Some(row.id) != except))
    }

    pub async fn create(&self, input: MediaServerInput) -> Result<MediaServerView> {
        self.inner.events.allow_change()?;
        checked(&input)?;
        let token = input.token.clone().filter(|t| !t.trim().is_empty()).ok_or_else(|| {
            Error::invalid(match input.kind {
                MediaServerKind::Plex => "a Plex server needs its token",
                _ => "the server needs an API key, made in its dashboard under API keys",
            })
        })?;
        if self.name_taken(&input.name, None).await? {
            return Err(Error::Conflict(format!("a media server is already called {}", input.name.trim())));
        }
        let draft = self.draft(&input, token.trim().to_string(), None);
        let sealed = self.inner.tokens.seal(&draft.token).await?;
        let active = server::ActiveModel {
            name: Set(draft.name.clone()),
            kind: Set(draft.kind.clone()),
            host: Set(draft.host.clone()),
            port: Set(draft.port),
            use_ssl: Set(draft.use_ssl),
            url_base: Set(draft.url_base.clone()),
            token: Set(sealed),
            external_url: Set(draft.external_url.clone()),
            enabled: Set(draft.enabled),
            sync_watch_status: Set(draft.sync_watch_status),
            scan_on_import: Set(draft.scan_on_import),
            server_id: Set(None),
            server_name: Set(None),
            version: Set(None),
            admin_user_id: Set(None),
            last_sync_at: Set(None),
            watch_synced_at: Set(None),
            last_error: Set(None),
            created_at: Set(draft.created_at),
            updated_at: Set(draft.updated_at),
            ..Default::default()
        };
        let row = active.insert(self.inner.db.conn()).await?;
        // What the server says about itself and its libraries is worth having at once; a
        // server that cannot be reached now is still saved, and says so.
        if let Err(error) = self.refresh_libraries(row.id).await {
            self.note_error(row.id, Some(error.to_string())).await?;
        }
        let saved = self.get(row.id).await?;
        self.announce(&saved, Action::Created);
        Ok(saved)
    }

    pub async fn update(&self, id: i64, input: MediaServerInput) -> Result<MediaServerView> {
        self.inner.events.allow_change()?;
        checked(&input)?;
        let existing = self.row(id).await?;
        if self.name_taken(&input.name, Some(id)).await? {
            return Err(Error::Conflict(format!("a media server is already called {}", input.name.trim())));
        }
        let token = input
            .token
            .clone()
            .filter(|t| !t.trim().is_empty())
            .map(|t| t.trim().to_string())
            .unwrap_or_else(|| existing.token.clone());
        let draft = self.draft(&input, token, Some(&existing));
        let elsewhere = !same_place(&existing, &draft);
        let watched = |server: &server::Model| server.enabled && server.sync_watch_status;
        let watched_again = watched(&draft) && !watched(&existing);
        let moved = elsewhere || existing.token != draft.token;
        let mut active: server::ActiveModel = existing.into();
        active.name = Set(draft.name);
        active.kind = Set(draft.kind);
        active.host = Set(draft.host);
        active.port = Set(draft.port);
        active.use_ssl = Set(draft.use_ssl);
        active.url_base = Set(draft.url_base);
        // Without a new token, one that could not be read stays stored as it is: it is good
        // again when its key comes back.
        if !draft.token.is_empty() {
            active.token = Set(self.inner.tokens.seal(&draft.token).await?);
        }
        active.external_url = Set(draft.external_url);
        active.enabled = Set(draft.enabled);
        active.sync_watch_status = Set(draft.sync_watch_status);
        active.scan_on_import = Set(draft.scan_on_import);
        if moved {
            active.admin_user_id = Set(None);
        }
        // The history of another server says nothing about this one, and one that is no longer
        // read misses what is played from now on.
        if elsewhere || !input.sync_watch_status || !input.enabled {
            active.watch_synced_at = Set(None);
        }
        // Nothing was read at the new address, so the next sync reads all of it. It does so too
        // when watch status counts again: what was started and not finished stands with the
        // items, and a read of what is new leaves out those that are there already.
        if elsewhere || watched_again {
            active.last_sync_at = Set(None);
        }
        active.updated_at = Set(mediarr_db::now());
        active.update(self.inner.db.conn()).await?;
        if moved && let Err(error) = self.refresh_libraries(id).await {
            self.note_error(id, Some(error.to_string())).await?;
        }
        let saved = self.get(id).await?;
        self.announce(&saved, Action::Updated);
        Ok(saved)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.inner.events.allow_change()?;
        self.row(id).await?;
        self.inner
            .db
            .write(|txn| async move {
                item::Entity::delete_many().filter(item::Column::ServerId.eq(id)).exec(&*txn).await?;
                watch::Entity::delete_many().filter(watch::Column::ServerId.eq(id)).exec(&*txn).await?;
                account::Entity::delete_many().filter(account::Column::ServerId.eq(id)).exec(&*txn).await?;
                library::Entity::delete_many().filter(library::Column::ServerId.eq(id)).exec(&*txn).await?;
                server::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.inner.events.deleted("mediaServer", id);
        Ok(())
    }

    async fn note_error(&self, id: i64, error: Option<String>) -> Result<()> {
        let Some(row) = server::Entity::find_by_id(id).one(self.inner.db.conn()).await? else {
            return Ok(());
        };
        let mut active: server::ActiveModel = row.into();
        active.last_error = Set(error);
        active.update(self.inner.db.conn()).await?;
        Ok(())
    }

    /// Tries a server as `input` describes it, before it is saved. For a server that is saved,
    /// a token left out is the saved one.
    pub async fn test_input(
        &self,
        input: &MediaServerInput,
        existing: Option<i64>,
    ) -> Result<MediaServerTest> {
        checked(input)?;
        let saved = match existing {
            Some(id) => Some(self.row(id).await?),
            None => None,
        };
        let token = input
            .token
            .clone()
            .filter(|t| !t.trim().is_empty())
            .or_else(|| saved.as_ref().map(|s| s.token.clone()))
            .ok_or_else(|| Error::invalid("give the token or API key to try the server with"))?;
        let draft = self.draft(input, token.trim().to_string(), saved.as_ref());
        Ok(self.test_row(&draft).await)
    }

    pub async fn test(&self, id: i64) -> Result<MediaServerTest> {
        let row = self.row(id).await?;
        Ok(self.test_row(&row).await)
    }

    async fn test_row(&self, row: &server::Model) -> MediaServerTest {
        let api = match self.api(row) {
            Ok(api) => api,
            Err(error) => {
                return MediaServerTest {
                    ok: false,
                    message: error.to_string(),
                    identity: None,
                    libraries: Vec::new(),
                };
            }
        };
        let identity = match api.identity().await {
            Ok(identity) => identity,
            Err(error) => {
                return MediaServerTest {
                    ok: false,
                    message: error.to_string(),
                    identity: None,
                    libraries: Vec::new(),
                };
            }
        };
        match api.libraries().await {
            Ok(libraries) => MediaServerTest {
                ok: true,
                message: format!(
                    "{} answered{}; it has {} {}",
                    identity.server_name.clone().unwrap_or_else(|| row.name.clone()),
                    identity.version.as_ref().map(|v| format!(" (version {v})")).unwrap_or_default(),
                    libraries.len(),
                    if libraries.len() == 1 { "library" } else { "libraries" }
                ),
                identity: Some(identity),
                libraries,
            },
            Err(error) => MediaServerTest {
                ok: false,
                message: format!("the server answered, but its libraries could not be read: {error}"),
                identity: Some(identity),
                libraries: Vec::new(),
            },
        }
    }

    /// Asks the server what it is and which libraries it has, and keeps that. New libraries
    /// of films, series and music start enabled; libraries that are gone are forgotten.
    pub async fn refresh_libraries(&self, id: i64) -> Result<MediaServerView> {
        let row = self.row(id).await?;
        self.read_libraries(&row, true).await?;
        let saved = self.get(id).await?;
        self.announce(&saved, Action::Updated);
        Ok(saved)
    }

    /// Reads which libraries a server has. Only when somebody `asked` for it does an answer
    /// without any library forget those that are known, and with them which are to be synced:
    /// a server that is starting, or a token that sees nothing, can answer like that too.
    async fn read_libraries(&self, row: &server::Model, asked: bool) -> Result<()> {
        let id = row.id;
        let api = self.api(row)?;
        let identity = api.identity().await?;
        let found = api.libraries().await?;
        let admin = match kind_of(row)? {
            MediaServerKind::Plex => None,
            _ => Some(self.jellyfin_of(row)?.admin_user_id().await?),
        };
        let (found, identity, admin) = (&found, &identity, &admin);
        self.inner
            .db
            .write(|txn| async move {
                let stored = server::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("media server {id}")))?;
                if stored.updated_at != row.updated_at {
                    return Err(Error::Conflict("its settings were changed while it was read".into()));
                }
                let known =
                    library::Entity::find().filter(library::Column::ServerId.eq(id)).all(&*txn).await?;
                if found.is_empty() && !known.is_empty() && !asked {
                    return Err(Error::server(
                        &row.name,
                        "the server lists no libraries any more; if that is right, have them read again",
                    ));
                }
                for gone in known.iter().filter(|k| found.iter().all(|f| f.key != k.key)) {
                    item::Entity::delete_many()
                        .filter(item::Column::ServerId.eq(id))
                        .filter(item::Column::LibraryKey.eq(gone.key.clone()))
                        .exec(&*txn)
                        .await?;
                    library::Entity::delete_by_id(gone.id).exec(&*txn).await?;
                }
                // A key that does not fit is no key a server gives.
                for library in found.iter().filter(|f| f.key.chars().count() <= 200) {
                    let locations = serde_json::to_value(&library.locations).unwrap_or_default();
                    match known.iter().find(|k| k.key == library.key) {
                        Some(row) => {
                            // One of a type that could not be synced could not be turned on
                            // either, so nobody chose that it is off.
                            let became_usable =
                                row.kind == "other" && library.kind == MediaServerLibraryKind::Mixed;
                            let mut active: library::ActiveModel = row.clone().into();
                            if became_usable {
                                active.enabled = Set(true);
                            }
                            active.name = Set(cut(&library.name, 300));
                            active.kind = Set(library.kind.as_str().into());
                            active.locations = Set(locations);
                            active.update(&*txn).await?;
                        }
                        None => {
                            library::ActiveModel {
                                server_id: Set(id),
                                key: Set(library.key.clone()),
                                name: Set(cut(&library.name, 300)),
                                kind: Set(library.kind.as_str().into()),
                                enabled: Set(library.kind != MediaServerLibraryKind::Other),
                                locations: Set(locations),
                                item_count: Set(0),
                                last_scan_at: Set(None),
                                ..Default::default()
                            }
                            .insert(&*txn)
                            .await?;
                        }
                    }
                }
                let mut active: server::ActiveModel = stored.into();
                active.server_id = Set(identity.server_id.as_deref().map(|id| cut(id, 200)));
                active.server_name = Set(identity.server_name.as_deref().map(|name| cut(name, 200)));
                active.version = Set(identity.version.as_deref().map(|version| cut(version, 100)));
                if let Some(admin) = admin {
                    active.admin_user_id = Set(Some(cut(admin, 100)));
                }
                active.last_error = Set(None);
                active.update(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Turns syncing (and scanning) of one library on or off.
    pub async fn set_library_enabled(
        &self,
        id: i64,
        library_id: i64,
        enabled: bool,
    ) -> Result<MediaServerView> {
        self.inner.events.allow_change()?;
        // In one write, so that a sync storing this library's items comes wholly before it,
        // and they are removed, or wholly after it, and finds the library off.
        self.inner
            .db
            .write(|txn| async move {
                let library = library::Entity::find_by_id(library_id)
                    .one(&*txn)
                    .await?
                    .filter(|l| l.server_id == id)
                    .ok_or_else(|| Error::not_found(format!("library {library_id} of media server {id}")))?;
                if !enabled {
                    item::Entity::delete_many()
                        .filter(item::Column::ServerId.eq(id))
                        .filter(item::Column::LibraryKey.eq(library.key.clone()))
                        .exec(&*txn)
                        .await?;
                }
                let mut active: library::ActiveModel = library.into();
                active.enabled = Set(enabled);
                if !enabled {
                    active.last_scan_at = Set(None);
                    active.item_count = Set(0);
                }
                active.update(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        let saved = self.get(id).await?;
        self.announce(&saved, Action::Updated);
        Ok(saved)
    }

    /// Reads what the enabled libraries of every enabled server have. With `recent`, only
    /// what was added since the last sync is read and added to what is known; otherwise
    /// everything is read and replaces what was known.
    pub async fn sync(&self, recent: bool, only: Option<i64>) -> Result<MediaServerSyncResult> {
        let _one_at_a_time = self.inner.syncing.lock().await;
        self.sync_alone(recent, only).await
    }

    /// [`Self::sync`], for who holds `syncing`.
    async fn sync_alone(&self, recent: bool, only: Option<i64>) -> Result<MediaServerSyncResult> {
        let mut result = MediaServerSyncResult::default();
        for listed in self.rows().await? {
            if only.is_some_and(|only| only != listed.id) {
                continue;
            }
            // Reading the servers before it can take long: what it is set to counts now.
            let row = match self.row(listed.id).await {
                Ok(row) if row.enabled => row,
                Ok(_) | Err(Error::NotFound(_)) => continue,
                Err(error) => return Err(error),
            };
            result.servers += 1;
            // What is added while the server is read is new to the next sync.
            let started = mediarr_db::now();
            let (synced, error) = match self.sync_server(&row, recent, &mut result).await {
                Ok(unread) => (Some(started), unread),
                Err(error) => (None, Some(error.to_string())),
            };
            match &error {
                Some(error) => result.failures.push(format!("{}: {error}", row.name)),
                None if recent => {}
                None => {
                    self.read_whole().insert(row.id, started);
                }
            }
            self.note_synced(&row, synced, error).await?;
        }
        // Who hears of it looks at every request that waits.
        if result.servers > 0 {
            self.inner.events.publish("mediaServerItem", Action::Sync, None, &result);
        }
        Ok(result)
    }

    fn read_whole(&self) -> std::sync::MutexGuard<'_, HashMap<i64, DateTime<Utc>>> {
        self.inner.read_whole.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Reads whole each enabled server set to sync watch status that was not since `since`, so
    /// that everything played there until then is known. All of it has to be read: a film
    /// that was started and not finished shows, on Plex, only with the film itself. Says what
    /// could not be read.
    pub async fn read_watched_since(&self, since: DateTime<Utc>) -> Result<Vec<String>> {
        let _one_at_a_time = self.inner.syncing.lock().await;
        let mut failures = Vec::new();
        for row in self.rows().await?.into_iter().filter(|row| row.enabled && row.sync_watch_status) {
            // One that was turned on since the server was read has not been read at all.
            let unread = library::Entity::find()
                .filter(library::Column::ServerId.eq(row.id))
                .filter(library::Column::Enabled.eq(true))
                .filter(library::Column::LastScanAt.is_null())
                .count(self.inner.db.conn())
                .await?;
            let known = |at: Option<DateTime<Utc>>| at.is_some_and(|at| at >= since);
            let whole = self.read_whole().get(&row.id).copied();
            if unread > 0 || !known(whole) || !known(row.watch_synced_at) {
                failures.extend(self.sync_alone(false, Some(row.id)).await?.failures);
            }
        }
        Ok(failures)
    }

    /// Keeps how reading the server went: since when what it has is known, if its libraries
    /// were read, and what went wrong. Nothing is kept when its settings were changed
    /// meanwhile, for it was the server of the old settings that was read.
    async fn note_synced(
        &self,
        read: &server::Model,
        synced: Option<DateTime<Utc>>,
        error: Option<String>,
    ) -> Result<()> {
        let row = server::Entity::find_by_id(read.id).one(self.inner.db.conn()).await?;
        let Some(row) = row.filter(|row| row.updated_at == read.updated_at) else { return Ok(()) };
        let mut active: server::ActiveModel = row.into();
        if synced.is_some() {
            active.last_sync_at = Set(synced);
        }
        active.last_error = Set(error);
        let saved = active.update(self.inner.db.conn()).await?;
        if let Ok(view) = self.get(saved.id).await {
            self.announce(&view, Action::Updated);
        }
        Ok(())
    }

    /// Reads one server. Says why, when its libraries were read but not what was watched.
    async fn sync_server(
        &self,
        row: &server::Model,
        recent: bool,
        result: &mut MediaServerSyncResult,
    ) -> Result<Option<String>> {
        let api = self.api(row)?;
        let since =
            row.last_sync_at.filter(|_| recent).map(|last| last - chrono::Duration::minutes(OVERLAP_MINUTES));
        // A server that did not answer when it was saved, or that came from another program,
        // has no libraries here yet.
        if since.is_none() || self.libraries_of(row.id).await?.is_empty() {
            self.read_libraries(row, false).await?;
        }
        let libraries = library::Entity::find()
            .filter(library::Column::ServerId.eq(row.id))
            .filter(library::Column::Enabled.eq(true))
            .all(self.inner.db.conn())
            .await?;
        for library in libraries {
            let kind = MediaServerLibraryKind::parse(&library.kind);
            // Of a library that was never read, everything is new.
            let since = since.filter(|_| library.last_scan_at.is_some());
            let mut items = api.items(&library.key, kind, since).await?;
            if !row.sync_watch_status {
                for found in &mut items {
                    found.play_count = 0;
                    found.viewed_child_count = 0;
                    found.last_played_at = None;
                }
            }
            result.libraries += 1;
            result.items += items.len() as u64;
            self.store_items(row, &library, &items, since.is_none()).await?;
        }
        // Who watched what is read whole, so only with a full read; but as long as it is not
        // known, or the last sync had a problem, with every read.
        let due = since.is_none() || row.watch_synced_at.is_none() || row.last_error.is_some();
        if !row.sync_watch_status || !due {
            return Ok(None);
        }
        let read = match api.watches().await {
            Ok((accounts, watches)) => self.store_watches(row, &accounts, &watches).await,
            Err(error) => Err(error),
        };
        Ok(read.err().map(|error| format!("what its users watched could not be read: {error}")))
    }

    /// Keeps what each account of a server watched, replacing what was known.
    async fn store_watches(
        &self,
        read: &server::Model,
        accounts: &[MediaServerAccount],
        watches: &[UserWatch],
    ) -> Result<()> {
        let now = mediarr_db::now();
        let server_id = read.id;
        self.inner
            .db
            .write(|txn| async move {
                // Settings changed meanwhile may be those of another server, or turn this off.
                let row = server::Entity::find_by_id(server_id).one(&*txn).await?;
                let Some(row) = row.filter(|row| row.updated_at == read.updated_at) else {
                    return Ok(());
                };
                let mut active: server::ActiveModel = row.into();
                active.watch_synced_at = Set(Some(now));
                active.update(&*txn).await?;
                account::Entity::delete_many()
                    .filter(account::Column::ServerId.eq(server_id))
                    .exec(&*txn)
                    .await?;
                watch::Entity::delete_many()
                    .filter(watch::Column::ServerId.eq(server_id))
                    .exec(&*txn)
                    .await?;
                for chunk in accounts.chunks(CHUNK) {
                    let rows = chunk.iter().map(|found| account::ActiveModel {
                        server_id: Set(server_id),
                        external_id: Set(found.external_id.chars().take(200).collect()),
                        name: Set(found.name.chars().take(300).collect()),
                        synced_at: Set(now),
                        ..Default::default()
                    });
                    account::Entity::insert_many(rows).exec(&*txn).await?;
                }
                for chunk in watches.chunks(CHUNK) {
                    let rows = chunk.iter().map(|found| watch::ActiveModel {
                        server_id: Set(server_id),
                        account_id: Set(found.account_id.chars().take(200).collect()),
                        item_external_id: Set(found.item_external_id.chars().take(200).collect()),
                        plays: Set(found.plays),
                        watched_children: Set(found.watched_children),
                        last_played_at: Set(found.last_played_at),
                        ..Default::default()
                    });
                    watch::Entity::insert_many(rows).exec(&*txn).await?;
                }
                Ok::<_, Error>(())
            })
            .await
    }

    /// The film or series on each enabled server, as last synced.
    async fn items_of(
        &self,
        ids: &TitleIds,
        kind: MediaServerLibraryKind,
    ) -> Result<Vec<(server::Model, item::Model)>> {
        let top = match kind {
            MediaServerLibraryKind::Movie => "movie",
            MediaServerLibraryKind::Show => "show",
            MediaServerLibraryKind::Artist => "artist",
            MediaServerLibraryKind::Mixed | MediaServerLibraryKind::Other => return Ok(Vec::new()),
        };
        let mut condition = mediarr_db::sea_orm::Condition::any();
        let mut any = false;
        for (column, value) in [
            (item::Column::TmdbId, &ids.tmdb),
            (item::Column::TvdbId, &ids.tvdb),
            (item::Column::ImdbId, &ids.imdb),
            (item::Column::MusicbrainzId, &ids.musicbrainz),
        ] {
            if let Some(value) = value {
                condition = condition.add(column.eq(value.clone()));
                any = true;
            }
        }
        if !any {
            return Ok(Vec::new());
        }
        let found = item::Entity::find()
            .filter(item::Column::Kind.eq(top))
            .filter(condition)
            .all(self.inner.db.conn())
            .await?;
        let servers: BTreeMap<i64, server::Model> =
            self.rows().await?.into_iter().map(|row| (row.id, row)).collect();
        Ok(found
            .into_iter()
            .filter_map(|entry| {
                let row = servers.get(&entry.server_id).filter(|row| row.enabled)?;
                Some((row.clone(), entry))
            })
            .collect())
    }

    /// The enabled servers set to sync watch status whose history was never read, or not since
    /// their settings were changed.
    pub async fn unread_histories(&self) -> Result<Vec<String>> {
        Ok(server::Entity::find()
            .filter(server::Column::Enabled.eq(true))
            .filter(server::Column::SyncWatchStatus.eq(true))
            .filter(server::Column::WatchSyncedAt.is_null())
            .order_by_asc(server::Column::Id)
            .all(self.inner.db.conn())
            .await?
            .into_iter()
            .map(|row| row.name)
            .collect())
    }

    /// The enabled servers set to sync watch status whose history was not read since `before`,
    /// or never, each with when it was last read. What people played there since is not known.
    pub async fn stale_histories(
        &self,
        before: DateTime<Utc>,
    ) -> Result<Vec<(String, Option<DateTime<Utc>>)>> {
        Ok(server::Entity::find()
            .filter(server::Column::Enabled.eq(true))
            .filter(server::Column::SyncWatchStatus.eq(true))
            .order_by_asc(server::Column::Id)
            .all(self.inner.db.conn())
            .await?
            .into_iter()
            .filter(|row| row.watch_synced_at.is_none_or(|read| read < before))
            .map(|row| (row.name, row.watch_synced_at))
            .collect())
    }

    /// What the accounts of the servers watched of films, or of series: for asking it about
    /// each of many titles.
    pub async fn watch_history(&self, kind: MediaServerLibraryKind) -> Result<WatchHistory> {
        let db = self.inner.db.conn();
        let mut history = WatchHistory { unread: self.unread_histories().await?, ..WatchHistory::default() };
        let top = match kind {
            MediaServerLibraryKind::Movie => "movie",
            MediaServerLibraryKind::Show => "show",
            MediaServerLibraryKind::Artist => "artist",
            MediaServerLibraryKind::Mixed | MediaServerLibraryKind::Other => return Ok(history),
        };
        let rows = server::Entity::find().filter(server::Column::Enabled.eq(true)).all(db).await?;
        for row in rows {
            let read = row.sync_watch_status && row.watch_synced_at.is_some();
            let mut server = ServerHistory { name: row.name, read, ..ServerHistory::default() };
            if read {
                server.accounts =
                    account::Entity::find().filter(account::Column::ServerId.eq(row.id)).all(db).await?;
                for watch in watch::Entity::find().filter(watch::Column::ServerId.eq(row.id)).all(db).await? {
                    let of_item = server.watches.entry(watch.item_external_id.clone()).or_default();
                    of_item.insert(watch.account_id.clone(), watch);
                }
                // Episodes of a series: Plex counts them in `leafCount`, Jellyfin with seasons.
                if kind == MediaServerLibraryKind::Show {
                    let seasons = item::Entity::find()
                        .filter(item::Column::ServerId.eq(row.id))
                        .filter(item::Column::Kind.eq("season"))
                        .all(db)
                        .await?;
                    for season in seasons {
                        let Some(show) = season.parent_external_id else { continue };
                        *server.episodes.entry(show).or_default() += season.child_count;
                    }
                }
            }
            history.servers.insert(row.id, server);
        }
        history.items = item::Entity::find().filter(item::Column::Kind.eq(top)).all(db).await?;
        for (at, entry) in history.items.iter().enumerate() {
            let ids = [&entry.tmdb_id, &entry.tvdb_id, &entry.imdb_id, &entry.musicbrainz_id];
            for (scheme, id) in ids.into_iter().enumerate() {
                if let Some(id) = id {
                    history.by_id.entry((scheme, id.clone())).or_default().push(at);
                }
            }
        }
        Ok(history)
    }

    /// Takes the title out of the collections of every enabled server that has it. Says, per
    /// server, the collections it was taken out of; a server that refused is named with why.
    pub async fn remove_from_collections(
        &self,
        ids: &TitleIds,
        kind: MediaServerLibraryKind,
    ) -> Result<Vec<String>> {
        let mut out = Vec::new();
        let mut failures = Vec::new();
        for (row, entry) in self.items_of(ids, kind).await? {
            let api = self.api(&row)?;
            match api.remove_from_collections(&entry.library_key, &entry.external_id).await {
                Ok(names) => out.extend(names.into_iter().map(|name| format!("{}: {name}", row.name))),
                Err(error) => failures.push(format!("{}: {error}", row.name)),
            }
        }
        if !failures.is_empty() {
            return Err(Error::Internal(failures.join("; ")));
        }
        Ok(out)
    }

    /// Keeps what a library has. A full read replaces what was known of the library; a read
    /// of what is new adds to it, replacing the items it read again. Nothing is kept when the
    /// server was removed or moved, or the library turned off or forgotten, while it was read.
    async fn store_items(
        &self,
        read: &server::Model,
        library: &library::Model,
        items: &[SyncedItem],
        replace: bool,
    ) -> Result<()> {
        let now = mediarr_db::now();
        let server_id = read.id;
        let key = library.key.clone();
        let (key, items) = (&key, items);
        self.inner
            .db
            .write(|txn| async move {
                let server = server::Entity::find_by_id(server_id).one(&*txn).await?;
                if !server.is_some_and(|server| same_place(&server, read)) {
                    return Ok(());
                }
                let library = library::Entity::find()
                    .filter(library::Column::ServerId.eq(server_id))
                    .filter(library::Column::Key.eq(key.clone()))
                    .one(&*txn)
                    .await?;
                // What is new adds to what is known, and that is gone when the library was
                // turned off meanwhile, even if it is on again.
                let Some(library) = library.filter(|l| l.enabled && (replace || l.last_scan_at.is_some()))
                else {
                    return Ok(());
                };
                let of_library = item::Entity::delete_many()
                    .filter(item::Column::ServerId.eq(server_id))
                    .filter(item::Column::LibraryKey.eq(key.clone()));
                if replace {
                    of_library.exec(&*txn).await?;
                } else {
                    // A statement takes only so many values.
                    let ids: Vec<String> = items.iter().map(|i| i.external_id.clone()).collect();
                    for chunk in ids.chunks(CHUNK) {
                        let again = item::Column::ExternalId.is_in(chunk.to_vec());
                        of_library.clone().filter(again).exec(&*txn).await?;
                    }
                }
                // A server's id of an item is short; one that is not cannot be stored, and an
                // id cut short would name nothing.
                let fitting: Vec<&SyncedItem> =
                    items.iter().filter(|i| i.external_id.chars().count() <= 200).collect();
                for chunk in fitting.chunks(CHUNK) {
                    let rows = chunk.iter().map(|found| item::ActiveModel {
                        server_id: Set(server_id),
                        library_key: Set(key.clone()),
                        external_id: Set(found.external_id.clone()),
                        parent_external_id: Set(found
                            .parent_external_id
                            .clone()
                            .filter(|id| id.chars().count() <= 200)),
                        kind: Set(found.kind.into()),
                        title: Set(cut(&found.title, 500)),
                        year: Set(found.year),
                        tmdb_id: Set(external(&found.tmdb_id)),
                        tvdb_id: Set(external(&found.tvdb_id)),
                        imdb_id: Set(external(&found.imdb_id)),
                        musicbrainz_id: Set(found.musicbrainz_id.clone().filter(|id| is_mbid(id))),
                        season_number: Set(found.season_number),
                        child_count: Set(found.child_count),
                        viewed_child_count: Set(found.viewed_child_count),
                        is_4k: Set(found.is_4k),
                        has_standard: Set(found.has_standard),
                        standard_count: Set(found.standard_count),
                        four_k_count: Set(found.four_k_count),
                        play_count: Set(found.play_count),
                        last_played_at: Set(found.last_played_at),
                        added_at: Set(found.added_at),
                        synced_at: Set(now),
                        ..Default::default()
                    });
                    item::Entity::insert_many(rows).exec(&*txn).await?;
                }
                let count = item::Entity::find()
                    .filter(item::Column::ServerId.eq(server_id))
                    .filter(item::Column::LibraryKey.eq(key.clone()))
                    .filter(item::Column::ParentExternalId.is_null())
                    .count(&*txn)
                    .await?;
                let mut active: library::ActiveModel = library.into();
                active.item_count = Set(count as i64);
                active.last_scan_at = Set(Some(now));
                active.update(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Asks every server that scans after imports and has one of these folders in a library it
    /// syncs to look at that folder, and at nothing else: for small changes, of which there
    /// can be hundreds in a row, such as a new subtitle. Servers set not to scan after
    /// imports, those that have none of the folders, and every server in safe mode are passed
    /// over and named in the result with why.
    pub async fn scan_paths(&self, paths: &[String]) -> MediaServerScanResult {
        self.scan_folders(paths, |_| false).await
    }

    /// [`Self::scan_paths`] for folders that were just imported into. A server that has a
    /// folder in none of its libraries, which is how it is where it sees the files under
    /// another path (another machine, a container), is asked to look through its libraries
    /// of `kind`, or through all of them when that is not known.
    pub async fn scan_paths_for(
        &self,
        paths: &[String],
        kind: Option<MediaServerLibraryKind>,
    ) -> MediaServerScanResult {
        self.scan_folders(paths, |holds| {
            let both = holds == MediaServerLibraryKind::Mixed;
            holds != MediaServerLibraryKind::Other
                && kind.is_none_or(|kind| kind == holds || (both && kind != MediaServerLibraryKind::Artist))
        })
        .await
    }

    /// Asks for the folders by path, and for folders that no library has, for the whole of
    /// those libraries whose kind `instead` accepts.
    async fn scan_folders(
        &self,
        paths: &[String],
        instead: impl Fn(MediaServerLibraryKind) -> bool + Send,
    ) -> MediaServerScanResult {
        let mut result = MediaServerScanResult::default();
        let rows = match self.rows().await {
            Ok(rows) => rows,
            Err(error) => {
                result.skipped.push(format!("the media servers could not be read: {error}"));
                return result;
            }
        };
        for row in rows.into_iter().filter(|r| r.enabled) {
            if !row.scan_on_import {
                result.skipped.push(format!("{}: scanning after imports is off", row.name));
                continue;
            }
            if self.safe_mode() {
                tracing::warn!(target: "mediarr::safe_mode", server = %row.name, "media server scan refused");
                result.skipped.push(format!("{}: safe mode is on", row.name));
                continue;
            }
            let libraries = match library::Entity::find()
                .filter(library::Column::ServerId.eq(row.id))
                .all(self.inner.db.conn())
                .await
            {
                Ok(libraries) => libraries,
                Err(error) => {
                    result.skipped.push(format!("{}: {error}", row.name));
                    continue;
                }
            };
            let api = match self.api(&row) {
                Ok(api) => api,
                Err(error) => {
                    result.skipped.push(format!("{}: {error}", row.name));
                    continue;
                }
            };
            let mut asked = false;
            let mut nowhere: Vec<&str> = paths.iter().map(String::as_str).collect();
            for library in &libraries {
                let locations: Vec<String> =
                    serde_json::from_value(library.locations.clone()).unwrap_or_default();
                let holds = |path: &str| locations.iter().any(|location| inside(path, location));
                nowhere.retain(|path| !holds(path));
                for path in paths.iter().filter(|path| holds(path)) {
                    // Its folders are known, so no other library has what was put there.
                    if !library.enabled {
                        result
                            .skipped
                            .push(format!("{} ({}): the library is turned off", row.name, library.name));
                        break;
                    }
                    match api.scan(&library.key, Some(path)).await {
                        Ok(()) => asked = true,
                        Err(error) => {
                            result.skipped.push(format!("{} ({}): {error}", row.name, library.name))
                        }
                    }
                }
            }
            if !nowhere.is_empty() {
                let mut whole: Vec<&library::Model> = libraries
                    .iter()
                    .filter(|l| l.enabled && instead(MediaServerLibraryKind::parse(&l.kind)))
                    .collect();
                // Jellyfin and Emby look through everything at once.
                if row.kind != MediaServerKind::Plex.as_str() {
                    whole.truncate(1);
                }
                if whole.is_empty() {
                    let folders = nowhere.join(", ");
                    result.skipped.push(format!("{}: none of its libraries has {folders}", row.name));
                } else {
                    tracing::info!(server = %row.name, folders = ?nowhere, "no library has the imported folders under this path; asking for whole libraries");
                }
                for library in whole {
                    match api.scan(&library.key, None).await {
                        Ok(()) => asked = true,
                        Err(error) => {
                            result.skipped.push(format!("{} ({}): {error}", row.name, library.name))
                        }
                    }
                }
            }
            if asked {
                result.scanned.push(row.name.clone());
            }
        }
        result
    }

    /// Makes a film, or an episode (`season`, `number`) of a series, count as just added on
    /// every enabled Plex server that has the title, so that it shows among what was added
    /// recently (Bazarr's `set_movie_added` and `set_episode_added`). Servers in safe mode,
    /// and those that do not have the title or refuse, are named in the result with why.
    pub async fn mark_added(
        &self,
        ids: &TitleIds,
        kind: MediaServerLibraryKind,
        episode: Option<(i32, i32)>,
    ) -> MediaServerScanResult {
        let mut result = MediaServerScanResult::default();
        let found = match self.items_of(ids, kind).await {
            Ok(found) => found,
            Err(error) => {
                result.skipped.push(format!("the media servers could not be read: {error}"));
                return result;
            }
        };
        let now = mediarr_db::now();
        for (row, entry) in found {
            if kind_of(&row).ok() != Some(MediaServerKind::Plex) {
                continue;
            }
            if self.safe_mode() {
                tracing::warn!(target: "mediarr::safe_mode", server = %row.name, "changing when an item was added refused");
                result.skipped.push(format!("{}: safe mode is on", row.name));
                continue;
            }
            let outcome = match self.api(&row) {
                Ok(api) => api.mark_added(&entry.library_key, &entry.external_id, episode, now).await,
                Err(error) => Err(error),
            };
            match outcome {
                Ok(()) => result.scanned.push(row.name.clone()),
                Err(error) => result.skipped.push(format!("{}: {error}", row.name)),
            }
        }
        result
    }

    /// The Plex account of the first enabled Plex server: its name, and the webhooks the
    /// account has (a Plex Pass feature).
    pub async fn plex_webhooks(&self) -> Result<(String, Vec<String>)> {
        let row = self
            .first_of_kind(MediaServerKind::Plex)
            .await?
            .ok_or_else(|| Error::invalid("no Plex server is set up under Media servers"))?;
        let hooks = self.plex_tv()?.webhooks(Self::token(&row)?).await?;
        Ok((row.name, hooks))
    }

    /// The first enabled Plex server as other programs reach it: its name, address and token,
    /// and the folders of the libraries it syncs. For writing their settings, such as an
    /// autopulse configuration.
    pub async fn plex_target(&self) -> Result<PlexTarget> {
        let row = self
            .first_of_kind(MediaServerKind::Plex)
            .await?
            .ok_or_else(|| Error::invalid("no Plex server is set up under Media servers"))?;
        Self::token(&row)?;
        let libraries = library::Entity::find()
            .filter(library::Column::ServerId.eq(row.id))
            .filter(library::Column::Enabled.eq(true))
            .all(self.inner.db.conn())
            .await?;
        let mut movie_paths = Vec::new();
        let mut series_paths = Vec::new();
        for library in libraries {
            let locations: Vec<String> =
                serde_json::from_value(library.locations.clone()).unwrap_or_default();
            match library.kind.as_str() {
                "movie" => movie_paths.extend(locations),
                "show" => series_paths.extend(locations),
                _ => {}
            }
        }
        Ok(PlexTarget {
            url: crate::client::base_url(
                row.use_ssl,
                &row.host,
                u16::try_from(row.port).unwrap_or(0),
                &row.url_base,
            ),
            name: row.name,
            token: row.token,
            movie_paths,
            series_paths,
        })
    }

    /// Makes `urls` the webhooks of the Plex account of the first enabled Plex server.
    pub async fn set_plex_webhooks(&self, urls: &[String]) -> Result<(String, Vec<String>)> {
        let row = self
            .first_of_kind(MediaServerKind::Plex)
            .await?
            .ok_or_else(|| Error::invalid("no Plex server is set up under Media servers"))?;
        if self.safe_mode() {
            tracing::warn!(target: "mediarr::safe_mode", server = %row.name, "changing the Plex webhooks refused");
            return Err(Error::SafeMode("changing the webhooks of the Plex account".into()));
        }
        let hooks = self.plex_tv()?.set_webhooks(Self::token(&row)?, urls).await?;
        Ok((row.name, hooks))
    }

    /// Asks one server to scan one of its libraries in full.
    pub async fn scan_library(&self, id: i64, library_id: i64) -> Result<()> {
        let row = self.row(id).await?;
        let library = library::Entity::find_by_id(library_id)
            .one(self.inner.db.conn())
            .await?
            .filter(|l| l.server_id == id)
            .ok_or_else(|| Error::not_found(format!("library {library_id} of media server {id}")))?;
        self.api(&row)?.scan(&library.key, None).await
    }

    /// The accounts of a server, for importing users: Jellyfin's and Emby's own users, or the
    /// Plex owner's friends and home users at plex.tv.
    pub async fn accounts(&self, id: i64) -> Result<Vec<MediaServerAccount>> {
        let row = self.row(id).await?;
        match kind_of(&row)? {
            MediaServerKind::Plex => self.plex_tv()?.friends(Self::token(&row)?).await,
            _ => self.api(&row)?.accounts().await,
        }
    }

    /// The token of a server, for those parts that act with the server's own account (the
    /// Plex owner's watchlist and friends).
    pub async fn token_of(&self, id: i64) -> Result<String> {
        Ok(Self::token(&self.row(id).await?)?.to_string())
    }

    /// Where each enabled server has the title: what it has of it and how much was watched.
    pub async fn presence(
        &self,
        ids: &TitleIds,
        kind: MediaServerLibraryKind,
    ) -> Result<Vec<MediaServerPresence>> {
        let top = match kind {
            MediaServerLibraryKind::Movie => "movie",
            MediaServerLibraryKind::Show => "show",
            MediaServerLibraryKind::Artist => "artist",
            MediaServerLibraryKind::Mixed | MediaServerLibraryKind::Other => return Ok(Vec::new()),
        };
        let mut condition = mediarr_db::sea_orm::Condition::any();
        let mut any = false;
        for (column, value) in [
            (item::Column::TmdbId, &ids.tmdb),
            (item::Column::TvdbId, &ids.tvdb),
            (item::Column::ImdbId, &ids.imdb),
            (item::Column::MusicbrainzId, &ids.musicbrainz),
        ] {
            if let Some(value) = value {
                condition = condition.add(column.eq(value.clone()));
                any = true;
            }
        }
        if !any {
            return Ok(Vec::new());
        }
        let found = item::Entity::find()
            .filter(item::Column::Kind.eq(top))
            .filter(condition)
            .all(self.inner.db.conn())
            .await?;
        let servers: BTreeMap<i64, server::Model> =
            self.rows().await?.into_iter().map(|row| (row.id, row)).collect();
        let mut out = Vec::new();
        for entry in found {
            let Some(row) = servers.get(&entry.server_id).filter(|row| row.enabled) else { continue };
            let below = item::Entity::find()
                .filter(item::Column::ServerId.eq(entry.server_id))
                .filter(item::Column::ParentExternalId.eq(entry.external_id.clone()))
                .all(self.inner.db.conn())
                .await?;
            let api = self.api_of(row).ok();
            out.push(MediaServerPresence {
                server_id: row.id,
                server_name: row.name.clone(),
                kind: kind_of(row)?,
                link: api.and_then(|api| {
                    api.link(row.external_url.as_deref(), row.server_id.as_deref(), &entry.external_id)
                }),
                external_id: entry.external_id.clone(),
                is_4k: entry.is_4k,
                has_standard: entry.has_standard,
                seasons: below
                    .iter()
                    .filter(|b| b.kind == "season")
                    .filter_map(|b| {
                        Some(SeasonPresence {
                            season: b.season_number?,
                            episodes: b.child_count,
                            standard_episodes: b.standard_count,
                            four_k_episodes: b.four_k_count,
                            watched: b.viewed_child_count,
                        })
                    })
                    .collect(),
                albums: below
                    .iter()
                    .filter(|b| b.kind == "album")
                    .filter_map(|b| b.musicbrainz_id.clone())
                    .collect(),
                play_count: entry.play_count,
                viewed_count: entry.viewed_child_count,
                child_count: entry.child_count,
                last_played_at: entry.last_played_at,
            });
        }
        Ok(out)
    }

    /// For many titles at once, by one kind of id: which of them some enabled server has in a
    /// form other than 4K, and which in 4K. For the marks on lists of titles.
    pub async fn present(
        &self,
        scheme: &str,
        ids: &[String],
        kind: MediaServerLibraryKind,
    ) -> Result<HashMap<String, (bool, bool)>> {
        let top = match kind {
            MediaServerLibraryKind::Movie => "movie",
            MediaServerLibraryKind::Show => "show",
            MediaServerLibraryKind::Artist => "artist",
            MediaServerLibraryKind::Mixed | MediaServerLibraryKind::Other => return Ok(HashMap::new()),
        };
        let column = match scheme {
            "tmdb" => item::Column::TmdbId,
            "tvdb" => item::Column::TvdbId,
            "imdb" => item::Column::ImdbId,
            _ => item::Column::MusicbrainzId,
        };
        if ids.is_empty() {
            return Ok(HashMap::new());
        }
        let enabled = self.enabled_ids().await?;
        let found = item::Entity::find()
            .filter(item::Column::Kind.eq(top))
            .filter(column.is_in(ids.to_vec()))
            .filter(item::Column::ServerId.is_in(enabled))
            .all(self.inner.db.conn())
            .await?;
        let mut out: HashMap<String, (bool, bool)> = HashMap::new();
        for entry in found {
            let id = match scheme {
                "tmdb" => entry.tmdb_id,
                "tvdb" => entry.tvdb_id,
                "imdb" => entry.imdb_id,
                _ => entry.musicbrainz_id,
            };
            let Some(id) = id else { continue };
            let slot = out.entry(id).or_insert((false, false));
            slot.0 |= entry.has_standard;
            slot.1 |= entry.is_4k;
        }
        Ok(out)
    }

    async fn enabled_ids(&self) -> Result<Vec<i64>> {
        Ok(server::Entity::find()
            .filter(server::Column::Enabled.eq(true))
            .all(self.inner.db.conn())
            .await?
            .into_iter()
            .map(|row| row.id)
            .collect())
    }

    /// What was added to the enabled servers most recently, newest first.
    pub async fn recently_added(&self, limit: u64) -> Result<Vec<item::Model>> {
        use mediarr_db::sea_orm::QuerySelect;
        let enabled = self.enabled_ids().await?;
        Ok(item::Entity::find()
            .filter(item::Column::ServerId.is_in(enabled))
            .filter(item::Column::Kind.is_in(["movie", "show"]))
            .filter(item::Column::AddedAt.is_not_null())
            .order_by_desc(item::Column::AddedAt)
            .limit(limit)
            .all(self.inner.db.conn())
            .await?)
    }

    /// The last time anything was added on a server, for the recently-added sync.
    pub async fn last_synced(&self) -> Option<DateTime<Utc>> {
        self.rows().await.ok()?.into_iter().filter_map(|r| r.last_sync_at).max()
    }
}
