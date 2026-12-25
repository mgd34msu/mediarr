//! Metadata profiles (upstream Lidarr's `MetadataProfile`): which albums of an artist the
//! library keeps, by their primary type, their secondary types, and the status of their
//! releases. Every artist has one.
//!
//! Upstream ships two: `Standard` (studio albums with official releases) and `None`, which
//! keeps no album and is what an artist gets when only some of its albums are wanted. The
//! `None` profile can be neither changed nor deleted, and a profile an artist uses cannot be
//! deleted.

use chrono::{DateTime, Utc};
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::ActiveValue::{NotSet, Set};
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, DbErr, EntityTrait, QueryFilter, QueryOrder};
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use utoipa::ToSchema;

use mediarr_core::events::Action;

use crate::MEDIA_TYPE;

/// The resource changes of metadata profiles are published as.
pub const RESOURCE: &str = "metadataProfile";

/// The profile that keeps no album.
pub const NONE_PROFILE: &str = "None";

/// MusicBrainz's primary types of release group, in upstream's order.
pub const PRIMARY_TYPES: [&str; 5] = ["Album", "EP", "Single", "Broadcast", "Other"];

/// MusicBrainz's secondary types; an album without any is a studio album.
pub const SECONDARY_TYPES: [&str; 12] = [
    "Studio",
    "Compilation",
    "Soundtrack",
    "Spokenword",
    "Interview",
    "Audiobook",
    "Live",
    "Remix",
    "DJ-mix",
    "Mixtape/Street",
    "Demo",
    "Audio drama",
];

/// MusicBrainz's release statuses.
pub const RELEASE_STATUSES: [&str; 4] = ["Official", "Promotion", "Bootleg", "Pseudo-Release"];

pub mod entity {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "metadata_profile")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        /// `[{ "name": "Album", "allowed": true }, ...]`
        pub primary_types: Json,
        pub secondary_types: Json,
        pub release_statuses: Json,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Schema of the metadata profiles, for both database engines.
pub fn migrations() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Profiles), Box::new(ScanOnce)]
}

/// The program before this step recorded MP3 files with a variable bitrate without a quality, and
/// the tracks of some live albums as those of the studio album. A scan sets that right, and until
/// then releases are compared with the wrong file: the daily scan is due at the next start. A new
/// library has no such task yet.
#[derive(Debug)]
struct ScanOnce;

impl MigrationName for ScanOnce {
    fn name(&self) -> &str {
        "music_0002_scan_once"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for ScanOnce {
    async fn up(&self, m: &SchemaManager) -> std::result::Result<(), DbErr> {
        let due = Query::update()
            .table("scheduled_task")
            .value("last_execution", DateTime::<Utc>::UNIX_EPOCH)
            .and_where(Expr::col("name").eq(crate::commands::RESCAN_FOLDERS))
            .to_owned();
        m.exec_stmt(due).await
    }
}

#[derive(Debug)]
struct Profiles;

impl MigrationName for Profiles {
    fn name(&self) -> &str {
        "music_0001_metadata_profiles"
    }
}

fn seed(allowed: &[&str], all: &[&str]) -> Value {
    Value::Array(all.iter().map(|name| json!({ "name": name, "allowed": allowed.contains(name) })).collect())
}

#[async_trait::async_trait]
impl MigrationTrait for Profiles {
    async fn up(&self, m: &SchemaManager) -> std::result::Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("metadata_profile")
                .col(big_pk_auto("id"))
                .col(string_len("name", 100))
                .col(json_binary("primary_types"))
                .col(json_binary("secondary_types"))
                .col(json_binary("release_statuses"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_metadata_profile_name")
                .table("metadata_profile")
                .col("name")
                .unique()
                .to_owned(),
        )
        .await?;
        let insert = Query::insert()
            .into_table("metadata_profile")
            .columns(["name", "primary_types", "secondary_types", "release_statuses"])
            .values_panic([
                "Standard".into(),
                seed(&["Album"], &PRIMARY_TYPES).into(),
                seed(&["Studio"], &SECONDARY_TYPES).into(),
                seed(&["Official"], &RELEASE_STATUSES).into(),
            ])
            .values_panic([
                NONE_PROFILE.into(),
                seed(&[], &PRIMARY_TYPES).into(),
                seed(&[], &SECONDARY_TYPES).into(),
                seed(&[], &RELEASE_STATUSES).into(),
            ])
            .to_owned();
        m.exec_stmt(insert).await?;
        Ok(())
    }
}

/// One type or status and whether the profile keeps it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ProfileEntry {
    pub name: String,
    pub allowed: bool,
}

/// A metadata profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MetadataProfile {
    pub id: i64,
    pub name: String,
    pub primary_album_types: Vec<ProfileEntry>,
    pub secondary_album_types: Vec<ProfileEntry>,
    pub release_statuses: Vec<ProfileEntry>,
}

