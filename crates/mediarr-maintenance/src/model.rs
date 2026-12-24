//! What the API shows and takes.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Rules run at most this often, and at least this often.
pub const MIN_INTERVAL_MINUTES: i64 = 5;
pub const MAX_INTERVAL_MINUTES: i64 = 60 * 24 * 30;
/// The longest grace period, in hours.
pub const MAX_GRACE_HOURS: i64 = 24 * 365;
/// How far back download samples reach, and so the longest stall window, in minutes.
pub const MAX_WINDOW_MINUTES: i64 = 24 * 60;

/// What a rule looks at.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceRuleKind)]
pub enum RuleKind {
    /// Downloads in the queue that do not get anywhere.
    #[default]
    Stalled,
    /// Titles of the library.
    Cleanup,
}

impl RuleKind {
    pub fn as_str(self) -> &'static str {
        match self {
            RuleKind::Stalled => "stalled",
            RuleKind::Cleanup => "cleanup",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "stalled" => Some(RuleKind::Stalled),
            "cleanup" => Some(RuleKind::Cleanup),
            _ => None,
        }
    }
}

/// How the conditions that are set combine.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceCombine)]
pub enum Combine {
    /// Every condition must hold.
    #[default]
    All,
    /// One condition is enough.
    Any,
}

/// Something a rule does to what it found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceAction)]
pub enum Action {
    /// Downloads: takes the download and its data out of the client.
    RemoveFromClient,
    /// Downloads: blocklists the release, so it is not grabbed again.
    Blocklist,
    /// Downloads: searches for another release.
    Research,
    /// Titles: takes the title out of the media servers' collections.
    RemoveFromCollections,
    /// Titles: stops monitoring every version.
    Unmonitor,
    /// Titles: deletes the files into the recycle bin; the title stays.
    DeleteFiles,
    /// Titles: removes the title from the library (with its files when `deleteFiles` is set
    /// too).
    DeleteTitle,
    /// Sends a notification saying what was done.
    Notify,
}

impl Action {
    pub fn applies_to(self, kind: RuleKind) -> bool {
        match self {
            Action::RemoveFromClient | Action::Blocklist | Action::Research => kind == RuleKind::Stalled,
            Action::RemoveFromCollections | Action::Unmonitor | Action::DeleteFiles | Action::DeleteTitle => {
                kind == RuleKind::Cleanup
            }
            Action::Notify => true,
        }
    }

    /// Whether the action deletes or removes something; safe mode refuses those.
    pub fn deletes(self) -> bool {
        matches!(
            self,
            Action::RemoveFromClient
                | Action::DeleteFiles
                | Action::DeleteTitle
                | Action::RemoveFromCollections
        )
    }

    pub fn label(self) -> &'static str {
        match self {
            Action::RemoveFromClient => "remove from client",
            Action::Blocklist => "blocklist",
            Action::Research => "search again",
            Action::RemoveFromCollections => "remove from collections",
            Action::Unmonitor => "unmonitor",
            Action::DeleteFiles => "delete files",
            Action::DeleteTitle => "delete title",
            Action::Notify => "notify",
        }
    }
}

/// When a download counts as stalled. Each condition that is set is checked; how they
/// combine is the rule's `combine`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = MaintenanceStalledConditions)]
pub struct StalledConditions {
    /// Nothing more was downloaded for this many minutes.
    #[schema(required = true)]
    pub no_progress_minutes: Option<i64>,
    /// No seeds and no peers for this many minutes (torrents whose client says).
    #[schema(required = true)]
    pub no_peers_minutes: Option<i64>,
    /// Still fetching the torrent's metadata after this many minutes.
    #[schema(required = true)]
    pub metadata_minutes: Option<i64>,
    /// Slower than this many KiB/s on average over `slowMinutes`.
    #[schema(required = true)]
    pub slow_below_kib: Option<i64>,
    /// The window the speed is averaged over.
    pub slow_minutes: i64,
    /// Finished, but the import failed or is blocked.
    pub failed_import: bool,
}

impl StalledConditions {
    pub fn any_set(&self) -> bool {
        self.no_progress_minutes.is_some()
            || self.no_peers_minutes.is_some()
            || self.metadata_minutes.is_some()
            || self.slow_below_kib.is_some()
            || self.failed_import
    }
}

/// Whose watching counts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceWatchedBy)]
pub enum WatchedBy {
    /// Every account of the media servers watched it whole.
    All,
    /// At least one account watched it whole.
    Any,
}

