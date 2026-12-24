//! The download service: the clients the user set up, made ready to use, chosen for releases
//! and tested; the remote path mappings and the blocklist. Grabbing ([`crate::grab`]) and
//! following what was grabbed ([`crate::tracking`]) are further parts of the same service.

use std::collections::{HashMap, HashSet};
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex, RwLock};

use chrono::{DateTime, Utc};
use mediarr_core::commands::CommandQueue;
use mediarr_core::events::{Action, EventBus};
use mediarr_core::folders::Folders;
use mediarr_core::root_folders::RootFolders;
use mediarr_core::settings::SettingsStore;
use mediarr_db::Db;
use mediarr_fs::Fs;
use mediarr_http::HttpClient;

use crate::blocklist::Blocklist;
use crate::clients::{self, ClientKind, Context, Definition, DownloadClient};
use crate::connection::Connection;
use crate::error::{Error, Result};
use crate::fields::{self, Scope};
use crate::import::{FolderImporter, Importer};
use crate::mappings::{Mappings, RemotePathMappingInput};
use crate::model::{Protocol, TestFailure};
use crate::paths::RemotePathMapping;
use crate::settings::DownloadHandling;
use crate::store::{self, DownloadClientInput, DownloadClientKind, DownloadClientView, Store, Stored};
use crate::tracking::Tracker;

/// What becomes of a search for a release to replace one whose download failed.
#[async_trait::async_trait]
pub trait Redownload: Send + Sync + 'static {
    /// Searches again for what the failed release was for.
    async fn search(
        &self,
        media_type: &str,
        title_id: i64,
        version_id: Option<i64>,
        item_ids: &[i64],
    ) -> std::result::Result<(), String>;
}

/// The releases that wait to be grabbed (upstream's pending releases), kept by the search
/// service and shown in the queue beside the downloads.
#[async_trait::async_trait]
pub trait PendingQueue: Send + Sync + 'static {
    /// The waiting releases, as queue entries; their ids are negative.
    async fn queue_items(&self, media_type: Option<&str>) -> Result<Vec<crate::tracking::QueueItem>>;
    /// Drops a waiting release, and blocklists it when asked. False when there is no such entry.
    async fn remove(&self, queue_id: i64, blocklist: bool) -> Result<bool>;
    /// Sends a waiting release to a download client now. False when there is no such entry.
    async fn grab(&self, queue_id: i64) -> Result<bool>;
}

/// One choice a client offers for a field of its form.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DownloadClientActionOption)]
pub struct ActionOption {
    pub value: String,
    pub name: String,
}

/// The result of testing a client's settings.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadClientTest {
    /// Nothing but warnings, if anything, was found.
    pub ok: bool,
    pub failures: Vec<TestFailure>,
}

/// What the download service is built from.
#[derive(Debug, Clone)]
pub struct Parts {
    pub db: Db,
    pub fs: Fs,
    /// For fetching releases from indexers.
    pub http: HttpClient,
    pub events: EventBus,
    pub commands: CommandQueue,
    pub settings: SettingsStore,
    pub root_folders: RootFolders,
    /// One per media type.
    pub scopes: Vec<Scope>,
}

/// A working client, with what it was made from.
struct Made {
    changed_at: DateTime<Utc>,
    mappings: Vec<RemotePathMapping>,
    handling: DownloadHandling,
    /// A client made outside safe mode is not on the list of services safe mode lets through,
    /// so it is of no use once safe mode is on.
    safe_mode: bool,
    client: Arc<dyn DownloadClient>,
}

