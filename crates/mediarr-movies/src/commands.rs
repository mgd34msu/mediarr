//! The movie commands, by upstream's names and bodies, so scripts and tools that queue them
//! keep working.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::{Core, Error, Result};
use mediarr_import::transfer::ImportMode;
use mediarr_import::{Pipeline, Work};
use mediarr_releases::decision::DecisionSource;
use mediarr_releases::search::{ReleaseSearch, SearchRequest};
use serde_json::Value;

use crate::MEDIA_TYPE;
use crate::service::MovieService;

pub const REFRESH_MOVIE: &str = "RefreshMovie";
pub const RESCAN_MOVIE: &str = "RescanMovie";
pub const RENAME_MOVIE: &str = "RenameMovie";
pub const RENAME_MOVIE_FOLDER: &str = "RenameMovieFolder";
pub const MOVE_MOVIE: &str = "MoveMovie";
pub const BULK_MOVE_MOVIE: &str = "BulkMoveMovie";
pub const MOVIES_SEARCH: &str = "MoviesSearch";
pub const MISSING_MOVIES_SEARCH: &str = "MissingMoviesSearch";
pub const CUTOFF_UNMET_MOVIES_SEARCH: &str = "CutoffUnmetMoviesSearch";
pub const DOWNLOADED_MOVIES_SCAN: &str = "DownloadedMoviesScan";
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

fn movie_ids(body: &Value) -> Vec<i64> {
    ids(body, "movieIds", "movieId")
}

fn movie_ids_or_all(body: &Value) -> Option<Vec<i64>> {
    let ids = movie_ids(body);
    (!ids.is_empty()).then_some(ids)
}

/// The ids under `key` in the entries of a list, as the commands that move many titles have them.
fn ids_of_each(body: &Value, list: &str, key: &str) -> Vec<i64> {
    let entries = body.get(list).and_then(Value::as_array);
    entries.into_iter().flatten().filter_map(|entry| entry.get(key)?.as_i64()).collect()
}

/// How a command over several titles went: one that fails does not keep the others from
/// being done.
#[derive(Default)]
struct Tally {
    done: usize,
    failed: Vec<String>,
}

impl Tally {
    /// Notes a title that failed, by its name when the library still has it.
    async fn failed(&mut self, core: &Core, id: i64, error: impl std::fmt::Display) {
        let found = core.library().titles(&[id]).await.ok().and_then(|mut t| t.pop());
        // Without a name the error has to say by itself which title it is about.
        let said = found.map_or_else(|| error.to_string(), |title| format!("{}: {error}", title.name));
        tracing::warn!(id, "Not done: {said}");
        self.failed.push(said);
    }

    /// How many were done, for the closing message, of the `all` that were asked for.
    fn count(&self, all: usize) -> String {
        if self.done == all { all.to_string() } else { format!("{} of {all}", self.done) }
    }

    /// The closing message. With nothing done at all the command has failed.
    fn report(mut self, done: String, not_done: &str) -> Outcome {
        const NAMED: usize = 10;
        if self.failed.is_empty() {
            return Ok(Some(done));
        }
        if self.done == 0 && self.failed.len() == 1 {
            return Err(self.failed.remove(0));
        }
        let mut named: Vec<String> = self.failed.iter().take(NAMED).cloned().collect();
        if self.failed.len() > NAMED {
            named.push(format!("and {} more", self.failed.len() - NAMED));
        }
        let message = format!("{done}. {not_done}: {}", named.join("; "));
        if self.done == 0 { Err(message) } else { Ok(Some(message)) }
    }
}

/// Shows how far a command over many titles is, every `every` of them.
async fn progress(ctx: &CommandContext, doing: &str, done: usize, of: usize, every: usize) {
    if done > 0 && done.is_multiple_of(every) {
        ctx.progress(format!("{doing}, {done} of {of} done")).await;
    }
}

