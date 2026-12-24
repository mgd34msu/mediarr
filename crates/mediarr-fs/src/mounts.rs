//! Under which other paths a folder is found.
//!
//! One folder can be mounted in several places, which is common in containers: the films at
//! `/movies`, and once more at `/data/movies` as part of a larger folder. No link leads from
//! one to the other, so following links does not show that they are one folder. The mount
//! table does: it names, for every mount, the disk and the folder of that disk that is shown
//! there. Only Linux has such a table; elsewhere nothing is found here.
//!
//! What the table says is checked on disk before it is believed. For a network share it gives
//! no folder, so two folders of one server look like one.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use crate::Fs;
use crate::folders::{identity, onto};

/// Other paths that a folder is found under (see [`Fs::also_at`]).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AlsoAt {
    /// Paths that lead to the folder itself.
    pub whole: Vec<PathBuf>,
    /// Paths that lead to a folder inside it, or to one that is mounted inside it.
    pub parts: Vec<PathBuf>,
}

#[derive(Debug)]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))] // Nothing makes one there.
struct Mount {
    id: String,
    /// The mount this one is attached to.
    parent: String,
    /// What the kernel tells file systems apart by.
    disk: String,
    /// The folder of the disk that is shown, and where.
    shown: PathBuf,
    point: PathBuf,
}

/// A path of the table, in which spaces and the like are written as octal numbers.
#[cfg(target_os = "linux")]
fn unescaped(field: &[u8]) -> PathBuf {
    use std::os::unix::ffi::OsStringExt as _;
    let mut out = Vec::with_capacity(field.len());
    let mut at = 0;
    while let Some(&byte) = field.get(at) {
        let code = field.get(at + 1..at + 4).and_then(|digits| std::str::from_utf8(digits).ok());
        match code.and_then(|digits| u8::from_str_radix(digits, 8).ok()) {
            Some(code) if byte == b'\\' => {
                out.push(code);
                at += 4;
            }
            _ => {
                out.push(byte);
                at += 1;
            }
        }
    }
    std::ffi::OsString::from_vec(out).into()
}

#[cfg(target_os = "linux")]
fn table() -> Vec<Mount> {
    let Ok(text) = std::fs::read("/proc/self/mountinfo") else { return Vec::new() };
    text.split(|byte| *byte == b'\n')
        .filter_map(|line| {
            let mut fields = line.split(|byte| *byte == b' ');
            let mut next = || fields.next();
            let word = |field: &[u8]| String::from_utf8_lossy(field).into_owned();
            Some(Mount {
                id: word(next()?),
                parent: word(next()?),
                disk: word(next()?),
                shown: unescaped(next()?),
                point: unescaped(next()?),
            })
        })
        .collect()
}

#[cfg(not(target_os = "linux"))]
fn table() -> Vec<Mount> {
    Vec::new()
}

/// The mount that `path`, in which no link is left, lies on. Goes from mount to mount as the
/// kernel does, because a mount can be hidden below one that was made later.
fn mount_of<'t>(table: &'t [Mount], path: &Path) -> Option<&'t Mount> {
    let mut at = table
        .iter()
        .find(|m| m.point.parent().is_none() && !table.iter().any(|o| o.id == m.parent && o.id != m.id))?;
    for _ in 0..table.len() {
        let next = table
            .iter()
            .filter(|m| m.parent == at.id && m.id != at.id && path.starts_with(&m.point))
            .min_by_key(|m| m.point.components().count());
        match next {
            Some(mount) => at = mount,
            None => break,
        }
    }
    Some(at)
}

/// Whether two paths that end alike lead to the same place. Where neither is there, the
/// folders above them are asked.
fn is_same(a: &Path, b: &Path) -> bool {
    match (identity(a), identity(b)) {
        (Ok(a), Ok(b)) => a == b,
        (Err(a_error), Err(b_error))
            if a_error.kind() == ErrorKind::NotFound && b_error.kind() == ErrorKind::NotFound =>
        {
            match (a.parent(), b.parent()) {
                (Some(above_a), Some(above_b)) if a.file_name() == b.file_name() => is_same(above_a, above_b),
                _ => false,
            }
        }
        _ => false,
    }
}

/// Adds to `found` where else the folder at `path` is shown, whole or in part.
fn look(table: &[Mount], path: &Path, found: &mut AlsoAt) {
    let Some(own) = mount_of(table, path) else { return };
    let Ok(below) = path.strip_prefix(&own.point) else { return };
    // The place on the disk, whichever mount it is seen through.
    let place = onto(&own.shown, below);
    for mount in table.iter().filter(|mount| mount.disk == own.disk) {
        let (theirs, ours, list) = if let Ok(rest) = place.strip_prefix(&mount.shown) {
            (onto(&mount.point, rest), path.to_path_buf(), &mut found.whole)
        } else if let Ok(rest) = mount.shown.strip_prefix(&place) {
            (mount.point.clone(), onto(path, rest), &mut found.parts)
        } else {
            continue;
        };
        if theirs != path && !list.contains(&theirs) && is_same(&theirs, &ours) {
            list.push(theirs);
        }
    }
}

/// See [`Fs::also_at`].
fn also_at(path: &Path) -> AlsoAt {
    let table = table();
    let mut found = AlsoAt::default();
    look(&table, path, &mut found);
    // What is mounted inside the folder goes with it, wherever else it is found.
    for mount in table.iter().filter(|mount| mount.point != path && mount.point.starts_with(path)) {
        let mut inside = AlsoAt::default();
        look(&table, &mount.point, &mut inside);
        found.parts.extend(inside.whole);
        found.parts.extend(inside.parts);
    }
    found.parts.sort();
    found.parts.dedup();
    found
}

impl Fs {
    /// The other paths under which the folder at `path`, or a part of it, is found because it
    /// is mounted more than once. Whoever deletes the folder deletes what is there as well.
    ///
    /// `path` is one in which links were followed (see [`Fs::real_path`]); it need not exist.
    /// Two folders of a network share that are mounted one by one are not recognised as
    /// belonging together. Has no time limit of its own.
    pub async fn also_at(&self, path: &Path) -> AlsoAt {
        let path: PathBuf = path.components().collect();
        tokio::task::spawn_blocking(move || also_at(&path)).await.unwrap_or_default()
    }
}
