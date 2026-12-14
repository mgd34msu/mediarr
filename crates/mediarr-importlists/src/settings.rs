//! Settings of the import lists as a whole, kept in the core's settings under `importLists`.

use mediarr_core::settings::Section;

/// What to do with titles in the library that no list returns any more (upstream
/// `CleanLibraryLevel`).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
#[schema(as = CleanLibraryLevel)]
pub enum CleanLevel {
    /// Leave the library alone.
    #[default]
    Disabled,
    /// Only write to the log that the title is on no list.
    LogOnly,
    /// Keep the title and stop monitoring it.
    KeepAndUnmonitor,
    /// Keep the title and give it the list sync tag.
    KeepAndTag,
    /// Remove the title from the library and keep its files.
    RemoveAndKeep,
    /// Remove the title from the library and delete its files.
    RemoveAndDelete,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct ImportListSettings {
    /// What happens to titles that are in the library but on no list. Only acted on when
    /// every list could be read.
    pub list_sync_level: CleanLevel,
    /// The tag titles on no list are given when the level is `keepAndTag`.
    pub list_sync_tag: Option<i64>,
}

impl Section for ImportListSettings {
    const KEY: &'static str = "importLists";
}
