//! Safe mode must refuse every mutation outside the application data directory, leave the disk
//! untouched, and still let the application write its own data.

#![allow(clippy::disallowed_methods)] // Tests build fixtures and inspect results with std::fs directly.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mediarr_fs::{Fs, FsConfig, FsError, Mutation};

struct World {
    _tmp: tempfile::TempDir,
    app_data: PathBuf,
    library: PathBuf,
}

/// One file and one directory with a file in it, the same in every place a test furnishes.
fn furnish(base: &Path) {
    std::fs::create_dir_all(base.join("dir")).unwrap();
    std::fs::write(base.join("file.mkv"), b"original").unwrap();
    std::fs::write(base.join("dir/inner.srt"), b"inner").unwrap();
}

/// A data directory and, beside it, a "library", furnished alike.
fn world() -> World {
    let tmp = tempfile::tempdir_in(std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap()).unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let app_data = root.join("config");
    let library = root.join("library");
    for base in [&app_data, &library] {
        furnish(base);
    }
    World { _tmp: tmp, app_data, library }
}

fn gate(w: &World, safe_mode: bool) -> Fs {
    Fs::new(FsConfig { safe_mode, app_data: w.app_data.clone() })
}

/// Every method of the gate that changes the disk.
///
/// The list is held to the gate's own source by `every_public_method_of_the_gate_is_accounted_for`,
/// and no `match` on an operation below has a wildcard. So a method that changes the disk
/// cannot be added to the gate without a case in each of them: how it is called, what kind of
/// change it reports when it is refused, and what must be on the disk after it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
enum Operation {
    Write,
    WriteAtomic,
    Append,
    Create,
    CreateNew,
    OpenAppend,
    CreateDir,
    CreateDirAll,
    RemoveFile,
    RemoveDir,
    RemoveDirAll,
    Rename,
    Copy,
    HardLink,
    Symlink,
    SetPermissions,
    SetMode,
    SetModified,
    Chown,
}

impl Operation {
    const ALL: [Operation; 19] = [
        Operation::Write,
        Operation::WriteAtomic,
        Operation::Append,
        Operation::Create,
        Operation::CreateNew,
        Operation::OpenAppend,
        Operation::CreateDir,
        Operation::CreateDirAll,
        Operation::RemoveFile,
        Operation::RemoveDir,
        Operation::RemoveDirAll,
        Operation::Rename,
        Operation::Copy,
        Operation::HardLink,
        Operation::Symlink,
        Operation::SetPermissions,
        Operation::SetMode,
        Operation::SetModified,
        Operation::Chown,
    ];

    /// The name of the method as it is written in the gate's source.
    fn method(self) -> &'static str {
        match self {
            Operation::Write => "write",
            Operation::WriteAtomic => "write_atomic",
            Operation::Append => "append",
            Operation::Create => "create",
            Operation::CreateNew => "create_new",
            Operation::OpenAppend => "open_append",
            Operation::CreateDir => "create_dir",
            Operation::CreateDirAll => "create_dir_all",
            Operation::RemoveFile => "remove_file",
            Operation::RemoveDir => "remove_dir",
            Operation::RemoveDirAll => "remove_dir_all",
            Operation::Rename => "rename",
            Operation::Copy => "copy",
            Operation::HardLink => "hard_link",
            Operation::Symlink => "symlink",
            Operation::SetPermissions => "set_permissions",
            Operation::SetMode => "set_mode",
            Operation::SetModified => "set_modified",
            Operation::Chown => "chown",
        }
    }

    /// The kind of change the gate names when it refuses the operation.
    fn kind(self) -> Mutation {
        match self {
            Operation::Write | Operation::WriteAtomic => Mutation::Write,
            Operation::Append | Operation::OpenAppend => Mutation::Append,
            Operation::Create | Operation::CreateNew => Mutation::CreateFile,
            Operation::CreateDir | Operation::CreateDirAll => Mutation::CreateDir,
            Operation::RemoveFile => Mutation::RemoveFile,
            Operation::RemoveDir => Mutation::RemoveDir,
            Operation::RemoveDirAll => Mutation::RemoveDirAll,
            Operation::Rename => Mutation::Rename,
            Operation::Copy => Mutation::Copy,
            Operation::HardLink => Mutation::HardLink,
            Operation::Symlink => Mutation::Symlink,
            Operation::SetPermissions | Operation::SetMode => Mutation::SetPermissions,
            Operation::SetModified => Mutation::SetModified,
            Operation::Chown => Mutation::Chown,
        }
    }
}

/// Methods of the gate that change nothing on the disk.
const READS: [&str; 20] = [
    "new",
    "read_only",
    "data_dir_marked",
    "disk_space",
    "safe_mode",
    "app_data",
    "refused_count",
    "is_app_data",
    "check",
    "check_entry",
    "database_file",
    "read",
    "read_to_string",
    "open",
    "metadata",
    "symlink_metadata",
    "exists",
    "read_link",
    "canonicalize",
    "read_dir",
];

/// Methods that hold the whole process to safe mode, for good. They cannot be called in a
/// program that runs other tests; `tests/process_hold.rs` is the one test of its program and
/// calls both, and shows the mark that `mark_safe_mode` writes.
const HOLD_THE_PROCESS: [&str; 2] = ["hold_process_to_safe_mode", "mark_safe_mode"];

/// Methods that change the disk and have tests of their own here, because they do not take
/// the arguments an `Operation` takes: `lock_exclusive` creates its file as `create` does
/// (`a_lock_is_taken_only_where_a_file_may_be_created`), and `append_connect_record` writes
/// only to the file the environment of the process names
/// (`the_connection_record_is_written_only_to_the_file_the_environment_names`).
const TESTED_ON_THEIR_OWN: [&str; 2] = ["lock_exclusive", "append_connect_record"];

/// The public methods of the gate, read from its source.
fn public_methods_of_the_gate() -> BTreeSet<String> {
    let source = include_str!("../src/lib.rs");
    let methods = source.split_once("\nimpl Fs {\n").expect("the gate's methods start at `impl Fs {`").1;
    let methods = methods.split_once("\n}\n").expect("the gate's methods end at a closing brace").0;
    methods
        .lines()
        .filter_map(|line| {
            let line = line.trim_start();
            let rest = line.strip_prefix("pub async fn ").or_else(|| line.strip_prefix("pub fn "))?;
            Some(rest.split(['(', '<']).next().unwrap_or(rest).to_string())
        })
        .collect()
}

#[test]
fn every_public_method_of_the_gate_is_accounted_for() {
    let in_source = public_methods_of_the_gate();
    assert!(in_source.len() > 30, "the gate's source was not read: {in_source:?}");

    let operations: BTreeSet<String> = Operation::ALL.iter().map(|op| op.method().to_string()).collect();
    assert_eq!(operations.len(), Operation::ALL.len(), "an operation is listed twice");
    let mut known = operations.clone();
    for name in READS.iter().chain(&HOLD_THE_PROCESS).chain(&TESTED_ON_THEIR_OWN) {
        assert!(known.insert(name.to_string()), "{name} is listed twice");
    }

    let unknown: Vec<&String> = in_source.difference(&known).collect();
    assert!(
        unknown.is_empty(),
        "the gate has public methods no test accounts for: {unknown:?}. One that changes the disk \
         becomes an `Operation`; one that does not is added to `READS`"
    );
    let gone: Vec<&String> = known.difference(&in_source).collect();
    assert!(gone.is_empty(), "listed here but not a public method of the gate: {gone:?}");

    // And every kind of change the gate can name when it refuses is one an operation makes.
    let kinds: Vec<Mutation> = Operation::ALL.iter().map(|op| op.kind()).collect();
    for kind in Mutation::ALL {
        assert!(kinds.contains(&kind), "no operation is refused as {kind:?}");
    }
}

