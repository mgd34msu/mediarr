use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A filter a person saved for one of the lists of the interface.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "custom_filter")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    /// The list it filters, for example `movieIndex` or `history`.
    pub screen: String,
    pub label: String,
    pub filters: Json,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
