use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// Attaches a tag to any resource: `resource_kind` names the kind (for example `title` or
/// `indexer`) and `resource_id` is that resource's id.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "tag_link")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub tag_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub resource_kind: String,
    #[sea_orm(primary_key, auto_increment = false)]
    pub resource_id: i64,
}

impl ActiveModelBehavior for ActiveModel {}
