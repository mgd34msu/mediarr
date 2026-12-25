//! The files of the library, for every media type: importing finished downloads and files a
//! person picks, the import decisions, scanning the titles' folders, renaming and moving,
//! extra files, deleting files, the history of grabs and failures, and the wanted and
//! calendar views. A media type takes part by registering its [`MediaImport`] with the
//! [`Pipeline`]; everything here is the same for all of them.
//!
//! Every change on disk goes through the filesystem gate, so in safe mode nothing moves.

pub mod announce;
pub mod extras;
mod film;
pub mod follow;
pub mod group;
pub mod kind;
mod leftover;
pub mod local;
pub mod manual;
mod moving;
pub mod organize;
pub mod pipeline;
mod rows;
pub mod scan;
mod script;
pub mod specs;
pub mod transfer;
pub mod turns;
pub mod views;
pub mod watch;
mod whose;

use std::path::Path;
use std::sync::Arc;

use mediarr_core::Core;
use mediarr_core::extension::Extension;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_releases::service::Releases;

pub use group::{GroupContext, GroupImport, Identified};
pub use kind::MediaImport;
pub use pipeline::{ImportItem, ImportRequest, ImportResult, Pipeline};
pub use transfer::ImportMode;
pub use turns::{Work, answering_a_person};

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
        watch::spawn(pipeline.clone());
        core.health().register(Arc::new(RecyclingBinCheck(core.clone())));
        core.housekeeping().register(Arc::new(OrphanedSubtitlesJob(core.clone())));
        core.commands().register(Arc::new(WantedSearch(pipeline.clone())))?;
        core.commands().register(Arc::new(TitleSearch(core.clone())))?;
        core.commands().register(Arc::new(RenameFiles(pipeline.clone())))?;
        core.commands().register(Arc::new(ManualImportCommand(pipeline.clone())))?;
        let asked = Arc::downgrade(&pipeline);
        core.commands().ask_about_titles(move |id| asked.upgrade().is_some_and(|p| p.work_on(id).is_some()));
        core.provide(pipeline);
        Ok(())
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
        vec!["settings/mediaManagement", "rootFolder"]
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
        self.0
            .search_wanted_in(ctx, media_type, cutoff, user, None)
            .await
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

/// Looks for releases of one title of any media type, in some of its versions or all of
/// them, and grabs what is wanted (what approved requests start). With `scan` the folders of the
/// title are read first, so that nothing is searched for that is there already.
struct TitleSearch(Core);

#[async_trait::async_trait]
impl mediarr_core::commands::CommandHandler for TitleSearch {
    fn name(&self) -> &'static str {
        "TitleSearch"
    }

    fn validate(&self, body: &serde_json::Value) -> std::result::Result<(), String> {
        match body.get("titleId").and_then(serde_json::Value::as_i64) {
            Some(_) => Ok(()),
            None => Err("TitleSearch needs a titleId".into()),
        }
    }

    async fn run(
        &self,
        ctx: &mediarr_core::commands::CommandContext,
        body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        use mediarr_releases::decision::DecisionSource;
        use mediarr_releases::search::{ReleaseSearch, SearchRequest};
        let title_id =
            body.get("titleId").and_then(serde_json::Value::as_i64).ok_or("TitleSearch needs titleId")?;
        let search = self
            .0
            .service::<ReleaseSearch>()
            .ok_or_else(|| "the release search is not running".to_string())?;
        if body.get("scan").and_then(serde_json::Value::as_bool).unwrap_or(false)
            && let Some(pipeline) = self.0.service::<Pipeline>()
            && let Err(error) = pipeline.rescan_title(title_id).await
        {
            tracing::warn!(%error, title_id, "a title could not be scanned before the search for it");
        }
        let detail = self.0.library().get_title(title_id).await.map_err(|e| e.to_string())?;
        let asked: Vec<i64> = body
            .get("versionIds")
            .and_then(serde_json::Value::as_array)
            .map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect())
            .unwrap_or_default();
        let item_ids: Vec<i64> = body
            .get("itemIds")
            .and_then(serde_json::Value::as_array)
            .map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect())
            .unwrap_or_default();
        let source = if ctx.trigger == mediarr_core::commands::Trigger::Manual {
            DecisionSource::UserInvokedSearch
        } else {
            DecisionSource::Search
        };
        let mut grabbed = 0;
        for version in detail.title.versions.iter().filter(|v| asked.is_empty() || asked.contains(&v.id)) {
            let request = SearchRequest {
                title_id,
                version_id: Some(version.id),
                item_ids: item_ids.clone(),
                protocol: None,
            };
            let found = search.automatic_until(&request, source, &|| ctx.is_cancelled()).await;
            let Some(result) = found.map_err(|e| e.to_string())? else {
                return Ok(Some(format!(
                    "Stopped while searching for {}, grabbed {grabbed}",
                    detail.title.name
                )));
            };
            grabbed += result.grabbed.len();
        }
        Ok(Some(format!("Searched for {}, grabbed {grabbed}", detail.title.name)))
    }
}

