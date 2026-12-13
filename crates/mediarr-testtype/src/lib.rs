//! Audiobooks: a media type that exists only to be a fourth one.
//!
//! Movies, series and music are what Mediarr ships. This crate adds a media type the core was
//! never told about, using nothing but [`MediaModule`]: its own table, settings, command,
//! scheduled task, health check and housekeeping. If it works, a later media type needs no
//! change to the core. It is never part of the shipped program.

use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Core;
use mediarr_core::commands::{CommandContext, CommandHandler};
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_core::media::library::{Library, ListQuery};
use mediarr_core::media::{
    DataField, DataKind, ItemKind, MediaModule, MediaTypeDescriptor, SettingField, SettingsSection, SortKey,
};
use mediarr_core::scheduler::TaskDefinition;
use mediarr_core::settings::{Section, SettingsStore};
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, Set};
use mediarr_db::sea_orm_migration::MigrationTrait;
use mediarr_db::{Db, Timestamp};

pub mod check;
mod migration;

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "audiobook";
pub const CHECK_AUDIOBOOKS: &str = "CheckAudiobooks";

#[derive(Debug, Default, Clone, Copy)]
pub struct Audiobooks;

impl MediaModule for Audiobooks {
    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "audiobooks".into(),
            label: "Audiobook".into(),
            plural: "Audiobooks".into(),
            title_label: "Audiobook".into(),
            title_plural: "Audiobooks".into(),
            icon: "headphones".into(),
            icon_path: "M4 14v-2a8 8 0 0 1 16 0v2 M4 14h3v6H5a1 1 0 0 1-1-1z M20 14h-3v6h2a1 1 0 0 0 1-1z"
                .into(),
            item_kinds: vec![
                ItemKind::new("chapter", "Chapter", "Chapters", true).fields(vec![
                    DataField::new("minutes", "Minutes", DataKind::Integer).in_list().sortable(),
                ]),
            ],
            default_version_name: "Unabridged".into(),
            title_fields: vec![
                DataField::new("narrator", "Narrator", DataKind::Text).in_list().sortable(),
                DataField::new("hours", "Hours", DataKind::Integer).in_list().sortable(),
                DataField::new("published", "Published", DataKind::Date),
                DataField::new("dramatised", "Dramatised", DataKind::Boolean),
            ],
            version_fields: vec![
                SettingField::boolean(
                    "abridged",
                    "Abridged",
                    "Whether this version is the shortened reading.",
                    false,
                ),
                SettingField::one_of(
                    "format",
                    "Format",
                    "The kind of file this version is kept as.",
                    &[("m4b", "One file with chapters"), ("mp3", "One file per chapter")],
                    "m4b",
                ),
                SettingField::integer(
                    "speedPercent",
                    "Speed",
                    "How fast the reading is played, in percent.",
                    50..=300,
                    100,
                ),
                SettingField::text("shelf", "Shelf", "A name for where this version is kept.", 40, ""),
            ],
            settings: vec![SettingsSection {
                key: AudiobookSettings::KEY.into(),
                label: "Audiobooks".into(),
                fields: vec![SettingField::integer(
                    "checkHistoryDays",
                    "Check history",
                    "Days the record of a check is kept.",
                    1..=365,
                    30,
                )],
            }],
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("year", "Year"),
                SortKey::new("data.narrator", "Narrator"),
                SortKey::new("data.hours", "Hours"),
            ],
        }
    }

    fn check_title_data(&self, data: &serde_json::Value) -> std::result::Result<(), String> {
        match data.get("hours").and_then(serde_json::Value::as_i64) {
            Some(hours) if hours < 0 => Err(format!("an audiobook cannot last {hours} hours")),
            _ => Ok(()),
        }
    }

    fn check_version_data(&self, data: &serde_json::Value) -> std::result::Result<(), String> {
        // Two settings that do not go together: the shortened reading comes as one file.
        if data["abridged"] == true && data["format"] == "mp3" {
            return Err("an abridged version is kept as one file with chapters".into());
        }
        Ok(())
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        vec![Box::new(migration::Checks)]
    }

    fn register_settings(&self, settings: &SettingsStore) {
        settings.register::<AudiobookSettings>();
    }

    fn commands(&self, core: &Core) -> Vec<Arc<dyn CommandHandler>> {
        vec![Arc::new(CheckAudiobooks { db: core.db().clone(), library: core.library().clone() })]
    }

    fn scheduled_tasks(&self) -> Vec<TaskDefinition> {
        vec![
            TaskDefinition::every(CHECK_AUDIOBOOKS, Duration::from_secs(12 * 3600))
                .min(Duration::from_secs(600)),
        ]
    }

    fn health_checks(&self, core: &Core) -> Vec<Arc<dyn HealthCheck>> {
        vec![Arc::new(WithoutChapters { library: core.library().clone() })]
    }

    fn housekeeping(&self, core: &Core) -> Vec<Arc<dyn HousekeepingJob>> {
        vec![Arc::new(OldChecks { db: core.db().clone(), settings: core.settings().clone() })]
    }
}

