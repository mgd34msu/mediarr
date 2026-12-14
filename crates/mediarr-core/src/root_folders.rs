//! Root folders: the directories a media type's library lives under.
//!
//! A root folder is a folder, not a spelling of one. The path that is asked for is resolved
//! through every link before anything is decided about it, and what is stored is the resolved
//! path: two paths that lead to the same directory are the same root folder.

use std::collections::{HashMap, HashSet};
use std::ffi::OsString;
use std::path::{Component, Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, ModelTrait, PaginatorTrait, QueryFilter,
};
use mediarr_fs::Fs;

use crate::entity::{root_folder, title, title_version};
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
    /// The directory, with every link in the path that was given followed.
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
    /// An absolute path to an existing directory, at most 1000 characters once links in it
    /// are followed.
    pub path: String,
    /// What to call the root folder, at most 190 characters; the directory's own name when
    /// left out.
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

/// Longest root folder path stored, in characters.
pub const MAX_PATH_CHARS: usize = 1000;
/// Longest root folder name, in characters.
pub const MAX_NAME_CHARS: usize = 190;
/// How long looking at one root folder on disk may take before it is reported as not
/// accessible. A folder on a network share that has gone away can otherwise be waited for
/// without end.
pub const PROBE_TIME_LIMIT: Duration = Duration::from_secs(20);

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

/// Directories that belong to the operating system.
///
/// The rule, stated once: a root folder may not be one of these, lie inside one, or contain
/// one. The only exception is [`user_mounts`]: places inside a system directory where the
/// operating system itself puts the user's disks. Both lists are resolved through links
/// before they are compared, like the path that is asked for, so `/bin` on a system where
/// that is a link to `/usr/bin` is covered either way.
///
/// What is on the list is what the operating system owns and manages itself: its programs,
/// libraries, configuration, devices and its own state. What is not on it is where people and
/// services keep data: `/home`, `/mnt`, `/media`, `/srv`, `/opt`, `/usr/local`, `/var/lib`,
/// the temporary directories.
fn system_folders() -> Vec<PathBuf> {
    if cfg!(target_os = "macos") {
        [
            "/System",
            "/Library",
            "/bin",
            "/sbin",
            "/etc",
            "/dev",
            "/cores",
            "/private/etc",
            "/usr/bin",
            "/usr/lib",
            "/usr/libexec",
            "/usr/sbin",
            "/usr/share",
        ]
        .iter()
        .map(PathBuf::from)
        .collect()
    } else if cfg!(windows) {
        let named = |variable: &str, usual: &str| {
            std::env::var_os(variable).map(PathBuf::from).unwrap_or_else(|| PathBuf::from(usual))
        };
        vec![
            named("SystemRoot", "C:\\Windows"),
            named("ProgramFiles", "C:\\Program Files"),
            named("ProgramFiles(x86)", "C:\\Program Files (x86)"),
            named("ProgramData", "C:\\ProgramData"),
        ]
    } else {
        [
            "/bin",
            "/boot",
            "/dev",
            "/etc",
            "/lib",
            "/lib32",
            "/lib64",
            "/libx32",
            "/proc",
            "/run",
            "/sbin",
            "/sys",
            "/usr/bin",
            "/usr/include",
            "/usr/lib",
            "/usr/lib32",
            "/usr/lib64",
            "/usr/libexec",
            "/usr/sbin",
            "/usr/share",
            "/usr/src",
            "/var/cache",
            "/var/lock",
            "/var/log",
            "/var/run",
            "/var/spool",
        ]
        .iter()
        .map(PathBuf::from)
        .collect()
    }
}

/// Places inside a system directory where the operating system mounts the user's own disks
/// and shares; a root folder may be one of these or lie inside one.
fn user_mounts() -> Vec<PathBuf> {
    if cfg!(any(target_os = "macos", windows)) {
        Vec::new()
    } else {
        vec![PathBuf::from("/run/media"), PathBuf::from("/run/user")]
    }
}

/// The path without `.` components, repeated separators or a trailing separator. Refuses
/// relative paths and `..`, whose meaning depends on the links before them.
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

