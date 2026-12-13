//! Database access for Mediarr.
//!
//! Two backends are supported and treated equally: SQLite (a single file in the data directory)
//! and PostgreSQL. Everything above this crate is written against SeaORM and must behave the
//! same on both; the whole test suite runs once per backend.
//!
//! Schema changes are migrations. The core and every media-type module contribute their own
//! list, and [`Db::migrate`] applies the combined list in order, so a module can add tables
//! without any change to the crates below it.

mod time;

use std::path::{Path, PathBuf};
use std::time::Duration;

use sea_orm::sqlx::sqlite::{SqliteJournalMode, SqliteSynchronous};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, DbErr, Statement,
    TransactionTrait,
};
use sea_orm_migration::{MigrationTrait, SchemaManager};

pub use sea_orm;
pub use sea_orm_migration;
pub use time::{Timestamp, now};

/// Which database engine a connection talks to.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Backend {
    Sqlite,
    Postgres,
}

impl Backend {
    pub fn name(self) -> &'static str {
        match self {
            Backend::Sqlite => "sqlite",
            Backend::Postgres => "postgres",
        }
    }
}

/// Where the database lives.
#[derive(Clone, PartialEq, Eq)]
pub enum DbConfig {
    /// A SQLite database file. It is created if it does not exist.
    Sqlite { path: PathBuf },
    /// A PostgreSQL connection URL (`postgres://user:password@host:port/database`), with an
    /// optional schema that all tables live in.
    Postgres { url: String, schema: Option<String> },
}

impl std::fmt::Debug for DbConfig {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.describe())
    }
}

impl DbConfig {
    pub fn backend(&self) -> Backend {
        match self {
            DbConfig::Sqlite { .. } => Backend::Sqlite,
            DbConfig::Postgres { .. } => Backend::Postgres,
        }
    }

    /// A description that is safe to log: the PostgreSQL password is never included.
    pub fn describe(&self) -> String {
        match self {
            DbConfig::Sqlite { path } => format!("sqlite:{}", path.display()),
            DbConfig::Postgres { url, schema } => {
                let target = match url::Url::parse(url) {
                    Ok(u) => {
                        format!("{}:{}{}", u.host_str().unwrap_or("?"), u.port().unwrap_or(5432), u.path())
                    }
                    Err(_) => "<unparseable url>".to_string(),
                };
                match schema {
                    Some(s) => format!("postgres:{target} schema {s}"),
                    None => format!("postgres:{target}"),
                }
            }
        }
    }
}

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("database error: {0}")]
    Db(#[from] DbErr),
    #[error("invalid database configuration: {0}")]
    Config(String),
    #[error("migration {name} failed: {source}")]
    Migration { name: String, source: DbErr },
    #[error(
        "the database was last used by a newer version of Mediarr: it contains migration {0}, which this version does not know"
    )]
    NewerSchema(String),
}

/// A connection pool to the application database. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Db {
    conn: DatabaseConnection,
    backend: Backend,
    config: DbConfig,
}

impl Db {
    /// Opens the database. No schema changes are made until [`Db::migrate`] is called.
    pub async fn connect(config: &DbConfig) -> Result<Self, Error> {
        let options = match config {
            DbConfig::Sqlite { path } => {
                let Some(path_str) = path.to_str() else {
                    return Err(Error::Config(format!(
                        "database path is not valid UTF-8: {}",
                        path.display()
                    )));
                };
                let mut options = ConnectOptions::new(format!("sqlite://{path_str}?mode=rwc"));
                options.map_sqlx_sqlite_opts(|o| {
                    o.journal_mode(SqliteJournalMode::Wal)
                        .synchronous(SqliteSynchronous::Normal)
                        .foreign_keys(true)
                        .busy_timeout(Duration::from_secs(30))
                });
                // One writer at a time is a property of SQLite; a small pool avoids lock churn.
                options.max_connections(8).min_connections(1);
                options
            }
            DbConfig::Postgres { url, schema } => {
                let parsed =
                    url::Url::parse(url).map_err(|e| Error::Config(format!("PostgreSQL URL: {e}")))?;
                if !matches!(parsed.scheme(), "postgres" | "postgresql") {
                    return Err(Error::Config(format!(
                        "PostgreSQL URL must start with postgres:// (found {}://)",
                        parsed.scheme()
                    )));
                }
                let mut options = ConnectOptions::new(url.clone());
                if let Some(schema) = schema {
                    if !is_plain_identifier(schema) {
                        return Err(Error::Config(format!(
                            "schema name {schema:?} must be letters, digits and _"
                        )));
                    }
                    options.set_schema_search_path(schema.clone());
                }
                options.set_application_name("mediarr");
                options.max_connections(20).min_connections(1);
                options
            }
        };
        let mut options = options;
        options
            .sqlx_logging(false)
            .connect_timeout(Duration::from_secs(15))
            .acquire_timeout(Duration::from_secs(30));
        let conn = Database::connect(options).await?;
        Ok(Self { conn, backend: config.backend(), config: config.clone() })
    }

