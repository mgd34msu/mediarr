//! The commands that sync the media servers, and what follows imports to have the servers
//! look at the new files.

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};

use crate::service::MediaServers;

/// Reads everything the media servers have.
pub const FULL_SYNC: &str = "MediaServerFullSync";
/// Reads what was added to the media servers since the last sync.
pub const RECENT_SYNC: &str = "MediaServerRecentSync";

#[derive(Debug)]
pub struct SyncCommand {
    pub servers: MediaServers,
    pub recent: bool,
}

#[async_trait::async_trait]
impl CommandHandler for SyncCommand {
    fn name(&self) -> &'static str {
        if self.recent { RECENT_SYNC } else { FULL_SYNC }
    }

    fn label(&self) -> String {
        if self.recent { "Media servers: recently added".into() } else { "Media servers: full sync".into() }
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        !self.recent
    }

    /// Somebody waits for the sync of one server they asked for.
    fn long_run(&self, body: &serde_json::Value) -> bool {
        self.long_running() && body.get("serverId").is_none_or(serde_json::Value::is_null)
    }

    fn validate(&self, body: &serde_json::Value) -> Result<(), String> {
        match body.get("serverId") {
            None | Some(serde_json::Value::Null) => Ok(()),
            Some(value) if value.as_i64().is_some() => Ok(()),
            Some(_) => Err("serverId is the id of a media server".into()),
        }
    }

    async fn run(&self, _ctx: &CommandContext, body: serde_json::Value) -> Result<Option<String>, String> {
        let only = body.get("serverId").and_then(serde_json::Value::as_i64);
        let result = self.servers.sync(self.recent, only).await.map_err(|error| error.to_string())?;
        if result.servers == 0 {
            return Ok(Some("No media server is set up".into()));
        }
        let summary = format!(
            "{} {} from {} {} of {} {}",
            result.items,
            if result.items == 1 { "item" } else { "items" },
            result.libraries,
            if result.libraries == 1 { "library" } else { "libraries" },
            result.servers,
            if result.servers == 1 { "server" } else { "servers" },
        );
        if result.failures.is_empty() {
            Ok(Some(summary))
        } else {
            Err(format!("{summary}; failed: {}", result.failures.join("; ")))
        }
    }
}
