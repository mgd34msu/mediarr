//! Health checks: conditions that need the user's attention, shown on the status page.

use std::collections::BTreeMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use mediarr_fs::Fs;

use crate::commands::{CommandContext, CommandHandler, Exclusivity};
use crate::events::{Action, EventBus, Received};
use crate::root_folders::RootFolders;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Level {
    /// Worth knowing; nothing is wrong.
    Notice,
    Warning,
    Error,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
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

    /// Event resources after which the check runs again, for example `rootFolder`.
    fn triggers(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// What is wrong right now; empty when all is well.
    async fn check(&self) -> Vec<HealthIssue>;
}

struct Inner {
    events: EventBus,
    checks: RwLock<Vec<Arc<dyn HealthCheck>>>,
    results: RwLock<BTreeMap<&'static str, Vec<HealthIssue>>>,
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
        Self {
            inner: Arc::new(Inner {
                events,
                checks: RwLock::new(Vec::new()),
                results: RwLock::new(BTreeMap::new()),
                started: AtomicBool::new(false),
                stopping: AtomicBool::new(false),
            }),
        }
    }

    pub fn register(&self, check: Arc<dyn HealthCheck>) {
        self.inner.checks.write().unwrap_or_else(|e| e.into_inner()).push(check);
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
        let mut found = match tokio::spawn(async move { runner.check().await }).await {
            Ok(found) => found,
            Err(_) => {
                vec![HealthIssue::new(Level::Warning, format!("The health check {name} could not run"))]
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

    /// Runs every check and returns all issues.
    pub async fn run_all(&self) -> Vec<HealthIssue> {
        let mut changed = false;
        for check in self.checks() {
            changed |= self.run_check(&check).await;
        }
        let issues = self.issues();
        if changed {
            self.inner.events.publish("health", Action::Sync, None, &issues);
        }
        issues
    }

    /// Runs the checks that asked to be run again after a change to `resource`.
    pub async fn run_triggered_by(&self, resource: &str) {
        let mut changed = false;
        for check in self.checks() {
            if check.triggers().contains(&resource) {
                changed |= self.run_check(&check).await;
            }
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
            loop {
                let resource = match events.recv().await {
                    Received::Event(event) if event.resource != "health" => event.resource.clone(),
                    Received::Event(_) | Received::Skipped(_) => continue,
                    Received::Closed => return,
                };
                if health.inner.stopping.load(Ordering::SeqCst) {
                    return;
                }
                if health.checks().iter().any(|c| c.triggers().contains(&resource.as_str())) {
                    // Changes often come in bursts; let them settle and check once.
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    while events.try_recv().is_some() {}
                    health.run_triggered_by(&resource).await;
                }
            }
        });
    }

    pub fn shutdown(&self) {
        self.inner.stopping.store(true, Ordering::SeqCst);
    }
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
