//! Movies in the library: adding them from TMDB, refreshing them, deleting them, changing
//! many at once and taking in folders already on disk (upstream's `AddMovieService`,
//! `RefreshMovieService`, `MovieService`, `MovieEditorController` and `ImportExistingMovies`).

use std::collections::HashSet;
use std::sync::Arc;

use chrono::{Duration, Utc};
use mediarr_core::announce::Body;
use mediarr_core::commands::{CommandContext, Priority, Trigger};
use mediarr_core::media::library::{
    AddFromSource, NewTitle, NewVersion, Title, TitleAdder, TitleChange, TitleDetail, VersionChange,
};
use mediarr_core::root_folders::{RootFolder, UnmappedFolder};
use mediarr_core::{Core, Error, Result};
use mediarr_import::{Pipeline, Work};
use mediarr_metadata::Gateway;
use mediarr_metadata::fetch::Mode;
use mediarr_metadata::model::{Hit, Movie, Outcome};
use mediarr_metadata::provider::{Query, Scope};
use mediarr_releases::naming::build_folder_name;
use mediarr_releases::service::Releases;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use utoipa::ToSchema;

use crate::collections::Collections;
use crate::{MEDIA_TYPE, data};

/// Whether a film is on an import list exclusion: films there are not added by lists or
/// collections.
pub async fn is_excluded(core: &Core, tmdb_id: i64) -> bool {
    match core.service::<mediarr_importlists::ImportLists>() {
        Some(lists) => lists
            .is_excluded(MEDIA_TYPE, &[("tmdb".to_string(), tmdb_id.to_string())].into_iter().collect())
            .await
            .unwrap_or(false),
        None => false,
    }
}

/// Held while the stored data of a film is read and written back: the data is stored whole, so
/// two who change it at once would otherwise each drop what the other added.
static TITLE_DATA: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// Films of a bulk change read from the library at a time.
const CHANGED_AT_ONCE: usize = 200;

/// Folders looked up side by side; the providers' rate limits hold them back further.
const LOOKUPS_AT_ONCE: usize = 8;

/// The films a folder's name fits, the likeliest first. It fails when no provider could be asked,
/// which says nothing about the folder.
async fn films_named(gateway: &Gateway, folder: &str) -> Result<Vec<Hit>> {
    let parsed = mediarr_releases::parser::parse(mediarr_releases::ReleaseKind::Movie, folder);
    let (term, year) = match &parsed.movie {
        Some(movie) => (movie.primary_title().to_string(), movie.year),
        None => (folder.to_string(), None),
    };
    // A folder named with its ids is looked up by them.
    let by_id = parsed.movie.as_ref().and_then(|m| {
        m.tmdb_id.map(|t| ("tmdb", t.to_string())).or_else(|| m.imdb_id.clone().map(|i| ("imdb", i)))
    });
    let found = match by_id {
        Some((scheme, id)) => gateway.lookup(MEDIA_TYPE, scheme, &id).await,
        None => {
            gateway
                .search(MEDIA_TYPE, &Query { term, year, scope: Scope::Title, artist: None, limit: 10 })
                .await
        }
    };
    match found {
        Ok((matches, _)) => Ok(matches),
        // Nobody knows the id in the name, or the name has no word to search for.
        Err(mediarr_metadata::Error::NotFound(_) | mediarr_metadata::Error::Invalid(_)) => Ok(Vec::new()),
        Err(error) => {
            tracing::debug!(%folder, %error, "no film could be looked up for a folder");
            Err(error.into())
        }
    }
}

/// Upstream's `MonitorTypes` when adding a film.
fn monitor_option(options: &Value) -> &str {
    options.get("monitor").and_then(Value::as_str).unwrap_or("movieOnly")
}

/// Upstream's `AddMovieMethod`: `manual`, `list`, `collection`, or `import` for a folder
/// that was already on disk.
fn add_method(options: &Value) -> &'static str {
    match options.get("addMethod").and_then(Value::as_str) {
        Some("importList" | "list") => "list",
        Some("collection") => "collection",
        Some("import") => "import",
        _ => "manual",
    }
}

/// Whether two names of versions are one, as the library compares them.
fn same_name(a: &str, b: &str) -> bool {
    mediarr_core::text::id_key(a) == mediarr_core::text::id_key(b)
}

pub(crate) fn meta_error(error: mediarr_metadata::Error) -> Error {
    match error {
        mediarr_metadata::Error::NotFound(what) => Error::not_found(what),
        mediarr_metadata::Error::Invalid(what) => Error::Invalid(what),
        mediarr_metadata::Error::Internal(what) => Error::Internal(what),
        other => Error::Conflict(other.to_string()),
    }
}

/// How to delete movies.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
#[schema(as = MovieDeleteOptions)]
pub struct DeleteOptions {
    /// Delete the movie's folders too (into the recycle bin when one is set).
    pub delete_files: bool,
    /// Keep import lists and collections from adding the movie again.
    pub add_import_exclusion: bool,
}

/// Many movies changed at once (upstream's movie editor).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = MovieEditorChange)]
pub struct EditorChange {
    pub title_ids: Vec<i64>,
    #[schema(required = false)]
    pub monitored: Option<bool>,
    #[schema(required = false)]
    pub profile_id: Option<i64>,
    #[schema(required = false)]
    pub minimum_availability: Option<String>,
    /// Moves the versions the change is for to this root folder. Each keeps its place below it.
    #[schema(required = false)]
    pub root_folder_id: Option<i64>,
    /// With a new root folder: move the files along. The command `BulkMoveMovie` does that once the
    /// rest is saved, and each version has its new folder when its files are there.
    pub move_files: bool,
    #[schema(required = false)]
    pub tags: Option<Vec<i64>>,
    /// `add`, `remove` or `replace` (the default).
    #[schema(required = false)]
    pub apply_tags: Option<String>,
    /// The version, by its name, that the quality profile, the monitored state, the minimum availability and the
    /// root folder are for. Without a name they are for the default version of each movie, except
    /// that turning monitoring off reaches every version.
    #[schema(required = false)]
    pub version: Option<String>,
    /// Makes those changes to every version.
    #[schema(required = false)]
    pub all_versions: bool,
}

