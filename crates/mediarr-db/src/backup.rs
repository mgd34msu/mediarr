//! Whole-database copies, for backups and their restore.
//!
//! The two engines are copied in their own ways. A SQLite database is one file, so its copy is
//! a consistent snapshot of that file made by SQLite itself. A PostgreSQL database is copied as
//! rows: every table of the application's schema is read as JSON text, written by PostgreSQL
//! (`row_to_json`) and later read back by PostgreSQL (`json_populate_recordset`), so no value
//! passes through a conversion of ours.
//!
//! One thing does not survive that trip unaided. A `json` or `jsonb` column can hold the JSON
//! value `null`, which is not the same as holding nothing, and a row written as JSON shows
//! both as `null`. Such columns are therefore written inside a one-element array (`[null]`
//! for the JSON value, plain `null` for nothing) and taken out of it again on the way in.
//! Columns where that is not possible (arrays of JSON values, and types defined on top of
//! `json`) are refused by name instead of being copied wrongly.
//!
//! A PostgreSQL schema is not always Mediarr's alone: another application, or the person who
//! runs the server, may keep tables in it. Mediarr's tables are the ones its migrations made,
//! and each is marked as such when it is made, with a comment on the table (see
//! [`OWNED_MARK`]). An export reads only those, and an import empties, drops and loads only
//! those; every other table in the schema is left exactly as it is and is no reason to refuse.
//! A SQLite database is a file that is Mediarr's as a whole, and is copied and replaced as a
//! whole.
//!
//! A row copy would also lose the place each sequence has reached, which is what keeps the id
//! of a deleted row from being handed out again. A SQLite file holds that place itself (the
//! tables are made with `AUTOINCREMENT`). For PostgreSQL the export sends it along: the first
//! row of the migration record carries, under the key [`SEQUENCES_KEY`], the state of every
//! sequence that feeds a column of Mediarr's tables, and the import puts each sequence back
//! in that state.
//!
//! Everything here sends SQL written as text, which is why it lives in this crate. Table,
//! column and constraint names in that text come from the database's own catalog and are
//! always quoted; values travel as bound parameters. Nothing a caller passes in is ever made
//! part of a statement: a table name from a caller is only looked up among the catalog's names.

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicU8, Ordering};
use std::time::Duration;

use mediarr_fs::{Fs, Mutation};
use sea_orm::{
    AccessMode, ConnectOptions, ConnectionTrait, Database, DatabaseTransaction, DbBackend, DbErr,
    IsolationLevel, Statement, TransactionTrait,
};
use sea_orm_migration::SchemaManager;
use tokio::sync::mpsc;

use crate::{Backend, Db, Error, MigrationSet, SCHEMA_MIGRATION_TABLE, settle};

/// Rows fetched from PostgreSQL at a time while exporting a table.
const EXPORT_FETCH_ROWS: u32 = 500;

/// The comment a PostgreSQL table carries when a Mediarr migration made it. Tables are told
/// apart by this text, so it must never change, and it holds no quote character because it is
/// written into the statement that sets it.
pub(crate) const OWNED_MARK: &str = "Made by Mediarr: its backups hold this table and a restore replaces it.";

/// The key under which the first exported row of the migration record carries the state of
/// the sequences: an array with, for each sequence that feeds a column, `table`, `column`,
/// `last_value` and `is_called` as PostgreSQL keeps them. It is not a column, so loading the
/// row ignores it, and a copy made before sequences were carried simply does not have it.
pub(crate) const SEQUENCES_KEY: &str = "sequences";

/// The tables of the schema that carry [`OWNED_MARK`], by name. `$1` is the mark.
const OWNED_TABLES: &str = "SELECT c.relname::text AS name FROM pg_catalog.pg_class c \
     JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
     WHERE n.nspname = current_schema() AND c.relkind = 'r' \
       AND pg_catalog.obj_description(c.oid, 'pg_class') = $1 \
     ORDER BY c.relname";

/// Every table of the schema, whoever made it. `$1` is the mark.
const SCHEMA_TABLES: &str = "SELECT c.oid::bigint AS id, c.relname::text AS name, \
            COALESCE(pg_catalog.obj_description(c.oid, 'pg_class') = $1, FALSE) AS marked, \
            pg_catalog.pg_has_role(c.relowner, 'USAGE') AS held \
     FROM pg_catalog.pg_class c \
     JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
     WHERE n.nspname = current_schema() AND c.relkind = 'r' \
     ORDER BY c.relname";

/// A table of the schema the connection works in.
struct SchemaTable {
    /// The number PostgreSQL knows the table by. A table that is dropped and made again
    /// under the same name has a new one.
    id: i64,
    name: String,
    /// Carries [`OWNED_MARK`].
    marked: bool,
    /// Belongs to the role of this connection, which may therefore mark it.
    held: bool,
}

async fn schema_tables<C: ConnectionTrait>(conn: &C) -> Result<Vec<SchemaTable>, DbErr> {
    let rows = conn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            SCHEMA_TABLES,
            [OWNED_MARK.into()],
        ))
        .await?;
    rows.into_iter()
        .map(|row| {
            Ok(SchemaTable {
                id: row.try_get("", "id")?,
                name: row.try_get("", "name")?,
                marked: row.try_get("", "marked")?,
                held: row.try_get("", "held")?,
            })
        })
        .collect()
}

async fn mark<C: ConnectionTrait>(conn: &C, table: &str) -> Result<(), DbErr> {
    // A comment cannot be sent as a bound value; the mark is a constant without a quote in it.
    conn.execute_unprepared(&format!("COMMENT ON TABLE {} IS '{OWNED_MARK}'", quoted(table))).await.map(drop)
}

/// The tables that exist in the PostgreSQL schema right now, to compare against later with
/// [`mark_tables_made_since`].
pub(crate) async fn tables_before<C: ConnectionTrait>(conn: &C) -> Result<BTreeSet<i64>, DbErr> {
    Ok(schema_tables(conn).await?.into_iter().map(|t| t.id).collect())
}

