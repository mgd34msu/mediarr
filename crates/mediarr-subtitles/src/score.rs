//! Scoring, as subliminal_patch scores (custom_libs/subliminal_patch/score.py): what a
//! subtitle's release matches of the video, and what those matches are worth.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::video::{Guess, Video, equivalent_release_groups, sanitize, sanitize_release_group};

/// The things a subtitle can match. Kept as names, as Bazarr records them in its history.
pub type Matches = BTreeSet<String>;

/// The keys of a score table, in Bazarr's order.
pub const EPISODE_KEYS: &[&str] = &[
    "hash",
    "series",
    "year",
    "season",
    "episode",
    "source",
    "release_group",
    "audio_codec",
    "resolution",
    "video_codec",
    "hearing_impaired",
    "streaming_service",
];
pub const MOVIE_KEYS: &[&str] = &[
    "hash",
    "title",
    "year",
    "source",
    "edition",
    "release_group",
    "audio_codec",
    "resolution",
    "video_codec",
    "hearing_impaired",
    "streaming_service",
];

/// The points each match is worth, for episodes and for films. The hash is worth one point
/// less than all the rest together, so that a hash match alone almost wins.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleScoreTables)]
pub struct ScoreTables {
    pub episode: BTreeMap<String, i32>,
    pub movie: BTreeMap<String, i32>,
}

impl Default for ScoreTables {
    fn default() -> Self {
        let episode = [
            ("hash", 359),
            ("series", 160),
            ("year", 90),
            ("season", 30),
            ("episode", 30),
            ("source", 25),
            ("release_group", 20),
            ("audio_codec", 1),
            ("resolution", 1),
            ("video_codec", 1),
            ("hearing_impaired", 1),
            ("streaming_service", 1),
        ];
        let movie = [
            ("hash", 179),
            ("title", 60),
            ("year", 40),
            ("source", 30),
            ("edition", 30),
            ("release_group", 15),
            ("audio_codec", 1),
            ("resolution", 1),
            ("video_codec", 1),
            ("hearing_impaired", 1),
            ("streaming_service", 1),
        ];
        Self {
            episode: episode.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
            movie: movie.into_iter().map(|(k, v)| (k.to_string(), v)).collect(),
        }
    }
}

fn rest_sum(table: &BTreeMap<String, i32>) -> i32 {
    table.iter().filter(|(k, _)| k.as_str() != "hash").map(|(_, v)| *v).sum()
}

impl ScoreTables {
    pub fn validate(&self) -> Result<(), String> {
        for (name, table, keys) in
            [("episode", &self.episode, EPISODE_KEYS), ("movie", &self.movie, MOVIE_KEYS)]
        {
            for key in table.keys() {
                if !keys.contains(&key.as_str()) {
                    return Err(format!("{key} is not something an {name} subtitle is scored on"));
                }
            }
            if table.values().any(|v| *v < 0) {
                return Err(format!("the {name} scores are not negative"));
            }
            if table.get("hash").copied().unwrap_or_default() != rest_sum(table) - 1 {
                return Err(format!(
                    "the {name} hash score must be one less than the other {name} scores together ({})",
                    rest_sum(table) - 1
                ));
            }
        }
        Ok(())
    }

    /// The table of a kind of video; the defaults when the saved one is not valid.
    pub fn table(&self, movie: bool) -> BTreeMap<String, i32> {
        let valid = self.validate().is_ok();
        let source = if valid { self.clone() } else { ScoreTables::default() };
        if movie { source.movie } else { source.episode }
    }

    /// The highest score without the hash: what percentages are of.
    pub fn max_score(&self, movie: bool) -> i32 {
        rest_sum(&self.table(movie))
    }
}

/// What a subtitle is when it is scored.
#[derive(Debug, Clone, Copy)]
pub struct Scored {
    /// The provider's hashes can be checked against the other matches.
    pub hash_verifiable: bool,
    pub hearing_impaired: bool,
}

/// subliminal_patch's `ComputeScore`: the score, and the score without the hash.
pub fn compute_score(
    tables: &ScoreTables,
    matches: &mut Matches,
    subtitle: Scored,
    video: &Video,
    hearing_impaired: Option<bool>,
) -> (i32, i32) {
    let scores = tables.table(video.is_movie());
    let original: Matches = matches.clone();
    if matches.contains("hash") {
        if subtitle.hash_verifiable {
            let valid_if: &[&str] = if video.is_episode() {
                &["series", "season", "episode", "source"]
            } else {
                &["video_codec", "source"]
            };
            if video.is_movie() || !video.is_special {
                if valid_if.iter().all(|k| matches.contains(*k)) {
                    matches.retain(|m| m == "hash");
                } else {
                    matches.remove("hash");
                }
            }
        } else {
            matches.retain(|m| m == "hash");
        }
    }
    let mut equal = Matches::new();
    if video.is_episode() {
        if matches.contains("title") {
            equal.insert("episode".into());
        }
        if matches.contains("series_imdb_id") {
            equal.extend(["series", "year"].map(String::from));
        }
        if matches.contains("imdb_id") {
            equal.extend(["series", "year", "season", "episode"].map(String::from));
        }
        if matches.contains("tvdb_id") {
            equal.extend(["series", "year", "season", "episode", "title"].map(String::from));
        }
        if matches.contains("series_tvdb_id") {
            equal.extend(["series", "year"].map(String::from));
        }
        if video.is_special && ["title", "series", "year"].iter().all(|k| matches.contains(*k)) {
            equal.extend(["season", "episode"].map(String::from));
        }
    } else if matches.contains("imdb_id") {
        equal.extend(["title", "year"].map(String::from));
    }
    matches.extend(equal.iter().cloned());
    let mut original = original;
    if let Some(wanted) = hearing_impaired
        && subtitle.hearing_impaired == wanted
    {
        matches.insert("hearing_impaired".into());
        original.insert("hearing_impaired".into());
    }
    let score: i32 = matches.iter().map(|m| scores.get(m).copied().unwrap_or(0)).sum();
    let without_hash: i32 = original
        .union(&equal)
        .filter(|m| m.as_str() != "hash")
        .map(|m| scores.get(m).copied().unwrap_or(0))
        .sum();
    (score, without_hash)
}

