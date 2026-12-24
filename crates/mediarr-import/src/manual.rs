//! Importing by hand (upstream's `ManualImportService`) and importing what lies in a folder
//! (upstream's `DownloadedMovieImportService`, behind `DownloadedMoviesScan`).

use std::collections::{HashMap, HashSet};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use mediarr_core::files::MediaFile;
use mediarr_core::media::library::Title;
use mediarr_core::paging::{MAX_PAGE_SIZE, Paging};
use mediarr_core::{Core, Error, Result};
use mediarr_downloads::Downloads;
use mediarr_downloads::tracking::QueueItem;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::original_language_of;
use mediarr_releases::parser::model::ParsedAlbum;
use mediarr_releases::quality::StoredQuality;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::group::{artists_of, source_folder_name};
use crate::kind::MediaImport;
use crate::local::{LocalFile, Rejection};
use crate::pipeline::{ImportItem, ImportRequest, ImportResult, Pipeline, version_said};
use crate::transfer::ImportMode;

fn language_names(local: &LocalFile) -> Vec<String> {
    local.languages.iter().map(|l| l.name().to_string()).collect()
}

/// A candidate whose items wait for the rest of its group.
struct Pending {
    /// Where it is among the candidates.
    index: usize,
    local: LocalFile,
    detail: mediarr_core::media::library::TitleDetail,
    /// None when the quality of the group has to say it.
    version: Option<mediarr_core::media::library::Version>,
}

/// The files of the library by their paths, also when these go another way through links.
struct Recorded {
    by_path: HashMap<PathBuf, MediaFile>,
    /// Where folders lead that were asked for.
    real: HashMap<PathBuf, PathBuf>,
}

impl Recorded {
    async fn load(pipeline: &Pipeline) -> Result<Self> {
        let mut out = Self { by_path: HashMap::new(), real: HashMap::new() };
        for file in pipeline.core().files().all().await? {
            let path = PathBuf::from(&file.path);
            // Links are followed in the folders that hold the versions' folders, of which there
            // are few, and not in every version's folder.
            let above = path.ancestors().nth(file.relative_path.split('/').count() + 1);
            if let Some(above) = above.map(Path::to_path_buf) {
                let real = out.real_folder(pipeline, &above).await;
                if real != above
                    && let Ok(below) = path.strip_prefix(&above)
                {
                    out.by_path.insert(real.join(below), file.clone());
                }
            }
            out.by_path.insert(path, file);
        }
        Ok(out)
    }

    async fn real_folder(&mut self, pipeline: &Pipeline, folder: &Path) -> PathBuf {
        if let Some(real) = self.real.get(folder) {
            return real.clone();
        }
        let real = pipeline.core().fs().real_path(folder).await;
        self.real.insert(folder.to_path_buf(), real.clone());
        real
    }

    async fn get(&mut self, pipeline: &Pipeline, path: &Path) -> Option<MediaFile> {
        if let Some(file) = self.by_path.get(path) {
            return Some(file.clone());
        }
        let real = self.real_folder(pipeline, path.parent()?).await.join(path.file_name()?);
        self.by_path.get(&real).cloned()
    }
}

/// What a manual import would make of a file.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ManualImportCandidate)]
pub struct ManualImportItem {
    pub path: String,
    /// Below the folder that was looked through.
    pub relative_path: String,
    #[schema(required = true)]
    pub folder_name: Option<String>,
    pub name: String,
    pub size: i64,
    #[schema(required = true)]
    pub media_type: Option<String>,
    #[schema(required = true)]
    pub title_id: Option<i64>,
    #[schema(required = true)]
    pub title_name: Option<String>,
    /// None when the title has several versions and it cannot be told which one the file is for;
    /// the rejections say so then.
    #[schema(required = true)]
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub quality: StoredQuality,
    pub quality_name: String,
    pub languages: Vec<String>,
    #[schema(required = true)]
    pub release_group: Option<String>,
    #[schema(required = true)]
    pub edition: Option<String>,
    pub custom_formats: Vec<String>,
    pub custom_format_score: i32,
    #[schema(required = true)]
    pub download_id: Option<String>,
    pub rejections: Vec<Rejection>,
}