/// How two folders lie to each other, if they have anything to do with each other.
fn relation(path: &Path, other: &Path) -> Option<&'static str> {
    if path == other {
        Some("is")
    } else if path.starts_with(other) {
        Some("is inside")
    } else if other.starts_with(path) {
        Some("contains")
    } else {
        None
    }
}

/// Why `path` cannot be a root folder because of the operating system's own directories, if
/// it cannot. All paths are resolved ones.
fn system_refusal(path: &Path, system: &[PathBuf], user_mounts: &[PathBuf]) -> Option<String> {
    for folder in system {
        let Some(how) = relation(path, folder) else { continue };
        let excepted = how != "contains"
            && user_mounts.iter().any(|mount| same_or_inside(mount, folder) && same_or_inside(path, mount));
        if !excepted {
            return Some(format!("{} {how} the system folder {}", path.display(), folder.display()));
        }
    }
    None
}

/// Checks a root folder's name: composed, trimmed, of sensible length, without control
/// characters. Returns the name to store.
fn validate_name(raw: &str) -> Result<String> {
    let name = crate::text::composed(raw.trim());
    if name.is_empty() {
        return Err(Error::invalid("a root folder needs a name"));
    }
    crate::text::check("a root folder name", &name, MAX_NAME_CHARS)?;
    Ok(name)
}

/// Checks a root folder's path as text: it must be text, of a length that can be stored,
/// without control characters. Returns the text to store.
fn validate_path(path: &Path) -> Result<String> {
    let Some(text) = path.to_str() else {
        return Err(Error::invalid(format!(
            "{} is not text in UTF-8 and cannot be a root folder",
            path.display()
        )));
    };
    crate::text::check("a root folder path", text, MAX_PATH_CHARS)?;
    Ok(text.to_string())
}

/// One entry per filesystem, under the first path found on it.
///
/// Two paths are on one filesystem when the operating system gives them the same device, or
/// when they report the same size and the same free space: on filesystems that give every
/// subvolume a device of its own, that is all there is to tell that two subvolumes share
/// their space.
fn one_per_filesystem(candidates: Vec<(String, String, mediarr_fs::DiskSpace)>) -> Vec<DiskSpace> {
    let mut listed: Vec<mediarr_fs::DiskSpace> = Vec::new();
    let mut out = Vec::new();
    for (path, label, space) in candidates {
        let same = |known: &mediarr_fs::DiskSpace| {
            known.volume == space.volume || (known.total == space.total && known.free == space.free)
        };
        if listed.iter().any(same) {
            continue;
        }
        listed.push(space);
        out.push(DiskSpace { path, label, free_space: space.free, total_space: space.total });
    }
    out
}

/// What `work` gives, or nothing when it takes longer than `limit`; then it is given up.
async fn within<T>(limit: Duration, work: impl Future<Output = T>) -> Option<T> {
    tokio::time::timeout(limit, work).await.ok()
}

/// What a look at a root folder on disk found.
struct Probe {
    entries: Option<Vec<mediarr_fs::Entry>>,
    space: Option<mediarr_fs::DiskSpace>,
}

#[derive(Debug, Clone)]
pub struct RootFolders {
    db: Db,
    fs: Fs,
    events: EventBus,
    registry: MediaRegistry,
    library: Library,
    /// The folder the program itself runs from, when that is known.
    program_dir: Option<PathBuf>,
    probe_limit: Duration,
    /// Counts the path comparisons made while looking for unmapped folders.
    discovery_work: Arc<AtomicU64>,
}

impl RootFolders {
    pub fn new(db: Db, fs: Fs, events: EventBus, registry: MediaRegistry, library: Library) -> Self {
        let program_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        Self {
            db,
            fs,
            events,
            registry,
            library,
            program_dir,
            probe_limit: PROBE_TIME_LIMIT,
            discovery_work: Arc::default(),
        }
    }

    /// The same service, taking `dir` for the folder the program runs from.
    pub fn with_program_dir(mut self, dir: impl Into<PathBuf>) -> Self {
        self.program_dir = Some(dir.into());
        self
    }

