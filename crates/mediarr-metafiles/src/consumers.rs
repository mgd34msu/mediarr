//! The writers: what each is called, what it can be set to, which files it names and what
//! goes into them (upstream's `XbmcMetadata`, `MediaBrowserMetadata`, `RoksboxMetadata`,
//! `WdtvMetadata` and `PlexMetadata`), for movies and for series.

use std::path::Path;

use mediarr_core::files::MediaFile;
use mediarr_core::media_info::MediaInfo;
use serde::Deserialize;
use serde_json::Value;

use crate::MetadataKind;
use crate::facts::{Contents, Facts, GroupFacts, ItemFacts, sort_title};
use crate::fields::{Field, FieldOption, Section, defaults};
use crate::xml::El;

/// A metadata writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Consumer {
    Xbmc,
    MediaBrowser,
    Roksbox,
    Wdtv,
    Plex,
}

/// What a writer wants written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The path below the version's folder.
    pub relative_path: String,
    pub contents: String,
}

/// A picture a writer wants beside the media files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePlan {
    /// The path below the version's folder.
    pub relative_path: String,
    pub url: String,
}

/// What an image or metadata file is, among the files a writer made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRole {
    /// A file of one media file, named after it.
    PerMediaFile,
    /// A file of the whole version.
    PerVersion,
}

/// Extensions of the files that belong to one media file.
const PER_FILE: [&str; 3] = ["nfo", "xml", "metathumb"];

/// The files that describe a whole series, whatever their extension.
const TITLE_FILES: [&str; 4] = ["tvshow.nfo", ".plexmatch", "artist.nfo", "album.nfo"];

/// Whether a metadata file with this extension is one of a single media file.
pub fn role_of_extension(extension: &str) -> FileRole {
    if PER_FILE.contains(&extension.to_ascii_lowercase().as_str()) {
        FileRole::PerMediaFile
    } else {
        FileRole::PerVersion
    }
}

/// Whether the file at this path below the version's folder is one of a single media file:
/// what its extension says, but for the files of a whole series and Kodi's episode thumbnails.
pub fn role_of(relative: &str) -> FileRole {
    let name = relative.rsplit('/').next().unwrap_or(relative).to_ascii_lowercase();
    if TITLE_FILES.contains(&name.as_str()) {
        return FileRole::PerVersion;
    }
    if name.ends_with("-thumb.jpg") || name.ends_with("-thumb.png") {
        return FileRole::PerMediaFile;
    }
    let extension =
        Path::new(&name).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    role_of_extension(&extension)
}

/// Where a file that was written for one media file belongs when that one is at
/// `media_relative`: beside it, under its name. `None` for the names that stand for the folder.
pub fn named_after(relative: &str, media_relative: &str) -> Option<String> {
    let name = Path::new(relative.rsplit('/').next().unwrap_or(relative));
    let extension = name.extension()?.to_string_lossy().into_owned();
    let stem = name.file_stem()?.to_string_lossy().into_owned();
    if stem.eq_ignore_ascii_case("movie") && matches!(extension.as_str(), "nfo" | "xml") {
        return None;
    }
    let thumb = if is_image(&extension) && stem.ends_with("-thumb") { "-thumb" } else { "" };
    let media = Path::new(media_relative).with_extension("");
    Some(format!("{}{thumb}.{extension}", media.to_string_lossy()))
}

/// Whether a file with this extension is a picture rather than a file of text.
pub fn is_image(extension: &str) -> bool {
    matches!(extension.to_ascii_lowercase().as_str(), "jpg" | "jpeg" | "png" | "webp" | "metathumb")
}

const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("de", "German"),
    ("it", "Italian"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("ja", "Japanese"),
    ("is", "Icelandic"),
    ("zh", "Chinese"),
    ("ru", "Russian"),
    ("pl", "Polish"),
    ("vi", "Vietnamese"),
    ("sv", "Swedish"),
    ("no", "Norwegian"),
    ("fi", "Finnish"),
    ("tr", "Turkish"),
    ("pt", "Portuguese"),
    ("el", "Greek"),
    ("ko", "Korean"),
    ("hu", "Hungarian"),
    ("he", "Hebrew"),
    ("lt", "Lithuanian"),
    ("cs", "Czech"),
    ("hi", "Hindi"),
    ("ro", "Romanian"),
    ("th", "Thai"),
    ("bg", "Bulgarian"),
    ("pt-BR", "Portuguese (Brazil)"),
    ("ar", "Arabic"),
    ("uk", "Ukrainian"),
    ("fa", "Persian"),
    ("bn", "Bengali"),
    ("sk", "Slovak"),
    ("lv", "Latvian"),
    ("es-419", "Spanish (Latino)"),
    ("ca", "Catalan"),
    ("hr", "Croatian"),
    ("sr", "Serbian"),
    ("bs", "Bosnian"),
    ("et", "Estonian"),
    ("ta", "Tamil"),
    ("id", "Indonesian"),
    ("te", "Telugu"),
    ("mk", "Macedonian"),
    ("sl", "Slovenian"),
    ("ml", "Malayalam"),
    ("kn", "Kannada"),
    ("sq", "Albanian"),
    ("af", "Afrikaans"),
    ("mr", "Marathi"),
    ("tl", "Tagalog"),
    ("ur", "Urdu"),
    ("rm", "Romansh"),
    ("mn", "Mongolian"),
    ("ka", "Georgian"),
    ("ga", "Irish"),
];

fn language_options() -> Vec<FieldOption> {
    std::iter::once(("original", "Original"))
        .chain(LANGUAGES.iter().copied())
        .map(|(value, label)| FieldOption { value: value.into(), label: label.into() })
        .collect()
}

fn change_extension(path: &str, extension: &str) -> String {
    match path.rfind('.') {
        Some(dot) if path[dot..].find('/').is_none() && dot > path.rfind('/').map_or(0, |s| s + 1) => {
            format!("{}.{extension}", &path[..dot])
        }
        _ => format!("{path}.{extension}"),
    }
}

fn directory_of(path: &str) -> &str {
    path.rfind('/').map_or("", |slash| &path[..slash])
}

fn in_directory(directory: &str, name: &str) -> String {
    if directory.is_empty() { name.to_string() } else { format!("{directory}/{name}") }
}

