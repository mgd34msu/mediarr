//! The commands that sync the media servers, and what follows imports to have the servers
//! look at the new files.

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::events::{EventBus, Received};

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

/// The folders the files of an import went to, from the event the downloads announce.
fn imported_folders(body: &serde_json::Value) -> Vec<String> {
    let mut folders: Vec<String> = body
        .get("files")
        .and_then(serde_json::Value::as_array)
        .into_iter()
        .flatten()
        .filter(|file| file.get("imported").and_then(serde_json::Value::as_bool) == Some(true))
        .filter_map(|file| file.get("destination").and_then(serde_json::Value::as_str))
        .filter_map(|destination| {
            let normal = destination.replace('\\', "/");
            normal.rsplit_once('/').map(|(folder, _)| folder.to_string())
        })
        .collect();
    folders.sort();
    folders.dedup();
    folders
}

/// Has the media servers look at the folders of every import, for as long as the process runs.
pub fn follow_imports(servers: MediaServers, events: &EventBus) {
    let mut subscription = events.subscribe();
    let standing = events.clone();
    tokio::spawn(async move {
        loop {
            match subscription.recv().await {
                Received::Event(event) if event.resource == "downloadImported" => {
                    if standing.restart_required().is_some() {
                        continue;
                    }
                    let folders = imported_folders(&event.body);
                    if folders.is_empty() {
                        continue;
                    }
                    let result = servers.scan_paths(&folders).await;
                    for name in &result.scanned {
                        tracing::info!(server = %name, folders = ?folders, "media server asked to look at imported files");
                    }
                    for reason in &result.skipped {
                        tracing::debug!(%reason, "media server not asked to look at imported files");
                    }
                }
                Received::Event(_) | Received::Skipped(_) => {}
                Received::Closed => return,
            }
        }
    });
}
