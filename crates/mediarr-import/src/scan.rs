//! Reading what is on disk into the record of the library (upstream's `DiskScanService`,
//! `MediaFileTableCleanupService` and `UpdateMediaInfoService`).

use std::cmp::Ordering;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::hash::{Hash as _, Hasher as _};
use std::path::{Path, PathBuf};
use std::time::Duration;

use mediarr_core::announce::{Body, DeleteReason};
use mediarr_core::entity::root_folder;
use mediarr_core::files::{MediaFile, MediaFiles, NewMediaFile, relative_to};
use mediarr_core::history::{HistoryEventType, NewHistory};
use mediarr_core::media::library::{Item, TitleDetail, Version, VersionChange};
use mediarr_core::media_info::SCHEMA_REVISION;
use mediarr_core::{Error, Result};
use mediarr_db::sea_orm::{EntityTrait, QuerySelect};
use mediarr_fs::Fs;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::FileFormats;
use mediarr_releases::quality::StoredQuality;
use serde::Serialize;
use utoipa::ToSchema;

use crate::announce::{file_info, item_infos, title_info};
use crate::film::plain;
use crate::group::{GroupContext, Identified, disc_folder, groups, source_folder_name};
use crate::local::LocalFile;
use crate::organize::with_formats_now;
use crate::pipeline::{Pipeline, can_hold_media, is_skipped_file, pick_version, record_of};
use crate::turns::Work;

/// What a scan of a version's folder found.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ScanResult)]
pub struct ScanResult {
    pub title_id: i64,
    pub version_id: i64,
    /// Files added to the record.
    pub added: Vec<String>,
    /// Files of the record no longer on disk.
    pub missing: Vec<String>,
    /// Files analysed again.
    pub updated: Vec<String>,
    /// Files that were not added, with why.
    pub skipped: Vec<String>,
    /// The folder does not exist.
    pub folder_missing: bool,
}

/// How old an unfinished file is before it counts as left behind. No copy takes that long.
const UNFINISHED_FOR: Duration = Duration::from_secs(24 * 60 * 60);

/// Which folders below a title's folder are looked into for its media.
fn holds_media(kind: ReleaseKind) -> fn(&str) -> bool {
    match kind {
        ReleaseKind::Music => |name| !name.starts_with('.') && can_hold_media(ReleaseKind::Music, name),
        ReleaseKind::Movie | ReleaseKind::Episode => {
            |name| !name.starts_with('.') && can_hold_media(ReleaseKind::Movie, name)
        }
    }
}

/// Whether a scan passes over a file below a title's folder, whatever is in it: by the name of
/// a folder it lies in, or by its own.
fn is_passed_over(kind: ReleaseKind, relative: &str) -> bool {
    let enter = holds_media(kind);
    let mut parts: Vec<&str> = relative.split('/').collect();
    let name = parts.pop().unwrap_or_default();
    name.starts_with('.') || is_skipped_file(kind, name) || parts.iter().any(|folder| !enter(folder))
}

/// Whether a recorded file was in the library from the start, and not imported from elsewhere. One
/// that was renamed there still knows its first name, and the folder of its title can have been
/// moved since, so every root folder counts.
fn was_found_here(version: &Version, roots: &[String], file: &MediaFile) -> bool {
    let first = file.original_path.as_deref().filter(|path| !path.trim().is_empty());
    let mut folders = roots.iter().chain([&version.path]).filter(|folder| !folder.is_empty());
    first.is_none_or(|path| folders.any(|folder| Path::new(path).starts_with(folder)))
}

/// Where a file would lie if the discs of an album did not have folders of their own, so that
/// the folders that can hold the discs of one album are looked at together. Those are more than
/// an import takes for one album: here each folder is matched by itself first.
fn beside_other_discs(file: &Path) -> PathBuf {
    let together = || {
        let folder = file.parent()?;
        let (album, _) = disc_folder(&folder.file_name()?.to_string_lossy())?;
        Some(folder.parent()?.join(album).join(file.file_name()?))
    };
    together().unwrap_or_else(|| file.to_path_buf())
}

/// The item at the top above an item, such as the album of a track.
fn whole_above(items: &HashMap<i64, &Item>, item: i64) -> Option<i64> {
    let mut top = items.get(&item)?;
    // A row that is its own parent would lead round and round.
    for _ in 0..8 {
        match top.parent_id.and_then(|id| items.get(&id)) {
            Some(above) => top = above,
            None => break,
        }
    }
    Some(top.id)
}

/// What the files of a folder are of, such as an album, when they are near to one thing only: the
/// item at the top above those they hold.
fn whole_of(items: &HashMap<i64, &Item>, found: &[Identified]) -> Option<i64> {
    let mut whole = None;
    for id in found.iter().filter(|f| f.rejections.is_empty()).flat_map(|f| f.items.iter().flatten()) {
        let top = whole_above(items, *id)?;
        if whole.is_some_and(|other| other != top) {
            return None;
        }
        whole = Some(top);
    }
    whole
}

/// What files on disk were found to hold, each with what was read of it unless it cannot be read.
type Found = HashMap<PathBuf, (Option<LocalFile>, Identified)>;

/// Applied together with the first program that keeps a record of files.
const FILES_SINCE: &str = "core_0010_library_files";

/// Applied together with the first program that matches the files of each album folder by
/// themselves and records one file for a track. What a scan recorded before that can be of the
/// wrong album: the songs of a live album were taken for those of the studio album.
const MATCHED_BY_FOLDER_SINCE: &str = "core_0014_command_name_index";

/// Stands for a version whose records were checked before an import in the set of what was looked
/// at.
fn checked_mark(version: &Version) -> u64 {
    let mut state = std::hash::DefaultHasher::new();
    ("records", version.id, &version.path).hash(&mut state);
    state.finish()
}

