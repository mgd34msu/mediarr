//! Following grabbed downloads until they are imported (upstream `TrackedDownloadService`,
//! `DownloadMonitoringService`, `CompletedDownloadService`, `FailedDownloadService`,
//! `DownloadEventHub`, `RedownloadFailedDownloadService`).
//!
//! Every enabled client that is not being left alone for failing is asked for its downloads.
//! Each download is matched to the grab it came from by the client's id for it, and moves
//! through the states of [`TrackedState`]: a failed or encrypted download is blocklisted, a
//! new release is searched for and the download is removed when the client is set to; a
//! finished one is checked (is its folder a path here, does it exist, is the client still
//! unpacking it) and imported when completed download handling is on; once imported it is
//! moved to the post-import category, and removed from the client when the client is set to
//! remove completed downloads and the download has reached its seeding goals.
//!
//! A finished download in one of the categories that was not grabbed here is imported too, when
//! the importer of its media type can tell from its name what it is
//! ([`crate::import::Importer::identify`]).
//!
//! A download that several versions of a title were grabbed for, such as one torrent that
//! both profiles want, is followed once for each. It stays in its client, under its category,
//! until the last of them has had it.
//!
//! What is tracked is kept in memory and its state written to the grab, so that after a
//! restart nothing is imported twice.
//!
//! Asking the clients and acting on their answers are two steps
//! ([`Downloads::refresh_monitored`], [`Downloads::process_monitored`]): an import or a search
//! can take many minutes, and the queue goes on moving meanwhile. Whoever works on a download,
//! the handling or a person at the queue, claims it first, so that only one does.
//!
//! A check, too, takes a client's answer in at once and only then looks into the finished
//! downloads: it asks the client where they are and the disk whether they are there, either of
//! which can keep it waiting. Nobody waits for that. What it finds out about a download that was
//! claimed or grabbed again meanwhile is dropped, and the next check looks again.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::{Arc, MutexGuard, PoisonError};

use chrono::{DateTime, Duration, Utc};
use mediarr_core::commands::{Priority, Trigger};
use mediarr_core::events::Action;
use mediarr_core::history::HistoryRecord;
use mediarr_core::paging::{Page, Paging};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QuerySelect};

use crate::blocklist::{Block, title_names};
use crate::clients::DownloadClient;
use crate::entity::grab;
use crate::error::{Error, Result};
use crate::fields::OTHER;
use crate::import::{ImportJob, ImportedFile};
use crate::matching::Recorded;
use crate::model::{ClientItem, GrabTarget, ItemStatus, Protocol, Release, ReleaseSource};
use crate::paths;
use crate::service::Downloads;
use crate::settings::DownloadHandling;
use crate::store::Stored;

/// How long a grabbed download is followed without its client listing it. Some clients take a
/// moment to show what they were sent.
const UNLISTED_SECONDS: i64 = 60;

/// What is said of a download its client would not give up.
const NOT_REMOVED: &str = "Could not be removed from the download client";

/// Said of a failed download in safe mode, where it can neither be removed nor replaced.
const AFTER_SAFE_MODE: &str = "Safe mode is on, so nothing is done about it now. It is blocklisted, removed and searched for again, as the settings say, once safe mode is lifted.";

/// How long a person's request waits for a download that is being worked on.
const CLAIM_WAIT: std::time::Duration = std::time::Duration::from_secs(10);

/// Where a download is in Mediarr's handling.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum TrackedState {
    /// Still being downloaded, or not finished in the client yet.
    Downloading,
    /// Finished, but something stands in the way of importing it; see the messages.
    ImportBlocked,
    /// Finished and ready to be imported.
    ImportPending,
    Importing,
    Imported,
    /// Failed in the client; about to be handled.
    FailedPending,
    /// Failed, blocklisted and dealt with.
    Failed,
    /// Removed from the queue by a person without blocklisting.
    Ignored,
}

impl TrackedState {
    pub fn as_str(self) -> &'static str {
        match self {
            TrackedState::Downloading => "downloading",
            TrackedState::ImportBlocked => "importBlocked",
            TrackedState::ImportPending => "importPending",
            TrackedState::Importing => "importing",
            TrackedState::Imported => "imported",
            TrackedState::FailedPending => "failedPending",
            TrackedState::Failed => "failed",
            TrackedState::Ignored => "ignored",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "downloading" => TrackedState::Downloading,
            "importBlocked" => TrackedState::ImportBlocked,
            "importPending" => TrackedState::ImportPending,
            "importing" => TrackedState::Importing,
            "imported" => TrackedState::Imported,
            "failedPending" => TrackedState::FailedPending,
            "failed" => TrackedState::Failed,
            "ignored" => TrackedState::Ignored,
            _ => return None,
        })
    }

    /// Nothing more is done with it.
    pub fn is_finished(self) -> bool {
        matches!(self, TrackedState::Imported | TrackedState::Failed | TrackedState::Ignored)
    }
}

/// How a tracked download is doing.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrackedStatus)]
pub enum TrackedStatus {
    Ok,
    Warning,
    Error,
}

impl TrackedStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            TrackedStatus::Ok => "ok",
            TrackedStatus::Warning => "warning",
            TrackedStatus::Error => "error",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "warning" => TrackedStatus::Warning,
            "error" => TrackedStatus::Error,
            _ => TrackedStatus::Ok,
        }
    }
}

/// Something said about a tracked download, with details.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StatusMessage {
    pub title: String,
    pub messages: Vec<String>,
}

impl StatusMessage {
    fn new(title: impl Into<String>, messages: Vec<String>) -> Self {
        Self { title: title.into(), messages }
    }
}

/// The grab a download came from.
#[derive(Debug, Clone)]
pub struct GrabInfo {
    pub id: i64,
    pub media_type: Option<String>,
    pub title_id: Option<i64>,
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub release: Option<Release>,
    pub grabbed_at: DateTime<Utc>,
    /// Earlier grabs of the same version that this one takes with it.
    earlier: Vec<i64>,
}

impl GrabInfo {
    /// Whether it is known of which media type the release is, but not for which title it is: its
    /// title was deleted from the library.
    fn lost_its_title(&self) -> bool {
        self.media_type.is_some() && self.title_id.is_none()
    }

    fn of(row: &grab::Model) -> Self {
        Self {
            id: row.id,
            media_type: row.media_type.clone(),
            title_id: row.title_id,
            version_id: row.version_id,
            item_ids: serde_json::from_value(row.item_ids.clone()).unwrap_or_default(),
            release: serde_json::from_value(row.release.clone()).ok(),
            grabbed_at: row.grabbed_at,
            earlier: Vec::new(),
        }
    }
}

/// One download Mediarr follows.
#[derive(Debug, Clone)]
pub struct Tracked {
    pub client_id: i64,
    pub client_name: String,
    pub protocol: Protocol,
    pub item: ClientItem,
    /// The item as it was the time before.
    pub previous: Option<ClientItem>,
    pub grab: Option<GrabInfo>,
    pub state: TrackedState,
    pub status: TrackedStatus,
    pub messages: Vec<StatusMessage>,
    pub first_seen: DateTime<Utc>,
    /// The client has said that it has the download. Until then the entry is what is known from
    /// the grab.
    pub listed: bool,
    /// The client was asked where the download is, and `item` holds its answer.
    located: bool,
    /// An import was tried and did not get through: what it said stays until the next try.
    attempted: bool,
    /// What the handling has to do about it.
    due: Option<Work>,
    queue_id: i64,
}

/// What is to be done about a download once the clients have been read.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Work {
    Import,
    Fail,
    Remove,
}

impl Tracked {
    /// A download as it is known from its grab: the state is the one stored with it.
    fn grabbed(stored: &Stored, row: &grab::Model, item: ClientItem) -> Self {
        let state = TrackedState::parse(&row.state).unwrap_or(TrackedState::Downloading);
        Self {
            grab: Some(GrabInfo::of(row)),
            state,
            status: TrackedStatus::parse(&row.status),
            messages: serde_json::from_value(row.status_messages.clone()).unwrap_or_default(),
            first_seen: row.grabbed_at,
            attempted: state == TrackedState::ImportBlocked,
            ..Self::unknown(stored, item)
        }
    }

    /// A download of which only the client knows.
    fn unknown(stored: &Stored, item: ClientItem) -> Self {
        let item_id = item.download_id.clone();
        Self {
            client_id: stored.row.id,
            client_name: stored.row.name.clone(),
            protocol: stored.protocol(),
            item,
            previous: None,
            grab: None,
            state: TrackedState::Downloading,
            status: TrackedStatus::Ok,
            messages: Vec::new(),
            first_seen: mediarr_db::now(),
            listed: true,
            located: false,
            attempted: false,
            due: None,
            queue_id: queue_id(stored.row.id, &item_id),
        }
    }

    /// The entry with what its client says about it now.
    fn seen(&self, stored: &Stored, item: ClientItem) -> Self {
        let mut t = self.clone();
        t.previous = self.listed.then(|| self.item.clone());
        t.item = item;
        t.client_name = stored.row.name.clone();
        t.listed = true;
        t.located = false;
        t
    }

    fn comes_from(&self, grab_id: i64) -> bool {
        self.grab.as_ref().is_some_and(|g| g.id == grab_id)
    }

    fn warn(&mut self, title: impl Into<String>, messages: Vec<String>) {
        self.status = self.status.max(TrackedStatus::Warning);
        self.messages.push(StatusMessage::new(title, messages));
    }

    fn fail(&mut self, title: impl Into<String>, messages: Vec<String>) {
        self.status = TrackedStatus::Error;
        self.messages.push(StatusMessage::new(title, messages));
    }

    /// Whether what is stored with the grab is the same of both.
    fn stands_as(&self, other: &Self) -> bool {
        self.state == other.state
            && self.status == other.status
            && self.messages == other.messages
            && self.item.output_path == other.item.output_path
    }

    /// Forgets what was said about it, and gives that back.
    fn reset(&mut self) -> Vec<StatusMessage> {
        self.status = TrackedStatus::Ok;
        std::mem::take(&mut self.messages)
    }

    /// Takes back that its client would not give it up. The rest that was said stays.
    fn forget_refusal(&mut self) {
        let said = self.messages.len();
        self.messages.retain(|m| m.title != NOT_REMOVED);
        if self.messages.is_empty() && said > 0 {
            self.status = TrackedStatus::Ok;
        }
    }

    /// The title and version it was grabbed for.
    fn target(&self) -> Option<Target> {
        self.grab.as_ref().map(|g| (g.title_id, g.version_id))
    }

