use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A file beside the media files of a version: subtitles, metadata written for a player,
/// pictures, and other files imported with a release.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "extra_file")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub title_id: i64,
    pub version_id: i64,
    pub media_file_id: Option<i64>,
    /// `subtitle`, `metadata` or `other`.
    pub kind: String,
    /// The metadata writer that wrote it.
    pub consumer: Option<String>,
    #[sea_orm(column_type = "Text")]
    pub relative_path: String,
    pub extension: String,
    pub language: Option<String>,
    /// `forced`, `sdh`, `default`...
    pub language_tags: Json,
    pub hash: Option<String>,
    pub added_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