/// Every command of the module.
pub fn all(core: &Core, movies: &Arc<MovieService>) -> Vec<Arc<dyn CommandHandler>> {
    vec![
        Arc::new(RefreshMovie(movies.clone())),
        Arc::new(RescanMovie(core.clone())),
        Arc::new(RenameMovie(core.clone())),
        Arc::new(RenameMovieFolder(core.clone())),
        Arc::new(MoveMovie(core.clone())),
        Arc::new(BulkMoveMovie(core.clone())),
        Arc::new(MoviesSearch(core.clone())),
        Arc::new(WantedSearch { core: core.clone(), cutoff: false }),
        Arc::new(WantedSearch { core: core.clone(), cutoff: true }),
        Arc::new(DownloadedMoviesScan(core.clone())),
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

    fn titles(&self, body: &Value) -> Vec<i64> {
        movie_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        match movie_ids_or_all(&body) {
            Some(ids) => {
                let mut tally = Tally::default();
                for (index, id) in ids.iter().enumerate() {
                    if ctx.is_cancelled() {
                        break;
                    }
                    progress(ctx, "Refreshing movies", index, ids.len(), 10).await;
                    match self.0.refresh(*id, ctx.trigger).await {
                        Ok(_) => tally.done += 1,
                        Err(error) => tally.failed(self.0.core(), *id, error).await,
                    }
                }
                let message = format!("Refreshed {} movies", tally.count(ids.len()));
                tally.report(message, "Not refreshed")
            }
            None => {
                let force = body.get("isNewMovie").and_then(Value::as_bool).unwrap_or(false)
                    || ctx.trigger == mediarr_core::commands::Trigger::Manual;
                self.0.refresh_due(force, ctx).await.map(Some).map_err(|e| e.to_string())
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

    fn titles(&self, body: &Value) -> Vec<i64> {
        movie_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        let ids = match movie_ids_or_all(&body) {
            Some(ids) => ids,
            None => self.0.library().title_ids(MEDIA_TYPE).await.map_err(|e| e.to_string())?,
        };
        let mut tally = Tally::default();
        for (index, id) in ids.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            progress(ctx, "Scanning movies", index, ids.len(), 50).await;
            match pipeline.rescan_title(*id).await {
                Ok(_) => tally.done += 1,
                Err(error) => tally.failed(&self.0, *id, error).await,
            }
        }
        let message = format!("Scanned {} movies", tally.count(ids.len()));
        tally.report(message, "Not scanned")
    }
}

struct RenameMovie(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameMovie {
    fn name(&self) -> &'static str {
        RENAME_MOVIE
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        movie_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        let mut count = 0;
        let mut tally = Tally::default();
        for id in movie_ids(&body) {
            if ctx.is_cancelled() {
                break;
            }
            match pipeline.rename_files(id, &[]).await {
                Ok(renamed) => {
                    count += renamed;
                    tally.done += 1;
                }
                Err(error) => tally.failed(&self.0, id, error).await,
            }
        }
        tally.report(format!("Renamed {count} files"), "Not renamed")
    }
}

struct RenameMovieFolder(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameMovieFolder {
    fn name(&self) -> &'static str {
        RENAME_MOVIE_FOLDER
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        movie_ids(body)
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let ids = movie_ids(&body);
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

    fn titles(&self, body: &Value) -> Vec<i64> {
        movie_ids(body)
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

/// The folder a version moves to when it goes to the folder `root`, whose id is given when it
/// is a root folder: with as many levels as it has below its present one. When its files go
/// along, it keeps apart from another version of the same title that is there already.
async fn place_below(
    core: &Core,
    version_id: i64,
    root: &str,
    root_id: Option<i64>,
    move_files: bool,
) -> Result<String> {
    if root_id.is_some() {
        let library = core.library();
        let held = if move_files {
            library.hold_folder_apart(version_id, root_id, None).await?
        } else {
            // The files are there already, so a folder of another name would have none of them.
            library.hold_folder(version_id, root_id, None).await?
        };
        // Kept only until this returns: the move asks for the folder itself.
        return Ok(held.path().to_string());
    }
    // Scripts can also name a folder inside a root folder.
    let (_, version) = core.library().version(version_id).await?;
    let name = Path::new(&version.path).file_name().unwrap_or_default();
    Ok(Path::new(root).join(name).display().to_string())
}

struct BulkMoveMovie(Core);

#[async_trait::async_trait]
impl CommandHandler for BulkMoveMovie {
    fn name(&self) -> &'static str {
        BULK_MOVE_MOVIE
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        ids_of_each(body, "movies", "movieId")
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let root = body
            .get("destinationRootFolder")
            .and_then(Value::as_str)
            .ok_or("BulkMoveMovie needs destinationRootFolder")?;
        let move_files = body.get("moveFiles").and_then(Value::as_bool).unwrap_or(true);
        let pipeline = pipeline(&self.0)?;
        let roots = self.0.root_folders().list(Some(MEDIA_TYPE)).await.map_err(|e| e.to_string())?;
        let root_id = roots.iter().find(|r| Path::new(&r.path) == Path::new(root)).map(|r| r.id);
        let movies = body.get("movies").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut moved = HashSet::new();
        let mut left = Vec::new();
        for (index, entry) in movies.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            let Some(id) = entry.get("movieId").and_then(Value::as_i64) else { continue };
            // A `versionId` moves that version alone.
            let only = entry.get("versionId").and_then(Value::as_i64);
            let detail = match self.0.library().get_title(id).await {
                Ok(detail) => detail,
                // Removed from the library since the move was asked for.
                Err(Error::NotFound(_)) => continue,
                Err(error) => return Err(error.to_string()),
            };
            let title = &detail.title.name;
            ctx.progress(format!("Moving {title} ({} of {})", index + 1, movies.len())).await;
            for version in detail.title.versions.iter().filter(|v| only.is_none_or(|id| id == v.id)) {
                let in_turn = async {
                    let target = place_below(&self.0, version.id, root, root_id, move_files).await?;
                    pipeline.move_version(id, version.id, &target, move_files).await
                };
                match pipeline.for_title(id, Work::Moving, in_turn).await {
                    Ok(_) => {
                        moved.insert(id);
                    }
                    // The trouble of this one alone, such as a folder another title uses.
                    Err(error @ (Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_))) => {
                        tracing::warn!(movie = %title, %error, "a movie could not be moved");
                        left.push(format!("{title}: {error}"));
                    }
                    // A disk that is full or gone would stop each of the others half way too.
                    Err(error) => {
                        return Err(format!(
                            "{title} could not be moved, and nothing after it was tried: {error}. Moved before it: {}",
                            moved.len()
                        ));
                    }
                }
            }
        }
        if left.is_empty() {
            Ok(Some(format!("Moved {} movies", moved.len())))
        } else {
            Err(format!("Moved {} movies. Not moved: {}", moved.len(), left.join("; ")))
        }
    }
}

struct MoviesSearch(Core);

#[async_trait::async_trait]
impl CommandHandler for MoviesSearch {
    fn name(&self) -> &'static str {
        MOVIES_SEARCH
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if movie_ids(body).is_empty() {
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
        let manual = ctx.trigger == mediarr_core::commands::Trigger::Manual;
        let mut grabbed = 0;
        let mut tally = Tally::default();
        let movie_ids = movie_ids(&body);
        'movies: for (index, id) in movie_ids.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            progress(ctx, "Searching for movies", index, movie_ids.len(), 10).await;
            let detail = match self.0.library().get_title(*id).await {
                Ok(detail) => detail,
                Err(error) => {
                    tally.failed(&self.0, *id, error).await;
                    continue;
                }
            };
            // Every monitored version; without one, the default version, which only a search a
            // person asked for takes anything for.
            let versions = &detail.title.versions;
            let mut wanted: Vec<i64> = versions.iter().filter(|v| v.monitored).map(|v| v.id).collect();
            if wanted.is_empty() && manual {
                wanted.extend(versions.iter().min_by_key(|v| v.position).map(|v| v.id));
            }
            let mut failure = None;
            for version_id in wanted {
                let request = SearchRequest {
                    title_id: *id,
                    version_id: Some(version_id),
                    item_ids: Vec::new(),
                    protocol: None,
                };
                match search.automatic_until(&request, source, &|| ctx.is_cancelled()).await {
                    Ok(Some(result)) => grabbed += result.grabbed.len(),
                    Ok(None) => break 'movies,
                    Err(error) => failure = Some(error),
                }
            }
            match failure {
                None => tally.done += 1,
                Some(error) => tally.failed(&self.0, *id, error).await,
            }
        }
        let message = format!("Searched for {} movies, grabbed {grabbed}", tally.count(movie_ids.len()));
        tally.report(message, "Not searched for")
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
            .search_wanted_in(ctx, MEDIA_TYPE, self.cutoff, user, None)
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
            Some(path) if Path::new(path).is_absolute() => Ok(()),
            _ => Err("DownloadedMoviesScan needs the whole path of a folder or file".into()),
        }
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let path = body.get("path").and_then(Value::as_str).ok_or("DownloadedMoviesScan needs path")?;
        let download_id = body.get("downloadClientId").and_then(Value::as_str);
        let mode: ImportMode =
            body.get("importMode").and_then(|m| serde_json::from_value(m.clone()).ok()).unwrap_or_default();
        let results = pipeline(&self.0)?
            .import_folder_of(Some(MEDIA_TYPE), path, download_id, mode)
            .await
            .map_err(|e| e.to_string())?;
        let imported = results.iter().filter(|r| r.imported).count();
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

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = ids(&body, "collectionIds", "collectionId");
        if wanted.is_empty() {
            return self.0.collections.refresh_all(ctx).await.map(Some).map_err(|e| e.to_string());
        }
        let mut tally = Tally::default();
        for id in &wanted {
            if ctx.is_cancelled() {
                break;
            }
            match self.0.collections.refresh(*id).await {
                Ok(_) => tally.done += 1,
                Err(error) => tally.failed.push(format!("collection {id}: {error}")),
            }
        }
        let message = format!("Refreshed {} collections", tally.count(wanted.len()));
        tally.report(message, "Not refreshed")
    }
}
