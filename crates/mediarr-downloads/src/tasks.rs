//! The command that follows the downloads, and the housekeeping of old grabs.

use chrono::Duration;
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::entity::grab;
use crate::service::Downloads;

pub const REFRESH: &str = "RefreshMonitoredDownloads";

/// How long finished grabs are kept.
const KEEP_FINISHED_DAYS: i64 = 180;

/// Asks the clients about Mediarr's downloads and handles finished and failed ones.
#[derive(Debug)]
pub struct RefreshCommand(pub Downloads);

#[async_trait::async_trait]
impl CommandHandler for RefreshCommand {
    fn name(&self) -> &'static str {
        REFRESH
    }

    fn label(&self) -> String {
        "Check downloads".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        self.0.refresh_monitored().await.map(Some).map_err(|error| error.to_string())
    }
}

/// Forgets grabs that were finished long ago.
#[derive(Debug)]
pub struct GrabsJob(pub Downloads);

#[async_trait::async_trait]
impl HousekeepingJob for GrabsJob {
    fn name(&self) -> &'static str {
        "finished grabs"
    }

    async fn run(&self) -> Result<String, String> {
        let before = mediarr_db::now() - Duration::days(KEEP_FINISHED_DAYS);
        let gone = self
            .0
            .inner
            .db
            .write(|txn| async move {
                let gone = grab::Entity::delete_many()
                    .filter(grab::Column::FinishedAt.lt(before))
                    .exec(&*txn)
                    .await?;
                Ok::<_, crate::Error>(gone.rows_affected)
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(format!("removed {gone} finished grabs"))
    }
}
