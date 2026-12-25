//! The assembled application core: one value that owns the database, the gates and every
//! shared service, built the same way by the server and by tests.

use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_db::sea_orm::EntityTrait;
use mediarr_db::{Db, MigrationSet};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;

use crate::backups::{BackupSettings, Backups, StartupRestore};
use crate::commands::CommandQueue;
use crate::config::Config;
use crate::entity::root_folder;
use crate::error::{Error, Result};
use crate::events::EventBus;
use crate::events::Received;
use crate::extension::{Declarations, Extension};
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

/// How often the stop asks whether the database is there at all while it waits for something to be
/// written there, and how long that answer may take. All of it together has to fit
/// between the time the server gives running commands (35 seconds) and the 45 seconds after which
/// Docker and systemd end the process by force.
const ASK_AFTER: Duration = Duration::from_secs(1);
const ANSWERS_WITHIN: Duration = Duration::from_secs(2);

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
    backups: Backups,
    files: crate::files::MediaFiles,
    history: crate::history::History,
    recycle: crate::recycle::RecycleBin,
    filters: crate::filters::CustomFilters,
    auto_tags: crate::auto_tags::AutoTagging,
    analyzer: crate::media_info::MediaAnalyzer,
    lifecycle: crate::host::Lifecycle,
    tokens: crate::tokens::TokenCipher,
    /// What extensions offer to the rest of the process, by type.
    provided: std::sync::Mutex<Declarations>,
    /// Tasks that follow events for as long as the core runs; ended at shutdown.
    followers: std::sync::Mutex<Vec<tokio::task::AbortHandle>>,
    /// What makes this process the only one on its data directory and database; let go of
    /// when the core is closed.
    instance: tokio::sync::Mutex<Option<Instance>>,
    /// See [`Core::closing`].
    closing: AtomicBool,
    started_at: DateTime<Utc>,
}

/// The locks that make this process the only one working on a data directory and on a
/// database.
struct Instance {
    data_dir: mediarr_fs::FileLock,
    database: mediarr_db::InstanceLock,
}

impl Instance {
    async fn release(self) {
        self.database.release().await;
        drop(self.data_dir);
    }
}

/// Takes the data directory and the database for this process, or says who has them. Nothing
/// but the lock file is created, and nothing in the database is read.
async fn hold_instance(fs: &Fs, database: &mediarr_db::DbConfig) -> Result<Instance> {
    let lock = fs.app_data().join(mediarr_fs::INSTANCE_LOCK);
    let data_dir = match fs.lock_exclusive(&lock).await {
        Ok(held) => held,
        Err(e) if e.io_kind() == Some(std::io::ErrorKind::WouldBlock) => {
            return Err(Error::AlreadyRunning(format!(
                "the data directory {} is in use by another Mediarr process (its lock file {} is held); \
             stop that one first, or give this one a data directory of its own",
                fs.app_data().display(),
                lock.display()
            )));
        }
        Err(e) => return Err(e.into()),
    };
    let database = match mediarr_db::lock_instance(database, fs).await {
        Ok(held) => held,
        Err(mediarr_db::Error::InUse(who)) => {
            return Err(Error::AlreadyRunning(format!(
                "{who}; stop that one first, or give this one a database of its own"
            )));
        }
        Err(e) => return Err(e.into()),
    };
    Ok(Instance { data_dir, database })
}

/// `restored` is the restore that just put this database in place, when one did: the backup
/// and where the database it replaced is kept.
fn marked_database(
    fs: &Fs,
    database: &mediarr_db::DbConfig,
    restored: Option<&(String, Option<PathBuf>)>,
) -> Error {
    let changed = match restored {
        None => "Nothing was changed.".to_string(),
        Some((backup, None)) => format!("It is the backup {backup}, which was just restored."),
        Some((backup, Some(previous))) => format!(
            "It is the backup {backup}, which was just restored; the database it replaced is kept as {}.",
            previous.display()
        ),
    };
    Error::SafeModeRequired(format!(
        "the database {} holds data imported from real installs and carries the safe-mode mark, \
             but safe mode is not on here; {}. {changed} \
             (Only the lift-safe-mode command, run by you on the stopped application, takes the mark away.)",
        database.describe(),
        start_in_safe_mode(fs, database)
    ))
}

