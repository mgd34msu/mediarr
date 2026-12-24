//! The release pipeline's stored settings: quality definitions, quality, release and delay
//! profiles, custom formats and naming, per media type.
//!
//! Every change that writes more than one row runs in [`mediarr_db::Db::write`].

use std::collections::HashMap;
use std::sync::Arc;

use mediarr_core::entity::{setting, title_version};
use mediarr_core::events::{Action, EventBus};
use mediarr_core::tags::{Tags, replace_links};
use mediarr_core::text;
use mediarr_core::{Error, Result};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::{Alias, Expr, ExprTrait, Query};
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, Order, PaginatorTrait,
    QueryFilter, QueryOrder,
};
use mediarr_indexers::model::Protocol;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::custom_formats::{CustomFormat, Specification};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::profiles::{
    DelayProfile, FormatScore, PreferredTerm, ProfileItem, QualityDefinition, QualityProfile, ReleaseProfile,
};
use crate::quality;
use crate::store::{
    DELAY_PROFILE_TAGS, RELEASE_PROFILE_TAGS, custom_format, delay_profile, naming_config, profile_format,
    quality_definition, quality_profile, release_profile,
};

/// The most characters a name of a profile or format can have.
pub const NAME_MAX: usize = 190;
/// The most terms one list of a release profile can hold.
pub const TERMS_MAX: usize = 500;

/// A media type that uses the release pipeline, and the kind of its releases.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseMediaType {
    pub media_type: String,
    pub kind: ReleaseKind,
    pub label: String,
}

/// The most names of one sort that are listed when a profile cannot be deleted.
const NAMED_USERS: usize = 5;

fn named(what: &str, names: Vec<String>) -> Option<String> {
    let more = names.len().saturating_sub(NAMED_USERS);
    let mut listed = names.into_iter().take(NAMED_USERS).collect::<Vec<_>>().join(" and ");
    if more > 0 {
        listed = format!("{listed} and {more} more");
    }
    (!listed.is_empty()).then(|| format!("{what} {listed}"))
}

/// Whether request defaults, by media type, name the profile.
fn defaults_name(defaults: Option<&Value>, id: i64, four_k_needs: Option<&str>) -> bool {
    defaults.and_then(Value::as_object).is_some_and(|media| {
        media.values().any(|of| {
            let is = |key: &str| of.get(key).and_then(Value::as_i64) == Some(id);
            let four_k = four_k_needs.is_none_or(|on| of.get(on).and_then(Value::as_bool) == Some(true));
            is("profileId") || four_k && is("fourKProfileId")
        })
    })
}

/// What uses a quality profile or would add titles with it, in words. The tables of import
/// lists, collections and requests belong to parts of the program built on this one, so they
/// are read by name.
async fn users_of_quality_profile(db: &impl ConnectionTrait, id: i64) -> Result<Vec<String>> {
    let column = |name: &str| Alias::new(name.to_string());
    let mut used = Vec::new();
    let versions =
        title_version::Entity::find().filter(title_version::Column::ProfileId.eq(id)).count(db).await?;
    if versions > 0 {
        used.push(format!("{versions} version(s)"));
    }
    for (table, label, what) in [
        ("import_list", "name", "the import list(s)"),
        ("movie_collection", "title", "the collection(s)"),
        ("request_rule", "name", "the request rule(s)"),
        ("media_request", "title", "the waiting request(s) for"),
    ] {
        let mut query = Query::select();
        query
            .column(column(label))
            .from(column(table))
            .and_where(Expr::col(column("profile_id")).eq(id))
            .order_by(column("id"), Order::Asc);
        // A request that was answered keeps the profile it was asked with, for the record.
        if table == "media_request" {
            query.and_where(Expr::col(column("status")).eq("pending"));
        }
        let mut names = Vec::new();
        for row in db.query_all(&query).await? {
            names.push(row.try_get::<String>("", label)?);
        }
        used.extend(named(what, names));
    }
    let requests = setting::Entity::find_by_id("requests").one(db).await?;
    if defaults_name(requests.as_ref().and_then(|r| r.value.get("media")), id, Some("fourKEnabled")) {
        used.push("the request settings".into());
    }
    let users = Query::select()
        .columns([column("username"), column("settings")])
        .from(column("app_user"))
        .order_by(column("id"), Order::Asc)
        .to_owned();
    let mut names = Vec::new();
    for row in db.query_all(&users).await? {
        let settings: Value = row.try_get("", "settings")?;
        if defaults_name(settings.get("defaults"), id, None) {
            names.push(row.try_get::<String>("", "username")?);
        }
    }
    used.extend(named("the request defaults of", names));
    Ok(used)
}

/// What is sent to create or change a quality profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QualityProfileInput {
    pub name: String,
    #[serde(default)]
    pub upgrade_allowed: bool,
    pub cutoff: i32,
    pub items: Vec<ProfileItem>,
    #[serde(default)]
    pub min_format_score: i32,
    #[serde(default)]
    pub cutoff_format_score: i32,
    #[serde(default = "one")]
    pub min_upgrade_format_score: i32,
    /// Scores of custom formats; those left out score 0.
    #[serde(default)]
    pub format_items: Vec<FormatScoreInput>,
    /// Film profiles only: a language, `Any` (-1) or `Original` (-2).
    #[serde(default)]
    pub language: Option<Language>,
}

fn one() -> i32 {
    1
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FormatScoreInput {
    pub format: i64,
    pub score: i32,
}

/// What is sent to create or change a custom format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomFormatInput {
    pub name: String,
    #[serde(default)]
    pub include_custom_format_when_renaming: bool,
    pub specifications: Vec<Specification>,
}

/// What is sent to create or change a release profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReleaseProfileInput {
    #[serde(default)]
    pub name: String,
    #[serde(default = "yes")]
    pub enabled: bool,
    #[serde(default)]
    pub required: Vec<String>,
    #[serde(default)]
    pub ignored: Vec<String>,
    #[serde(default)]
    pub preferred: Vec<PreferredTerm>,
    #[serde(default)]
    pub include_preferred_when_renaming: bool,
    #[serde(default)]
    pub indexer_id: Option<i64>,
    #[serde(default)]
    pub tags: Vec<i64>,
}

fn yes() -> bool {
    true
}

