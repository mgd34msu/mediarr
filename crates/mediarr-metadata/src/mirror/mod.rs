//! Local copies of metadata sources.
//!
//! A source can be read live, as always, or from a copy kept on this machine:
//!
//! - **Local first**: what the copy holds is answered from it; what it does not hold is
//!   asked of the source and then kept in the copy.
//! - **Local only**: the source is never asked when something is looked up. Only the update
//!   of the copy reads from it, and that can be paused.
//!
//! TMDB and TVmaze are copied title by title: an index of every title (TMDB's daily export
//! of identifiers, TVmaze's paged list of shows), then the full answers for each, then only
//! what changed (TMDB's change lists, TVmaze's list of updated shows). TheXEM and the anime
//! lists are small and copied whole. MusicBrainz is copied by a MusicBrainz server of the
//! user's own, which loads MusicBrainz's database dumps and replication itself; Mediarr reads
//! that server in place of musicbrainz.org.
//!
//! A copy that has not been filled once is not relied on: until then, what it lacks is
//! asked of the source in either mode, and what it holds is good for as long as an answer in
//! the cache. The same goes for a copy in the mode *Local first* that is paused or has not
//! been updated for some days: nothing keeps its answers current then, so they are asked for
//! again like any other, and stand in when the source cannot be asked. Every copy is a database file of its own, in the
//! folder the settings name, so that it can be kept on another disk and thrown away whole.

mod musicbrainz;
mod tmdb;
mod tvmaze;
mod whole;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Utc};
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::settings::{Section, SettingsStore};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;
use serde::{Deserialize, Serialize};

use crate::error::{Error, Result};
use crate::gateway::{CREDENTIALS_EVENT, Gateway};
use mediarr_db::copy::Store;

/// The command that fills and updates the copies.
pub const SYNC: &str = "SyncMetadataCopies";

/// A copy updated this long ago or less is not updated again by the daily run: the run is
/// daily, give or take the time an update takes.
const UPDATED_RECENTLY: chrono::TimeDelta = chrono::TimeDelta::hours(20);

/// A copy whose last update is longer ago than this has fallen behind its source.
const BEHIND: chrono::TimeDelta = chrono::TimeDelta::days(3);

/// While one copy takes long, the others are looked at this often: one that has fallen due,
/// was switched on or was given its key does not wait for the long one to end.
const LOOK_AGAIN: std::time::Duration = std::time::Duration::from_secs(30);

/// How often a run looks whether it is to stop while its source is read.
const LOOK_FOR_STOP: std::time::Duration = std::time::Duration::from_secs(1);

/// How long a run that is to stop has to write what it has read. It then waits for its source,
/// and is given up.
const ENDS_BY_ITSELF: std::time::Duration = std::time::Duration::from_secs(5);

/// How long the counted titles and answers of a copy are shown before they are counted again:
/// counting over a million of them takes a while, and the status is asked every few seconds.
const COUNT_LASTS: std::time::Duration = std::time::Duration::from_secs(30);

/// A copy is not written to a disk with less room left than this: the database of the
/// application is often on the same one.
const LEAST_FREE: u64 = 2 * 1024 * 1024 * 1024;

/// The sources that can be copied, in the order they are shown.
pub const SOURCES: [&str; 5] = ["tmdb", "tvmaze", "thexem", "animelists", "musicbrainz"];

/// How a source is read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum CopyMode {
    /// Every question goes to the source.
    #[default]
    Live,
    /// The copy answers what it holds; the rest is asked of the source and kept.
    LocalFirst,
    /// The copy answers, or nothing does.
    LocalOnly,
}

/// The TMDB copy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TmdbCopy {
    pub mode: CopyMode,
    /// The update does not run.
    pub paused: bool,
}

impl Default for TmdbCopy {
    fn default() -> Self {
        Self { mode: CopyMode::LocalFirst, paused: false }
    }
}

/// The TVmaze copy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TvmazeCopy {
    pub mode: CopyMode,
    pub paused: bool,
}

impl Default for TvmazeCopy {
    fn default() -> Self {
        Self { mode: CopyMode::LocalFirst, paused: false }
    }
}

/// A source that is copied whole: TheXEM, the anime lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct WholeCopy {
    pub mode: CopyMode,
    pub paused: bool,
}

impl Default for WholeCopy {
    fn default() -> Self {
        Self { mode: CopyMode::LocalOnly, paused: false }
    }
}

/// MusicBrainz, read from a MusicBrainz server of the user's own.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MusicBrainzCopy {
    pub mode: CopyMode,
    /// The address of the server, such as `http://192.168.0.10:5000`. Its web service is
    /// read at `/ws/2` below it.
    pub server: String,
}

