//! Schema of the tables owned by the core. Media-type modules add their own migrations after
//! these; a migration is never edited once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

/// Declares a migration type whose name is fixed text, so renaming the Rust type can never
/// change what is recorded in the database.
macro_rules! migration {
    ($ty:ident, $name:literal) => {
        #[derive(Debug)]
        pub struct $ty;
        impl MigrationName for $ty {
            fn name(&self) -> &str {
                $name
            }
        }
    };
}

mod calendar_indexes;
mod command_name_index;
mod command_run;
mod extra_file_indexes;
mod history_download_id;
mod library_files;
mod media_file_release_type;
mod sigma_keys;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![
        Box::new(Settings),
        Box::new(Tags),
        Box::new(RootFolders),
        Box::new(Library),
        Box::new(Commands),
        Box::new(Logs),
        Box::new(mediarr_db::SafeModeMark),
        Box::new(library_keys::LibraryKeys),
        Box::new(command_run::CommandRun),
        Box::new(library_files::LibraryFiles),
        Box::new(extra_file_indexes::ExtraFileIndexes),
        Box::new(history_download_id::HistoryDownloadId),
        Box::new(sigma_keys::SigmaKeys),
        Box::new(command_name_index::CommandNameIndex),
        Box::new(media_file_release_type::MediaFileReleaseType),
        Box::new(mediarr_db::cleanup::AddressesInFailures),
        Box::new(calendar_indexes::CalendarIndexes),
    ]
}

mod library_keys;

migration!(Settings, "core_0001_settings");
#[async_trait::async_trait]
impl MigrationTrait for Settings {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("setting")
                .col(string_len("key", 190).primary_key())
                .col(json_binary("value"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await
    }
}

migration!(Tags, "core_0002_tags");
#[async_trait::async_trait]
impl MigrationTrait for Tags {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create().table("tag").col(big_pk_auto("id")).col(string_len_uniq("label", 190)).to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("tag_link")
                .col(big_integer("tag_id"))
                .col(string_len("resource_kind", 60))
                .col(big_integer("resource_id"))
                .primary_key(Index::create().col("tag_id").col("resource_kind").col("resource_id"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_tag_link_tag")
                        .from("tag_link", "tag_id")
                        .to("tag", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_tag_link_resource")
                .table("tag_link")
                .col("resource_kind")
                .col("resource_id")
                .to_owned(),
        )
        .await
    }
}

migration!(RootFolders, "core_0003_root_folders");
#[async_trait::async_trait]
impl MigrationTrait for RootFolders {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("root_folder")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(string_len_uniq("path", 1000))
                .col(string_len("name", 190))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await
    }
}

migration!(Library, "core_0004_library");
#[async_trait::async_trait]
impl MigrationTrait for Library {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("title")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(string_len("foreign_id", 190))
                .col(string_len("name", 500))
                .col(string_len("sort_name", 500))
                .col(integer_null("year"))
                .col(text_null("overview"))
                .col(json_binary("data"))
                .col(timestamp_with_time_zone("added_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_title_type_foreign")
                .table("title")
                .col("media_type")
                .col("foreign_id")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_title_type_sort")
                .table("title")
                .col("media_type")
                .col("sort_name")
                .to_owned(),
        )
        .await?;

        m.create_table(
            Table::create()
                .table("title_version")
                .col(big_pk_auto("id"))
                .col(big_integer("title_id"))
                .col(string_len("name", 190))
                .col(string_len("name_key", 190))
                .col(integer("position"))
                .col(big_integer_null("profile_id"))
                .col(big_integer_null("root_folder_id"))
                .col(string_len_uniq("path", 1500))
                .col(boolean("monitored"))
                .col(timestamp_with_time_zone("added_at"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_title_version_title")
                        .from("title_version", "title_id")
                        .to("title", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_title_version_root_folder")
                        .from("title_version", "root_folder_id")
                        .to("root_folder", "id")
                        .on_delete(ForeignKeyAction::SetNull),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_title_version_name")
                .table("title_version")
                .col("title_id")
                .col("name_key")
                .unique()
                .to_owned(),
        )
        .await?;

        m.create_table(
            Table::create()
                .table("item")
                .col(big_pk_auto("id"))
                .col(big_integer("title_id"))
                .col(big_integer_null("parent_id"))
                .col(string_len("kind", 60))
                .col(integer_null("number"))
                .col(string_len("name", 500))
                .col(string_len_null("foreign_id", 190))
                .col(json_binary("data"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_item_title")
                        .from("item", "title_id")
                        .to("title", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_item_parent")
                        .from("item", "parent_id")
                        .to("item", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(Index::create().name("ix_item_title").table("item").col("title_id").to_owned())
            .await?;
        m.create_index(Index::create().name("ix_item_parent").table("item").col("parent_id").to_owned())
            .await?;

        m.create_table(
            Table::create()
                .table("version_item")
                .col(big_integer("version_id"))
                .col(big_integer("item_id"))
                .col(boolean("monitored"))
                .primary_key(Index::create().col("version_id").col("item_id"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_version_item_version")
                        .from("version_item", "version_id")
                        .to("title_version", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_version_item_item")
                        .from("version_item", "item_id")
                        .to("item", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_version_item_item").table("version_item").col("item_id").to_owned(),
        )
        .await
    }
}

migration!(Commands, "core_0005_commands");
#[async_trait::async_trait]
impl MigrationTrait for Commands {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("command")
                .col(big_pk_auto("id"))
                .col(string_len("name", 190))
                .col(json_binary("body"))
                .col(text("body_key"))
                .col(small_integer("priority"))
                .col(string_len("status", 20))
                .col(string_len("trigger", 20))
                .col(timestamp_with_time_zone("queued_at"))
                .col(timestamp_with_time_zone_null("started_at"))
                .col(timestamp_with_time_zone_null("ended_at"))
                .col(text_null("message"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_command_status")
                .table("command")
                .col("status")
                .col("priority")
                .col("id")
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("scheduled_task")
                .col(string_len("name", 190).primary_key())
                .col(big_integer("interval_secs"))
                .col(timestamp_with_time_zone_null("last_execution"))
                .col(timestamp_with_time_zone_null("last_start"))
                .col(big_integer_null("last_duration_ms"))
                .to_owned(),
        )
        .await
    }
}

migration!(Logs, "core_0006_log");
#[async_trait::async_trait]
impl MigrationTrait for Logs {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("log")
                .col(big_pk_auto("id"))
                .col(timestamp_with_time_zone("time"))
                .col(small_integer("level"))
                .col(string_len("logger", 255))
                .col(text("message"))
                .col(json_binary("fields"))
                .col(text("search"))
                .to_owned(),
        )
        .await?;
        m.create_index(Index::create().name("ix_log_time").table("log").col("time").to_owned()).await?;
        m.create_index(Index::create().name("ix_log_level").table("log").col("level").to_owned()).await
    }
}
