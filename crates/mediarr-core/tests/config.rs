//! Configuration from the command line, the environment and the configuration file.
#![allow(clippy::disallowed_methods)] // Tests write configuration files directly.

use std::net::IpAddr;
use std::path::{Path, PathBuf};

use mediarr_core::Error;
use mediarr_core::config::{Config, DatabaseChoice, FileConfig, LogLevel, Overrides, normalize_url_base};
use mediarr_fs::{Fs, FsConfig};

fn invalid(result: Result<Config, Error>, needle: &str) {
    match result {
        Err(Error::Invalid(message)) => {
            assert!(message.contains(needle), "{message:?} does not mention {needle:?}")
        }
        other => panic!("expected a refusal mentioning {needle:?}, got {other:?}"),
    }
}

fn file(text: &str) -> FileConfig {
    FileConfig::parse(text, "config.toml").unwrap()
}

const FULL: &str = r#"
data-dir = "state"
safe-mode = true
workers = 2

[server]
bind = "192.0.2.7"
port = 8123
url-base = "media/"

[database]
postgres-url = "postgres://mediarr:hunter2@db.example:5433/mediarr"
postgres-schema = "app"

[log]
level = "debug"
"#;

#[test]
fn defaults_apply_when_nothing_is_given() {
    let config = Config::resolve(&Overrides::default(), None).unwrap();
    assert_eq!(config.bind, "127.0.0.1".parse::<IpAddr>().unwrap());
    assert_eq!(
        (config.port, config.url_base.as_str(), config.safe_mode, config.workers),
        (7979, "", false, 4)
    );
    assert_eq!(config.data_dir, PathBuf::from("./data"));
    assert_eq!(config.database, DatabaseChoice::Sqlite { path: PathBuf::from("./data/mediarr.db") });
    assert_eq!(config.log_level, LogLevel::Info);
}

#[test]
fn the_file_fills_in_what_the_command_line_and_environment_leave_open() {
    let parsed = file(FULL);
    let from_file =
        Config::resolve(&Overrides::default(), Some((&parsed, Path::new("/etc/mediarr/config.toml"))))
            .unwrap();
    assert_eq!(from_file.bind, "192.0.2.7".parse::<IpAddr>().unwrap());
    assert_eq!(
        (from_file.port, from_file.url_base.as_str(), from_file.safe_mode, from_file.workers),
        (8123, "/media", true, 2)
    );
    // A relative path in the file is relative to the file, not to wherever the process started.
    assert_eq!(from_file.data_dir, PathBuf::from("/etc/mediarr/state"));
    assert_eq!(
        from_file.database,
        DatabaseChoice::Postgres {
            url: "postgres://mediarr:hunter2@db.example:5433/mediarr".into(),
            schema: Some("app".into())
        }
    );
    assert_eq!(from_file.log_level, LogLevel::Debug);

    // Each override replaces its own value and nothing else.
    let overrides = Overrides {
        port: Some(9000),
        safe_mode: Some(false),
        url_base: Some("/".into()),
        data_dir: Some("/srv/mediarr".into()),
        log_level: Some(LogLevel::Warn),
        ..Default::default()
    };
    let mixed = Config::resolve(&overrides, Some((&parsed, Path::new("/etc/mediarr/config.toml")))).unwrap();
    assert_eq!((mixed.port, mixed.safe_mode, mixed.url_base.as_str(), mixed.workers), (9000, false, "", 2));
    assert_eq!((mixed.data_dir.clone(), mixed.log_level), (PathBuf::from("/srv/mediarr"), LogLevel::Warn));
    assert_eq!(mixed.bind, from_file.bind);
    assert_eq!(mixed.database, from_file.database);
}

