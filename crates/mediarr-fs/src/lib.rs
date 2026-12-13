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
//! Two further rules close the ways a file outside can be reached from inside:
//!
//! - a symbolic link may only be created when it leads to a place inside the data directory;
//! - a file inside the data directory that has another name (a hard link) is not changed in
//!   place, replaced or removed, because the other name may be in a library.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // This crate is the gate the lints point everyone else to.

mod file;
mod resolve;
mod sandbox;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::SystemTime;

pub use file::{ReadFile, WriteFile};
pub use resolve::{Last, resolve, resolve_with};
use sandbox::{Open, Outcome, Stop};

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
}

impl Mutation {
    /// Every mutation the gate knows about. Used by tests to prove the gate is exhaustive.
    pub const ALL: [Mutation; 14] = [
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
    ];
}

#[derive(Debug, thiserror::Error)]
pub enum FsError {
    #[error("safe mode: refused {op:?} on {path}")]
    SafeMode { op: Mutation, path: PathBuf },
    #[error("{op} {path}: {source}")]
    Io {
        op: &'static str,
        path: PathBuf,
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
}

pub type Result<T> = std::result::Result<T, FsError>;

fn io(op: &'static str, path: &Path) -> impl FnOnce(std::io::Error) -> FsError {
    let path = path.to_path_buf();
    move |source| FsError::Io { op, path, source }
}

#[derive(Debug)]
struct Inner {
    safe_mode: bool,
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

/// One entry of a directory listing.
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
        // The data directory may not exist yet; what exists of it is resolved through links.
        let app_data = resolve(&config.app_data).unwrap_or_else(|_| config.app_data.clone());
        let app_data_usable = app_data.is_absolute() && app_data.parent().is_some();
        Self {
            inner: Arc::new(Inner {
                safe_mode: config.safe_mode,
                app_data,
                app_data_usable,
                refused: AtomicU64::new(0),
                root: OnceLock::new(),
            }),
        }
    }

    pub fn safe_mode(&self) -> bool {
        self.inner.safe_mode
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
        self.locate(path, Last::Follow).is_some()
    }

