//! Deleting files of the library: into the recycle bin when one is set, else for good
//! (upstream's `RecycleBinProvider`). Everything goes through the filesystem gate, so in safe
//! mode nothing is deleted or moved.
//!
//! The bin and the library are two places. Before every use the folder that is set is compared
//! with the root folders, as they are on disk: while it is one of them or contains one, nothing
//! is deleted, cleaned up or emptied, and the error says why. A bin inside a root folder is not
//! made while the disk of that root folder seems to be away. A folder that is to become the bin
//! is checked by [`RootFolders::check_recycle_bin`].

use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use mediarr_fs::Fs;

use crate::commands::{CommandContext, CommandHandler, Exclusivity};
use crate::error::{Error, Result};
use crate::folders::{Folders, Relation};
use crate::media::library::Library;
use crate::media_settings::MediaManagementSettings;
use crate::root_folders::RootFolders;
use crate::settings::SettingsStore;

/// Name of the command that removes old files from the recycle bin.
pub const CLEAN_UP_RECYCLE_BIN: &str = "CleanUpRecycleBin";
/// Name of the command that empties the recycle bin.
pub const EMPTY_RECYCLE_BIN: &str = "EmptyRecycleBin";

/// How often a folder that is moved file by file is gone through again for files that came in
/// while it was moved.
const PASSES: u32 = 3;

#[derive(Debug, Clone)]
pub struct RecycleBin {
    fs: Fs,
    folders: Folders,
    settings: SettingsStore,
    root_folders: RootFolders,
    library: Library,
    /// Places in the bin that something is being moved to at the moment.
    taken: Arc<Mutex<HashSet<PathBuf>>>,
}

/// A place in the bin that nobody else is given while this lives.
struct Place {
    path: PathBuf,
    taken: Arc<Mutex<HashSet<PathBuf>>>,
}

impl Drop for Place {
    fn drop(&mut self) {
        self.taken.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.path);
    }
}

/// A file or link that was copied into the bin, and what the original looked like before.
struct Copied {
    original: PathBuf,
    /// None for a link that the disk of the bin cannot hold.
    copy: Option<PathBuf>,
    /// None for a link.
    before: Option<(u64, Option<SystemTime>)>,
}

impl RecycleBin {
    pub fn new(
        fs: Fs,
        folders: Folders,
        settings: SettingsStore,
        root_folders: RootFolders,
        library: Library,
    ) -> Self {
        Self { fs, folders, settings, root_folders, library, taken: Arc::default() }
    }

    /// Whether a recycle bin is set, so that deleted files can still be got back.
    pub fn is_set(&self) -> bool {
        self.root_folders.recycle_bin().is_some()
    }

    /// The recycle bin, if one is set. Fails when it cannot be used because it is or contains a
    /// root folder: what is deleted must then stay where it is.
    async fn bin(&self) -> Result<Option<PathBuf>> {
        let Some(bin) = self.root_folders.recycle_bin() else { return Ok(None) };
        match self.root_folders.recycle_bin_refusal(&bin).await? {
            Some(refusal) => Err(Error::conflict(refusal)),
            None => Ok(Some(bin)),
        }
    }

    /// The recycle bin, if one is set, before something is put into it. Fails also when the
    /// disk it belongs on seems to be away.
    async fn bin_to_fill(&self) -> Result<Option<PathBuf>> {
        let Some(bin) = self.bin().await? else { return Ok(None) };
        match self.root_folders.recycle_bin_away(&bin).await? {
            Some(why) => Err(Error::conflict(format!(
                "nothing was deleted, because the recycle bin {} cannot be used at the moment: {why}",
                bin.display()
            ))),
            None => Ok(Some(bin)),
        }
    }

