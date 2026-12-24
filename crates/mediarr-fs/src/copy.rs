//! Copying a file so that the copy can be relied on.
//!
//! Many callers copy a file and then delete the original: moves between disks, the recycle
//! bin, imports. So a copy is reported as done only when it is whole and on the disk:
//!
//! - it is written to a new file beside the target, under a temporary name, and gets the
//!   target's name as the last step, so that a cut-off copy never carries that name and an
//!   existing target stays as it is until there is something to replace it with;
//! - it is forced to the disk through the handle that wrote it. A network share may say only
//!   then that it is full, and says so to nobody who opens the file later;
//! - its size is compared with the original's.
//!
//! A copy runs on a thread of its own, which goes on when the caller is gone. The two settle
//! between them who has the last word (see [`Turn`]).

use std::fs::File;
use std::io::{self, Read as _};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::SystemTime;

use cap_fs_ext::MetadataExt as _;
use cap_std::fs::{Dir, Metadata};

use crate::folders::identity;
use crate::resolve::{Last, resolve_with};
use crate::sandbox::{self, Outcome, Stop};
use crate::temporary::{made_at, new_beside};

/// How much is copied before looking again whether the caller is still there. Every part is
/// handed to the operating system whole, which on many file systems shares the data between
/// the two files instead of copying it.
const PART: u64 = 16 * 1024 * 1024;

const COPYING: u8 = 0;
const GIVEN_UP: u8 = 1;
const FINISHING: u8 = 2;

/// Whether a copy is still wanted. It starts as being copied; then either the caller gives it
/// up, or the thread that copies begins to finish it, never both.
#[derive(Debug)]
pub(crate) struct Turn(AtomicU8);

impl Turn {
    fn take(&self, state: u8) -> bool {
        self.0.compare_exchange(COPYING, state, Ordering::SeqCst, Ordering::SeqCst).is_ok()
    }

    fn check(&self) -> io::Result<()> {
        if self.0.load(Ordering::SeqCst) == GIVEN_UP { Err(given_up()) } else { Ok(()) }
    }
}

fn given_up() -> io::Error {
    io::Error::new(io::ErrorKind::Interrupted, "the copy was given up")
}

/// Held by whoever waits for a copy. When it is dropped before the copy is finished, the copy
/// is given up.
#[derive(Debug)]
pub(crate) struct Caller(Arc<Turn>);

impl Caller {
    pub(crate) fn new() -> Self {
        Self(Arc::new(Turn(AtomicU8::new(COPYING))))
    }

    pub(crate) fn turn(&self) -> Arc<Turn> {
        self.0.clone()
    }
}

impl Drop for Caller {
    fn drop(&mut self) {
        self.0.take(GIVEN_UP);
    }
}

/// Where a copy is put. All paths are of files in one folder: the target and what is written
/// beside it.
pub(crate) trait Place {
    /// The file that is at `path` now, opened for writing but not changed, so that a target
    /// that may not be written is refused before anything is copied. `None` when there is
    /// nothing; an error when there is something other than a file.
    fn existing(&self, path: &Path) -> Outcome<Option<File>>;
    fn create_new(&self, path: &Path) -> Outcome<File>;
    fn size(&self, path: &Path) -> io::Result<u64>;
    fn set_modified(&self, path: &Path, time: SystemTime) -> io::Result<()>;
    fn rename(&self, from: &Path, to: &Path) -> Outcome<()>;
    fn remove(&self, path: &Path) -> io::Result<()>;
    /// Forces the names in the folder of `path` to the disk.
    fn sync_names(&self, path: &Path) -> io::Result<()>;
}

fn not_a_file(is_dir: bool) -> io::Error {
    if is_dir {
        io::Error::new(io::ErrorKind::IsADirectory, "the target is a folder")
    } else {
        io::Error::new(io::ErrorKind::InvalidInput, "the target is not a regular file")
    }
}

/// Anywhere, by path.
pub(crate) struct Anywhere;

