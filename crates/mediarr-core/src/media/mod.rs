//! What a media type is, as far as the core is concerned.
//!
//! Movies, series and music are modules that implement [`MediaModule`]. The core knows them
//! only through that trait: it asks each module what it is called, how its titles break down
//! into items, and what it contributes (schema, commands, scheduled tasks, health checks).
//! Adding a media type means writing a module; nothing in the core changes.

pub mod fields;
pub mod library;

use std::sync::Arc;

use mediarr_db::sea_orm_migration::MigrationTrait;

pub use self::fields::{Choice, DataField, DataKind, SettingField, SettingKind, SettingsSection, SortKey};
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
    /// Whether exactly one item of this kind below the same parent is the monitored one, in
    /// each version: the release of an album that is wanted, out of the releases there are.
    /// Monitoring another one takes the place of the one before; the last cannot be given up.
    pub exclusive: bool,
    /// The fields of the data an item of this kind carries (`item.data`).
    pub fields: Vec<DataField>,
}

impl ItemKind {
    pub fn new(id: &str, label: &str, plural: &str, numbered: bool) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            plural: plural.into(),
            numbered,
            exclusive: false,
            fields: Vec::new(),
        }
    }

    /// Makes this a kind of which one item below each parent is the monitored one.
    pub fn exclusive(mut self) -> Self {
        self.exclusive = true;
        self
    }

    pub fn fields(mut self, fields: Vec<DataField>) -> Self {
        self.fields = fields;
        self
    }
}

/// How a media type presents itself. Everything the interface needs to give the type its own
/// area comes from here: nothing about a media type is written into the interface.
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
    /// Name of the icon, for interfaces that have a drawing of their own under that name.
    pub icon: String,
    /// The icon itself: SVG path data for a drawing 24 units wide and high, drawn as an
    /// outline (stroked, not filled). Path commands and numbers only.
    pub icon_path: String,
    /// The levels of items below a title, outermost first. Empty when the title itself is the
    /// only thing tracked, as with movies.
    pub item_kinds: Vec<ItemKind>,
    /// Name given to a title's first version.
    pub default_version_name: String,
    /// The fields of the data a title carries (`title.data`).
    pub title_fields: Vec<DataField>,
    /// The settings each version of a title has (`version.data`).
    pub version_fields: Vec<SettingField>,
    /// The sections of settings the media type owns, as the settings API serves them.
    pub settings: Vec<SettingsSection>,
    /// What the list of titles can be ordered by; the first is the usual order.
    pub sort_keys: Vec<SortKey>,
}

fn is_slug(s: &str) -> bool {
    let mut chars = s.chars();
    matches!(chars.next(), Some(c) if c.is_ascii_lowercase())
        && s.len() <= 60
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
}

