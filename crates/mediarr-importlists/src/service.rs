//! The import list service: the lists the user set up, their kinds and schema, tests, the
//! sign-in actions, what the lists returned, and the exclusions. Reading the lists into the
//! library is in [`crate::sync`].

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, RwLock};

use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::events::{Action, EventBus};
use mediarr_core::media::library::Library;
use mediarr_core::root_folders::RootFolders;
use mediarr_core::settings::SettingsStore;
use mediarr_fs::Fs;
use mediarr_http::HttpClient;
use mediarr_metadata::Gateway;
use serde_json::{Map, Value};

use crate::albums::AlbumAdder;
use crate::error::{Error, Result};
use crate::exclusions::{ExclusionInput, ExclusionView, Exclusions};
use crate::fields::{self, Field};
use crate::kinds::{self, Context, Implementation};
use crate::model::{ListItem, ListKind, ListType};
use crate::settings::ImportListSettings;
use crate::store::{self, Checked, ListInput, ListView, Store, Stored};
use crate::sync::{CARRIED, SCHEMES};

/// The event resource of import lists.
pub const RESOURCE: &str = "importList";

/// A media type that takes import lists.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MediaUse {
    pub id: String,
    pub label: String,
    pub kind: ListKind,
}

/// One thing that can be monitored of a title a list adds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListMonitorOption)]
pub struct MonitorOption {
    pub value: String,
    pub label: String,
}

/// A media type that takes import lists, with what its lists can monitor.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListMediaType)]
pub struct MediaView {
    pub id: String,
    pub label: String,
    pub kind: ListKind,
    pub monitor_options: Vec<MonitorOption>,
    /// Settings its lists have besides those of a version; their values go into `versionData`.
    pub add_fields: Vec<Field>,
}

/// A kind of import list, as the interface offers it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListKindResource)]
pub struct KindView {
    /// Stored with every list of this kind.
    pub id: String,
    pub name: String,
    pub description: String,
    /// The service's own site.
    pub info_url: String,
    pub list_type: ListType,
    /// The least time between two readings, in seconds.
    pub min_refresh_interval: u64,
    /// The media types it can add titles of.
    pub media_types: Vec<String>,
    pub fields: Vec<Field>,
}

/// What the interface needs to offer lists: the kinds and the media types that take them.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListSchema)]
pub struct Schema {
    pub kinds: Vec<KindView>,
    pub media_types: Vec<MediaView>,
}

/// One thing a test of a list found wrong.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListTestFailure)]
pub struct TestFailure {
    /// The setting it is about, when it is about one.
    #[schema(required = true)]
    pub field: Option<String>,
    pub message: String,
    /// It works, but not as well as it could.
    pub warning: bool,
}

/// The result of testing a list.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListTestResult)]
pub struct TestOutcome {
    /// Id of the saved list, when a saved list was tested.
    #[schema(required = true)]
    pub id: Option<i64>,
    #[schema(required = true)]
    pub name: Option<String>,
    /// Nothing but warnings, if anything, was found.
    pub ok: bool,
    pub failures: Vec<TestFailure>,
    /// How many titles the list gave.
    pub count: u64,
}

/// What an action of a list answers.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListActionResult)]
pub struct ActionResult {
    /// What to show or use: a code to enter, an address to visit, the choices of a field.
    pub data: Value,
    /// Settings to put into the form (what a sign-in gave); secrets are in the clear, as the
    /// person who signed in is the one who gets them.
    pub settings: Map<String, Value>,
    /// The person has not finished yet: ask again after a few seconds.
    pub pending: bool,
}

/// A title that lists returned, with what is known of it here.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListTitleResource)]
pub struct ListedTitle {
    pub media_type: String,
    pub links: BTreeMap<String, String>,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// The lists that returned it.
    pub lists: Vec<i64>,
    /// It is in the library already.
    pub is_existing: bool,
    #[schema(required = true)]
    pub title_id: Option<i64>,
    /// It is on the exclusions.
    pub is_excluded: bool,
}

