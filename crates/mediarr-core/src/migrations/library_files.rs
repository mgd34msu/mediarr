//! What the library keeps on disk and what happened to it: the identifiers titles have at
//! their metadata providers, the media files and the files beside them, the history, the
//! saved filters of lists and the rules that tag titles by themselves.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

migration!(LibraryFiles, "core_0010_library_files");
#[async_trait::async_trait]
impl MigrationTrait for LibraryFiles {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("title_link")
                .col(big_integer("title_id"))
                .col(string_len("source", 60))
                .col(string_len("value", 190))
                .col(string_len("media_type", 60))
                .primary_key(Index::create().col("title_id").col("source"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_title_link_title")
                        .from("title_link", "title_id")
                        .to("title", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_title_link_value")
                .table("title_link")
                .col("media_type")
                .col("source")
                .col("value")
                .to_owned(),
        )
        .await?;

        m.create_table(
            Table::create()
                .table("media_file")
                .col(big_pk_auto("id"))
                .col(big_integer("title_id"))
                .col(big_integer("version_id"))
                .col(json_binary("item_ids"))
                .col(text("relative_path"))
                .col(big_integer("size"))
                .col(json_binary("quality"))
                .col(string_len("quality_name", 190))
                .col(json_binary("languages"))
                .col(json_binary("custom_formats"))
                .col(integer("custom_format_score").default(0))
                .col(json_binary_null("media_info"))
                .col(string_len_null("release_group", 190))
                .col(string_len_null("edition", 190))
                .col(text_null("scene_name"))
                .col(text_null("original_path"))
                .col(json_binary("indexer_flags"))
                .col(timestamp_with_time_zone("added_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_media_file_title")
                        .from("media_file", "title_id")
                        .to("title", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_media_file_version")
                        .from("media_file", "version_id")
                        .to("title_version", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_media_file_title").table("media_file").col("title_id").to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_media_file_version").table("media_file").col("version_id").to_owned(),
        )
        .await?;

        m.create_table(
            Table::create()
                .table("extra_file")
                .col(big_pk_auto("id"))
                .col(big_integer("title_id"))
                .col(big_integer("version_id"))
                .col(big_integer_null("media_file_id"))
                .col(string_len("kind", 30))
                .col(string_len_null("consumer", 60))
                .col(text("relative_path"))
                .col(string_len("extension", 30))
                .col(string_len_null("language", 60))
                .col(json_binary("language_tags"))
                .col(string_len_null("hash", 128))
                .col(timestamp_with_time_zone("added_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_extra_file_title")
                        .from("extra_file", "title_id")
                        .to("title", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_extra_file_version")
                        .from("extra_file", "version_id")
                        .to("title_version", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_extra_file_title").table("extra_file").col("title_id").to_owned(),
        )
        .await?;

        m.create_table(
            Table::create()
                .table("history")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(big_integer_null("title_id"))
                .col(big_integer_null("version_id"))
                .col(json_binary("item_ids"))
                .col(string_len("event_type", 60))
                .col(text("source_title"))
                .col(json_binary_null("quality"))
                .col(string_len_null("quality_name", 190))
                .col(json_binary("languages"))
                .col(json_binary("custom_formats"))
                .col(integer("custom_format_score").default(0))
                .col(string_len_null("download_id", 190))
                .col(json_binary("data"))
                .col(timestamp_with_time_zone("date"))
                .to_owned(),
        )
        .await?;
        m.create_index(Index::create().name("ix_history_title").table("history").col("title_id").to_owned())
            .await?;
        m.create_index(Index::create().name("ix_history_date").table("history").col("date").to_owned())
            .await?;
        m.create_index(
            Index::create().name("ix_history_download").table("history").col("download_id").to_owned(),
        )
        .await?;

        m.create_table(
            Table::create()
                .table("custom_filter")
                .col(big_pk_auto("id"))
                .col(string_len("screen", 60))
                .col(string_len("label", 190))
                .col(json_binary("filters"))
                .to_owned(),
        )
        .await?;

        m.create_table(
            Table::create()
                .table("auto_tag")
                .col(big_pk_auto("id"))
                .col(string_len("name", 190))
                .col(string_len("name_key", 190).unique_key())
                .col(boolean("remove_tags_automatically").default(false))
                .col(json_binary("tags"))
                .col(json_binary("specifications"))
                .to_owned(),
        )
        .await
    }
}
