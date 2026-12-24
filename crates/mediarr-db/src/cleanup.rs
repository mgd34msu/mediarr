//! Cleanups of the housekeeping tasks and of one migration that sweep across tables, and the
//! reading of any one column, for the checks that look for names in stored settings. Their SQL
//! is written as text, so it lives here.

use sea_orm::{ConnectionTrait, DbBackend, DbErr, QueryResult, Statement};
use sea_orm_migration::{MigrationName, MigrationTrait, SchemaManager};

use crate::{Db, Error, Txn};

fn quote(name: &str) -> String {
    format!("\"{}\"", name.replace('"', ""))
}

/// Removes the records of metadata files whose path is absolute, which can never be beside a
/// title, and one of each pair recorded twice for the same version and path. Returns how many
/// of each went.
pub async fn misplaced_metadata_files(txn: &Txn) -> Result<(u64, u64), DbErr> {
    let backend = txn.get_database_backend();
    // A backslash in a pattern is an escape on PostgreSQL and a plain character on SQLite.
    let backslash = if backend == DbBackend::Postgres { "\\\\" } else { "\\" };
    let absolute = txn
        .execute_raw(Statement::from_string(
            backend,
            format!(
                "DELETE FROM extra_file WHERE kind = 'metadata' AND (relative_path LIKE '/%' \
                 OR relative_path LIKE '{backslash}%' OR relative_path LIKE '_:{backslash}%' \
                 OR relative_path LIKE '_:/%')"
            ),
        ))
        .await?
        .rows_affected();
    let duplicate = txn
        .execute_raw(Statement::from_string(
            backend,
            "DELETE FROM extra_file WHERE id IN (SELECT MIN(id) FROM extra_file WHERE kind = 'metadata' \
             GROUP BY version_id, relative_path HAVING COUNT(*) > 1)",
        ))
        .await?
        .rows_affected();
    Ok((absolute, duplicate))
}

/// Removes the library rows whose title is gone, and points files recorded against another
/// title than their version's at their version's. Returns how many rows went and how many files
/// were set right.
pub async fn library_orphans(txn: &Txn) -> Result<(u64, u64), DbErr> {
    let backend = txn.get_database_backend();
    let mut rows = 0;
    for sql in [
        "DELETE FROM media_file WHERE title_id NOT IN (SELECT id FROM title)",
        "DELETE FROM extra_file WHERE title_id NOT IN (SELECT id FROM title)",
        "DELETE FROM item WHERE title_id NOT IN (SELECT id FROM title)",
        "DELETE FROM title_version WHERE title_id NOT IN (SELECT id FROM title)",
    ] {
        rows += txn.execute_raw(Statement::from_string(backend, sql)).await?.rows_affected();
    }
    let files = txn
        .execute_raw(Statement::from_string(
            backend,
            "UPDATE media_file SET title_id = (SELECT v.title_id FROM title_version v WHERE v.id = media_file.version_id) \
             WHERE version_id IN (SELECT id FROM title_version) \
             AND title_id <> (SELECT v.title_id FROM title_version v WHERE v.id = media_file.version_id)",
        ))
        .await?
        .rows_affected();
    Ok((rows, files))
}

/// Removes the blocklist entries of titles that are gone. Returns how many went.
pub async fn orphaned_blocklist(txn: &Txn) -> Result<u64, DbErr> {
    let backend = txn.get_database_backend();
    Ok(txn
        .execute_raw(Statement::from_string(
            backend,
            "DELETE FROM blocklist WHERE title_id IS NOT NULL AND title_id NOT IN (SELECT id FROM title)",
        ))
        .await?
        .rows_affected())
}

/// Removes the format scores of profiles or formats that are gone, and those of a format of
/// another media type than its profile's. Returns how many went.
pub async fn orphaned_profile_formats(txn: &Txn) -> Result<u64, DbErr> {
    let backend = txn.get_database_backend();
    Ok(txn
        .execute_raw(Statement::from_string(
            backend,
            "DELETE FROM quality_profile_format WHERE format_id NOT IN (SELECT id FROM custom_format) \
             OR profile_id NOT IN (SELECT id FROM quality_profile) \
             OR format_id IN (SELECT f.id FROM custom_format f JOIN quality_profile p \
                 ON p.id = quality_profile_format.profile_id WHERE f.media_type <> p.media_type)",
        ))
        .await?
        .rows_affected())
}

/// Removes the pending releases of titles or versions that are gone. Returns how many went.
pub async fn orphaned_pending_releases(txn: &Txn) -> Result<u64, DbErr> {
    let backend = txn.get_database_backend();
    Ok(txn
        .execute_raw(Statement::from_string(
            backend,
            "DELETE FROM pending_release WHERE title_id NOT IN (SELECT id FROM title) \
             OR version_id NOT IN (SELECT id FROM title_version)",
        ))
        .await?
        .rows_affected())
}

/// What stands before the address in the text of a failed request.
const BEFORE_ADDRESS: &str = " for url (http";

