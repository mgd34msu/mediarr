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
use mediarr_db::sea_orm::{QuerySelect, sea_query::Query};
use mediarr_fs::{FolderState, Fs, Identity};

use crate::entity::{media_file, root_folder, title, title_version};
use crate::error::{Error, Result, unique_as_conflict};
use crate::events::{Action, EventBus};
use crate::folders::{ANSWER_TIME_LIMIT, Folders, Relation, relation};
use crate::media::MediaRegistry;
use crate::media::library::Library;
use crate::media_settings::MediaManagementSettings;
use crate::settings::SettingsStore;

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

/// What one look at a root folder found.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RootFolderState {
    /// The root folder that was looked at, when it is one of the configured ones.
    pub id: Option<i64>,
    /// The folder that was looked at.
    pub path: PathBuf,
    /// What is in it, or why that cannot be said.
    pub state: std::result::Result<FolderState, String>,
}

/// Longest root folder path stored, in characters.
pub const MAX_PATH_CHARS: usize = 1000;
/// Longest root folder name, in characters.
pub const MAX_NAME_CHARS: usize = 190;
/// How long looking at one root folder on disk may take before it is reported as not
/// accessible. A folder on a network share that has gone away can otherwise be waited for
/// without end.
pub const PROBE_TIME_LIMIT: Duration = ANSWER_TIME_LIMIT;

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