pub(crate) struct Inner {
    pub(crate) db: Db,
    pub(crate) fs: Fs,
    /// For looking at download folders, which can be on a share that no longer answers.
    pub(crate) folders: Folders,
    pub(crate) http: HttpClient,
    pub(crate) events: EventBus,
    pub(crate) commands: CommandQueue,
    pub(crate) settings: SettingsStore,
    pub(crate) root_folders: RootFolders,
    /// Media types, then other grabs.
    pub(crate) scopes: Vec<Scope>,
    pub(crate) store: Store,
    pub(crate) mappings: Mappings,
    pub(crate) blocklist: Blocklist,
    clients: Mutex<HashMap<i64, Made>>,
    last_used: Mutex<HashMap<Protocol, i64>>,
    pub(crate) tracker: tokio::sync::Mutex<Tracker>,
    /// Held while the clients are being read, so that two checks do not run at once.
    pub(crate) refreshing: tokio::sync::Mutex<()>,
    /// Held for the moment in which the tracked downloads and their grabs are read and written
    /// together. A grab and a person's request wait for it, so it is never held while an
    /// import, a search, a client or a disk is waited for.
    pub(crate) book: tokio::sync::Mutex<()>,
    /// The downloads that are being worked on, by client.
    pub(crate) busy: Mutex<HashSet<(i64, String)>>,
    /// The downloads the running check looks into, by client. Whoever changes one takes it out,
    /// and what the check found out about it is then of no use.
    pub(crate) checking: Mutex<HashSet<(i64, String)>>,
    /// Told when one of them is given back.
    pub(crate) freed: tokio::sync::Notify,
    /// A check of the downloads is about to be asked for, some seconds after a grab.
    pub(crate) refresh_planned: AtomicBool,
    importers: RwLock<HashMap<String, Arc<dyn Importer>>>,
    default_importer: Arc<dyn Importer>,
    redownload: RwLock<Option<Arc<dyn Redownload>>>,
    pending: RwLock<Option<Arc<dyn PendingQueue>>>,
    indexer_fetch: RwLock<Option<Arc<dyn crate::grab::IndexerFetch>>>,
    pub(crate) started_at: DateTime<Utc>,
    pub(crate) probe: Mutex<crate::health::ProbeRound>,
}

/// The download service. Cheap to clone.
#[derive(Clone)]
pub struct Downloads {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for Downloads {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Downloads").finish_non_exhaustive()
    }
}

impl Downloads {
    pub fn new(parts: Parts) -> Self {
        let mut scopes = parts.scopes;
        scopes.push(Scope::other());
        let default_importer: Arc<dyn Importer> =
            Arc::new(FolderImporter::new(parts.db.clone(), parts.fs.clone(), parts.settings.clone()));
        Self {
            inner: Arc::new(Inner {
                store: Store::new(parts.db.clone()),
                mappings: Mappings::new(parts.db.clone(), parts.fs.clone()),
                blocklist: Blocklist::new(parts.db.clone()),
                db: parts.db,
                folders: Folders::new(parts.fs.clone()),
                fs: parts.fs,
                http: parts.http,
                events: parts.events,
                commands: parts.commands,
                settings: parts.settings,
                root_folders: parts.root_folders,
                scopes,
                clients: Mutex::default(),
                last_used: Mutex::default(),
                tracker: tokio::sync::Mutex::default(),
                refreshing: tokio::sync::Mutex::default(),
                book: tokio::sync::Mutex::default(),
                busy: Mutex::default(),
                checking: Mutex::default(),
                freed: tokio::sync::Notify::new(),
                refresh_planned: AtomicBool::default(),
                importers: RwLock::default(),
                default_importer,
                redownload: RwLock::default(),
                pending: RwLock::default(),
                indexer_fetch: RwLock::default(),
                started_at: mediarr_db::now(),
                probe: Mutex::default(),
            }),
        }
    }

    /// Hands the import of one media type to its own pipeline.
    pub fn set_importer(&self, media_type: &str, importer: Arc<dyn Importer>) {
        if let Ok(mut importers) = self.inner.importers.write() {
            importers.insert(media_type.to_string(), importer);
        }
    }

    /// Hands searching again after a failed download to the search service.
    pub fn set_redownload(&self, redownload: Arc<dyn Redownload>) {
        if let Ok(mut slot) = self.inner.redownload.write() {
            *slot = Some(redownload);
        }
    }

    /// Shows the releases that wait to be grabbed in the queue.
    pub fn set_pending(&self, pending: Arc<dyn PendingQueue>) {
        if let Ok(mut slot) = self.inner.pending.write() {
            *slot = Some(pending);
        }
    }

    pub(crate) fn pending(&self) -> Option<Arc<dyn PendingQueue>> {
        self.inner.pending.read().ok().and_then(|p| p.clone())
    }

