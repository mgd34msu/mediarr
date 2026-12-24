//! The tables of the release pipeline, for SQLite and PostgreSQL alike.
//!
//! Everything belongs to one media type (`media_type`), as each upstream application keeps
//! its own. Tags of release and delay profiles are the core's tag links, under
//! [`RELEASE_PROFILE_TAGS`] and [`DELAY_PROFILE_TAGS`].

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

/// Resource kind under which release profiles carry tags.
pub const RELEASE_PROFILE_TAGS: &str = "releaseProfile";
/// Resource kind under which delay profiles carry tags.
pub const DELAY_PROFILE_TAGS: &str = "delayProfile";

/// The definition of a quality for a media type.
pub mod quality_definition {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "quality_definition")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub quality: i32,
        pub title: String,
        pub weight: i32,
        pub min_size: Option<f64>,
        pub max_size: Option<f64>,
        pub preferred_size: Option<f64>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A quality profile; its qualities are a document, its format scores rows of their own.
pub mod quality_profile {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "quality_profile")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub name: String,
        /// Lower-cased name, unique within the media type.
        pub name_key: String,
        pub upgrade_allowed: bool,
        pub cutoff: i32,
        pub items: Json,
        pub min_format_score: i32,
        pub cutoff_format_score: i32,
        pub min_upgrade_format_score: i32,
        pub language: Option<i32>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The score a quality profile gives a custom format.
pub mod profile_format {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "quality_profile_format")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub profile_id: i64,
        #[sea_orm(primary_key, auto_increment = false)]
        pub format_id: i64,
        pub score: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A custom format; its conditions are a document.
pub mod custom_format {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "custom_format")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub name: String,
        pub name_key: String,
        pub include_when_renaming: bool,
        pub specifications: Json,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A release profile.
pub mod release_profile {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "release_profile")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub name: String,
        pub enabled: bool,
        pub required: Json,
        pub ignored: Json,
        pub preferred: Json,
        pub include_preferred_when_renaming: bool,
        pub indexer_id: Option<i64>,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A delay profile.
pub mod delay_profile {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "delay_profile")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub enable_usenet: bool,
        pub enable_torrent: bool,
        pub preferred_protocol: String,
        pub usenet_delay: i32,
        pub torrent_delay: i32,
        pub position: i32,
        pub bypass_if_highest_quality: bool,
        pub bypass_if_above_custom_format_score: bool,
        pub minimum_custom_format_score: i32,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// The naming formats of a media type, as one document.
pub mod naming_config {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, Eq, DeriveEntityModel)]
    #[sea_orm(table_name = "naming_config")]
    pub struct Model {
        #[sea_orm(primary_key, auto_increment = false)]
        pub media_type: String,
        pub config: Json,
        pub updated_at: DateTimeUtc,
    }

    #[derive(Copy, Clone, Debug, EnumIter, DeriveRelation)]
    pub enum Relation {}

    impl ActiveModelBehavior for ActiveModel {}
}

/// A release that waits to be grabbed (upstream's pending release): held back by a delay, kept
/// in reserve, or refused by every download client for now.
pub mod pending_release {
    use mediarr_db::sea_orm;
    use mediarr_db::sea_orm::entity::prelude::*;

    #[derive(Clone, Debug, PartialEq, DeriveEntityModel)]
    #[sea_orm(table_name = "pending_release")]
    pub struct Model {
        #[sea_orm(primary_key)]
        pub id: i64,
        pub media_type: String,
        pub title_id: i64,
        pub version_id: i64,
        pub item_ids: Json,
        /// The release's name.
        pub title: String,
        pub indexer: String,
        pub published_at: Option<DateTimeUtc>,
        pub added: DateTimeUtc,
        /// `delay`, `downloadClientUnavailable` or `fallback`.
        pub reason: String,
        pub quality: Option<String>,
        /// The release as the indexer gave it, decided on again at every RSS sync.
        pub resource: Json,
        /// What is sent to a download client when it is grabbed.
        pub grab: Json,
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
    vec![Box::new(Tables), Box::new(PendingReleases), Box::new(FeedInterval)]
}

// The feeds were read once an hour by default, which was stored at the first start. An hour is too
// long for what an indexer lists, so a stored hour becomes the default of today.
migration!(FeedInterval, "releases_0003_feed_interval");
#[async_trait::async_trait]
impl MigrationTrait for FeedInterval {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute(
                Query::update()
                    .table("scheduled_task")
                    .value("interval_secs", 15 * 60)
                    .and_where(Expr::col("name").eq("RssSync"))
                    .and_where(Expr::col("interval_secs").eq(60 * 60)),
            )
            .await?;
        Ok(())
    }
}