/// Marks as Mediarr's every table of the PostgreSQL schema that was not there `before`. Run
/// in the transaction of a migration, right after it, this marks what the migration made: a
/// table it made under a name that was in use before is new all the same, and a table it
/// only renamed keeps the mark it had.
pub(crate) async fn mark_tables_made_since<C: ConnectionTrait>(
    conn: &C,
    before: &BTreeSet<i64>,
) -> Result<(), DbErr> {
    for table in schema_tables(conn).await? {
        if !before.contains(&table.id) && !table.marked {
            mark(conn, &table.name).await?;
        }
    }
    Ok(())
}

/// What a PostgreSQL schema says about the migration record table before migrations run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RecordTable {
    /// There is none: nothing of Mediarr's is in the schema yet.
    Absent,
    /// It is there and marked.
    Marked,
    /// It is there without a mark: the schema was made before tables were marked.
    Unmarked,
}

pub(crate) async fn record_table<C: ConnectionTrait>(conn: &C) -> Result<RecordTable, DbErr> {
    let tables = schema_tables(conn).await?;
    Ok(match tables.iter().find(|t| t.name == SCHEMA_MIGRATION_TABLE) {
        None => RecordTable::Absent,
        Some(table) if table.marked => RecordTable::Marked,
        Some(_) => RecordTable::Unmarked,
    })
}

/// Marks what is Mediarr's in a PostgreSQL schema once the migration record table exists,
/// given what was `found` before it was made sure of.
///
/// In a schema that had no record table, only that table is Mediarr's so far. A schema whose
/// record table has no mark was made by a version that did not mark tables and took every
/// table in the schema for its own; the tables that are there now, and that the role of this
/// connection owns, are marked once, and from then on only what migrations make is added.
pub(crate) async fn claim_tables<C: ConnectionTrait>(conn: &C, found: RecordTable) -> Result<(), DbErr> {
    match found {
        RecordTable::Marked => Ok(()),
        RecordTable::Absent => mark(conn, SCHEMA_MIGRATION_TABLE).await,
        RecordTable::Unmarked => {
            let mut claimed = Vec::new();
            for table in schema_tables(conn).await? {
                if table.held && !table.marked {
                    mark(conn, &table.name).await?;
                    claimed.push(table.name);
                }
            }
            tracing::info!(tables = ?claimed, "the tables of this schema were not yet marked as Mediarr's and are now");
            Ok(())
        }
    }
}

/// What a database holds: which migrations made its schema and how many rows each table has.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Contents {
    /// Names of the applied migrations, oldest first.
    pub migrations: Vec<String>,
    /// Row count of every table, the migration record table included.
    pub tables: BTreeMap<String, u64>,
}

/// One step of a PostgreSQL export, in the order it is sent.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Exported {
    /// The rows that follow belong to this table. Sent once per table, also for empty ones.
    Table(String),
    /// One row as a JSON object on a single line, as PostgreSQL wrote it: a key per column
    /// that takes a value, with `json` and `jsonb` values inside a one-element array. The
    /// first row of the migration record table has one more key, `sequences`, which holds the
    /// state of the sequences and is not a column.
    Row(String),
}

/// One step of a PostgreSQL import.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Incoming {
    /// Rows of one table, each a JSON object as [`Exported::Row`] carried it.
    Rows { table: String, rows: Vec<String> },
    /// Every row was delivered. Without this the import is abandoned and nothing changes, so
    /// a sender that fails halfway only has to stop sending.
    Done,
}

/// `name` as a quoted SQL identifier. Works for both engines.
pub(crate) fn quoted(name: &str) -> String {
    format!("\"{}\"", name.replace('"', "\"\""))
}

/// A JSON document without line breaks. PostgreSQL writes rows on one line, except that a
/// column of type `json` is copied as the text it was stored as, line breaks included. Those
/// can only stand between tokens, where they mean nothing, so they are dropped.
fn single_line(json: String) -> String {
    if !json.contains(['\n', '\r']) {
        return json;
    }
    let mut out = String::with_capacity(json.len());
    let (mut in_string, mut escaped) = (false, false);
    for c in json.chars() {
        if in_string {
            out.push(c);
            if escaped {
                escaped = false;
            } else if c == '\\' {
                escaped = true;
            } else if c == '"' {
                in_string = false;
            }
        } else if c == '"' {
            in_string = true;
            out.push(c);
        } else if c != '\n' && c != '\r' {
            out.push(c);
        }
    }
    out
}

/// Names of Mediarr's tables, sorted: every table of a SQLite file, and the tables of a
/// PostgreSQL schema that carry [`OWNED_MARK`].
async fn table_names<C: ConnectionTrait>(conn: &C, backend: Backend) -> Result<Vec<String>, Error> {
    let statement = match backend {
        Backend::Sqlite => Statement::from_string(
            DbBackend::Sqlite,
            "SELECT name FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite\\_%' ESCAPE '\\' ORDER BY name",
        ),
        Backend::Postgres => {
            Statement::from_sql_and_values(DbBackend::Postgres, OWNED_TABLES, [OWNED_MARK.into()])
        }
    };
    let rows = conn.query_all_raw(statement).await?;
    rows.into_iter().map(|r| r.try_get::<String>("", "name").map_err(Error::from)).collect()
}

async fn migration_names<C: ConnectionTrait>(conn: &C, backend: Backend) -> Result<Vec<String>, Error> {
    let dialect = match backend {
        Backend::Sqlite => DbBackend::Sqlite,
        Backend::Postgres => DbBackend::Postgres,
    };
    let rows = conn
        .query_all_raw(Statement::from_string(
            dialect,
            "SELECT name FROM schema_migration ORDER BY applied_at, name",
        ))
        .await?;
    rows.into_iter().map(|r| r.try_get::<String>("", "name").map_err(Error::from)).collect()
}