    /// Fetches releases' files through the indexers they were found on.
    pub fn set_indexer_fetch(&self, fetch: Arc<dyn crate::grab::IndexerFetch>) {
        if let Ok(mut slot) = self.inner.indexer_fetch.write() {
            *slot = Some(fetch);
        }
    }

    pub(crate) fn indexer_fetch(&self) -> Option<Arc<dyn crate::grab::IndexerFetch>> {
        self.inner.indexer_fetch.read().ok().and_then(|f| f.clone())
    }

    pub(crate) fn importer(&self, media_type: Option<&str>) -> Arc<dyn Importer> {
        media_type
            .and_then(|m| self.inner.importers.read().ok().and_then(|i| i.get(m).cloned()))
            .unwrap_or_else(|| self.inner.default_importer.clone())
    }

    /// The media types that have an importer, in the order of their names.
    pub(crate) fn imported_types(&self) -> Vec<String> {
        let mut types: Vec<String> =
            self.inner.importers.read().map(|i| i.keys().cloned().collect()).unwrap_or_default();
        types.sort_unstable();
        types
    }

    pub(crate) fn redownloader(&self) -> Option<Arc<dyn Redownload>> {
        self.inner.redownload.read().ok().and_then(|r| r.clone())
    }

    pub fn handling(&self) -> DownloadHandling {
        self.inner.settings.get::<DownloadHandling>()
    }

    pub fn scopes(&self) -> &[Scope] {
        &self.inner.scopes
    }

    pub fn blocklist(&self) -> &Blocklist {
        &self.inner.blocklist
    }

    /// Whether safe mode is on.
    pub fn safe_mode(&self) -> bool {
        self.inner.fs.safe_mode() || self.inner.http.policy().safe_mode()
    }

    // ----- kinds and clients --------------------------------------------------------------

    pub fn kinds(&self) -> Vec<DownloadClientKind> {
        clients::kinds().iter().map(|k| DownloadClientKind::of(k, &self.inner.scopes)).collect()
    }

    fn kind(&self, id: &str) -> Result<ClientKind> {
        clients::kind(id)
            .ok_or_else(|| Error::invalid(format!("there is no kind of download client named {id}")))
    }

    pub async fn clients(&self) -> Result<Vec<DownloadClientView>> {
        Ok(self
            .inner
            .store
            .all()
            .await?
            .iter()
            .map(|c| c.view(clients::kind(&c.row.implementation).as_ref(), &self.inner.scopes))
            .collect())
    }

    pub async fn client(&self, id: i64) -> Result<DownloadClientView> {
        let stored = self.inner.store.get(id).await?;
        Ok(stored.view(clients::kind(&stored.row.implementation).as_ref(), &self.inner.scopes))
    }

    pub(crate) async fn stored_clients(&self) -> Result<Vec<Stored>> {
        self.inner.store.all().await
    }

    /// Whether these settings would be stored: as those of the client `id`, or without one as
    /// those of a new client. Stores nothing, and asks nothing of the client.
    pub async fn check_client(&self, input: &DownloadClientInput, id: Option<i64>) -> Result<()> {
        let stored = match id {
            Some(id) => Some(self.inner.store.get(id).await?),
            None => None,
        };
        self.checked(input, stored.as_ref()).await.map(drop)
    }

    /// The kind and the settings to store. A client that cannot be made from its settings is
    /// refused.
    async fn checked(
        &self,
        input: &DownloadClientInput,
        stored: Option<&Stored>,
    ) -> Result<(ClientKind, store::Checked)> {
        let kind = self.kind(stored.map_or(&input.implementation, |s| &s.row.implementation))?;
        let checked = store::check(input, &kind, &self.inner.scopes, stored.map(|s| &s.row.settings))?;
        let definition = self.definition_of(stored.map_or(0, |s| s.row.id), &checked.name, &kind, input);
        self.build(&definition, &kind, &checked.settings, None).await?;
        Ok((kind, checked))
    }

    pub async fn create_client(&self, input: DownloadClientInput) -> Result<DownloadClientView> {
        self.inner.events.allow_change()?;
        let (kind, checked) = self.checked(&input, None).await?;
        let id = self.inner.store.create(&input, &kind, checked).await?;
        let view = self.client(id).await?;
        self.forget_probe();
        self.inner.events.publish("downloadClient", Action::Created, Some(id), &view);
        Ok(view)
    }

