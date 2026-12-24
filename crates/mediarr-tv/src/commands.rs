//! The series commands, by upstream Sonarr's names and bodies, so scripts and tools that
//! queue them keep working.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity, Trigger};
use mediarr_core::{Core, Error, Result};
use mediarr_import::transfer::ImportMode;
use mediarr_import::{Pipeline, Work};
use mediarr_releases::decision::DecisionSource;
use mediarr_releases::search::{ReleaseSearch, SearchRequest};
use serde_json::Value;

use crate::MEDIA_TYPE;
use crate::data;
use crate::service::SeriesService;

pub const REFRESH_SERIES: &str = "RefreshSeries";
pub const RESCAN_SERIES: &str = "RescanSeries";
pub const RENAME_SERIES: &str = "RenameSeries";
pub const RENAME_SERIES_FOLDER: &str = "RenameSeriesFolder";
pub const MOVE_SERIES: &str = "MoveSeries";
pub const BULK_MOVE_SERIES: &str = "BulkMoveSeries";
pub const SERIES_SEARCH: &str = "SeriesSearch";
pub const SEASON_SEARCH: &str = "SeasonSearch";
pub const EPISODE_SEARCH: &str = "EpisodeSearch";
pub const MISSING_EPISODE_SEARCH: &str = "MissingEpisodeSearch";
pub const CUTOFF_UNMET_EPISODE_SEARCH: &str = "CutoffUnmetEpisodeSearch";
pub const DOWNLOADED_EPISODES_SCAN: &str = "DownloadedEpisodesScan";
pub const UPDATE_SCENE_MAPPING: &str = "UpdateSceneMapping";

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

fn series_ids(body: &Value) -> Vec<i64> {
    ids(body, "seriesIds", "seriesId")
}

/// The ids under `key` in the entries of a list, as the commands that move many titles have them.
fn ids_of_each(body: &Value, list: &str, key: &str) -> Vec<i64> {
    let entries = body.get(list).and_then(Value::as_array);
    entries.into_iter().flatten().filter_map(|entry| entry.get(key)?.as_i64()).collect()
}

fn pipeline(core: &Core) -> std::result::Result<Arc<Pipeline>, String> {
    core.service::<Pipeline>().ok_or_else(|| "the import pipeline is not running".to_string())
}

fn search(core: &Core) -> std::result::Result<Arc<ReleaseSearch>, String> {
    core.service::<ReleaseSearch>().ok_or_else(|| "the release search is not running".to_string())
}

fn source(ctx: &CommandContext) -> DecisionSource {
    if ctx.trigger == Trigger::Manual { DecisionSource::UserInvokedSearch } else { DecisionSource::Search }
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
pub fn all(core: &Core, series: &Arc<SeriesService>) -> Vec<Arc<dyn CommandHandler>> {
    vec![
        Arc::new(RefreshSeries(series.clone())),
        Arc::new(RescanSeries(core.clone())),
        Arc::new(RenameSeries(core.clone())),
        Arc::new(RenameSeriesFolder(core.clone())),
        Arc::new(MoveSeries(core.clone())),
        Arc::new(BulkMoveSeries(core.clone())),
        Arc::new(SeriesSearch(core.clone())),
        Arc::new(SeasonSearch(core.clone())),
        Arc::new(EpisodeSearch(core.clone())),
        Arc::new(WantedSearch { core: core.clone(), cutoff: false }),
        Arc::new(WantedSearch { core: core.clone(), cutoff: true }),
        Arc::new(DownloadedEpisodesScan(core.clone())),
        Arc::new(UpdateSceneMapping(core.clone())),
    ]
}

struct RefreshSeries(Arc<SeriesService>);

#[async_trait::async_trait]
impl CommandHandler for RefreshSeries {
    fn name(&self) -> &'static str {
        REFRESH_SERIES
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        series_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = series_ids(&body);
        if wanted.is_empty() {
            let force = body.get("isNewSeries").and_then(Value::as_bool).unwrap_or(false)
                || ctx.trigger == Trigger::Manual;
            return self.0.refresh_due(force, ctx).await.map(Some).map_err(|e| e.to_string());
        }
        let mut tally = Tally::default();
        for (index, id) in wanted.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            progress(ctx, "Refreshing series", index, wanted.len(), 10).await;
            match self.0.refresh(*id, ctx.trigger).await {
                Ok(_) => tally.done += 1,
                Err(error) => tally.failed(self.0.core(), *id, error).await,
            }
        }
        let message = format!("Refreshed {} series", tally.count(wanted.len()));
        tally.report(message, "Not refreshed")
    }
}

