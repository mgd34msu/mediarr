//! The import lists the user set up, how each has been doing, and what each returned.
//!
//! A list that keeps failing is left alone for a while, longer each time, as upstream does
//! (`ProviderStatusServiceBase`, `ImportListStatusService`): after a first failure it is
//! still read, from the next it is skipped for one minute, then five, fifteen, thirty and at
//! most sixty. A success takes it one step back.

use std::collections::HashMap;
use std::time::Duration;

use chrono::{DateTime, Duration as Span, Utc};
use mediarr_core::tags::replace_links;
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::{Expr, OnConflict};
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QueryOrder,
};
use serde_json::{Map, Value};

use crate::entity::{asked_album, item, list, status};
use crate::error::{Error, Result};
use crate::fields::{self, Field};
use crate::kinds::Implementation;
use crate::model::{ListItem, ListType};

/// The kind tags of import lists are linked under.
pub const TAG_KIND: &str = "importList";

/// Seconds a list is left alone at each level of failure.
pub const BACK_OFF: [i64; 6] = [0, 60, 5 * 60, 15 * 60, 30 * 60, 60 * 60];

/// How long after a first failure further failures do not yet raise the level.
const GRACE: i64 = 5 * 60;

/// How a list has been doing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListHealth)]
pub struct Health {
    /// When it was last read in full.
    #[schema(required = true)]
    pub last_sync: Option<DateTime<Utc>>,
    /// When it started failing, when it is failing.
    #[schema(required = true)]
    pub failing_since: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_failure: Option<DateTime<Utc>>,
    /// Until when it is left alone.
    #[schema(required = true)]
    pub disabled_till: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub last_error: Option<String>,
    /// Why the titles that are known of the list are not all it holds, when they are not.
    /// Until they are, titles of the library are not handled as being on no list.
    #[schema(required = true)]
    pub incomplete: Option<String>,
}

/// An import list, as the API gives it out: secrets masked.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListResource)]
pub struct ListView {
    pub id: i64,
    pub name: String,
    /// The media type the list adds titles of.
    pub media_type: String,
    /// The kind's id.
    pub implementation: String,
    /// The kind's name.
    pub implementation_name: String,
    pub list_type: ListType,
    pub enabled: bool,
    /// Add what the list returns without being asked.
    pub enable_auto: bool,
    /// What is monitored of a title that is added.
    pub monitor: String,
    pub search_on_add: bool,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    /// Settings of the first version of a title that is added (for movies the minimum
    /// availability).
    pub version_data: Value,
    pub list_order: i32,
    /// The least time between two readings of the list, in seconds.
    pub min_refresh_interval: u64,
    /// The settings, with every secret that is set shown as `********`.
    pub settings: Value,
    pub tags: Vec<i64>,
    pub health: Health,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// An import list as it is added or changed.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportListInput)]
pub struct ListInput {
    pub name: String,
    /// The kind's id, for example `TraktListImport`. Cannot be changed later.
    pub implementation: String,
    /// The media type the list adds titles of. Cannot be changed later.
    pub media_type: String,
    #[serde(default = "yes")]
    #[schema(required = false)]
    pub enabled: bool,
    #[serde(default = "yes")]
    #[schema(required = false)]
    pub enable_auto: bool,
    /// What is monitored of a title that is added; the media type's first choice when left out.
    #[serde(default)]
    #[schema(required = false)]
    pub monitor: Option<String>,
    #[serde(default)]
    #[schema(required = false)]
    pub search_on_add: bool,
    /// Where added titles go. Needed for a list that adds automatically.
    #[serde(default)]
    #[schema(required = false)]
    pub root_folder_id: Option<i64>,
    /// The quality profile of added titles; the media type's first when left out.
    #[serde(default)]
    #[schema(required = false)]
    pub profile_id: Option<i64>,
    #[serde(default)]
    #[schema(required = false)]
    pub version_data: Value,
    /// Settings by field key; left-out fields get their default, and a secret sent as
    /// `********` keeps the stored one.
    #[serde(default)]
    #[schema(required = false)]
    pub settings: Value,
    #[serde(default)]
    #[schema(required = false)]
    pub tags: Vec<i64>,
}

fn yes() -> bool {
    true
}

/// A stored list with what the shared code needs of it.
#[derive(Debug, Clone)]
pub struct Stored {
    pub row: list::Model,
    pub tags: Vec<i64>,
    pub status: Option<status::Model>,
}

impl Stored {
    /// Whether it is left alone for now because of failures.
    pub fn blocked(&self, now: DateTime<Utc>) -> bool {
        self.status.as_ref().and_then(|s| s.disabled_till).is_some_and(|till| till > now)
    }

