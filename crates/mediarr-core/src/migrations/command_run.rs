//! Which dispatcher is running a command.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

migration!(CommandRun, "core_0007_command_run");
#[async_trait::async_trait]
impl MigrationTrait for CommandRun {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // Null while a command waits, and on rows written before this column existed.
        m.alter_table(Table::alter().table("command").add_column(string_len_null("run_id", 64)).to_owned())
            .await
    }
}
