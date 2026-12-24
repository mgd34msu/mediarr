//! Filters people save for the lists of the interface (upstream's custom filters): a name and
//! the conditions, which the interface itself applies.

use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::entity::custom_filter;
use crate::error::{Error, Result};
use crate::events::{Action, EventBus};

pub const CUSTOM_FILTER_RESOURCE: &str = "customFilter";

/// One condition of a filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct FilterCondition {
    /// What is compared: a field of the list, such as `monitored` or `data.studio`.
    pub key: String,
    /// The comparison: `equal`, `notEqual`, `lessThan`, `lessThanOrEqual`, `greaterThan`,
    /// `greaterThanOrEqual`, `contains`, `notContains`, `inLast`, `notInLast`, `inNext`,
    /// `notInNext`.
    #[serde(rename = "type")]
    pub kind: String,
    /// What it is compared with: one value or several.
    pub value: serde_json::Value,
}

/// A saved filter.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CustomFilter {
    pub id: i64,
    /// The list it filters, for example `library:movie` or `history`.
    pub screen: String,
    pub label: String,
    pub filters: Vec<FilterCondition>,
}

/// A filter to save.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CustomFilterInput {
    pub screen: String,
    pub label: String,
    pub filters: Vec<FilterCondition>,
}

const KINDS: &[&str] = &[
    "equal",
    "notEqual",
    "lessThan",
    "lessThanOrEqual",
    "greaterThan",
    "greaterThanOrEqual",
    "contains",
    "notContains",
    "inLast",
    "notInLast",
    "inNext",
    "notInNext",
];

fn check(input: &CustomFilterInput) -> Result<(String, String)> {
    let screen = crate::text::required("the list a filter is for", &input.screen, 60)?;
    let label = crate::text::required("the name of a filter", &input.label, 190)?;
    if input.filters.is_empty() {
        return Err(Error::invalid("a filter needs at least one condition"));
    }
    for condition in &input.filters {
        crate::text::required("the field a condition looks at", &condition.key, 100)?;
        if !KINDS.contains(&condition.kind.as_str()) {
            return Err(Error::invalid(format!(
                "{:?} is not a comparison; the comparisons are {}",
                condition.kind,
                KINDS.join(", ")
            )));
        }
        crate::text::json("the value of a condition", &condition.value)?;
    }
    Ok((screen, label))
}

fn view(row: custom_filter::Model) -> CustomFilter {
    CustomFilter {
        id: row.id,
        screen: row.screen,
        label: row.label,
        filters: serde_json::from_value(row.filters).unwrap_or_default(),
    }
}

#[derive(Debug, Clone)]
pub struct CustomFilters {
    db: Db,
    events: EventBus,
}

impl CustomFilters {
    pub fn new(db: Db, events: EventBus) -> Self {
        Self { db, events }
    }

    /// The saved filters, of one list or of all.
    pub async fn list(&self, screen: Option<&str>) -> Result<Vec<CustomFilter>> {
        let mut find = custom_filter::Entity::find();
        if let Some(screen) = screen {
            crate::text::without_nul("the list a filter is for", screen)?;
            find = find.filter(custom_filter::Column::Screen.eq(screen));
        }
        let rows = find.order_by_asc(custom_filter::Column::Label).all(self.db.conn()).await?;
        Ok(rows.into_iter().map(view).collect())
    }

    pub async fn get(&self, id: i64) -> Result<CustomFilter> {
        custom_filter::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .map(view)
            .ok_or_else(|| Error::not_found(format!("custom filter {id}")))
    }

    pub async fn create(&self, input: CustomFilterInput) -> Result<CustomFilter> {
        self.events.allow_change()?;
        let (screen, label) = check(&input)?;
        let row = custom_filter::ActiveModel {
            screen: Set(screen),
            label: Set(label),
            filters: Set(serde_json::to_value(&input.filters).map_err(|e| Error::Internal(e.to_string()))?),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await?;
        let filter = view(row);
        self.events.publish(CUSTOM_FILTER_RESOURCE, Action::Created, Some(filter.id), &filter);
        Ok(filter)
    }

    pub async fn update(&self, id: i64, input: CustomFilterInput) -> Result<CustomFilter> {
        self.events.allow_change()?;
        let (screen, label) = check(&input)?;
        let row = custom_filter::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("custom filter {id}")))?;
        let mut active: custom_filter::ActiveModel = row.into();
        active.screen = Set(screen);
        active.label = Set(label);
        active.filters =
            Set(serde_json::to_value(&input.filters).map_err(|e| Error::Internal(e.to_string()))?);
        let filter = view(active.update(self.db.conn()).await?);
        self.events.publish(CUSTOM_FILTER_RESOURCE, Action::Updated, Some(id), &filter);
        Ok(filter)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        let removed = custom_filter::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        if removed.rows_affected == 0 {
            return Err(Error::not_found(format!("custom filter {id}")));
        }
        self.events.deleted(CUSTOM_FILTER_RESOURCE, id);
        Ok(())
    }
}
