//! Tags: short labels that can be attached to any resource.

use std::collections::BTreeMap;

use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::OnConflict;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, ModelTrait, QueryFilter, QueryOrder,
};

use crate::entity::{tag, tag_link};
use crate::error::{Error, Result, unique_as_conflict};
use crate::events::{Action, EventBus};

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Tag {
    pub id: i64,
    pub label: String,
}

/// A tag with the resources it is attached to, grouped by kind.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TagDetail {
    pub id: i64,
    pub label: String,
    /// Resource kind to the ids of resources carrying the tag.
    pub usage: BTreeMap<String, Vec<i64>>,
    pub usage_count: usize,
}

impl From<tag::Model> for Tag {
    fn from(m: tag::Model) -> Self {
        Tag { id: m.id, label: m.label }
    }
}

/// Labels are lower case and made of letters, digits and dashes, so they can be typed,
/// compared and used in file names without surprises.
pub fn normalize_label(raw: &str) -> Result<String> {
    let label = raw.trim().to_lowercase();
    if label.is_empty() {
        return Err(Error::invalid("a tag needs a label"));
    }
    if label.chars().count() > 100 {
        return Err(Error::invalid("a tag label can be at most 100 characters"));
    }
    if !label.chars().all(|c| c.is_alphanumeric() || c == '-') {
        return Err(Error::invalid("a tag label may contain only letters, digits and dashes"));
    }
    Ok(label)
}

#[derive(Debug, Clone)]
pub struct Tags {
    db: Db,
    events: EventBus,
}

impl Tags {
    pub fn new(db: Db, events: EventBus) -> Self {
        Self { db, events }
    }

    pub async fn list(&self) -> Result<Vec<Tag>> {
        let rows = tag::Entity::find().order_by_asc(tag::Column::Label).all(self.db.conn()).await?;
        Ok(rows.into_iter().map(Tag::from).collect())
    }

    pub async fn get(&self, id: i64) -> Result<Tag> {
        tag::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .map(Tag::from)
            .ok_or_else(|| Error::not_found(format!("tag {id}")))
    }

    pub async fn find_by_label(&self, label: &str) -> Result<Option<Tag>> {
        let label = normalize_label(label)?;
        Ok(tag::Entity::find().filter(tag::Column::Label.eq(label)).one(self.db.conn()).await?.map(Tag::from))
    }

    pub async fn create(&self, label: &str) -> Result<Tag> {
        let label = normalize_label(label)?;
        let row = tag::ActiveModel { label: Set(label.clone()), ..Default::default() }
            .insert(self.db.conn())
            .await
            .map_err(unique_as_conflict(|| format!("a tag named {label} already exists")))?;
        let tag = Tag::from(row);
        self.events.publish("tag", Action::Created, Some(tag.id), &tag);
        Ok(tag)
    }

    /// The tag with this label, created if it does not exist yet.
    pub async fn ensure(&self, label: &str) -> Result<Tag> {
        match self.find_by_label(label).await? {
            Some(tag) => Ok(tag),
            None => match self.create(label).await {
                // Someone else created it in between.
                Err(Error::Conflict(_)) => self
                    .find_by_label(label)
                    .await?
                    .ok_or_else(|| Error::Internal("tag vanished while being created".into())),
                other => other,
            },
        }
    }

