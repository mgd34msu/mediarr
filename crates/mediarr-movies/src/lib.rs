//! Movies. A movie is tracked as a whole: there is nothing below the title.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

pub mod collections;
pub mod commands;
pub mod data;
pub mod import;
pub mod service;
pub mod settings;

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Core;
use mediarr_core::events::{Action, Received};
use mediarr_core::extension::Extension;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::media::{DataField, DataKind, MediaModule, MediaTypeDescriptor, SettingField, SortKey};
use mediarr_core::scheduler::TaskDefinition;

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
            .with(mediarr_indexers::service::IndexerUse {
                categories: vec![2000],
                setting: "movieCategories",
            })
            .with(mediarr_importlists::ImportListUse { kind: mediarr_importlists::ListKind::Movie })
            .with(mediarr_releases::ReleasesUse::of(mediarr_releases::ReleaseKind::Movie))
            .with(mediarr_metafiles::MetadataFilesUse { kind: mediarr_metafiles::MetadataKind::Movie })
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
                    mediarr_notifications::LinkTemplate {
                        id: "tmdb",
                        label: "TMDb",
                        source: "tmdb",
                        url: "https://www.themoviedb.org/movie/{}",
                    },
                    mediarr_notifications::LinkTemplate {
                        id: "imdb",
                        label: "IMDb",
                        source: "imdb",
                        url: "https://www.imdb.com/title/{}",
                    },
                    mediarr_notifications::LinkTemplate {
                        id: "trakt",
                        label: "Trakt",
                        source: "imdb",
                        url: "https://trakt.tv/movies/{}",
                    },
                ],
                items: None,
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
            settings: vec![mediarr_core::media::SettingsSection {
                key: <settings::MovieSettings as mediarr_core::settings::Section>::KEY.into(),
                label: "Movies".into(),
                fields: vec![
                    SettingField::one_of(
                        "certificationCountry",
                        "Certification country",
                        "The country whose age rating is shown for movies and used in their names.",
                        settings::CERTIFICATION_COUNTRIES,
                        "us",
                    ),
                    SettingField::one_of(
                        "infoLanguage",
                        "Movie information language",
                        "The language titles and overviews of movies are shown in, when TMDB has them in it; English when not. Names of files and folders keep the English title. Takes effect as movies are refreshed.",
                        settings::INFO_LANGUAGES,
                        "en",
                    ),
                ],
            }],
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
            api: "movie".into(),
            id_schemes: vec!["tmdb".into(), "imdb".into()],
            add_options: vec![SettingField::one_of(
                "monitor",
                "Monitor",
                "What is monitored once the movie is added.",
                &[
                    ("movieOnly", "This movie"),
                    ("movieAndCollection", "This movie and its collection"),
                    ("none", "Nothing"),
                ],
                "movieOnly",
            )],
            title_settings: Vec::new(),
        }
    }

    fn register_settings(&self, settings: &mediarr_core::settings::SettingsStore) {
        settings.register::<settings::MovieSettings>();
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        vec![Box::new(collections::CollectionsMigration)]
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

/// What movies need of the services the extensions bring: adding from TMDB, the import
/// pipeline, collections, the commands and their schedule. Attached after the metadata,
/// release and import extensions.
#[derive(Debug, Default, Clone, Copy)]
pub struct MoviesExtension;

pub fn extension() -> Arc<dyn Extension> {
    Arc::new(MoviesExtension)
}

#[async_trait::async_trait]
impl Extension for MoviesExtension {
    fn name(&self) -> &'static str {
        "movies"
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        Vec::new()
    }

    async fn attach(&self, core: &Core) -> mediarr_core::Result<()> {
        if core.library().registry().get(MEDIA_TYPE).is_none() {
            return Ok(());
        }
        let movies = Arc::new(service::MovieService::new(core.clone()));
        core.library().set_adder(MEDIA_TYPE, movies.clone());
        if let Some(pipeline) = core.service::<mediarr_import::Pipeline>() {
            pipeline.register(MEDIA_TYPE, Arc::new(import::MovieImport::new(core.clone())));
        }
        for command in commands::all(core, &movies) {
            core.commands().register(command)?;
        }
        core.scheduler().register(
            TaskDefinition::every(commands::REFRESH_MOVIE, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(6 * 3600)),
        )?;
        core.scheduler().register(
            TaskDefinition::every(commands::REFRESH_COLLECTIONS, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(6 * 3600)),
        )?;
        follow_imports(core, movies.clone());
        follow_deletions(core, movies.clone());
        core.health().register(Arc::new(RemovedMovieCheck(core.clone())));
        core.health().register(Arc::new(CollectionRootFolderCheck(movies.clone())));
        core.provide(movies);
        Ok(())
    }
}