migration!(PendingReleases, "releases_0002_pending_releases");
#[async_trait::async_trait]
impl MigrationTrait for PendingReleases {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("pending_release")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(big_integer("title_id"))
                .col(big_integer("version_id"))
                .col(json_binary("item_ids"))
                .col(text("title"))
                .col(string_len("indexer", 190))
                .col(timestamp_with_time_zone_null("published_at"))
                .col(timestamp_with_time_zone("added"))
                .col(string_len("reason", 40))
                .col(string_len_null("quality", 100))
                .col(json_binary("resource"))
                .col(json_binary("grab"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_pending_release_title")
                .table("pending_release")
                .col("title_id")
                .to_owned(),
        )
        .await
    }
}

migration!(Tables, "releases_0001_tables");
#[async_trait::async_trait]
impl MigrationTrait for Tables {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("quality_definition")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(integer("quality"))
                .col(string_len("title", 190))
                .col(integer("weight"))
                .col(double_null("min_size"))
                .col(double_null("max_size"))
                .col(double_null("preferred_size"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_quality_definition_quality")
                .table("quality_definition")
                .col("media_type")
                .col("quality")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("quality_profile")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(string_len("name", 190))
                .col(string_len("name_key", 190))
                .col(boolean("upgrade_allowed"))
                .col(integer("cutoff"))
                .col(json_binary("items"))
                .col(integer("min_format_score"))
                .col(integer("cutoff_format_score"))
                .col(integer("min_upgrade_format_score"))
                .col(integer_null("language"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_quality_profile_name")
                .table("quality_profile")
                .col("media_type")
                .col("name_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("custom_format")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(string_len("name", 190))
                .col(string_len("name_key", 190))
                .col(boolean("include_when_renaming"))
                .col(json_binary("specifications"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_custom_format_name")
                .table("custom_format")
                .col("media_type")
                .col("name_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("quality_profile_format")
                .col(big_integer("profile_id"))
                .col(big_integer("format_id"))
                .col(integer("score"))
                .primary_key(Index::create().col("profile_id").col("format_id"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_quality_profile_format_profile")
                        .from("quality_profile_format", "profile_id")
                        .to("quality_profile", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_quality_profile_format_format")
                        .from("quality_profile_format", "format_id")
                        .to("custom_format", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_quality_profile_format_format")
                .table("quality_profile_format")
                .col("format_id")
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("release_profile")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(string_len("name", 190))
                .col(boolean("enabled"))
                .col(json_binary("required"))
                .col(json_binary("ignored"))
                .col(json_binary("preferred"))
                .col(boolean("include_preferred_when_renaming"))
                .col(big_integer_null("indexer_id"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_release_profile_indexer")
                        .from("release_profile", "indexer_id")
                        .to("indexer", "id")
                        .on_delete(ForeignKeyAction::SetNull),
                )
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("delay_profile")
                .col(big_pk_auto("id"))
                .col(string_len("media_type", 60))
                .col(boolean("enable_usenet"))
                .col(boolean("enable_torrent"))
                .col(string_len("preferred_protocol", 20))
                .col(integer("usenet_delay"))
                .col(integer("torrent_delay"))
                .col(integer("position"))
                .col(boolean("bypass_if_highest_quality"))
                .col(boolean("bypass_if_above_custom_format_score"))
                .col(integer("minimum_custom_format_score"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_delay_profile_position")
                .table("delay_profile")
                .col("media_type")
                .col("position")
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("naming_config")
                .col(string_len("media_type", 60).primary_key())
                .col(json_binary("config"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await
    }
}
