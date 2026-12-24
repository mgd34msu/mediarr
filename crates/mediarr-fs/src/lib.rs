//! The only filesystem mutation path in Mediarr.
//!
//! Every write, create, rename, link, permission change and delete in the application goes through
//! [`Fs`]. Direct use of `std::fs` / `tokio::fs` is rejected everywhere else in the workspace, by
//! clippy (see `clippy.toml`) and by the source scan in `tools/scan/`.
//!
//! # Safe mode
//!
//! When [`FsConfig::safe_mode`] is set, every mutation that would change anything outside the
//! application data directory fails with [`FsError::SafeMode`] before touching the disk. The
//! application data directory (database, logs, caches, backups) stays writable so the process
//! itself can run.
//!
//! The decision is made on the location the operating system would actually reach (see
//! [`resolve`]): symbolic links are followed component by component and `..` is applied to the
//! directory really arrived at. Operations that replace or remove a directory entry (remove,
//! rename, link creation) are judged by where that entry lives; operations that open the path
//! (write, truncate, chmod, chown, copy) are judged by where the path leads. A path whose
//! location cannot be determined is refused.
//!
//! The decision is not what keeps a mutation inside the data directory, though. In safe mode
//! nothing is done by path: every mutation is carried out relative to an open handle on the
//! data directory, and the operating system refuses any path that would leave it (see
//! `sandbox`). A disagreement between the decision and the disk, or a link swapped in after
//! the decision, ends in an error, not in a write somewhere else.
//!
//! A data directory that does not exist yet is made by the first call that asks for it
//! ([`Fs::create_dir_all`], [`Fs::mark_safe_mode`]). The directory that is to hold it must be
//! there already: a directory above the data directory lies outside it, so in safe mode it is
//! not made, and the call is refused with nothing created.
//!
//! Two further rules close the ways a file outside can be reached from inside:
//!
//! - a symbolic link may only be created when it leads to a place inside the data directory;
//! - a file inside the data directory that has another name (a hard link) is not changed in
//!   place, replaced or removed, because the other name may be in a library.
//!
//! One write is outside these rules: the line a test run records for each database connection,
//! in the file its environment names (see [`Fs::append_connect_record`]).

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // This crate is the gate the lints point everyone else to.

mod copy;
mod file;
mod folders;
mod mounts;
mod process;
mod resolve;
mod sandbox;
mod temporary;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

pub use file::{ReadFile, WriteFile};
pub use folders::{FilesBelow, FolderState, Identity, Link};
pub use mounts::AlsoAt;
pub use process::{Program, ProgramOutput, limit_memory_arenas, restart_as, restart_current_process};
pub use resolve::{Last, resolve, resolve_with};
use sandbox::{Open, Outcome, Stop};
pub use temporary::{is_temporary, temporary_beside};

/// How far the clock of a file server may differ from this machine's before a date is taken
/// for that of another file (see [`Fs::remove_leftover`]).
const LEFTOVER_CLOCK_DIFFERENCE: std::time::Duration = std::time::Duration::from_secs(12 * 3600);

/// Configuration for the filesystem gate.
#[derive(Debug, Clone)]
pub struct FsConfig {
    /// When true, mutations outside `app_data` are refused.
    pub safe_mode: bool,
    /// Directory owned by the application (database, logs, caches, backups).
    pub app_data: PathBuf,
}

/// A filesystem operation that changes state.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mutation {
    Write,
    Append,
    CreateFile,
    CreateDir,
    RemoveFile,
    RemoveDir,
    RemoveDirAll,
    Rename,
    Copy,
    HardLink,
    Symlink,
    SetPermissions,
    SetModified,
    Chown,
    /// Starting an external program, which could change anything.
    Execute,
}

impl Mutation {
    /// Every mutation the gate knows about. Used by tests to prove the gate is exhaustive.
    pub const ALL: [Mutation; 15] = [
        Mutation::Write,
        Mutation::Append,
        Mutation::CreateFile,
        Mutation::CreateDir,
        Mutation::RemoveFile,
        Mutation::RemoveDir,
        Mutation::RemoveDirAll,
        Mutation::Rename,
        Mutation::Copy,
        Mutation::HardLink,
        Mutation::Symlink,
        Mutation::SetPermissions,
        Mutation::SetModified,
        Mutation::Chown,
        Mutation::Execute,
    ];
}

#[derive(Debug, thiserror::Error)]
pub enum FsError {
    #[error("safe mode: refused {op:?} on {path}")]
    SafeMode { op: Mutation, path: PathBuf },
    #[error("{op} {path}{}: {source}", .to.as_ref().map(|to| format!(" to {}", to.display())).unwrap_or_default())]
    Io {
        op: &'static str,
        path: PathBuf,
        /// Where the file was to go, when it was to be moved or copied: the fault can be there
        /// as well, such as a full disk or a folder that may not be written to.
        to: Option<PathBuf>,
        #[source]
        source: std::io::Error,
    },
}

impl FsError {
    pub fn is_safe_mode(&self) -> bool {
        matches!(self, FsError::SafeMode { .. })
    }

    pub fn io_kind(&self) -> Option<std::io::ErrorKind> {
        match self {
            FsError::Io { source, .. } => Some(source.kind()),
            FsError::SafeMode { .. } => None,
        }
    }

    /// The error of an operation that was to bring a file to `target`.
    fn on_the_way(mut self, target: &Path) -> Self {
        if let FsError::Io { to, .. } = &mut self {
            *to = Some(target.to_path_buf());
        }
        self
    }
}

pub type Result<T> = std::result::Result<T, FsError>;

