//! Looking at folders and clearing them away.

use std::collections::{BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::{Entry, Fs, Result};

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
    /// Lists a folder like [`Fs::read_dir`], but looks through links: an entry that is a link
    /// says `is_file` or `is_dir` according to what it leads to, and still says `is_symlink`.
    /// Links that lead to nothing that can be reached are left out.
    ///
    /// A folder behind a link can lead back to where it started; whoever goes on into folders
    /// uses [`Fs::files_below`], which ends there.
    pub async fn read_dir_through_links(&self, path: &Path) -> Result<Vec<Entry>> {
        Ok(self.look_through_links(path).await?.0)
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
}