/// What is remembered about `file.mkv` before an operation, for effects that only show against it.
#[derive(Debug, Clone, Copy)]
struct Before {
    /// User and group that own the file.
    owner: (u32, u32),
    /// When the file's status last changed: seconds and nanoseconds.
    status_changed: (i64, i64),
}

impl Before {
    #[cfg(unix)]
    fn of(base: &Path) -> Self {
        use std::os::unix::fs::MetadataExt;
        let meta = std::fs::metadata(base.join("file.mkv")).unwrap();
        Self { owner: (meta.uid(), meta.gid()), status_changed: (meta.ctime(), meta.ctime_nsec()) }
    }

    #[cfg(not(unix))]
    fn of(_base: &Path) -> Self {
        Self { owner: (0, 0), status_changed: (0, 0) }
    }
}

/// The moment `set_modified` is asked to record.
fn moment() -> SystemTime {
    SystemTime::UNIX_EPOCH + Duration::from_secs(86_400)
}

/// What `set_permissions` is asked for: something other than what a new file has.
fn permissions() -> std::fs::Permissions {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::Permissions::from_mode(0o640)
    }
    #[cfg(not(unix))]
    {
        let mut permissions = std::fs::metadata(std::env::temp_dir()).unwrap().permissions();
        permissions.set_readonly(true);
        permissions
    }
}

/// Puts in place what one operation needs beyond what every place is furnished with.
fn prepare(op: Operation, base: &Path) {
    if op == Operation::RemoveDir {
        std::fs::create_dir(base.join("empty")).unwrap();
    }
}

/// Carries out one operation against the furnished place `base`.
async fn perform(fs: &Fs, op: Operation, base: &Path, before: &Before) -> mediarr_fs::Result<()> {
    use tokio::io::AsyncWriteExt;
    let file = base.join("file.mkv");
    match op {
        Operation::Write => fs.write(&file, b"changed").await,
        Operation::WriteAtomic => fs.write_atomic(&file, b"replaced").await,
        Operation::Append => fs.append(&file, b"+more").await,
        Operation::Create => {
            // On a file that has contents, so that emptying it shows.
            let mut out = fs.create(&file).await?;
            out.write_all(b"new").await.unwrap();
            out.flush().await.unwrap();
            Ok(())
        }
        Operation::CreateNew => {
            let mut out = fs.create_new(&base.join("created.bin")).await?;
            out.write_all(b"new").await.unwrap();
            out.flush().await.unwrap();
            Ok(())
        }
        Operation::OpenAppend => {
            let mut out = fs.open_append(&file).await?;
            out.write_all(b"+log").await.unwrap();
            out.flush().await.unwrap();
            Ok(())
        }
        Operation::CreateDir => fs.create_dir(&base.join("made")).await,
        Operation::CreateDirAll => fs.create_dir_all(&base.join("new/nested")).await,
        Operation::RemoveFile => fs.remove_file(&file).await,
        Operation::RemoveDir => fs.remove_dir(&base.join("empty")).await,
        Operation::RemoveDirAll => fs.remove_dir_all(&base.join("dir")).await,
        Operation::Rename => fs.rename(&file, &base.join("renamed.mkv")).await,
        Operation::Copy => fs.copy(&file, &base.join("copy.mkv")).await.map(|copied| assert_eq!(copied, 8)),
        Operation::HardLink => fs.hard_link(&file, &base.join("hardlink.mkv")).await,
        Operation::Symlink => fs.symlink(&file, &base.join("symlink.mkv")).await,
        Operation::SetPermissions => fs.set_permissions(&file, permissions()).await,
        Operation::SetMode => fs.set_mode(&file, 0o600).await,
        Operation::SetModified => fs.set_modified(&file, moment()).await,
        // To the owner it has: the one change of owner every user may make. It shows in the
        // time the file's status last changed.
        Operation::Chown => fs.chown(&file, Some(before.owner.0), Some(before.owner.1)).await,
    }
}

/// Names in `dir` that look like the temporary file of an atomic write.
fn temporary_files(dir: &Path) -> Vec<String> {
    std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains(".tmp-"))
        .collect()
}

/// Panics unless the disk at `base` shows what the operation does.
fn check_effect(op: Operation, base: &Path, before: &Before) {
    let file = base.join("file.mkv");
    let text = |path: &Path| match std::fs::read(path) {
        Ok(bytes) => String::from_utf8(bytes).unwrap(),
        Err(e) => panic!("{op:?}: {} cannot be read: {e}", path.display()),
    };
    let gone = |path: &Path| matches!(std::fs::symlink_metadata(path), Err(e) if e.kind() == std::io::ErrorKind::NotFound);
    match op {
        Operation::Write => assert_eq!(text(&file), "changed", "{op:?}"),
        Operation::WriteAtomic => {
            assert_eq!(text(&file), "replaced", "{op:?}");
            assert_eq!(temporary_files(base), Vec::<String>::new(), "{op:?} left a temporary file");
        }
        Operation::Append => assert_eq!(text(&file), "original+more", "{op:?}"),
        Operation::Create => assert_eq!(text(&file), "new", "{op:?} did not empty the file first"),
        Operation::CreateNew => assert_eq!(text(&base.join("created.bin")), "new", "{op:?}"),
        Operation::OpenAppend => assert_eq!(text(&file), "original+log", "{op:?}"),
        Operation::CreateDir => assert!(base.join("made").is_dir(), "{op:?}"),
        Operation::CreateDirAll => assert!(base.join("new/nested").is_dir(), "{op:?}"),
        Operation::RemoveFile => assert!(gone(&file), "{op:?}"),
        Operation::RemoveDir => assert!(gone(&base.join("empty")), "{op:?}"),
        Operation::RemoveDirAll => assert!(gone(&base.join("dir")), "{op:?}"),
        Operation::Rename => {
            assert!(gone(&file), "{op:?} left the old name");
            assert_eq!(text(&base.join("renamed.mkv")), "original", "{op:?}");
        }
        Operation::Copy => {
            assert_eq!(text(&base.join("copy.mkv")), "original", "{op:?}");
            assert_eq!(text(&file), "original", "{op:?} changed what it copied");
        }
        Operation::HardLink => {
            assert_eq!(text(&base.join("hardlink.mkv")), "original", "{op:?}");
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let (first, second) = (
                    std::fs::metadata(&file).unwrap(),
                    std::fs::metadata(base.join("hardlink.mkv")).unwrap(),
                );
                assert_eq!((first.dev(), first.ino()), (second.dev(), second.ino()), "{op:?}: not one file");
                assert_eq!(first.nlink(), 2, "{op:?}");
            }
        }
        Operation::Symlink => {
            let link = base.join("symlink.mkv");
            assert!(std::fs::symlink_metadata(&link).unwrap().file_type().is_symlink(), "{op:?}");
            assert_eq!(text(&link), "original", "{op:?}: the link does not lead to the file");
        }
        Operation::SetPermissions => {
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o640, "{op:?}");
            }
            #[cfg(not(unix))]
            assert!(std::fs::metadata(&file).unwrap().permissions().readonly(), "{op:?}");
        }
        Operation::SetMode => {
            // Without Unix permission bits the call is a success that changes nothing.
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600, "{op:?}");
            }
        }
        Operation::SetModified => {
            assert_eq!(std::fs::metadata(&file).unwrap().modified().unwrap(), moment(), "{op:?}");
        }
        Operation::Chown => {
            // Without Unix ownership the call is a success that changes nothing.
            #[cfg(unix)]
            {
                use std::os::unix::fs::MetadataExt;
                let after = std::fs::metadata(&file).unwrap();
                assert_eq!((after.uid(), after.gid()), before.owner, "{op:?}");
                assert!(
                    (after.ctime(), after.ctime_nsec()) > before.status_changed,
                    "{op:?}: the file's status did not change, so no change of owner was made"
                );
            }
            #[cfg(not(unix))]
            let _ = before;
        }
    }
}