    /// The queue's id for it: the same for as long as the download is in the client.
    pub fn queue_id(&self) -> i64 {
        self.queue_id
    }
}

/// A stable id from a client and its id for a download, small enough for JavaScript.
pub fn queue_id(client_id: i64, download_id: &str) -> i64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in client_id.to_le_bytes().iter().chain(download_id.to_ascii_lowercase().as_bytes()) {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    ((hash & ((1 << 52) - 1)) as i64).max(1)
}

/// The title and version of a grab.
type Target = (Option<i64>, Option<i64>);

/// The queue's id for one of several versions a download was grabbed for. The one grabbed
/// first keeps the download's own.
fn version_queue_id(client_id: i64, download_id: &str, target: Target) -> i64 {
    let (title, version) = target;
    queue_id(client_id, &format!("{download_id}#{}:{}", title.unwrap_or(0), version.unwrap_or(0)))
}

/// What is wanted of one download: for each version the grab that counts, the newest, and the
/// earlier ones that are still open. In the order the versions were first grabbed for.
fn versions_of(rows: &[grab::Model]) -> Vec<(&grab::Model, Vec<&grab::Model>)> {
    // A grab without a title says nothing once one with a title is there.
    let titled = rows.iter().any(|r| r.title_id.is_some());
    let mut by_target: BTreeMap<Target, Vec<&grab::Model>> = BTreeMap::new();
    for row in rows.iter().filter(|r| r.title_id.is_some() || !titled) {
        by_target.entry((row.title_id, row.version_id)).or_default().push(row);
    }
    let mut versions: Vec<Vec<&grab::Model>> = by_target.into_values().collect();
    versions.sort_by_key(|grabs| grabs.iter().map(|g| g.id).min());
    versions
        .into_iter()
        .filter_map(|mut grabs| {
            grabs.sort_by_key(|g| (g.grabbed_at, g.id));
            let newest = grabs.pop()?;
            grabs.retain(|g| !TrackedState::parse(&g.state).is_some_and(TrackedState::is_finished));
            Some((newest, grabs))
        })
        .collect()
}

/// How a client has answered when it was asked for its downloads.
#[derive(Debug, Clone, Copy)]
pub struct Answers {
    /// When it was asked the last time it answered. The queue shows its downloads as they were
    /// then for as long as it does not answer again.
    pub last: DateTime<Utc>,
    /// When the unbroken row of answers began that `last` is the end of. What the client did
    /// before then was not seen all the time: it did not answer, was left alone after that, or
    /// Mediarr was off.
    pub since: DateTime<Utc>,
    /// It has not answered since `last`, although it was its turn.
    missed: bool,
}

/// What is tracked, by client.
#[derive(Debug, Default)]
pub struct Tracker {
    clients: BTreeMap<i64, Vec<Tracked>>,
    /// Problems with the paths clients gave, by client: for the remote path mapping check.
    pub(crate) path_problems: HashMap<i64, Vec<String>>,
    /// Counts the times a client was asked for its downloads.
    listing: u64,
    /// How each client has answered since the start.
    answered: HashMap<i64, Answers>,
    /// Downloads taken away, each with the count at that time: an answer a client was asked for
    /// before then may still name them.
    gone: HashMap<(i64, String), u64>,
    /// What to search another release for, after a person blocklisted a download.
    searches: Vec<GrabInfo>,
    /// Queue entries that left together with another one of their download, by their id, with
    /// what they were grabbed for: removing them is done already.
    taken_along: HashMap<i64, GrabInfo>,
}

impl Tracker {
    pub fn forget_client(&mut self, client_id: i64) {
        self.clients.remove(&client_id);
        self.path_problems.remove(&client_id);
        self.answered.remove(&client_id);
    }

    /// Takes down that a client answered what it was asked at `at`.
    fn heard(&mut self, client_id: i64, at: DateTime<Utc>) {
        let since = match self.answered.get(&client_id) {
            Some(known) if !known.missed => known.since,
            _ => at,
        };
        self.answered.insert(client_id, Answers { last: at, since, missed: false });
    }

    pub fn all(&self) -> impl Iterator<Item = &Tracked> {
        self.clients.values().flatten()
    }

    fn find(&self, queue_id: i64) -> Option<Tracked> {
        self.all().find(|t| t.queue_id() == queue_id).cloned()
    }

    fn entry_mut(&mut self, tracked: &Tracked) -> Option<&mut Tracked> {
        self.clients.get_mut(&tracked.client_id)?.iter_mut().find(|t| t.queue_id == tracked.queue_id)
    }

    fn drop_item(&mut self, client_id: i64, download_id: &str) {
        self.gone.insert((client_id, download_id.to_ascii_lowercase()), self.listing);
        if let Some(list) = self.clients.get_mut(&client_id) {
            list.retain(|t| !t.item.download_id.eq_ignore_ascii_case(download_id));
        }
    }

    /// The other versions the download of an entry was grabbed for.
    fn others(&self, tracked: &Tracked) -> impl Iterator<Item = &Tracked> {
        let list = self.clients.get(&tracked.client_id).into_iter().flatten();
        list.filter(|t| {
            t.queue_id != tracked.queue_id
                && t.item.download_id.eq_ignore_ascii_case(&tracked.item.download_id)
        })
    }

    /// Whether another version still needs what is in the client.
    fn wanted_by_another(&self, tracked: &Tracked) -> bool {
        self.others(tracked).any(|t| !t.state.is_finished())
    }

    /// Takes one version of a download off the queue; the download itself stays followed.
    fn drop_entry(&mut self, client_id: i64, queue_id: i64) {
        if let Some(list) = self.clients.get_mut(&client_id) {
            list.retain(|t| t.queue_id != queue_id);
        }
    }

    /// Puts what became of a download into its entry; what the client says about it stays as it
    /// is there.
    fn put_back(&mut self, done: &Tracked) {
        let list = self.clients.get_mut(&done.client_id).into_iter().flatten();
        for entry in list.filter(|t| t.queue_id() == done.queue_id()) {
            if entry.grab.is_none() {
                entry.grab.clone_from(&done.grab);
            } else if entry.grab.as_ref().map(|g| g.id) != done.grab.as_ref().map(|g| g.id) {
                continue;
            }
            entry.state = done.state;
            entry.status = done.status;
            entry.messages.clone_from(&done.messages);
            entry.item.output_path.clone_from(&done.item.output_path);
            entry.located = done.located;
            entry.attempted = done.attempted;
            entry.due = None;
        }
    }

    /// Sets the state others see of a download while it is still being dealt with.
    fn set_state(&mut self, client_id: i64, queue_id: i64, state: TrackedState) {
        let list = self.clients.get_mut(&client_id).into_iter().flatten();
        for tracked in list.filter(|t| t.queue_id == queue_id) {
            tracked.state = state;
        }
    }
}

/// One entry of the Activity queue.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QueueItem {
    pub id: i64,
    pub download_client_id: i64,
    pub download_client: String,
    /// The client's id for the download.
    pub download_id: String,
    pub protocol: Protocol,
    /// The name the client shows.
    pub title: String,
    /// Mediarr grabbed it; otherwise it was found in Mediarr's category in the client.
    pub grabbed: bool,
    #[schema(required = true)]
    pub grab_id: Option<i64>,
    #[schema(required = true)]
    pub media_type: Option<String>,
    #[schema(required = true)]
    pub title_id: Option<i64>,
    #[schema(required = true)]
    pub title_name: Option<String>,
    #[schema(required = true)]
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    #[schema(required = true)]
    pub quality: Option<String>,
    pub languages: Vec<String>,
    #[schema(required = true)]
    pub indexer: Option<String>,
    #[schema(required = true)]
    pub category: Option<String>,
    /// Bytes in all.
    pub size: i64,
    /// Bytes still to come.
    pub size_left: i64,
    /// Seconds until it is done, when the client says.
    #[schema(required = true)]
    pub time_left: Option<i64>,
    #[schema(required = true)]
    pub estimated_completion: Option<DateTime<Utc>>,
    #[schema(required = true)]
    pub seed_ratio: Option<f64>,
    /// When it was grabbed, or first seen.
    pub added: DateTime<Utc>,
    /// The client's state of the download.
    pub status: ItemStatus,
    pub tracked_state: TrackedState,
    pub tracked_status: TrackedStatus,
    pub status_messages: Vec<StatusMessage>,
    /// What the client says is wrong.
    #[schema(required = true)]
    pub error_message: Option<String>,
    #[schema(required = true)]
    pub output_path: Option<String>,
    /// Peers with the whole download the client is connected to, when the client says.
    #[schema(required = true)]
    pub seeds: Option<i64>,
    /// Other peers the client is connected to, when the client says.
    #[schema(required = true)]
    pub peers: Option<i64>,
    /// The client is still fetching the torrent's metadata.
    pub fetching_metadata: bool,
}

/// Counts for the queue's badge.
#[derive(Debug, Clone, Default, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QueueSummary {
    pub total: u64,
    pub warnings: u64,
    pub errors: u64,
    /// Downloads in Mediarr's categories that Mediarr did not grab.
    pub unknown: u64,
}

/// What to do when an entry is removed from the queue.
#[derive(Debug, Clone, Copy, serde::Deserialize, utoipa::ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct QueueRemoval {
    /// Remove the download and its files from the client.
    pub remove_from_client: bool,
    /// Do not grab this release again; search for another one unless `skipRedownload`.
    pub blocklist: bool,
    /// When blocklisting: do not search for another release.
    pub skip_redownload: bool,
    /// When not removing from the client: move it to the post-import category instead, so
    /// that it is no longer in Mediarr's.
    pub change_category: bool,
}

impl Default for QueueRemoval {
    fn default() -> Self {
        Self { remove_from_client: true, blocklist: false, skip_redownload: false, change_category: false }
    }
}

/// Some clients only say where a finished download is when asked about it alone, so this comes
/// before anything looks at the folder. False, with the reason noted, when the client cannot say.
async fn locate(client: &dyn DownloadClient, tracked: &mut Tracked) -> bool {
    if tracked.located {
        return true;
    }
    match client.import_item(&tracked.item, tracked.previous.as_ref()).await {
        Ok(item) => {
            tracked.item = item;
            tracked.located = true;
            true
        }
        Err(error) => {
            tracked.state = TrackedState::ImportBlocked;
            tracked.warn("The download could not be looked up", vec![error.to_string()]);
            false
        }
    }
}

/// When a client was asked for its downloads.
#[derive(Debug, Clone, Copy)]
struct Asked {
    /// The count of [`Tracker::listing`].
    listing: u64,
    at: DateTime<Utc>,
}

