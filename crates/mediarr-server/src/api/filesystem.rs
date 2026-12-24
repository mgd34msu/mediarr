//! Browsing the server's folders, for choosing a root folder, a backup folder or a folder to
//! import from (upstream's `/filesystem`). Nothing here writes.

use std::path::{Path as FsPath, PathBuf};

use axum::Json;
use axum::extract::State;
use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_releases::ReleaseKind;

use super::{ApiResult, Query, answers};

/// The most entries one folder listing gives.
const MOST_ENTRIES: usize = 5_000;
/// The most media files one search for them gives.
const MOST_MEDIA_FILES: usize = 10_000;
/// How deep a search for media files goes below the folder.
const MEDIA_DEPTH: usize = 8;

/// What an entry of a listing is (upstream's `FileSystemEntityType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FileSystemEntryKind)]
pub enum EntryKind {
    /// A filesystem's top: `/` here, a drive letter on Windows.
    Drive,
    /// The folder above the one listed.
    Parent,
    Folder,
    File,
}

#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FileSystemEntry)]
pub struct Entry {
    #[serde(rename = "type")]
    pub kind: EntryKind,
    pub name: String,
    pub path: String,
    /// Bytes, for a file.
    pub size: Option<u64>,
    pub last_modified: Option<DateTime<Utc>>,
}

/// One folder's contents.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FileSystemListing)]
pub struct Listing {
    /// The folder listed; empty for the list of filesystems.
    pub path: String,
    /// The folder above it, when there is one.
    pub parent: Option<String>,
    pub directories: Vec<Entry>,
    pub files: Vec<Entry>,
    /// There were more entries than one listing gives.
    pub truncated: bool,
}

/// Which folder to list.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ListingQuery {
    /// An absolute path; empty lists the filesystems.
    pub path: String,
    /// Files too, not only folders.
    pub include_files: bool,
    /// Hidden entries (names starting with a dot) too.
    pub include_hidden: bool,
}

fn absolute(path: &str) -> Result<PathBuf, mediarr_core::Error> {
    let path = PathBuf::from(path.trim());
    if !path.is_absolute() {
        return Err(mediarr_core::Error::invalid(format!("{} is not an absolute path", path.display())));
    }
    Ok(path)
}

async fn entry_of(core: &Core, kind: EntryKind, path: &FsPath) -> Entry {
    let meta = core.fs().metadata(path).await.ok();
    Entry {
        kind,
        name: path
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string()),
        path: path.display().to_string(),
        size: meta.as_ref().filter(|m| m.is_file()).map(std::fs::Metadata::len),
        last_modified: meta.and_then(|m| m.modified().ok()).map(DateTime::<Utc>::from),
    }
}

/// The tops of the filesystems: `/`, or on Windows the drives that answer.
async fn drives(core: &Core) -> Vec<Entry> {
    let tops: Vec<String> = if cfg!(windows) {
        // Every letter is asked at once: a network drive that is away can take long to say so.
        let asked = ('A'..='Z').map(|letter| async move {
            let top = format!("{letter}:\\");
            core.fs().metadata(FsPath::new(&top)).await.is_ok().then_some(top)
        });
        futures_util::future::join_all(asked).await.into_iter().flatten().collect()
    } else {
        vec!["/".to_string()]
    };
    tops.into_iter()
        .map(|top| Entry {
            kind: EntryKind::Drive,
            name: top.clone(),
            path: top,
            size: None,
            last_modified: None,
        })
        .collect()
}

