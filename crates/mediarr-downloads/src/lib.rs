//! Download clients: every client the upstream applications can send releases to, the
//! choice of client for a release, following what was grabbed until it is imported, failed
//! download handling with the blocklist, remote path mappings, and the health checks of all
//! of it.
//!
//! - [`clients`] has one module per client kind behind [`clients::DownloadClient`]
//! - [`fields`] describes each kind's settings, from which the interface builds its forms
//! - [`connection`] is the way to a client: the guarded HTTP client, refusing every
//!   state-changing request in safe mode
//! - [`service::Downloads`] holds the stored clients and chooses one for a release
//! - [`grab`] sends a release to a client, [`tracking`] follows it, [`import`] imports it
//! - [`blocklist`], [`mappings`], [`health`], [`tasks`] are what their names say
//!
//! The service is put into the core under its type ([`Downloads`]) for the API and for the
//! parts that grab releases.

use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Extension;
use mediarr_core::commands::Priority;
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm_migration::MigrationTrait;

pub mod blocklist;
pub mod clients;
pub mod connection;
pub mod entity;
pub mod error;
pub mod fields;
pub mod grab;
pub mod health;
pub mod import;
pub mod mappings;
mod matching;
pub mod migrations;
pub mod model;
pub mod paths;
pub mod service;
pub mod settings;
pub mod store;
pub mod tasks;
pub mod torrent;
pub mod tracking;

pub use error::{Error, Result};
pub use service::Downloads;

#[derive(Debug, Default, Clone, Copy)]
pub struct DownloadsExtension;

/// The download clients, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(DownloadsExtension)
}

#[async_trait::async_trait]
impl Extension for DownloadsExtension {
    fn name(&self) -> &'static str {
        "downloads"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        core.settings().register::<settings::DownloadHandling>();
        let scopes = core
            .media_types()
            .modules()
            .map(|module| {
                let descriptor = module.descriptor();
                fields::Scope {
                    id: descriptor.id.clone(),
                    label: descriptor.plural.clone(),
                    default_category: format!("mediarr-{}", descriptor.area),
                }
            })
            .collect();
        let downloads = Downloads::new(service::Parts {
            db: core.db().clone(),
            fs: core.fs().clone(),
            http: core.http().clone(),
            events: core.events().clone(),
            commands: core.commands().clone(),
            settings: core.settings().clone(),
            root_folders: core.root_folders().clone(),
            scopes,
        });
        core.commands().register(Arc::new(tasks::RefreshCommand(downloads.clone())))?;
        core.commands().register(Arc::new(tasks::ProcessCommand(downloads.clone())))?;
        core.housekeeping().register(Arc::new(tasks::GrabsJob(downloads.clone())));
        core.housekeeping().register(Arc::new(tasks::OrphansJob(downloads.clone())));
        core.housekeeping().register(Arc::new(tasks::FutureStatusJob(downloads.clone())));
        core.scheduler().register(
            TaskDefinition::every(tasks::REFRESH, Duration::from_secs(60))
                .min(Duration::from_secs(60))
                .max(Duration::from_secs(2 * 3600))
                // Finished downloads wait for it, so it goes before searches that were queued earlier.
                .priority(Priority::High),
        )?;
        for check in health::all(&downloads) {
            core.health().register(check);
        }
        core.provide(Arc::new(downloads));
        Ok(())
    }
}