/// What is sent to create or change a delay profile.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DelayProfileInput {
    #[serde(default = "yes")]
    pub enable_usenet: bool,
    #[serde(default = "yes")]
    pub enable_torrent: bool,
    pub preferred_protocol: Protocol,
    #[serde(default)]
    pub usenet_delay: i32,
    #[serde(default)]
    pub torrent_delay: i32,
    #[serde(default)]
    pub bypass_if_highest_quality: bool,
    #[serde(default)]
    pub bypass_if_above_custom_format_score: bool,
    #[serde(default)]
    pub minimum_custom_format_score: i32,
    #[serde(default)]
    pub tags: Vec<i64>,
}

/// A change to the definition of one quality.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct QualityDefinitionInput {
    pub quality: i32,
    pub title: String,
    pub min_size: Option<f64>,
    pub max_size: Option<f64>,
    pub preferred_size: Option<f64>,
}

/// The release pipeline's stored settings.
#[derive(Debug, Clone)]
pub struct Releases {
    db: Db,
    events: EventBus,
    tags: Tags,
    media: Arc<Vec<ReleaseMediaType>>,
}

impl Releases {
    pub fn new(db: Db, events: EventBus, tags: Tags, media: Vec<ReleaseMediaType>) -> Self {
        Self { db, events, tags, media: Arc::new(media) }
    }

    pub fn db(&self) -> &Db {
        &self.db
    }

    pub fn tags(&self) -> &Tags {
        &self.tags
    }

    /// The media types that use the pipeline.
    pub fn media_types(&self) -> &[ReleaseMediaType] {
        &self.media
    }

    /// The kind of the media type's releases, or an error naming the known media types.
    pub fn kind_of(&self, media_type: &str) -> Result<ReleaseKind> {
        self.media.iter().find(|m| m.media_type == media_type).map(|m| m.kind).ok_or_else(|| {
            let known: Vec<&str> = self.media.iter().map(|m| m.media_type.as_str()).collect();
            Error::invalid(format!(
                "the media type {media_type:?} has no quality profiles; these do: {}",
                known.join(", ")
            ))
        })
    }

    /// Creates what upstream creates on first start, for each media type that has none of it:
    /// the quality definitions, the default quality profiles and the default delay profile,
    /// and gives versions without a profile the first one.
    pub async fn ensure_defaults(&self) -> Result<()> {
        for media in self.media.iter() {
            let (media_type, kind) = (media.media_type.as_str(), media.kind);
            self.db
                .write(|txn| async move {
                    ensure_definitions(&txn, media_type, kind).await?;
                    let profiles = quality_profile::Entity::find()
                        .filter(quality_profile::Column::MediaType.eq(media_type))
                        .count(&*txn)
                        .await?;
                    if profiles == 0 {
                        for profile in QualityProfile::defaults(kind, media_type) {
                            insert_profile_row(&txn, &profile).await?;
                        }
                    }
                    let delays = delay_profile::Entity::find()
                        .filter(delay_profile::Column::MediaType.eq(media_type))
                        .filter(delay_profile::Column::Position.eq(DelayProfile::DEFAULT_ORDER))
                        .count(&*txn)
                        .await?;
                    if delays == 0 {
                        delay_row(&DelayProfile::default_for(media_type)).insert(&*txn).await?;
                    }
                    if let Some(first) = default_profile_id(&txn, media_type).await? {
                        let versions = title_version::Entity::find()
                            .filter(title_version::Column::ProfileId.is_null())
                            .all(&*txn)
                            .await?;
                        for version in versions {
                            let title = mediarr_core::entity::title::Entity::find_by_id(version.title_id)
                                .one(&*txn)
                                .await?;
                            if title.is_some_and(|t| t.media_type == media_type) {
                                let mut active: title_version::ActiveModel = version.into();
                                active.profile_id = Set(Some(first));
                                active.update(&*txn).await?;
                            }
                        }
                    }
                    Ok::<_, Error>(())
                })
                .await?;
        }
        Ok(())
    }

    // ----- quality definitions --------------------------------------------------------------

    /// The definitions of the media type's qualities, in the catalog's order of weight.
    pub async fn definitions(&self, media_type: &str) -> Result<Vec<QualityDefinition>> {
        let kind = self.kind_of(media_type)?;
        let rows = quality_definition::Entity::find()
            .filter(quality_definition::Column::MediaType.eq(media_type))
            .order_by_asc(quality_definition::Column::Weight)
            .order_by_asc(quality_definition::Column::Id)
            .all(self.db.conn())
            .await?;
        Ok(rows.into_iter().filter_map(|r| definition_of(kind, r)).collect())
    }

