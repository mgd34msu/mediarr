//! Renaming and moving the files of the library, and deleting them (upstream's
//! `RenameMovieFileService`, `MoveMovieService`, `MediaFileDeletionService` and
//! `DeleteMediaFileReason`).

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use mediarr_core::announce::{Body, DeleteReason, RenamedFile};
use mediarr_core::files::{MediaFile, MediaFiles, relative_to};
use mediarr_core::folders::{Folders, Relation};
use mediarr_core::history::{HistoryEventType, NewHistory};
use mediarr_core::media::folders::{FolderOfVersion, names_apart};
use mediarr_core::media::library::{Title, TitleDetail, Version, VersionChange};
use mediarr_core::{Error, Result};
use mediarr_fs::Mutation;
use mediarr_releases::custom_formats::FileFormats;
use mediarr_releases::naming::build_folder_name;
use mediarr_releases::profiles::QualityProfile;
use serde::Serialize;
use utoipa::ToSchema;

use crate::announce::{file_info, item_infos, title_info};
use crate::local::LocalFile;
use crate::moving::{self, FolderMove};
use crate::pipeline::{Pipeline, pick_version};
use crate::scan::is_gone;
use crate::transfer;
use crate::turns::Work;

/// How many titles whose folders could not be renamed one error names.
const REFUSED_NAMED: usize = 20;

/// What became of the folders of a title that were to get the names of the naming settings.
#[derive(Debug, Default)]
struct Named {
    moved: usize,
    /// Why others did not, with the name of the title.
    refused: Vec<String>,
}

/// Whether what went wrong concerns one title only. A disk that is full or gone, or safe mode,
/// is in the way of the next one too.
fn concerns_one(error: &Error) -> bool {
    matches!(error, Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_))
}

/// Why a folder cannot be moved or deleted as a whole.
fn what_is_in_the_way(other: &FolderOfVersion) -> String {
    let FolderOfVersion { title, version, path, .. } = other;
    match other.relation {
        Relation::Is => format!("it is the folder of {title} ({version}) as well"),
        _ => format!("it holds {path}, the folder of {title} ({version})"),
    }
}

/// Whether a folder has the name of `wanted` with something added in brackets, as a title gets
/// it when another one has the name itself: `Ghosts (2021)` beside `Ghosts`.
fn is_named_apart(folder: &Path, wanted: &Path) -> bool {
    let name = |path: &Path| path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    let added = name(folder)
        .strip_prefix(&name(wanted))
        .is_some_and(|rest| rest.starts_with(" (") && rest.ends_with(')'));
    added && folder.parent() == wanted.parent()
}

/// A file whose name differs from what the naming settings make of it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = RenamePreview)]
pub struct RenamePreview {
    pub title_id: i64,
    pub version_id: i64,
    pub file_id: i64,
    pub item_ids: Vec<i64>,
    /// Below the version's folder, now.
    pub existing_path: String,
    /// Below the version's folder, once renamed.
    pub new_path: String,
}

/// A recorded file with the custom formats it matches now and their score, and the names of the
/// formats. What is recorded of them is how it was when the file was imported.
pub(crate) fn with_formats_now(
    file: MediaFile,
    title: &Title,
    formats: &FileFormats,
    profile: Option<&QualityProfile>,
) -> (MediaFile, Vec<String>) {
    let matched = formats.of(&file, title);
    let names = matched.iter().map(|format| format.name.clone()).collect();
    let custom_formats: Vec<i64> = matched.iter().map(|format| format.id).collect();
    let custom_format_score = profile.map_or(0, |profile| profile.format_score(&custom_formats));
    (MediaFile { custom_formats, custom_format_score, ..file }, names)
}

