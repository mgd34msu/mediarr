//! Tags: short labels that can be attached to any resource.

use std::collections::{BTreeMap, BTreeSet};

use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::{Alias, Expr, ExprTrait, OnConflict, Query};
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, ModelTrait,
    QueryFilter, QueryOrder, QuerySelect,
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

/// A tag with the things that carry or name it, grouped by kind.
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

/// The states of a request that has been granted. What it asked for is on the title by then,
/// so the tags it names no longer keep a tag from being deleted.
const GRANTED_REQUESTS: [&str; 3] = ["approved", "partiallyAvailable", "available"];

/// What names tags in JSON documents: by tag, by kind of thing, the ids of those things.
type Named = BTreeMap<i64, BTreeMap<String, BTreeSet<i64>>>;

/// Longest label, in characters.
pub const MAX_LABEL_CHARS: usize = 100;

/// Labels are lower case and made of letters, digits and dashes, so they can be typed,
/// compared and used in file names without surprises.
///
/// A label is one text however it was typed: it is brought into Unicode's composed form
/// before anything else, so a letter typed as a base letter and a separate accent is the same
/// label as the one typed with the accented letter, and is accepted like it. A mark that has
/// no composed form (many scripts write vowels this way) is part of the letter it follows.
pub fn normalize_label(raw: &str) -> Result<String> {
    // Composed again after lower-casing, which can take a composed letter apart.
    let label = crate::text::order_key(raw.trim());
    if label.is_empty() {
        return Err(Error::invalid("a tag needs a label"));
    }
    if label.chars().count() > MAX_LABEL_CHARS {
        return Err(Error::invalid(format!("a tag label can be at most {MAX_LABEL_CHARS} characters")));
    }
    let mut after_letter = false;
    for c in label.chars() {
        let fits = c.is_alphanumeric() || c == '-' || (after_letter && crate::text::is_combining_mark(c));
        if !fits {
            return Err(Error::invalid("a tag label may contain only letters, digits and dashes"));
        }
        after_letter = c != '-';
    }
    Ok(label)
}

#[derive(Debug, Clone)]
pub struct Tags {
    db: Db,
    events: EventBus,
    /// JSON columns that may name tags outside the links table, as (table, column).
    holders: std::sync::Arc<std::sync::Mutex<Vec<(String, String)>>>,
}

impl Tags {
    pub fn new(db: Db, events: EventBus) -> Self {
        Self { db, events, holders: Default::default() }
    }

    /// Says that a JSON column may name tags (under a key that has "tag" in it): a tag named
    /// there is in use, and is not removed as unused.
    pub fn held_in(&self, table: &str, column: &str) {
        let mut holders = self.holders.lock().unwrap_or_else(|e| e.into_inner());
        let entry = (table.to_string(), column.to_string());
        if !holders.contains(&entry) {
            holders.push(entry);
        }
    }

    /// Removes the tags nothing carries or names (upstream's `CleanupUnusedTags`): no link,
    /// no setting and no JSON column said to hold tags names them. When any of those cannot
    /// be read, nothing is removed.
    pub async fn delete_unused(&self) -> Result<Vec<Tag>> {
        let tags = self.list().await?;
        if tags.is_empty() {
            return Ok(Vec::new());
        }
        let mut used: BTreeSet<i64> = tag_link::Entity::find()
            .select_only()
            .column(tag_link::Column::TagId)
            .distinct()
            .into_tuple::<i64>()
            .all(self.db.conn())
            .await?
            .into_iter()
            .collect();
        for (table, column) in self.holders() {
            let values =
                self.db.column_values(&table, &column).await.map_err(|error| {
                    Error::Internal(format!("{table}.{column} could not be read: {error}"))
                })?;
            for value in values {
                named_tags(&value, column.contains("tag"), &mut used);
            }
        }
        let mut removed = Vec::new();
        for tag in tags.into_iter().filter(|t| !used.contains(&t.id)) {
            let id = tag.id;
            // Linked since it was read: the delete refuses and the tag stays.
            if self.db.write(|txn| async move { delete_unused(&txn, id, &[]).await }).await.is_ok() {
                self.events.deleted("tag", id);
                removed.push(tag);
            }
        }
        Ok(removed)
    }

    /// The JSON columns that may name tags, as (table, column): the settings, and those said
    /// to be holders.
    fn holders(&self) -> Vec<(String, String)> {
        let mut holders = vec![("setting".to_string(), "value".to_string())];
        holders.extend(self.holders.lock().unwrap_or_else(|e| e.into_inner()).iter().cloned());
        holders
    }