impl Place for Anywhere {
    fn existing(&self, path: &Path) -> Outcome<Option<File>> {
        match std::fs::symlink_metadata(path) {
            Ok(meta) if meta.is_file() => match std::fs::OpenOptions::new().write(true).open(path) {
                Ok(file) => Ok(Some(file)),
                Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                Err(e) => Err(e.into()),
            },
            Ok(meta) => Err(not_a_file(meta.is_dir()).into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn create_new(&self, path: &Path) -> Outcome<File> {
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        // Until the copy has the permissions of the original, nobody else reads it.
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        Ok(options.open(path)?)
    }

    fn size(&self, path: &Path) -> io::Result<u64> {
        Ok(std::fs::symlink_metadata(path)?.len())
    }

    fn set_modified(&self, path: &Path, time: SystemTime) -> io::Result<()> {
        // A date before 1970 cannot be passed on; no media file is that old.
        let time = time.max(SystemTime::UNIX_EPOCH);
        fs_set_times::set_mtime(path, fs_set_times::SystemTimeSpec::Absolute(time))
    }

    fn rename(&self, from: &Path, to: &Path) -> Outcome<()> {
        Ok(std::fs::rename(from, to)?)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        std::fs::remove_file(path)
    }

    fn sync_names(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        match path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
            Some(folder) => File::open(folder)?.sync_all(),
            None => File::open(".")?.sync_all(),
        }
        // Elsewhere a folder cannot be opened as a file.
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }
}

/// Below the data directory, relative to the handle on it: the rules of safe mode.
pub(crate) struct Inside<'a>(pub(crate) &'a Dir);

impl Place for Inside<'_> {
    fn existing(&self, path: &Path) -> Outcome<Option<File>> {
        match self.0.symlink_metadata(path) {
            Ok(meta) if meta.is_file() => match sandbox::open_write(self.0, path, sandbox::Open::Existing) {
                Err(Stop::Io(e)) if e.kind() == io::ErrorKind::NotFound => Ok(None),
                opened => opened.map(Some),
            },
            Ok(meta) => Err(not_a_file(meta.is_dir()).into()),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
            Err(e) => Err(e.into()),
        }
    }

    fn create_new(&self, path: &Path) -> Outcome<File> {
        let mut options = cap_std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        cap_std::fs::OpenOptionsExt::mode(&mut options, 0o600);
        Ok(self.0.open_with(path, &options)?.into_std())
    }

    fn size(&self, path: &Path) -> io::Result<u64> {
        Ok(self.0.symlink_metadata(path)?.len())
    }

    fn set_modified(&self, path: &Path, time: SystemTime) -> io::Result<()> {
        sandbox::set_times(self.0, path, None, Some(sandbox::at_time(time)))
    }

    fn rename(&self, from: &Path, to: &Path) -> Outcome<()> {
        sandbox::rename(self.0, from, to)
    }

    fn remove(&self, path: &Path) -> io::Result<()> {
        self.0.remove_file(path)
    }

    fn sync_names(&self, path: &Path) -> io::Result<()> {
        #[cfg(unix)]
        match path.parent().filter(|folder| !folder.as_os_str().is_empty()) {
            Some(folder) => self.0.open(folder)?.sync_all(),
            None => self.0.open(".")?.sync_all(),
        }
        #[cfg(not(unix))]
        {
            let _ = path;
            Ok(())
        }
    }
}

/// Who may do what with a file, kept when a new file is put in its place: the rename would
/// otherwise leave it with the rights a new file gets, and as the property of this process.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Access {
    #[cfg(unix)]
    mode: u32,
    #[cfg(unix)]
    owner: u32,
    #[cfg(unix)]
    group: u32,
}

impl Access {
    pub(crate) fn of_file(meta: &std::fs::Metadata) -> Option<Self> {
        #[cfg(unix)]
        {
            use std::os::unix::fs::MetadataExt as _;
            Some(Self { mode: meta.mode(), owner: meta.uid(), group: meta.gid() })
        }
        // Elsewhere a new file takes its rights from the folder it is made in.
        #[cfg(not(unix))]
        {
            let _ = meta;
            None
        }
    }

