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
use mediarr_core::media_settings::{FileDate, MediaManagementSettings, group_id};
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
    #[serde(alias = "Auto")]
    Auto,
    #[serde(alias = "Move")]
    Move,
    #[serde(alias = "Copy")]
    Copy,
}

impl ImportMode {
    /// What the body of a command asks for as its `importMode`, and [`ImportMode::Auto`] when it
    /// names none. Capital and small letters are the same, as in Sonarr and Radarr, for which the
    /// scripts that send these commands were written. Any other word is an error: taken for `auto`,
    /// it could move a file that a torrent client still needs where it is.
    pub fn of_command(body: &serde_json::Value) -> Result<Self, String> {
        let asked = body
            .as_object()
            .and_then(|fields| fields.iter().find(|(name, _)| name.eq_ignore_ascii_case("importMode")))
            .filter(|(_, mode)| !mode.is_null());
        let Some((_, mode)) = asked else { return Ok(Self::Auto) };
        match mode.as_str().unwrap_or_default().trim().to_ascii_lowercase().as_str() {
            "auto" => Ok(Self::Auto),
            "move" => Ok(Self::Move),
            "copy" => Ok(Self::Copy),
            _ => Err(format!("importMode is auto, move or copy, not {mode}")),
        }
    }
}

/// What was done to put a file in place.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Transferred {
    Moved,
    Copied,
    HardLinked,
}

/// Creates a folder and every missing one between it and the root folder, with the folder
/// permissions the settings ask for, and says which were made. A root folder that is missing is
/// never made: its disk is away, and it would seem to be back.
pub async fn ensure_folder(
    fs: &Fs,
    settings: &MediaManagementSettings,
    root: &Path,
    folder: &Path,
) -> Result<Vec<PathBuf>, String> {
    let made = match fs.create_dir_below(root, folder).await {
        Ok(made) => made,
        Err(error) if !error.is_safe_mode() && !fs.exists(root).await => {
            return Err(format!("the root folder {} was not found; is its disk mounted?", root.display()));
        }
        Err(error) => return Err(error.to_string()),
    };
    for folder in &made {
        apply_permissions(fs, settings, folder, true).await;
    }
    Ok(made)
}

/// Sets the mode and group the settings ask for; failures are logged, as upstream does.
pub async fn apply_permissions(fs: &Fs, settings: &MediaManagementSettings, path: &Path, is_folder: bool) {
    // Through a link it is another's file that would be changed.
    if !settings.set_permissions_linux || is_link(fs, path).await {
        return;
    }
    if let Some(mode) = settings.mode_for(mode_of(fs, path).await, is_folder)
        && let Err(error) = fs.set_mode(path, mode).await
    {
        tracing::warn!(path = %path.display(), %error, "the permissions of a file could not be set");
    }
    let group = settings.chown_group.trim();
    if !group.is_empty() {
        match group_id(fs, group).await {
            Ok(Some(gid)) => {
                if let Err(error) = fs.chown(path, None, Some(gid)).await {
                    tracing::warn!(path = %path.display(), %error, "the group of a file could not be set");
                }
            }
            Ok(None) => tracing::warn!(group, "there is no group of the name to give files; it is skipped"),
            Err(error) => {
                tracing::warn!(group, %error, "the group to give files could not be looked up; it is skipped")
            }
        }
    }
}

/// The mode a file or folder has; 0 when it cannot be read, or where there are no modes.
async fn mode_of(fs: &Fs, path: &Path) -> u32 {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs.metadata(path).await.map_or(0, |meta| meta.permissions().mode())
    }
    #[cfg(not(unix))]
    {
        let _ = (fs, path);
        0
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
    /// Where it is now: `to`, or a temporary name beside it while files it replaces are there.
    at: PathBuf,
    how: Transferred,
    /// It is to be moved, and so far it was only linked or copied.
    original_left: bool,
    /// The link that led to `from`, which goes too when the file is moved away.
    link: Option<PathBuf>,
    /// The date the original had, for a file under a temporary name: a copy gets it with its
    /// own name. The original may be one of the files that are replaced.
    date: Option<SystemTime>,
}

async fn is_link(fs: &Fs, path: &Path) -> bool {
    fs.symlink_metadata(path).await.is_ok_and(|meta| meta.is_symlink())
}