/// Stands for a file whose quality was read from inside it in the same set.
fn quality_mark(file: &MediaFile) -> u64 {
    let mut state = std::hash::DefaultHasher::new();
    ("quality", file.id, &file.path, file.size).hash(&mut state);
    state.finish()
}

fn has_no_quality(kind: ReleaseKind, file: &MediaFile) -> bool {
    let stored = serde_json::from_value::<StoredQuality>(file.quality.clone());
    !stored.is_ok_and(|stored| stored.resolve(kind).quality.id != 0)
}

/// The recorded files of one group (an album) that a scan made the records of, and its files
/// without one.
#[derive(Default, Hash)]
struct Group<'a> {
    recorded: Vec<Recorded<'a>>,
    unknown: Vec<PathBuf>,
    /// A file of it came by an import, which knew the release.
    has_imported: bool,
}

struct Recorded<'a>(&'a MediaFile);

impl std::hash::Hash for Recorded<'_> {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        (self.0.id, &self.0.path, &self.0.item_ids).hash(state);
    }
}

/// How well the folders a file lies in are named for the item it is said to hold, by the names
/// of what the item is part of, such as the album of a track: 2 for that name, with a year at
/// most, 1 for a folder that has the name among others, else 0. A live album whose songs were
/// taken for those of a studio album is told from it by this.
fn named_for(
    detail: &TitleDetail,
    version: &Version,
    items: &HashMap<i64, &Item>,
    item: i64,
    file: &Path,
) -> u8 {
    let mut names = Vec::new();
    let mut next = items.get(&item).and_then(|item| item.parent_id);
    while let Some(parent) = next.and_then(|id| items.get(&id)) {
        names.push(plain(&parent.name));
        // A row that is its own parent would lead round and round.
        next = parent.parent_id.filter(|_| names.len() < 8);
    }
    names.retain(|name| !name.is_empty());
    let title = plain(&detail.title.name);
    let Some(folders) = file.parent().and_then(|folder| folder.strip_prefix(&version.path).ok()) else {
        return 0;
    };
    let mut best = 0;
    for folder in folders.iter().map(|folder| plain(&folder.to_string_lossy())) {
        // `The Artist - The Album`, but an album can also be called what its artist is called.
        for folder in [folder.replacen(&title, "", 1), folder] {
            for name in &names {
                if let Some((before, after)) = folder.split_once(name.as_str()) {
                    let is_year = |rest: &str| rest.chars().all(|c| c.is_ascii_digit());
                    best = best.max(if is_year(before) && is_year(after) { 2 } else { 1 });
                }
            }
        }
    }
    best
}

/// Whether nothing is at a path any more. Not when that cannot be said: the path cannot be read,
/// or it or a folder it lies in is a link that leads nowhere, because the disk the link leads to
/// may only be away.
pub(crate) async fn is_gone(fs: &Fs, path: &Path) -> bool {
    for place in path.ancestors() {
        match fs.symlink_metadata(place).await {
            Ok(_) => return place != path && fs.metadata(place).await.is_ok(),
            Err(error) if error.io_kind() == Some(std::io::ErrorKind::NotFound) => {}
            Err(_) => return false,
        }
    }
    true
}

impl Pipeline {
    /// Scans the folder of every version of a title.
    pub async fn rescan_title(&self, title_id: i64) -> Result<Vec<ScanResult>> {
        let out = self
            .for_title(title_id, Work::Scanning, async {
                let detail = self.core().library().get_title(title_id).await?;
                let mut out = Vec::new();
                for version in &detail.title.versions {
                    out.push(self.scan_version(&detail, version, false).await?);
                }
                Ok(out)
            })
            .await?;
        if let Err(error) = self.core().apply_auto_tags(&[title_id]).await {
            tracing::debug!(%error, "auto tags could not be applied after a scan");
        }
        Ok(out)
    }

    /// Scans the folder of one version: records media files that are not recorded yet,
    /// forgets those no longer there and analyses again those analysed by an older analysis.
    /// The title is read again first: files are only ever forgotten because of what is in the
    /// folder the version has now.
    pub async fn rescan_version(&self, detail: &TitleDetail, version: &Version) -> Result<ScanResult> {
        self.for_title(detail.title.id, Work::Scanning, async {
            let detail = self.core().library().get_title(detail.title.id).await?;
            let version = pick_version(&detail, Some(version.id))?;
            self.scan_version(&detail, &version, false).await
        })
        .await
    }

    pub(crate) async fn is_folder_there(&self, version: &Version) -> bool {
        !version.path.is_empty() && self.core().fs().exists(Path::new(&version.path)).await
    }

    /// Scans the folder of one version. The caller has the turn of the title and has read
    /// `detail` in it. `before_import` says that files can be deleted next because of what is
    /// recorded.
    pub(crate) async fn scan_version(
        &self,
        detail: &TitleDetail,
        version: &Version,
        before_import: bool,
    ) -> Result<ScanResult> {
        let kind = self.handler(&detail.title.media_type)?.kind();
        let mut result =
            ScanResult { title_id: detail.title.id, version_id: version.id, ..Default::default() };
        let folder = Path::new(&version.path);
        let is_there = self.is_folder_there(version).await;
        if is_there && let Some(why) = self.recover_from_script(version).await? {
            tracing::info!(title = %detail.title.name, why, "the folder of a title was not scanned");
            result.skipped.push(why);
            return Ok(result);
        }
        let recorded = self.core().files().of_version(version.id).await?;
        if !is_there {
            result.folder_missing = true;
            self.scan_missing_folder(detail, version, recorded, &mut result).await?;
            return Ok(result);
        }
        self.recover_set_aside(&recorded).await;
        let mut found = self.files_in(kind, folder).await?;
        let others = self.folders_of_others(version, &found).await?;
        let kept = self.check_recorded(detail, version, recorded, &found, &others, &mut result).await?;
        found.retain(|path| !path.parent().is_some_and(|folder| others.contains(folder)));
        let (mut kept, identified) =
            self.look_again(detail, version, kept, &found, before_import, &mut result).await?;
        if before_import {
            self.looked_at.lock().unwrap_or_else(|e| e.into_inner()).insert(checked_mark(version));
        }
        self.read_qualities(detail, version, &mut kept, &mut result).await?;
        self.analyze_again(&kept, &mut result).await?;
        self.record_unknown(detail, version, &kept, &found, identified, &mut result).await?;
        let now_recorded = self.core().files().of_version(version.id).await?;
        crate::extras::discover_extras(self, version, &now_recorded, &found, &others).await;
        for reason in &result.skipped {
            tracing::debug!(title = %detail.title.name, reason, "a file is not recorded");
        }
        if !result.added.is_empty() || !result.missing.is_empty() {
            tracing::info!(
                title = %detail.title.name,
                added = result.added.len(),
                missing = result.missing.len(),
                "scanned the folder of a title"
            );
        }
        Ok(result)
    }

