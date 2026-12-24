//! The files of the library: the media files of each version, and the files beside them
//! (subtitles, metadata written for players, pictures and the like).
//!
//! This is the record of what is on disk. Putting files there, renaming and deleting them is
//! the import pipeline's work; it records what it did here, and every change is announced as
//! a `mediaFile` or `extraFile` event.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::entity::{extra_file, media_file, title_version};
use crate::error::{Error, Result};
use crate::events::{Action, EventBus};
use crate::media_info::MediaInfo;

/// Event resource of media files.
pub const MEDIA_FILE_RESOURCE: &str = "mediaFile";
/// Event resource of extra files.
pub const EXTRA_FILE_RESOURCE: &str = "extraFile";

/// A media file of one version of a title.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaFile {
    pub id: i64,
    pub title_id: i64,
    pub version_id: i64,
    /// The items of the title the file holds; empty when it holds the whole title.
    pub item_ids: Vec<i64>,
    /// The path below the version's folder.
    pub relative_path: String,
    /// The whole path, in the version's folder.
    pub path: String,
    /// Bytes.
    pub size: i64,
    /// The quality as the release pipeline describes it.
    pub quality: serde_json::Value,
    pub quality_name: String,
    pub languages: Vec<String>,
    /// Ids of the custom formats the file matches.
    pub custom_formats: Vec<i64>,
    pub custom_format_score: i32,
    #[schema(required = true)]
    pub media_info: Option<MediaInfo>,
    #[schema(required = true)]
    pub release_group: Option<String>,
    #[schema(required = true)]
    pub edition: Option<String>,
    /// The name of the release the file came from.
    #[schema(required = true)]
    pub scene_name: Option<String>,
    /// Where the file was before it was imported, or before Mediarr renamed it for the first
    /// time.
    #[schema(required = true)]
    pub original_path: Option<String>,
    /// For an episode file, what the release it came from holds, such as `seasonPack`; absent
    /// when only the names above say it.
    #[serde(default)]
    pub release_type: Option<String>,
    pub indexer_flags: Vec<String>,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A media file to record.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewMediaFile {
    pub title_id: i64,
    pub version_id: i64,
    #[serde(default)]
    pub item_ids: Vec<i64>,
    pub relative_path: String,
    pub size: i64,
    pub quality: serde_json::Value,
    pub quality_name: String,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub custom_formats: Vec<i64>,
    #[serde(default)]
    pub custom_format_score: i32,
    #[serde(default)]
    pub media_info: Option<MediaInfo>,
    #[serde(default)]
    pub release_group: Option<String>,
    #[serde(default)]
    pub edition: Option<String>,
    #[serde(default)]
    pub scene_name: Option<String>,
    #[serde(default)]
    pub original_path: Option<String>,
    #[serde(default)]
    pub release_type: Option<String>,
    #[serde(default)]
    pub indexer_flags: Vec<String>,
}

/// What kind of file an extra file is.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ExtraKind {
    Subtitle,
    Metadata,
    Other,
}

impl ExtraKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ExtraKind::Subtitle => "subtitle",
            ExtraKind::Metadata => "metadata",
            ExtraKind::Other => "other",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "subtitle" => ExtraKind::Subtitle,
            "metadata" => ExtraKind::Metadata,
            _ => ExtraKind::Other,
        }
    }
}

/// A file beside the media files of a version.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExtraFile {
    pub id: i64,
    pub title_id: i64,
    pub version_id: i64,
    #[schema(required = true)]
    pub media_file_id: Option<i64>,
    pub kind: ExtraKind,
    /// The metadata writer that wrote it.
    #[schema(required = true)]
    pub consumer: Option<String>,
    pub relative_path: String,
    pub path: String,
    pub extension: String,
    #[schema(required = true)]
    pub language: Option<String>,
    pub language_tags: Vec<String>,
    #[schema(required = true)]
    pub hash: Option<String>,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// An extra file to record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NewExtraFile {
    pub title_id: i64,
    pub version_id: i64,
    pub media_file_id: Option<i64>,
    pub kind: ExtraKind,
    pub consumer: Option<String>,
    pub relative_path: String,
    pub language: Option<String>,
    pub language_tags: Vec<String>,
    pub hash: Option<String>,
}