fn extension_of(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .filter(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png" | "webp"))
        .unwrap_or_else(|| "jpg".into())
}

fn flag(settings: &Value, key: &str, default: bool) -> bool {
    settings.get(key).and_then(Value::as_bool).unwrap_or(default)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct XbmcSettings {
    movie_metadata: bool,
    use_movie_nfo: bool,
    movie_metadata_language: String,
    movie_metadata_url: bool,
    add_collection_name: bool,
    movie_images: bool,
}

impl Default for XbmcSettings {
    fn default() -> Self {
        Self {
            movie_metadata: true,
            use_movie_nfo: false,
            movie_metadata_language: "en".into(),
            movie_metadata_url: false,
            add_collection_name: true,
            movie_images: true,
        }
    }
}

fn number(value: f64) -> String {
    value.to_string()
}

impl Consumer {
    pub const ALL: [Consumer; 5] =
        [Consumer::Xbmc, Consumer::MediaBrowser, Consumer::Roksbox, Consumer::Wdtv, Consumer::Plex];

    /// The name the writer is stored under (upstream's implementation name).
    pub fn implementation(self) -> &'static str {
        match self {
            Consumer::Xbmc => "XbmcMetadata",
            Consumer::MediaBrowser => "MediaBrowserMetadata",
            Consumer::Roksbox => "RoksboxMetadata",
            Consumer::Wdtv => "WdtvMetadata",
            Consumer::Plex => "PlexMetadata",
        }
    }

    pub fn from_implementation(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.implementation() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Consumer::Xbmc => "Kodi (XBMC) / Emby",
            Consumer::MediaBrowser => "Emby (Legacy)",
            Consumer::Roksbox => "Roksbox",
            Consumer::Wdtv => "WDTV",
            Consumer::Plex => "Plex",
        }
    }

    /// A word of warning shown with the writer.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Consumer::MediaBrowser => Some(
                "Media Browser metadata is deprecated, support will be removed completely in a later version.",
            ),
            _ => None,
        }
    }

    /// The kinds of media the writer writes files for.
    pub fn kinds(self) -> &'static [MetadataKind] {
        match self {
            Consumer::Xbmc | Consumer::Roksbox | Consumer::Wdtv => {
                &[MetadataKind::Movie, MetadataKind::Series, MetadataKind::Music]
            }
            Consumer::MediaBrowser => &[MetadataKind::Movie],
            Consumer::Plex => &[MetadataKind::Series],
        }
    }

    /// The settings of the writer for the kinds of media there are.
    pub fn fields(self, kinds: &[MetadataKind]) -> Vec<Field> {
        let mut out = Vec::new();
        if kinds.contains(&MetadataKind::Movie) && self.kinds().contains(&MetadataKind::Movie) {
            out.extend(self.movie_fields());
        }
        if kinds.contains(&MetadataKind::Series) && self.kinds().contains(&MetadataKind::Series) {
            out.extend(self.series_fields());
        }
        if kinds.contains(&MetadataKind::Music) && self.kinds().contains(&MetadataKind::Music) {
            out.extend(self.music_fields());
        }
        out
    }

    /// The settings of the writer for music (upstream Lidarr's).
    fn music_fields(self) -> Vec<Field> {
        let track_metadata =
            |help: &str| Field::checkbox("trackMetadata", "Track metadata", help, Section::Metadata, true);
        let artist_images =
            |help: &str| Field::checkbox("artistImages", "Artist images", help, Section::Image, true);
        let album_images =
            |help: &str| Field::checkbox("albumImages", "Album images", help, Section::Image, true);
        match self {
            Consumer::Xbmc => vec![
                Field::checkbox("artistMetadata", "Artist metadata", "artist.nfo", Section::Metadata, true),
                Field::checkbox("albumMetadata", "Album metadata", "album.nfo", Section::Metadata, true),
                artist_images("folder.jpg, fanart.jpg and the artist's other pictures"),
                album_images("folder.jpg and discart.png in the album's folder"),
            ],
            Consumer::Roksbox => vec![
                track_metadata("Album\\filename.xml"),
                artist_images("Artist Title.jpg"),
                album_images("Album Title.jpg"),
            ],
            Consumer::Wdtv => vec![track_metadata("Album\\filename.xml")],
            Consumer::MediaBrowser | Consumer::Plex => Vec::new(),
        }
    }

    fn series_fields(self) -> Vec<Field> {
        let episode_metadata = |help: &str| {
            Field::checkbox("episodeMetadata", "Episode metadata", help, Section::Metadata, true)
        };
        let series_images =
            |help: &str| Field::checkbox("seriesImages", "Series images", help, Section::Image, true);
        let season_images =
            |help: &str| Field::checkbox("seasonImages", "Season images", help, Section::Image, true);
        let episode_images =
            |help: &str| Field::checkbox("episodeImages", "Episode images", help, Section::Image, true);
        match self {
            Consumer::Xbmc => vec![
                Field::checkbox(
                    "seriesMetadata",
                    "Series metadata",
                    "tvshow.nfo with full series metadata",
                    Section::Metadata,
                    true,
                ),
                Field::checkbox(
                    "seriesMetadataEpisodeGuide",
                    "Series metadata episode guide",
                    "Include JSON formatted episode guide element in tvshow.nfo (Requires 'Series metadata')",
                    Section::Metadata,
                    false,
                )
                .advanced(),
                Field::checkbox(
                    "seriesMetadataUrl",
                    "Series metadata URL",
                    "Include TheTVDB show URL in tvshow.nfo (can be combined with 'Series metadata')",
                    Section::Metadata,
                    false,
                )
                .advanced(),
                episode_metadata("<filename>.nfo"),
                Field::checkbox(
                    "episodeImageThumb",
                    "Episode metadata image thumbs",
                    "Include image thumb tags in <filename>.nfo (Requires 'Episode metadata')",
                    Section::Image,
                    false,
                )
                .advanced(),
                series_images("fanart.jpg, poster.jpg, banner.jpg"),
                season_images(
                    "season##-poster.jpg, season##-banner.jpg, season-specials-poster.jpg, season-specials-banner.jpg",
                ),
                episode_images("<filename>-thumb.jpg"),
            ],
            Consumer::Roksbox => vec![
                episode_metadata("Season##\\filename.xml"),
                series_images("Series Title.jpg"),
                season_images("Season ##.jpg"),
                episode_images("Season##\\filename.jpg"),
            ],
            Consumer::Wdtv => vec![
                episode_metadata("Season##\\filename.xml"),
                series_images("folder.jpg"),
                season_images("Season##\\folder.jpg"),
                episode_images("Season##\\filename.metathumb"),
            ],
            Consumer::Plex => vec![
                Field::checkbox(
                    "seriesPlexMatchFile",
                    "Series Plex match file",
                    "Creates a .plexmatch file in the series folder",
                    Section::Metadata,
                    true,
                ),
                Field::checkbox(
                    "episodeMappings",
                    "Episode mappings",
                    "Include episode mappings for all files in .plexmatch file",
                    Section::Metadata,
                    false,
                ),
            ],
            Consumer::MediaBrowser => Vec::new(),
        }
    }

    fn movie_fields(self) -> Vec<Field> {
        let metadata =
            |help: &str| Field::checkbox("movieMetadata", "Movie metadata", help, Section::Metadata, true);
        let images = |help: &str| Field::checkbox("movieImages", "Movie images", help, Section::Image, true);
        match self {
            Consumer::Xbmc => vec![
                metadata(".nfo with full movie metadata"),
                Field::checkbox(
                    "useMovieNfo",
                    "Use movie.nfo",
                    "Write metadata to movie.nfo instead of the default <movie-filename>.nfo",
                    Section::Metadata,
                    false,
                ),
                Field::select(
                    "movieMetadataLanguage",
                    "Movie metadata language",
                    "Include selected language if available in .nfo",
                    language_options(),
                    "en",
                ),
                Field::checkbox(
                    "movieMetadataUrl",
                    "Movie metadata URL",
                    "Include TMDb and IMDb movie URLs in .nfo",
                    Section::Metadata,
                    false,
                )
                .advanced(),
                Field::checkbox(
                    "addCollectionName",
                    "Movie collection name",
                    "Include collection name in .nfo",
                    Section::Metadata,
                    true,
                )
                .advanced(),
                images("poster.jpg, fanart.jpg and the other pictures of the movie"),
            ],
            Consumer::MediaBrowser => vec![metadata("movie.xml with the movie's metadata")],
            Consumer::Roksbox => {
                vec![metadata("<movie-filename>.xml with the movie's metadata"), images("<movie-folder>.jpg")]
            }
            Consumer::Wdtv => {
                vec![metadata("<movie-filename>.xml with the movie's metadata"), images("folder.jpg")]
            }
            Consumer::Plex => Vec::new(),
        }
    }

    pub fn default_settings(self, kinds: &[MetadataKind]) -> Value {
        defaults(&self.fields(kinds))
    }

    /// The path of the metadata file of a media file, when the settings ask for one.
    pub fn metadata_path(self, settings: &Value, kind: MetadataKind, media_relative: &str) -> Option<String> {
        if kind == MetadataKind::Music {
            return match self {
                Consumer::Roksbox | Consumer::Wdtv => {
                    flag(settings, "trackMetadata", true).then(|| change_extension(media_relative, "xml"))
                }
                Consumer::Xbmc | Consumer::MediaBrowser | Consumer::Plex => None,
            };
        }
        if kind == MetadataKind::Series {
            return match self {
                Consumer::Xbmc => {
                    flag(settings, "episodeMetadata", true).then(|| change_extension(media_relative, "nfo"))
                }
                Consumer::Roksbox | Consumer::Wdtv => {
                    flag(settings, "episodeMetadata", true).then(|| change_extension(media_relative, "xml"))
                }
                Consumer::MediaBrowser | Consumer::Plex => None,
            };
        }
        match self {
            Consumer::Xbmc => {
                let s: XbmcSettings = serde_json::from_value(settings.clone()).unwrap_or_default();
                if !s.movie_metadata && !s.movie_metadata_url {
                    return None;
                }
                Some(if s.use_movie_nfo {
                    in_directory(directory_of(media_relative), "movie.nfo")
                } else {
                    change_extension(media_relative, "nfo")
                })
            }
            Consumer::MediaBrowser => flag(settings, "movieMetadata", true).then(|| "movie.xml".to_string()),
            Consumer::Roksbox | Consumer::Wdtv => {
                flag(settings, "movieMetadata", true).then(|| change_extension(media_relative, "xml"))
            }
            Consumer::Plex => None,
        }
    }

    /// The language other than English that a film's information is asked in, when it is
    /// written at all: a code, or `original`.
    pub fn translation_language(self, settings: &Value) -> Option<String> {
        let settings: XbmcSettings = serde_json::from_value(settings.clone()).unwrap_or_default();
        let asked = settings.movie_metadata_language;
        let is_other = !asked.is_empty() && asked != "en";
        (self == Consumer::Xbmc && settings.movie_metadata && is_other).then_some(asked)
    }

    /// Whether what is written keeps something that was set in the file by the player.
    pub fn reads_watched(self) -> bool {
        self == Consumer::Xbmc
    }

    /// The contents of the metadata file of a media file. `items` are what the file holds
    /// (its episodes); `watched` is whether the file that is there says it was watched.
    pub fn metadata(
        self,
        settings: &Value,
        kind: MetadataKind,
        facts: &Facts,
        file: &MediaFile,
        items: &[ItemFacts],
        watched: bool,
    ) -> Option<Rendered> {
        let relative_path = self.metadata_path(settings, kind, &file.relative_path)?;
        let contents = if kind == MetadataKind::Music {
            if items.is_empty() {
                return None;
            }
            match self {
                Consumer::Roksbox => roksbox_track_contents(facts, items),
                Consumer::Wdtv => wdtv_track_contents(facts, items),
                Consumer::Xbmc | Consumer::MediaBrowser | Consumer::Plex => return None,
            }
        } else if kind == MetadataKind::Series {
            if items.is_empty() {
                return None;
            }
            match self {
                Consumer::Xbmc => xbmc_episode_contents(settings, file, items, watched),
                Consumer::Roksbox => roksbox_episode_contents(facts, items),
                Consumer::Wdtv => wdtv_episode_contents(facts, items),
                Consumer::MediaBrowser | Consumer::Plex => return None,
            }
        } else {
            match self {
                Consumer::Xbmc => xbmc_contents(settings, facts, file, watched)?,
                Consumer::MediaBrowser => emby_contents(facts),
                Consumer::Roksbox => roksbox_contents(facts),
                Consumer::Wdtv => wdtv_contents(facts),
                Consumer::Plex => return None,
            }
        };
        Some(Rendered { relative_path, contents })
    }

    /// The file that describes the whole title, beside its media files (Kodi's `tvshow.nfo`,
    /// Plex's `.plexmatch`). `media` are the media files of the version.
    pub fn title_metadata(
        self,
        settings: &Value,
        kind: MetadataKind,
        facts: &Facts,
        media: &[MediaFile],
        contents: &Contents,
    ) -> Option<Rendered> {
        if kind == MetadataKind::Music {
            if self != Consumer::Xbmc || !flag(settings, "artistMetadata", true) {
                return None;
            }
            return Some(Rendered {
                relative_path: "artist.nfo".into(),
                contents: xbmc_artist_contents(facts),
            });
        }
        if kind != MetadataKind::Series {
            return None;
        }
        let contents = match self {
            Consumer::Xbmc => xbmc_series_contents(settings, facts)?,
            Consumer::Plex => plex_match_contents(settings, facts, media, contents)?,
            _ => return None,
        };
        let relative_path = if self == Consumer::Plex { ".plexmatch" } else { "tvshow.nfo" };
        Some(Rendered { relative_path: relative_path.into(), contents })
    }

    /// The files that describe each group of a title, in the group's folder (Kodi's
    /// `album.nfo` of each album of an artist).
    pub fn group_metadata(
        self,
        settings: &Value,
        kind: MetadataKind,
        facts: &Facts,
        contents: &Contents,
    ) -> Vec<Rendered> {
        if kind != MetadataKind::Music || self != Consumer::Xbmc || !flag(settings, "albumMetadata", true) {
            return Vec::new();
        }
        contents
            .groups
            .iter()
            .filter_map(|group| {
                let folder = group.folder.as_deref().filter(|f| !f.is_empty())?;
                Some(Rendered {
                    relative_path: in_directory(folder, "album.nfo"),
                    contents: xbmc_album_contents(facts, group),
                })
            })
            .collect()
    }

    /// The pictures of one media file, named after it (an episode's thumbnail).
    pub fn file_images(
        self,
        settings: &Value,
        kind: MetadataKind,
        file: &MediaFile,
        items: &[ItemFacts],
    ) -> Vec<ImagePlan> {
        if kind != MetadataKind::Series || !flag(settings, "episodeImages", true) {
            return Vec::new();
        }
        let Some(url) = items.first().and_then(|item| item.screenshot.clone()) else { return Vec::new() };
        let relative_path = match self {
            Consumer::Xbmc => {
                let stem = match file.relative_path.rfind('.') {
                    Some(dot) if dot > file.relative_path.rfind('/').map_or(0, |s| s + 1) => {
                        &file.relative_path[..dot]
                    }
                    _ => file.relative_path.as_str(),
                };
                format!("{stem}-thumb.jpg")
            }
            Consumer::Roksbox => change_extension(&file.relative_path, "jpg"),
            Consumer::Wdtv => change_extension(&file.relative_path, "metathumb"),
            Consumer::MediaBrowser | Consumer::Plex => return Vec::new(),
        };
        vec![ImagePlan { relative_path, url }]
    }

    /// The pictures the writer wants in the version's folder; `folder_name` is the name of
    /// that folder.
    pub fn images(
        self,
        settings: &Value,
        kind: MetadataKind,
        facts: &Facts,
        folder_name: &str,
        contents: &Contents,
    ) -> Vec<ImagePlan> {
        if kind == MetadataKind::Series {
            return self.series_images(settings, facts, folder_name, contents);
        }
        if kind == MetadataKind::Music {
            return self.music_images(settings, facts, folder_name, contents);
        }
        match self {
            Consumer::Xbmc => {
                if !flag(settings, "movieImages", true) {
                    return Vec::new();
                }
                XBMC_PICTURES
                    .iter()
                    .filter_map(|(kind, name)| {
                        let picture = facts.picture(kind)?;
                        Some(ImagePlan {
                            relative_path: format!("{name}.{}", extension_of(&picture.url)),
                            url: picture.url.clone(),
                        })
                    })
                    .collect()
            }
            Consumer::MediaBrowser | Consumer::Plex => Vec::new(),
            Consumer::Roksbox | Consumer::Wdtv => {
                if !flag(settings, "movieImages", true) {
                    return Vec::new();
                }
                // Only one picture is supported: the poster, or else the first there is.
                let Some(picture) = facts.picture("poster").or_else(|| facts.pictures.first()) else {
                    return Vec::new();
                };
                let name = if self == Consumer::Wdtv { "folder" } else { folder_name };
                if name.is_empty() {
                    return Vec::new();
                }
                vec![ImagePlan {
                    relative_path: format!("{name}.{}", extension_of(&picture.url)),
                    url: picture.url.clone(),
                }]
            }
        }
    }
}