/// Lets the clock move on, so that a change of a file's status shows against the one before it.
async fn let_time_pass() {
    tokio::time::sleep(Duration::from_millis(50)).await;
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
    for op in Operation::ALL {
        let w = world();
        prepare(op, &w.library);
        let fs = gate(&w, true);
        let before = snapshot(&w.library);
        let outcome = perform(&fs, op, &w.library, &Before::of(&w.library)).await;
        match outcome {
            Err(FsError::SafeMode { op: refused, path }) => {
                assert_eq!(refused, op.kind(), "{op:?} was refused as another kind of change");
                assert!(path.starts_with(&w.library), "{op:?}: the refusal names {}", path.display());
            }
            other => panic!("{op:?} must be refused by safe mode, and this happened: {other:?}"),
        }
        assert_eq!(before, snapshot(&w.library), "{op:?} changed the library despite safe mode");
        assert_eq!(fs.refused_count(), 1, "{op:?} must be counted as refused once");
    }
}

/// The table: every operation, carried out inside the data directory in safe mode, with what
/// it must leave on the disk.
#[tokio::test]
async fn safe_mode_still_allows_every_mutation_inside_app_data() {
    for op in Operation::ALL {
        let w = world();
        prepare(op, &w.app_data);
        let fs = gate(&w, true);
        let library = snapshot(&w.library);
        let before = Before::of(&w.app_data);
        let_time_pass().await;
        perform(&fs, op, &w.app_data, &before)
            .await
            .unwrap_or_else(|e| panic!("{op:?} inside the data directory: {e}"));
        check_effect(op, &w.app_data, &before);
        assert_eq!(fs.refused_count(), 0, "{op:?}");
        assert_eq!(library, snapshot(&w.library), "{op:?} inside the data directory changed the library");
    }

    // What the table cannot say with one call per operation.
    let w = world();
    let fs = gate(&w, true);
    let file = w.app_data.join("file.mkv");
    // A link made in safe mode is written relative to where it lives.
    fs.symlink(&file, &w.app_data.join("dir/up.mkv")).await.unwrap();
    assert_eq!(std::fs::read_link(w.app_data.join("dir/up.mkv")).unwrap(), PathBuf::from("../file.mkv"));
    // Creating a new file does not take over one that is there.
    let taken = fs.create_new(&file).await.unwrap_err();
    assert_eq!(taken.io_kind(), Some(std::io::ErrorKind::AlreadyExists), "{taken}");
    assert_eq!(std::fs::read(&file).unwrap(), b"original");
    // Removing a directory is not removing what is in it.
    let full = fs.remove_dir(&w.app_data.join("dir")).await.unwrap_err();
    assert!(!full.is_safe_mode() && full.io_kind().is_some(), "{full}");
    assert_eq!(std::fs::read(w.app_data.join("dir/inner.srt")).unwrap(), b"inner");
    // The owner asked for is the owner the operating system is asked for: giving the file to
    // somebody else is the system's to allow, and it does that for the superuser alone.
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        let me = std::fs::metadata(&file).unwrap().uid();
        let somebody_else = if me == 0 { 1 } else { 0 };
        let outcome = fs.chown(&file, Some(somebody_else), None).await;
        if me == 0 {
            outcome.unwrap();
            assert_eq!(std::fs::metadata(&file).unwrap().uid(), somebody_else);
        } else {
            let denied = outcome.unwrap_err();
            assert_eq!(denied.io_kind(), Some(std::io::ErrorKind::PermissionDenied), "{denied}");
            assert_eq!(std::fs::metadata(&file).unwrap().uid(), me);
        }
    }
    assert_eq!(fs.refused_count(), 0);
}

#[tokio::test]
async fn without_safe_mode_mutations_outside_app_data_succeed() {
    for op in Operation::ALL {
        let w = world();
        prepare(op, &w.library);
        let fs = gate(&w, false);
        let before = Before::of(&w.library);
        let_time_pass().await;
        perform(&fs, op, &w.library, &before)
            .await
            .unwrap_or_else(|e| panic!("{op:?} outside the data directory: {e}"));
        check_effect(op, &w.library, &before);
    }
}