/// Settings of the audiobooks area.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AudiobookSettings {
    /// Days the record of a check is kept.
    pub check_history_days: u32,
}

impl Default for AudiobookSettings {
    fn default() -> Self {
        Self { check_history_days: 30 }
    }
}

impl Section for AudiobookSettings {
    const KEY: &'static str = "audiobooks";

    fn validate(&self) -> std::result::Result<(), String> {
        if !(1..=365).contains(&self.check_history_days) {
            return Err("audiobook checks are kept for 1 to 365 days".into());
        }
        Ok(())
    }
}

/// What one check found for one audiobook.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Check {
    pub title_id: i64,
    pub chapters: i32,
    pub checked_at: Timestamp,
}

/// Writes down that an audiobook was checked. Used by the command; public so that a test can
/// write a check from long ago.
pub async fn record_check(db: &Db, found: &Check) -> Result<(), mediarr_db::sea_orm::DbErr> {
    check::ActiveModel {
        title_id: Set(found.title_id),
        chapters: Set(found.chapters),
        checked_at: Set(found.checked_at),
        ..Default::default()
    }
    .insert(db.conn())
    .await?;
    Ok(())
}

/// Every recorded check, oldest first.
pub async fn recorded_checks(db: &Db) -> Result<Vec<Check>, mediarr_db::sea_orm::DbErr> {
    let rows = check::Entity::find()
        .order_by_asc(check::Column::CheckedAt)
        .order_by_asc(check::Column::Id)
        .all(db.conn())
        .await?;
    Ok(rows
        .into_iter()
        .map(|r| Check { title_id: r.title_id, chapters: r.chapters, checked_at: r.checked_at })
        .collect())
}

/// Counts the chapters of every audiobook and records what it found.
struct CheckAudiobooks {
    db: Db,
    library: Library,
}

#[async_trait::async_trait]
impl CommandHandler for CheckAudiobooks {
    fn name(&self) -> &'static str {
        CHECK_AUDIOBOOKS
    }

    async fn run(
        &self,
        ctx: &CommandContext,
        _body: serde_json::Value,
    ) -> std::result::Result<Option<String>, String> {
        let (mut books, mut chapters, mut page) = (0u64, 0i64, 1u64);
        loop {
            let query = ListQuery { page, page_size: 100, ..ListQuery::default() };
            let listed = self.library.list(MEDIA_TYPE, &query).await.map_err(|e| e.to_string())?;
            if listed.records.is_empty() {
                break;
            }
            for title in &listed.records {
                if ctx.is_cancelled() {
                    return Err("stopped on request".into());
                }
                ctx.progress(format!("Checking {}", title.name)).await;
                let detail = self.library.get_title(title.id).await.map_err(|e| e.to_string())?;
                let found = i32::try_from(detail.items.len()).map_err(|e| e.to_string())?;
                let check = Check { title_id: title.id, chapters: found, checked_at: mediarr_db::now() };
                record_check(&self.db, &check).await.map_err(|e| e.to_string())?;
                books += 1;
                chapters += i64::from(found);
            }
            page += 1;
        }
        Ok(Some(format!("Checked {books} audiobooks with {chapters} chapters")))
    }
}

