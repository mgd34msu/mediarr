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

use mediarr_fs::{Fs, FsError};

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
/// while it was moved, and how often a file is tried whose folder in the bin is cleared away.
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

/// Whether a rename failed only because the two places are on different disks, so that a copy
/// does what the rename cannot. After any other refusal the original could often not be
/// removed either, and a copy would be left behind.
fn other_disk(error: &FsError) -> bool {
    error.io_kind() == Some(std::io::ErrorKind::CrossesDevices)
}

/// Whether a link could not be made for a reason that a disk without links gives. FAT says that
/// it is not permitted, which has the number that Windows calls an incorrect function; other
/// disks and shares say that it is not supported. Without a special right, Windows makes no
/// links at all (1314).
fn no_links(error: &FsError) -> bool {
    let FsError::Io { source, .. } = error else { return false };
    source.kind() == std::io::ErrorKind::Unsupported
        || source.raw_os_error() == Some(1)
        || (cfg!(windows) && source.raw_os_error() == Some(1314))
}

/// How many of the entries that could not be removed from the bin are named in the log.
const NAMED_FAILURES: u64 = 5;

/// What clearing the bin did.
#[derive(Default)]
struct Cleared {
    removed: u64,
    failed: u64,
}

impl Cleared {
    /// Counts an entry that stays because of `error`. One that is gone by now is none, and
    /// safe mode is no matter of one entry.
    fn keep(&mut self, path: &Path, error: FsError) -> Result<()> {
        if error.is_safe_mode() {
            return Err(error.into());
        }
        if error.io_kind() == Some(std::io::ErrorKind::NotFound) {
            return Ok(());
        }
        self.failed += 1;
        if self.failed <= NAMED_FAILURES {
            tracing::warn!(path = %path.display(), %error, "something in the recycle bin could not be removed");
        }
        Ok(())
    }

