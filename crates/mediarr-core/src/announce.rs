//! What happened to the library, said once for everyone who tells people about it.
//!
//! The event bus carries changes to resources for the pages that show them. Announcements are
//! the other thing it carries: a release was grabbed, a file was imported, a title was added
//! or deleted, health went wrong. Every media type announces through
//! [`crate::EventBus::announce`] in the same shape; the notification targets, custom scripts
//! and media servers listen with [`crate::EventBus::subscribe_announcements`] and never need
//! to know which media type spoke.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The kinds of announcement, each of which a notification can be set to send.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AnnouncementKind {
    /// A release was sent to a download client.
    Grab,
    /// A file was imported, and it is not an upgrade.
    Download,
    /// A file was imported in place of one that was there.
    Upgrade,
    /// Files were renamed.
    Rename,
    /// A title was added to the library.
    TitleAdded,
    /// A title was removed from the library.
    TitleDelete,
    /// A file was deleted: by a person, or because it was gone from the disk.
    FileDelete,
    /// A file was deleted to make way for an upgrade.
    FileDeleteForUpgrade,
    /// A health check found something wrong.
    HealthIssue,
    /// Something a health check had found is no longer wrong.
    HealthRestored,
    /// A new version of the application was installed.
    ApplicationUpdate,
    /// A download finished but cannot be imported without a person deciding.
    ManualInteractionRequired,
    /// Every file of a download was imported.
    ImportComplete,
    /// A subtitle was downloaded, upgraded, uploaded or translated.
    SubtitleDownload,
    /// An item below a title (an album) was removed from the library.
    ItemDelete,
    /// The tags inside a file were written.
    Retag,
    /// A download failed in its client.
    DownloadFailure,
    /// A download finished but some or all of its files could not be imported.
    ImportFailure,
    /// Housekeeping of the library or of its settings did something or wants a look: the
    /// TRaSH guide sync, maintenance rules.
    Maintenance,
    /// Something happened to a request or an issue of the request platform.
    Request,
}

impl AnnouncementKind {
    pub const ALL: [AnnouncementKind; 20] = [
        AnnouncementKind::Grab,
        AnnouncementKind::Download,
        AnnouncementKind::Upgrade,
        AnnouncementKind::Rename,
        AnnouncementKind::TitleAdded,
        AnnouncementKind::TitleDelete,
        AnnouncementKind::FileDelete,
        AnnouncementKind::FileDeleteForUpgrade,
        AnnouncementKind::HealthIssue,
        AnnouncementKind::HealthRestored,
        AnnouncementKind::ApplicationUpdate,
        AnnouncementKind::ManualInteractionRequired,
        AnnouncementKind::ImportComplete,
        AnnouncementKind::SubtitleDownload,
        AnnouncementKind::ItemDelete,
        AnnouncementKind::Retag,
        AnnouncementKind::DownloadFailure,
        AnnouncementKind::ImportFailure,
        AnnouncementKind::Maintenance,
        AnnouncementKind::Request,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            AnnouncementKind::Grab => "grab",
            AnnouncementKind::Download => "download",
            AnnouncementKind::Upgrade => "upgrade",
            AnnouncementKind::Rename => "rename",
            AnnouncementKind::TitleAdded => "titleAdded",
            AnnouncementKind::TitleDelete => "titleDelete",
            AnnouncementKind::FileDelete => "fileDelete",
            AnnouncementKind::FileDeleteForUpgrade => "fileDeleteForUpgrade",
            AnnouncementKind::HealthIssue => "healthIssue",
            AnnouncementKind::HealthRestored => "healthRestored",
            AnnouncementKind::ApplicationUpdate => "applicationUpdate",
            AnnouncementKind::ManualInteractionRequired => "manualInteractionRequired",
            AnnouncementKind::ImportComplete => "importComplete",
            AnnouncementKind::SubtitleDownload => "subtitleDownload",
            AnnouncementKind::ItemDelete => "itemDelete",
            AnnouncementKind::Retag => "retag",
            AnnouncementKind::DownloadFailure => "downloadFailure",
            AnnouncementKind::ImportFailure => "importFailure",
            AnnouncementKind::Maintenance => "maintenance",
            AnnouncementKind::Request => "request",
        }
    }
}

/// A picture of the title, as far as one is known.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedImage)]
pub struct Image {
    /// `poster`, `fanart`, `banner`, `logo`...
    pub kind: String,
    /// Where the provider serves it.
    pub url: String,
}