pub(crate) struct Inner {
    pub(crate) core: Core,
    pub(crate) events: EventBus,
    pub(crate) settings: SettingsStore,
    pub(crate) http: HttpClient,
    pub(crate) fs: Fs,
    pub(crate) library: Library,
    pub(crate) root_folders: RootFolders,
    pub(crate) gateway: Option<Arc<Gateway>>,
    pub(crate) media: Vec<MediaUse>,
    pub(crate) store: Store,
    pub(crate) exclusions: Exclusions,
    pub(crate) started_at: DateTime<Utc>,
    /// The ids anime have at the metadata providers.
    pub(crate) anime: crate::anime::Shelf,
    /// Held while a list's sign-in is renewed.
    pub(crate) renewing: Arc<tokio::sync::Mutex<()>>,
    /// Held while the lists are being read.
    pub(crate) syncing: tokio::sync::Mutex<()>,
    /// Sign-ins that come back to Mediarr's address.
    pub(crate) callbacks: crate::kinds::Callbacks,
    /// Who adds albums to artists, by media type.
    pub(crate) album_adders: RwLock<HashMap<String, Arc<dyn AlbumAdder>>>,
}

/// What the service is built from.
#[derive(Debug)]
pub struct Parts {
    pub core: Core,
    pub gateway: Option<Arc<Gateway>>,
    pub media: Vec<MediaUse>,
}

/// The import list service. Cheap to clone.
#[derive(Clone)]
pub struct ImportLists {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for ImportLists {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ImportLists").finish_non_exhaustive()
    }
}

/// How a bulk change treats the tags it names.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListApplyTags)]
pub enum ApplyTags {
    Add,
    Remove,
    #[default]
    Replace,
}

/// A change made to several lists at once; what is left out stays as it is.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportListBulkChange)]
pub struct BulkChange {
    pub ids: Vec<i64>,
    #[serde(default)]
    #[schema(required = false)]
    pub enabled: Option<bool>,
    #[serde(default)]
    #[schema(required = false)]
    pub enable_auto: Option<bool>,
    #[serde(default)]
    #[schema(required = false)]
    pub monitor: Option<String>,
    #[serde(default)]
    #[schema(required = false)]
    pub search_on_add: Option<bool>,
    #[serde(default)]
    #[schema(required = false)]
    pub root_folder_id: Option<i64>,
    #[serde(default)]
    #[schema(required = false)]
    pub profile_id: Option<i64>,
    /// Settings of the first version, put over those the lists have.
    #[serde(default)]
    #[schema(required = false)]
    pub version_data: Option<Map<String, Value>>,
    #[serde(default)]
    #[schema(required = false)]
    pub tags: Option<Vec<i64>>,
    #[serde(default)]
    #[schema(required = false)]
    pub apply_tags: ApplyTags,
}

impl ImportLists {
    pub fn new(parts: Parts) -> Self {
        let core = parts.core;
        Self {
            inner: Arc::new(Inner {
                store: Store::new(core.db().clone()),
                exclusions: Exclusions::new(core.db().clone(), core.events().clone()),
                events: core.events().clone(),
                settings: core.settings().clone(),
                http: core.http().clone(),
                fs: core.fs().clone(),
                library: core.library().clone(),
                root_folders: core.root_folders().clone(),
                core,
                gateway: parts.gateway,
                media: parts.media,
                started_at: mediarr_db::now(),
                anime: crate::anime::Shelf::default(),
                renewing: Arc::default(),
                syncing: tokio::sync::Mutex::default(),
                callbacks: crate::kinds::Callbacks::default(),
                album_adders: RwLock::default(),
            }),
        }
    }

    pub fn exclusions(&self) -> &Exclusions {
        &self.inner.exclusions
    }