/// A rating the title must be under or over.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = MaintenanceRating)]
pub struct Rating {
    /// The source of the rating as the metadata names it: `tmdb`, `tvmaze` (series) or
    /// `musicbrainz`.
    pub source: String,
    #[schema(required = true)]
    pub below: Option<f64>,
    #[schema(required = true)]
    pub above: Option<f64>,
}

/// When a title of the library is to be cleaned up. Each condition that is set is checked;
/// how they combine is the rule's `combine`.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = MaintenanceCleanupConditions)]
pub struct CleanupConditions {
    /// Added to the library more than this many days ago.
    #[schema(required = true)]
    pub added_days: Option<i64>,
    /// Watched whole by every account, or by any, of the media servers that sync watch status.
    #[schema(required = true)]
    pub watched_by: Option<WatchedBy>,
    /// Nobody played it for this many days, and its newest file has been there that long. A
    /// title without files does not match.
    #[schema(required = true)]
    pub unwatched_days: Option<i64>,
    /// Its files take more than this many GiB.
    #[schema(required = true)]
    pub size_above_gib: Option<f64>,
    /// Its files take less than this many GiB. A title without files does not match.
    #[schema(required = true)]
    pub size_below_gib: Option<f64>,
    /// One of its files has one of these qualities (by name).
    pub qualities: Vec<String>,
    #[schema(required = true)]
    pub rating: Option<Rating>,
    /// One of these users requested it.
    pub requested_by: Vec<i64>,
    /// It, or one of its versions, carries one of these tags.
    pub tags: Vec<i64>,
}

impl CleanupConditions {
    pub fn any_set(&self) -> bool {
        self.added_days.is_some()
            || self.watched_by.is_some()
            || self.unwatched_days.is_some()
            || self.size_above_gib.is_some()
            || self.size_below_gib.is_some()
            || !self.qualities.is_empty()
            || self.rating.is_some()
            || !self.requested_by.is_empty()
            || !self.tags.is_empty()
    }
}

/// What a rule looks at at all.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = MaintenanceFilters)]
pub struct Filters {
    /// Only these media types; none means every one.
    pub media_types: Vec<String>,
    /// Only titles carrying one of these tags; none means any.
    pub include_tags: Vec<i64>,
    /// Never titles carrying one of these tags.
    pub exclude_tags: Vec<i64>,
    /// Only titles with a version under one of these root folders.
    pub root_folders: Vec<i64>,
    /// Only titles with a version using one of these quality profiles.
    pub profiles: Vec<i64>,
    /// Only titles with a monitored version (true) or without one (false).
    #[schema(required = true)]
    pub monitored: Option<bool>,
    /// Stalled downloads: only those of these download clients.
    pub download_clients: Vec<i64>,
}

/// What a rule always leaves alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = MaintenanceExclusions)]
pub struct Exclusions {
    /// These titles.
    pub title_ids: Vec<i64>,
    /// Titles carrying one of these tags.
    pub tag_ids: Vec<i64>,
    /// Titles a user has a request open for: pending, approved or partly available. For
    /// cleanup rules; a rule for stalled downloads has this off.
    pub active_requests: bool,
    /// Titles a user requested in this many days.
    #[schema(required = true)]
    pub requested_within_days: Option<i64>,
}

impl Default for Exclusions {
    fn default() -> Self {
        Self {
            title_ids: Vec::new(),
            tag_ids: Vec::new(),
            active_requests: true,
            requested_within_days: None,
        }
    }
}

fn yes() -> bool {
    true
}

fn hourly() -> i64 {
    60
}

/// A rule as it is created or changed. A new rule only reports what it would do until
/// `dryRun` is turned off.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MaintenanceRuleInput)]
pub struct RuleInput {
    pub name: String,
    pub kind: RuleKind,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default = "yes")]
    pub dry_run: bool,
    /// How often the rule runs.
    #[serde(default = "hourly")]
    pub interval_minutes: i64,
    /// How long something must keep matching before anything is done to it.
    #[serde(default)]
    pub grace_hours: i64,
    #[serde(default)]
    pub combine: Combine,
    #[serde(default)]
    pub stalled: StalledConditions,
    #[serde(default)]
    pub cleanup: CleanupConditions,
    #[serde(default)]
    pub filters: Filters,
    #[serde(default)]
    pub exclusions: Exclusions,
    #[serde(default)]
    pub actions: Vec<Action>,
    /// With `deleteTitle`: keep import lists from adding the title again.
    #[serde(default)]
    pub add_import_exclusion: bool,
}

