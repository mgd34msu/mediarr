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

/// Opens the data directory. Fails unless `app_data` is the directory's real location, so the
/// handle cannot end up on something a link at that path points to.
pub(crate) fn open_root(app_data: &Path) -> io::Result<Dir> {
    let real = std::fs::canonicalize(app_data)?;
    if real != app_data {
        return Err(io::Error::other(format!(
            "the data directory {} now leads to {}",
            app_data.display(),
            real.display()
        )));
    }
    Dir::open_ambient_dir(app_data, cap_std::ambient_authority())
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

/// Writes `contents` to `tmp` and renames it over `rel`.
pub(crate) fn write_atomic(dir: &Dir, rel: &Path, tmp: &Path, contents: &[u8]) -> Outcome<()> {
    entry_is_ours_alone(dir, rel)?;
    match dir.remove_file(tmp) {
        Ok(()) => {}
        Err(e) if e.kind() == io::ErrorKind::NotFound => {}
        Err(e) => return Err(e.into()),
    }
    write(dir, tmp, contents, Open::New)?;
    if let Err(e) = dir.rename(tmp, dir, rel) {
        let _ = dir.remove_file(tmp);
        return Err(e.into());
    }
    Ok(())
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_paths_lead_from_one_directory_to_another() {
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/b/c")), PathBuf::from("c"));
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/x/y")), PathBuf::from("../x/y"));
        assert_eq!(relative(Path::new("/a/b"), Path::new("/a/b")), PathBuf::from("."));
        assert_eq!(relative(Path::new("/a/b/c"), Path::new("/a")), PathBuf::from("../.."));
    }
}
