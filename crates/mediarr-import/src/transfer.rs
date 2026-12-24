//! Putting files into the library: hard link, copy or move, the permissions the settings ask
//! for, and the file date. Everything goes through the filesystem gate.
//!
//! A source that is a link leading elsewhere (a download or a library made of links to files on
//! other storage) is put in as a link to the same place, and what it leads to stays as it is
//! (upstream's `DiskTransferService`).

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use chrono::{DateTime, Utc};
use mediarr_core::media_info::locate_program;
use mediarr_core::media_settings::{FileDate, MediaManagementSettings};
use mediarr_fs::{Fs, Mutation, Program, temporary_beside};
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
    // Through a link it is another's file that would be changed.
    if !settings.set_permissions_linux || is_link(fs, path).await {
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
        match group_id(fs, group).await {
            Some(gid) => {
                if let Err(error) = fs.chown(path, None, Some(gid)).await {
                    tracing::warn!(path = %path.display(), %error, "the group of a file could not be set");
                }
            }
            None => tracing::warn!(group, "there is no group of the name to give files; it is skipped"),
        }
    }
}

/// The id of the group a setting names, by its id or its name (upstream's
/// `DiskProvider.GetGroupId`).
async fn group_id(fs: &Fs, group: &str) -> Option<u32> {
    if let Ok(gid) = group.parse() {
        return Some(gid);
    }
    // `getent` also knows the groups of a directory server; without it there is the local list.
    let list = match locate_program("getent", "") {
        // A name that starts so would be read as an option.
        Some(getent) if !group.starts_with('-') => {
            let asked = Program::new().args(["group", group]).timeout(Duration::from_secs(10));
            fs.run_reader(&getent, asked).await.ok()?.stdout_text()
        }
        _ => fs.read_to_string(Path::new("/etc/group")).await.ok()?,
    };
    // `name:password:id:members`
    list.lines().find_map(|line| {
        let mut fields = line.split(':');
        (fields.next() == Some(group)).then(|| fields.nth(1)?.parse().ok()).flatten()
    })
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
    /// The link that led to `from`, which goes too when the file is moved away.
    link: Option<PathBuf>,
}

async fn is_link(fs: &Fs, path: &Path) -> bool {
    fs.symlink_metadata(path).await.is_ok_and(|meta| meta.is_symlink())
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
    let beside = from.parent().unwrap_or(from);
    stage_within(fs, settings, from, to, mode, source_must_stay, beside).await
}

/// As [`stage`], for a file of a download or folder `within`. A link that leads to a file in
/// there stands for that file, which is what gets imported: the place it is in may be cleared
/// away afterwards.
pub async fn stage_within(
    fs: &Fs,
    settings: &MediaManagementSettings,
    from: &Path,
    to: &Path,
    mode: ImportMode,
    source_must_stay: bool,
    within: &Path,
) -> Result<Staged, String> {
    if let Some(parent) = to.parent() {
        ensure_folder(fs, settings, parent).await?;
    }
    // So that a refusal of safe mode names the file and not a temporary name.
    fs.check_entry(Mutation::Rename, to).map_err(|e| e.to_string())?;
    // Also a link that leads nowhere at the moment has its name taken.
    let taken = fs.symlink_metadata(to).await.is_ok();
    let at = if taken { temporary_beside(to) } else { to.to_path_buf() };
    let stays = match mode {
        ImportMode::Copy => true,
        ImportMode::Move => false,
        ImportMode::Auto => source_must_stay,
    };
    let mut original_left = false;
    let (mut source, mut link, mut leads_elsewhere) = (from.to_path_buf(), None, false);
    if is_link(fs, from).await {
        let leads_to = fs.real_path(from).await;
        if leads_to.starts_with(fs.real_path(within).await) {
            (source, link) = (leads_to, Some(from.to_path_buf()));
        } else {
            leads_elsewhere = true;
        }
    }
    let from = source.as_path();
    let how = if leads_elsewhere {
        let beside = from.parent().unwrap_or(from);
        match fs.copy_link(from, &at, beside, at.parent().unwrap_or(&at)).await {
            Ok(()) => {}
            Err(error) if error.is_safe_mode() || error.io_kind() == Some(ErrorKind::AlreadyExists) => {
                return Err(error.to_string());
            }
            // Where no link can be made, the library gets the file itself.
            Err(error) => {
                tracing::warn!(%error, "a link could not be made; the file it leads to is copied");
                fs.copy(from, &at).await.map_err(|e| e.to_string())?;
            }
        }
        original_left = !stays;
        if stays { Transferred::Copied } else { Transferred::Moved }
    } else if stays {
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
            Err(error) => {
                note_no_link(fs, from, to, &error).await;
                fs.copy(from, to).await.map_err(|e| e.to_string())?;
                original_left = true;
            }
        }
        Transferred::Moved
    };
    let staged = Staged { from: from.to_path_buf(), to: to.to_path_buf(), at, how, original_left, link };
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
            Err(error) => note_no_link(fs, from, to, &error).await,
        }
    }
    fs.copy(from, to).await.map_err(|e| e.to_string())?;
    Ok(Transferred::Copied)
}

/// Logs why a file is copied instead of linked or renamed. Where both places are on one disk
/// all the same, they are reached through two mounts, which whoever set them up can put right.
async fn note_no_link(fs: &Fs, from: &Path, to: &Path, error: &mediarr_fs::FsError) {
    if error.io_kind() == Some(ErrorKind::CrossesDevices)
        && let Ok(source) = fs.disk_space(from).await
        && let Ok(target) = fs.disk_space(to.parent().unwrap_or(to)).await
        && source.volume == target.volume
    {
        tracing::warn!(
            from = %from.display(), to = %to.display(),
            "the file is copied: it and the library are on one disk but on two mounts (such as two \
             Docker volumes, or two ReadWritePaths of a systemd unit); mount the folder that holds both"
        );
    } else {
        tracing::debug!(%error, "a file could not be linked or renamed; it is copied");
    }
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
        if self.how == Transferred::Moved
            && let Some(link) = &self.link
            && let Err(error) = fs.remove_file(link).await
        {
            tracing::warn!(file = %link.display(), %error, "a link to an imported file could not be removed");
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
    if is_link(fs, path).await {
        return;
    }
    let Ok(seconds) = u64::try_from(date.timestamp()) else { return };
    let time = SystemTime::UNIX_EPOCH + Duration::from_secs(seconds);
    if let Err(error) = fs.set_modified(path, time).await {
        tracing::debug!(path = %path.display(), %error, "the date of a file could not be set");
    }
}