    /// The recycle bin, if one is set, before anything in it is deleted for good. Fails also
    /// when a title has its folder in there.
    async fn bin_to_clear(&self) -> Result<Option<PathBuf>> {
        let Some(bin) = self.bin().await? else { return Ok(None) };
        if let Some(other) = self.library.versions_inside(&bin, None).await?.first() {
            return Err(Error::conflict(format!(
                "nothing was removed from the recycle bin {}: it {} {}, the folder of {}",
                bin.display(),
                other.relation,
                other.path,
                other.title
            )));
        }
        if let Some((folder, what)) = self.kept_place_in(&bin).await? {
            return Err(Error::conflict(format!(
                "nothing was removed from the recycle bin {}: {} is {what}",
                bin.display(),
                folder.display()
            )));
        }
        Ok(Some(bin))
    }

    /// The first folder in the bin that is really a root folder or the data directory, and
    /// which. A share can be mounted once as a whole and once in part, and then nothing but a
    /// look at the folders themselves tells that the one contains the other.
    async fn kept_place_in(&self, bin: &Path) -> Result<Option<(PathBuf, String)>> {
        let kept = self.root_folders.kept_places().await?;
        let mut pending = vec![bin.to_path_buf()];
        while let Some(folder) = pending.pop() {
            // What cannot be read cannot be cleared either.
            let Ok(own) = self.fs.identity(&folder).await else { continue };
            if let Some((_, what)) = kept.iter().find(|(identity, _)| *identity == own) {
                return Ok(Some((folder, what.clone())));
            }
            let Ok(entries) = self.fs.read_dir(&folder).await else { continue };
            pending.extend(entries.into_iter().filter(|entry| entry.is_dir).map(|entry| entry.path));
        }
        Ok(None)
    }

    /// The place for `path`, unless there is something or something is on its way there.
    async fn claim(&self, path: PathBuf) -> Option<Place> {
        if !self.taken.lock().unwrap_or_else(|e| e.into_inner()).insert(path.clone()) {
            return None;
        }
        let place = Place { path, taken: self.taken.clone() };
        // Not `exists`: a link that leads nowhere is something, too.
        let look = self.fs.symlink_metadata(&place.path).await;
        look.is_err_and(|e| e.io_kind() == Some(std::io::ErrorKind::NotFound)).then_some(place)
    }

    /// A place in `folder` for something called `name` that is not taken yet.
    async fn free_place(&self, folder: &Path, name: &OsStr) -> Result<Place> {
        if let Some(place) = self.claim(folder.join(name)).await {
            return Ok(place);
        }
        let name = name.to_string_lossy();
        let (stem, ext) = match name.rsplit_once('.') {
            Some((stem, ext)) if !stem.is_empty() => (stem.to_string(), format!(".{ext}")),
            _ => (name.to_string(), String::new()),
        };
        for n in (1..1000).chain([chrono::Utc::now().timestamp()]) {
            if let Some(place) = self.claim(folder.join(format!("{stem} ({n}){ext}"))).await {
                return Ok(place);
            }
        }
        Err(Error::conflict(format!("there is no free place for {name} in {}", folder.display())))
    }

    async fn move_into(&self, from: &Path, to: &Path) -> Result<()> {
        match self.fs.rename(from, to).await {
            Ok(()) => Ok(()),
            Err(e) if e.is_safe_mode() => Err(e.into()),
            Err(_) => {
                // Another disk: copy, then remove the original.
                self.fs.copy(from, to).await?;
                match self.fs.remove_file(from).await {
                    Err(e) if e.io_kind() != Some(std::io::ErrorKind::NotFound) => {
                        // The file was not deleted, so it is not in the bin either.
                        self.take_back(to).await;
                        Err(e.into())
                    }
                    _ => Ok(()),
                }
            }
        }
    }

    /// Removes a copy from the bin whose original stays.
    async fn take_back(&self, copy: &Path) {
        if let Err(error) = self.fs.remove_file(copy).await {
            tracing::warn!(%error, "a copy in the recycle bin could not be removed again");
        }
    }

