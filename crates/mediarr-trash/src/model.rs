//! What the guide sync shows and is told: its settings, the guide as a catalog to pick from,
//! the user's picks, pinned values, the diff preview and the history of applied syncs.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::guide::{App, GuideQualityItem, GuideSize, Origin};

/// Where the guide is read from.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashSourceKind)]
pub enum SourceKind {
    /// The TRaSH-Guides repository on GitHub, with the bundled copy when it cannot be reached.
    #[default]
    Github,
    /// Only the copy built into this Mediarr; nothing is downloaded.
    Bundled,
}

/// Settings of the guide sync, kept in the core's settings under `trashGuides`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct TrashSettings {
    pub source: SourceKind,
    /// The branch, tag or full commit id of the guide's repository to read.
    pub reference: String,
    /// The scheduled sync applies what it finds instead of only previewing it.
    pub auto_apply: bool,
    /// Values changed in Mediarr since the sync last wrote them are kept as they are.
    pub keep_local_edits: bool,
    /// Custom formats the sync created and no picked profile uses any more are deleted, when
    /// no quality profile scores them and they were not changed in Mediarr.
    pub delete_removed_formats: bool,
    /// A notification is sent when the scheduled sync finds something to change.
    pub notify: bool,
}

impl Default for TrashSettings {
    fn default() -> Self {
        Self {
            source: SourceKind::Github,
            reference: "master".into(),
            auto_apply: false,
            keep_local_edits: true,
            delete_removed_formats: true,
            notify: true,
        }
    }
}

impl Section for TrashSettings {
    const KEY: &'static str = "trashGuides";

    fn validate(&self) -> std::result::Result<(), String> {
        if !crate::source::valid_ref(self.reference.trim()) {
            return Err(format!("{:?} is not a branch, tag or commit", self.reference));
        }
        Ok(())
    }
}

/// The settings with the schedule and what is known of the guide in use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashSettingsView {
    pub settings: TrashSettings,
    /// Minutes between scheduled syncs.
    pub interval_minutes: i64,
    pub min_interval_minutes: i64,
    pub max_interval_minutes: i64,
    pub guide: TrashGuideState,
}

/// What is sent to change the settings.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashSettingsInput {
    pub settings: TrashSettings,
    pub interval_minutes: i64,
}

/// The guide in use.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashGuideState {
    pub origin: Origin,
    #[schema(required = true)]
    pub commit: Option<String>,
    /// When the guide was last downloaded from GitHub.
    #[schema(required = true)]
    pub fetched_at: Option<DateTime<Utc>>,
    /// When GitHub was last asked whether the guide changed.
    #[schema(required = true)]
    pub checked_at: Option<DateTime<Utc>>,
    /// Why the guide came from somewhere else than the settings say, when it did.
    #[schema(required = true)]
    pub fallback_reason: Option<String>,
    /// Files of the guide that could not be read.
    pub problems: Vec<String>,
}

// ----- catalog --------------------------------------------------------------------------------

/// A custom format of the guide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalogFormat {
    pub trash_id: String,
    pub name: String,
    #[schema(required = true)]
    pub description: Option<String>,
    /// Scores by score set.
    pub scores: BTreeMap<String, i32>,
}

/// A custom format offered by a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalogGroupFormat {
    pub trash_id: String,
    pub name: String,
    /// Comes with the group; not a choice of its own.
    pub required: bool,
    /// Chosen until the user says otherwise.
    pub default: bool,
}

/// A group of custom formats the guide offers for some of its profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalogGroup {
    pub trash_id: String,
    pub name: String,
    #[schema(required = true)]
    pub description: Option<String>,
    /// Chosen for a profile until the user says otherwise.
    pub default: bool,
    pub formats: Vec<TrashCatalogGroupFormat>,
    /// The profiles the group is offered for.
    pub profiles: Vec<String>,
}

