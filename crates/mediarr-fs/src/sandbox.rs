//! Safe-mode mutations, carried out relative to an open handle on the data directory.
//!
//! Deciding from a path whether an operation stays inside the data directory and then handing
//! the same path to the operating system leaves a gap: the two can disagree about where the
//! path leads (a trailing slash, a `..` behind a link), and a link can be swapped in between.
//! So in safe mode nothing is done by path. Every mutation goes through a [`Dir`] opened on the
//! data directory, and the operating system itself refuses to let a path relative to that
//! handle leave it, whatever links it meets and whenever they were put there.
//!
//! One thing a directory handle cannot see is a second name for a file: a file in the data
//! directory that is also hard-linked from somewhere else. Changing it in place would change
//! the other name too, so such files are refused.

use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use cap_fs_ext::MetadataExt as _;
use cap_std::fs::{Dir, Metadata, OpenOptions, Permissions};

/// Why a safe-mode operation did not happen.
pub(crate) enum Stop {
    /// Safe mode forbids it.
    Refused,
    Io(io::Error),
}

impl From<io::Error> for Stop {
    fn from(e: io::Error) -> Self {
        Stop::Io(e)
    }
}

pub(crate) type Outcome<T> = Result<T, Stop>;

/// Opens the data directory, whose real location `app_data` was worked out beforehand.
///
/// The directory is reached one component at a time, each opened relative to the one before
/// and never through a link. Whatever is swapped in along the path while this runs, the handle
/// ends up on a directory that really is at `app_data`, or the open fails.
///
/// With `create`, the data directory itself is made when it is missing. A directory above it
/// is never made: it lies outside the data directory, so when one is missing the answer is a
/// refusal and nothing is created.
pub(crate) fn open_root(app_data: &Path, create: bool) -> Outcome<Dir> {
    use cap_fs_ext::DirExt as _;
    use std::path::Component;

    let mut start = PathBuf::new();
    let mut names = Vec::new();
    for part in app_data.components() {
        match part {
            Component::Prefix(_) | Component::RootDir => start.push(part),
            Component::Normal(name) => names.push(name),
            Component::CurDir | Component::ParentDir => {
                return Err(io::Error::other(format!(
                    "the data directory {} is not a plain absolute path",
                    app_data.display()
                ))
                .into());
            }
        }
    }
    if start.as_os_str().is_empty() {
        return Err(
            io::Error::other(format!("the data directory {} is not absolute", app_data.display())).into()
        );
    }
    let mut dir = Dir::open_ambient_dir(&start, cap_std::ambient_authority())?;
    for (depth, name) in names.iter().enumerate() {
        let is_data_directory = depth + 1 == names.len();
        dir = match dir.open_dir_nofollow(name) {
            Ok(next) => next,
            Err(e) if create && e.kind() == io::ErrorKind::NotFound => {
                // Only the data directory is the application's to make. Whatever is missing
                // above it would be made outside the data directory.
                if !is_data_directory {
                    return Err(Stop::Refused);
                }
                match dir.create_dir(name) {
                    Ok(()) => {}
                    // Someone else made it in the meantime; it is opened like any other.
                    Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
                    Err(e) => return Err(e.into()),
                }
                dir.open_dir_nofollow(name)?
            }
            // Where the system has no way to open a directory that may be passed through but
            // not listed, such a directory cannot be opened on the way. (Linux has one, and it
            // is used, so this is not reached there by permission bits.) What is left is to
            // open the data directory by its path and then make sure the handle is on the
            // directory that is at that path, and that no link leads there.
            Err(e) if e.kind() == io::ErrorKind::PermissionDenied && !is_data_directory => {
                return Ok(open_root_by_path(app_data)?);
            }
            Err(e) => return Err(e.into()),
        };
    }
    Ok(dir)
}

fn open_root_by_path(app_data: &Path) -> io::Result<Dir> {
    let dir = Dir::open_ambient_dir(app_data, cap_std::ambient_authority())?;
    let wrong =
        || io::Error::other(format!("the data directory {} changed while it was opened", app_data.display()));
    if std::fs::canonicalize(app_data)? != app_data {
        return Err(wrong());
    }
    let there = cap_std::fs::Metadata::from_just_metadata(std::fs::symlink_metadata(app_data)?);
    let held = dir.dir_metadata()?;
    if !there.is_dir() || there.dev() != held.dev() || there.ino() != held.ino() {
        return Err(wrong());
    }
    Ok(dir)
}

