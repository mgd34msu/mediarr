//! Library cleanup: which titles a rule's filters let through, which of them its conditions
//! match, and which its exclusions keep.

use std::collections::BTreeMap;

use chrono::{DateTime, Duration, Utc};
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::Title;
use mediarr_mediaservers::service::TitleWatches;

use crate::model::{CleanupConditions, Combine, Exclusions, Filters, WatchedBy};

const GIB: f64 = 1024.0 * 1024.0 * 1024.0;

/// A request a user made for a title.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RequestFact {
    pub user_id: i64,
    pub user_name: String,
    pub status: String,
    pub created_at: DateTime<Utc>,
}

impl RequestFact {
    /// Still to be fulfilled: waiting for approval, or approved and not all there yet.
    pub fn active(&self) -> bool {
        matches!(self.status.as_str(), "pending" | "approved" | "partiallyAvailable")
    }
}

/// What is known of a title when a rule looks at it.
#[derive(Debug, Clone)]
pub struct TitleFacts<'a> {
    pub title: &'a Title,
    pub files: &'a [MediaFile],
    pub requests: &'a [RequestFact],
    /// What the media servers' accounts watched of it, when the rule asks about watching.
    pub watches: Option<TitleWatches>,
}

impl TitleFacts<'_> {
    /// The title's tags and those of its versions.
    pub fn tags(&self) -> Vec<i64> {
        let mut tags = self.title.tags.clone();
        for version in &self.title.versions {
            tags.extend(version.tags.iter().copied());
        }
        tags.sort_unstable();
        tags.dedup();
        tags
    }

    pub fn size(&self) -> i64 {
        self.files.iter().map(|f| f.size).sum()
    }
}

/// Whether the rule looks at the title at all.
pub fn passes(filters: &Filters, facts: &TitleFacts<'_>) -> bool {
    let tags = facts.tags();
    if !filters.include_tags.is_empty() && !filters.include_tags.iter().any(|t| tags.contains(t)) {
        return false;
    }
    if filters.exclude_tags.iter().any(|t| tags.contains(t)) {
        return false;
    }
    let versions = &facts.title.versions;
    if !filters.root_folders.is_empty()
        && !versions.iter().any(|v| v.root_folder_id.is_some_and(|r| filters.root_folders.contains(&r)))
    {
        return false;
    }
    if !filters.profiles.is_empty()
        && !versions.iter().any(|v| v.profile_id.is_some_and(|p| filters.profiles.contains(&p)))
    {
        return false;
    }
    if let Some(monitored) = filters.monitored
        && versions.iter().any(|v| v.monitored) != monitored
    {
        return false;
    }
    true
}

pub(crate) fn rating_of(title: &Title, source: &str) -> Option<f64> {
    let ratings = title.data.get("ratings")?.as_object()?;
    let (_, found) = ratings.iter().find(|(name, _)| name.eq_ignore_ascii_case(source))?;
    match found {
        serde_json::Value::Number(n) => n.as_f64(),
        other => other.get("value")?.as_f64(),
    }
}

fn gib(bytes: i64) -> f64 {
    bytes as f64 / GIB
}

