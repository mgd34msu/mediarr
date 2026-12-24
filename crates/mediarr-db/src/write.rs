//! The one way the application changes several rows together.
//!
//! Work that reads and then writes is only right if nothing else changes what it read before
//! it has written. On SQLite one writer runs at a time, so that holds by itself. On PostgreSQL
//! it does not: two requests that each check a rule and then write can both pass the check and
//! together break the rule. [`Db::write`] therefore runs the work at SERIALIZABLE isolation on
//! PostgreSQL, where the server refuses any outcome that no one-after-the-other order could
//! have produced, and runs the work again when it was the one refused.
//!
//! Nothing outside this crate can start a transaction any other way: `Db` has no public
//! `begin`, and clippy rejects SeaORM's own (see `clippy.toml`).

use std::future::Future;
use std::sync::Arc;
use std::time::Duration;

use sea_orm::{
    DatabaseTransaction, DbErr, IsolationLevel, RuntimeErr, SqliteTransactionMode, TransactionOptions,
    TransactionTrait,
};

use tokio::sync::{RwLockReadGuard, RwLockWriteGuard};

use crate::{Backend, Db};

/// How many times work is run before its failure is reported: the first run and the repeats
/// after the engine refused it for colliding with other work.
pub const WRITE_ATTEMPTS: u32 = 12;

/// How many times work on PostgreSQL is run beside other work. After that it runs alone: with
/// many writers at once the same work could lose every time, until its attempts are used up.
const ATTEMPTS_BESIDE_OTHERS: u32 = 3;

/// Held for one run of work on PostgreSQL. Only one process works on a database, so no other
/// work can collide with a run that has its turn alone.
enum Turn<'a> {
    Beside(#[expect(dead_code, reason = "held, never read")] RwLockReadGuard<'a, ()>),
    Alone(#[expect(dead_code, reason = "held, never read")] RwLockWriteGuard<'a, ()>),
}

/// The transaction handed to the work of [`Db::write`]. It is used like a connection
/// (`&*txn`); when the work is done it is committed or rolled back for it.
pub struct Txn(Arc<DatabaseTransaction>);

impl std::ops::Deref for Txn {
    type Target = DatabaseTransaction;

    fn deref(&self) -> &DatabaseTransaction {
        &self.0
    }
}

impl std::fmt::Debug for Txn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Txn")
    }
}

/// An error that work in a transaction can end with. The database error inside it, if there
/// is one, tells [`Db::write`] whether running the work again can help.
pub trait WriteError: From<DbErr> {
    fn database_error(&self) -> Option<&DbErr>;
}

impl WriteError for DbErr {
    fn database_error(&self) -> Option<&DbErr> {
        Some(self)
    }
}

/// The engine's own code for a failure, when the failure came from the engine: an SQLSTATE on
/// PostgreSQL, a result code on SQLite.
pub fn engine_code(error: &DbErr) -> Option<String> {
    let (DbErr::Conn(runtime) | DbErr::Exec(runtime) | DbErr::Query(runtime)) = error else {
        return None;
    };
    match runtime {
        RuntimeErr::SqlxError(error) => error.as_database_error()?.code().map(|code| code.into_owned()),
        _ => None,
    }
}

/// Whether the engine refused the work only because of other work going on at the same time,
/// so that the same work may well succeed when it is run again.
pub fn is_collision(backend: Backend, error: &DbErr) -> bool {
    let Some(code) = engine_code(error) else { return false };
    match backend {
        // serialization_failure and deadlock_detected.
        Backend::Postgres => matches!(code.as_str(), "40001" | "40P01"),
        // SQLITE_BUSY and SQLITE_LOCKED with their extended forms: the low byte is the code.
        Backend::Sqlite => code.parse::<u32>().is_ok_and(|code| matches!(code & 0xff, 5 | 6)),
    }
}

/// An update that had to change `expected` rows and changed another number of them is a
/// failure, never a silent success: the rows it was meant for were not there.
pub fn expect_rows(affected: u64, expected: u64, what: &str) -> Result<(), DbErr> {
    if affected == expected {
        return Ok(());
    }
    Err(DbErr::Custom(format!("{what}: {expected} rows had to change, {affected} did")))
}

