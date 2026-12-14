//! The settings the decision engine reads, kept in the core's settings under `releases`.
//! Upstream keeps them among its indexer and media management settings.

use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::quality::ProperDownloadType;

/// What makes a release acceptable beyond its profile, and how releases are ranked.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct DecisionSettings {
    /// Usenet releases younger than this many minutes are not grabbed yet; 0 turns it off.
    pub minimum_age: i32,
    /// Usenet releases older than this many days are not grabbed; 0 turns it off.
    pub retention: i32,
    /// Releases larger than this many megabytes are not grabbed; 0 turns it off.
    pub maximum_size: i64,
    /// Whether propers and repacks are preferred and taken as upgrades.
    pub download_propers_and_repacks: ProperDownloadType,
    /// Rank releases with indexer flags such as freeleech or internal higher.
    pub prefer_indexer_flags: bool,
    /// Days after a film's minimum availability before it is searched for and grabbed
    /// automatically; may be negative.
    pub availability_delay: i32,
    /// Grab releases with hardcoded subtitles.
    pub allow_hardcoded_subs: bool,
    /// Hardcoded subtitles that are accepted when others are not: tags such as `NLSUB`,
    /// separated by commas.
    pub whitelisted_hardcoded_subs: String,
    /// Do not check that the library has room for a release before grabbing it.
    pub skip_free_space_check: bool,
    /// Megabytes that must stay free on the library's disk after a release is imported.
    pub minimum_free_space: i64,
    /// Files that went missing from disk unmonitor what they held, so RSS does not grab it again.
    pub auto_unmonitor_previously_downloaded: bool,
}

impl Default for DecisionSettings {
    fn default() -> Self {
        Self {
            minimum_age: 0,
            retention: 0,
            maximum_size: 0,
            download_propers_and_repacks: ProperDownloadType::PreferAndUpgrade,
            prefer_indexer_flags: false,
            availability_delay: 0,
            allow_hardcoded_subs: false,
            whitelisted_hardcoded_subs: String::new(),
            skip_free_space_check: false,
            minimum_free_space: 100,
            auto_unmonitor_previously_downloaded: false,
        }
    }
}

impl Section for DecisionSettings {
    const KEY: &'static str = "releases";

    fn validate(&self) -> std::result::Result<(), String> {
        if self.minimum_age < 0 {
            return Err("the minimum age cannot be negative".into());
        }
        if self.retention < 0 {
            return Err("the retention cannot be negative".into());
        }
        if self.maximum_size < 0 {
            return Err("the maximum size cannot be negative".into());
        }
        if !(-365..=365).contains(&self.availability_delay) {
            return Err("the availability delay is -365 to 365 days".into());
        }
        if self.minimum_free_space < 0 {
            return Err("the minimum free space cannot be negative".into());
        }
        Ok(())
    }
}

impl DecisionSettings {
    /// The whitelisted hardcoded subtitle tags, trimmed, without empty entries.
    pub fn whitelisted_subs(&self) -> Vec<String> {
        self.whitelisted_hardcoded_subs
            .split(',')
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_string)
            .collect()
    }
}
