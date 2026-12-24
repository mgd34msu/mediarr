//! Migration from existing installs: Radarr, Sonarr, Lidarr, Prowlarr, Bazarr, Jellyseerr and
//! Overseerr, read over their HTTP API (GET requests only) or from a read-only copy of their
//! database, into this instance.
//!
//! Files are adopted where they are, never moved, renamed or downloaded again. Two installs
//! of one application become two versions of the same titles. What was imported is
//! remembered with what the install said, so that a later run brings over what is new or was
//! changed there, and leaves alone what was corrected or removed here meanwhile.
//! Every run, dry or real, leaves a reconciliation report.

pub mod apply;
pub mod ctx;
pub mod entity;
pub mod migrations;
pub mod model;
pub mod paths;
pub mod print;
pub mod report;
pub mod service;
pub mod source;
pub mod value;

use std::sync::Arc;

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::{Core, Extension};
use mediarr_db::sea_orm_migration::MigrationTrait;

use crate::model::RunRequest;

pub use service::{COMMAND, Migrator};

#[derive(Debug, Default, Clone, Copy)]
pub struct MigrateExtension;

pub fn extension() -> Arc<dyn Extension> {
    Arc::new(MigrateExtension)
}

#[async_trait::async_trait]
impl Extension for MigrateExtension {
    fn name(&self) -> &'static str {
        "migrate"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        migrations::all()
    }

    async fn attach(&self, core: &Core) -> mediarr_core::Result<()> {
        let migrator = Arc::new(Migrator::new(core.clone()));
        migrator.settle_interrupted().await?;
        core.commands().register(Arc::new(MigrateCommand(migrator.clone())))?;
        core.provide(migrator);
        Ok(())
    }
}

/// Runs a plan: reads every install of it and imports, or with `dryRun` only reports.
#[derive(Debug)]
pub struct MigrateCommand(pub Arc<Migrator>);

#[async_trait::async_trait]
impl CommandHandler for MigrateCommand {
    fn name(&self) -> &'static str {
        COMMAND
    }

    fn label(&self) -> String {
        "Import from existing installs".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    fn validate(&self, body: &serde_json::Value) -> Result<(), String> {
        match body.get("planId").and_then(serde_json::Value::as_str) {
            Some(id) if !id.is_empty() => Ok(()),
            _ => Err("the command needs the planId of a migration plan".into()),
        }
    }

    async fn run(&self, ctx: &CommandContext, body: serde_json::Value) -> Result<Option<String>, String> {
        let flag = |name: &str| body.get(name).and_then(serde_json::Value::as_bool).unwrap_or(false);
        let request = RunRequest {
            plan_id: body.get("planId").and_then(serde_json::Value::as_str).unwrap_or_default().to_string(),
            dry_run: flag("dryRun"),
            overwrite: flag("overwrite"),
        };
        ctx.progress(if request.dry_run { "Dry run of the import" } else { "Importing" }).await;
        let detail = self.0.execute(&request, Some(ctx.id)).await.map_err(|e| e.to_string())?;
        match detail.report.status.as_str() {
            "completed" => Ok(Some(detail.report.message)),
            _ => Err(detail.report.message),
        }
    }
}
