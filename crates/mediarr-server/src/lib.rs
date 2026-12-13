//! Mediarr HTTP server: JSON API under `/api/v1` and the embedded web interface.

pub mod api;
pub mod assets;
pub mod settings;

use std::sync::Arc;

use axum::Router;
use chrono::{DateTime, Utc};
use mediarr_fs::Fs;
use mediarr_http::HttpClient;

pub use settings::Settings;

/// State shared by all request handlers.
#[derive(Debug, Clone)]
pub struct AppState {
    inner: Arc<Inner>,
}

#[derive(Debug)]
struct Inner {
    settings: Settings,
    fs: Fs,
    http: HttpClient,
    started_at: DateTime<Utc>,
}

/// Name of the file in the data directory that keeps safe mode on, whatever the command line
/// says. It is written when data from real installs is imported; only removing the file by
/// hand turns safe mode off for that data directory.
pub const SAFE_MODE_MARKER: &str = "safe-mode";

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the data directory {0} is a filesystem root; choose a directory of its own")]
    DataDirIsRoot(String),
    #[error(transparent)]
    Http(#[from] mediarr_http::Error),
}

impl AppState {
    /// Builds the application state. The filesystem gate and the outbound HTTP client are
    /// created here, once, from the same safe mode setting; everything that touches the disk
    /// or the network receives them from this state.
    ///
    /// Safe mode is on when it was asked for or when the data directory is marked as holding
    /// imported data (see [`SAFE_MODE_MARKER`]).
    pub fn new(mut settings: Settings) -> Result<Self, StartError> {
        // With a root as data directory every path would count as the application's own.
        let located = mediarr_fs::resolve(&settings.data_dir).unwrap_or_else(|_| settings.data_dir.clone());
        if located.parent().is_none() {
            return Err(StartError::DataDirIsRoot(settings.data_dir.display().to_string()));
        }
        if located.join(SAFE_MODE_MARKER).exists() && !settings.safe_mode {
            tracing::warn!(
                data_dir = %located.display(),
                "the data directory is marked as holding imported data: safe mode is on"
            );
            settings.safe_mode = true;
        }
        #[allow(clippy::disallowed_methods)] // The one place the filesystem gate is built.
        let fs = Fs::new(mediarr_fs::FsConfig {
            safe_mode: settings.safe_mode,
            app_data: settings.data_dir.clone(),
        });
        #[allow(clippy::disallowed_methods)] // The one place the HTTP client is built.
        let http = HttpClient::builder().safe_mode(settings.safe_mode).build()?;
        Ok(Self { inner: Arc::new(Inner { settings, fs, http, started_at: Utc::now() }) })
    }

    pub fn settings(&self) -> &Settings {
        &self.inner.settings
    }

    /// The filesystem gate. In safe mode it refuses every change outside the data directory.
    pub fn fs(&self) -> &Fs {
        &self.inner.fs
    }

    /// The outbound HTTP client. In safe mode it contacts only registered services on this
    /// machine and private networks and sends only reads to public hosts, and it always guards
    /// the hosts of the live environment file.
    pub fn http(&self) -> &HttpClient {
        &self.inner.http
    }

    pub fn started_at(&self) -> DateTime<Utc> {
        self.inner.started_at
    }
}

/// Builds the complete application router.
pub fn router(state: AppState) -> Router {
    Router::new().nest("/api/v1", api::router()).fallback(assets::serve).with_state(state)
}
