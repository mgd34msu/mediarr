//! What the subtitles need from the library's media files, and nothing more.
//!
//! Subtitles hang off media files. The library owns those files; this crate asks for them
//! through [`MediaFiles`], which the application implements over its media files table and
//! hands to [`crate::Subtitles::set_media_files`]. Until it has, every operation that needs a
//! media file says that the media files are not available.

use std::path::PathBuf;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Whether a media file is a film or an episode: what decides the score table, the minimum
/// score and how providers are asked. Media types say which through their release kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleVideoKind)]
pub enum MediaKind {
    #[default]
    Movie,
    Episode,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Movie => "movie",
            MediaKind::Episode => "episode",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "movie" => Some(MediaKind::Movie),
            "episode" => Some(MediaKind::Episode),
            _ => None,
        }
    }
}

/// A subtitle track inside a media file, as the library's analysis found it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedTrack {
    /// The stream's index in the file.
    pub index: i32,
    /// `subrip`, `ass`, `hdmv_pgs_subtitle`...
    pub codec: String,
    /// The language as the file tags it: an ISO 639-2 code or a name.
    pub language: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub default: bool,
}

/// One media file, with what is known of it and of what it holds.
#[derive(Debug, Clone, Default)]
pub struct SubtitleMedia {
    pub file_id: i64,
    pub title_id: i64,
    pub version_id: i64,
    /// The media type's identifier.
    pub media_type: String,
    pub kind: MediaKind,
    /// Where the file is, in full.
    pub path: PathBuf,
    pub size: u64,
    /// The film's title, or the series' name.
    pub title: String,
    pub alternative_titles: Vec<String>,
    pub year: Option<i32>,
    pub original_language: Option<String>,
    pub monitored: bool,
    /// The labels of the title's tags.
    pub tags: Vec<String>,
    /// The library items the file holds: the episode or episodes.
    pub item_ids: Vec<i64>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub episodes: Vec<i32>,
    pub absolute_episode: Option<i32>,
    pub episode_title: Option<String>,
    pub imdb_id: Option<String>,
    pub series_imdb_id: Option<String>,
    pub tmdb_id: Option<i64>,
    pub series_tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub series_tvdb_id: Option<i64>,
    pub anidb_id: Option<i64>,
    pub anidb_episode_id: Option<i64>,
    pub anilist_id: Option<i64>,
    pub is_anime: bool,
    /// The release name the file was downloaded as.
    pub scene_name: Option<String>,
    pub release_group: Option<String>,
    pub edition: Option<String>,
    /// The languages of the audio tracks, as codes or names.
    pub audio_languages: Vec<String>,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub fps: Option<f64>,
    /// Seconds.
    pub duration: Option<f64>,
    /// The subtitle tracks inside, when the library analysed the file. Empty when it did not:
    /// the subtitles then ask the file themselves.
    pub embedded: Vec<EmbeddedTrack>,
}

impl SubtitleMedia {
    /// `Movie (1999)` or `Series S01E02`, for messages.
    pub fn label(&self) -> String {
        match (self.kind, self.season, self.episode) {
            (MediaKind::Episode, Some(s), Some(e)) => format!("{} S{s:02}E{e:02}", self.title),
            _ => match self.year {
                Some(year) => format!("{} ({year})", self.title),
                None => self.title.clone(),
            },
        }
    }
}

/// The library's media files, as the subtitles see them.
#[async_trait::async_trait]
pub trait MediaFiles: Send + Sync + std::fmt::Debug {
    /// One media file.
    async fn file(&self, file_id: i64) -> crate::Result<Option<SubtitleMedia>>;

    /// The media files of a title, in every version.
    async fn of_title(&self, title_id: i64) -> crate::Result<Vec<SubtitleMedia>>;

    /// Every media file of the media types that have subtitles.
    async fn all(&self) -> crate::Result<Vec<SubtitleMedia>>;
}
