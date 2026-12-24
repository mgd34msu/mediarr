//! Collections of films (upstream's `MovieCollection`): the films TMDB groups together, kept
//! with their own settings so that the films of a monitored collection are added by
//! themselves.

use std::collections::{HashMap, HashSet};

use chrono::{DateTime, NaiveDate, Utc};
use mediarr_core::commands::{CommandContext, Priority, Trigger};
use mediarr_core::files::TitleStats;
use mediarr_core::media::library::{AddFromSource, VersionChange};
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::entity::prelude::*;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;
use mediarr_metadata::Gateway;
use mediarr_metadata::fetch::Mode;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use crate::{MEDIA_TYPE, data};

pub const COLLECTION_RESOURCE: &str = "collection";
const PICTURES: &str = "https://image.tmdb.org/t/p/original";

pub mod entity {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "movie_collection")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub tmdb_id: i64,
        pub title: String,
        pub sort_title: String,
        #[sea_orm(column_type = "Text", nullable)]
        pub overview: Option<String>,
        pub images: Json,
        pub monitored: bool,
        pub root_folder_id: Option<i64>,
        pub profile_id: Option<i64>,
        pub minimum_availability: String,
        pub search_on_add: bool,
        pub tags: Json,
        pub movies: Json,
        pub added_at: DateTimeUtc,
        pub last_info_sync: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

#[derive(Debug)]
pub struct CollectionsMigration;

