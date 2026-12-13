//! The server holds its whole process to safe mode at start. That cannot be undone, so this is
//! the only test in its program.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs and gates of their own.

use clap::Parser;
use mediarr_server::{AppState, Settings};

#[tokio::test]
async fn a_server_in_safe_mode_holds_every_gate_in_its_process() {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (data, library) = (root.join("data"), root.join("library"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&library).unwrap();
    let film = library.join("film.mkv");
    std::fs::write(&film, b"original").unwrap();
    // Marked, and started without asking for safe mode: the mark decides.
    std::fs::write(data.join(mediarr_server::SAFE_MODE_MARKER), b"").unwrap();

    let settings =
        Settings::try_parse_from(["mediarr", "--data-dir", data.to_str().unwrap(), "--safe-mode=false"])
            .unwrap();
    let state = AppState::new(settings).unwrap();
    assert!(state.fs().safe_mode());
    state.hold_process().unwrap();
    assert_eq!(mediarr_fs::process_safe_mode(), Some(data.as_path()));

    // A gate somebody builds on the side, asking for no safe mode at all.
    for app_data in [&data, &library] {
        let shortcut =
            mediarr_fs::Fs::new(mediarr_fs::FsConfig { safe_mode: false, app_data: app_data.clone() });
        assert!(shortcut.safe_mode());
        assert!(shortcut.remove_file(&film).await.unwrap_err().is_safe_mode());
        assert!(shortcut.write(&film, b"changed").await.unwrap_err().is_safe_mode());
        assert!(
            shortcut
                .remove_file(&data.join(mediarr_server::SAFE_MODE_MARKER))
                .await
                .unwrap_err()
                .is_safe_mode()
        );
    }
    assert_eq!(std::fs::read(&film).unwrap(), b"original");
    assert!(data.join(mediarr_server::SAFE_MODE_MARKER).is_file());

    // A second server state on other data cannot take the process over.
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    let second = AppState::new(
        Settings::try_parse_from(["mediarr", "--data-dir", other.to_str().unwrap(), "--safe-mode"]).unwrap(),
    )
    .unwrap();
    let problem = second.hold_process().unwrap_err().to_string();
    assert!(problem.contains("this process is already held to safe mode on"), "{problem}");
    assert_eq!(mediarr_fs::process_safe_mode(), Some(data.as_path()));
}