    pub async fn update_client(&self, id: i64, input: DownloadClientInput) -> Result<DownloadClientView> {
        self.inner.events.allow_change()?;
        let stored = self.inner.store.get(id).await?;
        let (_, checked) = self.checked(&input, Some(&stored)).await?;
        self.inner.store.update(id, &input, checked).await?;
        if let Ok(mut clients) = self.inner.clients.lock() {
            clients.remove(&id);
        }
        let view = self.client(id).await?;
        self.forget_probe();
        self.inner.events.publish("downloadClient", Action::Updated, Some(id), &view);
        Ok(view)
    }

    pub async fn delete_client(&self, id: i64) -> Result<()> {
        self.inner.events.allow_change()?;
        self.inner.store.delete(id).await?;
        if let Ok(mut clients) = self.inner.clients.lock() {
            clients.remove(&id);
        }
        self.inner.tracker.lock().await.forget_client(id);
        self.forget_probe();
        self.inner.events.deleted("downloadClient", id);
        self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
        Ok(())
    }

    /// Changes several clients at once (upstream's bulk editor): all of them or none.
    pub async fn bulk_update(&self, change: store::ClientBulkChange) -> Result<Vec<DownloadClientView>> {
        self.inner.events.allow_change()?;
        if change.ids.is_empty() {
            return Err(Error::invalid("name at least one download client"));
        }
        if let Some(priority) = change.priority
            && !(1..=50).contains(&priority)
        {
            return Err(Error::invalid("the priority is 1 to 50"));
        }
        let mut rows = Vec::new();
        for id in &change.ids {
            let mut tags = self.client(*id).await?.tags;
            if let Some(given) = &change.tags {
                match change.apply_tags {
                    store::TagChange::Add => {
                        tags.extend(given.iter().filter(|t| !tags.contains(t)).copied().collect::<Vec<_>>())
                    }
                    store::TagChange::Remove => tags.retain(|t| !given.contains(t)),
                    store::TagChange::Replace => tags = given.clone(),
                }
            }
            rows.push((*id, tags));
        }
        self.inner.store.bulk_update(rows, &change).await?;
        if let Ok(mut clients) = self.inner.clients.lock() {
            for id in &change.ids {
                clients.remove(id);
            }
        }
        self.forget_probe();
        let mut views = Vec::new();
        for id in &change.ids {
            let view = self.client(*id).await?;
            self.inner.events.publish("downloadClient", Action::Updated, Some(*id), &view);
            views.push(view);
        }
        Ok(views)
    }

    /// Deletes several clients: all of them or none.
    pub async fn bulk_delete(&self, ids: &[i64]) -> Result<()> {
        self.inner.events.allow_change()?;
        for id in ids {
            self.inner.store.get(*id).await?;
        }
        self.inner.store.delete_many(ids).await?;
        self.forget_probe();
        for id in ids {
            if let Ok(mut clients) = self.inner.clients.lock() {
                clients.remove(id);
            }
            self.inner.tracker.lock().await.forget_client(*id);
            self.inner.events.deleted("downloadClient", *id);
        }
        self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
        Ok(())
    }

    /// Tests every enabled client as saved.
    pub async fn test_all(&self) -> Result<Vec<(i64, DownloadClientTest)>> {
        let mut out = Vec::new();
        for view in self.clients().await?.into_iter().filter(|c| c.enable) {
            let input = DownloadClientInput {
                name: view.name.clone(),
                implementation: view.implementation.clone(),
                enable: view.enable,
                priority: view.priority,
                remove_completed_downloads: view.remove_completed_downloads,
                remove_failed_downloads: view.remove_failed_downloads,
                settings: view.settings.clone(),
                tags: view.tags.clone(),
            };
            out.push((view.id, self.test_client(input, Some(view.id)).await?));
        }
        Ok(out)
    }