/// A download as the set of claimed downloads knows it.
type Claimed = (i64, String);

/// The right to work on a download, given back when it is dropped.
struct Claim {
    downloads: Downloads,
    key: Claimed,
}

impl Drop for Claim {
    fn drop(&mut self) {
        self.downloads.busy().remove(&self.key);
        self.downloads.inner.freed.notify_waiters();
    }
}

fn claim_key(tracked: &Tracked) -> Claimed {
    (tracked.client_id, tracked.item.download_id.to_ascii_lowercase())
}

/// A release of which only what the client shows is known.
fn bare_release(item: &ClientItem, protocol: Protocol) -> Option<Release> {
    serde_json::from_value(serde_json::json!({
        "title": item.title,
        "protocol": protocol,
        "downloadUrl": "",
        "size": item.total_size,
    }))
    .ok()
}

/// What a failed download is said to have failed of.
fn failure_of(item: &ClientItem) -> String {
    if item.is_encrypted {
        "The download is encrypted with a password".to_string()
    } else {
        item.message.clone().unwrap_or_else(|| "The download client says the download failed".into())
    }
}

fn is_working(path: &str, working: &[String]) -> bool {
    let name = paths::file_name(path);
    working.iter().any(|w| name.starts_with(w.as_str()) || path.split(['/', '\\']).any(|part| part == w))
}

impl Downloads {
    /// Asks every usable client for its downloads and brings the queue up to date. What that
    /// calls for is left to [`Downloads::process_monitored`].
    pub async fn refresh_monitored(&self) -> Result<String> {
        let _running = self.inner.refreshing.lock().await;
        let handling = self.handling();
        let now = mediarr_db::now();
        let clients: Vec<Stored> =
            self.stored_clients().await?.into_iter().filter(|c| c.row.enable).collect();
        let mut seen = 0usize;
        let mut failed = Vec::new();
        let known: Vec<i64> = clients.iter().map(|c| c.row.id).collect();
        for stored in clients {
            if stored.blocked(now) {
                continue;
            }
            let client = match self.instance(&stored).await {
                Ok(client) => client,
                Err(error) => {
                    self.record_failure(stored.row.id, &error).await;
                    failed.push(stored.row.name.clone());
                    continue;
                }
            };
            let asked = {
                let mut tracker = self.inner.tracker.lock().await;
                tracker.listing += 1;
                Asked { listing: tracker.listing, at: mediarr_db::now() }
            };
            let sent = self.awaited(&stored).await?;
            let items = match client.items_and(&sent).await {
                Ok(items) => {
                    self.record_success(stored.row.id).await;
                    items
                }
                Err(error) => {
                    tracing::warn!(client = %stored.row.name, %error, "the downloads of a client could not be read");
                    self.record_failure(stored.row.id, &error).await;
                    failed.push(stored.row.name.clone());
                    continue;
                }
            };
            seen += items.len();
            if let Err(error) = self.track_client(&stored, &*client, items, asked, &handling).await {
                tracing::warn!(client = %stored.row.name, %error, "the downloads of a client could not be handled");
            }
        }
        {
            let mut tracker = self.inner.tracker.lock().await;
            tracker.clients.retain(|id, _| known.contains(id));
            tracker.path_problems.retain(|id, _| known.contains(id));
            tracker.answered.retain(|id, _| known.contains(id));
            for answers in tracker.answered.values_mut() {
                answers.missed |= answers.last < now;
            }
        }
        self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
        self.process_soon().await;
        Ok(if failed.is_empty() {
            format!("{seen} downloads checked")
        } else {
            format!("{seen} downloads checked; could not be read: {}", failed.join(", "))
        })
    }

    /// The client's ids of the downloads that were sent to it and are not dealt with yet.
    async fn awaited(&self, stored: &Stored) -> Result<Vec<String>> {
        let ids: Vec<Option<String>> = grab::Entity::find()
            .select_only()
            .column(grab::Column::DownloadId)
            .filter(grab::Column::ClientId.eq(stored.row.id))
            .filter(grab::Column::FinishedAt.is_null())
            .into_tuple()
            .all(self.inner.db.conn())
            .await?;
        Ok(ids.into_iter().flatten().collect())
    }

    /// The download by which another version of the title is getting this very release, while
    /// its client is still at it. Once it is finished, some of its files may have been moved into
    /// the library already.
    pub(crate) async fn download_for_another(
        &self,
        stored: &Stored,
        release: &Release,
        target: &GrabTarget,
    ) -> Option<String> {
        let title_id = target.title_id?;
        let same = |other: &Release| {
            other.indexer_id == release.indexer_id
                && match (&other.guid, &release.guid) {
                    (Some(one), Some(two)) => one == two,
                    _ => other.download_url == release.download_url,
                }
        };
        let tracker = self.inner.tracker.lock().await;
        let entries = tracker.clients.get(&stored.row.id)?;
        let found = entries.iter().find(|t| {
            t.state == TrackedState::Downloading
                && t.grab.as_ref().is_some_and(|g| {
                    g.title_id == Some(title_id)
                        && g.version_id != target.version_id
                        && g.release.as_ref().is_some_and(same)
                })
                && !self.busy().contains(&claim_key(t))
        });
        found.map(|t| t.item.download_id.clone())
    }

    /// Follows a grabbed download from the moment its client took it. Until the client is asked
    /// for its downloads again, the next search would otherwise not know that something is on its
    /// way, and grab once more. The caller holds `book`.
    pub(crate) async fn follow(&self, stored: &Stored, row: &grab::Model, size: Option<i64>) {
        let Some(download_id) = &row.download_id else { return };
        let mut tracker = self.inner.tracker.lock().await;
        let key = (stored.row.id, download_id.to_ascii_lowercase());
        self.checking().remove(&key);
        tracker.gone.remove(&key);
        let list = tracker.clients.entry(stored.row.id).or_default();
        let target = (row.title_id, row.version_id);
        let same = |t: &Tracked| t.item.download_id.eq_ignore_ascii_case(download_id);
        let known = list.iter_mut().find(|t| same(t) && (t.grab.is_none() || t.target() == Some(target)));
        match known {
            // The client had it already: what is known of it stays, but it is for this grab now.
            Some(known) if known.grab.is_none() || known.state.is_finished() => {
                *known = Tracked {
                    listed: known.listed,
                    queue_id: known.queue_id,
                    ..Tracked::grabbed(stored, row, known.item.clone())
                };
            }
            // Under way already: the next check takes the newer grab up.
            Some(_) => {}
            None => {
                // Another version of the title may be waiting for the same download.
                let other = list.iter().find(|t| same(t));
                let (item, listed) = match other {
                    Some(other) => (other.item.clone(), other.listed),
                    None => {
                        let mut item = ClientItem::new(download_id, &row.source_title, ItemStatus::Queued);
                        item.total_size = size.unwrap_or(0);
                        item.remaining_size = item.total_size;
                        (item, false)
                    }
                };
                let another = other.is_some();
                let mut entry = Tracked { listed, ..Tracked::grabbed(stored, row, item) };
                if another {
                    entry.queue_id = version_queue_id(stored.row.id, download_id, target);
                }
                let id = entry.queue_id;
                list.push(entry);
                tracker.taken_along.remove(&id);
            }
        }
    }

    /// Takes in what a client listed, and looks into each download that is not being worked on.
    async fn track_client(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        items: Vec<ClientItem>,
        asked: Asked,
        handling: &DownloadHandling,
    ) -> Result<()> {
        let mut problems = Vec::new();
        for mut versions in self.take_answer(stored, items, asked).await? {
            // Most of what a client lists was dealt with long ago.
            let over = versions.iter().all(|t| t.state.is_finished() && t.messages.is_empty());
            for tracked in &mut versions {
                self.assess(stored, client, tracked, handling, &mut problems).await;
            }
            if !over || versions.iter().any(|t| t.due.is_some()) {
                self.settle(versions).await;
            }
        }
        self.checking().clear();
        let mut tracker = self.inner.tracker.lock().await;
        if tracker.clients.contains_key(&stored.row.id) {
            tracker.path_problems.insert(stored.row.id, problems);
        }
        Ok(())
    }

    /// Brings the entries of a client up to date with what it listed. Gives those that are to be
    /// looked into, the versions of one download together; until that is done, the queue shows
    /// what was found out about them before.
    async fn take_answer(
        &self,
        stored: &Stored,
        items: Vec<ClientItem>,
        asked: Asked,
    ) -> Result<Vec<Vec<Tracked>>> {
        let id = stored.row.id;
        // Nothing else changes the entries or their grabs until the answer is taken in.
        let _book = self.inner.book.lock().await;
        let grabs = self.grabs_of(stored, &items).await?;
        let (previous, gone) = {
            let mut tracker = self.inner.tracker.lock().await;
            tracker.gone.retain(|(client, _), at| *client != id || *at >= asked.listing);
            let gone: HashSet<String> =
                tracker.gone.keys().filter(|(client, _)| *client == id).map(|(_, d)| d.clone()).collect();
            (tracker.clients.get(&id).cloned().unwrap_or_default(), gone)
        };
        let busy: HashSet<String> =
            self.busy().iter().filter(|(client, _)| *client == id).map(|(_, d)| d.clone()).collect();
        let mut next = Vec::with_capacity(items.len());
        let mut open = Vec::with_capacity(items.len());
        let named: HashSet<String> = items.iter().map(|i| i.download_id.to_ascii_lowercase()).collect();
        for item in items {
            let key = item.download_id.to_ascii_lowercase();
            if gone.contains(&key) {
                continue;
            }
            let before: Vec<&Tracked> = previous
                .iter()
                .filter(|t| t.item.download_id.eq_ignore_ascii_case(&item.download_id))
                .collect();
            let being_worked_on = busy.contains(&key);
            // Looked up at every check: the grab may have been recorded after the download was
            // first seen, or the same release was grabbed once more.
            let versions = grabs.get(&key).map(|rows| versions_of(rows)).unwrap_or_default();
            let mut entries = Vec::with_capacity(versions.len().max(1));
            for (place, (row, earlier)) in versions.iter().enumerate() {
                let target = (row.title_id, row.version_id);
                let was = before.iter().find(|t| t.grab.is_none() || t.target() == Some(target)).copied();
                let queue_id = match place {
                    0 => queue_id(id, &item.download_id),
                    _ => version_queue_id(id, &item.download_id, target),
                };
                let mut tracked = match was {
                    Some(was) if being_worked_on || was.comes_from(row.id) => was.seen(stored, item.clone()),
                    was => Tracked {
                        previous: was.filter(|t| t.listed).map(|t| t.item.clone()),
                        ..Tracked::grabbed(stored, row, item.clone())
                    },
                };
                tracked.queue_id = queue_id;
                if !being_worked_on {
                    self.take_in(&mut tracked, row, earlier).await?;
                }
                entries.push(tracked);
            }
            if versions.is_empty() {
                match before.first() {
                    Some(was) => entries.push(was.seen(stored, item)),
                    None => entries.push(Tracked::unknown(stored, item)),
                }
            }
            for tracked in &entries {
                // Only what the client says about it is new so far.
                let mut shown = tracked.clone();
                if let Some(was) = before.iter().find(|t| t.queue_id == tracked.queue_id && t.located) {
                    shown.item.output_path.clone_from(&was.item.output_path);
                    shown.located = true;
                }
                if !being_worked_on {
                    shown.due = None;
                }
                next.push(shown);
            }
            if !being_worked_on {
                open.push(entries);
            }
        }
        *self.checking() = open.iter().flatten().map(claim_key).collect();
        let mut tracker = self.inner.tracker.lock().await;
        let fresh = asked.at - Duration::seconds(UNLISTED_SECONDS);
        for entry in tracker.clients.remove(&id).unwrap_or_default() {
            let key = entry.item.download_id.to_ascii_lowercase();
            if named.contains(&key) {
                continue;
            }
            // Kept although the client does not name it: what is being worked on, and what was
            // grabbed so shortly before the client was asked, or since then, that it could not
            // list it yet. Not when it names the download by another id than it was grabbed with.
            let new = !entry.listed
                && entry.grab.as_ref().is_some_and(|g| {
                    g.grabbed_at > fresh && !grabs.values().flatten().any(|row| row.id == g.id)
                });
            if busy.contains(&key) || (new && !gone.contains(&key)) {
                next.push(entry);
            }
        }
        for entry in &next {
            tracker.taken_along.remove(&entry.queue_id);
        }
        tracker.clients.insert(id, next);
        tracker.heard(id, asked.at);
        Ok(open)
    }