/// Puts `from` beside the library's files, to become `to`, whose folder is there (see
/// [`ensure_folder`]). Hard links when the settings allow and copies when the source must stay;
/// moves otherwise. Copies across disks.
pub async fn stage(
    fs: &Fs,
    settings: &MediaManagementSettings,
    from: &Path,
    to: &Path,
    mode: ImportMode,
    source_must_stay: bool,
) -> Result<Staged, String> {
    let beside = from.parent().unwrap_or(from);
    stage_within(fs, settings, from, to, mode, source_must_stay, beside, false).await
}

/// As [`stage`], for a file of a download or folder `within`. A link that leads to a file in
/// there stands for that file, which is what gets imported: the place it is in may be cleared
/// away afterwards.
///
/// `replaces` says that files are deleted for it, whatever their names are. To put them into a
/// recycle bin on another disk takes minutes, and Mediarr can be stopped meanwhile. A new file
/// that had its name by then would be one the library does not know, in the way of every later
/// import. Under a temporary name, and with the original where it was, the import can be done again.
#[allow(clippy::too_many_arguments)]
pub async fn stage_within(
    fs: &Fs,
    settings: &MediaManagementSettings,
    from: &Path,
    to: &Path,
    mode: ImportMode,
    source_must_stay: bool,
    within: &Path,
    replaces: bool,
) -> Result<Staged, String> {
    // So that a refusal of safe mode names the file and not a temporary name.
    fs.check_entry(Mutation::Rename, to).map_err(|e| e.to_string())?;
    // Also a link that leads nowhere at the moment has its name taken.
    let waits = replaces || fs.symlink_metadata(to).await.is_ok();
    let at = if waits { temporary_beside(to) } else { to.to_path_buf() };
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
                return Err(told_of(&error, &at, to));
            }
            // Where no link can be made, the library gets the file itself.
            Err(error) => {
                let error = told_of(&error, &at, to);
                tracing::warn!(%error, "a link could not be made; the file it leads to is copied");
                fs.copy(from, &at).await.map_err(|e| told_of(&e, &at, to))?;
            }
        }
        original_left = !stays;
        if stays { Transferred::Copied } else { Transferred::Moved }
    } else if stays {
        link_or_copy(fs, from, &at, to, settings.copy_using_hardlinks).await?
    } else if waits {
        // Not renamed: what a program that is stopped leaves under a temporary name is deleted
        // later, so it must never be the only one.
        link_or_copy(fs, from, &at, to, true).await?;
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
    let date = if waits { modified(fs, from).await } else { None };
    let staged =
        Staged { from: from.to_path_buf(), to: to.to_path_buf(), at, how, original_left, link, date };
    if staged.replaces_its_original(fs).await {
        staged.take_back(fs).await;
        return Err(format!("{} is the file of the library itself, under another path", from.display()));
    }
    Ok(staged)
}

async fn modified(fs: &Fs, path: &Path) -> Option<SystemTime> {
    fs.metadata(path).await.ok()?.modified().ok()
}

/// What went wrong with the file at `at`, told of `to`, the name it is to have. A temporary name
/// is another one at every try, and an import that fails for the same reason as before would be
/// news every time.
fn told_of(error: &mediarr_fs::FsError, at: &Path, to: &Path) -> String {
    error.to_string().replace(&at.display().to_string(), &to.display().to_string())
}

/// Links or copies `from` to `at`, from where it is to become `to`.
async fn link_or_copy(fs: &Fs, from: &Path, at: &Path, to: &Path, link: bool) -> Result<Transferred, String> {
    if link {
        match fs.hard_link(from, at).await {
            Ok(()) => return Ok(Transferred::HardLinked),
            Err(error) if error.is_safe_mode() || error.io_kind() == Some(ErrorKind::AlreadyExists) => {
                return Err(told_of(&error, at, to));
            }
            Err(error) => note_no_link(fs, from, to, &error).await,
        }
    }
    fs.copy(from, at).await.map_err(|e| told_of(&e, at, to))?;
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
    /// Where the file is now.
    pub fn place(&self) -> &Path {
        &self.at
    }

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
            let error = told_of(&error, &self.at, &self.to);
            if original_there {
                self.take_back(fs).await;
            }
            return Err(error);
        }
        if let Some(date) = self.date
            && modified(fs, &self.to).await != Some(date)
            && let Err(error) = fs.set_modified(&self.to, date).await
        {
            tracing::debug!(file = %self.to.display(), %error, "a copy could not be given the date of its original");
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
