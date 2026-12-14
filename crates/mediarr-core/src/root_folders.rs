//! Root folders: the directories a media type's library lives under.

use std::path::{Component, Path, PathBuf};

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, ModelTrait, QueryFilter, QueryOrder};
use mediarr_fs::Fs;

use crate::entity::root_folder;
use crate::error::{Error, Result, unique_as_conflict};
use crate::events::{Action, EventBus};
use crate::media::MediaRegistry;
use crate::media::library::Library;

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UnmappedFolder {
    pub name: String,
    pub path: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RootFolder {
    pub id: i64,
    pub media_type: String,
    pub path: String,
    pub name: String,
    pub created_at: DateTime<Utc>,
    /// Whether the directory can be read right now.
    pub accessible: bool,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub free_space: Option<u64>,
    #[schema(required = true)]
    pub total_space: Option<u64>,
    /// Folders inside the root folder that no tracked version uses. Filled only when asked for.
    pub unmapped_folders: Vec<UnmappedFolder>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewRootFolder {
    pub media_type: String,
    pub path: String,
    #[serde(default)]
    pub name: Option<String>,
}

/// Free space of one filesystem in use by the application.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiskSpace {
    pub path: String,
    pub label: String,
    pub free_space: u64,
    pub total_space: u64,
}

/// Folders that operating systems and network storage create on their own; never titles.
const SPECIAL_FOLDERS: [&str; 9] = [
    "$recycle.bin",
    "system volume information",
    "recycler",
    "lost+found",
    ".appledb",
    ".appledesktop",
    ".appledouble",
    "@eadir",
    ".grab",
];

/// Directories that belong to the operating system; a library must not live in them.
fn system_folders() -> &'static [&'static str] {
    if cfg!(target_os = "macos") {
        &["/System"]
    } else if cfg!(windows) {
        &["C:\\Windows"]
    } else {
        &["/bin", "/boot", "/lib", "/sbin", "/proc", "/usr/bin"]
    }
}

/// The path without `.` components, repeated separators or a trailing separator. Refuses
/// relative paths and `..`, which would make two spellings of one folder look different.
pub fn normalize(raw: &str) -> Result<PathBuf> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(Error::invalid("a path is required"));
    }
    let path = Path::new(trimmed);
    if !path.is_absolute() {
        return Err(Error::invalid(format!("{trimmed} is not an absolute path")));
    }
    let mut out = PathBuf::new();
    for component in path.components() {
        match component {
            Component::ParentDir => {
                return Err(Error::invalid(format!("{trimmed} must not contain .. components")));
            }
            Component::CurDir => {}
            other => out.push(other.as_os_str()),
        }
    }
    Ok(out)
}

fn same_or_inside(path: &Path, dir: &Path) -> bool {
    path == dir || path.starts_with(dir)
}

#[derive(Debug, Clone)]
pub struct RootFolders {
    db: Db,
    fs: Fs,
    events: EventBus,
    registry: MediaRegistry,
    library: Library,
}

impl RootFolders {
    pub fn new(db: Db, fs: Fs, events: EventBus, registry: MediaRegistry, library: Library) -> Self {
        Self { db, fs, events, registry, library }
    }