/// The answer to removing a link recursively, in or out of safe mode: an error that says a
/// link is not removed that way. Not a safe mode refusal, and nothing is removed.
#[track_caller]
fn is_refused_as_a_link(outcome: mediarr_fs::Result<()>) {
    match outcome {
        Err(FsError::Io { source, .. }) => {
            assert!(source.to_string().contains("is a symbolic link"), "failed for another reason: {source}");
        }
        other => panic!("removing a link recursively must fail and say why: {other:?}"),
    }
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
    is_refused_as_a_link(fs.remove_dir_all(&w.app_data.join("escape")).await);
    assert!(std::fs::symlink_metadata(w.app_data.join("escape")).unwrap().file_type().is_symlink());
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
    assert_eq!(temporary_files(&w.library), Vec::<String>::new(), "a refused write left a temporary file");

    // In safe mode, inside the data directory: the file is replaced and nothing is left beside it.
    safe.write_atomic(&w.app_data.join("file.mkv"), b"changed").await.unwrap();
    assert_eq!(std::fs::read(w.app_data.join("file.mkv")).unwrap(), b"changed");
    safe.write_atomic(&w.app_data.join("dir/new.json"), b"{}").await.unwrap();
    assert_eq!(std::fs::read(w.app_data.join("dir/new.json")).unwrap(), b"{}");
    assert_eq!(temporary_files(&w.app_data), Vec::<String>::new());
    assert_eq!(temporary_files(&w.app_data.join("dir")), Vec::<String>::new());
    // A write that fails at the last step (a directory that is not empty cannot be replaced by
    // a file) takes its temporary file away again.
    let failed = safe.write_atomic(&w.app_data.join("dir"), b"x").await.unwrap_err();
    assert!(!failed.is_safe_mode() && failed.io_kind().is_some(), "{failed}");
    assert!(w.app_data.join("dir").is_dir());
    assert_eq!(temporary_files(&w.app_data), Vec::<String>::new(), "a failed write left a temporary file");

    // The same without safe mode.
    let open = gate(&w, false);
    open.write_atomic(&w.library.join("file.mkv"), b"changed").await.unwrap();
    assert_eq!(std::fs::read(w.library.join("file.mkv")).unwrap(), b"changed");
    assert_eq!(temporary_files(&w.library), Vec::<String>::new());
    let failed = open.write_atomic(&w.library.join("dir"), b"x").await.unwrap_err();
    assert!(failed.io_kind().is_some(), "{failed}");
    assert_eq!(temporary_files(&w.library), Vec::<String>::new(), "a failed write left a temporary file");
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

/// The gate that only reads has no place of its own: it refuses every change everywhere, the
/// data directory of another gate included, and reads like any other.
#[tokio::test]
async fn a_gate_that_only_reads_refuses_every_change_everywhere() {
    for op in Operation::ALL {
        let w = world();
        let fs = Fs::read_only();
        assert!(fs.safe_mode());
        for base in [&w.library, &w.app_data] {
            let before = snapshot(base);
            let err = perform(&fs, op, base, &Before::of(base))
                .await
                .expect_err(&format!("{op:?} must be refused"));
            assert!(matches!(err, FsError::SafeMode { .. }), "{op:?} failed for the wrong reason: {err}");
            assert_eq!(before, snapshot(base), "{op:?} changed {}", base.display());
        }
        assert_eq!(fs.refused_count(), 2, "{op:?} must be counted as refused");
        assert!(!fs.is_app_data(&w.app_data));
        assert_eq!(fs.read(&w.library.join("file.mkv")).await.unwrap(), b"original");
    }

    // The calls that make the same kinds of change by other means.
    let w = world();
    let fs = Fs::read_only();
    let mut refused = 0;
    for base in [&w.library, &w.app_data] {
        let before = snapshot(base);
        let file = base.join("file.mkv");
        let results = [
            ("write_atomic", fs.write_atomic(&file, b"changed").await),
            ("create_new", fs.create_new(&base.join("new.bin")).await.map(drop)),
            ("open_append", fs.open_append(&file).await.map(drop)),
            ("create_dir", fs.create_dir(&base.join("made")).await),
            ("database_file", fs.database_file(&file).map(drop)),
            ("lock_exclusive", fs.lock_exclusive(&base.join("app.lock")).await.map(drop)),
        ];
        for (name, result) in results {
            assert!(
                matches!(result, Err(FsError::SafeMode { .. })),
                "{name} in {}: {result:?}",
                base.display()
            );
            refused += 1;
        }
        assert_eq!(before, snapshot(base), "something changed {}", base.display());
    }
    assert_eq!((refused, fs.refused_count()), (12, 12));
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
    is_refused_as_a_link(fs.remove_dir_all(&dir_link).await);
    is_refused_as_a_link(gate(&w, false).remove_dir_all(&dir_link).await);
    assert!(std::fs::symlink_metadata(&dir_link).unwrap().file_type().is_symlink());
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

/// The same path can name a link or what the link leads to, depending on a trailing separator.
/// Whichever the operating system would pick, the library must not change.
#[cfg(unix)]
#[tokio::test]
async fn a_trailing_separator_does_not_reach_through_a_link() {
    for spelling in ["escape/", "escape/.", "escape//", "escape/./"] {
        let w = world();
        std::os::unix::fs::symlink(&w.library, w.app_data.join("escape")).unwrap();
        let before = snapshot(&w.library);
        let path = PathBuf::from(format!("{}/{spelling}", w.app_data.display()));

        let fs = gate(&w, true);
        assert!(fs.remove_dir_all(&path).await.unwrap_err().is_safe_mode(), "{spelling}");
        assert!(fs.remove_dir(&path).await.unwrap_err().is_safe_mode(), "{spelling}");
        assert!(fs.remove_file(&path).await.unwrap_err().is_safe_mode(), "{spelling}");
        assert!(fs.rename(&path, &w.app_data.join("moved")).await.unwrap_err().is_safe_mode(), "{spelling}");
        assert!(fs.rename(&w.app_data.join("dir"), &path).await.unwrap_err().is_safe_mode(), "{spelling}");
        assert!(fs.create_dir(&path).await.unwrap_err().is_safe_mode(), "{spelling}");
        assert!(fs.write_atomic(&path, b"x").await.unwrap_err().is_safe_mode(), "{spelling}");
        assert_eq!(before, snapshot(&w.library), "{spelling} changed the library in safe mode");

        // Without safe mode the library may be written, but a link is still never removed
        // recursively, however it is spelled.
        is_refused_as_a_link(gate(&w, false).remove_dir_all(&path).await);
        assert_eq!(before, snapshot(&w.library), "{spelling} emptied the library through a link");
    }
}

#[cfg(unix)]
#[tokio::test]
async fn a_missing_directory_followed_by_a_parent_step_does_not_skip_link_checks() {
    let w = world();
    std::os::unix::fs::symlink(&w.library, w.app_data.join("escape")).unwrap();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    for sneaky in
        ["nope/../escape/evil", "nope/../escape/dir/season1", "a/b/../../escape/evil", "nope/../escape"]
    {
        let path = w.app_data.join(sneaky);
        assert!(fs.create_dir_all(&path).await.unwrap_err().is_safe_mode(), "{sneaky}");
        assert!(fs.create_dir(&path).await.unwrap_err().is_safe_mode(), "{sneaky}");
        assert!(fs.write(&path.join("x.bin"), b"x").await.unwrap_err().is_safe_mode(), "{sneaky}");
        assert!(fs.create(&path).await.unwrap_err().is_safe_mode(), "{sneaky}");
        assert!(fs.remove_dir_all(&path).await.unwrap_err().is_safe_mode(), "{sneaky}");
    }
    assert_eq!(before, snapshot(&w.library));
    assert!(!w.app_data.join("nope").exists(), "nothing may be created on the way to a refusal");
}

#[cfg(unix)]
#[tokio::test]
async fn safe_mode_only_creates_links_that_lead_inside_app_data() {
    let w = world();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    for target in
        [w.library.clone(), w.library.join("file.mkv"), PathBuf::from("../library"), PathBuf::from("/")]
    {
        let link = w.app_data.join("out");
        assert!(fs.symlink(&target, &link).await.unwrap_err().is_safe_mode(), "{}", target.display());
        let left = std::fs::symlink_metadata(&link).map(|_| ()).map_err(|e| e.kind());
        assert_eq!(left, Err(std::io::ErrorKind::NotFound), "a link was left for {}", target.display());
    }
    // A link to a link that leads outside leads outside.
    std::os::unix::fs::symlink(&w.library, w.app_data.join("old-escape")).unwrap();
    assert!(
        fs.symlink(Path::new("old-escape"), &w.app_data.join("second")).await.unwrap_err().is_safe_mode()
    );
    assert!(
        fs.symlink(Path::new("old-escape/dir"), &w.app_data.join("third")).await.unwrap_err().is_safe_mode()
    );

    // Links that stay inside are created, written relative so that they keep staying inside.
    fs.symlink(&w.app_data.join("dir"), &w.app_data.join("dir/back")).await.unwrap();
    assert_eq!(std::fs::read_link(w.app_data.join("dir/back")).unwrap(), PathBuf::from("."));
    fs.symlink(&w.app_data.join("file.mkv"), &w.app_data.join("dir/up")).await.unwrap();
    assert_eq!(std::fs::read_link(w.app_data.join("dir/up")).unwrap(), PathBuf::from("../file.mkv"));
    fs.symlink(Path::new("inner.srt"), &w.app_data.join("dir/beside")).await.unwrap();
    assert_eq!(std::fs::read(w.app_data.join("dir/beside")).unwrap(), b"inner");
    fs.write(&w.app_data.join("dir/up"), b"through a link").await.unwrap();
    assert_eq!(std::fs::read(w.app_data.join("file.mkv")).unwrap(), b"through a link");

    assert_eq!(before, snapshot(&w.library));
}

/// A file in the data directory can be a second name of a library file. Nothing that would
/// show through the other name is allowed, and neither is taking the name away.
#[cfg(unix)]
#[tokio::test]
async fn files_with_another_name_are_left_alone() {
    let w = world();
    let twin = w.app_data.join("twin.mkv");
    std::fs::hard_link(w.library.join("file.mkv"), &twin).unwrap();
    std::fs::create_dir(w.app_data.join("holder")).unwrap();
    std::fs::hard_link(w.library.join("dir/inner.srt"), w.app_data.join("holder/twin.srt")).unwrap();
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    assert!(fs.write(&twin, b"changed").await.unwrap_err().is_safe_mode());
    assert!(fs.append(&twin, b"more").await.unwrap_err().is_safe_mode());
    assert!(fs.create(&twin).await.unwrap_err().is_safe_mode());
    assert!(fs.open_append(&twin).await.unwrap_err().is_safe_mode());
    assert!(fs.copy(&w.app_data.join("file.mkv"), &twin).await.unwrap_err().is_safe_mode());
    assert!(fs.set_mode(&twin, 0o600).await.unwrap_err().is_safe_mode());
    assert!(fs.set_modified(&twin, SystemTime::UNIX_EPOCH).await.unwrap_err().is_safe_mode());
    assert!(fs.chown(&twin, None, None).await.unwrap_err().is_safe_mode());
    assert!(fs.write_atomic(&twin, b"replaced").await.unwrap_err().is_safe_mode());
    assert!(fs.remove_file(&twin).await.unwrap_err().is_safe_mode());
    assert!(fs.rename(&w.app_data.join("file.mkv"), &twin).await.unwrap_err().is_safe_mode());
    assert!(fs.remove_dir_all(&w.app_data.join("holder")).await.unwrap_err().is_safe_mode());
    // Through a link inside the data directory it is the same file.
    fs.symlink(Path::new("twin.mkv"), &w.app_data.join("to-twin")).await.unwrap();
    assert!(fs.write(&w.app_data.join("to-twin"), b"changed").await.unwrap_err().is_safe_mode());

    assert_eq!(before, snapshot(&w.library));
    assert_eq!(std::fs::read(&twin).unwrap(), b"original");
    // Moving the name around inside the data directory changes nothing about the file.
    fs.rename(&twin, &w.app_data.join("twin-moved.mkv")).await.unwrap();
    assert_eq!(before, snapshot(&w.library));
}

/// Something that keeps swapping a directory for a link to somewhere else, as fast as it can.
///
/// Every turn it moves the directory aside, puts a link in its place, takes the link away and
/// moves the directory back. It counts what it really did: a link that was put in place, a
/// directory that came back. While `in_place` is not held by it, the directory is where its
/// path says.
#[cfg(unix)]
struct Swapper {
    stop: std::sync::Arc<std::sync::atomic::AtomicBool>,
    in_place: std::sync::Arc<std::sync::Mutex<()>>,
    made_in_the_gap: std::sync::Arc<std::sync::atomic::AtomicU64>,
    thread: std::thread::JoinHandle<(u64, u64)>,
}

/// What a swapper did, counted by itself.
#[cfg(unix)]
#[derive(Debug)]
struct Swaps {
    /// Times the directory was moved aside.
    turns: u64,
    /// Times the link was put where the directory had been.
    placed: u64,
    /// Times the directory was moved back.
    restored: u64,
    /// Times a directory was found where the link belonged: the gate made it, by its true
    /// path, in the moment when nothing was there. The swapper removes it again.
    made_in_the_gap: u64,
}

#[cfg(unix)]
impl Swapper {
    fn start(spot: &Path, leads_to: &Path) -> Self {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

        let stop = Arc::new(AtomicBool::new(false));
        let in_place = Arc::new(std::sync::Mutex::new(()));
        let made_in_the_gap = Arc::new(AtomicU64::new(0));
        let aside = {
            let mut name = spot.file_name().unwrap().to_owned();
            name.push("-aside");
            spot.with_file_name(name)
        };
        let thread = {
            let (stop, in_place, made) = (stop.clone(), in_place.clone(), made_in_the_gap.clone());
            let (spot, leads_to) = (spot.to_path_buf(), leads_to.to_path_buf());
            std::thread::spawn(move || {
                let (mut placed, mut restored) = (0u64, 0u64);
                while !stop.load(Ordering::Relaxed) {
                    {
                        let _away = in_place.lock().unwrap();
                        std::fs::rename(&spot, &aside).expect("the directory is in place between turns");
                        if std::os::unix::fs::symlink(&leads_to, &spot).is_ok() {
                            placed += 1;
                            std::thread::yield_now();
                        }
                        let mut tries = 0u32;
                        loop {
                            match std::fs::symlink_metadata(&spot) {
                                Ok(meta) if meta.file_type().is_symlink() => {
                                    std::fs::remove_file(&spot).expect("the link is this thread's to remove");
                                }
                                Ok(_) => {
                                    made.fetch_add(1, Ordering::SeqCst);
                                    let _ = std::fs::remove_dir_all(&spot);
                                }
                                Err(_) => {}
                            }
                            if std::fs::rename(&aside, &spot).is_ok() {
                                restored += 1;
                                break;
                            }
                            tries += 1;
                            assert!(tries < 100_000, "the directory could not be moved back");
                        }
                    }
                    std::thread::yield_now();
                }
                (placed, restored)
            })
        };
        Self { stop, in_place, made_in_the_gap, thread }
    }

    /// Holds the swapper still, with the directory where its path says.
    fn still(&self) -> std::sync::MutexGuard<'_, ()> {
        self.in_place.lock().unwrap()
    }

    fn made_in_the_gap(&self) -> u64 {
        self.made_in_the_gap.load(std::sync::atomic::Ordering::SeqCst)
    }

    fn finish(self) -> Swaps {
        self.stop.store(true, std::sync::atomic::Ordering::Relaxed);
        let (placed, restored) = self.thread.join().expect("the swapper failed");
        let made_in_the_gap = self.made_in_the_gap.load(std::sync::atomic::Ordering::SeqCst);
        Swaps { turns: restored, placed, restored, made_in_the_gap }
    }
}

/// What became of one operation over the many times it was raced against a swapper.
#[cfg(unix)]
#[derive(Debug, Default, Clone, Copy)]
struct Tally {
    /// It succeeded, and what it does was found in the true directory.
    went_through: u32,
    /// The gate found the link in place when it decided, and refused.
    refused_at_the_link: u32,
    /// The gate decided while the directory was in place and was overtaken: the step that
    /// would have followed the link out of the data directory failed.
    stopped_at_the_link: u32,
    /// It failed for want of the directory, in the moment when nothing was at its path.
    nothing_there: u32,
    /// It succeeded in that moment, by making the directory at its true path.
    made_in_the_gap: u32,
}

/// Takes everything out of `dir`, which stays.
#[cfg(unix)]
fn empty(dir: &Path) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if std::fs::symlink_metadata(&path).unwrap().is_dir() {
            std::fs::remove_dir_all(&path).unwrap();
        } else {
            std::fs::remove_file(&path).unwrap();
        }
    }
}

