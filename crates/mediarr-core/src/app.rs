//! The assembled application core: one value that owns the database, the gates and every
//! shared service, built the same way by the server and by tests.

use std::sync::Arc;
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_db::{Db, MigrationSet};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;

use crate::commands::CommandQueue;
use crate::config::Config;
use crate::error::Result;
use crate::events::EventBus;
use crate::health::{AppDataCheck, CHECK_HEALTH, CheckHealthCommand, Health, RootFolderCheck, SafeModeCheck};
use crate::housekeeping::{CommandHistoryJob, HOUSEKEEPING, HistorySettings, Housekeeping};
use crate::logs::{LogLayer, LogSettings, Logs, TRIM_LOGS, TrimLogsCommand};
use crate::media::library::Library;
use crate::media::{MediaModule, MediaRegistry};
use crate::root_folders::RootFolders;
use crate::scheduler::{Scheduler, TaskDefinition};
use crate::settings::SettingsStore;
use crate::tags::Tags;

/// Free space in the data directory below which a warning is raised.
const LOW_SPACE: u64 = 500 * 1024 * 1024;

/// How the background parts of the core run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Background {
    /// How often the scheduler looks for due tasks.
    pub scheduler_tick: Duration,
}

impl Default for Background {
    fn default() -> Self {
        Self { scheduler_tick: Duration::from_secs(30) }
    }
}

struct Inner {
    config: Config,
    db: Db,
    fs: Fs,
    http: HttpClient,
    events: EventBus,
    settings: SettingsStore,
    tags: Tags,
    registry: MediaRegistry,
    library: Library,
    root_folders: RootFolders,
    commands: CommandQueue,
    scheduler: Scheduler,
    health: Health,
    housekeeping: Housekeeping,
    logs: Logs,
    log_layer: LogLayer,
    started_at: DateTime<Utc>,
}

#[derive(Clone)]
pub struct Core {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Core {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Core")
            .field("config", &self.inner.config)
            .field("media_types", &self.inner.registry)
            .finish_non_exhaustive()
    }
}

impl Core {
    /// Opens the database, brings its schema up to date and builds every service. Nothing
    /// runs in the background until [`Core::start`].
    ///
    /// `fs` and `http` are the two gates; they must have been built from the same safe mode
    /// setting as `config`. `modules` are the media types this process serves.
    pub async fn open(
        config: Config,
        fs: Fs,
        http: HttpClient,
        modules: Vec<Arc<dyn MediaModule>>,
    ) -> Result<Self> {
        let registry = MediaRegistry::new(modules)?;
        let db = Db::connect(&config.database.to_db_config(), &fs).await?;
        let mut migrations = MigrationSet::new().extend(crate::migrations::all())?;
        for module in registry.modules() {
            migrations = migrations.extend(module.migrations())?;
        }
        db.migrate(migrations).await?;

        let events = EventBus::default();
        let settings = SettingsStore::load(db.clone(), events.clone()).await?;
        settings.register::<HistorySettings>();
        settings.register::<LogSettings>();
        let (log_layer, logs) = Logs::start(db.clone(), fs.clone(), events.clone(), settings.clone());
        let tags = Tags::new(db.clone(), events.clone());
        let library = Library::new(db.clone(), events.clone(), tags.clone(), registry.clone());
        let root_folders =
            RootFolders::new(db.clone(), fs.clone(), events.clone(), registry.clone(), library.clone());
        let commands = CommandQueue::new(db.clone(), events.clone(), config.workers);
        let scheduler = Scheduler::new(db.clone(), events.clone(), commands.clone());
        let health = Health::new(events.clone());
        let housekeeping = Housekeeping::default();

        health.register(Arc::new(SafeModeCheck { fs: fs.clone() }));
        health.register(Arc::new(AppDataCheck { fs: fs.clone(), low_space: LOW_SPACE }));
        health.register(Arc::new(RootFolderCheck(root_folders.clone())));
        housekeeping
            .register(Arc::new(CommandHistoryJob { commands: commands.clone(), settings: settings.clone() }));
        commands.register(Arc::new(CheckHealthCommand(health.clone())))?;
        commands.register(Arc::new(housekeeping.clone()))?;
        commands.register(Arc::new(TrimLogsCommand(logs.clone())))?;
        scheduler.register(
            TaskDefinition::every(CHECK_HEALTH, Duration::from_secs(6 * 3600))
                .min(Duration::from_secs(300))
                .at_start(),
        )?;
        scheduler.register(
            TaskDefinition::every(HOUSEKEEPING, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(3600)),
        )?;
        scheduler.register(
            TaskDefinition::every(TRIM_LOGS, Duration::from_secs(24 * 3600)).min(Duration::from_secs(3600)),
        )?;

        let core = Self {
            inner: Arc::new(Inner {
                config,
                db,
                fs,
                http,
                events,
                settings,
                tags,
                registry,
                library,
                root_folders,
                commands,
                scheduler,
                health,
                housekeeping,
                logs,
                log_layer,
                started_at: mediarr_db::now(),
            }),
        };
        for module in core.inner.registry.modules() {
            module.register_settings(&core.inner.settings);
            for handler in module.commands(&core) {
                core.inner.commands.register(handler)?;
            }
            for task in module.scheduled_tasks() {
                core.inner.scheduler.register(task)?;
            }
            for check in module.health_checks(&core) {
                core.inner.health.register(check);
            }
            for job in module.housekeeping(&core) {
                core.inner.housekeeping.register(job);
            }
        }
        Ok(core)
    }

