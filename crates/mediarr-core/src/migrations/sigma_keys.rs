//! The keys titles are searched and ordered by hold one form of the Greek sigma, as
//! `text::fold` writes it. Keys that were made with the form at the end of a word are changed
//! to it: a search in capitals did not find them.

use mediarr_db::sea_orm::sea_query::{Alias, Query};
use mediarr_db::sea_orm::{ConnectionTrait, DbErr};
use mediarr_db::sea_orm_migration::prelude::*;

migration!(SigmaKeys, "core_0013_sigma_keys");

fn col(name: &'static str) -> Alias {
    Alias::new(name)
}

/// The key with every final sigma made a sigma; nothing when it has none, or is not text.
fn changed(key: &[u8]) -> Option<String> {
    let key = std::str::from_utf8(key).ok()?;
    key.contains('ς').then(|| key.replace('ς', "σ"))
}

#[async_trait::async_trait]
impl MigrationTrait for SigmaKeys {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let conn = m.get_connection();
        let titles = conn
            .query_all(
                Query::select().columns([col("id"), col("search_key"), col("sort_key")]).from(col("title")),
            )
            .await?;
        for row in titles {
            let id: i64 = row.try_get("", "id")?;
            let search: String = row.try_get("", "search_key")?;
            let sort: Option<Vec<u8>> = row.try_get("", "sort_key")?;
            let search = changed(search.as_bytes());
            let sort = sort.as_deref().and_then(changed);
            if search.is_none() && sort.is_none() {
                continue;
            }
            let mut update = Query::update();
            update.table(col("title")).and_where(Expr::col(col("id")).eq(id));
            if let Some(search) = search {
                update.value(col("search_key"), search);
            }
            if let Some(sort) = sort {
                update.value(col("sort_key"), sort.into_bytes());
            }
            conn.execute(&update).await?;
        }
        // The text fields of a title's data that lists are sorted and filtered by. The keys
        // of numbers and of yes or no are not text with a sigma in it.
        let fields = conn
            .query_all(
                Query::select()
                    .columns([col("title_id"), col("field"), col("value")])
                    .from(col("title_sort")),
            )
            .await?;
        for row in fields {
            let value: Option<Vec<u8>> = row.try_get("", "value")?;
            let Some(value) = value.as_deref().and_then(changed) else { continue };
            let title_id: i64 = row.try_get("", "title_id")?;
            let field: String = row.try_get("", "field")?;
            conn.execute(
                Query::update()
                    .table(col("title_sort"))
                    .value(col("value"), value.into_bytes())
                    .and_where(Expr::col(col("title_id")).eq(title_id))
                    .and_where(Expr::col(col("field")).eq(field)),
            )
            .await?;
        }
        Ok(())
    }
}
