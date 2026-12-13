//! Mediarr HTTP server: JSON API under `/api/v1` and the embedded web interface.

pub mod api;
pub mod assets;
pub mod settings;

use std::sync::Arc;

use axum::Router;
use chrono::{DateTime, Utc};
use mediarr_fs::Fs;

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
    started_at: DateTime<Utc>,
}

impl AppState {
    pub fn new(settings: Settings) -> Self {
        let fs = Fs::new(mediarr_fs::FsConfig {
            safe_mode: settings.safe_mode,
            app_data: settings.data_dir.clone(),
        });
        Self { inner: Arc::new(Inner { settings, fs, started_at: Utc::now() }) }
    }

    pub fn settings(&self) -> &Settings {
        &self.inner.settings
    }

    pub fn fs(&self) -> &Fs {
        &self.inner.fs
    }

    pub fn started_at(&self) -> DateTime<Utc> {
        self.inner.started_at
    }
}

/// Builds the complete application router.
pub fn router(state: AppState) -> Router {
    Router::new().nest("/api/v1", api::router()).fallback(assets::serve).with_state(state)
}
