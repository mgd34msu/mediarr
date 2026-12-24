//! A download id is whatever a download client calls a download. The folder clients call it by
//! the name of its release, which can be longer than the 190 characters the column held;
//! PostgreSQL then refused the record, where SQLite, which does not mind lengths, took it.

use mediarr_db::sea_orm::{DbBackend, DbErr};
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

migration!(HistoryDownloadId, "core_0012_history_download_id");
#[async_trait::async_trait]
impl MigrationTrait for HistoryDownloadId {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // SQLite cannot change a column, and has no need to.
        if m.get_database_backend() != DbBackend::Postgres {
            return Ok(());
        }
        m.alter_table(Table::alter().table("history").modify_column(text_null("download_id")).to_owned())
            .await
    }
}
