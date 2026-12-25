//! Health checks: conditions that need the user's attention, shown on the status page.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use mediarr_fs::Fs;
use tokio::time::Instant;

use crate::backups::{BACKUP_COMMAND, Backups};
use crate::commands::{CommandContext, CommandHandler, CommandQueue, Exclusivity, Status};
use crate::events::{Action, EventBus, Received};
use crate::media::library::Library;
use crate::root_folders::RootFolders;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Worth knowing; nothing is wrong.
    Notice,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct HealthIssue {
    /// Name of the check that reported it.
    pub source: String,
    pub level: Level,
    pub message: String,
}

impl HealthIssue {
    pub fn new(level: Level, message: impl Into<String>) -> Self {
        Self { source: String::new(), level, message: message.into() }
    }
}

#[async_trait::async_trait]
pub trait HealthCheck: Send + Sync + 'static {
    fn name(&self) -> &'static str;

    /// Event resources after which the check runs again, for example `rootFolder`. A name
    /// stands for what lies below it too: `settings` for every section of them.
    fn triggers(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// What is wrong right now; empty when all is well.
    async fn check(&self) -> Vec<HealthIssue>;

    /// Drops what it keeps from earlier rounds, so that the next one looks at everything anew.
    fn forget(&self) {}
}

/// How long a check may take unless the service was built with another limit. A check that
/// looks at a folder on a network share that has gone away can wait for it without end.
pub const CHECK_TIME_LIMIT: Duration = Duration::from_secs(60);

/// Checks run again once the changes they watch have stopped for this long. A refresh or an
/// import changes titles for hours, and a check over them reads the whole library.
const SETTLED: Duration = Duration::from_secs(5);

/// Changes that never pause are looked into after this long all the same.
const SETTLED_AT_MOST: Duration = Duration::from_secs(30);

/// The least time between the end of one such run and the start of the next.
const BETWEEN_ROUNDS: Duration = Duration::from_secs(10);

struct Inner {
    events: EventBus,
    checks: RwLock<Vec<Arc<dyn HealthCheck>>>,
    results: RwLock<BTreeMap<&'static str, Vec<HealthIssue>>>,
    /// How long one check may take before it is given up and reported.
    time_limit: Duration,
    started: AtomicBool,
    stopping: AtomicBool,
}

#[derive(Clone)]
pub struct Health {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Health {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Health").finish_non_exhaustive()
    }
}

impl Health {
    pub fn new(events: EventBus) -> Self {
        Self::with_time_limit(events, CHECK_TIME_LIMIT)
    }

    /// A health service whose checks may each take up to `time_limit`.
    pub fn with_time_limit(events: EventBus, time_limit: Duration) -> Self {
        Self {
            inner: Arc::new(Inner {
                events,
                checks: RwLock::new(Vec::new()),
                results: RwLock::new(BTreeMap::new()),
                time_limit,
                started: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
            }),
        }
    }

    /// Adds a check. Results are kept by name, so a second check under a name that is taken
    /// would overwrite the first one's at random; it is left out.
    pub fn register(&self, check: Arc<dyn HealthCheck>) {
        let mut checks = self.inner.checks.write().unwrap_or_else(|e| e.into_inner());
        if checks.iter().any(|registered| registered.name() == check.name()) {
            tracing::debug!(check = check.name(), "a second health check of this name was left out");
            return;
        }
        checks.push(check);
    }

    fn checks(&self) -> Vec<Arc<dyn HealthCheck>> {
        self.inner.checks.read().unwrap_or_else(|e| e.into_inner()).clone()
    }

    /// The issues found by the most recent run of every check, most severe first.
    pub fn issues(&self) -> Vec<HealthIssue> {
        let results = self.inner.results.read().unwrap_or_else(|e| e.into_inner());
        let mut all: Vec<HealthIssue> = results.values().flatten().cloned().collect();
        all.sort_by(|a, b| {
            b.level
                .cmp(&a.level)
                .then_with(|| a.source.cmp(&b.source))
                .then_with(|| a.message.cmp(&b.message))
        });
        all
    }

