//! Mediarr application core.
//!
//! Everything that is the same for every media type lives here: configuration, the event bus,
//! settings, tags, root folders, the command queue, the scheduler, health checks, logs, backups
//! and the model of titles and their tracked versions. Media types (movies, series, music and
//! any later addition) plug into it through the traits in [`media`]; nothing in this crate
//! names a particular media type.

pub mod announce;
pub mod app;
pub mod auto_tags;
pub mod backups;
pub mod commands;
pub mod config;
pub mod entity;
pub mod error;
pub mod events;
pub mod extension;
pub mod files;
pub mod filters;
pub mod folders;
pub mod health;
pub mod history;
pub mod host;
pub mod housekeeping;
pub mod logs;
pub mod media;
pub mod media_info;
pub mod media_settings;
pub mod migrations;
pub mod paging;
pub mod proxy;
pub mod recycle;
pub mod root_folders;
pub mod scheduler;
pub mod settings;
pub mod tags;
pub mod text;
pub mod tokens;
pub mod ui;

pub use app::{Background, Core};
pub use error::{Error, Result};
pub use events::{Action, Event, EventBus};
pub use extension::{Declarations, Extension};
