//! Moving what is in the folder of a title to another folder, without losing any of it.
//!
//! Within one disk the folder is renamed. Where that is not possible, because the new folder is
//! on another disk or is there already, its files go one by one, in two steps:
//!
//! 1. [`FolderMove::start`] puts every file and link into the new folder. When one of them
//!    cannot be put there, those before it are taken back and the old folder is as it was.
//! 2. [`FolderMove::finish`] deletes the originals of what was copied, once the library knows
//!    the new folder. A file that came into the old folder meanwhile is moved as well.
//!
//! So a program that is stopped while it copies leaves a whole set of files where the library
//! looks for them. Only when both folders are on one disk, which may not have room for all of
//! them twice, does each original go at once; the same move, done again, carries on from there.
//! The old folder itself is only ever removed empty.

use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::{Duration, SystemTime};

use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_core::{Error, Result};
use mediarr_fs::{Entry, Fs, FsError};

use crate::transfer;

/// How often the old folder is looked through for files that came in while it was moved.
const ROUNDS: usize = 3;

/// Unfinished files that nobody has written to for this long were left behind. Nothing is
/// imported into a title while it is moved, so this can be short.
const UNFINISHED_FOR: Duration = Duration::from_secs(600);

/// Whether `to` is another spelling of `from`: the same path in other upper and lower case, which a
/// disk that takes both for one finds already.
pub(crate) async fn is_respelling(fs: &Fs, from: &Path, to: &Path) -> bool {
    from != to
        && from.to_string_lossy().to_lowercase() == to.to_string_lossy().to_lowercase()
        && fs.is_one_place(from, to).await
}

/// Renames a file or folder, also to another spelling of its own name. Some disks that ignore upper
/// and lower case, and shares of them, take such a rename for nothing to do, so every name on the
/// way that changes its case goes by way of a third one.
pub(crate) async fn rename(fs: &Fs, from: &Path, to: &Path) -> std::result::Result<(), FsError> {
    if !is_respelling(fs, from, to).await {
        return fs.rename(from, to).await;
    }
    let mut folder = PathBuf::new();
    for (old, new) in from.components().zip(to.components()) {
        // A folder that lists the new spelling has it already, or has two files that differ in
        // case only, which is not to be touched.
        if old != new && !fs.read_dir(&folder).await?.iter().any(|entry| entry.file_name == new.as_os_str()) {
            respell(fs, &folder.join(old), &folder.join(new)).await?;
        }
        folder.push(new);
    }
    Ok(())
}

/// Renames a file, also into another folder. A link that says step by step where it leads is made
/// anew then: from the new folder the same steps would lead elsewhere.
pub(crate) async fn rename_file(fs: &Fs, from: &Path, to: &Path) -> std::result::Result<(), FsError> {
    let (Some(old), Some(new)) = (from.parent(), to.parent()) else { return rename(fs, from, to).await };
    let written = match fs.read_link(from).await {
        Ok(written) if written.is_relative() && old != new => written,
        _ => return rename(fs, from, to).await,
    };
    let (old, new) = (fs.real_path(old).await, fs.real_path(new).await);
    if fs.is_one_place(&old, &new).await {
        return rename(fs, from, to).await;
    }
    // The steps up go from where the folder really is.
    let mut target = old;
    let mut steps = written.components().peekable();
    while let Some(step) = steps.next_if(|step| matches!(step, Component::ParentDir | Component::CurDir)) {
        if step == Component::ParentDir {
            target.pop();
        }
    }
    target.extend(steps);
    fs.symlink(&steps_between(&new, &target), to).await?;
    if let Err(error) = fs.remove_file(from).await {
        if let Err(left) = fs.remove_file(to).await {
            tracing::warn!(file = %to.display(), error = %left, "a link that was made anew is there twice");
        }
        return Err(error);
    }
    Ok(())
}

/// The way from a folder to a path, both whole and without links: up to what they have in common
/// and down from there. The path itself when they have nothing in common, as on two drives.
fn steps_between(folder: &Path, path: &Path) -> PathBuf {
    let common = folder.components().zip(path.components()).take_while(|(a, b)| a == b).count();
    if common == 0 {
        return path.to_path_buf();
    }
    let up = folder.components().skip(common).map(|_| Component::ParentDir);
    up.chain(path.components().skip(common)).collect()
}