    async fn run_check(&self, check: &Arc<dyn HealthCheck>) -> bool {
        let name = check.name();
        // A check that fails must not hide the others, and must itself be visible.
        let runner = check.clone();
        let work = tokio::spawn(async move { runner.check().await });
        let stop = work.abort_handle();
        let limit = self.inner.time_limit;
        let mut found = match tokio::time::timeout(limit, work).await {
            Ok(Ok(found)) => found,
            Ok(Err(_)) => {
                vec![HealthIssue::new(Level::Warning, format!("The health check {name} could not run"))]
            }
            // A check that does not come back is itself something to know about, and must not
            // keep the other checks, or the next round, waiting.
            Err(_) => {
                stop.abort();
                vec![HealthIssue::new(
                    Level::Warning,
                    format!(
                        "The health check {name} did not finish within {}; what it looks at may be unreachable",
                        match limit.as_secs() {
                            0 | 1 => "a second".to_string(),
                            n => format!("{n} seconds"),
                        }
                    ),
                )]
            }
        };
        for issue in &mut found {
            issue.source = name.to_string();
        }
        let mut results = self.inner.results.write().unwrap_or_else(|e| e.into_inner());
        let changed = results.get(name) != Some(&found);
        results.insert(name, found);
        changed
    }

    /// Runs every check, none of them on what it kept from before, and returns all issues.
    pub async fn run_all(&self) -> Vec<HealthIssue> {
        for check in self.checks() {
            check.forget();
        }
        self.run_where(|_| true).await;
        self.issues()
    }

    /// Runs the checks `wanted` picks, each once, and announces the issues if they changed.
    /// The checks run side by side, each under the time limit, so the whole round takes no
    /// longer than the limit however many checks hang.
    async fn run_where(&self, wanted: impl Fn(&Arc<dyn HealthCheck>) -> bool) {
        let rounds: Vec<_> = self
            .checks()
            .into_iter()
            .filter(|check| wanted(check))
            .map(|check| {
                let health = self.clone();
                tokio::spawn(async move { health.run_check(&check).await })
            })
            .collect();
        let mut changed = false;
        for round in rounds {
            changed |= round.await.unwrap_or(false);
        }
        if changed {
            self.inner.events.publish("health", Action::Sync, None, &self.issues());
        }
    }

    /// Starts re-running checks when the resources they watch change.
    pub fn start(&self) {
        if self.inner.started.swap(true, Ordering::SeqCst) {
            return;
        }
        let health = self.clone();
        let mut events = self.inner.events.subscribe();
        tokio::spawn(async move {
            let mut burst = Burst::default();
            // When the first and the latest change that no check has seen yet came.
            let mut unseen: Option<(Instant, Instant)> = None;
            let mut round: Option<tokio::task::JoinHandle<()>> = None;
            let mut not_before = Instant::now();
            loop {
                let due =
                    unseen.map(|(first, last)| (last + SETTLED).min(first + SETTLED_AT_MOST).max(not_before));
                // Events are taken while checks run, so that none is missed however long
                // they take.
                tokio::select! {
                    received = events.recv() => {
                        let Some(concerns) = burst.take(received, &health.checks()) else { return };
                        if concerns {
                            let now = Instant::now();
                            unseen = Some((unseen.map_or(now, |(first, _)| first), now));
                        }
                    }
                    () = tokio::time::sleep_until(due.unwrap_or(not_before)),
                        if due.is_some() && round.is_none() =>
                    {
                        let changes = std::mem::take(&mut burst);
                        unseen = None;
                        let health = health.clone();
                        round = Some(tokio::spawn(async move {
                            health.run_where(|check| changes.triggers(check)).await;
                        }));
                    }
                    () = async {
                        if let Some(running) = round.as_mut() {
                            let _ = running.await;
                        }
                    }, if round.is_some() => {
                        round = None;
                        not_before = Instant::now() + BETWEEN_ROUNDS;
                    }
                }
                if health.inner.stopping.load(Ordering::SeqCst) {
                    return;
                }
            }
        });
    }

    pub fn shutdown(&self) {
        self.inner.stopping.store(true, Ordering::SeqCst);
    }
}

/// What changed since the checks last ran.
#[derive(Default)]
struct Burst {
    resources: std::collections::BTreeSet<String>,
    /// Events were missed, so anything may have changed.
    unknown: bool,
}

