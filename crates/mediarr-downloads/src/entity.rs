//! Tables of the download clients, their mappings, the blocklist and the record of grabs.

/// One download client the user set up.
pub mod client {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "download_client")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        /// Lower-cased name, for the uniqueness rule.
        pub name_key: String,
        /// The kind of client.
        pub implementation: String,
        pub protocol: String,
        pub enable: bool,
        /// 1 is tried first; clients of one priority take turns.
        pub priority: i32,
        pub remove_completed_downloads: bool,
        pub remove_failed_downloads: bool,
        /// Complete settings, secrets included. Never given out as they are.
        pub settings: Json,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// How a client has been failing, for backing off from it.
pub mod client_status {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "download_client_status")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub client_id: i64,
        pub initial_failure: Option<DateTimeUtc>,
        pub most_recent_failure: Option<DateTimeUtc>,
        pub escalation_level: i32,
        pub disabled_till: Option<DateTimeUtc>,
        #[sea_orm(column_type = "Text", nullable)]
        pub last_error: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A folder of a client host and the same folder here.
pub mod remote_path_mapping {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "remote_path_mapping")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub host: String,
        #[sea_orm(column_type = "Text")]
        pub remote_path: String,
        #[sea_orm(column_type = "Text")]
        pub local_path: String,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A release that is not to be grabbed again.
pub mod blocklist {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "blocklist")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: Option<String>,
        pub title_id: Option<i64>,
        pub version_id: Option<i64>,
        pub item_ids: Json,
        #[sea_orm(column_type = "Text")]
        pub source_title: String,
        pub quality: Option<String>,
        pub languages: Json,
        pub size: Option<i64>,
        pub protocol: String,
        pub indexer: Option<String>,
        pub indexer_flags: Json,
        pub published_at: Option<DateTimeUtc>,
        pub blocked_at: DateTimeUtc,
        #[sea_orm(column_type = "Text", nullable)]
        pub message: Option<String>,
        pub torrent_info_hash: Option<String>,
        pub download_client: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// One release that was sent to a download client, and where it is since.
pub mod grab {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "download_grab")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        /// Null once the client was deleted.
        pub client_id: Option<i64>,
        pub client_name: String,
        /// The client's id for the download.
        pub download_id: Option<String>,
        pub protocol: String,
        pub media_type: Option<String>,
        pub title_id: Option<i64>,
        pub version_id: Option<i64>,
        pub item_ids: Json,
        #[sea_orm(column_type = "Text")]
        pub source_title: String,
        pub indexer: Option<String>,
        /// The release as it was grabbed.
        pub release: Json,
        /// Where the download is in Mediarr's handling (`TrackedState`).
        pub state: String,
        /// ok, warning or error.
        pub status: String,
        pub status_messages: Json,
        #[sea_orm(column_type = "Text", nullable)]
        pub output_path: Option<String>,
        pub grabbed_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
        /// When it was imported, failed or ignored.
        pub finished_at: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
