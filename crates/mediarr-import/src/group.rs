//! Media types whose files are told apart together, not one by one: the tracks of an
//! album are matched to a release as a whole (upstream Lidarr's `IdentificationService`),
//! and the decisions about the album hold for every file of it.
//!
//! A media type that works this way registers a [`GroupImport`] beside its
//! [`crate::MediaImport`]. Before files are imported, scanned or offered for a manual import,
//! the pipeline hands each group of them (the files of one title that lie in one folder, or in
//! the folders of one album's discs) to it, and takes the items it says each file holds and the
//! decisions it made. Files of one folder whose tags name several albums are handed over one
//! album at a time.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock};
use std::time::Duration;

use mediarr_core::Core;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, TitleDetail, Version};
use mediarr_core::media_info::{MediaAnalyzer, MediaInfo};
use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_fs::Program;
use mediarr_releases::ReleaseKind;
use mediarr_releases::quality::QualityModel;
use regex::Regex;
use serde_json::Value;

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

    /// The folder below the version's for a file with these items when the files of its group
    /// cannot keep their names among those of all others (the album's, and in it the disc's).
    fn folder_apart(&self, _detail: &TitleDetail, _items: &[i64]) -> Option<String> {
        None
    }
}

/// The number of a disc at the end of an album's title in the tags: `Night (Disc 2)`.
static DISC_IN_TITLE: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)(?:^|[\W_])(?:dis[ck]|cd)[\W_]*\d{1,3}[)\]}\s]*$").ok());

/// What the tags of an audio file say of the album it is of; empty where they say nothing.
#[derive(Debug, Clone, Default)]
struct AlbumTags {
    /// Whose album it is.
    album_artist: Option<String>,
    /// Who plays on the track.
    artist: Option<String>,
    /// The title as it is compared: letters and digits in lower case, without a disc number.
    album: String,
    release_group: String,
    release: String,
}

/// The title of an album as it is compared.
fn as_compared(title: &str) -> String {
    let bare = DISC_IN_TITLE.as_ref().map(|disc| disc.replace(title, ""));
    let bare = bare.filter(|bare| !bare.trim().is_empty());
    let title = bare.as_deref().unwrap_or(title).to_lowercase();
    let letters: String = title.chars().filter(|c| c.is_alphanumeric()).collect();
    // A title of signs only keeps them.
    if letters.is_empty() { title } else { letters }
}

/// Those of the tags ffprobe reports, of the file or of its audio stream (Ogg keeps them there).
fn album_tags(probe: &Value) -> AlbumTags {
    let streams = probe.get("streams").and_then(Value::as_array);
    let places = probe.get("format").into_iter().chain(streams.into_iter().flatten());
    let mut out = AlbumTags::default();
    for (key, value) in places.filter_map(|p| p.get("tags")?.as_object()).flatten() {
        // Each format writes the names its own way: `MUSICBRAINZ_ALBUMID`, `MusicBrainz Album Id`.
        let key: String = key.chars().filter(|c| c.is_alphanumeric()).collect::<String>().to_lowercase();
        let Some(value) = value.as_str().map(str::trim).filter(|v| !v.is_empty()) else { continue };
        match key.as_str() {
            "album" => out.album = as_compared(value),
            "musicbrainzreleasegroupid" => out.release_group = value.to_lowercase(),
            "musicbrainzalbumid" => out.release = value.to_lowercase(),
            "albumartist" => out.album_artist = Some(value.to_string()),
            "artist" => out.artist = Some(value.to_string()),
            _ => {}
        }
    }
    out
}

/// The changes of single characters that turn one text into the other.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.iter().enumerate() {
        let mut left_above = row[0];
        row[0] = i + 1;
        for (j, cb) in b.iter().enumerate() {
            let above = row[j + 1];
            row[j + 1] = (left_above + usize::from(ca != cb)).min(above + 1).min(row[j] + 1);
            left_above = above;
        }
    }
    row[b.len()]
}

/// Whether two titles are one with a typing mistake. Numbers must agree: `Vol. 1` and `Vol. 2`
/// are two albums.
fn alike(a: &str, b: &str) -> bool {
    let numbers = |text: &str| text.chars().filter(char::is_ascii_digit).collect::<String>();
    let (x, y): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    numbers(a) == numbers(b) && distance(&x, &y) * 10 < x.len().max(y.len())
}

