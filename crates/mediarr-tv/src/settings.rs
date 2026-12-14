//! The settings only series have (upstream Sonarr's media management `EpisodeTitleRequired`).

use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// When an import waits for an episode's title that its name needs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum EpisodeTitleRequired {
    /// For every episode that aired in the last day.
    Always,
    /// Only for episodes that come in a season pack.
    #[default]
    BulkSeasonReleases,
    Never,
}

/// How series are handled.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TvSettings {
    pub episode_title_required: EpisodeTitleRequired,
}

impl Section for TvSettings {
    const KEY: &'static str = "series";
}
