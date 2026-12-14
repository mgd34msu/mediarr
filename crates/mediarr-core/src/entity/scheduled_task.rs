use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "scheduled_task")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub name: String,
    /// Seconds between runs; 0 means the task only runs when started by hand.
    pub interval_secs: i64,
    pub last_execution: Option<DateTimeUtc>,
    pub last_start: Option<DateTimeUtc>,
    pub last_duration_ms: Option<i64>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
