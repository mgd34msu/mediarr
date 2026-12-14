use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// The value of one sortable field of a title's data, in a form whose bytes order the way
/// the values do. Lists sorted by such a field are ordered by this, the same on every engine.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "title_sort")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub title_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub field: String,
    /// Null when the title has no value for the field.
    pub value: Option<Vec<u8>>,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