fn io(op: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> FsError {
    let path = path.to_path_buf();
    move |source| FsError::Io { op, path, to: None, source }
}

/// Name of the file in the data directory that keeps safe mode on, whatever anyone asks for.
/// It is written when data from real installs is imported (see [`Fs::mark_safe_mode`]); no
/// gate removes or changes it, and nothing in the running application can.
///
/// The file is one of two places the mark is kept: the application writes the same mark into
/// its database, so that the imported data stays marked when it is reached from another data
/// directory or travels in a backup. Removing the file by hand therefore does not turn safe
/// mode off. The one way is the program's own `lift-safe-mode` command, which the user runs
/// while the application is stopped; it clears both places (see [`lift_safe_mode_mark`]).
pub const SAFE_MODE_MARKER: &str = "safe-mode";

/// Name of the file in the data directory that a running application holds locked, so that a
/// second process cannot use the same data directory.
pub const INSTANCE_LOCK: &str = "mediarr.lock";

/// The environment variable in which a test run names the file its database connections are
/// recorded in. The verify script sets it for the test programs it starts and reads the file
/// afterwards, to show which database engine each program really used. An installation has no
/// use for it.
pub const CONNECT_RECORD: &str = "MEDIARR_DB_CONNECT_LOG";

/// A file held under an exclusive lock for as long as this value lives. The lock belongs to
/// this handle: another handle on the same file cannot take it, in this process or another,
/// and the operating system lets go of it when the process ends, however it ends.
#[derive(Debug)]
pub struct FileLock {
    path: PathBuf,
    _file: std::fs::File,
}

impl FileLock {
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// Removes the safe-mode mark from the data directory at `app_data`, and says whether there
/// was one.
///
/// This is not a method of [`Fs`], and no gate can do it: it is the file half of the one
/// deliberate way out of safe mode, the `lift-safe-mode` command that the user runs on a
/// stopped application. Nothing else may call it. It refuses in a process that is held to
/// safe mode: such a process runs the application, and the application never lifts its own
/// rules.
pub fn lift_safe_mode_mark(app_data: &Path) -> Result<bool> {
    let app_data = resolve(app_data).unwrap_or_else(|_| app_data.to_path_buf());
    let marker = app_data.join(SAFE_MODE_MARKER);
    if PROCESS.get().is_some() {
        return Err(io("lift safe mode", &marker)(std::io::Error::other(
            "this process is held to safe mode; safe mode is lifted by the lift-safe-mode command while the application is stopped",
        )));
    }
    match std::fs::symlink_metadata(&marker) {
        Ok(meta) if meta.is_dir() => std::fs::remove_dir(&marker).map_err(io("lift safe mode", &marker))?,
        Ok(_) => std::fs::remove_file(&marker).map_err(io("lift safe mode", &marker))?,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(false),
        Err(e) => return Err(io("lift safe mode", &marker)(e)),
    }
    Ok(true)
}

/// The gate the whole process is held to (see [`Fs::hold_process_to_safe_mode`]).
static PROCESS: OnceLock<Fs> = OnceLock::new();

/// The data directory this process is confined to, when it has been held to safe mode.
/// Everything that must behave differently in safe mode, the outbound HTTP client included,
/// reads this, so that no part of the process can be in a different mode than the rest.
pub fn process_safe_mode() -> Option<&'static Path> {
    PROCESS.get().map(|fs| fs.inner.app_data.as_path())
}

/// Whether the data directory at `app_data` (its real location) is marked. Anything that is
/// not a clear "there is no marker" counts as marked.
fn marked(app_data: &Path) -> bool {
    match std::fs::symlink_metadata(app_data.join(SAFE_MODE_MARKER)) {
        Ok(_) => true,
        Err(e) => e.kind() != std::io::ErrorKind::NotFound,
    }
}

fn is_marker(rel: &Path) -> bool {
    rel.to_str().is_some_and(|name| name.eq_ignore_ascii_case(SAFE_MODE_MARKER))
}

#[derive(Debug)]
struct Inner {
    /// A gate that only reads: it refuses every change, whatever the process is held to.
    read_only: bool,
    /// Set at creation or by marking; never cleared.
    safe_mode: AtomicBool,
    app_data: PathBuf,
    /// False when the data directory is a filesystem root: everything would count as
    /// application data, so in safe mode nothing does.
    app_data_usable: bool,
    refused: AtomicU64,
    /// Handle on the data directory that safe-mode mutations are carried out through.
    root: OnceLock<Arc<cap_std::fs::Dir>>,
}

/// Handle to the filesystem gate. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Fs {
    inner: Arc<Inner>,
}

/// The space of one filesystem.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiskSpace {
    /// Bytes available to the user the application runs as.
    pub free: u64,
    pub total: u64,
    /// Identifies the filesystem: equal for two paths exactly when they are on the same one.
    /// The byte counts cannot serve for that, because they change while they are being read.
    pub volume: u64,
}

/// What the operating system uses to tell filesystems apart.
#[cfg(unix)]
fn volume_of(path: &Path) -> std::io::Result<u64> {
    use std::os::unix::fs::MetadataExt;
    Ok(std::fs::metadata(path)?.dev())
}

/// Where there is no device number, the drive or share a path lives on tells filesystems apart.
#[cfg(not(unix))]
fn volume_of(path: &Path) -> std::io::Result<u64> {
    use std::hash::{Hash, Hasher};
    let full = std::fs::canonicalize(path)?;
    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    full.components().next().map(|c| c.as_os_str().to_ascii_lowercase()).hash(&mut hasher);
    Ok(hasher.finish())
}

/// One entry of a directory listing.
#[derive(Debug, Clone)]
pub struct Entry {
    pub path: PathBuf,
    pub file_name: std::ffi::OsString,
    pub is_dir: bool,
    pub is_file: bool,
    pub is_symlink: bool,
}

impl Fs {
    pub fn new(config: FsConfig) -> Self {
        process::note_own_program();
        // The data directory may not exist yet; what exists of it is resolved through links.
        let app_data = resolve(&config.app_data).unwrap_or_else(|_| config.app_data.clone());
        let app_data_usable = app_data.is_absolute() && app_data.parent().is_some();
        // A marked data directory is in safe mode whoever builds the gate and whatever they ask.
        let safe_mode = config.safe_mode || marked(&app_data);
        let root = OnceLock::new();
        if safe_mode
            && app_data_usable
            && let Ok(dir) = sandbox::open_root(&app_data, false)
        {
            // Taken now, so that nothing done to the path later can move the gate elsewhere.
            let _ = root.set(Arc::new(dir));
        }
        Self {
            inner: Arc::new(Inner {
                read_only: false,
                safe_mode: AtomicBool::new(safe_mode),
                app_data,
                app_data_usable,
                refused: AtomicU64::new(0),
                root,
            }),
        }
    }

    /// A gate that refuses every change, everywhere: it is in safe mode and has no data
    /// directory of its own, also in a process that is held to one. For reading before the
    /// application knows where its data directory is, which its configuration file says.
    pub fn read_only() -> Self {
        Self {
            inner: Arc::new(Inner {
                read_only: true,
                safe_mode: AtomicBool::new(true),
                app_data: PathBuf::new(),
                app_data_usable: false,
                refused: AtomicU64::new(0),
                root: OnceLock::new(),
            }),
        }
    }

    /// Whether this gate refuses changes outside the data directory: because it was created
    /// so, because its data directory is marked, or because the process is held to safe mode.
    pub fn safe_mode(&self) -> bool {
        self.held().is_some()
    }

