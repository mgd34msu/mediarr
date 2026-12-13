//! Schema owned by the audiobooks module.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

#[derive(Debug)]
pub struct Checks;

impl MigrationName for Checks {
    fn name(&self) -> &str {
        "audiobook_0001_check"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Checks {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("audiobook_check")
                .col(big_pk_auto("id"))
                .col(big_integer("title_id"))
                .col(integer("chapters"))
                .col(timestamp_with_time_zone("checked_at"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_audiobook_check_title")
                        .from("audiobook_check", "title_id")
                        .to("title", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_audiobook_check_time")
                .table("audiobook_check")
                .col("checked_at")
                .to_owned(),
        )
        .await
    }
}
