//! Notifications: every target the upstream applications can tell about what happened
//! (messengers, mail, scripts, webhooks, media servers, Trakt), which events each is told,
//! how each has been doing, and the health of all of it.
//!
//! - [`targets`] has one kind per target, each with its settings ([`fields`]), the events it
//!   supports and its own way of telling
//! - [`message`] says what happened in words, [`net`] is how targets reach their services
//! - [`service::Notifications`] holds the stored notifications and hands announcements to
//!   those that want them
//! - [`health`] has the status check, the housekeeping and the announcing of health changes
//!
//! A media type tells how its titles are worded and found by declaring a [`NotificationUse`];
//! nothing here names a media type.

use std::sync::Arc;

use mediarr_core::Extension;
use mediarr_db::sea_orm_migration::MigrationTrait;

pub mod apprise;
pub mod entity;
pub mod error;
pub mod fields;
pub mod health;
pub mod message;
pub mod migrations;
pub mod model;
pub mod net;
pub mod pgp;
pub mod request;
pub mod service;
pub mod store;
pub mod targets;
pub mod types;
pub mod usage;
pub mod webpush;

pub use error::{Error, Result};
pub use service::Notifications;
pub use usage::{ItemNames, KodiLibrary, LinkTemplate, NotificationUse};

#[derive(Debug, Default, Clone, Copy)]
pub struct NotificationsExtension;

/// The notifications, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(NotificationsExtension)
}

#[async_trait::async_trait]
impl Extension for NotificationsExtension {
    fn name(&self) -> &'static str {
        "notifications"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        let uses: Vec<(String, NotificationUse)> = core
            .media_types()
            .modules()
            .filter_map(|module| {
                module.declarations().get::<NotificationUse>().map(|u| (module.descriptor().id, *u))
            })
            .collect();
        let config = core.config();
        let host =
            if config.bind.is_unspecified() { "localhost".to_string() } else { config.bind.to_string() };
        let host = if host.contains(':') { format!("[{host}]") } else { host };
        let app = model::AppInfo {
            name: "Mediarr".into(),
            version: env!("CARGO_PKG_VERSION").into(),
            application_url: format!("http://{host}:{}{}", config.port, config.url_base),
        };
        pgp::clear_keyrings(core.fs()).await;
        let vapid = webpush::Vapid::load_or_make(core.settings()).await.map_err(mediarr_core::Error::from)?;
        let ctx = model::Ctx {
            http: core.http().clone(),
            fs: core.fs().clone(),
            uses: Arc::new(uses),
            app,
            settings: core.settings().clone(),
            db: core.db().clone(),
            library: core.library().clone(),
            files: core.files().clone(),
            vapid: Arc::new(vapid),
        };
        let notifications =
            Notifications::new(service::Parts { db: core.db().clone(), events: core.events().clone(), ctx });
        core.housekeeping()
            .register(Arc::new(health::CleanupOrphanedNotificationStatus(notifications.clone())));
        core.housekeeping()
            .register(Arc::new(health::FixFutureNotificationStatusTimes(notifications.clone())));
        core.health().register(Arc::new(health::NotificationStatusCheck(notifications.clone())));
        core.health().register(Arc::new(health::SlackUrlCheck(notifications.clone())));
        core.health().register(Arc::new(health::PgpCheck(notifications.clone())));
        notifications.start();
        health::announce_health(core.health().clone(), core.events().clone(), notifications.started());
        core.provide(Arc::new(notifications));
        Ok(())
    }
}
