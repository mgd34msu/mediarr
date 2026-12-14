use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A part of a title that can be tracked on its own: a season, an episode, an album, a track.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "item")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub title_id: i64,
    pub parent_id: Option<i64>,
    /// The parent's id, or 0 directly below the title: the parent as the uniqueness rules
    /// compare it, which cannot be done with a value that may be null.
    pub parent_key: i64,
    /// One of the kinds the title's media type declares.
    pub kind: String,
    pub number: Option<i32>,
    /// The number as the uniqueness rule compares it: no two items of one kind below one
    /// parent have the same. Null for an item without a number, and for one that was already
    /// a duplicate when the rule was introduced.
    pub number_key: Option<i32>,
    pub name: String,
    pub foreign_id: Option<String>,
    /// The foreign id as it is compared (`text::id_key`): unique within a title.
    pub foreign_key: Option<String>,
    pub data: Json,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
