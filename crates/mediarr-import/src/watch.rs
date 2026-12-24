//! Watching the library for changes (upstream Lidarr's `RootFolderWatchingService` and its
//! `WatchLibraryForChanges` setting): while the media management settings say so, every root
//! folder is watched, and a title whose folder changed is scanned again once the folder has
//! been quiet for a while. Only folders and media files count; partial and backup copies do
//! not.
//!
//! The kernel tells of changes (inotify), so nothing is read from disk while the library is
//! quiet. Where there is no inotify (systems other than Linux) the setting has no effect.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use tokio::time::Instant;

use mediarr_core::entity::{title, title_version};
use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_core::{Core, Error};
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::pipeline::Pipeline;
use crate::rows::AT_A_TIME;

/// How long a folder must be quiet before it is scanned (upstream's `DEBOUNCE_TIMEOUT_SECONDS`).
const QUIET: Duration = Duration::from_secs(30);

/// How often the settings and the root folders are looked at again.
const RECHECK: Duration = Duration::from_secs(60);

/// How long changes wait for the rest to become quiet.
const LONGEST: Duration = Duration::from_secs(5 * 60);

/// Something the kernel told of.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Change {
    path: PathBuf,
    is_folder: bool,
}

/// Whether watching is possible on this system.
pub fn supported() -> bool {
    cfg!(any(target_os = "linux", target_os = "android"))
}

/// Starts watching, and keeps the watching in step with the settings and the root folders.
pub fn spawn(pipeline: Arc<Pipeline>) {
    if !supported() {
        return;
    }
    tokio::spawn(async move { run(pipeline).await });
}

fn wanted(core: &Core) -> bool {
    core.settings().get::<MediaManagementSettings>().watch_library_for_changes
}

async fn roots(core: &Core) -> BTreeSet<PathBuf> {
    match core.root_folders().list(None).await {
        Ok(list) => list.into_iter().filter(|r| r.accessible).map(|r| PathBuf::from(r.path)).collect(),
        Err(error) => {
            tracing::warn!(%error, "the root folders could not be listed for watching");
            BTreeSet::new()
        }
    }
}

async fn run(pipeline: Arc<Pipeline>) {
    let core = pipeline.core().clone();
    let (sender, mut changes) = tokio::sync::mpsc::unbounded_channel::<Change>();
    let mut watching: Option<(BTreeSet<PathBuf>, imp::Watcher)> = None;
    // Each changed path and when it last changed.
    let mut pending: BTreeMap<Change, Instant> = BTreeMap::new();
    let mut last_change = Instant::now();
    let mut waiting_since = Instant::now();
    let mut next_check = Instant::now();
    loop {
        if Instant::now() >= next_check {
            next_check = Instant::now() + RECHECK;
            let want = if wanted(&core) { Some(roots(&core).await) } else { None };
            let same = match (&want, &watching) {
                // One that gave up after an error is started again.
                (Some(want), Some((now, watcher))) => want == now && watcher.is_running(),
                (None, None) => true,
                _ => false,
            };
            if !same {
                if let Some((_, watcher)) = watching.take() {
                    watcher.stop();
                    tracing::info!("stopped watching the root folders");
                }
                if let Some(want) = want.filter(|w| !w.is_empty()) {
                    match imp::Watcher::start(want.clone(), sender.clone()) {
                        Ok(watcher) => {
                            tracing::info!(folders = want.len(), "watching the root folders for changes");
                            watching = Some((want, watcher));
                        }
                        Err(error) => tracing::warn!(%error, "the root folders cannot be watched"),
                    }
                }
            }
        }
        // Once everything is quiet, or once something has waited long enough: a file that is
        // written over and over must not keep the other folders from being scanned.
        let due = (last_change + QUIET).min(waiting_since + LONGEST);
        let until = if pending.is_empty() { next_check } else { due.min(next_check) };
        match tokio::time::timeout(until.saturating_duration_since(Instant::now()), changes.recv()).await {
            Ok(Some(change)) => {
                if !ignored(&change.path) {
                    if pending.is_empty() {
                        waiting_since = Instant::now();
                    }
                    last_change = Instant::now();
                    pending.insert(change, last_change);
                }
            }
            Ok(None) => return,
            Err(_) => {}
        }
        if !pending.is_empty() && Instant::now() >= (last_change + QUIET).min(waiting_since + LONGEST) {
            let now = Instant::now();
            let (quiet, busy): (BTreeMap<_, _>, BTreeMap<_, _>) =
                pending.into_iter().partition(|(_, at)| now.duration_since(*at) >= QUIET);
            pending = busy;
            let later = scan_changed(&pipeline, quiet.into_keys().collect()).await;
            last_change = Instant::now();
            waiting_since = last_change;
            pending.extend(later.into_iter().map(|change| (change, last_change)));
        }
    }
}

