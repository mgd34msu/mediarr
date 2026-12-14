//! Music. An artist has albums; an album exists as one or more releases (the original, a
//! reissue, another country's pressing), of which one is the wanted one; a release has tracks.
//!
//! This is upstream's model (reference/lidarr/src/NzbDrone.Core/Music/Model/Release.cs: a
//! release belongs to an album and carries `Monitored`, and tracks belong to a release). A
//! track's number is its position in the whole release, so that it is unique there; the disc
//! it is on and the number printed for it are fields of its data.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

use mediarr_core::media::{
    DataField, DataKind, ItemKind, MediaModule, MediaTypeDescriptor, SettingField, SortKey,
};

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "artist";

#[derive(Debug, Default, Clone, Copy)]
pub struct Music;

impl MediaModule for Music {
    /// The metadata gateway serves music from the providers it knows for them, in their usual
    /// order unless the user set another.
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new().with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Music))
    }

    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "music".into(),
            label: "Music".into(),
            plural: "Music".into(),
            title_label: "Artist".into(),
            title_plural: "Artists".into(),
            icon: "music".into(),
            icon_path: "M9 18V5l11-2v13 M9 18a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z \
                        M20 16a2.5 2.5 0 1 1-5 0a2.5 2.5 0 0 1 5 0z"
                .into(),
            item_kinds: vec![
                ItemKind::new("album", "Album", "Albums", false).fields(vec![
                    DataField::new("albumType", "Type", DataKind::Text).in_list(),
                    DataField::new("releaseDate", "Released", DataKind::Date).in_list().sortable(),
                ]),
                // Exactly one release of an album is the monitored one.
                ItemKind::new("release", "Release", "Releases", false).exclusive().fields(vec![
                    DataField::new("country", "Country", DataKind::Text).in_list(),
                    DataField::new("format", "Format", DataKind::Text).in_list(),
                    DataField::new("trackCount", "Tracks", DataKind::Integer).in_list(),
                    DataField::new("releaseDate", "Released", DataKind::Date).sortable(),
                    DataField::new("disambiguation", "Disambiguation", DataKind::Text),
                ]),
                ItemKind::new("track", "Track", "Tracks", true).fields(vec![
                    DataField::new("mediumNumber", "Disc", DataKind::Integer).in_list(),
                    DataField::new("trackNumber", "Number on the disc", DataKind::Text).in_list(),
                    DataField::new("duration", "Duration (seconds)", DataKind::Integer).in_list(),
                ]),
            ],
            default_version_name: "Standard".into(),
            title_fields: vec![
                DataField::new("artistType", "Type", DataKind::Text).in_list(),
                DataField::new("disambiguation", "Disambiguation", DataKind::Text),
                DataField::new("status", "Status", DataKind::Text),
            ],
            // What upstream keeps per artist and per instance
            // (reference/lidarr/src/NzbDrone.Core/Music/Model/Artist.cs, `MonitorNewItems`;
            // the choices are NewItemMonitorTypes.cs beside it).
            version_fields: vec![SettingField::one_of(
                "monitorNewItems",
                "New albums",
                "Which albums that appear later are monitored in this version.",
                &[
                    ("all", "All new albums"),
                    ("none", "None"),
                    ("new", "Only albums released after the newest one"),
                ],
                "all",
            )],
            settings: Vec::new(),
            // An artist has no year.
            sort_keys: vec![SortKey::new("name", "Name"), SortKey::new("added", "Added")],
        }
    }

    fn check_item_data(&self, kind: &str, data: &serde_json::Value) -> Result<(), String> {
        let number = |key: &str| data.get(key).and_then(serde_json::Value::as_i64);
        match kind {
            "track" => {
                if let Some(disc) = number("mediumNumber").filter(|disc| *disc < 1) {
                    return Err(format!("discs are counted from 1; a track cannot be on disc {disc}"));
                }
                if let Some(seconds) = number("duration").filter(|seconds| *seconds < 0) {
                    return Err(format!("a track cannot last {seconds} seconds"));
                }
            }
            "release" => {
                if let Some(count) = number("trackCount").filter(|count| *count < 0) {
                    return Err(format!("a release cannot have {count} tracks"));
                }
            }
            _ => {}
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn an_artist_has_albums_whose_one_wanted_release_has_tracks() {
        let descriptor = Music.descriptor();
        descriptor.validate().unwrap();
        assert_eq!((descriptor.id.as_str(), descriptor.area.as_str()), ("artist", "music"));
        assert_eq!(
            (descriptor.title_label.as_str(), descriptor.title_plural.as_str()),
            ("Artist", "Artists")
        );
        let kinds: Vec<_> =
            descriptor.item_kinds.iter().map(|k| (k.id.as_str(), k.numbered, k.exclusive)).collect();
        // Albums and releases have no numbers; of an album's releases one is the monitored
        // one; tracks are numbered within their release.
        assert_eq!(kinds, [("album", false, false), ("release", false, true), ("track", true, false)]);
        assert_eq!(descriptor.kind_at(1).map(|k| k.plural.as_str()), Some("Releases"));
        let track: Vec<_> =
            descriptor.item_kinds[2].fields.iter().map(|f| (f.key.as_str(), f.kind)).collect();
        assert_eq!(
            track,
            [
                ("mediumNumber", DataKind::Integer),
                ("trackNumber", DataKind::Text),
                ("duration", DataKind::Integer)
            ]
        );
        // No year to sort by.
        let sorts: Vec<_> = descriptor.sort_keys.iter().map(|k| k.id.as_str()).collect();
        assert_eq!(sorts, ["name", "added"]);
        let monitor = &descriptor.version_fields[0];
        assert_eq!((monitor.key.as_str(), &monitor.default), ("monitorNewItems", &json!("all")));
        for value in ["all", "none", "new"] {
            monitor.check(&json!(value)).unwrap();
        }
        assert!(monitor.check(&json!("future")).is_err());
    }

    #[test]
    fn the_module_refuses_discs_durations_and_track_counts_that_cannot_be() {
        Music
            .check_item_data("track", &json!({ "mediumNumber": 1, "duration": 0, "trackNumber": "A1" }))
            .unwrap();
        assert_eq!(
            Music.check_item_data("track", &json!({ "mediumNumber": 0 })).unwrap_err(),
            "discs are counted from 1; a track cannot be on disc 0"
        );
        assert_eq!(
            Music.check_item_data("track", &json!({ "duration": -5 })).unwrap_err(),
            "a track cannot last -5 seconds"
        );
        assert_eq!(
            Music.check_item_data("release", &json!({ "trackCount": -1 })).unwrap_err(),
            "a release cannot have -1 tracks"
        );
        Music.check_item_data("release", &json!({ "trackCount": 12, "mediumNumber": 0 })).unwrap();
        Music.check_item_data("album", &json!({ "duration": -5 })).unwrap();
        Music.check_title_data(&json!({ "duration": -5 })).unwrap();
        Music.check_version_data(&json!({})).unwrap();
        assert!(Music.migrations().is_empty());
        assert!(Music.scheduled_tasks().is_empty());
    }
}
