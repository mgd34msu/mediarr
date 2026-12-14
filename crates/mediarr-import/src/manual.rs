//! Importing by hand (upstream's `ManualImportService`) and importing what lies in a folder
//! (upstream's `DownloadedMovieImportService`, behind `DownloadedMoviesScan`).

use std::path::{Path, PathBuf};

use mediarr_core::{Error, Result};
use mediarr_releases::quality::StoredQuality;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::local::Rejection;
use crate::pipeline::{ImportItem, ImportRequest, ImportResult, Pipeline, pick_version};
use crate::transfer::ImportMode;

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
    async fn folder_of_download(&self, download_id: &str) -> Result<String> {
        use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
        use mediarr_downloads::entity::grab;
        let row = grab::Entity::find()
            .filter(grab::Column::DownloadId.eq(download_id))
            .order_by_desc(grab::Column::Id)
            .one(self.core().db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("download {download_id}")))?;
        row.output_path
            .ok_or_else(|| Error::invalid("the download client has not said where that download is"))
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
        for media_type in media_types {
            let handler = self.handler(&media_type)?;
            let kind = handler.kind();
            let titles = self.core().library().all_titles(&media_type).await?;
            let known_paths: Vec<String> = if query.filter_existing_files {
                self.core().files().all().await?.into_iter().map(|f| f.path).collect()
            } else {
                Vec::new()
            };
            for path in self.media_files_in(kind, &root).await? {
                if known_paths.contains(&path.display().to_string()) {
                    continue;
                }
                let folder_name = path
                    .parent()
                    .filter(|p| *p != Path::new("/"))
                    .and_then(|p| p.file_name())
                    .map(|n| n.to_string_lossy().into_owned());
                let mut local =
                    self.local_file(kind, &path, folder_name.clone(), grab.clone(), false).await?;
                let title_id = query
                    .title_id
                    .or_else(|| grab.as_ref().and_then(|g| g.title_id))
                    .or_else(|| handler.find_title(&titles, &local.file_info))
                    .or_else(|| local.folder_info.as_ref().and_then(|f| handler.find_title(&titles, f)));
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
                    languages: local.languages.iter().map(|l| l.name().to_string()).collect(),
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
                let version = pick_version(&detail, None)?;
                item.title_id = Some(title_id);
                item.title_name = Some(detail.title.name.clone());
                item.version_id = Some(version.id);
                let items = match handler.items_of(&detail, local.best_info()) {
                    Ok(items) => items,
                    Err(reason) => {
                        item.rejections.push(Rejection::permanent("unknownItems", reason));
                        out.push(item);
                        continue;
                    }
                };
                item.item_ids = items.clone();
                let formats = self.score(&mut local, &detail, &version).await;
                item.custom_formats = crate::pipeline::format_names(&formats, &local.custom_formats);
                item.custom_format_score = local.custom_format_score;
                let existing = self.core().files().of_version(version.id).await?;
                item.rejections = self.decide(&local, &detail, &version, &items, &existing, true).await;
                out.push(item);
            }
        }
        Ok(out)
    }

    /// Imports files a person chose.
    pub async fn manual_import(&self, request: ManualImport) -> Result<Vec<ImportResult>> {
        if request.files.is_empty() {
            return Err(Error::invalid("there are no files to import"));
        }
        let mut results = Vec::new();
        // Files of one download share its grab.
        for file in request.files {
            let grab = match &file.download_id {
                Some(id) => self.grab_by_download(id).await,
                None => None,
            };
            let source_must_stay = grab.as_ref().and_then(|g| g.protocol.as_deref()) == Some("torrent");
            let import = ImportRequest {
                items: vec![file],
                mode: request.import_mode,
                source_must_stay,
                manual: true,
                grab,
            };
            results.extend(self.import(import).await);
        }
        Ok(results)
    }

    /// Imports what lies in a folder: each file to the title its name says, when the
    /// decisions allow (upstream's `DownloadedMoviesScan`).
    pub async fn import_folder(
        &self,
        folder: &str,
        download_id: Option<&str>,
        mode: ImportMode,
    ) -> Result<Vec<ImportResult>> {
        let query = ManualImportQuery {
            folder: Some(folder.to_string()),
            download_id: download_id.map(str::to_string),
            ..Default::default()
        };
        let candidates = self.manual_candidates(&query).await?;
        let mut results = Vec::new();
        for candidate in candidates {
            if !candidate.rejections.is_empty() {
                results.push(ImportResult {
                    path: candidate.path,
                    imported: false,
                    destination: None,
                    file_id: None,
                    rejections: candidate.rejections,
                    errors: Vec::new(),
                });
                continue;
            }
            let Some(title_id) = candidate.title_id else { continue };
            let grab = match download_id {
                Some(id) => self.grab_by_download(id).await,
                None => None,
            };
            let source_must_stay = grab.as_ref().and_then(|g| g.protocol.as_deref()) == Some("torrent");
            let import = ImportRequest {
                items: vec![ImportItem {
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
                }],
                mode,
                source_must_stay,
                manual: false,
                grab,
            };
            results.extend(self.import(import).await);
        }
        Ok(results)
    }
}
