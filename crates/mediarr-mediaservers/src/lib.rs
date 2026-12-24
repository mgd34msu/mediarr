//! Media servers: Plex, Jellyfin and Emby.
//!
//! - [`client`] is the way to a server through the outbound gate, refusing every change in
//!   safe mode, and the interface every kind of server is asked through
//! - [`plex`] and [`jellyfin`] (which also serves Emby) are the kinds of server
//! - [`plex_tv`] is the Plex account services: PIN sign-in, the servers an account reaches,
//!   friends to import, watchlists
//! - [`service::MediaServers`] keeps the servers, syncs what their libraries have (for
//!   availability and watch status), and asks them to scan after imports
//!   ([`service::MediaServers::scan_paths_for`], and [`service::MediaServers::scan_paths`]
//!   for small changes, which other crates call)
//!
//! The service is put into the core under its type.

use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Extension;
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm_migration::MigrationTrait;

pub mod client;
pub mod entity;
pub mod error;
pub mod jellyfin;
pub mod migrations;
pub mod model;
pub mod plex;
pub mod plex_tv;
pub mod service;
pub mod tasks;

pub use error::{Error, Result};
pub use service::MediaServers;

#[derive(Debug, Default, Clone, Copy)]
pub struct MediaServersExtension;

/// The media servers, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(MediaServersExtension)
}

#[async_trait::async_trait]
impl Extension for MediaServersExtension {
    fn name(&self) -> &'static str {
        "mediaservers"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        core.settings().register::<service::MediaServerClient>();
        let servers = MediaServers::new(service::Parts {
            db: core.db().clone(),
            http: core.http().clone(),
            events: core.events().clone(),
            settings: core.settings().clone(),
            tokens: core.tokens().clone(),
        });
        servers.ensure_client_id().await.map_err(|error| mediarr_core::Error::Internal(error.to_string()))?;
        core.commands().register(Arc::new(tasks::SyncCommand { servers: servers.clone(), recent: false }))?;
        core.commands().register(Arc::new(tasks::SyncCommand { servers: servers.clone(), recent: true }))?;
        core.scheduler().register(
            TaskDefinition::every(tasks::FULL_SYNC, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(3600))
                .max(Duration::from_secs(7 * 24 * 3600)),
        )?;
        core.scheduler().register(
            TaskDefinition::every(tasks::RECENT_SYNC, Duration::from_secs(5 * 60))
                .min(Duration::from_secs(60))
                .max(Duration::from_secs(24 * 3600)),
        )?;
        core.provide(Arc::new(servers));
        Ok(())
    }
}
