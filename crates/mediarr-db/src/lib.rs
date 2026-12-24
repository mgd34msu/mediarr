//! Database access for Mediarr.
//!
//! Two backends are supported and treated equally: SQLite (a single file in the data directory)
//! and PostgreSQL. Everything above this crate is written against SeaORM and must behave the
//! same on both; the whole test suite runs once per backend.
//!
//! This crate is the only place that opens database connections or sends SQL written as text.
//! Both can reach the filesystem (a SQLite file is created where the connection string says;
//! `VACUUM INTO`, `ATTACH` and `COPY` write wherever they are told), so the source scan refuses
//! them everywhere else, and what this crate does with them is fixed here: the database file
//! must pass the filesystem gate, and every statement sent as text is a constant.
//!
//! Schema changes are migrations. The core and every media-type module contribute their own
//! list, and [`Db::migrate`] applies the combined list in order, so a module can add tables
//! without any change to the crates below it.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // This crate is the gate the lints point everyone else to.

mod backup;
pub mod cleanup;
pub mod copy;
mod instance;
mod json;
mod source;
mod time;
mod write;

use std::path::{Path, PathBuf};

use mediarr_fs::Fs;
use std::time::Duration;

use sea_orm::sqlx::sqlite::{SqliteJournalMode, SqliteSynchronous};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, DbErr, Statement,
    TransactionTrait,
};
use sea_orm_migration::{MigrationTrait, SchemaManager};

pub use backup::{Contents, Exported, Incoming};
pub use instance::{
    InstanceLock, SAFE_MODE_TABLE, SafeModeMark, lock_instance, safe_mode_marked, sqlite_lock_file,
};
pub use json::{index_json_text, json_text};
pub use sea_orm;
pub use sea_orm_migration;
pub use source::SourceDb;
pub use time::{Timestamp, now};
pub use write::{Txn, WRITE_ATTEMPTS, WriteError, engine_code, expect_rows, is_collision};

/// A SQLite database holds passwords and keys in plain text, so its files are for the account
/// Mediarr runs as alone. A database that is not there yet is made empty first, so that it is
/// private before anything is in it; SQLite gives the files it makes beside a database the
/// permissions of the database.
async fn keep_database_private(fs: &Fs, file: &Path) {
    // Fails when it is there already. When it cannot be made at all, opening it says why.
    let _ = fs.create_new(file).await;
    for suffix in ["", "-wal", "-shm", "-journal"] {
        let mut name = file.as_os_str().to_owned();
        name.push(suffix);
        keep_private(fs, Path::new(&name)).await;
    }
}

/// [`Fs::keep_private`] for a database file that need not be there. One that belongs to
/// another account is used as it is, and the log says that others can read it.
pub(crate) async fn keep_private(fs: &Fs, file: &Path) {
    match fs.keep_private(file).await {
        Ok(()) => {}
        Err(e) if e.io_kind() == Some(std::io::ErrorKind::NotFound) => {}
        Err(error) => tracing::warn!(
            file = %file.display(), %error,
            "the database can be read by other accounts, and that cannot be changed"
        ),
    }
}

/// Ends a transaction of this crate's own according to how the work in it went: committed on
/// success, rolled back on failure. Everything outside this crate uses [`Db::write`].
///
/// A transaction that is merely dropped is not rolled back until the pool hands its connection
/// out again; until then it sits open and keeps its locks, which blocks schema changes and, on
/// SQLite, other writers.
pub(crate) async fn settle<T, E>(
    txn: sea_orm::DatabaseTransaction,
    outcome: std::result::Result<T, E>,
) -> std::result::Result<T, E>
where
    E: From<sea_orm::DbErr>,
{
    match outcome {
        Ok(value) => {
            txn.commit().await?;
            Ok(value)
        }
        Err(error) => {
            if let Err(rollback) = txn.rollback().await {
                tracing::warn!(error = %rollback, "a failed transaction could not be rolled back cleanly");
            }
            Err(error)
        }
    }
}

/// The table in which applied migrations are recorded.
pub const SCHEMA_MIGRATION_TABLE: &str = "schema_migration";

