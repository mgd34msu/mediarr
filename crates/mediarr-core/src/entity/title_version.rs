use mediarr_db::sea_orm;
use mediarr_db::sea_orm::entity::prelude::*;

/// A tracked version of a title, for example "1080p" and "4K" of the same movie. Each version
/// has its own profile, folder and monitored state.
#[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
#[sea_orm(table_name = "title_version")]
pub struct Model {
    #[sea_orm(primary_key)]
    pub id: i64,
    pub title_id: i64,
    pub name: String,
    /// Lower-cased name, for the uniqueness rule.
    pub name_key: String,
    /// Order among the title's versions; the first is the default.
    pub position: i32,
    pub profile_id: Option<i64>,
    /// Null when the root folder was removed; the path stays.
    pub root_folder_id: Option<i64>,
    #[sea_orm(unique)]
    pub path: String,
    pub monitored: bool,
    /// The settings of this version that only its media type has.
    pub data: Json,
    pub added_at: DateTimeUtc,
}

#[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
pub enum Relation {}

impl ActiveModelBehavior for ActiveModel {}