/// Whether the files are of one album, as far as their tags say: they name no two releases by
/// their ids, and at most a few odd titles stand among many, which are mistakes (upstream
/// Lidarr's `LooksLikeSingleRelease`).
fn one_album(tags: &[AlbumTags]) -> bool {
    let ids = |of: fn(&AlbumTags) -> &str| {
        tags.iter().map(of).filter(|id| !id.is_empty()).collect::<HashSet<_>>().len()
    };
    if ids(|t| &t.release_group) > 1 || ids(|t| &t.release) > 1 {
        return false;
    }
    let mut titles: HashMap<&str, usize> = HashMap::new();
    for title in tags.iter().map(|t| t.album.as_str()).filter(|t| !t.is_empty()) {
        *titles.entry(title).or_default() += 1;
    }
    let total: usize = titles.values().sum();
    let Some((&common, &count)) = titles.iter().max_by_key(|(title, count)| (**count, **title)) else {
        return true;
    };
    let (mut distinct, mut of_common) = (titles.len(), count);
    for (title, count) in titles.iter().filter(|(title, _)| **title != common) {
        if alike(common, title) {
            distinct -= 1;
            of_common += count;
        }
    }
    distinct <= 1 || (distinct * 4 <= total && of_common * 4 >= total * 3)
}

/// The places of the files of each album: all of them together unless their tags say otherwise.
fn albums_apart(tags: &[AlbumTags]) -> Vec<Vec<usize>> {
    if one_album(tags) {
        return vec![(0..tags.len()).collect()];
    }
    let mut titles: Vec<&str> = Vec::new();
    let mut parts: Vec<Vec<usize>> = Vec::new();
    for (place, file) in tags.iter().enumerate() {
        match titles.iter().position(|title| *title == file.album) {
            Some(part) => parts[part].push(place),
            None => {
                titles.push(&file.album);
                parts.push(vec![place]);
            }
        }
    }
    parts
}

/// A group import that is given the files of one album at a time. A folder can hold several, such
/// as an artist's own folder while files are not renamed, and as one group only the files of the
/// album most of them name would be found.
pub(crate) struct ByAlbum {
    core: Core,
    inner: Arc<dyn GroupImport>,
}

impl ByAlbum {
    pub(crate) fn new(core: Core, inner: Arc<dyn GroupImport>) -> Self {
        Self { core, inner }
    }
}

/// What the tags of each file say, as ffprobe reads them. Without it nothing is known, and the
/// folder alone says what belongs together.
async fn tags_of(core: &Core, files: impl Iterator<Item = &Path>) -> Vec<AlbumTags> {
    let settings = core.settings().get::<MediaManagementSettings>();
    let Some(ffprobe) = MediaAnalyzer::locate(&settings.ffprobe_path) else { return Vec::new() };
    let mut out = Vec::new();
    for file in files {
        let asked = Program::new()
            .args(["-v", "error", "-print_format", "json", "-show_entries", "format_tags:stream_tags"])
            .arg(file.as_os_str())
            .timeout(Duration::from_secs(60));
        let tags = match core.fs().run_reader(&ffprobe, asked).await {
            Ok(answer) => serde_json::from_slice(&answer.stdout).map(|p| album_tags(&p)).unwrap_or_default(),
            Err(error) => {
                tracing::debug!(file = %file.display(), %error, "the tags could not be read");
                AlbumTags::default()
            }
        };
        out.push(tags);
    }
    out
}

/// Whom the tags of a file name as its artist, whose album it is before who plays on the track.
pub(crate) async fn artists_of(core: &Core, file: &Path) -> Vec<String> {
    let tags = tags_of(core, std::iter::once(file)).await.pop().unwrap_or_default();
    tags.album_artist.into_iter().chain(tags.artist).collect()
}

/// Whether the tags of a file name an album, and it is none of `album`: an album and its releases,
/// which have names and ids of their own.
pub(crate) async fn names_another(core: &Core, file: &Path, album: &[&Item]) -> bool {
    let tags = tags_of(core, std::iter::once(file)).await.pop().unwrap_or_default();
    let is_named = |item: &&Item| {
        let id = item.foreign_id.as_deref().unwrap_or_default().to_lowercase();
        (!id.is_empty() && (id == tags.release_group || id == tags.release))
            || alike(&as_compared(&item.name), &tags.album)
    };
    !tags.album.is_empty() && !album.iter().any(is_named)
}

