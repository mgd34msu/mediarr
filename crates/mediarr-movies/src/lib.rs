//! Movies. A movie is tracked as a whole: there is nothing below the title.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

use mediarr_core::media::{DataField, DataKind, MediaModule, MediaTypeDescriptor, SettingField, SortKey};

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "movie";

/// The longest runtime a movie can be given, in minutes: a week.
pub const MAX_RUNTIME: i64 = 7 * 24 * 60;

#[derive(Debug, Default, Clone, Copy)]
pub struct Movies;

impl MediaModule for Movies {
    /// The metadata gateway serves movies from the providers it knows for them, in their usual
    /// order unless the user set another.
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new().with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Movie))
    }

    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "movies".into(),
            label: "Movie".into(),
            plural: "Movies".into(),
            title_label: "Movie".into(),
            title_plural: "Movies".into(),
            icon: "film".into(),
            icon_path: "M5 4h14a2 2 0 0 1 2 2v12a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2V6a2 2 0 0 1 2-2z \
                        M7 4v16M17 4v16M3 9h4M3 15h4M17 9h4M17 15h4"
                .into(),
            item_kinds: Vec::new(),
            default_version_name: "Standard".into(),
            title_fields: vec![
                DataField::new("studio", "Studio", DataKind::Text).in_list().sortable(),
                DataField::new("runtime", "Runtime (minutes)", DataKind::Integer).in_list().sortable(),
                DataField::new("certification", "Certification", DataKind::Text),
                DataField::new("inCinemas", "In cinemas", DataKind::Date).sortable(),
                DataField::new("digitalRelease", "Digital release", DataKind::Date),
                DataField::new("physicalRelease", "Physical release", DataKind::Date),
            ],
            // What upstream keeps per movie and per instance, and so differs between the
            // versions of one movie here (reference/radarr/src/NzbDrone.Core/Movies/Movie.cs,
            // `MinimumAvailability`; the choices are `MovieStatusType`'s, without the two
            // that are never chosen).
            version_fields: vec![SettingField::one_of(
                "minimumAvailability",
                "Minimum availability",
                "How far along its release a movie must be before this version of it is looked for.",
                &[("announced", "Announced"), ("inCinemas", "In cinemas"), ("released", "Released")],
                "released",
            )],
            settings: Vec::new(),
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("year", "Year"),
                SortKey::new("data.studio", "Studio"),
                SortKey::new("data.runtime", "Runtime"),
                SortKey::new("data.inCinemas", "In cinemas"),
            ],
        }
    }

    fn check_title_data(&self, data: &serde_json::Value) -> Result<(), String> {
        match data.get("runtime").and_then(serde_json::Value::as_i64) {
            Some(minutes) if !(0..=MAX_RUNTIME).contains(&minutes) => {
                Err(format!("a movie's runtime is 0 to {MAX_RUNTIME} minutes, not {minutes}"))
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
    fn a_movie_is_tracked_as_a_whole_with_the_fields_and_settings_it_declares() {
        let descriptor = Movies.descriptor();
        descriptor.validate().unwrap();
        assert_eq!((descriptor.id.as_str(), descriptor.area.as_str()), ("movie", "movies"));
        assert_eq!((descriptor.label.as_str(), descriptor.title_plural.as_str()), ("Movie", "Movies"));
        assert!(descriptor.item_kinds.is_empty(), "nothing is tracked below a movie");
        assert_eq!(descriptor.default_version_name, "Standard");
        let fields: Vec<_> =
            descriptor.title_fields.iter().map(|f| (f.key.as_str(), f.kind, f.in_list, f.sortable)).collect();
        assert_eq!(
            fields,
            [
                ("studio", DataKind::Text, true, true),
                ("runtime", DataKind::Integer, true, true),
                ("certification", DataKind::Text, false, false),
                ("inCinemas", DataKind::Date, false, true),
                ("digitalRelease", DataKind::Date, false, false),
                ("physicalRelease", DataKind::Date, false, false),
            ]
        );
        let sorts: Vec<_> = descriptor.sort_keys.iter().map(|k| k.id.as_str()).collect();
        assert_eq!(sorts, ["name", "added", "year", "data.studio", "data.runtime", "data.inCinemas"]);
        // A version of a movie says how far along its release the movie must be.
        let availability = &descriptor.version_fields[0];
        assert_eq!(descriptor.version_fields.len(), 1);
        assert_eq!(
            (availability.key.as_str(), &availability.default),
            ("minimumAvailability", &json!("released"))
        );
        for (value, taken) in
            [("announced", true), ("inCinemas", true), ("released", true), ("deleted", false)]
        {
            assert_eq!(availability.check(&json!(value)).is_ok(), taken, "{value}");
        }
        assert!(descriptor.settings.is_empty());
    }

    #[test]
    fn the_module_refuses_a_runtime_no_movie_has_and_adds_nothing_else() {
        Movies.check_title_data(&json!({})).unwrap();
        Movies.check_title_data(&json!({ "runtime": 0 })).unwrap();
        Movies.check_title_data(&json!({ "runtime": MAX_RUNTIME, "studio": "A24" })).unwrap();
        assert_eq!(
            Movies.check_title_data(&json!({ "runtime": -1 })).unwrap_err(),
            "a movie's runtime is 0 to 10080 minutes, not -1"
        );
        assert!(Movies.check_title_data(&json!({ "runtime": MAX_RUNTIME + 1 })).is_err());
        // The hooks this module leaves alone do what the core does without it.
        Movies.check_item_data("anything", &json!({ "runtime": -1 })).unwrap();
        Movies.check_version_data(&json!({})).unwrap();
        assert!(Movies.migrations().is_empty());
        assert!(Movies.scheduled_tasks().is_empty());
    }
}