/// A regular file with more than one name: changing it in place changes every name.
fn has_other_names(meta: &Metadata) -> bool {
    meta.is_file() && meta.nlink() > 1
}

pub(crate) enum Open {
    /// Create or empty the file.
    Truncate,
    /// Create the file or add to its end.
    Append,
    /// Create the file; fail if anything is there.
    New,
}

/// Opens a file for writing. The file is only emptied after it is known to have no other name.
pub(crate) fn open_write(dir: &Dir, rel: &Path, how: Open) -> Outcome<std::fs::File> {
    let mut options = OpenOptions::new();
    match how {
        Open::New => options.write(true).create_new(true),
        Open::Truncate => options.write(true).create(true),
        Open::Append => options.append(true).create(true),
    };
    let file = dir.open_with(rel, &options)?;
    if has_other_names(&file.metadata()?) {
        return Err(Stop::Refused);
    }
    if matches!(how, Open::Truncate) {
        file.set_len(0)?;
    }
    Ok(file.into_std())
}

pub(crate) fn write(dir: &Dir, rel: &Path, contents: &[u8], how: Open) -> Outcome<()> {
    let mut file = open_write(dir, rel, how)?;
    file.write_all(contents)?;
    file.flush()?;
    Ok(())
}

/// Refuses when the entry at `rel` is a file with another name: taking this name away changes
/// the link count of a file that may be in a library.
fn entry_is_ours_alone(dir: &Dir, rel: &Path) -> Outcome<()> {
    match dir.symlink_metadata(rel) {
        Ok(meta) if has_other_names(&meta) => Err(Stop::Refused),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

/// Whether anything below the directory `rel` is a file with another name.
fn holds_other_names(dir: &Dir, rel: &Path) -> io::Result<bool> {
    for entry in dir.read_dir(rel)? {
        let entry = entry?;
        let meta = entry.metadata()?;
        if has_other_names(&meta) || (meta.is_dir() && holds_other_names(dir, &rel.join(entry.file_name()))?)
        {
            return Ok(true);
        }
    }
    Ok(false)
}

pub(crate) fn remove_file(dir: &Dir, rel: &Path) -> Outcome<()> {
    entry_is_ours_alone(dir, rel)?;
    Ok(dir.remove_file(rel)?)
}

pub(crate) fn rename(dir: &Dir, from: &Path, to: &Path) -> Outcome<()> {
    entry_is_ours_alone(dir, to)?;
    Ok(dir.rename(from, dir, to)?)
}

/// Writes `contents` to a new file beside `rel` and renames it over `rel`.
///
/// The temporary file is always one this call created. Something already there under a name
/// this call would have liked is left alone: it may be a second name of a file that is not
/// the application's to remove.
pub(crate) fn write_atomic(dir: &Dir, rel: &Path, contents: &[u8]) -> Outcome<()> {
    entry_is_ours_alone(dir, rel)?;
    let (tmp, mut file) = new_beside(rel, |tmp| match open_write(dir, tmp, Open::New) {
        Ok(file) => Ok(file),
        Err(Stop::Io(e)) => Err(e),
        Err(Stop::Refused) => Err(io::Error::other("a file that was just created has another name")),
    })?;
    let written = file.write_all(contents).and_then(|()| file.flush());
    drop(file);
    if let Err(e) = written.and_then(|()| dir.rename(&tmp, dir, rel)) {
        let _ = dir.remove_file(&tmp);
        return Err(e.into());
    }
    Ok(())
}

/// Creates a file beside `path` under a name nothing has yet, with `create`, which must fail
/// with `AlreadyExists` when the name is taken.
pub(crate) fn new_beside<T>(
    path: &Path,
    mut create: impl FnMut(&Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T)> {
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    for _ in 0..1000 {
        let n = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut name = path.as_os_str().to_owned();
        name.push(format!(".tmp-{}-{n}", std::process::id()));
        let tmp = PathBuf::from(name);
        match create(&tmp) {
            Ok(made) => return Ok((tmp, made)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("no free temporary name beside {}", path.display())))
}

/// Gives the file at `source` the second name `target`. Refused when the file already has
/// another name: that name may be in a library, and one more link changes the file there too.
pub(crate) fn hard_link(dir: &Dir, source: &Path, target: &Path) -> Outcome<()> {
    if has_other_names(&dir.symlink_metadata(source)?) {
        return Err(Stop::Refused);
    }
    Ok(dir.hard_link(source, dir, target)?)
}

/// Whether the entry at `rel` is something a database engine may open by path: nothing yet,
/// or a plain file with no other name.
pub(crate) fn plain_file_or_nothing(dir: &Dir, rel: &Path) -> io::Result<bool> {
    match dir.symlink_metadata(rel) {
        Ok(meta) => Ok(meta.is_file() && !has_other_names(&meta)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(true),
        Err(e) => Err(e),
    }
}

/// Creates the file at `rel` if it is not there. What is there is left as it is.
pub(crate) fn ensure_file(dir: &Dir, rel: &Path) -> io::Result<()> {
    match dir.open_with(rel, OpenOptions::new().write(true).create_new(true)) {
        Ok(_) => Ok(()),
        Err(e) if e.kind() == io::ErrorKind::AlreadyExists => Ok(()),
        Err(e) => Err(e),
    }
}

/// Copies the file at `from` (anywhere; it is only read) to `rel`.
pub(crate) fn copy(dir: &Dir, from: &Path, rel: &Path) -> Outcome<u64> {
    let mut source = std::fs::File::open(from)?;
    let permissions = source.metadata()?.permissions();
    let mut target = open_write(dir, rel, Open::Truncate)?;
    let copied = io::copy(&mut source, &mut target)?;
    target.set_permissions(permissions)?;
    Ok(copied)
}

pub(crate) fn remove_dir_all(dir: &Dir, rel: &Path) -> Outcome<()> {
    if dir.symlink_metadata(rel)?.file_type().is_symlink() {
        return Err(io::Error::other("is a symbolic link; remove the link with remove_file").into());
    }
    if holds_other_names(dir, rel)? {
        return Err(Stop::Refused);
    }
    Ok(dir.remove_dir_all(rel)?)
}

pub(crate) fn symlink(dir: &Dir, target: &Path, rel: &Path) -> Outcome<()> {
    #[cfg(unix)]
    {
        Ok(dir.symlink(target, rel)?)
    }
    #[cfg(windows)]
    {
        let from_link = rel.parent().map(|p| p.join(target)).unwrap_or_else(|| target.to_path_buf());
        if dir.metadata(&from_link).map(|m| m.is_dir()).unwrap_or(false) {
            Ok(dir.symlink_dir(target, rel)?)
        } else {
            Ok(dir.symlink_file(target, rel)?)
        }
    }
}

pub(crate) fn set_permissions(dir: &Dir, rel: &Path, permissions: std::fs::Permissions) -> Outcome<()> {
    if has_other_names(&dir.metadata(rel)?) {
        return Err(Stop::Refused);
    }
    Ok(dir.set_permissions(rel, Permissions::from_std(permissions))?)
}

pub(crate) fn set_modified(dir: &Dir, rel: &Path, time: SystemTime) -> Outcome<()> {
    let file = dir.open_with(rel, OpenOptions::new().write(true))?;
    if has_other_names(&file.metadata()?) {
        return Err(Stop::Refused);
    }
    Ok(file.into_std().set_modified(time)?)
}

#[cfg(unix)]
pub(crate) fn chown(dir: &Dir, rel: &Path, uid: Option<u32>, gid: Option<u32>) -> Outcome<()> {
    let file = dir.open(rel)?;
    if has_other_names(&file.metadata()?) {
        return Err(Stop::Refused);
    }
    Ok(std::os::unix::fs::fchown(file.into_std(), uid, gid)?)
}

/// The path that leads from the directory `from` to `to`; both absolute and free of links.
pub(crate) fn relative(from: &Path, to: &Path) -> PathBuf {
    let from: Vec<_> = from.components().collect();
    let to: Vec<_> = to.components().collect();
    let common = from.iter().zip(&to).take_while(|(a, b)| a == b).count();
    let mut out = PathBuf::new();
    for _ in common..from.len() {
        out.push("..");
    }
    for part in &to[common..] {
        out.push(part);
    }
    if out.as_os_str().is_empty() {
        out.push(".");
    }
    out
}