/// The title an announcement is about.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedTitle)]
pub struct TitleInfo {
    pub id: i64,
    pub media_type: String,
    /// What a title of the media type is called: `Movie`, `Series`.
    pub media_label: String,
    pub name: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    pub foreign_id: String,
    /// Its identifiers at the metadata providers, by provider: `tmdb`, `imdb`, `tvdb`.
    pub links: BTreeMap<String, String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub genres: Vec<String>,
    #[schema(required = true)]
    pub original_language: Option<String>,
    /// Its three-letter code (`eng`), when the language is known.
    #[serde(default)]
    #[schema(required = true)]
    pub original_language_code: Option<String>,
    /// The labels of its tags and of the version's.
    pub tags: Vec<String>,
    /// The same tags, by id.
    pub tag_ids: Vec<i64>,
    pub images: Vec<Image>,
    /// The version the announcement is about, if it is about one.
    #[schema(required = true)]
    pub version_id: Option<i64>,
    #[schema(required = true)]
    pub version_name: Option<String>,
    /// The folder of that version.
    #[schema(required = true)]
    pub path: Option<String>,
    /// Ratings from 0 to 10, by source.
    pub ratings: BTreeMap<String, f64>,
    /// The date that matters most for the media type (in cinemas, first aired).
    #[schema(required = true)]
    pub release_date: Option<String>,
    /// What the library keeps of it beyond these fields, for who tells of a title that is gone
    /// from the library by then.
    #[serde(skip)]
    pub data: serde_json::Value,
}

/// One item of the title an announcement is about: an episode, a track.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedItem)]
pub struct ItemInfo {
    pub id: i64,
    pub kind: String,
    #[schema(required = true)]
    pub parent_number: Option<i32>,
    #[schema(required = true)]
    pub number: Option<i32>,
    pub name: String,
    #[schema(required = true)]
    pub date: Option<String>,
    /// Its identifier at the metadata provider: of an album, the MusicBrainz id.
    #[serde(skip)]
    pub foreign_id: Option<String>,
    /// What the library keeps of it beyond these fields.
    #[serde(skip)]
    pub data: serde_json::Value,
}

/// A release, as it was grabbed or imported.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedRelease)]
pub struct ReleaseInfo {
    pub title: String,
    #[schema(required = true)]
    pub indexer: Option<String>,
    /// Bytes.
    #[schema(required = true)]
    pub size: Option<i64>,
    #[schema(required = true)]
    pub quality: Option<String>,
    pub quality_version: i32,
    pub custom_formats: Vec<String>,
    pub custom_format_score: i32,
    pub languages: Vec<String>,
    #[schema(required = true)]
    pub release_group: Option<String>,
    /// Of a release of episodes, how many it says it holds: `singleEpisode`, `multiEpisode`,
    /// `seasonPack`, `multiSeasonPack` or `unknown`.
    #[serde(default)]
    #[schema(required = true)]
    pub release_type: Option<String>,
    pub indexer_flags: Vec<String>,
    /// `torrent` or `usenet`.
    #[schema(required = true)]
    pub protocol: Option<String>,
    #[schema(required = true)]
    pub download_client: Option<String>,
    /// What kind of client it is (`QBittorrent`, `Sabnzbd`).
    #[schema(required = true)]
    pub download_client_type: Option<String>,
    #[schema(required = true)]
    pub download_id: Option<String>,
    #[schema(required = true)]
    pub published_at: Option<DateTime<Utc>>,
}

/// What media analysis found in a file.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedMediaInfo)]
pub struct MediaInfoSummary {
    pub video_codec: Option<String>,
    pub video_dynamic_range: Option<String>,
    pub audio_codec: Option<String>,
    pub audio_channels: Option<f64>,
    pub audio_languages: Vec<String>,
    pub subtitles: Vec<String>,
    pub width: Option<i32>,
    pub height: Option<i32>,
}

/// A file of the library.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedFile)]
pub struct FileInfo {
    pub id: i64,
    /// Below the version's folder.
    pub relative_path: String,
    pub path: String,
    #[schema(required = true)]
    pub quality: Option<String>,
    pub quality_version: i32,
    #[schema(required = true)]
    pub release_group: Option<String>,
    #[schema(required = true)]
    pub scene_name: Option<String>,
    #[schema(required = true)]
    pub edition: Option<String>,
    /// Bytes.
    pub size: i64,
    pub languages: Vec<String>,
    pub custom_formats: Vec<String>,
    pub custom_format_score: i32,
    #[schema(required = true)]
    pub media_info: Option<MediaInfoSummary>,
    pub added_at: DateTime<Utc>,
    /// Where it came from, for an imported file.
    #[schema(required = true)]
    pub source_path: Option<String>,
    /// Where it lies in the recycle bin, for a file that made way for another.
    #[serde(default)]
    #[schema(required = true)]
    pub recycle_bin_path: Option<String>,
}