/// Races every operation of the gate, aimed below `spot`, against a swapper that keeps putting
/// a link to `leads_to` where `spot` is.
///
/// Before each operation `spot` is furnished anew, with the swapper held still; after each
/// success the disk is checked for what the operation does, again with the swapper held still.
/// It goes on until every operation has both gone through and been refused at the link, so
/// that neither state of the race is one this test merely hoped for.
/// One race at a time: each needs the machine's attention to reach both outcomes of its race
/// before its deadline, and races run side by side take it from one another.
#[cfg(unix)]
static ONE_RACE_AT_A_TIME: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

#[cfg(unix)]
async fn race_every_operation(fs: &Fs, spot: &Path, leads_to: &Path) -> (BTreeMap<Operation, Tally>, Swaps) {
    const ROUNDS: u32 = 40;
    let _turn = ONE_RACE_AT_A_TIME.lock().await;
    let swapper = Swapper::start(spot, leads_to);
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    let mut tallies: BTreeMap<Operation, Tally> = BTreeMap::new();
    let mut rounds = 0u32;
    loop {
        for op in Operation::ALL {
            let (before, made_before) = {
                let _still = swapper.still();
                assert!(std::fs::symlink_metadata(spot).unwrap().is_dir(), "the swapper left a link behind");
                empty(spot);
                furnish(spot);
                prepare(op, spot);
                (Before::of(spot), swapper.made_in_the_gap())
            };
            if op == Operation::Chown {
                let_time_pass().await;
            }
            let outcome = perform(fs, op, spot, &before).await;

            let _still = swapper.still();
            let tally = tallies.entry(op).or_default();
            match outcome {
                Ok(()) if op == Operation::CreateDirAll && swapper.made_in_the_gap() > made_before => {
                    // The directories were made below a `spot` the gate made at its true path
                    // while nothing was there, or below the true one; either is inside.
                    tally.made_in_the_gap += 1;
                }
                Ok(()) => {
                    check_effect(op, spot, &before);
                    tally.went_through += 1;
                }
                Err(FsError::SafeMode { op: refused, .. }) => {
                    assert_eq!(refused, op.kind(), "{op:?} was refused as another kind of change");
                    tally.refused_at_the_link += 1;
                }
                Err(FsError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
                    tally.nothing_there += 1;
                }
                Err(FsError::Io { .. }) => tally.stopped_at_the_link += 1,
            }
        }
        rounds += 1;
        let both_seen = tallies.values().all(|t| t.went_through > 0 && t.refused_at_the_link > 0);
        if rounds >= ROUNDS && both_seen {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "after {rounds} rounds not every operation had both gone through and been refused at the \
             link; the race was not exercised: {tallies:#?}"
        );
    }
    let swaps = swapper.finish();
    assert_eq!(tallies.len(), Operation::ALL.len());
    assert!(swaps.placed >= u64::from(rounds), "the link was put in place only {} times", swaps.placed);
    assert_eq!(swaps.restored, swaps.turns);
    (tallies, swaps)
}

