use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// Something that happened to a title: a grab, an import, a failure, a deletion, a rename.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "history")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub media_type: String,
    pub title_id: Option<i64>,
    pub version_id: Option<i64>,
    pub item_ids: Json,
    pub event_type: String,
    #[sea_orm(column_type = "Text")]
    pub source_title: String,
    pub quality: Option<Json>,
    pub quality_name: Option<String>,
    pub languages: Json,
    pub custom_formats: Json,
    pub custom_format_score: i32,
    pub download_id: Option<String>,
    pub data: Json,
    pub date: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