#[async_trait::async_trait]
impl GroupImport for ByAlbum {
    async fn identify(
        &self,
        detail: &TitleDetail,
        version: &Version,
        files: &[LocalFile],
        items_given: &[i64],
        context: GroupContext,
    ) -> Vec<Identified> {
        // The albums (the items without a parent) a person or the grab named. When that is one,
        // the files are matched within it together, whatever their tags say.
        let top = |id: &i64| {
            let mut item = detail.items.iter().find(|i| i.id == *id)?;
            while let Some(above) = item.parent_id.and_then(|id| detail.items.iter().find(|i| i.id == id)) {
                item = above;
            }
            Some(item.id)
        };
        let named: HashSet<i64> = items_given.iter().filter_map(top).collect();
        let parts = if named.len() == 1 || files.len() < 2 {
            Vec::new()
        } else {
            albums_apart(&tags_of(&self.core, files.iter().map(|file| file.path.as_path())).await)
        };
        if parts.len() < 2 {
            return self.inner.identify(detail, version, files, items_given, context).await;
        }
        let mut out: Vec<Identified> =
            files.iter().map(|_| Identified::unknown("The file could not be matched")).collect();
        for part in parts {
            let album: Vec<LocalFile> = part.iter().map(|&place| files[place].clone()).collect();
            let found = self.inner.identify(detail, version, &album, items_given, context).await;
            for (place, found) in part.into_iter().zip(found) {
                out[place] = found;
            }
        }
        out
    }

    async fn accepted(&self, detail: &TitleDetail, version: &Version, items: &[i64]) {
        self.inner.accepted(detail, version, items).await;
    }

    async fn imported(&self, file: &MediaFile, new: bool) {
        self.inner.imported(file, new).await;
    }

    fn folder_apart(&self, detail: &TitleDetail, items: &[i64]) -> Option<String> {
        self.inner.folder_apart(detail, items)
    }
}

/// The folder of one disc of an album, such as `CD1`, `Disc 2` or `Stone Garden (Disk 02)`:
/// what comes before the number, without the word for the disc, and what follows it (upstream's
/// `MultiDiscMarkers`). More than three digits are a year or a catalogue number.
static DISC_FOLDER: LazyLock<Option<Regex>> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:(.*[\W_]))?(?:dis[ck]|cd)[\W_]*\d{1,3}(\D.*)?$").ok());

/// What is in brackets in the name of a folder, such as a year or a format.
static IN_BRACKETS: LazyLock<Option<Regex>> = LazyLock::new(|| Regex::new(r"\([^()]*\)|\[[^\[\]]*\]").ok());

/// For a folder that holds one disc of an album, the name of the album in front of the disc's
/// number, which can be empty, and whether another name follows the number: that of the disc,
/// or of an album in a box of several.
pub(crate) fn disc_folder(name: &str) -> Option<(String, bool)> {
    let found = DISC_FOLDER.as_ref()?.captures(name)?;
    let part = |number| found.get(number).map(|m| m.as_str()).unwrap_or_default();
    let album = part(1).trim_end_matches(|c: char| !c.is_alphanumeric() && c != ')' && c != ']');
    let rest = IN_BRACKETS.as_ref()?.replace_all(part(2), "");
    Some((album.to_string(), rest.chars().any(char::is_alphanumeric)))
}

/// The folder a file is grouped by: its own, or one name for the folders of all discs that lie
/// side by side. Those whose discs have names of their own can be albums of a box, and each is a
/// group by itself.
pub(crate) fn group_folder(path: &Path) -> PathBuf {
    let Some(folder) = path.parent() else { return PathBuf::new() };
    let disc = folder.file_name().and_then(|name| disc_folder(&name.to_string_lossy()));
    match (folder.parent(), disc) {
        (Some(above), Some((album, false))) => above.join(format!("{} disc", album.to_lowercase())),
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
        && disc_folder(&own).is_some_and(|(album, has_name)| album.is_empty() && !has_name);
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
