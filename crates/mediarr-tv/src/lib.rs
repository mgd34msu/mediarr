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
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new().with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Series))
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn a_series_has_numbered_seasons_of_numbered_episodes() {
        let descriptor = Tv.descriptor();
        descriptor.validate().unwrap();
        assert_eq!((descriptor.id.as_str(), descriptor.area.as_str()), ("series", "tv"));
        assert_eq!((descriptor.title_label.as_str(), descriptor.title_plural.as_str()), ("Series", "Series"));
        let kinds: Vec<_> = descriptor
            .item_kinds
            .iter()
            .map(|k| (k.id.as_str(), k.numbered, k.exclusive, k.fields.len()))
            .collect();
        assert_eq!(kinds, [("season", true, false, 0), ("episode", true, false, 3)]);
        let episode: Vec<_> =
            descriptor.item_kinds[1].fields.iter().map(|f| (f.key.as_str(), f.kind)).collect();
        assert_eq!(
            episode,
            [
                ("airDate", DataKind::Date),
                ("runtime", DataKind::Integer),
                ("absoluteNumber", DataKind::Integer)
            ]
        );
        let sorts: Vec<_> = descriptor.sort_keys.iter().map(|k| k.id.as_str()).collect();
        assert_eq!(sorts, ["name", "added", "year", "data.network", "data.firstAired"]);
        let settings: Vec<_> =
            descriptor.version_fields.iter().map(|f| (f.key.as_str(), f.default.clone())).collect();
        assert_eq!(settings, [("seasonFolder", json!(true)), ("monitorNewItems", json!("all"))]);
        assert!(descriptor.version_fields[1].check(&json!("none")).is_ok());
        assert!(descriptor.version_fields[1].check(&json!("new")).is_err());
    }

    #[test]
    fn the_module_refuses_an_absolute_number_below_one_for_episodes_only() {
        Tv.check_item_data("episode", &json!({ "absoluteNumber": 1 })).unwrap();
        Tv.check_item_data("episode", &json!({})).unwrap();
        assert_eq!(
            Tv.check_item_data("episode", &json!({ "absoluteNumber": 0 })).unwrap_err(),
            "an episode's absolute number counts from 1; 0 is not one"
        );
        // A season has no such field: whatever it carries under that name is its own.
        Tv.check_item_data("season", &json!({ "absoluteNumber": 0 })).unwrap();
        Tv.check_title_data(&json!({ "absoluteNumber": 0 })).unwrap();
        Tv.check_version_data(&json!({})).unwrap();
        assert!(Tv.migrations().is_empty());
        assert!(Tv.scheduled_tasks().is_empty());
    }
}