    pub fn last_sync(&self) -> Option<DateTime<Utc>> {
        self.status.as_ref().and_then(|s| s.last_sync)
    }

    pub fn view(&self, kind: Option<&Implementation>) -> ListView {
        let (settings, name, list_type, min) = match kind {
            Some(kind) => (
                fields::masked(&(kind.fields)(), &self.row.settings),
                kind.name,
                kind.list_type,
                kind.min_refresh,
            ),
            None => (Value::Object(Default::default()), "", ListType::Other, Duration::ZERO),
        };
        let status = self.status.as_ref();
        ListView {
            id: self.row.id,
            name: self.row.name.clone(),
            media_type: self.row.media_type.clone(),
            implementation: self.row.implementation.clone(),
            implementation_name: if name.is_empty() {
                self.row.implementation.clone()
            } else {
                name.to_string()
            },
            list_type,
            enabled: self.row.enabled,
            enable_auto: self.row.enable_auto,
            monitor: self.row.monitor.clone(),
            search_on_add: self.row.search_on_add,
            root_folder_id: self.row.root_folder_id,
            profile_id: self.row.profile_id,
            version_data: self.row.version_data.clone(),
            list_order: self.row.list_order,
            min_refresh_interval: min.as_secs(),
            settings,
            tags: self.tags.clone(),
            health: Health {
                last_sync: status.and_then(|s| s.last_sync),
                failing_since: status.filter(|s| s.escalation_level > 0).and_then(|s| s.initial_failure),
                last_failure: status.and_then(|s| s.most_recent_failure),
                disabled_till: status.and_then(|s| s.disabled_till),
                last_error: status.filter(|s| s.escalation_level > 0).and_then(|s| s.last_error.clone()),
                incomplete: status.and_then(|s| s.incomplete.clone()),
            },
            created_at: self.row.created_at,
            updated_at: self.row.updated_at,
        }
    }
}

/// A checked input: what is stored.
#[derive(Debug, Clone)]
pub struct Checked {
    pub name: String,
    pub settings: Value,
    pub monitor: String,
    pub version_data: Value,
}

/// Checks the settings against the fields of their kind and the kind's own rules.
pub fn check_settings(
    kind: &Implementation,
    fields: &[Field],
    given: &Value,
    stored: Option<&Value>,
) -> Result<Value> {
    let settings = fields::complete(fields, given, stored)
        .map_err(|problems| Error::invalid(format!("the settings were not accepted: {problems}")))?;
    let problems = (kind.source)().validate(&settings);
    if !problems.is_empty() {
        let said: Vec<String> =
            problems.iter().map(|(field, message)| format!("{field} {message}")).collect();
        return Err(Error::invalid(format!("the settings were not accepted: {}", said.join("; "))));
    }
    Ok(settings)
}

/// The settings that hold a list's sign-in and change when it is renewed.
const SIGN_IN: [&str; 3] = ["accessToken", "refreshToken", "expires"];

#[derive(Debug, Clone)]
pub struct Store {
    db: Db,
}

impl Store {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn all(&self) -> Result<Vec<Stored>> {
        let rows = list::Entity::find()
            .order_by_asc(list::Column::ListOrder)
            .order_by_asc(list::Column::Id)
            .all(self.db.conn())
            .await?;
        let statuses = status::Entity::find().all(self.db.conn()).await?;
        let links = mediarr_core::entity::tag_link::Entity::find()
            .filter(mediarr_core::entity::tag_link::Column::ResourceKind.eq(TAG_KIND))
            .all(self.db.conn())
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let id = row.id;
                Stored {
                    tags: links.iter().filter(|l| l.resource_id == id).map(|l| l.tag_id).collect(),
                    status: statuses.iter().find(|s| s.list_id == id).cloned(),
                    row,
                }
            })
            .collect())
    }

    pub async fn get(&self, id: i64) -> Result<Stored> {
        self.all()
            .await?
            .into_iter()
            .find(|c| c.row.id == id)
            .ok_or_else(|| Error::not_found(format!("import list {id}")))
    }

    pub async fn create(&self, input: &ListInput, kind: &Implementation, checked: Checked) -> Result<i64> {
        let now = mediarr_db::now();
        let name_key = checked.name.to_lowercase();
        let (implementation, order) = (kind.id.to_string(), kind.list_type as i32);
        let input = input.clone();
        self.db
            .write(|txn| {
                let (checked, name_key, implementation, input) =
                    (checked.clone(), name_key.clone(), implementation.clone(), input.clone());
                async move {
                    let taken =
                        list::Entity::find().filter(list::Column::NameKey.eq(&name_key)).one(&*txn).await?;
                    if taken.is_some() {
                        return Err(Error::Conflict(format!(
                            "an import list is already named {}",
                            checked.name
                        )));
                    }
                    let row = list::ActiveModel {
                        media_type: Set(input.media_type.clone()),
                        name: Set(checked.name),
                        name_key: Set(name_key),
                        implementation: Set(implementation),
                        enabled: Set(input.enabled),
                        enable_auto: Set(input.enable_auto),
                        monitor: Set(checked.monitor),
                        search_on_add: Set(input.search_on_add),
                        root_folder_id: Set(input.root_folder_id),
                        profile_id: Set(input.profile_id),
                        version_data: Set(checked.version_data),
                        list_order: Set(order),
                        settings: Set(checked.settings),
                        created_at: Set(now),
                        updated_at: Set(now),
                        ..Default::default()
                    }
                    .insert(&*txn)
                    .await?;
                    replace_links(&txn, TAG_KIND, row.id, &input.tags).await?;
                    Ok::<_, Error>(row.id)
                }
            })
            .await
    }

    /// Changes a list. With other settings it is another list: what is stored of its titles is
    /// forgotten, and it counts as not read yet.
    ///
    /// `before` is the settings as they were when the change was made: a sign-in that was
    /// renewed since then, and that the change leaves alone, stays as it is now.
    pub async fn update(&self, id: i64, input: &ListInput, checked: Checked, before: &Value) -> Result<()> {
        let now = mediarr_db::now();
        let input = input.clone();
        self.db
            .write(|txn| {
                let (mut checked, input, before) = (checked.clone(), input.clone(), before.clone());
                async move {
                    let row = list::Entity::find_by_id(id)
                        .one(&*txn)
                        .await?
                        .ok_or_else(|| Error::not_found(format!("import list {id}")))?;
                    if row.implementation != input.implementation {
                        return Err(Error::invalid(
                            "the kind of an import list cannot be changed; add a new one instead",
                        ));
                    }
                    if row.media_type != input.media_type {
                        return Err(Error::invalid(
                            "the media type of an import list cannot be changed; add a new one instead",
                        ));
                    }
                    let name_key = checked.name.to_lowercase();
                    let taken = list::Entity::find()
                        .filter(list::Column::NameKey.eq(&name_key))
                        .filter(list::Column::Id.ne(id))
                        .one(&*txn)
                        .await?;
                    if taken.is_some() {
                        return Err(Error::Conflict(format!(
                            "an import list is already named {}",
                            checked.name
                        )));
                    }
                    if checked.settings["refreshToken"] == before["refreshToken"]
                        && row.settings["refreshToken"] != before["refreshToken"]
                        && let Some(map) = checked.settings.as_object_mut()
                    {
                        for key in SIGN_IN {
                            map.insert(key.into(), row.settings[key].clone());
                        }
                    }
                    if !same_reading(&checked.settings, &row.settings) {
                        item::Entity::delete_many().filter(item::Column::ListId.eq(id)).exec(&*txn).await?;
                        status::Entity::update_many()
                            .col_expr(status::Column::LastSync, Expr::value(None::<DateTime<Utc>>))
                            .col_expr(status::Column::Incomplete, Expr::value(None::<String>))
                            .filter(status::Column::ListId.eq(id))
                            .exec(&*txn)
                            .await?;
                    }
                    let mut active: list::ActiveModel = row.into();
                    active.name = Set(checked.name);
                    active.name_key = Set(name_key);
                    active.enabled = Set(input.enabled);
                    active.enable_auto = Set(input.enable_auto);
                    active.monitor = Set(checked.monitor);
                    active.search_on_add = Set(input.search_on_add);
                    active.root_folder_id = Set(input.root_folder_id);
                    active.profile_id = Set(input.profile_id);
                    active.version_data = Set(checked.version_data);
                    active.settings = Set(checked.settings);
                    active.updated_at = Set(now);
                    active.update(&*txn).await?;
                    replace_links(&txn, TAG_KIND, id, &input.tags).await?;
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    /// The settings of the list's sign-in as they are now.
    pub async fn tokens(&self, id: i64) -> Result<Option<Map<String, Value>>> {
        let row = list::Entity::find_by_id(id).one(self.db.conn()).await?;
        Ok(row.map(|row| {
            SIGN_IN
                .iter()
                .filter_map(|key| Some((key.to_string(), row.settings.get(*key)?.clone())))
                .collect()
        }))
    }

    /// Stores what the renewal of the list's sign-in gave, leaving all else as it is. `spent`
    /// is the renewal token it was made with: when the list holds another one by now, it was
    /// signed in anew and keeps that. Says whether the tokens were stored.
    pub async fn put_tokens(&self, id: i64, spent: &str, tokens: &Map<String, Value>) -> Result<bool> {
        self.db
            .write(|txn| {
                let (spent, tokens) = (spent.to_string(), tokens.clone());
                async move {
                    let Some(row) = list::Entity::find_by_id(id).one(&*txn).await? else { return Ok(false) };
                    let mut settings = row.settings.clone();
                    let Some(map) = settings.as_object_mut() else { return Ok(false) };
                    if map.get("refreshToken").and_then(Value::as_str) != Some(spent.as_str()) {
                        return Ok(false);
                    }
                    map.extend(tokens);
                    let mut active: list::ActiveModel = row.into();
                    active.settings = Set(settings);
                    active.update(&*txn).await?;
                    Ok::<_, Error>(true)
                }
            })
            .await
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.db
            .write(|txn| async move {
                let gone = list::Entity::delete_by_id(id).exec(&*txn).await?;
                if gone.rows_affected == 0 {
                    return Err(Error::not_found(format!("import list {id}")));
                }
                status::Entity::delete_by_id(id).exec(&*txn).await?;
                item::Entity::delete_many().filter(item::Column::ListId.eq(id)).exec(&*txn).await?;
                replace_links(&txn, TAG_KIND, id, &[]).await?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Records that the list answered, without its titles being stored (a test).
    pub async fn record_success(&self, id: i64) -> Result<()> {
        self.db
            .write(|txn| async move {
                let row = answered(&*txn, id).await?;
                put_status(&*txn, row).await
            })
            .await
    }

    /// Records that the list failed, and how long it is to be left alone: `retry` when the
    /// service said so, else by how long it has been failing.
    pub async fn record_failure(
        &self,
        id: i64,
        error: &str,
        retry: Option<Duration>,
        started_at: DateTime<Utc>,
    ) -> Result<()> {
        let now = mediarr_db::now();
        let before = status::Entity::find_by_id(id).one(self.db.conn()).await?;
        let (mut level, mut initial) = match &before {
            Some(s) => (s.escalation_level, s.initial_failure),
            None => (0, None),
        };
        let mut escalate = true;
        if level == 0 {
            initial = Some(now);
            level = 1;
            escalate = false;
        }
        let in_grace = initial.is_some_and(|i| i + Span::seconds(GRACE) > now);
        // Right after the start, services may still be coming up too.
        let starting = started_at + Span::minutes(15) > now;
        if escalate && !in_grace && !starting {
            level = (level + 1).min(BACK_OFF.len() as i32 - 1);
        }
        let mut disabled_till = (!in_grace).then(|| now + Span::seconds(BACK_OFF[level as usize]));
        if starting && let Some(till) = disabled_till {
            disabled_till = Some(till.min(now + Span::seconds(BACK_OFF[2])));
        }
        if let Some(retry) = retry {
            let wanted = now + Span::seconds(retry.as_secs().min(24 * 3600) as i64);
            disabled_till = Some(disabled_till.map_or(wanted, |till| till.max(wanted)));
        }
        let row = status::ActiveModel {
            list_id: Set(id),
            initial_failure: Set(initial),
            most_recent_failure: Set(Some(now)),
            escalation_level: Set(level),
            disabled_till: Set(disabled_till),
            last_error: Set(Some(error.chars().take(2000).collect())),
            last_sync: Set(before.as_ref().and_then(|s| s.last_sync)),
            incomplete: Set(before.and_then(|s| s.incomplete)),
        };
        put_status(self.db.conn(), row).await
    }

    /// Makes what the list returned the titles stored for it and records that it was read,
    /// with why the titles are not all it holds, when they are not. Nothing is stored, and
    /// the answer is false, when the list was changed or deleted while it was read: the
    /// titles are not those of the list as it is now.
    pub async fn put_reading(
        &self,
        list: &Stored,
        items: &[ListItem],
        incomplete: Option<String>,
    ) -> Result<bool> {
        let (list_id, media_type, read_as) = (list.row.id, &list.row.media_type, list.row.updated_at);
        let items = items.to_vec();
        self.db
            .write(|txn| {
                let (media_type, items, incomplete) = (media_type.clone(), items.clone(), incomplete.clone());
                async move {
                    let row = list::Entity::find_by_id(list_id).one(&*txn).await?;
                    if row.is_none_or(|row| row.updated_at != read_as) {
                        return Ok(false);
                    }
                    item::Entity::delete_many().filter(item::Column::ListId.eq(list_id)).exec(&*txn).await?;
                    for chunk in items.chunks(200) {
                        let rows = chunk.iter().map(|i| item::ActiveModel {
                            list_id: Set(list_id),
                            media_type: Set(media_type.clone()),
                            links: Set(serde_json::to_value(i.links()).unwrap_or_default()),
                            title: Set(i.title.clone()),
                            year: Set(i.year),
                            parts: Set((!i.parts.is_empty()).then(|| serde_json::json!(i.parts))),
                            asked_at: Set(i.asked_at),
                            asked_without: Set(
                                (!i.asked_without.is_empty()).then(|| serde_json::json!(i.asked_without))
                            ),
                            ..Default::default()
                        });
                        item::Entity::insert_many(rows).exec_without_returning(&*txn).await?;
                    }
                    let mut status = answered(&*txn, list_id).await?;
                    status.last_sync = Set(Some(mediarr_db::now()));
                    status.incomplete = Set(incomplete);
                    put_status(&*txn, status).await?;
                    Ok::<_, Error>(true)
                }
            })
            .await
    }

    /// Whether a list has had its say about this album of the library.
    pub async fn album_asked(&self, item_id: i64) -> Result<bool> {
        Ok(asked_album::Entity::find_by_id(item_id).one(self.db.conn()).await?.is_some())
    }

    pub async fn set_album_asked(&self, item_id: i64) -> Result<()> {
        asked_album::Entity::insert(asked_album::ActiveModel { item_id: Set(item_id) })
            .on_conflict(OnConflict::column(asked_album::Column::ItemId).do_nothing().to_owned())
            .exec_without_returning(self.db.conn())
            .await?;
        Ok(())
    }

    /// Every stored title of the lists, by list.
    pub async fn items(&self) -> Result<Vec<item::Model>> {
        Ok(item::Entity::find().order_by_asc(item::Column::Id).all(self.db.conn()).await?)
    }

    pub async fn items_of(&self, list_id: i64) -> Result<Vec<item::Model>> {
        Ok(item::Entity::find()
            .filter(item::Column::ListId.eq(list_id))
            .order_by_asc(item::Column::Id)
            .all(self.db.conn())
            .await?)
    }
}

/// The status of a list that has just answered: one step back from being left alone.
async fn answered(db: &impl ConnectionTrait, id: i64) -> Result<status::ActiveModel> {
    let before = status::Entity::find_by_id(id).one(db).await?;
    let mut level = before.as_ref().map(|s| s.escalation_level).unwrap_or(0);
    let mut error = before.as_ref().and_then(|s| s.last_error.clone());
    let mut till = before.as_ref().and_then(|s| s.disabled_till);
    if level > 0 {
        level -= 1;
        till = None;
        if level == 0 {
            error = None;
        }
    }
    Ok(status::ActiveModel {
        list_id: Set(id),
        initial_failure: Set(before.as_ref().and_then(|s| s.initial_failure)),
        most_recent_failure: Set(before.as_ref().and_then(|s| s.most_recent_failure)),
        escalation_level: Set(level),
        disabled_till: Set(till),
        last_error: Set(error),
        last_sync: Set(before.as_ref().and_then(|s| s.last_sync)),
        incomplete: Set(before.and_then(|s| s.incomplete)),
    })
}

async fn put_status(db: &impl ConnectionTrait, row: status::ActiveModel) -> Result<()> {
    status::Entity::insert(row)
        .on_conflict(
            OnConflict::column(status::Column::ListId)
                .update_columns([
                    status::Column::InitialFailure,
                    status::Column::MostRecentFailure,
                    status::Column::EscalationLevel,
                    status::Column::DisabledTill,
                    status::Column::LastError,
                    status::Column::LastSync,
                    status::Column::Incomplete,
                ])
                .to_owned(),
        )
        .exec_without_returning(db)
        .await?;
    Ok(())
}

/// Whether two states of a list's settings read the same titles. When a sign-in runs out has
/// no part in it.
fn same_reading(a: &Value, b: &Value) -> bool {
    let but_expiry = |settings: &Value| {
        let mut map = settings.as_object().cloned().unwrap_or_default();
        map.remove("expires");
        map
    };
    but_expiry(a) == but_expiry(b)
}

/// A stored list of texts; none when nothing is stored.
pub fn strings_of(value: Option<Value>) -> Vec<String> {
    value.and_then(|value| serde_json::from_value(value).ok()).unwrap_or_default()
}

/// The identifiers of a stored item or exclusion, by provider.
pub fn links_of(value: &Value) -> HashMap<String, String> {
    value
        .as_object()
        .map(|m| m.iter().filter_map(|(k, v)| v.as_str().map(|v| (k.clone(), v.to_string()))).collect())
        .unwrap_or_default()
}
