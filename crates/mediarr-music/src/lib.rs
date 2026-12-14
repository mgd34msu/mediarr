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

pub mod data;
pub mod fingerprint;
pub mod identify;
pub mod profiles;
pub mod settings;
pub mod tags;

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
    /// Searches for this media type are made in the indexers' Audio categories (3000 and
    /// those below it).
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new()
            .with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Music))
            .with(mediarr_indexers::service::IndexerUse { categories: vec![3000] })
            .with(mediarr_releases::ReleasesUse::of(mediarr_releases::ReleaseKind::Music))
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
            calendar: vec![mediarr_core::media::CalendarDate::of_item("album", "releaseDate", "Released")],
            api: String::new(),
            id_schemes: vec!["musicbrainz".into()],
            add_options: Vec::new(),
            title_settings: Vec::new(),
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
