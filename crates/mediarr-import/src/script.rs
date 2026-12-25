//! What goes with an import script (upstream's `ImportScriptService`) besides running it: the
//! old files are out of its way while it runs, what it says on its output is read, and what it
//! did is undone when the import is not finished.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

use mediarr_core::files::{MediaFile, join_path, relative_to};
use mediarr_core::media::library::Version;
use mediarr_core::{Error, Result};
use mediarr_fs::{Fs, FsError};
use mediarr_releases::ReleaseKind;
use serde::{Deserialize, Serialize};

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

/// The folder in the data directory for the notes of imports with a script.
const NOTES: &str = "import-scripts";

/// For how long nothing was written to a file that a script is done with.
const AT_REST_FOR: Duration = Duration::from_secs(30);

/// Where a file that is replaced lay while the script ran.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
enum Old {
    SetAside,
    InItsPlace,
    /// It was gone from the disk before.
    Missing,
}

/// What is noted of an import with a script until its file is recorded, one for each version. A
/// script puts the file at its final place itself. When Mediarr is stopped meanwhile, what lies
/// there does not say whether it is half a copy, or a second film somebody put there: the note
/// says that it came from the script, and what to undo.
#[derive(Debug, Serialize, Deserialize)]
pub struct Note {
    source: PathBuf,
    /// The place the script was told, below the folder of the version, which can be moved.
    destination: String,
    /// Nothing was there when the script began, so what is there later came from it.
    was_free: bool,
    /// The records of the files that are replaced.
    replaced: Vec<(i64, Old)>,
    /// The file the script made, below the folder of the version, once the script was done.
    made: Option<String>,
}

impl Note {
    /// Says that the script is done and where its file is.
    pub fn done(&mut self, version: &Version, file: &Path) {
        self.made = Some(relative_to(&version.path, file).unwrap_or_else(|| self.destination.clone()));
    }

    /// The places at which the script can have made files.
    async fn places(&self, fs: &Fs, version: &Version, replaced: &[MediaFile]) -> Vec<PathBuf> {
        let destination = PathBuf::from(join_path(&version.path, &self.destination));
        let mut out: Vec<PathBuf> =
            self.made.iter().map(|made| PathBuf::from(join_path(&version.path, made))).collect();
        for file in replaced {
            let path = PathBuf::from(&file.path);
            if is_in_the_way(&path, &destination) && fs.symlink_metadata(&aside(file)).await.is_ok() {
                out.push(path);
            }
        }
        if self.was_free {
            out.push(destination);
        }
        out
    }
}

/// Whether a script may still be writing a file.
async fn may_be_written(fs: &Fs, path: &Path) -> bool {
    let Some(written) = fs.metadata(path).await.ok().and_then(|meta| meta.modified().ok()) else {
        return false;
    };
    // The clock of a file server can be ahead.
    let since = SystemTime::now().duration_since(written).unwrap_or_else(|ahead| ahead.duration());
    since < AT_REST_FOR
}

/// Whether a script that is told `destination` may write to `path`: the same place, or the same
/// name with another ending, for a script that makes another container of the file.
///
/// Upper and lower case count as one, as they do for some disks.
fn is_in_the_way(path: &Path, destination: &Path) -> bool {
    let bare = |path: &Path| path.with_extension("").to_string_lossy().to_lowercase();
    bare(path) == bare(destination)
}