/// A quality profile of the guide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalogProfile {
    pub trash_id: String,
    pub name: String,
    #[schema(required = true)]
    pub description: Option<String>,
    #[schema(required = true)]
    pub url: Option<String>,
    pub group: i32,
    #[schema(required = true)]
    pub score_set: Option<String>,
    pub upgrade_allowed: bool,
    pub cutoff: String,
    pub min_format_score: i32,
    pub cutoff_format_score: i32,
    pub min_upgrade_format_score: i32,
    #[schema(required = true)]
    pub language: Option<String>,
    /// Highest first.
    pub qualities: Vec<GuideQualityItem>,
    /// The formats every user of the profile gets.
    pub formats: Vec<String>,
    /// The groups offered for the profile.
    pub groups: Vec<String>,
    /// The size preset the profile suggests.
    #[schema(required = true)]
    pub quality_sizes: Option<String>,
}

/// A named group of profiles (Standard, Anime, French, German, SQP).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalogProfileGroup {
    pub name: String,
    pub profiles: Vec<String>,
}

/// A quality size preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalogSizes {
    pub trash_id: String,
    pub name: String,
    pub qualities: Vec<GuideSize>,
}

/// One place of the naming settings a preset fills.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalogNamingSlot {
    /// The guide's name of the place: `folder`, `file`, `series`, `season`,
    /// `episodes.standard`, `episodes.daily`, `episodes.anime`.
    pub slot: String,
    pub label: String,
    /// Preset name to format.
    pub options: BTreeMap<String, String>,
}

/// What the guide offers for one media type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashCatalog {
    pub media_type: String,
    pub label: String,
    pub app: App,
    pub profile_groups: Vec<TrashCatalogProfileGroup>,
    pub profiles: Vec<TrashCatalogProfile>,
    pub groups: Vec<TrashCatalogGroup>,
    pub formats: Vec<TrashCatalogFormat>,
    pub quality_sizes: Vec<TrashCatalogSizes>,
    pub naming: Vec<TrashCatalogNamingSlot>,
    /// Formats of which at most one should be scored.
    pub conflicts: Vec<Vec<String>>,
    /// The score sets the formats have.
    pub score_sets: Vec<String>,
}

// ----- selection ------------------------------------------------------------------------------

/// A guide profile the user picked, with its groups and optional formats.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashProfileSelection {
    pub trash_id: String,
    /// The name of the profile in Mediarr; the guide's when left out.
    #[serde(default)]
    pub name: Option<String>,
    /// The format groups picked for the profile, by trash id. Their required formats come
    /// along.
    #[serde(default)]
    pub groups: Vec<String>,
    /// Optional formats picked, by trash id: those of the picked groups that are not
    /// required, and any other format of the guide.
    #[serde(default)]
    pub formats: Vec<String>,
    /// The score set to use instead of the profile's own.
    #[serde(default)]
    pub score_set: Option<String>,
}

/// What the user picked from the guide for one media type.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashMediaSelection {
    #[serde(default)]
    pub profiles: Vec<TrashProfileSelection>,
    /// The quality size preset, by trash id.
    #[serde(default)]
    pub quality_sizes: Option<String>,
    /// Naming preset per place (`slot` of the catalog to preset name).
    #[serde(default)]
    pub naming: BTreeMap<String, String>,
    /// Turns renaming on or off with the naming presets.
    #[serde(default)]
    pub rename: Option<bool>,
}

/// A selection with the media type it belongs to.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashMediaSelectionView {
    pub media_type: String,
    pub selection: TrashMediaSelection,
    #[schema(required = true)]
    pub updated_at: Option<DateTime<Utc>>,
}

// ----- pinned values --------------------------------------------------------------------------

/// A value of a synced profile that later syncs leave alone.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashOverride {
    pub id: i64,
    pub media_type: String,
    /// The trash id of the guide profile.
    pub profile: String,
    /// `score:<trash id of a format>`, `upgradeAllowed`, `cutoff`, `minFormatScore`,
    /// `cutoffFormatScore`, `minUpgradeFormatScore`, `language` or `qualities`.
    pub field: String,
    /// The value kept: a number for scores, true or false, a quality or language name, or the
    /// list of qualities.
    pub value: serde_json::Value,
    pub created_at: DateTime<Utc>,
}

