//! What a media type needs from the gateway, said by the media type itself.
//!
//! The gateway knows no media type by name. A media type that wants metadata puts a [`Needs`]
//! into its declarations (`MediaModule::declarations`); the gateway reads the declarations of
//! every registered type and serves each type from what it declared. A type that declares
//! nothing has no metadata, and asking for some is an error that says so.

use serde::{Deserialize, Serialize};

/// The kind of thing metadata is about. A provider serves one or more kinds; a media type
/// needs exactly one.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Kind {
    /// Films: one title, nothing below it.
    Movie,
    /// Series with seasons and episodes.
    Series,
    /// Artists with albums, releases and tracks.
    Music,
}

impl Kind {
    pub const ALL: [Kind; 3] = [Kind::Movie, Kind::Series, Kind::Music];

    pub fn name(self) -> &'static str {
        match self {
            Kind::Movie => "movie",
            Kind::Series => "series",
            Kind::Music => "music",
        }
    }
}

/// The metadata one media type wants and the providers it is taken from unless the user
/// chooses otherwise, each list in order of preference.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Needs {
    pub kind: Kind,
    /// Providers of search, lookup and details.
    pub lookup: Vec<String>,
    /// Providers of artwork beyond what the providers of details list themselves.
    pub artwork: Vec<String>,
    /// Providers of scene and anime numbering.
    pub mappings: Vec<String>,
}

impl Needs {
    /// The usual providers for a kind.
    ///
    /// Films come from TMDB, as in Radarr, with TVDB behind it. Series come from TVDB, as in
    /// Sonarr, then TMDB, then TVmaze, which needs no key. Music comes from MusicBrainz, as
    /// in Lidarr, with covers from the Cover Art Archive.
    pub fn of(kind: Kind) -> Self {
        let list = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
        match kind {
            Kind::Movie => Self {
                kind,
                lookup: list(&["tmdb", "tvdb"]),
                artwork: list(&["fanart"]),
                mappings: Vec::new(),
            },
            Kind::Series => Self {
                kind,
                lookup: list(&["tvdb", "tmdb", "tvmaze"]),
                artwork: list(&["fanart"]),
                mappings: list(&["thexem", "animelists"]),
            },
            Kind::Music => Self {
                kind,
                lookup: list(&["musicbrainz"]),
                artwork: list(&["coverartarchive", "fanart"]),
                mappings: Vec::new(),
            },
        }
    }
}
