//! The download clients the user set up, and how each has been doing.
//!
//! A client that keeps failing is left alone for a while, longer each time, as upstream does
//! (`ProviderStatusServiceBase`, `DownloadClientStatusService`): after a first failure it
//! is still used, from the next it is skipped for one minute, then five, fifteen, thirty and
//! at most sixty. A success takes it one step back; a passed test of its settings, and saving
//! them, end it.

use chrono::{DateTime, Duration, Utc};
use mediarr_core::tags::replace_links;
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::OnConflict;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::Value;

use crate::clients::ClientKind;
use crate::entity::{client, client_status};
use crate::error::{Error, Result};
use crate::fields::{self, Field, Scope};
use crate::model::Protocol;

/// The kind tags of download clients are linked under.
pub const TAG_KIND: &str = "downloadClient";

/// Seconds a client is left alone at each level of failure.
pub(crate) const BACK_OFF: [i64; 6] = [0, 60, 5 * 60, 15 * 60, 30 * 60, 60 * 60];

/// How long after a first failure further failures do not yet raise the level.
const GRACE: i64 = 5 * 60;

/// A kind of download client, as the interface offers it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadClientKind {
    /// Stored with every client of this kind.
    pub id: String,
    pub name: String,
    pub protocol: Protocol,
    pub description: String,
    /// The client's own site.
    pub info_url: String,
    pub fields: Vec<Field>,
    /// The media types per-media-type fields have a value for, and other grabs.
    pub scopes: Vec<Scope>,
    /// Something to know before choosing this kind of client, shown on its form.
    #[schema(required = true)]
    pub message: Option<ProviderMessage>,
}

/// How much a provider's message matters (upstream's `ProviderMessageType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ProviderMessageType {
    Info,
    Warning,
    Error,
}

/// Something to know about a kind of provider before using it (upstream's `ProviderMessage`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProviderMessage {
    pub message: String,
    #[serde(rename = "type")]
    pub kind: ProviderMessageType,
}

impl ProviderMessage {
    pub fn new(message: impl Into<String>, kind: ProviderMessageType) -> Self {
        Self { message: message.into(), kind }
    }
}

/// What upstream tells about a kind of client, where it holds for Mediarr too.
fn message_of(id: &str) -> Option<ProviderMessage> {
    match id {
        "torrent_download_station" | "usenet_download_station" => Some(ProviderMessage::new(
            "Mediarr cannot sign in to Download Station when two-factor authentication is on for the DSM account.",
            ProviderMessageType::Warning,
        )),
        "utorrent" => Some(ProviderMessage::new(
            "uTorrent has a history of including cryptominers, malware and ads; a different client is strongly recommended.",
            ProviderMessageType::Warning,
        )),
        "flood" => Some(ProviderMessage::new(
            "Flood removes torrents once they are done seeding only when Mediarr is set to remove completed downloads; the seed goals are those of the indexers.",
            ProviderMessageType::Info,
        )),
        _ => None,
    }
}

impl DownloadClientKind {
    pub fn of(kind: &ClientKind, scopes: &[Scope]) -> Self {
        Self {
            id: kind.id.into(),
            name: kind.name.into(),
            protocol: kind.protocol,
            description: kind.description.into(),
            info_url: kind.info_url.into(),
            fields: (kind.fields)(scopes),
            scopes: scopes.to_vec(),
            message: message_of(kind.id),
        }
    }
}

/// How a client has been doing.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadClientHealth {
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
}

/// A download client, as the API gives it out: secrets masked.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadClientView {
    pub id: i64,
    pub name: String,
    /// The kind's id.
    pub implementation: String,
    /// The kind's name.
    pub implementation_name: String,
    pub protocol: Protocol,
    pub enable: bool,
    /// 1 to 50; clients with a lower number are used first, those with the same take turns.
    pub priority: i32,
    /// Remove downloads from the client once they are imported and done seeding.
    pub remove_completed_downloads: bool,
    /// Remove failed downloads from the client.
    pub remove_failed_downloads: bool,
    /// The settings, with every secret that is set shown as `********`.
    pub settings: Value,
    pub tags: Vec<i64>,
    pub health: DownloadClientHealth,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// How the tags of a bulk change apply to each client's tags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = DownloadClientTagChange)]
