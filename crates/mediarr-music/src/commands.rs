//! The music commands, by upstream Lidarr's names and bodies, so scripts and tools that
//! queue them keep working.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity, Trigger};
use mediarr_core::{Core, Error};
use mediarr_import::transfer::ImportMode;
use mediarr_import::{Pipeline, Work};
use mediarr_releases::decision::DecisionSource;
use mediarr_releases::search::{ReleaseSearch, SearchRequest};
use serde_json::Value;

use crate::MEDIA_TYPE;
use crate::data;
use crate::service::ArtistService;

pub const REFRESH_ARTIST: &str = "RefreshArtist";
pub const BULK_REFRESH_ARTIST: &str = "BulkRefreshArtist";
pub const REFRESH_ALBUM: &str = "RefreshAlbum";
pub const RESCAN_FOLDERS: &str = "RescanFolders";
pub const RENAME_ARTIST: &str = "RenameArtist";
pub const RENAME_ARTIST_FOLDER: &str = "RenameArtistFolder";
pub const MOVE_ARTIST: &str = "MoveArtist";
pub const BULK_MOVE_ARTIST: &str = "BulkMoveArtist";
pub const ARTIST_SEARCH: &str = "ArtistSearch";
pub const ALBUM_SEARCH: &str = "AlbumSearch";
pub const MISSING_ALBUM_SEARCH: &str = "MissingAlbumSearch";
pub const CUTOFF_UNMET_ALBUM_SEARCH: &str = "CutoffUnmetAlbumSearch";
pub const DOWNLOADED_ALBUMS_SCAN: &str = "DownloadedAlbumsScan";
pub const RETAG_ARTIST: &str = "RetagArtist";
pub const RETAG_FILES: &str = "RetagFiles";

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

fn artist_ids(body: &Value) -> Vec<i64> {
    ids(body, "artistIds", "artistId")
}

/// The ids under `key` in the entries of a list, as the command that moves many artists has them.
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

/// What became of the things a command was asked to do one after another. One that fails does
/// not keep the others from being done.
#[derive(Default)]
struct Tally {
    done: usize,
    failed: usize,
    /// Why the first of those that failed did.
    error: Option<String>,
}

impl Tally {
    fn count<T, E: std::fmt::Display>(&mut self, what: &str, id: i64, outcome: std::result::Result<T, E>) {
        match outcome {
            Ok(_) => self.done += 1,
            Err(error) => {
                tracing::warn!(id, %error, "{what} failed");
                self.failed += 1;
                self.error.get_or_insert(error.to_string());
            }
        }
    }

    /// The command's answer; `done` is such as `Refreshed`, `things` such as `artists`. The one
    /// thing that was asked for fails the command with its reason.
    fn outcome(self, done: &str, things: &str) -> Outcome {
        match self.error {
            Some(error) if self.done == 0 && self.failed == 1 => Err(error),
            _ if self.failed > 0 => {
                Ok(Some(format!("{done} {} {things}, {} failed", self.done, self.failed)))
            }
            _ => Ok(Some(format!("{done} {} {things}", self.done))),
        }
    }

    /// The answer of a command that works on the files of the `asked` artists, `files` of which
    /// it got done; `done` is such as `Renamed`.
    fn of_files(self, done: &str, files: usize, asked: usize) -> Outcome {
        match self.failed {
            0 => Ok(Some(format!("{done} {files} files"))),
            _ if asked == 1 => Err(self.error.unwrap_or_default()),
            failed => Ok(Some(format!("{done} {files} files, {failed} artists failed"))),
        }
    }

    /// The answer of a command that searched for `things`, with the releases it `grabbed`.
    fn of_searches(self, things: &str, grabbed: usize) -> Outcome {
        match (self.failed, self.error) {
            (1, Some(error)) if self.done == 0 && grabbed == 0 => Err(error),
            (0, _) => Ok(Some(format!("Searched for {} {things}, grabbed {grabbed}", self.done))),
            (failed, _) => {
                Ok(Some(format!("Searched for {} {things}, grabbed {grabbed}, {failed} failed", self.done)))
            }
        }
    }
}

/// Says how far a command is, every `step` things of more than that.
async fn report(ctx: &CommandContext, doing: &str, done: usize, of: usize, step: usize) {
    if of > step && done.is_multiple_of(step) {
        ctx.progress(format!("{doing} ({done} of {of} done)")).await;
    }
}

fn source(ctx: &CommandContext) -> DecisionSource {
    if ctx.trigger == Trigger::Manual { DecisionSource::UserInvokedSearch } else { DecisionSource::Search }
}