/// What became of a bulk change.
#[derive(Debug, Default)]
pub struct Edited {
    /// The films that were changed, as they are now.
    pub titles: Vec<Title>,
    /// The names of those that could not be changed, each with the reason.
    pub failed: Vec<(String, Error)>,
}

/// What a bulk change does to one film.
struct Planned {
    title_id: i64,
    versions: Vec<(i64, VersionChange)>,
    tags: Option<Vec<i64>>,
    /// The versions whose files are to move, as the command that moves them names them.
    to_move: Vec<Value>,
}

/// How far a bulk change is.
#[derive(Default)]
struct Progress {
    changed: Vec<i64>,
    failed: Vec<(String, Error)>,
    to_move: Vec<Value>,
}

impl Progress {
    /// Notes what became of one film. An error is given back, and ends the whole change, when it
    /// is not the trouble of this one alone, as a folder that another title uses is, or files
    /// that are being moved.
    fn keep(&mut self, name: &str, saved: Result<Planned>) -> Result<()> {
        match saved {
            Ok(planned) => {
                self.changed.push(planned.title_id);
                self.to_move.extend(planned.to_move);
            }
            Err(error @ (Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_))) => {
                self.failed.push((name.to_string(), error));
            }
            Err(error) => return Err(error),
        }
        Ok(())
    }
}

/// A folder of a root folder that no movie of the library uses, with what TMDB thinks it is.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MovieImportCandidate)]
pub struct ImportCandidate {
    pub name: String,
    pub path: String,
    /// The films that fit the folder's name, the likeliest first.
    pub matches: Vec<Hit>,
    /// A film of the library already uses this TMDB id.
    #[schema(required = true)]
    pub existing_title_id: Option<i64>,
}

/// One folder to take in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MovieImportExisting)]
pub struct ImportExisting {
    pub root_folder_id: i64,
    /// The folder's name inside the root folder.
    pub folder: String,
    /// The film's TMDB id; or give `source` and `id`.
    #[serde(default)]
    pub tmdb_id: Option<i64>,
    /// `tmdb` or `imdb`, with `id`.
    #[serde(default)]
    pub source: Option<String>,
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default = "yes")]
    pub monitored: bool,
    #[serde(default = "released")]
    pub minimum_availability: String,
    #[serde(default)]
    pub tags: Vec<i64>,
    #[serde(default)]
    pub search: bool,
    /// `movieOnly`, `movieAndCollection` or `none`.
    #[serde(default)]
    pub monitor: Option<String>,
}

fn yes() -> bool {
    true
}

fn released() -> String {
    "released".into()
}

/// What a bulk change does to a film as it is now.
fn plan(title: &Title, change: &EditorChange, root: Option<&RootFolder>) -> Planned {
    let mut versions = Vec::new();
    let mut to_move = Vec::new();
    let default = title.versions.iter().min_by_key(|v| v.position).map(|v| v.id);
    for version in &title.versions {
        // Each version has settings of its own, which a change for another one of the
        // versions must not overwrite.
        let chosen = change.all_versions
            || match &change.version {
                Some(name) => same_name(&version.name, name),
                None => default == Some(version.id),
            };
        if !chosen {
            if change.version.is_none() && change.monitored == Some(false) {
                let off = VersionChange { monitored: Some(false), ..Default::default() };
                versions.push((version.id, off));
            }
            continue;
        }
        let mut version_change = VersionChange {
            monitored: change.monitored,
            profile_id: change.profile_id,
            data: change.minimum_availability.as_ref().map(|a| json!({ "minimumAvailability": a })),
            ..Default::default()
        };
        if let Some(root) = root
            && version.root_folder_id != Some(root.id)
        {
            if change.move_files {
                to_move.push(json!({ "movieId": title.id, "versionId": version.id }));
            } else {
                version_change.root_folder_id = Some(root.id);
            }
        }
        if version_change != VersionChange::default() {
            versions.push((version.id, version_change));
        }
    }
    let tags = change.tags.as_ref().map(|tags| {
        let mut current = title.tags.clone();
        match change.apply_tags.as_deref() {
            Some("add") => current.extend(tags.iter().copied()),
            Some("remove") => current.retain(|t| !tags.contains(t)),
            _ => current = tags.clone(),
        }
        current.sort_unstable();
        current.dedup();
        current
    });
    Planned { title_id: title.id, versions, tags, to_move }
}

/// What the library knows of movies besides the core: how to add and refresh them.
#[derive(Debug, Clone)]
pub struct MovieService {
    core: Core,
    pub collections: Collections,
}

