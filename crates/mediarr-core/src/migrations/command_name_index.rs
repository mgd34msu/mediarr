//! When a command last ran is looked up by its name. Without this a look-up reads the table of
//! all commands that are kept.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;

migration!(CommandNameIndex, "core_0014_command_name_index");
#[async_trait::async_trait]
impl MigrationTrait for CommandNameIndex {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_index(
            Index::create().name("ix_command_name").table("command").col("name").col("ended_at").to_owned(),
        )
        .await
    }
}
