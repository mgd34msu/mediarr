use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A media file of one version of a title: the film, an episode file, a track.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "media_file")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub title_id: i64,
    pub version_id: i64,
    /// The items of the title the file holds; empty when it holds the whole title.
    pub item_ids: Json,
    /// The path below the version's folder.
    #[sea_orm(column_type = "Text")]
    pub relative_path: String,
    pub size: i64,
    /// The quality as the release pipeline stores it.
    pub quality: Json,
    pub quality_name: String,
    pub languages: Json,
    /// Ids of the custom formats the file matches.
    pub custom_formats: Json,
    pub custom_format_score: i32,
    pub media_info: Option<Json>,
    pub release_group: Option<String>,
    pub edition: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub scene_name: Option<String>,
    #[sea_orm(column_type = "Text", nullable)]
    pub original_path: Option<String>,
    pub release_type: Option<String>,
    pub indexer_flags: Json,
    pub added_at: DateTimeUtc,
    pub updated_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