impl MigrationName for CollectionsMigration {
    fn name(&self) -> &str {
        "movies_0001_collections"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for CollectionsMigration {
    async fn up(&self, m: &SchemaManager) -> std::result::Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("movie_collection")
                .col(big_pk_auto("id"))
                .col(big_integer("tmdb_id"))
                .col(string_len("title", 500))
                .col(string_len("sort_title", 500))
                .col(text_null("overview"))
                .col(json_binary("images"))
                .col(boolean("monitored"))
                .col(big_integer_null("root_folder_id"))
                .col(big_integer_null("profile_id"))
                .col(string_len("minimum_availability", 30))
                .col(boolean("search_on_add"))
                .col(json_binary("tags"))
                .col(json_binary("movies"))
                .col(timestamp_with_time_zone("added_at"))
                .col(timestamp_with_time_zone_null("last_info_sync"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_movie_collection_tmdb_id")
                .table("movie_collection")
                .col("tmdb_id")
                .unique()
                .to_owned(),
        )
        .await
    }
}

/// A film of a collection.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = CollectionMovie)]
pub struct CollectionMovie {
    pub tmdb_id: i64,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    #[schema(required = true)]
    pub overview: Option<String>,
    #[schema(required = true)]
    pub poster: Option<String>,
    #[schema(required = true)]
    pub fanart: Option<String>,
    /// `yyyy-MM-dd`.
    #[schema(required = true)]
    pub release_date: Option<String>,
    /// The id of the film in the library, when it is there.
    #[schema(required = true)]
    pub title_id: Option<i64>,
    /// It has a file in the library.
    pub has_file: bool,
}

/// A collection.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MovieCollection)]
pub struct Collection {
    pub id: i64,
    pub tmdb_id: i64,
    pub title: String,
    pub sort_title: String,
    #[schema(required = true)]
    pub overview: Option<String>,
    #[schema(required = true)]
    pub poster: Option<String>,
    #[schema(required = true)]
    pub fanart: Option<String>,
    /// Films of a monitored collection are added by themselves.
    pub monitored: bool,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    pub minimum_availability: String,
    pub search_on_add: bool,
    pub tags: Vec<i64>,
    pub movies: Vec<CollectionMovie>,
    /// Films of the collection not in the library.
    pub missing: usize,
    pub added_at: DateTime<Utc>,
    #[schema(required = true)]
    pub last_info_sync: Option<DateTime<Utc>>,
}

/// What can change of a collection.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MovieCollectionChange)]
pub struct CollectionChange {
    pub monitored: Option<bool>,
    pub root_folder_id: Option<i64>,
    pub profile_id: Option<i64>,
    pub minimum_availability: Option<String>,
    pub search_on_add: Option<bool>,
    pub tags: Option<Vec<i64>>,
}

/// A collection another program monitored, and how it added its films.
#[derive(Debug, Clone)]
pub struct TakenOver {
    pub tmdb_id: i64,
    pub title: String,
    pub root_folder_id: i64,
    pub profile_id: Option<i64>,
    pub minimum_availability: String,
    pub search_on_add: bool,
    pub tags: Vec<i64>,
}

/// Several collections changed at once (upstream's collection editor).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MovieCollectionBulkChange)]
pub struct CollectionBulkChange {
    pub collection_ids: Vec<i64>,
    #[serde(flatten)]
    pub change: CollectionChange,
    /// Turn on the monitoring of the films of the collections already in the library.
    #[serde(default)]
    pub monitor_movies: Option<bool>,
}

fn image(images: &Value, kind: &str) -> Option<String> {
    images
        .as_array()?
        .iter()
        .find(|i| i.get("kind").and_then(Value::as_str) == Some(kind))?
        .get("url")?
        .as_str()
        .map(str::to_string)
}

fn sort_title(title: &str) -> String {
    let lower = title.to_lowercase();
    for article in ["the ", "a ", "an "] {
        if let Some(rest) = lower.strip_prefix(article) {
            return rest.to_string();
        }
    }
    lower
}

fn checked_availability(value: &str) -> Result<String> {
    match value {
        "announced" | "inCinemas" | "released" => Ok(value.to_string()),
        other => Err(Error::invalid(format!(
            "{other:?} is not a minimum availability (announced, inCinemas, released)"
        ))),
    }
}

/// The films of a collection, as last read from TMDB.
fn parts(row: &entity::Model) -> Vec<CollectionMovie> {
    serde_json::from_value(row.movies.clone()).unwrap_or_default()
}

/// A collection as it is shown, its films marked with what the library has of them.
fn view_of(row: entity::Model, links: &HashMap<String, i64>, stats: &HashMap<i64, TitleStats>) -> Collection {
    let mut movies = parts(&row);
    for movie in &mut movies {
        movie.title_id = links.get(&movie.tmdb_id.to_string()).copied();
        movie.has_file = movie.title_id.is_some_and(|id| stats.get(&id).is_some_and(|s| s.file_count > 0));
    }
    movies.sort_by(|a, b| a.release_date.cmp(&b.release_date));
    let missing = movies.iter().filter(|m| m.title_id.is_none()).count();
    Collection {
        id: row.id,
        tmdb_id: row.tmdb_id,
        title: row.title,
        sort_title: row.sort_title,
        overview: row.overview,
        poster: image(&row.images, "poster"),
        fanart: image(&row.images, "fanart"),
        monitored: row.monitored,
        root_folder_id: row.root_folder_id,
        profile_id: row.profile_id,
        minimum_availability: row.minimum_availability,
        search_on_add: row.search_on_add,
        tags: serde_json::from_value(row.tags).unwrap_or_default(),
        movies,
        missing,
        added_at: row.added_at,
        last_info_sync: row.last_info_sync,
    }
}

/// The collections of the library.
#[derive(Debug, Clone)]
pub struct Collections {
    core: Core,
}

impl Collections {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    /// One collection, with only its own films looked up in the library.
    async fn view(&self, row: entity::Model) -> Result<Collection> {
        let mut links = HashMap::new();
        for movie in parts(&row) {
            let tmdb = movie.tmdb_id.to_string();
            if let Some(title) = self.core.library().find_by_link(MEDIA_TYPE, "tmdb", &tmdb).await? {
                links.insert(tmdb, title);
            }
        }
        let ids: Vec<i64> = links.values().copied().collect();
        let stats = self.core.files().stats(&ids).await?;
        Ok(view_of(row, &links, &stats))
    }

    pub async fn list(&self) -> Result<Vec<Collection>> {
        let rows =
            entity::Entity::find().order_by_asc(entity::Column::SortTitle).all(self.core.db().conn()).await?;
        // What the library has is read once for all of them.
        let links = self.core.library().links_of(MEDIA_TYPE, "tmdb").await?;
        let ids: HashSet<i64> =
            rows.iter().flat_map(parts).filter_map(|m| links.get(&m.tmdb_id.to_string()).copied()).collect();
        let stats = self.core.files().stats(&ids.into_iter().collect::<Vec<_>>()).await?;
        Ok(rows.into_iter().map(|row| view_of(row, &links, &stats)).collect())
    }

    /// The monitored collections, by their title and root folder alone.
    pub(crate) async fn monitored_roots(&self) -> Result<Vec<(String, Option<i64>)>> {
        Ok(entity::Entity::find()
            .select_only()
            .column(entity::Column::Title)
            .column(entity::Column::RootFolderId)
            .filter(entity::Column::Monitored.eq(true))
            .order_by_asc(entity::Column::SortTitle)
            .into_tuple()
            .all(self.core.db().conn())
            .await?)
    }

    /// The collections the films of the library say they belong to, by TMDB id, each with one
    /// of those films.
    async fn referred(&self) -> Result<HashMap<i64, i64>> {
        Ok(data::field_of_all(&self.core, "collection")
            .await?
            .into_iter()
            .filter_map(|(title_id, collection)| {
                let collection: Value = serde_json::from_str(&collection).ok()?;
                Some((collection.get("tmdbId")?.as_i64()?, title_id))
            })
            .collect())
    }

    /// Forgets the collections no film of the library belongs to any more, monitored or not:
    /// a monitored one would add again the films that were just deleted (upstream removes a
    /// collection with its last film). Says how many went.
    pub async fn remove_orphaned(&self) -> Result<usize> {
        // The collections are read first: one made for a film added from here on is not
        // among them, and so is not taken for one that nothing refers to.
        let rows = entity::Entity::find().all(self.core.db().conn()).await?;
        if rows.is_empty() {
            return Ok(0);
        }
        let referred = self.referred().await?;
        let links = self.core.library().links_of(MEDIA_TYPE, "tmdb").await?;
        let mut removed = 0;
        for row in rows {
            let has_a_film = referred.contains_key(&row.tmdb_id)
                || parts(&row).iter().any(|m| links.contains_key(&m.tmdb_id.to_string()));
            if !has_a_film {
                entity::Entity::delete_by_id(row.id).exec(self.core.db().conn()).await?;
                self.core.events().deleted(COLLECTION_RESOURCE, row.id);
                removed += 1;
            }
        }
        Ok(removed)
    }

    pub async fn get(&self, id: i64) -> Result<Collection> {
        let row = entity::Entity::find_by_id(id)
            .one(self.core.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("collection {id}")))?;
        self.view(row).await
    }

    pub async fn by_tmdb(&self, tmdb_id: i64) -> Result<Option<entity::Model>> {
        Ok(entity::Entity::find()
            .filter(entity::Column::TmdbId.eq(tmdb_id))
            .one(self.core.db().conn())
            .await?)
    }

    /// Makes sure the collection a film of the library belongs to is known, and has a new one
    /// read from TMDB right away (upstream's `MovieCollectionAddedHandler`).
    pub async fn ensure_for(&self, title_id: i64) -> Result<Option<i64>> {
        let Some((id, new)) = self.record_for(title_id).await? else { return Ok(None) };
        if new {
            self.queue_refresh(id).await?;
        }
        Ok(Some(id))
    }

    /// Monitors a collection as another program did, and returns its id. Its films are known and
    /// added once it was read from TMDB: see [`refresh_soon`](Self::refresh_soon).
    pub async fn take_over(&self, taken: TakenOver) -> Result<i64> {
        self.core.events().allow_change()?;
        let availability = checked_availability(&taken.minimum_availability)?;
        let known = self.by_tmdb(taken.tmdb_id).await?;
        let new = known.is_none();
        let mut row: entity::ActiveModel = match known {
            Some(row) => row.into(),
            None => entity::ActiveModel {
                tmdb_id: Set(taken.tmdb_id),
                sort_title: Set(sort_title(&taken.title)),
                title: Set(taken.title),
                overview: Set(None),
                images: Set(json!([])),
                movies: Set(json!([])),
                added_at: Set(mediarr_db::now()),
                last_info_sync: Set(None),
                ..Default::default()
            },
        };
        row.monitored = Set(true);
        row.root_folder_id = Set(Some(taken.root_folder_id));
        row.profile_id = Set(taken.profile_id);
        row.minimum_availability = Set(availability);
        row.search_on_add = Set(taken.search_on_add);
        row.tags = Set(json!(taken.tags));
        let conn = self.core.db().conn();
        let (row, action) = if new {
            (row.insert(conn).await?, mediarr_core::events::Action::Created)
        } else {
            (row.update(conn).await?, mediarr_core::events::Action::Updated)
        };
        self.core.events().publish(COLLECTION_RESOURCE, action, Some(row.id), &json!({ "id": row.id }));
        Ok(row.id)
    }

    /// Has a collection read from TMDB in the background, which also adds the films of a
    /// monitored one.
    pub(crate) async fn queue_refresh(&self, id: i64) -> Result<()> {
        self.refresh_soon(&[id]).await
    }

    /// Has collections read from TMDB in the background, one after the other, which also adds
    /// the films of the monitored ones.
    pub async fn refresh_soon(&self, ids: &[i64]) -> Result<()> {
        self.core
            .commands()
            .push(
                crate::commands::REFRESH_COLLECTIONS,
                json!({ "collectionIds": ids }),
                Priority::Normal,
                Trigger::System,
            )
            .await?;
        Ok(())
    }

    /// Records the collection of a film of the library, taking the film's settings for it when
    /// it is new (upstream adds collections the same way). Says whether it was new.
    pub(crate) async fn record_for(&self, title_id: i64) -> Result<Option<(i64, bool)>> {
        let detail = self.core.library().get_title(title_id).await?;
        let Some(collection) = detail.title.data.get("collection").filter(|c| !c.is_null()) else {
            return Ok(None);
        };
        let Some(tmdb_id) = collection.get("tmdbId").and_then(Value::as_i64) else { return Ok(None) };
        if let Some(row) = self.by_tmdb(tmdb_id).await? {
            return Ok(Some((row.id, false)));
        }
        let version = detail.title.versions.iter().min_by_key(|v| v.position);
        let title = collection.get("title").and_then(Value::as_str).unwrap_or("Collection").to_string();
        let row = entity::ActiveModel {
            tmdb_id: Set(tmdb_id),
            sort_title: Set(sort_title(&title)),
            title: Set(title),
            overview: Set(None),
            images: Set(collection.get("images").cloned().unwrap_or_else(|| json!([]))),
            monitored: Set(false),
            root_folder_id: Set(version.and_then(|v| v.root_folder_id)),
            profile_id: Set(version.and_then(|v| v.profile_id)),
            minimum_availability: Set(version
                .and_then(|v| v.data.get("minimumAvailability").and_then(Value::as_str))
                .unwrap_or("released")
                .to_string()),
            search_on_add: Set(false),
            tags: Set(json!(detail.title.tags)),
            movies: Set(json!([])),
            added_at: Set(mediarr_db::now()),
            last_info_sync: Set(None),
            ..Default::default()
        }
        .insert(self.core.db().conn())
        .await?;
        self.core.events().publish(
            COLLECTION_RESOURCE,
            mediarr_core::events::Action::Created,
            Some(row.id),
            &json!({ "id": row.id }),
        );
        Ok(Some((row.id, true)))
    }

    pub async fn update(&self, id: i64, change: CollectionChange) -> Result<Collection> {
        self.core.events().allow_change()?;
        let row = entity::Entity::find_by_id(id)
            .one(self.core.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("collection {id}")))?;
        self.check_change(&change).await?;
        let turned_on = change.monitored == Some(true) && !row.monitored;
        let mut active: entity::ActiveModel = row.into();
        if let Some(monitored) = change.monitored {
            active.monitored = Set(monitored);
        }
        if let Some(root) = change.root_folder_id {
            active.root_folder_id = Set(Some(root));
        }
        if let Some(profile) = change.profile_id {
            active.profile_id = Set(Some(profile));
        }
        if let Some(availability) = &change.minimum_availability {
            active.minimum_availability = Set(checked_availability(availability)?);
        }
        if let Some(search) = change.search_on_add {
            active.search_on_add = Set(search);
        }
        if let Some(tags) = &change.tags {
            active.tags = Set(json!(tags));
        }
        let row = active.update(self.core.db().conn()).await?;
        let view = self.view(row).await?;
        self.core.events().publish(
            COLLECTION_RESOURCE,
            mediarr_core::events::Action::Updated,
            Some(id),
            &view,
        );
        if turned_on {
            // Which films there are is not known before the collection was read once.
            if view.movies.is_empty() {
                self.queue_refresh(id).await?;
            } else {
                self.add_missing(id).await?;
            }
        }
        Ok(view)
    }