    /// The rules that apply to this gate right now: those the process is held to if there are
    /// any, else its own if it is in safe mode, else none.
    fn held(&self) -> Option<&Inner> {
        // Stricter than anything the process can be held to: nowhere is this gate's own.
        if self.inner.read_only {
            return Some(&self.inner);
        }
        if let Some(process) = PROCESS.get() {
            return Some(&process.inner);
        }
        self.inner.safe_mode.load(Ordering::SeqCst).then_some(&*self.inner)
    }

    /// Makes this gate's safe mode the rule for the whole process, for good: from now on every
    /// gate in the process, however and whenever it was built, refuses what this one refuses
    /// and is confined to this one's data directory.
    ///
    /// The application calls this at start when it runs in safe mode. Fails when this gate is
    /// not in safe mode, or when the process is already held to another data directory.
    pub fn hold_process_to_safe_mode(&self) -> Result<()> {
        let refuse = |why: String| Err(io("safe mode", &self.inner.app_data)(std::io::Error::other(why)));
        if !self.inner.safe_mode.load(Ordering::SeqCst) {
            return refuse("this gate is not in safe mode".into());
        }
        if !self.inner.app_data_usable {
            return refuse("a filesystem root cannot be a data directory".into());
        }
        let held = PROCESS.get_or_init(|| self.clone());
        if held.inner.app_data != self.inner.app_data {
            return refuse(format!(
                "this process is already held to safe mode on {}",
                held.inner.app_data.display()
            ));
        }
        Ok(())
    }

    /// Marks the data directory as holding imported data and puts this gate, and the process,
    /// in safe mode from this moment. The mark survives restarts; the application has no way
    /// to take it back. Whoever calls this also writes the mark into the database (the core's
    /// `mark_safe_mode` does both), so that the data stays marked wherever it is opened from.
    pub async fn mark_safe_mode(&self) -> Result<()> {
        let marker = self.inner.app_data.join(SAFE_MODE_MARKER);
        if !self.inner.app_data_usable {
            return Err(io("mark", &marker)(std::io::Error::other(
                "a filesystem root cannot be a data directory",
            )));
        }
        // Safe first: if the mark cannot be written, the process is at least confined until it
        // stops, and the caller is told.
        self.inner.safe_mode.store(true, Ordering::SeqCst);
        self.hold_process_to_safe_mode()?;
        let fs = self.clone();
        tokio::task::spawn_blocking(move || {
            let root = Self::root_with(&fs.inner, true)?;
            Ok(sandbox::ensure_file(&root, Path::new(SAFE_MODE_MARKER))?)
        })
        .await
        .unwrap_or_else(|e| Err(Stop::Io(std::io::Error::other(e.to_string()))))
        // A refusal here is about the data directory: the directory to make it in is missing.
        .map_err(|stop| self.stopped(stop, Mutation::CreateDir, "mark", &marker))
    }

    /// Whether the data directory itself carries the mark (see [`SAFE_MODE_MARKER`]), as
    /// distinct from safe mode having been asked for. Anything that is not a clear "there is
    /// no marker" counts as marked.
    pub fn data_dir_marked(&self) -> bool {
        self.inner.app_data_usable && marked(&self.inner.app_data)
    }

    /// Opens `path`, creating the file if it is not there, and takes an exclusive lock on it
    /// without waiting. The lock is held until the returned value is dropped.
    ///
    /// When someone else holds the lock, the error's [`FsError::io_kind`] is
    /// [`std::io::ErrorKind::WouldBlock`]. In safe mode the file must be inside the data
    /// directory, like any other file that is created.
    pub async fn lock_exclusive(&self, path: &Path) -> Result<FileLock> {
        let file = match self.target(Mutation::CreateFile, path, Last::Follow)? {
            None => {
                let owned = path.to_path_buf();
                tokio::task::spawn_blocking(move || {
                    std::fs::OpenOptions::new().create(true).append(true).open(owned)
                })
                .await
                .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
                .map_err(io("lock", path))?
            }
            Some(rel) => {
                self.sandboxed(Mutation::CreateFile, "lock", path, move |dir| {
                    sandbox::open_write(dir, &at(&rel), Open::Append)
                })
                .await?
            }
        };
        match file.try_lock() {
            Ok(()) => Ok(FileLock { path: path.to_path_buf(), _file: file }),
            Err(std::fs::TryLockError::WouldBlock) => Err(io("lock", path)(std::io::Error::new(
                std::io::ErrorKind::WouldBlock,
                "the file is locked by another process",
            ))),
            Err(std::fs::TryLockError::Error(e)) => Err(io("lock", path)(e)),
        }
    }

    pub fn app_data(&self) -> &Path {
        &self.inner.app_data
    }

    /// Number of mutations refused by safe mode since this gate was created.
    pub fn refused_count(&self) -> u64 {
        self.inner.refused.load(Ordering::Relaxed)
    }

    /// True when the file `path` leads to (following links) lies inside the application data
    /// directory. False when that cannot be determined.
    pub fn is_app_data(&self, path: &Path) -> bool {
        Self::locate(self.held().unwrap_or(&self.inner), path, Last::Follow).is_some()
    }

    /// Where `path` leads, relative to the data directory of `rule`; `None` when it leads
    /// outside or that cannot be determined.
    fn locate(rule: &Inner, path: &Path, last: Last) -> Option<PathBuf> {
        if !rule.app_data_usable {
            return None;
        }
        let real = resolve_with(path, last).ok()?;
        real.strip_prefix(&rule.app_data).ok().map(Path::to_path_buf)
    }

    fn refuse(&self, op: Mutation, path: &Path) -> FsError {
        self.inner.refused.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(target: "mediarr::safe_mode", ?op, path = %path.display(), "filesystem mutation refused");
        FsError::SafeMode { op, path: path.to_path_buf() }
    }

    /// Decides whether an operation that opens `path` (and so follows a final link) may proceed.
    pub fn check(&self, op: Mutation, path: &Path) -> Result<()> {
        self.target(op, path, Last::Follow).map(drop)
    }

    /// Decides whether an operation on the directory entry `path` itself (remove, rename, link
    /// creation: a final link is not followed) may proceed.
    pub fn check_entry(&self, op: Mutation, path: &Path) -> Result<()> {
        self.target(op, path, Last::Keep).map(drop)
    }

    /// The decision for one path. Without safe mode: `None`, do it by path as asked. In safe
    /// mode: the location relative to the data directory to carry the operation out at, or a
    /// refusal.
    fn target(&self, op: Mutation, path: &Path, last: Last) -> Result<Option<PathBuf>> {
        let Some(rule) = self.held() else {
            return Ok(None);
        };
        match Self::locate(rule, path, last) {
            // The mark that keeps safe mode on is not the application's to change.
            Some(rel) if !is_marker(&rel) => Ok(Some(rel)),
            _ => Err(self.refuse(op, path)),
        }
    }