/// A file that was renamed.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedRename)]
pub struct RenamedFile {
    pub file: FileInfo,
    pub previous_relative_path: String,
    pub previous_path: String,
}

/// Why a file was deleted.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedDeleteReason)]
pub enum DeleteReason {
    #[default]
    Manual,
    MissingFromDisk,
    Upgrade,
    NoLinkedEpisodes,
    ManualOverride,
}

/// A health issue.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedHealth)]
pub struct HealthInfo {
    /// The check that found it.
    pub source: String,
    /// `notice`, `warning` or `error`.
    pub level: String,
    pub message: String,
}

/// A subtitle that was written, as an announcement describes it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AnnouncedSubtitle)]
pub struct SubtitleInfo {
    /// The language's name.
    pub language: String,
    /// `en`, `en:forced`, `en:hi`.
    pub language_code: String,
    pub forced: bool,
    pub hearing_impaired: bool,
    /// `downloaded`, `upgraded`, `manual`, `uploaded`, `translated`.
    pub action: String,
    /// What happened, in words: `English subtitles downloaded from opensubtitlescom with a
    /// score of 95.00%.`
    pub message: String,
    #[schema(required = true)]
    pub path: Option<String>,
    pub video_path: String,
}

/// What an announcement says, by kind.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", tag = "kind")]
#[schema(as = AnnouncementBody)]
// Announcements travel behind an `Arc`; the size of the largest kind costs nothing.
#[allow(clippy::large_enum_variant)]
pub enum Body {
    #[serde(rename_all = "camelCase")]
    Grab { title: TitleInfo, items: Vec<ItemInfo>, release: ReleaseInfo },
    /// A release found by searching the indexers was sent to a download client without being
    /// for a title of the library (Prowlarr's grab).
    #[serde(rename_all = "camelCase")]
    ReleaseGrab { release: ReleaseInfo },
    /// A file was imported. `deleted_files` are those it replaced; non-empty for an upgrade.
    #[serde(rename_all = "camelCase")]
    Download {
        title: TitleInfo,
        items: Vec<ItemInfo>,
        file: FileInfo,
        release: Option<ReleaseInfo>,
        deleted_files: Vec<FileInfo>,
        is_upgrade: bool,
    },
    #[serde(rename_all = "camelCase")]
    Rename { title: TitleInfo, files: Vec<RenamedFile> },
    #[serde(rename_all = "camelCase")]
    TitleAdded { title: TitleInfo },
    #[serde(rename_all = "camelCase")]
    TitleDelete { title: TitleInfo, deleted_files: bool, size: i64 },
    #[serde(rename_all = "camelCase")]
    FileDelete { title: TitleInfo, items: Vec<ItemInfo>, file: FileInfo, reason: DeleteReason },
    #[serde(rename_all = "camelCase")]
    HealthIssue { issue: HealthInfo },
    #[serde(rename_all = "camelCase")]
    HealthRestored { issue: HealthInfo },
    #[serde(rename_all = "camelCase")]
    ApplicationUpdate { message: String, previous_version: String, new_version: String },
    #[serde(rename_all = "camelCase")]
    ManualInteractionRequired {
        title: Option<TitleInfo>,
        release: ReleaseInfo,
        /// Why the download waits.
        messages: Vec<String>,
    },
    /// Every file of a download was imported: one announcement for the whole download, after
    /// the `Download` of each file.
    #[serde(rename_all = "camelCase")]
    ImportComplete {
        title: TitleInfo,
        items: Vec<ItemInfo>,
        files: Vec<FileInfo>,
        release: Option<ReleaseInfo>,
        /// The folder or file of the download.
        source_path: String,
        /// The folder the files went into.
        destination_path: String,
    },
    #[serde(rename_all = "camelCase")]
    SubtitleDownload { title: TitleInfo, items: Vec<ItemInfo>, subtitle: SubtitleInfo },
    /// Items below a title were removed: an album, with what was in it.
    #[serde(rename_all = "camelCase")]
    ItemDelete { title: TitleInfo, items: Vec<ItemInfo>, deleted_files: bool, size: i64 },
    /// The tags inside a file were written, with what changed.
    #[serde(rename_all = "camelCase")]
    Retag { title: TitleInfo, items: Vec<ItemInfo>, file: FileInfo, changes: Vec<TagChange> },
    /// A download failed in its client.
    #[serde(rename_all = "camelCase")]
    DownloadFailure { title: Option<TitleInfo>, items: Vec<ItemInfo>, release: ReleaseInfo, message: String },
    /// Files of a finished download could not be imported.
    #[serde(rename_all = "camelCase")]
    ImportFailure {
        title: Option<TitleInfo>,
        items: Vec<ItemInfo>,
        release: Option<ReleaseInfo>,
        /// Why, one line a file.
        messages: Vec<String>,
        /// The folder or file of the download.
        source_path: String,
    },
    /// Housekeeping did something or found something to look at.
    #[serde(rename_all = "camelCase")]
    Maintenance {
        /// What did it: `TRaSH Guides`, or the name of a maintenance rule.
        source: String,
        /// One line saying what happened.
        subject: String,
        /// The details, one thing per line.
        lines: Vec<String>,
    },
    /// Something happened to a request or an issue: for the requester, for those who approve,
    /// and for the services set up to hear of it.
    #[serde(rename_all = "camelCase")]
    Request { notice: RequestNotice },
}

