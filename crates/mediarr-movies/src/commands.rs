//! The movie commands, by upstream's names and bodies, so scripts and tools that queue them
//! keep working.

use std::sync::Arc;

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::{Core, Error};
use mediarr_import::Pipeline;
use mediarr_import::manual::ManualImport;
use mediarr_import::transfer::ImportMode;
use mediarr_releases::decision::DecisionSource;
use mediarr_releases::search::{ReleaseSearch, SearchRequest};
use serde_json::Value;

use crate::MEDIA_TYPE;
use crate::service::MovieService;

pub const REFRESH_MOVIE: &str = "RefreshMovie";
pub const RESCAN_MOVIE: &str = "RescanMovie";
pub const RENAME_FILES: &str = "RenameFiles";
pub const RENAME_MOVIE: &str = "RenameMovie";
pub const RENAME_MOVIE_FOLDER: &str = "RenameMovieFolder";
pub const MOVE_MOVIE: &str = "MoveMovie";
pub const BULK_MOVE_MOVIE: &str = "BulkMoveMovie";
pub const MOVIES_SEARCH: &str = "MoviesSearch";
pub const MISSING_MOVIES_SEARCH: &str = "MissingMoviesSearch";
pub const CUTOFF_UNMET_MOVIES_SEARCH: &str = "CutoffUnmetMoviesSearch";
pub const DOWNLOADED_MOVIES_SCAN: &str = "DownloadedMoviesScan";
pub const MANUAL_IMPORT: &str = "ManualImport";
pub const REFRESH_COLLECTIONS: &str = "RefreshCollections";

type Outcome = std::result::Result<Option<String>, String>;

fn ids(body: &Value, plural: &str, singular: &str) -> Vec<i64> {
    let mut out: Vec<i64> = body
        .get(plural)
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(Value::as_i64).collect())
        .unwrap_or_default();
    out.extend(body.get(singular).and_then(Value::as_i64));
    out
}

fn pipeline(core: &Core) -> std::result::Result<Arc<Pipeline>, String> {
    core.service::<Pipeline>().ok_or_else(|| "the import pipeline is not running".to_string())
}

fn search(core: &Core) -> std::result::Result<Arc<ReleaseSearch>, String> {
    core.service::<ReleaseSearch>().ok_or_else(|| "the release search is not running".to_string())
}

fn movie_ids_or_all(body: &Value) -> Option<Vec<i64>> {
    let ids = ids(body, "movieIds", "movieId");
    (!ids.is_empty()).then_some(ids)
}

/// Every command of the module.
pub fn all(core: &Core, movies: &Arc<MovieService>) -> Vec<Arc<dyn CommandHandler>> {
    vec![
        Arc::new(RefreshMovie(movies.clone())),
        Arc::new(RescanMovie(core.clone())),
        Arc::new(RenameFiles(core.clone())),
        Arc::new(RenameMovie(core.clone())),
        Arc::new(RenameMovieFolder(core.clone())),
        Arc::new(MoveMovie(core.clone())),
        Arc::new(BulkMoveMovie(core.clone())),
        Arc::new(MoviesSearch(core.clone())),
        Arc::new(WantedSearch { core: core.clone(), cutoff: false }),
        Arc::new(WantedSearch { core: core.clone(), cutoff: true }),
        Arc::new(DownloadedMoviesScan(core.clone())),
        Arc::new(ManualImportCommand(core.clone())),
        Arc::new(RefreshCollections(movies.clone())),
    ]
}

struct RefreshMovie(Arc<MovieService>);

#[async_trait::async_trait]
impl CommandHandler for RefreshMovie {
    fn name(&self) -> &'static str {
        REFRESH_MOVIE
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        match movie_ids_or_all(&body) {
            Some(ids) => {
                for id in &ids {
                    self.0.refresh(*id, ctx.trigger).await.map_err(|e| e.to_string())?;
                }
                Ok(Some(format!("Refreshed {} movies", ids.len())))
            }
            None => {
                let force = body.get("isNewMovie").and_then(Value::as_bool).unwrap_or(false)
                    || ctx.trigger == mediarr_core::commands::Trigger::Manual;
                self.0.refresh_due(force, ctx.trigger).await.map(Some).map_err(|e| e.to_string())
            }
        }
    }
}