/// The artist of the library a file is of when neither its own name nor that of its folder says
/// so: by its tags, or else by the folders above, of music that is laid out as
/// `Artist/Album/Track`. `root` is the folder a person named.
async fn artist_of(
    core: &Core,
    handler: &dyn MediaImport,
    titles: &[Title],
    root: &Path,
    local: &LocalFile,
) -> Option<i64> {
    let find = |name: &str| {
        let mut parsed = local.file_info.clone();
        parsed.album = Some(ParsedAlbum { artist_name: name.to_string(), ..Default::default() });
        handler.find_title(titles, &parsed)
    };
    if let Some(found) = artists_of(core, &local.path).await.iter().find_map(|name| find(name)) {
        return Some(found);
    }
    // The folder of the artist is above those of the albums; `root` can be that itself.
    let mut folders: Vec<&Path> =
        local.path.ancestors().skip(1).take_while(|folder| folder.starts_with(root)).collect();
    let top = folders.pop();
    let names = folders.into_iter().rev().chain(top).filter_map(Path::file_name);
    names.map(|name| name.to_string_lossy()).find_map(|name| find(&name))
}

/// Every file once. A video can be listed for films and for series; the reading that knows the
/// most of it stays, and one that knows no title says no media type either.
fn once_each(readings: Vec<ManualImportItem>) -> Vec<ManualImportItem> {
    // A known title first, then what of it the file holds, then the least speaking against it.
    let knows = |item: &ManualImportItem| {
        let understood = !item.rejections.iter().any(|r| r.reason == "unknownItems");
        let against = std::cmp::Reverse(item.rejections.len());
        (item.title_id.is_some(), understood, !item.item_ids.is_empty(), against)
    };
    let mut places: HashMap<String, usize> = HashMap::new();
    let mut out: Vec<ManualImportItem> = Vec::new();
    for item in readings {
        let Some(&place) = places.get(&item.path) else {
            places.insert(item.path.clone(), out.len());
            out.push(item);
            continue;
        };
        if knows(&item) > knows(&out[place]) {
            out[place] = item;
        }
        if out[place].title_id.is_none() {
            out[place].media_type = None;
        }
    }
    out
}

/// Where to look for files to import by hand.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct ManualImportQuery {
    /// A folder or file on this machine.
    #[param(value_type = String, required = false)]
    pub folder: Option<String>,
    /// A download whose files to list.
    #[param(value_type = String, required = false)]
    pub download_id: Option<String>,
    /// The title the files are of, when it is known.
    #[param(value_type = i64, required = false)]
    pub title_id: Option<i64>,
    /// The media type the files are of; every one the pipeline handles when left out.
    #[param(value_type = String, required = false)]
    pub media_type: Option<String>,
    /// Leave out files already in the library.
    pub filter_existing_files: bool,
}

/// A manual import to carry out.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ManualImportRequest)]
pub struct ManualImport {
    pub files: Vec<ImportItem>,
    #[serde(default)]
    pub import_mode: ImportMode,
}

impl Pipeline {
    pub(crate) async fn folder_of_download(&self, download_id: &str) -> Result<String> {
        use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
        use mediarr_downloads::entity::grab;
        let row = grab::Entity::find()
            .filter(grab::Column::DownloadId.eq(download_id))
            .order_by_desc(grab::Column::Id)
            .one(self.core().db().conn())
            .await?;
        let grabbed = row.is_some();
        if let Some(path) = row.and_then(|row| row.output_path) {
            return Ok(path);
        }
        // What was added to the client by hand has no grab.
        let tracked = self.tracked_download(download_id).await;
        if !grabbed && tracked.is_none() {
            return Err(Error::not_found(format!("download {download_id}")));
        }
        tracked
            .and_then(|item| item.output_path)
            .ok_or_else(|| Error::invalid("the download client has not said where that download is"))
    }

