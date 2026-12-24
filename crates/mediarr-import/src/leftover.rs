//! What is left in a folder after others of its files were imported: the opening without credits
//! of a batch, the making-of beside a film. It was turned down then, because the episodes or the
//! film came with it. Once they are in the library it is alone in the folder, passes for what the
//! folder is named after, and would take the place of the very files that came in.

use std::cmp::Ordering;
use std::path::Path;

use chrono::{DateTime, Utc};
use mediarr_core::Result;
use mediarr_core::files::MediaFile;
use mediarr_core::history::{HistoryEventType, HistoryRecord};
use mediarr_core::media::library::{TitleDetail, Version};
use mediarr_releases::ReleaseKind;
use mediarr_releases::profiles::QualityProfile;

use crate::local::{LocalFile, Rejection};
use crate::pipeline::{Pipeline, download_folder};
use crate::specs::stored_quality;

/// Where a file lies below the nearest folder of this name, by its path, which can also be one of
/// Windows.
fn place_below<'a>(path: &'a str, folder: &str) -> Option<&'a str> {
    let separators = ['/', '\\'];
    let mut end = path.rfind(separators)?;
    loop {
        let start = path[..end].rfind(separators).map_or(0, |at| at + 1);
        if &path[start..end] == folder {
            return Some(&path[end + 1..]);
        }
        end = start.checked_sub(1)?;
    }
}

/// Whether a file came in a folder that can have held others which are in the library now.
fn came_in_folder(local: &LocalFile) -> bool {
    !local.existing_file && local.file_info.kind != ReleaseKind::Music && local.folder_name.is_some()
}

/// The imports of other files from the folder a file came in. When its download was grabbed, only
/// those of this download count: single files of many can lie in one folder. The folder goes by
/// its name: it can have been moved since, or be reached by another path.
fn imported_from_its_folder<'a>(local: &LocalFile, history: &'a [HistoryRecord]) -> Vec<&'a HistoryRecord> {
    if !came_in_folder(local) {
        return Vec::new();
    }
    let folder = download_folder(&local.path, local.folder_name.as_deref());
    let Some(folder) = folder.file_name().map(|name| name.to_string_lossy()) else { return Vec::new() };
    let path = local.path.to_string_lossy();
    let place = place_below(&path, &folder);
    let download_id = local.grab.as_ref().and_then(|grab| grab.download_id.as_deref());
    let grabbed = history
        .iter()
        .filter(|h| h.event_type == HistoryEventType::Grabbed)
        .filter(|h| download_id.is_some() && h.download_id.as_deref() == download_id)
        .map(|h| h.date)
        .max();
    let is_of_download = |h: &HistoryRecord| {
        grabbed.is_none_or(|date| {
            h.date >= date && (h.download_id.is_none() || h.download_id.as_deref() == download_id)
        })
    };
    let is_other = |dropped: &String| place_below(dropped, &folder).is_some_and(|other| Some(other) != place);
    history
        .iter()
        .filter(|h| h.event_type == HistoryEventType::DownloadFolderImported)
        .filter(|h| is_of_download(h))
        .filter(|h| h.data.get("droppedPath").is_some_and(is_other))
        .collect()
}

impl Pipeline {
    /// Whether a file was in its folder already at the last of these imports from there. One that
    /// was made later is of a new download: a release can be fetched again into a folder of the
    /// same name. Not every disk knows when a file was made; there it counts as left over, because
    /// that costs no file.
    async fn was_there(&self, local: &LocalFile, imports: &[&HistoryRecord]) -> bool {
        let Some(last) = imports.iter().map(|h| h.date).max() else { return false };
        let made = self.core().fs().metadata(&local.path).await.ok().and_then(|meta| meta.created().ok());
        made.is_none_or(|made| DateTime::<Utc>::from(made) <= last)
    }

    /// Notes that other videos came with a file also when they are gone from its folder because
    /// they were imported.
    pub(crate) async fn recall_other_videos(
        &self,
        detail: &TitleDetail,
        local: &mut LocalFile,
    ) -> Result<()> {
        if local.other_videos || !came_in_folder(local) {
            return Ok(());
        }
        let history = self.core().history().of_title(detail.title.id, None).await?;
        let imports = imported_from_its_folder(local, &history);
        // A folder that gave several files for different episodes is that of a batch, whenever
        // this one got into it.
        let is_batch = imports.windows(2).any(|two| two[0].item_ids != two[1].item_ids);
        if is_batch || self.was_there(local, &imports).await {
            local.other_videos = true;
            // The names of the folder and of the release were taken for its own.
            local.aggregate(local.file_info.kind);
        }
        Ok(())
    }

    /// Why a file does not take the place of `existing` when it is left over from the import of
    /// what it would hold: that was the film or the episode, whatever this one is called. A copy
    /// that is better than what the library has may.
    pub(crate) async fn refusal_of_leftover(
        &self,
        local: &LocalFile,
        version: &Version,
        items: &[i64],
        existing: &[&MediaFile],
        history: &[HistoryRecord],
        profile: Option<&QualityProfile>,
    ) -> Option<Rejection> {
        let kind = local.file_info.kind;
        // One that is recorded in the library is what it is recorded as.
        if existing.is_empty() || existing.iter().any(|file| Path::new(&file.path) == local.path) {
            return None;
        }
        let mut imports = imported_from_its_folder(local, history);
        imports.retain(|h| {
            h.version_id.is_none_or(|id| id == version.id)
                && (kind == ReleaseKind::Movie || h.item_ids.iter().any(|item| items.contains(item)))
        });
        if !self.was_there(local, &imports).await {
            return None;
        }
        let is_better = |file: &&MediaFile| {
            let current = stored_quality(kind, file);
            let run_time = file.media_info.as_ref().and_then(|info| info.run_time);
            local.may_be_copy(run_time)
                && profile.is_some_and(|profile| {
                    match profile.compare_qualities(local.quality.quality.id, current.quality.id, false) {
                        Ordering::Greater => true,
                        Ordering::Equal => {
                            local.quality.revision.compare(&current.revision) == Ordering::Greater
                                || local.custom_format_score > profile.format_score(&file.custom_formats)
                        }
                        Ordering::Less => false,
                    }
                })
        };
        if existing.iter().all(is_better) {
            return None;
        }
        let what = if kind == ReleaseKind::Movie { "film" } else { "episode" };
        Some(Rejection::permanent(
            "alreadyImported",
            format!("Another file of this folder was imported as the {what} already"),
        ))
    }
}