    /// What a scan does when the folder of a version is not there: it forgets the recorded
    /// files and makes the folder anew when the settings say so, but only when the disk is
    /// there to say that they are gone.
    async fn scan_missing_folder(
        &self,
        detail: &TitleDetail,
        version: &Version,
        recorded: Vec<MediaFile>,
        result: &mut ScanResult,
    ) -> Result<()> {
        let settings = self.settings();
        let nothing_to_do = recorded.is_empty() && !settings.create_empty_folders;
        // A version without a root folder may name a folder of another machine.
        if version.path.is_empty() || version.root_folder_id.is_none() || nothing_to_do {
            return Ok(());
        }
        let folder = Path::new(&version.path);
        let why = match self.core().root_folders().refusal(version.root_folder_id, &version.path).await? {
            Some(why) => Some(why),
            None if is_gone(self.core().fs(), folder).await => None,
            None => Some(format!("{} cannot be read or is a link that leads nowhere", version.path)),
        };
        if let Some(why) = why {
            tracing::warn!(title = %detail.title.name, why, "the folder of a title was not scanned");
            result.skipped.push(why);
            return Ok(());
        }
        if settings.create_empty_folders
            && let root = self.root_of(version).await?
            && let Err(error) =
                crate::transfer::ensure_folder(self.core().fs(), &settings, &root, folder).await
        {
            tracing::warn!(folder = %folder.display(), %error, "an empty folder could not be created");
        }
        for file in &recorded {
            self.forget_missing(detail, version, file).await?;
            result.missing.push(file.relative_path.clone());
        }
        Ok(())
    }

    /// Every file below a version's folder, without the folders that hold no media of the title
    /// and without hidden files. Unfinished files that were left behind are removed.
    async fn files_in(&self, kind: ReleaseKind, folder: &Path) -> Result<Vec<PathBuf>> {
        let fs = self.core().fs();
        let mut out = Vec::new();
        for path in fs.files_below(folder, holds_media(kind)).await?.files {
            if mediarr_fs::is_temporary(&path) {
                match fs.remove_leftover(&path, UNFINISHED_FOR).await {
                    Ok(true) => tracing::info!(file = %path.display(), "removed an unfinished file"),
                    Ok(false) => {}
                    Err(error) => tracing::debug!(%error, "an unfinished file could not be removed"),
                }
            } else if !path.file_name().is_some_and(|name| name.to_string_lossy().starts_with('.')) {
                out.push(path);
            }
        }
        Ok(out)
    }

    /// Forgets the recorded files that are no longer on disk, and says which are left. A file
    /// that is there but is an extra by its name, a second file of a film, or in one of the
    /// folders `others`, which are another title's or version's, only loses its record when a scan
    /// made it: the title goes on without it.
    async fn check_recorded(
        &self,
        detail: &TitleDetail,
        version: &Version,
        recorded: Vec<MediaFile>,
        found: &[PathBuf],
        others: &HashSet<PathBuf>,
        result: &mut ScanResult,
    ) -> Result<Vec<MediaFile>> {
        let kind = self.handler(&detail.title.media_type)?.kind();
        let fs = self.core().fs();
        let listed: HashSet<&Path> = found.iter().map(PathBuf::as_path).collect();
        let known: HashSet<&Path> = recorded.iter().map(|file| Path::new(&file.path)).collect();
        let roots = self.root_paths().await?;
        let mut kept = Vec::new();
        for file in &recorded {
            let path = Path::new(&file.path);
            if !listed.contains(path) {
                if is_gone(fs, path).await {
                    self.forget_missing(detail, version, file).await?;
                    result.missing.push(file.relative_path.clone());
                    continue;
                }
                if let Some(now) = self.other_spelling(path, found, &known).await
                    && let Some(relative_path) = relative_to(&version.path, now)
                {
                    let renamed = NewMediaFile { relative_path, ..MediaFiles::as_new(file) };
                    kept.push(self.core().files().update(file.id, renamed).await?);
                    result.updated.push(file.relative_path.clone());
                    continue;
                }
            }
            if file.original_path.is_none()
                && is_passed_over(kind, &file.relative_path)
                && fs.exists(path).await
            {
                self.drop_record(file, "is an extra by its name", result).await?;
                continue;
            }
            if path.parent().is_some_and(|folder| others.contains(folder))
                && was_found_here(version, &roots, file)
            {
                self.drop_record(file, "lies in the folder of another title or version", result).await?;
                continue;
            }
            kept.push(file.clone());
        }
        // The next better release replaces every recorded file of a film.
        if kind == ReleaseKind::Movie && kept.len() > 1 {
            let imported: Vec<_> = kept.iter().filter(|f| !was_found_here(version, &roots, f)).collect();
            let of = if imported.is_empty() { kept.iter().collect() } else { imported };
            let film = self.film_of_recorded(detail, version, &of).await?;
            let (film, others): (Vec<_>, Vec<_>) = kept.into_iter().partition(|f| Some(f.id) == film);
            for file in &others {
                self.drop_record(file, "is not the film, which has one file", result).await?;
            }
            kept = film;
        }
        Ok(kept)
    }

