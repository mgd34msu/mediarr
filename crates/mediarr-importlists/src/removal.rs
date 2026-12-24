//! Taking a title that is on no import list out of the library, with its folders when the
//! settings say so.

use std::path::{Path, PathBuf};

use mediarr_core::Error as CoreError;
use mediarr_core::announce::Body;
use mediarr_core::entity::root_folder;
use mediarr_core::folders::{Relation, relation};
use mediarr_core::media::library::{Title, Version};
use mediarr_db::sea_orm::EntityTrait;
use mediarr_import::announce::title_info;
use mediarr_import::{Pipeline, Work};

use crate::error::{Error, Result};
use crate::service::ImportLists;

impl ImportLists {
    /// Removes a title from the library, as removing it by hand does. With `with_files` its
    /// folders go first; when one of them must not be deleted, nothing is, and the title stays.
    /// It also stays while something else is done to its files: the next round finds it again,
    /// and a long move of one title does not hold up the lists.
    pub(crate) async fn remove(&self, title_id: i64, with_files: bool) -> Result<()> {
        self.inner.core.events().allow_change()?;
        let Some(pipeline) = self.inner.core.service::<Pipeline>() else {
            if with_files {
                return Err(Error::Internal("the import pipeline is not running".into()));
            }
            return Ok(self.remove_in_turn(title_id, None).await?);
        };
        if pipeline.work_on(title_id).is_some() {
            return Err(Error::Conflict("its files are being moved, imported or scanned right now".into()));
        }
        let folders_of = with_files.then_some(&*pipeline);
        Ok(pipeline.for_title(title_id, Work::Deleting, self.remove_in_turn(title_id, folders_of)).await?)
    }

    /// The removal itself, for whoever has the title's turn. With the pipeline, the folders are
    /// deleted too.
    async fn remove_in_turn(&self, title_id: i64, pipeline: Option<&Pipeline>) -> mediarr_core::Result<()> {
        let core = &self.inner.core;
        let title = core.library().get_title(title_id).await?.title;
        let mut size = 0;
        for version in &title.versions {
            let files = core.files().of_version(version.id).await?;
            size += files.iter().map(|file| file.size).sum::<i64>();
            if pipeline.is_some() && !version.path.is_empty() {
                self.may_be_deleted(&title, version, !files.is_empty()).await?;
            }
        }
        let info = title_info(core, &title, title.versions.first()).await;
        if let Some(pipeline) = pipeline {
            pipeline.delete_title_folders(title.id).await?;
        }
        core.library().delete_title(title.id).await?;
        core.events().announce(Body::TitleDelete { title: info, deleted_files: pipeline.is_some(), size });
        tracing::info!(title = %title.name, files = pipeline.is_some(), "removed a title that is on no import list");
        Ok(())
    }

    /// An error when the folder of a version must not be deleted whole: another title or a
    /// root folder lies inside it, or the disk with its files is not there, so that they
    /// would be forgotten and left behind.
    async fn may_be_deleted(
        &self,
        title: &Title,
        version: &Version,
        has_files: bool,
    ) -> mediarr_core::Result<()> {
        let core = &self.inner.core;
        let folder = Path::new(&version.path);
        if let Some(other) = core.library().versions_inside(folder, Some(title.id)).await?.first() {
            return Err(CoreError::conflict(format!(
                "the folder of {} lies in {}",
                other.title, version.path
            )));
        }
        // Capitals are not told apart, as not every disk does.
        let lower = |path: &str| PathBuf::from(path.to_lowercase());
        let roots = root_folder::Entity::find().all(core.db().conn()).await?;
        if let Some(root) = roots.iter().find(|root| {
            matches!(
                relation(&lower(&version.path), &lower(&root.path)),
                Some(Relation::Is | Relation::Contains)
            )
        }) {
            return Err(CoreError::conflict(format!(
                "the root folder {} lies in {}",
                root.path, version.path
            )));
        }
        if has_files
            && let Some(why) = core.root_folders().refusal(version.root_folder_id, &version.path).await?
        {
            return Err(CoreError::conflict(why));
        }
        Ok(())
    }
}