impl Pipeline {
    /// What a recorded file is as the pipeline describes files being imported.
    async fn local_of(&self, detail: &TitleDetail, file: &MediaFile) -> Result<LocalFile> {
        let handler = self.handler(&detail.title.media_type)?;
        let kind = handler.kind();
        let mut local = LocalFile::new(kind, PathBuf::from(&file.path), file.size, None, None, true);
        if let Ok(stored) =
            serde_json::from_value::<mediarr_releases::quality::StoredQuality>(file.quality.clone())
        {
            local.quality = stored.resolve(kind);
        }
        local.languages =
            file.languages.iter().filter_map(|l| mediarr_releases::language::Language::by_name(l)).collect();
        local.release_group = file.release_group.clone();
        local.edition = file.edition.clone();
        local.scene_name = file.scene_name.clone();
        local.media_info = file.media_info.clone();
        local.custom_formats = file.custom_formats.clone();
        local.custom_format_score = file.custom_format_score;
        Ok(local)
    }

    /// The files of a title whose names differ from what the naming settings make of them.
    pub async fn rename_preview(&self, title_id: i64, version_id: Option<i64>) -> Result<Vec<RenamePreview>> {
        let detail = self.core().library().get_title(title_id).await?;
        let formats = self.releases().custom_formats(&detail.title.media_type).await?;
        let file_formats = FileFormats::load(self.core(), &detail.title.media_type).await?;
        let mut out = Vec::new();
        for version in detail.title.versions.iter().filter(|v| version_id.is_none_or(|id| id == v.id)) {
            let profile = self.profile_of(&detail.title.media_type, version).await;
            for file in self.core().files().of_version(version.id).await? {
                let (file, _) = with_formats_now(file, &detail.title, &file_formats, profile.as_ref());
                let local = self.local_of(&detail, &file).await?;
                let new = self.file_name_for(&detail, version, &file.item_ids, &local, &formats).await?;
                if new != file.relative_path {
                    out.push(RenamePreview {
                        title_id,
                        version_id: version.id,
                        file_id: file.id,
                        item_ids: file.item_ids.clone(),
                        existing_path: file.relative_path.clone(),
                        new_path: new,
                    });
                }
            }
        }
        Ok(out)
    }

    /// Renames files of a title as the naming settings say; all of them when `file_ids` is
    /// empty. Says how many were renamed.
    pub async fn rename_files(&self, title_id: i64, file_ids: &[i64]) -> Result<usize> {
        self.for_title(title_id, Work::Renaming, self.rename_files_in_turn(title_id, file_ids)).await
    }

