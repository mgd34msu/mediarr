//! The metadata gateway.
//!
//! Everything Mediarr knows about films, series and music from outside comes through here,
//! from the public providers themselves and with the user's own accounts: TMDB, TheTVDB,
//! TVmaze, MusicBrainz, the Cover Art Archive, fanart.tv, TheXEM and the Anime-Lists
//! project. No server of the Servarr projects is involved, and the outbound HTTP gate
//! refuses their hosts whatever asks.
//!
//! - [`provider`] is the interface a provider is plugged in through, one small trait per
//!   ability;
//! - [`needs`] is how a media type says what metadata it wants, so that the gateway never
//!   has to know a media type by name;
//! - [`model`] holds the shapes metadata is handed around in;
//! - [`fetch`] reads from a provider through the cache and within its rate limit
//!   ([`limiter`]), and keeps the user's keys out of everything that is written;
//! - [`cache`] is the persistent cache with its lifetimes;
//! - [`gateway`] asks the providers of a media type in the user's order and falls back
//!   from one to the next; [`merge`] says how their answers become one;
//! - [`images`] keeps pictures in the data directory and resizes them;
//! - [`health`] and [`tasks`] are what the gateway adds to the health page, the commands
//!   and the housekeeping.
//!
//! The application gets all of it as one [`mediarr_core::Extension`]: [`extension`]. The
//! gateway itself is then found in the core, under its type.

pub mod cache;
pub mod discover;
pub mod entity;
pub mod error;
pub mod fetch;
pub mod gateway;
pub mod health;
pub mod images;
pub mod limiter;
pub mod merge;
pub mod migrations;
pub mod mirror;
pub mod model;
pub mod needs;
mod pending;
pub mod provider;
pub mod providers;
pub mod settings;
pub mod tasks;

use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Extension;
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm_migration::MigrationTrait;
use mediarr_http::{GuardError, Policy, WebContent};

pub use error::{Error, Result};
pub use gateway::{Gateway, MediaType, Parts};
pub use needs::{Kind, Needs};

/// Registers the hosts of `providers` with the outbound HTTP gate as web content: read
/// only, each under its path, and the one path a provider may be posted to.
pub fn register_hosts(
    policy: &mut Policy,
    providers: &[Arc<dyn provider::Provider>],
) -> std::result::Result<(), GuardError> {
    for provider in providers {
        let info = provider.info();
        for host in info.hosts {
            let mut content = WebContent::host(host.name);
            if host.subdomains {
                content = content.and_subdomains();
            }
            if !host.path.is_empty() {
                content = content.under(host.path);
            }
            if let Some(login) = host.login {
                content = content.login(login);
            }
            policy.allow_web_content(info.id, content)?;
        }
    }
    Ok(())
}

/// The hosts of every provider that ships, registered as web content.
pub fn hosts() -> std::result::Result<Policy, GuardError> {
    let mut policy = Policy::new();
    register_hosts(&mut policy, &providers::all())?;
    Ok(policy)
}

/// The gateway as a part of the application.
#[derive(Debug, Default, Clone, Copy)]
pub struct Metadata;

/// The gateway, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(Metadata)
}

#[async_trait::async_trait]
impl Extension for Metadata {
    fn name(&self) -> &'static str {
        "metadata"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        // Only what a media type declared is known about it here.
        let media = core
            .media_types()
            .modules()
            .filter_map(|module| {
                let needs = module.declarations().get::<Needs>()?;
                let descriptor = module.descriptor();
                Some(MediaType {
                    id: descriptor.id,
                    plural: descriptor.title_plural,
                    needs: (*needs).clone(),
                })
            })
            .collect();
        let gateway = Gateway::open(Parts {
            db: core.db().clone(),
            fs: core.fs().clone(),
            http: core.http().clone(),
            events: core.events().clone(),
            settings: core.settings().clone(),
            media,
            providers: providers::all(),
        })
        .await
        .map_err(|error| mediarr_core::Error::Internal(error.to_string()))?;
        core.commands().register(Arc::new(tasks::RefreshCommand(gateway.clone())))?;
        core.commands().register(Arc::new(tasks::PurgeCommand(gateway.clone())))?;
        core.settings().register::<mirror::CopySettings>();
        core.commands().register(Arc::new(mirror::SyncCommand(gateway.clone())))?;
        // The copies are updated daily. The update also runs at every start, so that a fill a
        // restart stopped goes on at once.
        core.scheduler().register(
            TaskDefinition::every(mirror::SYNC, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(3600))
                .at_start(),
        )?;
        mirror::follow_settings(core);
        core.health().register(Arc::new(mirror::CopyBehindCheck(gateway.clone())));
        core.housekeeping().register(Arc::new(tasks::CacheJob(gateway.clone())));
        // Answers past their time that were used lately are asked for again in the background,
        // so that what the library shows stays current and is there when a provider cannot be
        // reached.
        core.scheduler().register(
            TaskDefinition::every(tasks::REFRESH, Duration::from_secs(12 * 3600))
                .min(Duration::from_secs(3600)),
        )?;
        core.health().register(Arc::new(health::KeyRejectedCheck(gateway.clone())));
        core.health().register(Arc::new(health::NoUsableProviderCheck(gateway.clone())));
        core.health().register(Arc::new(health::SeriesWithoutKeyCheck(gateway.clone())));
        core.health().register(Arc::new(health::PictureRoomCheck(gateway.clone())));
        core.health().register(Arc::new(health::ContactMissingCheck(gateway.clone())));
        core.provide(gateway);
        Ok(())
    }
}
