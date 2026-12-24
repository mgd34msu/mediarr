//! The release title parser. A port of upstream's `Parser`, `QualityParser`,
//! `LanguageParser` and `ReleaseGroupParser` (reference/*/src/NzbDrone.Core/Parser): films are
//! read by Radarr's rules, episodes by Sonarr's and music by Lidarr's.

mod common;
mod details;
mod episode;
mod group;
mod language;
pub mod model;
mod movie;
mod music;
mod netre;
mod quality;

pub use details::parse_details;
pub use group::{parse_release_group, parse_release_group_for};
pub use language::parse_languages;
pub use model::*;
pub use quality::{parse_audio_quality, parse_quality};

use crate::kind::ReleaseKind;
use crate::language::Language;

/// Everything a release title says, read by the rules of the kind's application.
pub fn parse(kind: ReleaseKind, title: &str) -> ParsedRelease {
    let mut details = parse_details(title);
    match kind {
        ReleaseKind::Movie => match movie::parse_movie_title(title) {
            Some(parsed) => {
                details.hardcoded_subs = parsed.hardcoded_subs.clone().or(details.hardcoded_subs);
                // Radarr's SceneChecker.
                details.scene = details::looks_like_scene(title)
                    && parsed.release_group.is_some()
                    && parsed.quality.quality.id != 0
                    && !parsed.movie.primary_title().trim().is_empty()
                    && !parsed.release_title.trim().is_empty();
                ParsedRelease {
                    kind,
                    release_title: title.to_string(),
                    quality: parsed.quality,
                    languages: parsed.languages,
                    release_group: parsed.release_group,
                    release_hash: parsed.release_hash,
                    details,
                    movie: Some(parsed.movie),
                    episode: None,
                    album: None,
                }
            }
            None => unparsed(kind, title, details),
        },
        ReleaseKind::Episode => match episode::parse_episode_title(title) {
            Some(parsed) => {
                // Sonarr's SceneChecker.
                details.scene = details::looks_like_scene(title)
                    && parsed.release_group.is_some()
                    && parsed.quality.quality.id != 0
                    && !parsed.episode.series_title.trim().is_empty();
                ParsedRelease {
                    kind,
                    release_title: title.to_string(),
                    quality: parsed.quality,
                    languages: parsed.languages,
                    release_group: parsed.release_group,
                    release_hash: parsed.release_hash,
                    details,
                    movie: None,
                    episode: Some(parsed.episode),
                    album: None,
                }
            }
            None => unparsed(kind, title, details),
        },
        ReleaseKind::Music => match music::parse_album_title(title) {
            Some(parsed) => {
                details.scene = details::looks_like_scene(title)
                    && parsed.release_group.is_some()
                    && parsed.quality.quality.id != 0
                    && !parsed.album.artist_name.trim().is_empty();
                ParsedRelease {
                    kind,
                    release_title: title.to_string(),
                    quality: parsed.quality,
                    languages: vec![Language::UNKNOWN],
                    release_group: parsed.release_group,
                    release_hash: parsed.release_hash,
                    details,
                    movie: None,
                    episode: None,
                    album: Some(parsed.album),
                }
            }
            None => unparsed(kind, title, details),
        },
    }
}

/// The title of a series release without any number, taken as that of one season: packs of anime
/// are often named after the season's own title alone (Sonarr's `ParseSeasonTitle`). It is to be
/// asked only for what [`parse`] finds no episodes in, and holds only when the series has a
/// season of that name.
pub fn parse_season_title(title: &str) -> Option<ParsedRelease> {
    let episode = episode::parse_season_title(title)?;
    let kind = ReleaseKind::Episode;
    Some(ParsedRelease { episode: Some(episode), ..unparsed(kind, title, parse_details(title)) })
}

/// A title the kind's patterns do not read: the quality, languages and group still come from
/// the whole title.
fn unparsed(kind: ReleaseKind, title: &str, mut details: ReleaseDetails) -> ParsedRelease {
    details.scene = false;
    ParsedRelease {
        kind,
        release_title: title.to_string(),
        quality: parse_quality(kind, title),
        languages: parse_languages(kind, title),
        release_group: parse_release_group_for(kind, title),
        release_hash: None,
        details,
        movie: None,
        episode: None,
        album: None,
    }
}

/// The title as upstream compares titles: without articles, punctuation, case and accents
/// (Sonarr's `CleanSeriesTitle`, which Radarr and Lidarr build theirs on).
pub fn clean_title(title: &str) -> String {
    episode::clean_series_title(title)
}

/// The title as the kind's application compares it: Radarr's `CleanMovieTitle`, Sonarr's
/// `CleanSeriesTitle` or Lidarr's `CleanArtistName`.
pub fn clean_title_for(kind: ReleaseKind, title: &str) -> String {
    match kind {
        ReleaseKind::Movie => movie::clean_movie_title(title),
        ReleaseKind::Episode => episode::clean_series_title(title),
        ReleaseKind::Music => music::clean_artist_name(title),
    }
}

/// The title without punctuation, a leading article and repeated spaces, in lower case
/// (Sonarr's `NormalizeTitle`).
pub fn normalize_title(title: &str) -> String {
    episode::normalize_title(title)
}

/// The kind's `NormalizeTitle`.
pub fn normalize_title_for(kind: ReleaseKind, title: &str) -> String {
    match kind {
        ReleaseKind::Movie => movie::normalize_title(title),
        ReleaseKind::Episode => episode::normalize_title(title),
        ReleaseKind::Music => music::normalize_title(title),
    }
}

/// Radarr's `NormalizeMovieTitle`: special words and punctuation dropped, lower case.
pub fn normalize_movie_title(title: &str) -> String {
    movie::normalize_movie_title(title)
}

/// Whether a title follows scene naming, by the kind's `SceneChecker`.
pub fn is_scene_title(kind: ReleaseKind, title: &str) -> bool {
    parse(kind, title).details.scene
}
