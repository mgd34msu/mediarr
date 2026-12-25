//! Whose folder is it: which versions live in, above or at a folder, and which folder a
//! version or a new title may have.
//!
//! The folders of versions keep apart from each other. When one lies inside another, a scan
//! counts the files of both titles as the outer one's, and deleting the outer one deletes the
//! inner one's files. The database only refuses the same path twice; whether two folders are
//! in each other's way is asked here, before any file is moved or deleted.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use mediarr_db::sea_orm::{ColumnTrait, ConnectionTrait, EntityTrait, QueryFilter, QuerySelect};
use tokio::sync::{RwLock, RwLockReadGuard};

use super::library::{
    Library, below, check_folder_below, clean_folder_name, find_title, find_version, given_folder, join,
    place,
};
use crate::entity::{root_folder, title, title_version};
use crate::error::{Error, Result};
use crate::folders::{Links, Relation, relation};
use crate::text::{composed, order_key};

/// The most bytes a folder name can have on the usual file systems.
pub(super) const NAME_BYTES: usize = 255;

/// A version whose folder has to do with a folder that was asked about.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FolderOfVersion {
    pub title_id: i64,
    /// The name of the title, with its year when it has one.
    pub title: String,
    pub version_id: i64,
    pub version: String,
    /// The folder of the version.
    pub path: String,
    /// How the folder that was asked about lies to the folder of the version.
    pub relation: Relation,
}

/// Who a promised folder is for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum For {
    /// A version that is being moved there.
    Version(FolderOfVersion),
    /// A title or version that is being added.
    New,
}

/// Why a version cannot have a folder now.
#[derive(Debug)]
enum Taken {
    /// These versions are in the way; none by name when it is a title that is being added.
    By(Vec<FolderOfVersion>),
    /// The version itself is being moved already, to this folder.
    Moving(FolderOfVersion),
}

impl Taken {
    /// The refusal of `path` for a version of the title `title_id`.
    fn refusal(&self, path: &str, title_id: i64) -> Error {
        match self {
            Taken::By(others) => refusal(path, others, title_id),
            Taken::Moving(version) => Error::conflict(format!(
                "the version \"{}\" of {} is being moved to {} at the moment",
                version.version, version.title, version.path
            )),
        }
    }
}

#[derive(Debug)]
struct Promise {
    number: u64,
    path: String,
    whose: For,
}

/// Folders that are promised to someone who has not recorded them in the database yet.
#[derive(Debug, Clone, Default)]
pub(super) struct Promises {
    all: Arc<Mutex<Vec<Promise>>>,
    /// Read while the folder of a version is written to the database, written while a promise
    /// is made. So whoever makes a promise and then looks into the database finds every folder
    /// that was written without knowing of the promise.
    recording: Arc<RwLock<()>>,
    /// See [`Library::folder_changes`].
    changes: Arc<AtomicU64>,
}

/// Hold this around a change of whose folder is where. It counts the change when it begins and
/// again when it is over, so that whoever reads the folders in between sees that they changed.
#[derive(Debug)]
#[must_use = "the change is counted as over once this is dropped"]
pub(super) struct FolderChange(Arc<AtomicU64>);

impl FolderChange {
    fn begin(changes: &Arc<AtomicU64>) -> Self {
        changes.fetch_add(1, Ordering::SeqCst);
        Self(changes.clone())
    }
}

impl Drop for FolderChange {
    fn drop(&mut self) {
        self.0.fetch_add(1, Ordering::SeqCst);
    }
}

/// See [`Promises::recording`].
#[derive(Debug)]
pub(super) struct Recording<'a> {
    // Dropped in this order: the change is over before anyone can make a promise.
    _change: FolderChange,
    _nobody_promises: RwLockReadGuard<'a, ()>,
}

/// Compared without regard to case or to how an accent is written, on every disk: a promise is
/// short, and refusing a name that differs only in that does no harm.
fn related_as_written(a: &str, b: &str) -> bool {
    relation(Path::new(&order_key(a)), Path::new(&order_key(b))).is_some()
}