impl MovieService {
    pub fn new(core: Core) -> Self {
        Self { collections: Collections::new(core.clone()), core }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    fn gateway(&self) -> Result<Arc<Gateway>> {
        self.core
            .service::<Gateway>()
            .ok_or_else(|| Error::Internal("the metadata service is not running".into()))
    }

    fn pipeline(&self) -> Option<Arc<Pipeline>> {
        self.core.service::<Pipeline>()
    }

    /// A film in full from the metadata providers.
    pub async fn fetch(&self, source: &str, id: &str, mode: Mode) -> Result<Movie> {
        let (title, _) = self.gateway()?.title(MEDIA_TYPE, source, id, mode).await.map_err(meta_error)?;
        match title {
            mediarr_metadata::gateway::Title::Movie(movie) => Ok(*movie),
            _ => {
                Err(Error::Internal("the metadata service answered with something that is not a film".into()))
            }
        }
    }

    /// The folder name the naming settings give a film.
    /// The country whose certification movies show, from the movie settings.
    fn info_language(&self) -> String {
        self.core.settings().get::<crate::settings::MovieSettings>().info_language
    }

    fn certification_country(&self) -> String {
        self.core.settings().get::<crate::settings::MovieSettings>().certification_country
    }

    async fn folder_name(&self, movie: &Movie) -> Result<String> {
        let releases = self
            .core
            .service::<Releases>()
            .ok_or_else(|| Error::Internal("the release pipeline is not running".into()))?;
        let config = releases.naming(MEDIA_TYPE).await?;
        let title = Title {
            id: 0,
            media_type: MEDIA_TYPE.into(),
            foreign_id: data::foreign_id(movie).unwrap_or_default(),
            name: movie.title.clone(),
            sort_name: movie.title.to_lowercase(),
            year: movie.year,
            overview: None,
            data: data::title_data(movie, &self.certification_country()),
            added_at: Utc::now(),
            updated_at: Utc::now(),
            tags: Vec::new(),
            links: data::links_of(movie),
            versions: Vec::new(),
        };
        build_folder_name(mediarr_releases::ReleaseKind::Movie, &config, &data::naming_title(&title))
            .map_err(|e| Error::invalid(format!("the folder name could not be built: {e}")))
    }

    /// Adds a film from its metadata.
    pub async fn add_movie(&self, request: AddFromSource) -> Result<TitleDetail> {
        self.core.events().allow_change()?;
        if request.media_type != MEDIA_TYPE {
            return Err(Error::invalid(format!("this adds movies, not {}", request.media_type)));
        }
        let movie = self.fetch(&request.source, &request.id, Mode::Normal).await?;
        let Some(tmdb) = movie.ids.get("tmdb").cloned() else {
            return Err(Error::invalid("the film is not known to TMDB, which movies are kept by"));
        };
        if let Some(existing) = self.core.library().find_by_link(MEDIA_TYPE, "tmdb", &tmdb).await? {
            return Err(Error::Conflict(format!(
                "{} is already in the library (title {existing})",
                movie.title
            )));
        }
        // A name the program makes itself may be another title's; a second one of that name is
        // told apart by its year. The folder stays reserved until the title is recorded.
        let mut reserved = None;
        let folder = match &request.folder {
            Some(folder) if !folder.trim().is_empty() => folder.trim().to_string(),
            _ => {
                let wanted = self.folder_name(&movie).await?;
                let year = movie.year.map(|year| year.to_string());
                let free =
                    self.core.library().free_folder(request.root_folder_id, &wanted, year.as_deref()).await?;
                let name = free.name();
                reserved = Some(free);
                name
            }
        };
        let descriptor = self.core.library().registry().require(MEDIA_TYPE)?.clone();
        let monitor = monitor_option(&request.options).to_string();
        let mut version_data =
            if request.version_data.is_object() { request.version_data.clone() } else { json!({}) };
        if version_data.get("minimumAvailability").is_none() {
            version_data["minimumAvailability"] = json!("released");
        }
        let mut title_data = data::title_data(&movie, &self.certification_country());
        // How the film came to the library (upstream's `AddMovieMethod`): by hand, from a
        // list, from a collection or from a folder already on disk.
        title_data["addMethod"] = json!(add_method(&request.options));
        title_data[data::LAST_SYNC] = data::synced_now();
        let (shown_title, shown_overview) = data::shown_in(&movie, &self.info_language());
        let new = NewTitle {
            media_type: MEDIA_TYPE.into(),
            foreign_id: data::foreign_id(&movie).unwrap_or_else(|| format!("tmdb:{tmdb}")),
            name: shown_title,
            sort_name: None,
            year: movie.year,
            overview: shown_overview,
            data: title_data,
            items: Vec::new(),
            versions: vec![NewVersion {
                name: request.version_name.clone().unwrap_or_else(|| descriptor.default_version_name.clone()),
                root_folder_id: request.root_folder_id,
                folder: Some(folder),
                profile_id: request.profile_id,
                monitored: request.monitored && monitor != "none",
                data: version_data,
                tags: Vec::new(),
                detached_path: None,
            }],
            tags: request.tags.clone(),
            links: data::links_of(&movie),
        };
        let detail = self.core.library().add_title(new).await?;
        drop(reserved);
        let title_id = detail.title.id;
        tracing::info!(movie = %movie.title, title_id, "added a movie");
        match self.collections.record_for(title_id).await {
            // Turning it on reads a collection whose films are not known yet.
            Ok(Some((collection, _))) if monitor == "movieAndCollection" => {
                let change =
                    crate::collections::CollectionChange { monitored: Some(true), ..Default::default() };
                if let Err(error) = self.collections.update(collection, change).await {
                    tracing::warn!(%error, "the collection of an added movie could not be monitored");
                }
            }
            Ok(Some((collection, true))) => {
                if let Err(error) = self.collections.queue_refresh(collection).await {
                    tracing::warn!(%error, "the films of a new collection could not be read");
                }
            }
            Ok(_) => {}
            Err(error) => tracing::warn!(%error, "the collection of an added movie could not be recorded"),
        }
        let version = detail.title.versions.first();
        let info = mediarr_import::announce::title_info(&self.core, &detail.title, version).await;
        self.core.events().announce(Body::TitleAdded { title: info });
        if let Err(error) = self.core.apply_auto_tags(&[title_id]).await {
            tracing::debug!(%error, "auto tags could not be applied to an added movie");
        }
        // The folder may already hold the film.
        if let Some(pipeline) = self.pipeline()
            && let Err(error) = pipeline.rescan_title(title_id).await
        {
            tracing::debug!(%error, "the folder of an added movie could not be scanned");
        }
        if request.search && request.monitored && monitor != "none" {
            self.core
                .commands()
                .push(
                    crate::commands::MOVIES_SEARCH,
                    json!({ "movieIds": [title_id] }),
                    Priority::Normal,
                    Trigger::System,
                )
                .await?;
        }
        self.core.library().get_title(title_id).await
    }

    /// Sets the names a film also goes by that were given by hand (upstream's alternative
    /// titles of `SourceType.User`): they count when releases and files are matched to the
    /// film, and refreshes keep them. Those TMDB gives are left as they are.
    pub async fn set_user_alternate_titles(&self, title_id: i64, names: Vec<String>) -> Result<Title> {
        let _writing = TITLE_DATA.lock().await;
        let detail = self.core.library().get_title(title_id).await?;
        if detail.title.media_type != MEDIA_TYPE {
            return Err(Error::invalid("that title is not a movie"));
        }
        let mut wanted: Vec<String> = Vec::new();
        for name in names {
            let name = name.trim().to_string();
            if name.is_empty() {
                continue;
            }
            if name.chars().count() > 500 {
                return Err(Error::invalid("an alternate title is at most 500 characters"));
            }
            if !wanted.iter().any(|w| w.eq_ignore_ascii_case(&name)) {
                wanted.push(name);
            }
        }
        if wanted.len() > 100 {
            return Err(Error::invalid("a movie takes at most 100 alternate titles given by hand"));
        }
        let mut new_data = detail.title.data.clone();
        data::set_user_alternates(&mut new_data, &wanted);
        let change = TitleChange {
            name: None,
            sort_name: None,
            year: None,
            overview: None,
            data: Some(new_data),
            links: None,
        };
        self.core.library().update_title(title_id, change).await
    }

    /// Learns the name a release of a film went by, once the release was grabbed and imported
    /// for it (upstream's alternative titles of `SourceType.Indexer`): when the release named
    /// the film otherwise than any name it goes by (the indexer tied it to the film by its
    /// ids), the name counts from then on when releases and files are matched.
    pub async fn learn_release_name(&self, title_id: i64, release_title: &str) -> Result<bool> {
        use mediarr_releases::ReleaseKind;
        use mediarr_releases::parser::{normalize_title_for, parse};
        let _writing = TITLE_DATA.lock().await;
        let detail = self.core.library().get_title(title_id).await?;
        if detail.title.media_type != MEDIA_TYPE {
            return Ok(false);
        }
        let parsed = parse(ReleaseKind::Movie, release_title);
        let Some(movie) = parsed.movie else { return Ok(false) };
        let normalise = |name: &str| normalize_title_for(ReleaseKind::Movie, name);
        let known: Vec<String> = data::names_of(&detail.title).iter().map(|n| normalise(n)).collect();
        if movie.titles.iter().any(|t| known.contains(&normalise(t))) {
            return Ok(false);
        }
        let Some(name) = movie.titles.first() else { return Ok(false) };
        let mut new_data = detail.title.data.clone();
        if !data::add_indexer_alternate(&mut new_data, name, &known, normalise) {
            return Ok(false);
        }
        let change = TitleChange {
            name: None,
            sort_name: None,
            year: None,
            overview: None,
            data: Some(new_data),
            links: None,
        };
        self.core.library().update_title(title_id, change).await?;
        tracing::info!(title = title_id, name = %name, "learned a name of a movie from an imported release");
        Ok(true)
    }

    /// Reads a film's metadata again and looks at its files (upstream's `RefreshMovie`).
    pub async fn refresh(&self, title_id: i64, trigger: Trigger) -> Result<Title> {
        let detail = self.core.library().get_title(title_id).await?;
        if detail.title.media_type != MEDIA_TYPE {
            return Err(Error::invalid("that title is not a movie"));
        }
        match self.read_again(&detail).await {
            Ok(title) => {
                self.look_at_files(title_id, trigger).await?;
                Ok(title)
            }
            Err(error) => {
                // No other regular task looks at the folder of a film, and TMDB may be without
                // its key for good.
                if let Err(error) = self.look_at_files(title_id, trigger).await {
                    tracing::warn!(movie = %detail.title.name, %error, "a movie that was not refreshed was not scanned either");
                }
                Err(error)
            }
        }
    }

    /// Reads the metadata of a film again and stores it.
    async fn read_again(&self, detail: &TitleDetail) -> Result<Title> {
        let title_id = detail.title.id;
        let (source, id) = match (detail.title.links.get("tmdb"), data::tmdb_id(detail)) {
            (Some(tmdb), _) => ("tmdb", tmdb.clone()),
            (None, Some(tmdb)) => ("tmdb", tmdb.to_string()),
            (None, None) => match detail.title.links.get("imdb") {
                Some(imdb) => ("imdb", imdb.clone()),
                None => return Err(Error::invalid("the movie has no TMDB or IMDb id to refresh it by")),
            },
        };
        let (movie, complete) = self.fetch_again(title_id, source, &id).await?;
        let mut new_data = data::title_data(&movie, &self.certification_country());
        let mut links = data::links_of(&movie);
        let writing = TITLE_DATA.lock().await;
        // Read again: what was stored while the metadata was fetched, such as a name given by
        // hand, is kept.
        let current = self.stored(title_id).await?;
        data::keep_own_alternates(&mut new_data, &current.data);
        // Keep what is the library's own and not the provider's.
        if let (Some(object), Some(old)) = (new_data.as_object_mut(), current.data.as_object()) {
            for (key, value) in old {
                if !object.contains_key(key) {
                    object.insert(key.clone(), value.clone());
                }
            }
        }
        if !complete {
            data::keep_identifiers(&mut links, &current.links, &mut new_data, &current.data);
        }
        new_data[data::LAST_SYNC] = data::synced_now();
        let (shown_title, shown_overview) = data::shown_in(&movie, &self.info_language());
        let change = TitleChange {
            name: Some(shown_title),
            sort_name: None,
            year: Some(movie.year),
            overview: Some(shown_overview),
            data: Some(new_data),
            links: Some(links),
        };
        let title = self.core.library().update_title(title_id, change).await?;
        drop(writing);
        if let Err(error) = self.collections.ensure_for(title_id).await {
            tracing::debug!(%error, "the collection of a refreshed movie could not be recorded");
        }
        Ok(title)
    }

    /// What follows a refresh: the folder gets the name the settings give it and is scanned
    /// when they say so, and the automatic tags are set.
    async fn look_at_files(&self, title_id: i64, trigger: Trigger) -> Result<()> {
        let settings = self.core.settings().get::<mediarr_core::media_settings::MediaManagementSettings>();
        use mediarr_core::media_settings::RescanAfterRefresh;
        let rescan = match settings.rescan_after_refresh {
            RescanAfterRefresh::Always => true,
            RescanAfterRefresh::AfterManual => trigger == Trigger::Manual,
            RescanAfterRefresh::Never => false,
        };
        if let Some(pipeline) = self.pipeline()
            && let Err(error) = pipeline.follow_folder_names(title_id).await
        {
            tracing::warn!(%error, "the folder of a refreshed movie could not be renamed");
        }
        if rescan && let Some(pipeline) = self.pipeline() {
            match pipeline.rescan_title(title_id).await {
                // The files are being worked on; the film itself is up to date.
                Err(Error::Conflict(why)) => {
                    tracing::warn!(title_id, %why, "a refreshed movie was not scanned")
                }
                scanned => {
                    scanned?;
                }
            }
        } else if let Err(error) = self.core.apply_auto_tags(&[title_id]).await {
            tracing::debug!(%error, "auto tags could not be applied to a refreshed movie");
        }
        Ok(())
    }

    /// The title as it is stored now.
    async fn stored(&self, title_id: i64) -> Result<Title> {
        let found = self.core.library().titles(&[title_id]).await?.pop();
        found.ok_or_else(|| Error::not_found(format!("title {title_id}")))
    }

    /// Why TMDB is not asked for films, if it is not: it has no key, refused the one it has, or
    /// the user took it off the sources.
    fn tmdb_out_of_reach(&self) -> Option<String> {
        let gateway = self.gateway().ok()?;
        let status = gateway.provider("tmdb").ok()?;
        let sources = gateway.settings().sources.remove(MEDIA_TYPE).map(|order| order.lookup);
        let why = if !sources.unwrap_or_default().iter().any(|provider| provider == "tmdb") {
            "is not among the sources of movies"
        } else if !status.configured {
            "needs a key, and none is set"
        } else if status.key_rejected {
            "refused the key that is set"
        } else {
            return None;
        };
        Some(format!("{} {why}", status.name))
    }

    /// The film as TMDB has it now, and whether every source asked has answered. One TMDB no
    /// longer has is marked as deleted, as upstream marks it, and the error is passed on.
    async fn fetch_again(&self, title_id: i64, source: &str, id: &str) -> Result<(Movie, bool)> {
        let found = self.gateway()?.title(MEDIA_TYPE, source, id, Mode::Refresh).await.map_err(meta_error);
        let gone = match found {
            Ok((found, freshness)) => {
                // Another provider may still answer for a film TMDB has dropped.
                let missing =
                    freshness.sources.iter().any(|r| r.provider == "tmdb" && r.outcome == Outcome::Missing);
                match found {
                    mediarr_metadata::gateway::Title::Movie(movie) if !missing => {
                        return Ok((*movie, data::all_answered(&freshness)));
                    }
                    mediarr_metadata::gateway::Title::Movie(_) => format!("{source}:{id} at TMDB"),
                    _ => {
                        return Err(Error::Internal(
                            "the metadata service answered with something that is not a film".into(),
                        ));
                    }
                }
            }
            // Only TMDB can say that a film is gone. That another provider does not know its
            // number means nothing.
            Err(Error::NotFound(what)) => match self.tmdb_out_of_reach() {
                Some(reason) => return Err(Error::conflict(format!("the movie stays as it is: {reason}"))),
                None => what,
            },
            Err(other) => return Err(other),
        };
        let _writing = TITLE_DATA.lock().await;
        let data = self.stored(title_id).await?.data;
        if data.get("status").and_then(Value::as_str) != Some("deleted") {
            let mut kept = data.clone();
            kept["status"] = json!("deleted");
            let change = TitleChange { data: Some(kept), ..Default::default() };
            self.core.library().update_title(title_id, change).await?;
        }
        Err(Error::NotFound(gone))
    }

    /// Refreshes the films that are due (upstream's `ShouldRefreshMovie`): recent and coming
    /// films every twelve hours, the rest once a week; all of them when `force` is set.
    pub async fn refresh_due(&self, force: bool, ctx: &CommandContext) -> Result<String> {
        let now = Utc::now();
        let mut refreshed = 0;
        let mut failed = 0;
        let mut stopped = String::new();
        let titles = self.core.library().all_titles(MEDIA_TYPE).await?;
        for (index, title) in titles.iter().enumerate() {
            if ctx.is_cancelled() {
                stopped = format!(", stopped after {index} of {}", titles.len());
                break;
            }
            if index > 0 && index.is_multiple_of(10) {
                ctx.progress(format!("Refreshing movies, {index} of {} looked at", titles.len())).await;
            }
            // Not when the title last changed: a tag or the monitored switch changes it too.
            let age = now - data::last_sync(&title.data).unwrap_or(title.added_at);
            let recent =
                title.year.is_none_or(|y| y >= now.format("%Y").to_string().parse::<i32>().unwrap_or(0) - 1)
                    || title.data.get("status").and_then(Value::as_str) != Some("released");
            let due = force || age > Duration::days(7) || (recent && age > Duration::hours(12));
            if !due {
                continue;
            }
            match self.refresh(title.id, ctx.trigger).await {
                Ok(_) => refreshed += 1,
                Err(error) => {
                    failed += 1;
                    tracing::warn!(movie = %title.name, %error, "a movie could not be refreshed");
                }
            }
        }
        Ok(format!(
            "Refreshed {refreshed} movies{}{stopped}",
            if failed > 0 { format!(", {failed} failed") } else { String::new() }
        ))
    }

    /// Deletes a film from the library.
    pub async fn delete(&self, title_id: i64, options: &DeleteOptions) -> Result<()> {
        self.core.events().allow_change()?;
        let (service, options) = (self.clone(), options.clone());
        // A task of its own: moving a large folder into the recycle bin takes long, and a
        // browser that gives up must not leave the film half deleted.
        let deleted = tokio::spawn(async move {
            let whole = service.delete_now(title_id, &options);
            match service.pipeline() {
                // Nothing is imported into the folder between its removal and the title's.
                Some(pipeline) => pipeline.for_title(title_id, Work::Deleting, whole).await,
                None => whole.await,
            }
        });
        deleted.await.map_err(|e| Error::Internal(e.to_string()))?
    }

    async fn delete_now(&self, title_id: i64, options: &DeleteOptions) -> Result<()> {
        let detail = self.core.library().get_title(title_id).await?;
        if detail.title.media_type != MEDIA_TYPE {
            return Err(Error::invalid("that title is not a movie"));
        }
        let info =
            mediarr_import::announce::title_info(&self.core, &detail.title, detail.title.versions.first())
                .await;
        let mut size = 0;
        for version in &detail.title.versions {
            size += self.core.files().of_version(version.id).await?.iter().map(|f| f.size).sum::<i64>();
        }
        if options.delete_files {
            let pipeline = self
                .pipeline()
                .ok_or_else(|| Error::Internal("the import pipeline is not running".into()))?;
            pipeline.delete_title_folders(title_id).await?;
        }
        if options.add_import_exclusion
            && let Some(lists) = self.core.service::<mediarr_importlists::ImportLists>()
        {
            lists
                .add_exclusion(MEDIA_TYPE, &detail.title.links, &detail.title.name, detail.title.year)
                .await?;
        }
        self.core.library().delete_title(title_id).await?;
        self.core.events().announce(Body::TitleDelete {
            title: info,
            deleted_files: options.delete_files,
            size,
        });
        tracing::info!(movie = %detail.title.name, files = options.delete_files, "deleted a movie");
        Ok(())
    }

    /// Refuses a version name that none of the titles has: it was mistyped.
    pub async fn check_version(&self, title_ids: &[i64], name: &str) -> Result<()> {
        let titles = self.core.library().titles(title_ids).await?;
        if titles.iter().flat_map(|t| &t.versions).any(|v| same_name(&v.name, name)) {
            return Ok(());
        }
        Err(Error::invalid(format!("no movie of the selection has a version named {name}")))
    }

    /// Changes many films at once. Everything that can be refused is refused before the first
    /// film is changed; one that cannot be changed then does not keep the others from it, and is
    /// named in the answer.
    pub async fn edit_many(&self, change: EditorChange) -> Result<Edited> {
        self.core.events().allow_change()?;
        let root = self.check_change(&change).await?;
        if let Some(name) = &change.version {
            self.check_version(&change.title_ids, name).await?;
        }
        self.change_all(&change, root).await
    }

    /// [`MovieService::edit_many`], which fails when one of the films could not be changed. The
    /// others are changed all the same.
    ///
    /// Asked for one title at a time, a title without the version keeps its versions as they
    /// are; whoever asks that way checks the name once, with [`MovieService::check_version`].
    pub async fn edit(&self, change: EditorChange) -> Result<Vec<Title>> {
        self.core.events().allow_change()?;
        let root = self.check_change(&change).await?;
        if let Some(name) = &change.version
            && change.title_ids.len() > 1
        {
            self.check_version(&change.title_ids, name).await?;
        }
        let Edited { titles, mut failed } = self.change_all(&change, root).await?;
        if failed.is_empty() {
            return Ok(titles);
        }
        if failed.len() == 1 && titles.is_empty() {
            return Err(failed.remove(0).1);
        }
        const NAMED: usize = 10;
        let mut reasons: Vec<String> =
            failed.iter().take(NAMED).map(|(name, error)| format!("{name}: {error}")).collect();
        if failed.len() > NAMED {
            reasons.push(format!("and {} more", failed.len() - NAMED));
        }
        Err(Error::Conflict(format!(
            "Changed {} of {} movies. Not changed: {}",
            titles.len(),
            titles.len() + failed.len(),
            reasons.join("; ")
        )))
    }

    async fn change_all(&self, change: &EditorChange, root: Option<RootFolder>) -> Result<Edited> {
        let mut progress = Progress::default();
        let saved = self.save_all(change, root.as_ref(), &mut progress).await;
        // Moving the files may take hours, longer than anybody waits for an answer: a command
        // does that once everything else is saved. When an error ended the change half way,
        // those that were changed before it are still to move.
        if let Some(root) = root.filter(|_| !progress.to_move.is_empty()) {
            let body =
                json!({ "destinationRootFolder": root.path, "moveFiles": true, "movies": progress.to_move });
            self.core
                .commands()
                .push(crate::commands::BULK_MOVE_MOVIE, body, Priority::Normal, Trigger::Manual)
                .await?;
        }
        saved?;
        let titles = self.core.library().titles(&progress.changed).await?;
        Ok(Edited { titles, failed: progress.failed })
    }

    /// Saves a bulk change, a few hundred films at a time: a write for each would take minutes
    /// for a large library.
    async fn save_all(
        &self,
        change: &EditorChange,
        root: Option<&RootFolder>,
        progress: &mut Progress,
    ) -> Result<()> {
        // A new folder recorded without moving the files must not come between an import's
        // choice of the folder and its record of the file, so each film then waits for its turn.
        let turns = self.pipeline().filter(|_| root.is_some() && !change.move_files);
        // One that is named twice is changed, and counted, once.
        let mut seen = HashSet::new();
        let title_ids: Vec<i64> = change.title_ids.iter().copied().filter(|id| seen.insert(*id)).collect();
        for ids in title_ids.chunks(CHANGED_AT_ONCE) {
            // Read shortly before they are changed: tags are added to and taken from what a
            // title has at that moment.
            let titles = self.core.library().titles(ids).await?;
            if let Some(pipeline) = &turns {
                for title in &titles {
                    let in_turn = async {
                        let planned = plan(&self.stored(title.id).await?, change, root);
                        self.save(std::slice::from_ref(&planned)).await?;
                        Ok(planned)
                    };
                    let saved = pipeline.for_title(title.id, Work::Changing, in_turn).await;
                    progress.keep(&title.name, saved)?;
                }
                continue;
            }
            let planned: Vec<Planned> = titles.iter().map(|title| plan(title, change, root)).collect();
            let all_saved = match self.save(&planned).await {
                Ok(()) => true,
                // One that is refused takes the others of its write back with it. Saved one by
                // one, only that one is left out.
                Err(Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_)) => false,
                Err(error) => return Err(error),
            };
            for (title, planned) in titles.iter().zip(planned) {
                let saved = if all_saved { Ok(()) } else { self.save(std::slice::from_ref(&planned)).await };
                progress.keep(&title.name, saved.map(|()| planned))?;
            }
        }
        Ok(())
    }

