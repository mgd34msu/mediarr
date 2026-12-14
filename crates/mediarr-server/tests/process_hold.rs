//! The server holds its whole process to safe mode at start. That cannot be undone, so this is
//! the only test in its program.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs and gates of their own.

use std::net::{IpAddr, Ipv4Addr};
use std::path::Path;
use std::time::{Duration, Instant};

use mediarr_db::{Backend, DbConfig};
use mediarr_server::{Cli, StartError, media_modules, serve};
use mediarr_testkit::TestDb;

/// The command line of a server on `data`, with the database the run is about.
fn cli(data: &Path, safe_mode: bool, database: Option<&TestDb>) -> Cli {
    let port = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
    let mut cli = Cli {
        data_dir: Some(data.to_path_buf()),
        safe_mode: Some(safe_mode),
        bind: Some(IpAddr::V4(Ipv4Addr::LOCALHOST)),
        port: Some(port),
        ..Cli::default()
    };
    if let Some(database) = database {
        let DbConfig::Postgres { url, schema } = database.config().clone() else {
            panic!("the PostgreSQL test database has a PostgreSQL configuration")
        };
        cli.postgres_url = Some(url);
        cli.postgres_schema = schema;
    }
    cli
}

#[tokio::test]
async fn a_server_in_safe_mode_holds_every_gate_in_its_process() {
    let tmp = mediarr_testkit::scratch();
    let root = std::fs::canonicalize(tmp.path()).unwrap();
    let (data, library) = (root.join("data"), root.join("library"));
    std::fs::create_dir(&data).unwrap();
    std::fs::create_dir(&library).unwrap();
    let film = library.join("film.mkv");
    std::fs::write(&film, b"original").unwrap();
    // Marked, and started without asking for safe mode: the mark decides.
    std::fs::write(data.join(mediarr_server::SAFE_MODE_MARKER), b"").unwrap();

    // Made before the server starts: afterwards nothing in this process writes outside `data`.
    let database = match mediarr_testkit::backend_under_test() {
        Backend::Sqlite => None,
        Backend::Postgres => Some(TestDb::empty().await),
    };
    assert_eq!(mediarr_fs::process_safe_mode(), None);

    let (stop, stopped) = tokio::sync::oneshot::channel::<()>();
    let first = cli(&data, false, database.as_ref());
    let server = tokio::spawn(async move {
        serve(&first, media_modules(), async move {
            let _ = stopped.await;
        })
        .await
    });
    let deadline = Instant::now() + Duration::from_secs(60);
    while mediarr_fs::process_safe_mode().is_none() {
        assert!(!server.is_finished(), "the server stopped before it held the process");
        assert!(Instant::now() < deadline, "the server never held the process to safe mode");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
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
    // The gate that can only read stays one that can only read.
    let reader = mediarr_fs::Fs::read_only();
    assert!(reader.write(&data.join("note.txt"), b"x").await.unwrap_err().is_safe_mode());
    assert_eq!(std::fs::read(&film).unwrap(), b"original");
    assert!(data.join(mediarr_server::SAFE_MODE_MARKER).is_file());

    // A second server on other data cannot take the process over, and opens nothing there.
    let other = root.join("other");
    std::fs::create_dir(&other).unwrap();
    let second = serve(&cli(&other, true, database.as_ref()), media_modules(), std::future::pending()).await;
    assert!(matches!(second, Err(StartError::SafeMode(_))), "{second:?}");
    let problem = second.unwrap_err().to_string();
    assert!(problem.contains("this process is already held to safe mode on"), "{problem}");
    assert_eq!(mediarr_fs::process_safe_mode(), Some(data.as_path()));
    assert_eq!(std::fs::read_dir(&other).unwrap().count(), 0);

    stop.send(()).unwrap();
    server.await.unwrap().unwrap();
}
