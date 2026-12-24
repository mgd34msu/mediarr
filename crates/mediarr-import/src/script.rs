//! What goes with an import script (upstream's `ImportScriptService`) besides running it: the
//! old files are out of its way while it runs, and what it says on its output is read.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use mediarr_core::files::{MediaFile, relative_to};
use mediarr_core::media::library::Version;
use mediarr_core::{Error, Result};
use mediarr_fs::{Fs, FsError};
use mediarr_releases::ReleaseKind;

use crate::local::is_media;
use crate::pipeline::Pipeline;
use crate::scan::is_gone;
use crate::transfer::Transferred;

/// How the script left the file.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Status {
    /// It is in the library; the script did not say more.
    #[default]
    Unsaid,
    MoveComplete,
    /// It is in the library and is to get the name the naming settings give it.
    RenameRequested,
    /// It is where it was, and Mediarr is to put it in place itself.
    DeferMove,
}

/// What a script says, a line each, in the words Sonarr and Radarr read.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct Says {
    pub status: Status,
    /// The files it made of the one it was given.
    pub media_files: Vec<PathBuf>,
    /// Files that belong to it, such as subtitles the script took out of it.
    pub extra_files: Vec<PathBuf>,
    /// What lies beside the file in the download is not to be imported.
    pub leave_extras: bool,
}

/// Reads what a script wrote to its output.
pub fn read(output: &str) -> Says {
    let mut says = Says::default();
    for line in output.lines().map(str::trim) {
        let after = |word: &str| line.strip_prefix(word).map(str::trim).filter(|rest| !rest.is_empty());
        if let Some(path) = after("[MediaFile]") {
            says.media_files.push(PathBuf::from(path));
        } else if let Some(path) = after("[ExtraFile]") {
            says.extra_files.push(PathBuf::from(path));
        } else if line == "[PreventExtraImport]" {
            says.leave_extras = true;
        } else {
            match after("[MoveStatus]") {
                Some("DeferMove") => says.status = Status::DeferMove,
                Some("MoveComplete") => says.status = Status::MoveComplete,
                Some("RenameRequested") => says.status = Status::RenameRequested,
                _ => {}
            }
        }
    }
    says
}

/// What a script did with a file.
#[derive(Debug)]
pub struct Done {
    pub how: Transferred,
    /// Where the file is now.
    pub file: PathBuf,
    pub rename: bool,
    pub extra_files: Vec<PathBuf>,
    pub leave_extras: bool,
}

/// Where a file lies while a script puts another in its place: beside it, under a name that
/// says which record it has, so that a scan can give it its name back if Mediarr is stopped
/// before the script is done.
pub fn aside(file: &MediaFile) -> PathBuf {
    Path::new(&file.path).with_file_name(format!(".mediarr-replaced-{}~", file.id))
}

/// Whether a script that is told `destination` may write to `path`: the same place, or the same
/// name with another ending, for a script that makes another container of the file.
///
/// Upper and lower case count as one, as they do for some disks.
fn is_in_the_way(path: &Path, destination: &Path) -> bool {
    let bare = |path: &Path| path.with_extension("").to_string_lossy().to_lowercase();
    bare(path) == bare(destination)
}

/// Puts those of the files to be replaced aside that are in the way of the script. Says whether
/// nothing is at its destination then, so that what is there later came from the script.
pub async fn set_aside(fs: &Fs, replaced: &[MediaFile], destination: &Path) -> Result<bool> {
    for (nth, file) in replaced.iter().enumerate() {
        let (path, aside) = (Path::new(&file.path), aside(file));
        if !is_in_the_way(path, destination) || fs.symlink_metadata(path).await.is_err() {
            continue;
        }
        // What lies aside already is the recorded file itself, and a rename would replace it.
        let done = if is_gone(fs, &aside).await {
            fs.rename(path, &aside).await.map_err(Error::from)
        } else {
            Err(Error::conflict(format!(
                "{} was set aside as {} before and could not be given its name back",
                path.display(),
                aside.display()
            )))
        };
        if let Err(error) = done {
            for file in &replaced[..nth] {
                give_name_back(fs, file).await;
            }
            return Err(error);
        }
    }
    Ok(is_gone(fs, destination).await)
}