    /// Saves what is planned for several films in as few writes as possible.
    async fn save(&self, planned: &[Planned]) -> Result<()> {
        let library = self.core.library();
        let versions: Vec<_> = planned.iter().flat_map(|one| one.versions.iter().cloned()).collect();
        library.update_versions(&versions).await?;
        let tags: Vec<_> = planned.iter().filter_map(|one| Some((one.title_id, one.tags.clone()?))).collect();
        library.set_tags_of_many(&tags).await
    }

    /// Refuses a change that asks for something that does not exist, a title included, or makes
    /// no sense, and gives the root folder it names.
    async fn check_change(&self, change: &EditorChange) -> Result<Option<RootFolder>> {
        if let Some(availability) = &change.minimum_availability
            && !matches!(availability.as_str(), "announced" | "inCinemas" | "released")
        {
            return Err(Error::invalid(format!("{availability:?} is not a minimum availability")));
        }
        if change.version.is_some() && change.all_versions {
            return Err(Error::invalid("name one version or choose all of them, not both"));
        }
        if let Some(tags) = &change.tags {
            match change.apply_tags.as_deref().unwrap_or("replace") {
                "add" | "replace" => {
                    let known = self.core.tags().list().await?;
                    if let Some(id) = tags.iter().find(|id| !known.iter().any(|t| t.id == **id)) {
                        return Err(Error::invalid(format!("tag {id} does not exist")));
                    }
                }
                "remove" => {}
                other => {
                    return Err(Error::invalid(format!(
                        "{other:?} is not a way to apply tags (add, remove, replace)"
                    )));
                }
            }
        }
        if let Some(id) = change.profile_id
            && let Some(releases) = self.core.service::<Releases>()
            && releases.quality_profile(id).await?.media_type != MEDIA_TYPE
        {
            return Err(Error::invalid("that quality profile is not for movies"));
        }
        let found = self.core.library().titles(&change.title_ids).await?;
        let known: HashSet<i64> = found.iter().filter(|t| t.media_type == MEDIA_TYPE).map(|t| t.id).collect();
        if let Some(id) = change.title_ids.iter().find(|id| !known.contains(id)) {
            return Err(if found.iter().any(|t| t.id == *id) {
                Error::invalid(format!("title {id} is not a movie"))
            } else {
                Error::not_found(format!("title {id}"))
            });
        }
        let Some(id) = change.root_folder_id else { return Ok(None) };
        let folder = self.core.root_folders().get_without_unmapped(id).await?;
        if folder.media_type != MEDIA_TYPE {
            return Err(Error::invalid("that root folder is not for movies"));
        }
        Ok(Some(folder))
    }

