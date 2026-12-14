//! Reading a copy of another application's SQLite database: the importer's way into a Sonarr,
//! Radarr, Lidarr, Prowlarr, Bazarr or Jellyseerr database file.
//!
//! The file is opened read-only and as immutable: SQLite neither writes to it nor creates a
//! journal, a write-ahead log or a shared-memory file beside it, and takes no locks. Nothing
//! but reading whole tables is offered, and a table is named only when the file itself lists
//! it, so no text from outside becomes part of a statement.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

use sea_orm::sea_query::{Alias, Asterisk, Query, SqliteQueryBuilder};
use sea_orm::sqlx::sqlite::{SqliteConnectOptions, SqliteConnection};
use sea_orm::sqlx::{Column, ConnectOptions, Connection, Row, TypeInfo, ValueRef};
use serde_json::{Map, Number, Value};
use tokio::sync::Mutex;

use crate::Error;

const LIST_TABLES: &str = "SELECT name FROM sqlite_master WHERE type = 'table' ORDER BY name";

/// A database file of another application, open for reading only.
#[derive(Debug)]
pub struct SourceDb {
    path: PathBuf,
    conn: Mutex<SqliteConnection>,
    tables: Vec<String>,
}

fn plain(name: &str) -> bool {
    !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_')
}

impl SourceDb {
    /// Opens the file at `path` for reading. A file that is not there is an error; nothing is
    /// ever created.
    pub async fn open(path: &Path) -> Result<Self, Error> {
        let meta = tokio::fs::metadata(path)
            .await
            .map_err(|e| Error::Source(format!("{} cannot be read: {e}", path.display())))?;
        if !meta.is_file() {
            return Err(Error::Source(format!("{} is not a file", path.display())));
        }
        let options = SqliteConnectOptions::new()
            .filename(path)
            .read_only(true)
            .immutable(true)
            .create_if_missing(false);
        let mut conn = options
            .connect()
            .await
            .map_err(|e| Error::Source(format!("{} is not a database that can be read: {e}", path.display())))?;
        let rows = sea_orm::sqlx::query(LIST_TABLES)
            .fetch_all(&mut conn)
            .await
            .map_err(|e| Error::Source(format!("{} is not a database that can be read: {e}", path.display())))?;
        let tables = rows
            .iter()
            .filter_map(|row| row.try_get::<String, _>(0).ok())
            .filter(|name| plain(name))
            .collect();
        Ok(Self { path: path.to_path_buf(), conn: Mutex::new(conn), tables })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    /// The tables the file holds.
    pub fn tables(&self) -> &[String] {
        &self.tables
    }

    /// Whether the file holds a table of this name (compared without regard to case).
    pub fn has_table(&self, name: &str) -> bool {
        self.table_name(name).is_some()
    }

    fn table_name(&self, name: &str) -> Option<&str> {
        self.tables.iter().find(|t| t.eq_ignore_ascii_case(name)).map(String::as_str)
    }

    /// Every row of a table, each as an object of column name to value. Integers and reals
    /// are numbers, text is text, binary values are left out. A table the file does not hold
    /// has no rows.
    pub async fn rows(&self, table: &str) -> Result<Vec<Map<String, Value>>, Error> {
        let Some(name) = self.table_name(table) else { return Ok(Vec::new()) };
        let sql = Query::select().column(Asterisk).from(Alias::new(name)).to_string(SqliteQueryBuilder);
        let mut conn = self.conn.lock().await;
        // The name is one the file lists among its tables, a plain identifier, quoted by the
        // query builder: nothing in the statement comes from outside the file.
        let rows = sea_orm::sqlx::query(sea_orm::sqlx::AssertSqlSafe(sql))
            .fetch_all(&mut *conn)
            .await
            .map_err(|e| Error::Source(format!("the table {name} of {} cannot be read: {e}", self.path.display())))?;
        let mut out = Vec::with_capacity(rows.len());
        for row in &rows {
            let mut object = Map::new();
            for (index, column) in row.columns().iter().enumerate() {
                let Ok(raw) = row.try_get_raw(index) else { continue };
                if raw.is_null() {
                    object.insert(column.name().to_string(), Value::Null);
                    continue;
                }
                let kind = raw.type_info().name().to_ascii_uppercase();
                let value = match kind.as_str() {
                    "INTEGER" | "BOOLEAN" | "INT" | "BIGINT" => {
                        row.try_get_unchecked::<i64, _>(index).map(|v| Value::Number(v.into())).ok()
                    }
                    "REAL" | "FLOAT" | "DOUBLE" | "NUMERIC" => row
                        .try_get_unchecked::<f64, _>(index)
                        .ok()
                        .and_then(Number::from_f64)
                        .map(Value::Number),
                    "BLOB" => None,
                    _ => row.try_get_unchecked::<String, _>(index).map(Value::String).ok(),
                };
                if let Some(value) = value {
                    object.insert(column.name().to_string(), value);
                }
            }
            out.push(object);
        }
        Ok(out)
    }

    /// How many rows each table holds, by table.
    pub async fn counts(&self) -> Result<BTreeMap<String, usize>, Error> {
        let mut out = BTreeMap::new();
        for table in self.tables.clone() {
            out.insert(table.clone(), self.rows(&table).await?.len());
        }
        Ok(out)
    }

    /// Closes the file.
    pub async fn close(self) {
        if let Err(e) = self.conn.into_inner().close().await {
            tracing::debug!(error = %e, "a source database did not close cleanly");
        }
    }
}
