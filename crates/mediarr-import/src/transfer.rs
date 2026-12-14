//! Putting files into the library: hard link, copy or move, the permissions the settings ask
//! for, and the file date. Everything goes through the filesystem gate.

use std::path::Path;
use std::time::SystemTime;

use chrono::{DateTime, Utc};
use mediarr_core::media_settings::{FileDate, MediaManagementSettings};
use mediarr_fs::Fs;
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

/// Puts `from` at `to`. Hard links when the settings and `may_link` allow and copies when
/// the source must stay; moves otherwise. Falls back to copy-then-delete across disks.
pub async fn transfer(
    fs: &Fs,
    settings: &MediaManagementSettings,
    from: &Path,
    to: &Path,
    mode: ImportMode,
    source_must_stay: bool,
) -> Result<Transferred, String> {
    if let Some(parent) = to.parent() {
        ensure_folder(fs, settings, parent).await?;
    }
    if from == to {
        return Ok(Transferred::Moved);
    }
    let copy = match mode {
        ImportMode::Copy => true,
        ImportMode::Move => false,
        ImportMode::Auto => source_must_stay,
    };
    let done = if copy {
        if settings.copy_using_hardlinks {
            match fs.hard_link(from, to).await {
                Ok(()) => Transferred::HardLinked,
                Err(error) if error.is_safe_mode() => return Err(error.to_string()),
                Err(error) => {
                    tracing::debug!(%error, "a hard link could not be made; the file is copied");
                    fs.copy(from, to).await.map_err(|e| e.to_string())?;
                    Transferred::Copied
                }
            }
        } else {
            fs.copy(from, to).await.map_err(|e| e.to_string())?;
            Transferred::Copied
        }
    } else {
        match fs.rename(from, to).await {
            Ok(()) => Transferred::Moved,
            Err(error) if error.is_safe_mode() => return Err(error.to_string()),
            Err(_) => {
                fs.copy(from, to).await.map_err(|e| e.to_string())?;
                fs.remove_file(from).await.map_err(|e| e.to_string())?;
                Transferred::Moved
            }
        }
    };
    apply_permissions(fs, settings, to, false).await;
    Ok(done)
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