    /// Lets a media type's module add the albums its lists name of artists it has.
    pub fn set_album_adder(&self, media_type: &str, adder: Arc<dyn AlbumAdder>) {
        let mut adders = self.inner.album_adders.write().unwrap_or_else(|e| e.into_inner());
        adders.insert(media_type.to_string(), adder);
    }

    pub(crate) fn album_adder(&self, media_type: &str) -> Option<Arc<dyn AlbumAdder>> {
        self.inner.album_adders.read().unwrap_or_else(|e| e.into_inner()).get(media_type).cloned()
    }

    pub(crate) fn store(&self) -> &Store {
        &self.inner.store
    }

    pub fn options(&self) -> ImportListSettings {
        self.inner.settings.get::<ImportListSettings>()
    }

    /// Whether safe mode is on.
    pub fn safe_mode(&self) -> bool {
        self.inner.fs.safe_mode() || self.inner.http.policy().safe_mode()
    }

    pub fn media_use(&self, media_type: &str) -> Option<&MediaUse> {
        self.inner.media.iter().find(|m| m.id == media_type)
    }

    // ----- exclusions, for the rest of the program ----------------------------------------

    /// Puts a title on the exclusions, so that no list adds it again. This is what removing a
    /// title from the library with "add exclusion" does. A title that is on them already is
    /// not added twice.
    pub async fn add_exclusion(
        &self,
        media_type: &str,
        links: &BTreeMap<String, String>,
        title: &str,
        year: Option<i32>,
    ) -> Result<ExclusionView> {
        self.inner
            .exclusions
            .add(ExclusionInput {
                media_type: media_type.to_string(),
                links: links.clone(),
                title: title.to_string(),
                year,
            })
            .await
    }

    /// Whether the title, known by these identifiers, is on the exclusions.
    pub async fn is_excluded(&self, media_type: &str, links: &BTreeMap<String, String>) -> Result<bool> {
        self.inner.exclusions.is_excluded(media_type, links).await
    }

    // ----- kinds and lists -----------------------------------------------------------------

    /// The kinds of list and the media types that take them.
    pub fn schema(&self) -> Schema {
        let media_types: Vec<MediaView> = self
            .inner
            .media
            .iter()
            .map(|m| MediaView {
                id: m.id.clone(),
                label: m.label.clone(),
                kind: m.kind,
                monitor_options: m
                    .kind
                    .monitor_options()
                    .iter()
                    .map(|(value, label)| MonitorOption { value: (*value).into(), label: (*label).into() })
                    .collect(),
                add_fields: fields::add_fields(m.kind),
            })
            .collect();
        let kinds = kinds::all()
            .iter()
            .filter_map(|k| {
                let served: Vec<String> = self
                    .inner
                    .media
                    .iter()
                    .filter(|m| k.serves.contains(&m.kind))
                    .map(|m| m.id.clone())
                    .collect();
                (!served.is_empty()).then(|| KindView {
                    id: k.id.into(),
                    name: k.name.into(),
                    description: k.description.into(),
                    info_url: k.info_url.into(),
                    list_type: k.list_type,
                    min_refresh_interval: k.min_refresh.as_secs(),
                    media_types: served,
                    fields: (k.fields)(),
                })
            })
            .collect();
        Schema { kinds, media_types }
    }

    pub async fn lists(&self) -> Result<Vec<ListView>> {
        Ok(self
            .inner
            .store
            .all()
            .await?
            .iter()
            .map(|c| c.view(kinds::find(&c.row.implementation).as_ref()))
            .collect())
    }

    pub async fn list(&self, id: i64) -> Result<ListView> {
        let stored = self.inner.store.get(id).await?;
        Ok(stored.view(kinds::find(&stored.row.implementation).as_ref()))
    }

    pub(crate) async fn stored(&self) -> Result<Vec<Stored>> {
        self.inner.store.all().await
    }

