//! Backups of the application's data, and their restore.
//!
//! A backup is one zip archive holding a manifest (`backup.json`), the configuration file if
//! the data directory has one, and a copy of the database: the database file itself on
//! SQLite, one file of rows per table on PostgreSQL. Archives live in a folder per kind
//! (`manual`, `scheduled`, `update`) under the backup folder; the list of backups is the
//! contents of those folders, so it does not change when the database is restored.
//!
//! Restoring replaces everything in the database. On PostgreSQL that happens in one
//! transaction while the application runs. A SQLite file cannot be swapped under a running
//! application, so there the copy is checked and set aside, and
//! [`Backups::apply_pending_restore`] puts it in place at the next start, before the database
//! is opened. Either way the application has to be restarted afterwards: what it holds in
//! memory describes the old data.
//!
//! The configuration file in an archive is never applied by a restore. It is there for the
//! person recovering an installation; taking process settings (the safe-mode switch among
//! them) from an uploaded file would hand them to whoever made the file.
//!
//! Archives can be uploaded, so nothing in one is trusted: see [`zip`] for the container and
//! `validate` here for the contents. Entry names are compared with the names a backup must
//! have and are never turned into paths.

pub mod zip;

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, NaiveDateTime, Utc};
use mediarr_db::{Backend, Contents, Db, DbConfig, Exported, Incoming, MigrationSet};
use mediarr_fs::{Fs, FsError, ReadFile};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWriteExt, BufReader, BufWriter};
use tokio::sync::mpsc;

use crate::commands::{CommandContext, CommandHandler, Exclusivity};
use crate::config::{CONFIG_FILE, DATABASE_FILE};
use crate::error::{Error, Result};
use crate::events::{Action, EventBus};
use crate::scheduler::{Scheduler, TaskDefinition};
use crate::settings::{Section, SettingsStore};

use self::zip::{Limits, ZipError, ZipReader, ZipWriter};

/// Name of the command that makes a backup, and of its scheduled task.
pub const BACKUP_COMMAND: &str = "Backup";
/// Version of the archive layout this build writes and the newest it reads.
pub const FORMAT_VERSION: u32 = 1;
/// Archive entry holding the manifest.
pub const MANIFEST_ENTRY: &str = "backup.json";
/// Archive entry holding the configuration file, when there was one.
pub const CONFIG_ENTRY: &str = CONFIG_FILE;
/// Archive entry holding the database file of a SQLite backup.
pub const DATABASE_ENTRY: &str = DATABASE_FILE;
/// Archive entries holding the rows of a PostgreSQL backup are `tables/<table>.jsonl`.
pub const TABLES_PREFIX: &str = "tables/";
pub const TABLES_SUFFIX: &str = ".jsonl";
/// Appended to the database file's name for the copy kept of the database a restore replaced.
pub const BEFORE_RESTORE_SUFFIX: &str = ".before-restore";

/// Files being written carry this suffix until they are complete.
const PARTIAL_SUFFIX: &str = ".partial";
/// Folder in the data directory where a SQLite restore waits for the next start.
const RESTORE_DIR: &str = "restore";
const PENDING_FILE: &str = "pending.json";
const STAGED_DATABASE: &str = "mediarr.db";
/// Appended to the database file's name while the restored file is moved into place.
const INCOMING_SUFFIX: &str = ".restore-incoming";
/// Every SQLite database file starts with these bytes.
const SQLITE_MAGIC: &[u8; 16] = b"SQLite format 3\0";

// What is accepted from an archive. An application has some dozens of tables; anything near
// these numbers is not a backup.
const MAX_ENTRIES: u64 = 4096;
const MAX_DIRECTORY_BYTES: u64 = 4 * 1024 * 1024;
const MAX_NAME_BYTES: usize = 255;
const MAX_MANIFEST_BYTES: usize = 1024 * 1024;
const MAX_CONFIG_BYTES: usize = 1024 * 1024;
/// Largest archive accepted as an upload.
const MAX_UPLOAD_BYTES: u64 = 64 * 1024 * 1024 * 1024;
/// Most data an archive may declare to hold once unpacked.
const MAX_UNPACKED_BYTES: u64 = 1024 * 1024 * 1024 * 1024;
/// Longest single row of a table. PostgreSQL itself stops at one gigabyte per value.
const MAX_ROW_BYTES: usize = 64 * 1024 * 1024;
/// Rows are loaded into PostgreSQL in batches of at most this many rows and about this many
/// bytes, whichever comes first.
const LOAD_BATCH_ROWS: usize = 500;
const LOAD_BATCH_BYTES: usize = 4 * 1024 * 1024;
/// Size of the pieces files are copied in.
const COPY_BLOCK: usize = 256 * 1024;

const LIMITS: Limits = Limits {
    max_entries: MAX_ENTRIES,
    max_directory_bytes: MAX_DIRECTORY_BYTES,
    max_name_bytes: MAX_NAME_BYTES,
};

/// Why a backup was made, which decides its folder and whether it is removed with age.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum BackupKind {
    /// Asked for by a person, or uploaded. Never removed automatically.
    Manual,
    /// Made by the scheduled task.
    Scheduled,
    /// Made before the application updates itself.
    Update,
}

impl BackupKind {
    pub const ALL: [BackupKind; 3] = [BackupKind::Manual, BackupKind::Scheduled, BackupKind::Update];

    /// The kind's name in settings and commands, and the name of its folder.
    pub fn as_str(self) -> &'static str {
        match self {
            BackupKind::Manual => "manual",
            BackupKind::Scheduled => "scheduled",
            BackupKind::Update => "update",
        }
    }
}

/// Where backups go and how long they are kept.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(default)]
pub struct BackupSettings {
    /// The backup folder. A relative path is inside the data directory; an absolute path may
    /// be anywhere the application can write (in safe mode: nowhere outside the data directory).
    pub folder: String,
    /// Days between scheduled backups; 0 turns scheduled backups off.
    pub interval_days: u32,
    /// Days after which scheduled and update backups are removed.
    pub retention_days: u32,
}

impl Default for BackupSettings {
    fn default() -> Self {
        Self { folder: "backups".into(), interval_days: 7, retention_days: 28 }
    }
}

impl Section for BackupSettings {
    const KEY: &'static str = "backup";

    fn validate(&self) -> std::result::Result<(), String> {
        let folder = self.folder.trim();
        if folder.is_empty() || folder != self.folder || folder.contains('\0') {
            return Err("the backup folder must be a path without surrounding spaces".into());
        }
        let path = Path::new(folder);
        if path.is_relative()
            && path.components().any(|c| !matches!(c, Component::Normal(_) | Component::CurDir))
        {
            return Err(
                "a relative backup folder is inside the data directory and cannot contain `..`; use an absolute path to keep backups elsewhere"
                    .into(),
            );
        }
        if self.interval_days > 365 {
            return Err("the backup interval can be at most 365 days (0 turns scheduled backups off)".into());
        }
        if !(1..=3650).contains(&self.retention_days) {
            return Err("backups are kept for 1 to 3650 days".into());
        }
        Ok(())
    }
}

/// One backup archive in the backup folder.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BackupInfo {
    /// Derived from kind and file name: the same archive has the same id after a restart and
    /// after the database was restored.
    pub id: i64,
    /// File name of the archive.
    pub name: String,
    pub kind: BackupKind,
    /// Size of the archive in bytes.
    pub size: u64,
    /// When the backup was made: the time in its name, or the file's modification time when
    /// the name carries none.
    pub time: DateTime<Utc>,
}

/// What an archive says about itself, stored in it as `backup.json`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Manifest {
    /// Version of the archive layout.
    pub format: u32,
    /// Version of the application that made the backup.
    pub version: String,
    pub created_at: DateTime<Utc>,
    /// `sqlite` or `postgres`.
    pub engine: String,
    /// The migrations applied to the database, in the order the application lists them.
    pub migrations: Vec<String>,
    /// Number of rows of every table, the migration record table included.
    pub tables: BTreeMap<String, u64>,
}

