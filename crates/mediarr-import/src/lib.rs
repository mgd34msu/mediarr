//! The files of the library, for every media type: importing finished downloads and files a
//! person picks, the import decisions, scanning the titles' folders, renaming and moving,
//! extra files, deleting files, the history of grabs and failures, and the wanted and
//! calendar views. A media type takes part by registering its [`MediaImport`] with the
//! [`Pipeline`]; everything here is the same for all of them.
//!
//! Every change on disk goes through the filesystem gate, so in safe mode nothing moves.

pub mod announce;
pub mod extras;
pub mod follow;
pub mod kind;
pub mod local;
pub mod manual;
pub mod organize;
pub mod pipeline;
pub mod scan;
pub mod specs;
pub mod transfer;
pub mod views;

use std::path::Path;
use std::sync::Arc;

use mediarr_core::Core;
use mediarr_core::extension::Extension;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_downloads::Downloads;
use mediarr_releases::service::Releases;

pub use kind::MediaImport;
pub use pipeline::{ImportItem, ImportRequest, ImportResult, Pipeline};
pub use transfer::ImportMode;

/// Attaches the pipeline. It comes after the release pipeline and the download clients; the
/// media types register with it once it is there.
#[derive(Debug, Default, Clone, Copy)]
pub struct ImportExtension;

pub fn extension() -> Arc<dyn Extension> {
    Arc::new(ImportExtension)
}

#[async_trait::async_trait]
impl Extension for ImportExtension {
    fn name(&self) -> &'static str {
        "import"
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        Vec::new()
    }

    async fn attach(&self, core: &Core) -> mediarr_core::Result<()> {
        let releases = core.service::<Releases>().ok_or_else(|| {
            mediarr_core::Error::Internal(
                "the release pipeline must be attached before the import pipeline".into(),
            )
        })?;
        let pipeline = Arc::new(Pipeline::new(core.clone(), releases));
        follow::spawn(pipeline.clone());
        core.health().register(Arc::new(ImportMechanismCheck(core.clone())));
        core.health().register(Arc::new(RecyclingBinCheck(core.clone())));
        core.housekeeping().register(Arc::new(OrphanedSubtitlesJob(core.clone())));
        core.commands().register(Arc::new(WantedSearch(pipeline.clone())))?;
        core.provide(pipeline);
        Ok(())
    }
}

/// Upstream's `ImportMechanismCheck`: finished downloads are not imported by themselves.
struct ImportMechanismCheck(Core);

#[async_trait::async_trait]
impl HealthCheck for ImportMechanismCheck {
    fn name(&self) -> &'static str {
        "ImportMechanismCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Some(downloads) = self.0.service::<Downloads>() else { return Vec::new() };
        if downloads.handling().enable_completed_download_handling {
            return Vec::new();
        }
        vec![HealthIssue {
            source: self.name().into(),
            level: Level::Warning,
            message: "Enable Completed Download Handling if possible".into(),
        }]
    }
}

/// Upstream's `RecyclingBinCheck`: the recycle bin is set but cannot be written to.
struct RecyclingBinCheck(Core);

#[async_trait::async_trait]
impl HealthCheck for RecyclingBinCheck {
    fn name(&self) -> &'static str {
        "RecyclingBinCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let settings = self.0.settings().get::<mediarr_core::media_settings::MediaManagementSettings>();
        let bin = settings.recycle_bin.trim();
        if bin.is_empty() {
            return Vec::new();
        }
        let path = Path::new(bin);
        let writable = match self.0.fs().metadata(path).await {
            Ok(meta) => meta.is_dir() && !meta.permissions().readonly(),
            Err(_) => false,
        };
        if writable {
            return Vec::new();
        }
        vec![HealthIssue {
            source: self.name().into(),
            level: Level::Error,
            message: format!(
                "Unable to write to configured recycling bin folder: {bin}. Ensure this path exists and is writable by the user running Mediarr"
            ),
        }]
    }
}

/// Upstream's `CleanupOrphanedSubtitleFiles` and `CleanupOrphanedExtraFiles`: records of
/// subtitles that lost their media file.
struct OrphanedSubtitlesJob(Core);

#[async_trait::async_trait]
impl HousekeepingJob for OrphanedSubtitlesJob {
    fn name(&self) -> &'static str {
        "extra files without a media file"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        let orphans = self.0.files().orphaned_extras().await.map_err(|e| e.to_string())?;
        let count = orphans.len();
        for extra in orphans {
            self.0.files().remove_extra(extra.id).await.map_err(|e| e.to_string())?;
        }
        Ok(format!("removed {count} records"))
    }
}

/// Searches for everything a media type still wants, missing or below the cutoff, from the
/// wanted screens of any media type.
struct WantedSearch(Arc<Pipeline>);

#[async_trait::async_trait]
impl mediarr_core::commands::CommandHandler for WantedSearch {
    fn name(&self) -> &'static str {
        "WantedSearch"
    }

    fn long_running(&self) -> bool {
        true
    }

    fn validate(&self, body: &serde_json::Value) -> std::result::Result<(), String> {
        match body.get("mediaType").and_then(serde_json::Value::as_str) {
            Some(media_type) if self.0.media_types().iter().any(|m| m == media_type) => Ok(()),
            _ => Err(format!("WantedSearch needs a mediaType, one of {}", self.0.media_types().join(", "))),
        }
    }

    async fn run(
        &self,
        ctx: &mediarr_core::commands::CommandContext,
        body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let media_type = body.get("mediaType").and_then(serde_json::Value::as_str).unwrap_or_default();
        let cutoff = body.get("cutoff").and_then(serde_json::Value::as_bool).unwrap_or(false);
        let user = ctx.trigger == mediarr_core::commands::Trigger::Manual;
        self.0.search_wanted(media_type, cutoff, user).await.map(Some).map_err(|e| e.to_string())
    }
}
