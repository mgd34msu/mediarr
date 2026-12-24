//! The notifications the user set up, and how each has been doing.
//!
//! A notification that keeps failing is left alone for a while, longer each time, as upstream
//! does (`ProviderStatusServiceBase`, `NotificationStatusService`): after a first failure it
//! is still used, from the next it is skipped for one minute, then five, fifteen, thirty and
//! at most sixty. A success takes it one step back.

use chrono::{DateTime, Duration, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::OnConflict;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde_json::Value;

use crate::entity::{notification, status};
use crate::error::{Error, Result};
use crate::model::Renewal;
use crate::types::{StatusView, Triggers, View};

/// Seconds a notification is left alone at each level of failure.
const BACK_OFF: [i64; 6] = [0, 60, 5 * 60, 15 * 60, 30 * 60, 60 * 60];

/// How long after a first failure further failures do not yet raise the level.
const GRACE: i64 = 5 * 60;

/// A notification with its standing.
#[derive(Debug, Clone)]
pub struct Stored {
    pub row: notification::Model,
    pub status: Option<status::Model>,
}

impl Stored {
    pub fn triggers(&self) -> Triggers {
        let r = &self.row;
        Triggers {
            on_grab: r.on_grab,
            on_download: r.on_download,
            on_upgrade: r.on_upgrade,
            on_rename: r.on_rename,
            on_title_added: r.on_title_added,
            on_title_delete: r.on_title_delete,
            on_file_delete: r.on_file_delete,
            on_file_delete_for_upgrade: r.on_file_delete_for_upgrade,
            on_health_issue: r.on_health_issue,
            include_health_warnings: r.include_health_warnings,
            on_health_restored: r.on_health_restored,
            on_application_update: r.on_application_update,
            on_manual_interaction_required: r.on_manual_interaction_required,
            on_import_complete: r.on_import_complete,
            on_subtitle_download: r.on_subtitle_download,
            on_item_delete: r.on_item_delete,
            on_retag: r.on_retag,
            on_download_failure: r.on_download_failure,
            on_import_failure: r.on_import_failure,
            on_maintenance: r.on_maintenance,
            on_request: r.on_request,
            request_types: r
                .request_types
                .clone()
                .and_then(|v| serde_json::from_value(v).ok())
                .unwrap_or_default(),
        }
    }

    pub fn tags(&self) -> Vec<i64> {
        self.row.tags.as_array().map(|a| a.iter().filter_map(Value::as_i64).collect()).unwrap_or_default()
    }

    /// The media types it is told about; empty for every one.
    pub fn media_types(&self) -> Vec<String> {
        self.row.media_types.clone().and_then(|v| serde_json::from_value(v).ok()).unwrap_or_default()
    }

    /// Whether it is being left alone because it keeps failing.
    pub fn blocked(&self, now: DateTime<Utc>) -> bool {
        self.status.as_ref().and_then(|s| s.disabled_till).is_some_and(|till| till > now)
    }

    pub fn view(&self, implementation_name: &str, settings: Value) -> View {
        let failed = |s: &&status::Model| s.escalation_level > 0 || s.last_error.is_some();
        let status = self.status.as_ref().filter(failed).map(|s| StatusView {
            failing_since: s.initial_failure,
            last_failure: s.most_recent_failure,
            disabled_till: s.disabled_till,
            last_error: s.last_error.clone(),
        });
        let triggers = self.triggers();
        View {
            id: self.row.id,
            name: self.row.name.clone(),
            implementation: self.row.implementation.clone(),
            implementation_name: implementation_name.to_string(),
            settings,
            enabled: triggers.any(),
            triggers,
            tags: self.tags(),
            media_types: self.media_types(),
            status,
            created_at: self.row.created_at,
            updated_at: self.row.updated_at,
        }
    }
}

/// Settings and name that were checked.
#[derive(Debug, Clone)]
pub struct Checked {
    pub name: String,
    pub implementation: String,
    pub settings: Value,
    pub triggers: Triggers,
    pub tags: Vec<i64>,
    pub media_types: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct Store {
    db: Db,
}

fn fill(active: &mut notification::ActiveModel, checked: &Checked) {
    let t = &checked.triggers;
    active.settings = Set(checked.settings.clone());
    active.on_grab = Set(t.on_grab);
    active.on_download = Set(t.on_download);
    active.on_upgrade = Set(t.on_upgrade);
    active.on_rename = Set(t.on_rename);
    active.on_title_added = Set(t.on_title_added);
    active.on_title_delete = Set(t.on_title_delete);
    active.on_file_delete = Set(t.on_file_delete);
    active.on_file_delete_for_upgrade = Set(t.on_file_delete_for_upgrade);
    active.on_health_issue = Set(t.on_health_issue);
    active.include_health_warnings = Set(t.include_health_warnings);
    active.on_health_restored = Set(t.on_health_restored);
    active.on_application_update = Set(t.on_application_update);
    active.on_manual_interaction_required = Set(t.on_manual_interaction_required);
    active.on_import_complete = Set(t.on_import_complete);
    active.on_subtitle_download = Set(t.on_subtitle_download);
    active.on_item_delete = Set(t.on_item_delete);
    active.on_retag = Set(t.on_retag);
    active.on_download_failure = Set(t.on_download_failure);
    active.on_import_failure = Set(t.on_import_failure);
    active.on_maintenance = Set(t.on_maintenance);
    active.on_request = Set(t.on_request);
    active.request_types =
        Set(Some(serde_json::to_value(&t.request_types).unwrap_or(Value::Array(Vec::new()))));
    active.tags = Set(Value::from(checked.tags.clone()));
    active.media_types = Set(Some(Value::from(checked.media_types.clone())));
}

impl Store {
    pub fn new(db: Db) -> Self {
        Self { db }
    }

    pub async fn all(&self) -> Result<Vec<Stored>> {
        let rows =
            notification::Entity::find().order_by_asc(notification::Column::Name).all(self.db.conn()).await?;
        let statuses = status::Entity::find().all(self.db.conn()).await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let id = row.id;
                Stored { status: statuses.iter().find(|s| s.notification_id == id).cloned(), row }
            })
            .collect())
    }

    pub async fn get(&self, id: i64) -> Result<Stored> {
        self.all()
            .await?
            .into_iter()
            .find(|n| n.row.id == id)
            .ok_or_else(|| Error::not_found(format!("notification {id}")))
    }

    pub async fn create(&self, checked: &Checked) -> Result<i64> {
        let now = mediarr_db::now();
        let checked = checked.clone();
        self.db
            .write(|txn| {
                let checked = checked.clone();
                async move {
                    let name_key = checked.name.to_lowercase();
                    let taken = notification::Entity::find()
                        .filter(notification::Column::NameKey.eq(&name_key))
                        .one(&*txn)
                        .await?;
                    if taken.is_some() {
                        return Err(Error::Conflict(format!(
                            "a notification is already named {}",
                            checked.name
                        )));
                    }
                    let mut active = notification::ActiveModel {
                        name: Set(checked.name.clone()),
                        name_key: Set(name_key),
                        implementation: Set(checked.implementation.clone()),
                        created_at: Set(now),
                        updated_at: Set(now),
                        ..Default::default()
                    };
                    fill(&mut active, &checked);
                    let row = active.insert(&*txn).await?;
                    Ok::<_, Error>(row.id)
                }
            })
            .await
    }

    pub async fn update(&self, id: i64, checked: &Checked) -> Result<()> {
        let now = mediarr_db::now();
        let checked = checked.clone();
        self.db
            .write(|txn| {
                let checked = checked.clone();
                async move {
                    let row = notification::Entity::find_by_id(id)
                        .one(&*txn)
                        .await?
                        .ok_or_else(|| Error::not_found(format!("notification {id}")))?;
                    if row.implementation != checked.implementation {
                        return Err(Error::invalid(
                            "the kind of a notification cannot be changed; add a new one instead",
                        ));
                    }
                    let name_key = checked.name.to_lowercase();
                    let taken = notification::Entity::find()
                        .filter(notification::Column::NameKey.eq(&name_key))
                        .filter(notification::Column::Id.ne(id))
                        .one(&*txn)
                        .await?;
                    if taken.is_some() {
                        return Err(Error::Conflict(format!(
                            "a notification is already named {}",
                            checked.name
                        )));
                    }
                    // How it did with other settings says nothing about these.
                    if row.settings != checked.settings {
                        status::Entity::delete_by_id(id).exec(&*txn).await?;
                    }
                    let mut active: notification::ActiveModel = row.into();
                    active.name = Set(checked.name.clone());
                    active.name_key = Set(name_key);
                    active.updated_at = Set(now);
                    fill(&mut active, &checked);
                    active.update(&*txn).await?;
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    /// Stores a sign-in a target renewed, into the settings as they are now.
    pub async fn store_renewal(&self, id: i64, renewal: &Renewal) -> Result<()> {
        self.db
            .write(|txn| {
                let renewal = renewal.clone();
                async move {
                    let Some(row) = notification::Entity::find_by_id(id).one(&*txn).await? else {
                        return Ok(());
                    };
                    let (key, spent) = &renewal.spent;
                    if row.settings.get(key) != Some(spent) {
                        return Ok(());
                    }
                    let mut settings = row.settings.clone();
                    for (key, value) in renewal.settings {
                        settings[key.as_str()] = value;
                    }
                    let mut active: notification::ActiveModel = row.into();
                    active.settings = Set(settings);
                    active.update(&*txn).await?;
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.db
            .write(|txn| async move {
                let gone = notification::Entity::delete_by_id(id).exec(&*txn).await?;
                if gone.rows_affected == 0 {
                    return Err(Error::not_found(format!("notification {id}")));
                }
                status::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Forgets how the notification has been failing; whether there was anything to forget.
    pub async fn clear_status(&self, id: i64) -> Result<bool> {
        Ok(status::Entity::delete_by_id(id).exec(self.db.conn()).await?.rows_affected > 0)
    }

    /// Records that the notification worked: one step back from being left alone.
    pub async fn record_success(&self, id: i64) -> Result<bool> {
        let Some(row) = status::Entity::find_by_id(id).one(self.db.conn()).await? else {
            return Ok(false);
        };
        if row.escalation_level == 0 && row.last_error.is_none() {
            return Ok(false);
        }
        let level = (row.escalation_level - 1).max(0);
        let mut active: status::ActiveModel = row.into();
        active.escalation_level = Set(level);
        active.disabled_till = Set(None);
        if level == 0 {
            active.last_error = Set(None);
            active.initial_failure = Set(None);
        }
        active.update(self.db.conn()).await?;
        Ok(true)
    }

    /// Records that the notification took an event, which is a success, and what it said went
    /// wrong with it: shown until the next one that goes well.
    pub async fn record_complaint(&self, id: i64, said: &str) -> Result<()> {
        self.record_success(id).await?;
        let row = status::ActiveModel {
            notification_id: Set(id),
            initial_failure: Set(None),
            most_recent_failure: Set(Some(mediarr_db::now())),
            escalation_level: Set(0),
            disabled_till: Set(None),
            last_error: Set(Some(said.chars().take(2000).collect())),
        };
        status::Entity::insert(row)
            .on_conflict(
                OnConflict::column(status::Column::NotificationId)
                    .update_columns([status::Column::MostRecentFailure, status::Column::LastError])
                    .to_owned(),
            )
            .exec_without_returning(self.db.conn())
            .await?;
        Ok(())
    }

    /// Records that the notification failed, and how long it is to be left alone.
    pub async fn record_failure(&self, id: i64, error: &str, started_at: DateTime<Utc>) -> Result<()> {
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
        let in_grace = initial.is_some_and(|i| i + Duration::seconds(GRACE) > now);
        // Right after the start, services may still be starting too.
        let starting = started_at + Duration::minutes(15) > now;
        if escalate && !in_grace && !starting {
            level = (level + 1).min(BACK_OFF.len() as i32 - 1);
        }
        let mut disabled_till = (!in_grace).then(|| now + Duration::seconds(BACK_OFF[level as usize]));
        if starting && let Some(till) = disabled_till {
            disabled_till = Some(till.min(now + Duration::seconds(BACK_OFF[2])));
        }
        let row = status::ActiveModel {
            notification_id: Set(id),
            initial_failure: Set(initial),
            most_recent_failure: Set(Some(now)),
            escalation_level: Set(level),
            disabled_till: Set(disabled_till),
            last_error: Set(Some(error.chars().take(2000).collect())),
        };
        status::Entity::insert(row)
            .on_conflict(
                OnConflict::column(status::Column::NotificationId)
                    .update_columns([
                        status::Column::InitialFailure,
                        status::Column::MostRecentFailure,
                        status::Column::EscalationLevel,
                        status::Column::DisabledTill,
                        status::Column::LastError,
                    ])
                    .to_owned(),
            )
            .exec_without_returning(self.db.conn())
            .await?;
        Ok(())
    }

    /// Removes the standing of notifications that are gone.
    pub async fn clean_orphans(&self) -> Result<u64> {
        let ids: Vec<i64> =
            notification::Entity::find().all(self.db.conn()).await?.into_iter().map(|n| n.id).collect();
        let gone = status::Entity::delete_many()
            .filter(status::Column::NotificationId.is_not_in(ids))
            .exec(self.db.conn())
            .await?;
        Ok(gone.rows_affected)
    }

    /// Sets failure times that lie in the future to now.
    pub async fn fix_future_times(&self) -> Result<u64> {
        use mediarr_db::sea_orm::sea_query::Expr;
        let now = mediarr_db::now();
        let mut fixed = 0;
        for column in [status::Column::InitialFailure, status::Column::MostRecentFailure] {
            let done = status::Entity::update_many()
                .col_expr(column, Expr::value(now))
                .filter(column.gt(now))
                .exec(self.db.conn())
                .await?;
            fixed += done.rows_affected;
        }
        Ok(fixed)
    }
}
