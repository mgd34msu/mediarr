//! Finding rows by a text inside their JSON data, such as the day an episode airs.

use sea_orm::sea_query::Expr;
use sea_orm::sea_query::extension::postgres::PgExpr;
use sea_orm::sea_query::extension::sqlite::SqliteExpr;
use sea_orm::{ConnectionTrait, DbErr, Statement};
use sea_orm_migration::SchemaManager;

use crate::Backend;
use crate::backup::quoted;

/// The text that the JSON column `column` holds under `key`; null when it holds none.
///
/// The key becomes a part of the statement and is not handed over beside it like other values:
/// an index of [`index_json_text`] is used only by a statement that names the key as the index
/// does.
pub fn json_text(backend: Backend, column: Expr, key: &str) -> Expr {
    let key = Expr::Constant(key.into());
    match backend {
        Backend::Postgres => PgExpr::cast_json_field(column, key),
        Backend::Sqlite => SqliteExpr::cast_json_field(column, key),
    }
}

/// Makes the index `name` for questions after a value of the column `first` and a range of what
/// [`json_text`] gives for `column` and `key`. Rows without such a text are not in it.
pub async fn index_json_text(
    m: &SchemaManager<'_>,
    name: &str,
    table: &str,
    first: &str,
    column: &str,
    key: &str,
) -> Result<(), DbErr> {
    // The builder of statements cannot write an index on an expression for SQLite.
    let text = format!("({} ->> '{}')", quoted(column), key.replace('\'', "''"));
    let (name, table, first) = (quoted(name), quoted(table), quoted(first));
    let sql = format!("CREATE INDEX {name} ON {table} ({first}, {text}) WHERE {text} IS NOT NULL");
    let conn = m.get_connection();
    conn.execute_raw(Statement::from_string(conn.get_database_backend(), sql)).await?;
    Ok(())
}
