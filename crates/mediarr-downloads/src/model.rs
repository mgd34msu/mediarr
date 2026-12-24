//! The shapes downloads are handed around in: what a client reports about one download, what
//! a release that is grabbed carries, and what a client is asked to add.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};

/// How a release is downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DownloadProtocol)]
pub enum Protocol {
    Torrent,
    Usenet,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::Torrent => "torrent",
            Protocol::Usenet => "usenet",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "torrent" => Some(Protocol::Torrent),
            "usenet" => Some(Protocol::Usenet),
            _ => None,
        }
    }
}

/// Where a download is, as its client tells it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DownloadItemStatus)]
pub enum ItemStatus {
    Queued,
    Paused,
    Downloading,
    Completed,
    Failed,
    /// Something is wrong that the client may get over by itself; failed-download handling
    /// leaves it alone.
    Warning,
    /// A release waiting to be grabbed, never a client's download: held back by a delay
    /// profile or the minimum age.
    Delay,
    /// A release waiting to be grabbed because no download client could take it.
    DownloadClientUnavailable,
    /// A release kept in reserve in case the one grabbed for the same thing fails.
    Fallback,
    /// The client reports a state this version does not know. Nothing is done with the
    /// download (no import, no failed-download handling) until the state is one it knows.
    Unknown,
}

/// One download as its client reports it.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientItem {
    /// The client's own id for it: the info hash of a torrent, the job id of a usenet client.
    pub download_id: String,
    #[schema(required = true)]
    pub category: Option<String>,
    pub title: String,
    /// Bytes in all.
    pub total_size: i64,
    /// Bytes still to come.
    pub remaining_size: i64,
    /// Seconds until it is done, when the client says.
    #[schema(required = true)]
    pub remaining_time: Option<i64>,
    #[schema(required = true)]
    pub seed_ratio: Option<f64>,
    /// Where the finished download is, as a path on this machine: remote path mappings applied.
    #[schema(required = true)]
    pub output_path: Option<String>,
    #[schema(required = true)]
    pub message: Option<String>,
    pub status: ItemStatus,
    /// The download is protected by a password and cannot be unpacked.
    pub is_encrypted: bool,
    /// The files may be moved instead of copied: the client is done with them.
    pub can_move_files: bool,
    /// The download may be removed from the client: it is done, seeding included.
    pub can_be_removed: bool,
    /// Mediarr already removed it from the client.
    pub removed: bool,
    /// Peers with the whole download the client is connected to, when the client says.
    #[schema(required = true)]
    pub seeds: Option<i64>,
    /// Other peers the client is connected to, when the client says.
    #[schema(required = true)]
    pub peers: Option<i64>,
    /// The client is still fetching the torrent's metadata (a magnet link).
    pub fetching_metadata: bool,
}

impl ClientItem {
    /// A download that only has its id, title and state so far.
    pub fn new(download_id: impl Into<String>, title: impl Into<String>, status: ItemStatus) -> Self {
        Self {
            download_id: download_id.into(),
            category: None,
            title: title.into(),
            total_size: 0,
            remaining_size: 0,
            remaining_time: None,
            seed_ratio: None,
            output_path: None,
            message: None,
            status,
            is_encrypted: false,
            can_move_files: false,
            can_be_removed: false,
            removed: false,
            seeds: None,
            peers: None,
            fetching_metadata: false,
        }
    }
}

/// What a client says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ClientStatus {
    /// The client runs on this machine.
    pub is_localhost: bool,
    /// The client sorts finished downloads into folders of its own (SABnzbd's and NZBGet's
    /// sorting); then Mediarr may not find them. Names the sorting when there is one.
    #[schema(required = true)]
    pub sorting_mode: Option<String>,
    /// The client removes downloads by itself once they are done, possibly before Mediarr
    /// imported them.
    pub removes_completed_downloads: bool,
    /// The folders finished downloads end up in, as paths on this machine.
    pub output_root_folders: Vec<String>,
}

/// How long a torrent is to be seeded.
#[derive(Debug, Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SeedGoals)]
pub struct SeedConfig {
    /// Upload this many times the size of the torrent.
    #[serde(default)]
    pub ratio: Option<f64>,
    /// Seed for this many minutes.
    #[serde(default)]
    pub seed_time: Option<i64>,
}

impl SeedConfig {
    pub fn is_set(&self) -> bool {
        self.ratio.is_some() || self.seed_time.is_some()
    }
}

/// Where a release that is grabbed was found.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseSource {
    #[default]
    Unknown,
    /// The indexers' lists of new releases.
    Rss,
    /// A search Mediarr started on its own.
    Search,
    /// A search a person started for a title.
    UserInvokedSearch,
    /// A person picked the release from search results.
    InteractiveSearch,
    /// Sent to Mediarr from outside.
    ReleasePush,
}

