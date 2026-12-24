//! The files beside videos are looked up by their version and path, and by the video they
//! belong to. Without these a look-up reads the table of the whole library.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;

migration!(ExtraFileIndexes, "core_0011_extra_file_indexes");
#[async_trait::async_trait]
impl MigrationTrait for ExtraFileIndexes {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_index(
            Index::create()
                .name("ix_extra_file_version")
                .table("extra_file")
                .col("version_id")
                .col("relative_path")
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_extra_file_media").table("extra_file").col("media_file_id").to_owned(),
        )
        .await
    }
}