/// One tag of a file that a retag changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = AudioTagChange)]
pub struct TagChange {
    pub field: String,
    pub old: String,
    pub new: String,
}

/// One thing that happened, to be told to whoever listens.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    pub at: DateTime<Utc>,
    pub body: Body,
}

impl Announcement {
    pub fn new(body: Body) -> Self {
        Self { at: mediarr_db::now(), body }
    }

    /// The kind a notification is set to send it by.
    pub fn kind(&self) -> AnnouncementKind {
        match &self.body {
            Body::Grab { .. } | Body::ReleaseGrab { .. } => AnnouncementKind::Grab,
            Body::Download { is_upgrade: true, .. } => AnnouncementKind::Upgrade,
            Body::Download { .. } => AnnouncementKind::Download,
            Body::Rename { .. } => AnnouncementKind::Rename,
            Body::TitleAdded { .. } => AnnouncementKind::TitleAdded,
            Body::TitleDelete { .. } => AnnouncementKind::TitleDelete,
            Body::FileDelete { reason: DeleteReason::Upgrade, .. } => AnnouncementKind::FileDeleteForUpgrade,
            Body::FileDelete { .. } => AnnouncementKind::FileDelete,
            Body::HealthIssue { .. } => AnnouncementKind::HealthIssue,
            Body::HealthRestored { .. } => AnnouncementKind::HealthRestored,
            Body::ApplicationUpdate { .. } => AnnouncementKind::ApplicationUpdate,
            Body::ManualInteractionRequired { .. } => AnnouncementKind::ManualInteractionRequired,
            Body::ImportComplete { .. } => AnnouncementKind::ImportComplete,
            Body::SubtitleDownload { .. } => AnnouncementKind::SubtitleDownload,
            Body::ItemDelete { .. } => AnnouncementKind::ItemDelete,
            Body::Retag { .. } => AnnouncementKind::Retag,
            Body::DownloadFailure { .. } => AnnouncementKind::DownloadFailure,
            Body::ImportFailure { .. } => AnnouncementKind::ImportFailure,
            Body::Maintenance { .. } => AnnouncementKind::Maintenance,
            Body::Request { .. } => AnnouncementKind::Request,
        }
    }

    /// The title the announcement is about, when it is about one.
    pub fn title(&self) -> Option<&TitleInfo> {
        match &self.body {
            Body::Grab { title, .. }
            | Body::Download { title, .. }
            | Body::Rename { title, .. }
            | Body::TitleAdded { title }
            | Body::TitleDelete { title, .. }
            | Body::FileDelete { title, .. }
            | Body::SubtitleDownload { title, .. }
            | Body::ImportComplete { title, .. }
            | Body::ItemDelete { title, .. }
            | Body::Retag { title, .. } => Some(title),
            Body::ManualInteractionRequired { title, .. }
            | Body::DownloadFailure { title, .. }
            | Body::ImportFailure { title, .. } => title.as_ref(),
            Body::HealthIssue { .. }
            | Body::HealthRestored { .. }
            | Body::ApplicationUpdate { .. }
            | Body::ReleaseGrab { .. }
            | Body::Maintenance { .. }
            | Body::Request { .. } => None,
        }
    }
}