    /// As [`Fs::target`], for operations on a directory entry. The data directory's own entry
    /// lives outside the data directory, so it is refused.
    fn entry(&self, op: Mutation, path: &Path) -> Result<Option<PathBuf>> {
        match self.target(op, path, Last::Keep)? {
            Some(rel) if rel.as_os_str().is_empty() => Err(self.refuse(op, path)),
            other => Ok(other),
        }
    }

    /// As [`Fs::entry`], and the path must also lead inside when a final link is followed: for
    /// operations whose treatment of a final link differs by platform.
    fn entry_strict(&self, op: Mutation, path: &Path) -> Result<Option<PathBuf>> {
        let rel = self.entry(op, path)?;
        self.target(op, path, Last::Follow)?;
        Ok(rel)
    }

    /// The error a caller sees for what stopped a safe-mode operation.
    fn stopped(&self, stop: Stop, op: Mutation, name: &'static str, path: &Path) -> FsError {
        match stop {
            Stop::Refused => self.refuse(op, path),
            Stop::Io(e) => io(name, path)(e),
        }
    }

    /// The handle on the data directory of `rule`. Opened once and kept: after that the path
    /// of the data directory is never used again to reach it.
    fn root_of(rule: &Inner) -> Outcome<Arc<cap_std::fs::Dir>> {
        Self::root_with(rule, false)
    }

    /// As [`Fs::root_of`], creating the data directory first if it is not there yet. The
    /// directory that is to hold it is not created: when that is missing, this is a refusal.
    fn root_with(rule: &Inner, create: bool) -> Outcome<Arc<cap_std::fs::Dir>> {
        if let Some(root) = rule.root.get() {
            return Ok(root.clone());
        }
        let opened = Arc::new(sandbox::open_root(&rule.app_data, create)?);
        Ok(rule.root.get_or_init(|| opened).clone())
    }

    /// Where a database engine that opens its own files may open the database at `path`.
    ///
    /// Such an engine cannot be handed a file handle, and it creates files of its own beside
    /// the database. It is given the real location of the file, with every link already
    /// followed, so that what it opens is what was checked here even if it reads paths
    /// differently. In safe mode that location must be inside the data directory, and neither
    /// the database nor the files the engine keeps beside it may be a link or have a second
    /// name, through which writing them would change a file somewhere else.
    pub fn database_file(&self, path: &Path) -> Result<PathBuf> {
        let real = resolve_with(path, Last::Follow).map_err(io("resolve", path))?;
        if let Some(rule) = self.held()
            && let Some(op) = self.database_refusal(rule, &real)?
        {
            return Err(self.refuse(op, path));
        }
        Ok(real)
    }

    /// Whether [`Fs::database_file`] would let the database at `path` be opened in safe mode.
    /// The answer is the same before safe mode is on, so that whoever is about to turn it on
    /// can ask first: a process whose database lies outside the data directory could not start
    /// again afterwards.
    pub fn database_fits_safe_mode(&self, path: &Path) -> Result<bool> {
        let real = resolve_with(path, Last::Follow).map_err(io("resolve", path))?;
        Ok(self.database_refusal(self.held().unwrap_or(&self.inner), &real)?.is_none())
    }

    /// What safe mode refuses about opening the database whose real location is `real`, if it
    /// refuses anything.
    fn database_refusal(&self, rule: &Inner, real: &Path) -> Result<Option<Mutation>> {
        let rel = match Self::locate(rule, real, Last::Keep) {
            Some(rel) if !rel.as_os_str().is_empty() && !is_marker(&rel) => rel,
            _ => return Ok(Some(Mutation::CreateFile)),
        };
        let root = Self::root_of(rule)
            .map_err(|stop| self.stopped(stop, Mutation::CreateFile, "open", &rule.app_data))?;
        for suffix in ["", "-wal", "-shm", "-journal"] {
            let mut name = rel.as_os_str().to_owned();
            name.push(suffix);
            if !sandbox::plain_file_or_nothing(&root, Path::new(&name)).map_err(io("stat", real))? {
                return Ok(Some(Mutation::Write));
            }
        }
        Ok(None)
    }