    /// A download as the queue shows it, whether Mediarr grabbed it or not.
    async fn tracked_download(&self, download_id: &str) -> Option<QueueItem> {
        let downloads = self.core().service::<Downloads>()?;
        let mut page = 1;
        loop {
            let paging = Paging::new(page, MAX_PAGE_SIZE).ok()?;
            let found = downloads.queue(paging, None, true).await.ok()?;
            let last = page * MAX_PAGE_SIZE >= found.total;
            if let Some(item) = found.records.into_iter().find(|item| item.download_id == download_id) {
                return Some(item);
            }
            if last {
                return None;
            }
            page += 1;
        }
    }

    /// Whether the download client still needs the files of a download, as it says itself. Of one
    /// it no longer has, those of a torrent stay.
    async fn source_must_stay(
        &self,
        grab: Option<&crate::local::GrabInfo>,
        download_id: Option<&str>,
    ) -> bool {
        if let Some(id) = download_id
            && let Some(downloads) = self.core().service::<Downloads>()
            && let Some(can_move) = downloads.can_move_files(id).await
        {
            return !can_move;
        }
        grab.is_some_and(|grab| grab.protocol.as_deref() == Some("torrent"))
    }

    /// The download not yet finished with whose folder a file lies in, for one imported by
    /// hand from a folder.
    async fn download_holding(&self, path: &str) -> Option<String> {
        use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
        use mediarr_downloads::entity::grab;
        let rows = grab::Entity::find()
            .filter(grab::Column::State.is_not_in(["imported", "failed", "ignored"]))
            .filter(grab::Column::OutputPath.is_not_null())
            .filter(grab::Column::DownloadId.is_not_null())
            .order_by_desc(grab::Column::Id)
            .all(self.core().db().conn())
            .await
            .ok()?;
        let holds = |folder: &str| !folder.trim().is_empty() && Path::new(path).starts_with(folder);
        rows.into_iter().find(|row| row.output_path.as_deref().is_some_and(holds))?.download_id
    }

    /// Fails when there is nothing at the path a person gave, or when Mediarr may not read it.
    async fn check_can_be_read(&self, path: &Path) -> Result<()> {
        let fs = self.core().fs();
        let shown = path.display();
        let looked = match fs.metadata(path).await {
            Ok(meta) if meta.is_dir() => fs.read_dir(path).await.map(drop),
            looked => looked.map(drop),
        };
        looked.map_err(|error| match error.io_kind() {
            Some(ErrorKind::NotFound) => Error::not_found(format!("the folder or file {shown}")),
            Some(ErrorKind::PermissionDenied) => Error::invalid(format!("Mediarr may not read {shown}")),
            _ => Error::invalid(format!("{shown} cannot be read: {error}")),
        })
    }

