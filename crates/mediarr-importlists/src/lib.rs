//! Import lists: the services and programs that tell what to add to the library (TMDb,
//! Trakt, Plex, Simkl, IMDb, RSS, StevenLu, CouchPotato, another Radarr, a custom list), the
//! exclusions that keep titles out, reading the lists on a schedule, cleaning the library of
//! titles on no list, and the health checks of all of it.
//!
//! This crate names no media type. A media type's module declares [`ImportListUse`] with the
//! [`ListKind`] it is made of, and gets the lists that serve that kind.
//!
//! - [`kinds`] has one module per service behind [`kinds::Source`]
//! - [`fields`] describes the settings of each kind, from which the interface builds forms
//! - [`store`] and [`exclusions`] keep what the user set up; [`service::ImportLists`] is the
//!   service the API and other crates use
//! - [`sync`] reads the lists; [`health`], [`tasks`] are what their names say

use std::sync::Arc;

use mediarr_core::Extension;
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm_migration::MigrationTrait;
use mediarr_http::{GuardError, Policy, WebContent};

pub mod entity;
pub mod error;
pub mod exclusions;
pub mod fields;
pub mod health;
pub mod kinds;
pub mod migrations;
pub mod model;
pub mod service;
pub mod settings;
pub mod store;
pub mod sync;
pub mod tasks;

pub use error::{Error, Result};
pub use model::{ImportListUse, ListKind};
pub use service::ImportLists;

#[derive(Debug, Default, Clone, Copy)]
pub struct ImportListsExtension;

/// The import lists, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(ImportListsExtension)
}

/// The public sites the lists read, for the HTTP policy of safe mode, where only what is
/// named is reachable. Addresses a person types in (an RSS feed, a custom list, their own
/// programs) are not among them: in safe mode those lists cannot be read.
pub fn hosts() -> std::result::Result<Policy, GuardError> {
    let mut policy = Policy::new();
    for (label, host) in [
        ("Trakt", "api.trakt.tv"),
        ("Simkl", "api.simkl.com"),
        ("IMDb pages", "www.imdb.com"),
        ("IMDb feeds", "rss.imdb.com"),
        ("StevenLu's lists", "popular-movies-data.stevenlu.com"),
        ("Last.fm", "ws.audioscrobbler.com"),
        ("Spotify", "api.spotify.com"),
        ("Spotify sign-in", "accounts.spotify.com"),
    ] {
        policy.allow_web_content(label, WebContent::host(host))?;
    }
    Ok(policy)
}

#[async_trait::async_trait]
impl Extension for ImportListsExtension {
    fn name(&self) -> &'static str {
        "importlists"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        core.settings().register::<settings::ImportListSettings>();
        let media = core
            .media_types()
            .modules()
            .filter_map(|module| {
                let uses = module.declarations().get::<ImportListUse>()?;
                let descriptor = module.descriptor();
                Some(service::MediaUse { id: descriptor.id, label: descriptor.plural, kind: uses.kind })
            })
            .collect();
        let lists = ImportLists::new(service::Parts {
            db: core.db().clone(),
            events: core.events().clone(),
            settings: core.settings().clone(),
            http: core.http().clone(),
            fs: core.fs().clone(),
            library: core.library().clone(),
            root_folders: core.root_folders().clone(),
            recycle: core.recycle_bin().clone(),
            gateway: core.service::<mediarr_metadata::Gateway>(),
            media,
        });
        core.commands().register(Arc::new(sync::SyncCommand(lists.clone())))?;
        core.scheduler().register(
            TaskDefinition::every(sync::COMMAND, sync::ROUND)
                .min(sync::ROUND)
                .max(std::time::Duration::from_secs(7 * 24 * 3600)),
        )?;
        core.health().register(Arc::new(health::StatusCheck(lists.clone())));
        core.health().register(Arc::new(health::RootFolderCheck(lists.clone())));
        core.housekeeping().register(Arc::new(tasks::OrphanedItemsJob(core.db().clone())));
        core.housekeeping().register(Arc::new(tasks::FutureStatusJob(core.db().clone())));
        core.provide(Arc::new(lists));
        Ok(())
    }
}
