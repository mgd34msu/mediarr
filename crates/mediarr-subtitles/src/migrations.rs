//! Schema of the subtitle tables, for both database engines. A migration is never edited once
//! released, only followed by a new one.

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
        "subtitles_0001_tables"
    }
}

async fn index(
    m: &SchemaManager<'_>,
    name: &str,
    table: &str,
    columns: &[&str],
    unique: bool,
) -> Result<(), DbErr> {
    let mut statement = Index::create();
    statement.name(name).table(Alias::new(table));
    for column in columns {
        statement.col(Alias::new(*column));
    }
    if unique {
        statement.unique();
    }
    m.create_index(statement.to_owned()).await
}

#[async_trait::async_trait]
impl MigrationTrait for Tables {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("subtitle_profile")
                .col(big_pk_auto("id"))
                .col(string_len("name", 200))
                .col(string_len("profile_type", 20))
                .col(json_binary("items"))
                .col(json_binary_null("groups"))
                .col(integer_null("cutoff"))
                .col(boolean("original_format"))
                .col(json_binary("must_contain"))
                .col(json_binary("must_not_contain"))
                .col(string_len_null("tag", 200))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("subtitle_title_profile")
                .col(big_integer("title_id").primary_key())
                .col(big_integer_null("profile_id"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("subtitle_file")
                .col(big_pk_auto("id"))
                .col(big_integer("media_file_id"))
                .col(big_integer("title_id"))
                .col(string_len("language", 10))
                .col(boolean("forced"))
                .col(boolean("hi"))
                .col(text_null("path"))
                .col(big_integer("size"))
                .col(integer_null("embedded_track"))
                .col(string_len_null("codec", 60))
                .col(string_len_null("provider", 60))
                .col(integer_null("score"))
                .col(timestamp_with_time_zone("added_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ix_subtitle_file_media", "subtitle_file", &["media_file_id"], false).await?;
        index(m, "ix_subtitle_file_title", "subtitle_file", &["title_id"], false).await?;
        m.create_table(
            Table::create()
                .table("subtitle_wanted")
                .col(big_pk_auto("id"))
                .col(big_integer("media_file_id"))
                .col(big_integer("title_id"))
                .col(string_len("media_type", 60))
                .col(string_len("kind", 20))
                .col(string_len("language", 10))
                .col(boolean("forced"))
                .col(boolean("hi"))
                .col(text("label"))
                .col(timestamp_with_time_zone("added_at"))
                .col(timestamp_with_time_zone_null("first_search_at"))
                .col(timestamp_with_time_zone_null("last_search_at"))
                .col(integer("searches"))
                .to_owned(),
        )
        .await?;
        index(
            m,
            "ux_subtitle_wanted",
            "subtitle_wanted",
            &["media_file_id", "language", "forced", "hi"],
            true,
        )
        .await?;
        index(m, "ix_subtitle_wanted_title", "subtitle_wanted", &["title_id"], false).await?;
        m.create_table(
            Table::create()
                .table("subtitle_history")
                .col(big_pk_auto("id"))
                .col(string_len("action", 20))
                .col(big_integer_null("media_file_id"))
                .col(big_integer("title_id"))
                .col(string_len("media_type", 60))
                .col(string_len("kind", 20))
                .col(string_len_null("language", 20))
                .col(string_len_null("provider", 60))
                .col(text_null("subtitle_id"))
                .col(integer_null("score"))
                .col(integer_null("score_out_of"))
                .col(text("description"))
                .col(text_null("subtitles_path"))
                .col(text_null("video_path"))
                .col(json_binary("matched"))
                .col(json_binary("not_matched"))
                .col(big_integer_null("upgraded_from"))
                .col(text("label"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ix_subtitle_history_title", "subtitle_history", &["title_id"], false).await?;
        index(m, "ix_subtitle_history_media", "subtitle_history", &["media_file_id"], false).await?;
        index(m, "ix_subtitle_history_created", "subtitle_history", &["created_at"], false).await?;
        m.create_table(
            Table::create()
                .table("subtitle_blacklist")
                .col(big_pk_auto("id"))
                .col(big_integer("title_id"))
                .col(big_integer_null("media_file_id"))
                .col(string_len("media_type", 60))
                .col(string_len("provider", 60))
                .col(text("subtitle_id"))
                .col(string_len("language", 20))
                .col(text("label"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        index(m, "ix_subtitle_blacklist_title", "subtitle_blacklist", &["title_id"], false).await?;
        m.create_table(
            Table::create()
                .table("subtitle_provider_status")
                .col(string_len("provider", 60).primary_key())
                .col(timestamp_with_time_zone_null("throttled_until"))
                .col(string_len_null("throttle_reason", 60))
                .col(text_null("throttle_description"))
                .col(text_null("last_error"))
                .col(timestamp_with_time_zone_null("last_error_at"))
                .col(timestamp_with_time_zone_null("last_success_at"))
                .col(big_integer("searches"))
                .col(big_integer("downloads"))
                .col(big_integer("failures"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("subtitle_probe")
                .col(big_integer("media_file_id").primary_key())
                .col(text("path"))
                .col(big_integer("size"))
                .col(big_integer("modified"))
                .col(json_binary("data"))
                .col(timestamp_with_time_zone("probed_at"))
                .to_owned(),
        )
        .await
    }
}
