//! Schema of the maintenance tables, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Tables), Box::new(ActedAt)]
}

#[derive(Debug)]
pub struct Tables;

impl MigrationName for Tables {
    fn name(&self) -> &str {
        "maintenance_0001_tables"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Tables {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("maintenance_rule")
                .col(big_pk_auto("id"))
                .col(string_len("name", 200))
                .col(string_len("kind", 20))
                .col(boolean("enabled"))
                .col(boolean("dry_run"))
                .col(big_integer("interval_minutes"))
                .col(json_binary("definition"))
                .col(timestamp_with_time_zone_null("last_run_at"))
                .col(timestamp_with_time_zone_null("next_run_at"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_maintenance_rule_name")
                .table("maintenance_rule")
                .col("name")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("maintenance_run")
                .col(big_pk_auto("id"))
                .col(big_integer("rule_id"))
                .col(string_len("rule_name", 200))
                .col(string_len("kind", 20))
                .col(boolean("dry_run"))
                .col(string_len("trigger", 20))
                .col(timestamp_with_time_zone("started_at"))
                .col(timestamp_with_time_zone("finished_at"))
                .col(string_len("status", 20))
                .col(integer("matched"))
                .col(integer("acted"))
                .col(integer("failed"))
                .col(integer("waiting"))
                .col(integer("excluded"))
                .col(text("message"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_maintenance_run_rule")
                .table("maintenance_run")
                .col("rule_id")
                .col("started_at")
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_maintenance_run_started")
                .table("maintenance_run")
                .col("started_at")
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("maintenance_run_item")
                .col(big_pk_auto("id"))
                .col(big_integer("run_id"))
                .col(string_len("subject", 20))
                .col(string_len("subject_key", 300))
                .col(big_integer_null("title_id"))
                .col(string_len("name", 500))
                .col(json_binary("reasons"))
                .col(string_len("outcome", 20))
                .col(json_binary("actions"))
                .col(text_null("note"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_maintenance_run_item_run")
                .table("maintenance_run_item")
                .col("run_id")
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("maintenance_candidate")
                .col(big_pk_auto("id"))
                .col(big_integer("rule_id"))
                .col(string_len("subject_key", 300))
                .col(timestamp_with_time_zone("first_matched_at"))
                .col(timestamp_with_time_zone("last_matched_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_maintenance_candidate_subject")
                .table("maintenance_candidate")
                .col("rule_id")
                .col("subject_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("maintenance_download_watch")
                .col(big_pk_auto("id"))
                .col(big_integer("client_id"))
                .col(string_len("download_id", 300))
                .col(timestamp_with_time_zone("first_seen_at"))
                .col(timestamp_with_time_zone("sampled_at"))
                .col(json_binary("samples"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_maintenance_download_watch_download")
                .table("maintenance_download_watch")
                .col("client_id")
                .col("download_id")
                .unique()
                .to_owned(),
        )
        .await
    }
}

/// When a rule acted on something that goes on matching it, so that it is not acted on again
/// at every run.
#[derive(Debug)]
pub struct ActedAt;

impl MigrationName for ActedAt {
    fn name(&self) -> &str {
        "maintenance_0002_acted_at"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for ActedAt {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table("maintenance_candidate")
                .add_column(timestamp_with_time_zone_null("acted_at"))
                .to_owned(),
        )
        .await
    }
}