async fn contents_of<C: ConnectionTrait>(conn: &C, backend: Backend) -> Result<Contents, Error> {
    let dialect = match backend {
        Backend::Sqlite => DbBackend::Sqlite,
        Backend::Postgres => DbBackend::Postgres,
    };
    let names = table_names(conn, backend).await?;
    let migrations = if names.iter().any(|n| n == SCHEMA_MIGRATION_TABLE) {
        migration_names(conn, backend).await?
    } else {
        Vec::new()
    };
    let mut tables = BTreeMap::new();
    for name in names {
        let sql = format!("SELECT COUNT(*) AS n FROM {}", quoted(&name));
        let row = conn.query_one_raw(Statement::from_string(dialect, sql)).await?;
        let count = match row {
            Some(row) => row.try_get::<i64>("", "n")?,
            None => 0,
        };
        tables.insert(name, count.max(0) as u64);
    }
    Ok(Contents { migrations, tables })
}

/// A snapshot file is being written and its caller is waiting for it.
const COPYING: u8 = 0;
/// The file is complete and the caller has not been told yet.
const COMPLETE: u8 = 1;
/// The caller stopped waiting.
const ABANDONED: u8 = 2;
/// The caller knows about the file; it is the caller's from here on.
const HANDED_OVER: u8 = 3;

/// The caller's side of a snapshot in the making.
struct Waiting {
    state: Arc<AtomicU8>,
    fs: Fs,
    dest: std::path::PathBuf,
}

impl Drop for Waiting {
    fn drop(&mut self) {
        // Dropped while the copy runs: the copy removes the file when it ends. Dropped
        // between the copy's end and the caller hearing of it: nobody else knows the file
        // exists, so it is removed from here.
        if self.state.swap(ABANDONED, Ordering::SeqCst) == COMPLETE
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let (fs, dest) = (self.fs.clone(), self.dest.clone());
            runtime.spawn(async move { remove_snapshot(&fs, &dest).await });
        }
    }
}

async fn remove_snapshot(fs: &Fs, dest: &Path) {
    if let Err(error) = fs.remove_file(dest).await
        && error.io_kind() != Some(std::io::ErrorKind::NotFound)
    {
        tracing::warn!(%error, path = %dest.display(), "an unwanted snapshot could not be removed");
    }
}

impl Db {
    fn require(&self, needed: Backend, operation: &'static str) -> Result<(), Error> {
        if self.backend == needed {
            Ok(())
        } else {
            Err(Error::WrongEngine { operation, needs: needed, actual: self.backend })
        }
    }

    /// Names of the application's tables, sorted: every table of the SQLite file, or the
    /// tables that migrations made in the schema the PostgreSQL connection works in. The
    /// migration record table is one of them. A table that something else keeps in the same
    /// PostgreSQL schema is not.
    pub async fn tables(&self) -> Result<Vec<String>, Error> {
        table_names(&self.conn, self.backend).await
    }

    /// The applied migrations and the row count of every table, as they are right now. The
    /// counts are read one table after another, so under concurrent writes they are not a
    /// single moment's view; the copies made for backups count for themselves.
    pub async fn contents(&self) -> Result<Contents, Error> {
        contents_of(&self.conn, self.backend).await
    }

    /// Writes a consistent copy of the running SQLite database to `dest`, which must be an
    /// absolute path at which nothing exists yet. Other connections keep reading and writing
    /// meanwhile; the copy holds what was committed when it started.
    ///
    /// SQLite itself creates the file, so the filesystem gate is asked first: in safe mode a
    /// destination outside the data directory is refused before anything is written. If the
    /// copy fails, or the caller stops waiting for it, whatever was written is removed again
    /// (in the second case once SQLite has finished with the file).
    pub async fn sqlite_snapshot(&self, dest: &Path, fs: &Fs) -> Result<(), Error> {
        self.require(Backend::Sqlite, "a file snapshot")?;
        fs.check(Mutation::CreateFile, dest)?;
        // The connection reads names that start with `file:` as addresses with options of
        // their own. An absolute path never starts that way.
        if !dest.is_absolute() {
            return Err(Error::Config(format!(
                "the snapshot destination must be an absolute path: {}",
                dest.display()
            )));
        }
        let Some(dest_text) = dest.to_str() else {
            return Err(Error::Config(format!(
                "the snapshot destination is not valid UTF-8: {}",
                dest.display()
            )));
        };
        // SQLite would quietly fill an empty file that is already there, and would write
        // through a link; neither is a destination that "does not exist yet".
        match fs.symlink_metadata(dest).await {
            Ok(_) => return Err(Error::Exists(dest.to_path_buf())),
            Err(e) if e.io_kind() == Some(std::io::ErrorKind::NotFound) => {}
            Err(e) => return Err(e.into()),
        }
        // SQLite goes on copying even when the caller stops waiting, so the copy runs as a
        // task of its own that always sees its end, and whoever is left then removes a file
        // nobody waits for.
        let state = Arc::new(AtomicU8::new(COPYING));
        let waiting = Waiting { state: state.clone(), fs: fs.clone(), dest: dest.to_path_buf() };
        let copy = tokio::spawn({
            let conn = self.conn.clone();
            let fs = fs.clone();
            let dest = dest.to_path_buf();
            // The path is a bound value, not part of the statement, so no character in it can
            // end the string early or start a second statement.
            let statement = Statement::from_sql_and_values(
                DbBackend::Sqlite,
                "VACUUM INTO ?",
                [dest_text.to_string().into()],
            );
            async move {
                let outcome = conn.execute_raw(statement).await;
                let wanted = outcome.is_ok()
                    && state.compare_exchange(COPYING, COMPLETE, Ordering::SeqCst, Ordering::SeqCst).is_ok();
                if !wanted {
                    remove_snapshot(&fs, &dest).await;
                }
                outcome.map(drop)
            }
        });
        match copy.await {
            Ok(Ok(())) => {
                waiting.state.store(HANDED_OVER, Ordering::SeqCst);
                Ok(())
            }
            Ok(Err(error)) => Err(error.into()),
            Err(stopped) => {
                remove_snapshot(fs, dest).await;
                Err(Error::Db(DbErr::Custom(format!("the snapshot did not finish: {stopped}"))))
            }
        }
    }