/// How long to wait before run number `attempt + 1`: longer each time, and never the same for
/// two pieces of work that collided with each other.
fn pause(attempt: u32) -> Duration {
    let base = 2u64.pow(attempt.min(6)) * 2;
    let spread = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| u64::from(d.subsec_nanos()))
        .unwrap_or(0)
        % (base + 1);
    Duration::from_millis(base + spread)
}

impl Db {
    async fn begin(&self) -> Result<DatabaseTransaction, DbErr> {
        let options = match self.backend {
            // The write lock is taken at the start, waiting its turn. A transaction that
            // started by reading and only later wrote would be refused at once, without
            // waiting, whenever another writer got in between.
            Backend::Sqlite => TransactionOptions {
                sqlite_transaction_mode: Some(SqliteTransactionMode::Immediate),
                ..Default::default()
            },
            Backend::Postgres => TransactionOptions {
                isolation_level: Some(IsolationLevel::Serializable),
                ..Default::default()
            },
        };
        self.conn.begin_with_options(options).await
    }

    /// Runs `work` in a transaction: committed when it succeeds, rolled back when it fails.
    ///
    /// Everything the work reads and writes must go through the transaction it is given. On
    /// PostgreSQL the transaction is SERIALIZABLE; on SQLite it holds the write lock from the
    /// start. When the engine refuses the work because it collided with other work
    /// (PostgreSQL: serialization failure or deadlock; SQLite: busy), the whole of it is run
    /// again, up to [`WRITE_ATTEMPTS`] times with a growing pause, and from the fourth time on
    /// with no other work beside it. The work must therefore do nothing but database work that a
    /// rollback undoes; what follows from it (events, files) belongs after this returns. It must
    /// not call this again either: on both engines the inner call could wait for the outer one.
    pub async fn write<T, E, F, Fut>(&self, work: F) -> Result<T, E>
    where
        E: WriteError,
        F: Fn(Txn) -> Fut,
        Fut: Future<Output = Result<T, E>>,
    {
        let mut attempt = 0;
        loop {
            attempt += 1;
            let again = |error: &DbErr| attempt < WRITE_ATTEMPTS && is_collision(self.backend, error);
            // Until the end of this run; the pause after it is made without.
            let turn = match self.backend {
                Backend::Sqlite => None,
                Backend::Postgres if attempt <= ATTEMPTS_BESIDE_OTHERS => {
                    Some(Turn::Beside(self.turns.read().await))
                }
                Backend::Postgres => Some(Turn::Alone(self.turns.write().await)),
            };
            let txn = match self.begin().await {
                Ok(txn) => Arc::new(txn),
                Err(error) if again(&error) => {
                    drop(turn);
                    tokio::time::sleep(pause(attempt)).await;
                    continue;
                }
                Err(error) => return Err(error.into()),
            };
            let outcome = work(Txn(txn.clone())).await;
            // The work is over, so the handle it was given is gone, unless it was put away
            // somewhere; then the transaction cannot be ended here and nothing of it is kept.
            let Ok(txn) = Arc::try_unwrap(txn) else {
                return Err(DbErr::Custom(
                    "work in a transaction kept the transaction after it ended; nothing was saved".into(),
                )
                .into());
            };
            match outcome {
                Ok(value) => match txn.commit().await {
                    Ok(()) => return Ok(value),
                    Err(error) if again(&error) => {}
                    Err(error) => return Err(error.into()),
                },
                Err(error) => {
                    // A transaction that is merely dropped is not rolled back until the pool
                    // hands its connection out again; until then it keeps its locks.
                    if let Err(rollback) = txn.rollback().await {
                        tracing::warn!(error = %rollback, "a failed transaction could not be rolled back cleanly");
                    }
                    if !error.database_error().is_some_and(again) {
                        return Err(error);
                    }
                }
            }
            drop(turn);
            tracing::debug!(attempt, "a transaction collided with another and is run again");
            tokio::time::sleep(pause(attempt)).await;
        }
    }
}
