//! What the release a file came from holds. The name of a season pack is not that of one of its
//! files, so without this nothing says any more that the file came with one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

migration!(MediaFileReleaseType, "core_0015_media_file_release_type");
#[async_trait::async_trait]
impl MigrationTrait for MediaFileReleaseType {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        let column = string_len_null("release_type", 30);
        m.alter_table(Table::alter().table("media_file").add_column(column).to_owned()).await
    }
}
