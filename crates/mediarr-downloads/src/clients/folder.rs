//! What the clients that hand releases over through folders share (the blackholes and
//! Pneumatic), and the deletion of a finished download's files that usenet clients do
//! themselves (upstream `DownloadClientBase.DeleteItemData`, `TestFolder`, `ScanWatchFolder`).
//!
//! Every change goes through the filesystem gate, after the connection said that changes
//! are allowed: in safe mode nothing is written or deleted.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime};

use mediarr_fs::Fs;
use sha1::{Digest, Sha1};

use super::Context;
use crate::error::Result;
use crate::model::{ClientItem, ItemStatus, TestFailure};
use crate::paths;

/// How long a watched download must stay unchanged before it counts as finished.
pub const SCAN_GRACE: Duration = Duration::from_secs(30);

/// After this long unchanged, a download is no longer looked at file by file.
const SETTLED: Duration = Duration::from_secs(3600);

/// Extensions of the files a watch folder may hold loose, without a folder of their own.
const VIDEO_EXTENSIONS: &[&str] = &[
    "mkv", "mp4", "m4v", "avi", "mov", "wmv", "mpg", "mpeg", "m2ts", "ts", "vob", "webm", "flv", "ogv",
    "divx", "xvid", "3gp", "iso", "img", "rmvb", "strm", "flac", "mp3", "m4a", "m4b", "aac", "ogg", "opus",
    "wav", "wv", "ape", "aiff", "dsf", "dff", "wma", "mka",
];

/// Folders that file systems, NAS systems and operating systems keep for themselves.
fn is_special(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    name.starts_with('.')
        || matches!(
            lower.as_str(),
            "@eadir"
                | "#recycle"
                | "#snapshot"
                | "$recycle.bin"
                | "system volume information"
                | "lost+found"
                | ".@__thumb"
        )
}

fn is_video(name: &str) -> bool {
    bare_name(name).len() < name.len()
}

/// The name of a download without the ending of a media file.
pub(crate) fn bare_name(name: &str) -> &str {
    match name.rsplit_once('.') {
        Some((bare, ending))
            if !bare.is_empty() && VIDEO_EXTENSIONS.iter().any(|v| v.eq_ignore_ascii_case(ending)) =>
        {
            bare
        }
        _ => name,
    }
}

/// An id that is not used twice: for clients that are given one with each download.
pub fn fresh_id(seed: &str) -> String {
    use std::sync::atomic::{AtomicU64, Ordering};
    static COUNTER: AtomicU64 = AtomicU64::new(0);
    let now = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).unwrap_or_default();
    let mut hasher = Sha1::new();
    hasher.update(seed.as_bytes());
    hasher.update(now.as_nanos().to_le_bytes());
    hasher.update(COUNTER.fetch_add(1, Ordering::Relaxed).to_le_bytes());
    hasher.update(std::process::id().to_le_bytes());
    hex::encode(&hasher.finalize()[..16])
}

/// The id a folder client gives a download: its cleaned name, which is what the release was
/// saved as, so that a download in the watch folder is matched to its grab.
pub fn download_id(name: &str) -> String {
    paths::clean_file_name(name)
}

/// Writes `bytes` as `name` into `folder`, through the filesystem gate.
pub async fn write(context: &Context, folder: &str, name: &str, bytes: &[u8], what: &str) -> Result<PathBuf> {
    context.connection.may_change(what)?;
    let folder = folder.trim();
    if folder.is_empty() || !paths::is_local(folder) {
        return Err(crate::Error::invalid(format!(
            "{} needs a full path to a folder on this machine",
            context.name()
        )));
    }
    let path = Path::new(folder).join(name);
    context.fs.write(&path, bytes).await?;
    tracing::debug!(client = %context.name(), path = %path.display(), "saved a release to a folder");
    Ok(path)
}

/// Deletes a download's files or folder, through the filesystem gate. `shared` is as for
/// [`delete_path`].
pub async fn delete_data(context: &Context, item: &ClientItem, shared: &[String]) -> Result<()> {
    let Some(path) = item.output_path.as_deref().filter(|p| !p.trim().is_empty()) else {
        tracing::debug!(download = %item.title, "the download has no folder; there is nothing to delete");
        return Ok(());
    };
    context.connection.may_change("deleting downloaded files")?;
    delete_path(context, Path::new(path), shared).await
}