    /// What a manual import would make of the files in a folder or download.
    pub async fn manual_candidates(&self, query: &ManualImportQuery) -> Result<Vec<ManualImportItem>> {
        let folder = match (&query.folder, &query.download_id) {
            (Some(folder), _) if !folder.trim().is_empty() => folder.trim().to_string(),
            (_, Some(id)) => self.folder_of_download(id).await?,
            _ => return Err(Error::invalid("give a folder or a download")),
        };
        let root = PathBuf::from(&folder);
        if !root.is_absolute() {
            return Err(Error::invalid("the folder must be a whole path"));
        }
        self.check_can_be_read(&root).await?;
        let grab = match &query.download_id {
            Some(id) => self.grab_by_download(id).await,
            None => None,
        };
        let media_types: Vec<String> = match (&query.media_type, query.title_id) {
            (Some(media_type), _) => vec![media_type.clone()],
            (None, Some(title_id)) => vec![self.core().library().get_title(title_id).await?.title.media_type],
            (None, None) => match grab.as_ref().and_then(|g| g.title_id) {
                Some(title_id) => vec![self.core().library().get_title(title_id).await?.title.media_type],
                None => self.media_types(),
            },
        };
        let mut out = Vec::new();
        let mut recorded = Recorded::load(self).await?;
        for media_type in media_types {
            let handler = self.handler(&media_type)?;
            let kind = handler.kind();
            // Files of a media type told apart in groups wait for the rest of their group.
            let group = self.group_handler(&media_type);
            let mut pending: Vec<Pending> = Vec::new();
            let titles = self.core().library().all_titles(&media_type).await?;
            for path in self.media_files_in(kind, &root).await? {
                let known = recorded.get(self, &path).await;
                if known.is_some() && query.filter_existing_files {
                    continue;
                }
                // A file of the library is what is recorded of it, and not a film as well when it
                // is an episode.
                if known.as_ref().is_some_and(|file| !titles.iter().any(|t| t.id == file.title_id)) {
                    continue;
                }
                let folder_name = source_folder_name(kind, &path, None);
                let mut local =
                    self.local_file(kind, &path, folder_name.clone(), grab.clone(), false).await?;
                if let Some(file) = &known {
                    local.take_over(file);
                }
                // A download grabbed for a title of another media type says nothing here.
                let grabbed =
                    grab.as_ref().and_then(|g| g.title_id).filter(|id| titles.iter().any(|t| t.id == *id));
                let title_id = query
                    .title_id
                    .or_else(|| known.as_ref().map(|file| file.title_id))
                    .or(grabbed)
                    .or_else(|| handler.find_title(&titles, &local.file_info))
                    .or_else(|| local.folder_info.as_ref().and_then(|f| handler.find_title(&titles, f)));
                let title_id = match title_id {
                    None if group.is_some() => {
                        artist_of(self.core(), handler.as_ref(), &titles, &root, &local).await
                    }
                    title_id => title_id,
                };
                let mut item = ManualImportItem {
                    path: path.display().to_string(),
                    relative_path: path
                        .strip_prefix(&root)
                        .map(|p| p.display().to_string())
                        .unwrap_or_default(),
                    folder_name,
                    name: local.file_name(),
                    size: local.size,
                    media_type: Some(media_type.clone()),
                    title_id: None,
                    title_name: None,
                    version_id: None,
                    item_ids: Vec::new(),
                    quality: local.quality.stored(),
                    quality_name: local.quality.quality.name.to_string(),
                    languages: language_names(&local),
                    release_group: local.release_group.clone(),
                    edition: local.edition.clone(),
                    custom_formats: Vec::new(),
                    custom_format_score: 0,
                    download_id: query.download_id.clone(),
                    rejections: Vec::new(),
                };
                let Some(title_id) = title_id else {
                    item.rejections.push(Rejection::permanent("unknownMovie", "Unknown title"));
                    out.push(item);
                    continue;
                };
                let detail = self.core().library().get_title(title_id).await?;
                if known.is_none() {
                    self.recall_other_videos(&detail, &mut local).await?;
                }
                local.fill_in_languages(original_language_of(&detail.title));
                item.languages = language_names(&local);
                // What is recorded of the file counts for the title it is recorded for.
                let known = known.filter(|file| file.title_id == title_id);
                let said = version_said(&detail, known.as_ref().map(|f| f.version_id), grab.as_ref())?;
                item.title_id = Some(title_id);
                item.title_name = Some(detail.title.name.clone());
                if group.is_some() {
                    pending.push(Pending { index: out.len(), local, detail, version: said });
                    out.push(item);
                    continue;
                }
                let recorded_items =
                    known.map(|f| f.item_ids).filter(|ids| !ids.is_empty() || kind == ReleaseKind::Movie);
                let items = match recorded_items.map_or_else(|| handler.items_of(&detail, &local), Ok) {
                    Ok(items) => items,
                    Err(reason) => {
                        item.rejections.push(Rejection::permanent("unknownItems", reason));
                        out.push(item);
                        continue;
                    }
                };
                item.item_ids = items.clone();
                let version = match said {
                    Some(version) => Ok(version),
                    None => self.version_for(&detail, &[local.quality]).await,
                };
                let version = match version {
                    Ok(version) => version,
                    Err(unknown) => {
                        item.rejections.push(unknown);
                        out.push(item);
                        continue;
                    }
                };
                item.version_id = Some(version.id);
                let formats = self.score_for_import(&mut local, &detail, &version, &items).await;
                item.custom_formats = crate::pipeline::format_names(&formats, &local.custom_formats);
                item.custom_format_score = local.custom_format_score;
                let existing = self.core().files().of_version(version.id).await?;
                item.rejections = self.decide(&local, &detail, &version, &items, &existing, true).await;
                out.push(item);
            }
            if let Some(group) = group {
                self.identify_candidates(group.as_ref(), pending, grab.as_ref(), &mut out).await?;
            }
        }
        Ok(once_each(out))
    }

