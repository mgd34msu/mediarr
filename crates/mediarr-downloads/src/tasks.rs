//! The command that follows the downloads, and the housekeeping of old grabs.

use std::sync::atomic::Ordering;

use chrono::Duration;
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity, Priority, Status, Trigger};
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter};

use crate::entity::grab;
use crate::service::{Downloads, Inner};

pub const REFRESH: &str = "RefreshMonitoredDownloads";
pub const PROCESS: &str = "ProcessMonitoredDownloads";

/// How long after a grab the clients are asked about it. Grabs close together share one check.
const AFTER_GRAB: std::time::Duration = std::time::Duration::from_secs(5);

/// How long after a check another one is asked for, when that one may have come too early for a
/// grab.
const AFTER_CHECK: std::time::Duration = std::time::Duration::from_secs(1);

/// How long finished grabs are kept after they ended and were last seen in their client.
const KEEP_FINISHED_DAYS: i64 = 180;

/// Asks the clients about Mediarr's downloads. Finished and failed ones are handled by
/// [`ProcessCommand`], which this queues, so that the next check does not wait for an import.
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

    /// The downloads are looked at every minute, whatever else keeps the workers busy.
    fn takes_worker(&self) -> bool {
        false
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        self.0.refresh_monitored().await.map(Some).map_err(|error| error.to_string())
    }
}

/// Imports finished downloads, deals with failed ones and removes those that are done.
#[derive(Debug)]
pub struct ProcessCommand(pub Downloads);

#[async_trait::async_trait]
impl CommandHandler for ProcessCommand {
    fn name(&self) -> &'static str {
        PROCESS
    }

    fn label(&self) -> String {
        "Handle finished downloads".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    /// What is finished is imported at once, also while long tasks have the workers; and one
    /// large import does not keep a worker from the others.
    fn takes_worker(&self) -> bool {
        false
    }

    async fn run(&self, ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let stop = || ctx.is_cancelled();
        self.0.process_monitored(&stop).await.map(Some).map_err(|error| error.to_string())
    }
}

impl Downloads {
    /// Has the downloads checked a few seconds from now, so that what was just grabbed shows its
    /// progress without waiting for the next regular check.
    pub(crate) fn refresh_soon(&self) {
        if self.inner.refresh_planned.swap(true, Ordering::SeqCst) {
            return;
        }
        let downloads = self.clone();
        tokio::spawn(async move {
            let Inner { refresh_planned, refreshing, commands, .. } = &*downloads.inner;
            tokio::time::sleep(AFTER_GRAB).await;
            loop {
                refresh_planned.store(false, Ordering::SeqCst);
                let asked =
                    commands.push(REFRESH, serde_json::Value::Null, Priority::High, Trigger::System).await;
                match asked {
                    // That one was running already and may have asked the client before the grab.
                    Ok(command) if command.status == Status::Started => {}
                    Ok(_) => return,
                    Err(error) => {
                        tracing::debug!(%error, "the downloads could not be checked after a grab");
                        return;
                    }
                }
                // A grab since then plans a check of its own.
                if refresh_planned.swap(true, Ordering::SeqCst) {
                    return;
                }
                drop(refreshing.lock().await);
                tokio::time::sleep(AFTER_CHECK).await;
            }
        });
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
                    // A torrent that still seeds keeps its grab.
                    .filter(grab::Column::UpdatedAt.lt(before))
                    .exec(&*txn)
                    .await?;
                Ok::<_, crate::Error>(gone.rows_affected)
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(format!("removed {gone} finished grabs"))
    }
}

/// Blocklist entries of titles that are gone, and the standing of download clients that are
/// gone (upstream's `CleanupOrphanedBlocklist` and `CleanupOrphanedDownloadClientStatus`).
#[derive(Debug)]
pub struct OrphansJob(pub Downloads);

#[async_trait::async_trait]
impl HousekeepingJob for OrphansJob {
    fn name(&self) -> &'static str {
        "orphaned blocklist entries and download client statuses"
    }

    async fn run(&self) -> Result<String, String> {
        let (blocked, statuses) = self
            .0
            .inner
            .db
            .write(|txn| async move {
                let blocked = mediarr_db::cleanup::orphaned_blocklist(&txn).await?;
                let clients: Vec<i64> = crate::entity::client::Entity::find()
                    .all(&*txn)
                    .await?
                    .into_iter()
                    .map(|c| c.id)
                    .collect();
                let statuses = crate::entity::client_status::Entity::delete_many()
                    .filter(crate::entity::client_status::Column::ClientId.is_not_in(clients))
                    .exec(&*txn)
                    .await?
                    .rows_affected;
                Ok::<_, crate::Error>((blocked, statuses))
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(format!("removed {blocked} blocklist entries and {statuses} client statuses"))
    }
}

/// Failure times of download clients in the future (a clock that was wrong) are brought back
/// to now, and a client is not left disabled longer than the longest back-off (upstream's
/// `FixFutureDownloadClientStatusTimes`).
#[derive(Debug)]
pub struct FutureStatusJob(pub Downloads);

#[async_trait::async_trait]
impl HousekeepingJob for FutureStatusJob {
    fn name(&self) -> &'static str {
        "download client status times"
    }

    async fn run(&self) -> Result<String, String> {
        use mediarr_db::sea_orm::{ActiveModelTrait, ActiveValue::Set};
        let now = chrono::Utc::now();
        let longest = Duration::seconds(crate::store::BACK_OFF[crate::store::BACK_OFF.len() - 1]);
        let fixed = self
            .0
            .inner
            .db
            .write(|txn| async move {
                let mut fixed = 0u64;
                for row in crate::entity::client_status::Entity::find().all(&*txn).await? {
                    let future = |t: Option<chrono::DateTime<chrono::Utc>>| t.is_some_and(|t| t > now);
                    let too_far = row.disabled_till.is_some_and(|d| d - now > longest);
                    if !(future(row.initial_failure) || future(row.most_recent_failure) || too_far) {
                        continue;
                    }
                    let mut active: crate::entity::client_status::ActiveModel = row.clone().into();
                    if future(row.initial_failure) {
                        active.initial_failure = Set(Some(now));
                    }
                    if future(row.most_recent_failure) {
                        active.most_recent_failure = Set(Some(now));
                    }
                    if too_far {
                        active.disabled_till = Set(Some(now + longest));
                    }
                    active.update(&*txn).await?;
                    fixed += 1;
                }
                Ok::<_, crate::Error>(fixed)
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(format!("fixed {fixed} client statuses"))
    }
}