const CREATE_SCHEMA_MIGRATION: &str = "CREATE TABLE IF NOT EXISTS schema_migration (name VARCHAR(255) NOT NULL PRIMARY KEY, applied_at BIGINT NOT NULL)";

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
    /// A database of another application that is to be read cannot be.
    #[error("{0}")]
    Source(String),
    #[error("database file: {0}")]
    Fs(#[from] mediarr_fs::FsError),
    #[error("migration {name} failed: {source}")]
    Migration { name: String, source: DbErr },
    #[error(
        "the database was last used by a newer version of Mediarr: it contains migration {0}, which this version does not know"
    )]
    NewerSchema(String),
    #[error("{operation} needs a {} database, but this one is {}", .needs.name(), .actual.name())]
    WrongEngine { operation: &'static str, needs: Backend, actual: Backend },
    #[error("{0} already exists")]
    Exists(PathBuf),
    /// Another process is working on the database.
    #[error("{0}")]
    InUse(String),
    /// The database server cannot be reached.
    #[error("{0}")]
    Unreachable(String),
    #[error("{path} is not a usable database file: {reason}")]
    Damaged { path: PathBuf, reason: String },
    #[error("the database has no table named {0}")]
    UnknownTable(String),
    #[error("the rows do not fit the database: {0}")]
    Mismatch(String),
    #[error("the transfer was abandoned before it was complete")]
    Abandoned,
    #[error("{0} cannot be copied exactly")]
    Unsupported(String),
}

/// Environment variable naming a file in which every connection is recorded.
pub const CONNECT_LOG: &str = mediarr_fs::CONNECT_RECORD;

/// A test program's file name without the hash cargo appends (`migrate-0123456789abcdef`).
fn program_name(file_name: &str) -> &str {
    match file_name.rsplit_once('-') {
        Some((name, hash)) if hash.len() == 16 && hash.bytes().all(|b| b.is_ascii_hexdigit()) => name,
        _ => file_name,
    }
}

/// The file connections are recorded in, when the environment names one.
fn connect_log() -> Option<std::ffi::OsString> {
    std::env::var_os(CONNECT_LOG).filter(|v| !v.is_empty())
}

/// The line the connection record gets for one connection: `<program>\t<engine>\t<version>`.
fn connection_line(program: &str, engine: Backend, version: &str) -> String {
    format!("{}\t{}\t{}", program_name(program), engine.name(), version.replace(['\t', '\n', '\r'], " "))
}

/// Adds a line to the connection record, if there is one. Every place in this crate that
/// opens a connection calls this, so the record shows each engine a program really used.
///
/// The line goes through the one write of the filesystem gate that safe mode does not judge
/// ([`Fs::append_connect_record`]): a test that opens a database through a gate in safe mode
/// is recorded like any other, so it cannot pass a run of one engine on the other unseen.
async fn record_connection(fs: &Fs, engine: Backend, version: &str) -> Result<(), Error> {
    if connect_log().is_none() {
        return Ok(());
    }
    let program = std::env::current_exe()
        .ok()
        .and_then(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_default();
    fs.append_connect_record(&connection_line(&program, engine, version)).await?;
    Ok(())
}

/// How long the first connection to a PostgreSQL server may take before Mediarr says the
/// server cannot be reached.
pub const POSTGRES_REACH_TIMEOUT: Duration = Duration::from_secs(10);

/// Opens one connection of its own to the PostgreSQL server `url` names, makes sure `schema`
/// exists when one is given, and records the connection. The session's search path is left
/// as the server sets it. A server that does not answer within
/// [`POSTGRES_REACH_TIMEOUT`], one that refuses, and a schema that does not exist are each
/// reported as what they are, before anything else is tried.
pub(crate) async fn reach_postgres(
    url: &str,
    schema: Option<&str>,
    fs: &Fs,
) -> Result<sea_orm::sqlx::postgres::PgConnection, Error> {
    use sea_orm::sqlx::Connection as _;
    let parsed = url::Url::parse(url).map_err(|e| Error::Config(format!("PostgreSQL URL: {e}")))?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return Err(Error::Config(format!(
            "PostgreSQL URL must start with postgres:// (found {}://)",
            parsed.scheme()
        )));
    }
    if let Some(schema) = schema
        && !is_plain_identifier(schema)
    {
        return Err(Error::Config(format!("schema name {schema:?} must be letters, digits and _")));
    }
    let server = DbConfig::Postgres { url: url.to_string(), schema: None }.describe();
    let mut session = match tokio::time::timeout(
        POSTGRES_REACH_TIMEOUT,
        sea_orm::sqlx::postgres::PgConnection::connect(url),
    )
    .await
    {
        Err(_) => {
            return Err(Error::Unreachable(format!(
                "the PostgreSQL server {server} did not answer within {} seconds; check that it is running and that the host and port are right",
                POSTGRES_REACH_TIMEOUT.as_secs()
            )));
        }
        Ok(Err(e)) => {
            return Err(Error::Unreachable(format!("the PostgreSQL server {server} could not be used: {e}")));
        }
        Ok(Ok(session)) => session,
    };
    let asked = async {
        let version: String = sea_orm::sqlx::query_scalar("SELECT version()").fetch_one(&mut session).await?;
        let exists = match schema {
            Some(schema) => {
                sea_orm::sqlx::query_scalar::<_, bool>(
                    "SELECT EXISTS (SELECT 1 FROM pg_catalog.pg_namespace WHERE nspname = $1)",
                )
                .bind(schema)
                .fetch_one(&mut session)
                .await?
            }
            None => true,
        };
        Ok::<_, sea_orm::sqlx::Error>((version, exists))
    };
    let (version, exists) =
        asked.await.map_err(|e| Error::Db(DbErr::Query(sea_orm::RuntimeErr::SqlxError(e.into()))))?;
    record_connection(fs, Backend::Postgres, &version).await?;
    if !exists {
        let _ = session.close().await;
        let schema = schema.unwrap_or_default();
        return Err(Error::Config(format!(
            "the schema {schema} does not exist in {server}; create it (CREATE SCHEMA {schema}) or name one that exists"
        )));
    }
    Ok(session)
}