/// Why nothing of the library can be at `path` because of the operating system's own
/// directories, if it cannot. All paths are resolved ones.
fn system_refusal(path: &Path, system: &[PathBuf], user_mounts: &[PathBuf]) -> Option<String> {
    for folder in system {
        let Some(how) = relation(path, folder) else { continue };
        let excepted = how != Relation::Contains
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
#[derive(Default)]
struct Probe {
    accessible: bool,
    /// What is in it, when that was asked for.
    entries: Vec<mediarr_fs::Entry>,
    space: Option<mediarr_fs::DiskSpace>,
}

#[derive(Debug, Clone)]
pub struct RootFolders {
    db: Db,
    fs: Fs,
    folders: Folders,
    settings: SettingsStore,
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
    pub fn new(
        db: Db,
        fs: Fs,
        folders: Folders,
        settings: SettingsStore,
        events: EventBus,
        registry: MediaRegistry,
        library: Library,
    ) -> Self {
        let program_dir = std::env::current_exe().ok().and_then(|exe| exe.parent().map(Path::to_path_buf));
        Self {
            db,
            fs,
            folders,
            settings,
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

    /// One root folder with the folders in it that no tracked version uses. Finding those
    /// reads the whole folder and the path of every version: whoever needs only the root
    /// folder itself asks [`RootFolders::get_without_unmapped`].
    pub async fn get(&self, id: i64) -> Result<RootFolder> {
        self.one(id, true).await
    }

    /// One root folder as [`RootFolders::list`] shows it, which costs the same however large
    /// the library is.
    pub async fn get_without_unmapped(&self, id: i64) -> Result<RootFolder> {
        self.one(id, false).await
    }

    async fn one(&self, id: i64, unmapped: bool) -> Result<RootFolder> {
        let row = self.find(id).await?;
        let mut described = self.describe(vec![row], unmapped).await?;
        described.pop().ok_or_else(|| Error::not_found(format!("root folder {id}")))
    }

    /// Refuses a folder that is, contains or lies inside a system folder, the data directory or
    /// the folder the program runs from. `path` is a resolved path; `what` is what the folder is
    /// meant to be, and `rule` what is said of it when it overlaps the program's own folders.
    async fn check_apart_from_system(&self, path: &Path, what: &str, rule: &str) -> Result<()> {
        let shown = path.display();
        if path.parent().is_none() {
            return Err(Error::invalid(format!("the root of a filesystem cannot be {what}")));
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
        let app_data = self.fs.app_data();
        if self.folders.relation(path, app_data).await.is_some() {
            return Err(Error::invalid(format!(
                "{shown} overlaps the application data directory {}; {rule}",
                app_data.display()
            )));
        }
        if let Some(program) = &self.program_dir {
            let program = self.resolve_or_keep(program).await;
            if let Some(how) = relation(path, &program) {
                return Err(Error::invalid(format!(
                    "{shown} {how} the folder Mediarr itself runs from ({}); {rule}",
                    program.display()
                )));
            }
        }
        Ok(())
    }

    /// Why the folder cannot be a root folder because of where it is, if it cannot: it is,
    /// contains or lies inside a system folder, the data directory, the folder the program
    /// runs from, or another root folder of any media type, or it is the recycle bin or lies
    /// inside it. `path` is a resolved path, and `besides` are folders that count as root folders
    /// too. This holds in safe mode like everywhere else.
    async fn check_place(&self, path: &Path, besides: &[String]) -> Result<()> {
        let shown = path.display();
        self.check_apart_from_system(path, "a root folder", "a library must live elsewhere").await?;
        let stored = root_folder::Entity::find().all(self.db.conn()).await?;
        for other in stored.iter().map(|root| &root.path).chain(besides) {
            match self.folders.relation(path, Path::new(other)).await {
                None => {}
                Some(Relation::Is) if path == Path::new(other) => {
                    return Err(Error::conflict(format!("{shown} is already a root folder")));
                }
                Some(Relation::Is) => {
                    return Err(Error::conflict(format!(
                        "{shown} is the same folder as {other}, which is already a root folder"
                    )));
                }
                Some(how) => {
                    return Err(Error::conflict(format!(
                        "{shown} {how} the root folder {other}; root folders cannot lie inside each other"
                    )));
                }
            }
        }
        // A bin inside the root folder is fine: it holds nothing but what was deleted.
        if let Some(bin) = self.recycle_bin()
            && let Some(how @ (Relation::Is | Relation::IsInside)) = self.folders.relation(path, &bin).await
        {
            return Err(Error::conflict(format!(
                "{shown} {how} the recycle bin {}, which is emptied from time to time; choose another \
                 folder, or another recycle bin first",
                bin.display()
            )));
        }
        Ok(())
    }

    /// The recycle bin as it is set, if one is.
    pub(crate) fn recycle_bin(&self) -> Option<PathBuf> {
        let configured = self.settings.get::<MediaManagementSettings>().recycle_bin;
        let configured = configured.trim();
        (!configured.is_empty()).then(|| PathBuf::from(configured))
    }

    /// Why `bin` cannot be used as the recycle bin, if it cannot: it is a root folder or the
    /// data directory, or contains one, so that emptying it would delete what is in there. Both
    /// sides are compared as they are on disk.
    pub async fn recycle_bin_refusal(&self, bin: &Path) -> Result<Option<String>> {
        let around = |how| matches!(how, Relation::Is | Relation::Contains);
        let rows = root_folder::Entity::find().all(self.db.conn()).await?;
        for root in rows {
            if let Some(how) = self.folders.relation(bin, Path::new(&root.path)).await.filter(|h| around(*h))
            {
                return Ok(Some(format!(
                    "the recycle bin {} {how} the root folder {}; choose another folder for it",
                    bin.display(),
                    root.path
                )));
            }
        }
        let app_data = self.fs.app_data();
        if let Some(how) = self.folders.relation(bin, app_data).await.filter(|h| around(*h)) {
            return Ok(Some(format!(
                "the recycle bin {} {how} the application data directory {}; choose another folder for it",
                bin.display(),
                app_data.display()
            )));
        }
        Ok(None)
    }

    /// Why nothing can be put into the recycle bin `bin` at the moment, if so: it lies in a root
    /// folder whose disk seems to be away. Making the bin there would put what is deleted on
    /// the disk below, out of sight once the other is back, and the root folder would no longer
    /// look empty.
    pub(crate) async fn recycle_bin_away(&self, bin: &Path) -> Result<Option<String>> {
        for root in root_folder::Entity::find().all(self.db.conn()).await? {
            if self.folders.relation(bin, Path::new(&root.path)).await == Some(Relation::IsInside)
                && let Some(why) = self.refusal(Some(root.id), &root.path).await?
            {
                return Ok(Some(why));
            }
        }
        Ok(None)
    }

    /// The folder of the library that would lose files if what is at `path` were deleted, if there
    /// is one: a root folder or the data directory that is there or inside, or the folder of a
    /// title that has anything to do with it. For a path that another program calls its own. The
    /// folders are compared as they are on disk.
    pub async fn loses_with(&self, path: &Path) -> Result<Option<String>> {
        let roots = root_folder::Entity::find().all(self.db.conn()).await?;
        let own = self.fs.app_data().display().to_string();
        for kept in roots.into_iter().map(|root| root.path).chain([own]) {
            let how = self.folders.relation(path, Path::new(&kept)).await;
            if matches!(how, Some(Relation::Is | Relation::Contains)) {
                return Ok(Some(kept));
            }
        }
        Ok(self.library.folders_related(path, |_, _| false).await?.into_iter().next().map(|other| other.path))
    }

    /// What a folder that is about to be cleared must not contain, by any path: the root folders
    /// and the data directory, each with what tells it from other folders on disk. One that is
    /// not there or does not answer is left out.
    pub(crate) async fn kept_places(&self) -> Result<Vec<(Identity, String)>> {
        let mut kept = Vec::new();
        if let Some(own) = self.folders.identity(self.fs.app_data()).await {
            kept.push((own, format!("the application data directory {}", self.fs.app_data().display())));
        }
        for root in root_folder::Entity::find().all(self.db.conn()).await? {
            if let Some(own) = self.folders.identity(Path::new(&root.path)).await {
                kept.push((own, format!("the root folder {}", root.path)));
            }
        }
        Ok(kept)
    }

    /// Checks a folder that is to become the recycle bin; ask this before the setting is
    /// stored, and only when it is changed. An empty path, which means no recycle bin, is not
    /// for this call.
    ///
    /// Refused are: a path that is not absolute, a root folder and a folder that contains one,
    /// a folder that has to do with a title's folder (is it, lies inside it or contains it), and
    /// whatever overlaps the data directory, the program's own folder or a system folder. A
    /// folder of its own inside a root folder, such as `/media/movies/.recycle`, is fine. The
    /// folder need not exist: it is made when the first file is deleted.
    pub async fn check_recycle_bin(&self, path: &str) -> Result<()> {
        let bin = normalize(path)?;
        if let Some(refusal) = self.recycle_bin_refusal(&bin).await? {
            return Err(Error::invalid(refusal));
        }
        let real = self.folders.real(&bin).await;
        self.check_apart_from_system(&real, "the recycle bin", "the recycle bin must be elsewhere").await?;
        if let Some(other) = self.library.folders_related(&bin, |_, _| false).await?.first() {
            return Err(Error::invalid(format!(
                "{} {} {}, the folder of {}; choose another folder for the recycle bin",
                bin.display(),
                other.relation,
                other.path,
                other.title
            )));
        }
        Ok(())
    }

    /// The state of the root folder a version belongs to, from its row and one look at the
    /// folder: missing, empty, filled, or why that cannot be said. Nothing is listed, so it can
    /// be asked for every title. The look has a time limit, and a folder that did not answer is
    /// not waited for again as long as it still does not answer.
    ///
    /// `root_folder_id` and `path` are those of the version, or of the place its files are to
    /// go. Without an id, or when the root folder of that id is gone, it is the root folder, of
    /// any media type, that contains the path. When there is none either, the folder that holds
    /// the version's folder is looked at, and the answer has no id.
    pub async fn state_of(&self, root_folder_id: Option<i64>, path: &str) -> Result<RootFolderState> {
        let by_id = match root_folder_id {
            Some(id) => root_folder::Entity::find_by_id(id).one(self.db.conn()).await?,
            None => None,
        };
        let row = match by_id {
            Some(row) => Some(row),
            None => root_folder::Entity::find()
                .all(self.db.conn())
                .await?
                .into_iter()
                .filter(|root| Path::new(path).starts_with(&root.path))
                .max_by_key(|root| root.path.len()),
        };
        let id = row.as_ref().map(|row| row.id);
        let folder = match row {
            Some(row) => PathBuf::from(row.path),
            None => Path::new(path).parent().unwrap_or(Path::new(path)).to_path_buf(),
        };
        // A path of another machine (`C:\Films` on Linux) would be looked for in the folder the
        // program was started in.
        let state =
            if folder.is_absolute() { self.folders.state(&folder).await } else { Ok(FolderState::Missing) };
        Ok(RootFolderState { id, path: folder, state })
    }

    /// Why nothing may be imported, scanned or moved in a version's root folder at the moment,
    /// if so: the folder is missing or cannot be read, or it is empty although files are
    /// recorded in it. All of these are what a disk looks like that is not mounted, and work
    /// that went on would write to the disk below it or take every file for deleted. The text is
    /// for people. The arguments are those of [`RootFolders::state_of`].
    ///
    /// A new root folder that is empty is fine: no files are recorded in it.
    pub async fn refusal(&self, root_folder_id: Option<i64>, path: &str) -> Result<Option<String>> {
        let look = self.state_of(root_folder_id, path).await?;
        let shown = look.path.display();
        Ok(match look.state {
            Ok(FolderState::Filled) => None,
            Ok(FolderState::Missing) => {
                Some(format!("the root folder {shown} was not found; is its disk mounted?"))
            }
            Ok(FolderState::Empty) if self.has_files(&look).await? => Some(format!(
                "the root folder {shown} is empty although files are recorded in it; the disk seems not \
                 to be mounted; put any file into the folder to overrule this"
            )),
            Ok(FolderState::Empty) => None,
            Err(reason) => Some(format!("the root folder {shown} cannot be read: {reason}")),
        })
    }

    /// Whether any file is recorded below the root folder.
    async fn has_files(&self, root: &RootFolderState) -> Result<bool> {
        if let Some(id) = root.id {
            let versions = Query::select()
                .column(title_version::Column::Id)
                .from(title_version::Entity)
                .and_where(title_version::Column::RootFolderId.eq(id))
                .to_owned();
            let one = media_file::Entity::find()
                .select_only()
                .column(media_file::Column::Id)
                .filter(media_file::Column::VersionId.in_subquery(versions))
                .into_tuple::<i64>()
                .one(self.db.conn())
                .await?;
            if one.is_some() {
                return Ok(true);
            }
        }
        // Versions that lost their root folder are found by their paths.
        let with_files = Query::select()
            .distinct()
            .column(media_file::Column::VersionId)
            .from(media_file::Entity)
            .to_owned();
        let paths: Vec<String> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::Path)
            .filter(title_version::Column::RootFolderId.is_null())
            .filter(title_version::Column::Id.in_subquery(with_files))
            .into_tuple()
            .all(self.db.conn())
            .await?;
        Ok(paths.iter().any(|path| Path::new(path).starts_with(&root.path)))
    }

    /// Says why [`add`](Self::add) would refuse a folder, and stores nothing. `besides` are
    /// folders that would be root folders by then. Whether it can be written to is left out: it
    /// is not asked in safe mode, which an import runs in.
    pub async fn check_new(&self, new: &NewRootFolder, besides: &[String]) -> Result<()> {
        self.checked(new, besides).await.map(drop)
    }

    /// The folder and the name a new root folder is stored with, once its media type, its place
    /// and that it can be read were checked.
    async fn checked(&self, new: &NewRootFolder, besides: &[String]) -> Result<(PathBuf, String)> {
        self.registry.require(&new.media_type)?;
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
        self.check_place(&path, besides).await?;
        if let Err(e) = self.fs.read_dir(&path).await {
            return Err(Error::invalid(format!("{shown} cannot be read: {e}")));
        }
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
        Ok((path, name))
    }

    pub async fn add(&self, new: NewRootFolder) -> Result<RootFolder> {
        self.events.allow_change()?;
        let (path, name) = self.checked(&new, &[]).await?;
        self.check_writable(&path).await?;
        let shown = validate_path(&path)?;
        let row = root_folder::ActiveModel {
            media_type: Set(self.registry.require(&new.media_type)?.id.clone()),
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

    /// Gives the root folder another name; its path stays.
    pub async fn rename(&self, id: i64, name: &str) -> Result<RootFolder> {
        self.events.allow_change()?;
        let name = validate_name(name.trim())?;
        let row = self.find(id).await?;
        let mut active: root_folder::ActiveModel = row.into();
        active.name = Set(name);
        let row = active.update(self.db.conn()).await?;
        let folder = self
            .describe(vec![row], true)
            .await?
            .pop()
            .ok_or_else(|| Error::Internal("the root folder could not be described".into()))?;
        self.events.publish("rootFolder", Action::Updated, Some(id), &folder);
        Ok(folder)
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
            if !self.answers(&path).await {
                continue;
            }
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

    /// Whether the folder is there and answers. A share whose server is away keeps a thread of
    /// the process for every look at it, so it is looked at through what remembers one that
    /// does not answer, before anything else is asked of it.
    async fn answers(&self, path: &Path) -> bool {
        matches!(self.folders.state(path).await, Ok(FolderState::Empty | FolderState::Filled))
    }

    /// Looks at one root folder on disk, within the time limit. What is in it is listed only
    /// when `list` is set: whether it can be read is told by reading one entry.
    async fn probe(&self, path: &Path, list: bool) -> Probe {
        if !self.answers(path).await {
            return Probe::default();
        }
        let looked = self.within_limit(async {
            let entries = if list { self.fs.read_dir(path).await.ok()? } else { Vec::new() };
            Some(Probe { accessible: true, entries, space: self.fs.disk_space(path).await.ok() })
        });
        looked.await.flatten().unwrap_or_default()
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
            looks.push(tokio::spawn(async move { service.probe(&path, with_unmapped).await }));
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
            let probe = look.await.unwrap_or_default();
            let accessible = probe.accessible;
            let entries = probe.entries;
            let mut unmapped_folders = Vec::new();
            if with_unmapped && accessible {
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