    /// The folders of a root folder no film uses, each with the films its name fits.
    pub async fn import_candidates(&self, root_folder_id: i64) -> Result<Vec<ImportCandidate>> {
        let folders = self.import_folders(root_folder_id).await?;
        self.look_up_folders(folders).await
    }

    /// The folders of a root folder no film uses, not yet looked up.
    pub async fn import_folders(&self, root_folder_id: i64) -> Result<Vec<UnmappedFolder>> {
        let root = self.core.root_folders().get_without_unmapped(root_folder_id).await?;
        if root.media_type != MEDIA_TYPE {
            return Err(Error::invalid("that root folder is not for movies"));
        }
        let listed = self.core.root_folders().list_with(Some(MEDIA_TYPE), true).await?;
        Ok(listed
            .into_iter()
            .find(|r| r.id == root_folder_id)
            .map(|r| r.unmapped_folders)
            .unwrap_or_default())
    }

    /// Asks the providers which films the names of folders fit, several folders at a time:
    /// one after another, a large collection would keep the person waiting for many minutes.
    /// A folder no provider could be asked about has no matches. When none of the others has
    /// any either, as when only one is looked up, it fails with the reason.
    pub async fn look_up_folders(&self, folders: Vec<UnmappedFolder>) -> Result<Vec<ImportCandidate>> {
        let gateway = self.gateway()?;
        let links = self.core.library().links_of(MEDIA_TYPE, "tmdb").await?;
        let mut waiting = folders.into_iter().enumerate();
        let mut running = JoinSet::new();
        let mut found = Vec::new();
        loop {
            while running.len() < LOOKUPS_AT_ONCE
                && let Some((place, folder)) = waiting.next()
            {
                let gateway = gateway.clone();
                running.spawn(async move {
                    let matches = films_named(&gateway, &folder.name).await;
                    (place, folder, matches)
                });
            }
            match running.join_next().await {
                Some(done) => found.push(done.map_err(|e| Error::Internal(e.to_string()))?),
                None => break,
            }
        }
        if !found.iter().any(|(.., matches)| matches!(matches, Ok(some) if !some.is_empty()))
            && let Some(failed) = found.iter().position(|(.., matches)| matches.is_err())
            && let (.., Err(error)) = found.swap_remove(failed)
        {
            return Err(error);
        }
        found.sort_by_key(|(place, ..)| *place);
        Ok(found
            .into_iter()
            .map(|(_, folder, matches)| {
                let matches = matches.unwrap_or_default();
                let existing_title_id =
                    matches.first().and_then(|h| h.ids.get("tmdb")).and_then(|t| links.get(t)).copied();
                ImportCandidate { name: folder.name, path: folder.path, matches, existing_title_id }
            })
            .collect())
    }