    /// Reads every table of Mediarr's in the PostgreSQL schema and sends it to `out`: for each
    /// table, in name order, [`Exported::Table`] followed by one [`Exported::Row`] per row.
    /// Returns what was sent: the applied migrations and the number of rows of each table.
    /// Tables in the schema that no migration made are not read.
    ///
    /// The first row of the migration record also carries the state of every sequence that
    /// feeds a column, read once the export has its view of the tables, so no id in the rows
    /// is ahead of it.
    ///
    /// Everything is read in one repeatable-read transaction, so the tables fit together as
    /// they did at one moment, whatever is written meanwhile. Rows are fetched a few hundred
    /// at a time and `out` is a bounded channel, so a table is never held in memory as a
    /// whole. If the receiver goes away the export stops with [`Error::Abandoned`].
    pub async fn postgres_export(&self, out: mpsc::Sender<Exported>) -> Result<Contents, Error> {
        self.require(Backend::Postgres, "a row export")?;
        let txn = self
            .conn
            .begin_with_config(Some(IsolationLevel::RepeatableRead), Some(AccessMode::ReadOnly))
            .await?;
        let outcome = export_in(&txn, &out).await;
        settle(txn, outcome).await
    }

    /// Replaces the contents of every table of Mediarr's in the PostgreSQL schema with the
    /// rows received from `incoming`, in one transaction: either all of it happens or none of
    /// it.
    ///
    /// `expected` is what the rows are supposed to amount to. Its tables must be exactly
    /// Mediarr's tables, each must end up with exactly the stated number of rows, and the
    /// migration record table must end up naming exactly the stated migrations; otherwise
    /// the import fails. A table named by the sender that the schema does not have, or has
    /// but no migration made, is an error too.
    ///
    /// Tables in the schema that no migration made are not Mediarr's: they are not emptied,
    /// not dropped and not a reason to refuse, and their sequences stay where they are. A
    /// foreign key from such a table to one of Mediarr's is taken off for the load and put
    /// back afterwards, which fails the import, and changes nothing, if the loaded rows no
    /// longer satisfy it.
    ///
    /// When `rebuild` is given, Mediarr's tables are first dropped and made again by running
    /// those migrations, without recording them: the rows bring their own record. This is how
    /// a copy of an older schema is loaded; the migrations it lacks run at the next start.
    ///
    /// Foreign keys are dropped while the rows are loaded and created again afterwards, which
    /// checks every row, so tables can arrive in any order. Every sequence that feeds a column
    /// is then put in the state the rows carry for it, so that an id that was handed out before
    /// the copy was made is never handed out again, also when its row had been deleted by
    /// then. For a copy that carries no sequence state, which is every copy made before they
    /// were carried, the sequence continues just past the largest value the column holds, and
    /// the id of a row that was deleted from the top can come again.
    pub async fn postgres_import(
        &self,
        rebuild: Option<MigrationSet>,
        expected: &Contents,
        mut incoming: mpsc::Receiver<Incoming>,
    ) -> Result<(), Error> {
        self.require(Backend::Postgres, "a row import")?;
        let txn = self.conn.begin().await?;
        let outcome = import_in(&txn, rebuild, expected, &mut incoming).await;
        settle(txn, outcome).await
    }

    /// What the SQLite database file at `path` holds, read without changing the file or
    /// creating anything beside it. With `verify`, SQLite first checks the file's structure,
    /// which reads all of it. Fails with [`Error::Damaged`] when the file is not a usable
    /// SQLite database.
    ///
    /// Only an application that runs on SQLite has a use for this, and only there is it
    /// allowed: it opens a connection of its own to the file, which is recorded like every
    /// other connection when a connection record is kept.
    pub async fn sqlite_file_contents(&self, path: &Path, verify: bool) -> Result<Contents, Error> {
        self.require(Backend::Sqlite, "reading a database file")?;
        let file = path.to_path_buf();
        // The address is replaced by the path below; given this way, no character in the path is
        // read as part of an address.
        let mut options = ConnectOptions::new("sqlite::memory:");
        options.map_sqlx_sqlite_opts(move |o| {
            o.filename(&file)
                .in_memory(false)
                .shared_cache(false)
                .read_only(true)
                // Promises SQLite the file will not change, so it takes no locks and looks for no
                // write-ahead log: nothing is created next to the file.
                .immutable(true)
                .create_if_missing(false)
        });
        options
            .max_connections(1)
            .sqlx_logging(false)
            .connect_timeout(Duration::from_secs(15))
            .acquire_timeout(Duration::from_secs(30));
        let damaged = |reason: String| Error::Damaged { path: path.to_path_buf(), reason };
        let conn = Database::connect(options).await.map_err(|e| damaged(e.to_string()))?;
        let read = async {
            if crate::connect_log().is_some() {
                let version = conn
                    .query_one_raw(Statement::from_string(DbBackend::Sqlite, "SELECT sqlite_version() AS v"))
                    .await?
                    .map(|row| row.try_get::<String>("", "v"))
                    .transpose()?
                    .unwrap_or_default();
                crate::record_connection(&self.fs, Backend::Sqlite, &version).await?;
            }
            if verify {
                let rows = conn
                    .query_all_raw(Statement::from_string(DbBackend::Sqlite, "PRAGMA quick_check"))
                    .await
                    .map_err(|e| damaged(e.to_string()))?;
                let mut problems = Vec::new();
                for row in rows {
                    problems.push(row.try_get_by_index::<String>(0).map_err(|e| damaged(e.to_string()))?);
                }
                if problems != ["ok"] {
                    problems.truncate(5);
                    return Err(damaged(problems.join("; ")));
                }
            }
            contents_of(&conn, Backend::Sqlite).await.map_err(|e| match e {
                Error::Db(e) => damaged(e.to_string()),
                other => other,
            })
        };
        let contents = read.await;
        if let Err(e) = conn.close().await {
            tracing::warn!(error = %e, path = %path.display(), "a database file opened for inspection did not close cleanly");
        }
        contents
    }
}

