//! Deleting files of the library: into the recycle bin when one is set, else for good
//! (upstream's `RecycleBinProvider`). Everything goes through the filesystem gate, so in safe
//! mode nothing is deleted or moved.

use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mediarr_fs::Fs;

use crate::commands::{CommandContext, CommandHandler, Exclusivity};
use crate::error::{Error, Result};
use crate::media_settings::MediaManagementSettings;
use crate::settings::SettingsStore;

/// Name of the command that removes old files from the recycle bin.
pub const CLEAN_UP_RECYCLE_BIN: &str = "CleanUpRecycleBin";
/// Name of the command that empties the recycle bin.
pub const EMPTY_RECYCLE_BIN: &str = "EmptyRecycleBin";

#[derive(Debug, Clone)]
pub struct RecycleBin {
    fs: Fs,
    settings: SettingsStore,
}

impl RecycleBin {
    pub fn new(fs: Fs, settings: SettingsStore) -> Self {
        Self { fs, settings }
    }

    fn bin(&self) -> Option<PathBuf> {
        let configured = self.settings.get::<MediaManagementSettings>().recycle_bin;
        let configured = configured.trim();
        (!configured.is_empty()).then(|| PathBuf::from(configured))
    }

    /// Whether a recycle bin is set, so that deleted files can still be got back.
    pub fn is_set(&self) -> bool {
        self.bin().is_some()
    }

