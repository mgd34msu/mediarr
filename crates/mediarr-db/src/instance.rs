//! What ties a database to one running application and to safe mode.
//!
//! Two things are kept here because they are properties of the data, not of the directory a
//! process happens to be started in:
//!
//! - the safe-mode mark. Data imported from real installs is marked in the database itself,
//!   in a table of its own, so the mark is there whichever data directory the database is
//!   opened from and travels with every backup of it;
//! - the instance lock. One process at a time works on a database: a SQLite file is locked
//!   through a lock file beside it, a PostgreSQL schema through an advisory lock that the
//!   server holds for as long as the locking session lives.

use std::path::PathBuf;
use std::time::Duration;

use mediarr_fs::{FileLock, Fs};
use sea_orm::sqlx::Connection as _;
use sea_orm::sqlx::postgres::PgConnection;
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, DbErr, Statement};
use sea_orm_migration::prelude::*;
use sea_orm_migration::schema::{big_integer, integer};

use crate::{Backend, Db, DbConfig, Error};

/// The table that holds the safe-mode mark: one row when the data is marked, none when it is
/// not.
pub const SAFE_MODE_TABLE: &str = "safe_mode_mark";

/// The migration that creates [`SAFE_MODE_TABLE`]. The application's core puts it in its list;
/// it is defined here, beside the statements that read and write the table.
#[derive(Debug)]
pub struct SafeModeMark;

impl MigrationName for SafeModeMark {
    fn name(&self) -> &str {
        "core_0007_safe_mode_mark"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for SafeModeMark {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table(SAFE_MODE_TABLE)
                .col(integer("id").primary_key())
                .col(big_integer("marked_at"))
                .to_owned(),
        )
        .await
    }
}

fn db_backend(backend: Backend) -> DbBackend {
    match backend {
        Backend::Sqlite => DbBackend::Sqlite,
        Backend::Postgres => DbBackend::Postgres,
    }
}

async fn marked_in(conn: &DatabaseConnection, backend: Backend) -> Result<bool, Error> {
    let exists = match backend {
        Backend::Sqlite => "SELECT 1 AS found FROM sqlite_master WHERE type = 'table' AND name = 'safe_mode_mark'",
        Backend::Postgres => {
            "SELECT 1 AS found FROM pg_catalog.pg_class c \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             WHERE n.nspname = current_schema() AND c.relkind = 'r' AND c.relname = 'safe_mode_mark'"
        }
    };
    let backend = db_backend(backend);
    // A database from before the table existed, or a new one, carries no mark.
    if conn.query_one_raw(Statement::from_string(backend, exists)).await?.is_none() {
        return Ok(false);
    }
    let row =
        conn.query_one_raw(Statement::from_string(backend, "SELECT id FROM safe_mode_mark LIMIT 1")).await?;
    Ok(row.is_some())
}

/// Whether the database `config` names carries the safe-mode mark, read before anything else
/// is done with it. Nothing is created or changed: a SQLite file that does not exist yet is
/// simply not marked.
pub async fn safe_mode_marked(config: &DbConfig, fs: &Fs) -> Result<bool, Error> {
    let options = match config {
        DbConfig::Sqlite { path } => {
            let real = fs.database_file(path)?;
            if !fs.exists(&real).await {
                return Ok(false);
            }
            let mut options = ConnectOptions::new("sqlite://unused");
            options.map_sqlx_sqlite_opts(move |o| {
                o.filename(&real).create_if_missing(false).foreign_keys(true).busy_timeout(Duration::from_secs(30))
            });
            options
        }
        DbConfig::Postgres { url, schema } => {
            let mut options = ConnectOptions::new(url.clone());
            if let Some(schema) = schema {
                if !crate::is_plain_identifier(schema) {
                    return Err(Error::Config(format!("schema name {schema:?} must be letters, digits and _")));
                }
                options.set_schema_search_path(schema.clone());
            }
            options.set_application_name("mediarr");
            options
        }
    };
    let mut options = options;
    options
        .max_connections(1)
        .min_connections(0)
        .sqlx_logging(false)
        .connect_timeout(Duration::from_secs(15))
        .acquire_timeout(Duration::from_secs(30));
    let conn = Database::connect(options).await?;
    let marked = marked_in(&conn, config.backend()).await;
    if let Err(e) = conn.close().await {
        tracing::warn!(error = %e, "the connection that read the safe-mode mark did not close cleanly");
    }
    marked
}

impl Db {
    /// Whether this database carries the safe-mode mark.
    pub async fn safe_mode_marked(&self) -> Result<bool, Error> {
        marked_in(&self.conn, self.backend).await
    }

    /// Marks the data in this database as imported from real installs. The mark stays for
    /// good; marking twice changes nothing. The table must exist, which it does once the
    /// migrations have run.
    pub async fn mark_safe_mode(&self) -> Result<(), Error> {
        let sql = match self.backend {
            Backend::Sqlite => {
                "INSERT INTO safe_mode_mark (id, marked_at) VALUES (1, ?) ON CONFLICT (id) DO NOTHING"
            }
            Backend::Postgres => {
                "INSERT INTO safe_mode_mark (id, marked_at) VALUES (1, $1) ON CONFLICT (id) DO NOTHING"
            }
        };
        self.conn
            .execute_raw(Statement::from_sql_and_values(
                self.db_backend(),
                sql,
                [chrono::Utc::now().timestamp_micros().into()],
            ))
            .await?;
        Ok(())
    }