    /// One quality definition, by its id.
    pub async fn definition(&self, id: i64) -> Result<QualityDefinition> {
        let row = quality_definition::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("quality definition {id}")))?;
        let kind = self.kind_of(&row.media_type)?;
        definition_of(kind, row).ok_or_else(|| Error::not_found(format!("quality definition {id}")))
    }

    /// Changes the title and sizes of one quality definition, by its id.
    pub async fn update_definition(
        &self,
        id: i64,
        change: QualityDefinitionInput,
    ) -> Result<QualityDefinition> {
        let current = self.definition(id).await?;
        if change.quality != current.quality {
            return Err(Error::invalid(format!(
                "definition {id} is of quality {}, not {}",
                current.quality, change.quality
            )));
        }
        self.update_definitions(&current.media_type, vec![change]).await?;
        self.definition(id).await
    }

    /// Changes the titles and sizes of qualities; those not given stay as they are.
    pub async fn update_definitions(
        &self,
        media_type: &str,
        changes: Vec<QualityDefinitionInput>,
    ) -> Result<Vec<QualityDefinition>> {
        self.events.allow_change()?;
        let kind = self.kind_of(media_type)?;
        let changes = &changes;
        self.db
            .write(|txn| async move {
                for change in changes {
                    let row = quality_definition::Entity::find()
                        .filter(quality_definition::Column::MediaType.eq(media_type))
                        .filter(quality_definition::Column::Quality.eq(change.quality))
                        .one(&*txn)
                        .await?
                        .ok_or_else(|| {
                            Error::not_found(format!("the definition of quality {}", change.quality))
                        })?;
                    let title = text::required("the title of a quality", &change.title, NAME_MAX)?;
                    let checked = QualityDefinition {
                        id: row.id,
                        media_type: media_type.to_string(),
                        quality: change.quality,
                        quality_name: String::new(),
                        title: title.clone(),
                        weight: row.weight,
                        min_size: change.min_size,
                        max_size: change.max_size,
                        preferred_size: change.preferred_size,
                    };
                    checked.validate(kind).map_err(Error::invalid)?;
                    let mut active: quality_definition::ActiveModel = row.into();
                    active.title = Set(title);
                    active.min_size = Set(change.min_size);
                    active.max_size = Set(change.max_size);
                    active.preferred_size = Set(change.preferred_size);
                    active.update(&*txn).await?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        let all = self.definitions(media_type).await?;
        self.events.publish("qualityDefinition", Action::Sync, None, &media_type);
        Ok(all)
    }

    /// Puts the titles and sizes of every quality of the media type back to upstream's.
    pub async fn reset_definitions(&self, media_type: &str) -> Result<Vec<QualityDefinition>> {
        self.events.allow_change()?;
        let kind = self.kind_of(media_type)?;
        self.db
            .write(|txn| async move {
                quality_definition::Entity::delete_many()
                    .filter(quality_definition::Column::MediaType.eq(media_type))
                    .exec(&*txn)
                    .await?;
                ensure_definitions(&txn, media_type, kind).await
            })
            .await?;
        self.events.publish("qualityDefinition", Action::Sync, None, &media_type);
        self.definitions(media_type).await
    }

    // ----- quality profiles -----------------------------------------------------------------

    pub async fn quality_profiles(&self, media_type: &str) -> Result<Vec<QualityProfile>> {
        self.kind_of(media_type)?;
        let rows = quality_profile::Entity::find()
            .filter(quality_profile::Column::MediaType.eq(media_type))
            .order_by_asc(quality_profile::Column::NameKey)
            .all(self.db.conn())
            .await?;
        let formats = self.custom_formats(media_type).await?;
        let scores = profile_format::Entity::find().all(self.db.conn()).await?;
        Ok(rows.into_iter().map(|row| profile_of(row, &formats, &scores)).collect())
    }

    /// Every quality profile of every media type.
    pub async fn all_quality_profiles(&self) -> Result<Vec<QualityProfile>> {
        let mut out = Vec::new();
        for media in self.media.iter() {
            out.extend(self.quality_profiles(&media.media_type).await?);
        }
        Ok(out)
    }

    pub async fn quality_profile(&self, id: i64) -> Result<QualityProfile> {
        let row = quality_profile::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("quality profile {id}")))?;
        let formats = self.custom_formats(&row.media_type).await?;
        let scores = profile_format::Entity::find()
            .filter(profile_format::Column::ProfileId.eq(id))
            .all(self.db.conn())
            .await?;
        Ok(profile_of(row, &formats, &scores))
    }

    /// A new profile of the media type as upstream offers it: every quality, none allowed.
    pub async fn quality_profile_schema(&self, media_type: &str) -> Result<QualityProfile> {
        let kind = self.kind_of(media_type)?;
        let mut profile = QualityProfile::default_for(kind, media_type, "", quality::unknown(kind), &[]);
        let formats = self.custom_formats(media_type).await?;
        profile.format_items =
            formats.iter().map(|f| FormatScore { format: f.id, name: f.name.clone(), score: 0 }).collect();
        Ok(profile)
    }

    pub async fn create_quality_profile(
        &self,
        media_type: &str,
        input: QualityProfileInput,
    ) -> Result<QualityProfile> {
        self.events.allow_change()?;
        let kind = self.kind_of(media_type)?;
        let profile = checked_profile(kind, media_type, 0, &input)?;
        let profile = &profile;
        let id = self
            .db
            .write(|txn| async move {
                check_formats(&txn, media_type, &profile.format_items).await?;
                insert_profile_row(&txn, profile).await
            })
            .await?;
        let created = self.quality_profile(id).await?;
        self.events.publish("qualityProfile", Action::Created, Some(id), &created);
        Ok(created)
    }

    pub async fn update_quality_profile(
        &self,
        id: i64,
        input: QualityProfileInput,
    ) -> Result<QualityProfile> {
        self.events.allow_change()?;
        let existing = self.quality_profile(id).await?;
        let kind = self.kind_of(&existing.media_type)?;
        let profile = checked_profile(kind, &existing.media_type, id, &input)?;
        let profile = &profile;
        self.db
            .write(|txn| async move {
                let row = quality_profile::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("quality profile {id}")))?;
                check_formats(&txn, &profile.media_type, &profile.format_items).await?;
                let mut active: quality_profile::ActiveModel = row.into();
                fill_profile(&mut active, profile);
                active.update(&*txn).await.map_err(name_taken(&profile.name, "quality profile"))?;
                store_scores(&txn, id, &profile.format_items).await
            })
            .await?;
        let updated = self.quality_profile(id).await?;
        self.events.publish("qualityProfile", Action::Updated, Some(id), &updated);
        Ok(updated)
    }

    /// Deletes a profile that nothing uses or would add titles with.
    pub async fn delete_quality_profile(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        self.db
            .write(|txn| async move {
                let row = quality_profile::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("quality profile {id}")))?;
                let used = users_of_quality_profile(&*txn, id).await?;
                if !used.is_empty() {
                    return Err(Error::conflict(format!(
                        "the quality profile {} is used by {} and cannot be deleted",
                        row.name,
                        used.join(", ")
                    )));
                }
                let left = quality_profile::Entity::find()
                    .filter(quality_profile::Column::MediaType.eq(row.media_type.clone()))
                    .count(&*txn)
                    .await?;
                if left <= 1 {
                    return Err(Error::conflict(
                        "the last quality profile of a media type cannot be deleted",
                    ));
                }
                quality_profile::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.events.publish("qualityProfile", Action::Deleted, Some(id), &serde_json::Value::Null);
        Ok(())
    }

    // ----- custom formats -------------------------------------------------------------------

    pub async fn custom_formats(&self, media_type: &str) -> Result<Vec<CustomFormat>> {
        self.kind_of(media_type)?;
        let rows = custom_format::Entity::find()
            .filter(custom_format::Column::MediaType.eq(media_type))
            .order_by_asc(custom_format::Column::NameKey)
            .all(self.db.conn())
            .await?;
        rows.into_iter().map(format_of).collect()
    }

    pub async fn custom_format(&self, id: i64) -> Result<CustomFormat> {
        let row = custom_format::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("custom format {id}")))?;
        format_of(row)
    }

    pub async fn create_custom_format(
        &self,
        media_type: &str,
        input: CustomFormatInput,
    ) -> Result<CustomFormat> {
        let created = self.create_custom_formats(media_type, vec![input]).await?;
        created.into_iter().next().ok_or_else(|| Error::Internal("no custom format was created".into()))
    }

    /// Creates several custom formats at once: all of them or none.
    pub async fn create_custom_formats(
        &self,
        media_type: &str,
        inputs: Vec<CustomFormatInput>,
    ) -> Result<Vec<CustomFormat>> {
        self.events.allow_change()?;
        let kind = self.kind_of(media_type)?;
        let checked: Vec<(String, CustomFormatInput)> = inputs
            .into_iter()
            .map(|input| {
                let name = check_format(kind, &input)?;
                Ok((name, input))
            })
            .collect::<Result<_>>()?;
        let checked = &checked;
        let ids = self
            .db
            .write(|txn| async move {
                let mut ids = Vec::new();
                for (name, input) in checked {
                    let row = custom_format::ActiveModel {
                        media_type: Set(media_type.to_string()),
                        name: Set(name.clone()),
                        name_key: Set(text::id_key(name)),
                        include_when_renaming: Set(input.include_custom_format_when_renaming),
                        specifications: Set(specs_json(&input.specifications)?),
                        ..Default::default()
                    }
                    .insert(&*txn)
                    .await
                    .map_err(name_taken(name, "custom format"))?;
                    ids.push(row.id);
                }
                Ok::<_, Error>(ids)
            })
            .await?;
        let mut out = Vec::new();
        for id in ids {
            let format = self.custom_format(id).await?;
            self.events.publish("customFormat", Action::Created, Some(id), &format);
            out.push(format);
        }
        Ok(out)
    }

    pub async fn update_custom_format(&self, id: i64, input: CustomFormatInput) -> Result<CustomFormat> {
        self.events.allow_change()?;
        let existing = self.custom_format(id).await?;
        let kind = self.kind_of(&existing.media_type)?;
        let name = check_format(kind, &input)?;
        let (name, input) = (&name, &input);
        self.db
            .write(|txn| async move {
                let row = custom_format::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("custom format {id}")))?;
                let mut active: custom_format::ActiveModel = row.into();
                active.name = Set(name.clone());
                active.name_key = Set(text::id_key(name));
                active.include_when_renaming = Set(input.include_custom_format_when_renaming);
                active.specifications = Set(specs_json(&input.specifications)?);
                active.update(&*txn).await.map_err(name_taken(name, "custom format"))?;
                Ok::<_, Error>(())
            })
            .await?;
        let updated = self.custom_format(id).await?;
        self.events.publish("customFormat", Action::Updated, Some(id), &updated);
        Ok(updated)
    }

    /// Changes several custom formats at once (upstream's bulk editor): whether they are part
    /// of names. All of them or none.
    pub async fn bulk_update_custom_formats(
        &self,
        ids: &[i64],
        include_when_renaming: Option<bool>,
    ) -> Result<Vec<CustomFormat>> {
        self.events.allow_change()?;
        self.db
            .write(|txn| async move {
                for id in ids {
                    let row = custom_format::Entity::find_by_id(*id)
                        .one(&*txn)
                        .await?
                        .ok_or_else(|| Error::not_found(format!("custom format {id}")))?;
                    if let Some(include) = include_when_renaming {
                        let mut active: custom_format::ActiveModel = row.into();
                        active.include_when_renaming = Set(include);
                        active.update(&*txn).await?;
                    }
                }
                Ok::<_, Error>(())
            })
            .await?;
        let mut updated = Vec::new();
        for id in ids {
            let format = self.custom_format(*id).await?;
            self.events.publish("customFormat", Action::Updated, Some(*id), &format);
            updated.push(format);
        }
        Ok(updated)
    }

    /// Deletes custom formats; their scores in profiles go with them.
    pub async fn delete_custom_formats(&self, ids: &[i64]) -> Result<()> {
        self.events.allow_change()?;
        self.db
            .write(|txn| async move {
                for id in ids {
                    let deleted = custom_format::Entity::delete_by_id(*id).exec(&*txn).await?;
                    if deleted.rows_affected == 0 {
                        return Err(Error::not_found(format!("custom format {id}")));
                    }
                }
                Ok::<_, Error>(())
            })
            .await?;
        for id in ids {
            self.events.publish("customFormat", Action::Deleted, Some(*id), &serde_json::Value::Null);
        }
        self.events.publish("qualityProfile", Action::Sync, None, &serde_json::Value::Null);
        Ok(())
    }

    // ----- release profiles -----------------------------------------------------------------

    pub async fn release_profiles(&self, media_type: &str) -> Result<Vec<ReleaseProfile>> {
        self.kind_of(media_type)?;
        let rows = release_profile::Entity::find()
            .filter(release_profile::Column::MediaType.eq(media_type))
            .order_by_asc(release_profile::Column::Id)
            .all(self.db.conn())
            .await?;
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let tags = self.tags.of_many(RELEASE_PROFILE_TAGS, &ids).await?;
        rows.into_iter().map(|r| release_of(r, &tags)).collect()
    }

    pub async fn release_profile(&self, id: i64) -> Result<ReleaseProfile> {
        let row = release_profile::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("release profile {id}")))?;
        let tags = self.tags.of_many(RELEASE_PROFILE_TAGS, &[id]).await?;
        release_of(row, &tags)
    }

    pub async fn create_release_profile(
        &self,
        media_type: &str,
        input: ReleaseProfileInput,
    ) -> Result<ReleaseProfile> {
        self.events.allow_change()?;
        self.kind_of(media_type)?;
        let input = checked_release(input)?;
        let input = &input;
        let id = self
            .db
            .write(|txn| async move {
                check_indexer(&txn, input.indexer_id).await?;
                let row = release_profile::ActiveModel {
                    media_type: Set(media_type.to_string()),
                    ..Default::default()
                };
                let row = fill_release(row, input)?.insert(&*txn).await?;
                replace_links(&txn, RELEASE_PROFILE_TAGS, row.id, &input.tags).await?;
                Ok::<_, Error>(row.id)
            })
            .await?;
        let created = self.release_profile(id).await?;
        self.events.publish("releaseProfile", Action::Created, Some(id), &created);
        Ok(created)
    }

    pub async fn update_release_profile(
        &self,
        id: i64,
        input: ReleaseProfileInput,
    ) -> Result<ReleaseProfile> {
        self.events.allow_change()?;
        let input = checked_release(input)?;
        let input = &input;
        self.db
            .write(|txn| async move {
                let row = release_profile::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("release profile {id}")))?;
                check_indexer(&txn, input.indexer_id).await?;
                fill_release(row.into(), input)?.update(&*txn).await?;
                replace_links(&txn, RELEASE_PROFILE_TAGS, id, &input.tags).await?;
                Ok::<_, Error>(())
            })
            .await?;
        let updated = self.release_profile(id).await?;
        self.events.publish("releaseProfile", Action::Updated, Some(id), &updated);
        Ok(updated)
    }

    pub async fn delete_release_profile(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        self.db
            .write(|txn| async move {
                let deleted = release_profile::Entity::delete_by_id(id).exec(&*txn).await?;
                if deleted.rows_affected == 0 {
                    return Err(Error::not_found(format!("release profile {id}")));
                }
                replace_links(&txn, RELEASE_PROFILE_TAGS, id, &[]).await
            })
            .await?;
        self.events.publish("releaseProfile", Action::Deleted, Some(id), &serde_json::Value::Null);
        Ok(())
    }

    // ----- delay profiles -------------------------------------------------------------------

    /// The delay profiles of the media type in their order, the default last.
    pub async fn delay_profiles(&self, media_type: &str) -> Result<Vec<DelayProfile>> {
        self.kind_of(media_type)?;
        let rows = delay_profile::Entity::find()
            .filter(delay_profile::Column::MediaType.eq(media_type))
            .order_by_asc(delay_profile::Column::Position)
            .order_by_asc(delay_profile::Column::Id)
            .all(self.db.conn())
            .await?;
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let tags = self.tags.of_many(DELAY_PROFILE_TAGS, &ids).await?;
        Ok(rows.into_iter().map(|r| delay_of(r, &tags)).collect())
    }

    pub async fn delay_profile(&self, id: i64) -> Result<DelayProfile> {
        let row = delay_profile::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("delay profile {id}")))?;
        let tags = self.tags.of_many(DELAY_PROFILE_TAGS, &[id]).await?;
        Ok(delay_of(row, &tags))
    }

    /// Adds a delay profile before the default one.
    pub async fn create_delay_profile(
        &self,
        media_type: &str,
        input: DelayProfileInput,
    ) -> Result<DelayProfile> {
        self.events.allow_change()?;
        self.kind_of(media_type)?;
        let input = &input;
        let id = self
            .db
            .write(|txn| async move {
                let last = delay_profile::Entity::find()
                    .filter(delay_profile::Column::MediaType.eq(media_type))
                    .filter(delay_profile::Column::Position.lt(DelayProfile::DEFAULT_ORDER))
                    .order_by_desc(delay_profile::Column::Position)
                    .one(&*txn)
                    .await?
                    .map_or(0, |r| r.position);
                let profile = delay_from(media_type, 0, last + 1, input);
                profile.validate().map_err(Error::invalid)?;
                let row = delay_row(&profile).insert(&*txn).await?;
                replace_links(&txn, DELAY_PROFILE_TAGS, row.id, &input.tags).await?;
                Ok::<_, Error>(row.id)
            })
            .await?;
        let created = self.delay_profile(id).await?;
        self.events.publish("delayProfile", Action::Created, Some(id), &created);
        Ok(created)
    }

    pub async fn update_delay_profile(&self, id: i64, input: DelayProfileInput) -> Result<DelayProfile> {
        self.events.allow_change()?;
        let input = &input;
        self.db
            .write(|txn| async move {
                let row = delay_profile::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("delay profile {id}")))?;
                let profile = delay_from(&row.media_type, id, row.position, input);
                if profile.is_default() && !input.tags.is_empty() {
                    return Err(Error::invalid(
                        "the default delay profile applies to every title and has no tags",
                    ));
                }
                profile.validate().map_err(Error::invalid)?;
                let mut active = delay_row(&profile);
                active.id = Set(id);
                active.update(&*txn).await?;
                replace_links(&txn, DELAY_PROFILE_TAGS, id, &input.tags).await?;
                Ok::<_, Error>(())
            })
            .await?;
        let updated = self.delay_profile(id).await?;
        self.events.publish("delayProfile", Action::Updated, Some(id), &updated);
        Ok(updated)
    }

    pub async fn delete_delay_profile(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        self.db
            .write(|txn| async move {
                let row = delay_profile::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("delay profile {id}")))?;
                if row.position == DelayProfile::DEFAULT_ORDER {
                    return Err(Error::conflict("the default delay profile cannot be deleted"));
                }
                delay_profile::Entity::delete_by_id(id).exec(&*txn).await?;
                replace_links(&txn, DELAY_PROFILE_TAGS, id, &[]).await?;
                renumber_delays(&txn, &row.media_type, None).await
            })
            .await?;
        self.events.publish("delayProfile", Action::Deleted, Some(id), &serde_json::Value::Null);
        Ok(())
    }

    /// Moves a delay profile to just after `after` (to the front when none). The default
    /// profile stays last.
    pub async fn reorder_delay_profile(&self, id: i64, after: Option<i64>) -> Result<Vec<DelayProfile>> {
        self.events.allow_change()?;
        let media_type = self
            .db
            .write(|txn| async move {
                let row = delay_profile::Entity::find_by_id(id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("delay profile {id}")))?;
                if row.position == DelayProfile::DEFAULT_ORDER {
                    return Err(Error::conflict("the default delay profile is always last"));
                }
                renumber_delays(&txn, &row.media_type, Some((id, after))).await?;
                Ok::<_, Error>(row.media_type)
            })
            .await?;
        self.events.publish("delayProfile", Action::Sync, None, &serde_json::Value::Null);
        self.delay_profiles(&media_type).await
    }

    // ----- naming ---------------------------------------------------------------------------

    /// The naming formats of the media type: what was saved, else upstream's defaults.
    pub async fn naming(&self, media_type: &str) -> Result<crate::naming::NamingConfig> {
        let kind = self.kind_of(media_type)?;
        Ok(self
            .stored_naming(media_type)
            .await?
            .and_then(|v| serde_json::from_value::<crate::naming::NamingConfig>(v).ok())
            .map(|c| c.completed(kind))
            .unwrap_or_else(|| crate::naming::NamingConfig::default_for(kind)))
    }

    /// The naming formats of the media type as [`Self::set_naming`] saves them, or why it does not
    /// take them.
    pub fn check_naming(
        &self,
        media_type: &str,
        config: crate::naming::NamingConfig,
    ) -> Result<crate::naming::NamingConfig> {
        let kind = self.kind_of(media_type)?;
        let config = config.completed(kind);
        config.validate(kind).map_err(Error::invalid)?;
        check_samples(kind, &config)?;
        Ok(config)
    }

    /// Checks and saves the naming formats of the media type.
    pub async fn set_naming(
        &self,
        media_type: &str,
        config: crate::naming::NamingConfig,
    ) -> Result<crate::naming::NamingConfig> {
        let config = self.check_naming(media_type, config)?;
        self.store_naming(media_type, to_json(&config)?).await?;
        Ok(config)
    }

    /// The stored naming document of the media type, if one was saved.
    pub async fn stored_naming(&self, media_type: &str) -> Result<Option<serde_json::Value>> {
        self.kind_of(media_type)?;
        Ok(naming_config::Entity::find_by_id(media_type.to_string())
            .one(self.db.conn())
            .await?
            .map(|r| r.config))
    }

    /// Saves the naming document of the media type.
    pub async fn store_naming(&self, media_type: &str, config: serde_json::Value) -> Result<()> {
        self.events.allow_change()?;
        self.kind_of(media_type)?;
        text::json("a naming configuration", &config)?;
        let config = &config;
        self.db
            .write(|txn| async move {
                let existing = naming_config::Entity::find_by_id(media_type.to_string()).one(&*txn).await?;
                match existing {
                    Some(row) => {
                        let mut active: naming_config::ActiveModel = row.into();
                        active.config = Set(config.clone());
                        active.updated_at = Set(mediarr_db::now());
                        active.update(&*txn).await?;
                    }
                    None => {
                        naming_config::ActiveModel {
                            media_type: Set(media_type.to_string()),
                            config: Set(config.clone()),
                            updated_at: Set(mediarr_db::now()),
                        }
                        .insert(&*txn)
                        .await?;
                    }
                }
                Ok::<_, Error>(())
            })
            .await?;
        self.events.publish("naming", Action::Updated, None, &media_type);
        Ok(())
    }
}