    /// Checks an input against its kind and the media type.
    async fn prepare(&self, input: &ListInput, stored: Option<&Value>) -> Result<(Implementation, Checked)> {
        let kind = kinds::find(&input.implementation).ok_or_else(|| {
            Error::invalid(format!("there is no kind of import list named {}", input.implementation))
        })?;
        let media = self
            .media_use(&input.media_type)
            .ok_or_else(|| Error::invalid(format!("{} takes no import lists", input.media_type)))?;
        if !kind.serves.contains(&media.kind) {
            return Err(Error::invalid(format!("{} cannot add {}", kind.name, media.label)));
        }
        let name = mediarr_core::text::required("the name of an import list", &input.name, 200)?;
        let monitor = input.monitor.clone().unwrap_or_else(|| media.kind.default_monitor().to_string());
        if !media.kind.monitor_options().iter().any(|(value, _)| *value == monitor) {
            return Err(Error::invalid(format!(
                "monitor must be one of: {}",
                media.kind.monitor_options().iter().map(|(v, _)| *v).collect::<Vec<_>>().join(", ")
            )));
        }
        if let Some(id) = input.root_folder_id {
            let folder = self.inner.root_folders.get_without_unmapped(id).await?;
            if folder.media_type != input.media_type {
                return Err(Error::invalid(format!("root folder {id} is not one of {}", media.label)));
            }
        } else if input.enable_auto {
            return Err(Error::invalid("a list that adds automatically needs a root folder"));
        }
        let version_data = match &input.version_data {
            Value::Null => Value::Object(Map::new()),
            object @ Value::Object(_) => object.clone(),
            _ => return Err(Error::invalid("versionData must be an object")),
        };
        fields::check_add_fields(media.kind, &version_data).map_err(Error::invalid)?;
        let settings = store::check_settings(&kind, &(kind.fields)(), &input.settings, stored)?;
        Ok((kind, Checked { name, settings, monitor, version_data }))
    }

    pub async fn create(&self, input: ListInput) -> Result<ListView> {
        self.inner.events.allow_change()?;
        let (kind, checked) = self.prepare(&input, None).await?;
        let id = self.inner.store.create(&input, &kind, checked).await?;
        let view = self.list(id).await?;
        self.inner.events.publish(RESOURCE, Action::Created, Some(id), &view);
        Ok(view)
    }

    pub async fn update(&self, id: i64, input: ListInput) -> Result<ListView> {
        self.inner.events.allow_change()?;
        let stored = self.inner.store.get(id).await?;
        let (_, checked) = self.prepare(&input, Some(&stored.row.settings)).await?;
        self.inner.store.update(id, &input, checked, &stored.row.settings).await?;
        let view = self.list(id).await?;
        self.inner.events.publish(RESOURCE, Action::Updated, Some(id), &view);
        Ok(view)
    }

    pub async fn delete(&self, id: i64) -> Result<()> {
        self.inner.events.allow_change()?;
        self.inner.store.delete(id).await?;
        self.inner.events.deleted(RESOURCE, id);
        Ok(())
    }

