//! Stalled downloads: how each download in the queue has been doing, sampled every time the
//! rules are looked at, and which of them a rule's conditions call stalled.

use std::collections::{BTreeMap, HashSet};

use chrono::{DateTime, Duration, Utc};
use mediarr_downloads::model::ItemStatus;
use mediarr_downloads::tracking::{QueueItem, TrackedState};
use serde::{Deserialize, Serialize};

use crate::model::{Combine, MAX_WINDOW_MINUTES, StalledConditions};

/// What one look at a download saw.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Sample {
    pub at: DateTime<Utc>,
    /// Bytes still to download.
    pub left: i64,
    #[serde(default)]
    pub seeds: Option<i64>,
    #[serde(default)]
    pub peers: Option<i64>,
    #[serde(default)]
    pub metadata: bool,
}

/// The key a download is known by between looks.
pub fn key_of(item: &QueueItem) -> String {
    format!("{}:{}", item.download_client_id, item.download_id)
}

/// Whether the download is meant to be downloading right now, as opposed to waiting in the
/// client's queue, paused or done. A client's warning (qBittorrent's stalled state, a tracker
/// error) still counts: that is what the rules are for.
pub fn active(item: &QueueItem) -> bool {
    matches!(item.status, ItemStatus::Downloading | ItemStatus::Warning)
        && item.tracked_state == TrackedState::Downloading
}

/// The samples after one more look: a download that is not active starts over, since a
/// paused or queued download is not stalled; samples older than the longest window go. When
/// two looks are further apart than `max_gap`, nobody saw what happened in between (Mediarr or
/// the machine was off or asleep), so what was seen before counts no more.
pub fn next_samples(
    previous: Vec<Sample>,
    item: &QueueItem,
    now: DateTime<Utc>,
    max_gap: Duration,
) -> Vec<Sample> {
    if !active(item) {
        return Vec::new();
    }
    let horizon = now - Duration::minutes(MAX_WINDOW_MINUTES + 30);
    let mut samples: Vec<Sample> = previous.into_iter().filter(|s| s.at >= horizon && s.at < now).collect();
    samples.push(Sample {
        at: now,
        left: item.size_left.max(0),
        seeds: item.seeds,
        peers: item.peers,
        metadata: item.fetching_metadata,
    });
    if let Some(after_gap) = samples.windows(2).rposition(|pair| pair[1].at - pair[0].at > max_gap) {
        samples.drain(..=after_gap);
    }
    samples
}

/// The samples of the last `minutes`, when the download has been looked at for that long:
/// the last one from before the window began, and all since.
fn window(samples: &[Sample], now: DateTime<Utc>, minutes: i64) -> Option<&[Sample]> {
    let start = now - Duration::minutes(minutes);
    let first = samples.iter().position(|s| s.at >= start)?;
    // The sample just before the window shows what things were like when it began.
    let from = first.checked_sub(1)?;
    let covered = &samples[from..];
    (covered.len() >= 2).then_some(covered)
}

/// Why a download matches the conditions, or `None` when it does not.
pub fn matches(
    conditions: &StalledConditions,
    combine: Combine,
    item: &QueueItem,
    samples: &[Sample],
    now: DateTime<Utc>,
) -> Option<Vec<String>> {
    let mut checks: Vec<Option<String>> = Vec::new();
    let running = active(item);
    if let Some(minutes) = conditions.no_progress_minutes {
        checks.push(window(samples, now, minutes).filter(|_| running).and_then(|w| {
            let first = w.first()?.left;
            (first > 0 && w.iter().all(|s| s.left >= first))
                .then(|| format!("nothing downloaded for {minutes} minutes"))
        }));
    }
    if let Some(minutes) = conditions.no_peers_minutes {
        checks.push(window(samples, now, minutes).filter(|_| running).and_then(|w| {
            w.iter()
                .all(|s| s.seeds == Some(0) && s.peers == Some(0))
                .then(|| format!("no seeds or peers for {minutes} minutes"))
        }));
    }
    if let Some(minutes) = conditions.metadata_minutes {
        checks.push(window(samples, now, minutes).filter(|_| running).and_then(|w| {
            w.iter().all(|s| s.metadata).then(|| format!("still fetching metadata after {minutes} minutes"))
        }));
    }
    if let Some(kib) = conditions.slow_below_kib {
        let minutes = conditions.slow_minutes.max(1);
        checks.push(window(samples, now, minutes).filter(|_| running).and_then(|w| {
            let (first, last) = (w.first()?, w.last()?);
            let seconds = (last.at - first.at).num_seconds();
            if seconds <= 0 || last.left == 0 {
                return None;
            }
            let speed = (first.left - last.left).max(0) as f64 / seconds as f64 / 1024.0;
            (speed < kib as f64)
                .then(|| format!("{speed:.1} KiB/s over {minutes} minutes, below {kib} KiB/s"))
        }));
    }
    if conditions.failed_import {
        checks.push((item.tracked_state == TrackedState::ImportBlocked).then(|| {
            let why = item.status_messages.iter().flat_map(|m| m.messages.iter()).next().cloned();
            match why {
                Some(why) => format!("import failed: {why}"),
                None => "import failed".to_string(),
            }
        }));
    }
    if checks.is_empty() {
        return None;
    }
    let hit = match combine {
        Combine::All => checks.iter().all(Option::is_some),
        Combine::Any => checks.iter().any(Option::is_some),
    };
    hit.then(|| checks.into_iter().flatten().collect())
}

/// The keys of the downloads in the queue, for dropping what is known of those that left it.
pub fn keys(items: &[QueueItem]) -> HashSet<String> {
    items.iter().map(key_of).collect()
}

/// The samples stored for each download, by key.
pub fn parse_samples(stored: &serde_json::Value) -> Vec<Sample> {
    serde_json::from_value(stored.clone()).unwrap_or_default()
}

/// The queue's downloads by key. One that several versions wait for is in the queue once for
/// each of them: an entry that still downloads stands for it, when there is one.
pub fn by_key(items: &[QueueItem]) -> BTreeMap<String, &QueueItem> {
    let mut out = BTreeMap::new();
    for item in items {
        let kept = out.entry(key_of(item)).or_insert(item);
        if !active(kept) && active(item) {
            *kept = item;
        }
    }
    out
}