// ----- helpers ------------------------------------------------------------------------------

/// Upstream's `FileNameSampleService` check: the sample names the formats make must parse
/// back to the episodes they were made for, or the files could not be recognised later.
fn check_samples(kind: ReleaseKind, config: &crate::naming::NamingConfig) -> Result<()> {
    for check in crate::naming::sample_checks(kind, config) {
        let parsed = crate::parser::parse(kind, &check.file_name);
        let Some(episode) = parsed.episode.as_ref() else {
            if kind == ReleaseKind::Episode {
                return Err(Error::invalid(format!(
                    "the {} makes names that cannot be read back, for example {}",
                    check.format, check.file_name
                )));
            }
            continue;
        };
        // Only what is read from the name can be compared: for a daily series the air date, for
        // anime the absolute number, and season and episode where there is neither.
        let same = match check.format {
            "dailyEpisodeFormat" if episode.air_date.is_some() => episode.air_date == check.air_date,
            "animeEpisodeFormat" if !episode.absolute_episode_numbers.is_empty() => {
                episode.absolute_episode_numbers.first().copied() == check.absolute_episode_number
            }
            _ => {
                check.season_number.is_none_or(|s| s == episode.season_number)
                    && check.episode_numbers == episode.episode_numbers
            }
        };
        if !same {
            return Err(Error::invalid(format!(
                "the {} makes names that are read back as other episodes, for example {}",
                check.format, check.file_name
            )));
        }
    }
    Ok(())
}

