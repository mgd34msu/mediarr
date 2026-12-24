//! The shapes media servers are handed around in.

use chrono::{DateTime, Utc};

/// The kind of media server.
#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MediaServerKind {
    Plex,
    Jellyfin,
    Emby,
}

impl MediaServerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaServerKind::Plex => "plex",
            MediaServerKind::Jellyfin => "jellyfin",
            MediaServerKind::Emby => "emby",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "plex" => Some(MediaServerKind::Plex),
            "jellyfin" => Some(MediaServerKind::Jellyfin),
            "emby" => Some(MediaServerKind::Emby),
            _ => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MediaServerKind::Plex => "Plex",
            MediaServerKind::Jellyfin => "Jellyfin",
            MediaServerKind::Emby => "Emby",
        }
    }

    /// The port the server listens on when nobody changed it.
    pub fn default_port(self) -> u16 {
        match self {
            MediaServerKind::Plex => 32400,
            MediaServerKind::Jellyfin | MediaServerKind::Emby => 8096,
        }
    }
}

/// What a library holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MediaServerLibraryKind {
    Movie,
    Show,
    Artist,
    /// Films and series together (Jellyfin and Emby).
    Mixed,
    Other,
}

impl MediaServerLibraryKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaServerLibraryKind::Movie => "movie",
            MediaServerLibraryKind::Show => "show",
            MediaServerLibraryKind::Artist => "artist",
            MediaServerLibraryKind::Mixed => "mixed",
            MediaServerLibraryKind::Other => "other",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "movie" => MediaServerLibraryKind::Movie,
            "show" => MediaServerLibraryKind::Show,
            "artist" => MediaServerLibraryKind::Artist,
            "mixed" => MediaServerLibraryKind::Mixed,
            _ => MediaServerLibraryKind::Other,
        }
    }
}

/// A media server as it is set up, with what to change about it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaServerInput {
    /// At most 200 characters; unique without regard to case.
    pub name: String,
    pub kind: MediaServerKind,
    pub host: String,
    pub port: u16,
    #[serde(default)]
    pub use_ssl: bool,
    #[serde(default)]
    pub url_base: String,
    /// Plex token or Jellyfin and Emby API key. Left out, or null, keeps the one that is set.
    #[serde(default)]
    pub token: Option<String>,
    /// The address people open the server's own pages at, for links to titles.
    #[serde(default)]
    pub external_url: Option<String>,
    #[serde(default = "yes")]
    pub enabled: bool,
    /// Read what was watched, and how often.
    #[serde(default = "yes")]
    pub sync_watch_status: bool,
    /// Ask the server to look at the folder of what was just imported; where it has no library
    /// with that path, at its libraries as a whole.
    #[serde(default = "yes")]
    pub scan_on_import: bool,
}

fn yes() -> bool {
    true
}

/// A library of a media server.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerLibrary {
    pub id: i64,
    pub server_id: i64,
    /// The server's id of the library.
    pub key: String,
    pub name: String,
    pub kind: MediaServerLibraryKind,
    pub enabled: bool,
    pub locations: Vec<String>,
    pub item_count: i64,
    #[schema(required = true)]
    pub last_scan_at: Option<DateTime<Utc>>,
}

/// A media server, as the API gives it out: the token is never part of it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerView {
    pub id: i64,
    pub name: String,
    pub kind: MediaServerKind,
    pub host: String,
    pub port: u16,
    pub use_ssl: bool,
    pub url_base: String,
    #[schema(required = true)]
    pub external_url: Option<String>,
    pub enabled: bool,
    pub sync_watch_status: bool,
    pub scan_on_import: bool,
    /// A token or key is set.
    pub has_token: bool,
    #[schema(required = true)]
    pub server_id: Option<String>,
    #[schema(required = true)]
    pub server_name: Option<String>,
    #[schema(required = true)]
    pub version: Option<String>,
    #[schema(required = true)]
    pub last_sync_at: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_error: Option<String>,
    pub libraries: Vec<MediaServerLibrary>,
}

/// What the server said about itself when it was asked.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerIdentity {
    #[schema(required = true)]
    pub server_id: Option<String>,
    #[schema(required = true)]
    pub server_name: Option<String>,
    #[schema(required = true)]
    pub version: Option<String>,
}

/// The outcome of trying a media server.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerTest {
    pub ok: bool,
    pub message: String,
    #[schema(required = true)]
    pub identity: Option<MediaServerIdentity>,
    /// The libraries the server has, when it could be asked.
    pub libraries: Vec<FoundLibrary>,
}

/// A library as the server lists it.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FoundLibrary {
    pub key: String,
    pub name: String,
    pub kind: MediaServerLibraryKind,
    pub locations: Vec<String>,
}

/// An account of a media server or of plex.tv, for signing in and importing.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerAccount {
    /// The account's id at the server or at plex.tv.
    pub external_id: String,
    /// The user name.
    pub name: String,
    #[schema(required = true)]
    pub email: Option<String>,
    /// Address of the account's picture.
    #[schema(required = true)]
    pub avatar: Option<String>,
    pub is_admin: bool,
}

/// A media server's view of one title for the request platform: whether it is there, in
/// which quality, which seasons, and whether it was watched.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerPresence {
    pub server_id: i64,
    pub server_name: String,
    pub kind: MediaServerKind,
    pub external_id: String,
    /// There is a copy in 4K; for a series, of at least one episode.
    pub is_4k: bool,
    /// There is a copy that is not in 4K; for a series, of at least one episode. A title can
    /// have both.
    pub has_standard: bool,
    /// For a series: the seasons there are, with how many episodes each has on the server.
    pub seasons: Vec<SeasonPresence>,
    /// For an artist: the albums there are, by the MusicBrainz id the server has for each: of
    /// its release group, or of one of its releases.
    pub albums: Vec<String>,
    pub play_count: i32,
    /// For a series: episodes watched, of all there are.
    pub viewed_count: i32,
    pub child_count: i32,
    #[schema(required = true)]
    pub last_played_at: Option<DateTime<Utc>>,
    /// Where the title is opened in the server's own pages, when that is known.
    #[schema(required = true)]
    pub link: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SeasonPresence {
    pub season: i32,
    /// Episodes there are, in any form.
    pub episodes: i32,
    /// Those that are there in a form other than 4K.
    pub standard_episodes: i32,
    /// Those that are there in 4K. An episode with a copy of each counts in both.
    pub four_k_episodes: i32,
    pub watched: i32,
}

/// A Plex Media Server the signed-in Plex account can reach, from plex.tv.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlexDevice {
    pub name: String,
    pub client_identifier: String,
    pub owned: bool,
    #[schema(required = true)]
    pub version: Option<String>,
    pub connections: Vec<PlexConnection>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlexConnection {
    pub protocol: String,
    pub address: String,
    pub port: u16,
    pub uri: String,
    pub local: bool,
    pub relay: bool,
}

/// What a sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerSyncResult {
    pub servers: u32,
    pub libraries: u32,
    pub items: u64,
    pub failures: Vec<String>,
}

/// What a scan after an import did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaServerScanResult {
    /// Servers that were asked to look at a folder.
    pub scanned: Vec<String>,
    /// Servers that were not asked, with why.
    pub skipped: Vec<String>,
}