async fn respell(fs: &Fs, from: &Path, to: &Path) -> std::result::Result<(), FsError> {
    // The ending stays, so that a file is still known for what it is if the program stops in between.
    let stem = to.file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let ending = to.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut between = to.with_file_name(format!("{stem} (renaming){ending}"));
    let mut number = 1;
    while fs.symlink_metadata(&between).await.is_ok() {
        number += 1;
        between = to.with_file_name(format!("{stem} (renaming {number}){ending}"));
    }
    fs.rename(from, &between).await?;
    if let Err(error) = fs.rename(&between, to).await {
        if let Err(back) = fs.rename(&between, from).await {
            tracing::error!(file = %between.display(), error = %back, "a file could not get its name back");
        }
        return Err(error);
    }
    Ok(())
}

/// The size and the time of the last change of a file, by which a changed one is noticed.
type Look = (u64, Option<SystemTime>);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Way {
    /// The folder was renamed, with all that is in it.
    Renamed,
    /// Both paths lead to the same folder, so the files are there already.
    SamePlace,
    /// What is in the folder goes file by file.
    ByFile,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Only the new one is there.
    Moved,
    /// Both are there, and the original looked like this when it was copied; nothing is said of
    /// a link.
    Copied(Option<Look>),
    /// The new folder had the same file already, from a move that was cut off.
    Found(Look),
}

/// A file or link on its way.
#[derive(Debug)]
struct Piece {
    from: PathBuf,
    to: PathBuf,
    state: State,
}

/// The move of a folder that has begun. End it with [`FolderMove::finish`] once the new folder
/// is recorded, or with [`FolderMove::undo`].
#[derive(Debug)]
#[must_use = "a move is either finished or undone"]
pub(crate) struct FolderMove<'a> {
    fs: &'a Fs,
    settings: &'a MediaManagementSettings,
    from: &'a Path,
    to: &'a Path,
    way: Way,
    pieces: Vec<Piece>,
    /// The folders made for it, each after the one it is in.
    made: Vec<PathBuf>,
    /// Whether both folders take their space from the same disk, once that was asked.
    one_disk: Option<bool>,
}

fn is_gone(error: &FsError) -> bool {
    error.io_kind() == Some(ErrorKind::NotFound)
}

/// Whether two files of one name are the same file, copied: some disks keep the time to two
/// seconds only.
fn is_copy_of(a: Look, b: Look) -> bool {
    let (Some(first), Some(second)) = (a.1, b.1) else { return false };
    let apart = first.duration_since(second).or_else(|_| second.duration_since(first)).unwrap_or_default();
    a.0 == b.0 && apart <= Duration::from_secs(2)
}

impl<'a> FolderMove<'a> {
    /// Puts everything in `from` into `to`, which must not lie inside `from`. When this fails,
    /// everything is where it was.
    pub async fn start(
        fs: &'a Fs,
        settings: &'a MediaManagementSettings,
        from: &'a Path,
        to: &'a Path,
    ) -> Result<Self> {
        let mut this = Self {
            fs,
            settings,
            from,
            to,
            way: Way::ByFile,
            pieces: Vec::new(),
            made: Vec::new(),
            one_disk: None,
        };
        match this.begin().await {
            Ok(()) => Ok(this),
            Err(error) => {
                this.undo().await;
                Err(error)
            }
        }
    }

