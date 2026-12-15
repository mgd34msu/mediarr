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
//! asked of the source in either mode. Every copy is a database file of its own, in the
//! folder the settings name, so that it can be kept on another disk and thrown away whole.

mod musicbrainz;
mod tmdb;
mod tvmaze;
mod whole;

use std::collections::HashMap;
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
use crate::gateway::Gateway;
use mediarr_db::copy::Store;

/// The command that fills and updates the copies.
pub const SYNC: &str = "SyncMetadataCopies";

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
    /// Movies whose popularity in TMDB's daily export is at least this are copied whole; 0
    /// copies every movie. Others are kept once they are looked up.
    pub movie_min_popularity: f64,
    /// The same for series.
    pub series_min_popularity: f64,
    /// Adult titles are copied too.
    pub include_adult: bool,
    /// Hours between updates.
    pub update_hours: u32,
    /// The update does not run.
    pub paused: bool,
}

impl Default for TmdbCopy {
    fn default() -> Self {
        Self {
            mode: CopyMode::LocalFirst,
            movie_min_popularity: 3.0,
            series_min_popularity: 3.0,
            include_adult: false,
            update_hours: 24,
            paused: false,
        }
    }
}

/// The TVmaze copy.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TvmazeCopy {
    pub mode: CopyMode,
    /// Shows whose weight at TVmaze (0 to 100, how much they are followed) is at least this
    /// are copied whole, with their episodes; 0 copies every show. Every show is in the index.
    pub min_weight: u32,
    pub update_hours: u32,
    pub paused: bool,
}

impl Default for TvmazeCopy {
    fn default() -> Self {
        Self { mode: CopyMode::LocalFirst, min_weight: 0, update_hours: 24, paused: false }
    }
}

/// A source that is copied whole: TheXEM, the anime lists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct WholeCopy {
    pub mode: CopyMode,
    pub update_hours: u32,
    pub paused: bool,
}

