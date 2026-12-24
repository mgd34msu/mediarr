//! Tables of the notifications and how each has been doing.

/// One notification the user set up.
pub mod notification {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "notification")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        /// Lower-cased name, for the uniqueness rule.
        pub name_key: String,
        /// The kind of target.
        pub implementation: String,
        /// Complete settings, secrets included. Never given out as they are.
        pub settings: Json,
        pub on_grab: bool,
        pub on_download: bool,
        pub on_upgrade: bool,
        pub on_rename: bool,
        pub on_title_added: bool,
        pub on_title_delete: bool,
        pub on_file_delete: bool,
        pub on_file_delete_for_upgrade: bool,
        pub on_health_issue: bool,
        pub include_health_warnings: bool,
        pub on_health_restored: bool,
        pub on_application_update: bool,
        pub on_manual_interaction_required: bool,
        pub on_import_complete: bool,
        pub on_subtitle_download: bool,
        pub on_item_delete: bool,
        pub on_retag: bool,
        pub on_download_failure: bool,
        pub on_import_failure: bool,
        pub on_maintenance: bool,
        /// Whether request and issue notices are sent.
        pub on_request: bool,
        /// The request events sent, as a list of names; empty for every event.
        pub request_types: Option<Json>,
        /// Ids of the tags that limit the titles it is told about.
        pub tags: Json,
        /// Ids of the media types it is told about; none, or an empty list, for every one.
        pub media_types: Option<Json>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// How a notification has been failing, for backing off from it.
pub mod status {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "notification_status")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub notification_id: i64,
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

/// A browser that takes a user's push messages (upstream Seerr's `UserPushSubscription`).
pub mod push_subscription {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "user_push_subscription")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub user_id: i64,
        /// The address of the browser's push service.
        #[sea_orm(column_type = "Text")]
        pub endpoint: String,
        /// The browser's public key, base64url.
        pub p256dh: String,
        /// The browser's authentication secret, base64url.
        pub auth: String,
        #[sea_orm(column_type = "Text", nullable)]
        pub user_agent: Option<String>,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
