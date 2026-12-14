//! The release pipeline as an extension of the core: its tables, its service, the defaults
//! upstream creates on first start, and the quality profile of every version.

use std::collections::HashMap;
use std::sync::Arc;

use mediarr_core::Core;
use mediarr_core::extension::Extension;

use mediarr_downloads::Downloads;
use mediarr_indexers::service::IndexerUse;

use crate::kind::ReleasesUse;
use crate::search::{ReleaseSearch, SearchRedownload};
use crate::service::{ReleaseMediaType, Releases};
use crate::store;

/// Attaches the release pipeline to the core. It must come after the indexers and the
/// download clients, whose services it uses.
#[derive(Debug, Default, Clone, Copy)]
pub struct ReleasesExtension;

/// The release pipeline, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(ReleasesExtension)
}

#[async_trait::async_trait]
impl Extension for ReleasesExtension {
    fn name(&self) -> &'static str {
        "releases"
    }

    fn migrations(&self) -> Vec<Box<dyn mediarr_db::sea_orm_migration::MigrationTrait>> {
        store::migrations()
    }

    async fn attach(&self, core: &Core) -> mediarr_core::Result<()> {
        core.settings().register::<crate::decision::DecisionSettings>();
        // Only what a media type declared is known about it here.
        let media: Vec<ReleaseMediaType> = core
            .media_types()
            .modules()
            .filter_map(|module| {
                let used = module.declarations().get::<ReleasesUse>()?;
                let descriptor = module.descriptor();
                Some(ReleaseMediaType {
                    media_type: descriptor.id,
                    kind: used.kind,
                    label: descriptor.plural,
                })
            })
            .collect();
        let uses: HashMap<String, IndexerUse> = core
            .media_types()
            .modules()
            .filter(|module| module.declarations().get::<ReleasesUse>().is_some())
            .filter_map(|module| {
                let usage = module.declarations().get::<IndexerUse>()?;
                Some((module.descriptor().id, (*usage).clone()))
            })
            .collect();
        let releases = Releases::new(core.db().clone(), core.events().clone(), core.tags().clone(), media);
        releases.ensure_defaults().await?;
        core.library().set_profiles(Arc::new(releases.version_profile_rules()));
        let releases = Arc::new(releases);
        core.provide(releases.clone());
        let search = ReleaseSearch::new(core.clone(), releases, uses);
        // A failed download is searched for again through here.
        if let Some(downloads) = core.service::<Downloads>() {
            downloads.set_redownload(Arc::new(SearchRedownload(search.clone())));
        }
        if !search_uses_empty(&search) {
            core.commands().register(Arc::new(crate::search::RssSyncCommand(search.clone())))?;
            core.scheduler().register(
                mediarr_core::scheduler::TaskDefinition::every(
                    crate::search::RSS_SYNC,
                    std::time::Duration::from_secs(60 * 60),
                )
                .min(std::time::Duration::from_secs(10 * 60))
                .max(std::time::Duration::from_secs(120 * 60)),
            )?;
        }
        core.provide(Arc::new(search));
        Ok(())
    }
}

fn search_uses_empty(search: &ReleaseSearch) -> bool {
    search.media_types().is_empty()
}
