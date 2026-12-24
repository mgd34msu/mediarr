//! Looking at folders and clearing them away.

use std::collections::{BTreeSet, HashSet};
use std::io::ErrorKind;
use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use crate::{Entry, Fs, Mutation, Result, io};

/// How long is waited to hear where a link leads (see [`Fs::copy_link`]).
const LINK_ANSWER_TIME: Duration = Duration::from_secs(2);
/// How many links may be asked where they lead at the same time, counting those that never
/// answer.
const LINKS_ASKED: usize = 16;

/// What is in a folder, as far as one look says.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FolderState {
    /// It is not there, or it is a link that leads nowhere.
    Missing,
    /// It is there with nothing in it, not even a hidden file.
    Empty,
    /// There is something in it.
    Filled,
}

/// What the operating system tells a file or folder apart by; two paths that give the same
/// lead to the same one. Links are followed.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Identity(#[cfg(unix)] (u64, u64), #[cfg(not(unix))] PathBuf);

#[cfg(unix)]
pub(crate) fn identity(path: &Path) -> std::io::Result<Identity> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::metadata(path)?;
    Ok(Identity((meta.dev(), meta.ino())))
}

/// Where that takes an open file, the path the operating system itself gives does as well: it
/// has the upper and lower case the disk has.
#[cfg(not(unix))]
pub(crate) fn identity(path: &Path) -> std::io::Result<Identity> {
    std::fs::canonicalize(path).map(Identity)
}

/// As [`identity`], but of a link itself, not of what it leads to: that can be on a share whose
/// server is away, which would keep a question about the folder the link is in waiting.
#[cfg(unix)]
fn own_identity(path: &Path) -> std::io::Result<Identity> {
    use std::os::unix::fs::MetadataExt as _;
    let meta = std::fs::symlink_metadata(path)?;
    Ok(Identity((meta.dev(), meta.ino())))
}

/// The operating system gives the path a link leads to and not its own, so a link has none.
#[cfg(not(unix))]
fn own_identity(path: &Path) -> std::io::Result<Identity> {
    if std::fs::symlink_metadata(path)?.is_symlink() {
        return Err(std::io::Error::other("a link"));
    }
    identity(path)
}

/// Whether names in `folder` that differ only in upper and lower case are one name. Asks for
/// something that is in the folder by its name with the case turned around, or for the folder
/// itself when it is empty. When there is nothing to ask for, the answer is what is usual on
/// the system.
fn ignores_case(folder: &Path) -> bool {
    let turned = |name: &str| -> String {
        name.chars()
            .flat_map(|c| {
                if c.is_lowercase() {
                    c.to_uppercase().collect::<Vec<_>>()
                } else {
                    c.to_lowercase().collect()
                }
            })
            .collect()
    };
    let inside =
        std::fs::read_dir(folder).into_iter().flatten().flatten().take(100).map(|entry| entry.path());
    // The folder above speaks for this one only when it is on the same disk.
    let on_the_disk_above = |folder: &Path| {
        folder.parent().is_some_and(|above| {
            crate::volume_of(above).is_ok_and(|disk| crate::volume_of(folder).is_ok_and(|own| own == disk))
        })
    };
    let itself = on_the_disk_above(folder).then(|| folder.to_path_buf());
    for path in inside.chain(itself) {
        let Some(name) = path.file_name().and_then(|name| name.to_str()) else { continue };
        let other = turned(name);
        if other == name {
            continue;
        }
        // One that cannot be asked, or is gone by now, says nothing; the next one is asked.
        if let Ok(own) = own_identity(&path) {
            return own_identity(&path.with_file_name(other)).is_ok_and(|found| found == own);
        }
    }
    cfg!(any(windows, target_os = "macos"))
}