/// Why the title matches the conditions, or `None` when it does not.
pub fn matches(
    conditions: &CleanupConditions,
    combine: Combine,
    facts: &TitleFacts<'_>,
    now: DateTime<Utc>,
) -> Option<Vec<String>> {
    let title = facts.title;
    let mut checks: Vec<Option<String>> = Vec::new();
    let age = (now - title.added_at).num_days();
    if let Some(days) = conditions.added_days {
        checks.push((age > days).then(|| format!("added {age} days ago")));
    }
    let watches = facts.watches.as_ref().filter(|w| w.watch_known && !w.accounts.is_empty());
    if let Some(by) = conditions.watched_by {
        let check = watches.and_then(|w| {
            let done: Vec<&str> =
                w.accounts.iter().filter(|a| a.complete).map(|a| a.account_name.as_str()).collect();
            match by {
                // Of a server that was not read, nobody knows who has not watched it.
                WatchedBy::All if done.len() == w.accounts.len() && w.unread.is_empty() => {
                    Some(format!("watched by all {} users of the media servers", done.len()))
                }
                WatchedBy::Any if !done.is_empty() => Some(format!("watched by {}", done.join(", "))),
                _ => None,
            }
        });
        checks.push(check);
    }
    if let Some(days) = conditions.unwatched_days {
        // Nobody could watch a file before it was there, so the days run from the newest one at
        // the earliest. A title without files has nothing to be watched. And only when every
        // server was read is a title without a play one that nobody played.
        let newest = facts.files.iter().map(|f| f.added_at).max();
        let check = watches.filter(|w| w.unread.is_empty()).zip(newest).and_then(|(w, newest)| {
            if now - newest <= Duration::days(days) {
                return None;
            }
            let last = w.accounts.iter().filter_map(|a| a.last_played_at).chain(w.last_played_at).max();
            match last {
                Some(last) if now - last <= Duration::days(days) => None,
                Some(last) => Some(format!("last played {} days ago", (now - last).num_days())),
                None => Some(format!("never played, newest file is {} days old", (now - newest).num_days())),
            }
        });
        checks.push(check);
    }
    let size = facts.size();
    if let Some(above) = conditions.size_above_gib {
        checks.push((gib(size) > above).then(|| format!("{:.1} GiB of files, above {above} GiB", gib(size))));
    }
    if let Some(below) = conditions.size_below_gib {
        // A title without files is not a small one: it is wanted or not out yet.
        let small = !facts.files.is_empty() && gib(size) < below;
        checks.push(small.then(|| format!("{:.1} GiB of files, below {below} GiB", gib(size))));
    }
    if !conditions.qualities.is_empty() {
        let found = facts.files.iter().find(|f| {
            conditions.qualities.iter().any(|q| q.trim().eq_ignore_ascii_case(f.quality_name.trim()))
        });
        checks.push(found.map(|f| format!("has a file in {}", f.quality_name)));
    }
    if let Some(rating) = &conditions.rating {
        let check = rating_of(title, &rating.source).and_then(|value| {
            let below = rating.below.is_none_or(|b| value < b);
            let above = rating.above.is_none_or(|a| value > a);
            (below && above).then(|| format!("rated {value} on {}", rating.source))
        });
        checks.push(check);
    }
    if !conditions.requested_by.is_empty() {
        let found = facts.requests.iter().find(|r| conditions.requested_by.contains(&r.user_id));
        checks.push(found.map(|r| format!("requested by {}", r.user_name)));
    }
    if !conditions.tags.is_empty() {
        let tags = facts.tags();
        checks.push(
            conditions.tags.iter().any(|t| tags.contains(t)).then(|| "carries a chosen tag".to_string()),
        );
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

/// Why an exclusion keeps the title, or `None` when none does.
pub fn excluded(
    exclusions: &Exclusions,
    title_id: i64,
    tags: &[i64],
    requests: &[RequestFact],
    tag_names: &BTreeMap<i64, String>,
    now: DateTime<Utc>,
) -> Option<String> {
    if exclusions.title_ids.contains(&title_id) {
        return Some("excluded by name".into());
    }
    if let Some(tag) = exclusions.tag_ids.iter().find(|t| tags.contains(t)) {
        let name = tag_names.get(tag).cloned().unwrap_or_else(|| format!("tag {tag}"));
        return Some(format!("carries the excluded tag {name}"));
    }
    if exclusions.active_requests
        && let Some(request) = requests.iter().find(|r| r.active())
    {
        return Some(format!("{} has an open request for it", request.user_name));
    }
    if let Some(days) = exclusions.requested_within_days
        && let Some(request) = requests
            .iter()
            .filter(|r| r.status != "declined")
            .find(|r| now - r.created_at <= Duration::days(days))
    {
        return Some(format!("{} requested it in the last {days} days", request.user_name));
    }
    None
}
