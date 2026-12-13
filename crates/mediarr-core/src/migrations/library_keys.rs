//! The library's keys: what titles are searched and ordered by, what makes a title and an
//! item unique, the settings of a version, and the sortable fields of a title's data.

use std::collections::HashSet;

use mediarr_db::sea_orm::sea_query::{Alias, ExprTrait, Query};
use mediarr_db::sea_orm::{ConnectionTrait, DbErr};
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

use crate::text;

#[derive(Debug)]
pub struct LibraryKeys;

impl MigrationName for LibraryKeys {
    fn name(&self) -> &str {
        "core_0008_library_keys"
    }
}

fn col(name: &'static str) -> Alias {
    Alias::new(name)
}

#[async_trait::async_trait]
impl MigrationTrait for LibraryKeys {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // One column to a statement: SQLite adds columns one at a time.
        for column in [
            text("search_key").default("").to_owned(),
            // Filled in for every row below; no row is left without one.
            blob_null("sort_key"),
            text_null("foreign_key"),
        ] {
            m.alter_table(Table::alter().table("title").add_column(column).to_owned()).await?;
        }
        for column in [
            big_integer("parent_key").default(0).to_owned(),
            integer_null("number_key"),
            text_null("foreign_key"),
        ] {
            m.alter_table(Table::alter().table("item").add_column(column).to_owned()).await?;
        }
        m.alter_table(
            Table::alter().table("title_version").add_column(json_binary("data").default("{}")).to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("title_sort")
                .col(big_integer("title_id"))
                .col(string_len("field", 60))
                .col(blob_null("value"))
                .primary_key(Index::create().col("title_id").col("field"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_title_sort_title")
                        .from("title_sort", "title_id")
                        .to("title", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;

        fill_titles(m).await?;
        fill_items(m).await?;

        m.create_index(
            Index::create()
                .name("ux_title_type_foreign_key")
                .table("title")
                .col("media_type")
                .col("foreign_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_title_type_sort_key")
                .table("title")
                .col("media_type")
                .col("sort_key")
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_item_number")
                .table("item")
                .col("title_id")
                .col("parent_key")
                .col("kind")
                .col("number_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_item_foreign_key")
                .table("item")
                .col("title_id")
                .col("foreign_key")
                .unique()
                .to_owned(),
        )
        .await
    }
}

/// Gives every title its keys. Where two titles of one media type already have foreign ids
/// that differ only in case, the older keeps the place and the newer is left without a key:
/// both stay as they are, and no third can be added.
async fn fill_titles(m: &SchemaManager<'_>) -> Result<(), DbErr> {
    let conn = m.get_connection();
    let rows = conn
        .query_all(
            Query::select()
                .columns([col("id"), col("media_type"), col("foreign_id"), col("name"), col("sort_name")])
                .from(col("title"))
                .order_by(col("id"), Order::Asc),
        )
        .await?;
    let mut taken: HashSet<(String, String)> = HashSet::new();
    for row in rows {
        let id: i64 = row.try_get("", "id")?;
        let media_type: String = row.try_get("", "media_type")?;
        let foreign_id: String = row.try_get("", "foreign_id")?;
        let name: String = row.try_get("", "name")?;
        let sort_name: String = row.try_get("", "sort_name")?;
        let key = text::id_key(&foreign_id);
        let foreign_key = taken.insert((media_type, key.clone())).then_some(key);
        conn.execute(
            Query::update()
                .table(col("title"))
                .value(col("search_key"), text::search_key(&name))
                .value(col("sort_key"), text::sort_key(&sort_name))
                .value(col("foreign_key"), foreign_key)
                .and_where(Expr::col(col("id")).eq(id)),
        )
        .await?;
    }
    Ok(())
}

/// Gives every item its keys. Where a title already has two items of one kind with the same
/// number below the same parent, or two with the same foreign id, the older keeps the place
/// and the newer is left without that key: both stay as they are, and no third can be added.
async fn fill_items(m: &SchemaManager<'_>) -> Result<(), DbErr> {
    let conn = m.get_connection();
    conn.execute(
        Query::update()
            .table(col("item"))
            .value(col("parent_key"), Expr::col(col("parent_id")))
            .and_where(Expr::col(col("parent_id")).is_not_null()),
    )
    .await?;
    let rows = conn
        .query_all(
            Query::select()
                .columns([
                    col("id"),
                    col("title_id"),
                    col("parent_id"),
                    col("kind"),
                    col("number"),
                    col("foreign_id"),
                ])
                .from(col("item"))
                .order_by(col("id"), Order::Asc),
        )
        .await?;
    let mut numbers: HashSet<(i64, i64, String, i32)> = HashSet::new();
    let mut foreign: HashSet<(i64, String)> = HashSet::new();
    let mut numbered: Vec<i64> = Vec::new();
    for row in rows {
        let id: i64 = row.try_get("", "id")?;
        let title_id: i64 = row.try_get("", "title_id")?;
        let parent: Option<i64> = row.try_get("", "parent_id")?;
        let kind: String = row.try_get("", "kind")?;
        let number: Option<i32> = row.try_get("", "number")?;
        let foreign_id: Option<String> = row.try_get("", "foreign_id")?;
        if let Some(number) = number
            && numbers.insert((title_id, parent.unwrap_or(0), kind, number))
        {
            numbered.push(id);
        }
        let key = foreign_id.as_deref().map(text::id_key).filter(|key| !key.is_empty());
        if let Some(key) = key
            && foreign.insert((title_id, key.clone()))
        {
            conn.execute(
                Query::update()
                    .table(col("item"))
                    .value(col("foreign_key"), key)
                    .and_where(Expr::col(col("id")).eq(id)),
            )
            .await?;
        }
    }
    for chunk in numbered.chunks(500) {
        conn.execute(
            Query::update()
                .table(col("item"))
                .value(col("number_key"), Expr::col(col("number")))
                .and_where(Expr::col(col("id")).is_in(chunk.iter().copied())),
        )
        .await?;
    }
    Ok(())
}
