//! Naming: file and folder names built from the user's formats.
//!
//! A port of upstream's `FileNameBuilder`, `NamingConfig`, `FileNameValidation` and
//! `FileNameSampleService` (reference/{radarr,sonarr,lidarr}/src/NzbDrone.Core/Organizer)
//! for every kind of release, on one token engine:
//!
//! - [`config`] is what the user sets: whether to rename, the formats, colon and illegal
//!   character handling and the multi-episode style, with upstream's defaults and checks;
//! - [`engine`] finds the tokens of a format and replaces them: casing (`{Movie Title}`,
//!   `{movie title}`, `{MOVIE TITLE}`), separators (`{Movie.Title}`), truncation
//!   (`{Movie Title:30}`), filters (`{Custom Formats:-x264}`), prefixes and suffixes kept only
//!   when the token has a value, and escaped braces;
//! - [`text`] holds the title forms (clean, "The" moved to the end, first character, with or
//!   without the year) and the cleaning of names;
//! - [`subject`] is what a name is built from; [`build`] builds names and folders for each
//!   kind; [`samples`] builds the examples the settings page previews and [`tokens`] lists
//!   every token with its example.

pub mod build;
pub mod config;
pub mod engine;
pub mod error;
pub mod samples;
pub mod subject;
pub mod text;
pub mod tokens;

pub use build::{
    build_album_folder, build_file_name, build_file_name_within, build_folder_name, build_season_folder,
    requires_absolute_episode_number, requires_episode_title,
};
pub use config::{ColonReplacement, MultiEpisodeStyle, NamingConfig};
pub use error::NamingError;
pub use samples::{NamingExamples, NamingSampleCheck, examples, sample_checks};
pub use subject::{
    NamingAlbum, NamingCustomFormat, NamingEpisode, NamingFile, NamingMediaInfo, NamingMedium, NamingSubject,
    NamingTitle, NamingTrack, NamingTranslation, SeriesType,
};
pub use tokens::{NamingToken, tokens};