/// The id of the title a command names, by the name each media type's API used for it.
fn title_id_of(body: &serde_json::Value) -> Option<i64> {
    ["titleId", "movieId", "seriesId", "artistId"]
        .iter()
        .find_map(|key| body.get(*key).and_then(serde_json::Value::as_i64))
}

/// Renames files of one title as the naming settings say: those named, or all of them.
struct RenameFiles(Arc<Pipeline>);

#[async_trait::async_trait]
impl mediarr_core::commands::CommandHandler for RenameFiles {
    fn name(&self) -> &'static str {
        "RenameFiles"
    }

    fn validate(&self, body: &serde_json::Value) -> std::result::Result<(), String> {
        match title_id_of(body) {
            Some(_) => Ok(()),
            None => Err("RenameFiles needs the title: movieId, seriesId, artistId or titleId".into()),
        }
    }

    fn titles(&self, body: &serde_json::Value) -> Vec<i64> {
        title_id_of(body).into_iter().collect()
    }

    async fn run(
        &self,
        _ctx: &mediarr_core::commands::CommandContext,
        body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let title = title_id_of(&body).ok_or("RenameFiles needs the title")?;
        let mut files: Vec<i64> = body
            .get("files")
            .and_then(serde_json::Value::as_array)
            .map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect())
            .unwrap_or_default();
        files.extend(body.get("fileId").and_then(serde_json::Value::as_i64));
        let count = self.0.rename_files(title, &files).await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Renamed {count} files")))
    }
}

/// Imports the files a person chose, for any media type.
struct ManualImportCommand(Arc<Pipeline>);

#[async_trait::async_trait]
impl mediarr_core::commands::CommandHandler for ManualImportCommand {
    fn name(&self) -> &'static str {
        "ManualImport"
    }

    fn validate(&self, body: &serde_json::Value) -> std::result::Result<(), String> {
        serde_json::from_value::<manual::ManualImport>(body.clone())
            .map(|_| ())
            .map_err(|e| format!("the manual import is not well formed: {e}"))
    }

    fn titles(&self, body: &serde_json::Value) -> Vec<i64> {
        let files = body.get("files").and_then(serde_json::Value::as_array);
        let ids = files.into_iter().flatten().filter_map(|file| file.get("titleId")?.as_i64());
        let distinct: std::collections::BTreeSet<i64> = ids.collect();
        distinct.into_iter().collect()
    }

    async fn run(
        &self,
        _ctx: &mediarr_core::commands::CommandContext,
        body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let request: manual::ManualImport = serde_json::from_value(body).map_err(|e| e.to_string())?;
        let results = self.0.manual_import(request).await.map_err(|e| e.to_string())?;
        let imported = results.iter().filter(|r| r.imported).count();
        let failures: Vec<String> = results
            .iter()
            .filter(|r| !r.imported)
            .map(|r| {
                format!(
                    "{}: {}",
                    r.path,
                    r.errors
                        .iter()
                        .cloned()
                        .chain(r.rejections.iter().map(|x| x.message.clone()))
                        .collect::<Vec<_>>()
                        .join("; ")
                )
            })
            .collect();
        if imported == 0 && !failures.is_empty() {
            return Err(failures.join("\n"));
        }
        Ok(Some(format!("Imported {imported} of {} files", results.len())))
    }
}