/// The most levels of items a title can have below it.
pub const MAX_ITEM_LEVELS: usize = 8;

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
            self.shown(&kind.label)?;
            self.shown(&kind.plural)?;
            self.data_fields(&format!("item kind {}", kind.id), &kind.fields)?;
        }
        if self.item_kinds.len() > MAX_ITEM_LEVELS {
            return Err(self.wrong(format!("at most {MAX_ITEM_LEVELS} levels of items are possible")));
        }
        for text in
            [&self.label, &self.plural, &self.title_label, &self.title_plural, &self.default_version_name]
        {
            self.shown(text)?;
        }
        if !is_slug(&self.icon) {
            return Err(self.wrong(format!("the icon name {:?} is not a valid name", self.icon)));
        }
        fields::check_icon_path(&self.icon_path).map_err(|why| self.wrong(why))?;
        self.data_fields("the title", &self.title_fields)?;
        self.setting_fields("a version", &self.version_fields)?;
        for (i, section) in self.settings.iter().enumerate() {
            if !is_slug(&section.key) {
                return Err(self.wrong(format!("the settings section {:?} is not a valid name", section.key)));
            }
            if self.settings[..i].iter().any(|s| s.key == section.key) {
                return Err(self.wrong(format!("the settings section {} is listed twice", section.key)));
            }
            self.shown(&section.label)?;
            self.setting_fields(&format!("the settings section {}", section.key), &section.fields)?;
        }
        self.check_sort_keys()
    }

    fn wrong(&self, what: impl std::fmt::Display) -> Error {
        Error::invalid(format!("media type {}: {what}", self.id))
    }

    /// Text the interface shows: one line, filled in, of a length that fits a label.
    fn shown(&self, text: &str) -> Result<()> {
        match crate::text::required("a label", text, 100) {
            Ok(line) if line == text => Ok(()),
            _ => Err(self.wrong(format!(
                "{text:?} cannot be shown as a label: one line of 1 to 100 characters, without space around it"
            ))),
        }
    }

    fn data_fields(&self, of: &str, list: &[DataField]) -> Result<()> {
        for (i, field) in list.iter().enumerate() {
            if !fields::is_property_name(&field.key) {
                return Err(self
                    .wrong(format!("{of} has a field named {:?}, which is not a property name", field.key)));
            }
            if list[..i].iter().any(|f| f.key == field.key) {
                return Err(self.wrong(format!("{of} lists the field {} twice", field.key)));
            }
            self.shown(&field.label)?;
        }
        Ok(())
    }

    fn setting_fields(&self, of: &str, list: &[SettingField]) -> Result<()> {
        for (i, field) in list.iter().enumerate() {
            if !fields::is_property_name(&field.key) {
                return Err(self.wrong(format!(
                    "{of} has a setting named {:?}, which is not a property name",
                    field.key
                )));
            }
            if list[..i].iter().any(|f| f.key == field.key) {
                return Err(self.wrong(format!("{of} lists the setting {} twice", field.key)));
            }
            self.shown(&field.label)?;
            if crate::text::block("help", Some(&field.help)).ok().flatten().as_deref()
                != Some(field.help.as_str())
                || field.help.chars().count() > 500
            {
                return Err(self.wrong(format!(
                    "the setting {} needs a help text of at most 500 characters",
                    field.key
                )));
            }
            match &field.kind {
                SettingKind::Integer { min, max } if min > max => {
                    return Err(self
                        .wrong(format!("the setting {} has a smallest value above its largest", field.key)));
                }
                SettingKind::Text { max_length } if *max_length == 0 || *max_length > 1000 => {
                    return Err(self.wrong(format!(
                        "the setting {} takes text of 1 to 1000 characters at most",
                        field.key
                    )));
                }
                SettingKind::OneOf { options } => {
                    if options.is_empty() {
                        return Err(
                            self.wrong(format!("the setting {} has nothing to choose from", field.key))
                        );
                    }
                    for (n, option) in options.iter().enumerate() {
                        if options[..n].iter().any(|o| o.value == option.value) {
                            return Err(self
                                .wrong(format!("the setting {} offers {} twice", field.key, option.value)));
                        }
                        self.shown(&option.value)?;
                        self.shown(&option.label)?;
                    }
                }
                _ => {}
            }
            field
                .check(&field.default)
                .map_err(|why| self.wrong(format!("the default of the setting does not fit it: {why}")))?;
        }
        Ok(())
    }

    /// The sort keys are the built-in ones and `data.<key>` for each sortable field of the
    /// title, and every such field is among them: a field cannot be called sortable and then
    /// not be offered.
    fn check_sort_keys(&self) -> Result<()> {
        if self.sort_keys.is_empty() {
            return Err(self.wrong("the list needs at least one sort key"));
        }
        for (i, key) in self.sort_keys.iter().enumerate() {
            if self.sort_keys[..i].iter().any(|k| k.id == key.id) {
                return Err(self.wrong(format!("the sort key {} is listed twice", key.id)));
            }
            self.shown(&key.label)?;
            let known = match key.id.strip_prefix("data.") {
                Some(field) => self.title_fields.iter().any(|f| f.key == field && f.sortable),
                None => fields::BUILT_IN_SORT_KEYS.contains(&key.id.as_str()),
            };
            if !known {
                return Err(self.wrong(format!(
                    "{:?} is not something the list can be sorted by: name, added, year, or data.<key> of a sortable field of the title",
                    key.id
                )));
            }
        }
        for field in self.title_fields.iter().filter(|f| f.sortable) {
            if !self.sort_keys.iter().any(|k| k.id.strip_prefix("data.") == Some(field.key.as_str())) {
                return Err(self.wrong(format!(
                    "the field {} is sortable but data.{} is not among the sort keys",
                    field.key, field.key
                )));
            }
        }
        Ok(())
    }

    /// The field of the title's data a sort key of the form `data.<key>` names.
    pub fn sort_field(&self, sort_key: &str) -> Option<&DataField> {
        let key = sort_key.strip_prefix("data.")?;
        self.title_fields.iter().find(|f| f.key == key && f.sortable)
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
    /// name. Each is also declared in the descriptor's `settings`, field by field, so that the
    /// interface can offer it; the core refuses to start when the two do not match.
    fn register_settings(&self, _settings: &crate::settings::SettingsStore) {}

    /// Refuses data of a title that the media type cannot work with; the message is shown to
    /// whoever sent it. The declared fields have already been checked for their kinds.
    fn check_title_data(&self, _data: &serde_json::Value) -> std::result::Result<(), String> {
        Ok(())
    }

    /// As [`MediaModule::check_title_data`], for the data of an item of the given kind.
    fn check_item_data(&self, _kind: &str, _data: &serde_json::Value) -> std::result::Result<(), String> {
        Ok(())
    }

    /// Refuses settings of a version that do not go together. The document is complete and
    /// each value has already been checked against its declared field.
    fn check_version_data(&self, _data: &serde_json::Value) -> std::result::Result<(), String> {
        Ok(())
    }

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

    /// The module behind a media type.
    pub fn module(&self, id: &str) -> Option<&Arc<dyn MediaModule>> {
        self.modules.iter().find(|(d, _)| d.id == id).map(|(_, m)| m)
    }

    /// Holds what each module declares about its settings against the sections it really
    /// registered: every declared section exists, and the document it has when nothing was
    /// saved consists of exactly the declared fields with the declared defaults. Called once
    /// the modules have registered their settings.
    pub fn check_declared_settings(&self, settings: &crate::settings::SettingsStore) -> Result<()> {
        for (descriptor, _) in self.modules.iter() {
            for section in &descriptor.settings {
                let wrong = |what: String| {
                    Error::invalid(format!(
                        "media type {}: settings section {}: {what}",
                        descriptor.id, section.key
                    ))
                };
                let registered = settings.sections().contains(&section.key.as_str());
                if !registered {
                    return Err(wrong("declared in the descriptor but never registered".into()));
                }
                let defaults = settings.defaults_named(&section.key)?;
                let declared: serde_json::Value = section
                    .fields
                    .iter()
                    .map(|f| (f.key.clone(), f.default.clone()))
                    .collect::<serde_json::Map<_, _>>()
                    .into();
                if defaults != declared {
                    return Err(wrong(format!(
                        "the descriptor declares the defaults {declared}, the section itself has {defaults}"
                    )));
                }
            }
        }
        Ok(())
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
            icon_path: "M4 4h16v16H4z".into(),
            item_kinds: vec![
                ItemKind::new("volume", "Volume", "Volumes", true),
                ItemKind::new("issue", "Issue", "Issues", true).fields(vec![DataField::new(
                    "pages",
                    "Pages",
                    DataKind::Integer,
                )]),
            ],
            default_version_name: "Standard".into(),
            title_fields: vec![
                DataField::new("publisher", "Publisher", DataKind::Text).in_list().sortable(),
                DataField::new("ongoing", "Ongoing", DataKind::Boolean),
            ],
            version_fields: vec![SettingField::boolean(
                "variantCovers",
                "Variant covers",
                "Whether variant covers are wanted too.",
                false,
            )],
            settings: Vec::new(),
            sort_keys: vec![
                SortKey::new("name", "Name"),
                SortKey::new("added", "Added"),
                SortKey::new("data.publisher", "Publisher"),
            ],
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
