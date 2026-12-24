//! Rules that tag titles by themselves (upstream's auto tagging): a rule names tags and the
//! conditions under which a title gets them; with `removeTagsAutomatically` a title that stops
//! meeting them loses them again.
//!
//! The conditions read what every media type keeps of a title in the same fields of its
//! data (`genres`, `keywords`, `originalLanguage`, `runtime`, `status`, `studio`), its year,
//! its tags and its versions (monitored, quality profile, root folder).

use std::collections::BTreeSet;

use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use crate::entity::{auto_tag, tag};
use crate::error::{Error, Result, unique_as_conflict};
use crate::events::{Action, EventBus};
use crate::media::library::{Library, Title};

pub const AUTO_TAG_RESOURCE: &str = "autoTag";

/// What a condition looks at.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
pub enum AutoTagCondition {
    GenreSpecification,
    KeywordSpecification,
    /// The metadata profile of an artist (upstream Lidarr's).
    MetadataProfileSpecification,
    MonitoredSpecification,
    OriginalLanguageSpecification,
    QualityProfileSpecification,
    RootFolderSpecification,
    RuntimeSpecification,
    SeriesTypeSpecification,
    StatusSpecification,
    StudioSpecification,
    TagSpecification,
    YearSpecification,
}

impl AutoTagCondition {
    pub const ALL: [AutoTagCondition; 13] = [
        AutoTagCondition::GenreSpecification,
        AutoTagCondition::KeywordSpecification,
        AutoTagCondition::MetadataProfileSpecification,
        AutoTagCondition::MonitoredSpecification,
        AutoTagCondition::OriginalLanguageSpecification,
        AutoTagCondition::QualityProfileSpecification,
        AutoTagCondition::RootFolderSpecification,
        AutoTagCondition::RuntimeSpecification,
        AutoTagCondition::SeriesTypeSpecification,
        AutoTagCondition::StatusSpecification,
        AutoTagCondition::StudioSpecification,
        AutoTagCondition::TagSpecification,
        AutoTagCondition::YearSpecification,
    ];

    pub fn label(self) -> &'static str {
        match self {
            AutoTagCondition::GenreSpecification => "Genre",
            AutoTagCondition::KeywordSpecification => "Keyword",
            AutoTagCondition::MetadataProfileSpecification => "Metadata Profile",
            AutoTagCondition::MonitoredSpecification => "Monitored",
            AutoTagCondition::OriginalLanguageSpecification => "Original Language",
            AutoTagCondition::QualityProfileSpecification => "Quality Profile",
            AutoTagCondition::RootFolderSpecification => "Root Folder",
            AutoTagCondition::RuntimeSpecification => "Runtime",
            AutoTagCondition::SeriesTypeSpecification => "Series Type",
            AutoTagCondition::StatusSpecification => "Status",
            AutoTagCondition::StudioSpecification => "Studio",
            AutoTagCondition::TagSpecification => "Tag",
            AutoTagCondition::YearSpecification => "Year",
        }
    }

    /// What the value of a condition of this kind is: `texts` (a list of words), `ids` (a list
    /// of ids), `paths`, `range` (`{min, max}`) or `none`.
    pub fn value_kind(self) -> &'static str {
        match self {
            AutoTagCondition::GenreSpecification
            | AutoTagCondition::KeywordSpecification
            | AutoTagCondition::OriginalLanguageSpecification
            | AutoTagCondition::SeriesTypeSpecification
            | AutoTagCondition::StatusSpecification
            | AutoTagCondition::StudioSpecification => "texts",
            AutoTagCondition::QualityProfileSpecification
            | AutoTagCondition::MetadataProfileSpecification
            | AutoTagCondition::TagSpecification => "ids",
            AutoTagCondition::RootFolderSpecification => "paths",
            AutoTagCondition::RuntimeSpecification | AutoTagCondition::YearSpecification => "range",
            AutoTagCondition::MonitoredSpecification => "none",
        }
    }
}

/// One condition of a rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoTagSpecification {
    pub name: String,
    pub implementation: AutoTagCondition,
    /// The condition is met when what it describes is not the case.
    #[serde(default)]
    pub negate: bool,
    /// The condition must be met. Without this, one met condition of the same kind is enough.
    #[serde(default)]
    pub required: bool,
    /// What it compares with, as `implementation`'s kind of value says.
    #[serde(default)]
    pub value: Value,
}

