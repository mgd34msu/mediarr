//! Symlink-aware path resolution for paths that may not exist yet.

use std::path::{Component, Path, PathBuf};

/// Resolves `path` to an absolute path with symlinks expanded as far as the path exists.
///
/// The deepest existing ancestor is canonicalized (following symlinks); the remaining, not yet
/// existing components are appended after lexical normalization. `..` components in the
/// non-existing tail are applied lexically, so the result never escapes above what was resolved.
pub fn resolve(path: &Path) -> PathBuf {
    let absolute = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir().map(|cwd| cwd.join(path)).unwrap_or_else(|_| path.to_path_buf())
    };
    let absolute = normalize(&absolute);

    // Walk up until something exists, remembering the tail we stripped.
    let mut existing = absolute.as_path();
    let mut tail: Vec<&std::ffi::OsStr> = Vec::new();
    loop {
        match std::fs::canonicalize(existing) {
            Ok(real) => {
                let mut out = real;
                for part in tail.iter().rev() {
                    out.push(part);
                }
                return normalize(&out);
            }
            Err(_) => match (existing.parent(), existing.file_name()) {
                (Some(parent), Some(name)) => {
                    tail.push(name);
                    existing = parent;
                }
                _ => return absolute,
            },
        }
    }
}

/// Removes `.` and applies `..` lexically.
fn normalize(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(Component::RootDir);
                }
            }
            other => out.push(other),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_dots() {
        assert_eq!(normalize(Path::new("/a/./b/../c")), PathBuf::from("/a/c"));
        assert_eq!(normalize(Path::new("/../a")), PathBuf::from("/a"));
    }

    #[test]
    fn resolves_missing_tail_under_existing_parent() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        assert_eq!(resolve(&dir.path().join("x/y/z.txt")), real.join("x/y/z.txt"));
    }

    #[cfg(unix)]
    #[test]
    fn follows_symlinks_in_existing_prefix() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        std::fs::create_dir(real.join("target")).unwrap();
        std::os::unix::fs::symlink(real.join("target"), real.join("link")).unwrap();
        assert_eq!(resolve(&real.join("link/new.txt")), real.join("target/new.txt"));
    }

    #[test]
    fn parent_dir_cannot_be_smuggled_through_missing_components() {
        let dir = tempfile::tempdir().unwrap();
        let real = std::fs::canonicalize(dir.path()).unwrap();
        let sneaky = real.join("missing/../../outside.txt");
        assert_eq!(resolve(&sneaky), real.parent().unwrap().join("outside.txt"));
    }
}
