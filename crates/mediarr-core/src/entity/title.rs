use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// One thing in the library: a movie, a series, an artist, or whatever a media type calls its
/// top-level entry. What is tracked on disk hangs off its versions.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "title")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub media_type: String,
    /// Identity at the metadata source, for example `tmdb:603`. Unique within a media type.
    pub foreign_id: String,
    /// The foreign id as it is compared (`text::id_key`): unique within a media type. Null
    /// only for a title that was already a duplicate when the rule was introduced.
    pub foreign_key: Option<String>,
    pub name: String,
    pub sort_name: String,
    /// What the name is searched by (`text::search_key`).
    pub search_key: String,
    /// What the list is ordered by when sorted by name (`text::sort_key`), compared as bytes.
    pub sort_key: Vec<u8>,
    pub year: Option<i32>,
    pub overview: Option<String>,
    /// Fields that only this media type has.
    pub data: Json,
    pub added_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