/// How a restore ended.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RestoreOutcome {
    pub backup: BackupInfo,
    pub engine: String,
    /// Always true: after a restore the running application no longer matches its data.
    pub restart_required: bool,
    /// True when the data is only replaced at the next start (SQLite); false when it has
    /// been replaced already (PostgreSQL).
    pub pending: bool,
    pub message: String,
}

/// A SQLite restore that waits for the next start.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PendingRestore {
    /// File name of the backup the waiting database came from.
    pub backup: String,
    pub requested_at: DateTime<Utc>,
}

/// What [`Backups::apply_pending_restore`] did.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StartupRestore {
    /// No restore was waiting.
    Nothing,
    /// The restored database is in place.
    Applied {
        /// File name of the backup it came from.
        backup: String,
        /// Where the database that was replaced is kept, if there was one.
        previous: Option<PathBuf>,
    },
    /// A restore was recorded but there was no database waiting for it: either it had already
    /// been put in place when an earlier start was interrupted, or the waiting file is gone.
    /// The record was removed; the database was left as it is.
    NothingStaged { backup: String },
    /// The waiting file was not a SQLite database. It and the record were removed; the
    /// database was left as it is.
    Discarded { backup: String, reason: String },
}

/// Produces the migrations this build knows, in order. Called whenever the list is needed,
/// because a [`MigrationSet`] is used up by running it.
pub type MigrationSource = Arc<dyn Fn() -> MigrationSet + Send + Sync>;

struct Inner {
    db: Db,
    fs: Fs,
    settings: SettingsStore,
    events: EventBus,
    migrations: MigrationSource,
    /// Held while a backup is made and while a restore runs, so that neither overlaps another.
    exclusive: tokio::sync::Mutex<()>,
    /// Unfinished files that belong to work going on right now; everything else with the
    /// unfinished-file suffix is left over from a run that died.
    in_progress: Mutex<HashSet<PathBuf>>,
    /// Counts the temporary files this process has named, so that no two share a name.
    serial: AtomicU64,
}

/// The backup service. Cheap to clone.
#[derive(Clone)]
pub struct Backups {
    inner: Arc<Inner>,
}

impl std::fmt::Debug for Backups {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Backups").field("folder", &self.folder()).finish_non_exhaustive()
    }
}

/// Unfinished files of one operation. They are removed when the operation fails or is
/// dropped halfway, and they are not mistaken for leftovers while it runs.
struct Scratch {
    owner: Backups,
    paths: Vec<PathBuf>,
    settled: bool,
}

impl Scratch {
    fn new(owner: &Backups, paths: Vec<PathBuf>) -> Self {
        let mut active = owner.inner.in_progress.lock().unwrap_or_else(|e| e.into_inner());
        active.extend(paths.iter().cloned());
        drop(active);
        Self { owner: owner.clone(), paths, settled: false }
    }

    /// Removes whatever is left of the files and forgets them.
    async fn clear(mut self) {
        self.settled = true;
        clear_scratch(&self.owner, &self.paths).await;
    }
}

async fn clear_scratch(owner: &Backups, paths: &[PathBuf]) {
    for path in paths {
        remove_if_present(&owner.inner.fs, path).await;
    }
    let mut active = owner.inner.in_progress.lock().unwrap_or_else(|e| e.into_inner());
    for path in paths {
        active.remove(path);
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        if self.settled {
            return;
        }
        // Dropped in the middle of an operation: the caller went away. Removing files needs
        // an await, so it is handed to the runtime. The paths stay marked as in use until
        // that is done, so that no new operation picks the same names in between. Without a
        // runtime the files stay until the next backup clears leftovers.
        let owner = self.owner.clone();
        let paths = std::mem::take(&mut self.paths);
        match tokio::runtime::Handle::try_current() {
            Ok(runtime) => {
                runtime.spawn(async move { clear_scratch(&owner, &paths).await });
            }
            Err(_) => {
                let mut active = owner.inner.in_progress.lock().unwrap_or_else(|e| e.into_inner());
                for path in &paths {
                    active.remove(path);
                }
            }
        }
    }
}

fn not_found(error: &FsError) -> bool {
    error.io_kind() == Some(std::io::ErrorKind::NotFound)
}

/// Whether anything, a dangling link included, has this name.
async fn present(fs: &Fs, path: &Path) -> Result<bool> {
    match fs.symlink_metadata(path).await {
        Ok(_) => Ok(true),
        Err(e) if not_found(&e) => Ok(false),
        Err(e) => Err(e.into()),
    }
}

async fn remove_if_present(fs: &Fs, path: &Path) {
    match fs.remove_file(path).await {
        Ok(()) => {}
        Err(e) if not_found(&e) => {}
        Err(e) => {
            tracing::warn!(error = %e, path = %path.display(), "an unfinished file could not be removed")
        }
    }
}

/// `path` with `suffix` appended to its file name.
fn beside(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.as_os_str().to_owned();
    name.push(suffix);
    PathBuf::from(name)
}

fn io_error(op: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> Error + use<> {
    let path = path.to_path_buf();
    move |source| Error::Fs(FsError::Io { op, path, source })
}

/// An error from the archive reader, as the service reports it.
fn unusable(path: &Path) -> impl Fn(ZipError) -> Error + use<> {
    let path = path.to_path_buf();
    move |error| match error {
        ZipError::Io(source) => Error::Fs(FsError::Io { op: "read", path: path.clone(), source }),
        ZipError::Invalid(reason) => Error::invalid(format!("this is not a usable backup archive: {reason}")),
    }
}

fn written(path: &Path) -> impl Fn(ZipError) -> Error + use<> {
    let path = path.to_path_buf();
    move |error| match error {
        ZipError::Io(source) => Error::Fs(FsError::Io { op: "write", path: path.clone(), source }),
        ZipError::Invalid(reason) => {
            Error::Internal(format!("the backup archive could not be written: {reason}"))
        }
    }
}

fn cancelled() -> Error {
    Error::conflict("the backup was cancelled")
}

/// A stable 53-bit number for an archive, small enough to survive a trip through JSON.
fn id_of(kind: BackupKind, name: &str) -> i64 {
    // FNV-1a: the result must not change between builds, which rules out the standard hasher.
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in kind.as_str().bytes().chain(*b"/").chain(name.bytes()) {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    ((hash & ((1 << 53) - 1)) as i64).max(1)
}

const STAMP: &str = "%Y.%m.%d_%H.%M.%S";
const STAMP_LEN: usize = 19;

/// The time written in an archive's name, if it has one.
fn time_in_name(name: &str) -> Option<DateTime<Utc>> {
    let bytes = name.as_bytes();
    (0..=bytes.len().checked_sub(STAMP_LEN)?).rev().find_map(|at| {
        let window = std::str::from_utf8(&bytes[at..at + STAMP_LEN]).ok()?;
        NaiveDateTime::parse_from_str(window, STAMP).ok().map(|t| t.and_utc())
    })
}

/// Whether a file name given with an upload can be used as it is.
fn acceptable_upload_name(name: &str) -> bool {
    name.len() <= 200
        && name.len() > ".zip".len()
        && name.ends_with(".zip")
        && !name.starts_with('.')
        && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'_' | b'-'))
}

/// The table an archive entry holds the rows of, if its name has that form.
fn table_of_entry(name: &str) -> Option<&str> {
    let table = name.strip_prefix(TABLES_PREFIX)?.strip_suffix(TABLES_SUFFIX)?;
    plain_table_name(table).then_some(table)
}

