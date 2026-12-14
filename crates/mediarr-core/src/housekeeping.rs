//! Housekeeping: the daily tidy-up of things that would otherwise grow without bound.
//!
//! Each part of the application that keeps history registers a job; the `Housekeeping`
//! command runs them all. One job failing does not stop the others.

use std::sync::{Arc, RwLock};

use crate::commands::{CommandContext, CommandHandler, CommandQueue, Exclusivity};
use crate::settings::{Section, SettingsStore};

pub const HOUSEKEEPING: &str = "Housekeeping";

#[async_trait::async_trait]
pub trait HousekeepingJob: Send + Sync + 'static {
    /// What the job tidies, as shown in the command's progress, for example `command history`.
    fn name(&self) -> &'static str;

    /// Does the work and says what was done, for example `removed 12 entries`.
    async fn run(&self) -> std::result::Result<String, String>;
}

#[derive(Clone, Default)]
pub struct Housekeeping {
    jobs: Arc<RwLock<Vec<Arc<dyn HousekeepingJob>>>>,
}

impl std::fmt::Debug for Housekeeping {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.jobs().iter().map(|j| j.name())).finish()
    }
}

impl Housekeeping {
    pub fn register(&self, job: Arc<dyn HousekeepingJob>) {
        self.jobs.write().unwrap_or_else(|e| e.into_inner()).push(job);
    }

    fn jobs(&self) -> Vec<Arc<dyn HousekeepingJob>> {
        self.jobs.read().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

#[async_trait::async_trait]
impl CommandHandler for Housekeeping {
    fn name(&self) -> &'static str {
        HOUSEKEEPING
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(
        &self,
        ctx: &CommandContext,
        _body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let mut done = Vec::new();
        let mut failed = Vec::new();
        for job in self.jobs() {
            if ctx.is_cancelled() {
                return Err("stopped on request".into());
            }
            ctx.progress(format!("Tidying {}", job.name())).await;
            match job.run().await {
                Ok(result) => done.push(format!("{}: {result}", job.name())),
                Err(reason) => {
                    tracing::warn!(job = job.name(), %reason, "a housekeeping job failed");
                    failed.push(format!("{}: {reason}", job.name()));
                }
            }
        }
        if failed.is_empty() {
            Ok(Some(if done.is_empty() { "Nothing to tidy".to_string() } else { done.join("; ") }))
        } else {
            Err(format!(
                "{} of {} jobs failed: {}",
                failed.len(),
                failed.len() + done.len(),
                failed.join("; ")
            ))
        }
    }
}

/// How long finished things are kept.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(default, rename_all = "camelCase")]
#[schema(default)]
pub struct HistorySettings {
    /// Days a finished command stays in the command history.
    pub command_history_days: u32,
}

impl Default for HistorySettings {
    fn default() -> Self {
        Self { command_history_days: 7 }
    }
}

impl HistorySettings {
    /// The fewest and the most days of history that can be asked for.
    pub const DAYS: std::ops::RangeInclusive<u32> = 1..=3650;

    /// Days of command history to keep. What is saved is checked when it is saved; a stored
    /// value outside the limits all the same is read as the nearest limit.
    pub fn kept_days(&self) -> u32 {
        self.command_history_days.clamp(*Self::DAYS.start(), *Self::DAYS.end())
    }
}

impl Section for HistorySettings {
    const KEY: &'static str = "history";

    fn validate(&self) -> std::result::Result<(), String> {
        if !Self::DAYS.contains(&self.command_history_days) {
            return Err("command history is kept for 1 to 3650 days".into());
        }
        Ok(())
    }
}

/// Removes finished commands older than the configured number of days.
#[derive(Debug)]
pub struct CommandHistoryJob {
    pub commands: CommandQueue,
    pub settings: SettingsStore,
}

#[async_trait::async_trait]
impl HousekeepingJob for CommandHistoryJob {
    fn name(&self) -> &'static str {
        "command history"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        let days = self.settings.get::<HistorySettings>().kept_days();
        let before = chrono::TimeDelta::try_days(i64::from(days))
            .and_then(|kept| mediarr_db::now().checked_sub_signed(kept))
            .ok_or_else(|| format!("{days} days ago is not a time"))?;
        let removed = self.commands.trim_history(before).await.map_err(|e| e.to_string())?;
        Ok(format!("removed {removed} older than {days} days"))
    }
}

/// Metadata files recorded with an absolute path (which a file within the title's folder
/// cannot have), and the older of two records of one metadata file (upstream's
/// `CleanupAbsolutePathMetadataFiles` and `CleanupDuplicateMetadataFiles`).
#[derive(Debug)]
pub struct MetadataFilesJob(pub mediarr_db::Db);

#[async_trait::async_trait]
impl HousekeepingJob for MetadataFilesJob {
    fn name(&self) -> &'static str {
        "metadata file records"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        use mediarr_db::sea_orm::{ConnectionTrait, Statement};
        let (absolute, duplicate) = self
            .0
            .write(|txn| async move {
                let backend = txn.get_database_backend();
                // A backslash in a pattern is an escape on PostgreSQL and a plain character on
                // SQLite.
                let backslash = if backend == mediarr_db::sea_orm::DbBackend::Postgres { "\\\\" } else { "\\" };
                let absolute = txn
                    .execute_raw(Statement::from_string(
                        backend,
                        format!(
                            "DELETE FROM extra_file WHERE kind = 'metadata' AND (relative_path LIKE '/%' \
                             OR relative_path LIKE '{backslash}%' OR relative_path LIKE '_:{backslash}%' \
                             OR relative_path LIKE '_:/%')"
                        ),
                    ))
                    .await?
                    .rows_affected();
                let duplicate = txn
                    .execute_raw(Statement::from_string(
                        backend,
                        "DELETE FROM extra_file WHERE id IN (SELECT MIN(id) FROM extra_file WHERE kind = 'metadata' \
                         GROUP BY version_id, relative_path HAVING COUNT(*) > 1)",
                    ))
                    .await?
                    .rows_affected();
                Ok::<_, crate::Error>((absolute, duplicate))
            })
            .await
            .map_err(|e| e.to_string())?;
        Ok(format!("removed {absolute} with absolute paths and {duplicate} duplicates"))
    }
}

