//! Taking a title that is on no import list out of the library, with its folders when the
//! settings say so.

use std::path::Path;

use mediarr_core::announce::Body;
use mediarr_core::entity::{root_folder, title_version};
use mediarr_core::media::library::{Title, Version};
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use mediarr_import::Pipeline;
use mediarr_import::announce::title_info;

use crate::error::{Error, Result};
use crate::service::ImportLists;

/// Whether `inner` is the folder `outer` or lies inside it. Capitals are not told apart, as
/// not every disk does.
fn holds(outer: &str, inner: &str) -> bool {
    let parts = |path: &str| -> Vec<String> {
        path.split(['/', '\\']).filter(|part| !part.is_empty()).map(str::to_lowercase).collect()
    };
    parts(inner).starts_with(&parts(outer))
}

impl ImportLists {
    /// Removes a title from the library, as removing it by hand does. With `with_files` its
    /// folders go first; when one of them must not be deleted, nothing is, and the title stays.
    pub(crate) async fn remove(&self, title_id: i64, with_files: bool) -> Result<()> {
        let core = &self.inner.core;
        core.events().allow_change()?;
        let title = core.library().get_title(title_id).await?.title;
        let mut size = 0;
        for version in &title.versions {
            let files = core.files().of_version(version.id).await?;
            size += files.iter().map(|file| file.size).sum::<i64>();
            if with_files && !version.path.is_empty() {
                self.may_be_deleted(&title, version, !files.is_empty()).await?;
            }
        }
        let info = title_info(core, &title, title.versions.first()).await;
        if with_files {
            let pipeline = core
                .service::<Pipeline>()
                .ok_or_else(|| Error::Internal("the import pipeline is not running".into()))?;
            pipeline.delete_title_folders(title.id).await?;
        }
        core.library().delete_title(title.id).await?;
        core.events().announce(Body::TitleDelete { title: info, deleted_files: with_files, size });
        tracing::info!(title = %title.name, files = with_files, "removed a title that is on no import list");
        Ok(())
    }

    /// An error when the folder of a version must not be deleted whole: another title or a
    /// root folder lies inside it, or the disk with its files is not there, so that they
    /// would be forgotten and left behind.
    async fn may_be_deleted(&self, title: &Title, version: &Version, has_files: bool) -> Result<()> {
        let core = &self.inner.core;
        let folder = version.path.as_str();
        let others: Vec<(i64, String)> = title_version::Entity::find()
            .select_only()
            .column(title_version::Column::TitleId)
            .column(title_version::Column::Path)
            .filter(title_version::Column::TitleId.ne(title.id))
            .into_tuple()
            .all(core.db().conn())
            .await?;
        if let Some((other, _)) = others.iter().find(|(_, path)| !path.is_empty() && holds(folder, path)) {
            let name = core.library().get_title(*other).await.map(|d| d.title.name).unwrap_or_default();
            return Err(Error::Conflict(format!("the folder of {name} lies inside {folder}")));
        }
        let roots = root_folder::Entity::find().all(core.db().conn()).await?;
        if let Some(root) = roots.iter().find(|root| holds(folder, &root.path)) {
            return Err(Error::Conflict(format!("the root folder {} lies inside {folder}", root.path)));
        }
        if has_files && !core.fs().exists(Path::new(folder)).await {
            let root = roots
                .iter()
                .find(|root| Some(root.id) == version.root_folder_id)
                .map(|root| Path::new(&root.path))
                .or_else(|| Path::new(folder).parent());
            let there = match root {
                Some(root) => core.fs().read_dir(root).await.is_ok_and(|entries| !entries.is_empty()),
                None => false,
            };
            if !there {
                return Err(Error::Conflict(format!(
                    "{folder} is not there, and the disk it was on seems not to be mounted"
                )));
            }
        }
        Ok(())
    }
}
