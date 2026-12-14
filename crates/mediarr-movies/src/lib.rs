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
    /// Searches for this media type are made in the indexers' Movies categories (2000 and
    /// those below it).
    fn declarations(&self) -> mediarr_core::Declarations {
        mediarr_core::Declarations::new()
            .with(mediarr_metadata::Needs::of(mediarr_metadata::Kind::Movie))
            .with(mediarr_indexers::service::IndexerUse { categories: vec![2000] })
            .with(mediarr_releases::ReleasesUse::of(mediarr_releases::ReleaseKind::Movie))
            .with(mediarr_notifications::NotificationUse {
                label: "Movie",
                env_prefix: "Radarr",
                env_title: "Movie",
                date_variables: &["In_Cinemas_Date", "Physical_Release_Date"],
                plex_section: "movie",
                emby_item: "Movie",
                kodi: Some(mediarr_notifications::KodiLibrary {
                    method: "VideoLibrary.GetMovies",
                    list: "movies",
                    identifier: "imdbnumber",
                    source: "imdb",
                }),
                trakt_list: Some("movies"),
                notifiarr_app: "radarr",
                links: &[
                    mediarr_notifications::LinkTemplate { id: "tmdb", label: "TMDb", source: "tmdb", url: "https://www.themoviedb.org/movie/{}" },
                    mediarr_notifications::LinkTemplate { id: "imdb", label: "IMDb", source: "imdb", url: "https://www.imdb.com/title/{}" },
                    mediarr_notifications::LinkTemplate { id: "trakt", label: "Trakt", source: "imdb", url: "https://trakt.tv/movies/{}" },
                ],
            })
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
            calendar: vec![
                mediarr_core::media::CalendarDate::of_title("inCinemas", "In cinemas"),
                mediarr_core::media::CalendarDate::of_title("digitalRelease", "Digital release"),
                mediarr_core::media::CalendarDate::of_title("physicalRelease", "Physical release"),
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
