use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// One audiobook as one check found it.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "audiobook_check")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub title_id: i64,
    pub chapters: i32,
    pub checked_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}