    /// Changes several collections at once. Nothing is changed when one of the ids is not there or
    /// the change is not possible.
    pub async fn update_many(&self, bulk: CollectionBulkChange) -> Result<Vec<Collection>> {
        self.core.events().allow_change()?;
        let known: HashSet<i64> = entity::Entity::find()
            .select_only()
            .column(entity::Column::Id)
            .into_tuple()
            .all(self.core.db().conn())
            .await?
            .into_iter()
            .collect();
        if let Some(id) = bulk.collection_ids.iter().find(|id| !known.contains(id)) {
            return Err(Error::not_found(format!("collection {id}")));
        }
        self.check_change(&bulk.change).await?;
        let mut out = Vec::new();
        for id in &bulk.collection_ids {
            let view = self.update(*id, bulk.change.clone()).await?;
            if let Some(monitor) = bulk.monitor_movies {
                let films: Vec<i64> = view.movies.iter().filter_map(|m| m.title_id).collect();
                self.monitor_films(&films, monitor).await?;
            }
            out.push(self.get(*id).await?);
        }
        Ok(out)
    }

    /// Turns the monitoring of films of the library on or off. On is for the default version, as
    /// in the bulk edit of films, because another one may be off on purpose; off is for all.
    async fn monitor_films(&self, films: &[i64], monitor: bool) -> Result<()> {
        let library = self.core.library();
        for title in library.titles(films).await? {
            let default = title.versions.iter().min_by_key(|v| v.position).map(|v| v.id);
            for version in &title.versions {
                if version.monitored == monitor || (monitor && default != Some(version.id)) {
                    continue;
                }
                let change = VersionChange { monitored: Some(monitor), ..Default::default() };
                library.update_version(version.id, change).await?;
            }
        }
        Ok(())
    }