    /// `message`, and what stayed.
    fn told(&self, message: String) -> String {
        match self.failed {
            0 => message,
            1 => format!("{message}; 1 entry could not be removed, the log says why"),
            n => format!("{message}; {n} entries could not be removed, the log says why"),
        }
    }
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
    /// when a title has its folder in there or the bin lies in the folder of one: what is in a
    /// season's folder is not what was deleted.
    async fn bin_to_clear(&self) -> Result<Option<PathBuf>> {
        let Some(bin) = self.bin().await? else { return Ok(None) };
        if let Some(other) = self.library.folders_related(&bin, |_, _| false).await?.first() {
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

    /// Moves a file or folder to its place in the bin with one rename, and dates it. Both are
    /// done to the end also when the caller gives up in between, as a request does whose
    /// browser is closed: with the dates of the library in it, the next clean-up would remove
    /// what was only just deleted.
    async fn rename_into(&self, from: &Path, place: &Arc<Place>) -> Result<()> {
        let (bin, from, place) = (self.clone(), from.to_path_buf(), place.clone());
        let work = tokio::spawn(async move {
            bin.fs.rename(&from, &place.path).await?;
            bin.date_from_now(&place.path).await;
            Ok(())
        });
        work.await.unwrap_or_else(|e| Err(Error::Internal(e.to_string())))
    }

    /// Moves a file or a link to another disk: copies it, then removes the original. Of a link
    /// it is the link that goes, as within one disk, and not what it leads to. Says whether it
    /// is in the bin now (see [`Self::copy_link`]).
    async fn move_one_across(&self, from: &Path, to: &Path) -> Result<bool> {
        let copied = if self.fs.symlink_metadata(from).await?.file_type().is_symlink() {
            // Nothing moves along with it, so there is no folder it could lead into.
            self.copy_link(from, to, to, to).await?
        } else {
            self.fs.copy(from, to).await?;
            self.date_from_now(to).await;
            true
        };
        match self.remove_link(from).await {
            Err(e) if e.io_kind() != Some(std::io::ErrorKind::NotFound) => {
                // It was not deleted, so it is not in the bin either.
                if copied {
                    self.take_back(to).await;
                }
                Err(e.into())
            }
            _ => Ok(copied),
        }
    }

    /// Removes a file, or a link without what it leads to. Windows removes a link to a folder
    /// as it removes a folder.
    async fn remove_link(&self, path: &Path) -> mediarr_fs::Result<()> {
        if cfg!(windows) && self.fs.metadata(path).await.is_ok_and(|meta| meta.is_dir()) {
            return self.fs.remove_dir(path).await;
        }
        self.fs.remove_file(path).await
    }

    /// Makes a link anew in the bin (see [`Fs::copy_link`]) and says whether it is there. A disk
    /// that cannot hold links is no reason to keep one in the library: no file is lost with it,
    /// and the log says where it led. When the bin takes nothing at all, because it is full or
    /// may not be written to, that is an error, as it is for a file.
    async fn copy_link(
        &self,
        link: &Path,
        to: &Path,
        from_folder: &Path,
        to_folder: &Path,
    ) -> mediarr_fs::Result<bool> {
        let Err(error) = self.fs.copy_link(link, to, from_folder, to_folder).await else {
            return Ok(true);
        };
        // A folder that is locked against changes gives the same answer as a disk without links,
        // but does not take a file either.
        if !no_links(&error) || self.fs.create_new(to).await.is_err() {
            return Err(error);
        }
        self.take_back(to).await;
        let leads_to = self.fs.read_link(link).await.unwrap_or_default();
        tracing::warn!(
            link = %link.display(), leads_to = %leads_to.display(), %error,
            "the disk of the recycle bin cannot hold links, so this one is not kept there"
        );
        Ok(false)
    }

    /// Removes a copy from the bin whose original stays.
    async fn take_back(&self, copy: &Path) {
        if let Err(error) = self.fs.remove_file(copy).await {
            tracing::warn!(%error, "a copy in the recycle bin could not be removed again");
        }
    }

    /// Dates what was just put into the bin to now: the file at `path`, or every file in the
    /// folder there. The clean-up counts the days from the date of each file.
    ///
    /// Links are left alone: setting the date of one sets that of the file it leads to, which
    /// can be a file of the library.
    async fn date_from_now(&self, path: &Path) {
        let gone = |e: &FsError| e.io_kind() == Some(std::io::ErrorKind::NotFound);
        let Ok(meta) = self.fs.symlink_metadata(path).await else { return };
        let mut folders = if meta.is_dir() { vec![path.to_path_buf()] } else { Vec::new() };
        let mut files = if meta.is_file() { vec![path.to_path_buf()] } else { Vec::new() };
        let mut errors = Vec::new();
        while let Some(folder) = folders.pop() {
            match self.fs.read_dir(&folder).await {
                Ok(entries) => {
                    for entry in entries.into_iter().filter(|entry| !entry.is_symlink) {
                        if entry.is_dir {
                            folders.push(entry.path);
                        } else if entry.is_file {
                            files.push(entry.path);
                        }
                    }
                }
                Err(error) => errors.push(error),
            }
        }
        let now = SystemTime::now();
        for file in files {
            if let Err(error) = self.fs.set_modified(&file, now).await {
                errors.push(error);
            }
        }
        // What was taken out of the bin meanwhile needs no date.
        errors.retain(|error| !gone(error));
        if let Some(error) = errors.first() {
            tracing::warn!(
                path = %path.display(), failed = errors.len(), %error,
                "files in the recycle bin keep their old dates, so the next clean-up may remove them too early"
            );
        }
    }

    /// Whether something is being moved to `path` in the bin at the moment.
    fn is_taken(&self, path: &Path) -> bool {
        self.taken.lock().unwrap_or_else(|e| e.into_inner()).contains(path)
    }

    /// Whether something is being moved into `folder` in the bin at the moment.
    fn is_filled(&self, folder: &Path) -> bool {
        self.taken.lock().unwrap_or_else(|e| e.into_inner()).iter().any(|place| place.starts_with(folder))
    }

    /// Deletes a file: into the recycle bin (below `subfolder`, the name of the title's
    /// folder) when one is set, else for good. Says where it went, and nothing when it is gone
    /// for good.
    pub async fn delete_file(&self, path: &Path, subfolder: Option<&str>) -> Result<Option<PathBuf>> {
        let name = path.file_name().unwrap_or(OsStr::new("file"));
        self.delete_file_named(path, name, subfolder).await
    }

    /// As [`RecycleBin::delete_file`], for a file that lies under another name than it had: in
    /// the recycle bin it is found as `name`.
    pub async fn delete_file_named(
        &self,
        path: &Path,
        name: &OsStr,
        subfolder: Option<&str>,
    ) -> Result<Option<PathBuf>> {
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
        let place = Arc::new(self.free_place(&folder, name).await?);
        let mut tries = 1;
        let kept = loop {
            let moved = match self.rename_into(path, &place).await {
                Err(Error::Fs(e)) if other_disk(&e) => self.move_one_across(path, &place.path).await,
                done => done.map(|()| true),
            };
            if moved.is_ok() || tries == PASSES || self.fs.exists(&folder).await {
                break moved?;
            }
            // The clean-up was just removing the folder, which was empty, when the place in it
            // was taken.
            tries += 1;
            self.fs.create_dir_all(&folder).await?;
        };
        if !kept {
            tracing::info!(link = %path.display(), "deleted a link");
            return Ok(None);
        }
        let destination = place.path.clone();
        tracing::info!(file = %path.display(), to = %destination.display(), "moved a file to the recycle bin");
        Ok(Some(destination))
    }

    /// Deletes a whole folder: into the recycle bin when one is set, else for good. Of a folder
    /// that is a link it is the link that goes, and what it leads to is kept, as for a file and
    /// as upstream does it.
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
            if self.fs.symlink_metadata(path).await?.file_type().is_symlink() {
                let leads_to = self.fs.read_link(path).await.unwrap_or_default();
                self.remove_link(path).await?;
                tracing::warn!(
                    link = %path.display(), leads_to = %leads_to.display(),
                    "deleted the link that was a folder; the folder it leads to and its files are kept"
                );
                return Ok(());
            }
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
        let name = path.file_name().unwrap_or(OsStr::new("folder"));
        let place = Arc::new(self.free_place(&bin, name).await?);
        let kept = match self.rename_into(path, &place).await {
            Err(Error::Fs(e)) if other_disk(&e) => self.move_across(path, &place.path).await?,
            done => done.map(|()| true)?,
        };
        if !kept {
            tracing::info!(link = %path.display(), "deleted the link that was a folder");
            return Ok(());
        }
        tracing::info!(folder = %path.display(), to = %place.path.display(), "moved a folder to the recycle bin");
        Ok(())
    }

    /// Moves a folder to another disk file by file. An original is removed only once the copies
    /// of all are complete, and only when it is still what was copied. Of a folder that is a link
    /// only the link is moved. Says whether there is something in the bin now.
    async fn move_across(&self, from: &Path, to: &Path) -> Result<bool> {
        if self.fs.symlink_metadata(from).await?.file_type().is_symlink() {
            return self.move_one_across(from, to).await;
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
                return Ok(true);
            }
        }
        let names: Vec<String> = left.iter().take(5).map(|path| path.display().to_string()).collect();
        tracing::warn!(
            folder = %from.display(), left = left.len(), names = names.join(", "),
            "a folder was moved to the recycle bin except for what is in use or cannot be moved"
        );
        Ok(true)
    }

