//! Tables of the gateway.

/// One cached answer of a provider: the body of one GET, or the fact that it was not found.
pub mod cache {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "metadata_cache")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub provider: String,
        /// What kind of answer this is; decides how long it is kept.
        pub class: String,
        /// The address that was asked, without anything that identifies the user.
        #[sea_orm(column_type = "Text")]
        pub key: String,
        /// False when the provider said the thing does not exist.
        pub found: bool,
        #[sea_orm(column_type = "Text")]
        pub body: String,
        pub etag: Option<String>,
        pub last_modified: Option<String>,
        /// When the body was received.
        pub fetched_at: DateTimeUtc,
        /// When the provider last confirmed the body, by sending it or by saying it is unchanged.
        pub validated_at: DateTimeUtc,
        pub expires_at: DateTimeUtc,
        pub last_used_at: DateTimeUtc,
        /// Bytes of the body.
        pub size: i64,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// One picture kept in the data directory.
pub mod image {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "metadata_image")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(column_type = "Text", unique)]
        pub url: String,
        pub provider: String,
        pub content_type: String,
        /// File name extension of the stored original.
        pub extension: String,
        pub width: i32,
        pub height: i32,
        /// Bytes of the original.
        pub size: i64,
        /// Bytes of the resized copies made so far.
        pub variant_size: i64,
        pub etag: Option<String>,
        pub last_modified: Option<String>,
        pub fetched_at: DateTimeUtc,
        pub expires_at: DateTimeUtc,
        pub last_used_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// What is kept about one provider: the user's credentials for it and how it has been doing.
pub mod provider {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "metadata_provider")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: String,
        /// Credentials by name. Never leaves the gateway.
        pub credentials: Json,
        /// The provider refused the credentials; cleared when they are changed.
        pub key_rejected: bool,
        /// When a request last went out without the contact the provider asks for.
        pub contact_missed_at: Option<DateTimeUtc>,
        pub last_success_at: Option<DateTimeUtc>,
        pub last_error_at: Option<DateTimeUtc>,
        #[sea_orm(column_type = "Text", nullable)]
        pub last_error: Option<String>,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
