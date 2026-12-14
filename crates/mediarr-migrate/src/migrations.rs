//! Schema of the migration tables, for both database engines. A migration is never edited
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
        "migrate_0001_tables"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Tables {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // What each record of a source became here: the importer's memory, which makes a
        // second run update what the first one made instead of making it again.
        m.create_table(
            Table::create()
                .table("migration_map")
                .col(big_pk_auto("id"))
                .col(string_len("app", 20))
                .col(string_len("instance", 100))
                .col(string_len("kind", 50))
                .col(string_len("source_id", 300))
                .col(big_integer("target_id"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_migration_map_source")
                .table("migration_map")
                .col("app")
                .col("instance")
                .col("kind")
                .col("source_id")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_migration_map_target")
                .table("migration_map")
                .col("kind")
                .col("target_id")
                .to_owned(),
        )
        .await?;
        // Every run, dry or real, with its reconciliation report.
        m.create_table(
            Table::create()
                .table("migration_run")
                .col(big_pk_auto("id"))
                .col(boolean("dry_run"))
                .col(string_len("status", 20))
                .col(json_binary("sources"))
                .col(timestamp_with_time_zone("started_at"))
                .col(timestamp_with_time_zone_null("finished_at"))
                .col(big_integer("imported"))
                .col(big_integer("merged"))
                .col(big_integer("skipped"))
                .col(big_integer("failed"))
                .col(text("message"))
                .col(json_binary("report"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_migration_run_started")
                .table("migration_run")
                .col("started_at")
                .to_owned(),
        )
        .await
    }
}