/// Every command of the module.
pub fn all(core: &Core, artists: &Arc<ArtistService>) -> Vec<Arc<dyn CommandHandler>> {
    vec![
        Arc::new(RefreshArtist { artists: artists.clone(), name: REFRESH_ARTIST }),
        Arc::new(RefreshArtist { artists: artists.clone(), name: BULK_REFRESH_ARTIST }),
        Arc::new(RefreshAlbum(artists.clone())),
        Arc::new(RescanFolders(core.clone())),
        Arc::new(RenameArtist(core.clone())),
        Arc::new(RenameArtistFolder(core.clone())),
        Arc::new(MoveArtist(core.clone())),
        Arc::new(BulkMoveArtist(core.clone())),
        Arc::new(ArtistSearch(core.clone())),
        Arc::new(AlbumSearch(core.clone())),
        Arc::new(WantedSearch { core: core.clone(), cutoff: false }),
        Arc::new(WantedSearch { core: core.clone(), cutoff: true }),
        Arc::new(DownloadedAlbumsScan(core.clone())),
        Arc::new(RetagArtist(core.clone())),
        Arc::new(RetagFiles(core.clone())),
    ]
}

/// Upstream's `RefreshArtist` and `BulkRefreshArtist`: the artists given, or every artist
/// that is due.
struct RefreshArtist {
    artists: Arc<ArtistService>,
    name: &'static str,
}

#[async_trait::async_trait]
impl CommandHandler for RefreshArtist {
    fn name(&self) -> &'static str {
        self.name
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        artist_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = artist_ids(&body);
        let new = body.get("isNewArtist").and_then(Value::as_bool).unwrap_or(false);
        if ctx.trigger == Trigger::Manual {
            self.artists.end_covers_rest();
        }
        if wanted.is_empty() {
            let force = new || ctx.trigger == Trigger::Manual;
            return self.artists.refresh_due(force, ctx).await.map(Some).map_err(|e| e.to_string());
        }
        let force_albums = new || ctx.trigger == Trigger::Manual;
        let mut tally = Tally::default();
        let stop = || ctx.is_cancelled();
        for (index, &id) in wanted.iter().enumerate() {
            if stop() {
                break;
            }
            report(ctx, "Refreshing artists", index, wanted.len(), 10).await;
            let refreshed = self.artists.refresh_until(id, ctx.trigger, force_albums, &stop).await;
            tally.count("refreshing an artist", id, refreshed);
        }
        tally.outcome("Refreshed", "artists")
    }
}

/// Upstream's `RefreshAlbum`: one album with its releases and tracks.
struct RefreshAlbum(Arc<ArtistService>);

#[async_trait::async_trait]
impl CommandHandler for RefreshAlbum {
    fn name(&self) -> &'static str {
        REFRESH_ALBUM
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if ids(body, "albumIds", "albumId").is_empty() {
            return Err("RefreshAlbum needs albumId".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let mut tally = Tally::default();
        if ctx.trigger == Trigger::Manual {
            self.0.end_covers_rest();
        }
        let wanted = ids(&body, "albumIds", "albumId");
        for (index, &id) in wanted.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            report(ctx, "Refreshing albums", index, wanted.len(), 10).await;
            let refreshed = async {
                let (detail, album) = self.0.album_detail(id).await?;
                self.0.refresh_album(detail.title.id, album.id, false).await
            };
            tally.count("refreshing an album", id, refreshed.await);
        }
        tally.outcome("Refreshed", "albums")
    }
}

/// Upstream's `RescanFolders`: the folders of the artists given, or of every artist (and,
/// with `folders`, of the artists under those root folders).
struct RescanFolders(Core);

#[async_trait::async_trait]
impl CommandHandler for RescanFolders {
    fn name(&self) -> &'static str {
        RESCAN_FOLDERS
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        artist_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        let mut wanted = artist_ids(&body);
        if wanted.is_empty() {
            let folders: Vec<String> = body
                .get("folders")
                .and_then(Value::as_array)
                .map(|a| a.iter().filter_map(Value::as_str).map(str::to_string).collect())
                .unwrap_or_default();
            for title in self.0.library().all_titles(MEDIA_TYPE).await.map_err(|e| e.to_string())? {
                let inside = folders.is_empty()
                    || title
                        .versions
                        .iter()
                        .any(|v| folders.iter().any(|f| Path::new(&v.path).starts_with(f)));
                if inside {
                    wanted.push(title.id);
                }
            }
        }
        let mut tally = Tally::default();
        for (index, &id) in wanted.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            report(ctx, "Scanning artists", index, wanted.len(), 50).await;
            tally.count("scanning an artist", id, pipeline.rescan_title(id).await);
        }
        tally.outcome("Scanned", "artists")
    }
}