async fn export_in(txn: &DatabaseTransaction, out: &mpsc::Sender<Exported>) -> Result<Contents, Error> {
    let names = table_names(txn, Backend::Postgres).await?;
    let migrations = if names.iter().any(|n| n == SCHEMA_MIGRATION_TABLE) {
        migration_names(txn, Backend::Postgres).await?
    } else {
        Vec::new()
    };
    let columns = stored_columns(txn).await?;
    // Read after the statements above gave this transaction its view of the tables: a
    // sequence is always read as it is now, so it is at or past every id in that view.
    let mut sequences = Some(sequence_states(txn).await?);
    let mut tables = BTreeMap::new();
    for name in names {
        let list: Vec<String> = columns
            .get(&name)
            .map(|columns| {
                columns
                    .iter()
                    .map(|c| match c.json {
                        true => format!(
                            "CASE WHEN {col} IS NULL THEN NULL ELSE json_build_array({col}) END AS {col}",
                            col = quoted(&c.name)
                        ),
                        false => quoted(&c.name),
                    })
                    .collect()
            })
            .unwrap_or_default();
        if list.is_empty() {
            return Err(Error::Unsupported(format!(
                "the table {name}, which has no column that takes a value,"
            )));
        }
        out.send(Exported::Table(name.clone())).await.map_err(|_| Error::Abandoned)?;
        // A cursor, so that the server hands the table over in pieces.
        txn.execute_unprepared(&format!(
            "DECLARE mediarr_export NO SCROLL CURSOR FOR SELECT row_to_json(x)::text AS r FROM (SELECT {} FROM {}) AS x",
            list.join(", "),
            quoted(&name)
        ))
        .await?;
        let mut count = 0u64;
        loop {
            let rows = txn
                .query_all_raw(Statement::from_string(
                    DbBackend::Postgres,
                    format!("FETCH FORWARD {EXPORT_FETCH_ROWS} FROM mediarr_export"),
                ))
                .await?;
            if rows.is_empty() {
                break;
            }
            for row in rows {
                let mut json = single_line(row.try_get::<String>("", "r")?);
                if name == SCHEMA_MIGRATION_TABLE
                    && let Some(states) = sequences.take()
                {
                    json = with_sequences(&json, &states).ok_or_else(|| {
                        Error::Mismatch(format!("PostgreSQL wrote a row of {name} that is not a JSON object"))
                    })?;
                }
                out.send(Exported::Row(json)).await.map_err(|_| Error::Abandoned)?;
                count += 1;
            }
        }
        txn.execute_unprepared("CLOSE mediarr_export").await?;
        tables.insert(name, count);
    }
    Ok(Contents { migrations, tables })
}

/// `row` with the state of the sequences added under [`SEQUENCES_KEY`]. `None` when `row` is
/// not a JSON object as PostgreSQL writes one.
fn with_sequences(row: &str, states: &str) -> Option<String> {
    let body = row.trim_end().strip_suffix('}')?.trim_end();
    if !body.starts_with('{') {
        return None;
    }
    let comma = if body.ends_with('{') { "" } else { "," };
    Some(format!("{body}{comma}\"{SEQUENCES_KEY}\":{states}}}"))
}

/// A sequence that feeds a column of one of Mediarr's tables.
struct OwnedSequence {
    schema: String,
    name: String,
    lowest: i64,
    highest: i64,
    /// What the sequence moves by. Negative for one that counts down.
    step: i64,
    table: String,
    column: String,
}

impl OwnedSequence {
    fn quoted(&self) -> String {
        format!("{}.{}", quoted(&self.schema), quoted(&self.name))
    }
}

/// The sequences that feed a column of Mediarr's tables, whether the column was declared
/// `serial` or as an identity. Sequences of other tables in the schema are not among them.
async fn owned_sequences(txn: &DatabaseTransaction) -> Result<Vec<OwnedSequence>, Error> {
    let rows = txn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT sn.nspname::text AS seq_schema, s.relname::text AS seq, q.seqmin AS lowest, \
                    q.seqmax AS highest, q.seqincrement AS step, \
                    t.relname::text AS tbl, a.attname::text AS col \
             FROM pg_catalog.pg_class s \
             JOIN pg_catalog.pg_sequence q ON q.seqrelid = s.oid \
             JOIN pg_catalog.pg_namespace sn ON sn.oid = s.relnamespace \
             JOIN pg_catalog.pg_depend d ON d.objid = s.oid \
               AND d.classid = 'pg_catalog.pg_class'::regclass \
               AND d.refclassid = 'pg_catalog.pg_class'::regclass \
               AND d.deptype IN ('a', 'i') \
             JOIN pg_catalog.pg_class t ON t.oid = d.refobjid \
             JOIN pg_catalog.pg_namespace n ON n.oid = t.relnamespace \
             JOIN pg_catalog.pg_attribute a ON a.attrelid = t.oid AND a.attnum = d.refobjsubid \
             WHERE s.relkind = 'S' AND t.relkind = 'r' AND n.nspname = current_schema() \
               AND pg_catalog.obj_description(t.oid, 'pg_class') = $1 \
             ORDER BY t.relname, a.attnum",
            [OWNED_MARK.into()],
        ))
        .await?;
    rows.into_iter()
        .map(|row| {
            Ok(OwnedSequence {
                schema: row.try_get("", "seq_schema")?,
                name: row.try_get("", "seq")?,
                lowest: row.try_get("", "lowest")?,
                highest: row.try_get("", "highest")?,
                step: row.try_get("", "step")?,
                table: row.try_get("", "tbl")?,
                column: row.try_get("", "col")?,
            })
        })
        .collect()
}

/// The state of every sequence of Mediarr's tables as a JSON array, each element written by
/// PostgreSQL: the table and column the sequence feeds, the value it holds and whether that
/// value has been handed out.
async fn sequence_states(txn: &DatabaseTransaction) -> Result<String, Error> {
    let mut states = Vec::new();
    for sequence in owned_sequences(txn).await? {
        let row = txn
            .query_one_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                format!(
                    "SELECT json_build_object('table', $1::text, 'column', $2::text, \
                            'last_value', last_value, 'is_called', is_called)::text AS state FROM {}",
                    sequence.quoted()
                ),
                [sequence.table.clone().into(), sequence.column.clone().into()],
            ))
            .await?;
        if let Some(row) = row {
            states.push(single_line(row.try_get::<String>("", "state")?));
        }
    }
    Ok(format!("[{}]", states.join(",")))
}