    /// Starts the command queue, the scheduler and the health checks.
    pub async fn start(&self, background: &Background) -> Result<()> {
        self.inner.commands.start().await?;
        self.inner.scheduler.start(background.scheduler_tick).await?;
        self.inner.health.start();
        Ok(())
    }

    /// Stops background work, giving running commands up to `grace` to end, and closes the
    /// database.
    pub async fn shutdown(&self, grace: Duration) {
        self.inner.scheduler.shutdown();
        self.inner.health.shutdown();
        self.inner.commands.shutdown(grace).await;
        // Last, so that what the others reported while stopping is written too.
        self.inner.logs.shutdown().await;
        if let Err(e) = self.inner.db.close().await {
            tracing::warn!(error = %e, "the database did not close cleanly");
        }
    }

    pub fn config(&self) -> &Config {
        &self.inner.config
    }

    pub fn db(&self) -> &Db {
        &self.inner.db
    }

    /// The filesystem gate. In safe mode it refuses every change outside the data directory.
    pub fn fs(&self) -> &Fs {
        &self.inner.fs
    }

    /// The outbound HTTP client, behind the live-access guard.
    pub fn http(&self) -> &HttpClient {
        &self.inner.http
    }

    pub fn events(&self) -> &EventBus {
        &self.inner.events
    }

    pub fn settings(&self) -> &SettingsStore {
        &self.inner.settings
    }

    pub fn tags(&self) -> &Tags {
        &self.inner.tags
    }

    pub fn media_types(&self) -> &MediaRegistry {
        &self.inner.registry
    }

    pub fn library(&self) -> &Library {
        &self.inner.library
    }

    pub fn root_folders(&self) -> &RootFolders {
        &self.inner.root_folders
    }

    pub fn commands(&self) -> &CommandQueue {
        &self.inner.commands
    }

    pub fn scheduler(&self) -> &Scheduler {
        &self.inner.scheduler
    }

    pub fn health(&self) -> &Health {
        &self.inner.health
    }

    pub fn housekeeping(&self) -> &Housekeeping {
        &self.inner.housekeeping
    }

    /// The stored log: records in the database and the log files.
    pub fn logs(&self) -> &Logs {
        &self.inner.logs
    }

    /// What feeds the stored log. Nothing is recorded until the process adds this layer to
    /// its `tracing` subscriber; the core does not install it, because a process has one
    /// subscriber and may hold several cores (tests do).
    pub fn log_layer(&self) -> LogLayer {
        self.inner.log_layer.clone()
    }

    pub fn started_at(&self) -> DateTime<Utc> {
        self.inner.started_at
    }
}