/// Turns a unique violation into a conflict naming the taken name.
fn name_taken(name: &str, what: &'static str) -> impl FnOnce(mediarr_db::sea_orm::DbErr) -> Error {
    let name = name.to_string();
    move |e| match e.sql_err() {
        Some(mediarr_db::sea_orm::SqlErr::UniqueConstraintViolation(_)) => {
            Error::conflict(format!("there is already a {what} named {name}"))
        }
        _ => Error::from(e),
    }
}

async fn ensure_definitions(txn: &DatabaseTransaction, media_type: &str, kind: ReleaseKind) -> Result<()> {
    let existing: Vec<i32> = quality_definition::Entity::find()
        .filter(quality_definition::Column::MediaType.eq(media_type))
        .all(txn)
        .await?
        .into_iter()
        .map(|r| r.quality)
        .collect();
    for def in quality::default_definitions(kind) {
        if existing.contains(&def.quality.id) {
            continue;
        }
        quality_definition::ActiveModel {
            media_type: Set(media_type.to_string()),
            quality: Set(def.quality.id),
            title: Set(def.quality.name.to_string()),
            weight: Set(def.weight),
            min_size: Set(Some(def.min_size)),
            max_size: Set(def.max_size),
            preferred_size: Set(def.preferred_size),
            ..Default::default()
        }
        .insert(txn)
        .await?;
    }
    Ok(())
}