// ---- the request platform ----

/// The events users of the request platform can be told about (upstream Seerr's
/// `Notification`).
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum NotificationType {
    /// A request waits for approval.
    RequestPending,
    /// A request was made by itself, from a watchlist.
    RequestAutoRequested,
    RequestAutoApproved,
    RequestApproved,
    RequestDeclined,
    RequestAvailable,
    RequestFailed,
    IssueCreated,
    IssueComment,
    IssueResolved,
    IssueReopened,
    /// A message sent to try the settings of a service.
    #[default]
    TestNotification,
}

impl NotificationType {
    /// Every type a person can choose to hear about; the test is always delivered.
    pub const CHOOSABLE: [NotificationType; 11] = [
        NotificationType::RequestPending,
        NotificationType::RequestAutoRequested,
        NotificationType::RequestAutoApproved,
        NotificationType::RequestApproved,
        NotificationType::RequestDeclined,
        NotificationType::RequestAvailable,
        NotificationType::RequestFailed,
        NotificationType::IssueCreated,
        NotificationType::IssueComment,
        NotificationType::IssueResolved,
        NotificationType::IssueReopened,
    ];

    /// Upstream Seerr's name of the event, which webhooks are given as `notification_type`.
    pub fn upstream_name(self) -> &'static str {
        match self {
            NotificationType::RequestPending => "MEDIA_PENDING",
            NotificationType::RequestAutoRequested => "MEDIA_AUTO_REQUESTED",
            NotificationType::RequestAutoApproved => "MEDIA_AUTO_APPROVED",
            NotificationType::RequestApproved => "MEDIA_APPROVED",
            NotificationType::RequestDeclined => "MEDIA_DECLINED",
            NotificationType::RequestAvailable => "MEDIA_AVAILABLE",
            NotificationType::RequestFailed => "MEDIA_FAILED",
            NotificationType::IssueCreated => "ISSUE_CREATED",
            NotificationType::IssueComment => "ISSUE_COMMENT",
            NotificationType::IssueResolved => "ISSUE_RESOLVED",
            NotificationType::IssueReopened => "ISSUE_REOPENED",
            NotificationType::TestNotification => "TEST_NOTIFICATION",
        }
    }

    /// The event in words: `Request Pending Approval`.
    pub fn label(self) -> &'static str {
        match self {
            NotificationType::RequestPending => "Request Pending Approval",
            NotificationType::RequestAutoRequested => "Request Automatically Submitted",
            NotificationType::RequestAutoApproved => "Request Automatically Approved",
            NotificationType::RequestApproved => "Request Approved",
            NotificationType::RequestDeclined => "Request Declined",
            NotificationType::RequestAvailable => "Request Available",
            NotificationType::RequestFailed => "Request Failed",
            NotificationType::IssueCreated => "Issue Reported",
            NotificationType::IssueComment => "Issue Comment",
            NotificationType::IssueResolved => "Issue Resolved",
            NotificationType::IssueReopened => "Issue Reopened",
            NotificationType::TestNotification => "Test Notification",
        }
    }

    pub fn is_issue(self) -> bool {
        matches!(
            self,
            NotificationType::IssueCreated
                | NotificationType::IssueComment
                | NotificationType::IssueResolved
                | NotificationType::IssueReopened
        )
    }

    /// Whether a list of chosen types takes this one in: an empty list takes every type, and
    /// the test is taken by every list.
    pub fn chosen_in(self, types: &[NotificationType]) -> bool {
        types.is_empty() || self == NotificationType::TestNotification || types.contains(&self)
    }
}

/// A user, as a notice names them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticeUser {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    #[schema(required = true)]
    pub email: Option<String>,
    #[schema(required = true)]
    pub avatar: Option<String>,
    /// How the user is reached at Discord and Telegram, and their account at the Jellyfin or
    /// Emby server, for webhooks that ask for it. Left out wherever a notice is written down:
    /// these are nobody else's business.
    #[serde(skip)]
    pub discord_ids: Vec<String>,
    #[serde(skip)]
    pub telegram_chat_id: Option<String>,
    #[serde(skip)]
    pub media_server_user_id: Option<String>,
}

