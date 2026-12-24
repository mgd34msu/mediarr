//! The stored writers and the work they do: writing the files of every version that has
//! media files, keeping them beside the media files that are renamed, and taking them away
//! with the media files that are removed.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use mediarr_core::events::{Action, Received, Subscription};
use mediarr_core::files::{ExtraFile, ExtraKind, MediaFile, MediaFiles, NewExtraFile, join_path};
use mediarr_core::media::library::{Library, Title, Version};
use mediarr_core::tags::Tags;
use mediarr_core::{Error, EventBus, Result};
use mediarr_db::Db;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use mediarr_fs::Fs;
use mediarr_metadata::Gateway;
use mediarr_metadata::fetch::Mode;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;
use utoipa::ToSchema;

use crate::MetadataKind;
use crate::consumers::{Consumer, FileRole, ImagePlan, Rendered, is_image, named_after, role_of};
use crate::entity::consumer as row;
use crate::facts::{Contents, Facts, ItemFacts, Translation};
use crate::fields::{self, Field};

/// Event resource of the writers.
pub const CONSUMER_RESOURCE: &str = "metadataConsumer";

/// A metadata writer as the API gives it.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MetadataConsumer)]
pub struct ConsumerView {
    pub id: i64,
    /// Which writer it is: `XbmcMetadata`, `MediaBrowserMetadata`, `RoksboxMetadata` or `WdtvMetadata`.
    pub implementation: String,
    pub name: String,
    /// A word of warning about the writer.
    #[schema(required = true)]
    pub message: Option<String>,
    pub enabled: bool,
    /// The settings, every one of the writer's fields.
    pub settings: Value,
    pub fields: Vec<Field>,
    /// The kinds of media it writes files for.
    pub kinds: Vec<MetadataKind>,
}

/// What the interface needs to offer a writer: its fields and what they start as.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MetadataConsumerSchema)]
pub struct ConsumerSchema {
    pub implementation: String,
    pub name: String,
    #[schema(required = true)]
    pub message: Option<String>,
    pub fields: Vec<Field>,
    pub defaults: Value,
    pub kinds: Vec<MetadataKind>,
}

/// What of a writer can be changed.
#[derive(Debug, Clone, PartialEq, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MetadataConsumerInput)]
pub struct ConsumerInput {
    pub enabled: bool,
    /// Settings left out keep what is stored.
    #[serde(default)]
    #[schema(value_type = serde_json::Value)]
    pub settings: Value,
}

#[derive(Debug)]
struct Inner {
    db: Db,
    fs: Fs,
    files: MediaFiles,
    library: Library,
    tags: Tags,
    events: EventBus,
    gateway: Option<Arc<Gateway>>,
    /// What each media type that uses writers declared.
    kinds: HashMap<String, MetadataKind>,
    /// Only one pass over the files at a time.
    working: Mutex<()>,
    /// Held by the pass over the whole library that runs after a writer was saved.
    going_through: Mutex<()>,
    /// Whether another such pass is waiting for it already.
    another_pass: AtomicBool,
}

/// The metadata writers.
#[derive(Debug, Clone)]
pub struct MetadataFiles {
    inner: Arc<Inner>,
}

/// The settings an action of a writer's form works with.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConsumerAction {
    /// Which writer: `XbmcMetadata`, `MediaBrowserMetadata`, `RoksboxMetadata`, `WdtvMetadata`
    /// or `PlexMetadata`.
    pub implementation: String,
    /// The settings as the form has them; those left out take their defaults.
    #[serde(default)]
    #[schema(value_type = serde_json::Value)]
    pub settings: Value,
    /// The title to show the files of; the first of the library with files when left out.
    #[serde(default)]
    pub title_id: Option<i64>,
}

/// A file a writer would write.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreviewFile {
    /// The path below the folder of the title.
    pub relative_path: String,
    /// A picture, not a metadata file.
    pub picture: bool,
}

/// The files a writer would write for one title with the settings given.
#[derive(Debug, Clone, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ConsumerPreview {
    /// The title the files are of; none when the library has no title with files the writer
    /// serves.
    #[schema(required = true)]
    pub title_id: Option<i64>,
    #[schema(required = true)]
    pub title: Option<String>,
    /// The folder the files would be in.
    #[schema(required = true)]
    pub folder: Option<String>,
    pub files: Vec<PreviewFile>,
}

/// What `sync_version` found a writer to be set to.
struct Active {
    consumer: Consumer,
    settings: Value,
}

/// Whether a writer made this file.
fn is_written(extra: &ExtraFile) -> bool {
    extra.kind == ExtraKind::Metadata
        && extra.consumer.as_deref().is_some_and(|c| Consumer::from_implementation(c).is_some())
}

/// Whether a file a writer made belongs to one media file, and is of no use without it. By its
/// name, or for a picture by its hash, which only the pictures of a media file have.
fn is_of_a_media_file(relative_path: &str, extension: &str, hash: Option<&str>) -> bool {
    role_of(relative_path) == FileRole::PerMediaFile || is_image(extension) && hash.is_some()
}

