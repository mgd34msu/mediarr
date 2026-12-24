//! Renaming and moving the files of the library, and deleting them (upstream's
//! `RenameMovieFileService`, `MoveMovieService`, `MediaFileDeletionService` and
//! `DeleteMediaFileReason`).

use std::path::{Path, PathBuf};

use mediarr_core::announce::{Body, DeleteReason, RenamedFile};
use mediarr_core::files::{MediaFile, MediaFiles, relative_to};
use mediarr_core::history::{HistoryEventType, NewHistory};
use mediarr_core::media::library::{TitleDetail, Version, VersionChange};
use mediarr_core::{Error, Result};
use mediarr_releases::naming::build_folder_name;
use serde::Serialize;
use utoipa::ToSchema;

use crate::announce::{file_info, item_infos, title_info};
use crate::local::LocalFile;
use crate::pipeline::{Pipeline, format_names, pick_version};
use crate::transfer;
use crate::turns::Work;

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
        let mut out = Vec::new();
        for version in detail.title.versions.iter().filter(|v| version_id.is_none_or(|id| id == v.id)) {
            for file in self.core().files().of_version(version.id).await? {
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
        let formats = self.releases().custom_formats(&detail.title.media_type).await?;
        let settings = self.settings();
        let fs = self.core().fs();
        let mut renamed = Vec::new();
        let mut versions_touched = Vec::new();
        for preview in previews.iter().filter(|p| file_ids.is_empty() || file_ids.contains(&p.file_id)) {
            let Some(version) = detail.title.versions.iter().find(|v| v.id == preview.version_id) else {
                continue;
            };
            let file = self.core().files().get(preview.file_id).await?;
            let target = PathBuf::from(mediarr_core::files::join_path(&version.path, &preview.new_path));
            if fs.exists(&target).await {
                tracing::warn!(file = %file.path, to = %target.display(), "a file was not renamed: the new name is taken");
                continue;
            }
            if let Some(parent) = target.parent()
                && let Err(error) = transfer::ensure_folder(fs, &settings, parent).await
            {
                tracing::warn!(%error, "the folder of a renamed file could not be created");
                continue;
            }
            if let Err(error) = fs.rename(Path::new(&file.path), &target).await {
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
            let updated = self.core().files().update(file.id, new).await?;
            crate::extras::rename_extras(self, &file, &target, &version.path).await;
            self.remove_empty_parents(Path::new(&file.path), &version.path).await;
            let names = format_names(&formats, &file.custom_formats);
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
        let root = self.core().root_folders().get(root_id).await?;
        let mut path = PathBuf::from(&root.path).join(name);
        // A second version of a title keeps apart from the first.
        if detail.title.versions.len() > 1 && version.position > 0 {
            path = PathBuf::from(format!("{} ({})", path.display(), version.name));
        }
        Ok(Some(path))
    }

    /// Renames the folders of titles' versions as the naming settings say (upstream's
    /// `RenameMovieFolder`). Says how many moved. A title whose files are being worked on for
    /// longer than one waits for that does not keep the others from being done; the error comes
    /// after them.
    pub async fn rename_folders(&self, title_ids: &[i64]) -> Result<usize> {
        let mut moved = 0;
        let mut busy = None;
        for title_id in title_ids {
            match self.for_title(*title_id, Work::Moving, self.follow_naming(*title_id, true)).await {
                Ok(count) => moved += count,
                Err(error @ Error::Conflict(_)) => busy = busy.or(Some(error)),
                Err(error) => return Err(error),
            }
        }
        busy.map_or(Ok(moved), Err)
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
        self.for_title(title_id, Work::Moving, self.follow_naming(title_id, false)).await
    }

    /// Moves the versions of a title to the folders the naming settings make for them; those
    /// without a folder yet only when `without_folder` is set. The caller has the turn of the
    /// title. Says how many moved.
    async fn follow_naming(&self, title_id: i64, without_folder: bool) -> Result<usize> {
        let detail = self.core().library().get_title(title_id).await?;
        let mut moved = 0;
        for version in detail.title.versions.iter().filter(|v| without_folder || !v.path.is_empty()) {
            let Some(target) = self.folder_for(&detail, version).await? else { continue };
            if target == Path::new(&version.path) {
                continue;
            }
            self.move_version(title_id, version.id, &target.display().to_string(), true).await?;
            moved += 1;
        }
        if moved > 0 {
            tracing::info!(title = %detail.title.name, moved, "renamed the folders of a title");
        }
        Ok(moved)
    }

    /// Moves a version to another folder (upstream's `MoveMovie`): its files go along when
    /// `move_files` is set and the old folder exists; the version's path changes either way.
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
        let detail = self.core().library().get_title(title_id).await?;
        let version = pick_version(&detail, Some(version_id))?;
        let fs = self.core().fs();
        let settings = self.settings();
        let source = PathBuf::from(&version.path);
        let target = PathBuf::from(destination);
        if source == target {
            return Ok(version);
        }
        if move_files && !version.path.is_empty() && fs.exists(&source).await {
            if target.starts_with(&source) {
                return Err(Error::invalid("a folder cannot be moved into itself"));
            }
            if let Some(parent) = target.parent() {
                transfer::ensure_folder(fs, &settings, parent).await.map_err(Error::invalid)?;
            }
            if fs.exists(&target).await {
                // Into an existing folder: file by file.
                self.move_tree(&source, &target).await?;
                if fs.read_dir(&source).await.map(|e| e.is_empty()).unwrap_or(false) {
                    fs.remove_dir(&source).await?;
                }
            } else {
                match fs.rename(&source, &target).await {
                    Ok(()) => {}
                    Err(error) if error.is_safe_mode() => return Err(error.into()),
                    Err(_) => {
                        self.move_tree(&source, &target).await?;
                        fs.remove_dir_all(&source).await?;
                    }
                }
            }
            transfer::apply_permissions(fs, &settings, &target, true).await;
            tracing::info!(from = %source.display(), to = %target.display(), "moved the folder of a title");
        }
        let updated = self
            .core()
            .library()
            .update_version(
                version_id,
                VersionChange { folder: Some(destination.to_string()), ..Default::default() },
            )
            .await?;
        Ok(updated)
    }

    async fn move_tree(&self, from: &Path, to: &Path) -> Result<()> {
        let fs = self.core().fs();
        let settings = self.settings();
        let mut pending = vec![(from.to_path_buf(), to.to_path_buf())];
        while let Some((source, target)) = pending.pop() {
            transfer::ensure_folder(fs, &settings, &target).await.map_err(Error::invalid)?;
            for entry in fs.read_dir(&source).await? {
                let dest = target.join(&entry.file_name);
                if entry.is_dir {
                    pending.push((entry.path, dest));
                } else if entry.is_file {
                    if fs.exists(&dest).await {
                        continue;
                    }
                    match fs.rename(&entry.path, &dest).await {
                        Ok(()) => {}
                        Err(error) if error.is_safe_mode() => return Err(error.into()),
                        Err(_) => {
                            fs.copy(&entry.path, &dest).await?;
                            fs.remove_file(&entry.path).await?;
                        }
                    }
                }
            }
        }
        Ok(())
    }

    /// Removes folders left empty below a version's folder once a file went away, when the
    /// settings say so.
    async fn remove_empty_parents(&self, file: &Path, version_path: &str) {
        if !self.settings().delete_empty_folders {
            return;
        }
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
        crate::extras::delete_extras_of(self, &file).await;
        let path = Path::new(&file.path);
        if self.core().fs().exists(path).await {
            self.core().recycle_bin().delete_file(path, subfolder.as_deref()).await?;
        }
        self.core().files().remove(file.id).await?;
        self.remove_empty_parents(path, &version.path).await;
        if self.settings().delete_empty_folders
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
        let formats = self.releases().custom_formats(&title.media_type).await.unwrap_or_default();
        let names = format_names(&formats, &file.custom_formats);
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
    pub async fn delete_title_folders(&self, title_id: i64) -> Result<i64> {
        self.for_title(title_id, Work::Deleting, self.delete_title_folders_in_turn(title_id)).await
    }

    async fn delete_title_folders_in_turn(&self, title_id: i64) -> Result<i64> {
        let detail = self.core().library().get_title(title_id).await?;
        let mut size = 0;
        for version in &detail.title.versions {
            for file in self.core().files().of_version(version.id).await? {
                size += file.size;
            }
            if !version.path.is_empty() {
                self.core().recycle_bin().delete_folder(Path::new(&version.path)).await?;
            }
        }
        Ok(size)
    }
}