/// The settings of the local copies.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = MetadataCopySettings)]
pub struct CopySettings {
    /// The folder the copies are kept in; `copies` in the data directory when empty.
    pub folder: String,
    pub tmdb: TmdbCopy,
    pub tvmaze: TvmazeCopy,
    pub thexem: WholeCopy,
    pub animelists: WholeCopy,
    pub musicbrainz: MusicBrainzCopy,
}

impl Section for CopySettings {
    const KEY: &'static str = "metadataCopies";

    fn validate(&self) -> std::result::Result<(), String> {
        if self.folder.len() > 1000 {
            return Err("the folder of the copies is at most 1000 characters".into());
        }
        let folder = self.folder.trim();
        if !folder.is_empty() && !Path::new(folder).is_absolute() {
            return Err("the folder of the copies is a full path, or empty for the data directory".into());
        }
        let server = self.musicbrainz.server.trim();
        if !server.is_empty() {
            match url::Url::parse(server) {
                Ok(url) if matches!(url.scheme(), "http" | "https") && url.host_str().is_some() => {}
                _ => return Err("the MusicBrainz server is an http or https address".into()),
            }
        }
        if self.musicbrainz.mode != CopyMode::Live && server.is_empty() {
            return Err("reading MusicBrainz locally needs the address of your MusicBrainz server".into());
        }
        Ok(())
    }
}

impl CopySettings {
    pub fn mode(&self, source: &str) -> CopyMode {
        match source {
            "tmdb" => self.tmdb.mode,
            "tvmaze" => self.tvmaze.mode,
            "thexem" => self.thexem.mode,
            "animelists" => self.animelists.mode,
            "musicbrainz" => self.musicbrainz.mode,
            _ => CopyMode::Live,
        }
    }

    fn paused(&self, source: &str) -> bool {
        match source {
            "tmdb" => self.tmdb.paused,
            "tvmaze" => self.tvmaze.paused,
            "thexem" => self.thexem.paused,
            "animelists" => self.animelists.paused,
            _ => false,
        }
    }
}

/// What a copy said to a question.
#[derive(Debug)]
pub(crate) enum Answer {
    /// The answer, as the source gave it, and when it was read from the source. `current` says
    /// that it holds whatever its age: the updates of the copy replace what changes at the
    /// source, or the source is never to be asked.
    Body { body: String, fetched_at: DateTime<Utc>, current: bool },
    /// There is nothing: the copy is to be relied on and does not have it.
    Missing(String),
    /// Ask the source.
    Pass,
    /// The copy is to be relied on and could not answer.
    Failed(Error),
}

/// How far an update has come, for the status.
#[derive(Debug, Clone, Default, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CopyProgress {
    pub phase: String,
    pub done: u64,
    pub total: u64,
}

/// One copy as it is shown.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MetadataCopyStatus)]
pub struct CopyStatus {
    pub source: String,
    pub name: String,
    pub mode: CopyMode,
    /// Filled once at least: what it lacks is then really not there.
    pub ready: bool,
    pub paused: bool,
    /// An update is running.
    #[schema(required = true)]
    pub progress: Option<CopyProgress>,
    /// Titles in the index.
    pub items: i64,
    /// Titles whose full answers are in the copy.
    pub complete_items: i64,
    /// Answers kept.
    pub documents: i64,
    pub size_bytes: u64,
    /// The file of the copy; none for MusicBrainz, which is a server.
    #[schema(required = true)]
    pub path: Option<String>,
    #[schema(required = true)]
    pub last_update: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub next_update: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_error: Option<String>,
    /// What the last update did.
    #[schema(required = true)]
    pub last_result: Option<String>,
}

/// The copies: where they are, what they are doing, and the answers they give.
#[derive(Debug)]
pub struct Copies {
    settings: SettingsStore,
    fs: Fs,
    http: HttpClient,
    stores: tokio::sync::Mutex<HashMap<PathBuf, Store>>,
    progress: Mutex<HashMap<&'static str, CopyProgress>>,
    server: Mutex<Option<(String, bool, HttpClient)>>,
    /// The user's MusicBrainz server and what went wrong the last time it was asked.
    answered: Mutex<Option<(String, Option<String>)>>,
    /// Titles, whole titles and answers of each copy, and when they were counted.
    counted: Mutex<HashMap<PathBuf, (std::time::Instant, i64, i64, i64)>>,
}

