//! Encryption at rest of the tokens Mediarr keeps to reach other services in someone's name:
//! the tokens and API keys of the media servers (which the subtitles' Plex features use too),
//! and the Plex tokens of the users who sign in with Plex. This is Bazarr's Plex token
//! encryption (`plex.encryption_key` and the migration settings beside it), made to hold for
//! every such token.
//!
//! Tokens are sealed with AES-256-GCM under a key kept in the data directory, in
//! [`KEY_FILE`], made the first time a token is sealed or opened and readable by the owner
//! only. A sealed token is [`PREFIX`] followed by the base64 of the 12-byte nonce, the
//! ciphertext and the tag. A stored value without the prefix is a token kept before
//! encryption: it is read as it is, and sealed by the migration ([`TokenEncryptionSettings`]).
//!
//! Backups hold the database but never the key, so a backup gives none of the tokens away.
//! Restored where the key is not, the tokens cannot be read and are entered again.

use std::path::PathBuf;
use std::sync::Arc;

use aws_lc_rs::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use chrono::{DateTime, Utc};
use mediarr_fs::Fs;
use serde::{Deserialize, Serialize};
use tokio::sync::OnceCell;
use utoipa::ToSchema;

use crate::settings::Section;
use crate::{Error, Result};

/// The file in the data directory that holds the key, as base64.
pub const KEY_FILE: &str = "token.key";
/// What a sealed token starts with.
pub const PREFIX: &str = "enc:v1:";
/// Bytes in an AES-256 key.
const KEY_LEN: usize = 32;

/// Seals and opens stored tokens. Clones share the key.
#[derive(Clone)]
pub struct TokenCipher {
    fs: Fs,
    key: Arc<OnceCell<LessSafeKey>>,
}

impl std::fmt::Debug for TokenCipher {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("TokenCipher").field("key_file", &self.key_path()).finish_non_exhaustive()
    }
}

fn unreadable() -> Error {
    Error::Invalid(format!(
        "a stored token could not be decrypted: it was encrypted with another key than the one in \
         {KEY_FILE} in the data directory; enter the token again"
    ))
}

impl TokenCipher {
    pub fn new(fs: Fs) -> Self {
        Self { fs, key: Arc::new(OnceCell::new()) }
    }

    /// Whether a stored value is a sealed token.
    pub fn is_sealed(stored: &str) -> bool {
        stored.starts_with(PREFIX)
    }

    /// Where the key is kept.
    pub fn key_path(&self) -> PathBuf {
        self.fs.app_data().join(KEY_FILE)
    }

    async fn key(&self) -> Result<&LessSafeKey> {
        self.key
            .get_or_try_init(|| async {
                let bytes = self.load_or_make().await?;
                let unbound = UnboundKey::new(&AES_256_GCM, &bytes)
                    .map_err(|_| Error::Internal(format!("the key in {KEY_FILE} cannot be used")))?;
                Ok::<_, Error>(LessSafeKey::new(unbound))
            })
            .await
    }

    /// Reads the key, or makes one and keeps it when there is none yet. An empty file (left by
    /// a write that was cut short, before anything was sealed with it) counts as none.
    async fn load_or_make(&self) -> Result<[u8; KEY_LEN]> {
        let path = self.key_path();
        let exists = match self.fs.read_to_string(&path).await {
            Ok(text) if !text.trim().is_empty() => {
                let bytes = STANDARD
                    .decode(text.trim())
                    .map_err(|_| Error::Internal(format!("{} does not hold a key", path.display())))?;
                return <[u8; KEY_LEN]>::try_from(bytes.as_slice())
                    .map_err(|_| Error::Internal(format!("{} does not hold a 256-bit key", path.display())));
            }
            Ok(_) => true,
            Err(error) if error.io_kind() == Some(std::io::ErrorKind::NotFound) => false,
            Err(error) => return Err(error.into()),
        };
        let mut key = [0u8; KEY_LEN];
        aws_lc_rs::rand::fill(&mut key)
            .map_err(|_| Error::Internal("no randomness from the system for the token key".into()))?;
        if !exists {
            // Made empty first, so that it is private before the key is in it.
            drop(self.fs.create_new(&path).await?);
        }
        self.fs.set_mode(&path, 0o600).await?;
        self.fs.write(&path, format!("{}\n", STANDARD.encode(key))).await?;
        tracing::info!(file = %path.display(), "made the key stored tokens are encrypted with");
        Ok(key)
    }

    /// Seals a token for storing. An empty value and one that is sealed already stay as they
    /// are.
    pub async fn seal(&self, token: &str) -> Result<String> {
        if token.is_empty() || Self::is_sealed(token) {
            return Ok(token.to_string());
        }
        let key = self.key().await?;
        let mut nonce = [0u8; NONCE_LEN];
        aws_lc_rs::rand::fill(&mut nonce)
            .map_err(|_| Error::Internal("no randomness from the system for a token".into()))?;
        let mut data = token.as_bytes().to_vec();
        key.seal_in_place_append_tag(
            Nonce::assume_unique_for_key(nonce),
            Aad::from(PREFIX.as_bytes()),
            &mut data,
        )
        .map_err(|_| Error::Internal("a token could not be encrypted".into()))?;
        let mut out = nonce.to_vec();
        out.extend_from_slice(&data);
        Ok(format!("{PREFIX}{}", STANDARD.encode(out)))
    }

    /// Seals an optional token.
    pub async fn seal_optional(&self, token: Option<&str>) -> Result<Option<String>> {
        match token {
            Some(token) => Ok(Some(self.seal(token).await?)),
            None => Ok(None),
        }
    }

    /// The token a stored value holds. A value stored before encryption is given as it is.
    pub async fn open(&self, stored: &str) -> Result<String> {
        let Some(body) = stored.strip_prefix(PREFIX) else {
            return Ok(stored.to_string());
        };
        let bytes = STANDARD.decode(body).map_err(|_| unreadable())?;
        if bytes.len() < NONCE_LEN + AES_256_GCM.tag_len() {
            return Err(unreadable());
        }
        let key = self.key().await?;
        let (nonce, sealed) = bytes.split_at(NONCE_LEN);
        let nonce = Nonce::try_assume_unique_for_key(nonce).map_err(|_| unreadable())?;
        let mut sealed = sealed.to_vec();
        let plain =
            key.open_in_place(nonce, Aad::from(PREFIX.as_bytes()), &mut sealed).map_err(|_| unreadable())?;
        String::from_utf8(plain.to_vec()).map_err(|_| unreadable())
    }

    /// Opens an optional stored token.
    pub async fn open_optional(&self, stored: Option<&str>) -> Result<Option<String>> {
        match stored {
            Some(stored) => Ok(Some(self.open(stored).await?)),
            None => Ok(None),
        }
    }
}

/// The encryption of tokens stored before encryption: done once by itself at start-up, unless
/// that is turned off, and on demand (Bazarr's Plex migration settings).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct TokenEncryptionSettings {
    /// Do not encrypt the tokens stored before encryption at start-up; they are then
    /// encrypted only on demand, and each when it is saved again.
    pub disable_auto_migration: bool,
    /// The tokens stored before encryption were set to be encrypted at least once.
    pub migration_attempted: bool,
    /// The last time they were, it went through.
    pub migration_successful: bool,
    /// When that was.
    pub migration_timestamp: Option<DateTime<Utc>>,
}

impl Section for TokenEncryptionSettings {
    const KEY: &'static str = "tokenEncryption";
}