    /// Takes in folders already on disk as films of the library. One that fails does not stop
    /// the others; the error then says how many were added and why the rest were not.
    pub async fn import_existing(&self, folders: Vec<ImportExisting>) -> Result<Vec<TitleDetail>> {
        self.core.events().allow_change()?;
        let total = folders.len();
        let mut added = Vec::new();
        let mut failed = Vec::new();
        for (folder, result) in self.import_each(folders).await {
            match result {
                Ok(detail) => added.push(detail),
                Err(error) => failed.push((folder, error)),
            }
        }
        match failed.pop() {
            None => Ok(added),
            Some((_, error)) if total == 1 => Err(error),
            Some(last) => {
                failed.push(last);
                const NAMED: usize = 10;
                let mut reasons: Vec<String> =
                    failed.iter().take(NAMED).map(|(folder, error)| format!("{folder}: {error}")).collect();
                if failed.len() > NAMED {
                    reasons.push(format!("and {} more", failed.len() - NAMED));
                }
                Err(Error::Conflict(format!(
                    "Added {} of {total} folders. Not added: {}",
                    added.len(),
                    reasons.join("; ")
                )))
            }
        }
    }

    /// Takes in folders one after another, with what became of each, by its name.
    pub async fn import_each(&self, folders: Vec<ImportExisting>) -> Vec<(String, Result<TitleDetail>)> {
        let mut out = Vec::with_capacity(folders.len());
        for folder in folders {
            let name = folder.folder.clone();
            out.push((name, self.import_folder(folder).await));
        }
        out
    }