/// A connection pool to the application database. Cheap to clone.
#[derive(Debug, Clone)]
pub struct Db {
    conn: DatabaseConnection,
    backend: Backend,
    config: DbConfig,
    /// The gate the database was opened through. Connections opened later on its behalf are
    /// recorded through the same one.
    fs: Fs,
    /// Says when another process takes the database over (see [`Db::taken_over`]).
    takeover: Option<tokio::sync::watch::Receiver<bool>>,
    /// Lets work that keeps colliding with other work run alone (see [`Db::write`]).
    turns: std::sync::Arc<tokio::sync::RwLock<()>>,
}

impl Db {
    /// Opens the database. No schema changes are made until [`Db::migrate`] is called.
    ///
    /// A SQLite database is a file, and opening it creates it: the path must be one the
    /// filesystem gate lets the application write, which in safe mode means inside the data
    /// directory.
    ///
    /// When `MEDIARR_DB_CONNECT_LOG` names a file, every connection is recorded there as
    /// `<program>\t<engine>\t<version>`, with engine and version as the database server reports
    /// them. The verify script uses this to show which engine each test run really used.
    pub async fn connect(config: &DbConfig, fs: &Fs) -> Result<Self, Error> {
        let options = match config {
            DbConfig::Sqlite { path } => {
                // SQLite opens its files itself, by path, so the gate cannot do it for us. It
                // says where the file really is and refuses, in safe mode, a location from
                // which writing could reach a file outside the data directory.
                let real = fs.database_file(path)?;
                keep_database_private(fs, &real).await;
                // The location is handed over as a path, never inside a URL: a URL is decoded
                // before use, and `%2E%2E` in a file name would become `..`.
                let mut options = ConnectOptions::new("sqlite://unused?mode=rwc");
                options.map_sqlx_sqlite_opts(move |o| {
                    o.filename(&real)
                        .create_if_missing(true)
                        .journal_mode(SqliteJournalMode::Wal)
                        .synchronous(SqliteSynchronous::Normal)
                        .foreign_keys(true)
                        .busy_timeout(Duration::from_secs(30))
                });
                // One writer at a time is a property of SQLite; a small pool avoids lock churn.
                options.max_connections(8).min_connections(1);
                options
            }
            DbConfig::Postgres { url, schema } => {
                // One connection first, with a short wait: a server that cannot be reached
                // and a schema that is not there are reported as such, instead of as a pool
                // that ran out of time or a table that could not be created.
                use sea_orm::sqlx::Connection as _;
                let first = reach_postgres(url, schema.as_deref(), fs).await?;
                if let Err(e) = first.close().await {
                    tracing::debug!(error = %e, "the first connection to PostgreSQL did not close cleanly");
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
            // Statements are reported as debug records, without their values; the log settings
            // decide whether any of them is kept.
            .sqlx_logging(true)
            .sqlx_logging_level(log::LevelFilter::Debug)
            .connect_timeout(Duration::from_secs(15))
            .acquire_timeout(Duration::from_secs(30));
        let conn = Database::connect(options).await?;
        // Another process that takes the database over must find nothing still written to it
        // from here, so the pool is closed: nothing can be read either, and so nothing that
        // would change files is begun.
        let takeover = instance::takeover_of(config);
        if let Some(mut taken) = takeover.clone() {
            let pool = conn.clone();
            tokio::spawn(async move {
                if taken.wait_for(|taken| *taken).await.is_ok()
                    && let Err(error) = pool.close_by_ref().await
                {
                    tracing::warn!(%error, "the database connections did not close cleanly");
                }
            });
        }
        let db = Self {
            conn,
            backend: config.backend(),
            config: config.clone(),
            fs: fs.clone(),
            takeover,
            turns: Default::default(),
        };
        if connect_log().is_some() {
            let (engine, version) = db.server().await?;
            if engine != db.backend {
                return Err(Error::Config(format!(
                    "configured for {} but the server says it is {}",
                    db.backend.name(),
                    engine.name()
                )));
            }
            record_connection(fs, engine, &version).await?;
        }
        Ok(db)
    }

    /// The engine and version the database server reports about itself.
    pub async fn server(&self) -> Result<(Backend, String), Error> {
        // Asked of the server, not read from the configuration: `sqlite_version()` exists only
        // in SQLite, and PostgreSQL's `version()` starts with its name.
        let ask = |sql: &'static str| async move {
            let row = self
                .conn
                .query_one_raw(Statement::from_string(self.conn.get_database_backend(), sql))
                .await
                .ok()??;
            row.try_get::<String>("", "v").ok()
        };
        if let Some(version) = ask("SELECT sqlite_version() AS v").await {
            return Ok((Backend::Sqlite, version));
        }
        match ask("SELECT version() AS v").await {
            Some(version) if version.starts_with("PostgreSQL") => Ok((Backend::Postgres, version)),
            Some(version) => Err(Error::Config(format!("unsupported database server: {version}"))),
            None => Err(Error::Config("the database server did not answer a version query".into())),
        }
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
        // On PostgreSQL the tables a migration makes are marked as Mediarr's (see the backup
        // module): a schema may hold tables of others, which backups and restores leave alone.
        let postgres = self.backend == Backend::Postgres;
        let found = match postgres {
            true => Some(backup::record_table(&self.conn).await?),
            false => None,
        };
        self.conn.execute_unprepared(CREATE_SCHEMA_MIGRATION).await?;
        if let Some(found) = found {
            backup::claim_tables(&self.conn, found).await?;
        }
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
            let before = match postgres {
                true => Some(backup::tables_before(&txn).await.map_err(wrap)?),
                false => None,
            };
            migration.up(&SchemaManager::new(&txn)).await.map_err(wrap)?;
            if let Some(before) = &before {
                backup::mark_tables_made_since(&txn, before).await.map_err(wrap)?;
            }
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

    /// When a migration was applied to this database; `None` when it was not.
    pub async fn migrated_at(&self, name: &str) -> Result<Option<chrono::DateTime<chrono::Utc>>, Error> {
        let row = self
            .conn
            .query_one_raw(Statement::from_sql_and_values(
                self.db_backend(),
                match self.backend {
                    Backend::Sqlite => "SELECT applied_at FROM schema_migration WHERE name = ?",
                    Backend::Postgres => "SELECT applied_at FROM schema_migration WHERE name = $1",
                },
                [name.into()],
            ))
            .await?;
        let Some(row) = row else { return Ok(None) };
        Ok(chrono::DateTime::from_timestamp_micros(row.try_get::<i64>("", "applied_at")?))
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

    /// The same set without the migrations that are not named in `names`, order unchanged.
    pub fn only(mut self, names: &[String]) -> Self {
        self.list.retain(|m| names.iter().any(|n| n == m.name()));
        self
    }

    pub fn len(&self) -> usize {
        self.list.len()
    }

    pub fn is_empty(&self) -> bool {
        self.list.is_empty()
    }
}