    /// The size and the time of the last change of a file, by which a changed one is noticed.
    async fn looks(&self, file: &Path) -> Option<(u64, Option<SystemTime>)> {
        let meta = self.fs.metadata(file).await.ok()?;
        Some((meta.len(), meta.modified().ok()))
    }

    /// Copies what is in the folder `from` into `to` and adds each file to `copied`, also when
    /// it fails halfway. What disappears meanwhile is left out.
    async fn copy_tree(&self, from: &Path, to: &Path, copied: &mut Vec<Copied>) -> Result<()> {
        let gone = |e: &FsError| e.io_kind() == Some(std::io::ErrorKind::NotFound);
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
                    let made = match self.copy_link(&entry.path, &place.path, from, to).await {
                        // Not `exists`: that asks for what the link leads to.
                        Err(e) if gone(&e) && self.fs.symlink_metadata(&entry.path).await.is_err() => {
                            continue;
                        }
                        made => made?,
                    };
                    let copy = made.then(|| place.path.clone());
                    copied.push(Copied { original: entry.path, copy, before: None });
                    continue;
                }
                let Some(before) = self.looks(&entry.path).await else { continue };
                match self.fs.copy(&entry.path, &place.path).await {
                    Err(e) if gone(&e) && !self.fs.exists(&entry.path).await => continue,
                    done => done?,
                };
                self.date_from_now(&place.path).await;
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
        let mut cleared = Cleared::default();
        for entry in self.fs.read_dir(&bin).await? {
            self.remove_from_bin(&entry, Some(limit), &mut cleared).await?;
        }
        Ok(cleared.told(format!("Removed {} files from the recycle bin", cleared.removed)))
    }

    /// Removes everything from the recycle bin.
    pub async fn empty(&self) -> Result<String> {
        let Some(bin) = self.bin_to_clear().await? else {
            return Err(Error::invalid("no recycle bin is set"));
        };
        if !self.fs.exists(&bin).await {
            return Ok("The recycle bin is empty".into());
        }
        let mut cleared = Cleared::default();
        let mut entries = 0;
        for entry in self.fs.read_dir(&bin).await? {
            let failed = cleared.failed;
            self.remove_from_bin(&entry, None, &mut cleared).await?;
            if cleared.failed == failed {
                entries += 1;
            }
        }
        Ok(cleared.told(format!("Emptied the recycle bin ({entries} entries)")))
    }

    /// Removes one entry of the bin. With `older_than`, only the files that were put there
    /// before that time and the folders that are left empty, and no links; without, all of it.
    /// What cannot be removed is counted and stays, and everything else is gone through.
    async fn remove_from_bin(
        &self,
        entry: &mediarr_fs::Entry,
        older_than: Option<SystemTime>,
        cleared: &mut Cleared,
    ) -> Result<()> {
        // What is only just being put here still has the dates it had in the library.
        if self.is_taken(&entry.path) {
            return Ok(());
        }
        if entry.is_dir {
            let inside = match self.fs.read_dir(&entry.path).await {
                Ok(inside) => inside,
                Err(error) => return cleared.keep(&entry.path, error),
            };
            for inner in inside {
                Box::pin(self.remove_from_bin(&inner, older_than, cleared)).await?;
            }
            match self.fs.read_dir(&entry.path).await {
                Ok(left) if left.is_empty() && !self.is_filled(&entry.path) => {
                    if let Err(error) = self.fs.remove_dir(&entry.path).await {
                        cleared.keep(&entry.path, error)?;
                    }
                }
                Ok(_) => {}
                Err(error) => cleared.keep(&entry.path, error)?,
            }
            return Ok(());
        }
        if let Some(limit) = older_than {
            if !entry.is_file || entry.is_symlink {
                return Ok(());
            }
            match self.fs.metadata(&entry.path).await {
                Ok(meta) if meta.modified().is_ok_and(|modified| modified < limit) => {}
                Ok(_) => return Ok(()),
                Err(error) => return cleared.keep(&entry.path, error),
            }
        }
        match self.fs.remove_file(&entry.path).await {
            Ok(()) => cleared.removed += 1,
            Err(error) => cleared.keep(&entry.path, error)?,
        }
        Ok(())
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