    async fn begin(&mut self) -> Result<()> {
        let is_there = self.fs.symlink_metadata(self.to).await.is_ok();
        if is_there && self.fs.is_one_place(self.from, self.to).await {
            self.way = Way::SamePlace;
            // Another spelling of the same name, on a disk that takes both for one. When one of
            // them is a link to the other instead, this fails, and nothing is to be done.
            match rename(self.fs, self.from, self.to).await {
                Ok(()) => self.way = Way::Renamed,
                Err(error) if error.is_safe_mode() => return Err(error.into()),
                Err(error) => {
                    tracing::debug!(folder = %self.from.display(), %error, "a folder keeps its spelling")
                }
            }
            return Ok(());
        }
        if let Some(parent) = self.to.parent() {
            self.make_folder(parent).await?;
        }
        if self.fs.symlink_metadata(self.from).await?.file_type().is_symlink() {
            if is_there {
                return Err(Error::conflict(format!(
                    "{} is a link to a folder, and {} is there already",
                    self.from.display(),
                    self.to.display()
                )));
            }
            // The link is moved, not the folder it leads to.
            if let Some(holder) = self.from.parent() {
                self.check_may_empty(holder).await?;
            }
            return self.carry_link(self.from.to_path_buf(), self.to.to_path_buf(), self.to).await;
        }
        if !is_there && !self.holds_links_to_remake().await {
            match self.fs.rename(self.from, self.to).await {
                Ok(()) => {
                    self.way = Way::Renamed;
                    return Ok(());
                }
                Err(error) if error.is_safe_mode() => return Err(error.into()),
                Err(error) => {
                    tracing::debug!(folder = %self.from.display(), %error, "a folder is moved file by file")
                }
            }
        }
        self.carry().await
    }

    /// Whether the folder holds links that would lead somewhere else once it has another name:
    /// those that lead into it by its whole path, and those that lead out of it step by step.
    async fn holds_links_to_remake(&self) -> bool {
        let same_parent = self.from.parent() == self.to.parent();
        let mut pending = vec![self.from.to_path_buf()];
        while let Some(folder) = pending.pop() {
            let Ok(entries) = self.fs.read_dir(&folder).await else { continue };
            for entry in entries {
                if entry.is_dir {
                    pending.push(entry.path);
                } else if entry.is_symlink
                    && let Ok(written) = self.fs.read_link(&entry.path).await
                    && (written.starts_with(self.from)
                        || !same_parent
                            && written.is_relative()
                            && written.components().any(|part| part == Component::ParentDir))
                {
                    return true;
                }
            }
        }
        false
    }

    async fn make_folder(&mut self, folder: &Path) -> Result<()> {
        let mut missing = Vec::new();
        for path in folder.ancestors() {
            if self.fs.exists(path).await {
                break;
            }
            missing.push(path.to_path_buf());
        }
        transfer::ensure_folder(self.fs, self.settings, folder).await.map_err(Error::invalid)?;
        self.made.extend(missing.into_iter().rev());
        Ok(())
    }

    async fn look(&self, file: &Path) -> Option<Look> {
        let meta = self.fs.metadata(file).await.ok()?;
        Some((meta.len(), meta.modified().ok()))
    }

    /// Puts what is in the old folder now into the new one. What disappears meanwhile is left
    /// out, and so is a file whose name another one has in the new folder.
    async fn carry(&mut self) -> Result<()> {
        let mut pending = vec![(self.from.to_path_buf(), self.to.to_path_buf())];
        while let Some((source, target)) = pending.pop() {
            let entries = match self.fs.read_dir(&source).await {
                Err(error) if is_gone(&error) => continue,
                entries => entries?,
            };
            self.make_folder(&target).await?;
            // A link or a second mount leads from one to the other: what is in there is in its
            // place already, and there is only one of each file.
            if self.fs.is_one_place(&source, &target).await {
                continue;
            }
            if entries.iter().any(|entry| !entry.is_dir) {
                self.check_may_empty(&source).await?;
            }
            for entry in entries {
                let to = target.join(&entry.file_name);
                if entry.is_dir {
                    pending.push((entry.path, to));
                } else {
                    self.carry_entry(entry, to).await?;
                }
            }
        }
        Ok(())
    }

    /// Fails when files may not be taken out of a folder: a copy of them would only leave them in
    /// both places. Between two disks the attempt to move one does not say so.
    async fn check_may_empty(&self, folder: &Path) -> Result<()> {
        let probe = mediarr_fs::temporary_beside(&folder.join("probe"));
        match self.fs.create_new(&probe).await {
            Ok(file) => {
                drop(file);
                self.fs.remove_file(&probe).await?;
            }
            Err(error)
                if matches!(
                    error.io_kind(),
                    Some(ErrorKind::PermissionDenied | ErrorKind::ReadOnlyFilesystem)
                ) =>
            {
                return Err(Error::conflict(format!(
                    "{} may not be changed, so its files cannot be moved to another folder: {error}",
                    folder.display()
                )));
            }
            // A full disk, for one, is a reason to move away from it.
            Err(error) => tracing::debug!(%error, "whether a folder may be changed is not known"),
        }
        Ok(())
    }