/// Something else swaps a directory in the data directory for a link to the library while the
/// gate is changing things below it. The decision can be overtaken; the change must still not
/// land in the library, whichever of the gate's operations it is.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_link_swapped_in_during_a_write_does_not_carry_it_outside() {
    let w = world();
    let spot = w.app_data.join("d");
    std::fs::create_dir(&spot).unwrap();
    // Everything an operation names below `spot` is also there in the library, so that an
    // operation that followed the link would change something.
    prepare(Operation::RemoveDir, &w.library);
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    let (tallies, swaps) = race_every_operation(&fs, &spot, &w.library).await;

    assert_eq!(before, snapshot(&w.library), "a change escaped into the library: {tallies:#?}");
    // The gate was overtaken as well: it decided with the directory in place and then met the
    // link, and the handle on the data directory did not follow it out.
    let overtaken: u32 = tallies.values().map(|t| t.stopped_at_the_link).sum();
    assert!(overtaken > 0, "no operation was ever overtaken by the swap: {tallies:#?} {swaps:?}");
}

#[tokio::test]
async fn a_data_directory_that_is_a_filesystem_root_makes_safe_mode_refuse_everything() {
    let w = world();
    prepare(Operation::RemoveDir, &w.library);
    let fs = Fs::new(FsConfig { safe_mode: true, app_data: PathBuf::from("/") });
    let before = snapshot(&w.library);
    assert!(!fs.is_app_data(&w.library.join("file.mkv")));
    for op in Operation::ALL {
        match perform(&fs, op, &w.library, &Before::of(&w.library)).await {
            Err(FsError::SafeMode { op: refused, .. }) => assert_eq!(refused, op.kind(), "{op:?}"),
            other => panic!("{op:?} must be refused by safe mode, and this happened: {other:?}"),
        }
    }
    assert_eq!(before, snapshot(&w.library));
}

/// The names in `dir`, sorted.
fn names_in(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn safe_mode_creates_its_own_data_directory_and_nothing_beside_it() {
    let tmp = tempfile::tempdir_in(std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap()).unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let app_data = root.join("not/yet/there");
    let fs = Fs::new(FsConfig { safe_mode: true, app_data: app_data.clone() });
    assert!(fs.write(&root.join("beside.txt"), b"x").await.unwrap_err().is_safe_mode());

    // The directory that is to hold the data directory is not there. It lies outside the data
    // directory, so it is not made, and neither is anything else.
    for asked in [app_data.clone(), app_data.join("logs")] {
        match fs.create_dir_all(&asked).await {
            Err(FsError::SafeMode { op, path }) => {
                assert_eq!(op, Mutation::CreateDir);
                assert_eq!(path, asked);
            }
            other => panic!("creating {} must be refused: {other:?}", asked.display()),
        }
    }
    let missing = fs.write(&app_data.join("a.txt"), b"hello").await.unwrap_err();
    assert_eq!(missing.io_kind(), Some(std::io::ErrorKind::NotFound), "{missing}");
    assert_eq!(names_in(&root), Vec::<String>::new(), "something was created outside the data directory");
    assert_eq!(fs.refused_count(), 3);

    // With one of the two missing directories in place it is still refused.
    std::fs::create_dir(root.join("not")).unwrap();
    assert!(fs.create_dir_all(&app_data).await.unwrap_err().is_safe_mode());
    assert_eq!(names_in(&root.join("not")), Vec::<String>::new());

    // With the directory that holds it in place, the data directory is made: that and nothing else.
    std::fs::create_dir(root.join("not/yet")).unwrap();
    fs.create_dir_all(&app_data.join("logs")).await.unwrap();
    fs.write(&app_data.join("logs/a.txt"), b"hello").await.unwrap();
    assert_eq!(std::fs::read(app_data.join("logs/a.txt")).unwrap(), b"hello");
    assert_eq!(names_in(&root), ["not"]);
    assert_eq!(names_in(&root.join("not")), ["yet"]);
    assert_eq!(names_in(&root.join("not/yet")), ["there"]);
    assert_eq!(names_in(&app_data), ["logs"]);

    // The data directory's own entry lives outside the data directory.
    assert!(fs.remove_dir_all(&app_data).await.unwrap_err().is_safe_mode());
    assert!(fs.rename(&app_data, &root.join("elsewhere")).await.unwrap_err().is_safe_mode());
    assert!(app_data.is_dir());
    assert_eq!(names_in(&root), ["not"]);
}

/// Free space is reported with something that tells filesystems apart, because the byte counts
/// themselves change from one moment to the next.
#[tokio::test]
async fn free_space_says_which_filesystem_it_is_about() {
    let w = world();
    let fs = gate(&w, true);
    let here = fs.disk_space(&w.app_data).await.unwrap();
    let beside = fs.disk_space(&w.library.join("dir")).await.unwrap();
    assert!(here.total >= here.free && here.total > 0);
    assert_eq!(here.volume, beside.volume, "two folders in one directory are on one filesystem");
    // The filesystem that holds device nodes is never the one that holds a temporary directory.
    #[cfg(unix)]
    assert_ne!(here.volume, fs.disk_space(Path::new("/dev")).await.unwrap().volume);
    assert!(fs.disk_space(&w.library.join("missing")).await.is_err());
}

/// Something else swaps the data directory itself for a link to the library. The gate took its
/// hold on the data directory when it was made; where the path leads afterwards cannot move it.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn swapping_the_data_directory_for_a_link_does_not_move_the_gate() {
    let w = world();
    prepare(Operation::RemoveDir, &w.library);
    let fs = gate(&w, true);
    let before = snapshot(&w.library);

    let (tallies, swaps) = race_every_operation(&fs, &w.app_data, &w.library).await;

    assert_eq!(before, snapshot(&w.library), "a change escaped into the library: {tallies:#?}");
    // The gate holds the directory and not its path: what it lets through goes through,
    // wherever the directory has been moved to in the meantime.
    for (op, tally) in &tallies {
        // The one thing still done by path is reading the file a copy is made from: reading
        // changes nothing. In the moment when nothing is at the path there is nothing to copy.
        let nothing_there = if *op == Operation::Copy { 0 } else { tally.nothing_there };
        assert_eq!(
            (tally.stopped_at_the_link, nothing_there, tally.made_in_the_gap),
            (0, 0, 0),
            "{op:?} depended on where the path of the data directory led: {tally:?}"
        );
    }
    assert_eq!(swaps.made_in_the_gap, 0, "the gate made a directory where its data directory had been");
}