/// A rule.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutoTag {
    pub id: i64,
    pub name: String,
    pub remove_tags_automatically: bool,
    pub tags: Vec<i64>,
    pub specifications: Vec<AutoTagSpecification>,
}

/// A rule to save.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutoTagInput {
    pub name: String,
    #[serde(default)]
    pub remove_tags_automatically: bool,
    pub tags: Vec<i64>,
    pub specifications: Vec<AutoTagSpecification>,
}

/// A kind of condition, for the form that edits rules.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutoTagConditionSchema {
    pub implementation: AutoTagCondition,
    pub label: String,
    /// `texts`, `ids`, `paths`, `range` or `none`.
    pub value_kind: String,
}

pub fn schema() -> Vec<AutoTagConditionSchema> {
    AutoTagCondition::ALL
        .into_iter()
        .map(|c| AutoTagConditionSchema {
            implementation: c,
            label: c.label().to_string(),
            value_kind: c.value_kind().to_string(),
        })
        .collect()
}

fn texts(value: &Value) -> Vec<String> {
    match value {
        Value::Array(list) => list
            .iter()
            .filter_map(|v| v.as_str())
            .map(|s| s.trim().to_lowercase())
            .filter(|s| !s.is_empty())
            .collect(),
        Value::String(s) => s.split(',').map(|s| s.trim().to_lowercase()).filter(|s| !s.is_empty()).collect(),
        _ => Vec::new(),
    }
}

fn numbers(value: &Value) -> Vec<i64> {
    match value {
        Value::Array(list) => list.iter().filter_map(Value::as_i64).collect(),
        Value::Number(n) => n.as_i64().into_iter().collect(),
        _ => Vec::new(),
    }
}

fn range(value: &Value) -> (Option<i64>, Option<i64>) {
    (value.get("min").and_then(Value::as_i64), value.get("max").and_then(Value::as_i64))
}

fn check_spec(spec: &AutoTagSpecification) -> Result<()> {
    crate::text::required("the name of a condition", &spec.name, 190)?;
    crate::text::json("the value of a condition", &spec.value)?;
    match spec.implementation.value_kind() {
        "texts" | "paths" if texts(&spec.value).is_empty() => {
            Err(Error::invalid(format!("the condition {} needs at least one value", spec.name)))
        }
        "ids" if numbers(&spec.value).is_empty() => {
            Err(Error::invalid(format!("the condition {} needs at least one value", spec.name)))
        }
        "range" => match range(&spec.value) {
            (None, None) => Err(Error::invalid(format!(
                "the condition {} needs a smallest or a largest value",
                spec.name
            ))),
            (Some(min), Some(max)) if min > max => Err(Error::invalid(format!(
                "the condition {} has a smallest value above its largest",
                spec.name
            ))),
            _ => Ok(()),
        },
        _ => Ok(()),
    }
}

fn data_texts(title: &Title, key: &str) -> Vec<String> {
    match title.data.get(key) {
        Some(Value::Array(list)) => list.iter().filter_map(Value::as_str).map(str::to_lowercase).collect(),
        Some(Value::String(s)) => vec![s.to_lowercase()],
        _ => Vec::new(),
    }
}