/// See [`Fs::is_one_place`].
fn one_place(a: &Path, b: &Path) -> bool {
    if a == b {
        return true;
    }
    match (identity(a), identity(b)) {
        (Ok(a), Ok(b)) => return a == b,
        // Only one of them is there: the disk does not find it under the other name.
        (Ok(_), Err(e)) | (Err(e), Ok(_)) if e.kind() == ErrorKind::NotFound => return false,
        _ => {}
    }
    // Neither is there yet. They would be one if their folders are and take the names for one.
    let (Some(folder_a), Some(folder_b)) = (a.parent(), b.parent()) else { return false };
    let (Some(name_a), Some(name_b)) = (a.file_name(), b.file_name()) else { return false };
    if !one_place(folder_a, folder_b) {
        return false;
    }
    if name_a == name_b {
        return true;
    }
    let lower = |name: &std::ffi::OsStr| name.to_string_lossy().to_lowercase();
    lower(name_a) == lower(name_b)
        && a.ancestors().skip(1).find(|folder| folder.is_dir()).is_some_and(ignores_case)
}

/// `base` followed by `rest`, without the separator that joining an empty path adds.
pub(crate) fn onto(base: &Path, rest: &Path) -> PathBuf {
    if rest.as_os_str().is_empty() { base.to_path_buf() } else { base.join(rest) }
}

/// The path without `.` and `..`, on paper: links are not looked at.
fn tidy(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for part in path.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop();
            }
            other => out.push(other.as_os_str()),
        }
    }
    out
}

/// Whether the relative path `path`, walked from the folder `start`, never leaves the folder
/// `folder` on the way. Such a path means the same in a copy of the folder.
fn stays_inside(start: &Path, path: &Path, folder: &Path) -> bool {
    let mut at = start.to_path_buf();
    at.starts_with(folder)
        && path.components().all(|part| {
            match part {
                Component::CurDir => {}
                Component::ParentDir => {
                    at.pop();
                }
                other => at.push(other.as_os_str()),
            }
            at.starts_with(folder)
        })
}

/// Where a link leads.
enum LeadsTo {
    /// Into the folder that was asked about, to this place in it.
    Inside(PathBuf),
    /// To this place outside the folder.
    Elsewhere(PathBuf),
}

/// See [`Fs::leads_to`].
fn leads_to(whole: &Path, folder: &Path) -> LeadsTo {
    // The first part of the path that is in the folder counts, and the rest stays as it is
    // written: what follows can be another link of the folder, which is made anew as well.
    let mut walked = PathBuf::new();
    let mut parts = whole.components();
    while let Some(part) = parts.next() {
        walked.push(part.as_os_str());
        let rest = parts.as_path();
        if let Ok(inside) = real(&walked).strip_prefix(folder)
            && stays_inside(&folder.join(inside), rest, folder)
        {
            return LeadsTo::Inside(onto(inside, rest));
        }
    }
    // On paper `..` leads back to the folder above. Behind a link it leads elsewhere.
    let tidied = tidy(whole);
    let end = real(whole);
    LeadsTo::Elsewhere(if real(&tidied) == end { tidied } else { end })
}

/// See [`Fs::real_path`].
fn real(path: &Path) -> PathBuf {
    // Also through a link that leads to something that is not there.
    let followed = crate::resolve(path).unwrap_or_else(|_| path.to_path_buf());
    for there in followed.ancestors() {
        // The operating system writes a path in one way only; on Windows that is not the way
        // it is usually written.
        if let (Ok(real), Ok(rest)) = (std::fs::canonicalize(there), followed.strip_prefix(there)) {
            return onto(&real, rest);
        }
    }
    followed
}

/// A link in a folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Link {
    /// The link itself, without links in the folders above it.
    pub path: PathBuf,
    /// The place it names, as a whole path. Whether anything is there, and whether it is a link
    /// again, was not looked at.
    pub written: PathBuf,
}

/// What [`Fs::files_below`] found.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FilesBelow {
    /// Every file, and every link that leads to a file, sorted. Below a link to a folder, the
    /// paths go through the link, so that all of them start with the folder that was asked for.
    pub files: Vec<PathBuf>,
    /// Links that lead to nothing that can be reached at the moment, sorted. The disk they
    /// lead to may only be away: a file that is recorded under such a path, or below it, is
    /// not known to be gone.
    pub dead_links: Vec<PathBuf>,
}