    async fn rename_files_in_turn(&self, title_id: i64, file_ids: &[i64]) -> Result<usize> {
        let detail = self.core().library().get_title(title_id).await?;
        let previews = self.rename_preview(title_id, None).await?;
        let formats = FileFormats::load(self.core(), &detail.title.media_type).await?;
        let settings = self.settings();
        let fs = self.core().fs();
        let wanted = |p: &&RenamePreview| file_ids.is_empty() || file_ids.contains(&p.file_id);
        // Before anything is made: a new folder would make a disk that is away seem to be back.
        for version in &detail.title.versions {
            if previews.iter().filter(wanted).any(|p| p.version_id == version.id) {
                self.refuse_when_away(version).await?;
            }
        }
        let mut renamed = Vec::new();
        let mut versions_touched = Vec::new();
        let mut looked_at = HashSet::new();
        for preview in previews.iter().filter(wanted) {
            let Some(version) = detail.title.versions.iter().find(|v| v.id == preview.version_id) else {
                continue;
            };
            let file = self.core().files().get(preview.file_id).await?;
            let profile = self.profile_of(&detail.title.media_type, version).await;
            let (file, names) = with_formats_now(file, &detail.title, &formats, profile.as_ref());
            let target = PathBuf::from(mediarr_core::files::join_path(&version.path, &preview.new_path));
            let from = Path::new(&file.path);
            if fs.symlink_metadata(&target).await.is_ok() && !moving::is_respelling(fs, from, &target).await {
                tracing::warn!(file = %file.path, to = %target.display(), "a file was not renamed: the new name is taken");
                continue;
            }
            if fs.symlink_metadata(from).await.is_err() {
                tracing::warn!(file = %file.path, "a file was not renamed: it is not there");
                continue;
            }
            // Of safe mode the person is told, and what is refused is the file, not its new folder.
            fs.check_entry(Mutation::Rename, &target)?;
            if let Some(parent) = target.parent()
                && let root = self.root_of(version).await?
                && let Err(error) = transfer::ensure_folder(fs, &settings, &root, parent).await
            {
                tracing::warn!(%error, "the folder of a renamed file could not be created");
                continue;
            }
            if let Some(folder) = from.parent()
                && looked_at.insert(folder.to_path_buf())
            {
                crate::extras::record_beside(self, version, folder).await;
            }
            if let Err(error) = moving::rename_file(fs, from, &target).await {
                tracing::warn!(file = %file.path, %error, "a file could not be renamed");
                if error.is_safe_mode() {
                    return Err(error.into());
                }
                continue;
            }
            let mut new = MediaFiles::as_new(&file);
            // The name it was given by others is kept for good: the new one says only what the
            // naming settings put in, and what a file is judged by must not get lost with it.
            if new.original_path.as_ref().is_none_or(|path| path.trim().is_empty()) {
                new.original_path = Some(file.path.clone());
            }
            new.relative_path =
                relative_to(&version.path, &target).unwrap_or_else(|| preview.new_path.clone());
            // The new name is announced only when all that belongs to the file has its new name too:
            // whoever hears of it looks at once for what lies beside the file.
            crate::extras::rename_extras(self, &file, &target, &version.path).await;
            let updated = self.core().files().update(file.id, new).await?;
            // Whatever the settings say of empty folders: a season's old name is not to stay beside
            // its new one. The folder of the title is not touched.
            self.remove_empty_parents(Path::new(&file.path), &version.path).await;
            self.core()
                .history()
                .record(NewHistory {
                    media_type: detail.title.media_type.clone(),
                    title_id: Some(title_id),
                    version_id: Some(version.id),
                    item_ids: file.item_ids.clone(),
                    event_type: Some(HistoryEventType::FileRenamed),
                    source_title: file.relative_path.clone(),
                    quality: Some(file.quality.clone()),
                    quality_name: Some(file.quality_name.clone()),
                    languages: file.languages.clone(),
                    custom_formats: names.clone(),
                    custom_format_score: file.custom_format_score,
                    download_id: None,
                    data: [
                        ("sourcePath".to_string(), file.path.clone()),
                        ("sourceRelativePath".to_string(), file.relative_path.clone()),
                        ("path".to_string(), updated.path.clone()),
                        ("relativePath".to_string(), updated.relative_path.clone()),
                    ]
                    .into_iter()
                    .collect(),
                })
                .await?;
            renamed.push(RenamedFile {
                file: file_info(&updated, &names, None),
                previous_relative_path: file.relative_path.clone(),
                previous_path: file.path.clone(),
            });
            if !versions_touched.contains(&version.id) {
                versions_touched.push(version.id);
            }
        }
        if !renamed.is_empty() {
            let version = detail.title.versions.iter().find(|v| versions_touched.first() == Some(&v.id));
            let title = title_info(self.core(), &detail.title, version).await;
            let count = renamed.len();
            self.core().events().announce(Body::Rename { title, files: renamed });
            tracing::info!(title = %detail.title.name, count, "renamed files");
            return Ok(count);
        }
        Ok(0)
    }

    /// The folder name the naming settings make for a title's version, in its root folder.
    pub async fn folder_for(&self, detail: &TitleDetail, version: &Version) -> Result<Option<PathBuf>> {
        let handler = self.handler(&detail.title.media_type)?;
        let config = self.releases().naming(&detail.title.media_type).await?;
        let name = build_folder_name(handler.kind(), &config, &handler.naming_title(detail))
            .map_err(|e| Error::invalid(format!("the folder name could not be built: {e}")))?;
        let Some(root_id) = version.root_folder_id else { return Ok(None) };
        let root = self.core().root_folders().get_without_unmapped(root_id).await?;
        let mut path = PathBuf::from(&root.path).join(name);
        if detail.title.versions.len() > 1 {
            let own = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let [apart, bracketed] = names_apart(&own, &version.name).map(|name| path.with_file_name(name));
            // A folder that names its version keeps doing so, in either way of writing it.
            if [&apart, &bracketed].into_iter().any(|p| p == Path::new(&version.path)) {
                return Ok(Some(PathBuf::from(&version.path)));
            }
            // In one root folder a later version keeps apart from the first. A root folder of
            // its own needs no such thing: there the folder has the title's name.
            let is_later = detail
                .title
                .versions
                .iter()
                .any(|v| v.position < version.position && v.root_folder_id == version.root_folder_id);
            if is_later {
                path = apart;
            }
        }
        Ok(Some(path))
    }

