use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// An identifier a title has at a metadata provider: `tmdb` 603, `imdb` tt0133093.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "title_link")]
pub struct Model {
    #[sea_orm(primary_key, auto_increment = false)]
    pub title_id: i64,
    #[sea_orm(primary_key, auto_increment = false)]
    pub source: String,
    pub value: String,
    /// The title's media type, so that a lookup by identifier stays within one.
    pub media_type: String,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
