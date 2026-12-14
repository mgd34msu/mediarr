//! Television. A series consists of seasons, and a season of episodes; specials are season 0.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

use mediarr_core::media::{
    DataField, DataKind, ItemKind, MediaModule, MediaTypeDescriptor, SettingField, SortKey,
};

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "series";

#[derive(Debug, Default, Clone, Copy)]
pub struct Tv;

impl MediaModule for Tv {
    /// The metadata gateway serves series from the providers it knows for them, in their usual
    /// order unless the user set another.
    /// Searches for this media type are made in the indexers' TV categories (5000 and
    /// those below it).
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new()
            .with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Series))
            .with(mediarr_indexers::service::IndexerUse { categories: vec![5000] })
            .with(mediarr_releases::ReleasesUse::of(mediarr_releases::ReleaseKind::Episode))
    }

    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "tv".into(),
            label: "TV".into(),
            plural: "TV".into(),
            title_label: "Series".into(),
            title_plural: "Series".into(),
            icon: "tv".into(),
            icon_path: "M5 6h14a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V8a2 2 0 0 1 2-2z \
                        M8 21h8M9 3l3 3 3-3"
                .into(),
            item_kinds: vec![
                ItemKind::new("season", "Season", "Seasons", true),
                ItemKind::new("episode", "Episode", "Episodes", true).fields(vec![
                    DataField::new("airDate", "Air date", DataKind::Date).in_list().sortable(),
                    DataField::new("runtime", "Runtime (minutes)", DataKind::Integer),
                    DataField::new("absoluteNumber", "Absolute number", DataKind::Integer),
                ]),
            ],
            default_version_name: "Standard".into(),
            title_fields: vec![
                DataField::new("network", "Network", DataKind::Text).in_list().sortable(),
                DataField::new("status", "Status", DataKind::Text).in_list(),
                DataField::new("firstAired", "First aired", DataKind::Date).sortable(),
                DataField::new("runtime", "Runtime (minutes)", DataKind::Integer),
            ],
            // What upstream keeps per series and per instance
            // (reference/sonarr/src/NzbDrone.Core/Tv/Series.cs, `SeasonFolder` and
            // `MonitorNewItems`; the choices are `NewItemMonitorTypes` in MonitoringOptions.cs).
            version_fields: vec![
                SettingField::boolean(
                    "seasonFolder",
                    "Season folders",
                    "Whether the episodes of this version are kept in a folder per season.",
                    true,
                ),
                SettingField::one_of(
                    "monitorNewItems",
                    "New seasons",
                    "Whether seasons that appear later are monitored in this version.",
                    &[("all", "All new seasons"), ("none", "None")],
                    "all",
                ),
            ],
            settings: Vec::new(),
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("year", "Year"),
                SortKey::new("data.network", "Network"),
                SortKey::new("data.firstAired", "First aired"),
            ],
            calendar: vec![mediarr_core::media::CalendarDate::of_item("episode", "airDate", "Airs")],
        }
    }

    fn check_item_data(&self, kind: &str, data: &serde_json::Value) -> Result<(), String> {
        if kind != "episode" {
            return Ok(());
        }
        match data.get("absoluteNumber").and_then(serde_json::Value::as_i64) {
            Some(number) if number < 1 => {
                Err(format!("an episode's absolute number counts from 1; {number} is not one"))
            }
            _ => Ok(()),
        }
    }
}