    /// The SeaORM connection, for queries.
    pub fn conn(&self) -> &DatabaseConnection {
        &self.conn
    }

    pub fn backend(&self) -> Backend {
        self.backend
    }

    pub fn config(&self) -> &DbConfig {
        &self.config
    }

    /// The database file, when the backend is SQLite.
    pub fn sqlite_path(&self) -> Option<&Path> {
        match &self.config {
            DbConfig::Sqlite { path } => Some(path),
            DbConfig::Postgres { .. } => None,
        }
    }

    /// Applies every migration in `migrations` that has not been applied yet, in list order.
    /// Returns the names of the migrations that ran.
    ///
    /// Each migration runs in its own transaction together with the record that it was applied,
    /// so a failed migration leaves no trace. Refuses to run against a database that contains
    /// migrations this build does not know: that database belongs to a newer version and
    /// running against it could corrupt it.
    pub async fn migrate(&self, migrations: MigrationSet) -> Result<Vec<String>, Error> {
        self.conn
            .execute_unprepared(
                "CREATE TABLE IF NOT EXISTS schema_migration (name VARCHAR(255) NOT NULL PRIMARY KEY, applied_at BIGINT NOT NULL)",
            )
            .await?;
        let applied = self.applied_migrations().await?;
        let known = migrations.names();
        if let Some(unknown) = applied.iter().find(|a| !known.contains(a)) {
            return Err(Error::NewerSchema(unknown.clone()));
        }
        let mut ran = Vec::new();
        for migration in migrations.list {
            let name = migration.name().to_string();
            if applied.contains(&name) {
                continue;
            }
            tracing::info!(migration = %name, "applying database migration");
            let wrap = |source| Error::Migration { name: name.clone(), source };
            let txn = self.conn.begin().await.map_err(wrap)?;
            migration.up(&SchemaManager::new(&txn)).await.map_err(wrap)?;
            txn.execute_raw(Statement::from_sql_and_values(
                self.db_backend(),
                match self.backend {
                    Backend::Sqlite => "INSERT INTO schema_migration (name, applied_at) VALUES (?, ?)",
                    Backend::Postgres => "INSERT INTO schema_migration (name, applied_at) VALUES ($1, $2)",
                },
                [name.clone().into(), chrono::Utc::now().timestamp_micros().into()],
            ))
            .await
            .map_err(wrap)?;
            txn.commit().await.map_err(wrap)?;
            ran.push(name);
        }
        Ok(ran)
    }

    /// Names of the migrations recorded as applied, oldest first.
    pub async fn applied_migrations(&self) -> Result<Vec<String>, Error> {
        let rows = self
            .conn
            .query_all_raw(Statement::from_string(
                self.db_backend(),
                "SELECT name FROM schema_migration ORDER BY applied_at, name",
            ))
            .await?;
        rows.into_iter().map(|r| r.try_get::<String>("", "name").map_err(Error::from)).collect()
    }

    /// The server's own version string, for the status page.
    pub async fn server_version(&self) -> Result<String, Error> {
        let sql = match self.backend {
            Backend::Sqlite => "SELECT sqlite_version() AS v",
            Backend::Postgres => "SHOW server_version",
        };
        let row = self.conn.query_one_raw(Statement::from_string(self.db_backend(), sql)).await?;
        let Some(row) = row else { return Ok(String::new()) };
        let column = if self.backend == Backend::Sqlite { "v" } else { "server_version" };
        Ok(row.try_get::<String>("", column)?)
    }

    pub fn db_backend(&self) -> DbBackend {
        match self.backend {
            Backend::Sqlite => DbBackend::Sqlite,
            Backend::Postgres => DbBackend::Postgres,
        }
    }

    /// Closes the pool. Outstanding clones stop working.
    pub async fn close(&self) -> Result<(), Error> {
        Ok(self.conn.close_by_ref().await?)
    }
}

fn is_plain_identifier(s: &str) -> bool {
    !s.is_empty() && s.len() <= 63 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// An ordered list of migrations assembled from the core and the media-type modules.
#[derive(Default)]
pub struct MigrationSet {
    list: Vec<Box<dyn MigrationTrait>>,
}

impl std::fmt::Debug for MigrationSet {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.names()).finish()
    }
}

impl MigrationSet {
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends migrations. Names must be unique across the whole set; a migration's name is
    /// what is recorded in the database, so it must never change once released.
    pub fn extend(mut self, migrations: Vec<Box<dyn MigrationTrait>>) -> Result<Self, Error> {
        for migration in migrations {
            let name = migration.name().to_string();
            if self.list.iter().any(|m| m.name() == name) {
                return Err(Error::Config(format!("two migrations are both named {name}")));
            }
            self.list.push(migration);
        }
        Ok(self)
    }

    pub fn names(&self) -> Vec<String> {
        self.list.iter().map(|m| m.name().to_string()).collect()
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}
