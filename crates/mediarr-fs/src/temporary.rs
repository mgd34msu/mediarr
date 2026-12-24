//! Names for files that are not finished yet.
//!
//! A file is written under such a name in the folder it is meant for and gets its own name
//! once it is whole. The name starts with a dot and ends in `.partial~`, which the library
//! scan, the folder watcher and the folder lists all skip, and it is short and does not
//! contain the name of the target, so that it fits wherever the target's name fits.
//!
//! The name says when it was made. The date of the file itself does not say that for a file
//! that was moved or linked there: such a file keeps the date it had.

use std::hash::{BuildHasher, Hasher, RandomState};
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime};

const START: &str = ".mediarr-";
const END: &str = ".partial~";
/// Hexadecimal digits of the part that tells names made in the same second apart.
const DIGITS: usize = 16;

/// A name in the folder of `target` for the file that is to become `target`. No two calls
/// give the same name, in this process or another.
///
/// What is left under such a name by a process that was stopped is deleted once it is old
/// (see [`Fs::remove_leftover`](crate::Fs::remove_leftover)). So put copies and hard links
/// there, never the only copy of a file.
pub fn temporary_beside(target: &Path) -> PathBuf {
    static NEXT: AtomicU64 = AtomicU64::new(0);
    // The keys of `RandomState` come from the operating system's random numbers.
    let mut hasher = RandomState::new().build_hasher();
    hasher.write_u32(std::process::id());
    hasher.write_u64(NEXT.fetch_add(1, Ordering::Relaxed));
    let seconds = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default().as_secs();
    target.with_file_name(format!("{START}{seconds:x}-{:0width$x}{END}", hasher.finish(), width = DIGITS))
}

/// Whether the last part of `path` is a name made by [`temporary_beside`]. Such a file is not
/// finished, or was left behind; it is never part of the library.
pub fn is_temporary(path: &Path) -> bool {
    made_at(path).is_some()
}

/// When the temporary name of `path` was made; `None` when it is any other name.
pub(crate) fn made_at(path: &Path) -> Option<SystemTime> {
    let name = path.file_name()?.to_str()?;
    let (seconds, rest) = name.strip_prefix(START)?.strip_suffix(END)?.split_once('-')?;
    let hex = |text: &str| !text.is_empty() && text.bytes().all(|b| matches!(b, b'0'..=b'9' | b'a'..=b'f'));
    if !hex(seconds) || !hex(rest) || rest.len() != DIGITS {
        return None;
    }
    let seconds = u64::from_str_radix(seconds, 16).ok()?;
    SystemTime::UNIX_EPOCH.checked_add(Duration::from_secs(seconds))
}

/// Creates a file beside `target` under a temporary name, with `create`, which must fail with
/// `AlreadyExists` when the name is taken: what is already there is never written through,
/// whatever it is.
pub(crate) fn new_beside<T>(
    target: &Path,
    mut create: impl FnMut(&Path) -> io::Result<T>,
) -> io::Result<(PathBuf, T)> {
    for _ in 0..100 {
        let path = temporary_beside(target);
        match create(&path) {
            Ok(made) => return Ok((path, made)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => {}
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::other(format!("no free temporary name beside {}", target.display())))
}