#[test]
fn one_source_decides_the_database_as_a_whole() {
    let parsed = file(FULL);
    let at = Some((&parsed, Path::new("/etc/mediarr/config.toml")));
    // A SQLite path given outside the file wins over the file's PostgreSQL settings entirely;
    // a relative one is inside the data directory.
    let sqlite =
        Config::resolve(&Overrides { sqlite_path: Some("other.db".into()), ..Default::default() }, at)
            .unwrap();
    assert_eq!(
        sqlite.database,
        DatabaseChoice::Sqlite { path: PathBuf::from("/etc/mediarr/state/other.db") }
    );
    let absolute =
        Config::resolve(&Overrides { sqlite_path: Some("/var/db/m.db".into()), ..Default::default() }, at)
            .unwrap();
    assert_eq!(absolute.database, DatabaseChoice::Sqlite { path: PathBuf::from("/var/db/m.db") });
    // Likewise a PostgreSQL URL from outside does not inherit the file's schema.
    let url = Overrides { postgres_url: Some("postgresql://u@other/db".into()), ..Default::default() };
    assert_eq!(
        Config::resolve(&url, at).unwrap().database,
        DatabaseChoice::Postgres { url: "postgresql://u@other/db".into(), schema: None }
    );

    let both = Overrides {
        postgres_url: Some("postgres://u@h/db".into()),
        sqlite_path: Some("x.db".into()),
        ..Default::default()
    };
    invalid(Config::resolve(&both, None), "choose one database");
    invalid(
        Config::resolve(&Overrides { postgres_schema: Some("app".into()), ..Default::default() }, None),
        "without a PostgreSQL URL",
    );
    for (url, why) in [
        ("mysql://u@h/db", "must start with postgres://"),
        ("postgres:///db", "names no host"),
        ("postgres://u:secret@h", "names no database"),
        ("not a url", "not a valid URL"),
    ] {
        let result =
            Config::resolve(&Overrides { postgres_url: Some(url.into()), ..Default::default() }, None);
        invalid(result, why);
    }
}

#[test]
fn passwords_never_appear_in_messages_or_debug_output() {
    let bad = Config::resolve(
        &Overrides { postgres_url: Some("postgres://u:hunter2@h".into()), ..Default::default() },
        None,
    )
    .unwrap_err();
    assert!(!bad.to_string().contains("hunter2"));
    let parsed = file(FULL);
    assert!(!format!("{parsed:?}").contains("hunter2"), "{parsed:?}");
    let config =
        Config::resolve(&Overrides::default(), Some((&parsed, Path::new("/c/config.toml")))).unwrap();
    let shown = format!("{config:?}");
    assert!(!shown.contains("hunter2") && shown.contains("db.example:5433/mediarr"), "{shown}");
    // A syntax error on another line does not repeat the line with the password.
    let err = FileConfig::parse(
        "[database]\npostgres-url = \"postgres://u:hunter2@h/db\"\n[server]\nport = \"eighty\"\n",
        "config.toml",
    )
    .unwrap_err();
    assert!(!err.to_string().contains("hunter2") && err.to_string().contains("config.toml"), "{err}");
}

#[test]
fn values_that_cannot_work_are_refused() {
    invalid(Config::resolve(&Overrides { port: Some(0), ..Default::default() }, None), "port 0");
    invalid(Config::resolve(&Overrides { workers: Some(0), ..Default::default() }, None), "between 1 and 64");
    invalid(
        Config::resolve(&Overrides { workers: Some(65), ..Default::default() }, None),
        "between 1 and 64",
    );
    invalid(
        Config::resolve(&Overrides { data_dir: Some(PathBuf::new()), ..Default::default() }, None),
        "must not be empty",
    );
    invalid(
        Config::resolve(&Overrides { url_base: Some("/a b".into()), ..Default::default() }, None),
        "url base",
    );
    for (given, expected) in [
        ("", ""),
        ("/", ""),
        ("mediarr", "/mediarr"),
        ("/mediarr/", "/mediarr"),
        (" /apps/media-1/ ", "/apps/media-1"),
    ] {
        assert_eq!(normalize_url_base(given).unwrap(), expected, "{given:?}");
    }
    for bad in ["/a//b", "/../x", "/a/./b", "/a?b", "/a#b", "http://x", "/ü"] {
        assert!(normalize_url_base(bad).is_err(), "{bad:?}");
    }
    assert_eq!("WARNING".parse::<LogLevel>().unwrap(), LogLevel::Warn);
    assert!("loud".parse::<LogLevel>().unwrap_err().contains("trace, debug, info, warn or error"));
}

