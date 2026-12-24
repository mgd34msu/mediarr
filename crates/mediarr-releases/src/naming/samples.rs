//! The examples the naming settings preview, built from upstream's sample film, series and
//! artist (its `FileNameSampleService`).

use chrono::Datelike;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::build::{build_file_name, build_folder_name, build_season_folder};
use super::config::NamingConfig;
use super::subject::{
    NamingAlbum, NamingCustomFormat, NamingEpisode, NamingFile, NamingMediaInfo, NamingMedium, NamingSubject,
    NamingTitle, NamingTrack, SeriesType,
};
use crate::kind::ReleaseKind;
use crate::quality::{QualityModel, Revision, episode, movie, music};

/// What the formats give for the samples; a format the kind does not use, or one that cannot
/// build a name, has none.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NamingExamples {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub movie_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub movie_folder_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_episode_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi_episode_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub daily_episode_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anime_episode_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub anime_multi_episode_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub series_folder_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub season_folder_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub specials_folder_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub single_track_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub multi_disc_track_example: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub artist_folder_example: Option<String>,
    /// What the standard file format holds, at a glance.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub summary: Option<NamingSummary>,
}

/// What a file name format holds, at a glance (upstream's basic naming configuration, which
/// Lidarr reports with its naming settings).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NamingSummary {
    /// The film's, series' or artist's name is in it.
    pub include_title_name: bool,
    /// The episode's or album's title is in it.
    pub include_part_title: bool,
    pub include_quality: bool,
    /// Words of a token are joined by something other than a space (`{Movie.Title}`).
    pub replace_spaces: bool,
    /// What stands between the first two tokens, when only separators do.
    #[schema(required = true)]
    pub separator: Option<String>,
    /// How the numbers are written, as for the first episode or track: `S01E01`, `1x01`, `01`.
    #[schema(required = true)]
    pub number_style: Option<String>,
}

/// Reads what a file name format holds.
pub fn summary(kind: ReleaseKind, format: &str) -> NamingSummary {
    static TOKEN: std::sync::LazyLock<regex::Regex> = std::sync::LazyLock::new(|| {
        regex::Regex::new(
            r"(?i)\{(?P<prefix>[- ._\[(]*)(?P<token>[a-z0-9]+(?:(?P<separator>[- ._]+)[a-z0-9]+)*)(?::(?P<custom>[^}]*))?(?P<suffix>[- ._)\]]*)\}",
        )
        .expect("the token pattern is valid")
    });
    let mut out = NamingSummary::default();
    let name_prefix = match kind {
        ReleaseKind::Movie => "movie",
        ReleaseKind::Episode => "series",
        ReleaseKind::Music => "artist",
    };
    let mut previous_end: Option<usize> = None;
    for found in TOKEN.captures_iter(format) {
        let whole = found.get(0).map(|m| (m.start(), m.end())).unwrap_or_default();
        let token = found.name("token").map(|m| m.as_str().to_lowercase()).unwrap_or_default();
        if let Some(separator) = found.name("separator")
            && separator.as_str() != " "
        {
            out.replace_spaces = true;
        }
        if token.starts_with(name_prefix) {
            out.include_title_name = true;
        }
        match kind {
            ReleaseKind::Episode if token.starts_with("episode") && token.contains("title") => {
                out.include_part_title = true;
            }
            ReleaseKind::Music if token.starts_with("album") => out.include_part_title = true,
            _ => {}
        }
        if token.starts_with("quality") {
            out.include_quality = true;
        }
        if out.separator.is_none()
            && let Some(end) = previous_end
        {
            let between = &format[end..whole.0];
            if !between.is_empty() && between.chars().all(|c| matches!(c, ' ' | '-' | '.' | '_')) {
                out.separator = Some(between.to_string());
            }
        }
        previous_end = Some(whole.1);
    }
    let lower = format.to_lowercase();
    let padded = |token: &str| -> Option<bool> {
        let at = lower.find(&format!("{{{token}"))?;
        Some(lower[at..].split('}').next().is_some_and(|t| t.contains(":00")))
    };
    out.number_style = match kind {
        ReleaseKind::Movie => None,
        ReleaseKind::Episode => match (padded("season"), padded("episode")) {
            (Some(season), Some(episode)) => {
                let season = if season { "01" } else { "1" };
                let episode = if episode { "01" } else { "1" };
                Some(if lower.contains("x{episode") {
                    format!("{season}x{episode}")
                } else {
                    format!("S{season}E{episode}")
                })
            }
            _ => None,
        },
        ReleaseKind::Music => padded("track").map(|p| if p { "01" } else { "1" }.to_string()),
    };
    out
}

