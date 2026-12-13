//! Settings that can change while the application runs, stored in the database.
//!
//! Settings are grouped into sections. A section is a plain struct with defaults for every
//! field, so a section that was never saved, or was saved by an older version without some
//! field, still loads.

use std::collections::HashMap;
use std::sync::{Arc, RwLock};

use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::OnConflict;
use mediarr_db::sea_orm::{EntityTrait, QueryOrder};

use crate::entity::setting;
use crate::error::{Error, Result};
use crate::events::{Action, EventBus};

/// A group of settings saved and loaded together.
pub trait Section: serde::Serialize + serde::de::DeserializeOwned + Default + Send + Sync {
    /// Storage key and API name, for example `general`.
    const KEY: &'static str;

    /// Rejects values that must not be saved. The message is shown to the user.
    fn validate(&self) -> std::result::Result<(), String> {
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct SettingsStore {
    db: Db,
    events: EventBus,
    cache: Arc<RwLock<HashMap<String, serde_json::Value>>>,
}

impl SettingsStore {
    /// Loads every saved section into memory.
    pub async fn load(db: Db, events: EventBus) -> Result<Self> {
        let rows = setting::Entity::find().order_by_asc(setting::Column::Key).all(db.conn()).await?;
        let cache = rows.into_iter().map(|r| (r.key, r.value)).collect();
        Ok(Self { db, events, cache: Arc::new(RwLock::new(cache)) })
    }

    /// The section as saved, with defaults for anything missing.
    pub fn get<S: Section>(&self) -> S {
        let cache = self.cache.read().unwrap_or_else(|e| e.into_inner());
        match cache.get(S::KEY) {
            // A stored document that no longer fits the section falls back to defaults rather
            // than making the application unusable; the stored value stays until replaced.
            Some(value) => serde_json::from_value(value.clone()).unwrap_or_default(),
            None => S::default(),
        }
    }

    /// Validates and saves the section, then tells subscribers it changed.
    pub async fn set<S: Section>(&self, section: &S) -> Result<()> {
        section.validate().map_err(Error::Invalid)?;
        let value = serde_json::to_value(section).map_err(|e| Error::Internal(e.to_string()))?;
        self.set_raw(S::KEY, value).await
    }

    /// The raw stored document of a section, if it was ever saved.
    pub fn get_raw(&self, key: &str) -> Option<serde_json::Value> {
        self.cache.read().unwrap_or_else(|e| e.into_inner()).get(key).cloned()
    }

    pub async fn set_raw(&self, key: &str, value: serde_json::Value) -> Result<()> {
        if key.is_empty() || key.len() > 190 {
            return Err(Error::invalid("a settings key must be 1 to 190 characters"));
        }
        let row = setting::ActiveModel {
            key: Set(key.to_string()),
            value: Set(value.clone()),
            updated_at: Set(mediarr_db::now()),
        };
        setting::Entity::insert(row)
            .on_conflict(
                OnConflict::column(setting::Column::Key)
                    .update_columns([setting::Column::Value, setting::Column::UpdatedAt])
                    .to_owned(),
            )
            .exec(self.db.conn())
            .await?;
        self.cache.write().unwrap_or_else(|e| e.into_inner()).insert(key.to_string(), value.clone());
        self.events.publish(&format!("settings/{key}"), Action::Updated, None, &value);
        Ok(())
    }
}
