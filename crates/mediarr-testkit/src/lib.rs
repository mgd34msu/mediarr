//! Test support shared by Mediarr crates.
//!
//! [`TestDb`] gives each test its own empty database on the backend selected by the
//! `MEDIARR_TEST_DB` environment variable (`sqlite`, the default, or `postgres`). The verify
//! script runs the whole suite once per backend, so a test written against [`TestDb`] is a test
//! of both.

// Test support builds its own fixtures and log files; it is never part of a shipped binary.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)]

use std::sync::atomic::{AtomicU32, Ordering};

use mediarr_db::sea_orm::ConnectionTrait;
use mediarr_db::{Backend, Db, DbConfig};

static COUNTER: AtomicU32 = AtomicU32::new(0);

/// The backend the current test run targets.
pub fn backend_under_test() -> Backend {
    match std::env::var("MEDIARR_TEST_DB").as_deref() {
        Ok("postgres") => Backend::Postgres,
        Ok("sqlite") | Err(_) => Backend::Sqlite,
        Ok(other) => panic!("MEDIARR_TEST_DB must be sqlite or postgres, not {other:?}"),
    }
}

fn postgres_url() -> String {
    std::env::var("MEDIARR_TEST_POSTGRES_URL").expect(
        "MEDIARR_TEST_POSTGRES_URL must be set when MEDIARR_TEST_DB=postgres (scripts/verify sets it)",
    )
}

/// An empty database that belongs to one test and is removed when dropped.
#[derive(Debug)]
pub struct TestDb {
    db: Db,
    config: DbConfig,
    // Keeps the SQLite directory alive; removed on drop.
    _dir: Option<tempfile::TempDir>,
}

/// A filesystem gate for tests that need one and do not care which: not in safe mode, with the
/// system's temporary directory as its data directory.
pub fn fs() -> mediarr_fs::Fs {
    mediarr_fs::Fs::new(mediarr_fs::FsConfig { safe_mode: false, app_data: std::env::temp_dir() })
}

impl TestDb {
    /// Creates a fresh, empty database with no migrations applied.
    pub async fn empty() -> Self {
        Self::create().await
    }

    async fn create() -> Self {
        match backend_under_test() {
            Backend::Sqlite => {
                let dir = tempfile::tempdir().expect("temporary directory");
                let config = DbConfig::Sqlite { path: dir.path().join("test.db") };
                let db = Db::connect(&config, &fs()).await.expect("open SQLite test database");
                Self { db, config, _dir: Some(dir) }
            }
            Backend::Postgres => {
                let url = postgres_url();
                let schema = format!(
                    "t{}_{}_{}",
                    std::process::id(),
                    COUNTER.fetch_add(1, Ordering::Relaxed),
                    std::time::SystemTime::now()
                        .duration_since(std::time::UNIX_EPOCH)
                        .map(|d| d.subsec_nanos())
                        .unwrap_or(0)
                );
                let admin = Db::connect(&DbConfig::Postgres { url: url.clone(), schema: None }, &fs())
                    .await
                    .expect("connect to the PostgreSQL test server");
                admin
                    .conn()
                    .execute_unprepared(&format!("CREATE SCHEMA \"{schema}\""))
                    .await
                    .expect("create test schema");
                admin.close().await.expect("close admin connection");
                let config = DbConfig::Postgres { url, schema: Some(schema) };
                let db = Db::connect(&config, &fs()).await.expect("open PostgreSQL test database");
                Self { db, config, _dir: None }
            }
        }
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    /// The configuration that reaches this database, for opening further connections.
    pub fn config(&self) -> &DbConfig {
        &self.config
    }
}

impl std::ops::Deref for TestDb {
    type Target = Db;
    fn deref(&self) -> &Db {
        &self.db
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let DbConfig::Postgres { url, schema: Some(schema) } = self.config.clone() else { return };
        // Dropping the schema needs an async call; run it on its own thread and runtime so this
        // works from inside any test runtime. The test's own pool is left alone: its connections
        // belong to the test's runtime, which is blocked while this runs, and closing them from
        // here would wait forever. They hold no locks once the test is over and close with it.
        let cleanup = std::thread::spawn(move || {
            let Ok(runtime) = tokio::runtime::Builder::new_current_thread().enable_all().build() else {
                return;
            };
            runtime.block_on(async move {
                if let Ok(admin) = Db::connect(&DbConfig::Postgres { url, schema: None }, &fs()).await {
                    let _ = admin
                        .conn()
                        .execute_unprepared(&format!("DROP SCHEMA IF EXISTS \"{schema}\" CASCADE"))
                        .await;
                    let _ = admin.close().await;
                }
            });
        });
        let _ = cleanup.join();
    }
}
