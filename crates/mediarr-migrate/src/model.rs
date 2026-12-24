//! What the importer takes and what it reports.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// The application an install is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationSourceApp)]
pub enum SourceApp {
    Radarr,
    Sonarr,
    Lidarr,
    Prowlarr,
    Bazarr,
    Jellyseerr,
    Overseerr,
}

impl SourceApp {
    pub const ALL: [SourceApp; 7] = [
        SourceApp::Radarr,
        SourceApp::Sonarr,
        SourceApp::Lidarr,
        SourceApp::Prowlarr,
        SourceApp::Bazarr,
        SourceApp::Jellyseerr,
        SourceApp::Overseerr,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SourceApp::Radarr => "radarr",
            SourceApp::Sonarr => "sonarr",
            SourceApp::Lidarr => "lidarr",
            SourceApp::Prowlarr => "prowlarr",
            SourceApp::Bazarr => "bazarr",
            SourceApp::Jellyseerr => "jellyseerr",
            SourceApp::Overseerr => "overseerr",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            SourceApp::Radarr => "Radarr",
            SourceApp::Sonarr => "Sonarr",
            SourceApp::Lidarr => "Lidarr",
            SourceApp::Prowlarr => "Prowlarr",
            SourceApp::Bazarr => "Bazarr",
            SourceApp::Jellyseerr => "Jellyseerr",
            SourceApp::Overseerr => "Overseerr",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        Self::ALL.into_iter().find(|app| app.as_str().eq_ignore_ascii_case(text))
    }

    /// The media type whose library the application keeps.
    pub fn media_type(self) -> Option<&'static str> {
        match self {
            SourceApp::Radarr => Some("movie"),
            SourceApp::Sonarr => Some("series"),
            SourceApp::Lidarr => Some("artist"),
            _ => None,
        }
    }

    /// The version of the application's API under `/api`.
    pub fn api_base(self) -> &'static str {
        match self {
            SourceApp::Radarr | SourceApp::Sonarr => "/api/v3",
            SourceApp::Lidarr | SourceApp::Prowlarr => "/api/v1",
            SourceApp::Bazarr => "/api",
            SourceApp::Jellyseerr | SourceApp::Overseerr => "/api/v1",
        }
    }

    /// Whether the application is one of the Servarr family, which share one API shape.
    pub fn is_servarr(self) -> bool {
        matches!(self, SourceApp::Radarr | SourceApp::Sonarr | SourceApp::Lidarr | SourceApp::Prowlarr)
    }

    pub fn is_seerr(self) -> bool {
        matches!(self, SourceApp::Jellyseerr | SourceApp::Overseerr)
    }
}

/// The name an install has among those of its application when none is given.
pub const DEFAULT_INSTANCE: &str = "default";

/// An install to import from, as the user gives it: its address and API key, a copy of its
/// database, or the name of an entry of the live environment file.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MigrationSourceInput)]
pub struct SourceInput {
    pub app: SourceApp,
    /// Tells two installs of one application apart, such as `4k` or `anime`: letters, digits
    /// and `-`. `default` when left out.
    #[serde(default)]
    pub instance: Option<String>,
    /// The address of the install, with its URL base.
    #[serde(default)]
    pub url: Option<String>,
    /// The install's API key. Kept in memory for the plan only, never stored.
    #[serde(default)]
    pub api_key: Option<String>,
    /// A copy of the install's database file, read instead of its API.
    #[serde(default)]
    pub sqlite_path: Option<String>,
    /// The name of an install in the live environment file, such as `RADARR_2`: its address
    /// and key are read from there and never shown.
    #[serde(default)]
    pub live_env: Option<String>,
}

/// How an install is read.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationAccess)]
pub enum Access {
    /// Its HTTP API, with GET requests only.
    Api,
    /// A copy of its database file, opened read-only.
    Sqlite,
}