    /// Tests settings against the client, without storing them. With `id`, the client being
    /// changed: its stored secrets stand in for those sent as `********`. When the settings are
    /// the stored ones and the test passes, the client is not left alone any longer.
    pub async fn test_client(
        &self,
        input: DownloadClientInput,
        id: Option<i64>,
    ) -> Result<DownloadClientTest> {
        let stored = match id {
            Some(id) => Some(self.inner.store.get(id).await?),
            None => None,
        };
        let implementation =
            stored.as_ref().map(|s| s.row.implementation.clone()).unwrap_or(input.implementation.clone());
        let kind = self.kind(&implementation)?;
        let checked =
            store::check(&input, &kind, &self.inner.scopes, stored.as_ref().map(|s| &s.row.settings))?;
        let definition = self.definition_of(id.unwrap_or(0), &checked.name, &kind, &input);
        let client = match self.build(&definition, &kind, &checked.settings, None).await {
            Ok(client) => client,
            Err(error) => {
                return Ok(DownloadClientTest { ok: false, failures: vec![TestFailure::from_error(&error)] });
            }
        };
        let failures = client.test().await;
        let ok = failures.iter().all(|f| f.warning);
        // A failed test is not counted against the client: whoever repairs one tries often, and
        // the queue asks it every minute and counts what goes wrong then.
        if ok
            && let Some(stored) = &stored
            && fields::complete(&(kind.fields)(&self.inner.scopes), &stored.row.settings, None)
                .is_ok_and(|saved| saved == checked.settings)
        {
            self.end_back_off(stored.row.id).await;
        }
        Ok(DownloadClientTest { ok, failures })
    }

