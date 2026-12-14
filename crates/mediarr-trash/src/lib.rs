//! TRaSH guide sync.
//!
//! - [`guide`] reads the guide's JSON: custom formats with their scores, format groups,
//!   quality profiles, quality size presets and naming presets;
//! - [`source`] gets it from GitHub (commit first, tarball only when it changed) or from the
//!   copy bundled into the binary;
//! - [`plan`] compares what the user picked with what Mediarr has, value by value;
//! - [`service::Trash`] keeps the picks, pinned values, links and history, previews and
//!   applies syncs, and runs the scheduled sync.
//!
//! Formats and profiles the sync manages stay linked to the guide's by trash id, so renaming
//! them in Mediarr does not unlink them. The service is put into the core under its type.

use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Extension;
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm_migration::MigrationTrait;
use mediarr_http::{GuardError, Policy, WebContent};

pub mod entity;
pub mod guide;
pub mod migrations;
pub mod model;
pub mod plan;
pub mod service;
pub mod source;

pub use service::Trash;

/// GitHub, where the guide is read from, for the outbound gate: only paths of the guide's
/// repository are reachable, and only to be read.
pub fn hosts() -> std::result::Result<Policy, GuardError> {
    let mut policy = Policy::new();
    let repo = format!("/{}", source::OWNER_REPO);
    policy.allow_web_content(
        "TRaSH Guides commits",
        WebContent::host("api.github.com").under(&format!("/repos{repo}/commits")),
    )?;
    policy
        .allow_web_content("TRaSH Guides tarballs", WebContent::host("codeload.github.com").under(&repo))?;
    Ok(policy)
}

#[derive(Debug, Default, Clone, Copy)]
pub struct TrashExtension;

/// The guide sync, to be handed to the core when it opens. It comes after the release
/// pipeline, whose formats, profiles, sizes and naming it writes.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(TrashExtension)
}

#[async_trait::async_trait]
impl Extension for TrashExtension {
    fn name(&self) -> &'static str {
        "trash"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        let releases = core.service::<mediarr_releases::service::Releases>().ok_or_else(|| {
            mediarr_core::Error::Internal(
                "the release pipeline must be attached before the guide sync".into(),
            )
        })?;
        core.settings().register::<model::TrashSettings>();
        let trash = Trash::new(service::Parts {
            db: core.db().clone(),
            http: core.http().clone(),
            events: core.events().clone(),
            settings: core.settings().clone(),
            scheduler: core.scheduler().clone(),
            releases,
        });
        core.commands().register(Arc::new(SyncCommand(trash.clone())))?;
        core.scheduler().register(
            TaskDefinition::every(service::COMMAND, Duration::from_secs(24 * 3600))
                .min(Duration::from_secs(3600))
                .max(Duration::from_secs(30 * 24 * 3600)),
        )?;
        core.provide(Arc::new(trash));
        Ok(())
    }
}

/// The scheduled sync: reads the guide again and previews, or applies with auto-apply on.
#[derive(Debug)]
pub struct SyncCommand(pub Trash);

#[async_trait::async_trait]
impl CommandHandler for SyncCommand {
    fn name(&self) -> &'static str {
        service::COMMAND
    }

    fn label(&self) -> String {
        "TRaSH guide sync".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        self.0.scheduled().await.map(Some).map_err(|error| error.to_string())
    }
}