    /// Renames the folders of titles' versions as the naming settings say (upstream's
    /// `RenameMovieFolder`). Says how many moved. A title whose folder cannot get its name,
    /// because another title has it for one, does not keep those after it from getting theirs;
    /// the error at the end says how many moved and names those that did not.
    pub async fn rename_folders(&self, title_ids: &[i64]) -> Result<usize> {
        let mut moved = 0;
        let mut refused = Vec::new();
        for title_id in title_ids {
            let named = self.for_title(*title_id, Work::Moving, self.follow_naming(*title_id, true)).await;
            match named {
                Ok(named) => {
                    moved += named.moved;
                    refused.extend(named.refused);
                }
                Err(error) if concerns_one(&error) => refused.push(error.to_string()),
                Err(error) => return Err(error),
            }
        }
        if refused.is_empty() {
            return Ok(moved);
        }
        let more = refused.len().saturating_sub(REFUSED_NAMED);
        refused.truncate(REFUSED_NAMED);
        let more = if more > 0 { format!("; and {more} more") } else { String::new() };
        Err(Error::conflict(format!("Moved {moved} folders. Not moved: {}{more}", refused.join("; "))))
    }

    /// After a title was refreshed: renames its folders when the media management settings
    /// rename folders automatically and do not keep titles in the folders they were added
    /// with (`pathsDefaultStatic`). Versions without a folder yet are left alone. Says how
    /// many moved.
    pub async fn follow_folder_names(&self, title_id: i64) -> Result<usize> {
        let settings = self.settings();
        if !settings.auto_rename_folders || settings.paths_default_static {
            return Ok(0);
        }
        let named = self.for_title(title_id, Work::Moving, self.follow_naming(title_id, false)).await?;
        if named.refused.is_empty() {
            return Ok(named.moved);
        }
        Err(Error::conflict(named.refused.join("; ")))
    }

    /// Moves the versions of a title to the folders the naming settings make for them; those
    /// without a folder yet only when `without_folder` is set. The caller has the turn of the
    /// title.
    async fn follow_naming(&self, title_id: i64, without_folder: bool) -> Result<Named> {
        let detail = self.core().library().get_title(title_id).await?;
        let mut named = Named::default();
        for version in detail.title.versions.iter().filter(|v| without_folder || !v.path.is_empty()) {
            let Some(target) = self.folder_for(&detail, version).await? else { continue };
            if target == Path::new(&version.path) {
                continue;
            }
            if is_named_apart(Path::new(&version.path), &target) {
                let others = self.core().library().versions_inside(&target, Some(title_id)).await?;
                if others.iter().any(|other| other.relation == Relation::Is) {
                    continue;
                }
            }
            match self.move_version(title_id, version.id, &target.display().to_string(), true).await {
                Ok(now) if now.path == version.path => {}
                Ok(_) => named.moved += 1,
                Err(error) if concerns_one(&error) => {
                    tracing::warn!(title = %detail.title.name, %error, "the folder of a title could not be renamed");
                    named.refused.push(format!("{}: {error}", detail.title.name));
                }
                Err(error) => return Err(error),
            }
        }
        if named.moved > 0 {
            tracing::info!(title = %detail.title.name, moved = named.moved, "renamed the folders of a title");
        }
        Ok(named)
    }

