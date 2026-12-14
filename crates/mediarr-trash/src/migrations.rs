//! Schema of the guide sync's tables, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Tables)]
}

#[derive(Debug)]
pub struct Tables;

impl MigrationName for Tables {
    fn name(&self) -> &str {
        "trash_0001_tables"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Tables {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("trash_guide_cache")
                .col(big_pk_auto("id"))
                .col(string_len("reference", 200))
                .col(string_len_null("commit", 64))
                .col(string_len_null("etag", 200))
                .col(integer("format"))
                .col(text("guide"))
                .col(timestamp_with_time_zone("fetched_at"))
                .col(timestamp_with_time_zone("checked_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_trash_guide_cache_reference")
                .table("trash_guide_cache")
                .col("reference")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("trash_selection")
                .col(string_len("media_type", 60).primary_key())
                .col(json_binary("selection"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("trash_link")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(string_len("kind", 30))
                .col(string_len("trash_id", 64))
                .col(big_integer("local_id"))
                .col(json_binary("snapshot"))
                .col(timestamp_with_time_zone("synced_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_trash_link_trash_id")
                .table("trash_link")
                .col("media_type")
                .col("kind")
                .col("trash_id")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("trash_override")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(string_len("profile", 64))
                .col(string_len("field", 120))
                .col(json_binary("value"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_trash_override_field")
                .table("trash_override")
                .col("media_type")
                .col("profile")
                .col("field")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("trash_preview")
                .col(big_pk_auto("id"))
                .col(timestamp_with_time_zone("created_at"))
                .col(string_len("trigger", 20))
                .col(json_binary("plan"))
                .col(integer("pending"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("trash_sync_history")
                .col(big_pk_auto("id"))
                .col(timestamp_with_time_zone("started_at"))
                .col(timestamp_with_time_zone("finished_at"))
                .col(string_len("trigger", 20))
                .col(string_len("origin", 20))
                .col(string_len_null("commit", 64))
                .col(integer("applied"))
                .col(integer("failed"))
                .col(json_binary("items"))
                .col(text("summary"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_trash_sync_history_started")
                .table("trash_sync_history")
                .col("started_at")
                .to_owned(),
        )
        .await
    }
}
