//! Safe mode must refuse every mutation outside the application data directory, leave the disk
//! untouched, and still let the application write its own data.

#![allow(clippy::disallowed_methods)] // Tests build fixtures and inspect results with std::fs directly.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mediarr_fs::{Fs, FsConfig, FsError, Mutation};

struct World {
    _tmp: tempfile::TempDir,
    app_data: PathBuf,
    library: PathBuf,
}

/// A data directory and, beside it, a "library" holding one file and one directory with a file.
fn world() -> World {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let app_data = root.join("config");
    let library = root.join("library");
    for base in [&app_data, &library] {
        std::fs::create_dir_all(base.join("dir")).unwrap();
        std::fs::write(base.join("file.mkv"), b"original").unwrap();
        std::fs::write(base.join("dir/inner.srt"), b"inner").unwrap();
    }
    World { _tmp: tmp, app_data, library }
}

fn gate(w: &World, safe_mode: bool) -> Fs {
    Fs::new(FsConfig { safe_mode, app_data: w.app_data.clone() })
}

/// Performs one mutation of the given kind against `base`. The match is exhaustive on purpose:
/// adding a `Mutation` variant without covering it here fails to compile.
async fn attempt(fs: &Fs, op: Mutation, base: &Path) -> mediarr_fs::Result<()> {
    let file = base.join("file.mkv");
    match op {
        Mutation::Write => fs.write(&file, b"changed").await,
        Mutation::Append => fs.append(&file, b"more").await,
        Mutation::CreateFile => fs.create(&base.join("created.bin")).await.map(drop),
        Mutation::CreateDir => fs.create_dir_all(&base.join("new/nested")).await,
        Mutation::RemoveFile => fs.remove_file(&file).await,
        Mutation::RemoveDir => fs.remove_dir(&base.join("dir")).await.or_else(|e| {
            // A non-empty directory fails with an I/O error when the gate lets the call through;
            // only a safe-mode refusal matters to the caller of this helper.
            if e.is_safe_mode() { Err(e) } else { Ok(()) }
        }),
        Mutation::RemoveDirAll => fs.remove_dir_all(&base.join("dir")).await,
        Mutation::Rename => fs.rename(&file, &base.join("renamed.mkv")).await,
        Mutation::Copy => fs.copy(&file, &base.join("copy.mkv")).await.map(drop),
        Mutation::HardLink => fs.hard_link(&file, &base.join("hardlink.mkv")).await,
        Mutation::Symlink => fs.symlink(&file, &base.join("symlink.mkv")).await,
        Mutation::SetPermissions => fs.set_mode(&file, 0o600).await,
        Mutation::SetModified => {
            fs.set_modified(&file, SystemTime::UNIX_EPOCH + Duration::from_secs(86_400)).await
        }
        Mutation::Chown => fs.chown(&file, None, None).await,
    }
}

/// Path -> (kind, length, mode, mtime, contents) for everything under `root`.
fn snapshot(root: &Path) -> BTreeMap<PathBuf, String> {
    fn visit(dir: &Path, out: &mut BTreeMap<PathBuf, String>) {
        for e in std::fs::read_dir(dir).unwrap() {
            let e = e.unwrap();
            let p = e.path();
            let m = std::fs::symlink_metadata(&p).unwrap();
            #[cfg(unix)]
            let mode = {
                use std::os::unix::fs::MetadataExt;
                format!("{:o}:{}", m.mode(), m.nlink())
            };
            #[cfg(not(unix))]
            let mode = String::new();
            let body = if m.is_file() {
                String::from_utf8_lossy(&std::fs::read(&p).unwrap()).into_owned()
            } else {
                String::new()
            };
            out.insert(
                p.clone(),
                format!("{:?}|{}|{}|{:?}|{}", m.file_type(), m.len(), mode, m.modified().unwrap(), body),
            );
            if m.is_dir() {
                visit(&p, out);
            }
        }
    }
    let mut out = BTreeMap::new();
    visit(root, &mut out);
    out
}

