//! The commands and the housekeeping job of the cache.

use std::sync::Arc;

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::housekeeping::HousekeepingJob;
use serde::{Deserialize, Serialize};

use crate::cache::{Class, Selection};
use crate::gateway::Gateway;

pub const REFRESH: &str = "RefreshMetadataCache";
pub const PURGE: &str = "PurgeMetadataCache";

/// What to refresh.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RefreshRequest {
    /// Only the answers of this provider; of every provider when left out.
    #[serde(default)]
    #[schema(required = false)]
    pub provider: Option<String>,
    /// Also the answers that are still within their time; only the ones past it when false.
    #[serde(default)]
    #[schema(required = false)]
    pub all: bool,
}

/// What to purge.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct PurgeRequest {
    /// Only the answers of this provider; of every provider when left out.
    #[serde(default)]
    #[schema(required = false)]
    pub provider: Option<String>,
    /// Only answers of this class; of every class when left out.
    #[serde(default)]
    #[schema(required = false)]
    pub class: Option<Class>,
    /// Only answers that are past their time.
    #[serde(default)]
    #[schema(required = false)]
    pub expired_only: bool,
    /// Also the pictures kept in the data directory.
    #[serde(default)]
    #[schema(required = false)]
    pub images: bool,
}

fn read<T: serde::de::DeserializeOwned + Default>(body: &serde_json::Value) -> Result<T, String> {
    if body.is_null() {
        return Ok(T::default());
    }
    serde_json::from_value(body.clone()).map_err(|error| error.to_string())
}

#[derive(Debug)]
pub struct RefreshCommand(pub Arc<Gateway>);

#[async_trait::async_trait]
impl CommandHandler for RefreshCommand {
    fn name(&self) -> &'static str {
        REFRESH
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Group("metadata-cache")
    }

    fn validate(&self, body: &serde_json::Value) -> Result<(), String> {
        let request: RefreshRequest = read(body)?;
        match request.provider {
            Some(provider) => self.0.provider(&provider).map(|_| ()).map_err(|error| error.to_string()),
            None => Ok(()),
        }
    }

    async fn run(&self, ctx: &CommandContext, body: serde_json::Value) -> Result<Option<String>, String> {
        let request: RefreshRequest = read(&body)?;
        let stop = || ctx.is_cancelled();
        let done = self
            .0
            .refresh(request.provider.as_deref(), request.all, &stop)
            .await
            .map_err(|e| e.to_string())?;
        Ok(Some(format!(
            "{} answers are current, {} are gone at their provider, {} could not be asked for",
            done.current, done.gone, done.failed
        )))
    }
}

#[derive(Debug)]
pub struct PurgeCommand(pub Arc<Gateway>);

#[async_trait::async_trait]
impl CommandHandler for PurgeCommand {
    fn name(&self) -> &'static str {
        PURGE
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Group("metadata-cache")
    }

    fn validate(&self, body: &serde_json::Value) -> Result<(), String> {
        let request: PurgeRequest = read(body)?;
        match request.provider {
            Some(provider) => self.0.provider(&provider).map(|_| ()).map_err(|error| error.to_string()),
            None => Ok(()),
        }
    }

    async fn run(&self, _ctx: &CommandContext, body: serde_json::Value) -> Result<Option<String>, String> {
        let request: PurgeRequest = read(&body)?;
        let selection = Selection {
            provider: request.provider,
            class: request.class,
            expired_only: request.expired_only,
        };
        let purged = self.0.purge(&selection, request.images).await.map_err(|error| error.to_string())?;
        Ok(Some(format!("removed {} cached answers and {} pictures", purged.answers, purged.images)))
    }
}

/// Prunes the cache with the daily housekeeping.
#[derive(Debug)]
pub struct CacheJob(pub Arc<Gateway>);

#[async_trait::async_trait]
impl HousekeepingJob for CacheJob {
    fn name(&self) -> &'static str {
        "metadata cache"
    }

    async fn run(&self) -> Result<String, String> {
        self.0.prune().await.map_err(|error| error.to_string())
    }
}
