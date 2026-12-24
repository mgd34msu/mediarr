//! How the library's files are handled on disk (upstream's media management settings, without
//! the naming formats, which the release pipeline keeps, and the decision settings).

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::settings::Section;

/// Which date imported files are given.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum FileDate {
    /// The file keeps the date it has.
    #[default]
    None,
    /// The date the title came out in cinemas, or first aired.
    LocalAirDate,
    /// The date of the title's release (physical or digital), or the air date in UTC.
    Release,
}

/// When the folders of titles are scanned again after their metadata was refreshed.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RescanAfterRefresh {
    #[default]
    Always,
    AfterManual,
    Never,
}

/// The media management settings.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct MediaManagementSettings {
    /// Deleted files go here instead of being removed; empty removes them.
    pub recycle_bin: String,
    /// Files in the recycle bin older than this many days are removed; 0 keeps them.
    pub recycle_bin_cleanup_days: u32,
    /// Make a folder for every title when it is added, even before it has files.
    pub create_empty_folders: bool,
    /// Remove a title's folder when the last file in it was deleted or moved away.
    pub delete_empty_folders: bool,
    pub file_date: FileDate,
    pub rescan_after_refresh: RescanAfterRefresh,
    /// Rename a title's folder when its name format gives another name.
    pub auto_rename_folders: bool,
    /// Titles keep the folder they were added with: their folders are left as they are when
    /// renaming folders automatically is on (upstream Radarr's `PathsDefaultStatic`, which
    /// made the paths of new movies static). Renaming a folder by hand still moves it.
    pub paths_default_static: bool,
    /// Change the permissions of imported files and folders (Linux and macOS).
    pub set_permissions_linux: bool,
    /// Octal mode given to folders; files get the same without the execute bits.
    pub chmod_folder: String,
    /// Group (name or id) given to imported files and folders; empty leaves it.
    pub chown_group: String,
    /// Import the files that came with a download besides the media files.
    pub import_extra_files: bool,
    /// Extensions of the extra files to import, separated by commas: `srt,nfo`.
    pub extra_file_extensions: String,
    /// Read what is inside media files (codecs, resolution, languages) with ffprobe.
    pub enable_media_info: bool,
    /// Where ffprobe is (the program or its folder); empty looks for it on the PATH.
    pub ffprobe_path: String,
    /// Import with a script instead of moving, copying or linking.
    pub use_script_import: bool,
    pub script_import_path: String,
    /// Unmonitor a title or item when its file is deleted from disk outside Mediarr.
    pub auto_unmonitor_previously_downloaded: bool,
    /// Import without looking at the free space of the destination first.
    pub skip_free_space_check_when_importing: bool,
    /// Megabytes that must stay free on the disk of a root folder after an import.
    pub minimum_free_space_when_importing: u32,
    /// Copy files with hard links when the download is on the same disk.
    pub copy_using_hardlinks: bool,
    /// Watch the root folders, and scan a title again once files in its folder changed
    /// (upstream Lidarr's `WatchLibraryForChanges`). Linux only.
    pub watch_library_for_changes: bool,
}

impl Default for MediaManagementSettings {
    fn default() -> Self {
        Self {
            recycle_bin: String::new(),
            recycle_bin_cleanup_days: 7,
            create_empty_folders: false,
            delete_empty_folders: false,
            file_date: FileDate::None,
            rescan_after_refresh: RescanAfterRefresh::Always,
            auto_rename_folders: false,
            paths_default_static: false,
            set_permissions_linux: false,
            chmod_folder: "755".into(),
            chown_group: String::new(),
            import_extra_files: false,
            extra_file_extensions: "srt".into(),
            enable_media_info: true,
            ffprobe_path: String::new(),
            use_script_import: false,
            script_import_path: String::new(),
            auto_unmonitor_previously_downloaded: false,
            skip_free_space_check_when_importing: false,
            minimum_free_space_when_importing: 100,
            copy_using_hardlinks: true,
            watch_library_for_changes: false,
        }
    }
}

impl Section for MediaManagementSettings {
    const KEY: &'static str = "mediaManagement";

    fn validate(&self) -> std::result::Result<(), String> {
        if !self.chmod_folder.is_empty()
            && (self.chmod_folder.len() > 4 || u32::from_str_radix(&self.chmod_folder, 8).is_err())
        {
            return Err("the folder permissions are an octal mode such as 755 or 2775".into());
        }
        if self.recycle_bin_cleanup_days > 36500 {
            return Err("the recycle bin is emptied after at most 36500 days".into());
        }
        if self.use_script_import && self.script_import_path.trim().is_empty() {
            return Err("importing with a script needs the path of the script".into());
        }
        let bad = |path: &str| !path.trim().is_empty() && !std::path::Path::new(path.trim()).is_absolute();
        if bad(&self.recycle_bin) {
            return Err("the recycle bin is given as a whole path".into());
        }
        if bad(&self.script_import_path) {
            return Err("the import script is given as a whole path".into());
        }
        Ok(())
    }
}

impl MediaManagementSettings {
    /// The extensions of extra files to import, lower case, without dots.
    pub fn extra_extensions(&self) -> Vec<String> {
        self.extra_file_extensions
            .split([',', ' ', ';'])
            .map(|e| e.trim().trim_start_matches('.').to_ascii_lowercase())
            .filter(|e| !e.is_empty())
            .collect()
    }

    /// The mode for folders and for files, when permissions are to be set.
    pub fn modes(&self) -> Option<(u32, u32)> {
        if !self.set_permissions_linux {
            return None;
        }
        let folder = u32::from_str_radix(&self.chmod_folder, 8).ok()?;
        // Files get the folder's mode without the execute bits, and without the bits above the
        // access bits, such as set-group-id, which say something of folders.
        Some((folder, folder & 0o666))
    }

    /// The mode to give a folder or a file that has the mode `current` now, when permissions
    /// are to be set. A mode of up to three digits says nothing of the bits above the access
    /// bits, so those stay: a folder made inside a set-group-id folder keeps handing on its
    /// group (upstream's `DiskProvider.SetPermissions`). With four digits they are as set.
    pub fn mode_for(&self, current: u32, is_folder: bool) -> Option<u32> {
        let (folder, file) = self.modes()?;
        let mode = if is_folder { folder } else { file };
        Some(if self.chmod_folder.len() < 4 { mode | (current & 0o7000) } else { mode })
    }
}