/// The state of a sequence: the value it holds, and whether that value has been handed out.
type SequenceState = (i64, bool);

/// The value a sequence in `state` hands out next.
fn next_value((value, called): SequenceState, step: i64) -> i128 {
    if called { i128::from(value) + i128::from(step) } else { i128::from(value) }
}

/// The state to put a sequence in after its table was loaded: the one the copy carries for
/// it, unless the column holds a value at or past what that state would hand out next (or
/// the copy carries none), in which case the sequence continues after the column's furthest
/// value. `furthest` is the column's largest value for a sequence that counts up and its
/// smallest for one that counts down. `None` leaves the sequence at its start.
fn state_after_load(
    sequence: &OwnedSequence,
    carried: Option<SequenceState>,
    furthest: Option<i64>,
) -> Option<SequenceState> {
    let up = sequence.step > 0;
    // A column that only holds values before the sequence's range does not move it, and one
    // that holds values past the range leaves it used up.
    let from_column = furthest
        .filter(|v| if up { *v >= sequence.lowest } else { *v <= sequence.highest })
        .map(|v| (v.clamp(sequence.lowest, sequence.highest), true));
    match (carried, from_column) {
        (Some(carried), Some(column)) => {
            let (ahead_of_carried, ahead_of_column) =
                (next_value(carried, sequence.step), next_value(column, sequence.step));
            let column_is_further =
                if up { ahead_of_column > ahead_of_carried } else { ahead_of_column < ahead_of_carried };
            Some(if column_is_further { column } else { carried })
        }
        (carried, column) => carried.or(column),
    }
}

/// A foreign key that has one of Mediarr's tables on at least one side.
struct ForeignKey {
    /// Schema and name of the table the constraint is on.
    schema: String,
    table: String,
    name: String,
    definition: String,
    /// The table the constraint is on is one of Mediarr's. When it is not, the constraint
    /// belongs to something else and points at one of Mediarr's tables.
    ours: bool,
}

impl ForeignKey {
    async fn drop_from(&self, txn: &DatabaseTransaction) -> Result<(), Error> {
        txn.execute_unprepared(&format!(
            "ALTER TABLE {}.{} DROP CONSTRAINT {}",
            quoted(&self.schema),
            quoted(&self.table),
            quoted(&self.name)
        ))
        .await?;
        Ok(())
    }

    /// Creating a foreign key checks every row against it.
    async fn add_to(&self, txn: &DatabaseTransaction) -> Result<(), Error> {
        txn.execute_unprepared(&format!(
            "ALTER TABLE {}.{} ADD CONSTRAINT {} {}",
            quoted(&self.schema),
            quoted(&self.table),
            quoted(&self.name),
            self.definition
        ))
        .await?;
        Ok(())
    }
}

/// The foreign keys on Mediarr's tables, and those that other tables, in any schema, have to
/// Mediarr's tables.
async fn foreign_keys(txn: &DatabaseTransaction) -> Result<Vec<ForeignKey>, Error> {
    let rows = txn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "WITH ours AS ( \
                 SELECT c.oid FROM pg_catalog.pg_class c \
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
                 WHERE n.nspname = current_schema() AND c.relkind = 'r' \
                   AND pg_catalog.obj_description(c.oid, 'pg_class') = $1 \
             ) \
             SELECT n.nspname::text AS sch, r.relname::text AS tbl, c.conname::text AS name, \
                    pg_catalog.pg_get_constraintdef(c.oid) AS def, \
                    c.conrelid IN (SELECT oid FROM ours) AS ours \
             FROM pg_catalog.pg_constraint c \
             JOIN pg_catalog.pg_class r ON r.oid = c.conrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = r.relnamespace \
             WHERE c.contype = 'f' \
               AND (c.conrelid IN (SELECT oid FROM ours) OR c.confrelid IN (SELECT oid FROM ours)) \
             ORDER BY n.nspname, r.relname, c.conname",
            [OWNED_MARK.into()],
        ))
        .await?;
    rows.into_iter()
        .map(|row| {
            Ok(ForeignKey {
                schema: row.try_get("", "sch")?,
                table: row.try_get("", "tbl")?,
                name: row.try_get("", "name")?,
                definition: row.try_get("", "def")?,
                ours: row.try_get("", "ours")?,
            })
        })
        .collect()
}

/// A column that takes a value on insert.
struct StoredColumn {
    name: String,
    /// Of type `json` or `jsonb`: travels inside a one-element array.
    json: bool,
}

