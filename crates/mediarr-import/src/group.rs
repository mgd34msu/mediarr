//! Media types whose files are told apart together, not one by one: the tracks of an
//! album are matched to a release as a whole (upstream Lidarr's `IdentificationService`),
//! and the decisions about the album hold for every file of it.
//!
//! A media type that works this way registers a [`GroupImport`] beside its
//! [`crate::MediaImport`]. Before files are imported, scanned or offered for a manual import,
//! the pipeline hands each group of them (the files of one title that lie in one folder, or in
//! the folders of one album's discs) to it, and takes the items it says each file holds and the
//! decisions it made.

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{TitleDetail, Version};
use mediarr_core::media_info::MediaInfo;
use mediarr_releases::ReleaseKind;
use mediarr_releases::quality::QualityModel;
use regex::Regex;

use crate::local::{LocalFile, Rejection};

/// What a group import found out about one file.
#[derive(Debug, Clone)]
pub struct Identified {
    /// The items the file holds, or why it could not be told.
    pub items: Result<Vec<i64>, String>,
    /// Decisions about the file, besides those every file gets.
    pub rejections: Vec<Rejection>,
    /// The quality read from inside the file, when its name says none.
    pub quality: Option<QualityModel>,
    /// What is in the file, when media analysis did not say.
    pub media_info: Option<MediaInfo>,
}

impl Identified {
    pub fn unknown(reason: impl Into<String>) -> Self {
        Self { items: Err(reason.into()), rejections: Vec::new(), quality: None, media_info: None }
    }
}

/// How the files of one group came.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GroupContext {
    /// Files of a download being imported, not files already in the library.
    pub new_download: bool,
    /// A person chose the title, and may have chosen the items.
    pub manual: bool,
}

#[async_trait::async_trait]
pub trait GroupImport: Send + Sync + 'static {
    /// The items each of `files` holds, taken together, with the decisions about them; one
    /// answer per file, in their order. `items_given` are items a person or the grab named
    /// (an album), which the files are matched within.
    async fn identify(
        &self,
        detail: &TitleDetail,
        version: &Version,
        files: &[LocalFile],
        items_given: &[i64],
        context: GroupContext,
    ) -> Vec<Identified>;

    /// The files of a group with these items are about to be imported: what they are of
    /// becomes the wanted one (an album's release).
    async fn accepted(&self, _detail: &TitleDetail, _version: &Version, _items: &[i64]) {}

    /// A file was put in the library, by import or by a scan.
    async fn imported(&self, _file: &MediaFile, _new: bool) {}
}

/// The name of a folder with one disc of an album, such as `CD1`, `Disc 02` or
/// `Album (Disc 2)`, up to its number (upstream's `TrackGroupingService`). More than three
/// digits are a year or a catalogue number.
static DISC_FOLDER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^(?P<text>.*(?:dis[ck]|cd))[\W_]*\d{1,3}[)\]}\s]*$").ok());

/// What the name of a disc's folder says before the number: the same for all discs of an album.
fn before_disc_number(folder: &str) -> Option<String> {
    let found = DISC_FOLDER.as_ref()?.captures(folder)?;
    Some(found.name("text")?.as_str().to_lowercase())
}

/// The folder a file is grouped by: its own, or one name for the folders of all discs that lie
/// side by side.
fn group_folder(path: &Path) -> PathBuf {
    let Some(folder) = path.parent() else { return PathBuf::new() };
    let disc = folder.file_name().and_then(|name| before_disc_number(&name.to_string_lossy()));
    match (folder.parent(), disc) {
        (Some(above), Some(text)) => above.join(text),
        _ => folder.to_path_buf(),
    }
}

/// The name of the folder a file came in, which often says what it is. A folder of music that is
/// named for its disc and nothing else says neither the artist nor the album, so the one above
/// it counts. With `below`, only folders inside that one do.
pub fn source_folder_name(kind: ReleaseKind, path: &Path, below: Option<&Path>) -> Option<String> {
    let name = |folder: &Path| {
        let inside = below.is_none_or(|top| folder != top && folder.starts_with(top));
        folder.file_name().filter(|_| inside).map(|n| n.to_string_lossy().into_owned())
    };
    let folder = path.parent()?;
    let own = name(folder)?;
    let only_disc = kind == ReleaseKind::Music
        && before_disc_number(&own).is_some_and(|text| {
            matches!(text.trim_start_matches(|c: char| !c.is_alphanumeric()), "cd" | "disc" | "disk")
        });
    if only_disc { folder.parent().and_then(name) } else { Some(own) }
}

/// Files grouped by title, version and the folder they lie in, keeping their order inside a
/// group. The folders of the discs of one album count as one.
pub fn groups<T>(
    entries: Vec<(i64, Option<i64>, PathBuf, T)>,
) -> BTreeMap<(i64, Option<i64>, PathBuf), Vec<T>> {
    let mut out: BTreeMap<(i64, Option<i64>, PathBuf), Vec<T>> = BTreeMap::new();
    for (title, version, path, value) in entries {
        out.entry((title, version, group_folder(&path))).or_default().push(value);
    }
    out
}
