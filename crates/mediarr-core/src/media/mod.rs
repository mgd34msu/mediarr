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

/// Names the interface and the server use for their own top-level addresses. A media type's
/// area sits beside them in URLs, so it cannot have one of these names.
pub const RESERVED_AREAS: &[&str] = &[
    "activity", "api", "assets", "calendar", "discover", "login", "logout", "requests", "search", "settings",
    "setup", "system", "users", "wanted",
];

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
        if RESERVED_AREAS.contains(&self.area.as_str()) {
            return Err(Error::invalid(format!(
                "media type {}: the area name {:?} is used by the application itself",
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

    /// What the module needs from the extensions of the application, each need as a value of
    /// a type the extension defines (see [`crate::extension`]). A module that declares
    /// nothing is left alone by every extension.
    fn declarations(&self) -> crate::extension::Declarations {
        crate::extension::Declarations::new()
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

#[cfg(test)]
mod tests {
    use super::*;

    struct Plain(MediaTypeDescriptor);

    impl MediaModule for Plain {
        fn descriptor(&self) -> MediaTypeDescriptor {
            self.0.clone()
        }
    }

    fn comics() -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: "comic".into(),
            area: "comics".into(),
            label: "Comic".into(),
            plural: "Comics".into(),
            title_label: "Series".into(),
            title_plural: "Series".into(),
            icon: "generic".into(),
            item_kinds: vec![
                ItemKind::new("volume", "Volume", "Volumes", true),
                ItemKind::new("issue", "Issue", "Issues", true),
            ],
            default_version_name: "Standard".into(),
        }
    }

    fn registry_of(descriptors: Vec<MediaTypeDescriptor>) -> Result<MediaRegistry> {
        MediaRegistry::new(
            descriptors.into_iter().map(|d| Arc::new(Plain(d)) as Arc<dyn MediaModule>).collect(),
        )
    }

    fn refusal(result: Result<impl std::fmt::Debug>) -> String {
        match result {
            Err(Error::Invalid(message)) => message,
            other => panic!("expected a refusal, got {other:?}"),
        }
    }

    #[test]
    fn a_well_formed_descriptor_is_accepted() {
        comics().validate().unwrap();
        assert_eq!(registry_of(vec![comics()]).unwrap().descriptors(), vec![comics()]);
        assert_eq!(comics().kind_at(1).map(|k| k.id.as_str()), Some("issue"));
        assert!(comics().kind_at(2).is_none());
    }

    #[test]
    fn names_that_cannot_stand_in_an_address_are_refused() {
        for bad in ["", "Comics", "comic books", "9lives", "comics/new", "-comics", "cömics"] {
            let message = refusal(MediaTypeDescriptor { area: bad.into(), ..comics() }.validate());
            assert!(message.contains("not a valid name"), "{bad:?}: {message}");
            refusal(MediaTypeDescriptor { id: bad.into(), ..comics() }.validate());
        }
    }

    #[test]
    fn an_area_cannot_take_a_name_the_application_uses_itself() {
        for reserved in RESERVED_AREAS {
            let message = refusal(MediaTypeDescriptor { area: (*reserved).into(), ..comics() }.validate());
            assert!(message.contains("used by the application itself"), "{reserved}: {message}");
        }
        // The addresses the interface serves today are all in the list.
        for used in ["api", "assets", "system", "settings"] {
            assert!(RESERVED_AREAS.contains(&used), "{used}");
        }
        // Every reserved name is one a media type could otherwise have used.
        assert!(RESERVED_AREAS.iter().all(|name| is_slug(name)));
    }

    #[test]
    fn empty_labels_and_repeated_item_kinds_are_refused() {
        for blank in [
            MediaTypeDescriptor { label: " ".into(), ..comics() },
            MediaTypeDescriptor { plural: String::new(), ..comics() },
            MediaTypeDescriptor { title_label: String::new(), ..comics() },
            MediaTypeDescriptor { title_plural: "\t".into(), ..comics() },
            MediaTypeDescriptor { default_version_name: String::new(), ..comics() },
        ] {
            assert!(refusal(blank.validate()).contains("every label"));
        }
        let twice = vec![
            ItemKind::new("issue", "Issue", "Issues", true),
            ItemKind::new("issue", "Issue", "Issues", true),
        ];
        assert!(
            refusal(MediaTypeDescriptor { item_kinds: twice, ..comics() }.validate())
                .contains("listed twice")
        );
        let unnamed = vec![ItemKind::new("Issue No", "Issue", "Issues", true)];
        assert!(
            refusal(MediaTypeDescriptor { item_kinds: unnamed, ..comics() }.validate())
                .contains("not a valid name")
        );
    }

    #[test]
    fn two_media_types_cannot_share_an_id_or_an_area() {
        let same_id = MediaTypeDescriptor { area: "graphic-novels".into(), ..comics() };
        assert!(refusal(registry_of(vec![comics(), same_id])).contains("registered twice"));
        let same_area = MediaTypeDescriptor { id: "manga".into(), ..comics() };
        assert!(refusal(registry_of(vec![comics(), same_area])).contains("area name comics"));
        let other = MediaTypeDescriptor { id: "manga".into(), area: "manga".into(), ..comics() };
        assert_eq!(registry_of(vec![comics(), other]).unwrap().descriptors().len(), 2);
    }
}