    /// Deletes a file: into the recycle bin (below `subfolder`, the name of the title's
    /// folder) when one is set, else for good. Says where it went.
    pub async fn delete_file(&self, path: &Path, subfolder: Option<&str>) -> Result<Option<PathBuf>> {
        let Some(bin) = self.bin_to_fill().await? else {
            self.fs.remove_file(path).await?;
            tracing::info!(file = %path.display(), "deleted a file");
            return Ok(None);
        };
        if self.folders.relation(path, &bin).await == Some(Relation::IsInside) {
            self.fs.remove_file(path).await?;
            return Ok(None);
        }
        let folder = match subfolder.filter(|s| !s.trim().is_empty()) {
            Some(sub) => bin.join(sub),
            None => bin.clone(),
        };
        self.fs.create_dir_all(&folder).await?;
        let place = self.free_place(&folder, path.file_name().unwrap_or(OsStr::new("file"))).await?;
        let destination = place.path.clone();
        self.move_into(path, &destination).await?;
        // The time it was thrown away, which the clean-up goes by.
        if let Err(error) = self.fs.set_modified(&destination, SystemTime::now()).await {
            tracing::debug!(%error, "the time of a file in the recycle bin could not be set");
        }
        tracing::info!(file = %path.display(), to = %destination.display(), "moved a file to the recycle bin");
        Ok(Some(destination))
    }

    /// Deletes a whole folder: into the recycle bin when one is set, else for good.
    ///
    /// Into a bin on another disk the folder goes file by file. When a file cannot be copied,
    /// what was copied is taken back and the folder stays as it was. A file that comes in or
    /// changes meanwhile is moved as well, and one that still does after a few rounds stays
    /// where it is, with a warning in the log that names it. An original is deleted only while
    /// it has the size and the date it was copied with.
    pub async fn delete_folder(&self, path: &Path) -> Result<()> {
        if !self.fs.exists(path).await {
            return Ok(());
        }
        let Some(bin) = self.bin_to_fill().await? else {
            self.fs.remove_dir_all(path).await?;
            tracing::info!(folder = %path.display(), "deleted a folder");
            return Ok(());
        };
        if let Some(how @ (Relation::Is | Relation::IsInside)) = self.folders.relation(&bin, path).await {
            return Err(Error::conflict(format!(
                "{} cannot be moved to the recycle bin: the bin {} {how} that folder",
                path.display(),
                bin.display()
            )));
        }
        self.fs.create_dir_all(&bin).await?;
        let place = self.free_place(&bin, path.file_name().unwrap_or(OsStr::new("folder"))).await?;
        let destination = place.path.clone();
        match self.fs.rename(path, &destination).await {
            Ok(()) => {}
            Err(e) if e.is_safe_mode() => return Err(e.into()),
            // Another disk.
            Err(_) => self.move_across(path, &destination).await?,
        }
        tracing::info!(folder = %path.display(), to = %destination.display(), "moved a folder to the recycle bin");
        Ok(())
    }

    /// Moves a folder to another disk file by file. An original is removed only once the copies
    /// of all are complete, and only when it is still what was copied.
    async fn move_across(&self, from: &Path, to: &Path) -> Result<()> {
        if self.fs.symlink_metadata(from).await?.file_type().is_symlink() {
            // The link is what is deleted, as within one disk. Nothing moves along with it.
            self.fs.copy_link(from, to, to, to).await?;
            self.fs.remove_file(from).await?;
            return Ok(());
        }
        let mut left = Vec::new();
        for round in 0..PASSES {
            let mut copied = Vec::new();
            if let Err(error) = self.copy_tree(from, to, &mut copied).await {
                for copy in copied.iter().filter_map(|done| done.copy.as_deref()) {
                    self.take_back(copy).await;
                }
                self.fs.remove_empty_folders(to).await?;
                if round == 0 {
                    return Err(error);
                }
                // The rest of the folder is in the bin already.
                tracing::warn!(%error, "a file that came in while its folder was deleted could not be copied");
                break;
            }
            let mut refused = None;
            for done in copied {
                let now = self.looks(&done.original).await;
                let changed = done.before.is_some() && now.is_some() && now != done.before;
                if refused.is_none() && !changed {
                    match self.fs.remove_file(&done.original).await {
                        Err(e) if e.io_kind() != Some(std::io::ErrorKind::NotFound) => refused = Some(e),
                        _ => continue,
                    }
                }
                // The original stays: as it is, or for the next round.
                if let Some(copy) = &done.copy {
                    self.take_back(copy).await;
                }
            }
            if let Some(error) = refused {
                self.fs.remove_empty_folders(to).await?;
                return Err(error.into());
            }
            left = self.fs.remove_empty_folders(from).await?;
            if left.is_empty() {
                return Ok(());
            }
        }
        let names: Vec<String> = left.iter().take(5).map(|path| path.display().to_string()).collect();
        tracing::warn!(
            folder = %from.display(), left = left.len(), names = names.join(", "),
            "a folder was moved to the recycle bin except for what is in use or cannot be moved"
        );
        Ok(())
    }

