//! Subtitles, as Bazarr does them, for every media type whose releases are films or episodes.
//!
//! - [`providers`] has the subtitle sites and services, each behind the HTTP gate; [`pool`]
//!   throttles them after errors as Bazarr does
//! - [`profiles`] says which languages a title wants, [`score`] how well a subtitle fits a
//!   media file
//! - [`engine`] finds what media files have and miss, searches, and writes, syncs, modifies,
//!   translates and removes subtitle files through the file gate; [`service`] holds the
//!   profiles, provider settings, wanted list, history and blacklist
//! - [`format`] reads and writes SubRip, SubStation Alpha, WebVTT, MicroDVD and the rest;
//!   [`mods`] are Sub-Zero's modifications; [`sync`] aligns subtitles to the audio;
//!   [`translate`] translates them
//! - [`tasks`] has the commands, scheduled tasks, health checks and the following of imports
//!
//! A media type gets subtitles by declaring that its releases are films or episodes
//! (`mediarr_releases::ReleasesUse`); nothing here names a media type.

use std::sync::Arc;

use mediarr_core::Extension;
use mediarr_db::sea_orm_migration::MigrationTrait;

pub mod anidb;
pub mod archive;
pub mod embedded;
pub mod engine;
pub mod entity;
pub mod error;
pub mod format;
pub mod language;
pub mod media;
pub mod migrations;
pub mod model;
pub mod mods;
pub mod output;
pub mod pool;
pub mod profiles;
pub mod providers;
pub mod score;
pub mod service;
pub mod settings;
pub mod sync;
pub mod tasks;
pub mod translate;
pub mod video;

pub use error::{Error, Result};
pub use service::Subtitles;

#[derive(Debug, Default, Clone, Copy)]
pub struct SubtitlesExtension;

/// The subtitles, to be handed to the core when it opens.
pub fn extension() -> Arc<dyn Extension> {
    Arc::new(SubtitlesExtension)
}

#[async_trait::async_trait]
impl Extension for SubtitlesExtension {
    fn name(&self) -> &'static str {
        "subtitles"
    }

    fn migrations(&self) -> Vec<Box<dyn MigrationTrait>> {
        let mut all = migrations::all();
        all.push(Box::new(engine::written::Modified));
        all
    }

    async fn attach(&self, core: &mediarr_core::Core) -> mediarr_core::Result<()> {
        // The provider settings hold passwords and keys: they are only read and written
        // through the subtitle provider endpoints, which never show them.
        core.settings().register::<settings::SubtitleSettings>();
        let subtitles = Subtitles::new(core);
        tasks::register(core, &subtitles)?;
        tasks::follow(core, &subtitles);
        core.provide(Arc::new(subtitles));
        Ok(())
    }
}