/// What to do to open a marked database: safe mode opens it only inside the data directory, and
/// whoever has to move it is told so before the next start says it.
fn start_in_safe_mode(fs: &Fs, database: &mediarr_db::DbConfig) -> String {
    match database {
        mediarr_db::DbConfig::Sqlite { path } if !fs.database_fits_safe_mode(path).unwrap_or(true) => {
            format!(
                "move the database into the data directory {} and start with its new path and with safe mode on",
                fs.app_data().display()
            )
        }
        _ => "start with safe mode on".to_string(),
    }
}

/// Refuses to go on when the data is marked for safe mode and the filesystem gate is not in
/// safe mode. The mark is a property of the data: it is looked for in the database, and for a
/// SQLite database also beside its file, which may lie in a data directory other than the one
/// this process was given.
async fn require_safe_mode_where_marked(fs: &Fs, database: &mediarr_db::DbConfig) -> Result<()> {
    if fs.safe_mode() {
        return Ok(());
    }
    if let mediarr_db::DbConfig::Sqlite { path } = database {
        let file = fs.database_file(path)?;
        if let Some(folder) = file.parent() {
            let mark = folder.join(mediarr_fs::SAFE_MODE_MARKER);
            // Anything but a plain "there is none" counts as a mark.
            let none = matches!(
                fs.metadata(&mark).await,
                Err(e) if e.io_kind() == Some(std::io::ErrorKind::NotFound)
            );
            if !none {
                return Err(Error::SafeModeRequired(format!(
                    "the database {} lies in a data directory that carries the safe-mode mark ({}), \
             but safe mode is not on here; start with {} as the data directory, where safe mode is \
             on by itself. Nothing was changed. \
             (Only the lift-safe-mode command, run by you on the stopped application, takes the mark away.)",
                    file.display(),
                    mark.display(),
                    folder.display()
                )));
            }
        }
    }
    if mediarr_db::safe_mode_marked(database, fs).await? {
        return Err(marked_database(fs, database, None));
    }
    Ok(())
}

/// Says that safe mode would not open the database, when it would not: a SQLite file outside
/// the data directory, or one that is a link. `what_to_do` ends the sentence.
fn check_database_fits_safe_mode(fs: &Fs, database: &mediarr_db::DbConfig, what_to_do: &str) -> Result<()> {
    if let mediarr_db::DbConfig::Sqlite { path } = database
        && !fs.database_fits_safe_mode(path)?
    {
        return Err(Error::conflict(format!(
            "the database {} is not a file of its own inside the data directory {}, and safe mode \
             changes nothing outside that directory; {what_to_do}",
            path.display(),
            fs.app_data().display()
        )));
    }
    Ok(())
}