impl Promises {
    /// Hold this around a change that writes the folder of a version to the database, from
    /// before [`Promises::check`] until the change is complete.
    pub(super) async fn recording(&self) -> Recording<'_> {
        let nobody_promises = self.recording.read().await;
        Recording { _change: FolderChange::begin(&self.changes), _nobody_promises: nobody_promises }
    }

    /// Hold this around a change that takes versions out of the database.
    pub(super) fn removing(&self) -> FolderChange {
        FolderChange::begin(&self.changes)
    }

    /// Promises `path`, unless the version already has a promise or the path is in the way of
    /// another promise.
    async fn make(&self, path: &str, whose: For) -> std::result::Result<Promised, Taken> {
        static NEXT: AtomicU64 = AtomicU64::new(0);
        let _nobody_records = self.recording.write().await;
        let mut all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        // Whatever the folder: of two moves of one version, each would take a part of its files.
        if let For::Version(version) = &whose
            && let Some(moving) = all.iter().find_map(|p| match &p.whose {
                For::Version(other) if other.version_id == version.version_id => Some(other),
                _ => None,
            })
        {
            return Err(Taken::Moving(moving.clone()));
        }
        if let Some(other) = all.iter().find(|p| related_as_written(&p.path, path)) {
            return Err(Taken::By(match &other.whose {
                For::Version(version) => vec![version.clone()],
                For::New => Vec::new(),
            }));
        }
        let number = NEXT.fetch_add(1, Ordering::Relaxed);
        all.push(Promise { number, path: path.to_string(), whose });
        Ok(Promised { number, promises: self.clone() })
    }

    /// Whether `path` is in the way of any promise.
    pub(super) fn is_promised(&self, path: &str) -> bool {
        let all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        all.iter().any(|promise| related_as_written(&promise.path, path))
    }

    /// Refuses `path` for the version `version_id`, or for a new one, while another version is
    /// being moved there.
    pub(super) fn check(&self, path: &str, version_id: Option<i64>) -> Result<()> {
        let all = self.all.lock().unwrap_or_else(|e| e.into_inner());
        let other = all.iter().find_map(|p| match &p.whose {
            For::Version(v) if Some(v.version_id) != version_id && related_as_written(&p.path, path) => {
                Some(v)
            }
            _ => None,
        });
        match other {
            Some(other) => Err(Error::conflict(format!(
                "{} is being moved to {} at the moment",
                other.title, other.path
            ))),
            None => Ok(()),
        }
    }
}

#[derive(Debug)]
struct Promised {
    number: u64,
    promises: Promises,
}

impl Drop for Promised {
    fn drop(&mut self) {
        let mut all = self.promises.all.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|p| p.number != self.number);
    }
}

/// A folder that is kept for one version, or for one title that is being added, until this
/// value is dropped. Keep it until the folder is recorded in the library: until then nobody
/// else is given the folder, one inside it or one around it.
#[derive(Debug)]
#[must_use = "the folder is kept only for as long as this value lives"]
pub struct HeldFolder {
    path: String,
    name: String,
    root_folder_id: i64,
    _promised: Promised,
}

impl HeldFolder {
    /// The whole path.
    pub fn path(&self) -> &str {
        &self.path
    }

    /// The folder as a new version takes it: the last part of the path, or, when a folder of
    /// several levels was asked of [`Library::free_folder`], all of them.
    pub fn name(&self) -> String {
        self.name.clone()
    }

    /// The root folder it is in.
    pub fn root_folder_id(&self) -> i64 {
        self.root_folder_id
    }
}

/// The length of a folder name as the file system counts it: Windows counts the units of
/// UTF-16, the others bytes.
pub(super) fn name_length(name: &str) -> usize {
    if cfg!(windows) { name.encode_utf16().count() } else { name.len() }
}

/// `name` followed by `end`, with the name cut so that the whole fits as a folder name.
pub(super) fn fitting(name: &str, end: &str) -> String {
    let mut room = NAME_BYTES.saturating_sub(end.len());
    if name.len() <= room {
        return format!("{name}{end}");
    }
    while !name.is_char_boundary(room) {
        room -= 1;
    }
    format!("{}{end}", name[..room].trim_end_matches([' ', '.']))
}

fn with_addition(name: &str, addition: &str) -> String {
    fitting(name, &format!(" ({addition})"))
}