    /// Deletes several lists, or none when one of them is not there.
    pub async fn delete_many(&self, ids: &[i64]) -> Result<()> {
        for id in ids {
            self.inner.store.get(*id).await?;
        }
        for id in ids {
            match self.delete(*id).await {
                // Named twice, or deleted by someone else meanwhile.
                Ok(()) | Err(Error::NotFound(_)) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }

    /// Changes several lists in one go: none of them when the change is refused for one.
    pub async fn bulk_update(&self, change: BulkChange) -> Result<Vec<ListView>> {
        self.inner.events.allow_change()?;
        let mut changes = Vec::new();
        for id in &change.ids {
            let stored = self.inner.store.get(*id).await?;
            let mut version_data = stored.row.version_data.as_object().cloned().unwrap_or_default();
            if let Some(over) = &change.version_data {
                version_data.extend(over.clone());
            }
            let tags = match &change.tags {
                None => stored.tags.clone(),
                Some(given) => match change.apply_tags {
                    ApplyTags::Replace => given.clone(),
                    ApplyTags::Add => {
                        let mut tags = stored.tags.clone();
                        tags.extend(given.iter().filter(|t| !stored.tags.contains(t)));
                        tags
                    }
                    ApplyTags::Remove => stored.tags.iter().copied().filter(|t| !given.contains(t)).collect(),
                },
            };
            let input = ListInput {
                name: stored.row.name.clone(),
                implementation: stored.row.implementation.clone(),
                media_type: stored.row.media_type.clone(),
                enabled: change.enabled.unwrap_or(stored.row.enabled),
                enable_auto: change.enable_auto.unwrap_or(stored.row.enable_auto),
                monitor: Some(change.monitor.clone().unwrap_or_else(|| stored.row.monitor.clone())),
                search_on_add: change.search_on_add.unwrap_or(stored.row.search_on_add),
                root_folder_id: change.root_folder_id.or(stored.row.root_folder_id),
                profile_id: change.profile_id.or(stored.row.profile_id),
                version_data: Value::Object(version_data),
                settings: stored.row.settings.clone(),
                tags,
            };
            self.prepare(&input, Some(&stored.row.settings)).await.map_err(|error| match error {
                Error::Invalid(why) => Error::Invalid(format!("{}: {why}", stored.row.name)),
                error => error,
            })?;
            changes.push((*id, input));
        }
        let mut views = Vec::new();
        for (id, input) in changes {
            views.push(self.update(id, input).await?);
        }
        Ok(views)
    }

    // ----- tests and actions ---------------------------------------------------------------

    /// What a list is read with. `saved` is the list as it is stored, when it is.
    pub(crate) fn context(
        &self,
        name: &str,
        media_type: &str,
        saved: Option<&Stored>,
        last_sync: Option<DateTime<Utc>>,
    ) -> Context {
        Context {
            http: self.inner.http.clone(),
            gateway: self.inner.gateway.clone(),
            name: name.to_string(),
            media_type: media_type.to_string(),
            kind: self
                .inner
                .media
                .iter()
                .find(|m| m.id == media_type)
                .map(|m| m.kind)
                .unwrap_or(ListKind::Movie),
            last_sync,
            safe_mode: self.safe_mode(),
            saved: saved.map(|list| kinds::signin::SavedList {
                store: self.inner.store.clone(),
                id: list.row.id,
                refresh_token: fields::text(&list.row.settings, "refreshToken").to_string(),
            }),
            renewing: self.inner.renewing.clone(),
            callbacks: self.inner.callbacks.clone(),
        }
    }

    /// What a service sent back to Mediarr's address at the end of a sign-in (an OAuth
    /// authorization code flow); false when no sign-in waits for the state.
    pub fn sign_in_returned(&self, state: &str, code: Option<String>, error: Option<String>) -> bool {
        self.inner.callbacks.arrive(state, crate::kinds::Callback { code, error })
    }

    /// Tests settings by reading the list, without storing them. With `id`, the list being
    /// changed: its stored secrets stand in for those sent as `********`, and what the test
    /// found is recorded in the list's health.
    pub async fn test(&self, input: ListInput, id: Option<i64>) -> Result<TestOutcome> {
        let stored = match id {
            Some(id) => Some(self.inner.store.get(id).await?),
            None => None,
        };
        let kind = kinds::find(&input.implementation).ok_or_else(|| {
            Error::invalid(format!("there is no kind of import list named {}", input.implementation))
        })?;
        let settings = match store::check_settings(
            &kind,
            &(kind.fields)(),
            &input.settings,
            stored.as_ref().map(|s| &s.row.settings),
        ) {
            Ok(settings) => settings,
            Err(Error::Invalid(message)) => {
                return Ok(TestOutcome {
                    id,
                    name: Some(input.name.clone()),
                    ok: false,
                    failures: vec![TestFailure { field: None, message, warning: false }],
                    count: 0,
                });
            }
            Err(other) => return Err(other),
        };
        let cx = self.context(&input.name, &input.media_type, stored.as_ref(), None);
        let mut failures = Vec::new();
        let mut count = 0;
        match (kind.source)().fetch(&cx, &settings).await {
            Ok(fetched) => {
                count = fetched.items.len() as u64;
                if fetched.items.is_empty() && !fetched.unchanged {
                    failures.push(TestFailure {
                        field: None,
                        message: "No results were returned from your import list, please check your settings and the log for details.".into(),
                        warning: true,
                    });
                }
                if let Some(why) = fetched.incomplete {
                    failures.push(TestFailure {
                        field: None,
                        message: format!("Not all of the import list can be read: {why}."),
                        warning: true,
                    });
                }
                if let Some(id) = id {
                    self.inner.store.record_success(id).await?;
                    self.status_changed();
                }
            }
            Err(error) => {
                failures.push(TestFailure {
                    field: None,
                    message: format!("Unable to connect to import list: {error}. Check the log surrounding this error for details."),
                    warning: false,
                });
                if let Some(id) = id.filter(|_| !matches!(error, Error::SafeMode(_))) {
                    self.inner
                        .store
                        .record_failure(id, &error.to_string(), retry_of(&error), self.inner.started_at)
                        .await?;
                    self.status_changed();
                }
            }
        }
        let ok = failures.iter().all(|f| f.warning);
        Ok(TestOutcome { id, name: Some(input.name), ok, failures, count })
    }

    /// Tells whoever shows or checks the lists that one was found to work or to fail.
    fn status_changed(&self) {
        self.inner.events.publish(RESOURCE, Action::Sync, None, &Value::Object(Map::new()));
    }

    /// Tests a saved list.
    pub async fn test_saved(&self, id: i64) -> Result<TestOutcome> {
        let stored = self.inner.store.get(id).await?;
        let input = ListInput {
            name: stored.row.name.clone(),
            implementation: stored.row.implementation.clone(),
            media_type: stored.row.media_type.clone(),
            enabled: stored.row.enabled,
            enable_auto: stored.row.enable_auto,
            monitor: Some(stored.row.monitor.clone()),
            search_on_add: stored.row.search_on_add,
            root_folder_id: stored.row.root_folder_id,
            profile_id: stored.row.profile_id,
            version_data: stored.row.version_data.clone(),
            settings: stored.row.settings.clone(),
            tags: stored.tags.clone(),
        };
        self.test(input, Some(id)).await
    }

    /// Tests every enabled list.
    pub async fn test_all(&self) -> Result<Vec<TestOutcome>> {
        let mut out = Vec::new();
        for stored in self.stored().await?.into_iter().filter(|s| s.row.enabled) {
            out.push(self.test_saved(stored.row.id).await?);
        }
        Ok(out)
    }

    /// Runs an action of a list's kind with settings as they are in a form: the sign-in,
    /// or the choices of a field. `id` is the saved list, whose stored secrets stand in for
    /// those sent as `********`.
    pub async fn action(
        &self,
        name: &str,
        implementation: &str,
        media_type: &str,
        settings: &Value,
        id: Option<i64>,
        query: &Value,
    ) -> Result<ActionResult> {
        let kind = kinds::find(implementation).ok_or_else(|| {
            Error::invalid(format!("there is no kind of import list named {implementation}"))
        })?;
        let stored = match id {
            Some(id) => Some(self.inner.store.get(id).await?),
            None => None,
        };
        let settings = fields::complete_with(
            &(kind.fields)(),
            settings,
            stored.as_ref().map(|s| &s.row.settings),
            false,
        )
        .map_err(|problems| Error::invalid(format!("the settings were not accepted: {problems}")))?;
        let cx = self.context(
            stored.as_ref().map(|s| s.row.name.as_str()).unwrap_or("new list"),
            media_type,
            stored.as_ref(),
            None,
        );
        let outcome = (kind.source)().action(&cx, name, &settings, query).await?;
        Ok(ActionResult { data: outcome.data, settings: outcome.settings, pending: outcome.pending })
    }

    // ----- what the lists returned ---------------------------------------------------------

    /// The titles the enabled lists of a media type returned the last time they were read,
    /// each once, with whether the library has it and whether it is excluded.
    pub async fn titles(&self, media_type: &str) -> Result<Vec<ListedTitle>> {
        let lists = self.stored().await?;
        let enabled: Vec<i64> = lists
            .iter()
            .filter(|l| l.row.enabled && l.row.media_type == media_type)
            .map(|l| l.row.id)
            .collect();
        let items = self.inner.store.items().await?;
        let kind = self.kind_of(media_type);
        let primary = kind.primary();
        let excluded = self.inner.exclusions.set(media_type).await?;
        let mut grouped: Vec<ListedTitle> = Vec::new();
        // The entry that holds each id, or each name of a title without one.
        let mut known: HashMap<String, usize> = HashMap::new();
        for row in items.into_iter().filter(|i| enabled.contains(&i.list_id)) {
            let links: BTreeMap<String, String> = store::links_of(&row.links).into_iter().collect();
            // Nothing can be done with a title that could not be identified.
            if links.is_empty() {
                continue;
            }
            let mut keys: Vec<String> = SCHEMES
                .iter()
                .filter_map(|scheme| links.get(*scheme).map(|id| format!("{scheme}:{id}")))
                .collect();
            if keys.is_empty() {
                // The year of a music list's entry is its album's, not the artist's.
                let year = if kind == ListKind::Music { None } else { row.year };
                keys.push(format!("title:{}:{}", row.title.to_lowercase(), year.unwrap_or(0)));
            }
            // Two titles that differ at the provider they are added by are two, whatever
            // other id they share.
            let found = keys.iter().filter_map(|key| known.get(key).copied()).find(|at| {
                let listed = grouped[*at].links.get(primary);
                listed.zip(links.get(primary)).is_none_or(|(a, b)| a == b)
            });
            let at = match found {
                Some(at) => {
                    let listed = &mut grouped[at];
                    if !listed.lists.contains(&row.list_id) {
                        listed.lists.push(row.list_id);
                    }
                    for (source, value) in links {
                        listed.links.entry(source).or_insert(value);
                    }
                    at
                }
                None => {
                    grouped.push(ListedTitle {
                        media_type: media_type.to_string(),
                        is_excluded: false,
                        links,
                        title: row.title,
                        year: row.year,
                        lists: vec![row.list_id],
                        is_existing: false,
                        title_id: None,
                    });
                    grouped.len() - 1
                }
            };
            for key in keys {
                known.entry(key).or_insert(at);
            }
        }
        let mut library = Vec::new();
        for scheme in std::iter::once(primary).chain(CARRIED.into_iter().filter(|s| *s != primary)) {
            library.push((scheme, self.inner.library.links_of(media_type, scheme).await?));
        }
        for listed in &mut grouped {
            listed.title_id = library
                .iter()
                .find_map(|(scheme, ids)| listed.links.get(*scheme).and_then(|id| ids.get(id)).copied());
            listed.is_existing = listed.title_id.is_some();
            listed.is_excluded = excluded.contains(&listed.links);
        }
        Ok(grouped)
    }

    /// The stored titles of one list.
    pub async fn items_of(&self, id: i64) -> Result<Vec<ListItem>> {
        Ok(self
            .inner
            .store
            .items_of(id)
            .await?
            .into_iter()
            .map(|row| {
                let links = store::links_of(&row.links);
                let mut item = ListItem::from_links(&links, row.title, row.year);
                item.parts = row.parts.and_then(|p| serde_json::from_value(p).ok()).unwrap_or_default();
                item.asked_at = row.asked_at;
                item.asked_without = store::strings_of(row.asked_without);
                item
            })
            .collect())
    }
}

/// How long the service asked to be left alone, when it did.
pub(crate) fn retry_of(error: &Error) -> Option<std::time::Duration> {
    match error {
        Error::RateLimited { retry_after } => Some(*retry_after),
        _ => None,
    }
}