pub enum TagChange {
    #[default]
    Add,
    Remove,
    Replace,
}

/// A change to several download clients: what is left out stays as it is.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClientBulkChange {
    pub ids: Vec<i64>,
    #[serde(default)]
    pub enable: Option<bool>,
    #[serde(default)]
    #[schema(minimum = 1, maximum = 50)]
    pub priority: Option<i32>,
    #[serde(default)]
    pub remove_completed_downloads: Option<bool>,
    #[serde(default)]
    pub remove_failed_downloads: Option<bool>,
    #[serde(default)]
    pub tags: Option<Vec<i64>>,
    #[serde(default)]
    pub apply_tags: TagChange,
}

/// A download client as it is added or changed.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DownloadClientInput {
    pub name: String,
    /// The kind's id, for example `qbittorrent`. Cannot be changed later.
    pub implementation: String,
    #[serde(default = "yes")]
    #[schema(required = false)]
    pub enable: bool,
    #[serde(default = "one")]
    #[schema(required = false)]
    pub priority: i32,
    #[serde(default = "yes")]
    #[schema(required = false)]
    pub remove_completed_downloads: bool,
    #[serde(default = "yes")]
    #[schema(required = false)]
    pub remove_failed_downloads: bool,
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

fn one() -> i32 {
    1
}

/// A stored client with what the shared code needs of it.
#[derive(Debug, Clone)]
pub struct Stored {
    pub row: client::Model,
    pub tags: Vec<i64>,
    pub status: Option<client_status::Model>,
}

impl Stored {
    pub fn protocol(&self) -> Protocol {
        Protocol::parse(&self.row.protocol).unwrap_or(Protocol::Torrent)
    }

    /// Whether it is left alone for now because of failures.
    pub fn blocked(&self, now: DateTime<Utc>) -> bool {
        self.status.as_ref().and_then(|s| s.disabled_till).is_some_and(|till| till > now)
    }

    pub fn view(&self, kind: Option<&ClientKind>, scopes: &[Scope]) -> DownloadClientView {
        let settings = match kind {
            Some(kind) => fields::masked(&(kind.fields)(scopes), &self.row.settings),
            None => Value::Object(Default::default()),
        };
        let status = self.status.as_ref();
        DownloadClientView {
            id: self.row.id,
            name: self.row.name.clone(),
            implementation: self.row.implementation.clone(),
            implementation_name: kind
                .map(|k| k.name.to_string())
                .unwrap_or_else(|| self.row.implementation.clone()),
            protocol: self.protocol(),
            enable: self.row.enable,
            priority: self.row.priority,
            remove_completed_downloads: self.row.remove_completed_downloads,
            remove_failed_downloads: self.row.remove_failed_downloads,
            settings,
            tags: self.tags.clone(),
            health: DownloadClientHealth {
                failing_since: status.filter(|s| s.escalation_level > 0).and_then(|s| s.initial_failure),
                last_failure: status.and_then(|s| s.most_recent_failure),
                disabled_till: status.and_then(|s| s.disabled_till),
                last_error: status.filter(|s| s.escalation_level > 0).and_then(|s| s.last_error.clone()),
            },
            created_at: self.row.created_at,
            updated_at: self.row.updated_at,
        }
    }
}

/// A checked input: the name as stored and the complete settings.
#[derive(Debug, Clone)]
pub struct Checked {
    pub name: String,
    pub settings: Value,
}

/// Checks an input against its kind. `stored` is the client being changed, whose secrets
/// are kept where `********` is sent.
pub fn check(
    input: &DownloadClientInput,
    kind: &ClientKind,
    scopes: &[Scope],
    stored: Option<&Value>,
) -> Result<Checked> {
    let name = mediarr_core::text::required("the name of a download client", &input.name, 200)?;
    if !(1..=50).contains(&input.priority) {
        return Err(Error::invalid("the priority of a download client is 1 to 50"));
    }
    let fields = (kind.fields)(scopes);
    let settings = fields::complete(&fields, &input.settings, stored)
        .map_err(|problems| Error::invalid(format!("the settings were not accepted: {problems}")))?;
    Ok(Checked { name, settings })
}

#[derive(Debug, Clone)]
pub struct Store {
    db: Db,
}