    /// The size and the time of the last change of a file, by which a changed one is noticed.
    async fn looks(&self, file: &Path) -> Option<(u64, Option<SystemTime>)> {
        let meta = self.fs.metadata(file).await.ok()?;
        Some((meta.len(), meta.modified().ok()))
    }

    /// Copies what is in the folder `from` into `to` and adds each file to `copied`, also when
    /// it fails halfway. What disappears meanwhile is left out.
    async fn copy_tree(&self, from: &Path, to: &Path, copied: &mut Vec<Copied>) -> Result<()> {
        let gone = |e: &mediarr_fs::FsError| e.io_kind() == Some(std::io::ErrorKind::NotFound);
        let mut pending = vec![(from.to_path_buf(), to.to_path_buf())];
        while let Some((source, target)) = pending.pop() {
            let entries = match self.fs.read_dir(&source).await {
                Err(e) if gone(&e) => continue,
                entries => entries?,
            };
            self.fs.create_dir_all(&target).await?;
            for entry in entries {
                if entry.is_dir {
                    pending.push((entry.path, target.join(&entry.file_name)));
                    continue;
                }
                if !entry.is_symlink && !entry.is_file {
                    continue;
                }
                let place = self.free_place(&target, &entry.file_name).await?;
                if entry.is_symlink {
                    let made = self.fs.copy_link(&entry.path, &place.path, from, to).await;
                    if let Err(error) = &made {
                        let leads_to = self.fs.read_link(&entry.path).await.unwrap_or_default();
                        tracing::warn!(
                            link = %entry.path.display(), leads_to = %leads_to.display(), %error,
                            "a link could not be moved to the recycle bin and is deleted"
                        );
                    }
                    let copy = made.is_ok().then(|| place.path.clone());
                    copied.push(Copied { original: entry.path, copy, before: None });
                    continue;
                }
                let Some(before) = self.looks(&entry.path).await else { continue };
                match self.fs.copy(&entry.path, &place.path).await {
                    Err(e) if gone(&e) && !self.fs.exists(&entry.path).await => continue,
                    done => done?,
                };
                let copy = Some(place.path.clone());
                copied.push(Copied { original: entry.path, copy, before: Some(before) });
            }
        }
        Ok(())
    }

    /// Removes files from the recycle bin that were put there more than the configured
    /// number of days ago, and folders left empty. Says how many files went.
    pub async fn clean_up(&self) -> Result<String> {
        let settings = self.settings.get::<MediaManagementSettings>();
        if !self.is_set() {
            return Ok("No recycle bin is set".into());
        }
        if settings.recycle_bin_cleanup_days == 0 {
            return Ok("The recycle bin is not cleaned up automatically".into());
        }
        let Some(bin) = self.bin_to_clear().await? else {
            return Ok("No recycle bin is set".into());
        };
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
        let Some(bin) = self.bin_to_clear().await? else {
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
