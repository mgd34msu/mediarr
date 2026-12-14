//! What torrent clients without their own way to delete a download's files, or to keep seed
//! goals, share: deleting the files of a finished download from this machine, and the seed
//! goals of the torrents Mediarr added, kept for as long as the client is in use.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Mutex;

use chrono::{DateTime, Utc};

use super::Context;
use crate::error::Result;
use crate::model::{ClientItem, SeedConfig};
use crate::paths;

/// Deletes the files of `item` (its folder, or its one file) from this machine. Refused in
/// safe mode; nothing is done when the download has no folder here.
pub async fn delete_output(context: &Context, item: &ClientItem) -> Result<()> {
    context.connection.may_change("deleting the files of a download")?;
    let Some(output) = item.output_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) else {
        return Ok(());
    };
    if !paths::is_local(output) {
        tracing::warn!(client = %context.name(), path = %output, "the files of a download are not on this machine; they were left in place");
        return Ok(());
    }
    let path = Path::new(output);
    match context.fs.metadata(path).await {
        Ok(meta) if meta.is_dir() => context.fs.remove_dir_all(path).await?,
        Ok(_) => context.fs.remove_file(path).await?,
        Err(_) => {
            tracing::debug!(client = %context.name(), path = %output, "the files of a download are already gone");
        }
    }
    Ok(())
}

/// Seed goals by info hash, for clients that cannot keep them on the torrent.
#[derive(Debug, Default)]
pub struct SeedGoals {
    goals: Mutex<HashMap<String, SeedConfig>>,
    finished: Mutex<HashMap<String, DateTime<Utc>>>,
}

impl SeedGoals {
    /// Remembers the goals of a torrent that was just added.
    pub fn remember(&self, hash: &str, seed: SeedConfig) {
        if !seed.is_set() {
            return;
        }
        if let Ok(mut goals) = self.goals.lock() {
            goals.insert(hash.to_uppercase(), seed);
        }
    }

    /// Notes that a torrent is finished; the first time counts as the time it finished.
    pub fn finished_at(&self, hash: &str) -> Option<DateTime<Utc>> {
        let mut finished = self.finished.lock().ok()?;
        Some(*finished.entry(hash.to_uppercase()).or_insert_with(Utc::now))
    }

    /// Whether a finished torrent reached its goals: its ratio, or the time since it finished
    /// (`finished`, when the client says; otherwise when Mediarr first saw it finished).
    /// Without known goals it has not.
    pub fn reached(&self, hash: &str, ratio: f64, finished: Option<DateTime<Utc>>) -> bool {
        let Some(goal) = self.goals.lock().ok().and_then(|g| g.get(&hash.to_uppercase()).copied()) else {
            return false;
        };
        if goal.ratio.is_some_and(|wanted| ratio >= wanted) {
            return true;
        }
        let finished = finished.or_else(|| self.finished_at(hash));
        match (goal.seed_time, finished) {
            (Some(minutes), Some(at)) => Utc::now() - at >= chrono::Duration::minutes(minutes),
            _ => false,
        }
    }
}