fn hash_of(contents: &str) -> String {
    hex::encode(Sha256::digest(contents.as_bytes()))
}

fn view_of(model: row::Model, consumer: Consumer, kinds: &[MetadataKind]) -> ConsumerView {
    let fields = consumer.fields(kinds);
    let settings =
        fields::complete(&fields, &model.settings, None).unwrap_or_else(|_| consumer.default_settings(kinds));
    ConsumerView {
        id: model.id,
        implementation: model.implementation,
        name: consumer.name().into(),
        message: consumer.message().map(str::to_string),
        enabled: model.enabled,
        settings,
        fields,
        kinds: consumer.kinds().to_vec(),
    }
}

impl MetadataFiles {
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn new(
        db: Db,
        fs: Fs,
        files: MediaFiles,
        library: Library,
        tags: Tags,
        events: EventBus,
        gateway: Option<Arc<Gateway>>,
        kinds: HashMap<String, MetadataKind>,
    ) -> Self {
        Self {
            inner: Arc::new(Inner {
                db,
                fs,
                files,
                library,
                tags,
                events,
                gateway,
                kinds,
                working: Mutex::new(()),
                going_through: Mutex::new(()),
                another_pass: AtomicBool::new(false),
            }),
        }
    }

    pub(crate) fn kind_of(&self, media_type: &str) -> Option<MetadataKind> {
        self.inner.kinds.get(media_type).copied()
    }

    /// Starts following the changes to media files and titles.
    pub(crate) fn follow(&self, events: Subscription) {
        let service = self.clone();
        tokio::spawn(async move { service.run(events).await });
    }

    fn offered(&self, consumer: Consumer) -> bool {
        self.inner.kinds.values().any(|kind| consumer.kinds().contains(kind))
    }

    /// The kinds of media there are, each once.
    fn kinds(&self) -> Vec<MetadataKind> {
        let mut kinds: Vec<MetadataKind> = Vec::new();
        for kind in self.inner.kinds.values() {
            if !kinds.contains(kind) {
                kinds.push(*kind);
            }
        }
        kinds
    }

    // ----- the stored writers ---------------------------------------------------------------

    /// The writers that can be used for the media types there are.
    pub async fn consumers(&self) -> Result<Vec<ConsumerView>> {
        let rows = row::Entity::find().order_by_asc(row::Column::Id).all(self.inner.db.conn()).await?;
        let kinds = self.kinds();
        Ok(rows
            .into_iter()
            .filter_map(|model| {
                let consumer = Consumer::from_implementation(&model.implementation)?;
                self.offered(consumer).then(|| view_of(model, consumer, &kinds))
            })
            .collect())
    }