    /// Takes the safe-mode mark out of this database, and says whether there was one.
    ///
    /// This is the database half of the `lift-safe-mode` command, which the user runs on a
    /// stopped application. Nothing in the running application may call it.
    pub async fn lift_safe_mode_mark(&self) -> Result<bool, Error> {
        if !self.safe_mode_marked().await? {
            return Ok(false);
        }
        self.conn
            .execute_raw(Statement::from_string(self.db_backend(), "DELETE FROM safe_mode_mark"))
            .await?;
        Ok(true)
    }
}

/// Proof that this process is the one working on a database. Dropping it, or the end of the
/// process however it comes, lets the next one in.
pub struct InstanceLock {
    held: Held,
}

enum Held {
    File(FileLock),
    // Never read again: the session it is must stay open, and closes when this is dropped.
    Session(Box<PgConnection>),
}

impl std::fmt::Debug for InstanceLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.held {
            Held::File(lock) => write!(f, "InstanceLock({})", lock.path().display()),
            Held::Session(_) => f.write_str("InstanceLock(advisory lock)"),
        }
    }
}

/// The file beside a SQLite database that is locked while a process works on it.
pub fn sqlite_lock_file(database: &std::path::Path) -> PathBuf {
    let mut name = database.as_os_str().to_owned();
    name.push(".lock");
    PathBuf::from(name)
}

/// The key of the advisory lock for a schema: the same for every process that names the
/// schema, different for different schemas. (FNV-1a, which needs no table and never changes.)
fn advisory_key(schema: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in b"mediarr instance: ".iter().chain(schema.as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash as i64
}

/// Makes this process the one that works on the database `config` names, or fails with
/// [`Error::InUse`] when another process already is. Nothing in the database is read or
/// changed. Call it before anything else touches the database, and keep what it returns for
/// as long as the database is in use.
pub async fn lock_instance(config: &DbConfig, fs: &Fs) -> Result<InstanceLock, Error> {
    match config {
        DbConfig::Sqlite { path } => {
            let real = fs.database_file(path)?;
            let lock = sqlite_lock_file(&real);
            match fs.lock_exclusive(&lock).await {
                Ok(held) => Ok(InstanceLock { held: Held::File(held) }),
                Err(e) if e.io_kind() == Some(std::io::ErrorKind::WouldBlock) => Err(Error::InUse(format!(
                    "the database {} is in use by another Mediarr process (its lock file {} is held)",
                    real.display(),
                    lock.display()
                ))),
                Err(e) => Err(e.into()),
            }
        }
        DbConfig::Postgres { url, schema } => {
            if let Some(schema) = schema
                && !crate::is_plain_identifier(schema)
            {
                return Err(Error::Config(format!("schema name {schema:?} must be letters, digits and _")));
            }
            let connecting = PgConnection::connect(url);
            let mut session = tokio::time::timeout(Duration::from_secs(15), connecting)
                .await
                .map_err(|_| Error::Config("the PostgreSQL server did not answer within 15 seconds".into()))?
                .map_err(|e| Error::Db(DbErr::Conn(sea_orm::RuntimeErr::SqlxError(e.into()))))?;
            let run = |e: sea_orm::sqlx::Error| Error::Db(DbErr::Query(sea_orm::RuntimeErr::SqlxError(e.into())));
            let schema = match schema {
                Some(schema) => schema.clone(),
                // The schema new tables go to when none is configured.
                None => sea_orm::sqlx::query_scalar::<_, Option<String>>("SELECT current_schema()::text")
                    .fetch_one(&mut session)
                    .await
                    .map_err(run)?
                    .unwrap_or_else(|| "public".to_string()),
            };
            let taken: bool = sea_orm::sqlx::query_scalar("SELECT pg_try_advisory_lock($1)")
                .bind(advisory_key(&schema))
                .fetch_one(&mut session)
                .await
                .map_err(run)?;
            if !taken {
                let _ = session.close().await;
                return Err(Error::InUse(format!(
                    "the PostgreSQL schema {schema} of {} is in use by another Mediarr process",
                    config.describe()
                )));
            }
            Ok(InstanceLock { held: Held::Session(Box::new(session)) })
        }
    }
}

impl InstanceLock {
    /// Lets go of the database, in order: the PostgreSQL session is closed properly, where
    /// dropping it would merely cut the connection.
    pub async fn release(self) {
        match self.held {
            Held::File(lock) => drop(lock),
            Held::Session(session) => {
                if let Err(e) = session.close().await {
                    tracing::warn!(error = %e, "the session holding the instance lock did not close cleanly");
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_schema_has_a_key_of_its_own_that_never_changes() {
        assert_eq!(advisory_key("public"), advisory_key("public"));
        assert_ne!(advisory_key("public"), advisory_key("mediarr"));
        assert_ne!(advisory_key("a"), advisory_key("b"));
        // Written down: a later version must compute the same key, or two versions could run
        // on one schema at once.
        assert_eq!(advisory_key("public"), 6_685_545_836_516_781_117);
    }

    #[test]
    fn the_lock_file_sits_beside_the_database() {
        assert_eq!(
            sqlite_lock_file(std::path::Path::new("/data/mediarr.db")),
            PathBuf::from("/data/mediarr.db.lock")
        );
    }
}