#[tokio::test]
async fn safe_mode_refuses_every_mutation_outside_app_data_and_changes_nothing() {
    for op in Mutation::ALL {
        let w = world();
        let fs = gate(&w, true);
        let before = snapshot(&w.library);
        let err = attempt(&fs, op, &w.library).await.expect_err(&format!("{op:?} must be refused"));
        assert!(matches!(err, FsError::SafeMode { .. }), "{op:?} failed for the wrong reason: {err}");
        assert_eq!(before, snapshot(&w.library), "{op:?} changed the library despite safe mode");
        assert_eq!(fs.refused_count(), 1, "{op:?} must be counted as refused");
    }
}

#[tokio::test]
async fn safe_mode_still_allows_every_mutation_inside_app_data() {
    for op in Mutation::ALL {
        let w = world();
        let fs = gate(&w, true);
        attempt(&fs, op, &w.app_data).await.unwrap_or_else(|e| panic!("{op:?} inside app data: {e}"));
        assert_eq!(fs.refused_count(), 0);
    }
}

#[tokio::test]
async fn without_safe_mode_mutations_outside_app_data_succeed() {
    for op in Mutation::ALL {
        let w = world();
        let fs = gate(&w, false);
        attempt(&fs, op, &w.library).await.unwrap_or_else(|e| panic!("{op:?} outside app data: {e}"));
    }
    // And they really take effect.
    let w = world();
    let fs = gate(&w, false);
    fs.write(&w.library.join("file.mkv"), b"changed").await.unwrap();
    assert_eq!(std::fs::read(w.library.join("file.mkv")).unwrap(), b"changed");
    fs.remove_dir_all(&w.library.join("dir")).await.unwrap();
    assert!(!w.library.join("dir").exists());
}