/// Table names that can stand in an entry name without meaning anything else there.
fn plain_table_name(name: &str) -> bool {
    !name.is_empty() && name.len() <= 63 && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

/// Checks that every migration of a backup is known to this build, in the same order.
fn check_migrations(backup: &[String], known: &[String]) -> Result<()> {
    let mut last: Option<usize> = None;
    for name in backup {
        let Some(position) = known.iter().position(|k| k == name) else {
            return Err(Error::invalid(format!(
                "this backup was made by a newer version of Mediarr: it contains migration {name}, which this version does not know"
            )));
        };
        if last.is_some_and(|l| position <= l) {
            return Err(Error::invalid(format!(
                "this backup lists its migrations in an order this version does not use (at {name}); it was not made by a compatible version"
            )));
        }
        last = Some(position);
    }
    Ok(())
}

impl Backups {
    /// `migrations` produces the migrations of this build, core and modules, in the order
    /// they are applied at start.
    pub fn new(
        db: Db,
        fs: Fs,
        settings: SettingsStore,
        events: EventBus,
        migrations: impl Fn() -> MigrationSet + Send + Sync + 'static,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                fs,
                settings,
                events,
                migrations: Arc::new(migrations),
                exclusive: tokio::sync::Mutex::new(()),
                in_progress: Mutex::new(HashSet::new()),
                serial: AtomicU64::new(0),
            }),
        }
    }

    /// The backup folder as configured right now.
    pub fn folder(&self) -> PathBuf {
        let settings: BackupSettings = self.inner.settings.get();
        let folder = PathBuf::from(settings.folder);
        if folder.is_absolute() { folder } else { self.inner.fs.app_data().join(folder) }
    }

    fn dir(&self, kind: BackupKind) -> PathBuf {
        self.folder().join(kind.as_str())
    }

    fn restore_dir(&self) -> PathBuf {
        self.inner.fs.app_data().join(RESTORE_DIR)
    }

    fn in_progress(&self, path: &Path) -> bool {
        self.inner.in_progress.lock().unwrap_or_else(|e| e.into_inner()).contains(path)
    }

    /// Removes unfinished files in `dir` that no running operation owns.
    async fn remove_leftovers(&self, dir: &Path) {
        let entries = match self.inner.fs.read_dir(dir).await {
            Ok(entries) => entries,
            Err(e) if not_found(&e) => return,
            Err(e) => {
                tracing::warn!(error = %e, path = %dir.display(), "could not look for unfinished backup files");
                return;
            }
        };
        for entry in entries {
            let unfinished = entry.file_name.to_string_lossy().ends_with(PARTIAL_SUFFIX);
            if unfinished && !entry.is_dir && !self.in_progress(&entry.path) {
                tracing::info!(path = %entry.path.display(), "removing an unfinished file left by an earlier run");
                remove_if_present(&self.inner.fs, &entry.path).await;
            }
        }
    }

    /// A file name in `dir` that nothing uses: `stem.zip`, or `stem_2.zip` and so on.
    async fn free_name(&self, dir: &Path, stem: &str) -> Result<String> {
        for attempt in 1..=1000u32 {
            let name = if attempt == 1 { format!("{stem}.zip") } else { format!("{stem}_{attempt}.zip") };
            let candidates = [dir.join(&name), dir.join(format!("{name}{PARTIAL_SUFFIX}"))];
            let mut taken = false;
            for candidate in &candidates {
                taken = taken || self.in_progress(candidate) || present(&self.inner.fs, candidate).await?;
            }
            if !taken {
                return Ok(name);
            }
        }
        Err(Error::conflict(format!("too many backups are named like {stem}.zip")))
    }

    async fn info(&self, kind: BackupKind, name: &str, path: &Path) -> Result<BackupInfo> {
        let meta = self.inner.fs.metadata(path).await?;
        let time = time_in_name(name)
            .or_else(|| meta.modified().ok().map(DateTime::<Utc>::from))
            .unwrap_or(DateTime::UNIX_EPOCH);
        Ok(BackupInfo { id: id_of(kind, name), name: name.to_string(), kind, size: meta.len(), time })
    }

    /// Every backup, newest first.
    pub async fn list(&self) -> Result<Vec<BackupInfo>> {
        let mut all = Vec::new();
        for kind in BackupKind::ALL {
            let dir = self.dir(kind);
            let entries = match self.inner.fs.read_dir(&dir).await {
                Ok(entries) => entries,
                // No folder for this kind, or something else under its name: no backups.
                Err(e) if not_found(&e) || e.io_kind() == Some(std::io::ErrorKind::NotADirectory) => continue,
                Err(e) => return Err(e.into()),
            };
            for entry in entries {
                // Regular files only: a link in the backup folder is not followed.
                let Some(name) = entry.file_name.to_str() else { continue };
                if !entry.is_file || !name.ends_with(".zip") {
                    continue;
                }
                match self.info(kind, name, &entry.path).await {
                    Ok(info) => all.push(info),
                    // Removed between listing the folder and looking at the file.
                    Err(Error::Fs(e)) if not_found(&e) => {}
                    Err(e) => return Err(e),
                }
            }
        }
        all.sort_by(|a, b| b.time.cmp(&a.time).then_with(|| b.name.cmp(&a.name)).then(a.kind.cmp(&b.kind)));
        Ok(all)
    }

    /// The backup with this id.
    pub async fn get(&self, id: i64) -> Result<BackupInfo> {
        let mut matching = self.list().await?.into_iter().filter(|b| b.id == id);
        let Some(found) = matching.next() else {
            return Err(Error::not_found(format!("backup {id}")));
        };
        if matching.next().is_some() {
            return Err(Error::conflict(format!(
                "two backups share the id {id}; rename one of the files in the backup folder"
            )));
        }
        Ok(found)
    }

    fn path_of(&self, backup: &BackupInfo) -> PathBuf {
        // The name was read from the folder's own listing, so it is one file name in it.
        self.dir(backup.kind).join(&backup.name)
    }

    /// Deletes a backup.
    pub async fn delete(&self, id: i64) -> Result<()> {
        let backup = self.get(id).await?;
        self.inner.fs.remove_file(&self.path_of(&backup)).await?;
        self.inner.events.deleted("backup", backup.id);
        Ok(())
    }

    /// Opens a backup's archive for reading, for example to send it as a download.
    pub async fn open(&self, id: i64) -> Result<(BackupInfo, ReadFile)> {
        let backup = self.get(id).await?;
        let file = self.inner.fs.open(&self.path_of(&backup)).await?;
        Ok((backup, file))
    }

    /// What a backup's archive says about itself.
    pub async fn manifest(&self, id: i64) -> Result<Manifest> {
        let backup = self.get(id).await?;
        let path = self.path_of(&backup);
        let mut archive = self.read_archive(&path).await?;
        validate(&mut archive, &path, false).await
    }

    async fn read_archive(&self, path: &Path) -> Result<ZipReader<BufReader<ReadFile>>> {
        let file = self.inner.fs.open(path).await?;
        ZipReader::open(BufReader::with_capacity(COPY_BLOCK, file), LIMITS).await.map_err(unusable(path))
    }

    /// Makes a backup now and returns it.
    pub async fn create(&self, kind: BackupKind) -> Result<BackupInfo> {
        self.create_unless(kind, &|| false).await
    }

    /// Makes a backup unless `stop` says otherwise: it is asked before the work starts and
    /// again and again while it goes on, and as soon as it answers yes the backup is given up,
    /// its unfinished file removed, and an error returned.
    pub async fn create_unless(
        &self,
        kind: BackupKind,
        stop: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<BackupInfo> {
        let _exclusive = self.inner.exclusive.lock().await;
        if stop() {
            return Err(cancelled());
        }
        let fs = &self.inner.fs;
        let dir = self.dir(kind);
        fs.create_dir_all(&dir).await?;
        for other in BackupKind::ALL {
            self.remove_leftovers(&self.dir(other)).await;
        }
        let created_at = mediarr_db::now();
        let stem = format!("mediarr_backup_v{}_{}", env!("CARGO_PKG_VERSION"), created_at.format(STAMP));
        let name = self.free_name(&dir, &stem).await?;
        let target = dir.join(&name);
        let partial = dir.join(format!("{name}{PARTIAL_SUFFIX}"));
        // A name of its own for every attempt: SQLite may still be writing the snapshot of
        // an attempt whose caller went away, and that file must not be mistaken for this one.
        let serial = self.inner.serial.fetch_add(1, Ordering::Relaxed);
        let snapshot = dir.join(format!("{name}.{}-{serial}.db{PARTIAL_SUFFIX}", std::process::id()));
        let scratch = Scratch::new(self, vec![partial.clone(), snapshot.clone()]);
        let outcome = async {
            self.write_archive(&partial, &snapshot, created_at, stop).await?;
            fs.rename(&partial, &target).await?;
            self.info(kind, &name, &target).await
        }
        .await;
        scratch.clear().await;
        let backup = outcome?;
        tracing::info!(name = %backup.name, kind = kind.as_str(), size = backup.size, "backup created");
        self.inner.events.publish("backup", Action::Created, Some(backup.id), &backup);
        Ok(backup)
    }

    async fn write_archive(
        &self,
        partial: &Path,
        snapshot: &Path,
        created_at: DateTime<Utc>,
        stop: &(dyn Fn() -> bool + Send + Sync),
    ) -> Result<()> {
        let fs = &self.inner.fs;
        let db = &self.inner.db;
        let failed = written(partial);
        let file = fs.create_new(partial).await?;
        let mut zip = ZipWriter::new(BufWriter::with_capacity(COPY_BLOCK, file), created_at);
        if stop() {
            return Err(cancelled());
        }
        let contents = match db.backend() {
            Backend::Sqlite => {
                db.sqlite_snapshot(snapshot, fs).await?;
                // Counted in the snapshot itself, so the manifest describes exactly the
                // file that goes into the archive.
                let contents = db.sqlite_file_contents(snapshot, false).await?;
                zip.start(DATABASE_ENTRY).await.map_err(&failed)?;
                let mut source = fs.open(snapshot).await?;
                let mut block = vec![0; COPY_BLOCK];
                loop {
                    if stop() {
                        return Err(cancelled());
                    }
                    let n = source.read(&mut block).await.map_err(io_error("read", snapshot))?;
                    if n == 0 {
                        break;
                    }
                    zip.write(&block[..n]).await.map_err(&failed)?;
                }
                zip.end().await.map_err(&failed)?;
                drop(source);
                fs.remove_file(snapshot).await?;
                contents
            }
            Backend::Postgres => {
                let (tx, rx) = mpsc::channel::<Exported>(256);
                let export = db.postgres_export(tx);
                let zip = &mut zip;
                let failed = &failed;
                let write = async move {
                    // Owned here, so that the export notices when this side gives up.
                    let mut rx = rx;
                    let mut open = false;
                    let mut rows = 0u64;
                    while let Some(item) = rx.recv().await {
                        match item {
                            Exported::Table(table) => {
                                if stop() {
                                    return Err(cancelled());
                                }
                                if open {
                                    zip.end().await.map_err(failed)?;
                                }
                                if !plain_table_name(&table) {
                                    return Err(Error::Internal(format!(
                                        "the table {table:?} has a name that cannot be used in a backup"
                                    )));
                                }
                                zip.start(&format!("{TABLES_PREFIX}{table}{TABLES_SUFFIX}"))
                                    .await
                                    .map_err(failed)?;
                                open = true;
                            }
                            Exported::Row(json) => {
                                rows += 1;
                                if rows.is_multiple_of(1000) && stop() {
                                    return Err(cancelled());
                                }
                                zip.write(json.as_bytes()).await.map_err(failed)?;
                                zip.write(b"\n").await.map_err(failed)?;
                            }
                        }
                    }
                    if open {
                        zip.end().await.map_err(failed)?;
                    }
                    Ok(())
                };
                let (exported, wrote) = tokio::join!(export, write);
                // When this side stopped, the export only reports that it was abandoned;
                // the reason is here.
                wrote?;
                exported?
            }
        };
        if stop() {
            return Err(cancelled());
        }

        let config = fs.app_data().join(CONFIG_FILE);
        match fs.read(&config).await {
            Ok(text) if text.len() > MAX_CONFIG_BYTES => {
                return Err(Error::invalid(format!(
                    "{} is {} bytes long, which no configuration file is; it cannot be backed up",
                    config.display(),
                    text.len()
                )));
            }
            Ok(text) => {
                zip.start(CONFIG_ENTRY).await.map_err(&failed)?;
                zip.write(&text).await.map_err(&failed)?;
                zip.end().await.map_err(&failed)?;
            }
            Err(e) if not_found(&e) => {}
            // A configuration file that is there but cannot be read is not quietly left out.
            Err(e) => return Err(e.into()),
        }

        // Written in the order this build applies migrations, which is the order a restore
        // compares against.
        let known = (self.inner.migrations)().names();
        let mut migrations: Vec<String> =
            known.iter().filter(|k| contents.migrations.contains(k)).cloned().collect();
        migrations.extend(contents.migrations.iter().filter(|m| !known.contains(m)).cloned());
        let manifest = Manifest {
            format: FORMAT_VERSION,
            version: env!("CARGO_PKG_VERSION").to_string(),
            created_at,
            engine: db.backend().name().to_string(),
            migrations,
            tables: contents.tables,
        };
        let text = serde_json::to_vec_pretty(&manifest).map_err(|e| Error::Internal(e.to_string()))?;
        zip.start(MANIFEST_ENTRY).await.map_err(&failed)?;
        zip.write(&text).await.map_err(&failed)?;
        zip.end().await.map_err(&failed)?;

        let mut out = zip.finish().await.map_err(&failed)?;
        out.flush().await.map_err(io_error("write", partial))?;
        // On disk before it gets its final name: a backup that is listed is a backup that is
        // complete, also after a power cut.
        out.into_inner().sync_all().await.map_err(io_error("sync", partial))?;
        Ok(())
    }

    /// Stores an uploaded archive as a manual backup, after checking that it is one: a zip
    /// archive with a manifest and exactly the entries its manifest calls for, each of which
    /// unpacks to the length and checksum it declares. `file_name` is kept when it is a plain
    /// `.zip` name; otherwise the backup is named after the time in its manifest.
    pub async fn import<R>(&self, file_name: &str, mut upload: R) -> Result<BackupInfo>
    where
        R: AsyncRead + Unpin + Send,
    {
        let fs = &self.inner.fs;
        let dir = self.dir(BackupKind::Manual);
        fs.create_dir_all(&dir).await?;
        let partial = dir.join(format!(
            "upload-{}-{}.zip{PARTIAL_SUFFIX}",
            std::process::id(),
            self.inner.serial.fetch_add(1, Ordering::Relaxed)
        ));
        let scratch = Scratch::new(self, vec![partial.clone()]);
        let outcome = async {
            // Left by a run that died: every process counts its files from zero again.
            remove_if_present(fs, &partial).await;
            let mut file = fs.create_new(&partial).await?;
            let mut block = vec![0; COPY_BLOCK];
            let mut total = 0u64;
            loop {
                let n = upload
                    .read(&mut block)
                    .await
                    .map_err(|e| Error::invalid(format!("the upload ended before it was complete: {e}")))?;
                if n == 0 {
                    break;
                }
                total += n as u64;
                if total > MAX_UPLOAD_BYTES {
                    return Err(Error::invalid(format!(
                        "the upload is larger than {MAX_UPLOAD_BYTES} bytes, which no backup archive is"
                    )));
                }
                file.write_all(&block[..n]).await.map_err(io_error("write", &partial))?;
            }
            file.flush().await.map_err(io_error("write", &partial))?;
            file.sync_all().await.map_err(io_error("sync", &partial))?;
            drop(file);

            let mut archive = self.read_archive(&partial).await?;
            let manifest = validate(&mut archive, &partial, true).await?;
            drop(archive);

            // Naming and renaming under the lock that backups hold, so that no two files
            // are given the same name.
            let _exclusive = self.inner.exclusive.lock().await;
            let stem = match file_name.strip_suffix(".zip") {
                Some(stem) if acceptable_upload_name(file_name) => stem.to_string(),
                _ => {
                    let version: String = manifest
                        .version
                        .chars()
                        .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '-'))
                        .take(40)
                        .collect();
                    format!("mediarr_backup_v{version}_{}", manifest.created_at.format(STAMP))
                }
            };
            let name = self.free_name(&dir, &stem).await?;
            let target = dir.join(&name);
            fs.rename(&partial, &target).await?;
            self.info(BackupKind::Manual, &name, &target).await
        }
        .await;
        scratch.clear().await;
        let backup = outcome?;
        tracing::info!(name = %backup.name, size = backup.size, "backup uploaded");
        self.inner.events.publish("backup", Action::Created, Some(backup.id), &backup);
        Ok(backup)
    }

    /// Removes scheduled and update backups older than the retention time and returns them.
    /// Manual backups are never removed here.
    pub async fn trim(&self) -> Result<Vec<BackupInfo>> {
        self.trim_at(mediarr_db::now()).await
    }

    /// As [`Backups::trim`], with the current time given.
    pub async fn trim_at(&self, now: DateTime<Utc>) -> Result<Vec<BackupInfo>> {
        let settings: BackupSettings = self.inner.settings.get();
        let oldest_kept = now - chrono::Duration::days(i64::from(settings.retention_days));
        let mut removed = Vec::new();
        for backup in self.list().await? {
            if backup.kind == BackupKind::Manual || backup.time >= oldest_kept {
                continue;
            }
            match self.inner.fs.remove_file(&self.path_of(&backup)).await {
                Ok(()) => {}
                Err(e) if not_found(&e) => continue,
                Err(e) => return Err(e.into()),
            }
            tracing::info!(name = %backup.name, kind = backup.kind.as_str(), "expired backup removed");
            self.inner.events.deleted("backup", backup.id);
            removed.push(backup);
        }
        Ok(removed)
    }

    /// Replaces the application's data with a backup's.
    ///
    /// Nothing is changed unless the whole archive is found fit: it must be a backup of the
    /// database engine in use, made by this version of the application or an older one, and
    /// its data must be complete and undamaged. On PostgreSQL the data is replaced before
    /// this returns; on SQLite it is replaced at the next start. In both cases the
    /// application has to be restarted.
    pub async fn restore(&self, id: i64) -> Result<RestoreOutcome> {
        let _exclusive = self.inner.exclusive.lock().await;
        let backup = self.get(id).await?;
        let path = self.path_of(&backup);
        let mut archive = self.read_archive(&path).await?;
        let manifest = validate(&mut archive, &path, false).await?;

        let engine = self.inner.db.backend().name();
        if manifest.engine != engine {
            return Err(Error::invalid(format!(
                "this backup was made on a {} database and this installation uses {engine}; a backup can only be restored on the engine it was made on",
                manifest.engine
            )));
        }
        check_migrations(&manifest.migrations, &(self.inner.migrations)().names())?;

        let (pending, message) = match self.inner.db.backend() {
            Backend::Sqlite => {
                self.stage_sqlite(&mut archive, &path, &manifest, &backup).await?;
                (
                    true,
                    "The backup was checked and is ready. Restart Mediarr to replace the database with it.",
                )
            }
            Backend::Postgres => {
                self.load_postgres(&mut archive, &path, &manifest).await?;
                (false, "The database now holds the backup's data. Restart Mediarr before using it.")
            }
        };
        tracing::warn!(name = %backup.name, engine, "backup restored; a restart is required");
        Ok(RestoreOutcome {
            backup,
            engine: engine.to_string(),
            restart_required: true,
            pending,
            message: message.to_string(),
        })
    }

    /// Unpacks the database file of a SQLite backup into the data directory, checks it, and
    /// records that it is to replace the database at the next start.
    async fn stage_sqlite(
        &self,
        archive: &mut ZipReader<BufReader<ReadFile>>,
        path: &Path,
        manifest: &Manifest,
        backup: &BackupInfo,
    ) -> Result<()> {
        let fs = &self.inner.fs;
        let bad = unusable(path);
        let Some(index) = archive.find(DATABASE_ENTRY) else {
            return Err(Error::invalid("this backup holds no database"));
        };
        let size = archive.entries()[index].size;
        let dir = self.restore_dir();
        fs.create_dir_all(&dir).await?;
        self.remove_leftovers(&dir).await;
        // The archive says how much room the database takes; believing a number that the
        // disk cannot hold only ends in a full disk.
        let room = fs.disk_space(&dir).await?;
        if size > room.free {
            return Err(Error::conflict(format!(
                "the database in this backup takes {size} bytes and only {} are free in {}",
                room.free,
                dir.display()
            )));
        }
        let partial = dir.join(format!("{STAGED_DATABASE}{PARTIAL_SUFFIX}"));
        let scratch = Scratch::new(self, vec![partial.clone()]);
        let outcome = async {
            let mut file = fs.create_new(&partial).await?;
            let mut entry = archive.read(index).await.map_err(&bad)?;
            let mut block = vec![0; COPY_BLOCK];
            loop {
                let n = entry.read(&mut block).await.map_err(&bad)?;
                if n == 0 {
                    break;
                }
                file.write_all(&block[..n]).await.map_err(io_error("write", &partial))?;
            }
            file.flush().await.map_err(io_error("write", &partial))?;
            file.sync_all().await.map_err(io_error("sync", &partial))?;
            drop(file);

            // The file must be a database SQLite finds sound, and it must be the database
            // the manifest describes.
            let contents = match self.inner.db.sqlite_file_contents(&partial, true).await {
                Ok(contents) => contents,
                Err(mediarr_db::Error::Damaged { reason, .. }) => {
                    return Err(Error::invalid(format!(
                        "the database in this backup is not usable: {reason}"
                    )));
                }
                Err(e) => return Err(e.into()),
            };
            let recorded: BTreeSet<&String> = contents.migrations.iter().collect();
            let stated: BTreeSet<&String> = manifest.migrations.iter().collect();
            if recorded != stated || contents.tables != manifest.tables {
                return Err(Error::invalid(
                    "the database in this backup is not the one its manifest describes",
                ));
            }

            // The record goes first and comes back last: at no moment does it point at a
            // file other than the one it was written for.
            let marker = dir.join(PENDING_FILE);
            remove_if_present(fs, &marker).await;
            fs.rename(&partial, &dir.join(STAGED_DATABASE)).await?;
            let pending = PendingRestore { backup: backup.name.clone(), requested_at: mediarr_db::now() };
            let text = serde_json::to_vec_pretty(&pending).map_err(|e| Error::Internal(e.to_string()))?;
            fs.write_atomic(&marker, text).await?;
            Ok(())
        }
        .await;
        scratch.clear().await;
        outcome
    }

    /// Loads the rows of a PostgreSQL backup, replacing every table's contents.
    async fn load_postgres(
        &self,
        archive: &mut ZipReader<BufReader<ReadFile>>,
        path: &Path,
        manifest: &Manifest,
    ) -> Result<()> {
        let db = &self.inner.db;
        let expected = Contents { migrations: manifest.migrations.clone(), tables: manifest.tables.clone() };
        // A backup of an older schema does not fit the tables as they are now: the schema
        // is made again as it was, and the missing migrations run at the next start.
        let applied: BTreeSet<String> = db.applied_migrations().await?.into_iter().collect();
        let stated: BTreeSet<String> = manifest.migrations.iter().cloned().collect();
        let rebuild = (applied != stated).then(|| (self.inner.migrations)().only(&manifest.migrations));

        let tables: Vec<(usize, String)> = archive
            .entries()
            .iter()
            .enumerate()
            .filter_map(|(index, entry)| table_of_entry(&entry.name).map(|t| (index, t.to_string())))
            .collect();
        let (tx, rx) = mpsc::channel::<Incoming>(4);
        let import = db.postgres_import(rebuild, &expected, rx);
        let bad = unusable(path);
        let feed = async move {
            // Owned here, so that the import is abandoned when this side fails.
            let tx = tx;
            for (index, table) in tables {
                let mut entry = archive.read(index).await.map_err(&bad)?;
                let mut lines = Lines::default();
                let mut block = vec![0; COPY_BLOCK];
                loop {
                    let n = entry.read(&mut block).await.map_err(&bad)?;
                    let batches = if n == 0 { lines.finish()? } else { lines.push(&block[..n])? };
                    for rows in batches {
                        if tx.send(Incoming::Rows { table: table.clone(), rows }).await.is_err() {
                            // The import ended first; it has the reason.
                            return Ok(());
                        }
                    }
                    if n == 0 {
                        break;
                    }
                }
            }
            // Only now, after every entry was read to its end and its checksum held.
            let _ = tx.send(Incoming::Done).await;
            Ok::<(), Error>(())
        };
        let (imported, fed) = tokio::join!(import, feed);
        fed?;
        imported.map_err(|e| match e {
            mediarr_db::Error::UnknownTable(table) => Error::invalid(format!(
                "nothing was changed: the backup contains the table {table}, which this database does not have"
            )),
            mediarr_db::Error::Mismatch(_) | mediarr_db::Error::Db(_) | mediarr_db::Error::Migration { .. } => {
                Error::invalid(format!("nothing was changed: the backup could not be loaded ({e})"))
            }
            other => other.into(),
        })
    }

    /// The SQLite restore waiting for the next start, if there is one.
    pub async fn pending_restore(&self) -> Result<Option<PendingRestore>> {
        read_pending(&self.inner.fs, &self.restore_dir().join(PENDING_FILE)).await
    }

    /// Gives up the SQLite restore waiting for the next start. Returns whether one was waiting.
    pub async fn cancel_pending_restore(&self) -> Result<bool> {
        let _exclusive = self.inner.exclusive.lock().await;
        let fs = &self.inner.fs;
        let dir = self.restore_dir();
        let marker = dir.join(PENDING_FILE);
        let waiting = present(fs, &marker).await?;
        if waiting {
            fs.remove_file(&marker).await?;
        }
        let staged = dir.join(STAGED_DATABASE);
        if present(fs, &staged).await? {
            fs.remove_file(&staged).await?;
        }
        Ok(waiting)
    }

    /// Puts a waiting SQLite restore in place. Call at start, before the database is opened,
    /// with the filesystem gate and the database the application is configured for; if it
    /// fails the database must not be opened, because it may be only half replaced, and the
    /// next start continues where this one stopped.
    ///
    /// The database that is replaced is kept next to it under the name of the database file
    /// plus `.before-restore` (one copy: an older one is removed). If that database has a
    /// write-ahead log, the log holds changes that are not in the file yet; it moves along
    /// under the matching name, so that the kept copy is complete and the log is never
    /// applied to the restored file. The shared-memory file is an index of the log that
    /// SQLite makes again when needed, so it is removed.
    ///
    /// With PostgreSQL there is nothing to do: a restore there is complete when it returns.
    pub async fn apply_pending_restore(fs: &Fs, database: &DbConfig) -> Result<StartupRestore> {
        let DbConfig::Sqlite { path: database } = database else {
            return Ok(StartupRestore::Nothing);
        };
        let dir = fs.app_data().join(RESTORE_DIR);
        let marker = dir.join(PENDING_FILE);
        let Some(pending) = read_pending(fs, &marker).await? else {
            return Ok(StartupRestore::Nothing);
        };
        let backup = pending.backup;
        let staged = dir.join(STAGED_DATABASE);
        let incoming = beside(database, INCOMING_SUFFIX);

        if present(fs, &staged).await? {
            let mut start = [0u8; 16];
            let mut file = fs.open(&staged).await?;
            let is_database = match file.read_exact(&mut start).await {
                Ok(_) => &start == SQLITE_MAGIC,
                Err(e) if e.kind() == std::io::ErrorKind::UnexpectedEof => false,
                Err(e) => return Err(io_error("read", &staged)(e)),
            };
            drop(file);
            if !is_database {
                fs.remove_file(&marker).await?;
                fs.remove_file(&staged).await?;
                return Ok(StartupRestore::Discarded {
                    backup,
                    reason: "the file waiting to be restored is not a SQLite database".into(),
                });
            }
            // First the one step that can fail for reasons of its own (the database may be
            // on another disk than the data directory); nothing has been touched yet.
            match fs.rename(&staged, &incoming).await {
                Ok(()) => {}
                Err(e) if e.io_kind() == Some(std::io::ErrorKind::CrossesDevices) => {
                    fs.copy(&staged, &incoming).await?;
                    fs.remove_file(&staged).await?;
                }
                Err(e) => return Err(e.into()),
            }
        }
        if !present(fs, &incoming).await? {
            fs.remove_file(&marker).await?;
            return Ok(StartupRestore::NothingStaged { backup });
        }

        // From here on every step is a rename or a removal next to the database, and each
        // start repeats exactly the steps that are still to do.
        let previous = beside(database, BEFORE_RESTORE_SUFFIX);
        if present(fs, database).await? {
            for suffix in ["", "-wal", "-shm"] {
                let old = beside(&previous, suffix);
                if present(fs, &old).await? {
                    fs.remove_file(&old).await?;
                }
            }
            fs.rename(database, &previous).await?;
        }
        let kept = present(fs, &previous).await?;
        let log = beside(database, "-wal");
        if present(fs, &log).await? {
            if kept {
                fs.rename(&log, &beside(&previous, "-wal")).await?;
            } else {
                fs.remove_file(&log).await?;
            }
        }
        let index = beside(database, "-shm");
        if present(fs, &index).await? {
            fs.remove_file(&index).await?;
        }
        fs.rename(&incoming, database).await?;
        fs.remove_file(&marker).await?;
        tracing::warn!(backup = %backup, database = %database.display(), "the database was replaced by a restored backup");
        Ok(StartupRestore::Applied { backup, previous: kept.then_some(previous) })
    }

    /// The command that makes a backup, to register with the command queue.
    pub fn command(&self) -> Arc<dyn CommandHandler> {
        Arc::new(BackupCommand { backups: self.clone() })
    }

    /// The scheduled task that makes backups, with the interval from the settings as they
    /// are now. A stored task keeps its own interval; see [`Backups::sync_schedule`].
    pub fn task(&self) -> TaskDefinition {
        let settings: BackupSettings = self.inner.settings.get();
        TaskDefinition::every(BACKUP_COMMAND, DAY * settings.interval_days.max(1)).min(DAY)
    }

    /// Makes the scheduled task run as often as the settings say. Call after the scheduler
    /// has stored its tasks, and again when the backup settings change.
    pub async fn sync_schedule(&self, scheduler: &Scheduler) -> Result<()> {
        let settings: BackupSettings = self.inner.settings.get();
        let wanted = i64::from(settings.interval_days) * DAY.as_secs() as i64;
        if scheduler.get(BACKUP_COMMAND).await?.interval_secs != wanted {
            scheduler.set_interval(BACKUP_COMMAND, wanted).await?;
        }
        Ok(())
    }
}