/// An install of a plan, as it is shown: never its key.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationSource)]
pub struct SourceView {
    /// `app-instance`, such as `radarr-4k`: how the report names the install.
    pub key: String,
    pub app: SourceApp,
    pub instance: String,
    pub access: Access,
    /// The address without credentials, for an install read over its API.
    #[schema(required = true)]
    pub address: Option<String>,
    #[schema(required = true)]
    pub sqlite_path: Option<String>,
    /// The entry of the live environment file it was taken from.
    #[schema(required = true)]
    pub live_env: Option<String>,
    pub has_api_key: bool,
}

/// The installs to import from together.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MigrationPlanInput)]
pub struct PlanInput {
    pub sources: Vec<SourceInput>,
    /// Where the folders the installs name are on this machine. Paths no mapping covers are
    /// kept as the installs give them.
    #[serde(default)]
    pub folder_mappings: Vec<FolderMapping>,
}

/// A folder as the installs name it, such as `/smbshares/movies` or `D:\Films`, and the same
/// folder on this machine.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MigrationFolderMapping)]
pub struct FolderMapping {
    pub from: String,
    pub to: String,
}

/// A set of installs held in memory to test, dry-run and import from. Plans are forgotten
/// when Mediarr stops, and the keys in them with them.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationPlan)]
pub struct Plan {
    pub id: String,
    pub sources: Vec<SourceView>,
    pub folder_mappings: Vec<FolderMapping>,
    pub created_at: DateTime<Utc>,
}

/// An install the live environment file lists, by name only.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationLiveSource)]
pub struct LiveSource {
    /// The entry's name, such as `RADARR_2`.
    pub name: String,
    pub app: SourceApp,
    /// The instance name the entry suggests.
    pub instance: String,
    pub has_api_key: bool,
}

/// The answer of one install to a read-only request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationConnectionTest)]
pub struct ConnectionTest {
    pub source: String,
    pub ok: bool,
    /// What the install says it is.
    #[schema(required = true)]
    pub app_name: Option<String>,
    #[schema(required = true)]
    pub version: Option<String>,
    pub message: String,
    /// The addresses of Prowlarr installs this install's indexers are synced from, as this
    /// install reaches them, when the plan does not read a Prowlarr yet.
    pub prowlarr: Vec<String>,
}

/// What to run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MigrationRunRequest)]
pub struct RunRequest {
    pub plan_id: String,
    /// Read everything and report what would be done, without importing anything.
    #[serde(default)]
    pub dry_run: bool,
    /// Import everything again over what is here: records no install changed since the last
    /// run undo what was changed in Mediarr, and those removed in Mediarr come back. Without
    /// it, a record is taken over again only when the install changed it.
    #[serde(default)]
    pub overwrite: bool,
}

/// A run that was queued as a command.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationStarted)]
pub struct Started {
    pub command_id: i64,
}

/// One record that was skipped or failed, and why.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationReason)]
pub struct Reason {
    /// What the record is called at its source.
    pub item: String,
    pub reason: String,
}

/// The counts of one kind of record of one install.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationKindCount)]
pub struct KindCount {
    /// The install, such as `radarr-4k`.
    pub source: String,
    /// The kind of record, such as `qualityProfile`.
    pub kind: String,
    /// What the kind is called.
    pub label: String,
    /// How many the install has.
    pub found: u64,
    /// Made new here.
    pub imported: u64,
    /// Matched with what was here already (from an earlier run, another install, or
    /// Mediarr's own defaults) and brought up to date in place.
    pub merged: u64,
    pub skipped: u64,
    pub failed: u64,
    /// Imported by an earlier run and not changed at the install since: left as they are here.
    #[serde(default)]
    #[schema(required = true)]
    pub unchanged: u64,
    /// Not changed at the install since an earlier run, but removed here: not brought back.
    #[serde(default)]
    #[schema(required = true)]
    pub left_removed: u64,
    /// Imported by an earlier run and changed at the install since, so brought up to date here.
    /// Those that are still here are counted as merged too.
    #[serde(default)]
    #[schema(required = true)]
    pub updated: u64,
    /// What was brought up to date, the first ones of each kind.
    #[serde(default)]
    #[schema(required = true)]
    pub updated_items: Vec<String>,
    /// What was left removed, the first ones of each kind.
    #[serde(default)]
    #[schema(required = true)]
    pub left_removed_items: Vec<String>,
    /// Why records were skipped, the first ones of each kind.
    pub skipped_reasons: Vec<Reason>,
    /// Why records failed, the first ones of each kind.
    pub failed_reasons: Vec<Reason>,
}

