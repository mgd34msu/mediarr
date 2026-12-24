//! What the parser makes of a release title.

use serde::Serialize;
use utoipa::ToSchema;

use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::quality::QualityModel;

/// Everything read from one release title.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ParsedRelease {
    pub kind: ReleaseKind,
    /// The title as given.
    pub release_title: String,
    pub quality: QualityModel,
    pub languages: Vec<Language>,
    pub release_group: Option<String>,
    pub release_hash: Option<String>,
    /// What else the title says about the picture and the sound.
    pub details: ReleaseDetails,
    /// Set when the release is a film.
    pub movie: Option<ParsedMovie>,
    /// Set when the release holds episodes of a series.
    pub episode: Option<ParsedEpisode>,
    /// Set when the release is music.
    pub album: Option<ParsedAlbum>,
}

/// Codecs, sound, HDR and other markers of the title, beyond the quality itself.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseDetails {
    /// For example `x265`, `x264`, `AV1`, `XviD`.
    pub video_codec: Option<String>,
    /// For example `10`.
    pub video_bit_depth: Option<i32>,
    /// HDR formats named in the title: `DV`, `HDR10`, `HDR10Plus`, `HLG`, `HDR`.
    pub hdr: Vec<String>,
    /// For example `DTS-HD MA`, `TrueHD`, `EAC3`, `AAC`, `FLAC`.
    pub audio_codec: Option<String>,
    /// For example `5.1`, `7.1`, `2.0`.
    pub audio_channels: Option<String>,
    /// For example `Atmos`.
    pub audio_features: Vec<String>,
    /// The streaming service the release came from, for example `AMZN`, `NF`.
    pub streaming_service: Option<String>,
    /// For example `3D`, `IMAX`, `Remastered`, read for every kind.
    pub flags: Vec<String>,
    /// Hardcoded subtitles named in the title (Radarr's `HardcodedSubs`), for example `KORSUB`.
    pub hardcoded_subs: Option<String>,
    /// Whether the release looks like a sample.
    pub sample: bool,
    /// Whether it is a full disc (ISO, BDMV, VIDEO_TS) that cannot be imported.
    pub raw_disk: bool,
    /// Whether the title follows scene naming.
    pub scene: bool,
}

/// What a film release says about the film.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ParsedMovie {
    /// Every title the release names the film by (titles joined by AKA, slashes).
    pub titles: Vec<String>,
    pub original_title: Option<String>,
    /// The release title without what the parser ignores (sizes, hashes, sites).
    pub simple_release_title: String,
    pub year: Option<i32>,
    pub edition: Option<String>,
    pub imdb_id: Option<String>,
    pub tmdb_id: Option<i64>,
}

impl ParsedMovie {
    /// The first title, the one the film is looked up by.
    pub fn primary_title(&self) -> &str {
        self.titles.first().map_or("", String::as_str)
    }
}

/// How the series title of an episode release breaks down.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeriesTitleInfo {
    pub title: String,
    pub title_without_year: String,
    pub year: Option<i32>,
    /// Every title the release names the series by.
    pub all_titles: Vec<String>,
}

/// What an episode release covers (Sonarr's `ReleaseType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum EpisodeReleaseType {
    #[default]
    Unknown,
    SingleEpisode,
    MultiEpisode,
    SeasonPack,
    MultiSeasonPack,
}

impl EpisodeReleaseType {
    /// As it is recorded with a file.
    pub fn as_str(self) -> &'static str {
        match self {
            EpisodeReleaseType::Unknown => "unknown",
            EpisodeReleaseType::SingleEpisode => "singleEpisode",
            EpisodeReleaseType::MultiEpisode => "multiEpisode",
            EpisodeReleaseType::SeasonPack => "seasonPack",
            EpisodeReleaseType::MultiSeasonPack => "multiSeasonPack",
        }
    }

    /// The type recorded as `text`; `None` for `unknown` and for anything else.
    pub fn by_name(text: &str) -> Option<Self> {
        [Self::SingleEpisode, Self::MultiEpisode, Self::SeasonPack, Self::MultiSeasonPack]
            .into_iter()
            .find(|t| t.as_str() == text)
    }
}

/// What an episode release says about the episodes in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ParsedEpisode {
    pub series_title: String,
    pub series_title_info: SeriesTitleInfo,
    pub season_number: i32,
    pub episode_numbers: Vec<i32>,
    pub absolute_episode_numbers: Vec<i32>,
    pub special_absolute_episode_numbers: Vec<f64>,
    /// The air date of a daily episode, `YYYY-MM-DD`.
    pub air_date: Option<String>,
    pub full_season: bool,
    pub is_partial_season: bool,
    pub is_multi_season: bool,
    pub is_season_extra: bool,
    pub is_split_episode: bool,
    pub is_mini_series: bool,
    /// The release has no number and `series_title` may be the title of one season: which one,
    /// and whether it is one at all, only the names listed for the series tell.
    pub is_season_title: bool,
    pub special: bool,
    pub season_part: i32,
    pub daily_part: Option<i32>,
    /// The part of the title after the episode numbering.
    pub release_tokens: Option<String>,
}

impl ParsedEpisode {
    pub fn is_daily(&self) -> bool {
        self.air_date.is_some()
    }

    pub fn is_absolute_numbering(&self) -> bool {
        !self.absolute_episode_numbers.is_empty()
    }

    /// Upstream's `IsPossibleSpecialEpisode`.
    pub fn is_possible_special_episode(&self) -> bool {
        let blank = self.series_title.trim().is_empty();
        (self.air_date.is_none() && blank && (self.episode_numbers.is_empty() || self.season_number == 0))
            || (!blank && self.special)
            || (self.episode_numbers.len() == 1 && self.episode_numbers[0] == 0)
    }

    /// Upstream's `IsPossibleSceneSeasonSpecial`.
    pub fn is_possible_scene_season_special(&self) -> bool {
        self.season_number != 0 && self.episode_numbers.len() == 1 && self.episode_numbers[0] == 0
    }

    pub fn release_type(&self) -> EpisodeReleaseType {
        if self.episode_numbers.len() > 1 || self.absolute_episode_numbers.len() > 1 {
            EpisodeReleaseType::MultiEpisode
        } else if self.episode_numbers.len() == 1 || self.absolute_episode_numbers.len() == 1 {
            EpisodeReleaseType::SingleEpisode
        } else if self.full_season && self.is_multi_season {
            EpisodeReleaseType::MultiSeasonPack
        } else if self.full_season {
            EpisodeReleaseType::SeasonPack
        } else {
            EpisodeReleaseType::Unknown
        }
    }
}

/// What a music release says about the album in it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ParsedAlbum {
    pub artist_name: String,
    pub album_title: String,
    pub release_date: Option<String>,
    pub release_year: Option<i32>,
    pub discography: bool,
    pub discography_start: Option<i32>,
    pub discography_end: Option<i32>,
    pub release_version: Option<String>,
}
