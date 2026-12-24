//! Tables of the media servers, their libraries and what is in them.

/// One media server the user set up.
pub mod server {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_server")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        /// `plex`, `jellyfin` or `emby`.
        pub kind: String,
        pub host: String,
        pub port: i32,
        pub use_ssl: bool,
        pub url_base: String,
        /// The token or API key. Never given out.
        #[sea_orm(column_type = "Text")]
        pub token: String,
        pub external_url: Option<String>,
        pub enabled: bool,
        pub sync_watch_status: bool,
        pub scan_on_import: bool,
        /// The server's own identifier: Plex's machine identifier, Jellyfin's server id.
        pub server_id: Option<String>,
        pub server_name: Option<String>,
        pub version: Option<String>,
        /// The administrator whose view watch status is read with (Jellyfin and Emby).
        pub admin_user_id: Option<String>,
        pub last_sync_at: Option<DateTimeUtc>,
        /// When what its accounts watched was last read and kept. None while it is not known.
        pub watch_synced_at: Option<DateTimeUtc>,
        #[sea_orm(column_type = "Text", nullable)]
        pub last_error: Option<String>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// One library (section) of a media server.
pub mod library {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_server_library")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub server_id: i64,
        /// The server's id of the library.
        pub key: String,
        pub name: String,
        /// `movie`, `show`, `artist`, `mixed` or `other`.
        pub kind: String,
        /// Synced, and scanned after imports.
        pub enabled: bool,
        /// The folders the library is made of, as the server sees them.
        pub locations: Json,
        pub item_count: i64,
        pub last_scan_at: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A film, series, season, artist or album a media server has.
pub mod item {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_server_item")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub server_id: i64,
        pub library_key: String,
        /// The server's id of the item: Plex's rating key, Jellyfin's item id.
        pub external_id: String,
        /// The series of a season, the artist of an album.
        pub parent_external_id: Option<String>,
        /// `movie`, `show`, `season`, `artist` or `album`.
        pub kind: String,
        pub title: String,
        pub year: Option<i32>,
        pub tmdb_id: Option<String>,
        pub tvdb_id: Option<String>,
        pub imdb_id: Option<String>,
        pub musicbrainz_id: Option<String>,
        pub season_number: Option<i32>,
        /// Episodes of a series or season, albums of an artist, tracks of an album.
        pub child_count: i32,
        /// How many of those were watched or played.
        pub viewed_child_count: i32,
        /// There is a copy in 4K; for a season or series, of at least one episode.
        pub is_4k: bool,
        /// There is a copy that is not in 4K; for a season or series, of at least one episode.
        pub has_standard: bool,
        /// Episodes of a series or season that are there in a form other than 4K, and in 4K.
        pub standard_count: i32,
        pub four_k_count: i32,
        pub play_count: i32,
        pub last_played_at: Option<DateTimeUtc>,
        pub added_at: Option<DateTimeUtc>,
        pub synced_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// An account of a media server, as its watch status is read.
pub mod account {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_server_account")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub server_id: i64,
        /// The account's id at the server.
        pub external_id: String,
        pub name: String,
        pub synced_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// What one account of a media server watched of one film or series.
pub mod watch {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_server_watch")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub server_id: i64,
        /// The account's id at the server.
        pub account_id: String,
        /// The server's id of the film or series.
        pub item_external_id: String,
        pub plays: i32,
        /// For a series: how many different episodes were watched.
        pub watched_children: i32,
        pub last_played_at: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
