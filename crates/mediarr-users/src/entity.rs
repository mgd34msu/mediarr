//! Tables of users, sessions, keys, requests, issues and the Discover rows.

/// A person who signs in.
pub mod user {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    use crate::model::UserPreferences;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "app_user")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub username: String,
        pub username_key: String,
        pub email: Option<String>,
        pub email_key: Option<String>,
        pub display_name: Option<String>,
        pub avatar: Option<String>,
        pub user_type: String,
        #[sea_orm(column_type = "Text", nullable)]
        pub password_hash: Option<String>,
        pub plex_id: Option<String>,
        pub plex_username: Option<String>,
        #[sea_orm(column_type = "Text", nullable)]
        pub plex_token: Option<String>,
        pub media_server_kind: Option<String>,
        pub media_server_user_id: Option<String>,
        pub media_server_username: Option<String>,
        /// The OpenID Connect account the user signs in with: the issuer and the subject,
        /// joined by a space.
        pub oidc_subject: Option<String>,
        pub permissions: i64,
        pub is_owner: bool,
        pub disabled: bool,
        pub settings: Json,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
        pub last_login_at: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    #[async_trait::async_trait]
    impl ActiveModelBehavior for ActiveModel {
        /// The settings come back from whoever read them with the saved tokens masked; the
        /// stored tokens are put back before anything is written, however it is saved.
        async fn before_save<C: ConnectionTrait>(mut self, db: &C, _insert: bool) -> Result<Self, DbErr> {
            use mediarr_db::sea_orm::ActiveValue::{Set, Unchanged};

            let Set(settings) = &self.settings else { return Ok(self) };
            let Ok(mut preferences) = serde_json::from_value::<UserPreferences>(settings.clone()) else {
                return Ok(self);
            };
            if !preferences.notifications.holds_mask() {
                return Ok(self);
            }
            let stored = match self.id {
                Set(id) | Unchanged(id) => Entity::find_by_id(id).one(db).await?,
                _ => None,
            };
            let stored = stored
                .and_then(|row| serde_json::from_value::<UserPreferences>(row.settings).ok())
                .unwrap_or_default();
            preferences.notifications.keep_secrets(stored.notifications);
            let settings =
                serde_json::to_value(&preferences).map_err(|error| DbErr::Custom(error.to_string()))?;
            self.settings = Set(settings);
            Ok(self)
        }
    }
}

/// A signed-in browser.
pub mod session {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "user_session")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub id: String,
        pub user_id: i64,
        pub method: String,
        pub user_agent: Option<String>,
        pub address: Option<String>,
        pub created_at: DateTimeUtc,
        pub last_seen_at: DateTimeUtc,
        pub expires_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A key a program signs in with as a user.
pub mod api_key {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "user_api_key")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub user_id: i64,
        pub name: String,
        pub prefix: String,
        pub key_hash: String,
        pub created_at: DateTimeUtc,
        pub last_used_at: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A request for a title, or for seasons or albums of one.
pub mod request {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_request")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub source: String,
        pub foreign_id: String,
        pub ids: Json,
        pub title: String,
        pub year: Option<i32>,
        pub poster: Option<String>,
        pub backdrop: Option<String>,
        pub status: String,
        pub version_name: String,
        pub is_4k: bool,
        pub whole: bool,
        pub requested_by: i64,
        pub modified_by: Option<i64>,
        #[sea_orm(column_type = "Text", nullable)]
        pub decline_reason: Option<String>,
        pub profile_id: Option<i64>,
        pub root_folder_id: Option<i64>,
        pub tags: Json,
        pub title_id: Option<i64>,
        pub version_id: Option<i64>,
        pub auto_requested: bool,
        #[sea_orm(column_type = "Text", nullable)]
        pub note: Option<String>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A season or an album of a request.
pub mod request_item {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_request_item")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub request_id: i64,
        pub kind: String,
        pub number: Option<i32>,
        pub foreign_id: Option<String>,
        pub name: String,
        pub expected: i32,
        pub status: String,
        /// An approved album that is still to be searched for: its tracks are not known yet,
        /// and without their length every release is refused.
        pub search_due: bool,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A title that cannot be requested.
pub mod blocklist {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "request_blocklist")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub source: String,
        pub foreign_id: String,
        pub title: String,
        pub user_id: Option<i64>,
        #[sea_orm(column_type = "Text", nullable)]
        pub reason: Option<String>,
        pub created_at: DateTimeUtc,
        /// The keyword that put the title here, for entries made by the blocklisted keywords
        /// task; none for those added by hand.
        pub keyword_id: Option<i64>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// What a request that matches gets: a profile, a root folder, tags, approval.
pub mod rule {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "request_rule")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub name: String,
        pub media_type: String,
        pub version_name: Option<String>,
        pub users: Json,
        pub genres: Json,
        pub languages: Json,
        pub keywords: Json,
        pub profile_id: Option<i64>,
        pub root_folder_id: Option<i64>,
        pub tags: Json,
        pub auto_approve: bool,
        pub series_type: Option<String>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A title a user keeps for later.
pub mod watchlist {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "user_watchlist")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub user_id: i64,
        pub media_type: String,
        pub source: String,
        pub foreign_id: String,
        pub title: String,
        pub created_at: DateTimeUtc,
        /// When the watchlist sync asked for it, or found that it had been asked for.
        pub requested_at: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A problem reported with a title that is available.
pub mod issue {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_issue")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub source: String,
        pub foreign_id: String,
        pub title: String,
        pub poster: Option<String>,
        pub issue_type: String,
        pub status: String,
        pub season: Option<i32>,
        pub episode: Option<i32>,
        pub is_4k: bool,
        pub created_by: i64,
        pub modified_by: Option<i64>,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A comment on an issue.
pub mod comment {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_issue_comment")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub issue_id: i64,
        pub user_id: i64,
        #[sea_orm(column_type = "Text")]
        pub message: String,
        pub created_at: DateTimeUtc,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A row of the Discover page.
pub mod slider {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "discover_slider")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub kind: String,
        pub builtin: bool,
        pub enabled: bool,
        pub position: i32,
        pub title: Option<String>,
        pub data: Option<String>,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A password reset that was asked for by email: only the digest of its secret is kept.
pub mod password_reset {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "user_password_reset")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub user_id: i64,
        pub token_digest: String,
        pub expires_at: DateTimeUtc,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A status set by hand for a title on the request platform (upstream's marking of media as
/// available, processing, deleted): it stands over the status the requests, the library and
/// the media servers give, until it is cleared.
pub mod media_status {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "media_status_mark")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub source: String,
        pub foreign_id: String,
        pub is_4k: bool,
        pub status: String,
        pub title: String,
        pub user_id: Option<i64>,
        pub created_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}