/// The title a notice is about, as the request platform knows it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticeMedia {
    /// The media type: `movie`, `series`, `artist`.
    pub media_type: String,
    /// The id at the media type's metadata source.
    pub foreign_id: String,
    #[schema(required = true)]
    pub tmdb_id: Option<i64>,
    #[schema(required = true)]
    pub tvdb_id: Option<i64>,
    #[schema(required = true)]
    pub imdb_id: Option<String>,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    #[schema(required = true)]
    pub overview: Option<String>,
    /// How much of it is there: `unknown`, `pending`, `processing`, `partiallyAvailable`,
    /// `available`, `blocklisted`, `deleted`.
    pub status: String,
    pub status_4k: String,
    /// What Plex knows it by, in a form other than 4K and in 4K, when Plex has it.
    #[serde(default)]
    #[schema(required = true)]
    pub plex_rating_key: Option<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub plex_rating_key_4k: Option<String>,
    /// What Jellyfin or Emby knows it by, when it has it.
    #[serde(default)]
    #[schema(required = true)]
    pub jellyfin_media_id: Option<String>,
}

/// The request a notice is about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticeRequest {
    pub id: i64,
    pub requested_by: NoticeUser,
    /// Who approved or declined it, when someone did.
    #[schema(required = true)]
    pub modified_by: Option<NoticeUser>,
    pub is_4k: bool,
    /// What of the title was asked for, when not all of it: `Season 1`, an album.
    pub items: Vec<String>,
    /// `pending`, `approved`, `declined`, `failed`, `completed`.
    pub status: String,
}

/// The issue a notice is about.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticeIssue {
    pub id: i64,
    /// `video`, `audio`, `subtitles`, `other`.
    pub kind: String,
    /// `open`, `resolved`.
    pub status: String,
    pub reported_by: NoticeUser,
    #[schema(required = true)]
    pub modified_by: Option<NoticeUser>,
    #[schema(required = true)]
    pub season: Option<i32>,
    #[schema(required = true)]
    pub episode: Option<i32>,
    /// What the reporter wrote first.
    pub message: String,
}

/// A comment on an issue.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticeComment {
    pub user: NoticeUser,
    pub message: String,
}

/// A line of a notice besides its message: `Requested Seasons: 1, 2`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticeField {
    pub name: String,
    pub value: String,
}

/// Why a user is told: as the requester or reporter, or as someone who approves or manages.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum RecipientRole {
    #[default]
    User,
    Manager,
}

/// A user a notice is for, with where they can be reached and which ways they want to hear of
/// this notice.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NoticeRecipient {
    pub user: NoticeUser,
    pub role: RecipientRole,
    /// The ways of delivery (`email`, `discord`, `telegram`, `pushover`, `pushbullet`,
    /// `webpush`) by which the user wants to hear of this notice.
    pub agents: Vec<String>,
    /// Where email goes: the address the user gave for notifications, or their own.
    #[schema(required = true)]
    pub email: Option<String>,
    /// A public PGP key email to the user is encrypted with.
    #[schema(required = true)]
    pub pgp_key: Option<String>,
    /// Discord user ids to mention.
    pub discord_ids: Vec<String>,
    #[schema(required = true)]
    pub telegram_chat_id: Option<String>,
    #[schema(required = true)]
    pub telegram_thread_id: Option<String>,
    pub telegram_silent: bool,
    #[schema(required = true)]
    pub pushover_user_key: Option<String>,
    #[schema(required = true)]
    pub pushover_application_token: Option<String>,
    #[schema(required = true)]
    pub pushover_sound: Option<String>,
    #[schema(required = true)]
    pub pushbullet_access_token: Option<String>,
}

impl NoticeRecipient {
    pub fn wants(&self, agent: &str) -> bool {
        self.agents.iter().any(|a| a == agent)
    }
}

/// Something that happened on the request platform, as notifications tell it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RequestNotice {
    pub event: NotificationType,
    /// One line: `New Movie Request`.
    pub subject: String,
    /// The text: what was asked for and by whom.
    pub message: String,
    /// The poster, as the provider serves it.
    #[schema(required = true)]
    pub image: Option<String>,
    /// The page of the interface to open, below the application's address: `/requests`.
    #[schema(required = true)]
    pub link: Option<String>,
    #[schema(required = true)]
    pub media: Option<NoticeMedia>,
    #[schema(required = true)]
    pub request: Option<NoticeRequest>,
    #[schema(required = true)]
    pub issue: Option<NoticeIssue>,
    #[schema(required = true)]
    pub comment: Option<NoticeComment>,
    pub extra: Vec<NoticeField>,
    /// How many requests wait for approval, for those who approve.
    #[schema(required = true)]
    pub pending_requests: Option<u64>,
    pub recipients: Vec<NoticeRecipient>,
}