pub(crate) fn source_name(source: &str) -> &'static str {
    match source {
        "tmdb" => "TMDB",
        "tvmaze" => "TVmaze",
        "thexem" => "TheXEM",
        "animelists" => "Anime-Lists",
        "musicbrainz" => "MusicBrainz",
        _ => "an unknown source",
    }
}

fn static_source(source: &str) -> Option<&'static str> {
    SOURCES.iter().copied().find(|s| *s == source)
}

impl Copies {
    pub fn new(settings: SettingsStore, fs: Fs, http: HttpClient) -> Self {
        Self {
            settings,
            fs,
            http,
            stores: tokio::sync::Mutex::new(HashMap::new()),
            progress: Mutex::new(HashMap::new()),
            server: Mutex::new(None),
            answered: Mutex::new(None),
            counted: Mutex::new(HashMap::new()),
        }
    }

    pub fn settings(&self) -> CopySettings {
        self.settings.get::<CopySettings>()
    }

    fn folder(&self, settings: &CopySettings) -> PathBuf {
        let given = settings.folder.trim();
        if given.is_empty() { self.fs.app_data().join("copies") } else { PathBuf::from(given) }
    }

    fn path_of(&self, settings: &CopySettings, source: &str) -> PathBuf {
        self.folder(settings).join(format!("{source}.sqlite"))
    }

    /// The copy of a source, opened when it is first needed.
    pub(crate) async fn store(&self, source: &str) -> Result<Store> {
        let settings = self.settings();
        let path = self.path_of(&settings, source);
        if self.fs.safe_mode() && !path.starts_with(self.fs.app_data()) {
            return Err(Error::invalid(
                "in safe mode the local copies are kept in the data directory only; leave the folder empty",
            ));
        }
        let mut stores = self.stores.lock().await;
        if let Some(store) = stores.get(&path) {
            return Ok(store.clone());
        }
        // In a box, for every question to the gateway can get here: opening a database nests futures
        // so deep that the compiler gives up on the functions that ask for metadata.
        let store = Box::pin(Store::open(&self.fs, &path)).await?;
        stores.insert(path, store.clone());
        Ok(store)
    }

    /// The copy of a source when its file is there; none is made by asking.
    async fn existing(&self, source: &str) -> Option<Store> {
        let path = self.path_of(&self.settings(), source);
        if !tokio::fs::try_exists(&path).await.unwrap_or(false) {
            return None;
        }
        self.store(source).await.ok()
    }

    pub(crate) fn report(&self, source: &'static str, phase: &str, done: u64, total: u64) {
        self.progress
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .insert(source, CopyProgress { phase: phase.to_string(), done, total });
    }

    fn finish(&self, source: &str) {
        self.progress.lock().unwrap_or_else(|e| e.into_inner()).remove(source);
        self.counted.lock().unwrap_or_else(|e| e.into_inner()).clear();
    }

    /// Fails when the disk the copies are on is nearly full.
    pub(crate) async fn room(&self) -> Result<()> {
        let folder = self.folder(&self.settings());
        match self.fs.disk_space(&folder).await {
            Ok(space) if space.free < LEAST_FREE => Err(Error::invalid(format!(
                "less than 2 GB are free on the disk of {}; the copy goes on once there is room",
                folder.display()
            ))),
            _ => Ok(()),
        }
    }

    /// The client for the user's MusicBrainz server: guarded like every service of the
    /// user's, and in safe mode only read at its web service.
    pub(crate) fn server_client(&self, server: &str) -> Result<HttpClient> {
        let mut known = self.server.lock().unwrap_or_else(|e| e.into_inner());
        // A client made before safe mode was switched on or off keeps the old rules.
        let safe = self.http.policy().safe_mode();
        if let Some((at, then, client)) = known.as_ref()
            && at == server
            && *then == safe
        {
            return Ok(client.clone());
        }
        let allow = mediarr_http::ReadAllowlist::builder("musicbrainz-server")
            .get("web service", r"/ws/2(/.*)?")
            .build();
        let client = self
            .http
            .for_service("MUSICBRAINZ_SERVER", server, allow)
            .map_err(|e| Error::invalid(format!("the MusicBrainz server {server} cannot be used: {e}")))?;
        *known = Some((server.to_string(), safe, client.clone()));
        Ok(client)
    }

    /// Notes whether the user's MusicBrainz server answered.
    fn server_answered(&self, server: &str, failure: Option<String>) {
        *self.answered.lock().unwrap_or_else(|e| e.into_inner()) = Some((server.to_string(), failure));
    }