/// Deletes the file, or the folder with all in it, that a client names as a download's. Of a
/// link only the link goes, never what it leads to. Nothing is done when there is nothing.
///
/// What belongs to more than the one download stays, with a warning in the log. `shared` are
/// the folders the client puts its downloads in.
pub(crate) async fn delete_path(context: &Context, target: &Path, shared: &[String]) -> Result<()> {
    let fs = &context.fs;
    let Ok(meta) = fs.symlink_metadata(target).await else {
        tracing::debug!(path = %target.display(), "the downloaded files are not there to delete");
        return Ok(());
    };
    if let Some(folder) = kept_folder(context, target, shared).await? {
        tracing::warn!(
            client = %context.name(), path = %target.display(), %folder,
            "what the client names as the files of a download is not the download's alone; it was left in place"
        );
        return Ok(());
    }
    if meta.is_dir() {
        fs.remove_dir_all(target).await?
    } else {
        fs.remove_file(target).await?
    }
    Ok(())
}

/// The folder that would lose something with a download whose files are at `target`, if there is
/// one: a folder of `shared` that is there or inside, or a folder of the library (see
/// [`RootFolders::loses_with`](mediarr_core::root_folders::RootFolders::loses_with)).
///
/// A client can name any of these. rTorrent names the folder all torrents are in when a torrent
/// was added without a folder of its own, and NZBGet the one a script sorted the files into,
/// which can be a season of the library.
async fn kept_folder(context: &Context, target: &Path, shared: &[String]) -> Result<Option<String>> {
    let named = target.to_string_lossy();
    if let Some(folder) = shared.iter().find(|folder| paths::contains(&named, folder)) {
        return Ok(Some(folder.clone()));
    }
    Ok(context.root_folders.loses_with(target).await?)
}

/// Checks that a folder setting names a folder that exists here and, when it must be
/// written to, is not read-only. Nothing is written.
pub async fn test_folder(
    context: &Context,
    folder: &str,
    field: &str,
    must_be_writable: bool,
) -> Option<TestFailure> {
    let folder = folder.trim();
    if folder.is_empty() || !paths::is_local(folder) {
        return Some(TestFailure::error(Some(field), "Enter the full path of a folder on this machine"));
    }
    match context.fs.metadata(Path::new(folder)).await {
        Ok(meta) if meta.is_dir() => {
            if must_be_writable && meta.permissions().readonly() {
                return Some(
                    TestFailure::error(Some(field), format!("{folder} cannot be written to"))
                        .detail("Check the folder's permissions for the user Mediarr runs as."),
                );
            }
            None
        }
        Ok(_) => Some(TestFailure::error(Some(field), format!("{folder} is not a folder"))),
        Err(_) => Some(
            TestFailure::error(Some(field), format!("{folder} does not exist"))
                .detail("The folder does not exist or cannot be read by the user Mediarr runs as."),
        ),
    }
}

/// What was last seen of one download in a watch folder.
#[derive(Debug, Clone)]
struct Seen {
    fingerprint: String,
    size: i64,
    changed: SystemTime,
}

/// The downloads in a watch folder: each folder, and each media file that lies there on its
/// own. A download whose files are still changing counts as downloading until it has been
/// left alone for [`SCAN_GRACE`].
#[derive(Debug, Default)]
pub struct WatchFolder {
    seen: Mutex<HashMap<String, Seen>>,
}

