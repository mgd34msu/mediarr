//! Tables of the guide sync.

/// A guide read from GitHub, per branch, tag or commit asked for.
pub mod cache {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "trash_guide_cache")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The branch, tag or commit that was asked for.
        pub reference: String,
        pub commit: Option<String>,
        /// The ETag of GitHub's answer naming the commit.
        pub etag: Option<String>,
        pub format: i32,
        /// The parsed guide, as JSON text.
        #[sea_orm(column_type = "Text")]
        pub guide: String,
        pub fetched_at: DateTimeUtc,
        pub checked_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// What the user picked from the guide for one media type.
pub mod selection {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "trash_selection")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub media_type: String,
        pub selection: Json,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A custom format or quality profile of Mediarr that the sync keeps in step with one of the
/// guide's, with what the sync last wrote to it.
pub mod link {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "trash_link")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        /// `customFormat` or `qualityProfile`.
        pub kind: String,
        pub trash_id: String,
        pub local_id: i64,
        pub snapshot: Json,
        pub synced_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A value of a synced profile that the user keeps whatever the guide says.
pub mod pin {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "trash_override")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        /// The trash id of the guide profile.
        pub profile: String,
        /// `score:<trash id of a format>`, or one of the profile's settings.
        pub field: String,
        pub value: Json,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The last preview of what a sync would change.
pub mod preview {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "trash_preview")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub created_at: DateTimeUtc,
        pub trigger: String,
        pub plan: Json,
        /// Items that would change something.
        pub pending: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A sync that was applied.
pub mod history {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "trash_sync_history")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub started_at: DateTimeUtc,
        pub finished_at: DateTimeUtc,
        /// `manual`, `scheduled` or `auto`.
        pub trigger: String,
        pub origin: String,
        pub commit: Option<String>,
        pub applied: i32,
        pub failed: i32,
        pub items: Json,
        #[sea_orm(column_type = "Text")]
        pub summary: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
