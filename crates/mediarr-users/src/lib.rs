//! Users and requests.
//!
//! - [`auth`]: who a request comes from (API key, session, Basic, a trusted proxy's header),
//!   the first owner, and signing in with a password, Plex, Jellyfin or Emby
//! - [`accounts`]: managing users, their permissions, settings and quotas, and importing them
//!   from the media servers
//! - [`requests`] and [`placement`]: the request workflow, from asking to approval, into the
//!   library as the version asked for, and on to available
//! - [`issues`]: problems reported with what is available
//! - [`linked`]: linked Plex, Jellyfin and Emby accounts, Quick Connect, password resets
//! - [`discover`]: the metadata gateway's lists with the marks of what is requested and
//!   available, and the request page of a title
//! - [`watchlist`]: watchlists, and requests made from Plex watchlists
//! - [`notify`]: the notifications raised on the event bus
//!
//! The service is put into the core as [`Users`].

use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Extension;
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm_migration::MigrationTrait;

pub mod accounts;
pub mod auth;
pub mod blocklists;
pub mod crypto;
pub mod discover;
pub mod entity;
pub mod error;
pub mod issues;
pub mod linked;
pub mod marks;
pub mod media;
pub mod migrations;
pub mod model;
pub mod notify;
pub mod oidc;
pub mod permissions;
pub mod placement;
pub mod requests;
pub mod service;
pub mod settings;
pub mod tasks;
pub mod tautulli;
pub mod watchlist;

pub use error::{Error, Result};
pub use service::{Identity, Users};

#[derive(Debug, Default, Clone, Copy)]
pub struct UsersExtension;

pub fn extension() -> Arc<dyn Extension> {
    Arc::new(UsersExtension)
}

#[async_trait::async_trait]
impl Extension for UsersExtension {
    fn name(&self) -> &'static str {
        "users"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        core.settings().register::<settings::AuthSettings>();
        core.settings().register::<settings::AuthSecrets>();
        core.settings().register::<settings::MediaRequestSettings>();
        let users = Users::new(core.clone());
        users.ensure_sliders().await.map_err(|e| mediarr_core::Error::Internal(e.to_string()))?;
        core.commands().register(Arc::new(tasks::WatchlistCommand(users.clone())))?;
        core.commands().register(Arc::new(tasks::AvailabilityCommand(users.clone())))?;
        core.commands().register(Arc::new(tasks::KeywordBlocksCommand(users.clone())))?;
        core.commands().register(Arc::new(tasks::PlexTokensCommand(users.clone())))?;
        core.scheduler().register(
            TaskDefinition::every(tasks::PLEX_TOKENS, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(3600))
                .max(Duration::from_secs(7 * 24 * 3600)),
        )?;
        core.scheduler().register(
            TaskDefinition::every(tasks::WATCHLIST_SYNC, Duration::from_secs(20 * 60))
                .min(Duration::from_secs(5 * 60))
                .max(Duration::from_secs(24 * 3600)),
        )?;
        core.scheduler().register(
            TaskDefinition::every(tasks::AVAILABILITY_SYNC, Duration::from_secs(30 * 60))
                .min(Duration::from_secs(5 * 60))
                .max(Duration::from_secs(24 * 3600)),
        )?;
        core.scheduler().register(
            TaskDefinition::every(tasks::KEYWORD_BLOCKS, Duration::from_secs(7 * 24 * 3600))
                .min(Duration::from_secs(3600))
                .max(Duration::from_secs(30 * 24 * 3600)),
        )?;
        core.housekeeping().register(Arc::new(tasks::Cleanup(users.clone())));
        core.health().register(Arc::new(AllowedHostsCheck(core.clone())));
        core.health().register(Arc::new(oidc::OidcConfigurationCheck(users.clone())));
        tasks::follow(users.clone(), core.events());
        core.provide(Arc::new(users));
        Ok(())
    }
}

/// Any host name is accepted while sign-in can be skipped: a page on another site can reach
/// Mediarr through a name that points at it (upstream's AllowedHostsCheck).
struct AllowedHostsCheck(mediarr_core::Core);

#[async_trait::async_trait]
impl mediarr_core::health::HealthCheck for AllowedHostsCheck {
    fn name(&self) -> &'static str {
        "AllowedHostsCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings/auth"]
    }

    async fn check(&self) -> Vec<mediarr_core::health::HealthIssue> {
        if !self.0.config().allowed_hosts.iter().any(|h| h == "*") {
            return Vec::new();
        }
        let auth = self.0.settings().get::<settings::AuthSettings>();
        if auth.method != settings::AuthMethod::None && auth.required == settings::AuthRequired::Enabled {
            return Vec::new();
        }
        vec![mediarr_core::health::HealthIssue::new(
            mediarr_core::health::Level::Warning,
            "Allowed hosts is *, so requests for any host name are accepted, while signing in can be skipped. Name the host names Mediarr is reached by in the configuration file, or require signing in.",
        )]
    }
}
