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

#[cfg(test)]
mod tests {
    use super::*;

    fn real_tempdir() -> (tempfile::TempDir, PathBuf) {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        (dir, real)
    }

    #[test]
    fn missing_tail_is_kept_under_the_existing_parent() {
        let (_dir, real) = real_tempdir();
        assert_eq!(resolve(&real.join("x/y/z.txt")).unwrap(), real.join("x/y/z.txt"));
        assert_eq!(resolve(&real.join("./x/./y")).unwrap(), real.join("x/y"));
    }

    #[test]
    fn parent_components_behind_a_missing_directory_cannot_be_located() {
        // The operating system fails such a path; stepping back out on paper would carry on
        // from a directory it never reached.
        let (_dir, real) = real_tempdir();
        std::fs::create_dir(real.join("there")).unwrap();
        for sneaky in ["missing/../../outside.txt", "missing/../there/x", "missing/deeper/../../there"] {
            let e = resolve(&real.join(sneaky)).unwrap_err();
            assert_eq!(e.kind(), io::ErrorKind::NotFound, "{sneaky}");
        }
        assert_eq!(resolve(&real.join("there/../there/x")).unwrap(), real.join("there/x"));
    }

    #[test]
    fn a_trailing_separator_or_dot_is_recognised() {
        for (path, expected) in [
            ("a/b/", true),
            ("a/b/.", true),
            ("a/b", false),
            ("a/b.", false),
            ("a/.b", false),
            ("/", true),
            (".", false),
        ] {
            assert_eq!(names_what_it_leads_to(Path::new(path)), expected, "{path}");
        }
    }

    #[test]
    fn relative_paths_resolve_from_the_working_directory() {
        let cwd = std::fs::canonicalize(std::env::current_dir().unwrap()).unwrap();
        assert_eq!(resolve(Path::new("no-such-entry-here")).unwrap(), cwd.join("no-such-entry-here"));
    }

    #[cfg(unix)]
    mod unix {
        use super::*;
        use std::os::unix::fs::symlink;

        #[test]
        fn links_in_the_existing_prefix_are_followed() {
            let (_dir, real) = real_tempdir();
            std::fs::create_dir(real.join("target")).unwrap();
            symlink(real.join("target"), real.join("link")).unwrap();
            assert_eq!(resolve(&real.join("link/new.txt")).unwrap(), real.join("target/new.txt"));
        }

        #[test]
        fn parent_after_a_link_is_the_parent_of_the_link_target() {
            // data/lib -> media/show ; data/lib/../x is media/x, not data/x.
            let (_dir, real) = real_tempdir();
            std::fs::create_dir_all(real.join("media/show")).unwrap();
            std::fs::create_dir(real.join("data")).unwrap();
            symlink(real.join("media/show"), real.join("data/lib")).unwrap();
            assert_eq!(resolve(&real.join("data/lib/../x")).unwrap(), real.join("media/x"));
            assert_eq!(resolve(&real.join("data/lib/..")).unwrap(), real.join("media"));
            assert_eq!(resolve_with(&real.join("data/lib/../x"), Last::Keep).unwrap(), real.join("media/x"));
        }

        #[test]
        fn relative_and_chained_links_are_followed() {
            let (_dir, real) = real_tempdir();
            std::fs::create_dir_all(real.join("a/b")).unwrap();
            std::fs::create_dir(real.join("c")).unwrap();
            symlink("../c", real.join("a/up")).unwrap();
            symlink("a/up", real.join("chain")).unwrap();
            assert_eq!(resolve(&real.join("a/up/f")).unwrap(), real.join("c/f"));
            assert_eq!(resolve(&real.join("chain/f")).unwrap(), real.join("c/f"));
        }

        #[test]
        fn a_final_link_is_followed_or_kept_as_asked() {
            let (_dir, real) = real_tempdir();
            std::fs::write(real.join("file"), b"").unwrap();
            symlink(real.join("file"), real.join("link")).unwrap();
            symlink(real.join("nowhere"), real.join("dangling")).unwrap();
            assert_eq!(resolve_with(&real.join("link"), Last::Follow).unwrap(), real.join("file"));
            assert_eq!(resolve_with(&real.join("link"), Last::Keep).unwrap(), real.join("link"));
            // A dangling link still leads somewhere: writing through it creates the target.
            assert_eq!(resolve_with(&real.join("dangling"), Last::Follow).unwrap(), real.join("nowhere"));
            assert_eq!(resolve_with(&real.join("dangling"), Last::Keep).unwrap(), real.join("dangling"));
        }

        #[test]
        fn a_link_written_with_a_trailing_separator_is_followed_even_when_asked_to_keep_it() {
            let (_dir, real) = real_tempdir();
            std::fs::create_dir(real.join("target")).unwrap();
            symlink(real.join("target"), real.join("link")).unwrap();
            assert_eq!(resolve_with(&real.join("link"), Last::Keep).unwrap(), real.join("link"));
            for spelling in ["link/", "link/.", "link//", "link/./"] {
                assert_eq!(
                    resolve_with(&real.join(spelling), Last::Keep).unwrap(),
                    real.join("target"),
                    "{spelling}"
                );
            }
        }

        #[test]
        fn link_loops_are_an_error() {
            let (_dir, real) = real_tempdir();
            symlink(real.join("b"), real.join("a")).unwrap();
            symlink(real.join("a"), real.join("b")).unwrap();
            assert!(resolve(&real.join("a/x")).is_err());
            assert!(resolve_with(&real.join("a"), Last::Follow).is_err());
            // The entry itself can still be named.
            assert_eq!(resolve_with(&real.join("a"), Last::Keep).unwrap(), real.join("a"));
        }

        #[test]
        fn a_file_used_as_a_directory_is_an_error() {
            let (_dir, real) = real_tempdir();
            std::fs::write(real.join("file"), b"").unwrap();
            assert!(resolve(&real.join("file/below")).is_err());
        }
    }
}