struct RescanSeries(Core);

#[async_trait::async_trait]
impl CommandHandler for RescanSeries {
    fn name(&self) -> &'static str {
        RESCAN_SERIES
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        series_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        let mut wanted = series_ids(&body);
        if wanted.is_empty() {
            wanted = self.0.library().title_ids(MEDIA_TYPE).await.map_err(|e| e.to_string())?;
        }
        let mut tally = Tally::default();
        for (index, id) in wanted.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            progress(ctx, "Scanning series", index, wanted.len(), 50).await;
            match pipeline.rescan_title(*id).await {
                Ok(_) => tally.done += 1,
                Err(error) => tally.failed(&self.0, *id, error).await,
            }
        }
        let message = format!("Scanned {} series", tally.count(wanted.len()));
        tally.report(message, "Not scanned")
    }
}

/// Upstream's `RenameSeries`: the series' files get the names the naming settings give.
struct RenameSeries(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameSeries {
    fn name(&self) -> &'static str {
        RENAME_SERIES
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        series_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        let mut count = 0;
        let mut tally = Tally::default();
        for id in series_ids(&body) {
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

/// The series' folders get the name the naming settings give.
struct RenameSeriesFolder(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameSeriesFolder {
    fn name(&self) -> &'static str {
        RENAME_SERIES_FOLDER
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        series_ids(body)
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = series_ids(&body);
        let moved = pipeline(&self.0)?.rename_folders(&wanted).await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Moved {moved} folders")))
    }
}

struct MoveSeries(Core);

#[async_trait::async_trait]
impl CommandHandler for MoveSeries {
    fn name(&self) -> &'static str {
        MOVE_SERIES
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        series_ids(body)
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if body.get("seriesId").and_then(Value::as_i64).is_none()
            || body.get("destinationPath").and_then(Value::as_str).is_none()
        {
            return Err("MoveSeries needs seriesId and destinationPath".into());
        }
        Ok(())
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let series = body.get("seriesId").and_then(Value::as_i64).ok_or("MoveSeries needs seriesId")?;
        let destination =
            body.get("destinationPath").and_then(Value::as_str).ok_or("MoveSeries needs destinationPath")?;
        let detail = self.0.library().get_title(series).await.map_err(|e| e.to_string())?;
        let version = body
            .get("versionId")
            .and_then(Value::as_i64)
            .or_else(|| detail.title.versions.first().map(|v| v.id))
            .ok_or("the series has no version")?;
        pipeline(&self.0)?
            .move_version(series, version, destination, true)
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

struct BulkMoveSeries(Core);

#[async_trait::async_trait]
impl CommandHandler for BulkMoveSeries {
    fn name(&self) -> &'static str {
        BULK_MOVE_SERIES
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        ids_of_each(body, "series", "seriesId")
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let root = body
            .get("destinationRootFolder")
            .and_then(Value::as_str)
            .ok_or("BulkMoveSeries needs destinationRootFolder")?;
        let move_files = body.get("moveFiles").and_then(Value::as_bool).unwrap_or(true);
        let pipeline = pipeline(&self.0)?;
        let roots = self.0.root_folders().list(Some(MEDIA_TYPE)).await.map_err(|e| e.to_string())?;
        let root_id = roots.iter().find(|r| Path::new(&r.path) == Path::new(root)).map(|r| r.id);
        let series = body.get("series").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut moved = HashSet::new();
        let mut left = Vec::new();
        for (index, entry) in series.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            let Some(id) = entry.get("seriesId").and_then(Value::as_i64) else { continue };
            // A `versionId` moves that version alone.
            let only = entry.get("versionId").and_then(Value::as_i64);
            let detail = match self.0.library().get_title(id).await {
                Ok(detail) => detail,
                // Removed from the library since the move was asked for.
                Err(Error::NotFound(_)) => continue,
                Err(error) => return Err(error.to_string()),
            };
            let title = &detail.title.name;
            ctx.progress(format!("Moving {title} ({} of {})", index + 1, series.len())).await;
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
                        tracing::warn!(series = %title, %error, "a series could not be moved");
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
            Ok(Some(format!("Moved {} series", moved.len())))
        } else {
            Err(format!("Moved {} series. Not moved: {}", moved.len(), left.join("; ")))
        }
    }
}

/// Upstream's `SeriesSearch`: every monitored season of a series, a season pack first.
struct SeriesSearch(Core);

#[async_trait::async_trait]
impl CommandHandler for SeriesSearch {
    fn name(&self) -> &'static str {
        SERIES_SEARCH
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if series_ids(body).is_empty() {
            return Err("SeriesSearch needs seriesId".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let search = search(&self.0)?;
        let mut grabbed = 0;
        let mut tally = Tally::default();
        let wanted = series_ids(&body);
        for (index, id) in wanted.iter().enumerate() {
            progress(ctx, "Searching for series", index, wanted.len(), 10).await;
            let detail = match self.0.library().get_title(*id).await {
                Ok(detail) => detail,
                Err(error) => {
                    tally.failed(&self.0, *id, error).await;
                    continue;
                }
            };
            let now = chrono::Utc::now();
            let mut failure = None;
            for version in &detail.title.versions {
                // One search per monitored season with aired episodes, as upstream does.
                for season in data::seasons(&detail).iter().filter(|s| s.monitored_in.contains(&version.id)) {
                    let aired = data::episodes(&detail).iter().any(|e| {
                        e.item.parent_id == Some(season.id) && e.monitored_in(version.id) && e.has_aired(now)
                    });
                    if !aired || ctx.is_cancelled() {
                        continue;
                    }
                    let request = SearchRequest {
                        title_id: *id,
                        version_id: Some(version.id),
                        item_ids: vec![season.id],
                        protocol: None,
                    };
                    match search.automatic_until(&request, source(ctx), &|| ctx.is_cancelled()).await {
                        Ok(Some(result)) => grabbed += result.grabbed.len(),
                        // Cancelled, so this series is not counted as searched for.
                        Ok(None) => {}
                        Err(error) => failure = Some(error),
                    }
                }
            }
            if ctx.is_cancelled() {
                break;
            }
            match failure {
                None => tally.done += 1,
                Some(error) => tally.failed(&self.0, *id, error).await,
            }
        }
        let message = format!("Searched for {} series, grabbed {grabbed}", tally.count(wanted.len()));
        tally.report(message, "Not searched for")
    }
}

struct SeasonSearch(Core);

#[async_trait::async_trait]
impl CommandHandler for SeasonSearch {
    fn name(&self) -> &'static str {
        SEASON_SEARCH
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if body.get("seriesId").and_then(Value::as_i64).is_none()
            || body.get("seasonNumber").and_then(Value::as_i64).is_none()
        {
            return Err("SeasonSearch needs seriesId and seasonNumber".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let id = body.get("seriesId").and_then(Value::as_i64).ok_or("SeasonSearch needs seriesId")?;
        let number = body
            .get("seasonNumber")
            .and_then(Value::as_i64)
            .and_then(|n| i32::try_from(n).ok())
            .ok_or("SeasonSearch needs seasonNumber")?;
        let detail = self.0.library().get_title(id).await.map_err(|e| e.to_string())?;
        let season = data::seasons(&detail)
            .into_iter()
            .find(|s| s.number == Some(number))
            .ok_or_else(|| format!("{} has no season {number}", detail.title.name))?;
        let search = search(&self.0)?;
        let name = &detail.title.name;
        let mut grabbed = 0;
        for version in detail.title.versions.iter().filter(|v| v.monitored || ctx.trigger == Trigger::Manual)
        {
            let request = SearchRequest {
                title_id: id,
                version_id: Some(version.id),
                item_ids: vec![season.id],
                protocol: None,
            };
            let found = search.automatic_until(&request, source(ctx), &|| ctx.is_cancelled()).await;
            let Some(result) = found.map_err(|e| e.to_string())? else {
                return Ok(Some(format!(
                    "Stopped while searching for season {number} of {name}, grabbed {grabbed}"
                )));
            };
            grabbed += result.grabbed.len();
        }
        Ok(Some(format!("Searched for season {number} of {name}, grabbed {grabbed}")))
    }
}

struct EpisodeSearch(Core);

#[async_trait::async_trait]
impl CommandHandler for EpisodeSearch {
    fn name(&self) -> &'static str {
        EPISODE_SEARCH
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if ids(body, "episodeIds", "episodeId").is_empty() {
            return Err("EpisodeSearch needs episodeIds".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = ids(&body, "episodeIds", "episodeId");
        let search = search(&self.0)?;
        // The episodes of one series are searched for together.
        let mut by_title: std::collections::BTreeMap<i64, Vec<i64>> = std::collections::BTreeMap::new();
        let found = self.0.library().titles_of_items(&wanted).await.map_err(|e| e.to_string())?;
        let mut tally = Tally::default();
        for id in &wanted {
            match found.iter().find(|(item, ..)| item == id) {
                Some((_, title_id, kind)) if kind == "episode" => {
                    by_title.entry(*title_id).or_default().push(*id);
                }
                Some(_) => return Err(format!("item {id} is not an episode")),
                // Removed from the library since the search was asked for.
                None => tally.failed.push(format!("there is no episode {id}")),
            }
        }
        let mut grabbed = 0;
        let mut searched = 0;
        'titles: for (title_id, items) in by_title {
            let detail = match self.0.library().get_title(title_id).await {
                Ok(detail) => detail,
                Err(error) => {
                    tally.failed(&self.0, title_id, error).await;
                    continue;
                }
            };
            let versions = &detail.title.versions;
            // Upstream searches each episode on its own.
            for item in items {
                if ctx.is_cancelled() {
                    break 'titles;
                }
                progress(ctx, "Searching for episodes", searched, wanted.len(), 10).await;
                searched += 1;
                // Every version that monitors it; without one, the default version.
                let monitored_in = data::episodes(&detail)
                    .iter()
                    .find(|e| e.item.id == item)
                    .map(|e| e.item.monitored_in.clone())
                    .unwrap_or_default();
                let mut of: Vec<i64> = versions
                    .iter()
                    .filter(|v| v.monitored && monitored_in.contains(&v.id))
                    .map(|v| v.id)
                    .collect();
                if of.is_empty() {
                    of.extend(versions.iter().min_by_key(|v| v.position).map(|v| v.id));
                }
                let mut failure = None;
                for version_id in of {
                    let request = SearchRequest {
                        title_id,
                        version_id: Some(version_id),
                        item_ids: vec![item],
                        protocol: None,
                    };
                    match search.automatic_until(&request, source(ctx), &|| ctx.is_cancelled()).await {
                        Ok(Some(result)) => grabbed += result.grabbed.len(),
                        Ok(None) => break 'titles,
                        Err(error) => failure = Some(error),
                    }
                }
                match failure {
                    None => tally.done += 1,
                    Some(error) => tally.failed(&self.0, title_id, error).await,
                }
            }
        }
        let message = format!("Searched for {} episodes, grabbed {grabbed}", tally.count(wanted.len()));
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
        if self.cutoff { CUTOFF_UNMET_EPISODE_SEARCH } else { MISSING_EPISODE_SEARCH }
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let user = ctx.trigger == Trigger::Manual;
        let titles = series_ids(&body);
        pipeline(&self.core)?
            .search_wanted_in(
                ctx,
                MEDIA_TYPE,
                self.cutoff,
                user,
                (!titles.is_empty()).then_some(titles.as_slice()),
            )
            .await
            .map(Some)
            .map_err(|e| e.to_string())
    }
}

struct DownloadedEpisodesScan(Core);

#[async_trait::async_trait]
impl CommandHandler for DownloadedEpisodesScan {
    fn name(&self) -> &'static str {
        DOWNLOADED_EPISODES_SCAN
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        match body.get("path").and_then(Value::as_str) {
            Some(path) if Path::new(path).is_absolute() => Ok(()),
            _ => Err("DownloadedEpisodesScan needs the whole path of a folder or file".into()),
        }
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let path = body.get("path").and_then(Value::as_str).ok_or("DownloadedEpisodesScan needs path")?;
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

/// Upstream's `UpdateSceneMapping`: the scene names and numbering of every series again.
struct UpdateSceneMapping(Core);

#[async_trait::async_trait]
impl CommandHandler for UpdateSceneMapping {
    fn name(&self) -> &'static str {
        UPDATE_SCENE_MAPPING
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = series_ids(&body);
        if wanted.is_empty() {
            return crate::scene::update_all(ctx, &self.0).await.map(Some).map_err(|e| e.to_string());
        }
        let mut tally = Tally::default();
        for id in &wanted {
            if ctx.is_cancelled() {
                break;
            }
            match crate::scene::update_title(&self.0, *id).await {
                Ok(_) => tally.done += 1,
                Err(error) => tally.failed(&self.0, *id, error).await,
            }
        }
        let message = format!("Updated the scene mappings of {} series", tally.count(wanted.len()));
        tally.report(message, "Not updated")
    }
}