impl Consumer {
    /// The pictures of an artist and its albums (upstream Lidarr's `ArtistImages` and
    /// `AlbumImages`).
    fn music_images(
        self,
        settings: &Value,
        facts: &Facts,
        folder_name: &str,
        contents: &Contents,
    ) -> Vec<ImagePlan> {
        let plan = |relative_path: String, url: &str| ImagePlan { relative_path, url: url.to_string() };
        let mut out = Vec::new();
        match self {
            Consumer::Xbmc => {
                if flag(settings, "artistImages", true) {
                    // A cover among them is that of an album, shown for an artist that has no
                    // picture of its own.
                    for picture in facts.pictures.iter().filter(|p| p.kind != "cover") {
                        let name = if picture.kind == "poster" { "folder" } else { picture.kind.as_str() };
                        let path = format!("{name}.{}", extension_of(&picture.url));
                        if !out.iter().any(|p: &ImagePlan| p.relative_path == path) {
                            out.push(plan(path, &picture.url));
                        }
                    }
                }
                if flag(settings, "albumImages", true) {
                    for group in &contents.groups {
                        let Some(folder) = group.folder.as_deref().filter(|f| !f.is_empty()) else {
                            continue;
                        };
                        for (kind, name) in [("cover", "folder"), ("disc", "discart")] {
                            if let Some(picture) = group.pictures.iter().find(|p| p.kind == kind) {
                                let file = format!("{name}.{}", extension_of(&picture.url));
                                out.push(plan(in_directory(folder, &file), &picture.url));
                            }
                        }
                    }
                }
            }
            Consumer::Roksbox => {
                if flag(settings, "artistImages", true)
                    && !folder_name.is_empty()
                    && let Some(picture) =
                        facts.picture("poster").or_else(|| facts.pictures.iter().find(|p| p.kind != "cover"))
                {
                    out.push(plan(format!("{folder_name}.{}", extension_of(&picture.url)), &picture.url));
                }
                if flag(settings, "albumImages", true) {
                    for group in &contents.groups {
                        let Some(folder) = group.folder.as_deref().filter(|f| !f.is_empty()) else {
                            continue;
                        };
                        let album_folder = folder.rsplit('/').next().unwrap_or(folder);
                        let Some(picture) = group
                            .pictures
                            .iter()
                            .find(|p| p.kind == "cover")
                            .or_else(|| group.pictures.first())
                        else {
                            continue;
                        };
                        let file = format!("{album_folder}.{}", extension_of(&picture.url));
                        out.push(plan(in_directory(folder, &file), &picture.url));
                    }
                }
            }
            Consumer::Wdtv | Consumer::MediaBrowser | Consumer::Plex => {}
        }
        out
    }