    /// Moves a version to another folder (upstream's `MoveMovie`): its files go along when
    /// `move_files` is set and the old folder exists; the version's path changes either way.
    ///
    /// Whether the version may have the folder is asked before any file is touched: the folder
    /// of another title is refused. When another version of the same title has it, and the files
    /// go along, the folder gets the name of the version added, `<folder> (<version>)`.
    pub async fn move_version(
        &self,
        title_id: i64,
        version_id: i64,
        destination: &str,
        move_files: bool,
    ) -> Result<Version> {
        self.for_title(
            title_id,
            Work::Moving,
            self.move_version_in_turn(title_id, version_id, destination, move_files),
        )
        .await
    }

    async fn move_version_in_turn(
        &self,
        title_id: i64,
        version_id: i64,
        destination: &str,
        move_files: bool,
    ) -> Result<Version> {
        let library = self.core().library();
        let detail = library.get_title(title_id).await?;
        let version = pick_version(&detail, Some(version_id))?;
        let source = Path::new(&version.path);
        if source == Path::new(destination) {
            return Ok(version);
        }
        // The folder is kept for this version until the library has recorded it. Where the files
        // are is looked up after that: another move of the version may have ended just before.
        let held = if move_files {
            library.hold_folder_apart(version_id, None, Some(destination)).await?
        } else {
            // The files are where the person says, so no other folder will do.
            library.hold_folder(version_id, None, Some(destination)).await?
        };
        let (_, version) = library.version(version_id).await?;
        let source = Path::new(&version.path);
        let target = Path::new(held.path());
        let settings = self.settings();
        let moving = if move_files && source != target && self.has_files_to_move(&version, target).await? {
            let root =
                self.core().root_folders().state_of(Some(held.root_folder_id()), held.path()).await?.path;
            Some(FolderMove::start(self.core().fs(), &settings, source, target, root).await?)
        } else {
            None
        };
        let change = VersionChange {
            folder: Some(held.path().to_string()),
            root_folder_id: Some(held.root_folder_id()),
            ..Default::default()
        };
        match (library.update_version(version_id, change).await, moving) {
            (Ok(updated), Some(moving)) => {
                moving.finish().await;
                transfer::apply_permissions(self.core().fs(), &settings, target, true).await;
                tracing::info!(from = %source.display(), to = %target.display(), "moved the folder of a title");
                Ok(updated)
            }
            (Err(error), Some(moving)) => {
                moving.undo().await;
                Err(error)
            }
            (updated, None) => updated,
        }
    }

    /// Whether the version has a folder whose files can be moved to `target`. Fails when they
    /// cannot be: the disk of either folder seems to be away, another title or version has its
    /// folder in there, or there is another file in the place of one of them.
    async fn has_files_to_move(&self, version: &Version, target: &Path) -> Result<bool> {
        let source = Path::new(&version.path);
        if version.path.is_empty() {
            return Ok(false);
        }
        let fs = self.core().fs();
        // Going by the disk: a link can lead from the one into the other.
        if Folders::new(fs.clone()).relation(target, source).await == Some(Relation::IsInside) {
            return Err(Error::invalid("a folder cannot be moved into itself"));
        }
        let files = self.core().files().of_version(version.id).await?;
        if !fs.exists(source).await {
            if !files.is_empty() {
                self.refuse_when_away(version).await?;
            }
            if !is_gone(fs, source).await {
                return Err(Error::conflict(format!(
                    "{} cannot be moved: it cannot be read or is a link that leads nowhere",
                    version.path
                )));
            }
            return Ok(false);
        }
        if let Some(why) = self.core().root_folders().refusal(None, &target.display().to_string()).await? {
            return Err(Error::conflict(why));
        }
        if let Some(other) = self.others_in(version, None).await?.first() {
            return Err(Error::conflict(format!(
                "{} cannot be moved: {}",
                version.path,
                what_is_in_the_way(other)
            )));
        }
        if !fs.exists(target).await || fs.is_one_place(source, target).await {
            return Ok(true);
        }
        for file in &files {
            let there = target.join(&file.relative_path);
            let (Ok(ours), Ok(theirs)) =
                (fs.metadata(Path::new(&file.path)).await, fs.metadata(&there).await)
            else {
                continue;
            };
            if ours.len() != theirs.len() {
                return Err(Error::conflict(format!(
                    "{} cannot be moved: there is another file at {}",
                    file.path,
                    there.display()
                )));
            }
        }
        Ok(true)
    }