/// Upstream's `RenameArtist`: the artists' files get the names the naming settings give.
struct RenameArtist(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameArtist {
    fn name(&self) -> &'static str {
        RENAME_ARTIST
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        artist_ids(body)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let pipeline = pipeline(&self.0)?;
        let wanted = artist_ids(&body);
        let mut renamed = 0;
        let mut tally = Tally::default();
        for &id in &wanted {
            if ctx.is_cancelled() {
                break;
            }
            let outcome = pipeline.rename_files(id, &[]).await;
            renamed += *outcome.as_ref().unwrap_or(&0);
            tally.count("renaming the files of an artist", id, outcome);
        }
        tally.of_files("Renamed", renamed, wanted.len())
    }
}

/// The artists' folders get the name the naming settings give.
struct RenameArtistFolder(Core);

#[async_trait::async_trait]
impl CommandHandler for RenameArtistFolder {
    fn name(&self) -> &'static str {
        RENAME_ARTIST_FOLDER
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        artist_ids(body)
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = artist_ids(&body);
        let moved = pipeline(&self.0)?.rename_folders(&wanted).await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Moved {moved} folders")))
    }
}

struct MoveArtist(Core);

#[async_trait::async_trait]
impl CommandHandler for MoveArtist {
    fn name(&self) -> &'static str {
        MOVE_ARTIST
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        artist_ids(body)
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if body.get("artistId").and_then(Value::as_i64).is_none()
            || body.get("destinationPath").and_then(Value::as_str).is_none()
        {
            return Err("MoveArtist needs artistId and destinationPath".into());
        }
        Ok(())
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let artist = body.get("artistId").and_then(Value::as_i64).ok_or("MoveArtist needs artistId")?;
        let destination =
            body.get("destinationPath").and_then(Value::as_str).ok_or("MoveArtist needs destinationPath")?;
        let detail = self.0.library().get_title(artist).await.map_err(|e| e.to_string())?;
        let version = body
            .get("versionId")
            .and_then(Value::as_i64)
            .or_else(|| detail.title.versions.first().map(|v| v.id))
            .ok_or("the artist has no version")?;
        pipeline(&self.0)?
            .move_version(artist, version, destination, true)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some(format!("Moved {} to {destination}", detail.title.name)))
    }
}

struct BulkMoveArtist(Core);

#[async_trait::async_trait]
impl CommandHandler for BulkMoveArtist {
    fn name(&self) -> &'static str {
        BULK_MOVE_ARTIST
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        ids_of_each(body, "artist", "artistId")
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let root = body
            .get("destinationRootFolder")
            .and_then(Value::as_str)
            .ok_or("BulkMoveArtist needs destinationRootFolder")?;
        let move_files = body.get("moveFiles").and_then(Value::as_bool).unwrap_or(true);
        let pipeline = pipeline(&self.0)?;
        let folders = self.0.root_folders().list(Some(MEDIA_TYPE)).await.map_err(|e| e.to_string())?;
        let root_id = folders.iter().find(|f| Path::new(&f.path) == Path::new(root)).map(|f| f.id);
        let artists = body.get("artist").and_then(Value::as_array).cloned().unwrap_or_default();
        let mut moved = HashSet::new();
        let mut left = Vec::new();
        for (index, entry) in artists.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            let Some(id) = entry.get("artistId").and_then(Value::as_i64) else { continue };
            // A `versionId` moves that version alone.
            let only = entry.get("versionId").and_then(Value::as_i64);
            let detail = match self.0.library().get_title(id).await {
                Ok(detail) => detail,
                // Removed from the library since the move was asked for.
                Err(Error::NotFound(_)) => continue,
                Err(error) => return Err(error.to_string()),
            };
            let name = &detail.title.name;
            ctx.progress(format!("Moving {name} ({} of {})", index + 1, artists.len())).await;
            for version in detail.title.versions.iter().filter(|v| only.is_none_or(|id| id == v.id)) {
                let moving = async {
                    let library = self.0.library();
                    let target = match root_id {
                        // Kept for no longer than it takes to ask: the move keeps it for itself.
                        Some(_) if move_files => {
                            library.hold_folder_apart(version.id, root_id, None).await?.path().to_string()
                        }
                        // The files are where the person says, so no other folder will do.
                        Some(_) => library.hold_folder(version.id, root_id, None).await?.path().to_string(),
                        // A folder inside a root folder.
                        None => {
                            let name = Path::new(&version.path).file_name().unwrap_or_default();
                            Path::new(root).join(name).display().to_string()
                        }
                    };
                    pipeline.move_version(id, version.id, &target, move_files).await
                };
                match pipeline.for_title(id, Work::Moving, moving).await {
                    Ok(_) => {
                        moved.insert(id);
                    }
                    // The trouble of this one alone, such as a folder another artist uses.
                    Err(error @ (Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_))) => {
                        tracing::warn!(artist = %name, %error, "an artist could not be moved");
                        left.push(format!("{name}: {error}"));
                    }
                    // A disk that is full or gone would stop each of the others half way too.
                    Err(error) => {
                        return Err(format!(
                            "{name} could not be moved, and nothing after it was tried: {error}. Moved before it: {}",
                            moved.len()
                        ));
                    }
                }
            }
        }
        if left.is_empty() {
            Ok(Some(format!("Moved {} artists", moved.len())))
        } else {
            Err(format!("Moved {} artists. Not moved: {}", moved.len(), left.join("; ")))
        }
    }
}

