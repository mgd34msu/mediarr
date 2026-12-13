//! Where SQLite's files end up. SQLite opens them itself, by path, so this is the one place
//! where the application reaches the disk without going through a handle of the filesystem
//! gate. These tests are about SQLite whatever database the rest of the run uses.

#![allow(clippy::disallowed_methods)] // Tests build fixtures and inspect results with std::fs directly.

use std::path::{Path, PathBuf};

use mediarr_db::sea_orm::ConnectionTrait;
use mediarr_db::{Db, DbConfig, Error};
use mediarr_fs::{Fs, FsConfig};

struct World {
    _tmp: tempfile::TempDir,
    root: PathBuf,
    data: PathBuf,
    library: PathBuf,
}

/// A data directory and, beside it, a library holding another application's database.
async fn world(data_name: &str) -> World {
    let tmp = tempfile::tempdir().unwrap();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (data, library) = (root.join(data_name), root.join("library"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&library).unwrap();
    let theirs = open(&gate(&data, false), &library.join("sonarr.db")).await.unwrap();
    theirs
        .conn()
        .execute_unprepared(
            "CREATE TABLE \"Series\" (id INTEGER PRIMARY KEY); INSERT INTO \"Series\" VALUES (1), (2), (3);",
        )
        .await
        .unwrap();
    theirs.close().await.unwrap();
    World { _tmp: tmp, root, data, library }
}

fn gate(data: &Path, safe_mode: bool) -> Fs {
    Fs::new(FsConfig { safe_mode, app_data: data.to_path_buf() })
}

async fn open(fs: &Fs, path: &Path) -> Result<Db, Error> {
    Db::connect(&DbConfig::Sqlite { path: path.to_path_buf() }, fs).await
}

/// Every file below `dir` with its contents.
fn contents(dir: &Path) -> Vec<(PathBuf, Vec<u8>)> {
    let mut out = Vec::new();
    let mut pending = vec![dir.to_path_buf()];
    while let Some(next) = pending.pop() {
        for entry in std::fs::read_dir(&next).unwrap() {
            let path = entry.unwrap().path();
            if path.is_dir() {
                pending.push(path);
            } else {
                out.push((path.clone(), std::fs::read(&path).unwrap()));
            }
        }
    }
    out.sort();
    out
}

#[track_caller]
fn refused_by_safe_mode(outcome: Result<Db, Error>) {
    match outcome {
        Err(Error::Fs(e)) if e.is_safe_mode() => {}
        Err(other) => panic!("refused, but not by safe mode: {other}"),
        Ok(_) => panic!("the database was opened"),
    }
}

#[tokio::test]
async fn in_safe_mode_a_database_outside_the_data_directory_is_neither_opened_nor_created() {
    let w = world("data").await;
    let fs = gate(&w.data, true);
    let before = contents(&w.library);

    for path in [
        w.library.join("sonarr.db"),
        w.library.join("created-by-safe-mode.db"),
        w.data.join("../library/sonarr.db"),
        w.data.join("../library/created-by-safe-mode.db"),
        w.root.join("created-by-safe-mode.db"),
    ] {
        refused_by_safe_mode(open(&fs, &path).await);
    }
    assert_eq!(contents(&w.library), before);
    assert!(!w.root.join("created-by-safe-mode.db").exists());

    // Inside, it works, and the files SQLite keeps beside the database are inside too. SQLite
    // opens all of them itself, by path, after the gate has checked the path: while the
    // database is open its write-ahead log is there to be seen, in the data directory.
    let db = open(&fs, &w.data.join("mediarr.db")).await.unwrap();
    db.conn()
        .execute_unprepared("CREATE TABLE t (id INTEGER PRIMARY KEY); INSERT INTO t VALUES (1);")
        .await
        .unwrap();
    let names = |dir: &Path| {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .unwrap()
            .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        names.sort();
        names
    };
    let while_open = names(&w.data);
    assert!(while_open.contains(&"mediarr.db-wal".to_string()), "{while_open:?}");
    assert!(while_open.iter().all(|name| name.starts_with("mediarr.db")), "{while_open:?}");
    assert_eq!(names(&w.root), ["data", "library"]);
    db.close().await.unwrap();
    assert!(w.data.join("mediarr.db").is_file());
    assert_eq!(names(&w.root), ["data", "library"]);
    assert_eq!(contents(&w.library), before);
}

/// Names that mean something else once decoded as part of a URL are plain names: `%2E%2E` is
/// not `..`, `%20` is not a space, and `?` and `#` do not start options.
#[tokio::test]
async fn the_database_path_is_taken_as_it_is_written() {
    let w = world("data").await;
    let fs = gate(&w.data, true);
    let before = contents(&w.library);

    // The directory `%2E%2E` does not exist: nothing is opened, least of all the library's file.
    let tricky = w.data.join("%2E%2E/library/sonarr.db");
    // The gate has nothing against the path, which lies inside the data directory; it is
    // SQLite that finds no directory to open the file in.
    for missing in [tricky.clone(), w.data.join("%2E%2E/library/created-by-safe-mode.db")] {
        match open(&fs, &missing).await {
            Err(Error::Db(e)) => assert!(e.to_string().contains("unable to open database file"), "{e}"),
            Err(other) => panic!("refused for another reason than the missing directory: {other}"),
            Ok(_) => panic!("a database was opened in a directory that does not exist"),
        }
    }
    assert!(!w.data.join("%2E%2E").exists());
    assert_eq!(contents(&w.library), before);

    // Once it exists, the database is made in it, and the library's file of the same name is
    // not the one that was opened.
    std::fs::create_dir_all(w.data.join("%2E%2E/library")).unwrap();
    let db = open(&fs, &tricky).await.unwrap();
    db.conn().execute_unprepared("CREATE TABLE ours (id INTEGER PRIMARY KEY);").await.unwrap();
    db.close().await.unwrap();
    assert!(tricky.is_file());
    assert_eq!(contents(&w.library), before);

    let odd = w.data.join("odd?mode=memory&cache=shared#x%41.db");
    let db = open(&fs, &odd).await.unwrap();
    db.conn().execute_unprepared("CREATE TABLE kept (id INTEGER PRIMARY KEY);").await.unwrap();
    db.close().await.unwrap();
    assert!(odd.is_file(), "the database is a file of exactly that name");
    assert!(!w.data.join("odd").exists() && !w.data.join("odd?mode=memory&cache=shared#xA.db").exists());

    // A data directory whose own name holds such characters.
    let w2 = world("my%20data").await;
    let db = open(&gate(&w2.data, true), &w2.data.join("mediarr.db")).await.unwrap();
    db.close().await.unwrap();
    assert!(w2.data.join("mediarr.db").is_file());
    assert!(!w2.root.join("my data").exists());

    // The same without safe mode: the path is still only a path.
    let free = gate(&w.data, false);
    let db = open(&free, &w.root.join("free%2Fdom.db")).await.unwrap();
    db.close().await.unwrap();
    assert!(w.root.join("free%2Fdom.db").is_file());
    assert!(!w.root.join("free").exists());
}

/// A database in the data directory that is also a name of a file in a library: writing it
/// would change the library's file.
#[tokio::test]
async fn in_safe_mode_a_database_that_has_another_name_is_not_opened() {
    let w = world("data").await;
    let fs = gate(&w.data, true);
    std::fs::write(w.library.join("radarr.db"), b"").unwrap();
    std::fs::hard_link(w.library.join("radarr.db"), w.data.join("mediarr.db")).unwrap();
    std::fs::hard_link(w.library.join("sonarr.db"), w.data.join("other.db-wal")).unwrap();
    let before = contents(&w.library);

    refused_by_safe_mode(open(&fs, &w.data.join("mediarr.db")).await);
    refused_by_safe_mode(open(&fs, &w.data.join("other.db")).await);
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(w.library.join("sonarr.db"), w.data.join("link.db")).unwrap();
        refused_by_safe_mode(open(&fs, &w.data.join("link.db")).await);
        std::os::unix::fs::symlink(w.library.join("sonarr.db"), w.data.join("side.db-shm")).unwrap();
        refused_by_safe_mode(open(&fs, &w.data.join("side.db")).await);
    }
    assert_eq!(contents(&w.library), before);
    assert_eq!(std::fs::metadata(w.library.join("radarr.db")).unwrap().len(), 0);
}