/// Follows the imports of grabbed releases, for the names releases give films.
fn follow_imports(core: &Core, movies: Arc<service::MovieService>) {
    let mut events = core.events().subscribe();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Received::Event(event) if event.resource == "downloadImported" => {
                    let body = &event.body;
                    let (Some(title_id), Some(release)) = (
                        body.get("titleId").and_then(serde_json::Value::as_i64),
                        body.get("sourceTitle").and_then(serde_json::Value::as_str),
                    ) else {
                        continue;
                    };
                    if let Err(error) = movies.learn_release_name(title_id, release).await {
                        tracing::debug!(title = title_id, %error, "the name of an imported release could not be learned");
                    }
                }
                Received::Closed => return,
                _ => {}
            }
        }
    });
}

/// Follows the titles taken out of the library, by whatever way, for the collections that are
/// left without a film.
fn follow_deletions(core: &Core, movies: Arc<service::MovieService>) {
    let mut events = core.events().subscribe();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Received::Event(event) if event.resource == "title" && event.action == Action::Deleted => {}
                Received::Skipped(_) => {}
                Received::Closed => return,
                _ => continue,
            }
            // Titles deleted one after another are looked after together.
            tokio::time::sleep(Duration::from_millis(500)).await;
            while let Some(next) = events.try_recv() {
                if matches!(next, Received::Closed) {
                    return;
                }
            }
            if let Err(error) = movies.collections.remove_orphaned().await {
                tracing::warn!(%error, "collections without a film could not be removed");
            }
        }
    });
}

/// Upstream's `RemovedMovieCheck`: films TMDB no longer knows.
struct RemovedMovieCheck(Core);

#[async_trait::async_trait]
impl HealthCheck for RemovedMovieCheck {
    fn name(&self) -> &'static str {
        "RemovedMovieCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["title"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(removed) = removed_films(&self.0).await else { return Vec::new() };
        match removed.as_slice() {
            [] => Vec::new(),
            [one] => vec![HealthIssue {
                source: self.name().into(),
                level: Level::Error,
                message: format!("Movie {one} was removed from TMDb"),
            }],
            many => vec![HealthIssue {
                source: self.name().into(),
                level: Level::Error,
                message: format!("Movies {} were removed from TMDb", many.join(", ")),
            }],
        }
    }
}

/// The films marked as gone from TMDB, each with its id there.
async fn removed_films(core: &Core) -> mediarr_core::Result<Vec<String>> {
    let films = data::with_status(core, "deleted").await?;
    if films.is_empty() {
        return Ok(Vec::new());
    }
    let tmdb: HashMap<i64, String> = core
        .library()
        .links_of(MEDIA_TYPE, "tmdb")
        .await?
        .into_iter()
        .map(|(tmdb, title)| (title, tmdb))
        .collect();
    Ok(films
        .into_iter()
        .map(|(id, name)| match tmdb.get(&id) {
            Some(tmdb) => format!("{name} (tmdbid {tmdb})"),
            None => name,
        })
        .collect())
}

/// Upstream's `MovieCollectionRootFolderCheck`: monitored collections whose root folder is
/// gone.
struct CollectionRootFolderCheck(Arc<service::MovieService>);

#[async_trait::async_trait]
impl HealthCheck for CollectionRootFolderCheck {
    fn name(&self) -> &'static str {
        "MovieCollectionRootFolderCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["collection", "rootFolder"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(collections) = self.0.collections.monitored_roots().await else { return Vec::new() };
        let mut missing = Vec::new();
        // Many collections share a root folder, which is looked at once.
        let mut reachable: HashMap<i64, bool> = HashMap::new();
        for (title, root_folder_id) in collections {
            let ok = match root_folder_id {
                Some(id) => match reachable.get(&id) {
                    Some(ok) => *ok,
                    None => {
                        let folder = self.0.core().root_folders().get_without_unmapped(id).await;
                        let ok = folder.map(|r| r.accessible).unwrap_or(false);
                        reachable.insert(id, ok);
                        ok
                    }
                },
                None => false,
            };
            if !ok {
                missing.push(title);
            }
        }
        if missing.is_empty() {
            return Vec::new();
        }
        vec![HealthIssue {
            source: self.name().into(),
            level: Level::Error,
            message: format!("Missing root folder for movie collection: {}", missing.join(", ")),
        }]
    }
}