/// Upstream's `ArtistSearch`: every monitored album of an artist that is out, all in one
/// discography search when that is how the releases come.
struct ArtistSearch(Core);

#[async_trait::async_trait]
impl CommandHandler for ArtistSearch {
    fn name(&self) -> &'static str {
        ARTIST_SEARCH
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if artist_ids(body).is_empty() {
            return Err("ArtistSearch needs artistId".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let search = search(&self.0)?;
        let mut grabbed = 0;
        let mut tally = Tally::default();
        let wanted = artist_ids(&body);
        for (index, &id) in wanted.iter().enumerate() {
            if ctx.is_cancelled() {
                break;
            }
            report(ctx, "Searching for artists", index, wanted.len(), 10).await;
            let searched = self.search_for(ctx, &search, id, &mut grabbed).await;
            tally.count("searching for an artist", id, searched);
        }
        tally.of_searches("artists", grabbed)
    }
}

impl ArtistSearch {
    /// Searches for one artist in each of its versions and adds what was found to `grabbed`. The
    /// first error comes once all of them were searched for.
    async fn search_for(
        &self,
        ctx: &CommandContext,
        search: &ReleaseSearch,
        id: i64,
        grabbed: &mut usize,
    ) -> mediarr_core::Result<()> {
        let detail = self.0.library().get_title(id).await?;
        let now = chrono::Utc::now();
        let mut failed = None;
        for version in detail.title.versions.iter().filter(|v| v.monitored || ctx.trigger == Trigger::Manual)
        {
            let albums: Vec<i64> = data::albums(&detail)
                .iter()
                .filter(|a| a.monitored_in.contains(&version.id))
                .filter(|a| data::release_date(a).is_some_and(|d| d <= now))
                .map(|a| a.id)
                .collect();
            if albums.is_empty() {
                continue;
            }
            let request = SearchRequest {
                title_id: id,
                version_id: Some(version.id),
                item_ids: albums,
                protocol: None,
            };
            match search.automatic(&request, source(ctx)).await {
                Ok(result) => *grabbed += result.grabbed.len(),
                Err(error) => failed = failed.or(Some(error)),
            }
        }
        failed.map_or(Ok(()), Err)
    }
}

/// Upstream's `AlbumSearch`: each album on its own, for the monitored versions of its artist that
/// monitor it. When none does, a person who asks gets it for the default version.
struct AlbumSearch(Core);

#[async_trait::async_trait]
impl CommandHandler for AlbumSearch {
    fn name(&self) -> &'static str {
        ALBUM_SEARCH
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if ids(body, "albumIds", "albumId").is_empty() {
            return Err("AlbumSearch needs albumIds".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = ids(&body, "albumIds", "albumId");
        let search = search(&self.0)?;
        let found = self.0.library().titles_of_items(&wanted).await.map_err(|e| e.to_string())?;
        let mut by_title: BTreeMap<i64, Vec<i64>> = BTreeMap::new();
        let mut tally = Tally::default();
        for &id in &wanted {
            match found.iter().find(|(item, ..)| *item == id) {
                Some((_, title_id, kind)) if kind == "album" => {
                    by_title.entry(*title_id).or_default().push(id);
                }
                Some(_) => return Err(format!("item {id} is not an album")),
                // Removed from the library since the search was asked for.
                None => {
                    tally.count::<(), _>("searching for an album", id, Err(format!("there is no album {id}")))
                }
            }
        }
        let mut grabbed = 0;
        let mut searched = 0;
        'titles: for (title_id, items) in by_title {
            let detail = match self.0.library().get_title(title_id).await {
                Ok(detail) => detail,
                Err(error) => {
                    for item in items {
                        tally.count::<(), _>("searching for an album", item, Err(&error));
                    }
                    continue;
                }
            };
            let versions = &detail.title.versions;
            let default = versions.iter().min_by_key(|v| v.position).map(|v| v.id);
            for item in items {
                if ctx.is_cancelled() {
                    break 'titles;
                }
                report(ctx, "Searching for albums", searched, wanted.len(), 10).await;
                searched += 1;
                let monitored_in = detail.items.iter().find(|i| i.id == item).map(|i| &i.monitored_in);
                let wanted = versions
                    .iter()
                    .any(|v| v.monitored && monitored_in.is_some_and(|versions| versions.contains(&v.id)));
                // With no version named, the search is for all that monitor the album, and asks
                // the indexers once.
                let request = SearchRequest {
                    title_id,
                    version_id: if wanted { None } else { default },
                    item_ids: vec![item],
                    protocol: None,
                };
                let found = search.automatic(&request, source(ctx)).await;
                grabbed += found.as_ref().map_or(0, |result| result.grabbed.len());
                tally.count("searching for an album", item, found);
            }
        }
        tally.of_searches("albums", grabbed)
    }
}

/// Upstream's `MissingAlbumSearch` and `CutoffUnmetAlbumSearch`.
struct WantedSearch {
    core: Core,
    cutoff: bool,
}

#[async_trait::async_trait]
impl CommandHandler for WantedSearch {
    fn name(&self) -> &'static str {
        if self.cutoff { CUTOFF_UNMET_ALBUM_SEARCH } else { MISSING_ALBUM_SEARCH }
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let user = ctx.trigger == Trigger::Manual;
        let titles = artist_ids(&body);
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

/// Upstream's `DownloadedAlbumsScan`: imports a folder or file of finished downloads.
struct DownloadedAlbumsScan(Core);

#[async_trait::async_trait]
impl CommandHandler for DownloadedAlbumsScan {
    fn name(&self) -> &'static str {
        DOWNLOADED_ALBUMS_SCAN
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        match body.get("path").and_then(Value::as_str) {
            Some(path) if Path::new(path).is_absolute() => Ok(()),
            _ => Err("DownloadedAlbumsScan needs the whole path of a folder or file".into()),
        }
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Outcome {
        let path = body.get("path").and_then(Value::as_str).ok_or("DownloadedAlbumsScan needs path")?;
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

/// Upstream's `RetagArtist`: the tags of every file of the artists written again.
struct RetagArtist(Core);

#[async_trait::async_trait]
impl CommandHandler for RetagArtist {
    fn name(&self) -> &'static str {
        RETAG_ARTIST
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        artist_ids(body)
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if artist_ids(body).is_empty() {
            return Err("RetagArtist needs artistIds".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let wanted = artist_ids(&body);
        let mut written = 0;
        let mut tally = Tally::default();
        let stop = || ctx.is_cancelled();
        for (index, &id) in wanted.iter().enumerate() {
            if stop() {
                break;
            }
            report(ctx, "Writing the tags of artists", index, wanted.len(), 10).await;
            let outcome = crate::retag::retag_until(&self.0, id, None, &stop).await;
            written += *outcome.as_ref().unwrap_or(&0);
            tally.count("retagging an artist", id, outcome);
        }
        tally.of_files("Wrote the tags of", written, wanted.len())
    }
}

/// Upstream's `RetagFiles`: the tags of some files of an artist written again.
struct RetagFiles(Core);

#[async_trait::async_trait]
impl CommandHandler for RetagFiles {
    fn name(&self) -> &'static str {
        RETAG_FILES
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn titles(&self, body: &Value) -> Vec<i64> {
        artist_ids(body)
    }

    fn validate(&self, body: &Value) -> std::result::Result<(), String> {
        if body.get("artistId").and_then(Value::as_i64).is_none() || ids(body, "files", "fileId").is_empty() {
            return Err("RetagFiles needs artistId and files".into());
        }
        Ok(())
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Outcome {
        let artist = body.get("artistId").and_then(Value::as_i64).ok_or("RetagFiles needs artistId")?;
        let files = ids(&body, "files", "fileId");
        let written = crate::retag::retag_until(&self.0, artist, Some(&files), &|| ctx.is_cancelled())
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some(format!("Wrote the tags of {written} files")))
    }
}
