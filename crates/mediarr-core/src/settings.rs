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

    /// Fills in what this section leaves to another one, when it is read by its type. What
    /// is stored, and so what the API shows and saves by name, stays as it is.
    fn complete(&mut self, _settings: &SettingsStore) {}
}

/// Turns a document into the section's full, validated form.
type Check = Arc<dyn Fn(serde_json::Value) -> std::result::Result<serde_json::Value, String> + Send + Sync>;

#[derive(Clone)]
pub struct SettingsStore {
    db: Db,
    events: EventBus,
    cache: Arc<RwLock<HashMap<String, serde_json::Value>>>,
    /// The sections that can be read and written by name.
    known: Arc<RwLock<HashMap<&'static str, Check>>>,
    /// Held while a section is saved: the write to the database and the change of the copy in
    /// memory are one step, so two saves at once cannot leave the two holding different values.
    saving: Arc<tokio::sync::Mutex<()>>,
}

impl std::fmt::Debug for SettingsStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SettingsStore").field("sections", &self.sections()).finish_non_exhaustive()
    }
}

impl SettingsStore {
    /// Loads every saved section into memory.
    pub async fn load(db: Db, events: EventBus) -> Result<Self> {
        let rows = setting::Entity::find().order_by_asc(setting::Column::Key).all(db.conn()).await?;
        let cache = rows.into_iter().map(|r| (r.key, r.value)).collect();
        Ok(Self {
            db,
            events,
            cache: Arc::new(RwLock::new(cache)),
            known: Arc::default(),
            saving: Arc::default(),
        })
    }

    /// The section as saved, with defaults for anything missing and with what it leaves to
    /// another section ([`Section::complete`]).
    pub fn get<S: Section>(&self) -> S {
        let mut section: S = self.stored();
        section.complete(self);
        section
    }

    /// The section as saved, with defaults for anything missing, and nothing else.
    pub(crate) fn stored<S: Section>(&self) -> S {
        let cache = self.cache.read().unwrap_or_else(|e| e.into_inner());
        match cache.get(S::KEY) {
            // A stored document that no longer fits the section falls back to defaults rather
            // than making the application unusable; the stored value stays until replaced.
            Some(value) => serde_json::from_value(value.clone()).unwrap_or_default(),
            None => S::default(),
        }
    }

    /// Validates and saves the section, then tells subscribers that it changed, not to what.
    pub async fn set<S: Section>(&self, section: &S) -> Result<()> {
        section.validate().map_err(Error::Invalid)?;
        let value = serde_json::to_value(section).map_err(|e| Error::Internal(e.to_string()))?;
        self.set_raw(S::KEY, value).await
    }

    /// Makes a section readable and writable by its name, for callers that do not know its
    /// type, such as the settings API.
    pub fn register<S: Section>(&self) {
        let check: Check = Arc::new(|value| {
            let section: S = serde_json::from_value(value).map_err(|e| e.to_string())?;
            section.validate()?;
            serde_json::to_value(&section).map_err(|e| e.to_string())
        });
        self.known.write().unwrap_or_else(|e| e.into_inner()).insert(S::KEY, check);
    }

    /// Names of the registered sections, sorted.
    pub fn sections(&self) -> Vec<&'static str> {
        let mut names: Vec<&'static str> =
            self.known.read().unwrap_or_else(|e| e.into_inner()).keys().copied().collect();
        names.sort_unstable();
        names
    }

    fn check(&self, key: &str) -> Result<Check> {
        self.known
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(key)
            .cloned()
            .ok_or_else(|| Error::not_found(format!("settings section {key}")))
    }

    /// A registered section as a document: what is saved, with defaults for anything missing.
    pub fn get_named(&self, key: &str) -> Result<serde_json::Value> {
        let check = self.check(key)?;
        let stored = self.get_raw(key).unwrap_or_else(|| serde_json::json!({}));
        // The same fallback as `get`: a stored document that no longer fits gives defaults.
        check(stored).or_else(|_| check(serde_json::json!({}))).map_err(Error::Internal)
    }

    /// The document a registered section has when nothing was ever saved for it.
    pub fn defaults_named(&self, key: &str) -> Result<serde_json::Value> {
        self.check(key)?(serde_json::json!({})).map_err(Error::Internal)
    }

    /// Validates and saves a registered section given as a document. Fields that are left
    /// out get their defaults; a field of the wrong type or a value the section refuses is an
    /// error and nothing is saved.
    pub async fn set_named(&self, key: &str, value: serde_json::Value) -> Result<serde_json::Value> {
        let check = self.check(key)?;
        if !value.is_object() {
            return Err(Error::invalid("settings are given as an object"));
        }
        let full = check(value).map_err(Error::Invalid)?;
        self.set_raw(key, full.clone()).await?;
        Ok(full)
    }

    /// The raw stored document of a section, if it was ever saved.
    pub fn get_raw(&self, key: &str) -> Option<serde_json::Value> {
        self.cache.read().unwrap_or_else(|e| e.into_inner()).get(key).cloned()
    }

    pub async fn set_raw(&self, key: &str, value: serde_json::Value) -> Result<()> {
        self.events.allow_change()?;
        if key.is_empty() || key.len() > 190 {
            return Err(Error::invalid("a settings key must be 1 to 190 characters"));
        }
        crate::text::check("a settings key", key, 190)?;
        crate::text::check_json("a setting", &value)?;
        crate::text::json("a settings document", &value)?;
        // One save at a time per store, from the write to the database to the copy in
        // memory: whichever save reaches the database last is also the one the memory holds.
        let saving = self.saving.lock().await;
        let stored = &value;
        self.db
            .write(|txn| async move {
                let row = setting::ActiveModel {
                    key: Set(key.to_string()),
                    value: Set(stored.clone()),
                    updated_at: Set(mediarr_db::now()),
                };
                setting::Entity::insert(row)
                    .on_conflict(
                        OnConflict::column(setting::Column::Key)
                            .update_columns([setting::Column::Value, setting::Column::UpdatedAt])
                            .to_owned(),
                    )
                    .exec(&*txn)
                    .await?;
                Ok::<(), Error>(())
            })
            .await?;
        self.cache.write().unwrap_or_else(|e| e.into_inner()).insert(key.to_string(), value);
        drop(saving);
        // Only which section changed is announced, never what is in it: many sections hold a
        // password or a key, and the event stream reaches more people than may read them.
        // Whoever needs the new values reads the section.
        self.events.publish(&format!("settings/{key}"), Action::Updated, None, &serde_json::Value::Null);
        Ok(())
    }
}