/// A sample file name with what it was built from, for upstream's check on saving that a
/// format gives names the parser reads back (its `FileNameValidationService`): the parsed
/// name must have this season and these episodes, this air date for a daily name, or this
/// absolute number for an anime name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NamingSampleCheck {
    /// The format the sample tests, as the settings name it (`standardEpisodeFormat`).
    pub format: &'static str,
    pub file_name: String,
    pub season_number: Option<i32>,
    pub episode_numbers: Vec<i32>,
    pub air_date: Option<String>,
    pub absolute_episode_number: Option<i32>,
}

fn s(value: &str) -> Option<String> {
    Some(value.to_string())
}

fn sample_custom_formats() -> Vec<NamingCustomFormat> {
    ["Surround Sound", "x264"]
        .into_iter()
        .map(|name| NamingCustomFormat { name: name.to_string(), include_when_renaming: true })
        .collect()
}

fn sample_preferred_words() -> Vec<String> {
    vec!["iNTERNAL".to_string()]
}

fn proper(quality: crate::quality::Quality) -> Option<QualityModel> {
    Some(QualityModel::with_revision(quality, Revision { version: 2, ..Revision::default() }))
}

// ---------------------------------------------------------------------------------------------
// Films

fn sample_movie() -> NamingTitle {
    NamingTitle {
        title: "The Movie: Title".into(),
        year: 2010,
        original_title: s("The Original Movie Title"),
        collection: s("The Movie Collection"),
        certification: s("R"),
        imdb_id: s("tt0066921"),
        tmdb_id: 345_691,
        ..NamingTitle::default()
    }
}

fn sample_movie_subject() -> NamingSubject {
    NamingSubject {
        title: sample_movie(),
        file: NamingFile {
            quality: proper(movie::BLURAY1080P),
            relative_path: s("The.Movie.Title.2010.1080p.BluRay.DTS.x264-EVOLVE.mkv"),
            scene_name: s("The.Movie.Title.2010.1080p.BluRay.DTS.x264-EVOLVE"),
            release_group: s("EVOLVE"),
            edition: s("Ultimate extended edition"),
            media_info: Some(NamingMediaInfo {
                video_codec: "x264".into(),
                video_bit_depth: 10,
                video_dynamic_range: "HDR".into(),
                video_dynamic_range_type: "HLG".into(),
                video_multi_view_count: 2,
                audio_codec: "DTS".into(),
                audio_channels: 5.1,
                audio_languages: vec!["ger".into()],
                subtitle_languages: vec!["eng".into(), "ger".into()],
                ..NamingMediaInfo::default()
            }),
            custom_formats: sample_custom_formats(),
            preferred_words: sample_preferred_words(),
            ..NamingFile::default()
        },
        ..NamingSubject::default()
    }
}

// ---------------------------------------------------------------------------------------------
// Episodes

fn sample_series(series_type: SeriesType) -> NamingTitle {
    NamingTitle {
        title: "The Series Title's!".into(),
        year: 2010,
        imdb_id: s("tt12345"),
        tvdb_id: 12345,
        tvmaze_id: 54321,
        tmdb_id: 11223,
        series_type,
        ..NamingTitle::default()
    }
}

fn sample_episodes(count: usize) -> Vec<NamingEpisode> {
    (1..=3)
        .take(count)
        .map(|n| NamingEpisode {
            season_number: 1,
            episode_number: n,
            absolute_episode_number: Some(n),
            title: format!("Episode Title ({n})"),
            air_date: (n == 1).then(|| "2013-10-30".to_string()),
        })
        .collect()
}

