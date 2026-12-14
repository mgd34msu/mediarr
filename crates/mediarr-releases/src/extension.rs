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
        core.housekeeping().register(Arc::new(ProfileFormatsJob(core.db().clone())));
        let releases = Releases::new(core.db().clone(), core.events().clone(), core.tags().clone(), media);
        releases.ensure_defaults().await?;
        core.library().set_profiles(Arc::new(releases.version_profile_rules()));
        let releases = Arc::new(releases);
        core.provide(releases.clone());
        core.health().register(Arc::new(NamingConfigCheck(releases.clone())));
        let search = ReleaseSearch::new(core.clone(), releases, uses);
        // A failed download is searched for again through here.
        if let Some(downloads) = core.service::<Downloads>() {
            downloads.set_redownload(Arc::new(SearchRedownload(search.clone())));
            downloads.set_pending(Arc::new(crate::pending::PendingQueue {
                core: core.clone(),
                releases: search.releases().clone(),
                store: search.pending().clone(),
            }));
        }
        core.housekeeping().register(Arc::new(crate::pending::OrphanedPendingJob(core.db().clone())));
        core.housekeeping().register(Arc::new(crate::pending::StalePendingJob(core.db().clone())));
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
        if let (Some(indexers), Some(downloads)) =
            (core.service::<mediarr_indexers::service::Indexers>(), core.service::<Downloads>())
        {
            core.health().register(Arc::new(IndexerDownloadClientCheck { indexers, downloads }));
        }
        Ok(())
    }
}

/// Enabled indexers set to send their releases to a download client that is gone or
/// disabled (upstream's IndexerDownloadClientCheck).
struct IndexerDownloadClientCheck {
    indexers: Arc<mediarr_indexers::service::Indexers>,
    downloads: Arc<Downloads>,
}

#[async_trait::async_trait]
impl mediarr_core::health::HealthCheck for IndexerDownloadClientCheck {
    fn name(&self) -> &'static str {
        "IndexerDownloadClientCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["indexer", "downloadClient"]
    }

    async fn check(&self) -> Vec<mediarr_core::health::HealthIssue> {
        let (Ok(indexers), Ok(clients)) = (self.indexers.list().await, self.downloads.clients().await) else {
            return Vec::new();
        };
        let names: Vec<String> = indexers
            .into_iter()
            .filter(|i| i.enable)
            .filter(|i| {
                let chosen = i
                    .fields
                    .iter()
                    .find(|f| f.name == mediarr_indexers::service::DOWNLOAD_CLIENT_FIELD)
                    .and_then(|f| f.value.as_i64().or_else(|| f.value.as_str().and_then(|t| t.trim().parse().ok())))
                    .unwrap_or(0);
                chosen > 0 && !clients.iter().any(|c| c.id == chosen && c.enable)
            })
            .map(|i| i.name)
            .collect();
        if names.is_empty() {
            return Vec::new();
        }
        vec![mediarr_core::health::HealthIssue::new(
            mediarr_core::health::Level::Warning,
            format!(
                "These indexers are set to a download client that is missing or disabled: {}",
                names.join(", ")
            ),
        )]
    }
}

/// A movie folder format with tokens taken from a file's properties, which a folder that
/// holds several files cannot be named by (upstream's `NamingConfigCheck`). Saving refuses
/// such a format; one kept from before, or restored from a backup, is reported here.
struct NamingConfigCheck(Arc<Releases>);

#[async_trait::async_trait]
impl mediarr_core::health::HealthCheck for NamingConfigCheck {
    fn name(&self) -> &'static str {
        "NamingConfigCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["naming"]
    }

    async fn check(&self) -> Vec<mediarr_core::health::HealthIssue> {
        let mut issues = Vec::new();
        for media in self.0.media_types().iter().filter(|m| m.kind == crate::ReleaseKind::Movie) {
            let Ok(config) = self.0.naming(&media.media_type).await else { continue };
            let Some(format) = config.movie_folder_format.as_deref() else { continue };
            let tokens: Vec<&str> = crate::naming::engine::patterns::DEPRECATED_MOVIE_FOLDER_TOKENS
                .find_iter(format)
                .map(|m| m.as_str())
                .collect();
            if !tokens.is_empty() {
                issues.push(mediarr_core::health::HealthIssue::new(
                    mediarr_core::health::Level::Error,
                    format!(
                        "The {} folder format contains tokens that only a file has, which folders are no longer named by: {}",
                        media.label,
                        tokens.join(", ")
                    ),
                ));
            }
        }
        issues
    }
}

fn search_uses_empty(search: &ReleaseSearch) -> bool {
    search.media_types().is_empty()
}

/// Scores of custom formats or quality profiles that are gone, where the database did not
/// remove them with the format (upstream's `CleanupQualityProfileFormatItems`). A format a
/// profile has no score for counts 0, as upstream fills it in.
struct ProfileFormatsJob(mediarr_db::Db);

#[async_trait::async_trait]
impl mediarr_core::housekeeping::HousekeepingJob for ProfileFormatsJob {
    fn name(&self) -> &'static str {
        "quality profile format scores"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        use mediarr_db::sea_orm::{ConnectionTrait, Statement};
        let removed = self
            .0
            .write(|txn| async move {
                let backend = txn.get_database_backend();
                let gone = txn
                    .execute_raw(Statement::from_string(
                        backend,
                        "DELETE FROM quality_profile_format WHERE format_id NOT IN (SELECT id FROM custom_format) \
                         OR profile_id NOT IN (SELECT id FROM quality_profile) \
                         OR format_id IN (SELECT f.id FROM custom_format f JOIN quality_profile p \
                             ON p.id = quality_profile_format.profile_id WHERE f.media_type <> p.media_type)",
                    ))
                    .await?
                    .rows_affected();
                Ok::<_, mediarr_core::Error>(gone)
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(format!("removed {removed} scores"))
    }
}