    fn series_images(
        self,
        settings: &Value,
        facts: &Facts,
        folder_name: &str,
        contents: &Contents,
    ) -> Vec<ImagePlan> {
        let mut out = Vec::new();
        let plan = |relative_path: String, url: &str| ImagePlan { relative_path, url: url.to_string() };
        match self {
            Consumer::Xbmc => {
                if flag(settings, "seriesImages", true) {
                    for (kind, name) in XBMC_PICTURES {
                        if let Some(picture) = facts.picture(kind) {
                            out.push(plan(format!("{name}.{}", extension_of(&picture.url)), &picture.url));
                        }
                    }
                }
                if flag(settings, "seasonImages", true) {
                    for group in &contents.groups {
                        for kind in ["poster", "banner", "fanart"] {
                            let Some(picture) = group.pictures.iter().find(|p| p.kind == kind) else {
                                continue;
                            };
                            let name = if group.number == 0 {
                                format!("season-specials-{kind}.jpg")
                            } else {
                                format!("season{:02}-{kind}.jpg", group.number)
                            };
                            out.push(plan(name, &picture.url));
                        }
                    }
                }
            }
            Consumer::Roksbox | Consumer::Wdtv => {
                if flag(settings, "seriesImages", true)
                    && let Some(picture) = facts.picture("poster").or_else(|| facts.pictures.first())
                {
                    let name = if self == Consumer::Wdtv { "folder" } else { folder_name };
                    if !name.is_empty() {
                        out.push(plan(format!("{name}.{}", extension_of(&picture.url)), &picture.url));
                    }
                }
                if flag(settings, "seasonImages", true) {
                    for group in &contents.groups {
                        // Only a season that has its own folder, named as a season's, gets one.
                        let Some(folder) = group.folder.as_deref() else { continue };
                        let folder_name = folder.rsplit('/').next().unwrap_or(folder);
                        if !SEASON_FOLDER.is_match(folder_name) {
                            continue;
                        }
                        let Some(picture) = group
                            .pictures
                            .iter()
                            .find(|p| p.kind == "poster")
                            .or_else(|| group.pictures.first())
                        else {
                            continue;
                        };
                        let name = if self == Consumer::Wdtv { "folder" } else { folder_name };
                        out.push(plan(in_directory(folder, &format!("{name}.jpg")), &picture.url));
                    }
                }
            }
            Consumer::MediaBrowser | Consumer::Plex => {}
        }
        out
    }
}