#[test]
fn a_misspelled_key_is_an_error_not_a_setting_that_silently_does_nothing() {
    for text in [
        "prot = 1\n",
        "[server]\nprot = 8000\n",
        "[database]\npostgres_url = \"x\"\n",
        "[logs]\nlevel = \"debug\"\n",
        "safe-mode = \"yes\"\n",
        "[log]\nlevel = \"loud\"\n",
    ] {
        let err = FileConfig::parse(text, "/data/config.toml").unwrap_err();
        assert!(matches!(&err, Error::Invalid(m) if m.starts_with("/data/config.toml: ")), "{text:?}: {err}");
    }
    assert_eq!(file(""), FileConfig::default());
    assert_eq!(file("# only a comment\n[server]\n"), FileConfig::default());
}

fn fs_in(dir: &Path) -> Fs {
    Fs::new(FsConfig { safe_mode: false, app_data: dir.join("data") })
}

#[tokio::test]
async fn the_file_in_the_data_directory_is_read_when_present() {
    let dir = tempfile::tempdir().unwrap();
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    let fs = fs_in(dir.path());
    let overrides = Overrides { data_dir: Some(data.clone()), ..Default::default() };

    // No file: defaults, and no error.
    assert_eq!(Config::load(&overrides, &fs).await.unwrap().port, 7979);

    std::fs::write(
        data.join("config.toml"),
        "workers = 9\n[server]\nport = 8500\n[database]\nsqlite-path = \"db/app.db\"\n",
    )
    .unwrap();
    let config = Config::load(&overrides, &fs).await.unwrap();
    assert_eq!((config.port, config.workers), (8500, 9));
    assert_eq!(config.database, DatabaseChoice::Sqlite { path: data.join("db/app.db") });
    assert_eq!(config.data_dir, data);
    // The command line still wins.
    let config = Config::load(&Overrides { port: Some(1234), ..overrides.clone() }, &fs).await.unwrap();
    assert_eq!((config.port, config.workers), (1234, 9));

    std::fs::write(data.join("config.toml"), "[server\nport = 1\n").unwrap();
    invalid(Config::load(&overrides, &fs).await, "config.toml: ");
}

#[tokio::test]
async fn a_named_file_must_exist_and_may_place_the_data_directory() {
    let dir = tempfile::tempdir().unwrap();
    let fs = fs_in(dir.path());
    let elsewhere = dir.path().join("etc");
    std::fs::create_dir_all(&elsewhere).unwrap();
    let named = Overrides { config_file: Some(elsewhere.join("mediarr.toml")), ..Default::default() };
    invalid(Config::load(&named, &fs).await, "cannot be read");

    std::fs::write(elsewhere.join("mediarr.toml"), "data-dir = \"../var\"\n").unwrap();
    let config = Config::load(&named, &fs).await.unwrap();
    assert_eq!(config.data_dir, elsewhere.join("../var"));
    assert_eq!(config.database, DatabaseChoice::Sqlite { path: elsewhere.join("../var/mediarr.db") });
    // Given both, the command line's data directory is the one used.
    let both = Overrides { data_dir: Some(dir.path().join("data")), ..named.clone() };
    assert_eq!(Config::load(&both, &fs).await.unwrap().data_dir, dir.path().join("data"));

    // A file found inside the data directory cannot say the data directory is somewhere else.
    let data = dir.path().join("data");
    std::fs::create_dir_all(&data).unwrap();
    std::fs::write(data.join("config.toml"), "data-dir = \"/somewhere/else\"\n").unwrap();
    invalid(
        Config::load(&Overrides { data_dir: Some(data.clone()), ..Default::default() }, &fs).await,
        "--config",
    );
}
