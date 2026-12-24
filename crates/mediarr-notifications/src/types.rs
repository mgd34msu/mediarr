//! What the API shows and takes.

use chrono::{DateTime, Utc};
use mediarr_core::announce::{AnnouncementKind, NotificationType};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::fields::Field;

/// Which announcements a notification is set to send.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = NotificationTriggers)]
pub struct Triggers {
    pub on_grab: bool,
    pub on_download: bool,
    pub on_upgrade: bool,
    pub on_rename: bool,
    pub on_title_added: bool,
    pub on_title_delete: bool,
    pub on_file_delete: bool,
    pub on_file_delete_for_upgrade: bool,
    pub on_health_issue: bool,
    /// Whether health warnings are sent too, and not only errors.
    pub include_health_warnings: bool,
    pub on_health_restored: bool,
    pub on_application_update: bool,
    pub on_manual_interaction_required: bool,
    /// Every file of a download was imported (upstream's `OnImportComplete`).
    pub on_import_complete: bool,
    /// When a subtitle is downloaded, upgraded, uploaded or translated.
    pub on_subtitle_download: bool,
    /// An album (an item below a title) was deleted (upstream Lidarr's `OnAlbumDelete`).
    pub on_item_delete: bool,
    /// The tags of a file were written (upstream Lidarr's `OnTrackRetag`).
    pub on_retag: bool,
    /// A download failed in its client (upstream Lidarr's `OnDownloadFailure`).
    pub on_download_failure: bool,
    /// Files of a download could not be imported (upstream Lidarr's `OnImportFailure`).
    pub on_import_failure: bool,
    /// When the TRaSH guide sync or a maintenance rule did something or wants a look.
    pub on_maintenance: bool,
    /// When something happens to a request or an issue (upstream Seerr's notification agents).
    pub on_request: bool,
    /// The request and issue events sent; empty for every event (upstream Seerr's `types`).
    pub request_types: Vec<NotificationType>,
}

impl Triggers {
    /// Whether any announcement is sent at all.
    pub fn any(&self) -> bool {
        self.on_grab
            || self.on_download
            || self.on_upgrade
            || self.on_rename
            || self.on_title_added
            || self.on_title_delete
            || self.on_file_delete
            || self.on_file_delete_for_upgrade
            || self.on_health_issue
            || self.on_health_restored
            || self.on_application_update
            || self.on_manual_interaction_required
            || self.on_import_complete
            || self.on_subtitle_download
            || self.on_item_delete
            || self.on_retag
            || self.on_download_failure
            || self.on_import_failure
            || self.on_maintenance
            || self.on_request
    }
}

/// A notification as it is created or changed.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationInput)]
pub struct Input {
    pub name: String,
    /// The kind of target: one of the `id`s of the kinds.
    pub implementation: String,
    /// The settings of the kind; a secret sent as `********` keeps its stored value.
    #[serde(default)]
    pub settings: Value,
    #[serde(flatten)]
    #[schema(inline)]
    pub triggers: Triggers,
    /// Ids of tags: only titles with one of them are told about.
    #[serde(default)]
    pub tags: Vec<i64>,
    /// Ids of media types: only their titles are told about, and with none those of every one.
    /// What is about no title, and notices of requests and issues, are always told. Left out, a
    /// stored notification keeps its own.
    #[serde(default)]
    pub media_types: Option<Vec<String>>,
}

/// How a notification has been doing.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationStatus)]
pub struct StatusView {
    pub failing_since: Option<DateTime<Utc>>,
    pub last_failure: Option<DateTime<Utc>>,
    pub disabled_till: Option<DateTime<Utc>>,
    pub last_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationView)]
pub struct View {
    pub id: i64,
    pub name: String,
    pub implementation: String,
    pub implementation_name: String,
    /// Settings with every secret shown as `********`.
    pub settings: Value,
    #[serde(flatten)]
    #[schema(inline)]
    pub triggers: Triggers,
    /// Whether any announcement is sent at all.
    pub enabled: bool,
    pub tags: Vec<i64>,
    /// Ids of the media types it is told about; empty for every one.
    pub media_types: Vec<String>,
    pub status: Option<StatusView>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// One kind of target and what it asks for.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationKind)]
pub struct KindView {
    pub id: String,
    pub name: String,
    pub link: String,
    /// Said above the form.
    pub message: Option<String>,
    /// The announcements the target is told about; the others are greyed in the form.
    pub supports: Vec<AnnouncementKind>,
    pub fields: Vec<Field>,
    /// The settings and triggers a new one starts with.
    pub defaults: Value,
}

/// The outcome of a test.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationTestResult)]
pub struct TestResult {
    /// The notification, when it was saved.
    pub id: Option<i64>,
    pub name: String,
    pub is_valid: bool,
    pub error: Option<String>,
}

/// What a form action asks.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = NotificationActionInput)]
pub struct ActionInput {
    pub implementation: String,
    /// The saved notification whose secrets masked settings stand for.
    #[serde(default)]
    pub id: Option<i64>,
    #[serde(default)]
    pub settings: Value,
    /// Further values the action is given: what a sign in came back with.
    #[serde(default)]
    pub query: std::collections::BTreeMap<String, String>,
}

/// A service Apprise delivers to, and how its URLs are written.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AppriseServiceView {
    /// The plugin's name: `discord`, `matrix`.
    pub id: String,
    pub name: String,
    /// The URL schemes, the secure one first where there are two.
    pub schemes: Vec<String>,
    /// How URLs for it are written, `{schema}` standing for one of the schemes.
    pub templates: Vec<String>,
    pub setup_url: String,
}

impl From<&crate::apprise::AppriseService> for AppriseServiceView {
    fn from(s: &crate::apprise::AppriseService) -> Self {
        Self {
            id: s.id.into(),
            name: s.name.into(),
            schemes: s.schemes.iter().map(|x| x.to_string()).collect(),
            templates: s.templates.iter().map(|x| x.to_string()).collect(),
            setup_url: s.setup_url.into(),
        }
    }
}