    /// For a media type that tells its files apart in groups: takes back what scans recorded
    /// wrongly, and says what the files that are not recorded hold where that was found out by
    /// the way.
    ///
    /// Records of an older program (see [`MATCHED_BY_FOLDER_SINCE`]) are checked: of several files
    /// recorded for one item one stays, because whatever replaces the file of an item deletes
    /// all of them, and files whose folder is not named for what they are said to be of are
    /// matched again. The files of an album are also matched again, all together, when they are
    /// said to be of several releases of it and when more of them came: which release it is
    /// shows only in the whole. For files loose in the folder of the version, whose name says
    /// nothing of an album, the album in their tags counts. It counts for all of them
    /// `before_import`: a live album's folder can have the name of the studio album too, or have
    /// been renamed to it. A look at every file of the library is too much for each scan.
    async fn look_again(
        &self,
        detail: &TitleDetail,
        version: &Version,
        mut kept: Vec<MediaFile>,
        found: &[PathBuf],
        before_import: bool,
        result: &mut ScanResult,
    ) -> Result<(Vec<MediaFile>, Found)> {
        let Some(handler) = self.group_handler(&detail.title.media_type) else {
            return Ok((kept, Found::new()));
        };
        let kind = self.handler(&detail.title.media_type)?.kind();
        let roots = self.root_paths().await?;
        let by_id: HashMap<i64, &Item> = detail.items.iter().map(|item| (item.id, item)).collect();
        let named = |file: &MediaFile| {
            file.item_ids
                .iter()
                .map(|item| named_for(detail, version, &by_id, *item, Path::new(&file.path)))
                .max()
        };
        let made_here = |file: &MediaFile| was_found_here(version, &roots, file);
        let old = self.old_records(version, &kept).await?;
        let is_old = |file: &MediaFile| old.contains(&file.id);
        let mut strange: HashSet<i64> =
            kept.iter().filter(|file| is_old(file) && named(file) == Some(0)).map(|file| file.id).collect();

        let mut best: HashMap<i64, i64> = HashMap::new();
        let worth: HashMap<i64, _> =
            kept.iter().map(|f| (f.id, (named(f), !made_here(f), f.size, std::cmp::Reverse(f.id)))).collect();
        for file in &kept {
            for item in &file.item_ids {
                let holder = best.entry(*item).or_insert(file.id);
                if worth[&file.id] > worth[holder] {
                    *holder = file.id;
                }
            }
        }
        let (stay, doubles): (Vec<_>, Vec<_>) = kept
            .into_iter()
            .partition(|f| !is_old(f) || f.item_ids.iter().all(|item| best.get(item) == Some(&f.id)));
        kept = stay;
        for file in &doubles {
            self.drop_record(file, "another file is recorded for the same item", result).await?;
        }

        let recorded: HashMap<&Path, &MediaFile> = kept.iter().map(|f| (Path::new(&f.path), f)).collect();
        let entries = found
            .iter()
            .filter(|path| crate::local::is_media(kind, path))
            .map(|path| (detail.title.id, Some(version.id), beside_other_discs(path), path))
            .collect();
        let mut again: Vec<Group<'_>> = Vec::new();
        let is_loose = |file: &MediaFile| {
            beside_other_discs(Path::new(&file.path)).parent() == Some(Path::new(&version.path))
        };
        let whole = |items: &[i64]| items.first().and_then(|item| whole_above(&by_id, *item));
        let names_another = async |file: &MediaFile| {
            let Some(album) = whole(&file.item_ids) else { return false };
            let of_album = |item: &&Item| item.id == album || item.parent_id == Some(album);
            let album: Vec<&Item> = detail.items.iter().filter(of_album).collect();
            crate::group::names_another(self.core(), Path::new(&file.path), &album).await
        };
        for ((_, _, folder), paths) in groups(entries) {
            let mut group = Group::default();
            for path in paths {
                match recorded.get(path.as_path()) {
                    Some(file) if made_here(file) => group.recorded.push(Recorded(file)),
                    Some(_) => group.has_imported = true,
                    None => group.unknown.push(path.clone()),
                }
            }
            if folder == Path::new(&version.path) {
                group.recorded.retain(|file| is_old(file.0));
                let mut state = std::hash::DefaultHasher::new();
                ("loose", version.id, &group.recorded).hash(&mut state);
                if !self.looked_at.lock().unwrap_or_else(|e| e.into_inner()).insert(state.finish()) {
                    continue;
                }
                let mut others = Group::default();
                for file in group.recorded {
                    if names_another(file.0).await {
                        others.recorded.push(file);
                    }
                }
                if !others.recorded.is_empty() {
                    again.push(others);
                }
                continue;
            }
            if group.recorded.is_empty() || group.has_imported {
                continue;
            }
            let mut releases: HashMap<Option<i64>, HashSet<i64>> = HashMap::new();
            for item in group.recorded.iter().flat_map(|file| &file.0.item_ids) {
                if let Some(release) = by_id.get(item).and_then(|track| track.parent_id) {
                    releases.entry(whole_above(&by_id, release)).or_default().insert(release);
                }
            }
            if before_import {
                for Recorded(file) in &group.recorded {
                    if is_old(file) && !strange.contains(&file.id) && names_another(file).await {
                        strange.insert(file.id);
                    }
                }
            }
            if group.recorded.iter().any(|file| strange.contains(&file.0.id))
                || releases.values().any(|of_album| of_album.len() > 1)
                || !group.unknown.is_empty()
            {
                again.push(group);
            }
        }

        let mut out = Found::new();
        let mut changed: HashMap<i64, Option<MediaFile>> = HashMap::new();
        for group in again {
            let mut state = std::hash::DefaultHasher::new();
            (version.id, before_import, &group).hash(&mut state);
            if !self.looked_at.lock().unwrap_or_else(|e| e.into_inner()).insert(state.finish()) {
                continue;
            }
            let paths: Vec<PathBuf> = group
                .recorded
                .iter()
                .map(|file| PathBuf::from(&file.0.path))
                .chain(group.unknown.iter().cloned())
                .collect();
            let mut matched = self.identify_existing(detail, version, &paths).await;
            let in_group: HashSet<i64> = group.recorded.iter().map(|file| file.0.id).collect();
            let mut accepted = Vec::new();
            for Recorded(file) in group.recorded {
                // One that cannot be read has nothing to say.
                let Some((Some(_), now)) = matched.remove(Path::new(&file.path)) else { continue };
                let items = match now.items {
                    Ok(items) if now.rejections.is_empty() && !items.is_empty() => items,
                    Ok(items) if is_loose(file) && whole(&items) == whole(&file.item_ids) => continue,
                    _ if !strange.contains(&file.id) => continue,
                    _ => {
                        self.drop_record(file, "it is of nothing the library has", result).await?;
                        changed.insert(file.id, None);
                        continue;
                    }
                };
                let is_same_album = whole(&items) == whole(&file.item_ids);
                if items == file.item_ids || !(is_same_album || is_old(file)) {
                    continue;
                }
                let is_held = |other: &&MediaFile| {
                    !in_group.contains(&other.id) && other.item_ids.iter().any(|item| items.contains(item))
                };
                if kept.iter().any(|other| is_held(&other)) {
                    self.drop_record(file, "another file is recorded for what it holds", result).await?;
                    changed.insert(file.id, None);
                    continue;
                }
                let new = NewMediaFile { item_ids: items.clone(), ..MediaFiles::as_new(file) };
                let file = self.core().files().update(file.id, new).await?;
                tracing::info!(file = %file.path, "a file is recorded for another item than before");
                result.updated.push(file.relative_path.clone());
                handler.imported(&file, false).await;
                changed.insert(file.id, Some(file));
                accepted.extend(items);
            }
            if !accepted.is_empty() {
                handler.accepted(detail, version, &accepted).await;
            }
            out.extend(matched);
        }
        let kept =
            kept.into_iter().filter_map(|file| changed.remove(&file.id).unwrap_or(Some(file))).collect();
        Ok((kept, out))
    }

