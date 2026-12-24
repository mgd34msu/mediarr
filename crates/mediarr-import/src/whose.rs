//! Whose file is it: the folder of a title can hold the folder of another title or version, or a
//! link that leads there, and a scan looks into both. What lies there is the other one's. Were it
//! recorded for this one as well, the next upgrade of this one would delete the other's file.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use mediarr_core::Result;
use mediarr_core::entity::title_version;
use mediarr_core::media::library::Version;
use mediarr_core::text::order_key;
use mediarr_db::sea_orm::{EntityTrait, QuerySelect};
use tokio::sync::Mutex;

use crate::pipeline::Pipeline;

/// The text folders are compared by: the [`order_key`] of the path, with `/` between its parts on
/// every system. Upper and lower case are one in it, which not every disk takes them for.
fn key_of(path: &Path) -> String {
    let parts: Vec<_> = path.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    order_key(&parts.join("/"))
}

/// The folders of versions where they really are, by their [`key_of`], each with the id of its
/// version. The folders inside a folder follow each other in this order.
#[derive(Debug, Default)]
struct OnDisk(BTreeMap<String, Vec<(i64, PathBuf)>>);

impl OnDisk {
    fn put(&mut self, version_id: i64, path: PathBuf) {
        self.0.entry(key_of(&path)).or_default().push((version_id, path));
    }

    fn at(&self, key: &str) -> impl Iterator<Item = (i64, &Path)> {
        self.0.get(key).into_iter().flatten().map(|(id, path)| (*id, path.as_path()))
    }

    /// Whether the folder of another version than `own` is the folder at `path` or lies in it.
    fn has_others_in(&self, path: &Path, own: i64) -> bool {
        let key = key_of(path);
        let inside = format!("{key}/");
        let below = self.0.range(inside.clone()..).take_while(|(key, _)| key.starts_with(&inside));
        let below = below.flat_map(|(_, versions)| versions).map(|(id, _)| *id);
        self.at(&key).map(|(id, _)| id).chain(below).any(|id| id != own)
    }

    /// Whether the folder at `path` lies in the folder of another version than `own`.
    fn has_others_around(&self, path: &Path, own: i64) -> bool {
        path.ancestors().skip(1).any(|folder| self.at(&key_of(folder)).any(|(id, _)| id != own))
    }
}

/// How long the folders of all versions are used once they were read. What Mediarr itself changes
/// is noticed at once; a link that is made on disk meanwhile is not.
const KNOWN_FOR: Duration = Duration::from_secs(10);

/// The folders of all versions as one scan read them, for the scans that follow: a scan of the
/// whole library asks about them for every title.
#[derive(Debug, Clone, Default)]
pub(crate) struct KnownFolders(Arc<Mutex<Option<Known>>>);

#[derive(Debug)]
struct Known {
    on_disk: Arc<OnDisk>,
    /// What [`Library::folder_changes`](mediarr_core::media::library::Library::folder_changes)
    /// was before they were read.
    changes: u64,
    read: Instant,
}

impl Pipeline {
    /// Of the folders below the folder of `version` that `files` lie in, those that are another
    /// version's, of this title or of another one. A folder belongs to the version whose own
    /// folder is the nearest above it, going by where both are on disk.
    pub(crate) async fn folders_of_others(
        &self,
        version: &Version,
        files: &[PathBuf],
    ) -> Result<HashSet<PathBuf>> {
        let top = Path::new(&version.path);
        // What lies in the folder itself is its own, so for most titles nothing is asked.
        let below: BTreeSet<&Path> =
            files.iter().filter_map(|file| file.parent()).filter(|folder| *folder != top).collect();
        if below.is_empty() {
            return Ok(HashSet::new());
        }
        let folders = self.folders();
        let real_top = folders.real(top).await;
        let mut elsewhere = false;
        let mut real_folders = Vec::new();
        for folder in below {
            let real = folders.real(folder).await;
            elsewhere |= folder.strip_prefix(top).is_ok_and(|rest| real_top.join(rest) != real);
            real_folders.push((folder, real));
        }
        let on_disk = self.versions_on_disk().await?;
        if !elsewhere && !self.may_hold_others(&on_disk, version, &real_top).await {
            return Ok(HashSet::new());
        }
        let mut out = HashSet::new();
        for (folder, real) in real_folders {
            if self.is_of_another(&on_disk, version.id, &real_top, &real).await {
                out.insert(folder.to_path_buf());
            }
        }
        Ok(out)
    }