impl Fs {
    /// Whether a folder is missing, empty or filled. Reads one entry at most, so it costs the
    /// same for a folder of any size.
    ///
    /// Fails when that cannot be said: the folder may not be read, it is not a folder, or the
    /// disk or share gives an error. A share that is away can look missing, empty or
    /// unreadable, and can also keep the caller waiting: this call has no time limit of its
    /// own.
    pub async fn folder_state(&self, path: &Path) -> Result<FolderState> {
        let folder = path.to_path_buf();
        tokio::task::spawn_blocking(move || match std::fs::read_dir(folder) {
            Ok(mut entries) => match entries.next() {
                None => Ok(FolderState::Empty),
                Some(Ok(_)) => Ok(FolderState::Filled),
                Some(Err(e)) => Err(e),
            },
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(FolderState::Missing),
            Err(e) => Err(e),
        })
        .await
        .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
        .map_err(io("read_dir", path))
    }

    /// Lists a folder like [`Fs::read_dir`], but looks through links: an entry that is a link
    /// says `is_file` or `is_dir` according to what it leads to, and still says `is_symlink`.
    /// Links that lead to nothing that can be reached are left out.
    ///
    /// A folder behind a link can lead back to where it started; whoever goes on into folders
    /// uses [`Fs::files_below`], which ends there.
    pub async fn read_dir_through_links(&self, path: &Path) -> Result<Vec<Entry>> {
        Ok(self.look_through_links(path).await?.0)
    }

    /// The links directly in a folder. Nothing they lead to is asked, so this has an answer also
    /// when that is on a share whose server is away.
    pub async fn links_in(&self, folder: &Path) -> Result<Vec<Link>> {
        // `..` in a link starts from where the folder that holds it really is.
        let holder = self.real_path(folder).await;
        let mut links = Vec::new();
        for entry in self.read_dir(&holder).await?.into_iter().filter(|entry| entry.is_symlink) {
            let written = match self.read_link(&entry.path).await {
                Ok(written) => tidy(&holder.join(written)),
                Err(error) => {
                    tracing::debug!(%error, "a link cannot be read");
                    entry.path.clone()
                }
            };
            links.push(Link { path: entry.path, written });
        }
        Ok(links)
    }

    /// The entries of a folder as [`Fs::read_dir_through_links`] gives them, and the links that
    /// lead nowhere.
    async fn look_through_links(&self, path: &Path) -> Result<(Vec<Entry>, Vec<PathBuf>)> {
        let mut entries = self.read_dir(path).await?;
        let mut dead = Vec::new();
        for entry in entries.iter_mut().filter(|entry| entry.is_symlink) {
            match self.metadata(&entry.path).await {
                Ok(meta) => {
                    entry.is_dir = meta.is_dir();
                    entry.is_file = meta.is_file();
                }
                Err(error) => {
                    tracing::debug!(%error, "a link leads nowhere");
                    dead.push(entry.path.clone());
                }
            }
        }
        if !dead.is_empty() {
            entries.retain(|entry| !dead.contains(&entry.path));
        }
        Ok((entries, dead))
    }