/// The part of a rule kept as one document.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Definition {
    pub grace_hours: i64,
    pub combine: Combine,
    pub stalled: StalledConditions,
    pub cleanup: CleanupConditions,
    pub filters: Filters,
    pub exclusions: Exclusions,
    pub actions: Vec<Action>,
    pub add_import_exclusion: bool,
}

/// A stored rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceRule)]
pub struct Rule {
    pub id: i64,
    pub rule: RuleInput,
    #[schema(required = true)]
    pub last_run_at: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub next_run_at: Option<DateTime<Utc>>,
    /// How the last run went, when there was one.
    #[schema(required = true)]
    pub last_run: Option<RunSummary>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// How a run ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceRunStatus)]
pub enum RunStatus {
    Completed,
    /// Something went wrong before the rule could look at everything.
    Failed,
    /// Safe mode is on and the rule deletes: nothing was done.
    Refused,
}

impl RunStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            RunStatus::Completed => "completed",
            RunStatus::Failed => "failed",
            RunStatus::Refused => "refused",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "failed" => RunStatus::Failed,
            "refused" => RunStatus::Refused,
            _ => RunStatus::Completed,
        }
    }
}

/// What happened to one thing a run found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceOutcome)]
pub enum Outcome {
    /// A dry run: this is what would have been done.
    WouldAct,
    /// Every action was done.
    Acted,
    /// An action failed; see the actions.
    Failed,
    /// It matches, but not for long enough yet.
    Waiting,
    /// It matches, but an exclusion keeps it.
    Excluded,
    /// Safe mode kept the rule from acting.
    Refused,
}

impl Outcome {
    pub fn as_str(self) -> &'static str {
        match self {
            Outcome::WouldAct => "wouldAct",
            Outcome::Acted => "acted",
            Outcome::Failed => "failed",
            Outcome::Waiting => "waiting",
            Outcome::Excluded => "excluded",
            Outcome::Refused => "refused",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "wouldAct" => Outcome::WouldAct,
            "acted" => Outcome::Acted,
            "failed" => Outcome::Failed,
            "waiting" => Outcome::Waiting,
            "refused" => Outcome::Refused,
            _ => Outcome::Excluded,
        }
    }
}

/// One action done (or that would be done) to one thing.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceActionResult)]
pub struct ActionResult {
    pub action: Action,
    pub ok: bool,
    /// What came of it, or why it failed.
    #[schema(required = true)]
    pub message: Option<String>,
}

/// One thing a run found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceRunItem)]
pub struct RunItem {
    pub id: i64,
    /// `title` or `download`.
    pub subject: String,
    #[schema(required = true)]
    pub title_id: Option<i64>,
    pub name: String,
    /// Why it matched.
    pub reasons: Vec<String>,
    pub outcome: Outcome,
    pub actions: Vec<ActionResult>,
    /// Why it waits or is excluded.
    #[schema(required = true)]
    pub note: Option<String>,
}

/// One run of a rule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceRunSummary)]
pub struct RunSummary {
    pub id: i64,
    pub rule_id: i64,
    pub rule_name: String,
    pub kind: RuleKind,
    pub dry_run: bool,
    /// `scheduled` or `manual`.
    pub trigger: String,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    pub status: RunStatus,
    pub matched: i32,
    pub acted: i32,
    pub failed: i32,
    pub waiting: i32,
    pub excluded: i32,
    pub message: String,
}

/// A run with everything it found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceRunDetail)]
pub struct RunDetail {
    pub run: RunSummary,
    pub items: Vec<RunItem>,
}

/// Runs a rule now.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = MaintenanceRunRequest)]
pub struct RunRequest {
    /// Only report; the rule's own setting when not given.
    #[schema(required = true)]
    pub dry_run: Option<bool>,
}

/// Whether rules can act right now.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceStatus)]
pub struct Status {
    /// Safe mode is on: rules that delete only do dry runs.
    pub safe_mode: bool,
    /// A recycle bin is set, which deleting files needs.
    pub recycle_bin: bool,
    /// At least one media server syncs watch status, which watch conditions need.
    pub watch_status: bool,
    /// The media types titles can be cleaned up in.
    pub media_types: Vec<MediaTypeOption>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MaintenanceMediaType)]
pub struct MediaTypeOption {
    pub media_type: String,
    pub label: String,
}