/// Whether one condition, before negation, holds for a title.
fn holds(spec: &AutoTagSpecification, title: &Title, root_paths: &[(i64, String)]) -> bool {
    let any_text = |have: Vec<String>| {
        let wanted = texts(&spec.value);
        have.iter().any(|h| wanted.contains(h))
    };
    let in_range = |value: Option<i64>| {
        let (min, max) = range(&spec.value);
        value.is_some_and(|v| min.is_none_or(|m| v >= m) && max.is_none_or(|m| v <= m))
    };
    match spec.implementation {
        AutoTagCondition::GenreSpecification => any_text(data_texts(title, "genres")),
        AutoTagCondition::KeywordSpecification => any_text(data_texts(title, "keywords")),
        AutoTagCondition::OriginalLanguageSpecification => any_text(data_texts(title, "originalLanguage")),
        AutoTagCondition::StatusSpecification => any_text(data_texts(title, "status")),
        AutoTagCondition::SeriesTypeSpecification => any_text(data_texts(title, "seriesType")),
        AutoTagCondition::StudioSpecification => {
            let mut have = data_texts(title, "studio");
            have.extend(data_texts(title, "network"));
            any_text(have)
        }
        AutoTagCondition::MonitoredSpecification => title.versions.iter().any(|v| v.monitored),
        AutoTagCondition::QualityProfileSpecification => {
            let wanted = numbers(&spec.value);
            title.versions.iter().any(|v| v.profile_id.is_some_and(|p| wanted.contains(&p)))
        }
        AutoTagCondition::TagSpecification => {
            let wanted = numbers(&spec.value);
            title.tags.iter().any(|t| wanted.contains(t))
        }
        AutoTagCondition::MetadataProfileSpecification => {
            let wanted = numbers(&spec.value);
            title.data.get("metadataProfileId").and_then(Value::as_i64).is_some_and(|p| wanted.contains(&p))
        }
        AutoTagCondition::RootFolderSpecification => {
            let wanted = texts(&spec.value);
            title.versions.iter().any(|v| {
                let root = v
                    .root_folder_id
                    .and_then(|id| root_paths.iter().find(|(r, _)| *r == id))
                    .map(|(_, p)| p.to_lowercase());
                root.is_some_and(|r| {
                    wanted.iter().any(|w| r.trim_end_matches(['/', '\\']) == w.trim_end_matches(['/', '\\']))
                })
            })
        }
        AutoTagCondition::RuntimeSpecification => in_range(title.data.get("runtime").and_then(Value::as_i64)),
        AutoTagCondition::YearSpecification => in_range(title.year.map(i64::from)),
    }
}

/// Whether a rule's conditions are met by a title (upstream's `AutoTaggingService`): of each
/// kind of condition the rule has, one at least is met, and so is every required one.
pub fn matches(rule: &AutoTag, title: &Title, root_paths: &[(i64, String)]) -> bool {
    // The kinds the rule asks about, and whether any condition of each is met.
    let mut kinds: Vec<(AutoTagCondition, bool)> = Vec::new();
    for spec in &rule.specifications {
        let met = holds(spec, title, root_paths) != spec.negate;
        if spec.required && !met {
            return false;
        }
        match kinds.iter_mut().find(|(kind, _)| *kind == spec.implementation) {
            Some((_, any)) => *any |= met,
            None => kinds.push((spec.implementation, met)),
        }
    }
    !kinds.is_empty() && kinds.iter().all(|(_, any)| *any)
}

fn view(row: auto_tag::Model) -> AutoTag {
    AutoTag {
        id: row.id,
        name: row.name,
        remove_tags_automatically: row.remove_tags_automatically,
        tags: serde_json::from_value(row.tags).unwrap_or_default(),
        specifications: serde_json::from_value(row.specifications).unwrap_or_default(),
    }
}

#[derive(Debug, Clone)]
pub struct AutoTagging {
    db: Db,
    events: EventBus,
}

impl AutoTagging {
    pub fn new(db: Db, events: EventBus) -> Self {
        Self { db, events }
    }

    pub async fn list(&self) -> Result<Vec<AutoTag>> {
        let rows =
            auto_tag::Entity::find().order_by_asc(auto_tag::Column::NameKey).all(self.db.conn()).await?;
        Ok(rows.into_iter().map(view).collect())
    }

    pub async fn get(&self, id: i64) -> Result<AutoTag> {
        auto_tag::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .map(view)
            .ok_or_else(|| Error::not_found(format!("auto tag {id}")))
    }

    fn checked(input: &AutoTagInput) -> Result<String> {
        let name = crate::text::required("the name of a rule", &input.name, 190)?;
        if input.tags.is_empty() {
            return Err(Error::invalid("a rule needs at least one tag to give"));
        }
        if input.specifications.is_empty() {
            return Err(Error::invalid("a rule needs at least one condition"));
        }
        for spec in &input.specifications {
            check_spec(spec)?;
        }
        Ok(name)
    }