    /// Whether the copy of `provider` is filled and in use, so that it answers what it holds
    /// even when the provider itself cannot be asked.
    pub(crate) async fn can_answer(&self, provider: &str) -> bool {
        let settings = self.settings();
        if settings.mode(provider) == CopyMode::Live {
            return false;
        }
        if provider == "musicbrainz" {
            return true;
        }
        let Some(store) = self.existing(provider).await else { return false };
        store.state("ready").await.ok().flatten().is_some()
    }

    /// What the copy of `provider` says to the question kept under `key`.
    pub(crate) async fn answer(&self, provider: &str, key: &str) -> Answer {
        let settings = self.settings();
        let mode = settings.mode(provider);
        if mode == CopyMode::Live {
            return Answer::Pass;
        }
        if provider == "musicbrainz" {
            return musicbrainz::answer(self, &settings.musicbrainz, key).await;
        }
        let Some(store) = self.existing(provider).await else { return Answer::Pass };
        let ready = store.state("ready").await.ok().flatten().is_some();
        let updated: Option<DateTime<Utc>> =
            store.state("last_update").await.ok().flatten().and_then(|at| at.parse().ok());
        // A copy that was never filled is not relied on.
        let relied_on = mode == CopyMode::LocalOnly && ready;
        let kept_up =
            ready && !settings.paused(provider) && updated.is_some_and(|at| Utc::now() - at <= BEHIND);
        // What is made from the index is as old as the last update of the index.
        let as_of = updated.unwrap_or_else(Utc::now);
        let found = match provider {
            "tmdb" => {
                let hide = self.settings.get::<crate::settings::MetadataSettings>().hide_adult_titles;
                tmdb::answer(&store, key, ready.then_some(as_of), relied_on, hide).await
            }
            "tvmaze" => tvmaze::answer(&store, key, ready.then_some(as_of), relied_on).await,
            "thexem" | "animelists" => whole::answer(&store, key).await,
            _ => return Answer::Pass,
        };
        match found {
            Ok(Some((body, fetched_at))) => Answer::Body { body, fetched_at, current: relied_on || kept_up },
            Ok(None) if relied_on && provider == "tmdb" && !tmdb::holds(key) => {
                Answer::Failed(Error::invalid(
                    "TMDB is set to Local only, and a local copy holds only titles: lists, collections, people, \
                     Discover pages and the like have to be read from TMDB, which Local first allows",
                ))
            }
            Ok(None) if relied_on => match self.unread(&store, provider, key).await {
                Ok(false) => {
                    Answer::Missing(format!("{key} is not in the local copy of {}", source_name(provider)))
                }
                Ok(true) => Answer::Failed(Error::Unreachable {
                    provider: source_name(provider).to_string(),
                    detail: "it is set to Local only, and its local copy has not read this title yet".into(),
                }),
                Err(error) => Answer::Failed(error),
            },
            Ok(None) => Answer::Pass,
            Err(error) if relied_on => Answer::Failed(error),
            Err(error) => {
                tracing::warn!(provider, %error, "the local copy could not answer; the source is asked");
                Answer::Pass
            }
        }
    }

    /// Whether a question is about a title that the index of the copy lists and that has not
    /// been read in full yet. The source has such a title.
    async fn unread(&self, store: &Store, provider: &str, key: &str) -> Result<bool> {
        // The seasons of a series that was looked up on its own are read with the next update.
        if provider == "tmdb"
            && let Some((kind, id)) = tmdb::season_of(key)
        {
            return Ok(store.item(kind, &id).await?.is_some_and(|(_, whole)| !whole));
        }
        let title = match provider {
            "tmdb" => tmdb::details_of(key),
            "tvmaze" => tvmaze::show_of(key),
            _ => None,
        };
        let Some((kind, id)) = title else { return Ok(false) };
        Ok(store.item(kind, &id).await?.is_some())
    }

    /// Keeps an answer the source just gave, when its copy keeps answers of that kind.
    pub(crate) async fn keep(&self, provider: &str, key: &str, body: &str) {
        let settings = self.settings();
        if matches!(settings.mode(provider), CopyMode::Live) || provider == "musicbrainz" {
            return;
        }
        let Ok(store) = self.store(provider).await else { return };
        let kept = match provider {
            "tmdb" => tmdb::keep(&store, key, body).await,
            "tvmaze" => tvmaze::keep(&store, key, body).await,
            "thexem" | "animelists" => whole::keep(&store, key, body).await,
            _ => Ok(()),
        };
        if let Err(error) = kept {
            tracing::warn!(provider, %error, "an answer could not be kept in the local copy");
        }
    }

