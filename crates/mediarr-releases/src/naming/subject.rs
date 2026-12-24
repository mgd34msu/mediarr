//! What a name is built from: the film, series or artist, the episodes or tracks, and the
//! file. The caller fills in what the kind uses; everything else stays at its default.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::quality::QualityModel;

/// How a series is numbered (Sonarr's `SeriesTypes`): it picks the episode format.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NamingSeriesType)]
pub enum SeriesType {
    #[default]
    Standard,
    Daily,
    Anime,
}

/// The title in another language (Radarr's translations), for `{Movie Title:DE}`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamingTranslation {
    /// ISO 639-1 code, such as `de`.
    pub language: String,
    /// ISO 3166 code of the country the title is of, when that is known.
    pub region: Option<String>,
    pub title: String,
}

/// The film, series or artist.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamingTitle {
    /// The title, or the artist's name.
    pub title: String,
    /// The year of release or of the first episode; 0 when unknown.
    pub year: i32,
    pub original_title: Option<String>,
    pub translations: Vec<NamingTranslation>,
    pub certification: Option<String>,
    pub collection: Option<String>,
    pub imdb_id: Option<String>,
    pub tmdb_id: i32,
    pub tvdb_id: i32,
    pub tvmaze_id: i32,
    pub series_type: SeriesType,
    /// MusicBrainz id of the artist.
    pub mb_id: Option<String>,
    pub disambiguation: Option<String>,
    pub genres: Vec<String>,
}

/// One episode of an episode file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamingEpisode {
    pub season_number: i32,
    pub episode_number: i32,
    pub absolute_episode_number: Option<i32>,
    pub title: String,
    /// `yyyy-MM-dd`.
    pub air_date: Option<String>,
}

/// The album of a track file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamingAlbum {
    pub title: String,
    /// `Album`, `EP`, `Single`...
    pub album_type: String,
    pub genres: Vec<String>,
    pub mb_id: Option<String>,
    pub disambiguation: Option<String>,
    /// The year of release; `None` writes `Unknown`.
    pub release_year: Option<i32>,
}

/// One disc (medium) of the album's release.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamingMedium {
    pub number: i32,
    pub name: String,
    /// `CD`, `Vinyl`, `Digital Media`...
    pub format: String,
}

/// One track of a track file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamingTrack {
    pub title: String,
    /// The track's number on the release.
    pub absolute_track_number: i32,
    pub medium_number: i32,
    /// The track's own artist, for albums of several artists; the album's artist otherwise.
    pub artist_name: Option<String>,
    pub artist_mb_id: Option<String>,
}

/// A custom format the file matches.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct NamingCustomFormat {
    pub name: String,
    /// Whether the format's name goes into `{Custom Formats}`.
    pub include_when_renaming: bool,
}

/// What media analysis found in the file, already written the way names show it (upstream's
/// `MediaInfoFormatter` output): `x265`, `DTS-HD MA`, `HDR`, `DV HDR10`.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NamingMediaInfo {
    pub video_codec: String,
    /// 0 writes 8.
    pub video_bit_depth: i32,
    /// `HDR` or empty.
    pub video_dynamic_range: String,
    /// `DV`, `HDR10`, `DV HDR10`, `HLG`... or empty.
    pub video_dynamic_range_type: String,
    /// More than one view is 3D.
    pub video_multi_view_count: i32,
    pub audio_codec: String,
    /// `5.1` is 5.1; 0 writes nothing.
    pub audio_channels: f64,
    /// ISO 639-2 codes of the audio streams.
    pub audio_languages: Vec<String>,
    /// ISO 639-2 codes of the subtitle streams.
    pub subtitle_languages: Vec<String>,
    /// Kilobits per second.
    pub audio_bitrate: i32,
    pub audio_bits_per_sample: i32,
    /// Hertz.
    pub audio_sample_rate: i32,
}

/// The file being named.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NamingFile {
    /// Whether the file is already in the library (upstream's `Id != 0`). A new file may take
    /// its current name for `{Original Filename}` even when the format numbers episodes.
    pub existing: bool,
    pub quality: Option<QualityModel>,
    /// The quality's title as the user named it in quality definitions; the quality's name
    /// when not set.
    pub quality_title: Option<String>,
    /// The release name the file came from.
    pub scene_name: Option<String>,
    /// The path below the title's folder.
    pub relative_path: Option<String>,
    /// The full path.
    pub path: Option<String>,
    pub release_group: Option<String>,
    pub release_hash: Option<String>,
    pub edition: Option<String>,
    pub media_info: Option<NamingMediaInfo>,
    pub custom_formats: Vec<NamingCustomFormat>,
    /// The preferred terms of the release profiles found in the name of its release, for the
    /// profiles that ask for them in names.
    pub preferred_words: Vec<String>,
}

/// Everything a file name is built from.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NamingSubject {
    /// The film, series or artist.
    pub title: NamingTitle,
    pub file: NamingFile,
    /// The episodes in the file.
    pub episodes: Vec<NamingEpisode>,
    pub album: Option<NamingAlbum>,
    /// Every medium of the album's release: more than one picks the multi-disc format.
    pub media: Vec<NamingMedium>,
    /// The tracks in the file.
    pub tracks: Vec<NamingTrack>,
}