/// How much of a title is on disk.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleStats {
    pub title_id: i64,
    pub file_count: u64,
    /// Bytes.
    pub size_on_disk: i64,
    /// Versions that have at least one media file.
    pub versions_with_files: Vec<i64>,
    /// Items that have a file, by version.
    pub items_with_files: BTreeMap<i64, Vec<i64>>,
    pub release_groups: Vec<String>,
}

fn strings(value: &serde_json::Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

pub(crate) fn ids(value: &serde_json::Value) -> Vec<i64> {
    value.as_array().map(|a| a.iter().filter_map(serde_json::Value::as_i64).collect()).unwrap_or_default()
}

/// The whole path of a file below a version's folder.
pub fn join_path(folder: &str, relative: &str) -> String {
    let mut path = PathBuf::from(folder);
    // On Windows either slash separates folders; elsewhere a backslash is a letter of a name.
    let separates = |c: char| c == '/' || (cfg!(windows) && c == '\\');
    for part in relative.split(separates).filter(|p| !p.is_empty()) {
        path.push(part);
    }
    path.display().to_string()
}

/// The path of `path` below `folder`, with `/` between folders; `None` when it is not below it,
/// or when a name on the way is not UTF-8: what is recorded is text, and any other text would
/// name a file that is not there.
pub fn relative_to(folder: &str, path: &Path) -> Option<String> {
    let rel = path.strip_prefix(folder).ok()?;
    let mut parts = Vec::new();
    for part in rel.components() {
        let Some(part) = part.as_os_str().to_str() else {
            tell_not_text(path);
            return None;
        };
        parts.push(part);
    }
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Says that a file is passed over for its name, once for each file.
fn tell_not_text(path: &Path) {
    static TOLD: Mutex<BTreeSet<PathBuf>> = Mutex::new(BTreeSet::new());
    let mut told = TOLD.lock().unwrap_or_else(|e| e.into_inner());
    // Limited, so that the list cannot grow without end.
    if told.len() < 10_000 && told.insert(path.to_path_buf()) {
        tracing::warn!(
            path = %path.display(),
            "a file is passed over because its name is not valid UTF-8; rename it to have it in the library"
        );
    }
}

/// A path below a version's folder as it is recorded, with `/` between folders.
///
/// What was read from the disk is kept letter by letter: a space at either end is part of a
/// name, and so is a backslash outside Windows. A path that was written elsewhere, such as one
/// brought over from an install on Windows, is told from it by naming nothing in `folder`: it
/// is then read with backslashes between its folders and without the spaces around it.
async fn as_recorded(folder: &str, given: &str) -> Result<String> {
    let mut relative = if cfg!(windows) { given.replace('\\', "/") } else { given.to_string() };
    let tidied = relative.trim().replace('\\', "/");
    if tidied != relative && tokio::fs::symlink_metadata(Path::new(folder).join(&relative)).await.is_err() {
        relative = tidied;
    }
    let bad = relative.is_empty()
        || relative.starts_with('/')
        || relative.split('/').any(|p| p.is_empty() || p == "." || p == "..")
        || relative.contains('\0');
    if bad {
        return Err(Error::invalid(format!("{relative:?} is not a path below a folder")));
    }
    Ok(relative)
}

/// The record of the library's files.
#[derive(Debug, Clone)]
pub struct MediaFiles {
    db: Db,
    events: EventBus,
}

impl MediaFiles {
    pub fn new(db: Db, events: EventBus) -> Self {
        Self { db, events }
    }

    async fn folders(&self, version_ids: &[i64]) -> Result<HashMap<i64, String>> {
        let mut out = HashMap::new();
        for chunk in version_ids.chunks(500) {
            for v in title_version::Entity::find()
                .filter(title_version::Column::Id.is_in(chunk.iter().copied()))
                .all(self.db.conn())
                .await?
            {
                out.insert(v.id, v.path);
            }
        }
        Ok(out)
    }

    /// The folder of a version; empty when there is no such version.
    async fn folder(&self, version_id: i64) -> Result<String> {
        Ok(self.folders(&[version_id]).await?.remove(&version_id).unwrap_or_default())
    }

    async fn views(&self, rows: Vec<media_file::Model>) -> Result<Vec<MediaFile>> {
        let mut versions: Vec<i64> = rows.iter().map(|r| r.version_id).collect();
        versions.sort_unstable();
        versions.dedup();
        let folders = self.folders(&versions).await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let folder = folders.get(&r.version_id).cloned().unwrap_or_default();
                view(r, &folder)
            })
            .collect())
    }

    pub async fn get(&self, id: i64) -> Result<MediaFile> {
        let row = media_file::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("media file {id}")))?;
        self.views(vec![row]).await?.pop().ok_or_else(|| Error::not_found(format!("media file {id}")))
    }

    /// The media files of a title, every version.
    pub async fn of_title(&self, title_id: i64) -> Result<Vec<MediaFile>> {
        let rows = media_file::Entity::find()
            .filter(media_file::Column::TitleId.eq(title_id))
            .order_by_asc(media_file::Column::VersionId)
            .order_by_asc(media_file::Column::RelativePath)
            .all(self.db.conn())
            .await?;
        self.views(rows).await
    }

    pub async fn of_version(&self, version_id: i64) -> Result<Vec<MediaFile>> {
        let rows = media_file::Entity::find()
            .filter(media_file::Column::VersionId.eq(version_id))
            .order_by_asc(media_file::Column::RelativePath)
            .all(self.db.conn())
            .await?;
        self.views(rows).await
    }

    /// The media files of several titles, by title.
    pub async fn of_titles(&self, title_ids: &[i64]) -> Result<HashMap<i64, Vec<MediaFile>>> {
        let mut rows = Vec::new();
        for chunk in title_ids.chunks(500) {
            rows.extend(
                media_file::Entity::find()
                    .filter(media_file::Column::TitleId.is_in(chunk.iter().copied()))
                    .all(self.db.conn())
                    .await?,
            );
        }
        let mut out: HashMap<i64, Vec<MediaFile>> = HashMap::new();
        for file in self.views(rows).await? {
            out.entry(file.title_id).or_default().push(file);
        }
        Ok(out)
    }

    /// Every media file there is.
    pub async fn all(&self) -> Result<Vec<MediaFile>> {
        let rows =
            media_file::Entity::find().order_by_asc(media_file::Column::Id).all(self.db.conn()).await?;
        self.views(rows).await
    }

    /// How much of each title is on disk.
    pub async fn stats(&self, title_ids: &[i64]) -> Result<HashMap<i64, TitleStats>> {
        let mut out: HashMap<i64, TitleStats> = HashMap::new();
        for chunk in title_ids.chunks(500) {
            // Only what is counted: the media information of a file is long, and the page of a
            // media type asks for all its titles.
            let rows: Vec<(i64, i64, serde_json::Value, i64, Option<String>)> = media_file::Entity::find()
                .select_only()
                .column(media_file::Column::TitleId)
                .column(media_file::Column::VersionId)
                .column(media_file::Column::ItemIds)
                .column(media_file::Column::Size)
                .column(media_file::Column::ReleaseGroup)
                .filter(media_file::Column::TitleId.is_in(chunk.iter().copied()))
                .into_tuple()
                .all(self.db.conn())
                .await?;
            for (title_id, version_id, item_ids, size, release_group) in rows {
                let stats =
                    out.entry(title_id).or_insert_with(|| TitleStats { title_id, ..Default::default() });
                stats.file_count += 1;
                stats.size_on_disk += size;
                if !stats.versions_with_files.contains(&version_id) {
                    stats.versions_with_files.push(version_id);
                }
                stats.items_with_files.entry(version_id).or_default().extend(ids(&item_ids));
                if let Some(group) = release_group.filter(|g| !stats.release_groups.contains(g)) {
                    stats.release_groups.push(group);
                }
            }
        }
        // Two files of a version can hold the same item.
        for items in out.values_mut().flat_map(|stats| stats.items_with_files.values_mut()) {
            items.sort_unstable();
            items.dedup();
        }
        Ok(out)
    }

    /// Records a media file.
    pub async fn add(&self, new: NewMediaFile) -> Result<MediaFile> {
        self.add_as_of(new, mediarr_db::now()).await
    }

    /// Records a media file that is brought over from another program, where it was added at
    /// `added_at`: whether a better release of the same quality is still wanted, and whether
    /// nobody has watched a title for long, goes by the age of its files.
    pub async fn add_as_of(&self, new: NewMediaFile, added_at: DateTime<Utc>) -> Result<MediaFile> {
        let relative = as_recorded(&self.folder(new.version_id).await?, &new.relative_path).await?;
        let now = mediarr_db::now();
        let new = &new;
        let relative = &relative;
        let row = self
            .db
            .write(|txn| async move {
                let version = title_version::Entity::find_by_id(new.version_id)
                    .one(&*txn)
                    .await?
                    .ok_or_else(|| Error::not_found(format!("version {}", new.version_id)))?;
                if version.title_id != new.title_id {
                    return Err(Error::invalid(format!(
                        "version {} is not of title {}",
                        version.id, new.title_id
                    )));
                }
                let row = media_file::ActiveModel {
                    title_id: Set(new.title_id),
                    version_id: Set(new.version_id),
                    item_ids: Set(serde_json::json!(new.item_ids)),
                    relative_path: Set(relative.clone()),
                    size: Set(new.size),
                    quality: Set(new.quality.clone()),
                    quality_name: Set(new.quality_name.clone()),
                    languages: Set(serde_json::json!(new.languages)),
                    custom_formats: Set(serde_json::json!(new.custom_formats)),
                    custom_format_score: Set(new.custom_format_score),
                    media_info: Set(new.media_info.as_ref().and_then(|m| serde_json::to_value(m).ok())),
                    release_group: Set(short_name(&new.release_group)),
                    edition: Set(short_name(&new.edition)),
                    scene_name: Set(new.scene_name.clone()),
                    original_path: Set(new.original_path.clone()),
                    release_type: Set(new.release_type.clone()),
                    indexer_flags: Set(serde_json::json!(new.indexer_flags)),
                    added_at: Set(added_at),
                    updated_at: Set(now),
                    ..Default::default()
                }
                .insert(&*txn)
                .await?;
                Ok::<_, Error>(row)
            })
            .await?;
        let file = self.get(row.id).await?;
        self.events.publish(MEDIA_FILE_RESOURCE, Action::Created, Some(file.id), &file);
        Ok(file)
    }

    /// Replaces what is recorded of a media file, but for where it belongs.
    pub async fn update(&self, id: i64, new: NewMediaFile) -> Result<MediaFile> {
        let mut files = self.update_many(vec![(id, new)]).await?;
        files.pop().ok_or_else(|| Error::not_found(format!("media file {id}")))
    }

    /// Replaces what is recorded of several media files in one write: all of them or none.
    pub async fn update_many(&self, changes: Vec<(i64, NewMediaFile)>) -> Result<Vec<MediaFile>> {
        let mut checked = Vec::with_capacity(changes.len());
        for (id, new) in changes {
            let row = media_file::Entity::find_by_id(id)
                .one(self.db.conn())
                .await?
                .ok_or_else(|| Error::not_found(format!("media file {id}")))?;
            // The path that is recorded already stays as it is, also while its disk is away.
            let relative = if new.relative_path == row.relative_path {
                row.relative_path
            } else {
                as_recorded(&self.folder(row.version_id).await?, &new.relative_path).await?
            };
            checked.push((id, new, relative));
        }
        let rows = &checked;
        self.db
            .write(|txn| async move {
                for (id, new, relative) in rows {
                    let row = media_file::Entity::find_by_id(*id)
                        .one(&*txn)
                        .await?
                        .ok_or_else(|| Error::not_found(format!("media file {id}")))?;
                    let mut active: media_file::ActiveModel = row.into();
                    active.item_ids = Set(serde_json::json!(new.item_ids));
                    active.relative_path = Set(relative.clone());
                    active.size = Set(new.size);
                    active.quality = Set(new.quality.clone());
                    active.quality_name = Set(new.quality_name.clone());
                    active.languages = Set(serde_json::json!(new.languages));
                    active.custom_formats = Set(serde_json::json!(new.custom_formats));
                    active.custom_format_score = Set(new.custom_format_score);
                    active.media_info =
                        Set(new.media_info.as_ref().and_then(|m| serde_json::to_value(m).ok()));
                    active.release_group = Set(short_name(&new.release_group));
                    active.edition = Set(short_name(&new.edition));
                    active.scene_name = Set(new.scene_name.clone());
                    active.original_path = Set(new.original_path.clone());
                    active.release_type = Set(new.release_type.clone());
                    active.indexer_flags = Set(serde_json::json!(new.indexer_flags));
                    active.updated_at = Set(mediarr_db::now());
                    active.update(&*txn).await?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        let mut files = Vec::with_capacity(checked.len());
        for (id, _, _) in &checked {
            let file = self.get(*id).await?;
            self.events.publish(MEDIA_FILE_RESOURCE, Action::Updated, Some(*id), &file);
            files.push(file);
        }
        Ok(files)
    }

    /// Puts right when a recorded file was added, as the program it is brought over from says
    /// (see [`Self::add_as_of`]).
    pub async fn set_added_at(&self, id: i64, added_at: DateTime<Utc>) -> Result<MediaFile> {
        let changed = media_file::Entity::update_many()
            .col_expr(media_file::Column::AddedAt, added_at.into())
            .col_expr(media_file::Column::UpdatedAt, mediarr_db::now().into())
            .filter(media_file::Column::Id.eq(id))
            .exec(self.db.conn())
            .await?;
        if changed.rows_affected == 0 {
            return Err(Error::not_found(format!("media file {id}")));
        }
        let file = self.get(id).await?;
        self.events.publish(MEDIA_FILE_RESOURCE, Action::Updated, Some(id), &file);
        Ok(file)
    }

    /// What can be told of a file from a recorded one, as a new record would carry it.
    pub fn as_new(file: &MediaFile) -> NewMediaFile {
        NewMediaFile {
            title_id: file.title_id,
            version_id: file.version_id,
            item_ids: file.item_ids.clone(),
            relative_path: file.relative_path.clone(),
            size: file.size,
            quality: file.quality.clone(),
            quality_name: file.quality_name.clone(),
            languages: file.languages.clone(),
            custom_formats: file.custom_formats.clone(),
            custom_format_score: file.custom_format_score,
            media_info: file.media_info.clone(),
            release_group: file.release_group.clone(),
            edition: file.edition.clone(),
            scene_name: file.scene_name.clone(),
            original_path: file.original_path.clone(),
            release_type: file.release_type.clone(),
            indexer_flags: file.indexer_flags.clone(),
        }
    }

    /// Forgets a media file. Nothing on disk is touched; the files beside it lose their link
    /// to it.
    pub async fn remove(&self, id: i64) -> Result<()> {
        self.db
            .write(|txn| async move {
                let removed = media_file::Entity::delete_by_id(id).exec(&*txn).await?;
                if removed.rows_affected == 0 {
                    return Err(Error::not_found(format!("media file {id}")));
                }
                extra_file::Entity::update_many()
                    .col_expr(extra_file::Column::MediaFileId, Option::<i64>::None.into())
                    .filter(extra_file::Column::MediaFileId.eq(id))
                    .exec(&*txn)
                    .await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.events.deleted(MEDIA_FILE_RESOURCE, id);
        Ok(())
    }

    // ----- extra files ----------------------------------------------------------------------

    async fn extra_views(&self, rows: Vec<extra_file::Model>) -> Result<Vec<ExtraFile>> {
        let mut versions: Vec<i64> = rows.iter().map(|r| r.version_id).collect();
        versions.sort_unstable();
        versions.dedup();
        let folders = self.folders(&versions).await?;
        Ok(rows
            .into_iter()
            .map(|r| {
                let folder = folders.get(&r.version_id).cloned().unwrap_or_default();
                ExtraFile {
                    path: join_path(&folder, &r.relative_path),
                    id: r.id,
                    title_id: r.title_id,
                    version_id: r.version_id,
                    media_file_id: r.media_file_id,
                    kind: ExtraKind::parse(&r.kind),
                    consumer: r.consumer,
                    relative_path: r.relative_path,
                    extension: r.extension,
                    language: r.language,
                    language_tags: strings(&r.language_tags),
                    hash: r.hash,
                    added_at: r.added_at,
                    updated_at: r.updated_at,
                }
            })
            .collect())
    }

    pub async fn extras_of_title(&self, title_id: i64) -> Result<Vec<ExtraFile>> {
        let rows = extra_file::Entity::find()
            .filter(extra_file::Column::TitleId.eq(title_id))
            .order_by_asc(extra_file::Column::RelativePath)
            .all(self.db.conn())
            .await?;
        self.extra_views(rows).await
    }

    pub async fn extras_of_version(&self, version_id: i64) -> Result<Vec<ExtraFile>> {
        let rows = extra_file::Entity::find()
            .filter(extra_file::Column::VersionId.eq(version_id))
            .order_by_asc(extra_file::Column::RelativePath)
            .all(self.db.conn())
            .await?;
        self.extra_views(rows).await
    }

    /// Records an extra file, or updates the record of the one at the same place.
    pub async fn put_extra(&self, new: NewExtraFile) -> Result<ExtraFile> {
        let relative = as_recorded(&self.folder(new.version_id).await?, &new.relative_path).await?;
        let extension = Path::new(&relative)
            .extension()
            .map(|e| e.to_string_lossy().to_ascii_lowercase())
            .unwrap_or_default();
        let (new, relative, extension) = (&new, &relative, &extension);
        let id = self
            .db
            .write(|txn| async move {
                let now = mediarr_db::now();
                let existing = extra_file::Entity::find()
                    .filter(extra_file::Column::VersionId.eq(new.version_id))
                    .filter(extra_file::Column::RelativePath.eq(relative.clone()))
                    .one(&*txn)
                    .await?;
                let mut active = match existing {
                    Some(row) => row.into(),
                    None => extra_file::ActiveModel { added_at: Set(now), ..Default::default() },
                };
                active.title_id = Set(new.title_id);
                active.version_id = Set(new.version_id);
                active.media_file_id = Set(new.media_file_id);
                active.kind = Set(new.kind.as_str().to_string());
                active.consumer = Set(new.consumer.clone());
                active.relative_path = Set(relative.clone());
                active.extension = Set(extension.clone());
                active.language = Set(new.language.clone());
                active.language_tags = Set(serde_json::json!(new.language_tags));
                active.hash = Set(new.hash.clone());
                active.updated_at = Set(now);
                let saved = active.save(&*txn).await?;
                let id = saved.id.clone().unwrap();
                Ok::<_, Error>(id)
            })
            .await?;
        let row = extra_file::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("extra file {id}")))?;
        let file = self.extra_views(vec![row]).await?.pop().ok_or_else(|| Error::not_found("extra file"))?;
        self.events.publish(EXTRA_FILE_RESOURCE, Action::Updated, Some(id), &file);
        Ok(file)
    }

    pub async fn remove_extra(&self, id: i64) -> Result<()> {
        extra_file::Entity::delete_by_id(id).exec(self.db.conn()).await?;
        self.events.deleted(EXTRA_FILE_RESOURCE, id);
        Ok(())
    }

    /// Moves the record of an extra file to another path below the same folder.
    pub async fn move_extra(&self, id: i64, relative: &str) -> Result<()> {
        let row = extra_file::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("extra file {id}")))?;
        let relative = as_recorded(&self.folder(row.version_id).await?, relative).await?;
        let mut active: extra_file::ActiveModel = row.into();
        active.relative_path = Set(relative);
        active.updated_at = Set(mediarr_db::now());
        active.update(self.db.conn()).await?;
        self.events.publish(EXTRA_FILE_RESOURCE, Action::Updated, Some(id), &serde_json::Value::Null);
        Ok(())
    }

    /// Extra files that belong to a media file that is no longer recorded, or to none when
    /// they need one (subtitles): what the orphan cleanup removes from the record.
    pub async fn orphaned_extras(&self) -> Result<Vec<ExtraFile>> {
        let rows = extra_file::Entity::find()
            .filter(extra_file::Column::MediaFileId.is_null())
            .filter(extra_file::Column::Kind.eq(ExtraKind::Subtitle.as_str()))
            .all(self.db.conn())
            .await?;
        self.extra_views(rows).await
    }
}

/// A release group or an edition, cut to what its column holds. Both come from the name of a
/// release or from a person and can be of any length; the file is in the library already when it
/// is recorded, and must not be left without a record for that.
fn short_name(name: &Option<String>) -> Option<String> {
    name.as_deref().map(|name| crate::text::fitted(name, 190))
}

fn view(r: media_file::Model, folder: &str) -> MediaFile {
    MediaFile {
        path: join_path(folder, &r.relative_path),
        id: r.id,
        title_id: r.title_id,
        version_id: r.version_id,
        item_ids: ids(&r.item_ids),
        relative_path: r.relative_path,
        size: r.size,
        quality: r.quality,
        quality_name: r.quality_name,
        languages: strings(&r.languages),
        custom_formats: ids(&r.custom_formats),
        custom_format_score: r.custom_format_score,
        media_info: r.media_info.and_then(|m| serde_json::from_value(m).ok()),
        release_group: r.release_group,
        edition: r.edition,
        scene_name: r.scene_name,
        original_path: r.original_path,
        release_type: r.release_type,
        indexer_flags: strings(&r.indexer_flags),
        added_at: r.added_at,
        updated_at: r.updated_at,
    }
}