/// The names that tell the folder of one version of a title from those of its others: `name
/// (version)`, which one gets that steps aside ([`Library::hold_folder_apart`]), and `name
/// [version]`, which one gets that is added.
pub fn names_apart(name: &str, version: &str) -> [String; 2] {
    let bracketed = clean_folder_name(&format!("[{version}]"));
    [with_addition(name, &clean_folder_name(version)), fitting(name, &format!(" {bracketed}"))]
}

/// The names to try for a new folder, in order: the one that is wanted, the same with what
/// tells the title from its namesakes, then with a number.
pub(super) fn candidates(wanted: &str, distinction: Option<&str>) -> impl Iterator<Item = String> {
    let distinct = distinction
        .map(str::trim)
        .filter(|text| !text.is_empty())
        .map(|text| {
            clean_folder_name(&composed(text)).chars().take(80).collect::<String>().trim_end().to_string()
        })
        // `Heat (1995)` is not made `Heat (1995) (1995)`.
        .filter(|text| !wanted.to_lowercase().contains(&text.to_lowercase()))
        .map(|text| with_addition(wanted, &text));
    let base = distinct.clone().unwrap_or_else(|| wanted.to_string());
    std::iter::once(fitting(wanted, ""))
        .chain(distinct)
        .chain((2u32..).map(move |n| with_addition(&base, &n.to_string())))
}

/// Where the versions in one root folder are: their folders as they lie below it, and every
/// folder on the way to one, each as its [`order_key`].
pub(super) struct UsedFolders {
    folders: HashSet<String>,
    around: HashSet<String>,
}

impl UsedFolders {
    /// Whether the folder lies inside the folder of a version.
    pub(super) fn is_inside(&self, folder: &str) -> bool {
        let folder = order_key(folder);
        folder.match_indices('/').any(|(end, _)| self.folders.contains(&folder[..end]))
    }

    /// Whether the folder is that of a version, has one inside it, or lies inside one.
    pub(super) fn is_taken(&self, folder: &str) -> bool {
        let name = order_key(folder);
        self.folders.contains(&name) || self.around.contains(&name) || self.is_inside(folder)
    }
}

/// The folders below the root folder `root` that versions have, going by the paths in the
/// database.
pub(super) async fn names_used<C: ConnectionTrait>(conn: &C, root: &str) -> Result<UsedFolders> {
    let paths: Vec<String> = title_version::Entity::find()
        .select_only()
        .column(title_version::Column::Path)
        .into_tuple()
        .all(conn)
        .await?;
    let mut used = UsedFolders { folders: HashSet::new(), around: HashSet::new() };
    for folder in paths.iter().filter_map(|path| below(path, root)) {
        let folder = order_key(&folder);
        used.around.extend(folder.match_indices('/').map(|(end, _)| folder[..end].to_string()));
        used.folders.insert(folder);
    }
    Ok(used)
}

/// Why a folder cannot be used, going by who is in the way.
pub(super) fn refusal(path: &str, others: &[FolderOfVersion], title_id: i64) -> Error {
    let Some(other) = others.iter().find(|o| o.title_id != title_id).or_else(|| others.first()) else {
        return Error::conflict(format!("{path} is kept for a title that is being added"));
    };
    let who = if other.title_id == title_id {
        format!("the version \"{}\" of the same title", other.version)
    } else {
        other.title.clone()
    };
    Error::conflict(match other.relation {
        Relation::Is => format!("{path} is the folder of {who}"),
        Relation::IsInside => format!("{path} is inside {}, the folder of {who}", other.path),
        Relation::Contains => format!("{path} contains {}, the folder of {who}", other.path),
    })
}

impl Library {
    /// A number that is another one after every change of whose folder is where: a version was
    /// added, given another folder or removed. Whoever keeps the folders of all versions asks
    /// for it before reading them, and reads them again once it is another one. Links on disk
    /// are not counted.
    pub fn folder_changes(&self) -> u64 {
        self.promises.changes.load(Ordering::SeqCst)
    }

