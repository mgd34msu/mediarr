//! Watching the library for changes (upstream Lidarr's `RootFolderWatchingService` and its
//! `WatchLibraryForChanges` setting): while the media management settings say so, every root
//! folder is watched, and a title whose folder changed is scanned again once the folder has
//! been quiet for a while. Only folders and media files count; partial and backup copies do
//! not.
//!
//! The kernel tells of changes (inotify), so nothing is read from disk while the library is
//! quiet. Where there is no inotify (systems other than Linux) the setting has no effect.

use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use mediarr_core::media_settings::MediaManagementSettings;
use mediarr_core::{Core, Error};

use crate::pipeline::Pipeline;

/// How long a folder must be quiet before it is scanned (upstream's `DEBOUNCE_TIMEOUT_SECONDS`).
const QUIET: Duration = Duration::from_secs(30);

/// How often the settings and the root folders are looked at again.
const RECHECK: Duration = Duration::from_secs(60);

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
    let (sender, mut changes) = tokio::sync::mpsc::unbounded_channel::<PathBuf>();
    let mut watching: Option<(BTreeSet<PathBuf>, imp::Watcher)> = None;
    let mut pending: BTreeSet<PathBuf> = BTreeSet::new();
    let mut last_change = tokio::time::Instant::now();
    let mut next_check = tokio::time::Instant::now();
    loop {
        if tokio::time::Instant::now() >= next_check {
            next_check = tokio::time::Instant::now() + RECHECK;
            let want = if wanted(&core) { Some(roots(&core).await) } else { None };
            let same = match (&want, &watching) {
                (Some(want), Some((now, _))) => want == now,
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
        let wait = if pending.is_empty() {
            RECHECK
        } else {
            (last_change + QUIET).saturating_duration_since(tokio::time::Instant::now())
        };
        let wait = wait.min(next_check.saturating_duration_since(tokio::time::Instant::now()));
        match tokio::time::timeout(wait, changes.recv()).await {
            Ok(Some(path)) => {
                if !ignored(&path) {
                    pending.insert(path);
                    last_change = tokio::time::Instant::now();
                }
            }
            Ok(None) => return,
            Err(_) => {
                if !pending.is_empty() && last_change.elapsed() >= QUIET {
                    let paths = std::mem::take(&mut pending);
                    pending = scan_changed(&pipeline, paths).await;
                    last_change = tokio::time::Instant::now();
                }
            }
        }
    }
}

/// Partial and backup copies that programs write next to a file, which say nothing yet
/// (upstream's `ShouldIgnoreChange`).
fn ignored(path: &Path) -> bool {
    let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
    name.ends_with(".partial~") || name.ends_with(".backup~")
}

/// Scans again each title whose folder holds a changed folder or media file. Gives back the
/// paths of titles whose files are being worked on: they are looked at again later, and the
/// other titles do not wait for that.
async fn scan_changed(pipeline: &Pipeline, paths: BTreeSet<PathBuf>) -> BTreeSet<PathBuf> {
    let core = pipeline.core();
    // The folder of every version, longest first, so a folder inside another goes to its own.
    let mut folders: Vec<(PathBuf, i64, String)> = Vec::new();
    for descriptor in core.library().registry().descriptors() {
        let titles = match core.library().all_titles(&descriptor.id).await {
            Ok(titles) => titles,
            Err(error) => {
                tracing::warn!(%error, media_type = descriptor.id, "the titles could not be listed for a changed folder");
                continue;
            }
        };
        for title in titles {
            for version in title.versions.iter().filter(|v| !v.path.is_empty()) {
                folders.push((PathBuf::from(&version.path), title.id, title.media_type.clone()));
            }
        }
    }
    folders.sort_by_key(|(path, _, _)| std::cmp::Reverse(path.as_os_str().len()));
    let mut titles: BTreeMap<i64, PathBuf> = BTreeMap::new();
    for path in paths {
        let Some((_, title_id, media_type)) = folders.iter().find(|(folder, _, _)| path.starts_with(folder))
        else {
            continue;
        };
        if titles.contains_key(title_id) {
            continue;
        }
        let counts = match pipeline.handler(media_type) {
            Ok(handler) => {
                let is_folder = core.fs().metadata(&path).await.is_ok_and(|m| m.is_dir());
                let has_extension = path.extension().is_some();
                is_folder
                    || (!has_extension && !core.fs().exists(&path).await)
                    || crate::local::is_media(handler.kind(), &path)
            }
            Err(_) => false,
        };
        if counts {
            titles.insert(*title_id, path);
        }
    }
    let mut later = BTreeSet::new();
    for (title_id, path) in titles {
        if pipeline.work_on(title_id).is_some() {
            later.insert(path);
            continue;
        }
        tracing::debug!(title = title_id, "the folder of a title changed, so it is scanned again");
        match pipeline.rescan_title(title_id).await {
            Ok(_) => {}
            Err(Error::Conflict(_)) => {
                later.insert(path);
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
    }

    impl Watcher {
        pub fn start(roots: BTreeSet<PathBuf>, sender: UnboundedSender<PathBuf>) -> Result<Self, String> {
            let inotify = Inotify::init(InitFlags::IN_NONBLOCK | InitFlags::IN_CLOEXEC)
                .map_err(|e| format!("inotify could not be started: {e}"))?;
            let stop = Arc::new(AtomicBool::new(false));
            let flag = stop.clone();
            std::thread::Builder::new()
                .name("mediarr-watch".into())
                .spawn(move || watch(inotify, roots, sender, flag))
                .map_err(|e| format!("the watching thread could not be started: {e}"))?;
            Ok(Self { stop })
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
        sender: UnboundedSender<PathBuf>,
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
                            for root in &roots {
                                if sender.send(root.clone()).is_err() {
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
                        if sender.send(path).is_err() {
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

    use tokio::sync::mpsc::UnboundedSender;

    /// No watching where the system has no inotify; `supported` says so.
    #[derive(Debug)]
    pub struct Watcher;

    impl Watcher {
        pub fn start(_roots: BTreeSet<PathBuf>, _sender: UnboundedSender<PathBuf>) -> Result<Self, String> {
            Err("watching folders is not available on this system".into())
        }

        pub fn stop(self) {}
    }
}