    async fn import_folder(&self, folder: ImportExisting) -> Result<TitleDetail> {
        let (source, id) = match (folder.tmdb_id, &folder.source, &folder.id) {
            (Some(tmdb), _, _) => ("tmdb".to_string(), tmdb.to_string()),
            (None, Some(source), Some(id)) => (source.clone(), id.clone()),
            _ => {
                return Err(Error::invalid(format!(
                    "the folder {} needs a tmdbId, or a source and an id",
                    folder.folder
                )));
            }
        };
        let request = AddFromSource {
            media_type: MEDIA_TYPE.into(),
            source,
            id,
            root_folder_id: folder.root_folder_id,
            profile_id: folder.profile_id,
            monitored: folder.monitored,
            version_data: json!({ "minimumAvailability": folder.minimum_availability }),
            version_name: None,
            folder: Some(folder.folder.clone()),
            tags: folder.tags.clone(),
            search: folder.search,
            options: json!({ "monitor": folder.monitor.clone().unwrap_or_else(|| "movieOnly".into()), "addMethod": "import" }),
        };
        self.add_movie(request).await
    }
}

#[async_trait::async_trait]
impl TitleAdder for MovieService {
    async fn add(&self, request: AddFromSource) -> Result<TitleDetail> {
        self.add_movie(request).await
    }
}