    /// Puts what a check found out about one download, for each version it was grabbed for, into
    /// the queue, unless somebody else got to the download meanwhile.
    async fn settle(&self, mut versions: Vec<Tracked>) {
        // Nothing is taken out of a client while a version still waits for it.
        if versions.iter().any(|t| !t.state.is_finished()) {
            for tracked in versions.iter_mut().filter(|t| t.due == Some(Work::Remove)) {
                tracked.due = None;
                tracked.forget_refusal();
            }
        }
        let _book = self.inner.book.lock().await;
        if !versions.first().is_some_and(|t| self.checking().contains(&claim_key(t))) {
            return;
        }
        for tracked in versions {
            let known = self.inner.tracker.lock().await.entry_mut(&tracked).map(|t| t.stands_as(&tracked));
            // Its client was deleted.
            let Some(same) = known else { continue };
            if !same {
                self.save(&tracked).await;
            }
            if let Some(entry) = self.inner.tracker.lock().await.entry_mut(&tracked) {
                *entry = tracked;
            }
        }
    }

    /// Gives a grab the items of the earlier grabs of its version that are still open: an
    /// import looks at the grab alone.
    async fn take_in(
        &self,
        tracked: &mut Tracked,
        row: &grab::Model,
        earlier: &[&grab::Model],
    ) -> Result<()> {
        let Some(grab) = tracked.grab.as_mut() else { return Ok(()) };
        grab.earlier = earlier.iter().map(|g| g.id).collect();
        let mut items: Vec<i64> = GrabInfo::of(row).item_ids;
        let had = items.len();
        for other in earlier {
            items.extend(GrabInfo::of(other).item_ids);
        }
        items.sort_unstable();
        items.dedup();
        grab.item_ids.clone_from(&items);
        if items.len() > had {
            let update = grab::ActiveModel {
                id: Set(row.id),
                item_ids: Set(serde_json::json!(items)),
                ..Default::default()
            };
            update.update(self.inner.db.conn()).await?;
        }
        Ok(())
    }

    /// Says where one download stands, and what has to be done about it.
    async fn assess(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        tracked: &mut Tracked,
        handling: &DownloadHandling,
        problems: &mut Vec<String>,
    ) {
        tracked.due = None;
        if tracked.state.is_finished() {
            if tracked.state == TrackedState::Imported {
                // An imported torrent that has now reached its seeding goals.
                if self.may_leave(stored, &tracked.item) {
                    tracked.due = Some(Work::Remove);
                } else {
                    // It is to stay now, so a removal that did not work is no longer a problem.
                    tracked.forget_refusal();
                }
            }
            return;
        }
        let was = (tracked.state, tracked.status);
        tracked.state = TrackedState::Downloading;
        let said = tracked.reset();
        let failed = tracked.item.is_encrypted || tracked.item.status == ItemStatus::Failed;
        let grab = match tracked.grab.clone() {
            Some(grab)
                if failed || !grab.lost_its_title() || tracked.item.status != ItemStatus::Completed =>
            {
                grab
            }
            known => match self.identify(stored, client, tracked, handling).await {
                Ok(grab) => {
                    tracked.grab = Some(grab.clone());
                    grab
                }
                Err(why) => {
                    if tracked.item.status == ItemStatus::Completed {
                        tracked.state = TrackedState::ImportBlocked;
                    }
                    let about =
                        if known.is_some() { "Nothing to import into" } else { "Not grabbed by Mediarr" };
                    tracked.warn(about, vec![why]);
                    return;
                }
            },
        };
        if failed {
            tracked.state = TrackedState::FailedPending;
            let mut messages = vec![failure_of(&tracked.item)];
            if self.safe_mode() {
                // It could neither be removed nor replaced now, and is dealt with only once.
                messages.push(AFTER_SAFE_MODE.into());
            } else {
                tracked.due = Some(Work::Fail);
            }
            tracked.fail("Download failed", messages);
            return;
        }
        if tracked.item.status == ItemStatus::Warning {
            let message = tracked
                .item
                .message
                .clone()
                .unwrap_or_else(|| "The download client reports a problem".into());
            tracked.warn("The download client reports a problem", vec![message]);
        }
        if tracked.item.status != ItemStatus::Completed || !locate(client, tracked).await {
            return;
        }
        self.check_completed(stored, tracked, &grab, handling, problems).await;
        if tracked.state != TrackedState::ImportPending {
            tracked.attempted = false;
        } else if handling.enable_completed_download_handling {
            tracked.due = Some(Work::Import);
            // What the last try found wrong is still the news until the next one.
            if tracked.attempted && was.0 == TrackedState::ImportBlocked {
                (tracked.state, tracked.status) = was;
                tracked.messages = said;
            }
        }
    }

    /// Whether an imported download is to be removed from its client now. In safe mode the client
    /// is not even asked.
    fn may_leave(&self, stored: &Stored, item: &ClientItem) -> bool {
        stored.row.remove_completed_downloads
            && item.can_be_removed
            && item.status != ItemStatus::Downloading
            && !self.safe_mode()
    }

    /// Finds out what a finished download without a grab is, and records that as its grab; or
    /// says why it waits for a person. Only what is in a category set for a media type is
    /// looked at, or in a folder that is there for Mediarr: the rest of a client may be anybody's.
    /// One whose title was deleted is looked for among the titles there are now.
    async fn identify(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        tracked: &mut Tracked,
        handling: &DownloadHandling,
    ) -> std::result::Result<GrabInfo, String> {
        let known = tracked.grab.clone();
        let unknown = || {
            if known.is_some() {
                "What this download was grabbed for is no longer in the library. It is imported when a title its name fits is added. Or import it by hand, or remove it from the queue.".to_string()
            } else if client.is_ours_alone() {
                "This download is in the watch folder but Mediarr did not grab it, and it is not known what it is for. Import it by hand, or remove it from the queue.".to_string()
            } else {
                "This download is in Mediarr's category but Mediarr did not grab it, so it is not known what it is for. Import it by hand, or remove it from the queue.".to_string()
            }
        };
        if tracked.item.status != ItemStatus::Completed || !handling.enable_completed_download_handling {
            return Err(unknown());
        }
        let category = tracked.item.category.as_deref().filter(|c| !c.is_empty());
        let media_types: Vec<String> = if let Some(grab) = &known {
            grab.media_type.clone().into_iter().collect()
        } else if client.is_ours_alone() {
            self.imported_types()
        } else {
            client
                .configured_categories()
                .into_iter()
                .filter(|(scope, configured)| {
                    scope != OTHER && category.is_some_and(|c| configured.eq_ignore_ascii_case(c))
                })
                .map(|(scope, _)| scope)
                .collect()
        };
        if media_types.is_empty() || !locate(client, tracked).await {
            return Err(unknown());
        }
        let Some(path) = tracked.item.output_path.clone() else { return Err(unknown()) };
        if !self.is_there(&path).await {
            return Err(unknown());
        }
        let (mut found, mut why) = (Vec::new(), None);
        for media_type in media_types {
            let importer = self.importer(Some(&media_type));
            match importer.identify(&media_type, &tracked.item.title, &path).await {
                Some(Ok(identified)) => found.push((media_type, identified)),
                Some(Err(reason)) => why = Some(reason),
                None => {}
            }
        }
        if found.len() > 1 {
            return Err("The name of this download fits titles of more than one media type. Import it by hand, or remove it from the queue.".into());
        }
        let Some((media_type, identified)) = found.pop() else { return Err(why.unwrap_or_else(unknown)) };
        let recorded = Recorded {
            media_type: Some(media_type),
            title_id: Some(identified.title_id),
            version_id: Some(identified.version_id),
            item_ids: identified.item_ids,
            release: bare_release(&tracked.item, tracked.protocol).ok_or_else(unknown)?,
            state: TrackedState::Downloading,
            grabbed_at: mediarr_db::now(),
        };
        match self.record_identified(stored, tracked, recorded).await {
            Ok(Some(grab)) => Ok(grab),
            Ok(None) => Err(unknown()),
            Err(error) => Err(format!("What this download is could not be recorded: {error}")),
        }
    }

    /// Stores what a download without a grab, or with one whose title was deleted, was found to
    /// be, unless somebody got to it meanwhile: a person may just have turned it away.
    async fn record_identified(
        &self,
        stored: &Stored,
        tracked: &Tracked,
        recorded: Recorded,
    ) -> Result<Option<GrabInfo>> {
        let _book = self.inner.book.lock().await;
        if !self.checking().contains(&claim_key(tracked)) {
            return Ok(None);
        }
        let grab = match &tracked.grab {
            Some(known) => self.record_title(known, recorded).await?,
            None => GrabInfo::of(&self.record_grab(stored, &tracked.item, recorded).await?),
        };
        if let Some(entry) = self.inner.tracker.lock().await.entry_mut(tracked) {
            entry.grab = Some(grab.clone());
        }
        Ok(Some(grab))
    }

