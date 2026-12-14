use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A rule that gives titles tags when they meet its conditions.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "auto_tag")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub name: String,
    pub name_key: String,
    pub remove_tags_automatically: bool,
    pub tags: Json,
    pub specifications: Json,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