fn has_match(video: Option<&str>, guess: Option<&str>) -> bool {
    match (video, guess) {
        (Some(v), Some(g)) => v.eq_ignore_ascii_case(g),
        _ => false,
    }
}

/// Matches between a video and what a release name says (subliminal_patch `guess_matches`).
/// With `partial`, what the name leaves out is not counted for it.
pub fn guess_matches(video: &Video, guess: &Guess, partial: bool) -> Matches {
    let mut matches = Matches::new();
    let titles: Vec<String> = video.titles().iter().map(|t| sanitize(t)).collect();
    if video.is_episode() {
        if guess.titles.iter().any(|t| titles.contains(&sanitize(t))) {
            matches.insert("series".into());
        }
        if let (Some(v), Some(g)) = (&video.episode_title, &guess.episode_title)
            && sanitize(v) == sanitize(g)
        {
            matches.insert("title".into());
        }
        if video.season.is_some() && guess.season == video.season {
            matches.insert("season".into());
        }
        if let Some(episode) = video.episode
            && guess.episodes.iter().min() == Some(&episode)
        {
            matches.insert("episode".into());
        }
        if video.year.is_some() && guess.year == video.year {
            matches.insert("year".into());
        }
        if !partial && video.original_series && guess.year.is_none() {
            matches.insert("year".into());
        }
    } else {
        if video.year.is_some() && guess.year == video.year {
            matches.insert("year".into());
        }
        if guess.titles.iter().any(|t| titles.contains(&sanitize(t))) {
            matches.insert("title".into());
        }
    }
    if let (Some(group), Some(video_group)) = (&guess.release_group, &video.release_group) {
        let equivalent = equivalent_release_groups(&sanitize_release_group(video_group));
        if equivalent.contains(&sanitize_release_group(group)) {
            matches.insert("release_group".into());
        }
    }
    if has_match(video.source.as_deref(), guess.source.as_deref()) {
        matches.insert("source".into());
    }
    if matches.contains("release_group") && !matches.contains("source") {
        matches.remove("release_group");
    }
    for (key, v, g) in [
        ("video_codec", &video.video_codec, &guess.video_codec),
        ("audio_codec", &video.audio_codec, &guess.audio_codec),
        ("edition", &video.edition, &guess.edition),
        ("streaming_service", &video.streaming_service, &guess.streaming_service),
        ("resolution", &video.resolution, &guess.resolution),
    ] {
        if has_match(v.as_deref(), g.as_deref()) {
            matches.insert(key.into());
        }
    }
    // What neither side has counts as matching for these.
    for (key, v, g) in [
        ("streaming_service", video.streaming_service.is_some(), guess.streaming_service.is_some()),
        ("edition", video.edition.is_some(), guess.edition.is_some()),
    ] {
        if !v && !g {
            matches.insert(key.into());
        }
    }
    let video_other: BTreeSet<String> = video.other.iter().map(|o| o.to_lowercase()).collect();
    let guess_other: BTreeSet<String> = guess.other.iter().map(|o| o.to_lowercase()).collect();
    if video_other == guess_other {
        matches.insert("other".into());
    }
    matches
}

/// The matches of the best of several release names of one subtitle.
pub fn best_release_matches(video: &Video, releases: &[String]) -> Matches {
    let kind = if video.is_movie() {
        mediarr_releases::ReleaseKind::Movie
    } else {
        mediarr_releases::ReleaseKind::Episode
    };
    let mut best = Matches::new();
    let scores = crate::score::ScoreTables::default().table(video.is_movie());
    let worth = |m: &Matches| m.iter().map(|k| scores.get(k).copied().unwrap_or(0)).sum::<i32>();
    for release in releases.iter().filter(|r| !r.trim().is_empty()) {
        let found = guess_matches(video, &Guess::parse(kind, release), false);
        if worth(&found) > worth(&best) {
            best = found;
        }
    }
    best
}

/// The minimum score, in points, a subtitle needs for a kind of video: a percentage of the
/// highest.
pub fn minimum_points(tables: &ScoreTables, movie: bool, percent: i32) -> i32 {
    tables.max_score(movie) * percent / 100
}