/// Puts those of the files to be replaced aside that are in the way of the script, which is to
/// make a file for `version` out of `source` at the place `relative` below its folder.
pub async fn set_aside(
    fs: &Fs,
    version: &Version,
    replaced: &[MediaFile],
    source: &Path,
    relative: &str,
) -> Result<Note> {
    let destination = PathBuf::from(join_path(&version.path, relative));
    let mut lies = Vec::new();
    for (nth, file) in replaced.iter().enumerate() {
        let (path, aside) = (Path::new(&file.path), aside(file));
        if fs.symlink_metadata(path).await.is_err() {
            lies.push((file.id, Old::Missing));
            continue;
        }
        if !is_in_the_way(path, &destination) {
            lies.push((file.id, Old::InItsPlace));
            continue;
        }
        lies.push((file.id, Old::SetAside));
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
    Ok(Note {
        source: source.to_path_buf(),
        destination: relative.to_string(),
        was_free: is_gone(fs, &destination).await,
        replaced: lies,
        made: None,
    })
}

/// A free name beside a file for what a script put in its place. No scan takes it for a video
/// or a track, and nothing deletes it.
async fn name_for_leftover(fs: &Fs, path: &Path, id: i64) -> PathBuf {
    let ending = path.extension().map(|e| format!(".{}", e.to_string_lossy())).unwrap_or_default();
    let mut name = path.with_file_name(format!("left-by-import-script-{id}{ending}~"));
    let mut number = 1;
    while fs.symlink_metadata(&name).await.is_ok() {
        number += 1;
        name = path.with_file_name(format!("left-by-import-script-{id}-{number}{ending}~"));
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
        let leftover = name_for_leftover(fs, path, file.id).await;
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
/// was. What cannot go back, and the others, stay under another name: any of them can be all
/// there is, but must not be in the way of the next import.
async fn take_back(fs: &Fs, source: &Path, made: &[PathBuf], version_id: i64) {
    let is_copied = is_original_there(fs, source, made).await;
    let mut is_back = false;
    for made in made {
        if fs.symlink_metadata(made).await.is_err() {
            continue;
        }
        if is_copied || !is_back {
            is_back = true;
            let undone =
                if is_copied { fs.remove_file(made).await } else { move_back(fs, made, source).await };
            let Err(error) = undone else { continue };
            tracing::warn!(file = %made.display(), %error, "a file whose import failed could not be taken back");
        }
        let leftover = name_for_leftover(fs, made, version_id).await;
        match fs.rename(made, &leftover).await {
            Ok(()) => tracing::warn!(
                file = %made.display(), now = %leftover.display(),
                "a file that an import script made stays under another name"
            ),
            Err(error) => {
                tracing::warn!(file = %made.display(), %error, "a file of an import script is in the way")
            }
        }
    }
}

/// Whether a script left the original where it was. A link in its place to where the script
/// moved it is not the original.
async fn is_original_there(fs: &Fs, source: &Path, made: &[PathBuf]) -> bool {
    let is_link =
        |path: PathBuf| async move { fs.symlink_metadata(&path).await.is_ok_and(|meta| meta.is_symlink()) };
    if is_link(source.to_path_buf()).await {
        let Ok(original) = fs.identity(source).await else { return false };
        for made in made {
            if !is_link(made.clone()).await && fs.identity(made).await.is_ok_and(|made| made == original) {
                return false;
            }
        }
    }
    fs.exists(source).await
}

/// Moves a file back to where it was, also to another disk.
async fn move_back(fs: &Fs, made: &Path, source: &Path) -> std::result::Result<(), FsError> {
    // A script can have removed the folder of the download once that was empty. More than that is
    // not made anew: the disk may be away.
    if let Some(folder) = source.parent().filter(|folder| !folder.as_os_str().is_empty())
        && !fs.exists(folder).await
    {
        fs.create_dir(folder).await?;
    }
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
    fn place_of_note(&self, version_id: i64) -> PathBuf {
        self.core().fs().app_data().join(NOTES).join(format!("{version_id}.json"))
    }

    /// Writes down how far an import with a script is.
    pub(crate) async fn write_note(&self, version_id: i64, note: &Note) -> Result<()> {
        let fs = self.core().fs();
        fs.create_dir_all(&fs.app_data().join(NOTES)).await?;
        let text = serde_json::to_vec(note).map_err(|e| Error::Internal(e.to_string()))?;
        Ok(fs.write_atomic(&self.place_of_note(version_id), text).await?)
    }

    /// Removes the note of an import that is over, and says whether it is gone.
    pub(crate) async fn remove_note(&self, version_id: i64) -> bool {
        match self.core().fs().remove_file(&self.place_of_note(version_id)).await {
            Err(error) if error.io_kind() != Some(ErrorKind::NotFound) => {
                tracing::warn!(%error, "the note of an import with a script could not be removed");
                false
            }
            _ => true,
        }
    }

    /// Undoes what a script did when the import cannot be finished, and gives the files that were
    /// set aside their names back. A part of a file at the script's destination would be in the way
    /// of every later import, or be taken for the whole.
    pub(crate) async fn undo_script(&self, version: &Version, note: &Note, replaced: &[MediaFile]) {
        let fs = self.core().fs();
        take_back(fs, &note.source, &note.places(fs, version, replaced).await, version.id).await;
        // While there is a note, a file that was set aside and has its name again would pass for
        // the script's.
        if self.remove_note(version.id).await {
            for file in replaced {
                give_name_back(fs, file).await;
            }
        }
    }

    /// Undoes an import with a script that Mediarr was stopped in, so that it can be done again.
    /// Once the script was done and the old files are gone, its file is the one the version has,
    /// and stays. Says why it has to wait, if so. The caller has the turn of the title, and the
    /// folder of the version is there.
    pub(crate) async fn recover_from_script(&self, version: &Version) -> Result<Option<String>> {
        let fs = self.core().fs();
        let Ok(text) = fs.read_to_string(&self.place_of_note(version.id)).await else { return Ok(None) };
        let Ok(note) = serde_json::from_str::<Note>(&text) else {
            self.remove_note(version.id).await;
            return Ok(None);
        };
        // No file can be put back then, and without the note nobody would know later that one has to be.
        if fs.safe_mode() {
            return Ok(Some(
                "Mediarr was stopped during an import with a script; that is put right once it runs without safe \
                 mode"
                    .to_string(),
            ));
        }
        let recorded = self.core().files().of_version(version.id).await?;
        let (mut left, mut gone, mut has_name_back) = (Vec::new(), Vec::new(), false);
        for file in &recorded {
            let Some((_, lay)) = note.replaced.iter().find(|(id, _)| *id == file.id) else { continue };
            let is_left = match lay {
                Old::SetAside => !is_gone(fs, &aside(file)).await,
                Old::InItsPlace => !is_gone(fs, Path::new(&file.path)).await,
                Old::Missing => false,
            };
            if is_left {
                left.push(file.clone());
            } else {
                // The old files are only deleted once the script is done.
                has_name_back |= *lay == Old::SetAside && note.made.is_none();
                gone.push(file);
            }
        }
        let places = note.places(fs, version, &left).await;
        let is_new = |file: &&MediaFile| !note.replaced.iter().any(|(id, _)| *id == file.id);
        let is_recorded =
            recorded.iter().filter(is_new).any(|file| places.iter().any(|at| at == Path::new(&file.path)));
        if is_recorded || has_name_back {
            self.remove_note(version.id).await;
            return Ok(None);
        }
        if note.made.is_some() && left.is_empty() {
            // One can have had the very name of the new file, which must not be taken for it.
            for file in gone {
                self.core().files().remove(file.id).await?;
            }
            self.remove_note(version.id).await;
            return Ok(None);
        }
        if note.made.is_none() {
            for place in &places {
                if may_be_written(fs, place).await {
                    return Ok(Some(format!(
                        "Mediarr was stopped during an import with a script, which may still be writing {}; \
                         what became of it is looked at half a minute after the last change",
                        place.display()
                    )));
                }
            }
        }
        tracing::warn!(
            file = %note.source.display(), folder = %version.path,
            "Mediarr was stopped during an import with a script; the import is undone and can be done again"
        );
        self.undo_script(version, &note, &left).await;
        Ok(None)
    }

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