    /// The items and decisions of candidates of a media type told apart in groups: the files
    /// of each title that lie in one folder, together.
    async fn identify_candidates(
        &self,
        group: &dyn crate::group::GroupImport,
        pending: Vec<Pending>,
        grab: Option<&crate::local::GrabInfo>,
        out: &mut [ManualImportItem],
    ) -> Result<()> {
        let entries = pending
            .into_iter()
            .map(|p| (p.detail.title.id, p.version.as_ref().map(|v| v.id), p.local.path.clone(), p))
            .collect();
        for ((title_id, version_id, _), members) in crate::group::groups(entries) {
            let Some(first) = members.first() else { continue };
            let detail = first.detail.clone();
            let given: Vec<i64> =
                grab.filter(|g| g.title_id == Some(title_id)).map(|g| g.item_ids.clone()).unwrap_or_default();
            let locals: Vec<LocalFile> = members.iter().map(|m| m.local.clone()).collect();
            let context = crate::group::GroupContext { new_download: true, manual: true };
            let (version, found) =
                self.identify_group(group, &detail, version_id, &locals, &given, context).await?;
            let existing = match &version {
                Ok(version) => self.core().files().of_version(version.id).await?,
                Err(_) => Vec::new(),
            };
            for (mut member, identified) in members.into_iter().zip(found) {
                let item = &mut out[member.index];
                if let Some(quality) = identified.quality.filter(|_| member.local.quality.quality.id == 0) {
                    member.local.quality = quality;
                    item.quality = member.local.quality.stored();
                    item.quality_name = member.local.quality.quality.name.to_string();
                }
                if member.local.media_info.is_none() {
                    member.local.media_info = identified.media_info.clone();
                }
                let items = match identified.items {
                    Ok(items) => items,
                    Err(reason) => {
                        item.rejections.push(Rejection::permanent("unknownItems", reason));
                        continue;
                    }
                };
                item.item_ids = items.clone();
                let version = match &version {
                    Ok(version) => version,
                    Err(unknown) => {
                        item.rejections.push(unknown.clone());
                        continue;
                    }
                };
                item.version_id = Some(version.id);
                let formats = self.score_for_import(&mut member.local, &detail, version, &items).await;
                item.custom_formats = crate::pipeline::format_names(&formats, &member.local.custom_formats);
                item.custom_format_score = member.local.custom_format_score;
                item.rejections = self.decide(&member.local, &detail, version, &items, &existing, true).await;
                item.rejections.extend(identified.rejections);
            }
        }
        Ok(())
    }