    /// Refuses a change that cannot be made to any collection.
    async fn check_change(&self, change: &CollectionChange) -> Result<()> {
        if let Some(root) = change.root_folder_id
            && self.core.root_folders().get_without_unmapped(root).await?.media_type != MEDIA_TYPE
        {
            return Err(Error::invalid("that root folder is not for movies"));
        }
        if let Some(availability) = &change.minimum_availability {
            checked_availability(availability)?;
        }
        Ok(())
    }

    /// Reads a collection from TMDB: its films, its overview, its pictures.
    pub async fn refresh(&self, id: i64) -> Result<Collection> {
        let row = entity::Entity::find_by_id(id)
            .one(self.core.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("collection {id}")))?;
        let gateway = self
            .core
            .service::<Gateway>()
            .ok_or_else(|| Error::Internal("the metadata service is not running".into()))?;
        let address = format!("https://api.themoviedb.org/3/collection/{}", row.tmdb_id);
        let found =
            gateway.provider_json("tmdb", &address, &[("language", "en-US")], &[], &[], Mode::Normal).await?;
        let picture = |v: &Value| v.as_str().filter(|p| !p.is_empty()).map(|p| format!("{PICTURES}{p}"));
        let movies: Vec<CollectionMovie> = found
            .get("parts")
            .and_then(Value::as_array)
            .map(|parts| {
                parts
                    .iter()
                    .filter_map(|p| {
                        let release = p
                            .get("release_date")
                            .and_then(Value::as_str)
                            .filter(|d| !d.is_empty())
                            .map(str::to_string);
                        Some(CollectionMovie {
                            tmdb_id: p.get("id")?.as_i64()?,
                            title: p.get("title").and_then(Value::as_str).unwrap_or_default().to_string(),
                            year: release.as_deref().and_then(|d| d.get(..4)).and_then(|y| y.parse().ok()),
                            overview: p
                                .get("overview")
                                .and_then(Value::as_str)
                                .map(str::to_string)
                                .filter(|o| !o.is_empty()),
                            poster: picture(&p["poster_path"]),
                            fanart: picture(&p["backdrop_path"]),
                            release_date: release,
                            title_id: None,
                            has_file: false,
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let mut images = Vec::new();
        if let Some(poster) = picture(&found["poster_path"]) {
            images.push(json!({ "kind": "poster", "url": poster }));
        }
        if let Some(fanart) = picture(&found["backdrop_path"]) {
            images.push(json!({ "kind": "fanart", "url": fanart }));
        }
        let mut active: entity::ActiveModel = row.into();
        if let Some(name) = found.get("name").and_then(Value::as_str).filter(|n| !n.is_empty()) {
            active.title = Set(name.to_string());
            active.sort_title = Set(sort_title(name));
        }
        active.overview =
            Set(found.get("overview").and_then(Value::as_str).map(str::to_string).filter(|o| !o.is_empty()));
        if !images.is_empty() {
            active.images = Set(json!(images));
        }
        active.movies = Set(json!(movies));
        active.last_info_sync = Set(Some(mediarr_db::now()));
        let row = active.update(self.core.db().conn()).await?;
        let view = self.view(row).await?;
        self.core.events().publish(
            COLLECTION_RESOURCE,
            mediarr_core::events::Action::Updated,
            Some(id),
            &view,
        );
        // Looks at the collection as it is now: it may have been monitored while TMDB answered.
        self.add_missing(id).await?;
        Ok(view)
    }

    /// Adds the films of a monitored collection that are not in the library yet.
    pub async fn add_missing(&self, id: i64) -> Result<usize> {
        let view = self.get(id).await?;
        if !view.monitored {
            return Ok(0);
        }
        let Some(root_folder_id) = view.root_folder_id else {
            tracing::warn!(collection = %view.title, "a monitored collection has no root folder; its films are not added");
            return Ok(0);
        };
        let mut added = 0;
        // Only films that are in cinemas or out (upstream's `SyncCollectionMovies`): the daily
        // run adds the others once they are, and some announced ones are never made.
        let today = Utc::now().date_naive();
        let out = |movie: &&CollectionMovie| {
            movie
                .release_date
                .as_deref()
                .and_then(|d| d.parse::<NaiveDate>().ok())
                .is_some_and(|d| d <= today)
        };
        for movie in view.movies.iter().filter(|m| m.title_id.is_none()).filter(out) {
            if crate::service::is_excluded(&self.core, movie.tmdb_id).await {
                continue;
            }
            let request = AddFromSource {
                media_type: MEDIA_TYPE.into(),
                source: "tmdb".into(),
                id: movie.tmdb_id.to_string(),
                root_folder_id,
                profile_id: view.profile_id,
                monitored: true,
                version_data: json!({ "minimumAvailability": view.minimum_availability }),
                version_name: None,
                folder: None,
                tags: view.tags.clone(),
                search: view.search_on_add,
                options: json!({ "monitor": "movieOnly", "addMethod": "collection" }),
            };
            match self.core.library().add_from_source(request).await {
                Ok(_) => added += 1,
                Err(error) => {
                    tracing::warn!(movie = %movie.title, %error, "a film of a monitored collection could not be added")
                }
            }
        }
        Ok(added)
    }

    /// Refreshes every collection (upstream's `RefreshCollections`) and forgets those no film
    /// of the library belongs to any more (upstream's `CleanupOrphanedCollections`).
    pub async fn refresh_all(&self, ctx: &CommandContext) -> Result<String> {
        let removed = self.remove_orphaned().await?;
        let known: HashSet<i64> = entity::Entity::find()
            .select_only()
            .column(entity::Column::TmdbId)
            .into_tuple()
            .all(self.core.db().conn())
            .await?
            .into_iter()
            .collect();
        for (tmdb_id, title_id) in self.referred().await? {
            if !known.contains(&tmdb_id) {
                // Read below with all the others.
                self.record_for(title_id).await?;
            }
        }
        let rows = entity::Entity::find().all(self.core.db().conn()).await?;
        let mut refreshed = 0;
        let mut failed = 0;
        let mut first = String::new();
        let mut stopped = String::new();
        for (index, row) in rows.iter().enumerate() {
            if ctx.is_cancelled() {
                stopped = format!(", stopped after {index} of {}", rows.len());
                break;
            }
            if index > 0 && index.is_multiple_of(10) {
                ctx.progress(format!("Refreshing collections, {index} of {} done", rows.len())).await;
            }
            match self.refresh(row.id).await {
                Ok(_) => refreshed += 1,
                Err(error) => {
                    tracing::warn!(collection = %row.title, %error, "a collection could not be refreshed");
                    failed += 1;
                    // One reason stands for all: mostly they fail because TMDB does not answer.
                    if first.is_empty() {
                        first = format!("{}: {error}", row.title);
                    }
                }
            }
        }
        let done = format!("Refreshed {refreshed} collections, removed {removed}{stopped}");
        if failed == 0 {
            return Ok(done);
        }
        let more = if failed > 1 { format!("; and {} more", failed - 1) } else { String::new() };
        let message = format!("{done}. Not refreshed: {first}{more}");
        if refreshed == 0 { Err(Error::unavailable(message)) } else { Ok(message) }
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.core.events().allow_change()?;
        let removed = entity::Entity::delete_by_id(id).exec(self.core.db().conn()).await?;
        if removed.rows_affected == 0 {
            return Err(Error::not_found(format!("collection {id}")));
        }
        self.core.events().deleted(COLLECTION_RESOURCE, id);
        Ok(())
    }
}