    /// How many path comparisons looking for unmapped folders has made since this service was
    /// built: one for every folder looked at and one for every step from a version's folder
    /// up to its root folder. It grows with the number of folders plus the number of versions,
    /// never with their product.
    pub fn discovery_work(&self) -> u64 {
        self.discovery_work.load(Ordering::Relaxed)
    }

    /// Where a path leads once every link in it is followed. Everything that is decided about
    /// a root folder is decided about this, so that no second spelling of a folder gets past
    /// a check the first would not pass.
    async fn resolve(&self, path: &Path) -> std::result::Result<PathBuf, mediarr_fs::FsError> {
        self.fs.canonicalize(path).await
    }

    /// As [`RootFolders::resolve`], for a path that may not exist: then it is taken as it is.
    async fn resolve_or_keep(&self, path: &Path) -> PathBuf {
        self.resolve(path).await.unwrap_or_else(|_| path.to_path_buf())
    }

    async fn rows(&self, media_type: Option<&str>) -> Result<Vec<root_folder::Model>> {
        let mut find = root_folder::Entity::find();
        if let Some(media_type) = media_type {
            find =
                find.filter(root_folder::Column::MediaType.eq(self.registry.require(media_type)?.id.clone()));
        }
        let mut rows = find.all(self.db.conn()).await?;
        // Ordered here and not by the database, whose order depends on the engine.
        rows.sort_by_cached_key(|row| (row.media_type.clone(), crate::text::order_key(&row.path), row.id));
        Ok(rows)
    }

    /// Every root folder with its free space. `media_type` narrows the list.
    pub async fn list(&self, media_type: Option<&str>) -> Result<Vec<RootFolder>> {
        self.list_with(media_type, false).await
    }

    /// Every root folder with its free space and, when `unmapped` is set, the folders in it
    /// that no tracked version uses. The versions are read once for all root folders.
    pub async fn list_with(&self, media_type: Option<&str>, unmapped: bool) -> Result<Vec<RootFolder>> {
        let rows = self.rows(media_type).await?;
        self.describe(rows, unmapped).await
    }

    /// One root folder with the folders in it that no tracked version uses.
    pub async fn get(&self, id: i64) -> Result<RootFolder> {
        let row = self.find(id).await?;
        let mut described = self.describe(vec![row], true).await?;
        described.pop().ok_or_else(|| Error::not_found(format!("root folder {id}")))
    }

    /// Why the folder cannot be a root folder because of where it is, if it cannot: it is,
    /// contains or lies inside a system folder, the data directory, the folder the program
    /// runs from, or another root folder of any media type. `path` is a resolved path. This
    /// holds in safe mode like everywhere else.
    async fn check_place(&self, path: &Path) -> Result<()> {
        let shown = path.display();
        if path.parent().is_none() {
            return Err(Error::invalid("the root of a filesystem cannot be a root folder"));
        }
        let mut system = Vec::new();
        for folder in system_folders() {
            // One that does not exist is neither around nor inside anything.
            if let Ok(resolved) = self.resolve(&folder).await {
                system.push(resolved);
            }
        }
        let mut mounts = Vec::new();
        for mount in user_mounts() {
            mounts.push(self.resolve_or_keep(&mount).await);
        }
        if let Some(refusal) = system_refusal(path, &system, &mounts) {
            return Err(Error::invalid(refusal));
        }
        let app_data = self.resolve_or_keep(self.fs.app_data()).await;
        if relation(path, &app_data).is_some() {
            return Err(Error::invalid(format!(
                "{shown} overlaps the application data directory {}; a library must live elsewhere",
                app_data.display()
            )));
        }
        if let Some(program) = &self.program_dir {
            let program = self.resolve_or_keep(program).await;
            if let Some(how) = relation(path, &program) {
                return Err(Error::invalid(format!(
                    "{shown} {how} the folder Mediarr itself runs from ({}); a library must live elsewhere",
                    program.display()
                )));
            }
        }
        for other in root_folder::Entity::find().all(self.db.conn()).await? {
            let there = self.resolve_or_keep(Path::new(&other.path)).await;
            match relation(path, &there) {
                None => {}
                Some("is") => return Err(Error::conflict(format!("{shown} is already a root folder"))),
                Some(how) => {
                    return Err(Error::conflict(format!(
                        "{shown} {how} the root folder {}; root folders cannot lie inside each other",
                        other.path
                    )));
                }
            }
        }
        Ok(())
    }