/// What Kodi calls the pictures of a title, by their kind (upstream names them after its cover
/// types).
const XBMC_PICTURES: [(&str, &str); 8] = [
    ("poster", "poster"),
    ("fanart", "fanart"),
    ("banner", "banner"),
    ("logo", "clearlogo"),
    ("clearart", "clearart"),
    ("disc", "discart"),
    ("thumb", "landscape"),
    ("screenshot", "screenshot"),
];

/// The name of a season's folder, as Roksbox and WDTV know it.
static SEASON_FOLDER: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
    regex::Regex::new(r"(?i)^(?:season (?<season>\d+))|(?<specials>specials)").expect("a fixed pattern")
});

/// Certifications Roksbox knows; any other is written as unrated.
const ROKSBOX_CERTIFICATIONS: [&str; 15] = [
    "G", "NC-17", "PG", "PG-13", "R", "UR", "UNRATED", "NR", "TV-Y", "TV-Y7", "TV-Y7-FV", "TV-G", "TV-PG",
    "TV-14", "TV-MA",
];

fn xbmc_series_contents(settings: &Value, facts: &Facts) -> Option<String> {
    let mut out = String::new();
    if flag(settings, "seriesMetadata", true) {
        let mut show = El::new("tvshow");
        show.push(El::text("title", &facts.name));
        if let Some(rating) = facts.rating {
            show.push(El::text("rating", number(rating.value)));
        }
        show.push(El::maybe("plot", facts.overview.as_ref()));
        show.push(El::maybe("mpaa", facts.certification.as_ref()));
        show.push(El::maybe("id", facts.tvdb_id.as_ref()));
        show.push(El::maybe("uniqueid", facts.tvdb_id.as_ref()).attr("type", "tvdb").attr("default", "true"));
        if let Some(imdb) = &facts.imdb_id {
            show.push(El::text("uniqueid", imdb).attr("type", "imdb"));
        }
        if let Some(tmdb) = &facts.tmdb_id {
            show.push(El::text("uniqueid", tmdb).attr("type", "tmdb"));
        }
        if let Some(tvmaze) = &facts.tvmaze_id {
            show.push(El::text("uniqueid", tvmaze).attr("type", "tvmaze"));
        }
        for genre in &facts.genres {
            show.push(El::text("genre", genre));
        }
        for tag in &facts.tags {
            show.push(El::text("tag", tag));
        }
        show.push(El::maybe("status", facts.status.as_ref()));
        if let Some(premiered) = &facts.first_aired {
            show.push(El::text("premiered", premiered));
        }
        if facts.status.as_deref().is_some_and(|s| s.eq_ignore_ascii_case("ended"))
            && let Some(ended) = &facts.last_aired
        {
            show.push(El::text("enddate", ended));
        }
        show.push(El::maybe("studio", facts.studio.as_ref()));
        for person in facts.people.iter().filter(|p| p.job.is_none() || p.character.is_some()) {
            let mut actor = El::new("actor");
            actor.push(El::text("name", &person.name));
            actor.push(El::maybe("role", person.character.as_ref()));
            if let Some(headshot) = &person.headshot {
                actor.push(El::text("thumb", headshot));
            }
            show.push(actor);
        }
        if flag(settings, "seriesMetadataEpisodeGuide", false) {
            let guide = serde_json::json!({
                "tvdb": facts.tvdb_id,
                "tvmaze": facts.tvmaze_id,
                "tvrage": Value::Null,
                "tmdb": facts.tmdb_id,
                "imdb": facts.imdb_id,
            });
            show.push(El::text("episodeguide", guide));
        }
        out.push_str(&show.document());
    }
    if flag(settings, "seriesMetadataUrl", false)
        && let Some(tvdb) = &facts.tvdb_id
    {
        if !out.is_empty() {
            out.push('\n');
        }
        out.push_str(&format!("https://www.thetvdb.com/?tab=series&id={tvdb}"));
    }
    (!out.trim().is_empty()).then_some(out)
}

