//! Putting files into the library: hard link, copy or move, the permissions the settings ask
//! for, and the file date. Everything goes through the filesystem gate.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use mediarr_core::media_settings::{FileDate, MediaManagementSettings};
use mediarr_fs::{Fs, Mutation, temporary_beside};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// How a file gets into the library.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportMode)]
pub enum ImportMode {
    /// Move what may be moved, hard link or copy what a client still seeds.
    #[default]
    Auto,
    Move,
    Copy,
}

/// What was done to put a file in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transferred {
    Moved,
    Copied,
    HardLinked,
}

/// Creates a folder and every missing one above it, with the folder permissions the
/// settings ask for.
pub async fn ensure_folder(fs: &Fs, settings: &MediaManagementSettings, folder: &Path) -> Result<(), String> {
    if fs.exists(folder).await {
        return Ok(());
    }
    let mut missing = Vec::new();
    let mut probe = Some(folder);
    while let Some(path) = probe {
        if fs.exists(path).await {
            break;
        }
        missing.push(path.to_path_buf());
        probe = path.parent();
    }
    fs.create_dir_all(folder).await.map_err(|e| e.to_string())?;
    for created in missing.iter().rev() {
        apply_permissions(fs, settings, created, true).await;
    }
    Ok(())
}

/// Sets the mode and group the settings ask for; failures are logged, as upstream does.
pub async fn apply_permissions(fs: &Fs, settings: &MediaManagementSettings, path: &Path, is_folder: bool) {
    if !settings.set_permissions_linux {
        return;
    }
    if let Some((folder_mode, file_mode)) = settings.modes() {
        let mode = if is_folder { folder_mode } else { file_mode };
        if let Err(error) = fs.set_mode(path, mode).await {
            tracing::warn!(path = %path.display(), %error, "the permissions of a file could not be set");
        }
    }
    let group = settings.chown_group.trim();
    if !group.is_empty() {
        match group.parse::<u32>() {
            Ok(gid) => {
                if let Err(error) = fs.chown(path, None, Some(gid)).await {
                    tracing::warn!(path = %path.display(), %error, "the group of a file could not be set");
                }
            }
            Err(_) => tracing::warn!(group, "the group to give files is not a group id; it is skipped"),
        }
    }
}

/// A new file that is on the library's disk while the files it replaces are still there. It is
/// put there first, so that a download that cannot be read, or a copy that breaks off, leaves
/// the library as it was. Then the old files are deleted and it is finished, or it is taken back.
#[derive(Debug)]
#[must_use = "it is to be finished or taken back"]
pub struct Staged {
    from: PathBuf,
    to: PathBuf,
    /// Where it is now: `to`, or a temporary name beside it while an old file has that name.
    at: PathBuf,
    how: Transferred,
    /// It is to be moved, and so far it was only linked or copied.
    original_left: bool,
}

/// Puts `from` beside the library's files, to become `to`. Hard links when the settings allow
/// and copies when the source must stay; moves otherwise. Copies across disks.
pub async fn stage(
    fs: &Fs,
    settings: &MediaManagementSettings,
    from: &Path,
    to: &Path,
    mode: ImportMode,
    source_must_stay: bool,
) -> Result<Staged, String> {
    if let Some(parent) = to.parent() {
        ensure_folder(fs, settings, parent).await?;
    }
    // So that a refusal of safe mode names the file and not a temporary name.
    fs.check_entry(Mutation::Rename, to).map_err(|e| e.to_string())?;
    let taken = fs.exists(to).await;
    let at = if taken { temporary_beside(to) } else { to.to_path_buf() };
    let stays = match mode {
        ImportMode::Copy => true,
        ImportMode::Move => false,
        ImportMode::Auto => source_must_stay,
    };
    let mut original_left = false;
    let how = if stays {
        link_or_copy(fs, from, &at, settings.copy_using_hardlinks).await?
    } else if taken {
        // Not renamed: what a program that is stopped leaves under a temporary name is deleted
        // later, so it must never be the only one.
        link_or_copy(fs, from, &at, true).await?;
        original_left = true;
        Transferred::Moved
    } else {
        match fs.rename(from, to).await {
            Ok(()) => {}
            Err(error) if error.is_safe_mode() => return Err(error.to_string()),
            Err(_) => {
                fs.copy(from, to).await.map_err(|e| e.to_string())?;
                original_left = true;
            }
        }
        Transferred::Moved
    };
    let staged = Staged { from: from.to_path_buf(), to: to.to_path_buf(), at, how, original_left };
    if staged.replaces_its_original(fs).await {
        staged.take_back(fs).await;
        return Err(format!("{} is the file of the library itself, under another path", from.display()));
    }
    Ok(staged)
}

