//! Maintenance rules.
//!
//! - stalled-download rules look at the queue: no progress, no seeds or peers, stuck fetching
//!   metadata, too slow, or a failed import; they remove from the client, blocklist, search
//!   again and notify;
//! - cleanup rules look at the library: age, who watched what on the media servers, size,
//!   quality, rating, who requested it, tags; they unmonitor, delete files into the recycle
//!   bin, delete the title, take it out of the media servers' collections and notify.
//!
//! Every rule has a schedule, filters, exclusions and a grace period, and starts as a dry run.
//! A dry run keeps a report of what it would do; a real run keeps its history. With safe mode
//! on, rules that delete only do dry runs. Files are deleted through the import pipeline and
//! the recycle bin, and so through the file-system gate.

use std::sync::Arc;
use std::time::Duration;

use mediarr_core::Extension;
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::housekeeping::HousekeepingJob;
use mediarr_core::scheduler::TaskDefinition;
use mediarr_db::sea_orm_migration::MigrationTrait;

pub mod cleanup;
pub mod clock;
pub mod entity;
pub mod migrations;
pub mod model;
pub mod service;
pub mod stalled;

pub use service::Maintenance;

#[derive(Debug, Default, Clone, Copy)]
pub struct MaintenanceExtension;

/// The maintenance rules, to be handed to the core when it opens. They come after the
/// downloads, the media servers, the import pipeline, the users and the media modules they
/// act through.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(MaintenanceExtension)
}

#[async_trait::async_trait]
impl Extension for MaintenanceExtension {
    fn name(&self) -> &'static str {
        "maintenance"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        core.settings().register::<clock::ClockCheckSettings>();
        core.health().register(Arc::new(clock::ClockCheck(core.clone())));
        let maintenance = Maintenance::new(core.clone());
        core.housekeeping().register(Arc::new(OldRunsJob(maintenance.clone())));
        core.commands().register(Arc::new(RulesCommand(maintenance.clone())))?;
        core.scheduler().register(
            TaskDefinition::every(service::COMMAND, Duration::from_secs(5 * 60))
                .min(Duration::from_secs(60))
                .max(Duration::from_secs(3600)),
        )?;
        core.provide(Arc::new(maintenance));
        Ok(())
    }
}

/// Removes old reports of runs with the daily housekeeping.
#[derive(Debug)]
pub struct OldRunsJob(pub Maintenance);

#[async_trait::async_trait]
impl HousekeepingJob for OldRunsJob {
    fn name(&self) -> &'static str {
        "maintenance runs"
    }

    async fn run(&self) -> Result<String, String> {
        let removed = self.0.trim_runs().await.map_err(|error| error.to_string())?;
        Ok(format!("removed {removed} old runs"))
    }
}

/// Looks at the queue's downloads and runs the rules whose time has come.
#[derive(Debug)]
pub struct RulesCommand(pub Maintenance);

#[async_trait::async_trait]
impl CommandHandler for RulesCommand {
    fn name(&self) -> &'static str {
        service::COMMAND
    }

    fn label(&self) -> String {
        "Maintenance rules".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    /// A rule that goes by what was watched reads the media servers first.
    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        self.0.tick_for(Some(ctx)).await.map(Some).map_err(|error| error.to_string())
    }
}