/// Partial and backup copies that programs write next to a file, which say nothing yet
/// (upstream's `ShouldIgnoreChange`).
fn ignored(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.ends_with(".partial~") || name.ends_with(".backup~")
}

/// The titles some changes are about, each with its media type and the change that stands for it
/// when it has to be looked at again. A change belongs to the title whose folder it is or lies
/// in, the nearest one first. A folder that is in no title's folder can hold such folders; a
/// root folder does, and it is what is reported when too much changed to tell.
async fn titles_of(
    core: &Core,
    changes: BTreeSet<Change>,
) -> mediarr_core::Result<BTreeMap<i64, (String, Vec<Change>)>> {
    let db = core.db();
    // Only the folders on the way to a change are asked for, not the whole library.
    let asked: BTreeSet<String> = changes
        .iter()
        .flat_map(|change| change.path.ancestors())
        .filter_map(Path::to_str)
        .flat_map(|path| [path.to_string(), format!("{path}{}", std::path::MAIN_SEPARATOR)])
        .collect();
    let asked: Vec<String> = asked.into_iter().collect();
    let mut folders: HashMap<PathBuf, i64> = HashMap::new();
    for chunk in asked.chunks(AT_A_TIME) {
        let found: Vec<(i64, String)> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::TitleId)
            .column(title_version::Column::Path)
            .filter(title_version::Column::Path.is_in(chunk.iter().cloned()))
            .into_tuple()
            .all(db.conn())
            .await?;
        folders.extend(found.into_iter().map(|(title, path)| (PathBuf::from(path), title)));
    }
    let mut out: Vec<(i64, Change)> = Vec::new();
    let mut around: Vec<PathBuf> = Vec::new();
    for change in changes {
        match change.path.ancestors().find_map(|folder| folders.get(folder)) {
            Some(title) => out.push((*title, change)),
            None if change.is_folder => around.push(change.path),
            None => {}
        }
    }
    if !around.is_empty() {
        let all: Vec<(i64, String)> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::TitleId)
            .column(title_version::Column::Path)
            .into_tuple()
            .all(db.conn())
            .await?;
        for (title, path) in all {
            let path = PathBuf::from(path);
            if around.iter().any(|folder| path.starts_with(folder)) {
                out.push((title, Change { path, is_folder: true }));
            }
        }
    }
    let ids: Vec<i64> = out.iter().map(|(title, _)| *title).collect::<BTreeSet<_>>().into_iter().collect();
    let mut media_types: HashMap<i64, String> = HashMap::new();
    for chunk in ids.chunks(AT_A_TIME) {
        let found: Vec<(i64, String)> = title::Entity::find()
            .select_only()
            .column(title::Column::Id)
            .column(title::Column::MediaType)
            .filter(title::Column::Id.is_in(chunk.iter().copied()))
            .into_tuple()
            .all(db.conn())
            .await?;
        media_types.extend(found);
    }
    let mut titles: BTreeMap<i64, (String, Vec<Change>)> = BTreeMap::new();
    for (title, change) in out {
        let Some(media_type) = media_types.get(&title) else { continue };
        titles.entry(title).or_insert_with(|| (media_type.clone(), Vec::new())).1.push(change);
    }
    Ok(titles)
}

