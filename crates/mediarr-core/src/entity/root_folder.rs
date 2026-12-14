use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A directory under which the library of one media type lives.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "root_folder")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub media_type: String,
    #[sea_orm(unique)]
    pub path: String,
    pub name: String,
    pub created_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
