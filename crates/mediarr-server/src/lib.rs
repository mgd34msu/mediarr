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

impl AppState {
    /// Builds the application state. The filesystem gate and the outbound HTTP client are
    /// created here, once, from the same safe mode setting; everything that touches the disk
    /// or the network receives them from this state.
    pub fn new(settings: Settings) -> Result<Self, mediarr_http::Error> {
        let fs = Fs::new(mediarr_fs::FsConfig {
            safe_mode: settings.safe_mode,
            app_data: settings.data_dir.clone(),
        });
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

    /// The outbound HTTP client. In safe mode it sends nothing but reads to hosts that are
    /// not registered, and it always guards the hosts of the live environment file.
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