/// A metadata profile as it is added or changed. Types and statuses left out are not kept.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MetadataProfileInput {
    pub name: String,
    #[serde(default)]
    pub primary_album_types: Vec<ProfileEntry>,
    #[serde(default)]
    pub secondary_album_types: Vec<ProfileEntry>,
    #[serde(default)]
    pub release_statuses: Vec<ProfileEntry>,
}

fn entries(value: &Value, all: &[&str]) -> Vec<ProfileEntry> {
    let stored: Vec<ProfileEntry> = serde_json::from_value(value.clone()).unwrap_or_default();
    all.iter()
        .map(|name| ProfileEntry {
            name: (*name).to_owned(),
            allowed: stored.iter().any(|e| e.name.eq_ignore_ascii_case(name) && e.allowed),
        })
        .collect()
}

fn complete(given: &[ProfileEntry], all: &[&str], what: &str) -> Result<Value> {
    for entry in given {
        if !all.iter().any(|n| n.eq_ignore_ascii_case(&entry.name)) {
            return Err(Error::invalid(format!("{:?} is not a {what} ({})", entry.name, all.join(", "))));
        }
    }
    Ok(Value::Array(
        all.iter()
            .map(|name| {
                let allowed = given.iter().any(|e| e.name.eq_ignore_ascii_case(name) && e.allowed);
                json!({ "name": name, "allowed": allowed })
            })
            .collect(),
    ))
}

impl From<entity::Model> for MetadataProfile {
    fn from(row: entity::Model) -> Self {
        Self {
            id: row.id,
            name: row.name,
            primary_album_types: entries(&row.primary_types, &PRIMARY_TYPES),
            secondary_album_types: entries(&row.secondary_types, &SECONDARY_TYPES),
            release_statuses: entries(&row.release_statuses, &RELEASE_STATUSES),
        }
    }
}

impl MetadataProfile {
    fn allows(list: &[ProfileEntry], name: &str) -> bool {
        list.iter().any(|e| e.allowed && e.name.eq_ignore_ascii_case(name))
    }

    /// Whether the profile keeps an album of these types (upstream's album filter: the
    /// primary type allowed, and a studio album or one of its secondary types allowed).
    pub fn keeps_album(&self, primary: &str, secondary: &[String]) -> bool {
        if !Self::allows(&self.primary_album_types, primary) {
            return false;
        }
        if secondary.is_empty() {
            return Self::allows(&self.secondary_album_types, "Studio");
        }
        secondary.iter().any(|s| Self::allows(&self.secondary_album_types, s))
    }

    /// Whether the profile keeps releases of this status. A release MusicBrainz gives no
    /// status counts as official.
    pub fn keeps_release(&self, status: Option<&str>) -> bool {
        let status = status.filter(|s| !s.trim().is_empty()).unwrap_or("Official");
        Self::allows(&self.release_statuses, status)
    }

    /// Whether the profile keeps nothing at all.
    pub fn is_empty(&self) -> bool {
        !self
            .primary_album_types
            .iter()
            .chain(&self.secondary_album_types)
            .chain(&self.release_statuses)
            .any(|e| e.allowed)
    }
}

/// The metadata profiles.
#[derive(Debug, Clone)]
pub struct MetadataProfiles {
    core: Core,
}

impl MetadataProfiles {
    pub fn new(core: Core) -> Self {
        Self { core }
    }

    pub async fn list(&self) -> Result<Vec<MetadataProfile>> {
        Ok(entity::Entity::find()
            .order_by_asc(entity::Column::Id)
            .all(self.core.db().conn())
            .await?
            .into_iter()
            .map(MetadataProfile::from)
            .collect())
    }

    pub async fn get(&self, id: i64) -> Result<MetadataProfile> {
        entity::Entity::find_by_id(id)
            .one(self.core.db().conn())
            .await?
            .map(MetadataProfile::from)
            .ok_or_else(|| Error::not_found(format!("metadata profile {id}")))
    }

    /// The profile artists get when none is given: the first that keeps something.
    pub async fn default_profile(&self) -> Result<MetadataProfile> {
        let all = self.list().await?;
        all.iter()
            .find(|p| p.name != NONE_PROFILE)
            .or(all.first())
            .cloned()
            .ok_or_else(|| Error::Internal("there is no metadata profile".into()))
    }

    /// The profile that keeps nothing.
    pub async fn none_profile(&self) -> Result<MetadataProfile> {
        self.list()
            .await?
            .into_iter()
            .find(|p| p.name == NONE_PROFILE)
            .ok_or_else(|| Error::Internal("the None metadata profile is missing".into()))
    }

