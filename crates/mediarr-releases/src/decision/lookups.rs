//! What the decision engine asks of the rest of Mediarr: the blocklist, the download queue,
//! the history of grabs, the disk, and the release title parser.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_core::Result;

use super::Candidate;
use crate::kind::ReleaseKind;
use crate::parser::model::ParsedRelease;

/// Whether a release was blocklisted for a title.
#[async_trait]
pub trait BlocklistLookup: std::fmt::Debug + Send + Sync {
    async fn is_blocked(&self, media_type: &str, title_id: i64, candidate: &Candidate) -> Result<bool>;
}

/// A release in the download queue for a title.
#[derive(Debug, Clone, PartialEq)]
pub struct QueuedRelease {
    pub title: String,
    pub version_id: Option<i64>,
    /// The items of the title it holds.
    pub item_ids: Vec<i64>,
    /// Bytes.
    pub size: i64,
    /// The quality's name as the release was grabbed with, when known.
    pub quality: Option<String>,
    /// Language names.
    pub languages: Vec<String>,
    /// Indexer flag names.
    pub indexer_flags: Vec<String>,
    /// It failed, whether that was dealt with yet or not: it no longer stands in the way.
    pub failed_pending: bool,
}

/// The download queue.
#[async_trait]
pub trait QueueLookup: std::fmt::Debug + Send + Sync {
    async fn queued(&self, media_type: &str, title_id: i64) -> Result<Vec<QueuedRelease>>;
}

/// A release Mediarr grabbed for a title.
#[derive(Debug, Clone, PartialEq)]
pub struct GrabRecord {
    /// The download client's id for the download: the info hash of a torrent.
    pub download_id: Option<String>,
    pub source_title: String,
    pub info_hash: Option<String>,
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    /// Bytes.
    pub size: i64,
    pub quality: Option<String>,
    pub languages: Vec<String>,
    pub indexer_flags: Vec<String>,
    pub grabbed_at: DateTime<Utc>,
    /// It was imported, failed or ignored: something happened after the grab.
    pub finished: bool,
    /// It was imported.
    pub imported: bool,
}

/// The grabs of a title, newest first.
#[async_trait]
pub trait HistoryLookup: std::fmt::Debug + Send + Sync {
    async fn grabs(&self, media_type: &str, title_id: i64) -> Result<Vec<GrabRecord>>;
}

/// The disk the library is on.
#[async_trait]
pub trait DiskLookup: std::fmt::Debug + Send + Sync {
    /// Free bytes on the disk holding the path; none when it cannot be told.
    async fn free_space(&self, path: &str) -> Option<u64>;
    async fn file_exists(&self, path: &str) -> bool;
}

/// Reads release titles, for releases the engine knows only by title (queued and grabbed ones).
pub trait ReleaseParsing: std::fmt::Debug + Send + Sync {
    fn parse(&self, kind: ReleaseKind, title: &str) -> Option<ParsedRelease>;
}

/// Everything the engine looks up.
#[derive(Debug, Clone)]
pub struct DecisionLookups {
    pub blocklist: Arc<dyn BlocklistLookup>,
    pub queue: Arc<dyn QueueLookup>,
    pub history: Arc<dyn HistoryLookup>,
    pub disk: Arc<dyn DiskLookup>,
    pub parser: Arc<dyn ReleaseParsing>,
}