struct RescanMovie(Core);

#[async_trait::async_trait]
impl CommandHandler for RescanMovie {
    fn name(&self) -> &'static str {
        RESCAN_MOVIE
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        match movie_ids_or_all(&body) {
            Some(ids) => {
                for id in &ids {
                    pipeline.rescan_title(*id).await.map_err(|e| e.to_string())?;
                }
                Ok(Some(format!("Scanned {} movies", ids.len())))
            }
            None => {
                let mut count = 0;
                for id in self.0.library().title_ids(MEDIA_TYPE).await.map_err(|e| e.to_string())? {
                    if let Err(error) = pipeline.rescan_title(id).await {
                        tracing::warn!(id, %error, "a movie could not be scanned");
                    }
                    count += 1;
                }
                Ok(Some(format!("Scanned {count} movies")))
            }
        }
    }
}

struct RenameFiles(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameFiles {
    fn name(&self) -> &'static str {
        RENAME_FILES
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if body.get("movieId").and_then(Value::as_i64).is_none() {
            return Err("RenameFiles needs movieId".into());
        }
        Ok(())
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let movie = body.get("movieId").and_then(Value::as_i64).ok_or("RenameFiles needs movieId")?;
        let files = ids(&body, "files", "fileId");
        let count = pipeline(&self.0)?.rename_files(movie, &files).await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Renamed {count} files")))
    }
}

struct RenameMovie(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameMovie {
    fn name(&self) -> &'static str {
        RENAME_MOVIE
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        let mut count = 0;
        for id in ids(&body, "movieIds", "movieId") {
            count += pipeline.rename_files(id, &[]).await.map_err(|e| e.to_string())?;
        }
        Ok(Some(format!("Renamed {count} files")))
    }
}

struct RenameMovieFolder(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameMovieFolder {
    fn name(&self) -> &'static str {
        RENAME_MOVIE_FOLDER
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let ids = ids(&body, "movieIds", "movieId");
        let moved = pipeline(&self.0)?.rename_folders(&ids).await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Moved {moved} folders")))
    }
}

struct MoveMovie(Core);

#[async_trait::async_trait]
impl CommandHandler for MoveMovie {
    fn name(&self) -> &'static str {
        MOVE_MOVIE
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if body.get("movieId").and_then(Value::as_i64).is_none()
            || body.get("destinationPath").and_then(Value::as_str).is_none()
        {
            return Err("MoveMovie needs movieId and destinationPath".into());
        }
        Ok(())
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let movie = body.get("movieId").and_then(Value::as_i64).ok_or("MoveMovie needs movieId")?;
        let destination =
            body.get("destinationPath").and_then(Value::as_str).ok_or("MoveMovie needs destinationPath")?;
        let detail = self.0.library().get_title(movie).await.map_err(|e| e.to_string())?;
        let version = body
            .get("versionId")
            .and_then(Value::as_i64)
            .or_else(|| detail.title.versions.first().map(|v| v.id))
            .ok_or("the movie has no version")?;
        pipeline(&self.0)?
            .move_version(movie, version, destination, true)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some(format!("Moved {} to {destination}", detail.title.name)))
    }
}

struct BulkMoveMovie(Core);

#[async_trait::async_trait]
impl CommandHandler for BulkMoveMovie {
    fn name(&self) -> &'static str {
        BULK_MOVE_MOVIE
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let root = body
            .get("destinationRootFolder")
            .and_then(Value::as_str)
            .ok_or("BulkMoveMovie needs destinationRootFolder")?;
        let move_files = body.get("moveFiles").and_then(Value::as_bool).unwrap_or(true);
        let pipeline = pipeline(&self.0)?;
        let movies = body.get("movies").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut moved = 0;
        for entry in movies {
            let Some(id) = entry.get("movieId").and_then(Value::as_i64) else { continue };
            let detail = self.0.library().get_title(id).await.map_err(|e| e.to_string())?;
            for version in &detail.title.versions {
                let name = std::path::Path::new(&version.path)
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_default();
                let target = std::path::Path::new(root).join(name).display().to_string();
                pipeline
                    .move_version(id, version.id, &target, move_files)
                    .await
                    .map_err(|e| e.to_string())?;
                moved += 1;
            }
        }
        Ok(Some(format!("Moved {moved} movies")))
    }
}

