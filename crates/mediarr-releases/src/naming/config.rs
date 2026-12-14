//! What the user sets about naming, per media type (upstream's `NamingConfig`), with
//! upstream's defaults and the checks of its `FileNameValidation`.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use super::engine::patterns;
use crate::kind::ReleaseKind;

/// What a colon in a name becomes when illegal characters are replaced.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NamingColonReplacement)]
pub enum ColonReplacement {
    /// Removed.
    Delete,
    /// `-`.
    Dash,
    /// ` -`.
    SpaceDash,
    /// ` - `.
    SpaceDashSpace,
    /// `: ` becomes ` - ` and any other colon `-`.
    #[default]
    Smart,
    /// The text in `customColonReplacement`.
    Custom,
}

/// How a file holding several episodes is numbered (Sonarr's `MultiEpisodeStyle`), shown for
/// episodes 1 to 3 of season 1.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NamingMultiEpisodeStyle)]
pub enum MultiEpisodeStyle {
    /// `S01E01-02-03`.
    Extend,
    /// `S01E01.S01E02.S01E03`.
    Duplicate,
    /// `S01E01E02E03`.
    Repeat,
    /// `S01E01-E02-E03`.
    Scene,
    /// `S01E01-03`.
    Range,
    /// `S01E01-E03`.
    #[default]
    PrefixedRange,
}

/// The naming settings of one media type. Every kind has the switches; each has its own
/// formats, and the formats of other kinds are left out.
///
/// - films: `standardMovieFormat`, `movieFolderFormat`;
/// - episodes: `standardEpisodeFormat`, `dailyEpisodeFormat`, `animeEpisodeFormat`,
///   `seriesFolderFormat`, `seasonFolderFormat`, `specialsFolderFormat`, and
///   `multiEpisodeStyle`;
/// - music: `standardTrackFormat`, `multiDiscTrackFormat`, `artistFolderFormat`. A `/` in a
///   track format makes folders below the artist's folder, the album folder among them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NamingConfig {
    /// Whether files are renamed; otherwise they keep the name they came with.
    pub rename: bool,
    /// Whether characters that cannot be in a name are replaced (otherwise removed).
    pub replace_illegal_characters: bool,
    #[serde(default)]
    pub colon_replacement: ColonReplacement,
    /// What a colon becomes with the `custom` colon replacement.
    #[serde(default)]
    pub custom_colon_replacement: String,
    #[serde(default)]
    pub multi_episode_style: MultiEpisodeStyle,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_movie_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub movie_folder_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_episode_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub daily_episode_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub anime_episode_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub series_folder_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub season_folder_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub specials_folder_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub standard_track_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub multi_disc_track_format: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub artist_folder_format: Option<String>,
}

fn some(s: &str) -> Option<String> {
    Some(s.to_string())
}

impl NamingConfig {
    /// A configuration with the switches of upstream's defaults and no formats.
    fn base() -> Self {
        Self {
            rename: false,
            replace_illegal_characters: true,
            colon_replacement: ColonReplacement::Smart,
            custom_colon_replacement: String::new(),
            multi_episode_style: MultiEpisodeStyle::PrefixedRange,
            standard_movie_format: None,
            movie_folder_format: None,
            standard_episode_format: None,
            daily_episode_format: None,
            anime_episode_format: None,
            series_folder_format: None,
            season_folder_format: None,
            specials_folder_format: None,
            standard_track_format: None,
            multi_disc_track_format: None,
            artist_folder_format: None,
        }
    }

