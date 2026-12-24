//! The indexer store: the tables the indexers keep, shared by every media type.

use chrono::{DateTime, Duration, Utc};
use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

/// An indexer a user added: which implementation, its settings, and how it is used.
pub mod indexer {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "indexer")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(unique)]
        pub name: String,
        /// `Cardigann`, `Newznab` or `Torznab`.
        pub implementation: String,
        /// The Cardigann definition, by id.
        pub definition: Option<String>,
        pub settings: Json,
        pub enable: bool,
        pub redirect: bool,
        pub priority: i32,
        pub app_profile_id: i64,
        pub added_at: DateTimeUtc,
        /// Capabilities the indexer reported (Newznab and Torznab), kept between starts.
        pub capabilities: Option<Json>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// How an indexer has been doing: failures, back-off, and the cookies of its session.
pub mod indexer_status {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "indexer_status")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub indexer_id: i64,
        pub initial_failure: Option<DateTimeUtc>,
        pub most_recent_failure: Option<DateTimeUtc>,
        pub escalation_level: i32,
        pub disabled_till: Option<DateTimeUtc>,
        pub last_failure_message: Option<String>,
        pub cookies: Option<String>,
        pub cookies_expire: Option<DateTimeUtc>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// What was asked of indexers and what they answered: searches, RSS, grabs and tests.
pub mod indexer_history {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "indexer_history")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub indexer_id: i64,
        pub date: DateTimeUtc,
        pub event_type: String,
        pub successful: bool,
        /// Where the request came from: the search page, a media type, the feed API.
        pub source: String,
        pub query: Option<String>,
        pub query_type: Option<String>,
        pub categories: Option<String>,
        pub results: Option<i32>,
        pub elapsed_ms: Option<i64>,
        pub title: Option<String>,
        pub message: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Where the last check for new releases of an indexer ended, for each kind of media: the newest
/// release it listed. The next check reads back to it.
pub mod indexer_feed {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "indexer_feed")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub indexer_id: i64,
        /// The kind of search the check is made with: `movie`, `tvsearch` or `music`.
        #[sea_orm(primary_key, auto_increment = false)]
        pub kind: String,
        pub published_at: DateTimeUtc,
        pub guid: Option<String>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// Which kinds of search an indexer takes part in.
pub mod app_profile {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "indexer_app_profile")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(unique)]
        pub name: String,
        pub enable_rss: bool,
        pub enable_automatic_search: bool,
        pub enable_interactive_search: bool,
        pub minimum_seeders: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A proxy indexer requests go through, for indexers with a tag in common with it.
pub mod indexer_proxy {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "indexer_proxy")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        #[sea_orm(unique)]
        pub name: String,
        pub implementation: String,
        pub settings: Json,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

macro_rules! migration {
    ($ty:ident, $name:literal) => {
        #[derive(Debug)]
        pub struct $ty;
        impl MigrationName for $ty {
            fn name(&self) -> &str {
                $name
            }
        }
    };
}

pub fn migrations() -> Vec<Box<dyn MigrationTrait>> {
    vec![Box::new(Tables), Box::new(FeedPositions)]
}

