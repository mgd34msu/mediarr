use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A unit of background work: queued, running or finished.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "command")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub name: String,
    pub body: Json,
    /// The body as canonical text; two commands with the same name and key are the same work.
    #[sea_orm(column_type = "Text")]
    pub body_key: String,
    /// 0 high, 1 normal, 2 low.
    pub priority: i16,
    pub status: String,
    pub trigger: String,
    pub queued_at: DateTimeUtc,
    pub started_at: Option<DateTimeUtc>,
    pub ended_at: Option<DateTimeUtc>,
    #[sea_orm(column_type = "Text", nullable)]
    pub message: Option<String>,
    /// The dispatcher that started the command; null while it waits.
    pub run_id: Option<String>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