    /// The profile of an artist of the library.
    pub async fn of_title(&self, title: &mediarr_core::media::library::Title) -> Result<MetadataProfile> {
        match crate::data::int(&title.data, "metadataProfileId") {
            Some(id) => match self.get(id).await {
                Ok(profile) => Ok(profile),
                Err(Error::NotFound(_)) => self.default_profile().await,
                Err(other) => Err(other),
            },
            None => self.default_profile().await,
        }
    }

    async fn check_name(&self, name: &str, except: Option<i64>) -> Result<String> {
        let name = name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err(Error::invalid("a metadata profile needs a name of at most 100 characters"));
        }
        if self.list().await?.iter().any(|p| Some(p.id) != except && p.name.eq_ignore_ascii_case(name)) {
            return Err(Error::Conflict(format!("there is already a metadata profile called {name}")));
        }
        Ok(name.to_string())
    }

    fn check_keeps(input: &MetadataProfileInput) -> Result<(Value, Value, Value)> {
        let primary = complete(&input.primary_album_types, &PRIMARY_TYPES, "primary album type")?;
        let secondary = complete(&input.secondary_album_types, &SECONDARY_TYPES, "secondary album type")?;
        let statuses = complete(&input.release_statuses, &RELEASE_STATUSES, "release status")?;
        // Upstream's validators: a profile must keep at least one of each.
        let any = |v: &Value| v.as_array().is_some_and(|a| a.iter().any(|e| e["allowed"] == json!(true)));
        if !any(&primary) {
            return Err(Error::invalid("Must have at least one allowed primary type"));
        }
        if !any(&secondary) {
            return Err(Error::invalid("Must have at least one allowed secondary type"));
        }
        if !any(&statuses) {
            return Err(Error::invalid("Must have at least one allowed release status"));
        }
        Ok((primary, secondary, statuses))
    }

    pub async fn create(&self, input: MetadataProfileInput) -> Result<MetadataProfile> {
        self.core.events().allow_change()?;
        let name = self.check_name(&input.name, None).await?;
        if name.eq_ignore_ascii_case(NONE_PROFILE) {
            return Err(Error::invalid("the name None is kept for the profile that keeps nothing"));
        }
        let (primary, secondary, statuses) = Self::check_keeps(&input)?;
        let row = entity::ActiveModel {
            id: NotSet,
            name: Set(name),
            primary_types: Set(primary),
            secondary_types: Set(secondary),
            release_statuses: Set(statuses),
        }
        .insert(self.core.db().conn())
        .await?;
        self.core.events().publish(RESOURCE, Action::Created, Some(row.id), &json!({ "id": row.id }));
        Ok(row.into())
    }

    pub async fn update(&self, id: i64, input: MetadataProfileInput) -> Result<MetadataProfile> {
        self.core.events().allow_change()?;
        let current = self.get(id).await?;
        if current.name == NONE_PROFILE {
            return Err(Error::invalid("the None metadata profile cannot be changed"));
        }
        let name = self.check_name(&input.name, Some(id)).await?;
        if name.eq_ignore_ascii_case(NONE_PROFILE) {
            return Err(Error::invalid("the name None is kept for the profile that keeps nothing"));
        }
        let (primary, secondary, statuses) = Self::check_keeps(&input)?;
        let row = entity::ActiveModel {
            id: Set(id),
            name: Set(name),
            primary_types: Set(primary),
            secondary_types: Set(secondary),
            release_statuses: Set(statuses),
        }
        .update(self.core.db().conn())
        .await?;
        self.core.events().publish(RESOURCE, Action::Updated, Some(id), &json!({ "id": id }));
        Ok(row.into())
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.core.events().allow_change()?;
        let current = self.get(id).await?;
        if current.name == NONE_PROFILE {
            return Err(Error::invalid("the None metadata profile cannot be deleted"));
        }
        let users: Vec<String> = self
            .core
            .library()
            .all_titles(MEDIA_TYPE)
            .await?
            .into_iter()
            .filter(|t| crate::data::int(&t.data, "metadataProfileId") == Some(id))
            .map(|t| t.name)
            .collect();
        if !users.is_empty() {
            return Err(Error::Conflict(format!(
                "Profile [{}] is in use by {} artists: {}",
                current.name,
                users.len(),
                users.join(", ")
            )));
        }
        entity::Entity::delete_many().filter(entity::Column::Id.eq(id)).exec(self.core.db().conn()).await?;
        self.core.events().deleted(RESOURCE, id);
        Ok(())
    }

    /// The types and statuses there are, for the profile editor.
    pub fn schema() -> MetadataProfile {
        let none = |all: &[&str]| {
            all.iter().map(|n| ProfileEntry { name: (*n).to_owned(), allowed: false }).collect()
        };
        MetadataProfile {
            id: 0,
            name: String::new(),
            primary_album_types: none(&PRIMARY_TYPES),
            secondary_album_types: none(&SECONDARY_TYPES),
            release_statuses: none(&RELEASE_STATUSES),
        }
    }
}