impl Burst {
    /// Notes what was received and says whether one of `checks` is concerned by it; `None`
    /// once there will be no more events.
    fn take(&mut self, received: Received, checks: &[Arc<dyn HealthCheck>]) -> Option<bool> {
        match received {
            // The health service's own announcements are not changes to check after.
            Received::Event(event) if event.resource == "health" => Some(false),
            Received::Event(event) => {
                let concerns =
                    checks.iter().any(|check| check.triggers().iter().any(|w| covers(w, &event.resource)));
                if concerns {
                    self.resources.insert(event.resource.clone());
                }
                Some(concerns)
            }
            Received::Skipped(_) => {
                self.unknown = true;
                Some(true)
            }
            Received::Closed => None,
        }
    }

    fn triggers(&self, check: &Arc<dyn HealthCheck>) -> bool {
        let watched = check.triggers();
        !watched.is_empty()
            && (self.unknown || watched.iter().any(|w| self.resources.iter().any(|r| covers(w, r))))
    }
}

/// Whether a change to `resource` is one to what `watched` names: that resource, or one below
/// it, as `settings/proxy` is below `settings`.
fn covers(watched: &str, resource: &str) -> bool {
    resource.strip_prefix(watched).is_some_and(|rest| rest.is_empty() || rest.starts_with('/'))
}

/// The command that runs every health check; scheduled and available by hand.
#[derive(Debug)]
pub struct CheckHealthCommand(pub Health);

pub const CHECK_HEALTH: &str = "CheckHealth";

#[async_trait::async_trait]
impl CommandHandler for CheckHealthCommand {
    fn name(&self) -> &'static str {
        CHECK_HEALTH
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let issues = self.0.run_all().await;
        Ok(Some(match issues.len() {
            0 => "No issues".to_string(),
            1 => "1 issue".to_string(),
            n => format!("{n} issues"),
        }))
    }
}

/// Reports root folders that are missing or cannot be read.
#[derive(Debug)]
pub struct RootFolderCheck(pub RootFolders);

#[async_trait::async_trait]
impl HealthCheck for RootFolderCheck {
    fn name(&self) -> &'static str {
        "RootFolderCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["rootFolder"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        match self.0.list(None).await {
            Ok(folders) => folders
                .into_iter()
                .filter(|f| !f.accessible)
                .map(|f| {
                    HealthIssue::new(
                        Level::Error,
                        format!("Root folder {} is missing or cannot be read", f.path),
                    )
                })
                .collect(),
            Err(e) => {
                vec![HealthIssue::new(Level::Warning, format!("Root folders could not be checked: {e}"))]
            }
        }
    }
}

/// Reports a data directory that cannot be written or is nearly full.
#[derive(Debug)]
pub struct AppDataCheck {
    pub fs: Fs,
    /// Free space below which a warning is raised, in bytes.
    pub low_space: u64,
}

#[async_trait::async_trait]
impl HealthCheck for AppDataCheck {
    fn name(&self) -> &'static str {
        "AppDataCheck"
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let dir: PathBuf = self.fs.app_data().to_path_buf();
        let mut issues = Vec::new();
        let probe = dir.join(format!(".write-test-{}", std::process::id()));
        let writable = self.fs.write(&probe, b"").await.is_ok();
        let _ = self.fs.remove_file(&probe).await;
        if !writable {
            issues.push(HealthIssue::new(
                Level::Error,
                format!(
                    "The data directory {} is not writable; settings, logs and backups cannot be saved",
                    dir.display()
                ),
            ));
        }
        if let Ok(space) = self.fs.disk_space(&dir).await
            && space.free < self.low_space
        {
            issues.push(HealthIssue::new(
                Level::Warning,
                format!(
                    "The data directory {} has only {} MiB free",
                    dir.display(),
                    space.free / (1024 * 1024)
                ),
            ));
        }
        issues
    }
}

/// Makes safe mode visible wherever health is shown.
#[derive(Debug)]
pub struct SafeModeCheck {
    pub fs: Fs,
}