    /// The versions whose folders are `folder`, lie inside it or contain it, leaving out those
    /// for which `leave_out` (given the title and the version) is true. The folders are compared
    /// as they are on disk (see [`Folders::relation`](crate::folders::Folders::relation)). A
    /// version whose own folder is a link counts where the link is and where it leads: its files
    /// are there.
    pub(crate) async fn folders_related(
        &self,
        folder: &Path,
        leave_out: impl Fn(i64, i64) -> bool,
    ) -> Result<Vec<FolderOfVersion>> {
        let rows: Vec<(i64, i64, String)> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::TitleId)
            .column(title_version::Column::Id)
            .column(title_version::Column::Path)
            .into_tuple()
            .all(self.db.conn())
            .await?;
        // Links are followed in the folders that hold the versions' folders, of which there
        // are few, and these say which of the versions' folders are links themselves. So the
        // disk is not asked about every version's folder.
        let mut real_folders: HashMap<PathBuf, PathBuf> = HashMap::new();
        let mut links_in: HashMap<PathBuf, Arc<Links>> = HashMap::new();
        let entry = self.real_entry(folder, &mut real_folders).await;
        let real = self.folders.real(folder).await;
        let mut seen = self.folders.seen(&entry).await;
        if real != entry {
            seen.extend(self.folders.seen(&real).await);
        }
        let mut found: BTreeMap<i64, (i64, String, Relation)> = BTreeMap::new();
        let mut may_be_links = Vec::new();
        for (title_id, version_id, path) in rows {
            if path.is_empty() || leave_out(title_id, version_id) {
                continue;
            }
            let theirs = self.real_entry(Path::new(&path), &mut real_folders).await;
            if let Some(relation) = self.folders.relation_of_seen(&seen, &theirs).await {
                found.insert(version_id, (title_id, path, relation));
            } else if let (Some(above), Some(name)) = (theirs.parent(), theirs.file_name()) {
                let links = match links_in.get(above) {
                    Some(links) => links,
                    None => {
                        let links = self.folders.links_in(above).await;
                        links_in.entry(above.to_path_buf()).or_insert(links)
                    }
                };
                if links.may_have(&name.to_string_lossy()) {
                    may_be_links.push((title_id, version_id, path, theirs, links.clone()));
                }
            }
        }
        let asked = may_be_links.iter().map(|(_, _, _, theirs, _)| theirs.clone()).collect();
        let real = self.folders.real_of_each(asked).await;
        for (title_id, version_id, path, theirs, links) in may_be_links {
            let Some(leads_to) = real.get(&theirs).map(PathBuf::as_path).or_else(|| links.target(&theirs))
            else {
                continue;
            };
            if let Some(relation) = self.folders.relation_of_seen(&seen, leads_to).await {
                found.insert(version_id, (title_id, path, relation));
            }
        }
        if found.is_empty() {
            return Ok(Vec::new());
        }
        let mut titles: HashMap<i64, String> = HashMap::new();
        let mut versions: HashMap<i64, String> = HashMap::new();
        let ids: Vec<(i64, i64)> = found.iter().map(|(version, (title, ..))| (*version, *title)).collect();
        for chunk in ids.chunks(500) {
            for row in title::Entity::find()
                .filter(title::Column::Id.is_in(chunk.iter().map(|(_, title)| *title)))
                .all(self.db.conn())
                .await?
            {
                titles.insert(row.id, with_year(&row));
            }
            for row in title_version::Entity::find()
                .filter(title_version::Column::Id.is_in(chunk.iter().map(|(version, _)| *version)))
                .all(self.db.conn())
                .await?
            {
                versions.insert(row.id, row.name);
            }
        }
        Ok(found
            .into_iter()
            // One that is gone by now is in nobody's way.
            .filter_map(|(version_id, (title_id, path, relation))| {
                Some(FolderOfVersion {
                    title_id,
                    title: titles.get(&title_id)?.clone(),
                    version: versions.get(&version_id)?.clone(),
                    version_id,
                    path,
                    relation,
                })
            })
            .collect())
    }

    /// The path with links followed in everything but its last part.
    async fn real_entry(&self, path: &Path, known: &mut HashMap<PathBuf, PathBuf>) -> PathBuf {
        // A path of another machine (`C:\Films\Heat` on Linux) leads nowhere here.
        let (Some(folder), Some(name), true) = (path.parent(), path.file_name(), path.is_absolute()) else {
            return path.to_path_buf();
        };
        if let Some(real) = known.get(folder) {
            return real.join(name);
        }
        let real = self.folders.real(folder).await;
        known.insert(folder.to_path_buf(), real.clone());
        real.join(name)
    }

    /// The versions whose folders are `folder` or lie inside it: whose files go when the folder
    /// is deleted. Those of the title `leave_out` are not counted.
    ///
    /// Ask this before deleting the folder of a title, and refuse when it names anyone. Whoever
    /// deletes the folder of one version alone gives no title, and leaves that version out of
    /// the answer.
    pub async fn versions_inside(
        &self,
        folder: &Path,
        leave_out: Option<i64>,
    ) -> Result<Vec<FolderOfVersion>> {
        let mut found = self.folders_related(folder, |title_id, _| Some(title_id) == leave_out).await?;
        // How the folder lies to theirs: around theirs, or the same.
        found.retain(|other| other.relation != Relation::IsInside);
        Ok(found)
    }

    /// Whether the version may live in another folder, answered before any file is moved. When
    /// it may, the folder is kept for it until the answer is dropped: hold it while the files
    /// are moved and until [`Library::update_version`] has recorded [`HeldFolder::path`].
    ///
    /// `root_folder_id` and `folder` are what [`Library::update_version`] would be given, and
    /// the same rules apply. The folder must also not be the folder of another version, lie
    /// inside one or contain one, whether that version is there already or is being moved there
    /// at the moment. The refusal names the title that is in the way. While the folder is kept,
    /// the version is promised no other: a second move of it is refused, wherever it goes.
    ///
    /// Look up where the files are only after this has answered: another move of the version
    /// may have ended just before.
    ///
    /// Nothing is changed, in the library or on disk, and nothing is said about whether the disk
    /// is there (see [`RootFolders::refusal`](crate::root_folders::RootFolders::refusal)).
    pub async fn hold_folder(
        &self,
        version_id: i64,
        root_folder_id: Option<i64>,
        folder: Option<&str>,
    ) -> Result<HeldFolder> {
        let (title, version) = self.title_and_version(version_id).await?;
        let (root, path) = self.placed(&title, &version, root_folder_id, folder).await?;
        self.hold(&title, &version, root, &path).await?.map_err(|taken| taken.refusal(&path, title.id))
    }

    /// As [`Library::hold_folder`], for a version that may step aside for another version of its
    /// own title: when only those are in the way, the folder is called `<folder> (<name of the
    /// version>)`. So [`HeldFolder::path`] is where the files go, not what was asked for. It
    /// does not step aside for itself: a second move of the version is refused here as well.
    pub async fn hold_folder_apart(
        &self,
        version_id: i64,
        root_folder_id: Option<i64>,
        folder: Option<&str>,
    ) -> Result<HeldFolder> {
        let (title, version) = self.title_and_version(version_id).await?;
        let (root, path) = self.placed(&title, &version, root_folder_id, folder).await?;
        let taken = match self.hold(&title, &version, root, &path).await? {
            Ok(held) => return Ok(held),
            Err(taken) => taken,
        };
        let own_title = match &taken {
            Taken::By(others) => !others.is_empty() && others.iter().all(|other| other.title_id == title.id),
            Taken::Moving(_) => false,
        };
        let asked = Path::new(&path);
        let (true, Some(parent), Some(name)) =
            (own_title, asked.parent().and_then(Path::to_str), asked.file_name())
        else {
            return Err(taken.refusal(&path, title.id));
        };
        let [name, _] = names_apart(&name.to_string_lossy(), &version.name);
        let apart = join(parent, &name);
        self.hold(&title, &version, root, &apart).await?.map_err(|taken| taken.refusal(&apart, title.id))
    }

    async fn title_and_version(&self, version_id: i64) -> Result<(title::Model, title_version::Model)> {
        let version = find_version(self.db.conn(), version_id).await?;
        let title = find_title(self.db.conn(), version.title_id).await?;
        Ok((title, version))
    }

    /// The root folder and the path that [`Library::update_version`] would give the version.
    async fn placed(
        &self,
        title: &title::Model,
        version: &title_version::Model,
        root_folder_id: Option<i64>,
        folder: Option<&str>,
    ) -> Result<(i64, String)> {
        let folder = given_folder(folder)?;
        let (root, path) = place(self.db.conn(), title, version, root_folder_id, folder.as_deref()).await?;
        // The whole path is what is recorded in the end. A name from another program can hold
        // what is refused then, and by that time the files are moved.
        given_folder(Some(&path))?;
        Ok((root, path))
    }

    /// Keeps `path` for the version, or says why it cannot have it.
    async fn hold(
        &self,
        title: &title::Model,
        version: &title_version::Model,
        root_folder_id: i64,
        path: &str,
    ) -> Result<std::result::Result<HeldFolder, Taken>> {
        let whose = For::Version(FolderOfVersion {
            title_id: title.id,
            title: with_year(title),
            version_id: version.id,
            version: version.name.clone(),
            path: path.to_string(),
            relation: Relation::Is,
        });
        // Promised first and looked up then: of two who want the same folder at once, at least
        // one sees the other, either here or in the database.
        let promised = match self.promises.make(path, whose).await {
            Ok(promised) => promised,
            Err(taken) => return Ok(Err(taken)),
        };
        let others = self.folders_related(Path::new(path), |_, id| id == version.id).await?;
        if !others.is_empty() {
            return Ok(Err(Taken::By(others)));
        }
        let name = Path::new(path).file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        Ok(Ok(HeldFolder { path: path.to_string(), name, root_folder_id, _promised: promised }))
    }

    /// A folder in a root folder for a title or version that is being added, under a name that
    /// no other has: `wanted` when it is free, else `wanted (distinction)`, else the same with a
    /// number from 2 on. `distinction` is what tells the title from others of its name, such as
    /// the year or, for an artist, the disambiguation text; it is left away when `wanted` has it
    /// already.
    ///
    /// For names the program makes itself. A folder that a person names stays as it is, and is
    /// refused when it is taken. Upper and lower case do not count as a difference, nor does the
    /// way an accent is written, so that the folders stay apart on every disk. Whether there is
    /// a folder of that name on disk is not looked at: one that belongs to no title is the
    /// title's own, from before it was added.
    ///
    /// The same library gives the same name. The folder is kept until the answer is dropped, so
    /// that two titles added at once do not get the same one: hold it until the title is added.
    pub async fn free_folder(
        &self,
        root_folder_id: i64,
        wanted: &str,
        distinction: Option<&str>,
    ) -> Result<HeldFolder> {
        // As a name that is given for a new version is stored. One made from a long title is cut
        // to what file systems take, where one that a person gives is refused.
        let wanted = composed(wanted.trim());
        let wanted = &wanted.split('/').map(|part| fitting(part, "")).collect::<Vec<_>>().join("/");
        check_folder_below(wanted)?;
        let root = root_folder::Entity::find_by_id(root_folder_id)
            .one(self.db.conn())
            .await?
            .ok_or_else(|| Error::invalid(format!("root folder {root_folder_id} does not exist")))?;
        // Of a folder of several levels, the last one is the title's own and gets the addition.
        let (above, own) = match wanted.rsplit_once('/') {
            Some((above, own)) => (Some(above), own),
            None => (None, wanted.as_str()),
        };
        // Limited, so that a folder above that stays kept by another cannot be tried for ever.
        for own in candidates(own, distinction).take(10_000) {
            let name = match above {
                Some(above) => format!("{above}/{own}"),
                None => own,
            };
            let path = join(&root.path, &name);
            // As in `hold`: promised first, looked up then.
            let Ok(promised) = self.promises.make(&path, For::New).await else { continue };
            let used = names_used(self.db.conn(), &root.path).await?;
            if used.is_inside(&name) {
                return Err(Error::conflict(format!("{path} is inside the folder of another title")));
            }
            if !used.is_taken(&name) {
                return Ok(HeldFolder { path, name, root_folder_id: root.id, _promised: promised });
            }
        }
        Err(Error::Internal(format!("there is no free folder name for {wanted}")))
    }
}

fn with_year(title: &title::Model) -> String {
    match title.year {
        Some(year) => format!("{} ({year})", title.name),
        None => title.name.clone(),
    }
}