    /// Every copy as it is now.
    pub async fn statuses(&self) -> Vec<CopyStatus> {
        let mut out = Vec::new();
        for source in SOURCES {
            out.push(self.status(source).await);
        }
        out
    }

    pub async fn status(&self, source: &str) -> CopyStatus {
        let settings = self.settings();
        let progress = self.progress.lock().unwrap_or_else(|e| e.into_inner()).get(source).cloned();
        let mut status = CopyStatus {
            source: source.to_string(),
            name: source_name(source).to_string(),
            mode: settings.mode(source),
            ready: false,
            paused: settings.paused(source),
            progress,
            items: 0,
            complete_items: 0,
            documents: 0,
            size_bytes: 0,
            path: None,
            last_update: None,
            next_update: None,
            last_error: None,
            last_result: None,
        };
        if source == "musicbrainz" {
            let server = settings.musicbrainz.server.trim();
            status.ready = !server.is_empty();
            let answered = self.answered.lock().unwrap_or_else(|e| e.into_inner()).clone();
            if let Some((_, failure)) = answered.filter(|(at, _)| at == server.trim_end_matches('/')) {
                status.ready = failure.is_none();
                status.last_error = failure;
            }
            return status;
        }
        status.path = Some(self.path_of(&settings, source).display().to_string());
        let Some(store) = self.existing(source).await else {
            return status;
        };
        let state = |key: &'static str| {
            let store = store.clone();
            async move { store.state(key).await.ok().flatten() }
        };
        status.ready = state("ready").await.is_some();
        status.last_update = state("last_update").await.and_then(|at| at.parse().ok());
        status.last_error = state("last_error").await;
        status.last_result = state("last_result").await;
        if let Some(last) = status.last_update
            && status.mode != CopyMode::Live
            && !status.paused
        {
            status.next_update = Some(last + chrono::Duration::days(1));
        }
        (status.items, status.complete_items, status.documents) = self.counts(&store).await;
        status.size_bytes = store.size().await;
        status
    }

    /// The titles of a copy, those that are whole, and its answers.
    async fn counts(&self, store: &Store) -> (i64, i64, i64) {
        let path = store.path().to_path_buf();
        let known = self.counted.lock().unwrap_or_else(|e| e.into_inner()).get(&path).copied();
        if let Some((at, items, complete, documents)) = known
            && at.elapsed() < COUNT_LASTS
        {
            return (items, complete, documents);
        }
        let (items, complete) = store.item_count().await.unwrap_or_default();
        let documents = store.doc_count().await.unwrap_or(0);
        let counted = (std::time::Instant::now(), items, complete, documents);
        self.counted.lock().unwrap_or_else(|e| e.into_inner()).insert(path, counted);
        (items, complete, documents)
    }

    /// Throws a copy away: its file is deleted, and it is filled again at its next update.
    pub async fn delete(&self, source: &str) -> Result<()> {
        if static_source(source).is_none() || source == "musicbrainz" {
            return Err(Error::not_found(format!("a local copy of {source}")));
        }
        if self.progress.lock().unwrap_or_else(|e| e.into_inner()).contains_key(source) {
            return Err(Error::invalid("the copy is being updated; pause it or wait for the update to end"));
        }
        let settings = self.settings();
        let path = self.path_of(&settings, source);
        if let Some(store) = self.stores.lock().await.remove(&path) {
            store.close().await;
        }
        self.counted.lock().unwrap_or_else(|e| e.into_inner()).remove(&path);
        for suffix in ["", "-wal", "-shm"] {
            let mut name = path.clone().into_os_string();
            name.push(suffix);
            let name = PathBuf::from(name);
            if tokio::fs::try_exists(&name).await.unwrap_or(false) {
                self.fs.remove_file(&name).await?;
            }
        }
        Ok(())
    }
}

/// An error that ends a fill: the source cannot be reached, will not take the key, or wants to
/// be left alone for longer than a fill waits. It would be the same for every other title.
pub(crate) fn fatal(error: &Error) -> bool {
    matches!(
        error,
        Error::KeyRejected { .. }
            | Error::NoKey { .. }
            | Error::Unreachable { .. }
            | Error::RateLimited { .. }
    )
}

/// What [`pump`] did.
pub(crate) struct Pumped {
    pub done: u64,
    pub failed: Vec<String>,
}