#[async_trait::async_trait]
impl HealthCheck for SafeModeCheck {
    fn name(&self) -> &'static str {
        "SafeModeCheck"
    }

    async fn check(&self) -> Vec<HealthIssue> {
        if !self.fs.safe_mode() {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Notice,
            "Safe mode is on: files, download clients and media servers are read-only",
        )]
    }
}

/// Root folders on a filesystem mounted read-only: nothing can be imported, renamed or
/// deleted there (upstream's MountCheck).
#[derive(Debug)]
pub struct MountCheck {
    pub fs: Fs,
    pub root_folders: RootFolders,
}

#[async_trait::async_trait]
impl HealthCheck for MountCheck {
    fn name(&self) -> &'static str {
        "MountCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["rootFolder"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(folders) = self.root_folders.list(None).await else { return Vec::new() };
        let mut found: Vec<String> = Vec::new();
        for folder in folders.into_iter().filter(|f| f.accessible) {
            if let Some(mount) = self.fs.read_only_mount(std::path::Path::new(&folder.path)).await {
                found.push(format!("{} ({})", mount.display(), folder.path));
            }
        }
        found.dedup();
        if found.is_empty() {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Error,
            format!("These root folders are on a filesystem mounted read-only: {}", found.join(", ")),
        )]
    }
}

/// A recycle bin that is a folder of the library, contains one or lies in the folder of a
/// title, such as that of a season. In a bin the clean-up deletes what is old, whatever it is.
/// The settings refuse such a folder; this finds one that was stored before they did, that came
/// with an import, or that a title moved to.
#[derive(Debug)]
pub struct RecycleBinPlaceCheck {
    pub root_folders: RootFolders,
    pub library: Library,
}

impl RecycleBinPlaceCheck {
    async fn problem(&self) -> crate::error::Result<Option<String>> {
        let Some(bin) = self.root_folders.recycle_bin() else { return Ok(None) };
        if let Some(refusal) = self.root_folders.recycle_bin_refusal(&bin).await? {
            return Ok(Some(format!("No file can be deleted, or replaced by a better one: {refusal}")));
        }
        let related = self.library.folders_related(&bin, |_, _| false).await?;
        Ok(related.first().map(|other| {
            format!(
                "The recycle bin {} {} {}, the folder of {}. What is emptied or cleaned out of the bin is \
                 deleted for good, and there it could be files of the library; choose another folder for it",
                bin.display(),
                other.relation,
                other.path,
                other.title
            )
        }))
    }
}

#[async_trait::async_trait]
impl HealthCheck for RecycleBinPlaceCheck {
    fn name(&self) -> &'static str {
        "RecycleBinPlaceCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["rootFolder", "settings/mediaManagement"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        match self.problem().await {
            Ok(None) => Vec::new(),
            Ok(Some(problem)) => vec![HealthIssue::new(Level::Error, problem)],
            Err(e) => {
                vec![HealthIssue::new(Level::Warning, format!("The recycle bin could not be checked: {e}"))]
            }
        }
    }
}

/// A service in the read-only services file whose name has no address at the moment. Until it
/// has one, nothing but the listed services is contacted, so searches, metadata and downloads
/// stand still.
#[derive(Debug)]
pub struct ReadOnlyServicesCheck {
    pub http: mediarr_http::HttpClient,
}

#[async_trait::async_trait]
impl HealthCheck for ReadOnlyServicesCheck {
    fn name(&self) -> &'static str {
        "ReadOnlyServicesCheck"
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let names = self.http.policy().unresolved_protected().await;
        if names.is_empty() {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Error,
            format!(
                "The address of a service in the read-only services file cannot be looked up: {}. Until it \
                 can, Mediarr contacts nothing but the services listed there, because it could not tell \
                 another address from this one",
                names.join(", ")
            ),
        )]
    }
}

/// A restore that the start could not put in place. Registered only by such a start.
#[derive(Debug)]
pub struct RestoreWaitingCheck {
    pub backups: Backups,
    /// The backup, and why the start could not restore it.
    pub backup: String,
    pub reason: String,
}

