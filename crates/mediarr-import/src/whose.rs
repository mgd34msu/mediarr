//! Whose file is it: the folder of a title can hold the folder of another title or version, or a
//! link that leads there, and a scan looks into both. What lies there is the other one's. Were it
//! recorded for this one as well, the next upgrade of this one would delete the other's file.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};

use mediarr_core::Result;
use mediarr_core::entity::title_version;
use mediarr_core::folders::Folders;
use mediarr_core::media::library::Version;
use mediarr_core::text::order_key;
use mediarr_db::sea_orm::{EntityTrait, QuerySelect};

use crate::pipeline::Pipeline;

/// The folders of versions where they really are, by the [`order_key`] of their paths, each with
/// the id of its version.
#[derive(Debug, Default)]
struct OnDisk(HashMap<String, Vec<(i64, PathBuf)>>);

impl OnDisk {
    fn put(&mut self, version_id: i64, path: PathBuf) {
        self.0.entry(order_key(&path.to_string_lossy())).or_default().push((version_id, path));
    }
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
        let folders = Folders::new(self.core().fs().clone());
        let real_top = folders.real(top).await;
        let mut elsewhere = false;
        let mut real_folders = Vec::new();
        for folder in below {
            let real = folders.real(folder).await;
            elsewhere |= folder.strip_prefix(top).is_ok_and(|rest| real_top.join(rest) != real);
            real_folders.push((folder, real));
        }
        if !elsewhere {
            let inside = self.core().library().versions_inside(top, None).await?;
            if inside.iter().all(|other| other.version_id == version.id) {
                return Ok(HashSet::new());
            }
        }
        let mut on_disk = self.versions_on_disk(&folders).await?;
        on_disk.put(version.id, real_top);
        let mut out = HashSet::new();
        for (folder, real) in real_folders {
            if self.is_of_another(&folders, &on_disk, version.id, &real).await {
                out.insert(folder.to_path_buf());
            }
        }
        Ok(out)
    }

    /// Whether another version's folder is nearer above the folder at `real` than that of the
    /// version `own`.
    async fn is_of_another(&self, folders: &Folders, on_disk: &OnDisk, own: i64, real: &Path) -> bool {
        let (mut nearest_own, mut nearest_other) = (usize::MAX, usize::MAX);
        // A folder that is mounted twice can be recorded by either path.
        for seen in folders.seen(real).await.into_iter().filter(|seen| !seen.part) {
            for (steps, place) in seen.path.ancestors().enumerate() {
                for (id, path) in on_disk.0.get(&order_key(&place.to_string_lossy())).into_iter().flatten() {
                    // The key takes upper and lower case for one, which not every disk does.
                    if path != place && !self.core().fs().is_one_place(path, place).await {
                        continue;
                    }
                    let nearest = if *id == own { &mut nearest_own } else { &mut nearest_other };
                    *nearest = steps.min(*nearest);
                }
            }
        }
        nearest_other < nearest_own
    }

    /// Where the folders of all versions are. One that is itself a link counts where the link is
    /// and where it leads.
    async fn versions_on_disk(&self, folders: &Folders) -> Result<OnDisk> {
        let rows: Vec<(i64, Option<i64>, String)> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::Id)
            .column(title_version::Column::RootFolderId)
            .column(title_version::Column::Path)
            .into_tuple()
            .all(self.core().db().conn())
            .await?;
        // They lie in a few root folders. Only those are looked at, not the folder of every title.
        let mut by_parent: BTreeMap<PathBuf, Vec<(i64, Option<i64>, PathBuf)>> = BTreeMap::new();
        for (id, root_folder_id, path) in rows {
            let path = PathBuf::from(path);
            // A path of another machine (`C:\Films\Heat` on Linux) leads nowhere here.
            if let Some(parent) = path.parent().filter(|_| path.is_absolute()) {
                by_parent.entry(parent.to_path_buf()).or_default().push((id, root_folder_id, path));
            }
        }
        let mut out = OnDisk::default();
        for (parent, versions) in by_parent {
            let real = folders.real(&parent).await;
            let links = match versions.first() {
                Some((_, root_folder_id, path)) => self.links_beside(*root_folder_id, path).await?,
                None => HashSet::new(),
            };
            for (id, _, path) in versions {
                if let Some(name) = path.file_name() {
                    out.put(id, real.join(name));
                }
                if links.contains(&path) {
                    out.put(id, folders.real(&path).await);
                }
            }
        }
        Ok(out)
    }

    /// The links in the folder that holds the folder of a version; none when its disk is away.
    async fn links_beside(&self, root_folder_id: Option<i64>, path: &Path) -> Result<HashSet<PathBuf>> {
        let state = self.core().root_folders().state_of(root_folder_id, &path.to_string_lossy()).await?;
        let (Ok(_), Some(parent)) = (state.state, path.parent()) else { return Ok(HashSet::new()) };
        let entries = self.core().fs().read_dir(parent).await.unwrap_or_default();
        Ok(entries.into_iter().filter(|entry| entry.is_symlink).map(|entry| entry.path).collect())
    }
}
