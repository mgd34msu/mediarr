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

pub use mediarr_fs::SAFE_MODE_MARKER;

#[derive(Debug, thiserror::Error)]
pub enum StartError {
    #[error("the data directory {0} is a filesystem root; choose a directory of its own")]
    DataDirIsRoot(String),
    #[error(transparent)]
    Http(#[from] mediarr_http::Error),
    #[error("safe mode could not be made the rule for the process: {0}")]
    SafeMode(#[from] mediarr_fs::FsError),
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
        // The gate itself reads the mark: a marked data directory is in safe mode whatever
        // was asked for here.
        #[allow(clippy::disallowed_methods)] // The one place the filesystem gate is built.
        let fs = Fs::new(mediarr_fs::FsConfig {
            safe_mode: settings.safe_mode,
            app_data: settings.data_dir.clone(),
        });
        if fs.safe_mode() && !settings.safe_mode {
            tracing::warn!(
                data_dir = %located.display(),
                "the data directory is marked as holding imported data: safe mode is on"
            );
            settings.safe_mode = true;
        }
        #[allow(clippy::disallowed_methods)] // The one place the HTTP client is built.
        let http = HttpClient::builder().safe_mode(settings.safe_mode).build()?;
        Ok(Self { inner: Arc::new(Inner { settings, fs, http, started_at: Utc::now() }) })
    }

    /// In safe mode, makes safe mode the rule for the whole process, for as long as it runs:
    /// no gate built anywhere in it, by any code, can then do what this state's gates refuse.
    /// The binary calls this once at start. It is separate from [`AppState::new`] because a
    /// process can only ever be held to one data directory.
    pub fn hold_process(&self) -> Result<(), StartError> {
        if self.inner.fs.safe_mode() {
            self.inner.fs.hold_process_to_safe_mode()?;
        }
        Ok(())
    }

    pub fn settings(&self) -> &Settings {
        &self.inner.settings
    }

    /// The filesystem gate. In safe mode it refuses every change outside the data directory.
    pub fn fs(&self) -> &Fs {
        &self.inner.fs
    }

    /// The outbound HTTP client. In safe mode it sends a request only to a registered service,
    /// within that service's read allowlist, or with GET or HEAD to a host registered as web
    /// content; nothing goes to a host nobody registered, public or private, and such a host's
    /// name is not looked up. That holds for every client in the process once the process is
    /// held to safe mode, not only this one. It always guards the hosts of the live
    /// environment file.
    ///
    /// The server registers nothing with this client yet: no service and no web content. Until
    /// a later milestone does, the only services it knows are those of the live environment
    /// file, and in safe mode without such a file it sends nothing at all.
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