    /// The other versions whose folder is the one of this version or lies inside it. With
    /// `leave_out`, those of that title do not count.
    async fn others_in(&self, version: &Version, leave_out: Option<i64>) -> Result<Vec<FolderOfVersion>> {
        let mut others = self.core().library().versions_inside(Path::new(&version.path), leave_out).await?;
        others.retain(|other| other.version_id != version.id);
        Ok(others)
    }

    /// The root folder that holds a version's folder. Folders are made below it only.
    pub(crate) async fn root_of(&self, version: &Version) -> Result<PathBuf> {
        Ok(self.core().root_folders().state_of(version.root_folder_id, &version.path).await?.path)
    }

    /// Fails when the disk of a version's root folder seems to be away. Asked when something of
    /// the version is not where it should be: it may still be on that disk.
    async fn refuse_when_away(&self, version: &Version) -> Result<()> {
        // A version without a root folder may name a folder of another machine.
        if version.root_folder_id.is_none() {
            return Ok(());
        }
        match self.core().root_folders().refusal(version.root_folder_id, &version.path).await? {
            Some(why) => Err(Error::conflict(why)),
            None => Ok(()),
        }
    }

    /// Removes folders left empty below a version's folder once a file went away.
    async fn remove_empty_parents(&self, file: &Path, version_path: &str) {
        let stop = Path::new(version_path);
        let mut parent = file.parent();
        while let Some(folder) = parent {
            if folder == stop || !folder.starts_with(stop) {
                break;
            }
            match self.core().fs().read_dir(folder).await {
                Ok(entries) if entries.is_empty() => {
                    if self.core().fs().remove_dir(folder).await.is_err() {
                        break;
                    }
                }
                _ => break,
            }
            parent = folder.parent();
        }
    }

    /// Deletes a media file (into the recycle bin when one is set) with its extra files, and
    /// forgets it.
    pub async fn delete_file(&self, file_id: i64, reason: DeleteReason) -> Result<()> {
        let title_id = self.core().files().get(file_id).await?.title_id;
        self.for_title(title_id, Work::Deleting, self.delete_file_in_turn(file_id, reason)).await
    }

    async fn delete_file_in_turn(&self, file_id: i64, reason: DeleteReason) -> Result<()> {
        let file = self.core().files().get(file_id).await?;
        let (title, version) = self.core().library().version(file.version_id).await?;
        let detail = self.core().library().get_title(title.id).await?;
        let subfolder = Path::new(&version.path).file_name().map(|n| n.to_string_lossy().into_owned());
        let path = Path::new(&file.path);
        let fs = self.core().fs();
        if fs.exists(path).await {
            self.core().recycle_bin().delete_file(path, subfolder.as_deref()).await?;
        } else if fs.symlink_metadata(path).await.is_ok_and(|meta| meta.file_type().is_symlink()) {
            // A link that leads nowhere is all there is of the file.
            fs.remove_file(path).await?;
        } else {
            self.refuse_when_away(&version).await?;
        }
        crate::extras::delete_extras_of(self, &file).await;
        self.core().files().remove(file.id).await?;
        let delete_empty_folders = self.settings().delete_empty_folders;
        if delete_empty_folders {
            self.remove_empty_parents(path, &version.path).await;
        }
        if delete_empty_folders
            && !version.path.is_empty()
            && self
                .core()
                .fs()
                .read_dir(Path::new(&version.path))
                .await
                .map(|e| e.is_empty())
                .unwrap_or(false)
            && let Err(error) = self.core().fs().remove_dir(Path::new(&version.path)).await
        {
            tracing::debug!(%error, "an empty title folder could not be removed");
        }
        let (file, names) = match FileFormats::load(self.core(), &title.media_type).await {
            Ok(formats) => {
                let profile = self.profile_of(&title.media_type, &version).await;
                with_formats_now(file, &title, &formats, profile.as_ref())
            }
            Err(error) => {
                tracing::debug!(%error, "the custom formats of a deleted file are not known");
                (file, Vec::new())
            }
        };
        self.core()
            .history()
            .record(NewHistory {
                media_type: title.media_type.clone(),
                title_id: Some(title.id),
                version_id: Some(version.id),
                item_ids: file.item_ids.clone(),
                event_type: Some(HistoryEventType::FileDeleted),
                source_title: file.relative_path.clone(),
                quality: Some(file.quality.clone()),
                quality_name: Some(file.quality_name.clone()),
                languages: file.languages.clone(),
                custom_formats: names.clone(),
                custom_format_score: file.custom_format_score,
                download_id: None,
                data: [("reason".to_string(), format!("{reason:?}"))].into_iter().collect(),
            })
            .await?;
        let info = title_info(self.core(), &title, Some(&version)).await;
        self.core().events().announce(Body::FileDelete {
            title: info,
            items: item_infos(&detail.items, &file.item_ids),
            file: file_info(&file, &names, None),
            reason,
        });
        tracing::info!(file = %file.path, "deleted a file of the library");
        Ok(())
    }