/// Reads many items side by side, `at_once` at a time (the source's rate limit holds the
/// requests back as it must), and writes what they give with one writer, many at a time.
/// None when the run was stopped; what was read until then is written.
#[allow(clippy::too_many_arguments)]
pub(crate) async fn pump<F, Fut>(
    store: &Store,
    run: &Run<'_>,
    phase: &str,
    done_before: u64,
    total: u64,
    ids: Vec<String>,
    at_once: usize,
    read: F,
) -> Result<Option<Pumped>>
where
    F: Fn(String) -> Fut,
    Fut: std::future::Future<Output = (Result<mediarr_db::copy::Batch>, String)>,
{
    use futures_util::StreamExt as _;
    const WRITE_EVERY: usize = 400;
    let mut reads = futures_util::stream::iter(ids.into_iter().map(read)).buffer_unordered(at_once);
    let mut pending = mediarr_db::copy::Batch::default();
    let mut written = std::time::Instant::now();
    let mut done = 0;
    let mut failed = Vec::new();
    loop {
        // While the source wants to be left alone nothing comes for minutes. What was read is
        // written and a stop is noticed all the same.
        let next = tokio::time::timeout(std::time::Duration::from_secs(1), reads.next()).await;
        if let Ok(next) = next {
            let Some((outcome, id)) = next else { break };
            done += 1;
            run.report(phase, done_before + done, total.max(done_before + done));
            match outcome {
                Ok(batch) => {
                    pending.docs.extend(batch.docs);
                    pending.items.extend(batch.items);
                    pending.gone.extend(batch.gone);
                }
                Err(error) if fatal(&error) => {
                    store.write(pending).await?;
                    return Err(error);
                }
                Err(error) => {
                    tracing::debug!(source = run.source, id, %error, "an item could not be read for the local copy");
                    failed.push(id);
                }
            }
        }
        if pending.len() >= WRITE_EVERY || written.elapsed() >= std::time::Duration::from_secs(5) {
            store.write(std::mem::take(&mut pending)).await?;
            written = std::time::Instant::now();
            run.copies.room().await?;
        }
        if run.stopped() {
            store.write(pending).await?;
            return Ok(None);
        }
    }
    store.write(pending).await?;
    Ok(Some(Pumped { done, failed }))
}

/// The mark that a copy is being updated, taken away however the update ends.
struct Running<'a> {
    copies: &'a Copies,
    source: &'static str,
}

impl Drop for Running<'_> {
    fn drop(&mut self) {
        self.copies.finish(self.source);
    }
}

/// What a fill or an update hands its work: where to report and when to stop.
pub(crate) struct Run<'a> {
    pub copies: &'a Copies,
    pub source: &'static str,
    pub ctx: Option<&'a CommandContext>,
}

/// How the run of one copy ended.
struct Ended {
    /// What the update says of it; nothing when it was not due.
    said: Option<String>,
    /// It was stopped before its end.
    stopped: bool,
}

impl Run<'_> {
    pub fn report(&self, phase: &str, done: u64, total: u64) {
        self.copies.report(self.source, phase, done, total);
    }

    /// The run is to stop: it was cancelled, or the copy was paused or set to live.
    pub fn stopped(&self) -> bool {
        let settings = self.copies.settings();
        self.ctx.is_some_and(CommandContext::is_cancelled)
            || settings.paused(self.source)
            || settings.mode(self.source) == CopyMode::Live
    }

    /// Does the work of the run until the run is to stop. The work then ends by itself at its
    /// next title; one that waits for a source, which can take minutes, is given up. None when
    /// it was.
    async fn unless_stopped(
        &self,
        work: impl Future<Output = Result<Option<String>>>,
    ) -> Result<Option<String>> {
        let mut work = std::pin::pin!(work);
        while !self.stopped() {
            if let Ok(ended) = tokio::time::timeout(LOOK_FOR_STOP, &mut work).await {
                return ended;
            }
        }
        tokio::time::timeout(ENDS_BY_ITSELF, work).await.unwrap_or(Ok(None))
    }
}

impl Gateway {
    /// The local copies.
    pub fn copies(&self) -> &Copies {
        &self.shared.copies
    }