impl ReleaseSource {
    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseSource::Unknown => "unknown",
            ReleaseSource::Rss => "rss",
            ReleaseSource::Search => "search",
            ReleaseSource::UserInvokedSearch => "userInvokedSearch",
            ReleaseSource::InteractiveSearch => "interactiveSearch",
            ReleaseSource::ReleasePush => "releasePush",
        }
    }
}

/// A release, as an indexer described it, that is to be downloaded.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = GrabRelease)]
pub struct Release {
    pub title: String,
    pub protocol: Protocol,
    /// Where the NZB or torrent file is, or a magnet link.
    pub download_url: String,
    /// The indexer's id for the release.
    #[serde(default)]
    pub guid: Option<String>,
    /// A magnet link the indexer gave besides the download address.
    #[serde(default)]
    pub magnet_url: Option<String>,
    /// The info hash of a torrent, when the indexer said it.
    #[serde(default)]
    pub info_hash: Option<String>,
    /// Name of the indexer it came from.
    #[serde(default)]
    pub indexer: Option<String>,
    #[serde(default)]
    pub indexer_id: Option<i64>,
    /// The download client the indexer is set to send its releases to.
    #[serde(default)]
    pub download_client_id: Option<i64>,
    /// Bytes.
    #[serde(default)]
    pub size: Option<i64>,
    #[serde(default)]
    pub published_at: Option<DateTime<Utc>>,
    /// How long the indexer wants it seeded.
    #[serde(default)]
    pub seed: SeedConfig,
    /// Headers the indexer needs on the request for the file, such as its key.
    #[serde(default)]
    pub download_headers: BTreeMap<String, String>,
    /// The name of the release's quality, as the decision engine saw it.
    #[serde(default)]
    pub quality: Option<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    /// Flags the indexer set: freeleech, internal, scene and the like.
    #[serde(default)]
    pub indexer_flags: Vec<String>,
    /// It holds a whole season, so the season pack seed time of its indexer is the one that
    /// counts. False when that is not known, as for releases stored without it.
    #[serde(default)]
    pub season_pack: bool,
    #[serde(default)]
    pub source: ReleaseSource,
}

/// What a grabbed release is for.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GrabTarget {
    /// The media type of the title; none for a release that is not for the library.
    #[serde(default)]
    pub media_type: Option<String>,
    #[serde(default)]
    pub title_id: Option<i64>,
    /// The tracked version the release is for.
    #[serde(default)]
    pub version_id: Option<i64>,
    /// The items of the title it holds: episodes, tracks.
    #[serde(default)]
    pub item_ids: Vec<i64>,
    /// The title's tags: a client with tags only takes releases for titles with one of them.
    #[serde(default)]
    pub tags: Vec<i64>,
    /// The release is of something that came out within the last 14 days; clients give
    /// those their recent priority.
    #[serde(default)]
    pub recent: bool,
}

/// What a client is handed to add.
#[derive(Debug, Clone)]
pub enum Payload {
    /// A magnet link, with the info hash read from it.
    Magnet { uri: String, hash: String },
    /// The contents of a torrent file, with its info hash.
    TorrentFile { file_name: String, bytes: bytes::Bytes, hash: String },
    /// The contents of an NZB file.
    Nzb { file_name: String, bytes: bytes::Bytes },
}

/// A request to a client to add a release.
#[derive(Debug, Clone)]
pub struct AddRequest<'a> {
    pub payload: Payload,
    pub release: &'a Release,
    /// The media type it is for; its category, priority and folder are used.
    pub media_type: Option<&'a str>,
    pub recent: bool,
}

impl AddRequest<'_> {
    pub fn seed(&self) -> SeedConfig {
        self.release.seed
    }
}

/// One thing a test of a client found wrong.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestFailure {
    /// The setting it is about, when it is about one.
    #[schema(required = true)]
    pub field: Option<String>,
    pub message: String,
    /// It works, but not as well as it could.
    pub warning: bool,
    /// More on what to do about it.
    #[schema(required = true)]
    pub detail: Option<String>,
}

impl TestFailure {
    pub fn error(field: Option<&str>, message: impl Into<String>) -> Self {
        Self { field: field.map(str::to_string), message: message.into(), warning: false, detail: None }
    }

    pub fn warning(field: Option<&str>, message: impl Into<String>) -> Self {
        Self { field: field.map(str::to_string), message: message.into(), warning: true, detail: None }
    }

    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = Some(detail.into());
        self
    }

    /// The failure a client's error amounts to: tied to the connection settings when the
    /// client could not be reached or refused the credentials.
    pub fn from_error(error: &crate::Error) -> Self {
        let field = match error {
            crate::Error::Unreachable { .. } => Some("host"),
            crate::Error::Authentication { .. } => Some("password"),
            _ => None,
        };
        Self::error(field, error.to_string())
    }
}
