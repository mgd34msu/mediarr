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
//!   server holds for as long as the locking session lives. That session ends when the server
//!   restarts or the connection drops, so it is looked at every few seconds and the lock is
//!   taken again. A process that finds another one holding it stops using the database.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::Duration;

use mediarr_fs::{FileLock, Fs};
use sea_orm::sqlx::Connection as _;
use sea_orm::sqlx::postgres::PgConnection;
use sea_orm::{ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, DbErr, Statement};
use sea_orm_migration::prelude::*;
use sea_orm_migration::schema::{big_integer, integer};
use tokio::sync::{oneshot, watch};

use crate::{Backend, Db, DbConfig, Error};

/// How often the session that holds the advisory lock is looked at, and how long it is given
/// to answer.
const CHECK_EVERY: Duration = Duration::from_secs(5);
const ANSWER_WITHIN: Duration = Duration::from_secs(10);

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
        Backend::Sqlite => {
            "SELECT 1 AS found FROM sqlite_master WHERE type = 'table' AND name = 'safe_mode_mark'"
        }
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
                o.filename(&real)
                    .create_if_missing(false)
                    .foreign_keys(true)
                    .busy_timeout(Duration::from_secs(30))
            });
            options
        }
        DbConfig::Postgres { url, schema } => {
            let mut options = ConnectOptions::new(url.clone());
            if let Some(schema) = schema {
                if !crate::is_plain_identifier(schema) {
                    return Err(Error::Config(format!(
                        "schema name {schema:?} must be letters, digits and _"
                    )));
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
    let marked = async {
        if crate::connect_log().is_some() {
            let opened = Db {
                conn: conn.clone(),
                backend: config.backend(),
                config: config.clone(),
                fs: fs.clone(),
                takeover: None,
                turns: Default::default(),
            };
            let (engine, version) = opened.server().await?;
            crate::record_connection(fs, engine, &version).await?;
        }
        marked_in(&conn, config.backend()).await
    }
    .await;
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
    /// The session that holds the advisory lock is kept by the task that looks after it,
    /// which closes it when `release` is sent or dropped.
    Session {
        release: oneshot::Sender<()>,
        keeper: tokio::task::JoinHandle<()>,
    },
}

impl std::fmt::Debug for InstanceLock {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match &self.held {
            Held::File(lock) => write!(f, "InstanceLock({})", lock.path().display()),
            Held::Session { .. } => f.write_str("InstanceLock(advisory lock)"),
        }
    }
}

/// For every PostgreSQL database this process holds the lock of: whether another process has
/// taken it over. The sender goes when the lock is let go.
static WATCHED: Mutex<Vec<(DbConfig, watch::Receiver<bool>)>> = Mutex::new(Vec::new());

/// Says when another process has taken over the database `config` names; `None` when this
/// process does not hold a lock that could be lost that way.
pub(crate) fn takeover_of(config: &DbConfig) -> Option<watch::Receiver<bool>> {
    let watched = WATCHED.lock().unwrap_or_else(|e| e.into_inner());
    watched.iter().rev().find(|(held, _)| held == config).map(|(_, taken)| taken.clone())
}

/// The session that holds the advisory lock of one schema.
struct Session {
    connection: PgConnection,
    /// Its process on the server and when that began, which tell it apart from every other.
    server_process: Option<(i32, String)>,
}

impl Session {
    async fn of(mut connection: PgConnection) -> Self {
        let server_process = sea_orm::sqlx::query_as::<_, (i32, String)>(
            "SELECT pid, backend_start::text FROM pg_stat_activity WHERE pid = pg_backend_pid()",
        )
        .fetch_one(&mut connection)
        .await
        .ok();
        Self { connection, server_process }
    }

    async fn answers(&mut self) -> bool {
        let asked = sea_orm::sqlx::query_scalar::<_, i32>("SELECT 1").fetch_one(&mut self.connection);
        matches!(tokio::time::timeout(ANSWER_WITHIN, asked).await, Ok(Ok(_)))
    }
}

/// What became of the attempt to take a lost lock again.
enum Again {
    Held(Box<Session>),
    /// Another process has it.
    Taken,
    NotYet(String),
}

async fn try_lock(connection: &mut PgConnection, key: i64) -> Result<bool, sea_orm::sqlx::Error> {
    sea_orm::sqlx::query_scalar("SELECT pg_try_advisory_lock($1)").bind(key).fetch_one(connection).await
}

/// Takes the lock of `key` on a new session. `lost` is the session that had it.
async fn take_again(url: &str, key: i64, lost: Option<&(i32, String)>) -> Again {
    let asked = async {
        let mut connection = PgConnection::connect(url).await?;
        if try_lock(&mut connection, key).await? {
            return Ok(Again::Held(Box::new(Session::of(connection).await)));
        }
        // After a cut in the network the server may not have noticed yet that the old
        // session is gone. That one is this process's own, and is ended.
        let holder = sea_orm::sqlx::query_as::<_, (i32, String)>(
            "SELECT a.pid, a.backend_start::text FROM pg_locks l JOIN pg_stat_activity a ON a.pid = l.pid \
             WHERE l.locktype = 'advisory' AND l.granted AND l.objsubid = 1 \
             AND l.database = (SELECT oid FROM pg_database WHERE datname = current_database()) \
             AND ((l.classid::bigint << 32) | l.objid::bigint) = $1",
        )
        .bind(key)
        .fetch_optional(&mut connection)
        .await?;
        let found = match holder {
            Some(holder) if Some(&holder) == lost => {
                sea_orm::sqlx::query("SELECT pg_terminate_backend($1)")
                    .bind(holder.0)
                    .execute(&mut connection)
                    .await?;
                Again::NotYet("the server still held the old session".to_string())
            }
            Some(_) => Again::Taken,
            None => Again::NotYet("the lock was let go just now".to_string()),
        };
        let _ = connection.close().await;
        Ok::<_, sea_orm::sqlx::Error>(found)
    };
    match tokio::time::timeout(ANSWER_WITHIN, asked).await {
        Ok(Ok(found)) => found,
        Ok(Err(error)) => Again::NotYet(error.to_string()),
        Err(_) => Again::NotYet("the server did not answer".to_string()),
    }
}

/// Holds the advisory lock until `release` says to let it go, taking it again whenever its
/// session is lost. Sends on `taken` when another process has it.
async fn keep_lock(
    mut session: Session,
    url: String,
    schema: String,
    mut release: oneshot::Receiver<()>,
    taken: watch::Sender<bool>,
) {
    let key = advisory_key(&schema);
    loop {
        tokio::select! {
            _ = &mut release => break,
            () = tokio::time::sleep(CHECK_EVERY) => {}
        }
        if session.answers().await {
            continue;
        }
        tracing::warn!(%schema, "the database session that keeps a second Mediarr out is gone; taking the lock again");
        let again = loop {
            match take_again(&url, key, session.server_process.as_ref()).await {
                Again::NotYet(why) => tracing::debug!(%why, "the database lock is not taken yet"),
                other => break other,
            }
            tokio::select! {
                _ = &mut release => return,
                () = tokio::time::sleep(CHECK_EVERY) => {}
            }
        };
        match again {
            Again::Held(held) => {
                session = *held;
                tracing::info!(%schema, "the database lock is held again");
            }
            _ => {
                tracing::error!(
                    %schema,
                    "another Mediarr process works on this database now. This one stops using it, so that the two do not change one library: stop one of them and start the other again"
                );
                let _ = taken.send(true);
                // Stays until the application lets go, so that the news stays readable.
                let _ = release.await;
                return;
            }
        }
    }
    if let Err(e) = session.connection.close().await {
        tracing::warn!(error = %e, "the session holding the instance lock did not close cleanly");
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
            let mut session = crate::reach_postgres(url, schema.as_deref(), fs).await?;
            let run =
                |e: sea_orm::sqlx::Error| Error::Db(DbErr::Query(sea_orm::RuntimeErr::SqlxError(e.into())));
            let schema = match schema {
                Some(schema) => schema.clone(),
                // The schema new tables go to when none is configured.
                None => sea_orm::sqlx::query_scalar::<_, Option<String>>("SELECT current_schema()::text")
                    .fetch_one(&mut session)
                    .await
                    .map_err(run)?
                    .unwrap_or_else(|| "public".to_string()),
            };
            if !try_lock(&mut session, advisory_key(&schema)).await.map_err(run)? {
                let _ = session.close().await;
                return Err(Error::InUse(format!(
                    "the PostgreSQL schema {schema} of {} is in use by another Mediarr process",
                    config.describe()
                )));
            }
            let session = Session::of(session).await;
            let (release, released) = oneshot::channel();
            let (taken, watched) = watch::channel(false);
            WATCHED.lock().unwrap_or_else(|e| e.into_inner()).push((config.clone(), watched));
            let keeper = tokio::spawn(keep_lock(session, url.clone(), schema, released, taken));
            Ok(InstanceLock { held: Held::Session { release, keeper } })
        }
    }
}

impl Db {
    /// Returns when another process has taken over this database: the session that held the
    /// lock was lost and the other one got in first. From then on the connections of this
    /// `Db` are closed. Never returns for SQLite, or when this process holds no lock.
    pub async fn taken_over(&self) {
        if let Some(mut taken) = self.takeover.clone()
            && taken.wait_for(|taken| *taken).await.is_ok()
        {
            return;
        }
        std::future::pending().await
    }
}

impl InstanceLock {
    /// Lets go of the database, in order: the PostgreSQL session is closed properly, where
    /// dropping it would merely cut the connection.
    pub async fn release(self) {
        match self.held {
            Held::File(lock) => drop(lock),
            Held::Session { release, keeper } => {
                let _ = release.send(());
                if let Err(e) = keeper.await {
                    tracing::warn!(error = %e, "the session holding the instance lock did not close cleanly");
                }
            }
        }
    }
}