    pub(crate) fn of_entry(meta: &Metadata) -> Option<Self> {
        #[cfg(unix)]
        {
            use cap_std::fs::MetadataExt as _;
            Some(Self { mode: meta.mode(), owner: meta.uid(), group: meta.gid() })
        }
        #[cfg(not(unix))]
        {
            let _ = meta;
            None
        }
    }

    /// Gives `file` these rights as far as this process may. A file system that knows no
    /// owners or modes refuses; the file is then as every file there, and that is no failure.
    pub(crate) fn give(&self, file: &File) {
        #[cfg(unix)]
        {
            use std::os::unix::fs::{MetadataExt as _, PermissionsExt as _, fchown};
            let mut mode = self.mode & 0o777;
            let new = file.metadata().ok().map(|meta| (meta.uid(), meta.gid()));
            if new != Some((self.owner, self.group)) {
                // Few accounts may give a file away; its group can be set by its members.
                if fchown(file, Some(self.owner), Some(self.group)).is_err()
                    && fchown(file, None, Some(self.group)).is_err()
                {
                    // Another group than the old one gets no more than everybody does.
                    mode = (mode & !0o070) | ((mode & 0o007) << 3);
                }
            }
            if let Err(error) = file.set_permissions(std::fs::Permissions::from_mode(mode)) {
                tracing::debug!(%error, "a rewritten file could not be given the rights of the old one");
            }
        }
        #[cfg(not(unix))]
        {
            let _ = file;
        }
    }
}

/// The file a copy to `path` ends up in: `path`, or what it leads to when it is a link. The
/// link itself stays as it is.
pub(crate) fn behind_links(path: &Path) -> io::Result<PathBuf> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.is_symlink() => resolve_with(path, Last::Follow),
        _ => Ok(path.to_path_buf()),
    }
}

fn open_source(from: &Path) -> io::Result<File> {
    let refused =
        || io::Error::new(io::ErrorKind::InvalidInput, "is not a regular file or a link that leads to one");
    // Asked before opening, because opening a named pipe waits for someone to write to it.
    if !std::fs::metadata(from)?.is_file() {
        return Err(refused());
    }
    let source = File::open(from)?;
    if !source.metadata()?.is_file() {
        return Err(refused());
    }
    Ok(source)
}

/// Refuses when `from` and `to` are one entry of one folder. A copy could do nothing there,
/// and a caller who then deleted the original would delete the only one. Two entries that
/// lead to one file (hard links) are fine: the target becomes a file of its own.
fn refuse_onto_itself(from: &Path, source: &File, to: &Path, target: &File) -> io::Result<()> {
    let (source, target) = (Metadata::from_file(source)?, Metadata::from_file(target)?);
    if source.dev() != target.dev() || source.ino() != target.ino() {
        return Ok(());
    }
    // Asked only of a file that has several names. In safe mode such a target was refused
    // before this.
    if source.nlink() > 1 && two_entries(from, to)? {
        return Ok(());
    }
    Err(io::Error::new(io::ErrorKind::InvalidInput, "the original and the copy would be the same file"))
}

/// Whether two paths that lead to one file are two entries on disk. The paths alone do not
/// say: a folder can be mounted in two places, and a disk that ignores upper and lower case,
/// or the way an accent is written, finds one entry under several names.
fn two_entries(a: &Path, b: &Path) -> io::Result<bool> {
    let (a, b) = (std::fs::canonicalize(a)?, std::fs::canonicalize(b)?);
    let (Some(folder), Some(other_folder)) = (a.parent(), b.parent()) else { return Ok(false) };
    if identity(folder)? != identity(other_folder)? {
        return Ok(true);
    }
    let (Some(name), Some(other_name)) = (a.file_name(), b.file_name()) else { return Ok(false) };
    if name == other_name {
        return Ok(false);
    }
    let (mut found, mut other_found) = (false, false);
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?.file_name();
        found |= entry == name;
        other_found |= entry == other_name;
    }
    Ok(found && other_found)
}