fn definition_of(kind: ReleaseKind, row: quality_definition::Model) -> Option<QualityDefinition> {
    let quality = quality::find(kind, row.quality)?;
    Some(QualityDefinition {
        id: row.id,
        media_type: row.media_type,
        quality: row.quality,
        quality_name: quality.name.to_string(),
        title: row.title,
        weight: row.weight,
        min_size: row.min_size,
        max_size: row.max_size,
        preferred_size: row.preferred_size,
    })
}

/// The first quality profile of the media type, the one new versions get.
pub(crate) async fn default_profile_id(txn: &DatabaseTransaction, media_type: &str) -> Result<Option<i64>> {
    Ok(quality_profile::Entity::find()
        .filter(quality_profile::Column::MediaType.eq(media_type))
        .order_by_asc(quality_profile::Column::Id)
        .one(txn)
        .await?
        .map(|r| r.id))
}

fn checked_profile(
    kind: ReleaseKind,
    media_type: &str,
    id: i64,
    input: &QualityProfileInput,
) -> Result<QualityProfile> {
    let name = text::required("the name of a quality profile", &input.name, NAME_MAX)?;
    let mut items = input.items.clone();
    for item in &mut items {
        if let Some(name) = &item.name {
            item.name = Some(text::required("the name of a group", name, NAME_MAX)?);
        }
    }
    let profile = QualityProfile {
        id,
        media_type: media_type.to_string(),
        name,
        upgrade_allowed: input.upgrade_allowed,
        cutoff: input.cutoff,
        items,
        min_format_score: input.min_format_score,
        cutoff_format_score: input.cutoff_format_score,
        min_upgrade_format_score: input.min_upgrade_format_score,
        format_items: input
            .format_items
            .iter()
            .map(|f| FormatScore { format: f.format, name: String::new(), score: f.score })
            .collect(),
        language: input.language,
    };
    profile.validate(kind).map_err(Error::invalid)?;
    let mut seen = std::collections::HashSet::new();
    if let Some(dup) = profile.format_items.iter().find(|f| !seen.insert(f.format)) {
        return Err(Error::invalid(format!("custom format {} is scored twice", dup.format)));
    }
    Ok(profile)
}