/// Where the failure of a request to another service is kept as text: table and column.
const KEPT_FAILURES: [(&str, &str); 13] = [
    ("command", "message"),
    ("indexer_status", "last_failure_message"),
    ("indexer_history", "message"),
    ("download_client_status", "last_error"),
    ("blocklist", "message"),
    ("import_list_status", "last_error"),
    ("subtitle_provider_status", "last_error"),
    ("notification_status", "last_error"),
    ("media_server", "last_error"),
    ("metadata_provider", "last_error"),
    ("migration_run", "message"),
    ("log", "message"),
    ("log", "search"),
];

/// Where it is kept in one of the texts of a JSON value. The key of each table is `id`.
const KEPT_FAILURES_IN_JSON: [(&str, &str); 6] = [
    ("download_grab", "status_messages"),
    ("history", "data"),
    ("maintenance_run_item", "reasons"),
    ("maintenance_run_item", "actions"),
    ("migration_run", "report"),
    ("log", "fields"),
];

/// How many rows of a table are read at a time.
const ROWS_AT_A_TIME: usize = 500;

/// Cuts every text in a JSON value off before the address of a failed request.
fn cut_addresses(value: &mut serde_json::Value) {
    match value {
        serde_json::Value::String(text) => {
            if let Some(start) = text.find(BEFORE_ADDRESS) {
                text.truncate(start);
            }
        }
        serde_json::Value::Array(values) => values.iter_mut().for_each(cut_addresses),
        serde_json::Value::Object(members) => members.values_mut().for_each(cut_addresses),
        _ => {}
    }
}

/// The migration that takes whole addresses out of kept failures. Such a text could end in
/// ` for url (http://...?apikey=...)`, and the key in it would stay in the database and in
/// every backup of it for as long as the row does. The text is cut off before the address.
///
/// It belongs at the end of the core's list. The tables are those of all parts of the
/// application: in a new database they do not exist yet at that point and hold nothing, in
/// one that has been used they do.
#[derive(Debug)]
pub struct AddressesInFailures;

impl MigrationName for AddressesInFailures {
    fn name(&self) -> &str {
        "core_addresses_in_failures"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for AddressesInFailures {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let conn = m.get_connection();
        let backend = conn.get_database_backend();
        let position = if backend == DbBackend::Postgres { "strpos" } else { "instr" };
        for (table, column) in KEPT_FAILURES {
            if !m.has_column(table, column).await? {
                continue;
            }
            let (table, column) = (quote(table), quote(column));
            let start = format!("{position}({column}, '{BEFORE_ADDRESS}')");
            let sql =
                format!("UPDATE {table} SET {column} = substr({column}, 1, {start} - 1) WHERE {start} > 0");
            conn.execute_raw(Statement::from_string(backend, sql)).await?;
        }
        for (table, column) in KEPT_FAILURES_IN_JSON {
            if !m.has_column(table, column).await? {
                continue;
            }
            let (table, column) = (quote(table), quote(column));
            let found = format!(
                "SELECT id, {column} AS v FROM {table} WHERE id > $1 \
                 AND {position}(CAST({column} AS TEXT), '{BEFORE_ADDRESS}') > 0 \
                 ORDER BY id LIMIT {ROWS_AT_A_TIME}"
            );
            let changed = format!("UPDATE {table} SET {column} = $1 WHERE id = $2");
            let mut last = i64::MIN;
            loop {
                let rows = conn
                    .query_all_raw(Statement::from_sql_and_values(backend, found.as_str(), [last.into()]))
                    .await?;
                for row in &rows {
                    last = row.try_get("", "id")?;
                    let mut value = json_in(row, "v")?;
                    cut_addresses(&mut value);
                    let values = [value.into(), last.into()];
                    conn.execute_raw(Statement::from_sql_and_values(backend, changed.as_str(), values))
                        .await?;
                }
                if rows.len() < ROWS_AT_A_TIME {
                    break;
                }
            }
        }
        Ok(())
    }
}

/// A column of a row as JSON: a JSON column as it is, a text column parsed as JSON, and null
/// for an empty value or text that is not JSON.
fn json_in(row: &QueryResult, column: &str) -> Result<serde_json::Value, DbErr> {
    match row.try_get::<serde_json::Value>("", column) {
        Ok(value) => Ok(value),
        Err(_) => Ok(match row.try_get::<Option<String>>("", column)? {
            Some(text) => serde_json::from_str(&text).unwrap_or(serde_json::Value::Null),
            None => serde_json::Value::Null,
        }),
    }
}

impl Db {
    /// Every value of one column of one table, as JSON: a JSON column as it is, a text column
    /// parsed as JSON, and null for an empty value or text that is not JSON.
    pub async fn column_values(&self, table: &str, column: &str) -> Result<Vec<serde_json::Value>, Error> {
        let sql = format!("SELECT {} AS v FROM {}", quote(column), quote(table));
        let rows = self
            .conn()
            .query_all_raw(Statement::from_string(self.conn().get_database_backend(), sql))
            .await?;
        let mut values = Vec::with_capacity(rows.len());
        for row in rows {
            values.push(json_in(&row, "v")?);
        }
        Ok(values)
    }
}