    /// Every file in a folder and in the folders below it, looking through links to files and
    /// to folders. `enter` is asked for the name of every folder below, and says whether to go
    /// into it.
    ///
    /// Every folder is visited once, however many links lead to it: by its own path when it
    /// has one here, else by the first link in the order of names. A link to a folder that the
    /// link itself or `folder` lies in is not followed, because it leads round in a circle and
    /// past everything beside it.
    ///
    /// Fails when a folder cannot be read, because a list with a part missing looks as if the
    /// files there were gone.
    pub async fn files_below(&self, folder: &Path, enter: fn(&str) -> bool) -> Result<FilesBelow> {
        let mut found = FilesBelow::default();
        let top = self.canonicalize(folder).await?;
        // Real paths of the folders visited or waiting to be.
        let mut seen = HashSet::from([top.clone()]);
        // Folders to read, by the path they are reached by and their real path.
        let mut waiting = vec![(folder.to_path_buf(), top.clone())];
        // Links to folders, with the real path of the folder that holds each. They wait until
        // nothing else does, so that a folder is listed by its own path where it has one.
        let mut links: BTreeSet<(PathBuf, PathBuf)> = BTreeSet::new();
        loop {
            let Some((path, real)) = waiting.pop() else {
                let Some((path, holder)) = links.pop_first() else { break };
                match self.canonicalize(&path).await {
                    Ok(real) => {
                        let circle = holder.starts_with(&real) || top.starts_with(&real);
                        if !circle && seen.insert(real.clone()) {
                            waiting.push((path, real));
                        }
                    }
                    Err(_) => found.dead_links.push(path),
                }
                continue;
            };
            let (entries, dead) = self.look_through_links(&path).await?;
            found.dead_links.extend(dead);
            for entry in entries {
                if entry.is_file {
                    found.files.push(entry.path);
                } else if entry.is_dir && enter(&entry.file_name.to_string_lossy()) {
                    if entry.is_symlink {
                        links.insert((entry.path, real.clone()));
                    } else {
                        let real = real.join(&entry.file_name);
                        if seen.insert(real.clone()) {
                            waiting.push((entry.path, real));
                        }
                    }
                }
            }
        }
        found.files.sort();
        found.dead_links.sort();
        Ok(found)
    }

    /// Removes a folder and the folders in it, from the inside out, each only when it is empty.
    /// Says what is left, sorted: files, links, and folders that could not be removed. When
    /// nothing is left, the folder is gone.
    ///
    /// Nothing that holds data is ever deleted, also not what is put into a folder while this
    /// runs. That is what tells it from [`Fs::remove_dir_all`], and why it is the way to clear
    /// a folder after its files were moved away. Links are not followed and not removed: when
    /// `path` itself is a link, it is what is left.
    ///
    /// A folder that is not there counts as removed. Fails only when safe mode does not allow
    /// it; then nothing was removed.
    pub async fn remove_empty_folders(&self, path: &Path) -> Result<Vec<PathBuf>> {
        // Without a trailing separator, with which a link would be looked through.
        let top: PathBuf = path.components().collect();
        self.check_entry(Mutation::RemoveDir, &top)?;
        // Every folder comes after the one it is in.
        let mut folders = vec![top.clone()];
        let mut left = BTreeSet::new();
        // Folders that something is left in, which are not tried.
        let mut filled: HashSet<PathBuf> = HashSet::new();
        let mut keep = |what: PathBuf, filled: &mut HashSet<PathBuf>| {
            for folder in what.ancestors().skip(1).take_while(|folder| folder.starts_with(&top)) {
                if !filled.insert(folder.to_path_buf()) {
                    break;
                }
            }
            left.insert(what);
        };
        match self.symlink_metadata(&top).await {
            Ok(meta) if meta.is_dir() => {}
            Err(e) if e.io_kind() == Some(ErrorKind::NotFound) => return Ok(Vec::new()),
            _ => return Ok(vec![top]),
        }
        let mut next = 0;
        while let Some(folder) = folders.get(next).cloned() {
            next += 1;
            match self.read_dir(&folder).await {
                Ok(entries) => {
                    for entry in entries {
                        if entry.is_dir {
                            folders.push(entry.path);
                        } else {
                            keep(entry.path, &mut filled);
                        }
                    }
                }
                Err(e) if e.io_kind() == Some(ErrorKind::NotFound) => {}
                Err(error) => {
                    tracing::warn!(%error, "a folder could not be cleared away");
                    keep(folder, &mut filled);
                }
            }
        }
        for folder in folders.into_iter().rev() {
            if filled.contains(&folder) {
                continue;
            }
            match self.remove_dir(&folder).await {
                Ok(()) => {}
                Err(e) if e.is_safe_mode() => return Err(e),
                Err(e) if e.io_kind() == Some(ErrorKind::NotFound) => {}
                Err(error) => {
                    // Something was put into it since, or it may not be removed: a place where
                    // a disk is mounted, for example.
                    tracing::debug!(%error, "a folder could not be removed");
                    keep(folder, &mut filled);
                }
            }
        }
        Ok(left.into_iter().collect())
    }