impl Store {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn all(&self) -> Result<Vec<Stored>> {
        let rows = client::Entity::find()
            .order_by_asc(client::Column::Priority)
            .order_by_asc(client::Column::Id)
            .all(self.db.conn())
            .await?;
        let statuses = client_status::Entity::find().all(self.db.conn()).await?;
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
                    status: statuses.iter().find(|s| s.client_id == id).cloned(),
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
            .ok_or_else(|| Error::not_found(format!("download client {id}")))
    }

    pub async fn create(
        &self,
        input: &DownloadClientInput,
        kind: &ClientKind,
        checked: Checked,
    ) -> Result<i64> {
        let now = mediarr_db::now();
        let name_key = checked.name.to_lowercase();
        let protocol = kind.protocol.as_str().to_string();
        let implementation = kind.id.to_string();
        let input = input.clone();
        self.db
            .write(|txn| {
                let (checked, name_key, protocol, implementation, input) = (
                    checked.clone(),
                    name_key.clone(),
                    protocol.clone(),
                    implementation.clone(),
                    input.clone(),
                );
                async move {
                    let taken = client::Entity::find()
                        .filter(client::Column::NameKey.eq(&name_key))
                        .one(&*txn)
                        .await?;
                    if taken.is_some() {
                        return Err(Error::Conflict(format!(
                            "a download client is already named {}",
                            checked.name
                        )));
                    }
                    let row = client::ActiveModel {
                        name: Set(checked.name),
                        name_key: Set(name_key),
                        implementation: Set(implementation),
                        protocol: Set(protocol),
                        enable: Set(input.enable),
                        priority: Set(input.priority),
                        remove_completed_downloads: Set(input.remove_completed_downloads),
                        remove_failed_downloads: Set(input.remove_failed_downloads),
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

    pub async fn update(&self, id: i64, input: &DownloadClientInput, checked: Checked) -> Result<()> {
        let now = mediarr_db::now();
        let input = input.clone();
        self.db
            .write(|txn| {
                let (checked, input) = (checked.clone(), input.clone());
                async move {
                    let row = client::Entity::find_by_id(id)
                        .one(&*txn)
                        .await?
                        .ok_or_else(|| Error::not_found(format!("download client {id}")))?;
                    if row.implementation != input.implementation {
                        return Err(Error::invalid(
                            "the kind of a download client cannot be changed; add a new one instead",
                        ));
                    }
                    let name_key = checked.name.to_lowercase();
                    let taken = client::Entity::find()
                        .filter(client::Column::NameKey.eq(&name_key))
                        .filter(client::Column::Id.ne(id))
                        .one(&*txn)
                        .await?;
                    if taken.is_some() {
                        return Err(Error::Conflict(format!(
                            "a download client is already named {}",
                            checked.name
                        )));
                    }
                    let mut active: client::ActiveModel = row.into();
                    active.name = Set(checked.name);
                    active.name_key = Set(name_key);
                    active.enable = Set(input.enable);
                    active.priority = Set(input.priority);
                    active.remove_completed_downloads = Set(input.remove_completed_downloads);
                    active.remove_failed_downloads = Set(input.remove_failed_downloads);
                    active.settings = Set(checked.settings);
                    active.updated_at = Set(now);
                    active.update(&*txn).await?;
                    // Whoever saves it has seen to it: it is asked again at once.
                    client_status::Entity::delete_by_id(id).exec(&*txn).await?;
                    replace_links(&txn, TAG_KIND, id, &input.tags).await?;
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    /// Changes several clients in one write: each `(id, tags)` gets the switches of `change`
    /// that are given and these tags. Nothing changes unless every client is there.
    pub async fn bulk_update(&self, rows: Vec<(i64, Vec<i64>)>, change: &ClientBulkChange) -> Result<()> {
        let now = mediarr_db::now();
        let change = change.clone();
        self.db
            .write(|txn| {
                let (rows, change) = (rows.clone(), change.clone());
                async move {
                    for (id, tags) in rows {
                        let row = client::Entity::find_by_id(id)
                            .one(&*txn)
                            .await?
                            .ok_or_else(|| Error::not_found(format!("download client {id}")))?;
                        let mut active: client::ActiveModel = row.into();
                        if let Some(enable) = change.enable {
                            active.enable = Set(enable);
                        }
                        if let Some(priority) = change.priority {
                            active.priority = Set(priority);
                        }
                        if let Some(remove) = change.remove_completed_downloads {
                            active.remove_completed_downloads = Set(remove);
                        }
                        if let Some(remove) = change.remove_failed_downloads {
                            active.remove_failed_downloads = Set(remove);
                        }
                        active.updated_at = Set(now);
                        active.update(&*txn).await?;
                        replace_links(&txn, TAG_KIND, id, &tags).await?;
                    }
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.delete_many(&[id]).await
    }

    /// Deletes clients, their standing and tags, and forgets them in grabs: all or none.
    pub async fn delete_many(&self, ids: &[i64]) -> Result<()> {
        let ids = ids.to_vec();
        self.db
            .write(|txn| {
                let ids = ids.clone();
                async move {
                    for id in ids {
                        let gone = client::Entity::delete_by_id(id).exec(&*txn).await?;
                        if gone.rows_affected == 0 {
                            return Err(Error::not_found(format!("download client {id}")));
                        }
                        client_status::Entity::delete_by_id(id).exec(&*txn).await?;
                        replace_links(&txn, TAG_KIND, id, &[]).await?;
                        crate::entity::grab::Entity::update_many()
                            .col_expr(
                                crate::entity::grab::Column::ClientId,
                                mediarr_db::sea_orm::sea_query::Expr::value(Option::<i64>::None),
                            )
                            .filter(crate::entity::grab::Column::ClientId.eq(id))
                            .exec(&*txn)
                            .await?;
                    }
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    /// Forgets how the client has been failing; whether there was anything to forget.
    pub async fn clear_status(&self, id: i64) -> Result<bool> {
        Ok(client_status::Entity::delete_by_id(id).exec(self.db.conn()).await?.rows_affected > 0)
    }

    /// Records that the client answered: one step back from being left alone.
    pub async fn record_success(&self, id: i64) -> Result<bool> {
        let Some(status) = client_status::Entity::find_by_id(id).one(self.db.conn()).await? else {
            return Ok(false);
        };
        if status.escalation_level == 0 {
            return Ok(false);
        }
        let mut active: client_status::ActiveModel = status.into();
        let level = active.escalation_level.clone().unwrap() - 1;
        active.escalation_level = Set(level);
        active.disabled_till = Set(None);
        if level == 0 {
            active.last_error = Set(None);
        }
        active.update(self.db.conn()).await?;
        Ok(true)
    }

    /// Records that the client failed, and how long it is to be left alone.
    pub async fn record_failure(&self, id: i64, error: &str, started_at: DateTime<Utc>) -> Result<()> {
        let now = mediarr_db::now();
        let before = client_status::Entity::find_by_id(id).one(self.db.conn()).await?;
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
        let in_grace = initial.is_some_and(|i| i + Duration::seconds(GRACE) > now);
        // Right after the start, clients may still be starting too.
        let starting = started_at + Duration::minutes(15) > now;
        if escalate && !in_grace && !starting {
            level = (level + 1).min(BACK_OFF.len() as i32 - 1);
        }
        let mut disabled_till = (!in_grace).then(|| now + Duration::seconds(BACK_OFF[level as usize]));
        if starting && let Some(till) = disabled_till {
            disabled_till = Some(till.min(now + Duration::seconds(BACK_OFF[2])));
        }
        let row = client_status::ActiveModel {
            client_id: Set(id),
            initial_failure: Set(initial),
            most_recent_failure: Set(Some(now)),
            escalation_level: Set(level),
            disabled_till: Set(disabled_till),
            last_error: Set(Some(error.chars().take(2000).collect())),
        };
        client_status::Entity::insert(row)
            .on_conflict(
                OnConflict::column(client_status::Column::ClientId)
                    .update_columns([
                        client_status::Column::InitialFailure,
                        client_status::Column::MostRecentFailure,
                        client_status::Column::EscalationLevel,
                        client_status::Column::DisabledTill,
                        client_status::Column::LastError,
                    ])
                    .to_owned(),
            )
            .exec_without_returning(self.db.conn())
            .await?;
        Ok(())
    }
}