    pub async fn create(&self, input: AutoTagInput) -> Result<AutoTag> {
        self.events.allow_change()?;
        let name = Self::checked(&input)?;
        let row = auto_tag::ActiveModel {
            name_key: Set(crate::text::id_key(&name)),
            name: Set(name.clone()),
            remove_tags_automatically: Set(input.remove_tags_automatically),
            tags: Set(serde_json::json!(input.tags)),
            specifications: Set(
                serde_json::to_value(&input.specifications).map_err(|e| Error::Internal(e.to_string()))?
            ),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await
        .map_err(unique_as_conflict(|| format!("there is already a rule called {name}")))?;
        let rule = view(row);
        self.events.publish(AUTO_TAG_RESOURCE, Action::Created, Some(rule.id), &rule);
        Ok(rule)
    }

    pub async fn update(&self, id: i64, input: AutoTagInput) -> Result<AutoTag> {
        self.events.allow_change()?;
        let name = Self::checked(&input)?;
        let row = auto_tag::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("auto tag {id}")))?;
        let mut active: auto_tag::ActiveModel = row.into();
        active.name_key = Set(crate::text::id_key(&name));
        active.name = Set(name.clone());
        active.remove_tags_automatically = Set(input.remove_tags_automatically);
        active.tags = Set(serde_json::json!(input.tags));
        active.specifications =
            Set(serde_json::to_value(&input.specifications).map_err(|e| Error::Internal(e.to_string()))?);
        let rule = view(
            active
                .update(self.db.conn())
                .await
                .map_err(unique_as_conflict(|| format!("there is already a rule called {name}")))?,
        );
        self.events.publish(AUTO_TAG_RESOURCE, Action::Updated, Some(id), &rule);
        Ok(rule)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        let removed = auto_tag::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        if removed.rows_affected == 0 {
            return Err(Error::not_found(format!("auto tag {id}")));
        }
        self.events.deleted(AUTO_TAG_RESOURCE, id);
        Ok(())
    }

    /// The tags a title has once the rules are applied to it, when they differ from those it
    /// has.
    pub fn retag(rules: &[AutoTag], title: &Title, root_paths: &[(i64, String)]) -> Option<Vec<i64>> {
        // What all the rules give is added after what they take away is removed, so that a
        // tag one rule gives stays when another rule for it does not match.
        let mut given = BTreeSet::new();
        let mut taken = BTreeSet::new();
        for rule in rules {
            if matches(rule, title, root_paths) {
                given.extend(rule.tags.iter().copied());
            } else if rule.remove_tags_automatically {
                taken.extend(rule.tags.iter().copied());
            }
        }
        let mut tags: BTreeSet<i64> = title.tags.iter().copied().collect();
        tags.retain(|tag| !taken.contains(tag));
        tags.extend(given);
        let tags: Vec<i64> = tags.into_iter().collect();
        let mut before = title.tags.clone();
        before.sort_unstable();
        (tags != before).then_some(tags)
    }

    /// Applies the rules to some titles, changing the tags of those whose tags change.
    /// Returns how many changed.
    pub async fn apply(
        &self,
        library: &Library,
        roots: &[(i64, String)],
        title_ids: &[i64],
    ) -> Result<usize> {
        let mut rules = self.list().await?;
        if rules.is_empty() {
            return Ok(0);
        }
        // A rule that names a tag which is gone gives its other tags all the same.
        let known: Vec<i64> = tag::Entity::find()
            .select_only()
            .column(tag::Column::Id)
            .into_tuple()
            .all(self.db.conn())
            .await?;
        for rule in &mut rules {
            rule.tags.retain(|tag| known.contains(tag));
        }
        let mut changed = 0;
        for chunk in title_ids.chunks(200) {
            for title in library.titles(chunk).await? {
                let Some(tags) = Self::retag(&rules, &title, roots) else { continue };
                // Only the difference is written, so that a tag someone gives the title while
                // the rules are applied is not lost.
                let given: Vec<i64> = tags.iter().copied().filter(|tag| !title.tags.contains(tag)).collect();
                let taken: Vec<i64> = title.tags.iter().copied().filter(|tag| !tags.contains(tag)).collect();
                match library.change_tags(title.id, &given, &taken).await {
                    Ok(true) => changed += 1,
                    // One that was deleted meanwhile is no reason to leave the others.
                    Ok(false) | Err(Error::NotFound(_)) => {}
                    Err(error) => return Err(error),
                }
            }
        }
        Ok(changed)
    }
}