/// Undoes what a script did with `source` when the import cannot be finished, and gives the files
/// that were set aside their names back. The script made the file it `named`, if any, and what
/// lies at its destination if nothing was there before (`was_free`). A part of a file there
/// would be in the way of every later import, or be taken for the whole.
pub async fn put_back(
    fs: &Fs,
    replaced: &[MediaFile],
    source: &Path,
    destination: &Path,
    was_free: bool,
    named: Option<&Path>,
) {
    let mut made: Vec<&Path> = named.into_iter().collect();
    if was_free {
        made.push(destination);
    }
    for file in replaced {
        let path = Path::new(&file.path);
        if is_in_the_way(path, destination) && fs.symlink_metadata(&aside(file)).await.is_ok() {
            made.push(path);
        }
    }
    take_back(fs, source, &made).await;
    for file in replaced {
        give_name_back(fs, file).await;
    }
}

/// A free name beside a file for what a script put in its place. No scan takes it for a video
/// or a track, and nothing deletes it.
async fn name_for_leftover(fs: &Fs, file: &MediaFile) -> PathBuf {
    let path = Path::new(&file.path);
    let ending = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut name = path.with_file_name(format!("left-by-import-script-{}{ending}~", file.id));
    let mut number = 1;
    while fs.symlink_metadata(&name).await.is_ok() {
        number += 1;
        name = path.with_file_name(format!("left-by-import-script-{}-{number}{ending}~", file.id));
    }
    name
}

/// Gives a file its name back if it was set aside. What a script left at that name is put out of
/// the way and stays: it can be half a file, or all there is of the new one.
async fn give_name_back(fs: &Fs, file: &MediaFile) {
    let (aside, path) = (aside(file), Path::new(&file.path));
    if fs.symlink_metadata(&aside).await.is_err() {
        return;
    }
    if !is_gone(fs, path).await {
        let leftover = name_for_leftover(fs, file).await;
        if let Err(error) = fs.rename(path, &leftover).await {
            tracing::error!(
                file = %file.path, lies = %aside.display(), %error,
                "a file was set aside for a script, and what the script left at its name could not be put out of the way"
            );
            return;
        }
        tracing::warn!(
            file = %file.path, now = %leftover.display(),
            "what an import script left in the place of a file of the library was put beside it"
        );
    }
    match fs.rename(&aside, path).await {
        Ok(()) => {
            tracing::info!(file = %file.path, "a file that was set aside for a script has its name again")
        }
        Err(error) => tracing::error!(
            file = %file.path, lies = %aside.display(), %error,
            "a file that was set aside could not be given its name back; the next scan tries again"
        ),
    }
}

/// Takes back what a script made of `source`. A script that copied left the original where it
/// was, and its copies are removed. Otherwise the first of `made` goes to where the original
/// was, and the others stay: any of them can be all there is.
async fn take_back(fs: &Fs, source: &Path, made: &[&Path]) {
    let is_copied = is_original_there(fs, source, made).await;
    let mut is_back = false;
    for made in made {
        if fs.symlink_metadata(made).await.is_err() {
            continue;
        }
        if !is_copied && is_back {
            tracing::warn!(file = %made.display(), "a file that an import script made of one that is gone stays");
            continue;
        }
        is_back = true;
        let undone = if is_copied { fs.remove_file(made).await } else { move_back(fs, made, source).await };
        if let Err(error) = undone {
            tracing::warn!(file = %made.display(), %error, "a file whose import failed could not be taken back");
        }
    }
}