/// The columns of each of Mediarr's tables that take a value on insert, in table order.
/// Columns computed from others are left out: PostgreSQL fills them in and refuses a value
/// for them. Tables that are not Mediarr's are not looked at, so a column of theirs that
/// could not be copied is no obstacle.
async fn stored_columns(txn: &DatabaseTransaction) -> Result<BTreeMap<String, Vec<StoredColumn>>, Error> {
    let rows = txn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            // `kind` follows a type defined on top of another down to the type underneath.
            "WITH RECURSIVE kind(oid, base) AS ( \
                 SELECT t.oid, t.oid FROM pg_catalog.pg_type t WHERE t.typtype <> 'd' \
               UNION ALL \
                 SELECT d.oid, k.base FROM pg_catalog.pg_type d JOIN kind k ON k.oid = d.typbasetype \
                 WHERE d.typtype = 'd' \
             ) \
             SELECT c.relname::text AS tbl, a.attname::text AS col, \
                    a.atttypid IN ('json'::regtype, 'jsonb'::regtype) AS json, \
                    a.atttypid NOT IN ('json'::regtype, 'jsonb'::regtype) \
                      AND k.base IN ('json'::regtype, 'jsonb'::regtype, 'json[]'::regtype, 'jsonb[]'::regtype) \
                      AS json_in_disguise \
             FROM pg_catalog.pg_attribute a \
             JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
             JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
             JOIN kind k ON k.oid = a.atttypid \
             WHERE n.nspname = current_schema() AND c.relkind = 'r' \
               AND pg_catalog.obj_description(c.oid, 'pg_class') = $1 \
               AND a.attnum > 0 AND NOT a.attisdropped AND a.attgenerated = '' \
             ORDER BY c.relname, a.attnum",
            [OWNED_MARK.into()],
        ))
        .await?;
    let mut columns: BTreeMap<String, Vec<StoredColumn>> = BTreeMap::new();
    for row in rows {
        let table: String = row.try_get("", "tbl")?;
        let name: String = row.try_get("", "col")?;
        if row.try_get::<bool>("", "json_in_disguise")? {
            // In such a column the JSON value `null` could not be told from no value.
            return Err(Error::Unsupported(format!(
                "the column {name} of the table {table}, an array of JSON values or a type defined on top of JSON,"
            )));
        }
        columns.entry(table).or_default().push(StoredColumn { name, json: row.try_get("", "json")? });
    }
    Ok(columns)
}

async fn import_in(
    txn: &DatabaseTransaction,
    rebuild: Option<MigrationSet>,
    expected: &Contents,
    incoming: &mut mpsc::Receiver<Incoming>,
) -> Result<(), Error> {
    // The statements below need every table to themselves. If something else holds one for
    // long, give up and change nothing rather than wait without end.
    txn.execute_unprepared("SET LOCAL lock_timeout = '60s'").await?;

    // Everything below acts on Mediarr's tables only: the ones that carry the mark. Foreign
    // keys that tables of others have to them come off first, so that Mediarr's tables can be
    // dropped and emptied, and go back on at the end, when they are checked against the
    // loaded rows.
    let from_outside: Vec<ForeignKey> = foreign_keys(txn).await?.into_iter().filter(|fk| !fk.ours).collect();
    for fk in &from_outside {
        fk.drop_from(txn).await?;
    }

    if let Some(migrations) = rebuild {
        let existing = table_names(txn, Backend::Postgres).await?;
        if !existing.is_empty() {
            // Without CASCADE: if something else still depends on one of these tables, a view
            // of someone's for one, it is not Mediarr's to drop, and the import ends here.
            let list: Vec<String> = existing.iter().map(|t| quoted(t)).collect();
            txn.execute_unprepared(&format!("DROP TABLE {}", list.join(", "))).await?;
        }
        let before = tables_before(txn).await?;
        txn.execute_unprepared(crate::CREATE_SCHEMA_MIGRATION).await?;
        for migration in migrations.list {
            let name = migration.name().to_string();
            migration
                .up(&SchemaManager::new(txn))
                .await
                .map_err(|source| Error::Migration { name, source })?;
        }
        mark_tables_made_since(txn, &before).await?;
    }

    let tables = table_names(txn, Backend::Postgres).await?;
    let present: BTreeSet<&str> = tables.iter().map(String::as_str).collect();
    let stated: BTreeSet<&str> = expected.tables.keys().map(String::as_str).collect();
    if let Some(extra) = stated.difference(&present).next() {
        if schema_tables(txn).await?.iter().any(|t| t.name == *extra) {
            return Err(Error::Mismatch(format!(
                "the table {extra} is in the schema but no Mediarr migration made it, so rows are not loaded into it"
            )));
        }
        return Err(Error::UnknownTable((*extra).to_string()));
    }
    if let Some(missing) = present.difference(&stated).next() {
        return Err(Error::Mismatch(format!("there are no rows for the table {missing}")));
    }

    let constraints: Vec<ForeignKey> = foreign_keys(txn).await?.into_iter().filter(|fk| fk.ours).collect();
    for fk in &constraints {
        fk.drop_from(txn).await?;
    }
    if !tables.is_empty() {
        let list: Vec<String> = tables.iter().map(|t| quoted(t)).collect();
        txn.execute_unprepared(&format!("TRUNCATE TABLE {}", list.join(", "))).await?;
    }

    let columns = stored_columns(txn).await?;
    let mut loaded: BTreeMap<String, u64> = tables.iter().map(|t| (t.clone(), 0)).collect();
    // The state the rows carry for each sequence, by the table and column it feeds.
    let mut carried: BTreeMap<(String, String), SequenceState> = BTreeMap::new();
    loop {
        match incoming.recv().await {
            Some(Incoming::Rows { table, rows }) => {
                // The name is only looked up; the statement is built from the catalog's own
                // spelling of it.
                let Some((name, cols)) = columns.get_key_value(&table) else {
                    return Err(Error::UnknownTable(table));
                };
                if rows.is_empty() {
                    continue;
                }
                let mut array = String::with_capacity(rows.iter().map(|r| r.len() + 1).sum::<usize>() + 2);
                array.push('[');
                for (i, row) in rows.iter().enumerate() {
                    if i > 0 {
                        array.push(',');
                    }
                    array.push_str(row);
                }
                array.push(']');
                // Looking for the key in the text first spares PostgreSQL reading the rows
                // twice when none of them can have it.
                if name == SCHEMA_MIGRATION_TABLE && rows.iter().any(|row| row.contains(SEQUENCES_KEY)) {
                    carried_sequence_states(txn, &array, &mut carried).await?;
                }
                let targets: Vec<String> = cols.iter().map(|c| quoted(&c.name)).collect();
                // A JSON value arrives inside a one-element array; `-> 0` takes it out, and
                // leaves a column that holds nothing as it is.
                let values: Vec<String> = cols
                    .iter()
                    .map(|c| match c.json {
                        true => format!("r.{} -> 0", quoted(&c.name)),
                        false => format!("r.{}", quoted(&c.name)),
                    })
                    .collect();
                let sql = format!(
                    "INSERT INTO {table} ({}) OVERRIDING SYSTEM VALUE \
                     SELECT {} FROM json_populate_recordset(NULL::{table}, $1::json) AS r",
                    targets.join(", "),
                    values.join(", "),
                    table = quoted(name),
                );
                let done = txn
                    .execute_raw(Statement::from_sql_and_values(DbBackend::Postgres, sql, [array.into()]))
                    .await?;
                if done.rows_affected() != rows.len() as u64 {
                    return Err(Error::Mismatch(format!(
                        "{} rows were sent for the table {name} but {} were stored",
                        rows.len(),
                        done.rows_affected()
                    )));
                }
                if let Some(count) = loaded.get_mut(name) {
                    *count += done.rows_affected();
                }
            }
            Some(Incoming::Done) => break,
            None => return Err(Error::Abandoned),
        }
    }
    for (table, count) in &loaded {
        let stated = expected.tables.get(table).copied().unwrap_or(0);
        if *count != stated {
            return Err(Error::Mismatch(format!(
                "the table {table} should have {stated} rows but {count} arrived"
            )));
        }
    }

    // Mediarr's own first, then the ones other tables have to Mediarr's tables: each is
    // checked against the rows that are there now.
    for fk in constraints.iter().chain(&from_outside) {
        fk.add_to(txn).await?;
    }

    if present.contains(SCHEMA_MIGRATION_TABLE) || !expected.migrations.is_empty() {
        let recorded: BTreeSet<String> = migration_names(txn, Backend::Postgres).await?.into_iter().collect();
        let stated: BTreeSet<String> = expected.migrations.iter().cloned().collect();
        if recorded != stated {
            return Err(Error::Mismatch(
                "the rows record other migrations than the ones announced for them".into(),
            ));
        }
    }

    // Rows arrived with their ids, which does not move the sequences that hand out new ones.
    // Each sequence is restarted and then set. The restart gives it new storage, which is
    // undone with the transaction, and the value set after it goes the same way; a value set
    // without the restart would stay even if the import failed after it.
    for sequence in owned_sequences(txn).await? {
        let furthest = txn
            .query_one_raw(Statement::from_string(
                DbBackend::Postgres,
                format!(
                    "SELECT {}({})::bigint AS v FROM {}",
                    if sequence.step > 0 { "MAX" } else { "MIN" },
                    quoted(&sequence.column),
                    quoted(&sequence.table)
                ),
            ))
            .await?
            .map(|row| row.try_get::<Option<i64>>("", "v"))
            .transpose()?
            .flatten();
        let key = (sequence.table.clone(), sequence.column.clone());
        let state = state_after_load(&sequence, carried.get(&key).copied(), furthest);
        txn.execute_unprepared(&format!("ALTER SEQUENCE {} RESTART", sequence.quoted())).await?;
        if let Some((value, called)) = state {
            // A state outside the sequence's range is refused here, and the import with it.
            txn.execute_raw(Statement::from_sql_and_values(
                DbBackend::Postgres,
                "SELECT pg_catalog.setval($1::regclass, $2, $3)",
                [sequence.quoted().into(), value.into(), called.into()],
            ))
            .await?;
        }
    }
    Ok(())
}