/// The same with a directory above the data directory, and with a data directory that does not
/// exist yet: creating it must not create anything where a swapped-in link leads, and must not
/// create the directory above it either.
#[cfg(unix)]
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn swapping_a_parent_of_the_data_directory_does_not_carry_its_creation_elsewhere() {
    let tmp = tempfile::tempdir_in(std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap()).unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (parent, elsewhere) = (root.join("parent"), root.join("library"));
    std::fs::create_dir(&parent).unwrap();
    std::fs::create_dir(&elsewhere).unwrap();
    std::fs::write(elsewhere.join("film.mkv"), b"original").unwrap();
    let app_data = parent.join("data");
    let before = snapshot(&elsewhere);

    let _turn = ONE_RACE_AT_A_TIME.lock().await;
    let swapper = Swapper::start(&parent, &elsewhere);
    let deadline = std::time::Instant::now() + Duration::from_secs(120);
    // Creations of a data directory that was not there: made, and not made.
    let (mut created, mut not_created) = (0u32, 0u32);
    // Writes into a data directory that was there: done, and refused at the link.
    let (mut written, mut not_written) = (0u32, 0u32);
    let mut turn = 0u32;
    loop {
        // A new gate each time: each has to find, and maybe create, the data directory anew.
        // A gate takes the place its path leads to when it is made as its data directory, so
        // gates are made while the path is true.
        let (fs, was_there) = {
            let _true_path = swapper.still();
            if turn % 3 != 1 {
                // Start over without a data directory.
                let _ = std::fs::remove_dir_all(&app_data);
            }
            (Fs::new(FsConfig { safe_mode: true, app_data: app_data.clone() }), app_data.is_dir())
        };
        assert_eq!(fs.app_data(), app_data);
        let outcome = match turn % 3 {
            0 => fs.create_dir_all(&app_data).await,
            1 => fs.write(&app_data.join("film.mkv"), b"CHANGED").await,
            _ => fs.create_dir_all(&app_data.join("logs")).await,
        };
        {
            let _true_path = swapper.still();
            match (turn % 3, outcome) {
                (0, Ok(())) => {
                    assert!(app_data.is_dir(), "the data directory was reported made and is not there");
                    created += 1;
                }
                (1, Ok(())) => {
                    assert_eq!(std::fs::read(app_data.join("film.mkv")).unwrap(), b"CHANGED");
                    written += 1;
                }
                (_, Ok(())) => {
                    assert!(app_data.join("logs").is_dir(), "a directory was reported made and is not there");
                    created += 1;
                }
                (1, Err(e)) if was_there => {
                    assert!(e.is_safe_mode(), "a gate that holds its data directory failed to write: {e}");
                    not_written += 1;
                }
                (1, Err(e)) => {
                    // Writing a file does not make the data directory.
                    assert!(!app_data.exists(), "{e}");
                }
                (_, Err(_)) => {
                    assert!(!app_data.join("logs").exists());
                    not_created += 1;
                }
            }
        }
        turn += 1;
        if turn >= 1500 && created > 0 && not_created > 0 && written > 0 && not_written > 0 {
            break;
        }
        assert!(
            std::time::Instant::now() < deadline,
            "after {turn} turns: created {created}, not created {not_created}, written {written}, not \
             written {not_written}; the race was not exercised"
        );
    }
    let swaps = swapper.finish();

    assert!(swaps.placed > 50, "the link was put in place only {} times", swaps.placed);
    assert_eq!(swaps.restored, swaps.turns);
    assert_eq!(swaps.made_in_the_gap, 0, "the gate made the directory above its data directory");
    assert_eq!(before, snapshot(&elsewhere), "something was created or changed where the link led");
    assert_eq!(names_in(&root), ["library", "parent"]);
}

/// The mark that keeps a data directory in safe mode is not the application's to take away.
#[tokio::test]
async fn the_safe_mode_mark_decides_and_cannot_be_changed_through_the_gate() {
    let w = world();
    let marker = w.app_data.join(mediarr_fs::SAFE_MODE_MARKER);
    std::fs::write(&marker, b"").unwrap();
    let outside = w.library.join("file.mkv");

    // Whoever builds the gate and whatever they ask for, a marked directory is in safe mode.
    let fs = gate(&w, false);
    assert!(fs.safe_mode());
    assert!(fs.write(&outside, b"changed").await.unwrap_err().is_safe_mode());

    let other = w.app_data.join("other");
    let spellings = [marker.clone(), w.app_data.join("dir/../safe-mode"), w.app_data.join("./safe-mode")];
    for path in &spellings {
        assert!(fs.remove_file(path).await.unwrap_err().is_safe_mode(), "{}", path.display());
        assert!(fs.rename(path, &other).await.unwrap_err().is_safe_mode(), "{}", path.display());
        assert!(fs.rename(&w.app_data.join("file.mkv"), path).await.unwrap_err().is_safe_mode());
        assert!(fs.write(path, b"x").await.unwrap_err().is_safe_mode());
        assert!(fs.write_atomic(path, b"x").await.unwrap_err().is_safe_mode());
        assert!(fs.append(path, b"x").await.unwrap_err().is_safe_mode());
        assert!(fs.create(path).await.unwrap_err().is_safe_mode());
        assert!(fs.copy(&w.app_data.join("file.mkv"), path).await.unwrap_err().is_safe_mode());
        assert!(fs.hard_link(path, &other).await.unwrap_err().is_safe_mode());
        assert!(fs.set_mode(path, 0o000).await.unwrap_err().is_safe_mode());
        assert!(fs.remove_dir_all(path).await.unwrap_err().is_safe_mode(), "{}", path.display());
    }
    // Nor through a link to it.
    fs.symlink(Path::new("safe-mode"), &w.app_data.join("to-marker")).await.unwrap();
    assert!(fs.write(&w.app_data.join("to-marker"), b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.append(&w.app_data.join("to-marker"), b"x").await.unwrap_err().is_safe_mode());
    assert!(fs.set_mode(&w.app_data.join("to-marker"), 0o000).await.unwrap_err().is_safe_mode());
    assert_eq!(std::fs::read(&marker).unwrap(), b"");
    assert!(std::fs::symlink_metadata(&marker).unwrap().is_file());
    assert!(!other.exists());
    assert!(Fs::new(FsConfig { safe_mode: false, app_data: w.app_data.clone() }).safe_mode());

    // A mark that cannot be read as a plain "not there" still counts: a dangling link, say.
    let w2 = world();
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("/nonexistent/target", w2.app_data.join(mediarr_fs::SAFE_MODE_MARKER))
            .unwrap();
        assert!(gate(&w2, false).safe_mode());
    }
    // And a directory without one is not in safe mode unless asked.
    let w3 = world();
    assert!(!gate(&w3, false).safe_mode());
    assert!(gate(&w3, true).safe_mode());
}

#[cfg(unix)]
#[tokio::test]
async fn a_file_with_another_name_gets_no_further_names_and_leftovers_are_not_removed() {
    let w = world();
    let twin = w.app_data.join("twin.mkv");
    std::fs::hard_link(w.library.join("file.mkv"), &twin).unwrap();
    let fs = gate(&w, true);
    let links = |p: &Path| {
        use std::os::unix::fs::MetadataExt;
        std::fs::metadata(p).unwrap().nlink()
    };
    assert_eq!(links(&w.library.join("file.mkv")), 2);

    // One more name would change the file in the library too (its link count and change time).
    assert!(fs.hard_link(&twin, &w.app_data.join("twin2.mkv")).await.unwrap_err().is_safe_mode());
    assert_eq!(links(&w.library.join("file.mkv")), 2);
    assert!(!w.app_data.join("twin2.mkv").exists());
    // A file that is the application's alone can be linked.
    fs.hard_link(&w.app_data.join("file.mkv"), &w.app_data.join("own-link.mkv")).await.unwrap();

    // Something lying where a temporary file used to be written is not the gate's to remove:
    // here it is a second name of a library file.
    let settings = w.app_data.join("settings.json");
    for n in 0..4 {
        for leftover in [
            format!("settings.json.tmp-{}", std::process::id()),
            format!("settings.json.tmp-{}-{n}", std::process::id()),
        ] {
            let _ = std::fs::hard_link(w.library.join("dir/inner.srt"), w.app_data.join(leftover));
        }
    }
    let planted = links(&w.library.join("dir/inner.srt"));
    assert!(planted >= 5);
    for round in 0..6u8 {
        fs.write_atomic(&settings, [round]).await.unwrap();
        assert_eq!(std::fs::read(&settings).unwrap(), [round]);
    }
    assert_eq!(
        links(&w.library.join("dir/inner.srt")),
        planted,
        "a leftover that was a library file's name was removed"
    );
    assert_eq!(std::fs::read(w.library.join("dir/inner.srt")).unwrap(), b"inner");

    // Without safe mode the leftovers are not written through either.
    let free = gate(&w, false);
    let elsewhere = w.library.join("settings.json");
    let trap = w.library.join(format!("settings.json.tmp-{}", std::process::id()));
    std::os::unix::fs::symlink(w.library.join("file.mkv"), &trap).unwrap();
    free.write_atomic(&elsewhere, b"new").await.unwrap();
    assert_eq!(std::fs::read(&elsewhere).unwrap(), b"new");
    assert_eq!(std::fs::read(w.library.join("file.mkv")).unwrap(), b"original");
    assert!(std::fs::symlink_metadata(&trap).unwrap().file_type().is_symlink());
}

