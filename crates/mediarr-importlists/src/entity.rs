//! Tables of the import lists, what they returned and the exclusions.

/// One import list the user set up.
pub mod list {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "import_list")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        /// The media type the list adds titles of.
        pub media_type: String,
        pub name: String,
        /// Lower-cased name, for the uniqueness rule.
        pub name_key: String,
        /// The kind of list.
        pub implementation: String,
        pub enabled: bool,
        /// Add what the list returns without being asked.
        pub enable_auto: bool,
        /// What is monitored of a title that is added.
        pub monitor: String,
        pub search_on_add: bool,
        pub root_folder_id: Option<i64>,
        pub profile_id: Option<i64>,
        /// Settings of the first version of a title that is added, by the media type's
        /// version fields (for movies the minimum availability).
        pub version_data: Json,
        pub list_order: i32,
        /// Complete settings, secrets included. Never given out as they are.
        pub settings: Json,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// How a list has been failing, for backing off from it, and when it was last read.
pub mod status {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "import_list_status")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub list_id: i64,
        pub initial_failure: Option<DateTimeUtc>,
        pub most_recent_failure: Option<DateTimeUtc>,
        pub escalation_level: i32,
        pub disabled_till: Option<DateTimeUtc>,
        #[sea_orm(column_type = "Text", nullable)]
        pub last_error: Option<String>,
        /// When the list was last read in full.
        pub last_sync: Option<DateTimeUtc>,
        /// Why the titles stored for the list are not all it holds, when they are not.
        #[sea_orm(column_type = "Text", nullable)]
        pub incomplete: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A title a list returned the last time it was read.
pub mod item {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "import_list_item")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub list_id: i64,
        pub media_type: String,
        /// The title's identifiers at metadata providers, by provider.
        pub links: Json,
        #[sea_orm(column_type = "Text")]
        pub title: String,
        pub year: Option<i32>,
        /// Whether each part of the title is monitored, as `[[number, monitored], ...]`, when
        /// the list says.
        pub parts: Option<Json>,
        /// When the metadata providers were last asked for the title and did not know it.
        pub asked_at: Option<DateTimeUtc>,
        /// The providers that could not be asked then, because they had no key, as a list of
        /// their ids.
        pub asked_without: Option<Json>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// An album of the library that a list has had monitored, or that was monitored when a list
/// named it: a list naming it again leaves it as it is.
pub mod asked_album {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "import_list_album")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub item_id: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A title that lists are not to add.
pub mod exclusion {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "import_list_exclusion")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        /// The title's identifiers at metadata providers, by provider.
        pub links: Json,
        #[sea_orm(column_type = "Text")]
        pub title: String,
        pub year: Option<i32>,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