/// Whether a script left the original where it was. A link in its place to where the script
/// moved it is not the original.
async fn is_original_there(fs: &Fs, source: &Path, made: &[&Path]) -> bool {
    let is_link = |path| async move { fs.symlink_metadata(path).await.is_ok_and(|meta| meta.is_symlink()) };
    if is_link(source).await {
        let Ok(original) = fs.identity(source).await else { return false };
        for made in made {
            if !is_link(made).await && fs.identity(made).await.is_ok_and(|made| made == original) {
                return false;
            }
        }
    }
    fs.exists(source).await
}

/// Moves a file back to where it was, also to another disk.
async fn move_back(fs: &Fs, made: &Path, source: &Path) -> std::result::Result<(), FsError> {
    match fs.rename(made, source).await {
        Err(error) if error.io_kind() == Some(ErrorKind::CrossesDevices) => {}
        done => return done,
    }
    // A copy would go to where a link leads.
    if fs.symlink_metadata(source).await.is_ok() {
        fs.remove_file(source).await?;
    }
    fs.copy(made, source).await?;
    fs.remove_file(made).await
}

impl Pipeline {
    /// Gives recorded files their names back that were set aside for an import script when
    /// Mediarr was stopped. The caller has the turn of the title.
    pub(crate) async fn recover_set_aside(&self, recorded: &[MediaFile]) {
        for file in recorded {
            give_name_back(self.core().fs(), file).await;
        }
    }

    /// The file a script made, which is the one at `destination` unless it names another. What
    /// cannot be the file of the version is refused and left where it is.
    pub(crate) async fn made_by_script(
        &self,
        kind: ReleaseKind,
        version: &Version,
        replaced: &[MediaFile],
        destination: &Path,
        named: &[PathBuf],
    ) -> Result<PathBuf> {
        let fs = self.core().fs();
        let is_file =
            |path: PathBuf| async move { fs.metadata(&path).await.is_ok_and(|meta| meta.is_file()) };
        let refused = |path: &Path, why: &str| {
            Err(Error::invalid(format!(
                "the import script names {} as the media file, {why}",
                path.display()
            )))
        };
        let made = match named {
            [] if is_file(destination.to_path_buf()).await => return Ok(destination.to_path_buf()),
            [] => {
                return Err(Error::invalid("the import script did not put the file at its destination"));
            }
            [made] => made,
            [first, second, ..] => {
                return refused(first, &format!("and {} as well; there can be one only", second.display()));
            }
        };
        if !is_media(kind, made) {
            return refused(made, "which has not the ending of one");
        }
        if !is_file(made.clone()).await {
            return refused(made, "which is not there");
        }
        let inside = !made.components().any(|part| part == std::path::Component::ParentDir)
            && relative_to(&version.path, made).is_some();
        if !inside {
            return refused(made, &format!("which is not in {}", version.path));
        }
        let recorded = self.core().files().of_version(version.id).await?;
        let of_another =
            |file: &MediaFile| Path::new(&file.path) == made && !replaced.iter().any(|old| old.id == file.id);
        if recorded.iter().any(of_another) {
            return refused(made, "which is recorded in the library as something else");
        }
        Ok(made.clone())
    }

    /// The name a file made by a script gets from the naming settings, when it asked for one. A
    /// file that cannot be given it keeps the name it has.
    pub(crate) async fn name_made_file(&self, root: &Path, made: PathBuf, wanted: &Path) -> PathBuf {
        let fs = self.core().fs();
        if made == wanted {
            return made;
        }
        if fs.symlink_metadata(wanted).await.is_ok() && !crate::moving::is_respelling(fs, &made, wanted).await
        {
            tracing::warn!(file = %made.display(), to = %wanted.display(), "a file was not renamed: the new name is taken");
            return made;
        }
        if let Some(folder) = wanted.parent()
            && let Err(error) = crate::transfer::ensure_folder(fs, &self.settings(), root, folder).await
        {
            tracing::warn!(%error, "the folder of a renamed file could not be created");
            return made;
        }
        match crate::moving::rename_file(fs, &made, wanted).await {
            Ok(()) => wanted.to_path_buf(),
            Err(error) => {
                tracing::warn!(file = %made.display(), %error, "a file could not be renamed");
                made
            }
        }
    }
}