/// The folders, and with `includeFiles` the files, of a folder on the server. Without a path
/// the filesystems are listed: the top of the filesystem (on Windows every drive) and every
/// root folder.
#[utoipa::path(
    get,
    path = "/filesystem",
    operation_id = "listFileSystem",
    tag = "Root folders",
    params(ListingQuery),
    responses(
        (status = 200, description = "The folder's contents", body = Listing),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn list(State(core): State<Core>, Query(query): Query<ListingQuery>) -> ApiResult<Listing> {
    if query.path.trim().is_empty() {
        let mut directories = drives(&core).await;
        for folder in core.root_folders().list(None).await? {
            let path = PathBuf::from(&folder.path);
            let mut entry = entry_of(&core, EntryKind::Folder, &path).await;
            entry.name = folder.path.clone();
            directories.push(entry);
        }
        return Ok(Json(Listing {
            path: String::new(),
            parent: None,
            directories,
            files: Vec::new(),
            truncated: false,
        }));
    }
    let path = absolute(&query.path)?;
    let entries = match core.fs().read_dir(&path).await {
        Ok(entries) => entries,
        Err(mediarr_fs::FsError::Io { source, .. }) if source.kind() == std::io::ErrorKind::NotFound => {
            return Err(mediarr_core::Error::not_found(format!("the folder {}", path.display())).into());
        }
        Err(error) => {
            return Err(mediarr_core::Error::invalid(format!(
                "{} cannot be listed: {error}",
                path.display()
            ))
            .into());
        }
    };
    let mut entries: Vec<_> = entries
        .into_iter()
        .filter(|e| query.include_hidden || !e.file_name.to_string_lossy().starts_with('.'))
        .collect();
    entries.sort_by_cached_key(|e| e.file_name.to_string_lossy().to_lowercase());
    // Folders and files are told apart before the listing is cut, so that a folder full of
    // files still gives all its subfolders.
    let mut folders_found = Vec::new();
    let mut files_found = Vec::new();
    for entry in entries {
        // A link is followed to see what it points at.
        let is_dir = entry.is_dir
            || (entry.is_symlink && core.fs().metadata(&entry.path).await.is_ok_and(|m| m.is_dir()));
        if is_dir {
            folders_found.push(entry.path);
        } else if query.include_files {
            files_found.push(entry.path);
        }
    }
    let truncated = folders_found.len() + files_found.len() > MOST_ENTRIES;
    folders_found.truncate(MOST_ENTRIES);
    files_found.truncate(MOST_ENTRIES - folders_found.len());
    let mut directories = Vec::new();
    let mut files = Vec::new();
    if let Some(parent) = path.parent() {
        let mut entry = entry_of(&core, EntryKind::Parent, parent).await;
        entry.name = "..".into();
        directories.push(entry);
    }
    for found in folders_found {
        directories.push(entry_of(&core, EntryKind::Folder, &found).await);
    }
    for found in files_found {
        files.push(entry_of(&core, EntryKind::File, &found).await);
    }
    Ok(Json(Listing {
        path: path.display().to_string(),
        parent: path.parent().map(|p| p.display().to_string()),
        directories,
        files,
        truncated,
    }))
}

/// Which path to look at.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct PathQuery {
    /// An absolute path.
    pub path: String,
}

/// What is at a path.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FileSystemType)]
pub struct PathType {
    /// `folder`, `file`, or null when nothing is there.
    #[serde(rename = "type")]
    pub kind: Option<EntryKind>,
}

/// Whether a path is a folder, a file or nothing.
#[utoipa::path(
    get,
    path = "/filesystem/type",
    operation_id = "getFileSystemType",
    tag = "Root folders",
    params(PathQuery),
    responses((status = 200, description = "What is there", body = PathType), answers::Invalid, answers::Internal)
)]
pub async fn kind(State(core): State<Core>, Query(query): Query<PathQuery>) -> ApiResult<PathType> {
    let path = absolute(&query.path)?;
    let kind = match core.fs().metadata(&path).await {
        Ok(meta) if meta.is_dir() => Some(EntryKind::Folder),
        Ok(_) => Some(EntryKind::File),
        Err(_) => None,
    };
    Ok(Json(PathType { kind }))
}

/// A media file found below a folder.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = FileSystemMediaFile)]
pub struct MediaFile {
    pub path: String,
    /// The path below the folder searched.
    pub relative_path: String,
    pub name: String,
    pub size: u64,
}

/// Which folder to search, and for what.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct MediaFilesQuery {
    /// An absolute path of a folder.
    pub path: String,
    /// `audio` for music files; video files otherwise.
    #[param(value_type = String, required = false)]
    pub kind: Option<String>,
}

/// The video (or, with `kind=audio`, audio) files below a folder.
#[utoipa::path(
    get,
    path = "/filesystem/mediafiles",
    operation_id = "listFileSystemMediaFiles",
    tag = "Root folders",
    params(MediaFilesQuery),
    responses(
        (status = 200, description = "The files found", body = [MediaFile]),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn media_files(
    State(core): State<Core>,
    Query(query): Query<MediaFilesQuery>,
) -> ApiResult<Vec<MediaFile>> {
    let root = absolute(&query.path)?;
    if !core.fs().metadata(&root).await.is_ok_and(|m| m.is_dir()) {
        return Err(mediarr_core::Error::not_found(format!("the folder {}", root.display())).into());
    }
    let kind = if query.kind.as_deref() == Some("audio") { ReleaseKind::Music } else { ReleaseKind::Movie };
    let mut found = Vec::new();
    let mut pending = vec![(root.clone(), 0usize)];
    while let Some((folder, depth)) = pending.pop() {
        let Ok(entries) = core.fs().read_dir(&folder).await else { continue };
        for entry in entries {
            if entry.file_name.to_string_lossy().starts_with('.') {
                continue;
            }
            if entry.is_dir {
                if depth < MEDIA_DEPTH {
                    pending.push((entry.path, depth + 1));
                }
            } else if entry.is_file && mediarr_import::local::is_media(kind, &entry.path) {
                let size = core.fs().metadata(&entry.path).await.map(|m| m.len()).unwrap_or(0);
                found.push(MediaFile {
                    relative_path: entry
                        .path
                        .strip_prefix(&root)
                        .unwrap_or(&entry.path)
                        .display()
                        .to_string(),
                    name: entry.file_name.to_string_lossy().into_owned(),
                    path: entry.path.display().to_string(),
                    size,
                });
                if found.len() >= MOST_MEDIA_FILES {
                    return Ok(Json(found));
                }
            }
        }
    }
    found.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
    Ok(Json(found))
}