    /// Those of the files that a scan of an older program recorded (see
    /// [`MATCHED_BY_FOLDER_SINCE`]).
    async fn old_records(&self, version: &Version, files: &[MediaFile]) -> Result<HashSet<i64>> {
        // Files brought over from another program are dated before there was a record here.
        let db = self.core().db();
        let dates = db.migrated_at(FILES_SINCE).await?.zip(db.migrated_at(MATCHED_BY_FOLDER_SINCE).await?);
        let Some((first, since)) = dates else { return Ok(HashSet::new()) };
        let is_old = |file: &MediaFile| (first..since).contains(&file.added_at);
        if !files.iter().any(is_old) {
            return Ok(HashSet::new());
        }
        let roots = self.root_paths().await?;
        let old = files.iter().filter(|file| is_old(file) && was_found_here(version, &roots, file));
        Ok(old.map(|file| file.id).collect())
    }

    /// Whether a scan has to put the records of a version right before an import deletes files
    /// because of them, or because it takes any copy for a better one than a file of no known
    /// quality. While the program runs it is needed once.
    pub(crate) async fn has_records_to_check(&self, detail: &TitleDetail, version: &Version) -> Result<bool> {
        if self.group_handler(&detail.title.media_type).is_none() {
            return Ok(false);
        }
        let files = self.core().files().of_version(version.id).await?;
        let kind = self.handler(&detail.title.media_type)?.kind();
        let (is_checked, is_unread) = {
            let looked_at = self.looked_at.lock().unwrap_or_else(|e| e.into_inner());
            let is_unread =
                |file: &MediaFile| has_no_quality(kind, file) && !looked_at.contains(&quality_mark(file));
            (looked_at.contains(&checked_mark(version)), files.iter().any(is_unread))
        };
        Ok(is_unread || (!is_checked && !self.old_records(version, &files).await?.is_empty()))
    }

    /// Reads the quality of files that are recorded without one, where it can be read from inside
    /// the file. An older program did not know that of every file, such as an MP3 of a variable
    /// bitrate, and any other copy is taken for a better one than a file of no known quality.
    async fn read_qualities(
        &self,
        detail: &TitleDetail,
        version: &Version,
        kept: &mut [MediaFile],
        result: &mut ScanResult,
    ) -> Result<()> {
        if self.group_handler(&detail.title.media_type).is_none() {
            return Ok(());
        }
        let kind = self.handler(&detail.title.media_type)?.kind();
        let mut unknown = Vec::new();
        for file in kept.iter() {
            if has_no_quality(kind, file)
                && self.looked_at.lock().unwrap_or_else(|e| e.into_inner()).insert(quality_mark(file))
            {
                unknown.push(PathBuf::from(&file.path));
            }
        }
        if unknown.is_empty() {
            return Ok(());
        }
        let mut matched = self.identify_existing(detail, version, &unknown).await;
        for file in kept {
            let Some((Some(local), found)) = matched.remove(Path::new(&file.path)) else { continue };
            let read = [Some(local.quality), found.quality].into_iter().flatten().find(|q| q.quality.id != 0);
            let Some(quality) = read else { continue };
            let new = NewMediaFile {
                quality: serde_json::to_value(quality.stored()).unwrap_or_default(),
                quality_name: quality.quality.name.to_string(),
                ..MediaFiles::as_new(file)
            };
            *file = self.core().files().update(file.id, new).await?;
            tracing::info!(file = %file.path, quality = %file.quality_name, "the quality of a file is known now");
            result.updated.push(file.relative_path.clone());
        }
        Ok(())
    }

