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
//! Safe mode guards against mistakes in this application. It does not defend against another
//! process swapping links between the check and the operation.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // This crate is the gate the lints point everyone else to.

mod file;
mod resolve;

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::SystemTime;

pub use file::{ReadFile, WriteFile};
pub use resolve::{Last, resolve, resolve_with};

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
    refused: AtomicU64,
}

/// Handle to the filesystem gate. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Fs {
    inner: Arc<Inner>,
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
        // The data directory may not exist yet; what exists of it is resolved through links.
        let app_data = resolve(&config.app_data).unwrap_or_else(|_| config.app_data.clone());
        Self { inner: Arc::new(Inner { safe_mode: config.safe_mode, app_data, refused: AtomicU64::new(0) }) }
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
        self.inside(path, Last::Follow)
    }

    fn inside(&self, path: &Path, last: Last) -> bool {
        resolve_with(path, last).is_ok_and(|real| real.starts_with(&self.inner.app_data))
    }

    fn refuse(&self, op: Mutation, path: &Path) -> FsError {
        self.inner.refused.fetch_add(1, Ordering::Relaxed);
        tracing::warn!(target: "mediarr::safe_mode", ?op, path = %path.display(), "filesystem mutation refused");
        FsError::SafeMode { op, path: path.to_path_buf() }
    }

    /// Decides whether an operation that opens `path` (and so follows a final link) may proceed.
    pub fn check(&self, op: Mutation, path: &Path) -> Result<()> {
        if self.inner.safe_mode && !self.inside(path, Last::Follow) {
            return Err(self.refuse(op, path));
        }
        Ok(())
    }

    /// Decides whether an operation on the directory entry `path` itself (remove, rename, link
    /// creation: a final link is not followed) may proceed.
    pub fn check_entry(&self, op: Mutation, path: &Path) -> Result<()> {
        if self.inner.safe_mode && !self.inside(path, Last::Keep) {
            return Err(self.refuse(op, path));
        }
        Ok(())
    }

    /// Both of the above: for operations whose treatment of a final link differs by platform.
    fn check_both(&self, op: Mutation, path: &Path) -> Result<()> {
        self.check_entry(op, path)?;
        self.check(op, path)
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
        self.check(Mutation::Write, path)?;
        tokio::fs::write(path, contents).await.map_err(io("write", path))
    }

    /// Writes to a sibling temporary file and renames it over `path`, so readers never see a
    /// partially written file. If `path` is a symbolic link, the link is replaced, not followed.
    pub async fn write_atomic(&self, path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
        self.check_entry(Mutation::Write, path)?;
        let mut tmp = path.as_os_str().to_owned();
        tmp.push(format!(".tmp-{}", std::process::id()));
        let tmp = PathBuf::from(tmp);
        self.check_both(Mutation::Write, &tmp)?;
        tokio::fs::write(&tmp, contents).await.map_err(io("write", &tmp))?;
        match tokio::fs::rename(&tmp, path).await {
            Ok(()) => Ok(()),
            Err(e) => {
                let _ = tokio::fs::remove_file(&tmp).await;
                Err(io("rename", path)(e))
            }
        }
    }

    pub async fn append(&self, path: &Path, contents: impl AsRef<[u8]>) -> Result<()> {
        use tokio::io::AsyncWriteExt;
        self.check(Mutation::Append, path)?;
        let mut f = tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await
            .map_err(io("append", path))?;
        f.write_all(contents.as_ref()).await.map_err(io("append", path))?;
        f.flush().await.map_err(io("append", path))
    }

    /// Creates (or truncates) a file for streaming writes.
    pub async fn create(&self, path: &Path) -> Result<WriteFile> {
        self.check(Mutation::CreateFile, path)?;
        tokio::fs::File::create(path).await.map(WriteFile::new).map_err(io("create", path))
    }

    /// Creates a file, failing if anything (including a link) already exists at `path`.
    pub async fn create_new(&self, path: &Path) -> Result<WriteFile> {
        self.check_both(Mutation::CreateFile, path)?;
        tokio::fs::File::create_new(path).await.map(WriteFile::new).map_err(io("create", path))
    }

    /// Opens an existing file for appending, creating it if needed.
    pub async fn open_append(&self, path: &Path) -> Result<WriteFile> {
        self.check(Mutation::Append, path)?;
        tokio::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .await
            .map(WriteFile::new)
            .map_err(io("append", path))
    }

    pub async fn create_dir(&self, path: &Path) -> Result<()> {
        self.check_entry(Mutation::CreateDir, path)?;
        tokio::fs::create_dir(path).await.map_err(io("mkdir", path))
    }

    pub async fn create_dir_all(&self, path: &Path) -> Result<()> {
        self.check(Mutation::CreateDir, path)?;
        tokio::fs::create_dir_all(path).await.map_err(io("mkdir", path))
    }

    /// Removes a file or a symbolic link. A link is removed itself; its target is untouched.
    pub async fn remove_file(&self, path: &Path) -> Result<()> {
        self.check_entry(Mutation::RemoveFile, path)?;
        tokio::fs::remove_file(path).await.map_err(io("unlink", path))
    }

    pub async fn remove_dir(&self, path: &Path) -> Result<()> {
        self.check_entry(Mutation::RemoveDir, path)?;
        tokio::fs::remove_dir(path).await.map_err(io("rmdir", path))
    }

    /// Removes a directory and everything below it. Links below it are removed, not followed.
    pub async fn remove_dir_all(&self, path: &Path) -> Result<()> {
        self.check_entry(Mutation::RemoveDirAll, path)?;
        // `remove_dir_all` on a link to a directory is platform dependent; refuse to guess.
        let meta = tokio::fs::symlink_metadata(path).await.map_err(io("rmdir", path))?;
        if meta.file_type().is_symlink() {
            return Err(io("rmdir", path)(std::io::Error::other(
                "is a symbolic link; remove the link with remove_file",
            )));
        }
        tokio::fs::remove_dir_all(path).await.map_err(io("rmdir", path))
    }

    /// Renames or moves an entry. Both the old and the new entry are changed, so both are checked.
    pub async fn rename(&self, from: &Path, to: &Path) -> Result<()> {
        self.check_entry(Mutation::Rename, from)?;
        self.check_entry(Mutation::Rename, to)?;
        tokio::fs::rename(from, to).await.map_err(io("rename", from))
    }

    /// Copies file contents. Returns the number of bytes copied.
    pub async fn copy(&self, from: &Path, to: &Path) -> Result<u64> {
        self.check(Mutation::Copy, to)?;
        tokio::fs::copy(from, to).await.map_err(io("copy", from))
    }

    /// Creates a hard link. Both ends are checked: linking changes the link count of the
    /// original, and the new name gives write access to the original's contents.
    pub async fn hard_link(&self, original: &Path, link: &Path) -> Result<()> {
        self.check_both(Mutation::HardLink, original)?;
        self.check_entry(Mutation::HardLink, link)?;
        tokio::fs::hard_link(original, link).await.map_err(io("link", link))
    }

    #[cfg(unix)]
    pub async fn symlink(&self, original: &Path, link: &Path) -> Result<()> {
        self.check_entry(Mutation::Symlink, link)?;
        tokio::fs::symlink(original, link).await.map_err(io("symlink", link))
    }

    #[cfg(windows)]
    pub async fn symlink(&self, original: &Path, link: &Path) -> Result<()> {
        self.check_entry(Mutation::Symlink, link)?;
        let is_dir = tokio::fs::metadata(original).await.map(|m| m.is_dir()).unwrap_or(false);
        if is_dir {
            tokio::fs::symlink_dir(original, link).await.map_err(io("symlink", link))
        } else {
            tokio::fs::symlink_file(original, link).await.map_err(io("symlink", link))
        }
    }

    pub async fn set_permissions(&self, path: &Path, perm: std::fs::Permissions) -> Result<()> {
        self.check(Mutation::SetPermissions, path)?;
        tokio::fs::set_permissions(path, perm).await.map_err(io("chmod", path))
    }

    /// Sets the Unix permission bits. A no-op success on platforms without them.
    pub async fn set_mode(&self, path: &Path, mode: u32) -> Result<()> {
        self.check(Mutation::SetPermissions, path)?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            tokio::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
                .await
                .map_err(io("chmod", path))
        }
        #[cfg(not(unix))]
        {
            let _ = mode;
            Ok(())
        }
    }

    pub async fn set_modified(&self, path: &Path, time: SystemTime) -> Result<()> {
        self.check(Mutation::SetModified, path)?;
        let owned = path.to_path_buf();
        tokio::task::spawn_blocking(move || {
            let f = std::fs::OpenOptions::new().write(true).open(&owned)?;
            f.set_modified(time)
        })
        .await
        .map_err(|e| std::io::Error::other(e.to_string()))
        .and_then(|r| r)
        .map_err(io("utime", path))
    }

    /// Changes owner and/or group. A no-op success on platforms without Unix ownership.
    pub async fn chown(&self, path: &Path, uid: Option<u32>, gid: Option<u32>) -> Result<()> {
        self.check(Mutation::Chown, path)?;
        #[cfg(unix)]
        {
            let owned = path.to_path_buf();
            tokio::task::spawn_blocking(move || std::os::unix::fs::chown(&owned, uid, gid))
                .await
                .map_err(|e| std::io::Error::other(e.to_string()))
                .and_then(|r| r)
                .map_err(io("chown", path))
        }
        #[cfg(not(unix))]
        {
            let _ = (uid, gid);
            Ok(())
        }
    }
}
