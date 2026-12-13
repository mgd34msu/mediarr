use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A part of a title that can be tracked on its own: a season, an episode, an album, a track.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "item")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub title_id: i64,
    pub parent_id: Option<i64>,
    /// One of the kinds the title's media type declares.
    pub kind: String,
    pub number: Option<i32>,
    pub name: String,
    pub foreign_id: Option<String>,
    pub data: Json,
}

impl ActiveModelBehavior for ActiveModel {}
