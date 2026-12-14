//! Path resolution that matches what the operating system will do with the path.
//!
//! The safe mode decision is only as good as the answer to "which file will this operation
//! touch". The kernel resolves a path one component at a time, following each symbolic link as
//! it is met, and applies `..` to the directory it has actually arrived at. Collapsing `..`
//! textually before following links gives a different answer (`data/link/../x` is `data/x` on
//! paper, but a sibling of whatever `link` points to on disk), so this module walks the path
//! the same way the kernel does.
//!
//! Components that do not exist yet are kept as written: nothing can be a link there.

use std::collections::VecDeque;
use std::ffi::OsString;
use std::io;
use std::path::{Component, Path, PathBuf};

/// The most symbolic links followed while resolving one path, as on Linux.
const MAX_LINKS: usize = 40;

/// What to do when the last component of the path is a symbolic link.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Last {
    /// Follow it: the answer is the file the link leads to. For operations that open the path
    /// (write, truncate, chmod, chown, copy destination).
    Follow,
    /// Keep it: the answer is the link itself. For operations that act on the directory entry
    /// (remove, rename, link creation).
    Keep,
}

enum Part {
    Root(OsString),
    Parent,
    Name(OsString),
}

fn parts(path: &Path) -> impl DoubleEndedIterator<Item = Part> + '_ {
    path.components().filter_map(|c| match c {
        Component::Prefix(p) => Some(Part::Root(p.as_os_str().to_owned())),
        Component::RootDir => Some(Part::Root(c.as_os_str().to_owned())),
        Component::CurDir => None,
        Component::ParentDir => Some(Part::Parent),
        Component::Normal(n) => Some(Part::Name(n.to_owned())),
    })
}

/// Resolves `path` to the absolute location an operation on it would reach.
///
/// Fails when the location cannot be determined: a link loop, or a component that cannot be
/// inspected. Callers must treat failure as "outside".
pub fn resolve_with(path: &Path, last: Last) -> io::Result<PathBuf> {
    // `link/` and `link/.` name what the link leads to, never the link itself.
    let last = if names_what_it_leads_to(path) { Last::Follow } else { last };
    let absolute = if path.is_absolute() { path.to_path_buf() } else { std::env::current_dir()?.join(path) };
    let mut pending: VecDeque<Part> = parts(&absolute).collect();
    let mut out = PathBuf::new();
    let mut links = 0usize;
    // Once a component is missing nothing below it exists, so nothing below it can be a link.
    let mut missing = false;

    while let Some(part) = pending.pop_front() {
        match part {
            Part::Root(r) => out.push(r),
            Part::Parent => {
                // The operating system refuses to step through a directory that is not there.
                // Stepping back out on paper instead would carry on from a place it never
                // reached, with the links from there on unchecked.
                if missing {
                    return Err(io::Error::new(
                        io::ErrorKind::NotFound,
                        format!("{} goes through a directory that does not exist", path.display()),
                    ));
                }
                out.pop();
            }
            Part::Name(name) => {
                let candidate = out.join(&name);
                if missing {
                    out = candidate;
                    continue;
                }
                let is_last = pending.is_empty();
                match std::fs::symlink_metadata(&candidate) {
                    Ok(meta) if meta.file_type().is_symlink() && !(is_last && last == Last::Keep) => {
                        links += 1;
                        if links > MAX_LINKS {
                            return Err(io::Error::other(format!(
                                "too many levels of symbolic links resolving {}",
                                path.display()
                            )));
                        }
                        let target = std::fs::read_link(&candidate)?;
                        // A relative target continues from the directory holding the link; an
                        // absolute one starts over (its root component resets `out`).
                        if target.is_absolute() {
                            out = PathBuf::new();
                        }
                        for p in parts(&target).rev() {
                            pending.push_front(p);
                        }
                    }
                    Ok(_) => out = candidate,
                    Err(e) if e.kind() == io::ErrorKind::NotFound => {
                        missing = true;
                        out = candidate;
                    }
                    Err(e) => return Err(e),
                }
            }
        }
    }

    // Where the whole path exists, the operating system's own answer must agree with the walk.
    #[cfg(unix)]
    if last == Last::Follow
        && let Ok(real) = std::fs::canonicalize(&absolute)
        && real != out
    {
        return Err(io::Error::other(format!(
            "path resolution of {} is ambiguous ({} or {})",
            path.display(),
            out.display(),
            real.display()
        )));
    }
    Ok(out)
}

/// Whether the path is written with a trailing separator or a trailing `.`: the operating
/// system then follows a final link even for operations that otherwise act on the link.
fn names_what_it_leads_to(path: &Path) -> bool {
    let bytes = path.as_os_str().as_encoded_bytes();
    let is_separator = |b: &u8| *b == b'/' || (cfg!(windows) && *b == b'\\');
    match bytes {
        [.., last] if is_separator(last) => true,
        [.., before, b'.'] if is_separator(before) => true,
        _ => false,
    }
}

/// Resolves `path`, following a final symbolic link. See [`resolve_with`].
pub fn resolve(path: &Path) -> io::Result<PathBuf> {
    resolve_with(path, Last::Follow)
}