/// Reads the sequence states that rows of the migration record carry (see [`SEQUENCES_KEY`])
/// out of `rows`, a JSON array of rows, into `carried`. PostgreSQL does the reading. Rows
/// without the key add nothing; a state that is there but cannot be read fails the import.
async fn carried_sequence_states(
    txn: &DatabaseTransaction,
    rows: &str,
    carried: &mut BTreeMap<(String, String), SequenceState>,
) -> Result<(), Error> {
    let states = txn
        .query_all_raw(Statement::from_sql_and_values(
            DbBackend::Postgres,
            "SELECT s ->> 'table' AS tbl, s ->> 'column' AS col, \
                    (s ->> 'last_value')::bigint AS last_value, (s ->> 'is_called')::boolean AS is_called \
             FROM json_array_elements($1::json) AS r \
             CROSS JOIN LATERAL json_array_elements( \
                 CASE WHEN json_typeof(r -> $2) = 'array' THEN r -> $2 ELSE '[]'::json END) AS s",
            [rows.into(), SEQUENCES_KEY.into()],
        ))
        .await?;
    for row in states {
        let table: Option<String> = row.try_get("", "tbl")?;
        let column: Option<String> = row.try_get("", "col")?;
        let value: Option<i64> = row.try_get("", "last_value")?;
        let called: Option<bool> = row.try_get("", "is_called")?;
        let (Some(table), Some(column), Some(value), Some(called)) = (table, column, value, called) else {
            return Err(Error::Mismatch("the state of a sequence that the rows carry is incomplete".into()));
        };
        // Said twice, the state that is further along counts. Which way that is depends on
        // the sequence, so both are kept apart by comparing what each would hand out next in
        // the direction most sequences run; a sequence that counts down is rare and is then
        // settled by its column.
        let state = (value, called);
        carried
            .entry((table, column))
            .and_modify(|known| {
                if next_value(state, 1) > next_value(*known, 1) {
                    *known = state;
                }
            })
            .or_insert(state);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn identifiers_are_quoted_whatever_they_contain() {
        assert_eq!(quoted("title"), "\"title\"");
        assert_eq!(quoted("a\"b"), "\"a\"\"b\"");
        assert_eq!(quoted("x\"; DROP TABLE y; --"), "\"x\"\"; DROP TABLE y; --\"");
    }

    #[test]
    fn line_breaks_between_json_tokens_are_dropped_and_text_is_kept() {
        let plain = r#"{"a":1,"b":"x y"}"#.to_string();
        assert_eq!(single_line(plain.clone()), plain);
        let spread = "{\"a\": {\n  \"b\": \"line\\nbreak \\\" quote\",\r\n  \"c\": [1,\n2]\n}}".to_string();
        let joined = single_line(spread.clone());
        assert!(!joined.contains('\n') && !joined.contains('\r'));
        assert_eq!(joined, "{\"a\": {  \"b\": \"line\\nbreak \\\" quote\",  \"c\": [1,2]}}");
    }
}