    /// Gives a grab whose title was deleted, and those it takes with it, the title its download
    /// was found to be of.
    async fn record_title(&self, known: &GrabInfo, recorded: Recorded) -> Result<GrabInfo> {
        let ids = known.earlier.iter().copied().chain([known.id]);
        grab::Entity::update_many()
            .col_expr(grab::Column::TitleId, Expr::value(recorded.title_id))
            .col_expr(grab::Column::VersionId, Expr::value(recorded.version_id))
            .col_expr(grab::Column::ItemIds, Expr::value(serde_json::json!(recorded.item_ids)))
            .filter(grab::Column::Id.is_in(ids))
            .exec(self.inner.db.conn())
            .await?;
        Ok(GrabInfo {
            title_id: recorded.title_id,
            version_id: recorded.version_id,
            item_ids: recorded.item_ids,
            ..known.clone()
        })
    }

    /// Whether a finished download is where its client says. A disk that does not answer within
    /// the time limit of [`Folders`](mediarr_core::folders::Folders) counts as if it were not
    /// there. The folder around the download is asked first, so that one that hangs is waited for
    /// once and not for each download in it.
    async fn is_there(&self, path: &str) -> bool {
        let path = std::path::Path::new(path);
        if let Some(around) = path.parent() {
            self.inner.folders.identity(around).await;
        }
        self.inner.folders.identity(path).await.is_some()
    }

    /// Where a followed download lies on this machine, by its client's id for it.
    pub async fn output_path_of(&self, download_id: &str) -> Option<String> {
        let tracker = self.inner.tracker.lock().await;
        tracker
            .all()
            .filter(|t| t.item.download_id.eq_ignore_ascii_case(download_id))
            .find_map(|t| t.item.output_path.clone())
    }

    // ----- acting on what was found --------------------------------------------------------