    /// Deletes the folders of every version of a title (into the recycle bin when one is
    /// set). Says how many bytes of media files went with them. Whoever also takes the title
    /// out of the library does both inside one [`Pipeline::for_title`], or a download can be
    /// imported into a new folder in between.
    ///
    /// Nothing is deleted, and the error names the reason, when another title has its folder in
    /// one of them, or when files are recorded in a folder whose disk seems to be away: they
    /// would stay there without anybody knowing.
    pub async fn delete_title_folders(&self, title_id: i64) -> Result<i64> {
        self.for_title(title_id, Work::Deleting, self.delete_title_folders_in_turn(title_id)).await
    }

    async fn delete_title_folders_in_turn(&self, title_id: i64) -> Result<i64> {
        let detail = self.core().library().get_title(title_id).await?;
        for version in &detail.title.versions {
            self.check_folder_may_go(version, Some(title_id)).await?;
        }
        let mut size = 0;
        for version in &detail.title.versions {
            size += self.delete_folder_of(version).await?;
        }
        Ok(size)
    }

    /// Deletes the folder of one version of a title (into the recycle bin when one is set) and
    /// leaves those of the others. Says how many bytes of media files went with it. The version
    /// stays in the library; whoever takes it out does both inside one [`Pipeline::for_title`].
    ///
    /// Nothing is deleted when another version, of this title or of another one, has its folder
    /// there or in it, or when the disk seems to be away, as for
    /// [`Pipeline::delete_title_folders`].
    pub async fn delete_version_folder(&self, version_id: i64) -> Result<i64> {
        let (title, _) = self.core().library().version(version_id).await?;
        self.for_title(title.id, Work::Deleting, async {
            let (_, version) = self.core().library().version(version_id).await?;
            self.check_folder_may_go(&version, None).await?;
            self.delete_folder_of(&version).await
        })
        .await
    }

    /// Fails when the folder of a version cannot be deleted as a whole. With `leave_out`, the
    /// versions of that title do not count, because their folders go as well.
    async fn check_folder_may_go(&self, version: &Version, leave_out: Option<i64>) -> Result<()> {
        if version.path.is_empty() {
            return Ok(());
        }
        if let Some(other) = self.others_in(version, leave_out).await?.first() {
            return Err(Error::conflict(format!(
                "{} was not deleted: {}",
                version.path,
                what_is_in_the_way(other)
            )));
        }
        if !self.core().fs().exists(Path::new(&version.path)).await
            && !self.core().files().of_version(version.id).await?.is_empty()
        {
            self.refuse_when_away(version).await?;
        }
        Ok(())
    }

    async fn delete_folder_of(&self, version: &Version) -> Result<i64> {
        let size = self.core().files().of_version(version.id).await?.iter().map(|file| file.size).sum();
        if !version.path.is_empty() {
            self.core().recycle_bin().delete_folder(Path::new(&version.path)).await?;
        }
        Ok(size)
    }
}
