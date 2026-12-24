//! Commands, scheduled tasks, housekeeping and the follower of events.

use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::events::{EventBus, Received};
use mediarr_core::housekeeping::HousekeepingJob;

use crate::placement::albums_were_read;
use crate::service::Users;

pub const WATCHLIST_SYNC: &str = "PlexWatchlistSync";
pub const AVAILABILITY_SYNC: &str = "MediaRequestAvailability";
pub const KEYWORD_BLOCKS: &str = "BlocklistedKeywords";
pub const PLEX_TOKENS: &str = "PlexTokenRefresh";

/// Upstream's "Plex Refresh Token" job.
#[derive(Debug)]
pub struct PlexTokensCommand(pub Users);

#[async_trait::async_trait]
impl CommandHandler for PlexTokensCommand {
    fn name(&self) -> &'static str {
        PLEX_TOKENS
    }

    fn label(&self) -> String {
        "Plex token refresh".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let (good, failed) = self.0.refresh_plex_tokens().await.map_err(|e| e.to_string())?;
        let summary = format!("{good} Plex tokens refreshed");
        if failed.is_empty() {
            Ok(Some(summary))
        } else {
            Err(format!("{summary}; failed: {}", failed.join("; ")))
        }
    }
}

/// Upstream's "Process Blocklisted Tags" job.
#[derive(Debug)]
pub struct KeywordBlocksCommand(pub Users);

#[async_trait::async_trait]
impl CommandHandler for KeywordBlocksCommand {
    fn name(&self) -> &'static str {
        KEYWORD_BLOCKS
    }

    fn label(&self) -> String {
        "Blocklisted keywords".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let done = self.0.block_keywords().await.map_err(|e| e.to_string())?;
        let summary = format!("{} titles put on the blocklist, {} taken off", done.added, done.removed);
        if done.failures.is_empty() {
            Ok(Some(summary))
        } else {
            Err(format!("{summary}; failed: {}", done.failures.join("; ")))
        }
    }
}

#[derive(Debug)]
pub struct WatchlistCommand(pub Users);

#[async_trait::async_trait]
impl CommandHandler for WatchlistCommand {
    fn name(&self) -> &'static str {
        WATCHLIST_SYNC
    }

    fn label(&self) -> String {
        "Plex watchlist sync".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let result = self.0.sync_watchlists().await.map_err(|e| e.to_string())?;
        let summary =
            format!("{} watchlists, {} titles, {} requested", result.users, result.entries, result.requested);
        if result.failures.is_empty() {
            Ok(Some(summary))
        } else {
            Err(format!("{summary}; failed: {}", result.failures.join("; ")))
        }
    }
}

#[derive(Debug)]
pub struct AvailabilityCommand(pub Users);

#[async_trait::async_trait]
impl CommandHandler for AvailabilityCommand {
    fn name(&self) -> &'static str {
        AVAILABILITY_SYNC
    }

    fn label(&self) -> String {
        "Request availability".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    // Imports and the media servers tell of what arrives at once, so this one can wait for others.
    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        let stop = || ctx.is_cancelled();
        let looked = self.0.refresh_availability(&stop).await.map_err(|e| e.to_string())?;
        // For albums whose tracks came while nobody was listening.
        self.0.search_read_albums(&stop).await.map_err(|e| e.to_string())?;
        self.0.name_titles(&stop).await.map_err(|e| e.to_string())?;
        let changed = looked.changed;
        let mut said = format!("{changed} {} changed", if changed == 1 { "request" } else { "requests" });
        if looked.done < looked.all {
            said.push_str(&format!(", stopped after {} of {}", looked.done, looked.all));
        }
        Ok(Some(said))
    }
}

/// Removes ended sessions and the requests the settings no longer keep, and leaves one owner.
#[derive(Debug)]
pub struct Cleanup(pub Users);

#[async_trait::async_trait]
impl HousekeepingJob for Cleanup {
    fn name(&self) -> &'static str {
        "Sessions, old requests and additional owners"
    }

    async fn run(&self) -> Result<String, String> {
        let sessions = self.0.prune_sessions().await.map_err(|e| e.to_string())?;
        let requests = self.0.prune_requests().await.map_err(|e| e.to_string())?;
        let resets = self.0.prune_password_resets().await.map_err(|e| e.to_string())?;
        let owners = self.0.demote_additional_owners().await.map_err(|e| e.to_string())?;
        Ok(format!(
            "{sessions} ended sessions, {requests} old requests and {resets} expired password resets removed, {owners} additional owners made administrators"
        ))
    }
}

/// Follows imports and media server syncs, for the status of requests, and the refreshes that
/// tell the tracks of requested albums, for the search that waits for them.
pub fn follow(users: Users, events: &EventBus) {
    let mut subscription = events.subscribe();
    tokio::spawn(async move {
        loop {
            match subscription.recv().await {
                Received::Event(event) if event.resource == "downloadImported" => {
                    let Some(title_id) = event.body.get("titleId").and_then(serde_json::Value::as_i64) else {
                        continue;
                    };
                    if let Err(error) = users.imported(title_id).await {
                        tracing::warn!(title = title_id, %error, "requests of an imported title could not be updated");
                    }
                }
                Received::Event(event) if event.resource == "mediaServerItem" => {
                    if let Err(error) = users.refresh_waiting().await {
                        tracing::warn!(%error, "the availability of requests could not be updated");
                    }
                }
                Received::Event(event) if event.resource == "command" && albums_were_read(&event.body) => {
                    if let Err(error) = users.search_read_albums(&|| false).await {
                        tracing::warn!(%error, "requested albums could not be searched for");
                    }
                }
                Received::Event(_) | Received::Skipped(_) => {}
                Received::Closed => return,
            }
        }
    });
}