    /// Upstream's `NamingConfig.Default` of the kind.
    pub fn default_for(kind: ReleaseKind) -> Self {
        match kind {
            ReleaseKind::Movie => Self {
                standard_movie_format: some("{Movie Title} ({Release Year}) {Quality Full}"),
                movie_folder_format: some("{Movie Title} ({Release Year})"),
                ..Self::base()
            },
            ReleaseKind::Episode => Self {
                standard_episode_format: some(
                    "{Series Title} - S{season:00}E{episode:00} - {Episode Title} {Quality Full}",
                ),
                daily_episode_format: some("{Series Title} - {Air-Date} - {Episode Title} {Quality Full}"),
                anime_episode_format: some(
                    "{Series Title} - S{season:00}E{episode:00} - {Episode Title} {Quality Full}",
                ),
                series_folder_format: some("{Series Title}"),
                season_folder_format: some("Season {season}"),
                specials_folder_format: some("Specials"),
                ..Self::base()
            },
            ReleaseKind::Music => Self {
                standard_track_format: some(
                    "{Album Title} ({Release Year})/{Artist Name} - {Album Title} - {track:00} - {Track Title}",
                ),
                multi_disc_track_format: some(
                    "{Album Title} ({Release Year})/{Medium Format} {medium:00}/{Artist Name} - {Album Title} - {track:00} - {Track Title}",
                ),
                artist_folder_format: some("{Artist Name}"),
                ..Self::base()
            },
        }
    }

    /// The configuration completed with the kind's defaults for any format left out, and
    /// with the formats of other kinds dropped.
    pub fn completed(mut self, kind: ReleaseKind) -> Self {
        let defaults = Self::default_for(kind);
        let fill = |given: &mut Option<String>, default: Option<String>| {
            if default.is_none() {
                *given = None;
            } else if given.is_none() {
                *given = default;
            }
        };
        fill(&mut self.standard_movie_format, defaults.standard_movie_format);
        fill(&mut self.movie_folder_format, defaults.movie_folder_format);
        fill(&mut self.standard_episode_format, defaults.standard_episode_format);
        fill(&mut self.daily_episode_format, defaults.daily_episode_format);
        fill(&mut self.anime_episode_format, defaults.anime_episode_format);
        fill(&mut self.series_folder_format, defaults.series_folder_format);
        fill(&mut self.season_folder_format, defaults.season_folder_format);
        fill(&mut self.specials_folder_format, defaults.specials_folder_format);
        fill(&mut self.standard_track_format, defaults.standard_track_format);
        fill(&mut self.multi_disc_track_format, defaults.multi_disc_track_format);
        fill(&mut self.artist_folder_format, defaults.artist_folder_format);
        self
    }

