//! What a media type is, as far as the core is concerned.
//!
//! Movies, series and music are modules that implement [`MediaModule`]. The core knows them
//! only through that trait: it asks each module what it is called, how its titles break down
//! into items, and what it contributes (schema, commands, scheduled tasks, health checks).
//! Adding a media type means writing a module; nothing in the core changes.

pub mod library;

use std::sync::Arc;

use mediarr_db::sea_orm_migration::MigrationTrait;

use crate::error::{Error, Result};

/// One level of the items below a title, for example `season` or `episode`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ItemKind {
    pub id: String,
    pub label: String,
    pub plural: String,
    /// Whether items of this kind are ordered by number (seasons, episodes, tracks).
    pub numbered: bool,
}

impl ItemKind {
    pub fn new(id: &str, label: &str, plural: &str, numbered: bool) -> Self {
        Self { id: id.into(), label: label.into(), plural: plural.into(), numbered }
    }
}

/// How a media type presents itself. Everything the interface needs to give the type its own
/// area comes from here.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaTypeDescriptor {
    /// Stable identifier stored with every title, for example `movie`.
    pub id: String,
    /// Name of the area in the interface and in URLs, for example `movies`.
    pub area: String,
    pub label: String,
    pub plural: String,
    /// What one title is called, for example `Series` or `Artist`.
    pub title_label: String,
    pub title_plural: String,
    /// Name of an icon in the interface's icon set.
    pub icon: String,
    /// The levels of items below a title, outermost first. Empty when the title itself is the
    /// only thing tracked, as with movies.
    pub item_kinds: Vec<ItemKind>,
    /// Name given to a title's first version.
    pub default_version_name: String,
}

fn is_slug(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && s.len() <= 60
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

impl MediaTypeDescriptor {
    pub fn validate(&self) -> Result<()> {
        if !is_slug(&self.id) {
            return Err(Error::invalid(format!(
                "media type id {:?} must be lower-case letters, digits and dashes, starting with a letter",
                self.id
            )));
        }
        if !is_slug(&self.area) {
            return Err(Error::invalid(format!(
                "media type {}: area {:?} is not a valid name",
                self.id, self.area
            )));
        }
        for text in
            [&self.label, &self.plural, &self.title_label, &self.title_plural, &self.default_version_name]
        {
            if text.trim().is_empty() {
                return Err(Error::invalid(format!("media type {}: every label must be filled in", self.id)));
            }
        }
        for (i, kind) in self.item_kinds.iter().enumerate() {
            if !is_slug(&kind.id) {
                return Err(Error::invalid(format!(
                    "media type {}: item kind {:?} is not a valid name",
                    self.id, kind.id
                )));
            }
            if self.item_kinds[..i].iter().any(|k| k.id == kind.id) {
                return Err(Error::invalid(format!(
                    "media type {}: item kind {} is listed twice",
                    self.id, kind.id
                )));
            }
        }
        Ok(())
    }

    /// The kind an item must have at `depth` below the title (0 is directly below).
    pub fn kind_at(&self, depth: usize) -> Option<&ItemKind> {
        self.item_kinds.get(depth)
    }
}

/// A media type plugged into the core.
pub trait MediaModule: Send + Sync + 'static {
    fn descriptor(&self) -> MediaTypeDescriptor;

    /// Schema owned by the module, applied after the core's own.
    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        Vec::new()
    }

    /// Sections of settings the module owns, registered so they can be read and changed by
    /// name.
    fn register_settings(&self, _settings: &crate::settings::SettingsStore) {}

    /// Commands the module can run.
    ///
    /// The hooks that receive the core take from it the services they need. They must not
    /// keep the core itself: it owns what they return, and would never be released.
    fn commands(&self, _core: &crate::Core) -> Vec<Arc<dyn crate::commands::CommandHandler>> {
        Vec::new()
    }

    /// Work the module wants done on a schedule, by the name of one of its commands.
    fn scheduled_tasks(&self) -> Vec<crate::scheduler::TaskDefinition> {
        Vec::new()
    }

    /// Conditions the module wants reported on the health page.
    fn health_checks(&self, _core: &crate::Core) -> Vec<Arc<dyn crate::health::HealthCheck>> {
        Vec::new()
    }

    /// History the module keeps and wants trimmed by the daily housekeeping.
    fn housekeeping(&self, _core: &crate::Core) -> Vec<Arc<dyn crate::housekeeping::HousekeepingJob>> {
        Vec::new()
    }
}

/// The media types this process knows.
#[derive(Clone, Default)]
pub struct MediaRegistry {
    modules: Arc<Vec<(MediaTypeDescriptor, Arc<dyn MediaModule>)>>,
}

impl std::fmt::Debug for MediaRegistry {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.modules.iter().map(|(d, _)| &d.id)).finish()
    }
}

impl MediaRegistry {
    pub fn new(modules: Vec<Arc<dyn MediaModule>>) -> Result<Self> {
        let mut out: Vec<(MediaTypeDescriptor, Arc<dyn MediaModule>)> = Vec::new();
        for module in modules {
            let descriptor = module.descriptor();
            descriptor.validate()?;
            if out.iter().any(|(d, _)| d.id == descriptor.id) {
                return Err(Error::invalid(format!("media type {} is registered twice", descriptor.id)));
            }
            if out.iter().any(|(d, _)| d.area == descriptor.area) {
                return Err(Error::invalid(format!("two media types use the area name {}", descriptor.area)));
            }
            out.push((descriptor, module));
        }
        Ok(Self { modules: Arc::new(out) })
    }

    /// Descriptors in registration order.
    pub fn descriptors(&self) -> Vec<MediaTypeDescriptor> {
        self.modules.iter().map(|(d, _)| d.clone()).collect()
    }

    pub fn modules(&self) -> impl Iterator<Item = &Arc<dyn MediaModule>> {
        self.modules.iter().map(|(_, m)| m)
    }

    pub fn get(&self, id: &str) -> Option<&MediaTypeDescriptor> {
        self.modules.iter().map(|(d, _)| d).find(|d| d.id == id)
    }

    /// The descriptor of a media type, or an error naming the known ones.
    pub fn require(&self, id: &str) -> Result<&MediaTypeDescriptor> {
        self.get(id).ok_or_else(|| {
            let known: Vec<&str> = self.modules.iter().map(|(d, _)| d.id.as_str()).collect();
            Error::invalid(format!("unknown media type {id:?}; known types: {}", known.join(", ")))
        })
    }

    pub fn is_empty(&self) -> bool {
        self.modules.is_empty()
    }
}