fn xbmc_episode_contents(settings: &Value, file: &MediaFile, items: &[ItemFacts], watched: bool) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>");
    for episode in items {
        let mut details = El::new("episodedetails");
        details.push(El::text("title", &episode.name));
        details.push(El::text("season", episode.parent_number));
        details.push(El::text("episode", episode.number));
        details.push(El::maybe("aired", episode.air_date.as_ref()));
        details.push(El::maybe("plot", episode.overview.as_ref()));
        if episode.parent_number == 0 {
            if let Some(after) = episode.airs_after_season {
                details.push(El::text("displayafterseason", after));
            } else if let Some(before) = episode.airs_before_season {
                details.push(El::text("displayseason", before));
                details.push(El::text("displayepisode", episode.airs_before_episode.unwrap_or(-1)));
            }
        }
        details.push(
            El::maybe("uniqueid", episode.tvdb_id.as_ref()).attr("type", "tvdb").attr("default", "true"),
        );
        details.push(El::text("uniqueid", episode.id).attr("type", "mediarr"));
        match &episode.screenshot {
            None => details.push(El::new("thumb")),
            Some(url) if flag(settings, "episodeImageThumb", false) => details.push(El::text("thumb", url)),
            Some(_) => {}
        }
        details.push(El::text("watched", if watched { "true" } else { "false" }));
        if let Some(rating) = episode.rating {
            details.push(El::text("rating", number(rating.value)));
        }
        if let Some(info) = &file.media_info {
            details.push(El::new("fileinfo").with(stream_details(info)));
        }
        out.push('\n');
        out.push_str(&details.render());
    }
    out
}