    pub async fn rename(&self, id: i64, label: &str) -> Result<Tag> {
        let label = normalize_label(label)?;
        let existing = tag::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("tag {id}")))?;
        let mut active: tag::ActiveModel = existing.into();
        active.label = Set(label.clone());
        let row = active
            .update(self.db.conn())
            .await
            .map_err(unique_as_conflict(|| format!("a tag named {label} already exists")))?;
        let tag = Tag::from(row);
        self.events.publish("tag", Action::Updated, Some(tag.id), &tag);
        Ok(tag)
    }

    /// Deletes the tag and detaches it from everything that carried it.
    pub async fn delete(&self, id: i64) -> Result<()> {
        let existing = tag::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("tag {id}")))?;
        existing.delete(self.db.conn()).await?;
        self.events.deleted("tag", id);
        Ok(())
    }

    pub async fn detail(&self, id: i64) -> Result<TagDetail> {
        let tag = self.get(id).await?;
        let links = tag_link::Entity::find()
            .filter(tag_link::Column::TagId.eq(id))
            .order_by_asc(tag_link::Column::ResourceKind)
            .order_by_asc(tag_link::Column::ResourceId)
            .all(self.db.conn())
            .await?;
        Ok(detail(tag, links))
    }

    pub async fn details(&self) -> Result<Vec<TagDetail>> {
        let tags = self.list().await?;
        let links = tag_link::Entity::find()
            .order_by_asc(tag_link::Column::ResourceKind)
            .order_by_asc(tag_link::Column::ResourceId)
            .all(self.db.conn())
            .await?;
        let mut by_tag: BTreeMap<i64, Vec<tag_link::Model>> = BTreeMap::new();
        for link in links {
            by_tag.entry(link.tag_id).or_default().push(link);
        }
        Ok(tags
            .into_iter()
            .map(|t| {
                let links = by_tag.remove(&t.id).unwrap_or_default();
                detail(t, links)
            })
            .collect())
    }

    /// Ids of the tags attached to a resource, ascending.
    pub async fn of(&self, kind: &str, resource_id: i64) -> Result<Vec<i64>> {
        let rows = tag_link::Entity::find()
            .filter(tag_link::Column::ResourceKind.eq(kind))
            .filter(tag_link::Column::ResourceId.eq(resource_id))
            .order_by_asc(tag_link::Column::TagId)
            .all(self.db.conn())
            .await?;
        Ok(rows.into_iter().map(|r| r.tag_id).collect())
    }

    /// The tags of many resources of one kind in a fixed number of queries. Resources without
    /// tags are absent from the result.
    pub async fn of_many(
        &self,
        kind: &str,
        resource_ids: &[i64],
    ) -> Result<std::collections::HashMap<i64, Vec<i64>>> {
        let mut out: std::collections::HashMap<i64, Vec<i64>> = std::collections::HashMap::new();
        for chunk in resource_ids.chunks(500) {
            let rows = tag_link::Entity::find()
                .filter(tag_link::Column::ResourceKind.eq(kind))
                .filter(tag_link::Column::ResourceId.is_in(chunk.iter().copied()))
                .order_by_asc(tag_link::Column::TagId)
                .all(self.db.conn())
                .await?;
            for row in rows {
                out.entry(row.resource_id).or_default().push(row.tag_id);
            }
        }
        Ok(out)
    }

    /// Ids of the resources of one kind that carry any of the given tags.
    pub async fn resources_with_any(&self, kind: &str, tag_ids: &[i64]) -> Result<Vec<i64>> {
        if tag_ids.is_empty() {
            return Ok(Vec::new());
        }
        let rows = tag_link::Entity::find()
            .filter(tag_link::Column::ResourceKind.eq(kind))
            .filter(tag_link::Column::TagId.is_in(tag_ids.iter().copied()))
            .order_by_asc(tag_link::Column::ResourceId)
            .all(self.db.conn())
            .await?;
        let mut ids: Vec<i64> = rows.into_iter().map(|r| r.resource_id).collect();
        ids.dedup();
        Ok(ids)
    }

    /// Makes the resource carry exactly these tags. Every tag must exist.
    pub async fn set_for(&self, kind: &str, resource_id: i64, tag_ids: &[i64]) -> Result<()> {
        if kind.is_empty() || kind.len() > 60 {
            return Err(Error::invalid("a resource kind must be 1 to 60 characters"));
        }
        let txn = self.db.begin().await?;
        let outcome = replace_links(&txn, kind, resource_id, tag_ids).await;
        mediarr_db::settle(txn, outcome).await?;
        self.events.publish("tag", Action::Sync, None, &serde_json::Value::Null);
        Ok(())
    }

    /// Detaches every tag from a resource; call when the resource is deleted.
    pub async fn clear_for(&self, kind: &str, resource_id: i64) -> Result<()> {
        self.set_for(kind, resource_id, &[]).await
    }
}

fn detail(tag: Tag, links: Vec<tag_link::Model>) -> TagDetail {
    let mut usage: BTreeMap<String, Vec<i64>> = BTreeMap::new();
    for link in links {
        usage.entry(link.resource_kind).or_default().push(link.resource_id);
    }
    let usage_count = usage.values().map(Vec::len).sum();
    TagDetail { id: tag.id, label: tag.label, usage, usage_count }
}

/// Makes the resource carry exactly these tags, as part of a transaction the caller ends.
pub(crate) async fn replace_links(
    txn: &DatabaseTransaction,
    kind: &str,
    resource_id: i64,
    tag_ids: &[i64],
) -> Result<()> {
    let mut wanted: Vec<i64> = tag_ids.to_vec();
    wanted.sort_unstable();
    wanted.dedup();
    if !wanted.is_empty() {
        let known =
            tag::Entity::find().filter(tag::Column::Id.is_in(wanted.iter().copied())).all(txn).await?;
        if let Some(missing) = wanted.iter().find(|id| !known.iter().any(|t| t.id == **id)) {
            return Err(Error::invalid(format!("tag {missing} does not exist")));
        }
    }
    tag_link::Entity::delete_many()
        .filter(tag_link::Column::ResourceKind.eq(kind))
        .filter(tag_link::Column::ResourceId.eq(resource_id))
        .exec(txn)
        .await?;
    if !wanted.is_empty() {
        let rows = wanted.iter().map(|tag_id| tag_link::ActiveModel {
            tag_id: Set(*tag_id),
            resource_kind: Set(kind.to_string()),
            resource_id: Set(resource_id),
        });
        tag_link::Entity::insert_many(rows)
            .on_conflict(
                OnConflict::columns([
                    tag_link::Column::TagId,
                    tag_link::Column::ResourceKind,
                    tag_link::Column::ResourceId,
                ])
                .do_nothing()
                .to_owned(),
            )
            .exec_without_returning(txn)
            .await?;
    }
    Ok(())
}