/// Scans again each title whose folder holds a changed folder or media file. Gives back the
/// changes of titles whose files are being worked on: they are looked at again later, and the
/// other titles do not wait for that.
async fn scan_changed(pipeline: &Pipeline, changes: BTreeSet<Change>) -> BTreeSet<Change> {
    let core = pipeline.core();
    let mut later = BTreeSet::new();
    let titles = match titles_of(core, changes).await {
        Ok(titles) => titles,
        Err(error) => {
            tracing::warn!(%error, "the titles of changed folders could not be looked up");
            return later;
        }
    };
    for (title_id, (media_type, changes)) in titles {
        let Ok(handler) = pipeline.handler(&media_type) else { continue };
        let mut counting = None;
        for change in changes {
            let counts = change.is_folder
                || crate::local::is_media(handler.kind(), &change.path)
                // Something that is gone and had no ending was most likely a folder.
                || change.path.extension().is_none() && !core.fs().exists(&change.path).await;
            if counts {
                counting = Some(change);
                break;
            }
        }
        let Some(change) = counting else { continue };
        if pipeline.work_on(title_id).is_some() {
            later.insert(change);
            continue;
        }
        tracing::debug!(title = title_id, "the folder of a title changed, so it is scanned again");
        match pipeline.rescan_title(title_id).await {
            Ok(_) => {}
            Err(Error::Conflict(_)) => {
                later.insert(change);
            }
            Err(error) => {
                tracing::warn!(title = title_id, %error, "a title whose folder changed could not be scanned");
            }
        }
    }
    later
}

#[cfg(any(target_os = "linux", target_os = "android"))]
mod imp {
    use std::collections::{BTreeSet, HashMap};
    use std::path::PathBuf;
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::time::Duration;

    use super::Change;
    use nix::errno::Errno;
    use nix::sys::inotify::{AddWatchFlags, InitFlags, Inotify, WatchDescriptor};
    use tokio::sync::mpsc::UnboundedSender;

    /// What a folder is watched for: files and folders made, removed, moved in or out, and
    /// files written and closed.
    fn mask() -> AddWatchFlags {
        AddWatchFlags::IN_CREATE
            | AddWatchFlags::IN_DELETE
            | AddWatchFlags::IN_MOVED_FROM
            | AddWatchFlags::IN_MOVED_TO
            | AddWatchFlags::IN_CLOSE_WRITE
            | AddWatchFlags::IN_DELETE_SELF
    }

    /// A thread that reads what the kernel tells of the watched folders.
    #[derive(Debug)]
    pub struct Watcher {
        stop: Arc<AtomicBool>,
        thread: std::thread::JoinHandle<()>,
    }

    impl Watcher {
        pub fn start(roots: BTreeSet<PathBuf>, sender: UnboundedSender<Change>) -> Result<Self, String> {
            let inotify = Inotify::init(InitFlags::IN_NONBLOCK | InitFlags::IN_CLOEXEC)
                .map_err(|e| format!("inotify could not be started: {e}"))?;
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            let thread = std::thread::Builder::new()
                .name("mediarr-watch".into())
                .spawn(move || watch(inotify, roots, sender, flag))
                .map_err(|e| format!("the watching thread could not be started: {e}"))?;
            Ok(Self { stop, thread })
        }

        /// Whether it still reads what the kernel tells.
        pub fn is_running(&self) -> bool {
            !self.thread.is_finished()
        }