    /// Where `path` leads, relative to the data directory; `None` when it leads outside or
    /// that cannot be determined.
    fn locate(&self, path: &Path, last: Last) -> Option<PathBuf> {
        if !self.inner.app_data_usable {
            return None;
        }
        let real = resolve_with(path, last).ok()?;
        real.strip_prefix(&self.inner.app_data).ok().map(Path::to_path_buf)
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
        if !self.inner.safe_mode {
            return Ok(None);
        }
        match self.locate(path, last) {
            Some(rel) => Ok(Some(rel)),
            None => Err(self.refuse(op, path)),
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

    fn root(&self) -> std::io::Result<Arc<cap_std::fs::Dir>> {
        if let Some(root) = self.inner.root.get() {
            return Ok(root.clone());
        }
        let opened = Arc::new(sandbox::open_root(&self.inner.app_data)?);
        Ok(self.inner.root.get_or_init(|| opened).clone())
    }

    /// Carries out a safe-mode mutation through the handle on the data directory.
    async fn sandboxed<T, F>(&self, op: Mutation, name: &'static str, path: &Path, work: F) -> Result<T>
    where
        T: Send + 'static,
        F: FnOnce(&cap_std::fs::Dir) -> Outcome<T> + Send + 'static,
    {
        let fs = self.clone();
        let outcome = tokio::task::spawn_blocking(move || {
            let root = fs.root()?;
            work(&root)
        })
        .await
        .unwrap_or_else(|e| Err(Stop::Io(std::io::Error::other(e.to_string()))));
        match outcome {
            Ok(value) => Ok(value),
            Err(Stop::Refused) => Err(self.refuse(op, path)),
            Err(Stop::Io(e)) => Err(io(name, path)(e)),
        }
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
    pub async fn write_atomic(&self, path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
        let suffix = format!(".tmp-{}", std::process::id());
        let Some(rel) = self.entry(Mutation::Write, path)? else {
            let mut tmp = path.as_os_str().to_owned();
            tmp.push(&suffix);
            let tmp = PathBuf::from(tmp);
            tokio::fs::write(&tmp, contents).await.map_err(io("write", &tmp))?;
            return match tokio::fs::rename(&tmp, path).await {
                Ok(()) => Ok(()),
                Err(e) => {
                    let _ = tokio::fs::remove_file(&tmp).await;
                    Err(io("rename", path)(e))
                }
            };
        };
        let mut tmp = rel.as_os_str().to_owned();
        tmp.push(&suffix);
        let tmp = PathBuf::from(tmp);
        let contents = contents.as_ref().to_vec();
        self.sandboxed(Mutation::Write, "write", path, move |dir| {
            sandbox::write_atomic(dir, &rel, &tmp, &contents)
        })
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

    pub async fn create_dir_all(&self, path: &Path) -> Result<()> {
        let Some(rel) = self.target(Mutation::CreateDir, path, Last::Follow)? else {
            return tokio::fs::create_dir_all(path).await.map_err(io("mkdir", path));
        };
        // The data directory itself is the one thing created by path: there is no handle on it
        // until it exists.
        let app_data = self.inner.app_data.clone();
        tokio::fs::create_dir_all(&app_data).await.map_err(io("mkdir", &app_data))?;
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
            return tokio::fs::rename(from, to).await.map_err(io("rename", from));
        };
        self.sandboxed(Mutation::Rename, "rename", from, move |dir| sandbox::rename(dir, &source, &target))
            .await
    }

    /// Copies file contents. Returns the number of bytes copied.
    pub async fn copy(&self, from: &Path, to: &Path) -> Result<u64> {
        let Some(rel) = self.target(Mutation::Copy, to, Last::Follow)? else {
            return tokio::fs::copy(from, to).await.map_err(io("copy", from));
        };
        let source = from.to_path_buf();
        self.sandboxed(Mutation::Copy, "copy", from, move |dir| sandbox::copy(dir, &source, &at(&rel))).await
    }

    /// Creates a hard link. Both ends are checked: linking changes the link count of the
    /// original, and the new name gives write access to the original's contents.
    pub async fn hard_link(&self, original: &Path, link: &Path) -> Result<()> {
        let source = self.entry_strict(Mutation::HardLink, original)?;
        let target = self.entry(Mutation::HardLink, link)?;
        let (Some(source), Some(target)) = (source, target) else {
            return tokio::fs::hard_link(original, link).await.map_err(io("link", link));
        };
        self.sandboxed(Mutation::HardLink, "link", link, move |dir| Ok(dir.hard_link(&source, dir, &target)?))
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
        let holder = self.inner.app_data.join(&rel);
        let holder = holder.parent().unwrap_or(&self.inner.app_data).to_path_buf();
        let leads_to = if original.is_absolute() { original.to_path_buf() } else { holder.join(original) };
        let Some(inside) = self.locate(&leads_to, Last::Follow) else {
            return Err(self.refuse(Mutation::Symlink, link));
        };
        let target = sandbox::relative(&holder, &self.inner.app_data.join(inside));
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

    pub async fn set_modified(&self, path: &Path, time: SystemTime) -> Result<()> {
        let Some(rel) = self.target(Mutation::SetModified, path, Last::Follow)? else {
            let owned = path.to_path_buf();
            return tokio::task::spawn_blocking(move || {
                let f = std::fs::OpenOptions::new().write(true).open(&owned)?;
                f.set_modified(time)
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

/// The data directory itself, relative to its own handle, is `.`.
fn at(rel: &Path) -> PathBuf {
    if rel.as_os_str().is_empty() { PathBuf::from(".") } else { rel.to_path_buf() }
}