    /// A place in `folder` for something called `name` that is not taken yet.
    async fn free_place(&self, folder: &Path, name: &str) -> PathBuf {
        let first = folder.join(name);
        if !self.fs.exists(&first).await {
            return first;
        }
        let (stem, ext) = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
            _ => (name.to_string(), String::new()),
        };
        for n in 1..1000 {
            let candidate = folder.join(format!("{stem} ({n}){ext}"));
            if !self.fs.exists(&candidate).await {
                return candidate;
            }
        }
        folder.join(format!("{stem} ({}){ext}", chrono::Utc::now().timestamp()))
    }

    async fn move_into(&self, from: &Path, to: &Path) -> Result<()> {
        match self.fs.rename(from, to).await {
            Ok(()) => Ok(()),
            Err(e) if e.is_safe_mode() => Err(e.into()),
            Err(_) => {
                // Another disk: copy, then remove the original.
                self.fs.copy(from, to).await?;
                self.fs.remove_file(from).await?;
                Ok(())
            }
        }
    }

    /// Deletes a file: into the recycle bin (below `subfolder`, the name of the title's
    /// folder) when one is set, else for good. Says where it went.
    pub async fn delete_file(&self, path: &Path, subfolder: Option<&str>) -> Result<Option<PathBuf>> {
        let Some(bin) = self.bin() else {
            self.fs.remove_file(path).await?;
            tracing::info!(file = %path.display(), "deleted a file");
            return Ok(None);
        };
        if path.starts_with(&bin) {
            self.fs.remove_file(path).await?;
            return Ok(None);
        }
        let folder = match subfolder.filter(|s| !s.trim().is_empty()) {
            Some(sub) => bin.join(sub),
            None => bin.clone(),
        };
        self.fs.create_dir_all(&folder).await?;
        let name =
            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "file".into());
        let destination = self.free_place(&folder, &name).await;
        self.move_into(path, &destination).await?;
        // The time it was thrown away, which the clean-up goes by.
        if let Err(error) = self.fs.set_modified(&destination, SystemTime::now()).await {
            tracing::debug!(%error, "the time of a file in the recycle bin could not be set");
        }
        tracing::info!(file = %path.display(), to = %destination.display(), "moved a file to the recycle bin");
        Ok(Some(destination))
    }

    /// Deletes a whole folder: into the recycle bin when one is set, else for good.
    pub async fn delete_folder(&self, path: &Path) -> Result<()> {
        if !self.fs.exists(path).await {
            return Ok(());
        }
        let Some(bin) = self.bin() else {
            self.fs.remove_dir_all(path).await?;
            tracing::info!(folder = %path.display(), "deleted a folder");
            return Ok(());
        };
        self.fs.create_dir_all(&bin).await?;
        let name =
            path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "folder".into());
        let destination = self.free_place(&bin, &name).await;
        match self.fs.rename(path, &destination).await {
            Ok(()) => {}
            Err(e) if e.is_safe_mode() => return Err(e.into()),
            Err(_) => {
                // Another disk: file by file.
                self.copy_tree(path, &destination).await?;
                self.fs.remove_dir_all(path).await?;
            }
        }
        tracing::info!(folder = %path.display(), to = %destination.display(), "moved a folder to the recycle bin");
        Ok(())
    }

    async fn copy_tree(&self, from: &Path, to: &Path) -> Result<()> {
        let mut pending = vec![(from.to_path_buf(), to.to_path_buf())];
        while let Some((source, target)) = pending.pop() {
            self.fs.create_dir_all(&target).await?;
            for entry in self.fs.read_dir(&source).await? {
                let dest = target.join(&entry.file_name);
                if entry.is_dir {
                    pending.push((entry.path, dest));
                } else if entry.is_file {
                    self.fs.copy(&entry.path, &dest).await?;
                }
            }
        }
        Ok(())
    }

    /// Removes files from the recycle bin that were put there more than the configured
    /// number of days ago, and folders left empty. Says how many files went.
    pub async fn clean_up(&self) -> Result<String> {
        let settings = self.settings.get::<MediaManagementSettings>();
        let Some(bin) = self.bin() else {
            return Ok("No recycle bin is set".into());
        };
        if settings.recycle_bin_cleanup_days == 0 {
            return Ok("The recycle bin is not cleaned up automatically".into());
        }
        if !self.fs.exists(&bin).await {
            return Ok("The recycle bin is empty".into());
        }
        let limit = SystemTime::now()
            .checked_sub(Duration::from_secs(u64::from(settings.recycle_bin_cleanup_days) * 86_400))
            .unwrap_or(SystemTime::UNIX_EPOCH);
        let removed = self.remove_older(&bin, limit, false).await?;
        Ok(format!("Removed {removed} files from the recycle bin"))
    }

    /// Removes everything from the recycle bin.
    pub async fn empty(&self) -> Result<String> {
        let Some(bin) = self.bin() else {
            return Err(Error::invalid("no recycle bin is set"));
        };
        if !self.fs.exists(&bin).await {
            return Ok("The recycle bin is empty".into());
        }
        let mut removed = 0;
        for entry in self.fs.read_dir(&bin).await? {
            if entry.is_dir {
                self.fs.remove_dir_all(&entry.path).await?;
            } else {
                self.fs.remove_file(&entry.path).await?;
            }
            removed += 1;
        }
        Ok(format!("Emptied the recycle bin ({removed} entries)"))
    }

    async fn remove_older(&self, folder: &Path, limit: SystemTime, remove_self: bool) -> Result<u64> {
        let mut removed = 0;
        for entry in self.fs.read_dir(folder).await? {
            if entry.is_symlink {
                continue;
            }
            if entry.is_dir {
                removed += Box::pin(self.remove_older(&entry.path, limit, true)).await?;
            } else if entry.is_file {
                let modified = self.fs.metadata(&entry.path).await?.modified().unwrap_or(SystemTime::now());
                if modified < limit {
                    self.fs.remove_file(&entry.path).await?;
                    removed += 1;
                }
            }
        }
        if remove_self && self.fs.read_dir(folder).await?.is_empty() {
            self.fs.remove_dir(folder).await?;
        }
        Ok(removed)
    }
}

/// Removes old files from the recycle bin, on a schedule.
#[derive(Debug, Clone)]
pub struct CleanUpRecycleBinCommand(pub RecycleBin);

#[async_trait::async_trait]
impl CommandHandler for CleanUpRecycleBinCommand {
    fn name(&self) -> &'static str {
        CLEAN_UP_RECYCLE_BIN
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(
        &self,
        _ctx: &CommandContext,
        _body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        self.0.clean_up().await.map(Some).map_err(|e| e.to_string())
    }
}

/// Empties the recycle bin when a person asks.
#[derive(Debug, Clone)]
pub struct EmptyRecycleBinCommand(pub RecycleBin);

#[async_trait::async_trait]
impl CommandHandler for EmptyRecycleBinCommand {
    fn name(&self) -> &'static str {
        EMPTY_RECYCLE_BIN
    }

    async fn run(
        &self,
        _ctx: &CommandContext,
        _body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        self.0.empty().await.map(Some).map_err(|e| e.to_string())
    }
}