impl WatchFolder {
    pub async fn scan(&self, context: &Context, folder: &str) -> Result<Vec<ClientItem>> {
        let folder = folder.trim();
        if folder.is_empty() {
            return Ok(Vec::new());
        }
        let fs = &context.fs;
        // Tools that download elsewhere put links here, to files or to folders.
        let entries = fs.read_dir_through_links(Path::new(folder)).await?;
        let working = context.handling.working_folders();
        let previous = self.seen.lock().map(|s| s.clone()).unwrap_or_default();
        let now = SystemTime::now();
        let mut next = HashMap::new();
        let mut out = Vec::new();
        for entry in entries {
            let name = entry.file_name.to_string_lossy().into_owned();
            if is_special(&name) || (entry.is_file && !is_video(&name)) || (!entry.is_dir && !entry.is_file) {
                continue;
            }
            // A link that leads back to the watch folder holds every other download.
            if entry.is_symlink
                && entry.is_dir
                && fs.real_path(Path::new(folder)).await.starts_with(fs.real_path(&entry.path).await)
            {
                continue;
            }
            let id = download_id(&name);
            let old = previous.get(&id);
            // A download that has not changed for a long time is not read file by file again.
            let seen = match old {
                Some(old) if now.duration_since(old.changed).unwrap_or_default() > SETTLED => old.clone(),
                _ => {
                    let (fingerprint, size) = fingerprint(context, &entry.path, entry.is_dir).await;
                    let changed = match old {
                        Some(old) if old.fingerprint == fingerprint => old.changed,
                        _ => now,
                    };
                    Seen { fingerprint, size, changed }
                }
            };
            let mut item = ClientItem::new(id.clone(), name.clone(), ItemStatus::Completed);
            item.total_size = seen.size;
            item.remaining_time = Some(0);
            item.output_path = Some(entry.path.display().to_string());
            let quiet = now.duration_since(seen.changed).unwrap_or_default();
            if quiet < SCAN_GRACE {
                item.status = ItemStatus::Downloading;
                item.remaining_time = Some((SCAN_GRACE - quiet).as_secs() as i64);
            }
            if let Some(prefix) = working.iter().find(|w| name.starts_with(w.as_str())) {
                if prefix.eq_ignore_ascii_case("_FAILED_") {
                    item.status = ItemStatus::Failed;
                    item.message = Some("The downloader marked the download as failed".into());
                } else {
                    item.status = ItemStatus::Downloading;
                    item.remaining_time = None;
                }
            }
            next.insert(id, seen);
            out.push(item);
        }
        if let Ok(mut slot) = self.seen.lock() {
            *slot = next;
        }
        Ok(out)
    }
}

/// What changes when anything in a download changes: names, sizes and times of its files.
async fn fingerprint(context: &Context, path: &Path, is_dir: bool) -> (String, i64) {
    let fs = &context.fs;
    let mut hasher = Sha1::new();
    let mut size: i64 = 0;
    let mut note = |path: &Path, meta: &std::fs::Metadata| {
        hasher.update(path.as_os_str().as_encoded_bytes());
        hasher.update(meta.len().to_le_bytes());
        let modified = meta
            .modified()
            .ok()
            .and_then(|m| m.duration_since(SystemTime::UNIX_EPOCH).ok())
            .unwrap_or_default();
        hasher.update(modified.as_nanos().to_le_bytes());
    };
    if !is_dir {
        if let Ok(meta) = fs.metadata(path).await {
            size = meta.len() as i64;
            note(path, &meta);
        }
        return (hex::encode(hasher.finalize()), size);
    }
    if let Ok(meta) = fs.metadata(path).await {
        note(path, &meta);
    }
    for file in &files_of(fs, path).await {
        if let Ok(meta) = fs.metadata(file).await {
            size += meta.len() as i64;
            note(file, &meta);
        }
    }
    (hex::encode(hasher.finalize()), size)
}

/// Every file of a download, sorted, looking through links. A folder that cannot be read, such
/// as one a NAS keeps for itself, is left out alone: the files beside it still say whether the
/// download is growing.
async fn files_of(fs: &Fs, download: &Path) -> Vec<PathBuf> {
    let mut files = Vec::new();
    let mut waiting = vec![download.to_path_buf()];
    let top = fs.canonicalize(download).await.unwrap_or_else(|_| download.to_path_buf());
    let mut seen = HashSet::new();
    while let Some(folder) = waiting.pop() {
        let Ok(real) = fs.canonicalize(&folder).await else { continue };
        // Each folder once, however many links lead to it, and none that the download lies in.
        if (real != top && top.starts_with(&real)) || !seen.insert(real) {
            continue;
        }
        let Ok(entries) = fs.read_dir_through_links(&folder).await else { continue };
        for entry in entries {
            if entry.is_dir {
                waiting.push(entry.path);
            } else if entry.is_file {
                files.push(entry.path);
            }
        }
    }
    files.sort();
    files
}