/// A setting of an install that has no place here, or not in the same form.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationUnmappedSetting)]
pub struct UnmappedSetting {
    pub source: String,
    /// Where it was: `naming`, `downloadClient: SABnzbd`, `settings: general`.
    pub area: String,
    pub setting: String,
    /// The value, unless it is a secret.
    #[schema(required = true)]
    pub value: Option<String>,
    pub reason: String,
}

/// A credential the install's API does not give out, so it was not imported: it has to be
/// entered again here.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationMaskedCredential)]
pub struct MaskedCredential {
    pub source: String,
    /// What it belongs to: `indexer: NZBgeek`, `downloadClient: qBittorrent`.
    pub area: String,
    pub field: String,
}

/// How a source fared as a whole.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationSourceOutcome)]
pub struct SourceOutcome {
    pub key: String,
    pub app: SourceApp,
    pub access: Access,
    /// Whether everything that was asked of it could be read.
    pub read: bool,
    #[schema(required = true)]
    pub version: Option<String>,
    pub message: String,
}

/// The reconciliation report of a run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationReport)]
pub struct Report {
    pub dry_run: bool,
    pub started_at: DateTime<Utc>,
    #[schema(required = true)]
    pub finished_at: Option<DateTime<Utc>>,
    /// `running`, `completed`, `failed` or `refused`.
    pub status: String,
    pub message: String,
    pub sources: Vec<SourceOutcome>,
    pub counts: Vec<KindCount>,
    pub unmapped: Vec<UnmappedSetting>,
    pub masked: Vec<MaskedCredential>,
}

/// A run as it is listed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationRunSummary)]
pub struct RunSummary {
    pub id: i64,
    pub dry_run: bool,
    pub status: String,
    pub sources: Vec<String>,
    pub started_at: DateTime<Utc>,
    #[schema(required = true)]
    pub finished_at: Option<DateTime<Utc>>,
    pub imported: i64,
    pub merged: i64,
    pub skipped: i64,
    pub failed: i64,
    /// Records no install changed since they were imported, which were left as they are.
    pub unchanged: i64,
    /// Records that were removed here, and which no install changed since.
    pub left_removed: i64,
    pub message: String,
}

/// A run with its whole report.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationRunDetail)]
pub struct RunDetail {
    #[serde(flatten)]
    #[schema(inline)]
    pub summary: RunSummary,
    pub report: Report,
}

/// What the importer is doing, as the event bus carries it while a run goes on.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationProgress)]
pub struct Progress {
    pub run_id: i64,
    pub dry_run: bool,
    /// `reading`, `importing` or `done`.
    pub stage: String,
    pub source: String,
    pub kind: String,
    pub done: u64,
    pub total: u64,
    pub message: String,
}

/// Whether imports can be run now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MigrationStatus)]
pub struct Status {
    /// Whether this instance is in safe mode. A real import sets the mark that keeps it so.
    pub safe_mode: bool,
    /// The command of a run that is going on.
    #[schema(required = true)]
    pub running_command: Option<i64>,
    /// How far the run going on has come.
    #[schema(required = true)]
    pub progress: Option<Progress>,
    /// The applications that can be imported from.
    pub apps: Vec<SourceApp>,
}
