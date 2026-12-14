//! Encrypting the tokens that were stored before tokens were encrypted at rest (see
//! `mediarr_core::tokens`): those of the media servers and the Plex tokens of users. It runs
//! once by itself at start-up unless the settings turn that off, and on demand. Every run is
//! recorded in the settings: that it was attempted, whether it went through, and when
//! (Bazarr's Plex `migration_attempted`, `migration_successful` and `migration_timestamp`).

use chrono::Utc;
use mediarr_core::Core;
use mediarr_core::tokens::TokenEncryptionSettings;
use mediarr_mediaservers::MediaServers;
use mediarr_users::Users;

/// What a run of the token encryption did.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TokenEncryptionResult {
    /// Media server tokens that were encrypted now.
    pub media_servers: u64,
    /// Plex tokens of users that were encrypted now.
    pub users: u64,
    /// The record of runs, with this one in it.
    pub record: TokenEncryptionSettings,
}

/// Encrypts every token stored before encryption, and records the run.
pub async fn encrypt_stored(core: &Core) -> mediarr_core::Result<TokenEncryptionResult> {
    let mut record: TokenEncryptionSettings = core.settings().get();
    record.migration_attempted = true;
    record.migration_successful = false;
    record.migration_timestamp = Some(Utc::now());
    core.settings().set(&record).await?;
    let outcome = async {
        let media_servers = match core.service::<MediaServers>() {
            Some(servers) => servers.seal_stored_tokens().await.map_err(|e| e.to_string())?,
            None => 0,
        };
        let users = match core.service::<Users>() {
            Some(users) => users.seal_stored_plex_tokens().await.map_err(|e| e.to_string())?,
            None => 0,
        };
        Ok::<_, String>((media_servers as u64, users as u64))
    }
    .await;
    // The switch may have been changed meanwhile; only the record is this run's.
    let mut stored: TokenEncryptionSettings = core.settings().get();
    stored.migration_attempted = true;
    stored.migration_successful = outcome.is_ok();
    stored.migration_timestamp = Some(Utc::now());
    core.settings().set(&stored).await?;
    match outcome {
        Ok((media_servers, users)) => {
            if media_servers + users > 0 {
                tracing::info!(media_servers, users, "encrypted the tokens stored before encryption");
            }
            Ok(TokenEncryptionResult { media_servers, users, record: stored })
        }
        Err(message) => {
            tracing::warn!(error = %message, "the tokens stored before encryption could not be encrypted");
            Err(mediarr_core::Error::Internal(format!("the stored tokens could not be encrypted: {message}")))
        }
    }
}

/// At start-up: encrypts the tokens stored before encryption, once, unless the settings say
/// not to. Runs in the background; the outcome is logged and recorded.
pub fn encrypt_at_start(core: &Core) {
    let record: TokenEncryptionSettings = core.settings().get();
    if record.disable_auto_migration {
        if !record.migration_attempted {
            tracing::info!(
                "tokens stored before encryption are not encrypted at start-up: the settings turn that off"
            );
        }
        return;
    }
    if record.migration_attempted {
        return;
    }
    let core = core.clone();
    tokio::spawn(async move {
        // The outcome is logged and recorded by the run itself.
        let _ = encrypt_stored(&core).await;
    });
}
