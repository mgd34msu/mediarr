use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// One thing in the library: a movie, a series, an artist, or whatever a media type calls its
/// top-level entry. What is tracked on disk hangs off its versions.
#[sea_orm::model]
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "title")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub media_type: String,
    /// Identity at the metadata source, for example `tmdb:603`. Unique within a media type.
    pub foreign_id: String,
    pub name: String,
    pub sort_name: String,
    pub year: Option<i32>,
    pub overview: Option<String>,
    /// Fields that only this media type has.
    pub data: Json,
    pub added_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

impl ActiveModelBehavior for ActiveModel {}