    pub async fn consumer(&self, id: i64) -> Result<ConsumerView> {
        let model = row::Entity::find_by_id(id)
            .one(self.inner.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("metadata consumer {id}")))?;
        let consumer = Consumer::from_implementation(&model.implementation)
            .filter(|c| self.offered(*c))
            .ok_or_else(|| Error::not_found(format!("metadata consumer {id}")))?;
        Ok(view_of(model, consumer, &self.kinds()))
    }

    /// What each writer takes, for a form.
    pub fn schema(&self) -> Vec<ConsumerSchema> {
        let kinds = self.kinds();
        Consumer::ALL
            .into_iter()
            .filter(|c| self.offered(*c))
            .map(|consumer| ConsumerSchema {
                implementation: consumer.implementation().into(),
                name: consumer.name().into(),
                message: consumer.message().map(str::to_string),
                fields: consumer.fields(&kinds),
                defaults: consumer.default_settings(&kinds),
                kinds: consumer.kinds().to_vec(),
            })
            .collect()
    }

    /// Checks settings for a writer without saving them: the problems with them, if any.
    pub async fn test(&self, id: i64, input: &ConsumerInput) -> Result<Option<String>> {
        let current = self.consumer(id).await?;
        let consumer = Consumer::from_implementation(&current.implementation)
            .ok_or_else(|| Error::not_found(format!("metadata consumer {id}")))?;
        Ok(fields::complete(&consumer.fields(&self.kinds()), &input.settings, Some(&current.settings)).err())
    }

    /// Checks the saved settings of every writer that is on: each one's problems, if any.
    pub async fn test_all(&self) -> Result<Vec<(i64, Option<String>)>> {
        let kinds = self.kinds();
        let mut out = Vec::new();
        for view in self.consumers().await?.into_iter().filter(|c| c.enabled) {
            let Some(consumer) = Consumer::from_implementation(&view.implementation) else { continue };
            out.push((view.id, fields::complete(&consumer.fields(&kinds), &view.settings, None).err()));
        }
        Ok(out)
    }

    /// Runs an action of a writer's form (upstream's provider actions). The one there is,
    /// `preview`, names the files the writer would write with the settings given, for a title
    /// of the library (the one given, else the first with files of a kind the writer serves).
    /// Nothing is written.
    pub async fn action(&self, name: &str, input: &ConsumerAction) -> Result<ConsumerPreview> {
        if name != "preview" {
            return Err(Error::invalid(format!(
                "{name:?} is not an action of a metadata writer; the one there is is preview"
            )));
        }
        let consumer = Consumer::from_implementation(&input.implementation)
            .ok_or_else(|| Error::invalid(format!("{} is not a metadata writer", input.implementation)))?;
        let kinds = self.kinds();
        let settings =
            fields::complete(&consumer.fields(&kinds), &input.settings, None).map_err(Error::invalid)?;
        let inner = &self.inner;
        let served: Vec<String> = inner
            .kinds
            .iter()
            .filter(|(_, kind)| consumer.kinds().contains(kind))
            .map(|(media_type, _)| media_type.clone())
            .collect();
        let mut found: Option<(Title, Version, Vec<MediaFile>)> = None;
        if let Some(id) = input.title_id {
            let title = inner.library.get_title(id).await?.title;
            if !served.contains(&title.media_type) {
                return Err(Error::invalid(format!(
                    "{} does not write files for {}",
                    consumer.name(),
                    title.name
                )));
            }
            for version in &title.versions {
                let media = inner.files.of_version(version.id).await?;
                if !media.is_empty() {
                    found = Some((title.clone(), version.clone(), media));
                    break;
                }
            }
        } else {
            'types: for media_type in &served {
                for title in inner.library.all_titles(media_type).await? {
                    for version in &title.versions {
                        let media = inner.files.of_version(version.id).await?;
                        if !media.is_empty() {
                            found = Some((title.clone(), version.clone(), media));
                            break 'types;
                        }
                    }
                }
            }
        }
        let Some((title, version, media)) = found else {
            return Ok(ConsumerPreview { title_id: None, title: None, folder: None, files: Vec::new() });
        };
        let Some(kind) = self.kind_of(&title.media_type) else {
            return Ok(ConsumerPreview {
                title_id: Some(title.id),
                title: Some(title.name),
                folder: Some(version.path),
                files: Vec::new(),
            });
        };
        let facts = Facts::of(&title, self.tag_labels(&title).await);
        let contents = if matches!(kind, MetadataKind::Series | MetadataKind::Music) {
            Contents::of(&inner.library.get_title(title.id).await?.items, &media)
        } else {
            Contents::default()
        };
        let folder_name = Path::new(&version.path)
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        let mut files: Vec<PreviewFile> = Vec::new();
        let mut seen: HashSet<String> = HashSet::new();
        let mut add = |path: String, picture: bool| {
            if seen.insert(path.clone()) {
                files.push(PreviewFile { relative_path: path, picture });
            }
        };
        for file in &media {
            let items = contents.of_file(file.id);
            if let Some(rendered) = consumer.metadata(&settings, kind, &facts, file, items, false) {
                add(rendered.relative_path, false);
            }
            for plan in consumer.file_images(&settings, kind, file, items) {
                add(plan.relative_path, true);
            }
        }
        if let Some(rendered) = consumer.title_metadata(&settings, kind, &facts, &media, &contents) {
            add(rendered.relative_path, false);
        }
        for rendered in consumer.group_metadata(&settings, kind, &facts, &contents) {
            add(rendered.relative_path, false);
        }
        for plan in consumer.images(&settings, kind, &facts, &folder_name, &contents) {
            add(plan.relative_path, true);
        }
        Ok(ConsumerPreview {
            title_id: Some(title.id),
            title: Some(title.name),
            folder: Some(version.path),
            files,
        })
    }

    /// Turns a writer on or off and changes its settings. The files of every title are
    /// brought up to date afterwards, in the background.
    pub async fn update(&self, id: i64, input: ConsumerInput) -> Result<ConsumerView> {
        let current = self.consumer(id).await?;
        let consumer = Consumer::from_implementation(&current.implementation)
            .ok_or_else(|| Error::not_found(format!("metadata consumer {id}")))?;
        let kinds = self.kinds();
        let settings = fields::complete(&consumer.fields(&kinds), &input.settings, Some(&current.settings))
            .map_err(Error::invalid)?;
        let model = row::Entity::find_by_id(id)
            .one(self.inner.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("metadata consumer {id}")))?;
        let mut active: row::ActiveModel = model.into();
        active.enabled = mediarr_db::sea_orm::ActiveValue::Set(input.enabled);
        active.settings = mediarr_db::sea_orm::ActiveValue::Set(settings);
        let saved = mediarr_db::sea_orm::ActiveModelTrait::update(active, self.inner.db.conn()).await?;
        let view = view_of(saved, consumer, &kinds);
        self.inner.events.publish(CONSUMER_RESOURCE, Action::Updated, Some(id), &view);
        if view.enabled {
            self.sync_all_later();
        }
        Ok(view)
    }

    /// Goes over the whole library in the background. A pass reads each writer's settings as it
    /// goes, so of several saves in a row one that waits for the running pass is enough.
    fn sync_all_later(&self) {
        if self.inner.another_pass.swap(true, Ordering::SeqCst) {
            return;
        }
        let service = self.clone();
        tokio::spawn(async move {
            let _one = service.inner.going_through.lock().await;
            service.inner.another_pass.store(false, Ordering::SeqCst);
            service.sync_all().await;
        });
    }

    /// The writers that are on, for a kind of media.
    async fn active(&self, kind: MetadataKind) -> Result<Vec<Active>> {
        let rows = row::Entity::find()
            .filter(row::Column::Enabled.eq(true))
            .order_by_asc(row::Column::Id)
            .all(self.inner.db.conn())
            .await?;
        let kinds = self.kinds();
        Ok(rows
            .into_iter()
            .filter_map(|model| {
                let consumer = Consumer::from_implementation(&model.implementation)?;
                if !consumer.kinds().contains(&kind) {
                    return None;
                }
                let settings = fields::complete(&consumer.fields(&kinds), &model.settings, None)
                    .unwrap_or_else(|_| consumer.default_settings(&kinds));
                Some(Active { consumer, settings })
            })
            .collect())
    }

    // ----- the files ------------------------------------------------------------------------

    async fn tag_labels(&self, title: &Title) -> Vec<String> {
        if title.tags.is_empty() {
            return Vec::new();
        }
        match self.inner.tags.list().await {
            Ok(all) => title
                .tags
                .iter()
                .filter_map(|id| all.iter().find(|t| t.id == *id).map(|t| t.label.clone()))
                .collect(),
            Err(error) => {
                tracing::warn!(%error, "the tags of a title could not be read for its metadata files");
                Vec::new()
            }
        }
    }

    /// Brings the metadata files of one version up to date: what is missing is written, what
    /// changed is written again, and what belongs to a media file that was renamed is
    /// renamed with it. A file is written only when what goes into it is not what its record
    /// says went into it.
    pub async fn sync_version(&self, title: &Title, version: &Version) -> Result<()> {
        let Some(kind) = self.kind_of(&title.media_type) else { return Ok(()) };
        let inner = &self.inner;
        if inner.fs.safe_mode() {
            tracing::debug!(title = title.id, "safe mode is on, so no metadata files are written");
            return Ok(());
        }
        let _working = inner.working.lock().await;
        let active = self.active(kind).await?;
        // With no writer on, there is work only where one has written for a media file before.
        if active.is_empty() {
            let extras = inner.files.extras_of_version(version.id).await?;
            if !extras.iter().any(|extra| is_written(extra) && extra.media_file_id.is_some()) {
                return Ok(());
            }
        }
        let media = inner.files.of_version(version.id).await?;
        if media.is_empty() {
            return Ok(());
        }
        let folder = Path::new(&version.path);
        if !inner.fs.exists(folder).await {
            tracing::info!(title = title.id, folder = %version.path, "the folder of the version is not there, so no metadata files are written");
            return Ok(());
        }
        if !active.is_empty() {
            self.write_files(title, version, kind, &active, &media).await?;
        }
        self.follow_media_files(version, &media).await
    }

    /// Writes what the writers that are on want for a version. The caller holds `working`.
    async fn write_files(
        &self,
        title: &Title,
        version: &Version,
        kind: MetadataKind,
        active: &[Active],
        media: &[MediaFile],
    ) -> Result<()> {
        let inner = &self.inner;
        let folder = Path::new(&version.path);
        let mut facts = Facts::of(title, self.tag_labels(title).await);
        if kind == MetadataKind::Movie {
            self.read_overviews(&title.media_type, active, &mut facts).await;
        }
        // What each media file holds, for a title made of items that files hold.
        let contents = if matches!(kind, MetadataKind::Series | MetadataKind::Music) {
            Contents::of(&inner.library.get_title(title.id).await?.items, media)
        } else {
            Contents::default()
        };
        let mut extras = inner.files.extras_of_version(version.id).await?;
        // Records of files that are no longer there are forgotten, so they are written again.
        let mut kept = Vec::with_capacity(extras.len());
        for extra in extras {
            if is_written(&extra) && !inner.fs.exists(Path::new(&extra.path)).await {
                inner.files.remove_extra(extra.id).await?;
            } else {
                kept.push(extra);
            }
        }
        extras = kept;

        let folder_name = folder.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let mut claimed: HashSet<(Consumer, String)> = HashSet::new();
        for one in active {
            for file in media {
                let items = contents.of_file(file.id);
                if let Err(error) = self
                    .write_metadata(title, version, one, kind, &facts, file, items, &extras, &mut claimed)
                    .await
                {
                    tracing::warn!(%error, file = %file.path, consumer = one.consumer.name(), "a metadata file could not be written");
                }
                for plan in one.consumer.file_images(&one.settings, kind, file, items) {
                    if !claimed.insert((one.consumer, plan.relative_path.clone())) {
                        continue;
                    }
                    if let Err(error) =
                        self.write_file_image(title, version, one.consumer, file, &plan, &extras).await
                    {
                        tracing::warn!(%error, picture = %plan.url, consumer = one.consumer.name(), "a picture could not be written");
                    }
                }
            }
            if let Some(rendered) = one.consumer.title_metadata(&one.settings, kind, &facts, media, &contents)
                && claimed.insert((one.consumer, rendered.relative_path.clone()))
                && let Err(error) =
                    self.write_title_metadata(title, version, one.consumer, rendered, &extras).await
            {
                tracing::warn!(%error, title = title.id, consumer = one.consumer.name(), "a metadata file of the title could not be written");
            }
            for rendered in one.consumer.group_metadata(&one.settings, kind, &facts, &contents) {
                if !claimed.insert((one.consumer, rendered.relative_path.clone())) {
                    continue;
                }
                if let Err(error) =
                    self.write_title_metadata(title, version, one.consumer, rendered, &extras).await
                {
                    tracing::warn!(%error, title = title.id, consumer = one.consumer.name(), "a metadata file of an album could not be written");
                }
            }
            for plan in one.consumer.images(&one.settings, kind, &facts, &folder_name, &contents) {
                if !claimed.insert((one.consumer, plan.relative_path.clone())) {
                    continue;
                }
                if let Err(error) =
                    self.write_image(title, version, one.consumer, &plan.relative_path, &plan.url).await
                {
                    tracing::warn!(%error, picture = %plan.url, consumer = one.consumer.name(), "a picture could not be written");
                }
            }
        }
        Ok(())
    }

    /// Renames what a writer made for a media file that has another name by now, and that no
    /// writer that is on has moved: its writer, or the option for this file, is off. Players know
    /// these files by the name of the media file.
    async fn follow_media_files(&self, version: &Version, media: &[MediaFile]) -> Result<()> {
        let inner = &self.inner;
        let extras = inner.files.extras_of_version(version.id).await?;
        for extra in extras.iter().filter(|extra| is_written(extra)) {
            let Some(file) = extra.media_file_id.and_then(|id| media.iter().find(|m| m.id == id)) else {
                continue;
            };
            let Some(wanted) = named_after(&extra.relative_path, &file.relative_path) else { continue };
            if wanted == extra.relative_path {
                continue;
            }
            let from = Path::new(&extra.path);
            let target = join_path(&version.path, &wanted);
            let target = Path::new(&target);
            let is_taken =
                inner.fs.symlink_metadata(target).await.is_ok() && !inner.fs.is_one_place(from, target).await;
            if is_taken || !inner.fs.exists(from).await {
                continue;
            }
            if let Some(parent) = target.parent() {
                inner.fs.create_dir_below(Path::new(&version.path), parent).await?;
            }
            if let Err(error) = inner.fs.rename(from, target).await {
                tracing::warn!(%error, file = %extra.path, "a metadata file could not be renamed");
                continue;
            }
            if let Some(clash) = extras.iter().find(|e| e.relative_path == wanted && e.id != extra.id) {
                inner.files.remove_extra(clash.id).await?;
            }
            inner.files.move_extra(extra.id, &wanted).await?;
        }
        Ok(())
    }

    /// What is stored of a film has the titles of its translations only, so the overview in the
    /// language a writer asks for is read from the metadata service. Without an answer the
    /// overview stays the one shown in the library.
    async fn read_overviews(&self, media_type: &str, active: &[Active], facts: &mut Facts) {
        let Some(gateway) = &self.inner.gateway else { return };
        let Some(id) = facts.tmdb_id.clone() else { return };
        let asked = active.iter().find_map(|one| one.consumer.translation_language(&one.settings));
        let language = match asked {
            Some(asked) if asked == "original" => facts.original_language.clone().filter(|l| l != "en"),
            asked => asked,
        };
        let Some(language) = language else { return };
        if facts.translation(&language).is_some_and(|t| t.overview.is_some()) {
            return;
        }
        let movie = match gateway.title(media_type, "tmdb", &id, Mode::Normal).await {
            Ok((mediarr_metadata::gateway::Title::Movie(movie), _)) => movie,
            Ok(_) => return,
            Err(error) => {
                tracing::debug!(%error, "the translations of a film could not be read for its metadata file");
                return;
            }
        };
        for found in movie.translations.into_iter().filter(|t| t.overview.is_some()) {
            match facts.translations.iter_mut().find(|t| t.language.eq_ignore_ascii_case(&found.language)) {
                Some(translation) => translation.overview = found.overview,
                None => facts.translations.push(Translation {
                    language: found.language,
                    title: found.title,
                    overview: found.overview,
                }),
            }
        }
    }

    #[allow(clippy::too_many_arguments)]
    async fn write_metadata(
        &self,
        title: &Title,
        version: &Version,
        one: &Active,
        kind: MetadataKind,
        facts: &Facts,
        file: &MediaFile,
        items: &[ItemFacts],
        extras: &[ExtraFile],
        claimed: &mut HashSet<(Consumer, String)>,
    ) -> Result<()> {
        let inner = &self.inner;
        let implementation = one.consumer.implementation();
        let Some(wanted) = one.consumer.metadata_path(&one.settings, kind, &file.relative_path) else {
            return Ok(());
        };
        if !claimed.insert((one.consumer, wanted)) {
            return Ok(());
        }
        let existing = extras.iter().find(|e| {
            e.kind == ExtraKind::Metadata
                && e.consumer.as_deref() == Some(implementation)
                && e.media_file_id == Some(file.id)
                && role_of(&e.relative_path) == FileRole::PerMediaFile
                && !is_image(&e.extension)
        });
        let watched = if one.consumer.reads_watched() {
            let candidate = match existing {
                Some(e) => e.path.clone(),
                None => join_path(
                    &version.path,
                    &one.consumer.metadata_path(&one.settings, kind, &file.relative_path).unwrap_or_default(),
                ),
            };
            match inner.fs.read_to_string(Path::new(&candidate)).await {
                Ok(text) => text.contains("<watched>true</watched>"),
                Err(_) => false,
            }
        } else {
            false
        };
        let Some(rendered) = one.consumer.metadata(&one.settings, kind, facts, file, items, watched) else {
            return Ok(());
        };
        let target = join_path(&version.path, &rendered.relative_path);
        let hash = hash_of(&rendered.contents);
        // Whether the file at the target is the one this writer wrote under another name.
        let mut moved_here = false;

        if let Some(existing) = existing
            && existing.relative_path != rendered.relative_path
        {
            // The media file was renamed, or the writer was set to name its file another way.
            let from = Path::new(&existing.path);
            if inner.fs.exists(from).await {
                if let Some(parent) = Path::new(&target).parent() {
                    inner.fs.create_dir_below(Path::new(&version.path), parent).await?;
                }
                // On a disk that ignores upper and lower case both names can be one file.
                if !inner.fs.is_one_place(from, Path::new(&target)).await {
                    self.keep_what_is_there(version.id, &target, &rendered).await?;
                }
                inner.fs.rename(from, Path::new(&target)).await?;
                moved_here = true;
            }
            let now = inner.files.extras_of_version(version.id).await?;
            if let Some(clash) =
                now.iter().find(|e| e.relative_path == rendered.relative_path && e.id != existing.id)
            {
                inner.files.remove_extra(clash.id).await?;
            }
            inner.files.move_extra(existing.id, &rendered.relative_path).await?;
        }
        let unchanged = existing.is_some_and(|e| e.hash.as_deref() == Some(hash.as_str()))
            && inner.fs.exists(Path::new(&target)).await;
        if unchanged {
            return Ok(());
        }
        if let Some(parent) = Path::new(&target).parent() {
            inner.fs.create_dir_below(Path::new(&version.path), parent).await?;
        }
        // A file without a hash was found there and not written by a writer.
        if !moved_here || existing.is_some_and(|e| e.hash.is_none()) {
            self.keep_what_is_there(version.id, &target, &rendered).await?;
        }
        tracing::debug!(path = %target, "writing a metadata file");
        inner.fs.write_atomic(Path::new(&target), rendered.contents.as_bytes()).await?;
        inner
            .files
            .put_extra(NewExtraFile {
                title_id: title.id,
                version_id: version.id,
                media_file_id: Some(file.id),
                kind: ExtraKind::Metadata,
                consumer: Some(implementation.to_string()),
                relative_path: rendered.relative_path,
                language: None,
                language_tags: Vec::new(),
                hash: Some(hash),
            })
            .await?;
        Ok(())
    }

    /// Writes the file that describes the whole title, when what goes into it changed.
    async fn write_title_metadata(
        &self,
        title: &Title,
        version: &Version,
        consumer: Consumer,
        rendered: Rendered,
        extras: &[ExtraFile],
    ) -> Result<()> {
        let inner = &self.inner;
        let target = join_path(&version.path, &rendered.relative_path);
        let hash = hash_of(&rendered.contents);
        let unchanged = extras.iter().any(|e| {
            e.consumer.as_deref() == Some(consumer.implementation())
                && e.relative_path == rendered.relative_path
                && e.hash.as_deref() == Some(hash.as_str())
        }) && inner.fs.exists(Path::new(&target)).await;
        if unchanged {
            return Ok(());
        }
        self.keep_what_is_there(version.id, &target, &rendered).await?;
        tracing::debug!(path = %target, "writing a metadata file");
        inner.fs.write_atomic(Path::new(&target), rendered.contents.as_bytes()).await?;
        inner
            .files
            .put_extra(NewExtraFile {
                title_id: title.id,
                version_id: version.id,
                media_file_id: None,
                kind: ExtraKind::Metadata,
                consumer: Some(consumer.implementation().to_string()),
                relative_path: rendered.relative_path,
                language: None,
                language_tags: Vec::new(),
                hash: Some(hash),
            })
            .await?;
        Ok(())
    }

    /// A file at `target` that no writer wrote, one kept by hand or by another program, is
    /// renamed to `<name>-orig` before it is written over (upstream's `RenameOtherExtraFile`).
    async fn keep_what_is_there(&self, version_id: i64, target: &str, rendered: &Rendered) -> Result<()> {
        let inner = &self.inner;
        // Asked anew: another writer with a file of the same name may have just written it.
        let extras = inner.files.extras_of_version(version_id).await?;
        let recorded = || extras.iter().filter(|e| e.relative_path == rendered.relative_path);
        let written_here = recorded().any(|e| {
            e.kind == ExtraKind::Metadata
                && e.hash.is_some()
                && e.consumer.as_deref().is_some_and(|c| Consumer::from_implementation(c).is_some())
        });
        let path = Path::new(target);
        if written_here || inner.fs.symlink_metadata(path).await.is_err() {
            return Ok(());
        }
        // Nothing is lost by writing what is there already.
        if inner.fs.read_to_string(path).await.is_ok_and(|text| text == rendered.contents) {
            return Ok(());
        }
        let mut suffix = "-orig".to_string();
        let mut number = 1;
        while inner.fs.symlink_metadata(Path::new(&format!("{target}{suffix}"))).await.is_ok() {
            number += 1;
            suffix = format!("-orig-{number}");
        }
        let kept = format!("{target}{suffix}");
        inner.fs.rename(path, Path::new(&kept)).await?;
        tracing::info!(file = %target, kept = %kept, "kept a metadata file that was there before");
        for extra in recorded() {
            inner.files.move_extra(extra.id, &format!("{}{suffix}", extra.relative_path)).await?;
        }
        Ok(())
    }

    /// Writes the picture of one media file, or moves the one it had when the media file was
    /// renamed.
    async fn write_file_image(
        &self,
        title: &Title,
        version: &Version,
        consumer: Consumer,
        file: &MediaFile,
        plan: &ImagePlan,
        extras: &[ExtraFile],
    ) -> Result<()> {
        let inner = &self.inner;
        let target = join_path(&version.path, &plan.relative_path);
        let existing = extras.iter().find(|e| {
            e.kind == ExtraKind::Metadata
                && e.consumer.as_deref() == Some(consumer.implementation())
                && e.media_file_id == Some(file.id)
                && is_image(&e.extension)
        });
        if let Some(existing) = existing
            && existing.relative_path != plan.relative_path
        {
            let from = Path::new(&existing.path);
            if inner.fs.exists(from).await && !inner.fs.exists(Path::new(&target)).await {
                if let Some(parent) = Path::new(&target).parent() {
                    inner.fs.create_dir_below(Path::new(&version.path), parent).await?;
                }
                inner.fs.rename(from, Path::new(&target)).await?;
            }
            if let Some(clash) =
                extras.iter().find(|e| e.relative_path == plan.relative_path && e.id != existing.id)
            {
                inner.files.remove_extra(clash.id).await?;
            }
            inner.files.move_extra(existing.id, &plan.relative_path).await?;
        }
        // The hash also says that the picture is one media file's own: its name does not.
        let hash = hash_of(&plan.url);
        let is_there = inner.fs.exists(Path::new(&target)).await;
        // One without a hash was found there. It is somebody's own, and it is recorded.
        if is_there && existing.is_some_and(|e| e.hash.is_none() || e.hash.as_deref() == Some(hash.as_str()))
        {
            return Ok(());
        }
        let mut is_found = false;
        if is_there {
            // Asked anew: another writer with a picture of the same name may have just written it.
            let now = inner.files.extras_of_version(version.id).await?;
            is_found = !now.iter().any(|e| e.relative_path == plan.relative_path && e.hash.is_some());
        } else {
            let Some(gateway) = &inner.gateway else { return Ok(()) };
            let picture = gateway.image(&plan.url, None).await.map_err(|e| Error::Internal(e.to_string()))?;
            if let Some(parent) = Path::new(&target).parent() {
                inner.fs.create_dir_below(Path::new(&version.path), parent).await?;
            }
            inner.fs.write_atomic(Path::new(&target), &picture.bytes).await?;
        }
        inner
            .files
            .put_extra(NewExtraFile {
                title_id: title.id,
                version_id: version.id,
                media_file_id: Some(file.id),
                kind: ExtraKind::Metadata,
                consumer: Some(consumer.implementation().to_string()),
                relative_path: plan.relative_path.clone(),
                language: None,
                language_tags: Vec::new(),
                hash: (!is_found).then_some(hash),
            })
            .await?;
        Ok(())
    }

    async fn write_image(
        &self,
        title: &Title,
        version: &Version,
        consumer: Consumer,
        relative: &str,
        url: &str,
    ) -> Result<()> {
        let inner = &self.inner;
        let target = join_path(&version.path, relative);
        if inner.fs.exists(Path::new(&target)).await {
            tracing::debug!(path = %target, "the picture is already there");
            return Ok(());
        }
        let Some(gateway) = &inner.gateway else { return Ok(()) };
        let picture = gateway.image(url, None).await.map_err(|e| Error::Internal(e.to_string()))?;
        if let Some(parent) = Path::new(&target).parent() {
            inner.fs.create_dir_below(Path::new(&version.path), parent).await?;
        }
        inner.fs.write_atomic(Path::new(&target), &picture.bytes).await?;
        inner
            .files
            .put_extra(NewExtraFile {
                title_id: title.id,
                version_id: version.id,
                media_file_id: None,
                kind: ExtraKind::Metadata,
                consumer: Some(consumer.implementation().to_string()),
                relative_path: relative.to_string(),
                language: None,
                language_tags: Vec::new(),
                hash: None,
            })
            .await?;
        Ok(())
    }

    /// Takes away the files of media files that were removed: a metadata file named after a
    /// media file has no use without it. One without a hash was found there and is somebody's
    /// own: it stays on the disk and is only forgotten, so that a scan can tie it to the media
    /// file it is of by then. Returns the versions they were of.
    async fn remove_orphans(&self) -> Result<BTreeSet<i64>> {
        use mediarr_core::entity::extra_file;
        let inner = &self.inner;
        let mut versions = BTreeSet::new();
        if inner.fs.safe_mode() {
            return Ok(versions);
        }
        let rows = extra_file::Entity::find()
            .filter(extra_file::Column::Kind.eq(ExtraKind::Metadata.as_str()))
            .filter(extra_file::Column::MediaFileId.is_null())
            .filter(extra_file::Column::Consumer.is_not_null())
            .all(inner.db.conn())
            .await?;
        let orphans: Vec<_> = rows
            .into_iter()
            .filter(|r| {
                r.consumer.as_deref().is_some_and(|c| Consumer::from_implementation(c).is_some())
                    && is_of_a_media_file(&r.relative_path, &r.extension, r.hash.as_deref())
            })
            .collect();
        if orphans.is_empty() {
            return Ok(versions);
        }
        let mut seen = HashSet::new();
        for orphan in orphans {
            if !seen.insert(orphan.version_id) {
                continue;
            }
            for extra in inner.files.extras_of_version(orphan.version_id).await? {
                let ours = is_written(&extra)
                    && extra.media_file_id.is_none()
                    && is_of_a_media_file(&extra.relative_path, &extra.extension, extra.hash.as_deref());
                if !ours {
                    continue;
                }
                let path = Path::new(&extra.path);
                if extra.hash.is_some()
                    && inner.fs.exists(path).await
                    && let Err(error) = inner.fs.remove_file(path).await
                {
                    tracing::warn!(%error, path = %extra.path, "a metadata file of a removed media file could not be removed");
                    continue;
                }
                inner.files.remove_extra(extra.id).await?;
            }
            versions.insert(orphan.version_id);
        }
        Ok(versions)
    }

    pub async fn sync_version_by_id(&self, version_id: i64) -> Result<()> {
        let (title, version) = self.inner.library.version(version_id).await?;
        self.sync_version(&title, &version).await
    }

    pub async fn sync_title(&self, title: &Title) -> Result<()> {
        for version in &title.versions {
            self.sync_version(title, version).await?;
        }
        Ok(())
    }

    /// Brings the files of every title that uses writers up to date.
    pub async fn sync_all(&self) {
        let media_types: Vec<String> = self.inner.kinds.keys().cloned().collect();
        for media_type in media_types {
            let titles = match self.inner.library.all_titles(&media_type).await {
                Ok(titles) => titles,
                Err(error) => {
                    tracing::warn!(%error, media_type, "the titles could not be listed for their metadata files");
                    continue;
                }
            };
            for title in titles {
                if let Err(error) = self.sync_title(&title).await {
                    tracing::warn!(%error, title = title.id, "the metadata files of a title could not be brought up to date");
                }
            }
        }
    }

    // ----- following the library ------------------------------------------------------------

    async fn run(self, mut events: Subscription) {
        loop {
            let mut everything = false;
            let mut removed = false;
            let mut versions = BTreeSet::new();
            let mut titles = BTreeSet::new();
            let mut take = |received: Received| -> bool {
                match received {
                    Received::Closed => return false,
                    Received::Skipped(_) => everything = true,
                    Received::Event(event) => match (event.resource.as_str(), event.action) {
                        ("mediaFile", Action::Created | Action::Updated) => {
                            if let Some(id) = event.body.get("versionId").and_then(Value::as_i64) {
                                versions.insert(id);
                            }
                        }
                        ("mediaFile", Action::Deleted) => removed = true,
                        ("title", Action::Updated) => {
                            if let Some(id) = event.id {
                                titles.insert(id);
                            }
                        }
                        _ => {}
                    },
                }
                true
            };
            if !take(events.recv().await) {
                return;
            }
            while let Some(next) = events.try_recv() {
                if !take(next) {
                    break;
                }
            }
            if everything {
                self.sync_all().await;
                continue;
            }
            if removed {
                match self.remove_orphans().await {
                    Ok(found) => versions.extend(found),
                    Err(error) => {
                        tracing::warn!(%error, "the metadata files of removed media files could not be removed")
                    }
                }
            }
            for id in versions {
                match self.sync_version_by_id(id).await {
                    Ok(()) => {}
                    Err(Error::NotFound(_)) => {}
                    Err(error) => {
                        tracing::warn!(%error, version = id, "the metadata files of a version could not be brought up to date")
                    }
                }
            }
            if !titles.is_empty() {
                let ids: Vec<i64> = titles.into_iter().collect();
                match self.inner.library.titles(&ids).await {
                    Ok(found) => {
                        for title in found {
                            if let Err(error) = self.sync_title(&title).await {
                                tracing::warn!(%error, title = title.id, "the metadata files of a title could not be brought up to date");
                            }
                        }
                    }
                    Err(error) => {
                        tracing::warn!(%error, "the titles could not be read for their metadata files")
                    }
                }
            }
        }
    }
}