#[tokio::test]
async fn safe_mode_checks_both_ends_of_two_path_operations() {
    let w = world();
    let fs = gate(&w, true);
    let inside = w.app_data.join("file.mkv");
    let outside = w.library.join("file.mkv");

    // Moving or linking a library file into the data directory would modify the library.
    assert!(fs.rename(&outside, &w.app_data.join("stolen.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.hard_link(&outside, &w.app_data.join("link.mkv")).await.unwrap_err().is_safe_mode());
    // Moving, copying or linking out of the data directory would create files in the library.
    assert!(fs.rename(&inside, &w.library.join("moved.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.copy(&inside, &w.library.join("copied.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.hard_link(&inside, &w.library.join("link.mkv")).await.unwrap_err().is_safe_mode());
    // Copying a library file into the data directory only reads the library, so it is allowed.
    fs.copy(&outside, &w.app_data.join("copy-of-library-file.mkv")).await.unwrap();
    assert_eq!(std::fs::read(&outside).unwrap(), b"original");
}

#[cfg(unix)]
#[tokio::test]
async fn safe_mode_cannot_be_escaped_through_a_symlink_inside_app_data() {
    let w = world();
    std::os::unix::fs::symlink(&w.library, w.app_data.join("escape")).unwrap();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    let via_link = w.app_data.join("escape/file.mkv");
    assert!(fs.write(&via_link, b"changed").await.unwrap_err().is_safe_mode());
    assert!(fs.remove_file(&via_link).await.unwrap_err().is_safe_mode());
    assert!(fs.write(&w.app_data.join("escape/new/deep/file.bin"), b"x").await.unwrap_err().is_safe_mode());
    // The link is an entry of the data directory, but it is never removed recursively.
    assert!(fs.remove_dir_all(&w.app_data.join("escape")).await.is_err());
    assert!(fs.remove_dir_all(&w.app_data.join("escape/dir")).await.unwrap_err().is_safe_mode());
    assert_eq!(before, snapshot(&w.library));
}

#[tokio::test]
async fn safe_mode_cannot_be_escaped_with_parent_components() {
    let w = world();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);
    let sneaky = w.app_data.join("../library/file.mkv");
    assert!(fs.write(&sneaky, b"changed").await.unwrap_err().is_safe_mode());
    let sneaky_missing = w.app_data.join("nope/../../library/new.bin");
    assert!(fs.write(&sneaky_missing, b"x").await.unwrap_err().is_safe_mode());
    assert_eq!(before, snapshot(&w.library));
}

#[tokio::test]
async fn atomic_write_is_gated_and_leaves_no_temp_file() {
    let w = world();
    let safe = gate(&w, true);
    assert!(safe.write_atomic(&w.library.join("file.mkv"), b"changed").await.unwrap_err().is_safe_mode());
    assert_eq!(std::fs::read(w.library.join("file.mkv")).unwrap(), b"original");

    let open = gate(&w, false);
    open.write_atomic(&w.library.join("file.mkv"), b"changed").await.unwrap();
    assert_eq!(std::fs::read(w.library.join("file.mkv")).unwrap(), b"changed");
    let names: Vec<_> = std::fs::read_dir(&w.library).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(names.iter().all(|n| !n.to_string_lossy().contains(".tmp-")), "temp file left behind: {names:?}");
}

#[tokio::test]
async fn reads_work_in_safe_mode() {
    let w = world();
    let fs = gate(&w, true);
    assert_eq!(fs.read(&w.library.join("file.mkv")).await.unwrap(), b"original");
    assert_eq!(fs.read_to_string(&w.library.join("dir/inner.srt")).await.unwrap(), "inner");
    let names: Vec<_> = fs.read_dir(&w.library).await.unwrap().into_iter().map(|e| e.file_name).collect();
    assert_eq!(names, ["dir", "file.mkv"]);
    assert!(fs.metadata(&w.library.join("file.mkv")).await.unwrap().is_file());
    assert!(fs.exists(&w.library.join("dir")).await);
    assert_eq!(fs.refused_count(), 0);
}

/// Every way of naming a path that leads out of the data directory through a link inside it.
#[cfg(unix)]
#[tokio::test]
async fn parent_components_after_a_link_reach_where_the_link_points_and_are_refused() {
    let w = world();
    // config/lib -> library/dir, so config/lib/.. is the library itself.
    std::os::unix::fs::symlink(w.library.join("dir"), w.app_data.join("lib")).unwrap();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    let up = w.app_data.join("lib/..");
    assert!(fs.write(&up.join("planted.txt"), b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.write_atomic(&up.join("planted.txt"), b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.create(&up.join("planted.bin")).await.unwrap_err().is_safe_mode());
    assert!(fs.create_new(&up.join("planted.bin")).await.unwrap_err().is_safe_mode());
    assert!(fs.open_append(&up.join("file.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.create_dir(&up.join("planted-dir")).await.unwrap_err().is_safe_mode());
    assert!(fs.create_dir_all(&up.join("a/b")).await.unwrap_err().is_safe_mode());
    assert!(fs.remove_file(&up.join("file.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.remove_dir(&up.join("dir")).await.unwrap_err().is_safe_mode());
    assert!(fs.remove_dir_all(&up.join("dir")).await.unwrap_err().is_safe_mode());
    assert!(fs.remove_dir_all(&up).await.unwrap_err().is_safe_mode());
    assert!(fs.rename(&up.join("file.mkv"), &w.app_data.join("taken.mkv")).await.unwrap_err().is_safe_mode());
    assert!(
        fs.rename(&w.app_data.join("file.mkv"), &up.join("dropped.mkv")).await.unwrap_err().is_safe_mode()
    );
    assert!(fs.copy(&w.app_data.join("file.mkv"), &up.join("file.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.hard_link(&up.join("file.mkv"), &w.app_data.join("hl.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.symlink(&w.app_data.join("file.mkv"), &up.join("sl.mkv")).await.unwrap_err().is_safe_mode());
    assert!(fs.set_mode(&up.join("file.mkv"), 0o600).await.unwrap_err().is_safe_mode());
    assert!(fs.chown(&up.join("file.mkv"), None, None).await.unwrap_err().is_safe_mode());
    assert!(fs.set_modified(&up.join("file.mkv"), SystemTime::UNIX_EPOCH).await.unwrap_err().is_safe_mode());

    assert_eq!(before, snapshot(&w.library), "the library changed despite safe mode");
    assert!(!fs.is_app_data(&up.join("file.mkv")));
}

/// A link in the library that points into the data directory is still a library entry:
/// removing, renaming or replacing it would change the library.
#[cfg(unix)]
#[tokio::test]
async fn library_entries_that_link_into_app_data_cannot_be_removed_or_replaced() {
    let w = world();
    let link = w.library.join("link-into-config");
    let dir_link = w.library.join("dir-link-into-config");
    std::os::unix::fs::symlink(w.app_data.join("file.mkv"), &link).unwrap();
    std::os::unix::fs::symlink(w.app_data.join("dir"), &dir_link).unwrap();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    assert!(fs.remove_file(&link).await.unwrap_err().is_safe_mode());
    assert!(fs.remove_dir(&dir_link).await.unwrap_err().is_safe_mode());
    assert!(fs.remove_dir_all(&dir_link).await.unwrap_err().is_safe_mode());
    assert!(fs.rename(&link, &w.app_data.join("moved-link")).await.unwrap_err().is_safe_mode());
    assert!(fs.rename(&w.app_data.join("dir/inner.srt"), &link).await.unwrap_err().is_safe_mode());
    assert!(fs.write_atomic(&link, b"replaced").await.unwrap_err().is_safe_mode());
    assert!(fs.hard_link(&link, &w.app_data.join("hl")).await.unwrap_err().is_safe_mode());
    assert!(fs.hard_link(&w.app_data.join("file.mkv"), &link).await.unwrap_err().is_safe_mode());
    assert!(fs.symlink(&w.app_data.join("file.mkv"), &link).await.unwrap_err().is_safe_mode());
    assert!(fs.create_new(&link).await.unwrap_err().is_safe_mode());

    assert_eq!(before, snapshot(&w.library), "the library changed despite safe mode");
    assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink());
    // Writing through the link only changes the data directory, which is allowed.
    fs.write(&link, b"through").await.unwrap();
    assert_eq!(std::fs::read(w.app_data.join("file.mkv")).unwrap(), b"through");
    assert_eq!(before, snapshot(&w.library));
}

/// Links inside the data directory can be managed, but never used to change their targets.
#[cfg(unix)]
#[tokio::test]
async fn links_inside_app_data_can_be_removed_without_touching_their_targets() {
    let w = world();
    let file_link = w.app_data.join("file-link");
    let dir_link = w.app_data.join("dir-link");
    let dangling = w.app_data.join("dangling");
    std::os::unix::fs::symlink(w.library.join("file.mkv"), &file_link).unwrap();
    std::os::unix::fs::symlink(w.library.join("dir"), &dir_link).unwrap();
    std::os::unix::fs::symlink(w.library.join("not-there.mkv"), &dangling).unwrap();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    // Everything that would follow the link is refused...
    assert!(fs.write(&file_link, b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.append(&file_link, b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.create(&file_link).await.unwrap_err().is_safe_mode());
    assert!(fs.copy(&w.app_data.join("file.mkv"), &file_link).await.unwrap_err().is_safe_mode());
    assert!(fs.set_mode(&file_link, 0o600).await.unwrap_err().is_safe_mode());
    assert!(fs.chown(&file_link, None, None).await.unwrap_err().is_safe_mode());
    assert!(fs.set_modified(&file_link, SystemTime::UNIX_EPOCH).await.unwrap_err().is_safe_mode());
    assert!(fs.hard_link(&file_link, &w.app_data.join("hl")).await.unwrap_err().is_safe_mode());
    assert!(
        fs.write(&dangling, b"x").await.unwrap_err().is_safe_mode(),
        "a dangling link must not create its target"
    );
    assert!(fs.create(&dangling).await.unwrap_err().is_safe_mode());
    assert!(fs.write(&dir_link.join("inner.srt"), b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.remove_file(&dir_link.join("inner.srt")).await.unwrap_err().is_safe_mode());
    assert_eq!(before, snapshot(&w.library));

    // ...a directory link is never removed recursively, in or out of safe mode...
    assert!(!fs.remove_dir_all(&dir_link).await.unwrap_err().is_safe_mode());
    assert!(gate(&w, false).remove_dir_all(&dir_link).await.is_err());
    assert_eq!(before, snapshot(&w.library));

    // ...and the links themselves, which live in the data directory, can be removed or replaced.
    fs.remove_file(&file_link).await.unwrap();
    fs.remove_file(&dir_link).await.unwrap();
    fs.write_atomic(&dangling, b"now a file").await.unwrap();
    assert!(std::fs::symlink_metadata(&dangling).unwrap().is_file());
    assert_eq!(before, snapshot(&w.library), "removing a link changed its target");
}

#[cfg(unix)]
#[tokio::test]
async fn unresolvable_paths_are_refused() {
    let w = world();
    std::os::unix::fs::symlink(w.app_data.join("loop-b"), w.app_data.join("loop-a")).unwrap();
    std::os::unix::fs::symlink(w.app_data.join("loop-a"), w.app_data.join("loop-b")).unwrap();
    let fs = gate(&w, true);
    assert!(fs.write(&w.app_data.join("loop-a/x"), b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.write(&w.app_data.join("file.mkv/below"), b"x").await.unwrap_err().is_safe_mode());
    assert!(!fs.is_app_data(&w.app_data.join("loop-a/x")));
}

#[cfg(unix)]
#[tokio::test]
async fn a_data_directory_that_is_itself_a_link_still_works() {
    let w = world();
    let alias = w.library.parent().unwrap().join("config-alias");
    std::os::unix::fs::symlink(&w.app_data, &alias).unwrap();
    let fs = Fs::new(FsConfig { safe_mode: true, app_data: alias.clone() });
    assert_eq!(fs.app_data(), w.app_data);
    fs.write(&alias.join("via-alias.txt"), b"ok").await.unwrap();
    fs.write(&w.app_data.join("direct.txt"), b"ok").await.unwrap();
    assert!(fs.write(&w.library.join("file.mkv"), b"x").await.unwrap_err().is_safe_mode());
}

#[tokio::test]
async fn file_handles_read_and_write_only_what_the_gate_allowed() {
    use tokio::io::{AsyncReadExt, AsyncSeekExt, AsyncWriteExt};
    let w = world();
    let fs = gate(&w, true);

    let mut read = fs.open(&w.library.join("file.mkv")).await.unwrap();
    let mut text = String::new();
    read.read_to_string(&mut text).await.unwrap();
    assert_eq!(text, "original");
    assert_eq!(read.metadata().await.unwrap().len(), 8);

    let target = w.app_data.join("stream.bin");
    let mut out = fs.create(&target).await.unwrap();
    out.write_all(b"hello world").await.unwrap();
    out.seek(std::io::SeekFrom::Start(0)).await.unwrap();
    out.write_all(b"J").await.unwrap();
    out.flush().await.unwrap();
    out.set_len(5).await.unwrap();
    out.sync_all().await.unwrap();
    drop(out);
    assert_eq!(std::fs::read(&target).unwrap(), b"Jello");

    let mut log = fs.open_append(&target).await.unwrap();
    log.write_all(b"!").await.unwrap();
    log.flush().await.unwrap();
    drop(log);
    assert_eq!(std::fs::read(&target).unwrap(), b"Jello!");
    assert!(fs.create(&w.library.join("stream.bin")).await.unwrap_err().is_safe_mode());
    assert!(fs.open_append(&w.library.join("file.mkv")).await.unwrap_err().is_safe_mode());
}