fn roksbox_episode_contents(facts: &Facts, items: &[ItemFacts]) -> String {
    let actors: Vec<String> = facts
        .people
        .iter()
        .take(3)
        .map(|p| format!("{} - {}", p.name, p.character.as_deref().unwrap_or("")))
        .collect();
    let certification = facts
        .certification
        .as_deref()
        .map(str::to_ascii_uppercase)
        .filter(|c| ROKSBOX_CERTIFICATIONS.contains(&c.as_str()))
        .unwrap_or_else(|| "UNRATED".into());
    items
        .iter()
        .map(|episode| {
            El::new("video")
                .with(El::text(
                    "title",
                    format!(
                        "{} - {}x{} - {}",
                        facts.name, episode.parent_number, episode.number, episode.name
                    ),
                ))
                .with(El::maybe("year", episode.air_date.as_ref()))
                .with(El::text("genre", facts.genres.join(" / ")))
                .with(El::text("actors", actors.join(" , ")))
                .with(El::maybe("description", episode.overview.as_ref()))
                .with(El::maybe("length", facts.runtime))
                .with(El::text("mpaa", &certification))
                .render()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn wdtv_episode_contents(facts: &Facts, items: &[ItemFacts]) -> String {
    let actors: Vec<String> = facts
        .people
        .iter()
        .map(|p| format!("{} - {}", p.name, p.character.as_deref().unwrap_or("")))
        .collect();
    items
        .iter()
        .map(|episode| {
            El::new("details")
                .with(El::text("id", facts.id))
                .with(El::text(
                    "title",
                    format!(
                        "{} - {}x{:02} - {}",
                        facts.name, episode.parent_number, episode.number, episode.name
                    ),
                ))
                .with(El::text("series_name", &facts.name))
                .with(El::text("episode_name", &episode.name))
                .with(El::text("season_number", format!("{:02}", episode.parent_number)))
                .with(El::text("episode_number", format!("{:02}", episode.number)))
                .with(El::maybe("firstaired", episode.air_date.as_ref()))
                .with(El::text("genre", facts.genres.join(" / ")))
                .with(El::text("actor", actors.join(" / ")))
                .with(El::maybe("overview", episode.overview.as_ref()))
                .render()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn plex_match_contents(
    settings: &Value,
    facts: &Facts,
    media: &[MediaFile],
    contents: &Contents,
) -> Option<String> {
    if !flag(settings, "seriesPlexMatchFile", true) {
        return None;
    }
    let mut out = String::new();
    out.push_str(&format!("Title: {}\n", facts.name));
    out.push_str(&format!("Year: {}\n", facts.year.map(|y| y.to_string()).unwrap_or_default()));
    out.push_str(&format!("TvdbId: {}\n", facts.tvdb_id.as_deref().unwrap_or("")));
    out.push_str(&format!("ImdbId: {}\n", facts.imdb_id.as_deref().unwrap_or("")));
    if flag(settings, "episodeMappings", false) {
        let mut files: Vec<&MediaFile> = media.iter().collect();
        files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
        for file in files {
            let items = contents.of_file(file.id);
            let Some(first) = items.first() else { continue };
            let format = if first.parent_number == 0 {
                format!("SP{:02}", first.number)
            } else {
                let numbers: Vec<String> = items.iter().map(|e| format!("E{:02}", e.number)).collect();
                format!("S{:02}{}", first.parent_number, numbers.join("-"))
            };
            out.push_str(&format!("Episode: {format}: {}\n", file.relative_path));
        }
    }
    Some(out)
}

fn xbmc_contents(settings: &Value, facts: &Facts, file: &MediaFile, watched: bool) -> Option<String> {
    let s: XbmcSettings = serde_json::from_value(settings.clone()).unwrap_or_default();
    let mut out = String::new();
    if s.movie_metadata {
        let language = if s.movie_metadata_language == "original" {
            facts.original_language.clone().unwrap_or_default()
        } else {
            s.movie_metadata_language.clone()
        };
        let translation = if language.is_empty() { None } else { facts.translation(&language) };
        let title = translation.and_then(|t| t.title.clone()).unwrap_or_else(|| facts.name.clone());
        let mut movie = El::new("movie");
        movie.push(El::text("title", &title));
        movie.push(El::maybe("originaltitle", facts.original_title.as_ref()));
        movie.push(El::text("sorttitle", sort_title(&title)));

        let rotten = facts.rotten_tomatoes.filter(|v| *v > 0.0);
        let tmdb = facts.tmdb.filter(|r| r.votes > 0);
        let imdb = facts.imdb.filter(|r| r.votes > 0);
        if tmdb.is_some() || imdb.is_some() || rotten.is_some() {
            let mut ratings = El::new("ratings");
            let mut default_set = false;
            if let Some(imdb) = imdb {
                ratings.push(
                    El::new("rating")
                        .attr("name", "imdb")
                        .attr("max", 10)
                        .attr("default", "true")
                        .with(El::text("value", number(imdb.value)))
                        .with(El::text("votes", imdb.votes)),
                );
                default_set = true;
            }
            if let Some(tmdb) = tmdb {
                let mut rating = El::new("rating").attr("name", "themoviedb").attr("max", 10);
                rating.push(El::text("value", number(tmdb.value)));
                rating.push(El::text("votes", tmdb.votes));
                if !default_set {
                    default_set = true;
                    rating.set_attr("default", "true");
                }
                ratings.push(rating);
            }
            if let Some(rotten) = rotten {
                let mut rating = El::new("rating").attr("name", "tomatometerallcritics").attr("max", 100);
                rating.push(El::text("value", number(rotten)));
                if !default_set {
                    rating.set_attr("default", "true");
                }
                ratings.push(rating);
            }
            movie.push(ratings);
        }
        if let Some(tmdb) = tmdb {
            movie.push(El::text("rating", number(tmdb.value)));
        }
        if let Some(rotten) = rotten {
            movie.push(El::text("criticrating", number(rotten)));
        }
        movie.push(El::new("userrating"));
        movie.push(El::new("top250"));
        movie.push(El::new("outline"));
        movie.push(El::maybe(
            "plot",
            translation.and_then(|t| t.overview.as_ref()).or(facts.overview.as_ref()),
        ));
        movie.push(El::new("tagline"));
        movie.push(El::maybe("runtime", facts.runtime));
        if let Some(thumb) = facts.picture("screenshot") {
            movie.push(El::text("thumb", &thumb.url));
        }
        for poster in facts.pictures_of("poster") {
            movie.push(El::text("thumb", &poster.url).attr("aspect", "poster").attr("preview", &poster.url));
        }
        let mut fanarts = facts.pictures_of("fanart").peekable();
        if fanarts.peek().is_some() {
            let mut fanart = El::new("fanart");
            for picture in fanarts {
                fanart.push(El::text("thumb", &picture.url).attr("preview", &picture.url));
            }
            movie.push(fanart);
        }
        if let Some(certification) = &facts.certification {
            movie.push(El::text("mpaa", certification));
        }
        movie.push(El::new("playcount"));
        movie.push(El::new("lastplayed"));
        movie.push(El::maybe("id", facts.tmdb_id.as_ref()));
        movie
            .push(El::maybe("uniqueid", facts.tmdb_id.as_ref()).attr("type", "tmdb").attr("default", "true"));
        if let Some(imdb) = &facts.imdb_id {
            movie.push(El::text("uniqueid", imdb).attr("type", "imdb"));
        }
        for genre in &facts.genres {
            movie.push(El::text("genre", genre));
        }
        movie.push(El::new("country"));
        if s.add_collection_name
            && let Some(name) = &facts.collection_title
        {
            let mut set = El::new("set");
            if let Some(id) = &facts.collection_tmdb_id {
                set.set_attr("tmdbcolid", id);
            }
            set.push(El::text("name", name));
            set.push(El::new("overview"));
            movie.push(set);
        }
        for tag in &facts.tags {
            movie.push(El::text("tag", tag));
        }
        movie.push(El::maybe("status", facts.status.as_ref()));
        for person in facts.people.iter().filter(|p| p.job.as_deref() == Some("Screenplay")) {
            movie.push(El::text("credits", &person.name));
        }
        for person in facts.people.iter().filter(|p| p.job.as_deref() == Some("Director")) {
            movie.push(El::text("director", &person.name));
        }
        if let Some(premiered) = &facts.in_cinemas {
            movie.push(El::text("premiered", premiered));
        }
        movie.push(El::maybe("year", facts.year));
        movie.push(El::maybe("studio", facts.studio.as_ref()));
        movie.push(El::text(
            "trailer",
            format!(
                "plugin://plugin.video.youtube/play/?video_id={}",
                facts.trailer.as_deref().unwrap_or("")
            ),
        ));
        movie.push(El::text("watched", if watched { "true" } else { "false" }));
        if let Some(info) = &file.media_info {
            movie.push(El::new("fileinfo").with(stream_details(info)));
        }
        for person in &facts.people {
            let Some(character) = &person.character else { continue };
            let mut actor = El::new("actor");
            actor.push(El::text("name", &person.name));
            actor.push(El::text("role", character));
            actor.push(El::maybe("order", person.order));
            if let Some(headshot) = &person.headshot {
                actor.push(El::text("thumb", headshot));
            }
            movie.push(actor);
        }
        out.push_str(&movie.document());
        out.push('\n');
    }
    if s.movie_metadata_url {
        if let Some(tmdb) = &facts.tmdb_id {
            out.push_str(&format!("https://www.themoviedb.org/movie/{tmdb}\n"));
        }
        if let Some(imdb) = &facts.imdb_id {
            out.push_str(&format!("https://www.imdb.com/title/{imdb}\n"));
        }
    }
    let trimmed = out.trim_matches(['\r', '\n']);
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn stream_details(info: &MediaInfo) -> El {
    let mut details = El::new("streamdetails");
    let mut video = El::new("video");
    if let (Some(width), Some(height)) = (info.width, info.height)
        && height > 0
    {
        video.push(El::text("aspect", width as f32 / height as f32));
    } else {
        video.push(El::new("aspect"));
    }
    video.push(El::maybe("bitrate", info.video_bitrate));
    video.push(El::maybe("codec", info.video_codec.as_ref()));
    video.push(El::maybe("framerate", info.video_fps.map(number)));
    video.push(El::maybe("height", info.height));
    video.push(El::maybe("scantype", info.scan_type.as_ref()));
    video.push(El::maybe("width", info.width));
    if let Some(seconds) = info.run_time.filter(|s| *s > 0.0) {
        video.push(El::text("duration", number(seconds / 60.0)));
        video.push(El::text("durationinseconds", seconds.round() as i64));
    }
    let range = info.video_dynamic_range_type.as_deref().unwrap_or("");
    let upper = range.to_ascii_uppercase();
    if upper.contains("DV") || upper.contains("DOLBY") {
        video.push(El::text("hdrtype", "dolbyvision"));
    } else if upper.contains("HDR10") || upper.contains("PQ10") || upper == "HDR" {
        video.push(El::text("hdrtype", "hdr10"));
    } else if upper.contains("HLG") {
        video.push(El::text("hdrtype", "hlg"));
    } else if upper.is_empty() {
        video.push(El::new("hdrtype"));
    }
    details.push(video);
    // ffprobe's summary describes the first audio stream; the others are known by language.
    let streams = (info.audio_stream_count.max(0) as usize).max(info.audio_languages.len());
    for index in 0..streams {
        let mut audio = El::new("audio");
        if index == 0 {
            audio.push(El::maybe("bitrate", info.audio_bitrate));
            audio.push(El::maybe("channels", info.audio_channels.map(number)));
            audio.push(El::maybe("codec", info.audio_codec.as_ref()));
        } else {
            audio.push(El::new("bitrate"));
            audio.push(El::new("channels"));
            audio.push(El::new("codec"));
        }
        audio.push(El::maybe("language", info.audio_languages.get(index)));
        details.push(audio);
    }
    for language in &info.subtitles {
        details.push(El::new("subtitle").with(El::text("language", language)));
    }
    details
}

fn emby_contents(facts: &Facts) -> String {
    let mut movie = El::new("Movie");
    movie.push(El::maybe("id", facts.imdb_id.as_ref()));
    movie.push(El::maybe("Status", facts.status.as_ref()));
    movie.push(El::text("Added", facts.added.format("%m/%d/%Y %H:%M:%S %p")));
    movie.push(El::text("LockData", "false"));
    movie.push(El::maybe("Overview", facts.overview.as_ref()));
    movie.push(El::text("LocalTitle", &facts.name));
    movie.push(El::text("Rating", number(facts.tmdb.map_or(0.0, |r| r.value))));
    movie.push(El::maybe("ProductionYear", facts.year));
    movie.push(El::maybe("RunningTime", facts.runtime));
    movie.push(El::maybe("IMDB", facts.imdb_id.as_ref()));
    let mut genres = El::new("Genres");
    for genre in &facts.genres {
        genres.push(El::text("Genre", genre));
    }
    movie.push(genres);
    movie.render()
}

/// Kodi's `artist.nfo` (upstream Lidarr's `XbmcMetadata.ArtistMetadata`).
fn xbmc_artist_contents(facts: &Facts) -> String {
    let mut artist = El::new("artist").with(El::text("name", &facts.name));
    if let Some(rating) = facts.rating.as_ref().filter(|r| r.votes > 0) {
        artist.push(El::text("rating", number(rating.value)));
    }
    artist
        .with(El::text("musicbrainzartistid", facts.musicbrainz_id.as_deref().unwrap_or_default()))
        .with(El::text("biography", facts.overview.as_deref().unwrap_or_default()))
        .with(El::text("outline", facts.overview.as_deref().unwrap_or_default()))
        .render()
}

/// Kodi's `album.nfo` (upstream Lidarr's `XbmcMetadata.AlbumMetadata`).
fn xbmc_album_contents(facts: &Facts, album: &GroupFacts) -> String {
    let mut out = El::new("album").with(El::text("title", &album.name));
    if let Some(rating) = album.rating.as_ref().filter(|r| r.votes > 0) {
        out.push(El::text("rating", number(rating.value)));
    }
    out.with(El::text("musicbrainzreleasegroupid", album.musicbrainz_id.as_deref().unwrap_or_default()))
        .with(El::text("musicbrainzalbumid", album.release_id.as_deref().unwrap_or_default()))
        .with(El::text("artistdesc", facts.overview.as_deref().unwrap_or_default()))
        .with(El::text("releasedate", album.release_date.as_deref().unwrap_or_default()))
        .with(El::text("label", album.label.as_deref().unwrap_or_default()))
        .render()
}

/// Roksbox's file of a track file: one `song` for each track it holds.
fn roksbox_track_contents(facts: &Facts, tracks: &[ItemFacts]) -> String {
    tracks
        .iter()
        .map(|track| {
            El::new("song")
                .with(El::text("title", &track.name))
                .with(El::text("performingartist", &facts.name))
                .render()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

/// WDTV's file of a track file: one `details` for each track it holds.
fn wdtv_track_contents(facts: &Facts, tracks: &[ItemFacts]) -> String {
    tracks
        .iter()
        .map(|track| {
            El::new("details")
                .with(El::text("id", facts.id))
                .with(El::text("title", format!("{} - {} - {}", facts.name, track.number, track.name)))
                .with(El::text("artist_name", &facts.name))
                .with(El::text("track_name", &track.name))
                .with(El::text("track_number", format!("{:02}", track.number)))
                .with(El::text("member", ""))
                .render()
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn roksbox_contents(facts: &Facts) -> String {
    El::new("video")
        .with(El::text("title", &facts.name))
        .with(El::text("genre", facts.genres.join(" / ")))
        .with(El::maybe("description", facts.overview.as_ref()))
        .with(El::maybe("length", facts.runtime))
        .render()
}

fn wdtv_contents(facts: &Facts) -> String {
    El::new("details")
        .with(El::text("id", facts.id))
        .with(El::text("title", &facts.name))
        .with(El::text("genre", facts.genres.join(" / ")))
        .with(El::maybe("overview", facts.overview.as_ref()))
        .render()
}

/// What `path` is among the files the writer makes, when it is one of them: the name tells.
/// `siblings` are the names of the media files of the version, without their extensions.
pub fn recognises(
    consumer: Consumer,
    relative: &str,
    parent_name: &str,
    siblings: &[String],
    is_xbmc_nfo: bool,
) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    let lower = name.to_ascii_lowercase();
    let extension =
        Path::new(&lower).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let movie_name =
        || siblings.iter().any(|s| s.eq_ignore_ascii_case(&stem)) || crate::recognise::looks_like_movie(name);
    match consumer {
        Consumer::Xbmc => {
            crate::recognise::XBMC_IMAGES.is_match(name)
                || crate::recognise::XBMC_FILE_IMAGES.is_match(name)
                || crate::recognise::XBMC_SEASON_IMAGES.is_match(name)
                || (extension == "nfo"
                    && is_xbmc_nfo
                    && (lower == "movie.nfo"
                        || lower == "tvshow.nfo"
                        || lower == "artist.nfo"
                        || lower == "album.nfo"
                        || movie_name()))
                || (matches!(extension.as_str(), "jpg" | "jpeg" | "png")
                    && stem.eq_ignore_ascii_case("folder"))
        }
        Consumer::Plex => lower == ".plexmatch",
        Consumer::MediaBrowser => lower == "movie.xml",
        Consumer::Roksbox => {
            let episode_picture = || siblings.iter().any(|s| s.eq_ignore_ascii_case(&stem));
            (extension == "xml" && movie_name())
                || (extension == "jpg"
                    && !parent_name.eq_ignore_ascii_case("metadata")
                    && (episode_picture() || (movie_name() && stem.eq_ignore_ascii_case(parent_name))))
        }
        Consumer::Wdtv => {
            lower == "folder.jpg" || (movie_name() && matches!(extension.as_str(), "xml" | "metathumb"))
        }
    }
}