/// The migrations of this build, the core's, then each module's, then each extension's, in
/// the order they are applied.
fn migration_set(registry: &MediaRegistry, extensions: &[Arc<dyn Extension>]) -> Result<MigrationSet> {
    let mut migrations = MigrationSet::new().extend(crate::migrations::all())?;
    for module in registry.modules() {
        migrations = migrations.extend(module.migrations())?;
    }
    for extension in extensions {
        migrations = migrations.extend(extension.migrations())?;
    }
    Ok(migrations)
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
        Self::open_with(config, fs, http, modules, Vec::new()).await
    }

    /// As [`Core::open`], with the parts of the application that are not media types. Each is
    /// attached, in the order given, after the media types have registered what they run.
    pub async fn open_with(
        config: Config,
        fs: Fs,
        http: HttpClient,
        modules: Vec<Arc<dyn MediaModule>>,
        extensions: Vec<Arc<dyn Extension>>,
    ) -> Result<Self> {
        let registry = MediaRegistry::new(modules)?;
        let database = config.database.to_db_config();
        if fs.safe_mode() {
            // The filesystem gate would refuse it, too, but without saying what can be done.
            check_database_fits_safe_mode(
                &fs,
                &database,
                if fs.data_dir_marked() {
                    "move the database into the data directory and start with its new path. (The data \
                     directory carries the safe-mode mark, which only the lift-safe-mode command, run by \
                     you on the stopped application, takes away.)"
                } else {
                    "move the database into the data directory and start with its new path. (If it holds \
                     no data imported from real installs, it can also stay where it is and be opened \
                     without safe mode. One that does carries the safe-mode mark, which only the \
                     lift-safe-mode command, run by you on the stopped application, takes away.)"
                },
            )?;
        }
        // Before anything is read or changed: this process must be the only one working on
        // the data directory and on the database, and data that carries the safe-mode mark
        // is opened in safe mode or not at all.
        let instance = hold_instance(&fs, &database).await?;
        require_safe_mode_where_marked(&fs, &database).await?;
        // A restore asked for before the last stop takes effect now, before anything reads
        // the database it replaces.
        // The restore that was just put in place, and where the database before it is.
        let mut restored = None;
        // A restore that could not be put in place and still waits, with the reason.
        let mut waiting = None;
        match Backups::apply_pending_restore(&fs, &database).await? {
            StartupRestore::Nothing => {}
            StartupRestore::Applied { backup, previous } => {
                restored = Some((backup.clone(), previous.clone()));
                tracing::warn!(
                    %backup,
                    kept = ?previous,
                    "the database was replaced by the restored backup; the one it replaced was kept"
                );
            }
            StartupRestore::NothingStaged { backup } => {
                tracing::warn!(%backup, "a restore was asked for, but its data was gone; nothing was changed");
            }
            StartupRestore::Discarded { backup, reason } => {
                tracing::error!(%backup, %reason, "the restore that was waiting could not be used; nothing was changed");
            }
            StartupRestore::Deferred { backup, reason } => {
                tracing::error!(%backup, %reason, "the restore that is waiting could not be put in place; starting on the database as it was");
                waiting = Some((backup, reason));
            }
        }
        let db = Db::connect(&database, &fs).await?;
        // Asked again of the database that is now open: a restore may just have put a marked
        // one in its place.
        if db.safe_mode_marked().await? && !fs.safe_mode() {
            let refusal = marked_database(&fs, &database, restored.as_ref());
            if let Err(e) = db.close().await {
                tracing::warn!(error = %e, "the database did not close cleanly");
            }
            return Err(refusal);
        }
        db.migrate(migration_set(&registry, &extensions)?).await?;
        // A data directory marked before the mark was also kept in the database, or marked
        // by hand, marks its database: from here on the data is marked wherever it goes.
        if fs.data_dir_marked() {
            db.mark_safe_mode().await?;
        }
        if restored.is_some() {
            // The backup brought the command queue of its own moment with it; none of that
            // is carried on.
            CommandQueue::end_unfinished_from_backup(&db).await?;
        }

        let events = EventBus::default();
        let settings = SettingsStore::load(db.clone(), events.clone()).await?;
        settings.register::<HistorySettings>();
        settings.register::<LogSettings>();
        let (log_layer, logs) = Logs::start(db.clone(), fs.clone(), events.clone(), settings.clone());
        settings.register::<BackupSettings>();
        settings.register::<crate::proxy::ProxySettings>();
        settings.register::<crate::proxy::NetworkSettings>();
        settings.register::<crate::media_settings::MediaManagementSettings>();
        settings.register::<crate::host::HostSettings>();
        settings.register::<crate::host::UiSettings>();
        settings.register::<crate::tokens::TokenEncryptionSettings>();
        crate::host::apply_host_settings(&settings.get());
        mediarr_http::set_general_proxy(settings.get::<crate::proxy::ProxySettings>().outbound());
        mediarr_http::set_network_options(settings.get::<crate::proxy::NetworkSettings>().options());
        let commands = CommandQueue::new(db.clone(), events.clone(), config.workers);
        let backups = {
            let (registry, extensions) = (registry.clone(), extensions.clone());
            let (db, fs, settings, events) = (db.clone(), fs.clone(), settings.clone(), events.clone());
            Backups::new(db, fs, settings, events, commands.clone(), move || {
                // The same set was built, and found sound, when the database was opened. Should
                // it not build now, an empty set makes every backup unfit to restore, which
                // is the safe answer.
                migration_set(&registry, &extensions).unwrap_or_else(|error| {
                    tracing::error!(%error, "the list of migrations could not be built");
                    MigrationSet::new()
                })
            })
        };
        let tags = Tags::new(db.clone(), events.clone());
        let folders = crate::folders::Folders::new(fs.clone());
        let library =
            Library::new(db.clone(), folders.clone(), events.clone(), tags.clone(), registry.clone());
        let root_folders = RootFolders::new(
            db.clone(),
            fs.clone(),
            folders.clone(),
            settings.clone(),
            events.clone(),
            registry.clone(),
            library.clone(),
        );
        let scheduler = Scheduler::new(db.clone(), events.clone(), commands.clone());
        let health = Health::new(events.clone());
        let housekeeping = Housekeeping::default();
        let files = crate::files::MediaFiles::new(db.clone(), events.clone());
        let history = crate::history::History::new(db.clone(), events.clone());
        let recycle = crate::recycle::RecycleBin::new(
            fs.clone(),
            folders,
            settings.clone(),
            root_folders.clone(),
            library.clone(),
        );
        let filters = crate::filters::CustomFilters::new(db.clone(), events.clone());
        let auto_tags = crate::auto_tags::AutoTagging::new(db.clone(), events.clone());
        let analyzer = crate::media_info::MediaAnalyzer::new(fs.clone());
        let lifecycle = crate::host::Lifecycle::default();
        let tokens = crate::tokens::TokenCipher::new(fs.clone());

        health.register(Arc::new(SafeModeCheck { fs: fs.clone() }));
        health.register(Arc::new(AppDataCheck { fs: fs.clone(), low_space: LOW_SPACE }));
        health.register(Arc::new(RootFolderCheck(root_folders.clone())));
        health.register(Arc::new(crate::health::MountCheck {
            fs: fs.clone(),
            root_folders: root_folders.clone(),
        }));
        health.register(Arc::new(crate::health::RecycleBinPlaceCheck {
            root_folders: root_folders.clone(),
            library: library.clone(),
        }));
        health.register(Arc::new(crate::health::ReadOnlyServicesCheck { http: http.clone() }));
        health.register(Arc::new(crate::health::SqliteVersionCheck { db: db.clone() }));
        if let Some((backup, reason)) = waiting {
            health.register(Arc::new(crate::health::RestoreWaitingCheck {
                backups: backups.clone(),
                backup,
                reason,
            }));
        }
        health.register(Arc::new(crate::health::PackageMessageCheck));
        health.register(Arc::new(crate::health::BackupCheck {
            backups: backups.clone(),
            commands: commands.clone(),
        }));
        housekeeping
            .register(Arc::new(CommandHistoryJob { commands: commands.clone(), settings: settings.clone() }));
        housekeeping.register(Arc::new(crate::tags::UnusedTagsJob(tags.clone())));
        housekeeping.register(Arc::new(crate::housekeeping::MetadataFilesJob(db.clone())));
        housekeeping.register(Arc::new(crate::housekeeping::LibraryOrphansJob(db.clone())));
        tags.held_in("auto_tag", "tags");
        tags.held_in("auto_tag", "specifications");
        commands.register(Arc::new(CheckHealthCommand(health.clone())))?;
        commands.register(Arc::new(housekeeping.clone()))?;
        commands.register(Arc::new(TrimLogsCommand(logs.clone())))?;
        commands.register(Arc::new(crate::logs::DeleteLogFilesCommand(logs.clone())))?;
        for what in [crate::host::StopRequest::Restart, crate::host::StopRequest::Shutdown] {
            commands
                .register(Arc::new(crate::host::LifecycleCommand { lifecycle: lifecycle.clone(), what }))?;
        }
        commands.register(backups.command())?;
        commands.register(Arc::new(crate::recycle::CleanUpRecycleBinCommand(recycle.clone())))?;
        commands.register(Arc::new(crate::recycle::EmptyRecycleBinCommand(recycle.clone())))?;
        housekeeping
            .register(Arc::new(HistoryOrphansJob { history: history.clone(), library: library.clone() }));
        scheduler.register(
            TaskDefinition::every(crate::recycle::CLEAN_UP_RECYCLE_BIN, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(3600)),
        )?;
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
        scheduler.register(backups.task())?;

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
                backups,
                files,
                history,
                recycle,
                filters,
                auto_tags,
                analyzer,
                lifecycle,
                tokens,
                provided: std::sync::Mutex::new(Declarations::new()),
                followers: std::sync::Mutex::new(Vec::new()),
                instance: tokio::sync::Mutex::new(Some(instance)),
                closing: AtomicBool::new(false),
                started_at: mediarr_db::now(),
            }),
        };
        for module in core.inner.registry.modules() {
            module.register_settings(&core.inner.settings);
        }
        // What a module says about its settings is what the interface offers; it has to be
        // what the module really registered.
        core.inner.registry.check_declared_settings(&core.inner.settings)?;
        // Titles from before a field became sortable get their place in the order, and
        // versions whose root folder is back get it back.
        core.inner.library.index_sort_fields().await?;
        core.inner.library.relink_versions().await?;
        for extension in &extensions {
            extension.attach(&core).await?;
        }
        Ok(core)
    }

    /// Offers `service` to the rest of the process under its type, in place of an earlier one
    /// of the same type. The service must not hold the core.
    pub fn provide<T: std::any::Any + Send + Sync>(&self, service: Arc<T>) {
        self.inner.provided.lock().unwrap_or_else(|e| e.into_inner()).insert(service);
    }

    /// The service of type `T` that an extension provided, when one did.
    pub fn service<T: std::any::Any + Send + Sync>(&self) -> Option<Arc<T>> {
        self.inner.provided.lock().unwrap_or_else(|e| e.into_inner()).get::<T>()
    }

    /// Marks the data as imported from real installs: the data directory, which holds this
    /// process and every later one to safe mode, and the database, which carries the mark
    /// wherever it is opened or restored. There is no way back from inside the application.
    ///
    /// Refused, with nothing marked, when the database is a SQLite file that safe mode would
    /// not open: the application could not start again.
    pub async fn mark_safe_mode(&self) -> Result<()> {
        self.check_safe_mode_can_be_marked()?;
        self.inner.fs.mark_safe_mode().await?;
        self.inner.db.mark_safe_mode().await?;
        Ok(())
    }

    /// Whether [`Core::mark_safe_mode`] would refuse because of where the database is, and why.
    /// Changes nothing: for a dry run, and for whoever wants to know before the work begins.
    pub fn check_safe_mode_can_be_marked(&self) -> Result<()> {
        check_database_fits_safe_mode(
            &self.inner.fs,
            &self.inner.config.database.to_db_config(),
            "stop Mediarr, move the database into the data directory, start Mediarr with the new path \
             and try again",
        )
    }

    /// Starts the command queue, the scheduler and the health checks.
    pub async fn start(&self, background: &Background) -> Result<()> {
        self.inner.commands.start().await?;
        self.inner.scheduler.start(background.scheduler_tick).await?;
        self.inner.health.start();
        // Before the schedule is first set, so that a backup that ends meanwhile is heard of.
        self.follow_backup_settings();
        self.inner.backups.sync_schedule(&self.inner.scheduler).await?;
        self.follow_root_folders();
        self.follow_host_settings();
        crate::host::note_version(&self.inner.settings, &self.inner.events).await?;
        Ok(())
    }

    /// Gives versions their root folder back when one that contains them is added again.
    fn follow_root_folders(&self) {
        let library = self.inner.library.clone();
        let mut events = self.inner.events.subscribe();
        let follower = tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Received::Event(event)
                        if event.resource == "rootFolder"
                            && event.action == crate::events::Action::Created => {}
                    Received::Event(_) => continue,
                    // Events were missed: a new root folder may be among them.
                    Received::Skipped(_) => {}
                    Received::Closed => return,
                }
                if let Err(error) = library.relink_versions().await {
                    tracing::error!(%error, "versions could not be given their root folder back");
                }
            }
        });
        self.inner.followers.lock().unwrap_or_else(|e| e.into_inner()).push(follower.abort_handle());
    }

    /// Puts changed host settings into effect.
    fn follow_host_settings(&self) {
        let settings = self.inner.settings.clone();
        let mut events = self.inner.events.subscribe();
        let watched = format!("settings/{}", <crate::host::HostSettings as crate::settings::Section>::KEY);
        let proxy = format!("settings/{}", <crate::proxy::ProxySettings as crate::settings::Section>::KEY);
        let network =
            format!("settings/{}", <crate::proxy::NetworkSettings as crate::settings::Section>::KEY);
        let follower = tokio::spawn(async move {
            loop {
                match events.recv().await {
                    Received::Event(event)
                        if event.resource != watched
                            && event.resource != proxy
                            && event.resource != network =>
                    {
                        continue;
                    }
                    Received::Event(_) | Received::Skipped(_) => {}
                    Received::Closed => return,
                }
                crate::host::apply_host_settings(&settings.get());
                mediarr_http::set_general_proxy(settings.get::<crate::proxy::ProxySettings>().outbound());
                mediarr_http::set_network_options(settings.get::<crate::proxy::NetworkSettings>().options());
            }
        });
        self.inner.followers.lock().unwrap_or_else(|e| e.into_inner()).push(follower.abort_handle());
    }

    /// Keeps the backup task's interval in step with the backup settings.
    fn follow_backup_settings(&self) {
        let (backups, scheduler) = (self.inner.backups.clone(), self.inner.scheduler.clone());
        let mut events = self.inner.events.subscribe();
        let watched = format!("settings/{}", <BackupSettings as crate::settings::Section>::KEY);
        let follower = tokio::spawn(async move {
            loop {
                match events.recv().await {
                    // A backup that ran moves the next one; it is brought back to the hour.
                    Received::Event(event)
                        if event.resource == "task"
                            && event.body.get("name").and_then(serde_json::Value::as_str)
                                == Some(crate::backups::BACKUP_COMMAND) => {}
                    Received::Event(event) if event.resource != watched => continue,
                    // Events were missed: the settings may be among them.
                    Received::Event(_) | Received::Skipped(_) => {}
                    Received::Closed => return,
                }
                if let Err(error) = backups.sync_schedule(&scheduler).await {
                    tracing::error!(%error, "the backup schedule could not be brought in line with the settings");
                }
            }
        });
        self.inner.followers.lock().unwrap_or_else(|e| e.into_inner()).push(follower.abort_handle());
    }

    /// Stops background work, giving running commands up to `grace` to end, and closes the
    /// stored log and the database: [`Core::stop`], then [`Core::close`].
    pub async fn shutdown(&self, grace: Duration) {
        self.stop(grace).await;
        self.close().await;
    }

    /// Starts no more background work and asks the running commands to end, without waiting for
    /// them. For the moment a stop is asked for, while open requests are still answered;
    /// [`Core::stop`] comes after it.
    pub async fn begin_stop(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
        self.inner.scheduler.shutdown();
        self.inner.commands.begin_shutdown().await;
    }

    /// Stops background work, giving running commands up to `grace` to end. The stored log
    /// and the database stay open: what is reported after this, such as the process saying
    /// that it stopped, is still stored. [`Core::close`] ends that.
    pub async fn stop(&self, grace: Duration) {
        for follower in self.inner.followers.lock().unwrap_or_else(|e| e.into_inner()).drain(..) {
            follower.abort();
        }
        self.inner.scheduler.shutdown();
        self.inner.health.shutdown();
        let ended = self.inner.commands.shutdown(grace);
        self.wait_while_database_answers(grace, ended, "writing down how the last commands ended").await;
    }

    /// Waits for `work`, a part of the stop that writes to the database: for `grace`, and then for
    /// as long as the database answers. Each statement for a server that is out of reach takes half
    /// a minute to fail, and the process would be ended by force before the last of them has.
    /// Whether the work was done.
    async fn wait_while_database_answers(
        &self,
        grace: Duration,
        work: impl Future<Output = ()>,
        what: &str,
    ) -> bool {
        let mut work = std::pin::pin!(work);
        let mut patience = grace;
        while tokio::time::timeout(patience, &mut work).await.is_err() {
            let answers = tokio::select! {
                () = &mut work => return true,
                answers = self.database_answers() => answers,
            };
            if !answers {
                tracing::warn!("the database does not answer; stopping goes on without {what}");
                return false;
            }
            patience = ASK_AFTER;
        }
        true
    }

    /// Whether the database can be reached now. A SQLite database always can: it is a file.
    async fn database_answers(&self) -> bool {
        self.inner.db.sqlite_path().is_some()
            || matches!(tokio::time::timeout(ANSWERS_WITHIN, self.inner.db.conn().ping()).await, Ok(Ok(())))
    }

    /// Writes everything reported so far to the stored log, stops it, and closes the
    /// database. Nothing reported afterwards is stored: the stored log needs the database.
    pub async fn close(&self) {
        self.inner.closing.store(true, Ordering::SeqCst);
        // Before the database goes, so that the last thing reported is written too.
        let written = self.inner.logs.shutdown();
        let stored =
            self.wait_while_database_answers(Duration::ZERO, written, "storing the last log records").await;
        // With the server gone there is nobody to take leave of, and waiting for it takes long.
        let limit = if stored && self.database_answers().await { Duration::MAX } else { ASK_AFTER };
        if let Ok(Err(e)) = tokio::time::timeout(limit, self.inner.db.close()).await {
            tracing::warn!(error = %e, "the database did not close cleanly");
        }
        // Last: from here on another process may take the data directory and the database.
        if let Some(instance) = self.inner.instance.lock().await.take() {
            let _ = tokio::time::timeout(limit, instance.release()).await;
        }
    }

    /// Whether the application is about to close, and the database with it. What goes through a
    /// long list in the background begins with nothing more then.
    pub fn closing(&self) -> bool {
        self.inner.closing.load(Ordering::SeqCst)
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

    pub fn backups(&self) -> &Backups {
        &self.inner.backups
    }

    /// The record of the library's files.
    pub fn files(&self) -> &crate::files::MediaFiles {
        &self.inner.files
    }

    /// What happened to the titles of the library.
    pub fn history(&self) -> &crate::history::History {
        &self.inner.history
    }

    /// Where deleted files go.
    pub fn recycle_bin(&self) -> &crate::recycle::RecycleBin {
        &self.inner.recycle
    }

    /// The filters people saved for lists.
    pub fn custom_filters(&self) -> &crate::filters::CustomFilters {
        &self.inner.filters
    }

    /// The rules that tag titles by themselves.
    pub fn auto_tags(&self) -> &crate::auto_tags::AutoTagging {
        &self.inner.auto_tags
    }

    /// What reads media files with ffprobe.
    pub fn media_analyzer(&self) -> &crate::media_info::MediaAnalyzer {
        &self.inner.analyzer
    }

    /// Applies the auto tagging rules to some titles; says how many changed.
    pub async fn apply_auto_tags(&self, title_ids: &[i64]) -> Result<usize> {
        // Every scan and refresh of a title comes here, most of them without a rule to apply.
        if self.inner.auto_tags.list().await?.is_empty() {
            return Ok(0);
        }
        // The rules go by id and path alone; listing the root folders would look at each
        // one on disk.
        let roots: Vec<(i64, String)> = root_folder::Entity::find()
            .all(self.inner.db.conn())
            .await?
            .into_iter()
            .map(|r| (r.id, r.path))
            .collect();
        self.inner.auto_tags.apply(&self.inner.library, &roots, title_ids).await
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

    /// Where a request to shut down or restart goes.
    /// Seals and opens the tokens kept for other services.
    pub fn tokens(&self) -> &crate::tokens::TokenCipher {
        &self.inner.tokens
    }

    pub fn lifecycle(&self) -> &crate::host::Lifecycle {
        &self.inner.lifecycle
    }

    pub fn started_at(&self) -> DateTime<Utc> {
        self.inner.started_at
    }
}

/// Removes the history of titles that are no longer in the library.
struct HistoryOrphansJob {
    history: crate::history::History,
    library: Library,
}

#[async_trait::async_trait]
impl crate::housekeeping::HousekeepingJob for HistoryOrphansJob {
    fn name(&self) -> &'static str {
        "history of removed titles"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        let mut known = Vec::new();
        for descriptor in self.library.registry().descriptors() {
            known.extend(self.library.title_ids(&descriptor.id).await.map_err(|e| e.to_string())?);
        }
        let removed = self.history.remove_orphans(&known).await.map_err(|e| e.to_string())?;
        Ok(format!("removed {removed} records"))
    }
}