    /// Every tag, by label. The order is made here and not by the database, whose order
    /// depends on the engine and its collation.
    pub async fn list(&self) -> Result<Vec<Tag>> {
        let mut tags: Vec<Tag> =
            tag::Entity::find().all(self.db.conn()).await?.into_iter().map(Tag::from).collect();
        tags.sort_by_cached_key(|tag| (crate::text::order_key(&tag.label), tag.id));
        Ok(tags)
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
        self.events.allow_change()?;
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
        self.events.allow_change()?;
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

    /// Deletes a tag nothing carries or names. A tag that is in use is not deleted: the
    /// refusal says what uses it, and it has to be taken off those first.
    pub async fn delete(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        let holders = self.holders();
        let holders = &holders;
        self.db.write(|txn| async move { delete_unused(&txn, id, holders).await }).await?;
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
        let mut named = named_in(self.db.conn(), &self.holders()).await?;
        Ok(detail(tag, links, named.remove(&id)))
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
        let mut named = named_in(self.db.conn(), &self.holders()).await?;
        Ok(tags
            .into_iter()
            .map(|t| {
                let links = by_tag.remove(&t.id).unwrap_or_default();
                let named = named.remove(&t.id);
                detail(t, links, named)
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
        self.events.allow_change()?;
        if kind.is_empty() {
            return Err(Error::invalid("a resource kind must be 1 to 60 characters"));
        }
        crate::text::check("a resource kind", kind, 60)?;
        self.db.write(|txn| async move { replace_links(&txn, kind, resource_id, tag_ids).await }).await?;
        self.events.publish("tag", Action::Sync, None, &serde_json::Value::Null);
        Ok(())
    }

    /// Detaches every tag from a resource; call when the resource is deleted.
    pub async fn clear_for(&self, kind: &str, resource_id: i64) -> Result<()> {
        self.set_for(kind, resource_id, &[]).await
    }
}

/// What the documents in these columns name, with the thing each document belongs to.
async fn named_in<C: ConnectionTrait>(conn: &C, holders: &[(String, String)]) -> Result<Named> {
    let mut named = Named::new();
    for (table, column) in holders {
        let mut select = Query::select();
        select.expr_as(Expr::col(Alias::new(column)), Alias::new("v")).from(Alias::new(table));
        // The settings are one thing to whoever reads this, and their rows have no id.
        let settings = table == "setting";
        if !settings {
            select.column(Alias::new("id"));
        }
        if table == "media_request" {
            select.and_where(Expr::col(Alias::new("status")).is_not_in(GRANTED_REQUESTS));
        }
        let kind = if settings { "settings".to_string() } else { kind_of_table(table) };
        for row in conn.query_all(&select).await? {
            let value = match row.try_get::<serde_json::Value>("", "v") {
                Ok(value) => value,
                // A column of text that holds JSON.
                Err(_) => match row.try_get::<Option<String>>("", "v")? {
                    Some(text) => serde_json::from_str(&text).unwrap_or_default(),
                    None => continue,
                },
            };
            let mut tags = BTreeSet::new();
            named_tags(&value, column.contains("tag"), &mut tags);
            if tags.is_empty() {
                continue;
            }
            let id: i64 = if settings { 0 } else { row.try_get("", "id")? };
            for tag in tags {
                named.entry(tag).or_default().entry(kind.clone()).or_default().insert(id);
            }
        }
    }
    Ok(named)
}

/// The kind of thing a table holds, written like the kinds of the links: `request_rule` is
/// `requestRule`.
fn kind_of_table(table: &str) -> String {
    let mut words = table.split('_');
    let mut kind = words.next().unwrap_or_default().to_string();
    for word in words {
        let mut letters = word.chars();
        kind.extend(letters.next().map(|first| first.to_ascii_uppercase()));
        kind.extend(letters);
    }
    kind
}

/// Deletes the tag unless something carries it or a document in one of the `holders` names it,
/// as part of a transaction the caller ends.
async fn delete_unused(txn: &DatabaseTransaction, id: i64, holders: &[(String, String)]) -> Result<()> {
    // The row is locked where the engine can: a link made at the same moment either is seen
    // below or waits and then finds the tag gone.
    let existing = tag::Entity::find_by_id(id)
        .lock_exclusive()
        .one(txn)
        .await?
        .ok_or_else(|| Error::not_found(format!("tag {id}")))?;
    let links = tag_link::Entity::find()
        .filter(tag_link::Column::TagId.eq(id))
        .order_by_asc(tag_link::Column::ResourceKind)
        .order_by_asc(tag_link::Column::ResourceId)
        .all(txn)
        .await?;
    let named = named_in(txn, holders).await?.remove(&id);
    if !links.is_empty() || named.is_some() {
        let used = detail(Tag::from(existing), links, named);
        return Err(Error::conflict(format!(
            "the tag {} is still in use and cannot be deleted; it is used by {}",
            used.label,
            in_words(&used.usage)
        )));
    }
    existing.delete(txn).await?;
    Ok(())
}

/// Collects the numbers a JSON document has under keys that name tags, such as `tags`,
/// `includeTags` or `listSyncTag`, and as the value of an auto tagging rule's Tag condition.
fn named_tags(value: &serde_json::Value, under_tag_key: bool, out: &mut BTreeSet<i64>) {
    match value {
        serde_json::Value::Number(n) if under_tag_key => {
            if let Some(id) = n.as_i64() {
                out.insert(id);
            }
        }
        serde_json::Value::String(text) if under_tag_key => {
            if let Ok(id) = text.trim().parse::<i64>() {
                out.insert(id);
            }
        }
        serde_json::Value::Array(items) => {
            for item in items {
                named_tags(item, under_tag_key, out);
            }
        }
        serde_json::Value::Object(map) => {
            // A Tag condition keeps its tags under `value`, as every condition keeps its own.
            let tag_condition =
                map.get("implementation").and_then(serde_json::Value::as_str) == Some("TagSpecification");
            for (key, item) in map {
                let key = key.to_ascii_lowercase();
                let names_tags = under_tag_key
                    || (key.contains("tag") && key != "etag")
                    || (tag_condition && key == "value");
                named_tags(item, names_tags, out);
            }
        }
        _ => {}
    }
}

/// What uses a tag, for a message: `2 of kind title (ids 3, 7)`.
fn in_words(usage: &BTreeMap<String, Vec<i64>>) -> String {
    let kinds: Vec<String> = usage
        .iter()
        .map(|(kind, ids)| {
            if kind == "settings" {
                return "the settings".to_string();
            }
            let shown: Vec<String> = ids.iter().take(10).map(i64::to_string).collect();
            let more = if ids.len() > shown.len() { ", ..." } else { "" };
            format!("{} of kind {kind} (ids {}{more})", ids.len(), shown.join(", "))
        })
        .collect();
    kinds.join(" and ")
}

fn detail(
    tag: Tag,
    links: Vec<tag_link::Model>,
    named: Option<BTreeMap<String, BTreeSet<i64>>>,
) -> TagDetail {
    // Something that both carries a tag and names it in a document is one use.
    let mut used = named.unwrap_or_default();
    for link in links {
        used.entry(link.resource_kind).or_default().insert(link.resource_id);
    }
    let usage: BTreeMap<String, Vec<i64>> =
        used.into_iter().map(|(kind, ids)| (kind, ids.into_iter().collect())).collect();
    let usage_count = usage.values().map(Vec::len).sum();
    TagDetail { id: tag.id, label: tag.label, usage, usage_count }
}

/// Makes the resource carry exactly these tags, as part of a transaction the caller ends.
pub async fn replace_links(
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

/// Gives the resource the tags `given` and takes those `taken`, as part of a transaction the
/// caller ends, and leaves whatever else it carries. A tag that no longer exists is not given.
/// Says whether anything changed.
pub(crate) async fn change_links(
    txn: &DatabaseTransaction,
    kind: &str,
    resource_id: i64,
    given: &[i64],
    taken: &[i64],
) -> Result<bool> {
    let now: BTreeSet<i64> = tag_link::Entity::find()
        .filter(tag_link::Column::ResourceKind.eq(kind))
        .filter(tag_link::Column::ResourceId.eq(resource_id))
        .all(txn)
        .await?
        .into_iter()
        .map(|link| link.tag_id)
        .collect();
    let mut wanted = now.clone();
    wanted.retain(|tag| !taken.contains(tag));
    let there = tag::Entity::find().filter(tag::Column::Id.is_in(given.iter().copied())).all(txn).await?;
    wanted.extend(there.into_iter().map(|tag| tag.id));
    if wanted == now {
        return Ok(false);
    }
    replace_links(txn, kind, resource_id, &wanted.into_iter().collect::<Vec<_>>()).await?;
    Ok(true)
}

/// Removes the tags nothing uses, as housekeeping.
#[derive(Debug)]
pub struct UnusedTagsJob(pub Tags);

#[async_trait::async_trait]
impl crate::housekeeping::HousekeepingJob for UnusedTagsJob {
    fn name(&self) -> &'static str {
        "unused tags"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        let removed = self.0.delete_unused().await.map_err(|e| e.to_string())?;
        if removed.is_empty() {
            return Ok("none unused".into());
        }
        let labels: Vec<String> = removed.into_iter().map(|t| t.label).collect();
        Ok(format!("removed {}", labels.join(", ")))
    }
}