/// Every scored format must be one of the media type's.
async fn check_formats(txn: &DatabaseTransaction, media_type: &str, scores: &[FormatScore]) -> Result<()> {
    if scores.is_empty() {
        return Ok(());
    }
    let known: Vec<i64> = custom_format::Entity::find()
        .filter(custom_format::Column::MediaType.eq(media_type))
        .all(txn)
        .await?
        .into_iter()
        .map(|r| r.id)
        .collect();
    if let Some(missing) = scores.iter().find(|s| !known.contains(&s.format)) {
        return Err(Error::invalid(format!(
            "custom format {} is not one of this media type's",
            missing.format
        )));
    }
    Ok(())
}

fn fill_profile(active: &mut quality_profile::ActiveModel, profile: &QualityProfile) {
    active.media_type = Set(profile.media_type.clone());
    active.name = Set(profile.name.clone());
    active.name_key = Set(text::id_key(&profile.name));
    active.upgrade_allowed = Set(profile.upgrade_allowed);
    active.cutoff = Set(profile.cutoff);
    active.items = Set(serde_json::to_value(&profile.items).unwrap_or_default());
    active.min_format_score = Set(profile.min_format_score);
    active.cutoff_format_score = Set(profile.cutoff_format_score);
    active.min_upgrade_format_score = Set(profile.min_upgrade_format_score);
    active.language = Set(profile.language.map(|l| l.id));
}

async fn insert_profile_row(txn: &DatabaseTransaction, profile: &QualityProfile) -> Result<i64> {
    let mut active: quality_profile::ActiveModel = Default::default();
    fill_profile(&mut active, profile);
    let row = active.insert(txn).await.map_err(name_taken(&profile.name, "quality profile"))?;
    store_scores(txn, row.id, &profile.format_items).await?;
    Ok(row.id)
}

/// Stores the non-zero scores of a profile; a format without a row scores 0.
async fn store_scores(txn: &DatabaseTransaction, profile_id: i64, scores: &[FormatScore]) -> Result<()> {
    profile_format::Entity::delete_many()
        .filter(profile_format::Column::ProfileId.eq(profile_id))
        .exec(txn)
        .await?;
    let rows: Vec<profile_format::ActiveModel> = scores
        .iter()
        .filter(|s| s.score != 0)
        .map(|s| profile_format::ActiveModel {
            profile_id: Set(profile_id),
            format_id: Set(s.format),
            score: Set(s.score),
        })
        .collect();
    if !rows.is_empty() {
        profile_format::Entity::insert_many(rows).exec_without_returning(txn).await?;
    }
    Ok(())
}

fn profile_of(
    row: quality_profile::Model,
    formats: &[CustomFormat],
    scores: &[profile_format::Model],
) -> QualityProfile {
    let by_format: HashMap<i64, i32> =
        scores.iter().filter(|s| s.profile_id == row.id).map(|s| (s.format_id, s.score)).collect();
    QualityProfile {
        id: row.id,
        media_type: row.media_type,
        name: row.name,
        upgrade_allowed: row.upgrade_allowed,
        cutoff: row.cutoff,
        items: serde_json::from_value(row.items).unwrap_or_default(),
        min_format_score: row.min_format_score,
        cutoff_format_score: row.cutoff_format_score,
        min_upgrade_format_score: row.min_upgrade_format_score,
        format_items: formats
            .iter()
            .map(|f| FormatScore {
                format: f.id,
                name: f.name.clone(),
                score: by_format.get(&f.id).copied().unwrap_or(0),
            })
            .collect(),
        language: row.language.and_then(Language::find),
    }
}

fn check_format(kind: ReleaseKind, input: &CustomFormatInput) -> Result<String> {
    let name = text::required("the name of a custom format", &input.name, NAME_MAX)?;
    let draft = CustomFormat {
        id: 0,
        media_type: String::new(),
        name: name.clone(),
        include_custom_format_when_renaming: input.include_custom_format_when_renaming,
        specifications: input.specifications.clone(),
    };
    crate::custom_formats::validate(&draft, kind).map_err(Error::invalid)?;
    Ok(name)
}

fn specs_json(specs: &[Specification]) -> Result<serde_json::Value> {
    to_json(&specs)
}

fn format_of(row: custom_format::Model) -> Result<CustomFormat> {
    let specifications = serde_json::from_value(row.specifications)
        .map_err(|e| Error::Internal(format!("the stored custom format {} cannot be read: {e}", row.name)))?;
    Ok(CustomFormat {
        id: row.id,
        media_type: row.media_type,
        name: row.name,
        include_custom_format_when_renaming: row.include_when_renaming,
        specifications,
    })
}

fn terms(what: &str, list: &[String]) -> Result<Vec<String>> {
    if list.len() > TERMS_MAX {
        return Err(Error::invalid(format!("{what} can hold at most {TERMS_MAX} terms")));
    }
    let mut out: Vec<String> = Vec::new();
    for term in list {
        let term = text::required(what, term, 1000)?;
        if term.contains(',') && !(term.starts_with('/') && term.len() > 1) {
            return Err(Error::invalid(format!("the term {term:?} cannot contain a comma")));
        }
        crate::decision::terms::check_term(&term).map_err(Error::invalid)?;
        if !out.contains(&term) {
            out.push(term);
        }
    }
    Ok(out)
}

/// Whether a release profile can be saved, all but its indexer: an error says why not.
pub fn check_release_profile(input: &ReleaseProfileInput) -> Result<()> {
    checked_release(input.clone()).map(drop)
}

fn checked_release(input: ReleaseProfileInput) -> Result<ReleaseProfileInput> {
    let name =
        text::optional("the name of a release profile", Some(&input.name), NAME_MAX)?.unwrap_or_default();
    let required = terms("the required terms", &input.required)?;
    let ignored = terms("the ignored terms", &input.ignored)?;
    let preferred_terms: Vec<String> = input.preferred.iter().map(|p| p.term.clone()).collect();
    let checked_preferred = terms("the preferred terms", &preferred_terms)?;
    if checked_preferred.len() != input.preferred.len() {
        return Err(Error::invalid("a preferred term is listed twice"));
    }
    if required.is_empty() && ignored.is_empty() && input.preferred.is_empty() {
        return Err(Error::invalid(
            "a release profile needs at least one required, ignored or preferred term",
        ));
    }
    let preferred = input
        .preferred
        .iter()
        .zip(checked_preferred)
        .map(|(p, term)| PreferredTerm { term, score: p.score })
        .collect();
    Ok(ReleaseProfileInput { name, required, ignored, preferred, ..input })
}

async fn check_indexer(txn: &DatabaseTransaction, id: Option<i64>) -> Result<()> {
    if let Some(id) = id {
        mediarr_indexers::store::indexer::Entity::find_by_id(id)
            .one(txn)
            .await?
            .ok_or_else(|| Error::invalid(format!("indexer {id} does not exist")))?;
    }
    Ok(())
}