    /// Every root folder with its free space. `media_type` narrows the list.
    pub async fn list(&self, media_type: Option<&str>) -> Result<Vec<RootFolder>> {
        let mut find = root_folder::Entity::find();
        if let Some(media_type) = media_type {
            find =
                find.filter(root_folder::Column::MediaType.eq(self.registry.require(media_type)?.id.clone()));
        }
        let rows = find
            .order_by_asc(root_folder::Column::MediaType)
            .order_by_asc(root_folder::Column::Path)
            .all(self.db.conn())
            .await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.describe(row, false).await?);
        }
        Ok(out)
    }

    /// One root folder with the folders in it that no tracked version uses.
    pub async fn get(&self, id: i64) -> Result<RootFolder> {
        let row = self.find(id).await?;
        self.describe(row, true).await
    }

    pub async fn add(&self, new: NewRootFolder) -> Result<RootFolder> {
        let descriptor = self.registry.require(&new.media_type)?.clone();
        let path = normalize(&new.path)?;
        let shown = path.display().to_string();
        for system in system_folders() {
            if same_or_inside(&path, Path::new(system)) {
                return Err(Error::invalid(format!("{shown} is inside the system folder {system}")));
            }
        }
        if path.parent().is_none() {
            return Err(Error::invalid("the root of a filesystem cannot be a root folder"));
        }
        let app_data = self.fs.app_data();
        if same_or_inside(&path, app_data) || same_or_inside(app_data, &path) {
            return Err(Error::invalid(format!(
                "{shown} overlaps the application data directory {}; a library must live elsewhere",
                app_data.display()
            )));
        }
        match self.fs.metadata(&path).await {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(Error::invalid(format!("{shown} is not a directory"))),
            Err(e) => return Err(Error::invalid(format!("{shown} cannot be used: {e}"))),
        }
        if let Err(e) = self.fs.read_dir(&path).await {
            return Err(Error::invalid(format!("{shown} cannot be read: {e}")));
        }
        self.check_writable(&path).await?;

        let name =
            new.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(str::to_string).unwrap_or_else(
                || {
                    path.file_name()
                        .map(|n| n.to_string_lossy().into_owned())
                        .unwrap_or_else(|| shown.clone())
                },
            );
        let row = root_folder::ActiveModel {
            media_type: Set(descriptor.id.clone()),
            path: Set(shown.clone()),
            name: Set(name),
            created_at: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(self.db.conn())
        .await
        .map_err(unique_as_conflict(|| format!("{shown} is already a root folder")))?;
        let folder = self.describe(row, true).await?;
        self.events.publish("rootFolder", Action::Created, Some(folder.id), &folder);
        Ok(folder)
    }

    /// A library folder the application cannot write to would fail at the first import, so
    /// this is checked up front by creating and removing a small file. In safe mode nothing
    /// outside the data directory is written, so the check is left out.
    async fn check_writable(&self, path: &Path) -> Result<()> {
        if self.fs.safe_mode() {
            return Ok(());
        }
        let probe = path.join(format!(".mediarr-write-test-{}", std::process::id()));
        if let Err(e) = self.fs.write(&probe, b"").await {
            return Err(Error::invalid(format!("{} is not writable: {e}", path.display())));
        }
        if let Err(e) = self.fs.remove_file(&probe).await {
            return Err(Error::invalid(format!(
                "{} is writable but files in it cannot be removed: {e}",
                path.display()
            )));
        }
        Ok(())
    }

    /// Removes the root folder from the configuration. Nothing on disk is touched, and
    /// versions that lived under it keep their paths.
    pub async fn delete(&self, id: i64) -> Result<()> {
        let row = self.find(id).await?;
        row.delete(self.db.conn()).await?;
        self.events.deleted("rootFolder", id);
        Ok(())
    }

    /// Free space of every filesystem in use: the data directory and each root folder, one
    /// entry per filesystem.
    pub async fn disk_space(&self) -> Result<Vec<DiskSpace>> {
        let mut candidates = vec![(self.fs.app_data().to_path_buf(), "Application data".to_string())];
        let rows =
            root_folder::Entity::find().order_by_asc(root_folder::Column::Path).all(self.db.conn()).await?;
        candidates.extend(rows.into_iter().map(|r| (PathBuf::from(&r.path), r.name)));
        let mut out: Vec<DiskSpace> = Vec::new();
        let mut listed = Vec::new();
        for (path, label) in candidates {
            let Ok(space) = self.fs.disk_space(&path).await else { continue };
            // Each filesystem is listed once, under the first path found on it.
            if listed.contains(&space.volume) {
                continue;
            }
            listed.push(space.volume);
            out.push(DiskSpace {
                path: path.display().to_string(),
                label,
                free_space: space.free,
                total_space: space.total,
            });
        }
        Ok(out)
    }

    async fn find(&self, id: i64) -> Result<root_folder::Model> {
        root_folder::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("root folder {id}")))
    }

    async fn describe(&self, row: root_folder::Model, with_unmapped: bool) -> Result<RootFolder> {
        let path = PathBuf::from(&row.path);
        let listing = self.fs.read_dir(&path).await;
        let accessible = listing.is_ok();
        let space = if accessible { self.fs.disk_space(&path).await.ok() } else { None };
        let mut unmapped_folders = Vec::new();
        if with_unmapped && let Ok(entries) = listing {
            let used = self.library.version_paths().await?;
            for entry in entries {
                if !entry.is_dir {
                    continue;
                }
                let name = entry.file_name.to_string_lossy().into_owned();
                if SPECIAL_FOLDERS.contains(&name.to_lowercase().as_str()) {
                    continue;
                }
                let full = entry.path.display().to_string();
                if used.iter().any(|u| same_or_inside(Path::new(u), &entry.path)) {
                    continue;
                }
                unmapped_folders.push(UnmappedFolder { name, path: full });
            }
            unmapped_folders.sort_by_key(|a| a.name.to_lowercase());
        }
        Ok(RootFolder {
            id: row.id,
            media_type: row.media_type,
            path: row.path,
            name: row.name,
            created_at: row.created_at,
            accessible,
            free_space: space.map(|s| s.free),
            total_space: space.map(|s| s.total),
            unmapped_folders,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[cfg(unix)]
    #[test]
    fn paths_are_normalized_and_relative_or_parent_paths_refused() {
        assert_eq!(normalize(" /media//movies/./ ").unwrap(), PathBuf::from("/media/movies"));
        assert_eq!(normalize("/media/movies/").unwrap(), PathBuf::from("/media/movies"));
        for bad in ["", "   ", "media/movies", "./x", "/media/../etc"] {
            assert!(normalize(bad).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn containment_is_by_whole_components() {
        assert!(same_or_inside(Path::new("/a/b"), Path::new("/a")));
        assert!(same_or_inside(Path::new("/a"), Path::new("/a")));
        assert!(!same_or_inside(Path::new("/ab"), Path::new("/a")));
        assert!(!same_or_inside(Path::new("/a"), Path::new("/a/b")));
    }
}
