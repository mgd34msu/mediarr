//! Schema of the notification tables, for both database engines. A migration is never edited
//! once released, only followed by a new one.

use mediarr_db::sea_orm::DbErr;
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;

pub fn all() -> Vec<Box<dyn MigrationTrait>> {
    vec![
        Box::new(Notifications),
        Box::new(ImportComplete),
        Box::new(SubtitleTrigger),
        Box::new(MusicEvents),
        Box::new(MaintenanceTrigger),
        Box::new(RequestNotices),
        Box::new(MediaTypes),
    ]
}

/// The setting to be told about some media types only.
#[derive(Debug)]
pub struct MediaTypes;

impl MigrationName for MediaTypes {
    fn name(&self) -> &str {
        "notifications_0007_media_types"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for MediaTypes {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter().table("notification").add_column(json_binary_null("media_types")).to_owned(),
        )
        .await
    }
}

/// The settings to send request and issue notices, and the browsers that take push messages.
#[derive(Debug)]
pub struct RequestNotices;

impl MigrationName for RequestNotices {
    fn name(&self) -> &str {
        "notifications_0006_request_notices"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for RequestNotices {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter().table("notification").add_column(boolean("on_request").default(false)).to_owned(),
        )
        .await?;
        m.alter_table(
            Table::alter().table("notification").add_column(json_binary_null("request_types")).to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("user_push_subscription")
                .if_not_exists()
                .col(big_pk_auto("id"))
                .col(big_integer("user_id"))
                .col(text("endpoint"))
                .col(string_len("p256dh", 200))
                .col(string_len("auth", 100))
                .col(text_null("user_agent"))
                .col(timestamp_with_time_zone("created_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ix_user_push_subscription_user")
                .table("user_push_subscription")
                .col("user_id")
                .to_owned(),
        )
        .await
    }
}

/// The settings to be told of what music adds: an album deleted, tags written, a download
/// failed, files that could not be imported.
#[derive(Debug)]
pub struct MusicEvents;

impl MigrationName for MusicEvents {
    fn name(&self) -> &str {
        "notifications_0004_music_events"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for MusicEvents {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        // One column a statement: SQLite adds only one at a time.
        for column in ["on_item_delete", "on_retag", "on_download_failure", "on_import_failure"] {
            m.alter_table(
                Table::alter().table("notification").add_column(boolean(column).default(false)).to_owned(),
            )
            .await?;
        }
        Ok(())
    }
}

/// The setting to be told when every file of a download was imported.
#[derive(Debug)]
pub struct ImportComplete;

impl MigrationName for ImportComplete {
    fn name(&self) -> &str {
        "notifications_0002_import_complete"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for ImportComplete {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table("notification")
                .add_column(boolean("on_import_complete").default(false))
                .to_owned(),
        )
        .await
    }
}

#[derive(Debug)]
pub struct Notifications;

impl MigrationName for Notifications {
    fn name(&self) -> &str {
        "notifications_0001_notifications"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for Notifications {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("notification")
                .col(big_pk_auto("id"))
                .col(string_len("name", 200))
                .col(string_len("name_key", 200))
                .col(string_len("implementation", 60))
                .col(json_binary("settings"))
                .col(boolean("on_grab"))
                .col(boolean("on_download"))
                .col(boolean("on_upgrade"))
                .col(boolean("on_rename"))
                .col(boolean("on_title_added"))
                .col(boolean("on_title_delete"))
                .col(boolean("on_file_delete"))
                .col(boolean("on_file_delete_for_upgrade"))
                .col(boolean("on_health_issue"))
                .col(boolean("include_health_warnings"))
                .col(boolean("on_health_restored"))
                .col(boolean("on_application_update"))
                .col(boolean("on_manual_interaction_required"))
                .col(json_binary("tags"))
                .col(timestamp_with_time_zone("created_at"))
                .col(timestamp_with_time_zone("updated_at"))
                .to_owned(),
        )
        .await?;
        m.create_index(
            Index::create()
                .name("ux_notification_name_key")
                .table("notification")
                .col("name_key")
                .unique()
                .to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("notification_status")
                .col(big_integer("notification_id").primary_key())
                .col(timestamp_with_time_zone_null("initial_failure"))
                .col(timestamp_with_time_zone_null("most_recent_failure"))
                .col(integer("escalation_level"))
                .col(timestamp_with_time_zone_null("disabled_till"))
                .col(text_null("last_error"))
                .to_owned(),
        )
        .await
    }
}

/// The trigger for downloaded subtitles.
#[derive(Debug)]
pub struct SubtitleTrigger;

impl MigrationName for SubtitleTrigger {
    fn name(&self) -> &str {
        "notifications_0003_subtitle_trigger"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for SubtitleTrigger {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table("notification")
                .add_column(boolean("on_subtitle_download").default(false))
                .to_owned(),
        )
        .await
    }
}

/// The trigger for the TRaSH guide sync and maintenance rules.
#[derive(Debug)]
pub struct MaintenanceTrigger;

impl MigrationName for MaintenanceTrigger {
    fn name(&self) -> &str {
        "notifications_0005_maintenance_trigger"
    }
}

#[async_trait::async_trait]
impl MigrationTrait for MaintenanceTrigger {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(
            Table::alter()
                .table("notification")
                .add_column(boolean("on_maintenance").default(false))
                .to_owned(),
        )
        .await
    }
}
