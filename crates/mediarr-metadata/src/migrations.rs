//! Schema of the gateway's tables, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Cache), Box::new(Images), Box::new(Providers), Box::new(CacheSizes)]
}

#[derive(Debug)]
pub struct Cache;

impl MigrationName for Cache {
    fn name(&self) -> &str {
        "metadata_0001_cache"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Cache {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("metadata_cache")
                .col(big_pk_auto("id"))
                .col(string_len("provider", 40))
                .col(string_len("class", 40))
                .col(text("key"))
                .col(boolean("found"))
                .col(text("body"))
                .col(string_len_null("etag", 500))
                .col(string_len_null("last_modified", 100))
                .col(timestamp_with_time_zone("fetched_at"))
                .col(timestamp_with_time_zone("validated_at"))
                .col(timestamp_with_time_zone("expires_at"))
                .col(timestamp_with_time_zone("last_used_at"))
                .col(big_integer("size"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_metadata_cache_provider_key")
                .table("metadata_cache")
                .col("provider")
                .col("key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_metadata_cache_expires")
                .table("metadata_cache")
                .col("expires_at")
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_metadata_cache_used")
                .table("metadata_cache")
                .col("last_used_at")
                .to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Images;

impl MigrationName for Images {
    fn name(&self) -> &str {
        "metadata_0002_images"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Images {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("metadata_image")
                .col(big_pk_auto("id"))
                .col(text("url"))
                .col(string_len("provider", 40))
                .col(string_len("content_type", 40))
                .col(string_len("extension", 8))
                .col(integer("width"))
                .col(integer("height"))
                .col(big_integer("size"))
                .col(big_integer("variant_size"))
                .col(string_len_null("etag", 500))
                .col(string_len_null("last_modified", 100))
                .col(timestamp_with_time_zone("fetched_at"))
                .col(timestamp_with_time_zone("expires_at"))
                .col(timestamp_with_time_zone("last_used_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_metadata_image_url")
                .table("metadata_image")
                .col("url")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_metadata_image_used")
                .table("metadata_image")
                .col("last_used_at")
                .to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Providers;

impl MigrationName for Providers {
    fn name(&self) -> &str {
        "metadata_0003_providers"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Providers {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("metadata_provider")
                .col(string_len("id", 40).primary_key())
                .col(json_binary("credentials"))
                .col(boolean("key_rejected"))
                .col(timestamp_with_time_zone_null("contact_missed_at"))
                .col(timestamp_with_time_zone_null("last_success_at"))
                .col(timestamp_with_time_zone_null("last_error_at"))
                .col(text_null("last_error"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await
    }
}

/// The sizes of the answers, where they can be added up without reading the answers: a column
/// stored after a long text is found by reading all of the text.
#[derive(Debug)]
pub struct CacheSizes;

impl MigrationName for CacheSizes {
    fn name(&self) -> &str {
        "metadata_0004_cache_sizes"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for CacheSizes {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_index(
            Index::create()
                .name("ix_metadata_cache_sizes")
                .table("metadata_cache")
                .col("provider")
                .col("class")
                .col("found")
                .col("expires_at")
                .col("size")
                .to_owned(),
        )
        .await
    }
}