    /// Whether the folder of another version may be the folder of `version`, which really is at
    /// `real_top`, or lie in it. Goes by the names alone, so it is also true where the disk tells
    /// two folders apart by upper and lower case.
    async fn may_hold_others(&self, on_disk: &OnDisk, version: &Version, real_top: &Path) -> bool {
        let folders = self.folders();
        let mut places = folders.seen(real_top).await;
        let top = Path::new(&version.path);
        // A folder that is itself a link is looked for where the link is, too.
        if top != real_top
            && let (Some(parent), Some(name)) = (top.parent(), top.file_name())
        {
            let entry = folders.real(parent).await.join(name);
            if entry != real_top {
                places.extend(folders.seen(&entry).await);
            }
        }
        places.iter().any(|place| {
            on_disk.has_others_in(&place.path, version.id)
                || place.part && on_disk.has_others_around(&place.path, version.id)
        })
    }

    /// Whether another version's folder is nearer above the folder at `real` than that of the
    /// version `own`, which is at `real_top`.
    async fn is_of_another(&self, on_disk: &OnDisk, own: i64, real_top: &Path, real: &Path) -> bool {
        let own_key = key_of(real_top);
        let (mut nearest_own, mut nearest_other) = (usize::MAX, usize::MAX);
        // A folder that is mounted twice can be recorded by either path.
        for seen in self.folders().seen(real).await.into_iter().filter(|seen| !seen.part) {
            for (steps, place) in seen.path.ancestors().enumerate() {
                let key = key_of(place);
                let at_top = (key == own_key).then_some((own, real_top));
                for (id, path) in on_disk.at(&key).chain(at_top) {
                    // The key takes upper and lower case for one, which not every disk does.
                    if path != place && !self.core().fs().is_one_place(path, place).await {
                        continue;
                    }
                    let nearest = if id == own { &mut nearest_own } else { &mut nearest_other };
                    *nearest = steps.min(*nearest);
                }
            }
        }
        nearest_other < nearest_own
    }

    /// Where the folders of all versions are, read a moment ago at most.
    async fn versions_on_disk(&self) -> Result<Arc<OnDisk>> {
        // Held while they are read, so that two scans at once read them once.
        let mut known = self.known_folders.0.lock().await;
        let changes = self.core().library().folder_changes();
        if let Some(known) = known.as_ref()
            && known.changes == changes
            && known.read.elapsed() < KNOWN_FOR
        {
            return Ok(known.on_disk.clone());
        }
        let on_disk = Arc::new(self.read_versions_on_disk().await?);
        *known = Some(Known { on_disk: on_disk.clone(), changes, read: Instant::now() });
        // The folders of a large library take many megabytes, which are given back once the scan
        // is over.
        let kept = self.known_folders.clone();
        tokio::spawn(async move {
            tokio::time::sleep(KNOWN_FOR).await;
            kept.0.lock().await.take_if(|known| known.read.elapsed() >= KNOWN_FOR);
        });
        Ok(on_disk)
    }

    /// Where the folders of all versions are. One that is itself a link counts where the link is
    /// and where it leads.
    async fn read_versions_on_disk(&self) -> Result<OnDisk> {
        let rows: Vec<(i64, String)> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::Id)
            .column(title_version::Column::Path)
            .into_tuple()
            .all(self.core().db().conn())
            .await?;
        // They lie in a few root folders. Only those are looked at, not the folder of every title.
        let mut by_parent: BTreeMap<PathBuf, Vec<(i64, OsString)>> = BTreeMap::new();
        for (id, path) in rows {
            let path = PathBuf::from(path);
            // A path of another machine (`C:\Films\Heat` on Linux) leads nowhere here.
            if let (true, Some(parent), Some(name)) = (path.is_absolute(), path.parent(), path.file_name()) {
                by_parent.entry(parent.to_path_buf()).or_default().push((id, name.to_os_string()));
            }
        }
        let folders = self.folders();
        let mut out = OnDisk::default();
        let mut may_be_links = Vec::new();
        for (parent, versions) in by_parent {
            let real = folders.real(&parent).await;
            let links = folders.links_in(&real).await;
            for (id, name) in versions {
                let place = real.join(&name);
                if links.may_have(&name.to_string_lossy()) {
                    may_be_links.push((id, place.clone(), links.clone()));
                }
                out.put(id, place);
            }
        }
        let asked = may_be_links.iter().map(|(_, place, _)| place.clone()).collect();
        let real = folders.real_of_each(asked).await;
        for (id, place, links) in may_be_links {
            // One that does not answer counts where it led when it last did.
            let leads_to = real.get(&place).map(PathBuf::as_path).or_else(|| links.target(&place));
            if let Some(leads_to) = leads_to.filter(|leads_to| *leads_to != place) {
                out.put(id, leads_to.to_path_buf());
            }
        }
        Ok(out)
    }
}