/// A database engine opens its files itself, by path. It is told the real location, and in safe
/// mode only one that cannot lead to a file outside the data directory.
#[tokio::test]
async fn a_database_is_only_opened_where_it_cannot_reach_a_file_outside() {
    let w = world();
    let fs = gate(&w, true);
    let inside = w.app_data.join("mediarr.db");
    assert_eq!(fs.database_file(&inside).unwrap(), inside);

    // A name that another reader of paths would take for `..` is just a name here, and the
    // answer is the location with nothing left to interpret.
    std::fs::create_dir(w.app_data.join("%2E%2E")).unwrap();
    let odd = w.app_data.join("%2E%2E/library/sonarr.db");
    assert_eq!(fs.database_file(&odd).unwrap(), odd);
    assert_eq!(fs.database_file(&w.app_data.join("dir/../mediarr.db")).unwrap(), inside);

    for outside in [w.library.join("sonarr.db"), w.app_data.join("../library/sonarr.db"), w.app_data.clone()]
    {
        assert!(fs.database_file(&outside).unwrap_err().is_safe_mode(), "{}", outside.display());
    }
    assert!(fs.database_file(&w.app_data.join(mediarr_fs::SAFE_MODE_MARKER)).unwrap_err().is_safe_mode());

    // A database, or one of the files the engine keeps beside it, that has a second name or is
    // a link: writing it would change a file somewhere else.
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let name = w.app_data.join(format!("linked{suffix}"));
        std::fs::hard_link(w.library.join("file.mkv"), &name).unwrap();
        assert!(
            fs.database_file(&w.app_data.join("linked")).unwrap_err().is_safe_mode(),
            "hard link {suffix:?}"
        );
        std::fs::remove_file(&name).unwrap();
        #[cfg(unix)]
        if !suffix.is_empty() {
            std::os::unix::fs::symlink(w.library.join("file.mkv"), &name).unwrap();
            assert!(
                fs.database_file(&w.app_data.join("linked")).unwrap_err().is_safe_mode(),
                "link {suffix:?}"
            );
            std::fs::remove_file(&name).unwrap();
        }
    }
    assert!(fs.database_file(&w.app_data.join("dir")).unwrap_err().is_safe_mode());
    // A link to a database inside the data directory is followed; one that leads out is refused.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink("mediarr.db", w.app_data.join("alias.db")).unwrap();
        assert_eq!(fs.database_file(&w.app_data.join("alias.db")).unwrap(), inside);
        std::os::unix::fs::symlink(w.library.join("radarr.db"), w.app_data.join("out.db")).unwrap();
        assert!(fs.database_file(&w.app_data.join("out.db")).unwrap_err().is_safe_mode());
    }
    assert_eq!(std::fs::read(w.library.join("file.mkv")).unwrap(), b"original");

    // Without safe mode any location is allowed, and it is still the real one.
    let free = gate(&w, false);
    assert_eq!(
        free.database_file(&w.app_data.join("../library/sonarr.db")).unwrap(),
        w.library.join("sonarr.db")
    );
}

/// In safe mode a lock file is created inside the data directory and nowhere else; without
/// safe mode, anywhere. A lock held is refused to a second taker without waiting.
#[tokio::test]
async fn a_lock_is_taken_only_where_a_file_may_be_created() {
    let w = world();
    let safe = gate(&w, true);
    let before = snapshot(&w.library);
    let refused = safe.lock_exclusive(&w.library.join("app.lock")).await.map(drop);
    assert!(matches!(refused, Err(FsError::SafeMode { .. })), "{refused:?}");
    assert_eq!(before, snapshot(&w.library));
    let held = safe.lock_exclusive(&w.app_data.join("app.lock")).await.unwrap();
    assert!(w.app_data.join("app.lock").is_file());
    let second = safe.lock_exclusive(&w.app_data.join("app.lock")).await.map(drop);
    assert_eq!(second.unwrap_err().io_kind(), Some(std::io::ErrorKind::WouldBlock));
    drop(held);
    safe.lock_exclusive(&w.app_data.join("app.lock")).await.unwrap();

    let normal = gate(&w, false);
    normal.lock_exclusive(&w.library.join("app.lock")).await.unwrap();
    assert!(w.library.join("app.lock").is_file());
}

/// Not a test of its own: writes records through a gate in safe mode, in a copy of this
/// program started by the test below with the environment it needs.
#[tokio::test]
async fn connection_record_probe() {
    let Some(library) = std::env::var_os("MEDIARR_TEST_CONNECT_PROBE") else { return };
    let library = PathBuf::from(library);
    let fs = Fs::new(FsConfig { safe_mode: true, app_data: library.join("..").join("config") });
    assert!(fs.append_connect_record("first").await.unwrap());
    assert!(fs.append_connect_record("second").await.unwrap());
    assert!(fs.append_connect_record("two\nlines").await.is_err());
}

/// The connection record is the one write safe mode does not judge, so it can go nowhere but
/// to the file the environment names: it takes no path, adds whole lines, refuses a line that
/// is two, and writes nothing through something that is not a regular file. Without the
/// variable it writes nothing and says so.
#[tokio::test]
#[allow(clippy::disallowed_types)] // Starts a copy of this test program, with the environment it is to have.
async fn the_connection_record_is_written_only_to_the_file_the_environment_names() {
    let w = world();
    let probe = |record: &Path| {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "connection_record_probe", "--test-threads=1"])
            .env(mediarr_fs::CONNECT_RECORD, record)
            .env("MEDIARR_TEST_CONNECT_PROBE", &w.library)
            .output()
            .unwrap()
    };
    let before = snapshot(&w.library);
    let record = w.library.join("connections.log");
    let ran = probe(&record);
    assert!(ran.status.success(), "{}", String::from_utf8_lossy(&ran.stdout));
    assert!(String::from_utf8_lossy(&ran.stdout).contains("test connection_record_probe ... ok"));
    assert_eq!(std::fs::read_to_string(&record).unwrap(), "first\nsecond\n");
    std::fs::remove_file(&record).unwrap();
    assert_eq!(before, snapshot(&w.library), "something besides the record was written");

    // A link where the record should be is not written through.
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(w.library.join("file.mkv"), &record).unwrap();
        let ran = probe(&record);
        assert!(!ran.status.success());
        assert_eq!(std::fs::read(w.library.join("file.mkv")).unwrap(), b"original");
    }

    // Without the variable, nothing is written and that is what it says.
    let fs = gate(&w, true);
    if std::env::var_os(mediarr_fs::CONNECT_RECORD).is_none() {
        assert!(!fs.append_connect_record("nothing").await.unwrap());
    }
}