async fn link_or_copy(fs: &Fs, from: &Path, to: &Path, link: bool) -> Result<Transferred, String> {
    if link {
        match fs.hard_link(from, to).await {
            Ok(()) => return Ok(Transferred::HardLinked),
            Err(error) if error.is_safe_mode() || error.io_kind() == Some(ErrorKind::AlreadyExists) => {
                return Err(error.to_string());
            }
            Err(error) => {
                tracing::debug!(%error, "a hard link could not be made; the file is copied");
            }
        }
    }
    fs.copy(from, to).await.map_err(|e| e.to_string())?;
    Ok(Transferred::Copied)
}

impl Staged {
    /// Whether the original is the very file that is to be replaced. A share can be mounted
    /// twice, and then neither the paths nor the numbers of its files say so, but what was just
    /// put beside the old file is seen beside the original too.
    async fn replaces_its_original(&self, fs: &Fs) -> bool {
        let (Some(name), Some(old), Some(new)) =
            (self.from.file_name(), self.to.file_name(), self.at.file_name())
        else {
            return false;
        };
        self.at != self.to
            && name.eq_ignore_ascii_case(old)
            && fs.exists(&self.from.with_file_name(new)).await
    }

    /// Undoes [`stage`]: the download and the library are as they were.
    pub async fn take_back(self, fs: &Fs) {
        let undone = if self.how == Transferred::Moved && !self.original_left {
            fs.rename(&self.at, &self.from).await
        } else {
            fs.remove_file(&self.at).await
        };
        if let Err(error) = undone {
            tracing::warn!(file = %self.at.display(), %error, "a file whose import failed could not be taken back");
        }
    }

    /// Gives the file its name, now that the files it replaces are gone, and removes the
    /// original of one that is moved.
    pub async fn finish(self, fs: &Fs, settings: &MediaManagementSettings) -> Result<Transferred, String> {
        // It can have been one of the files that were replaced.
        let original_there = fs.exists(&self.from).await;
        if self.at != self.to
            && let Err(error) = fs.rename(&self.at, &self.to).await
        {
            if original_there {
                self.take_back(fs).await;
            }
            return Err(error.to_string());
        }
        // The library has the file now. An import that failed for this would be tried again and
        // again.
        if self.original_left
            && original_there
            && let Err(error) = fs.remove_file(&self.from).await
        {
            tracing::warn!(
                file = %self.from.display(), %error,
                "a file was imported, but its original could not be removed"
            );
        }
        apply_permissions(fs, settings, &self.to, false).await;
        Ok(self.how)
    }
}

/// Puts `from` at `to` in one go, for a file that replaces none (see [`stage`]).
pub async fn transfer(
    fs: &Fs,
    settings: &MediaManagementSettings,
    from: &Path,
    to: &Path,
    mode: ImportMode,
    source_must_stay: bool,
) -> Result<Transferred, String> {
    if from == to {
        return Ok(Transferred::Moved);
    }
    stage(fs, settings, from, to, mode, source_must_stay).await?.finish(fs, settings).await
}

/// Sets the file's date to the release date when the settings ask for it.
pub async fn set_file_date(
    fs: &Fs,
    settings: &MediaManagementSettings,
    path: &Path,
    release: Option<DateTime<Utc>>,
) {
    let date = match settings.file_date {
        FileDate::None => return,
        FileDate::LocalAirDate | FileDate::Release => release,
    };
    let Some(date) = date else { return };
    let Ok(seconds) = u64::try_from(date.timestamp()) else { return };
    let time = SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(seconds);
    if let Err(error) = fs.set_modified(path, time).await {
        tracing::debug!(path = %path.display(), %error, "the date of a file could not be set");
    }
}
