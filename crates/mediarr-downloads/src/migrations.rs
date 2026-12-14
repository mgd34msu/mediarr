//! Schema of the download tables, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Clients), Box::new(RemotePathMappings), Box::new(Blocklist), Box::new(Grabs)]
}

#[derive(Debug)]
pub struct Clients;

impl MigrationName for Clients {
    fn name(&self) -> &str {
        "downloads_0001_clients"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Clients {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("download_client")
                .col(big_pk_auto("id"))
                .col(string_len("name", 200))
                .col(string_len("name_key", 200))
                .col(string_len("implementation", 60))
                .col(string_len("protocol", 20))
                .col(boolean("enable"))
                .col(integer("priority"))
                .col(boolean("remove_completed_downloads"))
                .col(boolean("remove_failed_downloads"))
                .col(json_binary("settings"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_download_client_name_key")
                .table("download_client")
                .col("name_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("download_client_status")
                .col(big_integer("client_id").primary_key())
                .col(timestamp_with_time_zone_null("initial_failure"))
                .col(timestamp_with_time_zone_null("most_recent_failure"))
                .col(integer("escalation_level"))
                .col(timestamp_with_time_zone_null("disabled_till"))
                .col(text_null("last_error"))
                .to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct RemotePathMappings;

impl MigrationName for RemotePathMappings {
    fn name(&self) -> &str {
        "downloads_0002_remote_path_mappings"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for RemotePathMappings {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("remote_path_mapping")
                .col(big_pk_auto("id"))
                .col(string_len("host", 255))
                .col(text("remote_path"))
                .col(text("local_path"))
                .to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Blocklist;

impl MigrationName for Blocklist {
    fn name(&self) -> &str {
        "downloads_0003_blocklist"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Blocklist {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("blocklist")
                .col(big_pk_auto("id"))
                .col(string_len_null("media_type", 40))
                .col(big_integer_null("title_id"))
                .col(big_integer_null("version_id"))
                .col(json_binary("item_ids"))
                .col(text("source_title"))
                .col(string_len_null("quality", 100))
                .col(json_binary("languages"))
                .col(big_integer_null("size"))
                .col(string_len("protocol", 20))
                .col(string_len_null("indexer", 200))
                .col(json_binary("indexer_flags"))
                .col(timestamp_with_time_zone_null("published_at"))
                .col(timestamp_with_time_zone("blocked_at"))
                .col(text_null("message"))
                .col(string_len_null("torrent_info_hash", 100))
                .col(string_len_null("download_client", 200))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_blocklist_title").table("blocklist").col("title_id").to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_blocklist_hash").table("blocklist").col("torrent_info_hash").to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_blocklist_blocked_at").table("blocklist").col("blocked_at").to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Grabs;

impl MigrationName for Grabs {
    fn name(&self) -> &str {
        "downloads_0004_grabs"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Grabs {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("download_grab")
                .col(big_pk_auto("id"))
                .col(big_integer_null("client_id"))
                .col(string_len("client_name", 200))
                .col(string_len_null("download_id", 255))
                .col(string_len("protocol", 20))
                .col(string_len_null("media_type", 40))
                .col(big_integer_null("title_id"))
                .col(big_integer_null("version_id"))
                .col(json_binary("item_ids"))
                .col(text("source_title"))
                .col(string_len_null("indexer", 200))
                .col(json_binary("release"))
                .col(string_len("state", 30))
                .col(string_len("status", 20))
                .col(json_binary("status_messages"))
                .col(text_null("output_path"))
                .col(timestamp_with_time_zone("grabbed_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .col(timestamp_with_time_zone_null("finished_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_download_grab_download_id")
                .table("download_grab")
                .col("download_id")
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_download_grab_title").table("download_grab").col("title_id").to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_download_grab_state").table("download_grab").col("state").to_owned(),
        )
        .await
    }
}