    /// Has a client that was left alone because of failures asked again from now on.
    async fn end_back_off(&self, id: i64) {
        match self.inner.store.clear_status(id).await {
            Ok(true) => {
                self.forget_probe();
                if let Ok(view) = self.client(id).await {
                    self.inner.events.publish("downloadClient", Action::Updated, Some(id), &view);
                }
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, client = id, "the failures of a download client could not be cleared")
            }
        }
    }

    /// Asks a client, with settings that need not be stored yet, for what its form offers to
    /// choose from (upstream's provider actions). `categories` lists the categories the client
    /// has. With `id`, the client being changed: its stored secrets stand in for those sent
    /// as `********`.
    pub async fn client_action(
        &self,
        name: &str,
        input: DownloadClientInput,
        id: Option<i64>,
    ) -> Result<Vec<ActionOption>> {
        if name != "categories" {
            return Err(Error::not_found(format!("the action {name} of a download client")));
        }
        let stored = match id {
            Some(id) => Some(self.inner.store.get(id).await?),
            None => None,
        };
        let implementation =
            stored.as_ref().map(|s| s.row.implementation.clone()).unwrap_or(input.implementation.clone());
        let kind = self.kind(&implementation)?;
        let checked =
            store::check(&input, &kind, &self.inner.scopes, stored.as_ref().map(|s| &s.row.settings))?;
        let definition = self.definition_of(id.unwrap_or(0), &checked.name, &kind, &input);
        let client = self.build(&definition, &kind, &checked.settings, None).await?;
        let Some(mut categories) = client.categories().await? else {
            return Err(Error::Unsupported(format!("{} has no categories to list", kind.name)));
        };
        categories.sort_by_key(|c| c.to_lowercase());
        categories.dedup();
        Ok(categories.into_iter().map(|c| ActionOption { name: c.clone(), value: c }).collect())
    }

    fn definition_of(
        &self,
        id: i64,
        name: &str,
        kind: &ClientKind,
        input: &DownloadClientInput,
    ) -> Definition {
        Definition {
            id,
            name: name.to_string(),
            implementation: kind.id.to_string(),
            protocol: kind.protocol,
            remove_completed: input.remove_completed_downloads,
        }
    }

    /// Makes a working client. `cache` is the stored client's last change: a client made
    /// from the same settings, mappings and handling settings, in the same mode, is used again,
    /// so that it keeps what it learned (a session, the version of the client's API).
    async fn build(
        &self,
        definition: &Definition,
        kind: &ClientKind,
        settings: &serde_json::Value,
        cache: Option<DateTime<Utc>>,
    ) -> Result<Arc<dyn DownloadClient>> {
        let fields = (kind.fields)(&self.inner.scopes);
        // Settings stored by an earlier version, or before a media type was added, are made
        // complete the same way new ones are.
        let settings = fields::complete(&fields, settings, None).map_err(|problems| {
            Error::invalid(format!("the stored settings of {} do not fit: {problems}", definition.name))
        })?;
        let remap = self.inner.mappings.remap().await?;
        let handling = self.handling();
        // Read before the client is made: safe mode turned on in between makes it anew.
        let safe_mode = self.safe_mode();
        if let Some(at) = cache
            && let Ok(clients) = self.inner.clients.lock()
            && let Some(made) = clients.get(&definition.id)
            && made.changed_at == at
            && made.mappings == remap.mappings()
            && made.handling == handling
            && made.safe_mode == safe_mode
        {
            return Ok(made.client.clone());
        }
        let context = Context {
            definition: definition.clone(),
            connection: Connection::open(
                &definition.name,
                kind.id,
                (kind.service_url)(&settings).as_deref(),
                (kind.allowlist)(),
                &self.inner.http,
                &self.inner.fs,
            )?,
            fs: self.inner.fs.clone(),
            remap: remap.clone(),
            scopes: self.inner.scopes.clone(),
            handling: handling.clone(),
            db: self.inner.db.clone(),
            root_folders: self.inner.root_folders.clone(),
        };
        let client = (kind.build)(context, &settings)?;
        if let Some(at) = cache
            && let Ok(mut clients) = self.inner.clients.lock()
        {
            clients.insert(
                definition.id,
                Made {
                    changed_at: at,
                    mappings: remap.mappings().to_vec(),
                    handling,
                    safe_mode,
                    client: client.clone(),
                },
            );
        }
        Ok(client)
    }

    /// The working client of a stored one.
    pub(crate) async fn instance(&self, stored: &Stored) -> Result<Arc<dyn DownloadClient>> {
        let kind = self.kind(&stored.row.implementation)?;
        let definition = Definition {
            id: stored.row.id,
            name: stored.row.name.clone(),
            implementation: stored.row.implementation.clone(),
            protocol: stored.protocol(),
            remove_completed: stored.row.remove_completed_downloads,
        };
        self.build(&definition, &kind, &stored.row.settings, Some(stored.row.updated_at)).await
    }

    /// The host remote path mappings are looked up by for a stored client.
    pub(crate) fn host_of(&self, stored: &Stored) -> String {
        clients::kind(&stored.row.implementation).map(|k| (k.host)(&stored.row.settings)).unwrap_or_default()
    }

    pub(crate) async fn record_success(&self, id: i64) {
        self.heard_from(id, true);
        match self.inner.store.record_success(id).await {
            Ok(true) => {
                if let Ok(view) = self.client(id).await {
                    self.inner.events.publish("downloadClient", Action::Updated, Some(id), &view);
                }
            }
            Ok(false) => {}
            Err(error) => {
                tracing::warn!(%error, client = id, "the success of a download client could not be recorded")
            }
        }
    }

    pub(crate) async fn record_failure(&self, id: i64, error: &Error) {
        if !error.is_client_failure() {
            return;
        }
        self.heard_from(id, false);
        if let Err(problem) =
            self.inner.store.record_failure(id, &error.to_string(), self.inner.started_at).await
        {
            tracing::warn!(error = %problem, client = id, "the failure of a download client could not be recorded");
        }
        if let Ok(view) = self.client(id).await {
            self.inner.events.publish("downloadClient", Action::Updated, Some(id), &view);
        }
    }

    /// The clients a release may go to, at least one (upstream `DownloadClientProvider`): enabled
    /// clients of the protocol; of those with tags only those sharing one with the title, else
    /// those without tags; the indexer's own client when it names one.
    pub(crate) async fn clients_for(
        &self,
        protocol: Protocol,
        indexer_client: Option<i64>,
        tags: &[i64],
    ) -> Result<Vec<Stored>> {
        let mut available: Vec<Stored> = self
            .inner
            .store
            .all()
            .await?
            .into_iter()
            .filter(|c| c.row.enable && c.protocol() == protocol)
            .collect();
        if available.is_empty() {
            return Err(Error::NoClient(format!(
                "no enabled download client takes {} releases",
                protocol.as_str()
            )));
        }
        let tagged: Vec<Stored> =
            available.iter().filter(|c| c.tags.iter().any(|t| tags.contains(t))).cloned().collect();
        available = if tagged.is_empty() {
            available.into_iter().filter(|c| c.tags.is_empty()).collect()
        } else {
            tagged
        };
        if available.is_empty() {
            return Err(Error::NoClient(
                "no download client was found without tags or with a tag of the title; check the clients' tags".into(),
            ));
        }
        if let Some(wanted) = indexer_client.filter(|id| *id > 0) {
            available.retain(|c| c.row.id == wanted);
            if available.is_empty() {
                return Err(Error::NoClient(
                    "the download client the indexer is set to use is not available".into(),
                ));
            }
        }
        Ok(available)
    }

    /// The one of these clients that gets the next release: those that keep failing only when there
    /// is no other; the best priority; and among clients of one priority, each in turn.
    pub(crate) fn next_of(&self, mut available: Vec<Stored>) -> Stored {
        let now = mediarr_db::now();
        if available.iter().any(|c| c.blocked(now)) {
            let working: Vec<Stored> = available.iter().filter(|c| !c.blocked(now)).cloned().collect();
            if !working.is_empty() {
                available = working;
            } else {
                tracing::debug!("every download client is failing; trying one of them anyway");
            }
        }
        let best = available.iter().map(|c| c.row.priority).min().unwrap_or(1);
        let mut candidates: Vec<Stored> = available.into_iter().filter(|c| c.row.priority == best).collect();
        candidates.sort_by_key(|c| c.row.id);
        let protocol = candidates[0].protocol();
        let last = self.inner.last_used.lock().ok().and_then(|l| l.get(&protocol).copied()).unwrap_or(0);
        let index = candidates.iter().position(|c| c.row.id > last).unwrap_or(0);
        let chosen = candidates.swap_remove(index);
        if let Ok(mut used) = self.inner.last_used.lock() {
            used.insert(protocol, chosen.row.id);
        }
        chosen
    }

    // ----- remote path mappings ------------------------------------------------------------

    pub async fn mappings(&self) -> Result<Vec<RemotePathMapping>> {
        self.inner.mappings.all().await
    }

    pub async fn mapping(&self, id: i64) -> Result<RemotePathMapping> {
        self.inner.mappings.get(id).await
    }

    pub async fn add_mapping(&self, input: RemotePathMappingInput) -> Result<RemotePathMapping> {
        self.inner.events.allow_change()?;
        let mapping = self.inner.mappings.add(&input).await?;
        self.forget_probe();
        self.inner.events.publish("remotePathMapping", Action::Created, Some(mapping.id), &mapping);
        Ok(mapping)
    }

    pub async fn update_mapping(&self, id: i64, input: RemotePathMappingInput) -> Result<RemotePathMapping> {
        self.inner.events.allow_change()?;
        let mapping = self.inner.mappings.update(id, &input).await?;
        self.forget_probe();
        self.inner.events.publish("remotePathMapping", Action::Updated, Some(id), &mapping);
        Ok(mapping)
    }

    pub async fn delete_mapping(&self, id: i64) -> Result<()> {
        self.inner.events.allow_change()?;
        self.inner.mappings.delete(id).await?;
        self.forget_probe();
        self.inner.events.deleted("remotePathMapping", id);
        Ok(())
    }

    // ----- blocklist -----------------------------------------------------------------------

    pub async fn delete_blocked(&self, id: i64) -> Result<()> {
        self.inner.events.allow_change()?;
        self.inner.blocklist.delete(id).await?;
        self.inner.events.deleted("blocklist", id);
        Ok(())
    }

    pub async fn delete_blocked_many(&self, ids: &[i64]) -> Result<u64> {
        self.inner.events.allow_change()?;
        let gone = self.inner.blocklist.delete_many(ids).await?;
        self.inner.events.publish("blocklist", Action::Sync, None, &serde_json::Value::Null);
        Ok(gone)
    }

    pub async fn clear_blocklist(&self) -> Result<u64> {
        self.inner.events.allow_change()?;
        let gone = self.inner.blocklist.clear().await?;
        self.inner.events.publish("blocklist", Action::Sync, None, &serde_json::Value::Null);
        Ok(gone)
    }
}