    /// Fills or updates the copies that are due, or the one given whether due or not. Each
    /// copy is updated on its own, side by side with the others; one that is being updated
    /// already is left to that update. While one of them takes long, those that fall due in the
    /// meantime are updated too.
    pub async fn sync_copies(
        self: &Arc<Self>,
        only: Option<&str>,
        ctx: Option<&CommandContext>,
    ) -> Result<String> {
        use futures_util::StreamExt as _;
        let mut runs = futures_util::stream::FuturesUnordered::new();
        let mut running: HashSet<&'static str> = HashSet::new();
        // When each copy was started here, and with what: the key of its provider or the
        // address of its server. It is started again for new ones, or a day later.
        let mut started: HashMap<&'static str, (std::time::Instant, String)> = HashMap::new();
        let mut said: Vec<String> = Vec::new();
        loop {
            let settings = self.copies().settings();
            started.retain(|source, _| settings.mode(source) != CopyMode::Live && !settings.paused(source));
            for source in SOURCES.into_iter().filter(|source| only.is_none_or(|o| o == *source)) {
                if settings.mode(source) == CopyMode::Live
                    || settings.paused(source)
                    || running.contains(source)
                    || ctx.is_some_and(CommandContext::is_cancelled)
                {
                    continue;
                }
                let with = if source == "musicbrainz" {
                    settings.musicbrainz.server.clone()
                } else {
                    format!("{:?}", self.runtime(source).map(|r| r.credentials()).unwrap_or_default())
                };
                let lately = started.get(source).is_some_and(|(at, then)| {
                    *then == with && at.elapsed() < UPDATED_RECENTLY.to_std().unwrap_or_default()
                });
                if lately {
                    continue;
                }
                started.insert(source, (std::time::Instant::now(), with));
                running.insert(source);
                runs.push(async move { (source, self.sync_one(source, only.is_some(), ctx).await) });
            }
            if runs.is_empty() {
                break;
            }
            tokio::select! {
                Some((source, ended)) = runs.next() => {
                    running.remove(source);
                    // Paused and resumed since, it goes on at once.
                    if ended.stopped {
                        started.remove(source);
                    }
                    said.extend(ended.said);
                }
                () = tokio::time::sleep(LOOK_AGAIN) => {}
            }
        }
        Ok(if said.is_empty() { "No copy was due".into() } else { said.join("; ") })
    }

    async fn sync_one(
        self: &Arc<Self>,
        source: &'static str,
        asked: bool,
        ctx: Option<&CommandContext>,
    ) -> Ended {
        let copies = self.copies();
        let name = source_name(source);
        let mut stopped = false;
        if source == "musicbrainz" {
            // MusicBrainz's own server does the copying; what is left is to see that it answers.
            let settings = copies.settings().musicbrainz;
            let failure = musicbrainz::check(copies, &settings).await;
            return Ended { said: failure.map(|failure| format!("{name}: {failure}")), stopped };
        }
        let outcome: Result<Option<String>> = async {
            // Without the key there is nothing to read it with, which is no failure of the copy.
            if self.runtime(source).is_ok_and(|runtime| !runtime.configured()) {
                if let Some(store) = copies.existing(source).await {
                    store.clear_state("last_error").await?;
                }
                return Ok(asked.then(|| "it needs a key, and none is set".to_string()));
            }
            let store = copies.store(source).await?;
            let ready = store.state("ready").await?.is_some();
            let last: Option<DateTime<Utc>> =
                store.state("last_update").await?.and_then(|at| at.parse().ok());
            // Copies are updated once a day. A start of the application, or a change of the
            // settings, also runs the update: it goes on with a fill that is not finished and
            // catches up a day that was missed, and leaves alone a copy updated today.
            let due = !ready || last.is_none_or(|at| Utc::now() - at >= UPDATED_RECENTLY);
            if !asked && !due {
                return Ok(None);
            }
            {
                let mut running = copies.progress.lock().unwrap_or_else(|e| e.into_inner());
                if running.contains_key(source) {
                    return Ok(Some("already being updated".into()));
                }
                running.insert(source, CopyProgress { phase: "starting".into(), done: 0, total: 0 });
            }
            let running = Running { copies, source };
            let run = Run { copies, source, ctx };
            let started = Utc::now();
            // What went wrong before is not what is happening now.
            store.clear_state("last_error").await?;
            let outcome = match copies.room().await {
                Err(full) => Err(full),
                Ok(()) => {
                    let work = async {
                        match source {
                            "tmdb" => tmdb::sync(self, &store, &run).await,
                            "tvmaze" => tvmaze::sync(self, &store, &run).await,
                            _ => whole::sync(self, &store, &run).await,
                        }
                    };
                    run.unless_stopped(work).await
                }
            };
            drop(running);
            match outcome {
                Ok(Some(summary)) => {
                    store.set_state("ready", "1").await?;
                    store.set_state("last_update", &started.to_rfc3339()).await?;
                    store.clear_state("last_error").await?;
                    store.set_state("last_result", &summary).await?;
                    Ok(Some(summary))
                }
                // Stopped before the end: it goes on from where it was at the next run.
                Ok(None) => {
                    stopped = true;
                    Ok(Some("stopped; it goes on at the next update".into()))
                }
                Err(error) => {
                    store.set_state("last_error", &error.to_string()).await?;
                    Err(error)
                }
            }
        }
        .await;
        let said = match outcome {
            Ok(Some(said)) => Some(format!("{name}: {said}")),
            Ok(None) => None,
            Err(error) => Some(format!("{name}: {error}")),
        };
        Ended { said, stopped }
    }
}