struct MoviesSearch(Core);

#[async_trait::async_trait]
impl CommandHandler for MoviesSearch {
    fn name(&self) -> &'static str {
        MOVIES_SEARCH
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if ids(body, "movieIds", "movieId").is_empty() {
            return Err("MoviesSearch needs movieIds".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let search = search(&self.0)?;
        let source = if ctx.trigger == mediarr_core::commands::Trigger::Manual {
            DecisionSource::UserInvokedSearch
        } else {
            DecisionSource::Search
        };
        let mut grabbed = 0;
        let movie_ids = ids(&body, "movieIds", "movieId");
        for id in &movie_ids {
            let request = SearchRequest { title_id: *id, version_id: None, item_ids: Vec::new() };
            match search.automatic(&request, source).await {
                Ok(result) => grabbed += result.grabbed.len(),
                Err(error) if movie_ids.len() == 1 => return Err(error.to_string()),
                Err(error) => tracing::warn!(id, %error, "a movie could not be searched for"),
            }
        }
        Ok(Some(format!("Searched for {} movies, grabbed {grabbed}", movie_ids.len())))
    }
}

struct WantedSearch {
    core: Core,
    cutoff: bool,
}

#[async_trait::async_trait]
impl CommandHandler for WantedSearch {
    fn name(&self) -> &'static str {
        if self.cutoff { CUTOFF_UNMET_MOVIES_SEARCH } else { MISSING_MOVIES_SEARCH }
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, _body: Value) -> Outcome {
        let user = ctx.trigger == mediarr_core::commands::Trigger::Manual;
        pipeline(&self.core)?
            .search_wanted(MEDIA_TYPE, self.cutoff, user)
            .await
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

struct DownloadedMoviesScan(Core);

#[async_trait::async_trait]
impl CommandHandler for DownloadedMoviesScan {
    fn name(&self) -> &'static str {
        DOWNLOADED_MOVIES_SCAN
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        match body.get("path").and_then(Value::as_str) {
            Some(path) if std::path::Path::new(path).is_absolute() => Ok(()),
            _ => Err("DownloadedMoviesScan needs the whole path of a folder or file".into()),
        }
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let path = body.get("path").and_then(Value::as_str).ok_or("DownloadedMoviesScan needs path")?;
        let download_id = body.get("downloadClientId").and_then(Value::as_str);
        let mode: ImportMode =
            body.get("importMode").and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or_default();
        let results =
            pipeline(&self.0)?.import_folder(path, download_id, mode).await.map_err(|e| e.to_string())?;
        let imported = results.iter().filter(|r| r.imported).count();
        Ok(Some(format!("Imported {imported} of {} files", results.len())))
    }
}

struct ManualImportCommand(Core);

#[async_trait::async_trait]
impl CommandHandler for ManualImportCommand {
    fn name(&self) -> &'static str {
        MANUAL_IMPORT
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        serde_json::from_value::<ManualImport>(body.clone())
            .map(|_| ())
            .map_err(|e| format!("the manual import is not well formed: {e}"))
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let request: ManualImport = serde_json::from_value(body).map_err(|e| e.to_string())?;
        let results = pipeline(&self.0)?.manual_import(request).await.map_err(|e: Error| e.to_string())?;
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

struct RefreshCollections(Arc<MovieService>);

#[async_trait::async_trait]
impl CommandHandler for RefreshCollections {
    fn name(&self) -> &'static str {
        REFRESH_COLLECTIONS
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = ids(&body, "collectionIds", "collectionId");
        if wanted.is_empty() {
            return self.0.collections.refresh_all().await.map(Some).map_err(|e| e.to_string());
        }
        for id in &wanted {
            self.0.collections.refresh(*id).await.map_err(|e| e.to_string())?;
        }
        Ok(Some(format!("Refreshed {} collections", wanted.len())))
    }
}