    /// Carries out a safe-mode mutation through the handle on the data directory.
    async fn sandboxed<T, F>(&self, op: Mutation, name: &'static str, path: &Path, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&cap_std::fs::Dir) -> Outcome<T> + Send + 'static,
    {
        let fs = self.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            let Some(rule) = fs.held() else {
                return Err(Stop::Io(std::io::Error::other("safe mode ended while a change was under way")));
            };
            let root = Self::root_of(rule)?;
            work(&root)
        })
        .await
        .unwrap_or_else(|e| Err(Stop::Io(std::io::Error::other(e.to_string()))));
        outcome.map_err(|stop| self.stopped(stop, op, name, path))
    }

    // ----- reads -------------------------------------------------------------------------------

    pub async fn read(&self, path: &Path) -> Result<Vec<u8>> {
        tokio::fs::read(path).await.map_err(io("read", path))
    }

    pub async fn read_to_string(&self, path: &Path) -> Result<String> {
        tokio::fs::read_to_string(path).await.map_err(io("read", path))
    }

    /// Opens a file for reading.
    pub async fn open(&self, path: &Path) -> Result<ReadFile> {
        tokio::fs::File::open(path).await.map(ReadFile::new).map_err(io("open", path))
    }

    pub async fn metadata(&self, path: &Path) -> Result<std::fs::Metadata> {
        tokio::fs::metadata(path).await.map_err(io("stat", path))
    }

    pub async fn symlink_metadata(&self, path: &Path) -> Result<std::fs::Metadata> {
        tokio::fs::symlink_metadata(path).await.map_err(io("lstat", path))
    }

    pub async fn exists(&self, path: &Path) -> bool {
        tokio::fs::try_exists(path).await.unwrap_or(false)
    }

    /// Free and total bytes of the filesystem that holds `path`.
    pub async fn disk_space(&self, path: &Path) -> Result<DiskSpace> {
        let owned = path.to_path_buf();
        let stats = tokio::task::spawn_blocking(move || {
            Ok::<_, std::io::Error>(DiskSpace {
                free: fs4::available_space(&owned)?,
                total: fs4::total_space(&owned)?,
                volume: volume_of(&owned)?,
            })
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e)));
        stats.map_err(io("disk space", path))
    }

    /// The mount point holding `path` when that filesystem is mounted read-only; `None` when
    /// it is writable or the mounts cannot be read (only Linux says).
    pub async fn read_only_mount(&self, path: &Path) -> Option<PathBuf> {
        let resolved = tokio::fs::canonicalize(path).await.ok()?;
        let table = tokio::fs::read_to_string("/proc/self/mounts").await.ok()?;
        // Mount points in the table escape spaces and the like as octal.
        let unescape = |text: &str| -> String {
            let mut out = String::new();
            let mut chars = text.chars().peekable();
            while let Some(c) = chars.next() {
                if c == '\\' {
                    let digits: String = chars.clone().take(3).collect();
                    if digits.len() == 3
                        && let Ok(code) = u8::from_str_radix(&digits, 8)
                    {
                        out.push(char::from(code));
                        for _ in 0..3 {
                            chars.next();
                        }
                        continue;
                    }
                }
                out.push(c);
            }
            out
        };
        let mut best: Option<(PathBuf, bool)> = None;
        for line in table.lines() {
            let mut parts = line.split_whitespace();
            let (Some(_device), Some(point), Some(_kind), Some(options)) =
                (parts.next(), parts.next(), parts.next(), parts.next())
            else {
                continue;
            };
            let point = PathBuf::from(unescape(point));
            if !resolved.starts_with(&point) {
                continue;
            }
            let longer = best.as_ref().is_none_or(|(b, _)| point.as_os_str().len() >= b.as_os_str().len());
            if longer {
                best = Some((point, options.split(',').any(|o| o == "ro")));
            }
        }
        best.filter(|(_, ro)| *ro).map(|(point, _)| point)
    }

    pub async fn read_link(&self, path: &Path) -> Result<PathBuf> {
        tokio::fs::read_link(path).await.map_err(io("readlink", path))
    }

    pub async fn canonicalize(&self, path: &Path) -> Result<PathBuf> {
        tokio::fs::canonicalize(path).await.map_err(io("canonicalize", path))
    }

    /// Lists a directory, sorted by file name.
    pub async fn read_dir(&self, path: &Path) -> Result<Vec<Entry>> {
        let mut rd = tokio::fs::read_dir(path).await.map_err(io("read_dir", path))?;
        let mut out = Vec::new();
        while let Some(e) = rd.next_entry().await.map_err(io("read_dir", path))? {
            let ft = e.file_type().await.map_err(io("read_dir", path))?;
            out.push(Entry {
                path: e.path(),
                file_name: e.file_name(),
                is_dir: ft.is_dir(),
                is_file: ft.is_file(),
                is_symlink: ft.is_symlink(),
            });
        }
        out.sort_by(|a, b| a.file_name.cmp(&b.file_name));
        Ok(out)
    }

    // ----- mutations ---------------------------------------------------------------------------

    pub async fn write(&self, path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
        let Some(rel) = self.target(Mutation::Write, path, Last::Follow)? else {
            return tokio::fs::write(path, contents).await.map_err(io("write", path));
        };
        let contents = contents.as_ref().to_vec();
        self.sandboxed(Mutation::Write, "write", path, move |dir| {
            sandbox::write(dir, &at(&rel), &contents, Open::Truncate)
        })
        .await
    }

    /// Writes to a sibling temporary file and renames it over `path`, so readers never see a
    /// partially written file. If `path` is a symbolic link, the link is replaced, not followed.
    ///
    /// The new contents are forced to the disk before the rename: after a power cut the file
    /// holds the old contents or the new ones, never nothing.
    ///
    /// A file that is replaced keeps its permissions, and its group and owner as far as this
    /// process may set them.
    pub async fn write_atomic(&self, path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
        let contents = contents.as_ref().to_vec();
        let Some(rel) = self.entry(Mutation::Write, path)? else {
            let target = path.to_path_buf();
            return tokio::task::spawn_blocking(move || {
                use copy::Place as _;
                use std::io::Write as _;
                let kept = std::fs::symlink_metadata(&target)
                    .ok()
                    .filter(std::fs::Metadata::is_file)
                    .and_then(|old| copy::Access::of_file(&old));
                // A file of this call's own making: one that is already there is not written
                // through, whatever it is.
                let (tmp, mut file) = temporary::new_beside(&target, |tmp| {
                    let mut options = std::fs::OpenOptions::new();
                    options.write(true).create_new(true);
                    // What replaces a file is read by nobody else until it has that file's
                    // rights.
                    #[cfg(unix)]
                    if kept.is_some() {
                        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
                    }
                    options.open(tmp)
                })?;
                // A disk that is full may say so only now.
                let written = file.write_all(&contents).and_then(|()| {
                    if let Some(kept) = kept {
                        kept.give(&file);
                    }
                    copy::if_offered(file.sync_all())
                });
                drop(file);
                written.and_then(|()| std::fs::rename(&tmp, &target)).inspect_err(|_| {
                    let _ = std::fs::remove_file(&tmp);
                })?;
                // The new name too, where the folder can be opened for it. The file is in
                // place either way, so this is not an error.
                let _ = copy::Anywhere.sync_names(&target);
                Ok(())
            })
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
            .map_err(io("write", path));
        };
        self.sandboxed(Mutation::Write, "write", path, move |dir| sandbox::write_atomic(dir, &rel, &contents))
            .await
    }

    pub async fn append(&self, path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        let Some(rel) = self.target(Mutation::Append, path, Last::Follow)? else {
            let mut f = tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .await
                .map_err(io("append", path))?;
            f.write_all(contents.as_ref()).await.map_err(io("append", path))?;
            return f.flush().await.map_err(io("append", path));
        };
        let contents = contents.as_ref().to_vec();
        self.sandboxed(Mutation::Append, "append", path, move |dir| {
            sandbox::write(dir, &at(&rel), &contents, Open::Append)
        })
        .await
    }

    /// Adds `line` to the record of database connections that a test run keeps, and says
    /// whether the environment asks for one (see [`CONNECT_RECORD`]).
    ///
    /// This is the one write that safe mode does not judge, and every gate answers it the
    /// same way. The record is evidence about a test run: the test runner reads it to see
    /// which database engine each program used, and a connection opened through a gate in
    /// safe mode has to show there like any other. So that this cannot be used to write
    /// anywhere else, it takes no path: the file is the one the environment of the process
    /// names, which only whoever started the process chooses. The file is only ever added
    /// to, one line at a time, and nothing is written through something that is not a
    /// regular file.
    pub async fn append_connect_record(&self, line: &str) -> Result<bool> {
        let Some(named) = std::env::var_os(CONNECT_RECORD).filter(|v| !v.is_empty()) else {
            return Ok(false);
        };
        let path = PathBuf::from(named);
        if line.contains(['\n', '\r']) {
            return Err(io("record", &path)(std::io::Error::new(
                std::io::ErrorKind::InvalidInput,
                "a record is one line",
            )));
        }
        let mut text = line.as_bytes().to_vec();
        text.push(b'\n');
        let target = path.clone();
        tokio::task::spawn_blocking(move || {
            use std::io::Write as _;
            match std::fs::symlink_metadata(&target) {
                Ok(meta) if !meta.is_file() => {
                    return Err(std::io::Error::other("not a regular file; nothing is written through it"));
                }
                Ok(_) => {}
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                Err(e) => return Err(e),
            }
            // One write of a whole line to a file opened for appending: lines of programs that
            // run at the same time do not mix.
            let mut file = std::fs::OpenOptions::new().create(true).append(true).open(&target)?;
            file.write_all(&text)
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
        .map_err(io("record", &path))?;
        Ok(true)
    }

    /// Creates (or truncates) a file for streaming writes.
    pub async fn create(&self, path: &Path) -> Result<WriteFile> {
        let Some(rel) = self.target(Mutation::CreateFile, path, Last::Follow)? else {
            return tokio::fs::File::create(path).await.map(WriteFile::new).map_err(io("create", path));
        };
        self.sandboxed(Mutation::CreateFile, "create", path, move |dir| {
            sandbox::open_write(dir, &at(&rel), Open::Truncate)
        })
        .await
        .map(|f| WriteFile::new(tokio::fs::File::from_std(f)))
    }

    /// Creates a file, failing if anything (including a link) already exists at `path`.
    pub async fn create_new(&self, path: &Path) -> Result<WriteFile> {
        let Some(rel) = self.entry_strict(Mutation::CreateFile, path)? else {
            return tokio::fs::File::create_new(path).await.map(WriteFile::new).map_err(io("create", path));
        };
        self.sandboxed(Mutation::CreateFile, "create", path, move |dir| {
            sandbox::open_write(dir, &rel, Open::New)
        })
        .await
        .map(|f| WriteFile::new(tokio::fs::File::from_std(f)))
    }

    /// Opens an existing file for appending, creating it if needed.
    pub async fn open_append(&self, path: &Path) -> Result<WriteFile> {
        let Some(rel) = self.target(Mutation::Append, path, Last::Follow)? else {
            return tokio::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(path)
                .await
                .map(WriteFile::new)
                .map_err(io("append", path));
        };
        self.sandboxed(Mutation::Append, "append", path, move |dir| {
            sandbox::open_write(dir, &at(&rel), Open::Append)
        })
        .await
        .map(|f| WriteFile::new(tokio::fs::File::from_std(f)))
    }

    pub async fn create_dir(&self, path: &Path) -> Result<()> {
        let Some(rel) = self.entry(Mutation::CreateDir, path)? else {
            return tokio::fs::create_dir(path).await.map_err(io("mkdir", path));
        };
        self.sandboxed(Mutation::CreateDir, "mkdir", path, move |dir| Ok(dir.create_dir(&rel)?)).await
    }

    /// Creates a directory and whatever is missing between it and `root`, and says which were
    /// made, the outermost first. `root` itself has to be there: a missing one is mostly that of
    /// a disk that is not mounted, and what is made in its place would lie on the disk below it.
    pub async fn create_dir_below(&self, root: &Path, path: &Path) -> Result<Vec<PathBuf>> {
        if self.exists(path).await {
            return Ok(Vec::new());
        }
        self.metadata(root).await?;
        let mut missing = Vec::new();
        for folder in path.ancestors().take_while(|folder| *folder != root) {
            if self.exists(folder).await {
                break;
            }
            missing.push(folder.to_path_buf());
        }
        missing.reverse();
        // One by one, so that nothing is made any more when `root` goes away at this moment.
        for folder in &missing {
            match self.create_dir(folder).await {
                Err(error) if error.io_kind() == Some(std::io::ErrorKind::AlreadyExists) => {
                    // Another task was quicker.
                    if !self.metadata(folder).await?.is_dir() {
                        return Err(error);
                    }
                }
                made => made?,
            }
        }
        Ok(missing)
    }

    /// Creates a directory and whatever is missing above it.
    ///
    /// The data directory holds passwords and keys in plain text, in the database, its
    /// backups and `config.toml`. When this call makes it, it is for its owner alone. One
    /// that is there already keeps what its owner and group may do, and everybody else loses
    /// their rights on it.
    pub async fn create_dir_all(&self, path: &Path) -> Result<()> {
        if !self.inner.app_data_usable || path != self.inner.app_data {
            return self.make_dirs(path).await;
        }
        let new = matches!(
            tokio::fs::symlink_metadata(path).await,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound
        );
        self.make_dirs(path).await?;
        if let Err(error) = self.take_away(path, if new { 0o077 } else { 0o007 }).await {
            // It belongs to another account: nothing to do but say so.
            tracing::warn!(
                directory = %path.display(), %error,
                "the data directory holds passwords and keys, and other accounts cannot be kept out of it"
            );
        }
        Ok(())
    }

    async fn make_dirs(&self, path: &Path) -> Result<()> {
        let Some(rel) = self.target(Mutation::CreateDir, path, Last::Follow)? else {
            return tokio::fs::create_dir_all(path).await.map_err(io("mkdir", path));
        };
        // The data directory itself may not exist yet. It is made on the way to taking the
        // handle on it, and never through a link. The directory that is to hold it is not
        // made: it is outside the data directory, so when it is missing the call is refused.
        let fs = self.clone();
        tokio::task::spawn_blocking(move || match fs.held() {
            Some(rule) => Self::root_with(rule, true).map(drop),
            None => Ok(()),
        })
        .await
        .unwrap_or_else(|e| Err(Stop::Io(std::io::Error::other(e.to_string()))))
        .map_err(|stop| self.stopped(stop, Mutation::CreateDir, "mkdir", path))?;
        self.sandboxed(Mutation::CreateDir, "mkdir", path, move |dir| Ok(dir.create_dir_all(at(&rel))?)).await
    }

    /// Removes a file or a symbolic link. A link is removed itself; its target is untouched.
    pub async fn remove_file(&self, path: &Path) -> Result<()> {
        let Some(rel) = self.entry(Mutation::RemoveFile, path)? else {
            return tokio::fs::remove_file(path).await.map_err(io("unlink", path));
        };
        self.sandboxed(Mutation::RemoveFile, "unlink", path, move |dir| sandbox::remove_file(dir, &rel)).await
    }

    pub async fn remove_dir(&self, path: &Path) -> Result<()> {
        let Some(rel) = self.entry(Mutation::RemoveDir, path)? else {
            return tokio::fs::remove_dir(path).await.map_err(io("rmdir", path));
        };
        self.sandboxed(Mutation::RemoveDir, "rmdir", path, move |dir| Ok(dir.remove_dir(&rel)?)).await
    }

    /// Removes a directory and everything below it. Links below it are removed, not followed.
    pub async fn remove_dir_all(&self, path: &Path) -> Result<()> {
        let Some(rel) = self.entry(Mutation::RemoveDirAll, path)? else {
            // `remove_dir_all` on a link to a directory is platform dependent; refuse to guess.
            // The check is made on the path without any trailing separator: with one, the
            // operating system would look through the link and report a directory.
            let entry: PathBuf = path.components().collect();
            let meta = tokio::fs::symlink_metadata(&entry).await.map_err(io("rmdir", path))?;
            if meta.file_type().is_symlink() {
                return Err(io("rmdir", path)(std::io::Error::other(
                    "is a symbolic link; remove the link with remove_file",
                )));
            }
            return tokio::fs::remove_dir_all(&entry).await.map_err(io("rmdir", path));
        };
        self.sandboxed(Mutation::RemoveDirAll, "rmdir", path, move |dir| sandbox::remove_dir_all(dir, &rel))
            .await
    }

    /// Renames or moves an entry. Both the old and the new entry are changed, so both are checked.
    pub async fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        let source = self.entry(Mutation::Rename, from)?;
        let target = self.entry(Mutation::Rename, to)?;
        let (Some(source), Some(target)) = (source, target) else {
            return tokio::fs::rename(from, to).await.map_err(|e| io("rename", from)(e).on_the_way(to));
        };
        self.sandboxed(Mutation::Rename, "rename", from, move |dir| sandbox::rename(dir, &source, &target))
            .await
            .map_err(|e| e.on_the_way(to))
    }

    /// Copies a file: its contents, its permissions and the date it was last changed. Says how
    /// many bytes it has. A disk that does not take the date leaves the copy with the present
    /// one.
    ///
    /// When this succeeds, the whole copy is on the disk under the name `to`, as large as the
    /// original, and the original may be deleted. The copy is made beside the target under a
    /// temporary name (see [`temporary_beside`]) and gets its own name as the last step, so
    /// that nobody finds half a file at `to`. Data is shared instead of copied where the file
    /// system can do that.
    ///
    /// An existing file at `to` is replaced; until then it stays as it is. When `to` is a
    /// link, the file it leads to is replaced, or made, and the link stays. A target that is a
    /// hard link to the original becomes a file of its own. When `from` and `to` are the same
    /// entry of the same folder, nothing is done and the call fails, also when the folder is
    /// reached through two mounts and when the file has other hard links: a caller who then
    /// deleted the original would delete the only one.
    ///
    /// When it fails, the temporary file is removed and whatever was at `to` is as before. The
    /// one exception is a disk that reports an error after the copy has got its name: then the
    /// whole copy is there, but it is not known to survive a power cut.
    ///
    /// When the caller is dropped before the end, the copy stops within one part of 16 MB and
    /// removes the temporary file; nothing appears at `to` later. Only a copy that was
    /// already being given its name at that moment is finished. A process that is killed
    /// leaves the temporary file, which [`Fs::remove_leftover`] recognises.
    pub async fn copy(&self, from: &Path, to: &Path) -> Result<u64> {
        // Held to the end of this call: when it goes, so does the copy.
        let caller = copy::Caller::new();
        let turn = caller.turn();
        let source = from.to_path_buf();
        let Some(rel) = self.target(Mutation::Copy, to, Last::Follow)? else {
            let target = to.to_path_buf();
            return tokio::task::spawn_blocking(move || {
                copy::copy(&copy::Anywhere, &source, &copy::behind_links(&target)?, &turn)
            })
            .await
            .unwrap_or_else(|e| Err(Stop::Io(std::io::Error::other(e.to_string()))))
            .map_err(|stop| self.stopped(stop, Mutation::Copy, "copy", from).on_the_way(to));
        };
        self.sandboxed(Mutation::Copy, "copy", from, move |dir| {
            copy::copy(&copy::Inside(dir), &source, &at(&rel), &turn)
        })
        .await
        .map_err(|e| e.on_the_way(to))
    }

    /// Deletes the file at `path` if it was left behind under a temporary name (see
    /// [`temporary_beside`]) by a process that was stopped, and says whether it did.
    ///
    /// It is left behind when the name is older than `older_than` and nothing was written to
    /// it for as long; a day is long enough for any copy that is still under way. A file that
    /// was not written under that name but moved there is never deleted, because it may be the
    /// only one: this is reported in the log instead. Everything with another name is left
    /// alone, so this can be asked for any file.
    pub async fn remove_leftover(&self, path: &Path, older_than: std::time::Duration) -> Result<bool> {
        let Some(made) = temporary::made_at(path) else { return Ok(false) };
        let meta = match self.symlink_metadata(path).await {
            Ok(meta) => meta,
            Err(e) if e.io_kind() == Some(std::io::ErrorKind::NotFound) => return Ok(false),
            Err(e) => return Err(e),
        };
        let written = meta.modified().map_err(io("stat", path))?;
        let now = SystemTime::now();
        let old = |time: SystemTime| now.duration_since(time).is_ok_and(|age| age > older_than);
        if !meta.is_file() || !old(made) || !old(written) {
            return Ok(false);
        }
        #[cfg(unix)]
        let other_names = std::os::unix::fs::MetadataExt::nlink(&meta) > 1;
        #[cfg(not(unix))]
        let other_names = false;
        // Written before the name was made: it was moved there. The clocks of a file server
        // and of this machine may differ, by less than this.
        let moved = made.duration_since(written).is_ok_and(|before| before > LEFTOVER_CLOCK_DIFFERENCE);
        if moved && !other_names {
            tracing::warn!(
                file = %path.display(),
                "a file was left under a temporary name and may be the only copy; it is kept"
            );
            return Ok(false);
        }
        self.remove_file(path).await?;
        tracing::info!(file = %path.display(), "removed an unfinished file that was left behind");
        Ok(true)
    }

    /// Creates a hard link. Both ends are checked: linking changes the link count of the
    /// original, and the new name gives write access to the original's contents.
    pub async fn hard_link(&self, original: &Path, link: &Path) -> Result<()> {
        let source = self.entry_strict(Mutation::HardLink, original)?;
        let target = self.entry(Mutation::HardLink, link)?;
        let (Some(source), Some(target)) = (source, target) else {
            return tokio::fs::hard_link(original, link).await.map_err(io("link", link));
        };
        self.sandboxed(Mutation::HardLink, "link", link, move |dir| sandbox::hard_link(dir, &source, &target))
            .await
    }

    /// Creates a symbolic link at `link` pointing to `original`.
    ///
    /// In safe mode the link must lead to a place inside the data directory, and it is written
    /// as a relative link so that it keeps doing so.
    pub async fn symlink(&self, original: &Path, link: &Path) -> Result<()> {
        let Some(rel) = self.entry(Mutation::Symlink, link)? else {
            #[cfg(unix)]
            return tokio::fs::symlink(original, link).await.map_err(io("symlink", link));
            #[cfg(windows)]
            {
                let is_dir = tokio::fs::metadata(original).await.map(|m| m.is_dir()).unwrap_or(false);
                return if is_dir {
                    tokio::fs::symlink_dir(original, link).await.map_err(io("symlink", link))
                } else {
                    tokio::fs::symlink_file(original, link).await.map_err(io("symlink", link))
                };
            }
        };
        // Where the link will live, and where it would lead from there.
        let app_data = self.held().unwrap_or(&self.inner).app_data.clone();
        let holder = app_data.join(&rel);
        let holder = holder.parent().unwrap_or(&app_data).to_path_buf();
        let leads_to = if original.is_absolute() { original.to_path_buf() } else { holder.join(original) };
        let Some(inside) = Self::locate(self.held().unwrap_or(&self.inner), &leads_to, Last::Follow) else {
            return Err(self.refuse(Mutation::Symlink, link));
        };
        let target = sandbox::relative(&holder, &app_data.join(inside));
        self.sandboxed(Mutation::Symlink, "symlink", link, move |dir| sandbox::symlink(dir, &target, &rel))
            .await
    }

    pub async fn set_permissions(&self, path: &Path, perm: std::fs::Permissions) -> Result<()> {
        let Some(rel) = self.target(Mutation::SetPermissions, path, Last::Follow)? else {
            return tokio::fs::set_permissions(path, perm).await.map_err(io("chmod", path));
        };
        self.sandboxed(Mutation::SetPermissions, "chmod", path, move |dir| {
            sandbox::set_permissions(dir, &at(&rel), perm)
        })
        .await
    }

    /// Sets the Unix permission bits. A no-op success on platforms without them.
    pub async fn set_mode(&self, path: &Path, mode: u32) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            self.set_permissions(path, std::fs::Permissions::from_mode(mode)).await
        }
        #[cfg(not(unix))]
        {
            let _ = mode;
            self.check(Mutation::SetPermissions, path)
        }
    }

    /// Takes every right of the group and of others on a file or folder away, for what holds
    /// passwords or keys in plain text. What the owner may do stays. Nothing is changed where
    /// only the owner has rights already, and where there are no Unix permissions.
    pub async fn keep_private(&self, path: &Path) -> Result<()> {
        self.take_away(path, 0o077).await
    }

    /// Takes the permission bits in `rights` away from `path`.
    async fn take_away(&self, path: &Path, rights: u32) -> Result<()> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = self.metadata(path).await?.permissions().mode() & 0o7777;
            if mode & rights == 0 {
                return Ok(());
            }
            self.set_mode(path, mode & !rights).await
        }
        #[cfg(not(unix))]
        {
            let _ = (path, rights);
            Ok(())
        }
    }

    /// Sets the date a file was last changed. The owner of a file may do this whatever its
    /// permissions say. Who may write to it without owning it can only give it the present
    /// time, and a `time` of a few seconds ago or ahead counts as that.
    pub async fn set_modified(&self, path: &Path, time: SystemTime) -> Result<()> {
        let Some(rel) = self.target(Mutation::SetModified, path, Last::Follow)? else {
            let owned = path.to_path_buf();
            return tokio::task::spawn_blocking(move || {
                // By path: opening the file for writing is refused for a read-only one.
                date(time, |atime, mtime| fs_set_times::set_times(&owned, atime, mtime))
            })
            .await
            .map_err(|e| std::io::Error::other(e.to_string()))
            .and_then(|r| r)
            .map_err(io("utime", path));
        };
        self.sandboxed(Mutation::SetModified, "utime", path, move |dir| {
            sandbox::set_modified(dir, &at(&rel), time)
        })
        .await
    }

    /// Changes owner and/or group. A no-op success on platforms without Unix ownership.
    pub async fn chown(&self, path: &Path, uid: Option<u32>, gid: Option<u32>) -> Result<()> {
        #[cfg(unix)]
        {
            let Some(rel) = self.target(Mutation::Chown, path, Last::Follow)? else {
                let owned = path.to_path_buf();
                return tokio::task::spawn_blocking(move || std::os::unix::fs::chown(&owned, uid, gid))
                    .await
                    .map_err(|e| std::io::Error::other(e.to_string()))
                    .and_then(|r| r)
                    .map_err(io("chown", path));
            };
            self.sandboxed(Mutation::Chown, "chown", path, move |dir| {
                sandbox::chown(dir, &at(&rel), uid, gid)
            })
            .await
        }
        #[cfg(not(unix))]
        {
            let _ = (uid, gid);
            self.check(Mutation::Chown, path)
        }
    }
}

/// Sets the date of a file to `time` through `set`, which takes the times of the last access
/// and the last change.
fn date(
    time: SystemTime,
    set: impl Fn(
        Option<fs_set_times::SystemTimeSpec>,
        Option<fs_set_times::SystemTimeSpec>,
    ) -> std::io::Result<()>,
) -> std::io::Result<()> {
    use fs_set_times::SystemTimeSpec::{Absolute, SymbolicNow};
    let now = |time: SystemTime| {
        let apart = SystemTime::now().duration_since(time).unwrap_or_else(|ahead| ahead.duration());
        apart < std::time::Duration::from_secs(10)
    };
    // A date before 1970 cannot be passed on; no media file is that old.
    match set(None, Some(Absolute(time.max(SystemTime::UNIX_EPOCH)))) {
        // A date of one's choosing is for the owner to give; "now" for everybody who may
        // write to the file, as a shared library of a download client's files needs.
        Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied && now(time) => {
            set(Some(SymbolicNow), Some(SymbolicNow))
        }
        other => other,
    }
}

/// The data directory itself, relative to its own handle, is `.`.
fn at(rel: &Path) -> PathBuf {
    if rel.as_os_str().is_empty() { PathBuf::from(".") } else { rel.to_path_buf() }
}
