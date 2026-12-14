//! Marking a data directory that cannot be made. The mark holds the whole process to safe mode,
//! and that cannot be undone, so this is the only test in its program.

#![allow(clippy::disallowed_methods)] // Tests build fixtures and inspect results with std::fs directly.

use mediarr_fs::{Fs, FsConfig, FsError, Mutation};

#[tokio::test]
async fn marking_a_data_directory_whose_parent_is_missing_creates_nothing_and_still_holds_the_process() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let app_data = root.join("absent/data");
    let fs = Fs::new(FsConfig { safe_mode: false, app_data: app_data.clone() });
    assert!(!fs.safe_mode());

    // The directory that is to hold the data directory is outside it, so it is not made, and
    // without it there is nowhere to write the mark.
    match fs.mark_safe_mode().await {
        Err(FsError::SafeMode { op, path }) => {
            assert_eq!(op, Mutation::CreateDir);
            assert_eq!(path, app_data.join(mediarr_fs::SAFE_MODE_MARKER));
        }
        other => panic!("the mark must be refused: {other:?}"),
    }
    assert_eq!(std::fs::read_dir(&root).unwrap().count(), 0, "something was created");

    // Safe mode came first all the same: the process is held until it stops.
    assert!(fs.safe_mode());
    assert_eq!(mediarr_fs::process_safe_mode(), Some(app_data.as_path()));
    std::fs::write(root.join("beside.txt"), b"original").unwrap();
    assert!(fs.write(&root.join("beside.txt"), b"changed").await.unwrap_err().is_safe_mode());
    assert_eq!(std::fs::read(root.join("beside.txt")).unwrap(), b"original");

    // Once the directory that holds it is there, the data directory and the mark are made.
    std::fs::create_dir(root.join("absent")).unwrap();
    fs.mark_safe_mode().await.unwrap();
    assert!(app_data.join(mediarr_fs::SAFE_MODE_MARKER).is_file());
    assert_eq!(std::fs::read_dir(root.join("absent")).unwrap().count(), 1);
}