    /// Upstream's checks of the formats of the kind (its `FileNameValidation` rules and the
    /// naming API's validator). The message names the format and says what it lacks.
    pub fn validate(&self, kind: ReleaseKind) -> Result<(), String> {
        let mut problems = Vec::new();
        match kind {
            ReleaseKind::Movie => {
                check(&mut problems, "standard movie format", &self.standard_movie_format, |v| {
                    let original = patterns::matches(&patterns::ORIGINAL_TOKEN, v);
                    let ok = (patterns::matches(&patterns::MOVIE_TITLE, v)
                        && patterns::matches(&patterns::RELEASE_YEAR, v)
                        && !original)
                        || original;
                    ok.then_some(()).ok_or(
                        "must contain either movie title and release year or Original Title/Filename".into(),
                    )
                });
                check(&mut problems, "movie folder format", &self.movie_folder_format, |v| {
                    let deprecated: Vec<&str> =
                        patterns::DEPRECATED_MOVIE_FOLDER_TOKENS.find_iter(v).map(|m| m.as_str()).collect();
                    if !deprecated.is_empty() {
                        return Err(format!(
                            "must not contain deprecated tokens derived from file properties: {}",
                            deprecated.join(", ")
                        ));
                    }
                    patterns::matches(&patterns::MOVIE_TITLE, v)
                        .then_some(())
                        .ok_or("must contain movie title".into())
                });
            }
            ReleaseKind::Episode => {
                let season_and_episode = |v: &str| {
                    patterns::fancy_matches(&patterns::SEASON_EPISODE_PATTERN, v)
                        || (patterns::matches(&patterns::SEASON, v)
                            && patterns::matches(&patterns::EPISODE, v))
                };
                let original = |v: &str| patterns::matches(&patterns::ORIGINAL_TOKEN, v);
                check(&mut problems, "standard episode format", &self.standard_episode_format, |v| {
                    (season_and_episode(v) || original(v))
                        .then_some(())
                        .ok_or("must contain season and episode numbers or Original Title".into())
                });
                check(&mut problems, "daily episode format", &self.daily_episode_format, |v| {
                    (season_and_episode(v) || patterns::matches(&patterns::AIR_DATE, v) || original(v))
                        .then_some(())
                        .ok_or("must contain Air Date, or season and episode, or Original Title".into())
                });
                check(&mut problems, "anime episode format", &self.anime_episode_format, |v| {
                    (season_and_episode(v)
                        || patterns::fancy_matches(&patterns::ABSOLUTE_EPISODE_PATTERN, v)
                        || original(v))
                    .then_some(())
                    .ok_or(
                        "must contain the absolute episode number, or season and episode, or Original Title"
                            .into(),
                    )
                });
                check(&mut problems, "series folder format", &self.series_folder_format, |v| {
                    patterns::matches(&patterns::SERIES_TITLE, v)
                        .then_some(())
                        .ok_or("must contain series title".into())
                });
                check(&mut problems, "season folder format", &self.season_folder_format, |v| {
                    patterns::matches(&patterns::SEASON_FOLDER, v)
                        .then_some(())
                        .ok_or("must contain season number".into())
                });
                check(&mut problems, "specials folder format", &self.specials_folder_format, |_| Ok(()));
            }
            ReleaseKind::Music => {
                let track = |v: &str| {
                    ((patterns::matches(&patterns::TRACK_TITLE, v) && patterns::matches(&patterns::TRACK, v))
                        || patterns::matches(&patterns::ORIGINAL_TOKEN, v))
                    .then_some(())
                    .ok_or_else(|| "must contain track title and track number, or Original Title".to_string())
                };
                check(&mut problems, "standard track format", &self.standard_track_format, track);
                check(&mut problems, "multi-disc track format", &self.multi_disc_track_format, track);
                check(&mut problems, "artist folder format", &self.artist_folder_format, |v| {
                    patterns::matches(&patterns::ARTIST_NAME, v)
                        .then_some(())
                        .ok_or("must contain artist name".into())
                });
            }
        }
        if self.colon_replacement == ColonReplacement::Custom {
            let bad: Vec<&str> = ["\\", "/", "<", ">", "?", "*", "|", "\"", ":"]
                .into_iter()
                .filter(|c| self.custom_colon_replacement.contains(c))
                .collect();
            if !bad.is_empty() {
                problems
                    .push(format!("custom colon replacement: contains illegal characters: {}", bad.join("")));
            } else if let Some(bad) = illegal_characters(&self.custom_colon_replacement) {
                problems.push(format!("custom colon replacement: contains illegal characters: {bad}"));
            }
        }
        if problems.is_empty() { Ok(()) } else { Err(problems.join("; ")) }
    }
}

/// The characters a path cannot hold anywhere: NUL and the other control characters.
fn illegal_characters(value: &str) -> Option<String> {
    let found: String = value.chars().filter(|c| c.is_control()).collect();
    (!found.is_empty()).then(|| found.escape_default().to_string())
}

/// A format must be set, without illegal characters, and pass its own rule.
fn check(
    problems: &mut Vec<String>,
    name: &str,
    value: &Option<String>,
    rule: impl Fn(&str) -> Result<(), String>,
) {
    let Some(value) = value.as_deref().filter(|v| !v.trim().is_empty()) else {
        problems.push(format!("{name}: must not be empty"));
        return;
    };
    if let Some(bad) = illegal_characters(value) {
        problems.push(format!("{name}: contains illegal characters: {bad}"));
        return;
    }
    if let Err(why) = rule(value) {
        problems.push(format!("{name}: {why}"));
    }
}