/// The outcome of forcing a file or folder to the disk. A file system that does not offer that
/// says so, and then there is nothing to wait for.
pub(crate) fn if_offered(result: io::Result<()>) -> io::Result<()> {
    match result {
        Err(e) if matches!(e.kind(), io::ErrorKind::Unsupported | io::ErrorKind::InvalidInput) => Ok(()),
        other => other,
    }
}

/// What is written under a temporary name; removed again unless it was given its own name.
struct Unfinished<'a, P: Place> {
    place: &'a P,
    path: PathBuf,
    finished: bool,
}

impl<P: Place> Drop for Unfinished<'_, P> {
    fn drop(&mut self) {
        if !self.finished
            && let Err(error) = self.place.remove(&self.path)
        {
            tracing::warn!(file = %self.path.display(), %error, "an unfinished copy could not be removed");
        }
    }
}

/// Copies the contents and the permissions of `source` to `target`, forces them to the disk
/// and closes `target`. Says how many bytes the original has and when it was last changed.
fn fill(source: &File, target: File, turn: &Turn) -> io::Result<(u64, Option<SystemTime>)> {
    let mut copied = 0u64;
    loop {
        turn.check()?;
        let part = io::copy(&mut source.take(PART), &mut &target)?;
        if part == 0 {
            break;
        }
        copied += part;
    }
    let original = source.metadata()?;
    target.set_permissions(original.permissions())?;
    if_offered(target.sync_all())?;
    same_size(original.len(), copied)?;
    same_size(original.len(), target.metadata()?.len())?;
    Ok((original.len(), original.modified().ok()))
}

fn same_size(original: u64, copy: u64) -> io::Result<()> {
    if original == copy {
        return Ok(());
    }
    Err(io::Error::other(format!("the copy has {copy} bytes and the original {original}")))
}

/// Copies the file at `from` (anywhere; it is only read) to `to`, a path in `place` that is
/// not a link. Nothing is left behind when it fails or `turn` says that it is given up.
///
/// The copy gets the date of the original, unless `to` is a temporary name itself: who gives
/// it its own name later gives it the date as well.
pub(crate) fn copy(place: &impl Place, from: &Path, to: &Path, turn: &Turn) -> Outcome<u64> {
    turn.check()?;
    let source = open_source(from)?;
    if let Some(target) = place.existing(to)? {
        refuse_onto_itself(from, &source, to, &target)?;
    }
    let (path, target) = new_beside(to, |path| match place.create_new(path) {
        Ok(file) => Ok(file),
        Err(Stop::Io(e)) => Err(e),
        Err(Stop::Refused) => Err(io::Error::other("a file that was just created has another name")),
    })?;
    let mut unfinished = Unfinished { place, path, finished: false };
    let (size, modified) = fill(&source, target, turn)?;
    // Once more now that it is closed: some shares store the last of it only then.
    same_size(size, place.size(&unfinished.path)?)?;
    if !turn.take(FINISHING) {
        return Err(given_up().into());
    }
    place.rename(&unfinished.path, to)?;
    unfinished.finished = true;
    // Only under its own name: under the temporary one an old date would make a copy that was
    // cut off look like a file that was moved there (see `Fs::remove_leftover`).
    if let Some(time) = modified.filter(|_| made_at(to).is_none())
        && let Err(error) = place.set_modified(to, time)
    {
        tracing::debug!(file = %to.display(), %error, "a copy could not be given the date of its original");
    }
    // The caller may now delete the original, which can reach its disk before the new name
    // reaches this one. A folder that may be written but not read cannot be opened for this.
    match if_offered(place.sync_names(to)) {
        Err(e) if e.kind() == io::ErrorKind::PermissionDenied => {}
        other => other?,
    }
    Ok(size)
}