/// What is sent to pin a value.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashOverrideInput {
    pub media_type: String,
    pub profile: String,
    pub field: String,
    /// The value to keep. Left out, the value Mediarr has now is kept.
    #[serde(default)]
    pub value: Option<serde_json::Value>,
}

// ----- plan -----------------------------------------------------------------------------------

/// What a plan item is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashPlanKind)]
pub enum PlanKind {
    CustomFormat,
    QualityProfile,
    QualitySizes,
    Naming,
}

/// What applying a plan item does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashPlanAction)]
pub enum PlanAction {
    Create,
    Update,
    Delete,
    /// Nothing to do: Mediarr has what the guide says (or what the user keeps).
    Unchanged,
}

/// One value that would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashFieldChange {
    /// Stable name of the value: `name`, `conditions`, `cutoff`, `score:<trash id>`, …
    pub field: String,
    pub label: String,
    #[schema(required = true)]
    pub before: Option<String>,
    #[schema(required = true)]
    pub after: Option<String>,
}

/// Why a value the guide would change is kept.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashKeptReason)]
pub enum KeptReason {
    /// The user pinned the value.
    Pinned,
    /// The value was changed in Mediarr since the sync last wrote it.
    EditedLocally,
    /// The custom format was renamed in Mediarr; it stays linked under its new name.
    Renamed,
    /// The guide's value cannot be used here; the message says why.
    NotApplicable,
}

/// A value the guide would change that is kept as it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashKeptValue {
    pub field: String,
    pub label: String,
    #[schema(required = true)]
    pub local: Option<String>,
    #[schema(required = true)]
    pub guide: Option<String>,
    pub reason: KeptReason,
}

/// One thing a sync would create, change or delete.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashPlanItem {
    /// Stable key of the item, which applying names it by.
    pub key: String,
    pub media_type: String,
    pub kind: PlanKind,
    pub action: PlanAction,
    pub name: String,
    #[schema(required = true)]
    pub trash_id: Option<String>,
    /// The custom format or profile in Mediarr, when there is one.
    #[schema(required = true)]
    pub local_id: Option<i64>,
    pub changes: Vec<TrashFieldChange>,
    pub kept: Vec<TrashKeptValue>,
    /// Items that are applied along with this one: the formats a profile scores.
    pub requires: Vec<String>,
}

/// Everything a sync would do.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashSyncPlan {
    pub generated_at: DateTime<Utc>,
    pub guide: TrashGuideState,
    pub items: Vec<TrashPlanItem>,
    /// What could not be planned, with why.
    pub problems: Vec<String>,
    /// Items that would change something.
    pub pending: i32,
}

/// What to apply.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TrashApplyRequest {
    /// Keys of the plan items to apply, with what they require; all of them when empty.
    #[serde(default)]
    pub keys: Vec<String>,
    /// `generatedAt` of the preview these were chosen from. When given, nothing is applied
    /// unless a sync would still change exactly what that preview showed.
    #[serde(default)]
    #[schema(required = false)]
    pub previewed_at: Option<DateTime<Utc>>,
}

/// How applying one item went.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashAppliedItem {
    pub key: String,
    pub media_type: String,
    pub kind: PlanKind,
    pub action: PlanAction,
    pub name: String,
    pub changes: Vec<TrashFieldChange>,
    /// Why it failed; empty when it was applied.
    #[schema(required = true)]
    pub error: Option<String>,
}

/// An applied sync.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TrashSyncRecord {
    pub id: i64,
    pub started_at: DateTime<Utc>,
    pub finished_at: DateTime<Utc>,
    /// `manual`, `scheduled` or `auto`.
    pub trigger: String,
    pub origin: Origin,
    #[schema(required = true)]
    pub commit: Option<String>,
    pub applied: i32,
    pub failed: i32,
    pub items: Vec<TrashAppliedItem>,
    pub summary: String,
}