const DAY: Duration = Duration::from_secs(24 * 60 * 60);

async fn read_pending(fs: &Fs, marker: &Path) -> Result<Option<PendingRestore>> {
    let text = match fs.read_to_string(marker).await {
        Ok(text) => text,
        Err(e) if not_found(&e) => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    serde_json::from_str(&text).map(Some).map_err(|e| {
        Error::invalid(format!(
            "the record of a waiting restore, {}, cannot be read ({e}); remove it to start without restoring",
            marker.display()
        ))
    })
}

/// Splits the text of a table's entry into rows and groups them into batches.
#[derive(Default)]
struct Lines {
    /// The beginning of a row whose end has not arrived yet.
    partial: Vec<u8>,
    batch: Vec<String>,
    batch_bytes: usize,
}

impl Lines {
    fn row(&mut self, line: &[u8], ready: &mut Vec<Vec<String>>) -> Result<()> {
        if line.iter().all(u8::is_ascii_whitespace) {
            return Ok(());
        }
        let Ok(text) = std::str::from_utf8(line) else {
            return Err(Error::invalid("this is not a usable backup archive: a row is not valid UTF-8"));
        };
        self.batch_bytes += text.len();
        self.batch.push(text.to_string());
        if self.batch.len() >= LOAD_BATCH_ROWS || self.batch_bytes >= LOAD_BATCH_BYTES {
            self.batch_bytes = 0;
            ready.push(std::mem::take(&mut self.batch));
        }
        Ok(())
    }

    /// Takes in the next piece of the entry and returns the batches it completes.
    fn push(&mut self, mut data: &[u8]) -> Result<Vec<Vec<String>>> {
        let mut ready = Vec::new();
        while let Some(end) = data.iter().position(|b| *b == b'\n') {
            let (line, rest) = data.split_at(end);
            data = &rest[1..];
            if self.partial.is_empty() {
                self.row(line, &mut ready)?;
            } else {
                self.partial.extend_from_slice(line);
                let whole = std::mem::take(&mut self.partial);
                self.row(&whole, &mut ready)?;
            }
        }
        if self.partial.len() + data.len() > MAX_ROW_BYTES {
            return Err(Error::invalid(format!(
                "this is not a usable backup archive: a row is longer than {MAX_ROW_BYTES} bytes"
            )));
        }
        self.partial.extend_from_slice(data);
        Ok(ready)
    }

    /// The entry has ended: returns what is left, a last row without line end included.
    fn finish(&mut self) -> Result<Vec<Vec<String>>> {
        let mut ready = Vec::new();
        let last = std::mem::take(&mut self.partial);
        self.row(&last, &mut ready)?;
        if !self.batch.is_empty() {
            self.batch_bytes = 0;
            ready.push(std::mem::take(&mut self.batch));
        }
        Ok(ready)
    }
}

/// Checks that an archive is a backup and returns its manifest.
///
/// The manifest must be there and readable, and the archive must hold exactly the entries
/// such a backup has: nothing is missing, nothing is extra, and so no entry has a name that
/// was not expected (a name with `..` or a leading `/` is simply an entry that should not be
/// there). With `deep`, every entry is also unpacked once, without keeping the data, to see
/// that it has the length and checksum it declares.
async fn validate(archive: &mut ZipReader<BufReader<ReadFile>>, path: &Path, deep: bool) -> Result<Manifest> {
    let bad = unusable(path);
    let not_a_backup =
        |reason: String| Error::invalid(format!("this is not a usable backup archive: {reason}"));
    let Some(index) = archive.find(MANIFEST_ENTRY) else {
        return Err(not_a_backup(format!("it has no {MANIFEST_ENTRY}")));
    };
    let text = archive.read(index).await.map_err(&bad)?.read_all(MAX_MANIFEST_BYTES).await.map_err(&bad)?;
    let manifest: Manifest = serde_json::from_slice(&text)
        .map_err(|e| not_a_backup(format!("its {MANIFEST_ENTRY} cannot be read ({e})")))?;
    if manifest.format == 0 || manifest.format > FORMAT_VERSION {
        return Err(not_a_backup(format!(
            "it is in backup format {}, and this version of Mediarr reads up to format {FORMAT_VERSION}",
            manifest.format
        )));
    }
    let rows_per_table = match manifest.engine.as_str() {
        "sqlite" => false,
        "postgres" => true,
        other => return Err(not_a_backup(format!("it names the unknown database engine {other:?}"))),
    };

    let mut unpacked = 0u64;
    let mut has_database = false;
    let mut tables: BTreeSet<&str> = BTreeSet::new();
    for entry in archive.entries() {
        unpacked = unpacked.saturating_add(entry.size);
        let expected = match entry.name.as_str() {
            MANIFEST_ENTRY => true,
            CONFIG_ENTRY => {
                if entry.size > MAX_CONFIG_BYTES as u64 {
                    return Err(not_a_backup(format!("its {CONFIG_ENTRY} is {} bytes long", entry.size)));
                }
                true
            }
            DATABASE_ENTRY if !rows_per_table => {
                has_database = true;
                true
            }
            name => match table_of_entry(name) {
                Some(table) if rows_per_table && manifest.tables.contains_key(table) => tables.insert(table),
                _ => false,
            },
        };
        if !expected {
            return Err(not_a_backup(format!(
                "it contains {:?}, which does not belong in a backup",
                entry.name
            )));
        }
    }
    if unpacked > MAX_UNPACKED_BYTES {
        return Err(not_a_backup(format!("it claims to unpack to {unpacked} bytes")));
    }
    if rows_per_table {
        if let Some(missing) = manifest.tables.keys().find(|t| !tables.contains(t.as_str())) {
            return Err(not_a_backup(format!("the rows of the table {missing} are missing")));
        }
    } else if !has_database {
        return Err(not_a_backup(format!("it has no {DATABASE_ENTRY}")));
    }

    if deep {
        for index in 0..archive.entries().len() {
            archive.read(index).await.map_err(&bad)?.verify().await.map_err(&bad)?;
        }
    }
    Ok(manifest)
}

/// The command behind [`BACKUP_COMMAND`].
struct BackupCommand {
    backups: Backups,
}

/// The kind of backup a command body asks for. An empty body is the scheduled task's.
fn kind_in(body: &serde_json::Value) -> std::result::Result<BackupKind, String> {
    let wrong = || {
        "the Backup command takes { \"kind\": \"manual\" | \"scheduled\" | \"update\" } or nothing"
            .to_string()
    };
    let fields = match body {
        serde_json::Value::Null => return Ok(BackupKind::Scheduled),
        serde_json::Value::Object(fields) => fields,
        _ => return Err(wrong()),
    };
    if fields.keys().any(|k| k != "kind") {
        return Err(wrong());
    }
    match fields.get("kind") {
        None => Ok(BackupKind::Scheduled),
        Some(kind) => serde_json::from_value(kind.clone()).map_err(|_| wrong()),
    }
}

#[async_trait::async_trait]
impl CommandHandler for BackupCommand {
    fn name(&self) -> &'static str {
        BACKUP_COMMAND
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn validate(&self, body: &serde_json::Value) -> std::result::Result<(), String> {
        kind_in(body).map(drop)
    }

    async fn run(
        &self,
        ctx: &CommandContext,
        body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let kind = kind_in(&body)?;
        ctx.progress("Backing up the database").await;
        let backup =
            self.backups.create_unless(kind, &|| ctx.is_cancelled()).await.map_err(|e| e.to_string())?;
        // An old backup that cannot be removed is no reason to call the new one failed.
        let removed = match self.backups.trim().await {
            Ok(removed) => removed.len(),
            Err(e) => {
                tracing::warn!(error = %e, "expired backups could not be removed");
                0
            }
        };
        Ok(Some(match removed {
            0 => format!("Backup created: {}", backup.name),
            1 => format!("Backup created: {}; 1 expired backup removed", backup.name),
            n => format!("Backup created: {}; {n} expired backups removed", backup.name),
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backup_settings_have_the_documented_defaults_and_refuse_nonsense() {
        let defaults = BackupSettings::default();
        assert_eq!(
            (defaults.folder.as_str(), defaults.interval_days, defaults.retention_days),
            ("backups", 7, 28)
        );
        assert!(defaults.validate().is_ok());
        let with = |folder: &str, interval_days, retention_days| BackupSettings {
            folder: folder.into(),
            interval_days,
            retention_days,
        };
        assert!(with("/mnt/backups", 0, 1).validate().is_ok());
        assert!(with("nested/backups", 365, 3650).validate().is_ok());
        for bad in [
            with("", 7, 28),
            with(" backups", 7, 28),
            with("../outside", 7, 28),
            with("a/../../b", 7, 28),
            with("backups", 366, 28),
            with("backups", 7, 0),
            with("backups", 7, 3651),
        ] {
            assert!(bad.validate().is_err(), "{bad:?} should be refused");
        }
        // A section saved by a version that knew fewer fields still loads.
        let partial: BackupSettings = serde_json::from_str(r#"{"retentionDays": 3}"#).unwrap();
        assert_eq!(partial, with("backups", 7, 3));
    }

    #[test]
    fn ids_are_stable_small_enough_for_json_and_differ_by_kind_and_name() {
        let a = id_of(BackupKind::Manual, "mediarr_backup_v0.1.0_2026.12.13_10.00.00.zip");
        assert_eq!(a, id_of(BackupKind::Manual, "mediarr_backup_v0.1.0_2026.12.13_10.00.00.zip"));
        assert_eq!(a, 2_822_322_876_243_818, "the id of a name must never change between versions");
        assert_ne!(a, id_of(BackupKind::Scheduled, "mediarr_backup_v0.1.0_2026.12.13_10.00.00.zip"));
        assert_ne!(a, id_of(BackupKind::Manual, "mediarr_backup_v0.1.0_2026.12.13_10.00.01.zip"));
        for name in ["", "a", "b.zip", "ü.zip"] {
            assert!((1..(1 << 53)).contains(&id_of(BackupKind::Update, name)));
        }
    }

    #[test]
    fn the_time_of_a_backup_is_read_from_its_name() {
        let at = |text: &str| DateTime::parse_from_rfc3339(text).unwrap().with_timezone(&Utc);
        assert_eq!(
            time_in_name("mediarr_backup_v0.1.0_2026.12.13_10.20.30.zip"),
            Some(at("2026-12-13T10:20:30Z"))
        );
        assert_eq!(
            time_in_name("mediarr_backup_v1.2.3-beta.1_2031.01.02_03.04.05_2.zip"),
            Some(at("2031-01-02T03:04:05Z"))
        );
        assert_eq!(time_in_name("holiday.zip"), None);
        assert_eq!(time_in_name("mediarr_backup_v0.1.0_2026.13.40_10.20.30.zip"), None);
        assert_eq!(time_in_name(""), None);
    }

    #[test]
    fn only_plain_zip_names_are_kept_from_an_upload() {
        for good in ["mediarr_backup_v0.1.0_2026.12.13_10.20.30.zip", "before-upgrade.zip", "a.zip"] {
            assert!(acceptable_upload_name(good), "{good}");
        }
        for bad in [
            "",
            ".zip",
            ".hidden.zip",
            "backup.tar",
            "../backup.zip",
            "dir/backup.zip",
            "dir\\backup.zip",
            "back up.zip",
            "bäckup.zip",
            "backup.zip\0",
        ] {
            assert!(!acceptable_upload_name(bad), "{bad:?}");
        }
        assert!(!acceptable_upload_name(&format!("{}.zip", "a".repeat(200))));
    }

    #[test]
    fn only_entries_named_like_a_table_file_count_as_tables() {
        assert_eq!(table_of_entry("tables/title.jsonl"), Some("title"));
        assert_eq!(table_of_entry("tables/schema_migration.jsonl"), Some("schema_migration"));
        for bad in [
            "tables/.jsonl",
            "tables/../title.jsonl",
            "tables/a/b.jsonl",
            "tables/title.json",
            "title.jsonl",
            "/tables/title.jsonl",
            "tables/ti tle.jsonl",
            "tables/title\".jsonl",
        ] {
            assert_eq!(table_of_entry(bad), None, "{bad:?}");
        }
    }

    #[test]
    fn a_backup_fits_when_its_migrations_are_known_in_the_same_order() {
        let list = |names: &[&str]| names.iter().map(|n| n.to_string()).collect::<Vec<_>>();
        let known = list(&["a_1", "a_2", "a_3", "b_1"]);
        assert!(check_migrations(&list(&["a_1", "a_2", "a_3", "b_1"]), &known).is_ok());
        assert!(check_migrations(&list(&["a_1", "a_2"]), &known).is_ok(), "an older backup");
        assert!(check_migrations(&list(&["a_1", "b_1"]), &known).is_ok(), "older, with a module");
        assert!(check_migrations(&[], &known).is_ok());
        let newer = check_migrations(&list(&["a_1", "a_2", "a_3", "a_4"]), &known).unwrap_err();
        assert!(newer.to_string().contains("newer version") && newer.to_string().contains("a_4"));
        let shuffled = check_migrations(&list(&["a_2", "a_1"]), &known).unwrap_err();
        assert!(shuffled.to_string().contains("order"));
        assert!(check_migrations(&list(&["a_1", "a_1"]), &known).is_err());
    }

    #[test]
    fn the_backup_command_reads_its_kind_and_refuses_anything_else() {
        use serde_json::json;
        assert_eq!(kind_in(&json!({})), Ok(BackupKind::Scheduled));
        assert_eq!(kind_in(&json!(null)), Ok(BackupKind::Scheduled));
        assert_eq!(kind_in(&json!({"kind": "manual"})), Ok(BackupKind::Manual));
        assert_eq!(kind_in(&json!({"kind": "scheduled"})), Ok(BackupKind::Scheduled));
        assert_eq!(kind_in(&json!({"kind": "update"})), Ok(BackupKind::Update));
        for bad in [
            json!({"kind": "weekly"}),
            json!({"kind": 1}),
            json!({"type": "manual"}),
            json!([]),
            json!("manual"),
        ] {
            assert!(kind_in(&bad).is_err(), "{bad}");
        }
    }

    #[test]
    fn rows_are_split_at_line_ends_wherever_the_pieces_break() {
        let text = "{\"a\":1}\n{\"b\":\"x\"}\n\n{\"c\":[1,2]}";
        for piece in [1, 2, 3, 7, 8, 100] {
            let mut lines = Lines::default();
            let mut rows = Vec::new();
            for chunk in text.as_bytes().chunks(piece) {
                rows.extend(lines.push(chunk).unwrap().into_iter().flatten());
            }
            rows.extend(lines.finish().unwrap().into_iter().flatten());
            assert_eq!(rows, ["{\"a\":1}", "{\"b\":\"x\"}", "{\"c\":[1,2]}"], "in pieces of {piece}");
        }
    }

    #[test]
    fn rows_are_grouped_into_batches_of_bounded_size() {
        let mut lines = Lines::default();
        let mut text = String::new();
        for i in 0..(LOAD_BATCH_ROWS * 2 + 10) {
            text.push_str(&format!("{{\"id\":{i}}}\n"));
        }
        let mut batches = lines.push(text.as_bytes()).unwrap();
        batches.extend(lines.finish().unwrap());
        let sizes: Vec<usize> = batches.iter().map(Vec::len).collect();
        assert_eq!(sizes, [LOAD_BATCH_ROWS, LOAD_BATCH_ROWS, 10]);

        // A few very long rows end a batch by size, well before the row limit.
        let mut lines = Lines::default();
        let long = format!("{{\"v\":\"{}\"}}\n", "x".repeat(LOAD_BATCH_BYTES / 2));
        let mut batches = Vec::new();
        for _ in 0..5 {
            batches.extend(lines.push(long.as_bytes()).unwrap());
        }
        batches.extend(lines.finish().unwrap());
        let sizes: Vec<usize> = batches.iter().map(Vec::len).collect();
        assert_eq!(sizes, [2, 2, 1]);
    }

    #[test]
    fn a_row_without_end_is_refused_once_it_is_absurdly_long() {
        let mut lines = Lines::default();
        let piece = vec![b'x'; 1024 * 1024];
        let mut refused = false;
        for _ in 0..=(MAX_ROW_BYTES / piece.len()) {
            if lines.push(&piece).is_err() {
                refused = true;
                break;
            }
        }
        assert!(refused);
        assert!(Lines::default().push(&[0xff, 0xfe, b'\n']).is_err(), "rows must be text");
    }
}