    async fn carry_entry(&mut self, entry: Entry, to: PathBuf) -> Result<()> {
        if mediarr_fs::is_temporary(&entry.path) {
            if let Err(error) = self.fs.remove_leftover(&entry.path, UNFINISHED_FOR).await {
                tracing::debug!(%error, "an unfinished file could not be removed");
            }
            return Ok(());
        }
        let there = self.fs.symlink_metadata(&to).await.ok();
        if entry.is_symlink {
            if there.is_some() {
                return Ok(());
            }
            return self.carry_link(entry.path, to, self.from).await;
        }
        if !entry.is_file {
            return Ok(());
        }
        let Some(before) = self.look(&entry.path).await else { return Ok(()) };
        if let Some(there) = there {
            // A link is no copy: it can lead to this very file.
            if there.is_file() && is_copy_of((there.len(), there.modified().ok()), before) {
                self.pieces.push(Piece { from: entry.path, to, state: State::Found(before) });
            }
            return Ok(());
        }
        match self.fs.rename(&entry.path, &to).await {
            Ok(()) => {
                self.pieces.push(Piece { from: entry.path, to, state: State::Moved });
                return Ok(());
            }
            Err(error) if error.io_kind() == Some(ErrorKind::CrossesDevices) => {}
            Err(error) if is_gone(&error) && !self.fs.exists(&entry.path).await => return Ok(()),
            // Without the right to take the file out of its folder, for example, a copy would
            // only leave it in both.
            Err(error) => return Err(error.into()),
        }
        match self.fs.copy(&entry.path, &to).await {
            Err(error) if is_gone(&error) && !self.fs.exists(&entry.path).await => return Ok(()),
            done => done?,
        };
        self.keep_time(&to, before).await;
        let mut piece = Piece { from: entry.path, to, state: State::Copied(Some(before)) };
        // Two mounts of one disk: it may not have room for all of the files twice.
        if self.is_one_disk().await && self.remove_original(&piece, true).await {
            piece.state = State::Moved;
        }
        self.pieces.push(piece);
        Ok(())
    }

    /// Makes a link anew at its new place. Links that lead into `folder` lead to the new folder
    /// afterwards.
    async fn carry_link(&mut self, from: PathBuf, to: PathBuf, folder: &Path) -> Result<()> {
        let state = match self.fs.copy_link(&from, &to, folder, self.to).await {
            Ok(()) => State::Copied(None),
            Err(error) if error.is_safe_mode() => return Err(error.into()),
            // Making a link takes more rights than renaming one, on Windows for example.
            Err(error) => match self.fs.rename(&from, &to).await {
                Ok(()) => State::Moved,
                Err(_) => return Err(error.into()),
            },
        };
        self.pieces.push(Piece { from, to, state });
        Ok(())
    }

    /// A copy gets the time of the original, which the settings may have made the release date.
    /// It is also what tells the copy when a move that was cut off is done again.
    async fn keep_time(&self, copy: &Path, before: Look) {
        if let Some(time) = before.1
            && let Err(error) = self.fs.set_modified(copy, time).await
        {
            tracing::debug!(file = %copy.display(), %error, "the date of a moved file could not be kept");
        }
    }

    /// Whether both folders take their space from the same disk. Volumes that share a pool of
    /// disks are told by the same free space.
    async fn is_one_disk(&mut self) -> bool {
        if let Some(known) = self.one_disk {
            return known;
        }
        let one = match (self.fs.disk_space(self.from).await, self.fs.disk_space(self.to).await) {
            (Ok(from), Ok(to)) => from.volume == to.volume || from.free == to.free,
            _ => false,
        };
        self.one_disk = Some(one);
        one
    }