    /// Where a path leads once every link in it is followed. Unlike [`Fs::canonicalize`] this
    /// has an answer for a path that does not exist: what there is of it is followed, and the
    /// rest is as written. So the answers for two paths can be compared whether or not
    /// anything is there. Has no time limit of its own.
    pub async fn real_path(&self, path: &Path) -> PathBuf {
        let asked = path.to_path_buf();
        tokio::task::spawn_blocking(move || real(&asked)).await.unwrap_or_else(|_| path.to_path_buf())
    }

    /// What tells the file or folder at `path` from every other: equal for two paths exactly
    /// when they lead to the same one, by a link or through another mount. Has no time limit
    /// of its own.
    pub async fn identity(&self, path: &Path) -> Result<Identity> {
        let asked = path.to_path_buf();
        tokio::task::spawn_blocking(move || identity(&asked))
            .await
            .unwrap_or_else(|e| Err(std::io::Error::other(e.to_string())))
            .map_err(io("stat", path))
    }

    /// Whether two paths are one file or folder on disk. Paths that differ only in upper and
    /// lower case are one where the disk makes no difference between them, whether or not
    /// anything is there yet. Has no time limit of its own.
    pub async fn is_one_place(&self, a: &Path, b: &Path) -> bool {
        let (a, b) = (a.to_path_buf(), b.to_path_buf());
        tokio::task::spawn_blocking(move || one_place(&a, &b)).await.unwrap_or(false)
    }

    /// Makes the link that is at `link` anew at `to`, for a folder `from_folder` whose contents
    /// are moved to `to_folder` file by file. The link at `link` stays.
    ///
    /// The new link leads to the same place as the old one: a relative link that leads out of
    /// the folder becomes a whole path. When that place is in the folder itself, by whatever
    /// way the link goes there, the new link leads to where it is moved to. A link that leads
    /// nowhere is made anew as well.
    pub async fn copy_link(
        &self,
        link: &Path,
        to: &Path,
        from_folder: &Path,
        to_folder: &Path,
    ) -> Result<()> {
        let written = self.read_link(link).await?;
        // `..` in a link starts from where the folder that holds it really is.
        let holder = self.real_path(link.parent().unwrap_or(from_folder)).await;
        let from_folder = self.real_path(from_folder).await;
        let target = if written.is_relative() && stays_inside(&holder, &written, &from_folder) {
            written
        } else {
            let whole = holder.join(&written);
            match self.leads_to(&whole, &from_folder).await {
                LeadsTo::Inside(place) => onto(to_folder, &place),
                LeadsTo::Elsewhere(place) if written.is_relative() => place,
                LeadsTo::Elsewhere(_) => written,
            }
        };
        self.symlink(&target, to).await
    }

    /// Where a link leads that was written as the path `whole`, seen from the folder `folder`,
    /// a path without links.
    ///
    /// The link may lead to a share whose server is away. That one is not waited for: what is
    /// in the folder, which is being read at this moment, answers at once. Without an answer
    /// the path is taken as it is written.
    async fn leads_to(&self, whole: &Path, folder: &Path) -> LeadsTo {
        static ASKING: tokio::sync::Semaphore = tokio::sync::Semaphore::const_new(LINKS_ASKED);
        let on_paper = tidy(whole);
        let on_paper = match on_paper.strip_prefix(folder) {
            Ok(inside) => LeadsTo::Inside(inside.to_path_buf()),
            Err(_) => LeadsTo::Elsewhere(on_paper),
        };
        // All used up by links that got no answer; more would only use up the threads.
        let Ok(asking) = ASKING.try_acquire() else { return on_paper };
        let (whole, folder) = (whole.to_path_buf(), folder.to_path_buf());
        let question = tokio::task::spawn_blocking(move || {
            let _asking = asking;
            leads_to(&whole, &folder)
        });
        match tokio::time::timeout(LINK_ANSWER_TIME, question).await {
            Ok(Ok(answer)) => answer,
            _ => on_paper,
        }
    }
}