    fn busy(&self) -> MutexGuard<'_, HashSet<Claimed>> {
        self.inner.busy.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn checking(&self) -> MutexGuard<'_, HashSet<Claimed>> {
        self.inner.checking.lock().unwrap_or_else(PoisonError::into_inner)
    }

    fn claim(&self, key: Claimed) -> Option<Claim> {
        if !self.busy().insert(key.clone()) {
            return None;
        }
        self.checking().remove(&key);
        Some(Claim { downloads: self.clone(), key })
    }

    /// The entry of a person's request, claimed. A download that is being worked on is waited
    /// for a moment, then the person is told.
    async fn claim_entry(&self, queue_id: i64) -> Result<(Tracked, Claim)> {
        let deadline = tokio::time::Instant::now() + CLAIM_WAIT;
        loop {
            let freed = self.inner.freed.notified();
            tokio::pin!(freed);
            freed.as_mut().enable();
            let title = {
                let _book = self.inner.book.lock().await;
                let tracked = self
                    .inner
                    .tracker
                    .lock()
                    .await
                    .find(queue_id)
                    .ok_or_else(|| Error::not_found(format!("queue entry {queue_id}")))?;
                match self.claim(claim_key(&tracked)) {
                    Some(claim) => return Ok((tracked, claim)),
                    None => tracked.item.title,
                }
            };
            if tokio::time::timeout_at(deadline, freed).await.is_err() {
                return Err(Error::Conflict(format!(
                    "{title} is being imported right now. This is possible again when that is done."
                )));
            }
        }
    }

    /// Whether something waits to be done.
    async fn has_due(&self) -> bool {
        let tracker = self.inner.tracker.lock().await;
        !tracker.searches.is_empty() || tracker.all().any(|t| t.due.is_some())
    }

    /// Has the command that acts on the downloads queued, when something waits for it.
    async fn process_soon(&self) {
        if !self.has_due().await {
            return;
        }
        let commands = &self.inner.commands;
        if let Err(error) = commands
            .push(crate::tasks::PROCESS, serde_json::Value::Null, Priority::High, Trigger::System)
            .await
        {
            tracing::warn!(%error, "the finished and failed downloads could not be handled");
        }
    }

    /// The next download something is to be done about, claimed, leaving out those of `done`.
    async fn take_due(&self, done: &HashSet<i64>) -> Option<(Tracked, Work, Claim)> {
        let _book = self.inner.book.lock().await;
        let mut tracker = self.inner.tracker.lock().await;
        let mut found = None;
        for tracked in tracker.clients.values_mut().flatten() {
            let Some(work) = tracked.due else { continue };
            if done.contains(&tracked.queue_id()) {
                continue;
            }
            let Some(claim) = self.claim(claim_key(tracked)) else { continue };
            let before = tracked.clone();
            // Shown at once: the work can take long.
            if work == Work::Import {
                tracked.state = TrackedState::Importing;
                tracked.status = TrackedStatus::Ok;
                tracked.messages.clear();
            }
            found = Some((before, work, claim));
            break;
        }
        found
    }

    /// Imports finished downloads, deals with failed ones and removes those that are done, one
    /// after the other until nothing waits or `stop` says so.
    pub async fn process_monitored(&self, stop: &(dyn Fn() -> bool + Send + Sync)) -> Result<String> {
        let mut done = HashSet::new();
        while !stop() {
            let search = self.inner.tracker.lock().await.searches.pop();
            if let Some(grab) = search {
                if let Err(error) = self.search_again(&grab).await {
                    tracing::warn!(%error, grab = grab.id, "no new release was searched for");
                }
                continue;
            }
            let Some((tracked, work, claim)) = self.take_due(&done).await else { break };
            done.insert(tracked.queue_id());
            self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
            if let Err(error) = self.carry_out(tracked, work).await {
                tracing::warn!(%error, "a download could not be handled");
            }
            drop(claim);
            self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(format!("{} downloads handled", done.len()))
    }

    async fn carry_out(&self, mut tracked: Tracked, work: Work) -> Result<()> {
        let stored = self.stored_clients().await?.into_iter().find(|c| c.row.id == tracked.client_id);
        let Some(stored) = stored.filter(|c| c.row.enable) else { return Ok(()) };
        let client = self.instance(&stored).await?;
        let grab = tracked.grab.clone();
        match (work, grab) {
            (Work::Import, Some(grab)) => {
                let said = tracked.reset();
                self.import(&stored, &*client, &mut tracked, &grab, &said).await;
            }
            // Safe mode came on since the check.
            (Work::Fail, _) if self.safe_mode() => return Ok(()),
            (Work::Fail, Some(grab)) => {
                let message = failure_of(&tracked.item);
                self.process_failed(&stored, &*client, &mut tracked, &grab, &message, false, true).await;
            }
            (Work::Remove, _) => {
                // It is tried at every check: what the last one said is not news.
                tracked.reset();
                // The person may have changed the client's settings since the check.
                if self.may_leave(&stored, &tracked.item) {
                    let why = "it was imported and is done seeding";
                    self.remove_from_client(&*client, &mut tracked, why).await;
                }
            }
            (Work::Import | Work::Fail, None) => return Ok(()),
        }
        self.finish(&tracked).await;
        Ok(())
    }

    /// Records what became of a download that was worked on.
    async fn finish(&self, tracked: &Tracked) {
        let _book = self.inner.book.lock().await;
        self.save(tracked).await;
        let mut tracker = self.inner.tracker.lock().await;
        if tracked.item.removed {
            tracker.drop_item(tracked.client_id, &tracked.item.download_id);
        } else {
            tracker.put_back(tracked);
        }
    }

    /// Whether a finished download can be imported.
    async fn check_completed(
        &self,
        stored: &Stored,
        tracked: &mut Tracked,
        grab: &GrabInfo,
        handling: &DownloadHandling,
        problems: &mut Vec<String>,
    ) {
        let host = self.host_of(stored);
        let Some(path) = tracked.item.output_path.clone().filter(|p| !p.trim().is_empty()) else {
            tracked.state = TrackedState::ImportBlocked;
            tracked.warn("No folder", vec!["The download client does not say where the finished download is, so it cannot be imported.".into()]);
            return;
        };
        if !paths::is_local(&path) {
            tracked.state = TrackedState::ImportBlocked;
            let message = format!(
                "{path} is not a valid path on this machine. You may need a remote path mapping for {} ({host}).",
                stored.row.name
            );
            problems.push(message.clone());
            tracked.fail("Not a path here", vec![message]);
            return;
        }
        if !self.is_there(&path).await {
            tracked.state = TrackedState::ImportBlocked;
            let message = format!(
                "{path} does not exist or cannot be read by Mediarr. Check the remote path mappings for {host} and that the user Mediarr runs as may read the download folder."
            );
            problems.push(message.clone());
            tracked.fail("Folder not found", vec![message]);
            return;
        }
        if is_working(&path, &handling.working_folders()) {
            tracked.state = TrackedState::Downloading;
            tracked.warn(
                "Still being processed",
                vec!["The download client is still unpacking or checking the download.".into()],
            );
            return;
        }
        if grab.title_id.is_none() || grab.version_id.is_none() {
            tracked.state = TrackedState::ImportBlocked;
            let why = if grab.title_id.is_none() {
                "The release was grabbed without a title of the library, so it is not known where to import it. Import it by hand."
            } else {
                "The title has no version any more that the release was grabbed for, so it is not known where to import it. Import it by hand."
            };
            tracked.warn("Nothing to import into", vec![why.into()]);
            return;
        }
        tracked.state = TrackedState::ImportPending;
    }

    /// Hands a finished download to its importer. `said` is what the attempt before said about
    /// it.
    async fn import(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        tracked: &mut Tracked,
        grab: &GrabInfo,
        said: &[StatusMessage],
    ) {
        tracked.state = TrackedState::Importing;
        tracked.attempted = true;
        let Some(output_path) = tracked.item.output_path.clone() else {
            tracked.state = TrackedState::ImportBlocked;
            tracked.warn(
                "No folder",
                vec!["The download client does not say where the finished download is.".into()],
            );
            return;
        };
        let downloaded = std::path::PathBuf::from(&output_path);
        // A download that is itself such a file is not handed to the importer.
        if let Some(class) = unsafe_class(&downloaded)
            && self.inner.fs.metadata(&downloaded).await.is_ok_and(|meta| meta.is_file())
        {
            let file = paths::file_name(&output_path).to_string();
            self.refuse_unsafe(stored, client, tracked, grab, (class, file)).await;
            return;
        }
        let Some(release) = grab.release.clone() else {
            tracked.state = TrackedState::ImportBlocked;
            tracked.fail(
                "Release unknown",
                vec!["The grab of this download no longer says which release it was.".into()],
            );
            return;
        };
        let source_title = release.title.clone();
        let job = ImportJob {
            grab_id: grab.id,
            media_type: grab.media_type.clone(),
            title_id: grab.title_id,
            version_id: grab.version_id,
            item_ids: grab.item_ids.clone(),
            protocol: tracked.protocol,
            release,
            output_path,
            // Another version of the title still has to find the files where they are.
            can_move_files: tracked.item.can_move_files
                && !self.inner.tracker.lock().await.wanted_by_another(tracked),
            client_name: tracked.client_name.clone(),
            download_id: tracked.item.download_id.clone(),
        };
        let outcome = self.importer(grab.media_type.as_deref()).import(&job).await;
        // What else lies beside the media does no harm, as it is not taken into the library.
        // Only a download without any media is looked through.
        if outcome.files.is_empty()
            && !outcome.already_imported
            && let Some(found) = self.unsafe_file(&downloaded).await
        {
            self.refuse_unsafe(stored, client, tracked, grab, found).await;
            return;
        }
        if outcome.complete() {
            tracked.state = TrackedState::Imported;
            tracked.reset();
            self.announce_imported(grab, &source_title, &outcome.files);
            self.after_import(stored, client, tracked).await;
            return;
        }
        tracked.state = TrackedState::ImportBlocked;
        let failures: Vec<String> = outcome
            .files
            .iter()
            .filter(|f: &&ImportedFile| !f.imported)
            .map(|f| format!("{}: {}", paths::file_name(&f.path), f.errors.join("; ")))
            .collect();
        if outcome.files.is_empty() {
            tracked.warn("Nothing to import", vec!["No media files were found in the download.".into()]);
        } else if outcome.imported_any() {
            let event = serde_json::json!({
                "grabId": grab.id,
                "titleId": grab.title_id,
                "message": failures.join("; "),
            });
            tracked.warn("Not every file was imported", failures);
            // The import is tried again at every check until a person or the missing file settles
            // it. Only news goes to the history.
            if tracked.messages.last().is_some_and(|now| !said.contains(now)) {
                self.inner.events.publish("importIncomplete", Action::Created, Some(grab.id), &event);
            }
        } else {
            tracked.warn("The download could not be imported", failures);
        }
    }

    fn announce_imported(&self, grab: &GrabInfo, source_title: &str, files: &[ImportedFile]) {
        self.inner.events.publish(
            "downloadImported",
            Action::Created,
            Some(grab.id),
            &serde_json::json!({
                "grabId": grab.id,
                "titleId": grab.title_id,
                "versionId": grab.version_id,
                "sourceTitle": source_title,
                "files": files,
            }),
        );
    }

    /// What happens to a download in its client once it is imported.
    async fn after_import(&self, stored: &Stored, client: &dyn DownloadClient, tracked: &mut Tracked) {
        // Moved or removed now, another version would not find it any more.
        if self.inner.tracker.lock().await.wanted_by_another(tracked) {
            return;
        }
        match client.mark_imported(&tracked.item).await {
            Ok(()) | Err(Error::Unsupported(_)) => {}
            Err(error) => tracked.warn("The post-import category could not be set", vec![error.to_string()]),
        }
        if self.may_leave(stored, &tracked.item) {
            self.remove_from_client(client, tracked, "it was imported").await;
        }
    }

    /// Whether the files of a download may be moved away from its client, as an import of the
    /// handling is told; not while another version waits for them. `None` for an id that is not
    /// followed.
    pub async fn can_move_files(&self, download_id: &str) -> Option<bool> {
        let tracker = self.inner.tracker.lock().await;
        let mut of_id =
            tracker.all().filter(|t| t.item.download_id.eq_ignore_ascii_case(download_id)).peekable();
        of_id.peek()?;
        Some(of_id.all(|t| t.item.can_move_files && !tracker.wanted_by_another(t)))
    }

    /// Finishes a download whose files a person has imported, all of them: it counts as imported
    /// for every version that waits for it, gets the post-import category and leaves its client
    /// under the same rules as after an import of the handling. Nothing is done for an id that
    /// is not followed.
    ///
    /// To be called when the import is over, not while the title's files are still held.
    pub async fn imported_by_hand(&self, download_id: &str) -> Result<()> {
        self.inner.events.allow_change()?;
        let waiting: Vec<i64> = self
            .inner
            .tracker
            .lock()
            .await
            .all()
            .filter(|t| t.item.download_id.eq_ignore_ascii_case(download_id) && !t.state.is_finished())
            .map(Tracked::queue_id)
            .collect();
        for queue_id in waiting {
            let (mut tracked, _claim) = self.claim_entry(queue_id).await?;
            if tracked.state.is_finished() {
                continue;
            }
            let (stored, client) = self.client_of(&tracked).await?;
            tracked.state = TrackedState::Imported;
            tracked.reset();
            match &tracked.grab {
                Some(grab) if grab.title_id.is_some() => {
                    let release = grab.release.as_ref().map_or(&tracked.item.title, |r| &r.title);
                    self.announce_imported(grab, release, &[]);
                }
                Some(_) => {}
                // Found in the client and never grabbed: without a grab of its own it would be
                // new again at the next check.
                None => {
                    if let Some(release) = bare_release(&tracked.item, tracked.protocol) {
                        let recorded = Recorded {
                            media_type: None,
                            title_id: None,
                            version_id: None,
                            item_ids: Vec::new(),
                            release,
                            state: TrackedState::Imported,
                            grabbed_at: mediarr_db::now(),
                        };
                        let row = self.record_grab(&stored, &tracked.item, recorded).await?;
                        tracked.grab = Some(GrabInfo::of(&row));
                    }
                }
            }
            self.after_import(&stored, &*client, &mut tracked).await;
            self.finish(&tracked).await;
            self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
        }
        Ok(())
    }

    /// A download with a file no release of media should hold and nothing to import. The
    /// indexer decides whether it fails (and is blocklisted and searched for again) or waits
    /// for a person.
    async fn refuse_unsafe(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        tracked: &mut Tracked,
        grab: &GrabInfo,
        (class, file): (UnsafeFile, String),
    ) {
        let message = match class {
            UnsafeFile::Executable => format!("Caution: found the executable file {file}"),
            UnsafeFile::Dangerous => format!("Caution: found the potentially dangerous file {file}"),
        };
        let fails = match (grab.release.as_ref().and_then(|r| r.indexer_id), self.indexer_fetch()) {
            (Some(indexer_id), Some(through)) => through
                .setting(indexer_id, "failDownloads")
                .await
                .and_then(|value| value.as_array().cloned())
                .is_some_and(|chosen| {
                    chosen.iter().any(|c| {
                        c.as_i64().or_else(|| c.as_str().and_then(|t| t.trim().parse().ok()))
                            == Some(class as i64)
                    })
                }),
            _ => false,
        };
        if fails && self.safe_mode() {
            tracked.state = TrackedState::ImportBlocked;
            tracked.warn("Unsafe file", vec![message, AFTER_SAFE_MODE.into()]);
        } else if fails {
            tracked.state = TrackedState::FailedPending;
            self.process_failed(stored, client, tracked, grab, &message, false, true).await;
        } else {
            tracked.state = TrackedState::ImportBlocked;
            tracked.warn("Unsafe file", vec![message]);
        }
    }

    async fn remove_from_client(&self, client: &dyn DownloadClient, tracked: &mut Tracked, why: &str) {
        match client.remove(&tracked.item, true).await {
            Ok(()) => {
                tracing::info!(download = %tracked.item.title, client = %tracked.client_name, why, "removed a download from its client");
                tracked.item.removed = true;
            }
            Err(error) => {
                tracing::warn!(download = %tracked.item.title, %error, "a download could not be removed from its client");
                tracked.warn(NOT_REMOVED, vec![error.to_string()]);
            }
        }
    }

    /// The first executable or potentially dangerous file in a finished download, looked for
    /// a few folders deep.
    async fn unsafe_file(&self, path: &std::path::Path) -> Option<(UnsafeFile, String)> {
        let mut folders = vec![(path.to_path_buf(), 0usize)];
        let mut looked = 0usize;
        if let Some(class) = unsafe_class(path) {
            return Some((class, paths::file_name(&path.to_string_lossy()).to_string()));
        }
        while let Some((folder, depth)) = folders.pop() {
            let Ok(entries) = self.inner.fs.read_dir_through_links(&folder).await else { continue };
            for entry in entries {
                looked += 1;
                if looked > 5000 {
                    return None;
                }
                if entry.is_dir && depth < 4 {
                    folders.push((entry.path.clone(), depth + 1));
                } else if entry.is_file
                    && let Some(class) = unsafe_class(&entry.path)
                {
                    return Some((class, entry.file_name.to_string_lossy().into_owned()));
                }
            }
        }
        None
    }

    /// A failed download: blocklisted, announced, removed when the client is set to, and
    /// searched for again.
    #[allow(clippy::too_many_arguments)]
    async fn process_failed(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        tracked: &mut Tracked,
        grab: &GrabInfo,
        message: &str,
        skip_redownload: bool,
        may_remove: bool,
    ) {
        tracked.state = TrackedState::Failed;
        tracked.reset();
        tracked.fail("Download failed", vec![message.to_string()]);
        let hash = (tracked.protocol == Protocol::Torrent).then_some(tracked.item.download_id.as_str());
        self.note_failed(grab, message, hash, &tracked.client_name).await;
        tracing::info!(download = %tracked.item.title, client = %tracked.client_name, message, "a download failed");
        if may_remove
            && stored.row.remove_failed_downloads
            && tracked.item.can_be_removed
            && !tracked.item.removed
            && !self.inner.tracker.lock().await.wanted_by_another(tracked)
        {
            self.remove_from_client(client, tracked, "it failed").await;
        }
        if !skip_redownload {
            // The search reads the grabs, and the failed one is no longer on its way.
            self.save(tracked).await;
            // The search asks the queue what is on its way already. The failed download must not
            // count as that, or no replacement is found better than it.
            self.inner.tracker.lock().await.set_state(
                tracked.client_id,
                tracked.queue_id,
                TrackedState::FailedPending,
            );
            self.redownload(grab, tracked).await;
        }
    }

    /// Blocklists the release of a failed download, whose id is `hash` when it is a torrent, and
    /// tells of the failure.
    async fn note_failed(&self, grab: &GrabInfo, message: &str, hash: Option<&str>, client_name: &str) {
        if let Some(release) = &grab.release {
            let block = Block {
                release,
                media_type: grab.media_type.as_deref(),
                title_id: grab.title_id,
                version_id: grab.version_id,
                item_ids: &grab.item_ids,
                message,
                info_hash: hash.filter(|h| h.len() == 40).or(release.info_hash.as_deref()),
                download_client: Some(client_name),
            };
            match self.inner.blocklist.add(block).await {
                Ok(id) => {
                    self.inner.events.publish(
                        "blocklist",
                        Action::Created,
                        Some(id),
                        &serde_json::Value::Null,
                    );
                }
                Err(error) => tracing::warn!(%error, "a failed release could not be blocklisted"),
            }
        }
        self.inner.events.publish(
            "downloadFailed",
            Action::Created,
            Some(grab.id),
            &serde_json::json!({ "grabId": grab.id, "titleId": grab.title_id, "message": message }),
        );
    }

    /// Whether the settings have another release searched for in place of a failed one.
    fn redownloads(&self, grab: &GrabInfo) -> bool {
        let handling = self.handling();
        let source = grab.release.as_ref().map(|r| r.source).unwrap_or_default();
        handling.auto_redownload_failed
            && (source != ReleaseSource::InteractiveSearch
                || handling.auto_redownload_failed_from_interactive_search)
    }

    async fn redownload(&self, grab: &GrabInfo, tracked: &mut Tracked) {
        if !self.redownloads(grab) {
            return;
        }
        if let Err(error) = self.search_again(grab).await {
            tracked.warn("No new release was searched for", vec![error.to_string()]);
        }
    }

    async fn search_again(&self, grab: &GrabInfo) -> Result<()> {
        let (Some(media_type), Some(title_id)) = (grab.media_type.as_deref(), grab.title_id) else {
            return Err(Error::invalid("the release was not grabbed for a title of the library"));
        };
        let Some(search) = self.redownloader() else {
            return Err(Error::Unsupported("no search for releases is set up in this Mediarr".into()));
        };
        search.search(media_type, title_id, grab.version_id, &grab.item_ids).await.map_err(Error::Invalid)
    }

    /// Writes a tracked download's state to its grab.
    async fn save(&self, tracked: &Tracked) {
        let Some(grab) = &tracked.grab else { return };
        let now = mediarr_db::now();
        let row = grab::ActiveModel {
            id: Set(grab.id),
            state: Set(tracked.state.as_str().into()),
            status: Set(tracked.status.as_str().into()),
            status_messages: Set(serde_json::to_value(&tracked.messages).unwrap_or_default()),
            output_path: Set(tracked.item.output_path.clone()),
            updated_at: Set(now),
            finished_at: Set(tracked.state.is_finished().then_some(now)),
            ..Default::default()
        };
        if let Err(error) = row.update(self.inner.db.conn()).await {
            tracing::warn!(%error, grab = grab.id, "the state of a download could not be stored");
        }
        for id in &grab.earlier {
            let row = grab::ActiveModel {
                id: Set(*id),
                state: Set(tracked.state.as_str().into()),
                updated_at: Set(now),
                finished_at: Set(tracked.state.is_finished().then_some(now)),
                ..Default::default()
            };
            if let Err(error) = row.update(self.inner.db.conn()).await {
                tracing::warn!(%error, grab = id, "the state of a download could not be stored");
            }
        }
    }

    // ----- the queue -----------------------------------------------------------------------

    fn queue_item(tracked: &Tracked, names: &HashMap<i64, String>) -> QueueItem {
        let grab = tracked.grab.as_ref();
        let release = grab.and_then(|g| g.release.as_ref());
        let now = mediarr_db::now();
        QueueItem {
            id: tracked.queue_id(),
            download_client_id: tracked.client_id,
            download_client: tracked.client_name.clone(),
            download_id: tracked.item.download_id.clone(),
            protocol: tracked.protocol,
            title: tracked.item.title.clone(),
            grabbed: grab.is_some(),
            grab_id: grab.map(|g| g.id),
            media_type: grab.and_then(|g| g.media_type.clone()),
            title_id: grab.and_then(|g| g.title_id),
            title_name: grab.and_then(|g| g.title_id).and_then(|id| names.get(&id).cloned()),
            version_id: grab.and_then(|g| g.version_id),
            item_ids: grab.map(|g| g.item_ids.clone()).unwrap_or_default(),
            quality: release.and_then(|r| r.quality.clone()),
            languages: release.map(|r| r.languages.clone()).unwrap_or_default(),
            indexer: release.and_then(|r| r.indexer.clone()),
            category: tracked.item.category.clone(),
            size: tracked.item.total_size,
            size_left: tracked.item.remaining_size,
            time_left: tracked.item.remaining_time,
            // A client can name a time no date holds.
            estimated_completion: tracked
                .item
                .remaining_time
                .and_then(Duration::try_seconds)
                .and_then(|left| now.checked_add_signed(left)),
            seed_ratio: tracked.item.seed_ratio,
            added: grab.map(|g| g.grabbed_at).unwrap_or(tracked.first_seen),
            status: tracked.item.status,
            tracked_state: tracked.state,
            tracked_status: tracked.status,
            status_messages: tracked.messages.clone(),
            error_message: tracked.item.message.clone(),
            output_path: tracked.item.output_path.clone(),
            seeds: tracked.item.seeds,
            peers: tracked.item.peers,
            fetching_metadata: tracked.item.fetching_metadata,
        }
    }

    /// One page of the queue: what Mediarr follows that is not finished, and the releases
    /// that wait to be grabbed, oldest first.
    pub async fn queue(
        &self,
        paging: Paging,
        media_type: Option<&str>,
        include_unknown: bool,
    ) -> Result<Page<QueueItem>> {
        enum Entry {
            Tracked(Box<Tracked>),
            Pending(Box<QueueItem>),
        }
        let mut entries: Vec<(DateTime<Utc>, i64, Entry)> = {
            let tracker = self.inner.tracker.lock().await;
            tracker
                .all()
                .filter(|t| !matches!(t.state, TrackedState::Imported | TrackedState::Ignored))
                .filter(|t| include_unknown || t.grab.is_some())
                .filter(|t| {
                    media_type
                        .is_none_or(|m| t.grab.as_ref().and_then(|g| g.media_type.as_deref()) == Some(m))
                })
                .map(|t| {
                    let added = t.grab.as_ref().map(|g| g.grabbed_at).unwrap_or(t.first_seen);
                    (added, t.queue_id(), Entry::Tracked(Box::new(t.clone())))
                })
                .collect()
        };
        if let Some(pending) = self.pending() {
            entries.extend(
                pending
                    .queue_items(media_type)
                    .await?
                    .into_iter()
                    .map(|item| (item.added, item.id, Entry::Pending(Box::new(item)))),
            );
        }
        entries.sort_by_key(|(added, id, _)| (*added, *id));
        let total = entries.len() as u64;
        let start = usize::try_from(paging.offset()).unwrap_or(usize::MAX).min(entries.len());
        let end = start.saturating_add(paging.page_size() as usize).min(entries.len());
        let page: Vec<Entry> = entries.drain(start..end).map(|(_, _, entry)| entry).collect();
        let ids: Vec<i64> = page
            .iter()
            .filter_map(|e| match e {
                Entry::Tracked(t) => t.grab.as_ref().and_then(|g| g.title_id),
                Entry::Pending(_) => None,
            })
            .collect();
        let names = title_names(&self.inner.db, &ids).await?;
        Ok(paging.page_of(
            total,
            page.into_iter()
                .map(|e| match e {
                    Entry::Tracked(t) => Self::queue_item(&t, &names),
                    Entry::Pending(item) => *item,
                })
                .collect(),
        ))
    }

    /// How each client has answered when it was asked for its downloads. One that has not
    /// answered since the start is not among them.
    pub async fn client_answers(&self) -> HashMap<i64, Answers> {
        self.inner.tracker.lock().await.answered.clone()
    }

    pub async fn queue_summary(&self) -> QueueSummary {
        let mut summary = QueueSummary::default();
        {
            let tracker = self.inner.tracker.lock().await;
            for t in
                tracker.all().filter(|t| !matches!(t.state, TrackedState::Imported | TrackedState::Ignored))
            {
                summary.total += 1;
                match t.status {
                    TrackedStatus::Warning => summary.warnings += 1,
                    TrackedStatus::Error => summary.errors += 1,
                    TrackedStatus::Ok => {}
                }
                if t.grab.is_none() {
                    summary.unknown += 1;
                }
            }
        }
        if let Some(pending) = self.pending() {
            match pending.queue_items(None).await {
                Ok(items) => summary.total += items.len() as u64,
                Err(error) => tracing::debug!(%error, "the waiting releases could not be counted"),
            }
        }
        summary
    }

    /// Sends a release that waits to be grabbed to a download client now (upstream's
    /// queue grab).
    pub async fn grab_from_queue(&self, queue_id: i64) -> Result<()> {
        self.inner.events.allow_change()?;
        let Some(pending) = self.pending() else {
            return Err(Error::not_found(format!("waiting release {queue_id}")));
        };
        if pending.grab(queue_id).await? {
            Ok(())
        } else {
            Err(Error::not_found(format!("waiting release {queue_id}")))
        }
    }

    /// The client a download is in.
    async fn client_of(&self, tracked: &Tracked) -> Result<(Stored, Arc<dyn DownloadClient>)> {
        let stored = self
            .stored_clients()
            .await?
            .into_iter()
            .find(|c| c.row.id == tracked.client_id)
            .ok_or_else(|| Error::not_found(format!("download client {}", tracked.client_id)))?;
        let client = self.instance(&stored).await?;
        Ok((stored, client))
    }

    /// Removes an entry from the queue.
    ///
    /// It runs to its end even when the caller is dropped, as a request is when the browser
    /// closes: half done, the download would be gone from its client and still in the queue.
    pub async fn remove_from_queue(&self, queue_id: i64, removal: QueueRemoval) -> Result<()> {
        let downloads = self.clone();
        tokio::spawn(async move { downloads.remove_entry(queue_id, removal).await })
            .await
            .map_err(|error| Error::Internal(format!("the removal did not finish: {error}")))?
    }

    async fn remove_entry(&self, queue_id: i64, removal: QueueRemoval) -> Result<()> {
        self.inner.events.allow_change()?;
        if queue_id < 0 {
            // A release that waits to be grabbed.
            return match self.pending() {
                Some(pending) if pending.remove(queue_id, removal.blocklist).await? => Ok(()),
                _ => Err(Error::not_found(format!("queue entry {queue_id}"))),
            };
        }
        if self.inner.tracker.lock().await.taken_along.remove(&queue_id).is_some() {
            return Ok(());
        }
        let (mut tracked, claim) = self.claim_entry(queue_id).await?;
        let (stored, client) = self.client_of(&tracked).await?;
        // Refused before anything is taken out of the client.
        if removal.blocklist && tracked.grab.is_none() {
            return Err(Error::invalid(
                "Mediarr did not grab this download, so it does not know the release to blocklist",
            ));
        }
        // Of a download that was only just grabbed, the client may know more by now, such as
        // where its files are.
        if !tracked.listed
            && (removal.remove_from_client || removal.change_category)
            && let Some(item) = client
                .items()
                .await?
                .into_iter()
                .find(|i| i.download_id.eq_ignore_ascii_case(&tracked.item.download_id))
        {
            tracked.item = item;
        }
        if removal.remove_from_client {
            client.remove(&tracked.item, true).await?;
            tracked.item.removed = true;
        } else if removal.change_category {
            match client.mark_imported(&tracked.item).await {
                Ok(()) => {}
                Err(Error::Unsupported(_)) => {
                    return Err(Error::invalid(format!(
                        "{} has no post-import category to move the download to",
                        stored.row.name
                    )));
                }
                Err(error) => return Err(error),
            }
        }
        // What leaves the client, or Mediarr's category in it, is gone for every version that
        // waits for it; a removal from the queue alone is about this one.
        let whole = removal.remove_from_client || removal.change_category;
        // Left in the client, a download Mediarr did not grab would be found again and taken in
        // after all: that it was turned away has to be recorded.
        let turned_away = tracked.grab.is_none() && !tracked.item.removed;
        let others: Vec<Tracked> = match whole {
            true => self.inner.tracker.lock().await.others(&tracked).cloned().collect(),
            false => Vec::new(),
        };
        self.dismiss(&stored, &*client, &mut tracked, removal).await;
        let mut along = Vec::new();
        for mut other in others.into_iter().filter(|t| !t.state.is_finished()) {
            other.item.removed = tracked.item.removed;
            self.dismiss(&stored, &*client, &mut other, removal).await;
            along.push(other);
        }
        {
            let _book = self.inner.book.lock().await;
            self.save(&tracked).await;
            if turned_away && let Some(release) = bare_release(&tracked.item, tracked.protocol) {
                let recorded = Recorded {
                    media_type: None,
                    title_id: None,
                    version_id: None,
                    item_ids: Vec::new(),
                    release,
                    state: TrackedState::Ignored,
                    grabbed_at: mediarr_db::now(),
                };
                self.record_grab(&stored, &tracked.item, recorded).await?;
            }
            for other in &along {
                self.save(other).await;
            }
            let mut tracker = self.inner.tracker.lock().await;
            if whole {
                let grabs = along.iter().filter_map(|t| Some((t.queue_id(), t.grab.clone()?)));
                tracker.taken_along.extend(grabs);
                tracker.drop_item(tracked.client_id, &tracked.item.download_id);
            } else {
                tracker.drop_entry(tracked.client_id, queue_id);
            }
        }
        drop(claim);
        self.inner.events.deleted("queue", queue_id);
        for other in &along {
            self.inner.events.deleted("queue", other.queue_id());
        }
        self.process_soon().await;
        Ok(())
    }

    /// Settles what a removal from the queue means for one version of a download.
    async fn dismiss(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        tracked: &mut Tracked,
        removal: QueueRemoval,
    ) {
        match (removal.blocklist, tracked.grab.clone()) {
            (true, Some(grab)) => {
                self.process_failed(
                    stored,
                    client,
                    tracked,
                    &grab,
                    "Removed from the queue and blocklisted by a person",
                    true,
                    false,
                )
                .await;
                // The search can take minutes, which the person does not wait for.
                if !removal.skip_redownload && self.redownloads(&grab) {
                    self.inner.tracker.lock().await.searches.push(grab);
                }
            }
            (_, grab) => {
                tracked.state = TrackedState::Ignored;
                tracked.reset();
                if let Some(grab) = grab {
                    self.inner.events.publish(
                        "downloadIgnored",
                        Action::Created,
                        Some(grab.id),
                        &serde_json::json!({ "grabId": grab.id, "titleId": grab.title_id, "message": "Removed from the queue by a person" }),
                    );
                }
            }
        }
    }

    /// Treats a download that has left the queue as failed, by the record of its grab in the
    /// history: the release is blocklisted, and another one is searched for when the settings
    /// say so. Its client is left alone, and so are the files imported from it. False when it is
    /// not known what was grabbed.
    pub async fn fail_grabbed(&self, record: &HistoryRecord) -> Result<bool> {
        self.inner.events.allow_change()?;
        let mut failed: Vec<(GrabInfo, grab::Model)> = Vec::new();
        for row in self.grabs_recorded(record).await? {
            // One whose client no longer lists it still counts as on its way, and no release
            // would be found better than it.
            if row.finished_at.is_none() {
                let now = mediarr_db::now();
                let update = grab::ActiveModel {
                    id: Set(row.id),
                    state: Set(TrackedState::Failed.as_str().into()),
                    updated_at: Set(now),
                    finished_at: Set(Some(now)),
                    ..Default::default()
                };
                update.update(self.inner.db.conn()).await?;
            }
            let grab = GrabInfo::of(&row);
            match failed.iter_mut().find(|(known, _)| known.version_id == grab.version_id) {
                Some((known, _)) => {
                    known.item_ids.extend(grab.item_ids);
                    known.item_ids.sort_unstable();
                    known.item_ids.dedup();
                }
                None => failed.push((grab, row)),
            }
        }
        let known = !failed.is_empty();
        for (grab, row) in failed {
            let message = "Marked as failed by a person";
            let hash = row.download_id.as_deref().filter(|_| row.protocol == Protocol::Torrent.as_str());
            self.note_failed(&grab, message, hash, &row.client_name).await;
            tracing::info!(download = %row.source_title, client = %row.client_name, message, "a download failed");
            if self.redownloads(&grab) {
                self.inner.tracker.lock().await.searches.push(grab);
            }
        }
        // The search can take minutes, which the person does not wait for.
        self.process_soon().await;
        Ok(known)
    }

    /// The grab a queue entry came from, when Mediarr grabbed it. Also known of an entry that
    /// has just left the queue together with another one: whoever goes through several entries
    /// comes to it only then.
    pub async fn grab_of(&self, queue_id: i64) -> Result<GrabInfo> {
        let tracker = self.inner.tracker.lock().await;
        let Some(tracked) = tracker.find(queue_id) else {
            let along = tracker.taken_along.get(&queue_id).cloned();
            return along.ok_or_else(|| Error::not_found(format!("queue entry {queue_id}")));
        };
        tracked.grab.ok_or_else(|| {
            Error::invalid("Mediarr did not grab this download, so it does not know what it was for")
        })
    }

    /// Searches for another release of what a grab was for, whatever the setting to search
    /// again after a failed download says.
    pub async fn search_instead_of(&self, grab: &GrabInfo) -> Result<()> {
        self.inner.events.allow_change()?;
        self.search_again(grab).await
    }

    /// Tries a stuck entry again: a blocked import is checked and imported again; for a
    /// failed download another release is searched for. It can import, so whoever may be
    /// dropped before it is done runs it in a task of its own.
    pub async fn retry(&self, queue_id: i64) -> Result<QueueItem> {
        self.inner.events.allow_change()?;
        let (mut tracked, claim) = self.claim_entry(queue_id).await?;
        let (stored, client) = self.client_of(&tracked).await?;
        let Some(grab) = tracked.grab.clone() else {
            return Err(Error::invalid(
                "Mediarr did not grab this download, so it does not know what to import it as",
            ));
        };
        match tracked.state {
            TrackedState::Failed | TrackedState::FailedPending => {
                self.search_again(&grab).await?;
            }
            TrackedState::ImportBlocked
            | TrackedState::ImportPending
            | TrackedState::Importing
            | TrackedState::Downloading => {
                if tracked.item.status != ItemStatus::Completed {
                    return Err(Error::invalid("the download is not finished yet"));
                }
                let handling = self.handling();
                let mut problems = Vec::new();
                let said = tracked.reset();
                if locate(&*client, &mut tracked).await {
                    self.check_completed(&stored, &mut tracked, &grab, &handling, &mut problems).await;
                }
                if tracked.state == TrackedState::ImportPending {
                    self.inner.tracker.lock().await.set_state(
                        tracked.client_id,
                        tracked.queue_id,
                        TrackedState::Importing,
                    );
                    self.import(&stored, &*client, &mut tracked, &grab, &said).await;
                }
            }
            TrackedState::Imported | TrackedState::Ignored => {
                return Err(Error::invalid("there is nothing to retry: the download was dealt with"));
            }
        }
        let names = title_names(&self.inner.db, &grab.title_id.into_iter().collect::<Vec<_>>()).await?;
        let item = Self::queue_item(&tracked, &names);
        self.finish(&tracked).await;
        drop(claim);
        self.inner.events.publish("queue", Action::Updated, Some(queue_id), &item);
        Ok(item)
    }

    /// Imported downloads their client would not give up: the client, the download and why. The
    /// queue no longer shows them.
    pub(crate) async fn not_removed(&self) -> Vec<(String, String, String)> {
        let tracker = self.inner.tracker.lock().await;
        tracker
            .all()
            .filter(|t| t.state == TrackedState::Imported)
            .filter_map(|t| {
                let said = t.messages.iter().find(|m| m.title == NOT_REMOVED)?;
                Some((t.client_name.clone(), t.item.title.clone(), said.messages.join("; ")))
            })
            .collect()
    }

    /// Problems with download folders found while following downloads, by client.
    pub(crate) async fn path_problems(&self) -> HashMap<i64, Vec<String>> {
        self.inner.tracker.lock().await.path_problems.clone()
    }
}

/// Files no release of media should hold (upstream's `FailDownloads`); the numbers are the
/// values of the indexers' `failDownloads` setting.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UnsafeFile {
    Executable = 0,
    Dangerous = 1,
}

fn unsafe_class(path: &std::path::Path) -> Option<UnsafeFile> {
    let extension = path.extension()?.to_str()?.to_ascii_lowercase();
    match extension.as_str() {
        "bat" | "cmd" | "exe" | "sh" => Some(UnsafeFile::Executable),
        "arj" | "lnk" | "lzh" | "ps1" | "scr" | "vbs" | "zipx" => Some(UnsafeFile::Dangerous),
        _ => None,
    }
}
