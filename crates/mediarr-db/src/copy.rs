//! A local copy of a metadata source on disk: an SQLite file of its own, apart from Mediarr's database, so that
//! a copy of millions of answers can live on another disk and be thrown away whole.
//!
//! It holds
//!
//! - documents: answers exactly as the provider gave them, under the address they answer
//!   (the same key the cache uses), compressed;
//! - items: one row per title, with what search and identifier lookups give back;
//! - names: every name of every item, in a full-text index;
//! - external identifiers of items, for finding a title by the identifier of another site;
//! - the state of the copy: whether it was filled, when it was last brought up to date, and
//!   where an interrupted fill goes on from.

use std::collections::HashSet;
use std::io::{Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use flate2::Compression;
use flate2::read::ZlibDecoder;
use flate2::write::ZlibEncoder;
use mediarr_fs::Fs;
use sea_orm::sqlx::sqlite::{SqliteJournalMode, SqliteSynchronous};
use sea_orm::{
    ConnectOptions, ConnectionTrait, Database, DatabaseConnection, DbBackend, Statement, TransactionTrait,
    Value,
};
use serde_json::Value as Json;

use crate::Error;

type Result<T> = std::result::Result<T, Error>;

const SCHEMA: &[&str] = &[
    "CREATE TABLE IF NOT EXISTS doc (key TEXT PRIMARY KEY, body BLOB NOT NULL, fetched_at INTEGER NOT NULL)",
    "CREATE TABLE IF NOT EXISTS item (kind TEXT NOT NULL, id TEXT NOT NULL, name TEXT NOT NULL, year INTEGER, \
     popularity REAL NOT NULL DEFAULT 0, summary TEXT NOT NULL, complete INTEGER NOT NULL DEFAULT 0, \
     updated_at INTEGER NOT NULL, PRIMARY KEY (kind, id))",
    "CREATE TABLE IF NOT EXISTS ext (kind TEXT NOT NULL, scheme TEXT NOT NULL, value TEXT NOT NULL, id TEXT NOT NULL, \
     PRIMARY KEY (kind, scheme, value, id))",
    "CREATE INDEX IF NOT EXISTS ext_of_item ON ext (kind, id)",
    "CREATE INDEX IF NOT EXISTS item_to_read ON item (kind, complete, popularity)",
    // The names of items, found by item through an ordinary index; the full-text index over
    // them is kept in step by the triggers. A full-text table cannot find the rows of one
    // item but by reading all of them.
    "CREATE TABLE IF NOT EXISTS name (rowid INTEGER PRIMARY KEY, kind TEXT NOT NULL, id TEXT NOT NULL, text TEXT NOT NULL)",
    "CREATE INDEX IF NOT EXISTS name_of_item ON name (kind, id)",
    "CREATE VIRTUAL TABLE IF NOT EXISTS names USING fts5(text, content = 'name', content_rowid = 'rowid', \
     tokenize = 'unicode61 remove_diacritics 2')",
    "CREATE TRIGGER IF NOT EXISTS name_added AFTER INSERT ON name BEGIN \
     INSERT INTO names (rowid, text) VALUES (new.rowid, new.text); END",
    "CREATE TRIGGER IF NOT EXISTS name_removed AFTER DELETE ON name BEGIN \
     INSERT INTO names (names, rowid, text) VALUES ('delete', old.rowid, old.text); END",
    "CREATE TABLE IF NOT EXISTS state (key TEXT PRIMARY KEY, value TEXT NOT NULL)",
];

/// Copies made before names had a table of their own: the names are moved into it and the
/// full-text index is built again over them.
const NAMES_MOVED: &[&str] = &[
    "CREATE TABLE name (rowid INTEGER PRIMARY KEY, kind TEXT NOT NULL, id TEXT NOT NULL, text TEXT NOT NULL)",
    "INSERT INTO name (kind, id, text) SELECT kind, id, text FROM names",
    "DROP TABLE names",
];

/// What one item of a copy is known as and found by.
#[derive(Debug, Clone, Default)]
pub struct Item {
    pub kind: &'static str,
    pub id: String,
    pub name: String,
    pub year: Option<i32>,
    pub popularity: f64,
    /// What search and lookups answer with for it, in the provider's own shape.
    pub summary: Json,
    /// Every name it goes by: its title, original title, alternative titles, translations.
    pub names: Vec<String>,
    /// Identifiers at other sites: `(scheme, value)`.
    pub external: Vec<(&'static str, String)>,
    /// Its full answers are in the copy, not only what an index listed of it.
    pub complete: bool,
}

/// An item found by a search, best first.
#[derive(Debug, Clone)]
pub struct Found {
    pub id: String,
    pub summary: Json,
    pub score: f64,
}

#[derive(Debug, Clone)]
pub struct Store {
    conn: DatabaseConnection,
    path: PathBuf,
}

fn store_error(path: &Path, error: impl std::fmt::Display) -> Error {
    Error::Source(format!("the local copy at {} cannot be used: {error}", path.display()))
}

fn compress(body: &str) -> Vec<u8> {
    let mut encoder = ZlibEncoder::new(Vec::with_capacity(body.len() / 4), Compression::fast());
    // Writing into a Vec cannot fail.
    let _ = encoder.write_all(body.as_bytes());
    encoder.finish().unwrap_or_default()
}

fn decompress(bytes: &[u8]) -> Option<String> {
    let mut out = String::new();
    ZlibDecoder::new(bytes).read_to_string(&mut out).ok()?;
    Some(out)
}

fn at(seconds: i64) -> DateTime<Utc> {
    Utc.timestamp_opt(seconds, 0).single().unwrap_or_else(Utc::now)
}

/// The words of a search as a full-text query: every word must be there, the last one may
/// be the start of a word.
fn match_query(words: &str) -> Option<String> {
    let tokens: Vec<String> = words
        .split(|c: char| !c.is_alphanumeric())
        .filter(|t| !t.is_empty())
        .take(32)
        .map(|t| format!("\"{}\"", t.to_lowercase()))
        .collect();
    let last = tokens.len().checked_sub(1)?;
    Some(
        tokens
            .iter()
            .enumerate()
            .map(|(n, t)| if n == last && t.len() > 3 { format!("{t}*") } else { t.clone() })
            .collect::<Vec<_>>()
            .join(" "),
    )
}

fn simple(text: &str) -> String {
    text.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// What one writer puts into a copy at once.
#[derive(Debug, Default)]
pub struct Batch {
    /// Answers, by the address they answer, as the source gave them.
    pub docs: Vec<(String, String)>,
    pub items: Vec<Item>,
    /// Items that are gone at their source: kind, id, and the addresses whose answers go
    /// with them (every answer whose address starts with one).
    pub gone: Vec<(&'static str, String, Vec<String>)>,
}

impl Batch {
    pub fn len(&self) -> usize {
        self.docs.len() + self.items.len() + self.gone.len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Deletes every answer whose address starts with `prefix`.
///
/// Asked as a range of keys, which the index on the key finds. A `LIKE` cannot use it,
/// because it ignores upper and lower case and the index does not, so it reads every answer.
fn delete_under(prefix: &str) -> Statement {
    // Keys are compared byte by byte, which for UTF-8 is the order of the characters: all
    // that start with `prefix` come before the prefix with its last character raised by one.
    let mut end: Vec<char> = prefix.chars().collect();
    while let Some(last) = end.pop() {
        if let Some(next) = (u32::from(last) + 1..=u32::from(char::MAX)).find_map(char::from_u32) {
            end.push(next);
            let end: String = end.into_iter().collect();
            return Store::statement(
                "DELETE FROM doc WHERE key >= ? AND key < ?",
                vec![prefix.into(), end.into()],
            );
        }
    }
    Store::statement("DELETE FROM doc WHERE key >= ?", vec![prefix.into()])
}

async fn write_item<C: ConnectionTrait>(
    conn: &C,
    item: &Item,
    now: i64,
) -> std::result::Result<(), sea_orm::DbErr> {
    let run = |sql: &str, values: Vec<Value>| conn.execute_raw(Store::statement(sql, values));
    let complete = if item.complete { 1 } else { 0 };
    run(
        "INSERT INTO item (kind, id, name, year, popularity, summary, complete, updated_at) VALUES (?, ?, ?, ?, ?, ?, ?, ?) \
         ON CONFLICT (kind, id) DO UPDATE SET name = excluded.name, year = excluded.year, \
         popularity = excluded.popularity, summary = excluded.summary, \
         complete = MAX(item.complete, excluded.complete), updated_at = excluded.updated_at",
        vec![
            item.kind.into(),
            item.id.clone().into(),
            item.name.clone().into(),
            item.year.into(),
            item.popularity.into(),
            item.summary.to_string().into(),
            complete.into(),
            now.into(),
        ],
    )
    .await?;
    run("DELETE FROM name WHERE kind = ? AND id = ?", vec![item.kind.into(), item.id.clone().into()]).await?;
    let mut seen = HashSet::new();
    for name in item.names.iter().chain(std::iter::once(&item.name)) {
        let name = name.trim();
        if name.is_empty() || !seen.insert(simple(name)) {
            continue;
        }
        run(
            "INSERT INTO name (kind, id, text) VALUES (?, ?, ?)",
            vec![item.kind.into(), item.id.clone().into(), name.into()],
        )
        .await?;
    }
    run("DELETE FROM ext WHERE kind = ? AND id = ?", vec![item.kind.into(), item.id.clone().into()]).await?;
    for (scheme, value) in &item.external {
        let value = value.trim();
        if value.is_empty() || value == "0" {
            continue;
        }
        run(
            "INSERT OR IGNORE INTO ext (kind, scheme, value, id) VALUES (?, ?, ?, ?)",
            vec![item.kind.into(), (*scheme).into(), value.to_lowercase().into(), item.id.clone().into()],
        )
        .await?;
    }
    Ok(())
}

impl Store {
    /// Opens the copy at `path`, making it and its folder when they are not there.
    pub async fn open(fs: &Fs, path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            fs.create_dir_all(parent).await?;
        }
        let file = fs.database_file(path)?;
        let mut options = ConnectOptions::new("sqlite://unused?mode=rwc");
        options.map_sqlx_sqlite_opts(move |o| {
            o.filename(&file)
                .create_if_missing(true)
                .journal_mode(SqliteJournalMode::Wal)
                .synchronous(SqliteSynchronous::Normal)
                .busy_timeout(Duration::from_secs(30))
        });
        options.max_connections(4).min_connections(1).sqlx_logging(false);
        let conn = Database::connect(options).await.map_err(|e| store_error(path, e))?;
        let old_names = conn
            .query_all_raw(Self::statement(
                "SELECT sql FROM sqlite_master WHERE name = 'names' AND sql LIKE '%UNINDEXED%'",
                Vec::new(),
            ))
            .await
            .map_err(|e| store_error(path, e))?;
        if old_names.is_empty() {
            for statement in SCHEMA {
                conn.execute_unprepared(statement).await.map_err(|e| store_error(path, e))?;
            }
        } else {
            // In one transaction with the index built over the moved names: a copy left
            // between the two would not be moved again, and would find nothing by name.
            let txn = conn.begin().await.map_err(|e| store_error(path, e))?;
            let rebuild = "INSERT INTO names (names) VALUES ('rebuild')";
            for statement in NAMES_MOVED.iter().chain(SCHEMA).chain([&rebuild]) {
                txn.execute_unprepared(statement).await.map_err(|e| store_error(path, e))?;
            }
            txn.commit().await.map_err(|e| store_error(path, e))?;
        }
        Ok(Self { conn, path: path.to_path_buf() })
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub async fn close(self) {
        let _ = self.conn.close().await;
    }

    fn statement(sql: &str, values: Vec<Value>) -> Statement {
        Statement::from_sql_and_values(DbBackend::Sqlite, sql, values)
    }

    async fn run(&self, sql: &str, values: Vec<Value>) -> Result<()> {
        self.conn.execute_raw(Self::statement(sql, values)).await.map_err(|e| store_error(&self.path, e))?;
        Ok(())
    }

    async fn rows(&self, sql: &str, values: Vec<Value>) -> Result<Vec<sea_orm::QueryResult>> {
        self.conn.query_all_raw(Self::statement(sql, values)).await.map_err(|e| store_error(&self.path, e))
    }

    // ----- documents ---------------------------------------------------------------------

    pub async fn doc(&self, key: &str) -> Result<Option<(String, DateTime<Utc>)>> {
        let rows = self.rows("SELECT body, fetched_at FROM doc WHERE key = ?", vec![key.into()]).await?;
        let Some(row) = rows.first() else { return Ok(None) };
        let body: Vec<u8> = row.try_get("", "body").map_err(|e| store_error(&self.path, e))?;
        let fetched: i64 = row.try_get("", "fetched_at").map_err(|e| store_error(&self.path, e))?;
        Ok(decompress(&body).map(|body| (body, at(fetched))))
    }

    pub async fn put_doc(&self, key: &str, body: &str) -> Result<()> {
        // Compressing is work for a processor of its own, not for the task that asks.
        let owned = body.to_string();
        let packed = tokio::task::spawn_blocking(move || compress(&owned))
            .await
            .map_err(|e| store_error(&self.path, e))?;
        self.run(
            "INSERT INTO doc (key, body, fetched_at) VALUES (?, ?, ?) \
             ON CONFLICT (key) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
            vec![key.into(), packed.into(), Utc::now().timestamp().into()],
        )
        .await
    }

    pub async fn remove_docs_under(&self, prefix: &str) -> Result<()> {
        self.conn.execute_raw(delete_under(prefix)).await.map_err(|e| store_error(&self.path, e))?;
        Ok(())
    }

    pub async fn doc_count(&self) -> Result<i64> {
        let rows = self.rows("SELECT COUNT(*) AS n FROM doc", Vec::new()).await?;
        Ok(rows.first().and_then(|r| r.try_get::<i64>("", "n").ok()).unwrap_or(0))
    }

    // ----- items -------------------------------------------------------------------------

    pub async fn put_item(&self, item: &Item) -> Result<()> {
        self.write(Batch { items: vec![item.clone()], ..Batch::default() }).await
    }

    /// Writes many answers and items at once, in one transaction: a copy is filled by many
    /// requests side by side and written by one writer.
    pub async fn write(&self, batch: Batch) -> Result<()> {
        if batch.docs.is_empty() && batch.items.is_empty() && batch.gone.is_empty() {
            return Ok(());
        }
        let Batch { docs, items, gone } = batch;
        // Compressing is work for processors of their own, not for the task that writes.
        let packed = tokio::task::spawn_blocking(move || {
            docs.into_iter().map(|(key, body)| (key, compress(&body))).collect::<Vec<_>>()
        })
        .await
        .map_err(|e| store_error(&self.path, e))?;
        let now = Utc::now().timestamp();
        let txn = self.conn.begin().await.map_err(|e| store_error(&self.path, e))?;
        let fail = |e: sea_orm::DbErr| store_error(&self.path, e);
        for (key, body) in packed {
            txn.execute_raw(Self::statement(
                "INSERT INTO doc (key, body, fetched_at) VALUES (?, ?, ?) \
                 ON CONFLICT (key) DO UPDATE SET body = excluded.body, fetched_at = excluded.fetched_at",
                vec![key.into(), body.into(), now.into()],
            ))
            .await
            .map_err(fail)?;
        }
        for item in &items {
            write_item(&txn, item, now).await.map_err(fail)?;
        }
        for (kind, id, prefixes) in gone {
            for table in ["item", "name", "ext"] {
                txn.execute_raw(Self::statement(
                    &format!("DELETE FROM {table} WHERE kind = ? AND id = ?"),
                    vec![kind.into(), id.clone().into()],
                ))
                .await
                .map_err(fail)?;
            }
            for prefix in prefixes {
                txn.execute_raw(delete_under(&prefix)).await.map_err(fail)?;
            }
        }
        txn.commit().await.map_err(fail)
    }

    pub async fn remove_item(&self, kind: &str, id: &str) -> Result<()> {
        for table in ["item", "name", "ext"] {
            self.run(&format!("DELETE FROM {table} WHERE kind = ? AND id = ?"), vec![kind.into(), id.into()])
                .await?;
        }
        Ok(())
    }

    pub async fn item(&self, kind: &str, id: &str) -> Result<Option<(Json, bool)>> {
        let rows = self
            .rows(
                "SELECT summary, complete FROM item WHERE kind = ? AND id = ?",
                vec![kind.into(), id.into()],
            )
            .await?;
        let Some(row) = rows.first() else { return Ok(None) };
        let summary: String = row.try_get("", "summary").map_err(|e| store_error(&self.path, e))?;
        let complete: i64 = row.try_get("", "complete").map_err(|e| store_error(&self.path, e))?;
        Ok(serde_json::from_str(&summary).ok().map(|s| (s, complete != 0)))
    }

    /// The ids of the items of a kind, and whether each is complete.
    pub async fn ids(&self, kind: &str) -> Result<Vec<(String, bool)>> {
        let rows = self.rows("SELECT id, complete FROM item WHERE kind = ?", vec![kind.into()]).await?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                let id: String = r.try_get("", "id").ok()?;
                let complete: i64 = r.try_get("", "complete").ok()?;
                Some((id, complete != 0))
            })
            .collect())
    }

    pub async fn item_count(&self) -> Result<(i64, i64)> {
        let rows =
            self.rows("SELECT COUNT(*) AS n, COALESCE(SUM(complete), 0) AS c FROM item", Vec::new()).await?;
        let row = rows.first();
        Ok((
            row.and_then(|r| r.try_get::<i64>("", "n").ok()).unwrap_or(0),
            row.and_then(|r| r.try_get::<i64>("", "c").ok()).unwrap_or(0),
        ))
    }

    /// Sets the popularity of many items at once, as an index listed it.
    pub async fn set_popularity(&self, kind: &str, values: &[(String, f64)]) -> Result<()> {
        for chunk in values.chunks(2000) {
            let txn = self.conn.begin().await.map_err(|e| store_error(&self.path, e))?;
            for (id, popularity) in chunk {
                txn.execute_raw(Self::statement(
                    "UPDATE item SET popularity = ? WHERE kind = ? AND id = ?",
                    vec![(*popularity).into(), kind.into(), id.clone().into()],
                ))
                .await
                .map_err(|e| store_error(&self.path, e))?;
            }
            txn.commit().await.map_err(|e| store_error(&self.path, e))?;
        }
        Ok(())
    }

    /// Puts what an index lists of many items, as `(id, name, popularity, adult)`: a new item
    /// is added with its name, one that is there gets the popularity listed.
    pub async fn put_index(&self, kind: &str, entries: &[(String, String, f64, bool)]) -> Result<u64> {
        let mut added = 0;
        let now = Utc::now().timestamp();
        for chunk in entries.chunks(5000) {
            let txn = self.conn.begin().await.map_err(|e| store_error(&self.path, e))?;
            for (id, name, popularity, adult) in chunk {
                let summary = serde_json::json!({ "id": id.parse::<i64>().ok(), "name": name, "title": name,
                    "original_title": name, "original_name": name, "popularity": popularity, "adult": adult });
                let inserted = txn
                    .execute_raw(Self::statement(
                        "INSERT OR IGNORE INTO item (kind, id, name, popularity, summary, complete, updated_at) \
                         VALUES (?, ?, ?, ?, ?, 0, ?)",
                        vec![
                            kind.into(),
                            id.clone().into(),
                            name.clone().into(),
                            (*popularity).into(),
                            summary.to_string().into(),
                            now.into(),
                        ],
                    ))
                    .await
                    .map_err(|e| store_error(&self.path, e))?
                    .rows_affected();
                if inserted > 0 {
                    added += 1;
                    if !name.trim().is_empty() {
                        txn.execute_raw(Self::statement(
                            "INSERT INTO name (kind, id, text) VALUES (?, ?, ?)",
                            vec![kind.into(), id.clone().into(), name.clone().into()],
                        ))
                        .await
                        .map_err(|e| store_error(&self.path, e))?;
                    }
                } else {
                    txn.execute_raw(Self::statement(
                        "UPDATE item SET popularity = ? WHERE kind = ? AND id = ?",
                        vec![(*popularity).into(), kind.into(), id.clone().into()],
                    ))
                    .await
                    .map_err(|e| store_error(&self.path, e))?;
                }
            }
            txn.commit().await.map_err(|e| store_error(&self.path, e))?;
        }
        Ok(added)
    }

    /// Items of a kind whose full answers are not in the copy yet, most popular first.
    pub async fn pending(&self, kind: &str, min_popularity: f64, limit: u64) -> Result<Vec<String>> {
        let rows = self
            .rows(
                "SELECT id FROM item WHERE kind = ? AND complete = 0 AND popularity >= ? ORDER BY popularity DESC LIMIT ?",
                vec![kind.into(), min_popularity.into(), (limit as i64).into()],
            )
            .await?;
        Ok(rows.iter().filter_map(|r| r.try_get::<String>("", "id").ok()).collect())
    }

    pub async fn count_pending(&self, kind: &str, min_popularity: f64) -> Result<u64> {
        let rows = self
            .rows(
                "SELECT COUNT(*) AS n FROM item WHERE kind = ? AND complete = 0 AND popularity >= ?",
                vec![kind.into(), min_popularity.into()],
            )
            .await?;
        Ok(rows.first().and_then(|r| r.try_get::<i64>("", "n").ok()).unwrap_or(0).max(0) as u64)
    }

    /// Whether the full answers of an item are in the copy.
    pub async fn is_complete(&self, kind: &str, id: &str) -> Result<bool> {
        Ok(self.item(kind, id).await?.is_some_and(|(_, complete)| complete))
    }

    /// Marks an item as one whose full answers are to be read again.
    pub async fn mark_incomplete(&self, kind: &str, id: &str) -> Result<()> {
        self.run("UPDATE item SET complete = 0 WHERE kind = ? AND id = ?", vec![kind.into(), id.into()]).await
    }

    /// The items of a kind with an identifier at another site.
    pub async fn by_external(&self, kind: &str, scheme: &str, value: &str) -> Result<Vec<(String, Json)>> {
        let rows = self
            .rows(
                "SELECT item.id AS id, item.summary AS summary FROM ext JOIN item ON item.kind = ext.kind AND item.id = ext.id \
                 WHERE ext.kind = ? AND ext.scheme = ? AND ext.value = ?",
                vec![kind.into(), scheme.into(), value.trim().to_lowercase().into()],
            )
            .await?;
        Ok(rows
            .iter()
            .filter_map(|r| {
                let id: String = r.try_get("", "id").ok()?;
                let summary: String = r.try_get("", "summary").ok()?;
                Some((id, serde_json::from_str(&summary).ok()?))
            })
            .collect())
    }

    /// The items of a kind whose names hold the words, best first: how well a name matches,
    /// an exact name above all, and then how popular the item is.
    pub async fn search(
        &self,
        kind: &str,
        words: &str,
        year: Option<i32>,
        limit: usize,
    ) -> Result<Vec<Found>> {
        let Some(query) = match_query(words) else { return Ok(Vec::new()) };
        let rows = self
            .rows(
                "SELECT n.id AS id, m.score AS rank, n.text AS text, item.summary AS summary, item.popularity AS popularity, item.year AS year \
                 FROM (SELECT rowid, bm25(names) AS score FROM names WHERE names MATCH ? ORDER BY score LIMIT 5000) AS m \
                 JOIN name AS n ON n.rowid = m.rowid \
                 JOIN item ON item.kind = n.kind AND item.id = n.id \
                 WHERE n.kind = ?",
                vec![query.into(), kind.into()],
            )
            .await?;
        let wanted = simple(words);
        let mut best: std::collections::HashMap<String, Found> = std::collections::HashMap::new();
        for row in &rows {
            let (Ok(id), Ok(rank), Ok(text), Ok(summary)) = (
                row.try_get::<String>("", "id"),
                row.try_get::<f64>("", "rank"),
                row.try_get::<String>("", "text"),
                row.try_get::<String>("", "summary"),
            ) else {
                continue;
            };
            let item_year: Option<i32> = row.try_get("", "year").ok().flatten();
            if year.is_some() && item_year.is_some() && year != item_year {
                continue;
            }
            let popularity: f64 = row.try_get("", "popularity").unwrap_or(0.0);
            let exact = if simple(&text) == wanted { 10.0 } else { 0.0 };
            let score = exact + (-rank).max(0.0) + (1.0 + popularity.max(0.0)).ln();
            if best.get(&id).is_some_and(|f| f.score >= score) {
                continue;
            }
            let Ok(summary) = serde_json::from_str(&summary) else { continue };
            best.insert(id.clone(), Found { id, summary, score });
        }
        let mut found: Vec<Found> = best.into_values().collect();
        found.sort_by(|a, b| b.score.total_cmp(&a.score));
        found.truncate(limit);
        Ok(found)
    }

    // ----- state -------------------------------------------------------------------------

    pub async fn state(&self, key: &str) -> Result<Option<String>> {
        let rows = self.rows("SELECT value FROM state WHERE key = ?", vec![key.into()]).await?;
        Ok(rows.first().and_then(|r| r.try_get::<String>("", "value").ok()))
    }

    pub async fn set_state(&self, key: &str, value: &str) -> Result<()> {
        self.run(
            "INSERT INTO state (key, value) VALUES (?, ?) ON CONFLICT (key) DO UPDATE SET value = excluded.value",
            vec![key.into(), value.into()],
        )
        .await
    }

    pub async fn clear_state(&self, key: &str) -> Result<()> {
        self.run("DELETE FROM state WHERE key = ?", vec![key.into()]).await
    }

    /// The size of the copy's files on disk, in bytes.
    pub async fn size(&self) -> u64 {
        let mut total = 0;
        for suffix in ["", "-wal", "-shm"] {
            let mut name = self.path.clone().into_os_string();
            name.push(suffix);
            if let Ok(meta) = tokio::fs::metadata(PathBuf::from(name)).await {
                total += meta.len();
            }
        }
        total
    }
}