    /// Imports files a person chose.
    pub async fn manual_import(&self, request: ManualImport) -> Result<Vec<ImportResult>> {
        if request.files.is_empty() {
            return Err(Error::invalid("there are no files to import"));
        }
        let mut results = Vec::new();
        // Files of one download share its grab, and are imported together: the files of an
        // album are matched to its release as a whole.
        let mut batches: Vec<(Option<String>, Vec<ImportItem>)> = Vec::new();
        // A file is imported once: a second time it would be gone, or replace itself.
        let mut seen = HashSet::new();
        for mut file in request.files.into_iter().filter(|file| seen.insert(file.path.clone())) {
            // The download is finished with once its files were imported, however they were found.
            // A listing of a folder sends it empty.
            if file.download_id.as_deref().is_none_or(str::is_empty) {
                file.download_id = self.download_holding(&file.path).await;
            }
            match batches.iter_mut().find(|(id, _)| *id == file.download_id) {
                Some((_, files)) => files.push(file),
                None => batches.push((file.download_id.clone(), vec![file])),
            }
        }
        for (download_id, files) in batches {
            let grab = match &download_id {
                Some(id) => self.grab_by_download(id).await,
                None => None,
            };
            let source_must_stay = self.source_must_stay(grab.as_ref(), download_id.as_deref()).await;
            let import = ImportRequest {
                items: files,
                mode: request.import_mode,
                source_must_stay,
                manual: true,
                grab: grab.clone(),
            };
            let imported = self.import(import).await;
            self.announce_albums(&imported, grab.as_ref()).await;
            if let Some(id) = &download_id
                && self.all_of_download_is_in(id, &imported).await
                && let Some(downloads) = self.core().service::<Downloads>()
                && let Err(error) = downloads.imported_by_hand(id).await
            {
                tracing::warn!(download = %id, %error, "a download imported by hand could not be finished with");
            }
            results.extend(imported);
        }
        Ok(results)
    }

    /// Imports what lies in a folder: each file to the title its name says, when the
    /// decisions allow.
    pub async fn import_folder(
        &self,
        folder: &str,
        download_id: Option<&str>,
        mode: ImportMode,
    ) -> Result<Vec<ImportResult>> {
        self.import_folder_of(None, folder, download_id, mode).await
    }

    /// As [`Pipeline::import_folder`], for the files of one media type only (upstream's
    /// `DownloadedMoviesScan` takes films and nothing else).
    pub async fn import_folder_of(
        &self,
        media_type: Option<&str>,
        folder: &str,
        download_id: Option<&str>,
        mode: ImportMode,
    ) -> Result<Vec<ImportResult>> {
        let query = ManualImportQuery {
            media_type: media_type.map(str::to_string),
            folder: Some(folder.to_string()),
            download_id: download_id.map(str::to_string),
            // Nobody chose these files, and those of the library are where they belong.
            filter_existing_files: true,
            ..Default::default()
        };
        let candidates = self.manual_candidates(&query).await?;
        // Beside a file that can be imported, those of the same title that cannot go along too. The
        // import turns them down again, and knows of them: a making-of must not become the film
        // while the film itself does not fit on the disk. An album is matched with all its files.
        let titles: HashSet<i64> =
            candidates.iter().filter(|c| c.rejections.is_empty()).filter_map(|c| c.title_id).collect();
        let mut results = Vec::new();
        let mut items = Vec::new();
        for candidate in candidates {
            let Some(title_id) = candidate.title_id.filter(|id| titles.contains(id)) else {
                results.push(ImportResult {
                    path: candidate.path,
                    imported: false,
                    destination: None,
                    file_id: None,
                    rejections: candidate.rejections,
                    errors: Vec::new(),
                });
                continue;
            };
            items.push(ImportItem {
                path: candidate.path,
                folder_name: candidate.folder_name,
                title_id,
                version_id: candidate.version_id,
                item_ids: Some(candidate.item_ids),
                quality: None,
                languages: None,
                release_group: None,
                edition: None,
                download_id: download_id.map(str::to_string),
            });
        }
        if !items.is_empty() {
            // Imported together: the files of an album are matched to its release as a whole.
            let grab = match download_id {
                Some(id) => self.grab_by_download(id).await,
                None => None,
            };
            let source_must_stay = self.source_must_stay(grab.as_ref(), download_id).await;
            let import = ImportRequest { items, mode, source_must_stay, manual: false, grab: grab.clone() };
            let imported = self.import(import).await;
            self.announce_albums(&imported, grab.as_ref()).await;
            results.extend(imported);
        }
        Ok(results)
    }
}