    /// Deletes the original of a piece that is in the new folder, and says whether it is gone.
    /// One that was written to since it was copied stays; with `again`, its outdated copy is
    /// removed, so that it is copied anew in the next round.
    async fn remove_original(&self, piece: &Piece, again: bool) -> bool {
        let (before, is_ours) = match piece.state {
            State::Moved => return true,
            State::Copied(before) => (before, true),
            State::Found(before) => (Some(before), false),
        };
        if let Some(before) = before {
            match self.look(&piece.from).await {
                None => return true,
                Some(now) if now == before => {}
                Some(_) => {
                    if is_ours
                        && again
                        && let Err(error) = self.fs.remove_file(&piece.to).await
                        && !is_gone(&error)
                    {
                        tracing::warn!(%error, "an outdated copy could not be removed");
                    }
                    return false;
                }
            }
        }
        match self.fs.remove_file(&piece.from).await {
            Ok(()) => true,
            Err(error) if is_gone(&error) => true,
            Err(error) => {
                tracing::debug!(%error, "the original of a moved file could not be removed");
                false
            }
        }
    }

    /// Deletes the originals of what was copied and then the old folder, when nothing is left in
    /// it. What cannot be moved stays there, with a warning that names it.
    pub async fn finish(mut self) {
        if self.way != Way::ByFile {
            return;
        }
        for round in 1..=ROUNDS {
            let is_last = round == ROUNDS;
            for piece in std::mem::take(&mut self.pieces) {
                self.remove_original(&piece, !is_last).await;
            }
            let left = match self.fs.remove_empty_folders(self.from).await {
                Ok(left) => left,
                Err(error) => {
                    tracing::warn!(folder = %self.from.display(), %error, "the old folder of a title could not be removed");
                    return;
                }
            };
            // When the old folder lies in the new one, what is left is where it belongs.
            if left.is_empty() || self.from.starts_with(self.to) {
                return;
            }
            // Other programs may have put something into the old folder meanwhile.
            if !is_last {
                if let Err(error) = self.carry().await {
                    tracing::warn!(%error, "a file could not be moved to the new folder of its title");
                }
                if !self.pieces.is_empty() {
                    continue;
                }
            }
            let names: Vec<String> = left.iter().take(5).map(|path| path.display().to_string()).collect();
            tracing::warn!(
                folder = %self.from.display(), to = %self.to.display(), left = left.len(), names = names.join(", "),
                "the folder of a title was moved except for what is in use or has the name of another file there"
            );
            return;
        }
    }

    /// Puts everything back where it was.
    pub async fn undo(mut self) {
        match self.way {
            Way::SamePlace => return,
            Way::Renamed => {
                if let Err(error) = rename(self.fs, self.to, self.from).await {
                    tracing::error!(folder = %self.to.display(), %error, "a folder could not be put back where it was");
                }
            }
            Way::ByFile => {}
        }
        for piece in std::mem::take(&mut self.pieces).into_iter().rev() {
            let has_original = self.fs.symlink_metadata(&piece.from).await.is_ok();
            let done = match piece.state {
                State::Found(_) => continue,
                State::Copied(_) if has_original => self.fs.remove_file(&piece.to).await,
                State::Moved if has_original => continue,
                State::Moved | State::Copied(_) => self.move_back(&piece).await,
            };
            if let Err(error) = done
                && !is_gone(&error)
            {
                tracing::error!(file = %piece.to.display(), %error, "a file could not be put back where it was");
            }
        }
        for folder in self.made.iter().rev() {
            if let Err(error) = self.fs.remove_dir(folder).await {
                tracing::debug!(%error, "a folder made for a move could not be removed");
            }
        }
    }

    async fn move_back(&self, piece: &Piece) -> std::result::Result<(), FsError> {
        if self.fs.rename(&piece.to, &piece.from).await.is_ok() {
            return Ok(());
        }
        let before = self.look(&piece.to).await;
        self.fs.copy(&piece.to, &piece.from).await?;
        if let Some(before) = before {
            self.keep_time(&piece.from, before).await;
        }
        self.fs.remove_file(&piece.to).await
    }
}