fn to_json<T: Serialize>(value: &T) -> Result<serde_json::Value> {
    serde_json::to_value(value).map_err(|e| Error::Internal(e.to_string()))
}

fn fill_release(
    mut row: release_profile::ActiveModel,
    input: &ReleaseProfileInput,
) -> Result<release_profile::ActiveModel> {
    row.name = Set(input.name.clone());
    row.enabled = Set(input.enabled);
    row.required = Set(to_json(&input.required)?);
    row.ignored = Set(to_json(&input.ignored)?);
    row.preferred = Set(to_json(&input.preferred)?);
    row.include_preferred_when_renaming = Set(input.include_preferred_when_renaming);
    row.indexer_id = Set(input.indexer_id);
    Ok(row)
}

fn read_json<T: serde::de::DeserializeOwned>(value: serde_json::Value) -> Result<T> {
    serde_json::from_value(value).map_err(|e| Error::Internal(e.to_string()))
}

fn release_of(row: release_profile::Model, tags: &HashMap<i64, Vec<i64>>) -> Result<ReleaseProfile> {
    Ok(ReleaseProfile {
        id: row.id,
        media_type: row.media_type,
        name: row.name,
        enabled: row.enabled,
        required: read_json(row.required)?,
        ignored: read_json(row.ignored)?,
        preferred: read_json(row.preferred)?,
        include_preferred_when_renaming: row.include_preferred_when_renaming,
        indexer_id: row.indexer_id,
        tags: tags.get(&row.id).cloned().unwrap_or_default(),
    })
}

fn delay_from(media_type: &str, id: i64, order: i32, input: &DelayProfileInput) -> DelayProfile {
    DelayProfile {
        id,
        media_type: media_type.to_string(),
        enable_usenet: input.enable_usenet,
        enable_torrent: input.enable_torrent,
        preferred_protocol: input.preferred_protocol,
        usenet_delay: input.usenet_delay,
        torrent_delay: input.torrent_delay,
        order,
        bypass_if_highest_quality: input.bypass_if_highest_quality,
        bypass_if_above_custom_format_score: input.bypass_if_above_custom_format_score,
        minimum_custom_format_score: input.minimum_custom_format_score,
        tags: input.tags.clone(),
    }
}

fn delay_row(profile: &DelayProfile) -> delay_profile::ActiveModel {
    delay_profile::ActiveModel {
        media_type: Set(profile.media_type.clone()),
        enable_usenet: Set(profile.enable_usenet),
        enable_torrent: Set(profile.enable_torrent),
        preferred_protocol: Set(profile.preferred_protocol.as_str().to_string()),
        usenet_delay: Set(profile.usenet_delay),
        torrent_delay: Set(profile.torrent_delay),
        position: Set(profile.order),
        bypass_if_highest_quality: Set(profile.bypass_if_highest_quality),
        bypass_if_above_custom_format_score: Set(profile.bypass_if_above_custom_format_score),
        minimum_custom_format_score: Set(profile.minimum_custom_format_score),
        ..Default::default()
    }
}

fn delay_of(row: delay_profile::Model, tags: &HashMap<i64, Vec<i64>>) -> DelayProfile {
    DelayProfile {
        id: row.id,
        media_type: row.media_type,
        enable_usenet: row.enable_usenet,
        enable_torrent: row.enable_torrent,
        preferred_protocol: Protocol::parse(&row.preferred_protocol).unwrap_or(Protocol::Usenet),
        usenet_delay: row.usenet_delay,
        torrent_delay: row.torrent_delay,
        order: row.position,
        bypass_if_highest_quality: row.bypass_if_highest_quality,
        bypass_if_above_custom_format_score: row.bypass_if_above_custom_format_score,
        minimum_custom_format_score: row.minimum_custom_format_score,
        tags: tags.get(&row.id).cloned().unwrap_or_default(),
    }
}

/// Numbers the media type's delay profiles 1, 2, 3 ... in their order, moving one of them to
/// just after another (to the front when that is none) on the way.
async fn renumber_delays(
    txn: &DatabaseTransaction,
    media_type: &str,
    moving: Option<(i64, Option<i64>)>,
) -> Result<()> {
    let mut rows = delay_profile::Entity::find()
        .filter(delay_profile::Column::MediaType.eq(media_type))
        .filter(delay_profile::Column::Position.lt(DelayProfile::DEFAULT_ORDER))
        .order_by_asc(delay_profile::Column::Position)
        .order_by_asc(delay_profile::Column::Id)
        .all(txn)
        .await?;
    if let Some((id, after)) = moving {
        let from = rows
            .iter()
            .position(|r| r.id == id)
            .ok_or_else(|| Error::not_found(format!("delay profile {id}")))?;
        let row = rows.remove(from);
        let to = match after {
            None => 0,
            Some(after) => rows.iter().position(|r| r.id == after).map(|i| i + 1).ok_or_else(|| {
                Error::invalid(format!("delay profile {after} is not one this profile can follow"))
            })?,
        };
        rows.insert(to, row);
    }
    for (i, row) in rows.into_iter().enumerate() {
        let position = i as i32 + 1;
        if row.position != position {
            let mut active: delay_profile::ActiveModel = row.into();
            active.position = Set(position);
            active.update(txn).await?;
        }
    }
    Ok(())
}

/// What decides the profiles of versions: a profile of the version's media type.
#[derive(Debug, Clone)]
pub struct VersionProfileRules {
    pub media: Arc<Vec<ReleaseMediaType>>,
}

impl Releases {
    pub fn version_profile_rules(&self) -> VersionProfileRules {
        VersionProfileRules { media: self.media.clone() }
    }
}

#[async_trait::async_trait]
impl mediarr_core::media::library::VersionProfiles for VersionProfileRules {
    async fn check(&self, txn: &DatabaseTransaction, media_type: &str, profile_id: i64) -> Result<()> {
        let row = quality_profile::Entity::find_by_id(profile_id)
            .one(txn)
            .await?
            .ok_or_else(|| Error::invalid(format!("quality profile {profile_id} does not exist")))?;
        if row.media_type != media_type {
            return Err(Error::invalid(format!(
                "the quality profile {} is not one of this media type's",
                row.name
            )));
        }
        Ok(())
    }

    async fn default_profile(&self, txn: &DatabaseTransaction, media_type: &str) -> Result<Option<i64>> {
        if !self.media.iter().any(|m| m.media_type == media_type) {
            return Ok(None);
        }
        default_profile_id(txn, media_type).await
    }
}