        pub fn stop(self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    impl Drop for Watcher {
        fn drop(&mut self) {
            self.stop.store(true, Ordering::Relaxed);
        }
    }

    struct Watches {
        inotify: Inotify,
        paths: HashMap<WatchDescriptor, PathBuf>,
        full: bool,
    }

    impl Watches {
        /// Watches a folder and every folder below it.
        fn add_tree(&mut self, root: PathBuf) {
            let mut pending = vec![root];
            while let Some(dir) = pending.pop() {
                match self.inotify.add_watch(dir.as_path(), mask()) {
                    Ok(wd) => {
                        self.paths.insert(wd, dir.clone());
                    }
                    Err(Errno::ENOSPC) => {
                        if !self.full {
                            self.full = true;
                            tracing::warn!(
                                "the system allows no more watched folders (fs.inotify.max_user_watches); folders beyond them are not watched"
                            );
                        }
                        return;
                    }
                    Err(error) => {
                        tracing::debug!(folder = %dir.display(), %error, "a folder could not be watched");
                        continue;
                    }
                }
                let Ok(entries) = std::fs::read_dir(&dir) else { continue };
                for entry in entries.flatten() {
                    let Ok(kind) = entry.file_type() else { continue };
                    if kind.is_dir()
                        && !kind.is_symlink()
                        && !entry.file_name().to_string_lossy().starts_with('.')
                    {
                        pending.push(entry.path());
                    }
                }
            }
        }
    }

    fn watch(
        inotify: Inotify,
        roots: BTreeSet<PathBuf>,
        sender: UnboundedSender<Change>,
        stop: Arc<AtomicBool>,
    ) {
        let mut watches = Watches { inotify, paths: HashMap::new(), full: false };
        for root in &roots {
            watches.add_tree(root.clone());
        }
        while !stop.load(Ordering::Relaxed) {
            match watches.inotify.read_events() {
                Ok(events) => {
                    for event in events {
                        if event.mask.contains(AddWatchFlags::IN_Q_OVERFLOW) {
                            // Too much happened to tell: every root folder counts as changed.
                            // New folders may be among what was not told, so they are watched.
                            for root in &roots {
                                watches.add_tree(root.clone());
                                if sender.send(Change { path: root.clone(), is_folder: true }).is_err() {
                                    return;
                                }
                            }
                            continue;
                        }
                        if event.mask.contains(AddWatchFlags::IN_IGNORED) {
                            watches.paths.remove(&event.wd);
                            continue;
                        }
                        let Some(folder) = watches.paths.get(&event.wd).cloned() else { continue };
                        let path = match &event.name {
                            Some(name) => folder.join(name),
                            None => folder,
                        };
                        if event.mask.contains(AddWatchFlags::IN_ISDIR)
                            && event.mask.intersects(AddWatchFlags::IN_CREATE | AddWatchFlags::IN_MOVED_TO)
                        {
                            watches.add_tree(path.clone());
                        }
                        let is_folder = event.mask.contains(AddWatchFlags::IN_ISDIR);
                        if sender.send(Change { path, is_folder }).is_err() {
                            return;
                        }
                    }
                }
                Err(Errno::EAGAIN) => std::thread::sleep(Duration::from_millis(500)),
                Err(Errno::EINTR) => {}
                Err(error) => {
                    tracing::warn!(%error, "watching the root folders failed");
                    return;
                }
            }
        }
    }
}

#[cfg(not(any(target_os = "linux", target_os = "android")))]
mod imp {
    use std::collections::BTreeSet;
    use std::path::PathBuf;

    use super::Change;
    use tokio::sync::mpsc::UnboundedSender;

    /// No watching where the system has no inotify; `supported` says so.
    #[derive(Debug)]
    pub struct Watcher;

    impl Watcher {
        pub fn start(_roots: BTreeSet<PathBuf>, _sender: UnboundedSender<Change>) -> Result<Self, String> {
            Err("watching folders is not available on this system".into())
        }

        pub fn is_running(&self) -> bool {
            true
        }

        pub fn stop(self) {}
    }
}