/// Rows of the library whose title is gone, where the database did not remove them with it
/// (upstream's `CleanupOrphanedMovies`), and files recorded against another title than their
/// version's (upstream's `FixWronglyMatchedMovieFiles`).
#[derive(Debug)]
pub struct LibraryOrphansJob(pub mediarr_db::Db);

#[async_trait::async_trait]
impl HousekeepingJob for LibraryOrphansJob {
    fn name(&self) -> &'static str {
        "orphaned library rows"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        use mediarr_db::sea_orm::{ConnectionTrait, Statement};
        let (rows, files) = self
            .0
            .write(|txn| async move {
                let backend = txn.get_database_backend();
                let mut rows = 0;
                for sql in [
                    "DELETE FROM media_file WHERE title_id NOT IN (SELECT id FROM title)",
                    "DELETE FROM extra_file WHERE title_id NOT IN (SELECT id FROM title)",
                    "DELETE FROM item WHERE title_id NOT IN (SELECT id FROM title)",
                    "DELETE FROM title_version WHERE title_id NOT IN (SELECT id FROM title)",
                ] {
                    rows += txn.execute_raw(Statement::from_string(backend, sql)).await?.rows_affected();
                }
                let files = txn
                    .execute_raw(Statement::from_string(
                        backend,
                        "UPDATE media_file SET title_id = (SELECT v.title_id FROM title_version v WHERE v.id = media_file.version_id) \
                         WHERE version_id IN (SELECT id FROM title_version) \
                         AND title_id <> (SELECT v.title_id FROM title_version v WHERE v.id = media_file.version_id)",
                    ))
                    .await?
                    .rows_affected();
                Ok::<_, crate::Error>((rows, files))
            })
            .await
            .map_err(|e| e.to_string())?;
        Ok(format!("removed {rows} rows of titles that are gone and fixed the title of {files} files"))
    }
}