impl Default for WholeCopy {
    fn default() -> Self {
        Self { mode: CopyMode::LocalOnly, update_hours: 24, paused: false }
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

fn check_hours(name: &str, hours: u32) -> std::result::Result<(), String> {
    if !(1..=24 * 30).contains(&hours) {
        return Err(format!("the {name} copy is updated every 1 to 720 hours"));
    }
    Ok(())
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
        for popularity in [self.tmdb.movie_min_popularity, self.tmdb.series_min_popularity] {
            if !popularity.is_finite() || !(0.0..=100_000.0).contains(&popularity) {
                return Err("the least popularity is a number from 0 up".into());
            }
        }
        if self.tvmaze.min_weight > 100 {
            return Err("the least weight of a TVmaze show is 0 to 100".into());
        }
        check_hours("TMDB", self.tmdb.update_hours)?;
        check_hours("TVmaze", self.tvmaze.update_hours)?;
        check_hours("TheXEM", self.thexem.update_hours)?;
        check_hours("anime list", self.animelists.update_hours)?;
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

    fn update_hours(&self, source: &str) -> Option<u32> {
        match source {
            "tmdb" => Some(self.tmdb.update_hours),
            "tvmaze" => Some(self.tvmaze.update_hours),
            "thexem" => Some(self.thexem.update_hours),
            "animelists" => Some(self.animelists.update_hours),
            _ => None,
        }
    }
}

/// What a copy said to a question.
#[derive(Debug)]
pub(crate) enum Answer {
    /// The answer, as the source gave it, and when it was read from the source.
    Body(String, DateTime<Utc>),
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
    server: Mutex<Option<(String, HttpClient)>>,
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
        let store = Store::open(&self.fs, &path).await?;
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
    }

    /// The client for the user's MusicBrainz server: guarded like every service of the
    /// user's, and in safe mode only read at its web service.
    pub(crate) fn server_client(&self, server: &str) -> Result<HttpClient> {
        let mut known = self.server.lock().unwrap_or_else(|e| e.into_inner());
        if let Some((at, client)) = known.as_ref()
            && at == server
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
        *known = Some((server.to_string(), client.clone()));
        Ok(client)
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
        // A copy that was never filled is not relied on.
        let relied_on = mode == CopyMode::LocalOnly && ready;
        let found = match provider {
            "tmdb" => tmdb::answer(&store, key, ready, relied_on).await,
            "tvmaze" => tvmaze::answer(&store, key, ready, relied_on).await,
            "thexem" | "animelists" => whole::answer(&store, key).await,
            _ => return Answer::Pass,
        };
        match found {
            Ok(Some(body)) => Answer::Body(body.0, body.1),
            Ok(None) if relied_on => {
                Answer::Missing(format!("{key} is not in the local copy of {}", source_name(provider)))
            }
            Ok(None) => Answer::Pass,
            Err(error) if relied_on => Answer::Failed(error),
            Err(error) => {
                tracing::warn!(provider, %error, "the local copy could not answer; the source is asked");
                Answer::Pass
            }
        }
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
            status.ready = !settings.musicbrainz.server.trim().is_empty();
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
        if let (Some(last), Some(hours)) = (status.last_update, settings.update_hours(source))
            && status.mode != CopyMode::Live
            && !status.paused
        {
            status.next_update = Some(last + chrono::Duration::hours(i64::from(hours)));
        }
        if let Ok((items, complete)) = store.item_count().await {
            status.items = items;
            status.complete_items = complete;
        }
        status.documents = store.doc_count().await.unwrap_or(0);
        status.size_bytes = store.size().await;
        status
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

/// What a fill or an update hands its work: where to report and when to stop.
pub(crate) struct Run<'a> {
    pub copies: &'a Copies,
    pub source: &'static str,
    pub ctx: Option<&'a CommandContext>,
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
}

impl Gateway {
    /// The local copies.
    pub fn copies(&self) -> &Copies {
        &self.shared.copies
    }

    /// Fills or updates the copies that are due, or the one given whether due or not. Each
    /// copy is updated on its own, side by side with the others; one that is being updated
    /// already is left to that update.
    pub async fn sync_copies(
        self: &Arc<Self>,
        only: Option<&str>,
        ctx: Option<&CommandContext>,
    ) -> Result<String> {
        let settings = self.copies().settings();
        let runs = SOURCES
            .into_iter()
            .filter(|source| only.is_none_or(|o| o == *source) && *source != "musicbrainz")
            .filter(|source| settings.mode(source) != CopyMode::Live && !settings.paused(source))
            .map(|source| self.sync_one(source, only.is_some(), ctx));
        let said: Vec<String> = futures_util::future::join_all(runs).await.into_iter().flatten().collect();
        Ok(if said.is_empty() { "No copy was due".into() } else { said.join("; ") })
    }

    async fn sync_one(
        self: &Arc<Self>,
        source: &'static str,
        asked: bool,
        ctx: Option<&CommandContext>,
    ) -> Option<String> {
        let copies = self.copies();
        let name = source_name(source);
        let outcome: Result<Option<String>> = async {
            let settings = copies.settings();
            let store = copies.store(source).await?;
            let ready = store.state("ready").await?.is_some();
            let last: Option<DateTime<Utc>> = store.state("last_update").await?.and_then(|at| at.parse().ok());
            let hours = i64::from(settings.update_hours(source).unwrap_or(24));
            let due = !ready || last.is_none_or(|at| Utc::now() - at >= chrono::Duration::hours(hours));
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
            let run = Run { copies, source, ctx };
            let started = Utc::now();
            let outcome = match source {
                "tmdb" => tmdb::sync(self, &store, &run).await,
                "tvmaze" => tvmaze::sync(self, &store, &run).await,
                _ => whole::sync(self, &store, &run).await,
            };
            copies.finish(source);
            match outcome {
                Ok(Some(summary)) => {
                    store.set_state("ready", "1").await?;
                    store.set_state("last_update", &started.to_rfc3339()).await?;
                    store.clear_state("last_error").await?;
                    store.set_state("last_result", &summary).await?;
                    Ok(Some(summary))
                }
                // Stopped before the end: it goes on from where it was at the next run.
                Ok(None) => Ok(Some("stopped; it goes on at the next update".into())),
                Err(error) => {
                    store.set_state("last_error", &error.to_string()).await?;
                    Err(error)
                }
            }
        }
        .await;
        match outcome {
            Ok(Some(said)) => Some(format!("{name}: {said}")),
            Ok(None) => None,
            Err(error) => Some(format!("{name}: {error}")),
        }
    }
}

/// Fills and updates the copies; scheduled every hour, each copy runs when it is due.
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

    async fn run(&self, ctx: &CommandContext, body: serde_json::Value) -> std::result::Result<Option<String>, String> {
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
            if status.mode == CopyMode::Live || status.source == "musicbrainz" {
                continue;
            }
            if let Some(error) = &status.last_error {
                issues.push(HealthIssue::new(
                    Level::Warning,
                    format!("The local copy of {} could not be updated: {error}", status.name),
                ));
                continue;
            }
            let hours = self.0.copies().settings().update_hours(&status.source).unwrap_or(24);
            let behind = status
                .last_update
                .is_some_and(|at| Utc::now() - at > chrono::Duration::hours(i64::from(hours) * 3));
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