fn sample_episode_media_info(anime: bool) -> NamingMediaInfo {
    let (audio, subtitles) =
        if anime { (vec!["jpn"], vec!["jpn", "eng"]) } else { (vec!["ger"], vec!["eng", "ger"]) };
    NamingMediaInfo {
        video_codec: "x264".into(),
        video_bit_depth: 10,
        video_dynamic_range: "HDR".into(),
        video_dynamic_range_type: "HLG".into(),
        audio_codec: "DTS".into(),
        audio_channels: 5.1,
        audio_languages: audio.into_iter().map(String::from).collect(),
        subtitle_languages: subtitles.into_iter().map(String::from).collect(),
        ..NamingMediaInfo::default()
    }
}

fn sample_episode_file(scene_name: &str, anime: bool) -> NamingFile {
    NamingFile {
        quality: proper(episode::WEBDL1080P),
        relative_path: Some(format!("{scene_name}.mkv")),
        scene_name: s(scene_name),
        release_group: s("RlsGrp"),
        media_info: Some(sample_episode_media_info(anime)),
        custom_formats: sample_custom_formats(),
        preferred_words: sample_preferred_words(),
        ..NamingFile::default()
    }
}

/// The five episode samples: the format each tests, and its subject.
fn episode_samples() -> [(&'static str, NamingSubject); 5] {
    let subject = |series_type, count, scene: &str, anime| NamingSubject {
        title: sample_series(series_type),
        file: sample_episode_file(scene, anime),
        episodes: sample_episodes(count),
        ..NamingSubject::default()
    };
    [
        (
            "standardEpisodeFormat",
            subject(SeriesType::Standard, 1, "The.Series.Title's!.S01E01.1080p.WEBDL.x264-EVOLVE", false),
        ),
        (
            "standardEpisodeFormat",
            subject(SeriesType::Standard, 3, "The.Series.Title's!.S01E01-E03.1080p.WEBDL.x264-EVOLVE", false),
        ),
        (
            "dailyEpisodeFormat",
            subject(SeriesType::Daily, 1, "The.Series.Title's!.2013.10.30.1080p.WEBDL.x264-EVOLVE", false),
        ),
        (
            "animeEpisodeFormat",
            subject(SeriesType::Anime, 1, "[RlsGroup] The Series Title's! - 001 [1080P]", true),
        ),
        (
            "animeEpisodeFormat",
            subject(SeriesType::Anime, 3, "[RlsGroup] The Series Title's! - 001 - 103 [1080p]", true),
        ),
    ]
}

// ---------------------------------------------------------------------------------------------
// Music

fn sample_artist() -> NamingTitle {
    NamingTitle {
        title: "The Artist Name".into(),
        disambiguation: s("US Rock Band"),
        genres: vec!["Pop".into()],
        mb_id: s("db92a151-1ac2-438b-bc43-b82e149ddd50"),
        ..NamingTitle::default()
    }
}

fn sample_track_subject(multi_disc: bool) -> NamingSubject {
    let mut media = vec![NamingMedium { number: 1, name: "First Years".into(), format: "CD".into() }];
    if multi_disc {
        media.push(NamingMedium { number: 2, name: "Second Best".into(), format: "CD".into() });
    }
    NamingSubject {
        title: sample_artist(),
        album: Some(NamingAlbum {
            title: "The Album Title".into(),
            album_type: "Album".into(),
            genres: vec!["Rock".into()],
            mb_id: s("082c6aff-a7cc-36e0-a960-35a578ecd937"),
            disambiguation: s("The Best Album"),
            release_year: Some(chrono::Utc::now().year()),
        }),
        media,
        tracks: vec![NamingTrack {
            title: "Track Title (1)".into(),
            absolute_track_number: 3,
            medium_number: 1,
            artist_name: None,
            artist_mb_id: None,
        }],
        file: NamingFile {
            quality: proper(music::MP3_256),
            scene_name: s("Artist.Name.Album.Name.TrackNum.Track.Title.MP3256"),
            path: s("/music/Artist.Name.Album.Name.TrackNum.Track.Title.MP3256.mp3"),
            release_group: s("RlsGrp"),
            media_info: Some(NamingMediaInfo {
                audio_codec: "FLAC".into(),
                audio_channels: 2.0,
                audio_bitrate: 875,
                audio_bits_per_sample: 24,
                audio_sample_rate: 44100,
                ..NamingMediaInfo::default()
            }),
            custom_formats: sample_custom_formats(),
            preferred_words: sample_preferred_words(),
            ..NamingFile::default()
        },
        ..NamingSubject::default()
    }
}

// ---------------------------------------------------------------------------------------------

fn has(format: &Option<String>) -> bool {
    format.as_deref().is_some_and(|f| !f.trim().is_empty())
}

/// A sample name; a format that cannot build one gives an empty name, as upstream's does.
fn file_sample(kind: ReleaseKind, config: &NamingConfig, subject: &NamingSubject) -> String {
    build_file_name(kind, config, subject, "").unwrap_or_default()
}

/// What the configuration's formats give for upstream's samples. Upstream also leaves out an
/// episode example its parser cannot read back; [`sample_checks`] gives what that check needs.
pub fn examples(kind: ReleaseKind, config: &NamingConfig) -> NamingExamples {
    let mut out = NamingExamples::default();
    let standard = match kind {
        ReleaseKind::Movie => &config.standard_movie_format,
        ReleaseKind::Episode => &config.standard_episode_format,
        ReleaseKind::Music => &config.standard_track_format,
    };
    out.summary = standard.as_deref().filter(|f| !f.trim().is_empty()).map(|f| summary(kind, f));
    match kind {
        ReleaseKind::Movie => {
            if has(&config.standard_movie_format) {
                out.movie_example = Some(file_sample(kind, config, &sample_movie_subject()));
            }
            if has(&config.movie_folder_format) {
                out.movie_folder_example = build_folder_name(kind, config, &sample_movie()).ok();
            }
        }
        ReleaseKind::Episode => {
            let [single, multi, daily, anime, anime_multi] =
                episode_samples().map(|(_, subject)| file_sample(kind, config, &subject));
            out.single_episode_example = Some(single);
            out.multi_episode_example = Some(multi);
            out.daily_episode_example = Some(daily);
            out.anime_episode_example = Some(anime);
            out.anime_multi_episode_example = Some(anime_multi);
            let series = sample_series(SeriesType::Standard);
            if has(&config.series_folder_format) {
                out.series_folder_example = build_folder_name(kind, config, &series).ok();
            }
            if has(&config.season_folder_format) {
                out.season_folder_example = build_season_folder(config, &series, 1).ok();
            }
            if has(&config.specials_folder_format) {
                out.specials_folder_example = build_season_folder(config, &series, 0).ok();
            }
        }
        ReleaseKind::Music => {
            out.single_track_example = Some(file_sample(kind, config, &sample_track_subject(false)));
            out.multi_disc_track_example = Some(file_sample(kind, config, &sample_track_subject(true)));
            if has(&config.artist_folder_format) {
                out.artist_folder_example = build_folder_name(kind, config, &sample_artist()).ok();
            }
        }
    }
    out
}

/// The samples upstream reads back with its parser before saving the configuration: the
/// film sample (it must parse) and the five episode samples. Music has none.
pub fn sample_checks(kind: ReleaseKind, config: &NamingConfig) -> Vec<NamingSampleCheck> {
    match kind {
        ReleaseKind::Movie => vec![NamingSampleCheck {
            format: "standardMovieFormat",
            file_name: file_sample(kind, config, &sample_movie_subject()),
            season_number: None,
            episode_numbers: Vec::new(),
            air_date: None,
            absolute_episode_number: None,
        }],
        ReleaseKind::Episode => episode_samples()
            .into_iter()
            .map(|(format, subject)| NamingSampleCheck {
                format,
                file_name: file_sample(kind, config, &subject),
                season_number: subject.episodes.first().map(|e| e.season_number),
                episode_numbers: subject.episodes.iter().map(|e| e.episode_number).collect(),
                air_date: subject.episodes.first().and_then(|e| e.air_date.clone()),
                absolute_episode_number: subject.episodes.first().and_then(|e| e.absolute_episode_number),
            })
            .collect(),
        ReleaseKind::Music => Vec::new(),
    }
}