migration!(Tables, "indexers_0001_tables");
#[async_trait::async_trait]
impl MigrationTrait for Tables {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("indexer_app_profile")
                .col(big_pk_auto("id"))
                .col(string_len_uniq("name", 190))
                .col(boolean("enable_rss"))
                .col(boolean("enable_automatic_search"))
                .col(boolean("enable_interactive_search"))
                .col(integer("minimum_seeders"))
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("indexer")
                .col(big_pk_auto("id"))
                .col(string_len_uniq("name", 190))
                .col(string_len("implementation", 60))
                .col(string_len_null("definition", 190))
                .col(json_binary("settings"))
                .col(boolean("enable"))
                .col(boolean("redirect"))
                .col(integer("priority"))
                .col(big_integer("app_profile_id"))
                .col(timestamp_with_time_zone("added_at"))
                .col(json_binary_null("capabilities"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_indexer_app_profile")
                        .from("indexer", "app_profile_id")
                        .to("indexer_app_profile", "id")
                        .on_delete(ForeignKeyAction::Restrict),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("indexer_status")
                .col(big_integer("indexer_id").primary_key())
                .col(timestamp_with_time_zone_null("initial_failure"))
                .col(timestamp_with_time_zone_null("most_recent_failure"))
                .col(integer("escalation_level"))
                .col(timestamp_with_time_zone_null("disabled_till"))
                .col(text_null("last_failure_message"))
                .col(text_null("cookies"))
                .col(timestamp_with_time_zone_null("cookies_expire"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_indexer_status_indexer")
                        .from("indexer_status", "indexer_id")
                        .to("indexer", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("indexer_history")
                .col(big_pk_auto("id"))
                .col(big_integer("indexer_id"))
                .col(timestamp_with_time_zone("date"))
                .col(string_len("event_type", 40))
                .col(boolean("successful"))
                .col(string_len("source", 100))
                .col(text_null("query"))
                .col(string_len_null("query_type", 40))
                .col(string_len_null("categories", 500))
                .col(integer_null("results"))
                .col(big_integer_null("elapsed_ms"))
                .col(text_null("title"))
                .col(text_null("message"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_indexer_history_indexer")
                        .from("indexer_history", "indexer_id")
                        .to("indexer", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create().name("ix_indexer_history_date").table("indexer_history").col("date").to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_indexer_history_indexer")
                .table("indexer_history")
                .col("indexer_id")
                .col("date")
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("indexer_proxy")
                .col(big_pk_auto("id"))
                .col(string_len_uniq("name", 190))
                .col(string_len("implementation", 60))
                .col(json_binary("settings"))
                .to_owned(),
        )
        .await
    }
}

migration!(FeedPositions, "indexers_0002_feed_positions");
#[async_trait::async_trait]
impl MigrationTrait for FeedPositions {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("indexer_feed")
                .col(big_integer("indexer_id"))
                .col(string_len("kind", 40))
                .col(timestamp_with_time_zone("published_at"))
                .col(text_null("guid"))
                .primary_key(Index::create().col("indexer_id").col("kind"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_indexer_feed_indexer")
                        .from("indexer_feed", "indexer_id")
                        .to("indexer", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await
    }
}

/// Seconds an indexer is left alone after its failures, by escalation level.
pub const BACK_OFF: &[i64] =
    &[0, 60, 5 * 60, 15 * 60, 30 * 60, 60 * 60, 3 * 3600, 6 * 3600, 12 * 3600, 24 * 3600];

/// Failures this soon after the first one do not escalate further.
pub const GRACE_AFTER_FIRST_FAILURE: Duration = Duration::minutes(5);
/// Failures this soon after start-up disable an indexer for at most a few minutes.
pub const GRACE_AFTER_START: Duration = Duration::minutes(15);

/// The back-off part of a status.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BackOff {
    pub initial_failure: Option<DateTime<Utc>>,
    pub most_recent_failure: Option<DateTime<Utc>>,
    pub escalation_level: i32,
    pub disabled_till: Option<DateTime<Utc>>,
}

impl BackOff {
    fn period(&self) -> Duration {
        let level = std::cmp::min(std::cmp::max(self.escalation_level, 0) as usize, BACK_OFF.len() - 1);
        Duration::seconds(BACK_OFF[level])
    }

    /// A success lowers the level by one and lifts the back-off.
    pub fn success(&mut self) -> bool {
        if self.escalation_level == 0 {
            return false;
        }
        self.escalation_level -= 1;
        self.disabled_till = None;
        true
    }

    /// A failure: the indexer is left alone for longer the more often it fails, but not for a
    /// failure that soon follows the first one or start-up.
    pub fn failure(
        &mut self,
        now: DateTime<Utc>,
        started: DateTime<Utc>,
        minimum: Duration,
        mut escalate: bool,
    ) {
        let max = (BACK_OFF.len() - 1) as i32;
        self.most_recent_failure = Some(now);
        if self.escalation_level == 0 {
            self.initial_failure = Some(now);
            self.escalation_level = 1;
            escalate = false;
        }
        let in_start_grace = started + GRACE_AFTER_START > now;
        let in_grace = self.initial_failure.is_some_and(|f| f + GRACE_AFTER_FIRST_FAILURE > now);
        if escalate && !in_grace && !in_start_grace {
            self.escalation_level = std::cmp::min(self.escalation_level + 1, max);
        }
        if minimum > Duration::zero() {
            while self.escalation_level < max && self.period() < minimum {
                self.escalation_level += 1;
            }
        }
        if !in_grace || minimum > Duration::zero() {
            self.disabled_till = Some(now + self.period());
        }
        if in_start_grace && minimum == Duration::zero() {
            let cap = now + Duration::seconds(BACK_OFF[2]);
            if self.disabled_till.is_some_and(|d| d > cap) {
                self.disabled_till = Some(cap);
            }
        }
    }

    pub fn is_disabled(&self, now: DateTime<Utc>) -> bool {
        self.disabled_till.is_some_and(|d| d > now)
    }
}