    pub async fn add(&self, new: NewRootFolder) -> Result<RootFolder> {
        self.events.allow_change()?;
        let descriptor = self.registry.require(&new.media_type)?.clone();
        let given = normalize(&new.path)?;
        validate_path(&given)?;
        let name =
            new.name.as_deref().map(str::trim).filter(|n| !n.is_empty()).map(validate_name).transpose()?;
        let path = match self.resolve(&given).await {
            Ok(path) => path,
            Err(e) => return Err(Error::invalid(format!("{} cannot be used: {e}", given.display()))),
        };
        let shown = validate_path(&path)?;
        match self.fs.metadata(&path).await {
            Ok(meta) if meta.is_dir() => {}
            Ok(_) => return Err(Error::invalid(format!("{shown} is not a directory"))),
            Err(e) => return Err(Error::invalid(format!("{shown} cannot be used: {e}"))),
        }
        self.check_place(&path).await?;
        if let Err(e) = self.fs.read_dir(&path).await {
            return Err(Error::invalid(format!("{shown} cannot be read: {e}")));
        }
        self.check_writable(&path).await?;

        let name = match name {
            Some(name) => name,
            None => {
                let own = path
                    .file_name()
                    .map(|n| n.to_string_lossy().into_owned())
                    .unwrap_or_else(|| shown.clone());
                validate_name(&own)?
            }
        };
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
        let regained = self.adopt_versions(&row).await?;
        let folder = self
            .describe(vec![row], true)
            .await?
            .pop()
            .ok_or_else(|| Error::Internal("the new root folder could not be described".into()))?;
        self.events.publish("rootFolder", Action::Created, Some(folder.id), &folder);
        if regained > 0 {
            // Versions belong to a root folder again; every list of titles shows that.
            self.events.publish("title", Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(folder)
    }

    /// Gives the root folder the versions that live under it and have none: those whose root
    /// folder was removed from the configuration. Returns how many there were.
    async fn adopt_versions(&self, root: &root_folder::Model) -> Result<u64> {
        let conn = self.db.conn();
        let orphans = title_version::Entity::find()
            .filter(title_version::Column::RootFolderId.is_null())
            .all(conn)
            .await?;
        let under: Vec<&title_version::Model> =
            orphans.iter().filter(|v| Path::new(&v.path).starts_with(&root.path)).collect();
        let mut adopted = 0u64;
        for chunk in under.chunks(500) {
            let titles: HashSet<i64> = title::Entity::find()
                .filter(title::Column::Id.is_in(chunk.iter().map(|v| v.title_id)))
                .filter(title::Column::MediaType.eq(root.media_type.clone()))
                .all(conn)
                .await?
                .into_iter()
                .map(|t| t.id)
                .collect();
            let ids: Vec<i64> = chunk.iter().filter(|v| titles.contains(&v.title_id)).map(|v| v.id).collect();
            if ids.is_empty() {
                continue;
            }
            let changed = title_version::Entity::update_many()
                .col_expr(title_version::Column::RootFolderId, Expr::value(Some(root.id)))
                .filter(title_version::Column::Id.is_in(ids))
                .filter(title_version::Column::RootFolderId.is_null())
                .exec(conn)
                .await?;
            adopted = adopted.saturating_add(changed.rows_affected);
        }
        Ok(adopted)
    }

    /// A library folder the application cannot write to would fail at the first import, so
    /// this is checked up front by creating and removing a small file. In safe mode nothing
    /// outside the data directory is written, so this one check is left out there; every
    /// other check is made.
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

    /// Removes the root folder from the configuration. Nothing on disk is touched; versions
    /// that lived under it keep their paths and no longer belong to a root folder.
    pub async fn delete(&self, id: i64) -> Result<()> {
        self.events.allow_change()?;
        let row = self.find(id).await?;
        let orphaned = title_version::Entity::find()
            .filter(title_version::Column::RootFolderId.eq(id))
            .count(self.db.conn())
            .await?;
        row.delete(self.db.conn()).await?;
        self.events.deleted("rootFolder", id);
        if orphaned > 0 {
            // Every version that lived under it changed with it; lists of titles show that.
            self.events.publish("title", Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(())
    }

    /// Free space of every filesystem in use: the data directory and each root folder, one
    /// entry per filesystem.
    pub async fn disk_space(&self) -> Result<Vec<DiskSpace>> {
        let mut candidates = vec![(self.fs.app_data().to_path_buf(), "Application data".to_string())];
        let mut rows = root_folder::Entity::find().all(self.db.conn()).await?;
        rows.sort_by_cached_key(|row| (crate::text::order_key(&row.path), row.id));
        candidates.extend(rows.into_iter().map(|r| (PathBuf::from(&r.path), r.name)));
        let mut measured = Vec::new();
        for (path, label) in candidates {
            let space = self.within_limit(self.fs.disk_space(&path)).await;
            if let Some(Ok(space)) = space {
                measured.push((path.display().to_string(), label, space));
            }
        }
        Ok(one_per_filesystem(measured))
    }

    async fn find(&self, id: i64) -> Result<root_folder::Model> {
        root_folder::Entity::find_by_id(id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("root folder {id}")))
    }

    /// What `work` gives, or nothing when it takes longer than a look at a folder may.
    async fn within_limit<T>(&self, work: impl Future<Output = T>) -> Option<T> {
        within(self.probe_limit, work).await
    }

    /// Looks at one root folder on disk, within the time limit.
    async fn probe(&self, path: &Path) -> Probe {
        let looked = self
            .within_limit(async {
                let entries = self.fs.read_dir(path).await.ok()?;
                Some((entries, self.fs.disk_space(path).await.ok()))
            })
            .await
            .flatten();
        match looked {
            Some((entries, space)) => Probe { entries: Some(entries), space },
            None => Probe { entries: None, space: None },
        }
    }

    /// For every root folder, the names of the folders directly inside it that hold a tracked
    /// version. Each version's path is walked upwards once until it meets a root folder, so
    /// the work grows with the number of versions and not with versions times folders.
    async fn used_folders(&self, roots: &[root_folder::Model]) -> Result<HashMap<i64, HashSet<OsString>>> {
        let by_path: HashMap<&Path, i64> = roots.iter().map(|r| (Path::new(&r.path), r.id)).collect();
        let mut used: HashMap<i64, HashSet<OsString>> = HashMap::new();
        let mut work = 0u64;
        for version in self.library.version_paths().await? {
            let mut below: Option<&Path> = None;
            for folder in Path::new(&version).ancestors() {
                work += 1;
                if let Some(root) = by_path.get(folder) {
                    if let Some(name) = below.and_then(Path::file_name) {
                        used.entry(*root).or_default().insert(name.to_os_string());
                    }
                    break;
                }
                below = Some(folder);
            }
        }
        self.discovery_work.fetch_add(work, Ordering::Relaxed);
        Ok(used)
    }

    /// The folders directly inside a root folder that hold no tracked version: directories,
    /// and links that lead to directories, as a title kept on another disk is. Folders the
    /// operating system makes for itself and other root folders are left out.
    async fn unmapped(
        &self,
        entries: Vec<mediarr_fs::Entry>,
        used: Option<&HashSet<OsString>>,
        other_roots: &HashSet<PathBuf>,
    ) -> Vec<UnmappedFolder> {
        let mut out = Vec::new();
        let mut work = 0u64;
        for entry in entries {
            work += 1;
            let leads_elsewhere = entry.is_symlink;
            let is_dir = entry.is_dir
                || (leads_elsewhere && self.fs.metadata(&entry.path).await.is_ok_and(|meta| meta.is_dir()));
            if !is_dir {
                continue;
            }
            let name = entry.file_name.to_string_lossy().into_owned();
            if SPECIAL_FOLDERS.contains(&name.to_lowercase().as_str()) {
                continue;
            }
            if used.is_some_and(|used| used.contains(&entry.file_name)) {
                continue;
            }
            let is_root = other_roots.contains(&entry.path)
                || (leads_elsewhere
                    && self.resolve(&entry.path).await.is_ok_and(|real| other_roots.contains(&real)));
            if is_root {
                continue;
            }
            out.push(UnmappedFolder { name, path: entry.path.display().to_string() });
        }
        self.discovery_work.fetch_add(work, Ordering::Relaxed);
        out.sort_by_cached_key(|folder| (crate::text::order_key(&folder.name), folder.name.clone()));
        out
    }

    /// The root folders as the API shows them. They are looked at on disk side by side, each
    /// within the time limit: one that does not answer is reported as not accessible and does
    /// not keep the others waiting.
    async fn describe(&self, rows: Vec<root_folder::Model>, with_unmapped: bool) -> Result<Vec<RootFolder>> {
        let mut looks = Vec::with_capacity(rows.len());
        for row in &rows {
            let (service, path) = (self.clone(), PathBuf::from(&row.path));
            looks.push(tokio::spawn(async move { service.probe(&path).await }));
        }
        let (used, all_roots) = if with_unmapped {
            // Every root folder counts, also those that were not asked for.
            let all = root_folder::Entity::find().all(self.db.conn()).await?;
            let used = self.used_folders(&all).await?;
            (used, all.into_iter().map(|r| (r.id, PathBuf::from(r.path))).collect::<Vec<_>>())
        } else {
            (HashMap::new(), Vec::new())
        };
        let mut out = Vec::with_capacity(rows.len());
        for (row, look) in rows.into_iter().zip(looks) {
            let probe = look.await.unwrap_or(Probe { entries: None, space: None });
            let accessible = probe.entries.is_some();
            let mut unmapped_folders = Vec::new();
            if with_unmapped && let Some(entries) = probe.entries {
                let others: HashSet<PathBuf> =
                    all_roots.iter().filter(|(id, _)| *id != row.id).map(|(_, path)| path.clone()).collect();
                // A look that does not finish in time finds nothing; the folder is still listed.
                unmapped_folders = self
                    .within_limit(self.unmapped(entries, used.get(&row.id), &others))
                    .await
                    .unwrap_or_default();
            }
            out.push(RootFolder {
                id: row.id,
                media_type: row.media_type,
                path: row.path,
                name: row.name,
                created_at: row.created_at,
                accessible,
                free_space: probe.space.map(|s| s.free),
                total_space: probe.space.map(|s| s.total),
                unmapped_folders,
            });
        }
        Ok(out)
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
        assert_eq!(relation(Path::new("/a"), Path::new("/a")), Some("is"));
        assert_eq!(relation(Path::new("/a/b"), Path::new("/a")), Some("is inside"));
        assert_eq!(relation(Path::new("/a"), Path::new("/a/b")), Some("contains"));
        assert_eq!(relation(Path::new("/ab"), Path::new("/a")), None);
    }

    /// The rule about system folders, on lists of its own so that it reads the same on every
    /// machine: not one, not inside one, not around one, except where disks are mounted.
    #[test]
    fn a_folder_is_refused_when_it_is_in_or_around_a_system_folder() {
        let paths = |list: &[&str]| list.iter().map(PathBuf::from).collect::<Vec<_>>();
        let system = paths(&["/etc", "/run", "/usr/bin", "/var/log"]);
        let mounts = paths(&["/run/media", "/run/user"]);
        let refused = |path: &str| system_refusal(Path::new(path), &system, &mounts);
        let mut checked = 0;
        for (path, why) in [
            ("/etc", "is the system folder /etc"),
            ("/etc/media", "is inside the system folder /etc"),
            ("/usr", "contains the system folder /usr/bin"),
            ("/usr/bin/films", "is inside the system folder /usr/bin"),
            ("/var", "contains the system folder /var/log"),
            ("/run", "is the system folder /run"),
            ("/run/lock", "is inside the system folder /run"),
            ("/run/mediax", "is inside the system folder /run"),
        ] {
            assert_eq!(refused(path), Some(format!("{path} {why}")), "{path}");
            checked += 1;
        }
        for path in [
            "/usr/local/media",
            "/var/lib/media",
            "/home/me/films",
            "/mnt/films",
            "/etcetera",
            "/run/media",
            "/run/media/me/disk/films",
            "/run/user/1000/share",
        ] {
            assert_eq!(refused(path), None, "{path}");
            checked += 1;
        }
        assert_eq!(checked, 16);
        // The lists for this platform are real: every entry is absolute, and upstream's six
        // are among them where upstream has six.
        let here = system_folders();
        assert!(here.iter().all(|folder| folder.is_absolute()), "{here:?}");
        if cfg!(all(unix, not(target_os = "macos"))) {
            for upstream in ["/bin", "/boot", "/lib", "/sbin", "/proc", "/usr/bin"] {
                assert!(here.contains(&PathBuf::from(upstream)), "{upstream}");
            }
            assert!(here.len() > 6);
            assert!(here.contains(&PathBuf::from("/etc")));
        }
    }

    #[test]
    fn names_and_paths_are_checked_before_they_are_stored() {
        assert_eq!(validate_name("  Films  ").unwrap(), "Films");
        assert_eq!(validate_name("Cine\u{301}").unwrap(), "Cin\u{e9}", "composed like every name");
        assert_eq!(validate_name(&"n".repeat(MAX_NAME_CHARS)).unwrap().len(), MAX_NAME_CHARS);
        for bad in ["", "   ", "a\0b", "line\nbreak", &"n".repeat(MAX_NAME_CHARS + 1)] {
            assert!(matches!(validate_name(bad), Err(Error::Invalid(_))), "{bad:?}");
        }
        assert_eq!(validate_path(Path::new("/media/films")).unwrap(), "/media/films");
        let long = format!("/{}", "p".repeat(MAX_PATH_CHARS));
        for bad in ["/media/fi\0lms", "/media/fi\nlms", long.as_str()] {
            assert!(
                matches!(validate_path(Path::new(bad)), Err(Error::Invalid(_))),
                "{} characters",
                bad.len()
            );
        }
    }

    /// A folder that does not answer (a network share that went away) is given up at the
    /// limit; one that answers in time is used.
    #[tokio::test]
    async fn a_look_that_does_not_come_back_is_given_up_at_the_limit() {
        let limit = Duration::from_millis(50);
        assert_eq!(within(limit, std::future::pending::<u8>()).await, None);
        assert_eq!(within(limit, async { 7 }).await, Some(7));
    }

    /// Filesystems as the gate reports them. On a filesystem with subvolumes each subvolume
    /// has a device of its own, and all of them report the same size and free space.
    #[test]
    fn each_filesystem_is_listed_once_whatever_devices_its_parts_report() {
        let space = |volume, total, free| mediarr_fs::DiskSpace { free, total, volume };
        let listed = |candidates: &[(&str, mediarr_fs::DiskSpace)]| {
            one_per_filesystem(
                candidates.iter().map(|(path, s)| (path.to_string(), format!("at {path}"), *s)).collect(),
            )
            .into_iter()
            .map(|d| d.path)
            .collect::<Vec<_>>()
        };
        // One device: one entry, under the first path.
        assert_eq!(listed(&[("/data", space(1, 100, 40)), ("/films", space(1, 100, 40))]), ["/data"]);
        // Two filesystems: two entries.
        assert_eq!(
            listed(&[("/data", space(1, 100, 40)), ("/films", space(2, 900, 300))]),
            ["/data", "/films"]
        );
        // Two subvolumes of one filesystem, and a third filesystem between them.
        assert_eq!(
            listed(&[
                ("/data", space(31, 500, 120)),
                ("/films", space(2, 900, 300)),
                ("/shows", space(47, 500, 120)),
            ]),
            ["/data", "/films"]
        );
        // The same size alone is not the same filesystem: two disks of one make.
        assert_eq!(
            listed(&[("/disk1", space(1, 4000, 100)), ("/disk2", space(2, 4000, 250))]),
            ["/disk1", "/disk2"]
        );
        let first = one_per_filesystem(vec![("/data".into(), "Application data".into(), space(1, 100, 40))]);
        assert_eq!(
            first,
            [DiskSpace {
                path: "/data".into(),
                label: "Application data".into(),
                free_space: 40,
                total_space: 100
            }]
        );
    }
}