/// When the settings of the copies or the keys of a provider change, a copy that was switched
/// on or can now be read starts filling at once, not at the next daily run. Copies updated today
/// are left alone by that run.
pub fn follow_settings(core: &mediarr_core::Core) {
    let mut events = core.events().subscribe();
    let commands = core.commands().clone();
    let resource = format!("settings/{}", <CopySettings as Section>::KEY);
    // A copy that waited for a key starts when the key is entered.
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                mediarr_core::events::Received::Event(event)
                    if event.resource == resource || event.resource == CREDENTIALS_EVENT =>
                {
                    let pushed = commands
                        .push(
                            SYNC,
                            serde_json::Value::Null,
                            mediarr_core::commands::Priority::Normal,
                            mediarr_core::commands::Trigger::System,
                        )
                        .await;
                    if let Err(error) = pushed {
                        tracing::warn!(%error, "the local metadata copies could not be started");
                    }
                }
                mediarr_core::events::Received::Closed => return,
                _ => {}
            }
        }
    });
}

/// Fills and updates the copies; scheduled daily, and at every start of the application.
#[derive(Debug)]
pub struct SyncCommand(pub Arc<Gateway>);

#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
struct SyncBody {
    #[serde(default)]
    source: Option<String>,
}

#[async_trait::async_trait]
impl CommandHandler for SyncCommand {
    fn name(&self) -> &'static str {
        SYNC
    }

    fn label(&self) -> String {
        "Update the local metadata copies".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        // Each copy keeps one update of its own at a time.
        Exclusivity::None
    }

    fn long_running(&self) -> bool {
        true
    }

    fn validate(&self, body: &serde_json::Value) -> std::result::Result<(), String> {
        let body: SyncBody = if body.is_null() {
            SyncBody::default()
        } else {
            serde_json::from_value(body.clone()).map_err(|e| e.to_string())?
        };
        match body.source.as_deref() {
            Some(source) if static_source(source).is_none() => Err(format!("{source} has no local copy")),
            _ => Ok(()),
        }
    }

    async fn run(
        &self,
        ctx: &CommandContext,
        body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let body: SyncBody = if body.is_null() {
            SyncBody::default()
        } else {
            serde_json::from_value(body).map_err(|e| e.to_string())?
        };
        self.0.sync_copies(body.source.as_deref(), Some(ctx)).await.map(Some).map_err(|e| e.to_string())
    }
}

/// A copy that is relied on and has fallen behind, or whose last update failed.
#[derive(Debug)]
pub struct CopyBehindCheck(pub Arc<Gateway>);

#[async_trait::async_trait]
impl HealthCheck for CopyBehindCheck {
    fn name(&self) -> &'static str {
        "metadata copies"
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let mut issues = Vec::new();
        for status in self.0.copies().statuses().await {
            if status.mode == CopyMode::Live {
                continue;
            }
            if status.source == "musicbrainz" {
                // What the server's failure says begins with whose it is.
                if let Some(error) = &status.last_error {
                    let mut said = error.chars();
                    let first = said.next().into_iter().flat_map(char::to_uppercase);
                    issues.push(HealthIssue::new(Level::Warning, first.chain(said).collect::<String>()));
                }
                continue;
            }
            if let Some(error) = &status.last_error {
                issues.push(HealthIssue::new(
                    Level::Warning,
                    format!("The local copy of {} could not be updated: {error}", status.name),
                ));
                continue;
            }
            let behind = status.last_update.is_some_and(|at| Utc::now() - at > BEHIND);
            if status.ready && behind && !status.paused {
                issues.push(HealthIssue::new(
                    Level::Warning,
                    format!("The local copy of {} has not been updated for a while", status.name),
                ));
            }
        }
        issues
    }
}

/// The text of a JSON answer, for an answer made here in the source's own shape.
pub(crate) fn body_of(value: &serde_json::Value) -> String {
    value.to_string()
}

/// Today's date at TMDB and TVmaze: their lists of changes go by UTC days.
pub(crate) fn today() -> chrono::NaiveDate {
    Utc::now().date_naive()
}
