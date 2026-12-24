//! Housekeeping of the import list tables.

use chrono::Utc;
use mediarr_core::entity::item as library_item;
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Query;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};

use crate::entity::{asked_album, item, list, status};
use crate::store::BACK_OFF;

/// Titles, and statuses, of lists that no longer exist (upstream
/// `CleanupOrphanedImportListMovies`).
#[derive(Debug)]
pub struct OrphanedItemsJob(pub Db);

#[async_trait::async_trait]
impl HousekeepingJob for OrphanedItemsJob {
    fn name(&self) -> &'static str {
        "orphaned import list titles"
    }

    async fn run(&self) -> Result<String, String> {
        let ids: Vec<i64> = list::Entity::find()
            .all(self.0.conn())
            .await
            .map_err(|e| e.to_string())?
            .into_iter()
            .map(|l| l.id)
            .collect();
        let items = item::Entity::delete_many()
            .filter(item::Column::ListId.is_not_in(ids.clone()))
            .exec(self.0.conn())
            .await
            .map_err(|e| e.to_string())?;
        let statuses = status::Entity::delete_many()
            .filter(status::Column::ListId.is_not_in(ids))
            .exec(self.0.conn())
            .await
            .map_err(|e| e.to_string())?;
        let library = Query::select().column(library_item::Column::Id).from(library_item::Entity).to_owned();
        asked_album::Entity::delete_many()
            .filter(asked_album::Column::ItemId.not_in_subquery(library))
            .exec(self.0.conn())
            .await
            .map_err(|e| e.to_string())?;
        Ok(format!("removed {} titles and {} statuses", items.rows_affected, statuses.rows_affected))
    }
}

/// Status times in the future (a clock that was wrong) are brought back to now (upstream
/// `FixFutureImportListStatusTimes`).
#[derive(Debug)]
pub struct FutureStatusJob(pub Db);

#[async_trait::async_trait]
impl HousekeepingJob for FutureStatusJob {
    fn name(&self) -> &'static str {
        "import list status times"
    }

    async fn run(&self) -> Result<String, String> {
        let now = Utc::now();
        let rows = status::Entity::find().all(self.0.conn()).await.map_err(|e| e.to_string())?;
        let longest = chrono::Duration::seconds(BACK_OFF[BACK_OFF.len() - 1]);
        let mut fixed = 0;
        for row in rows {
            let future = |t: Option<chrono::DateTime<Utc>>| t.is_some_and(|t| t > now);
            let too_far = row.disabled_till.is_some_and(|d| d - now > longest);
            if !(future(row.initial_failure)
                || future(row.most_recent_failure)
                || future(row.last_sync)
                || too_far)
            {
                continue;
            }
            let mut active: status::ActiveModel = row.clone().into();
            if future(row.initial_failure) {
                active.initial_failure = Set(Some(now));
            }
            if future(row.most_recent_failure) {
                active.most_recent_failure = Set(Some(now));
            }
            if future(row.last_sync) {
                active.last_sync = Set(Some(now));
            }
            if too_far {
                active.disabled_till = Set(Some(now + longest));
            }
            active.update(self.0.conn()).await.map_err(|e| e.to_string())?;
            fixed += 1;
        }
        Ok(format!("fixed {fixed} statuses"))
    }
}
