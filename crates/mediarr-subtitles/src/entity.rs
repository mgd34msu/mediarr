//! Tables of the subtitles.

/// A language profile: the subtitles a title should have.
pub mod profile {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_profile")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        /// `basic` or `enhanced`.
        pub profile_type: String,
        pub items: Json,
        pub groups: Option<Json>,
        pub cutoff: Option<i32>,
        pub original_format: bool,
        pub must_contain: Json,
        pub must_not_contain: Json,
        pub tag: Option<String>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The profile a title was given.
pub mod title_profile {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_title_profile")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub title_id: i64,
        /// None: the title has no subtitles wanted, on purpose.
        pub profile_id: Option<i64>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A subtitle a media file has: a file beside it, or a track inside it.
pub mod file {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_file")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_file_id: i64,
        pub title_id: i64,
        /// The two-letter code.
        pub language: String,
        pub forced: bool,
        pub hi: bool,
        /// The file; none for a track inside the media file.
        #[sea_orm(column_type = "Text", nullable)]
        pub path: Option<String>,
        pub size: i64,
        /// The stream index of a track inside the media file.
        pub embedded_track: Option<i32>,
        pub codec: Option<String>,
        /// Where a downloaded subtitle came from.
        pub provider: Option<String>,
        pub score: Option<i32>,
        pub added_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A subtitle a media file should have and does not.
pub mod wanted {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_wanted")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_file_id: i64,
        pub title_id: i64,
        pub media_type: String,
        /// `movie` or `episode`.
        pub kind: String,
        pub language: String,
        pub forced: bool,
        pub hi: bool,
        /// What the media file is, for lists: `Movie (1999)`, `Series S01E02`.
        #[sea_orm(column_type = "Text")]
        pub label: String,
        pub added_at: DateTimeUtc,
        /// When it was first searched for: adaptive searching counts from here.
        pub first_search_at: Option<DateTimeUtc>,
        pub last_search_at: Option<DateTimeUtc>,
        pub searches: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// What was done with subtitles.
pub mod history {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_history")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        /// `downloaded`, `manual`, `upgraded`, `uploaded`, `deleted`, `synced`, `translated`,
        /// `extracted`, `modified`.
        pub action: String,
        pub media_file_id: Option<i64>,
        pub title_id: i64,
        pub media_type: String,
        pub kind: String,
        /// `en`, `en:forced`, `en:hi`.
        pub language: Option<String>,
        pub provider: Option<String>,
        #[sea_orm(column_type = "Text", nullable)]
        pub subtitle_id: Option<String>,
        pub score: Option<i32>,
        pub score_out_of: Option<i32>,
        #[sea_orm(column_type = "Text")]
        pub description: String,
        #[sea_orm(column_type = "Text", nullable)]
        pub subtitles_path: Option<String>,
        #[sea_orm(column_type = "Text", nullable)]
        pub video_path: Option<String>,
        pub matched: Json,
        pub not_matched: Json,
        pub upgraded_from: Option<i64>,
        #[sea_orm(column_type = "Text")]
        pub label: String,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Subtitles that are not downloaded again.
pub mod blacklist {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_blacklist")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub title_id: i64,
        pub media_file_id: Option<i64>,
        pub media_type: String,
        pub provider: String,
        #[sea_orm(column_type = "Text")]
        pub subtitle_id: String,
        pub language: String,
        #[sea_orm(column_type = "Text")]
        pub label: String,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// How a provider has been doing, and until when it is left alone.
pub mod provider_status {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_provider_status")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub provider: String,
        pub throttled_until: Option<DateTimeUtc>,
        pub throttle_reason: Option<String>,
        #[sea_orm(column_type = "Text", nullable)]
        pub throttle_description: Option<String>,
        #[sea_orm(column_type = "Text", nullable)]
        pub last_error: Option<String>,
        pub last_error_at: Option<DateTimeUtc>,
        pub last_success_at: Option<DateTimeUtc>,
        pub searches: i64,
        pub downloads: i64,
        pub failures: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// What the media analysis found in a media file, kept while the file is unchanged.
pub mod probe {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "subtitle_probe")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub media_file_id: i64,
        #[sea_orm(column_type = "Text")]
        pub path: String,
        pub size: i64,
        /// Seconds since the epoch.
        pub modified: i64,
        pub data: Json,
        pub probed_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