#[async_trait::async_trait]
impl HealthCheck for RestoreWaitingCheck {
    fn name(&self) -> &'static str {
        "RestoreWaitingCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["backup"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        // Cancelled, or replaced by another restore: nothing to report any more.
        match self.backups.pending_restore().await {
            Ok(Some(pending)) if pending.backup == self.backup => vec![HealthIssue::new(
                Level::Error,
                format!(
                    "The backup {} has not been restored: {}. Mediarr runs on the database as it was. The \
                     restore is tried again at every start; cancel it under System, Backups if it is no \
                     longer wanted",
                    self.backup, self.reason
                ),
            )],
            _ => Vec::new(),
        }
    }
}

/// Scheduled backups that are not being made: the last one failed, or none can be made.
#[derive(Debug)]
pub struct BackupCheck {
    pub backups: Backups,
    pub commands: CommandQueue,
}

#[async_trait::async_trait]
impl HealthCheck for BackupCheck {
    fn name(&self) -> &'static str {
        "BackupCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["backup", "settings/backup"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let warning = |message: String| vec![HealthIssue::new(Level::Warning, message)];
        if let Some(why) = self.backups.why_none_are_made() {
            return warning(why);
        }
        let Ok(Some(last)) = self.commands.last_ended(BACKUP_COMMAND).await else { return Vec::new() };
        if last.status != Status::Failed {
            return Vec::new();
        }
        // A backup made by hand since then shows that backups work again.
        let made_since =
            self.backups.list().await.is_ok_and(|all| {
                all.iter().any(|backup| last.ended_at.is_some_and(|ended| backup.time > ended))
            });
        if made_since {
            return Vec::new();
        }
        warning(format!("The last scheduled backup failed: {}", last.message.unwrap_or_default()))
    }
}

/// A SQLite library too old for the statements Mediarr sends (upstream's SqliteVersionCheck).
#[derive(Debug)]
pub struct SqliteVersionCheck {
    pub db: mediarr_db::Db,
}

/// The oldest SQLite the database layer works with.
const SQLITE_SUPPORTED: (u32, u32, u32) = (3, 9, 0);

#[async_trait::async_trait]
impl HealthCheck for SqliteVersionCheck {
    fn name(&self) -> &'static str {
        "SqliteVersionCheck"
    }

    async fn check(&self) -> Vec<HealthIssue> {
        if self.db.backend() != mediarr_db::Backend::Sqlite {
            return Vec::new();
        }
        let Ok(version) = self.db.server_version().await else { return Vec::new() };
        let mut parts = version.trim().split('.').map(|p| p.parse::<u32>().unwrap_or(0));
        let found = (parts.next().unwrap_or(0), parts.next().unwrap_or(0), parts.next().unwrap_or(0));
        if found >= SQLITE_SUPPORTED {
            return Vec::new();
        }
        vec![HealthIssue::new(
            Level::Error,
            format!(
                "SQLite {version} is not supported; {}.{}.{} or later is needed",
                SQLITE_SUPPORTED.0, SQLITE_SUPPORTED.1, SQLITE_SUPPORTED.2
            ),
        )]
    }
}

/// A message the packager of this build left for its users (upstream's
/// PackageGlobalMessageCheck): `MEDIARR_PACKAGE_MESSAGE`, set when the package is built or in
/// the environment Mediarr runs in. A message starting `Error:` or `Warn:` is shown at that
/// level, any other as a notice.
#[derive(Debug, Default)]
pub struct PackageMessageCheck;

#[async_trait::async_trait]
impl HealthCheck for PackageMessageCheck {
    fn name(&self) -> &'static str {
        "PackageGlobalMessageCheck"
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let message = std::env::var("MEDIARR_PACKAGE_MESSAGE")
            .ok()
            .or_else(|| option_env!("MEDIARR_PACKAGE_MESSAGE").map(str::to_string))
            .unwrap_or_default();
        let message = message.trim();
        if message.is_empty() {
            return Vec::new();
        }
        let (level, text) = if let Some(rest) = message.strip_prefix("Error:") {
            (Level::Error, rest)
        } else if let Some(rest) = message.strip_prefix("Warn:") {
            (Level::Warning, rest)
        } else {
            (Level::Notice, message)
        };
        vec![HealthIssue::new(level, format!("From the packager: {}", text.trim()))]
    }
}