/// Audiobooks that were added without any chapter.
struct WithoutChapters {
    library: Library,
}

impl WithoutChapters {
    async fn count(&self) -> mediarr_core::Result<u64> {
        let (mut empty, mut page) = (0u64, 1u64);
        loop {
            let query = ListQuery { page, page_size: 100, ..ListQuery::default() };
            let listed = self.library.list(MEDIA_TYPE, &query).await?;
            if listed.records.is_empty() {
                return Ok(empty);
            }
            for title in &listed.records {
                if self.library.get_title(title.id).await?.items.is_empty() {
                    empty += 1;
                }
            }
            page += 1;
        }
    }
}

#[async_trait::async_trait]
impl HealthCheck for WithoutChapters {
    fn name(&self) -> &'static str {
        "AudiobookChapters"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["title"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        match self.count().await {
            Ok(0) => Vec::new(),
            Ok(1) => vec![HealthIssue::new(Level::Warning, "1 audiobook has no chapters")],
            Ok(n) => vec![HealthIssue::new(Level::Warning, format!("{n} audiobooks have no chapters"))],
            Err(e) => vec![HealthIssue::new(Level::Error, format!("Audiobooks could not be read: {e}"))],
        }
    }
}

/// Removes the records of checks older than the configured number of days.
struct OldChecks {
    db: Db,
    settings: SettingsStore,
}

#[async_trait::async_trait]
impl HousekeepingJob for OldChecks {
    fn name(&self) -> &'static str {
        "audiobook checks"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        let days = self.settings.get::<AudiobookSettings>().check_history_days;
        let before = mediarr_db::now() - chrono::Duration::days(i64::from(days));
        let removed = check::Entity::delete_many()
            .filter(check::Column::CheckedAt.lt(before))
            .exec(self.db.conn())
            .await
            .map_err(|e| e.to_string())?
            .rows_affected;
        Ok(format!("removed {removed} older than {days} days"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_fourth_type_declares_one_of_everything_a_descriptor_can_hold() {
        let descriptor = Audiobooks.descriptor();
        descriptor.validate().unwrap();
        assert_eq!((descriptor.id.as_str(), descriptor.area.as_str()), ("audiobook", "audiobooks"));
        let kinds: Vec<_> = descriptor.item_kinds.iter().map(|k| (k.id.as_str(), k.numbered)).collect();
        assert_eq!(kinds, [("chapter", true)]);
        // Every kind of data field and every kind of setting occurs, so that an interface
        // which shows this type from its descriptor alone has shown them all.
        let data: std::collections::BTreeSet<_> =
            descriptor.title_fields.iter().map(|f| format!("{:?}", f.kind)).collect();
        assert_eq!(data.into_iter().collect::<Vec<_>>(), ["Boolean", "Date", "Integer", "Text"]);
        let settings: Vec<_> = descriptor
            .version_fields
            .iter()
            .map(|f| serde_json::to_value(&f.kind).unwrap()["type"].as_str().unwrap().to_string())
            .collect();
        assert_eq!(settings, ["boolean", "oneOf", "integer", "text"]);
        assert_eq!(descriptor.settings.len(), 1);
        assert_eq!(descriptor.settings[0].key, AudiobookSettings::KEY);
        // The declared default is the section's own.
        assert_eq!(
            descriptor.settings[0].fields[0].default,
            serde_json::json!(AudiobookSettings::default().check_history_days)
        );
    }

    #[test]
    fn the_module_checks_what_only_it_can_know() {
        use serde_json::json;
        Audiobooks.check_title_data(&json!({ "hours": 12 })).unwrap();
        assert_eq!(
            Audiobooks.check_title_data(&json!({ "hours": -1 })).unwrap_err(),
            "an audiobook cannot last -1 hours"
        );
        Audiobooks.check_version_data(&json!({ "abridged": true, "format": "m4b" })).unwrap();
        Audiobooks.check_version_data(&json!({ "abridged": false, "format": "mp3" })).unwrap();
        assert_eq!(
            Audiobooks.check_version_data(&json!({ "abridged": true, "format": "mp3" })).unwrap_err(),
            "an abridged version is kept as one file with chapters"
        );
    }
}
