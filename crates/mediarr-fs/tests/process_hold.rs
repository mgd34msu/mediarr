//! Holding the whole process to safe mode. Once that is done it cannot be undone, so this is
//! the only test in its program.

#![allow(clippy::disallowed_methods)] // Tests build fixtures and inspect results with std::fs directly.

use mediarr_fs::{Fs, FsConfig};

#[tokio::test]
async fn once_the_process_is_held_to_safe_mode_no_gate_in_it_is_freer() {
    let tmp = tempfile::tempdir_in(std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap()).unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (data, library, other_data) = (root.join("data"), root.join("library"), root.join("other-data"));
    for dir in [&data, &library, &other_data] {
        std::fs::create_dir(dir).unwrap();
    }
    let film = library.join("film.mkv");
    std::fs::write(&film, b"original").unwrap();

    // Gates made before the hold: one free, one that takes the library for its data directory.
    let free_before = Fs::new(FsConfig { safe_mode: false, app_data: data.clone() });
    let rogue_before = Fs::new(FsConfig { safe_mode: false, app_data: library.clone() });
    assert!(!free_before.safe_mode());
    assert_eq!(mediarr_fs::process_safe_mode(), None);
    // A gate that is not in safe mode has nothing to hold the process to.
    let problem = free_before.hold_process_to_safe_mode().unwrap_err().to_string();
    assert!(problem.contains("this gate is not in safe mode"), "{problem}");
    assert_eq!(mediarr_fs::process_safe_mode(), None);
    free_before.write(&library.join("scratch.txt"), b"allowed before the hold").await.unwrap();
    std::fs::remove_file(library.join("scratch.txt")).unwrap();

    let safe = Fs::new(FsConfig { safe_mode: true, app_data: data.clone() });
    safe.hold_process_to_safe_mode().unwrap();
    safe.hold_process_to_safe_mode().unwrap();
    assert_eq!(mediarr_fs::process_safe_mode(), Some(data.as_path()));

    let free_after = Fs::new(FsConfig { safe_mode: false, app_data: data.clone() });
    let rogue_after = Fs::new(FsConfig { safe_mode: false, app_data: library.clone() });
    let rogue_safe = Fs::new(FsConfig { safe_mode: true, app_data: library.clone() });
    for (name, fs) in [
        ("free, made before", &free_before),
        ("library as data directory, made before", &rogue_before),
        ("free, made after", &free_after),
        ("library as data directory, made after", &rogue_after),
        ("safe mode with the library as data directory", &rogue_safe),
    ] {
        assert!(fs.safe_mode(), "{name}");
        assert!(fs.write(&film, b"changed").await.unwrap_err().is_safe_mode(), "{name}");
        assert!(fs.write_atomic(&film, b"changed").await.unwrap_err().is_safe_mode(), "{name}");
        assert!(fs.remove_file(&film).await.unwrap_err().is_safe_mode(), "{name}");
        assert!(fs.rename(&film, &library.join("moved.mkv")).await.unwrap_err().is_safe_mode(), "{name}");
        assert!(fs.create_dir_all(&library.join("new")).await.unwrap_err().is_safe_mode(), "{name}");
        assert!(fs.database_file(&library.join("radarr.db")).unwrap_err().is_safe_mode(), "{name}");
        assert!(!fs.is_app_data(&film), "{name}");
        // The one data directory stays writable through every gate.
        fs.write(&data.join("own.txt"), name).await.unwrap();
        assert_eq!(std::fs::read_to_string(data.join("own.txt")).unwrap(), name);
    }
    assert_eq!(std::fs::read(&film).unwrap(), b"original");
    assert_eq!(std::fs::read_dir(&library).unwrap().count(), 1);

    // A gate that only reads stays one: the hold does not hand it the data directory.
    let reader = Fs::read_only();
    assert!(reader.write(&data.join("reader.txt"), b"x").await.unwrap_err().is_safe_mode());
    assert!(reader.mark_safe_mode().await.is_err());
    assert!(reader.hold_process_to_safe_mode().is_err());
    assert!(!data.join("reader.txt").exists());

    // The hold is to one data directory; another gate cannot move it.
    let elsewhere = Fs::new(FsConfig { safe_mode: true, app_data: other_data.clone() });
    let held_elsewhere = "this process is already held to safe mode on";
    let problem = elsewhere.hold_process_to_safe_mode().unwrap_err().to_string();
    assert!(problem.contains(held_elsewhere), "{problem}");
    let problem = elsewhere.mark_safe_mode().await.unwrap_err().to_string();
    assert!(problem.contains(held_elsewhere), "{problem}");
    assert!(!other_data.join(mediarr_fs::SAFE_MODE_MARKER).exists(), "the other directory was marked");
    assert_eq!(mediarr_fs::process_safe_mode(), Some(data.as_path()));
    assert!(elsewhere.write(&other_data.join("x"), b"x").await.unwrap_err().is_safe_mode());

    // Marking the held directory writes the mark, which then protects itself.
    safe.mark_safe_mode().await.unwrap();
    let marker = data.join(mediarr_fs::SAFE_MODE_MARKER);
    assert!(marker.is_file());
    assert!(free_after.remove_file(&marker).await.unwrap_err().is_safe_mode());
    assert!(marker.is_file());
}