    /// The root folders of the library, of every media type.
    async fn root_paths(&self) -> Result<Vec<String>> {
        let paths = root_folder::Entity::find().select_only().column(root_folder::Column::Path);
        Ok(paths.into_tuple().all(self.core().db().conn()).await?)
    }

    /// The file on disk that a recorded path leads to under another name: one with other upper
    /// and lower case, or one reached through another link.
    async fn other_spelling<'a>(
        &self,
        path: &Path,
        found: &'a [PathBuf],
        known: &HashSet<&Path>,
    ) -> Option<&'a Path> {
        let lower = |path: &Path| path.file_name().map(|name| name.to_string_lossy().to_lowercase());
        let name = lower(path)?;
        for candidate in found {
            if !known.contains(candidate.as_path())
                && lower(candidate).as_ref() == Some(&name)
                && self.core().fs().is_one_place(path, candidate).await
            {
                return Some(candidate);
            }
        }
        None
    }

    /// Takes a file that stays on disk out of the record.
    async fn drop_record(&self, file: &MediaFile, why: &str, result: &mut ScanResult) -> Result<()> {
        self.core().files().remove(file.id).await?;
        tracing::info!(file = %file.path, why, "a file is no longer recorded, and stays on disk");
        result.skipped.push(format!("{}: {why}", file.path));
        Ok(())
    }

    /// Analyses recorded files that an older analysis, or none, looked at, or that changed.
    async fn analyze_again(&self, recorded: &[MediaFile], result: &mut ScanResult) -> Result<()> {
        let settings = self.settings();
        for file in recorded {
            let path = Path::new(&file.path);
            // One that cannot be read at the moment has nothing to say.
            let Ok(meta) = self.core().fs().metadata(path).await else { continue };
            let size = i64::try_from(meta.len()).unwrap_or(0);
            let stale = file.media_info.as_ref().is_none_or(|m| m.schema_revision < SCHEMA_REVISION);
            if (stale && settings.enable_media_info) || size != file.size {
                let info = self.analyze(path).await;
                if info.is_some() || size != file.size {
                    let mut new = MediaFiles::as_new(file);
                    new.size = size;
                    if info.is_some() {
                        new.media_info = info;
                    }
                    self.core().files().update(file.id, new).await?;
                    result.updated.push(file.relative_path.clone());
                }
            }
        }
        Ok(())
    }

    /// Records the media files that are on disk and not in the record. An item has one file, so
    /// those that would be a second one are left out: whatever replaces the file of an item
    /// deletes all that are recorded for it.
    async fn record_unknown(
        &self,
        detail: &TitleDetail,
        version: &Version,
        recorded: &[MediaFile],
        found: &[PathBuf],
        mut identified: Found,
        result: &mut ScanResult,
    ) -> Result<()> {
        let kind = self.handler(&detail.title.media_type)?.kind();
        let known: HashSet<&Path> = recorded.iter().map(|file| Path::new(&file.path)).collect();
        let mut unknown = Vec::new();
        for path in found.iter().filter(|p| crate::local::is_media(kind, p) && !known.contains(p.as_path())) {
            let name = path.file_name().map(|name| name.to_string_lossy().into_owned()).unwrap_or_default();
            if is_skipped_file(kind, &name) {
                result.skipped.push(format!("{}: it is an extra by its name", path.display()));
            } else {
                unknown.push(path.clone());
            }
        }
        if kind == ReleaseKind::Movie {
            self.leave_the_film(detail, version, recorded, &mut unknown, result).await?;
        }
        let new: Vec<PathBuf> =
            unknown.iter().filter(|path| !identified.contains_key(*path)).cloned().collect();
        identified.extend(self.identify_existing(detail, version, &new).await);
        let mut files = Vec::new();
        for path in unknown {
            match self.look_at(detail, version, &path, identified.remove(&path)).await {
                Ok(file) => files.push(file),
                Err(error) => result.skipped.push(format!("{}: {error}", path.display())),
            }
        }
        self.leave_second_names(&mut files, result).await;
        self.sort_by_worth(detail, version, &mut files).await;
        let mut holding = recorded.to_vec();
        let group = self.group_handler(&detail.title.media_type);
        let mut accepted = Vec::new();
        for (local, mut items) in files {
            let path = local.path.display().to_string();
            let holders: Vec<&MediaFile> =
                holding.iter().filter(|file| file.item_ids.iter().any(|item| items.contains(item))).collect();
            let free = |item: &i64| !holders.iter().any(|file| file.item_ids.contains(item));
            if !items.is_empty() && !items.iter().any(free) {
                result.skipped.push(format!("{path}: another file is recorded for the same item"));
                continue;
            }
            // Of several episodes in one file, some can have a file already. It gives way to a
            // better one that holds no less, else this one stands for the others only.
            let mut outdone: Vec<MediaFile> = Vec::new();
            if !holders.is_empty() {
                if self.outdoes(detail, version, &local, &items, &holders).await {
                    outdone = holders.into_iter().cloned().collect();
                } else {
                    let free: Vec<i64> = items.iter().copied().filter(free).collect();
                    items = free;
                }
            }
            match self.record_existing(version, local, items).await {
                Ok(Some(file)) => {
                    for old in &outdone {
                        self.drop_record(old, "another file holds the same and more, and is better", result)
                            .await?;
                    }
                    holding.retain(|old| !outdone.iter().any(|gone| gone.id == old.id));
                    holding.push(file.clone());
                    if let Some(group) = &group {
                        group.imported(&file, false).await;
                        accepted.extend(file.item_ids.iter().copied());
                    }
                    result.added.push(file.relative_path);
                }
                Ok(None) => {}
                Err(error) => result.skipped.push(format!("{path}: {error}")),
            }
        }
        if let Some(group) = &group
            && !accepted.is_empty()
        {
            group.accepted(detail, version, &accepted).await;
        }
        Ok(())
    }

    /// Leaves only the file of a film, and none when one is recorded already.
    async fn leave_the_film(
        &self,
        detail: &TitleDetail,
        version: &Version,
        recorded: &[MediaFile],
        unknown: &mut Vec<PathBuf>,
        result: &mut ScanResult,
    ) -> Result<()> {
        if recorded.is_empty() && unknown.len() < 2 {
            return Ok(());
        }
        let film =
            if recorded.is_empty() { self.film_of_found(detail, version, unknown).await? } else { None };
        for path in unknown.iter().filter(|path| Some(*path) != film.as_ref()) {
            result.skipped.push(format!("{}: it is not the film, which has one file", path.display()));
        }
        *unknown = film.into_iter().collect();
        Ok(())
    }

    /// Whether a file that is not recorded yet is of a better quality than each of the recorded
    /// files `others` and holds all that they hold.
    async fn outdoes(
        &self,
        detail: &TitleDetail,
        version: &Version,
        local: &LocalFile,
        items: &[i64],
        others: &[&MediaFile],
    ) -> bool {
        let kind = local.file_info.kind;
        let Some(profile) = self.profile_of(&detail.title.media_type, version).await else { return false };
        others.iter().all(|file| {
            let stored = serde_json::from_value::<StoredQuality>(file.quality.clone());
            file.item_ids.iter().all(|item| items.contains(item))
                && stored.is_ok_and(|stored| {
                    profile.compare(&local.quality, &stored.resolve(kind), false) == Ordering::Greater
                })
        })
    }

    /// Takes out links to files that are there as well and hold the same. Were the link the one
    /// that is recorded, its name would say the quality, and an upgrade would delete the link and
    /// leave the file.
    async fn leave_second_names(&self, files: &mut Vec<(LocalFile, Vec<i64>)>, result: &mut ScanResult) {
        let fs = self.core().fs();
        let mut links = HashSet::new();
        if files.len() > 1 {
            for (local, _) in files.iter() {
                if fs.symlink_metadata(&local.path).await.is_ok_and(|meta| meta.file_type().is_symlink()) {
                    links.insert(local.path.clone());
                }
            }
        }
        let mut second = HashSet::new();
        for (link, items) in files.iter().filter(|(local, _)| links.contains(&local.path)) {
            let real = fs.real_path(&link.path).await;
            for (file, held) in files.iter().filter(|(local, _)| !links.contains(&local.path)) {
                if held == items
                    && file.path.file_name() == real.file_name()
                    && fs.is_one_place(&file.path, &link.path).await
                {
                    second.insert(link.path.clone());
                }
            }
        }
        for link in &second {
            result.skipped.push(format!("{}: it is a link to a file that is there as well", link.display()));
        }
        files.retain(|(local, _)| !second.contains(&local.path));
    }

    /// Sorts files so that of several for the same item the first is the one to record: the one
    /// in a folder named for it, then the one of the better quality, then the larger one.
    async fn sort_by_worth(
        &self,
        detail: &TitleDetail,
        version: &Version,
        files: &mut [(LocalFile, Vec<i64>)],
    ) {
        if files.len() < 2 {
            return;
        }
        let profile = self.profile_of(&detail.title.media_type, version).await;
        let by_id: HashMap<i64, &Item> = detail.items.iter().map(|item| (item.id, item)).collect();
        let named: HashMap<PathBuf, u8> = files
            .iter()
            .map(|(local, items)| {
                let named =
                    items.first().map_or(0, |item| named_for(detail, version, &by_id, *item, &local.path));
                (local.path.clone(), named)
            })
            .collect();
        files.sort_by(|(a, _), (b, _)| {
            named[&b.path]
                .cmp(&named[&a.path])
                .then_with(|| {
                    profile.as_ref().map_or(Ordering::Equal, |p| p.compare(&b.quality, &a.quality, false))
                })
                .then_with(|| b.size.cmp(&a.size))
        });
    }

    /// What the files of a version's folder that are not recorded hold, for a media type that
    /// tells its files apart in groups: the files of each folder, together, and those of all
    /// discs of an album. With each file goes what was read of it, unless it cannot be read.
    ///
    /// Folders named for discs can also hold an album each, as in a box of several. Matched
    /// together, a track of one would stand in for a missing track of another, and be deleted
    /// when that one is imported. So each is matched by itself first, and only those that turn
    /// out to be of the same album are then matched as one.
    async fn identify_existing(&self, detail: &TitleDetail, version: &Version, paths: &[PathBuf]) -> Found {
        let mut out = HashMap::new();
        let Some(group) = self.group_handler(&detail.title.media_type) else { return out };
        let Ok(handler) = self.handler(&detail.title.media_type) else { return out };
        let entries = paths
            .iter()
            .map(|path| (detail.title.id, Some(version.id), beside_other_discs(path), path.clone()))
            .collect();
        let items: HashMap<i64, &Item> = detail.items.iter().map(|item| (item.id, item)).collect();
        let context = GroupContext { new_download: false, manual: false };
        for (_, members) in groups(entries) {
            let mut folders: BTreeMap<PathBuf, Vec<LocalFile>> = BTreeMap::new();
            for path in members {
                let folder_name = source_folder_name(handler.kind(), &path, Some(Path::new(&version.path)));
                match self.local_file(handler.kind(), &path, folder_name, None, true).await {
                    Ok(local) => {
                        let folder = path.parent().unwrap_or(&path).to_path_buf();
                        folders.entry(folder).or_default().push(local);
                    }
                    Err(error) => {
                        out.insert(path, (None, Identified::unknown(error.to_string())));
                    }
                }
            }
            let mut albums: BTreeMap<i64, Vec<Vec<LocalFile>>> = BTreeMap::new();
            let are_several = folders.len() > 1;
            for locals in folders.into_values() {
                let found = group.identify(detail, version, &locals, &[], context).await;
                if are_several && let Some(album) = whole_of(&items, &found) {
                    albums.entry(album).or_default().push(locals.clone());
                }
                for (local, identified) in locals.into_iter().zip(found) {
                    out.insert(local.path.clone(), (Some(local), identified));
                }
            }
            for discs in albums.into_values().filter(|discs| discs.len() > 1) {
                let locals = discs.concat();
                let found = group.identify(detail, version, &locals, &[], context).await;
                for (local, identified) in locals.into_iter().zip(found) {
                    out.insert(local.path.clone(), (Some(local), identified));
                }
            }
        }
        out
    }

    /// Reads a media file already in a version's folder, and says which items it holds;
    /// `identified` is what [`Pipeline::identify_existing`] found, for a media type that tells its
    /// files apart in groups. Fails with the reason when it cannot be recorded.
    async fn look_at(
        &self,
        detail: &TitleDetail,
        version: &Version,
        path: &Path,
        identified: Option<(Option<LocalFile>, Identified)>,
    ) -> Result<(LocalFile, Vec<i64>)> {
        let handler = self.handler(&detail.title.media_type)?;
        let (local, identified) = identified.map_or((None, None), |(local, found)| (local, Some(found)));
        let mut local = match local {
            Some(local) => local,
            None => {
                let folder_name = source_folder_name(handler.kind(), path, Some(Path::new(&version.path)));
                self.local_file(handler.kind(), path, folder_name, None, true).await?
            }
        };
        if let Some(found) = &identified {
            if let Some(quality) = found.quality.filter(|_| local.quality.quality.id == 0) {
                local.quality = quality;
            }
            if local.media_info.is_none() {
                local.media_info = found.media_info.clone();
            }
        }
        let items = match identified {
            Some(found) => {
                let items = found.items.map_err(Error::invalid)?;
                // The group is too far from even the nearest thing it could be.
                if let Some(rejection) = found.rejections.into_iter().next() {
                    return Err(Error::invalid(rejection.message));
                }
                items
            }
            None => handler.items_of(detail, &local).map_err(Error::invalid)?,
        };
        self.score(&mut local, detail, version).await;
        // Of the decisions only those about the file itself apply to a file already in place.
        let rejections = self.decide(&local, detail, version, &items, &[], true).await;
        if let Some(rejection) = rejections.iter().find(|r| r.reason == "sample" || r.reason == "noAudio") {
            return Err(Error::invalid(rejection.message.clone()));
        }
        Ok((local, items))
    }

    /// Records a media file already in a version's folder.
    async fn record_existing(
        &self,
        version: &Version,
        local: LocalFile,
        items: Vec<i64>,
    ) -> Result<Option<MediaFile>> {
        let Some(relative) = relative_to(&version.path, &local.path) else { return Ok(None) };
        Ok(Some(self.core().files().add(record_of(&local, version, items, relative)).await?))
    }

    /// Forgets a file that is no longer on disk, and unmonitors what it held when the
    /// settings say so.
    async fn forget_missing(&self, detail: &TitleDetail, version: &Version, file: &MediaFile) -> Result<()> {
        self.core().files().remove(file.id).await?;
        self.note_missing(detail, version, file).await;
        let title = title_info(self.core(), &detail.title, Some(version)).await;
        self.core().events().announce(Body::FileDelete {
            title,
            items: item_infos(&detail.items, &file.item_ids),
            file: file_info(file, &[], None),
            reason: DeleteReason::MissingFromDisk,
        });
        tracing::info!(file = %file.path, "a file of the library is no longer on disk");
        if self.settings().auto_unmonitor_previously_downloaded {
            if !file.item_ids.is_empty() {
                self.core().library().set_items_monitored(version.id, &file.item_ids, false, false).await?;
            } else if self.handler(&detail.title.media_type)?.kind() == ReleaseKind::Movie {
                // A file of a series or an artist without items stands for nothing known, and
                // the whole version is not what went missing.
                self.core()
                    .library()
                    .update_version(
                        version.id,
                        VersionChange { monitored: Some(false), ..Default::default() },
                    )
                    .await?;
            }
        }
        Ok(())
    }

    /// Puts it in the history that a file is no longer on disk. Its record is gone, and nobody
    /// would say so later, but that is no reason to stop the scan.
    async fn note_missing(&self, detail: &TitleDetail, version: &Version, file: &MediaFile) {
        let title = &detail.title;
        let (file, custom_formats) = match FileFormats::load(self.core(), &title.media_type).await {
            Ok(formats) => {
                let profile = self.profile_of(&title.media_type, version).await;
                with_formats_now(file.clone(), title, &formats, profile.as_ref())
            }
            Err(error) => {
                tracing::debug!(%error, "the custom formats of a missing file are not known");
                (file.clone(), Vec::new())
            }
        };
        let row = NewHistory {
            media_type: title.media_type.clone(),
            title_id: Some(title.id),
            version_id: Some(version.id),
            item_ids: file.item_ids,
            event_type: Some(HistoryEventType::FileDeleted),
            source_title: file.relative_path,
            quality: Some(file.quality),
            quality_name: Some(file.quality_name),
            languages: file.languages,
            custom_formats,
            custom_format_score: file.custom_format_score,
            download_id: None,
            data: [("reason".to_string(), format!("{:?}", DeleteReason::MissingFromDisk))].into(),
        };
        if let Err(error) = self.core().history().record(row).await {
            tracing::warn!(%error, "a file that is no longer on disk could not be put in the history");
        }
    }

    /// The version of a title a request names, or its first.
    pub async fn version_of(&self, title_id: i64, version_id: Option<i64>) -> Result<(TitleDetail, Version)> {
        let detail = self.core().library().get_title(title_id).await?;
        let version = pick_version(&detail, version_id)?;
        Ok((detail, version))
    }
}
