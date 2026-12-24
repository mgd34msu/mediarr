//! Tables of the importer.

/// What one record of a source became: the id of the Mediarr record made from it or merged
/// with it.
pub mod map {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "migration_map")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        /// `radarr`, `sonarr`, `lidarr`, `prowlarr`, `bazarr`, `jellyseerr`, `overseerr`.
        pub app: String,
        /// The name of the install among those of the same application, such as `4k`.
        pub instance: String,
        /// What the record is: `title`, `version`, `qualityProfile`, `indexer` and so on.
        pub kind: String,
        /// The record's id at the source.
        pub source_id: String,
        pub target_id: i64,
        /// What the source said of the record when it was last imported, as
        /// [`crate::print`] writes it. Nothing for one imported by an older version.
        pub fingerprint: Option<String>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// One run of the importer and its reconciliation report.
pub mod run {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "migration_run")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub dry_run: bool,
        /// `running`, `completed`, `failed` or `refused`.
        pub status: String,
        /// The sources as the report names them.
        pub sources: Json,
        pub started_at: DateTimeUtc,
        pub finished_at: Option<DateTimeUtc>,
        pub imported: i64,
        pub merged: i64,
        pub skipped: i64,
        pub failed: i64,
        /// Records no install changed since they were imported, which were left as they are.
        pub unchanged: i64,
        /// Records that were removed here, and which no install changed since.
        pub left_removed: i64,
        #[sea_orm(column_type = "Text")]
        pub message: String,
        pub report: Json,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
