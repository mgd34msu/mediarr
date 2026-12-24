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
//! What is tracked is kept in memory and its state written to the grab, so that after a
//! restart nothing is imported twice.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use mediarr_core::events::Action;
use mediarr_core::paging::{Page, Paging};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};

use crate::blocklist::{Block, title_names};
use crate::clients::DownloadClient;
use crate::entity::grab;
use crate::error::{Error, Result};
use crate::import::{ImportJob, ImportedFile};
use crate::model::{ClientItem, ItemStatus, Protocol, Release, ReleaseSource};
use crate::paths;
use crate::service::Downloads;
use crate::settings::DownloadHandling;
use crate::store::Stored;

/// Grabs older than this are not matched to downloads any more.
const GRAB_MEMORY_DAYS: i64 = 180;

/// How long a grabbed download is followed without its client listing it. Some clients take a
/// moment to show what they were sent.
const UNLISTED_SECONDS: i64 = 60;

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
}

impl GrabInfo {
    fn of(row: &grab::Model) -> Self {
        Self {
            id: row.id,
            media_type: row.media_type.clone(),
            title_id: row.title_id,
            version_id: row.version_id,
            item_ids: serde_json::from_value(row.item_ids.clone()).unwrap_or_default(),
            release: serde_json::from_value(row.release.clone()).ok(),
            grabbed_at: row.grabbed_at,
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
}

impl Tracked {
    /// A download as it is known from its grab, before its client was asked for it.
    fn grabbed(stored: &Stored, row: &grab::Model, item: ClientItem) -> Self {
        Self {
            client_id: stored.row.id,
            client_name: stored.row.name.clone(),
            protocol: stored.protocol(),
            item,
            previous: None,
            grab: Some(GrabInfo::of(row)),
            state: TrackedState::Downloading,
            status: TrackedStatus::Ok,
            messages: Vec::new(),
            first_seen: row.grabbed_at,
            listed: false,
            located: false,
        }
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

    /// Forgets what was said about it, and gives that back.
    fn reset(&mut self) -> Vec<StatusMessage> {
        self.status = TrackedStatus::Ok;
        std::mem::take(&mut self.messages)
    }

    /// The queue's id for it: the same for as long as the download is in the client.
    pub fn queue_id(&self) -> i64 {
        queue_id(self.client_id, &self.item.download_id)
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

/// What is tracked, by client.
#[derive(Debug, Default)]
pub struct Tracker {
    clients: BTreeMap<i64, Vec<Tracked>>,
    /// Problems with the paths clients gave, by client: for the remote path mapping check.
    pub(crate) path_problems: HashMap<i64, Vec<String>>,
}

impl Tracker {
    pub fn forget_client(&mut self, client_id: i64) {
        self.clients.remove(&client_id);
        self.path_problems.remove(&client_id);
    }

    pub fn all(&self) -> impl Iterator<Item = &Tracked> {
        self.clients.values().flatten()
    }

    fn find(&self, queue_id: i64) -> Option<Tracked> {
        self.all().find(|t| t.queue_id() == queue_id).cloned()
    }

    fn drop_item(&mut self, client_id: i64, download_id: &str) {
        if let Some(list) = self.clients.get_mut(&client_id) {
            list.retain(|t| !t.item.download_id.eq_ignore_ascii_case(download_id));
        }
    }

    /// Sets the state others see of a download while it is still being dealt with.
    fn set_state(&mut self, client_id: i64, download_id: &str, state: TrackedState) {
        let list = self.clients.get_mut(&client_id).into_iter().flatten();
        for tracked in list.filter(|t| t.item.download_id.eq_ignore_ascii_case(download_id)) {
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

fn is_working(path: &str, working: &[String]) -> bool {
    let name = paths::file_name(path);
    working.iter().any(|w| name.starts_with(w.as_str()) || path.split(['/', '\\']).any(|part| part == w))
}

impl Downloads {
    /// Asks every usable client for its downloads and handles them.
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
            let items = match client.items().await {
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
            if let Err(error) = self.track_client(&stored, &*client, items, &handling).await {
                tracing::warn!(client = %stored.row.name, %error, "the downloads of a client could not be handled");
            }
        }
        {
            let mut tracker = self.inner.tracker.lock().await;
            tracker.clients.retain(|id, _| known.contains(id));
            tracker.path_problems.retain(|id, _| known.contains(id));
        }
        self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
        Ok(if failed.is_empty() {
            format!("{seen} downloads checked")
        } else {
            format!("{seen} downloads checked; could not be read: {}", failed.join(", "))
        })
    }

    /// Follows a grabbed download from the moment its client took it. Until the client is asked
    /// for its downloads again, the next search would otherwise not know that something is on its
    /// way, and grab once more.
    pub(crate) async fn follow(&self, stored: &Stored, row: &grab::Model, size: Option<i64>) {
        let Some(download_id) = &row.download_id else { return };
        let mut tracker = self.inner.tracker.lock().await;
        let list = tracker.clients.entry(stored.row.id).or_default();
        match list.iter_mut().find(|t| t.item.download_id.eq_ignore_ascii_case(download_id)) {
            // The client had it already: what is known of it stays, but it is for this grab now.
            Some(known) if known.grab.is_none() || known.state.is_finished() => {
                *known =
                    Tracked { listed: known.listed, ..Tracked::grabbed(stored, row, known.item.clone()) };
            }
            Some(_) => {}
            None => {
                let mut item = ClientItem::new(download_id, &row.source_title, ItemStatus::Queued);
                item.total_size = size.unwrap_or(0);
                item.remaining_size = item.total_size;
                list.push(Tracked::grabbed(stored, row, item));
            }
        }
    }

    async fn track_client(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        items: Vec<ClientItem>,
        handling: &DownloadHandling,
    ) -> Result<()> {
        let id = stored.row.id;
        let since = mediarr_db::now() - Duration::days(GRAB_MEMORY_DAYS);
        let grabs = grab::Entity::find()
            .filter(grab::Column::ClientId.eq(id))
            .filter(grab::Column::GrabbedAt.gt(since))
            .all(self.inner.db.conn())
            .await?;
        let previous: Vec<Tracked> =
            self.inner.tracker.lock().await.clients.get(&id).cloned().unwrap_or_default();
        let mut next = Vec::with_capacity(items.len());
        let mut problems = Vec::new();
        let mut gone = Vec::new();
        for item in items {
            let before = previous.iter().find(|t| t.item.download_id.eq_ignore_ascii_case(&item.download_id));
            let mut tracked = match before {
                Some(before) => {
                    let mut t = before.clone();
                    t.previous = before.listed.then(|| before.item.clone());
                    t.item = item;
                    t.listed = true;
                    t.located = false;
                    t.client_name = stored.row.name.clone();
                    t
                }
                None => {
                    let row = grabs
                        .iter()
                        .filter(|g| {
                            g.download_id
                                .as_deref()
                                .is_some_and(|d| d.eq_ignore_ascii_case(&item.download_id))
                        })
                        .max_by_key(|g| g.grabbed_at);
                    Tracked {
                        client_id: id,
                        client_name: stored.row.name.clone(),
                        protocol: stored.protocol(),
                        grab: row.map(GrabInfo::of),
                        state: row
                            .and_then(|r| TrackedState::parse(&r.state))
                            .unwrap_or(TrackedState::Downloading),
                        status: row.map(|r| TrackedStatus::parse(&r.status)).unwrap_or(TrackedStatus::Ok),
                        messages: row
                            .and_then(|r| serde_json::from_value(r.status_messages.clone()).ok())
                            .unwrap_or_default(),
                        first_seen: row.map(|r| r.grabbed_at).unwrap_or_else(mediarr_db::now),
                        previous: None,
                        listed: true,
                        located: false,
                        item,
                    }
                }
            };
            let before_state =
                (tracked.state, tracked.status, tracked.messages.clone(), tracked.item.output_path.clone());
            self.process(stored, client, &mut tracked, handling, &mut problems).await;
            if (tracked.state, tracked.status, tracked.messages.clone(), tracked.item.output_path.clone())
                != before_state
            {
                self.save(&tracked).await;
            }
            if tracked.item.removed {
                gone.push(tracked.item.download_id);
            } else {
                next.push(tracked);
            }
        }
        let mut tracker = self.inner.tracker.lock().await;
        let fresh = mediarr_db::now() - Duration::seconds(UNLISTED_SECONDS);
        for entry in tracker.clients.remove(&id).unwrap_or_default() {
            let Some(grab) = &entry.grab else { continue };
            let download_id = &entry.item.download_id;
            // Grabbed while the downloads were handled, after the client was asked.
            let new = !previous.iter().any(|t| t.comes_from(grab.id));
            match next.iter_mut().find(|t| t.item.download_id.eq_ignore_ascii_case(download_id)) {
                Some(listed) if new && !listed.comes_from(grab.id) => {
                    *listed = Tracked { item: listed.item.clone(), listed: true, located: false, ..entry };
                }
                Some(_) => {}
                None if (new || !entry.listed)
                    && grab.grabbed_at > fresh
                    && !gone.iter().any(|g| g.eq_ignore_ascii_case(download_id)) =>
                {
                    next.push(entry);
                }
                None => {}
            }
        }
        tracker.clients.insert(id, next);
        tracker.path_problems.insert(id, problems);
        Ok(())
    }

    /// Moves one download along.
    async fn process(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        tracked: &mut Tracked,
        handling: &DownloadHandling,
        problems: &mut Vec<String>,
    ) {
        if tracked.state.is_finished() {
            // An imported torrent that has now reached its seeding goals.
            if tracked.state == TrackedState::Imported
                && stored.row.remove_completed_downloads
                && tracked.item.can_be_removed
                && tracked.item.status != ItemStatus::Downloading
                && !tracked.item.removed
            {
                self.remove_from_client(client, tracked, "it was imported and is done seeding").await;
            }
            return;
        }
        if tracked.state != TrackedState::FailedPending {
            tracked.state = TrackedState::Downloading;
        }
        let said = tracked.reset();
        let Some(grab) = tracked.grab.clone() else {
            if tracked.item.status == ItemStatus::Completed {
                tracked.state = TrackedState::ImportBlocked;
            }
            tracked.warn(
                "Not grabbed by Mediarr",
                vec!["This download is in Mediarr's category but Mediarr did not grab it, so it is not known what it is for. Import it by hand, or remove it from the queue.".into()],
            );
            return;
        };
        if tracked.item.is_encrypted
            || tracked.item.status == ItemStatus::Failed
            || tracked.state == TrackedState::FailedPending
        {
            tracked.state = TrackedState::FailedPending;
            let message = if tracked.item.is_encrypted {
                "The download is encrypted with a password".to_string()
            } else {
                tracked
                    .item
                    .message
                    .clone()
                    .unwrap_or_else(|| "The download client says the download failed".into())
            };
            self.process_failed(stored, client, tracked, &grab, &message, false, true).await;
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
        if tracked.state == TrackedState::ImportPending && handling.enable_completed_download_handling {
            self.import(stored, client, tracked, &grab, &said).await;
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
        if !self.inner.fs.exists(std::path::Path::new(&path)).await {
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
            tracked.warn(
                "Nothing to import into",
                vec!["The release was grabbed without a title of the library, so it is not known where to import it. Import it by hand.".into()],
            );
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
            can_move_files: tracked.item.can_move_files,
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
            self.inner.events.publish(
                "downloadImported",
                Action::Created,
                Some(grab.id),
                &serde_json::json!({
                    "grabId": grab.id,
                    "titleId": grab.title_id,
                    "sourceTitle": source_title,
                    "files": outcome.files,
                }),
            );
            match client.mark_imported(&tracked.item).await {
                Ok(()) | Err(Error::Unsupported(_)) => {}
                Err(error) => {
                    tracked.warn("The post-import category could not be set", vec![error.to_string()])
                }
            }
            if stored.row.remove_completed_downloads
                && tracked.item.can_be_removed
                && tracked.item.status != ItemStatus::Downloading
            {
                self.remove_from_client(client, tracked, "it was imported").await;
            }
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
        if fails {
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
                tracked.warn("Could not be removed from the download client", vec![error.to_string()]);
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
        tracked.fail("Download failed", vec![message.to_string()]);
        if let Some(release) = &grab.release {
            let hash = (tracked.protocol == Protocol::Torrent).then(|| tracked.item.download_id.clone());
            let block = Block {
                release,
                media_type: grab.media_type.as_deref(),
                title_id: grab.title_id,
                version_id: grab.version_id,
                item_ids: &grab.item_ids,
                message,
                info_hash: hash.as_deref().filter(|h| h.len() == 40).or(release.info_hash.as_deref()),
                download_client: Some(&tracked.client_name),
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
        tracing::info!(download = %tracked.item.title, client = %tracked.client_name, message, "a download failed");
        if may_remove
            && stored.row.remove_failed_downloads
            && tracked.item.can_be_removed
            && !tracked.item.removed
        {
            self.remove_from_client(client, tracked, "it failed").await;
        }
        if !skip_redownload {
            // The search asks the queue what is on its way already. The failed download must not
            // count as that, or no replacement is found better than it.
            self.inner.tracker.lock().await.set_state(
                tracked.client_id,
                &tracked.item.download_id,
                TrackedState::FailedPending,
            );
            self.redownload(grab, tracked).await;
        }
    }

    async fn redownload(&self, grab: &GrabInfo, tracked: &mut Tracked) {
        let handling = self.handling();
        if !handling.auto_redownload_failed {
            return;
        }
        let source = grab.release.as_ref().map(|r| r.source).unwrap_or_default();
        if source == ReleaseSource::InteractiveSearch
            && !handling.auto_redownload_failed_from_interactive_search
        {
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
            estimated_completion: tracked.item.remaining_time.map(|s| now + Duration::seconds(s)),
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

    async fn entry(&self, queue_id: i64) -> Result<(Tracked, Stored, Arc<dyn DownloadClient>)> {
        let tracked = self
            .inner
            .tracker
            .lock()
            .await
            .find(queue_id)
            .ok_or_else(|| Error::not_found(format!("queue entry {queue_id}")))?;
        let stored = self
            .stored_clients()
            .await?
            .into_iter()
            .find(|c| c.row.id == tracked.client_id)
            .ok_or_else(|| Error::not_found(format!("download client {}", tracked.client_id)))?;
        let client = self.instance(&stored).await?;
        Ok((tracked, stored, client))
    }

    /// Removes an entry from the queue.
    pub async fn remove_from_queue(&self, queue_id: i64, removal: QueueRemoval) -> Result<()> {
        self.inner.events.allow_change()?;
        if queue_id < 0 {
            // A release that waits to be grabbed.
            return match self.pending() {
                Some(pending) if pending.remove(queue_id, removal.blocklist).await? => Ok(()),
                _ => Err(Error::not_found(format!("queue entry {queue_id}"))),
            };
        }
        let _running = self.inner.refreshing.lock().await;
        let (mut tracked, stored, client) = self.entry(queue_id).await?;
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
        match (removal.blocklist, tracked.grab.clone()) {
            (true, Some(grab)) => {
                self.process_failed(
                    &stored,
                    &*client,
                    &mut tracked,
                    &grab,
                    "Removed from the queue and blocklisted by a person",
                    removal.skip_redownload,
                    false,
                )
                .await;
            }
            (true, None) => {
                return Err(Error::invalid(
                    "Mediarr did not grab this download, so it does not know the release to blocklist",
                ));
            }
            (false, grab) => {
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
        self.save(&tracked).await;
        self.inner.tracker.lock().await.drop_item(tracked.client_id, &tracked.item.download_id);
        self.inner.events.deleted("queue", queue_id);
        Ok(())
    }

    /// The grab a queue entry came from, when Mediarr grabbed it.
    pub async fn grab_of(&self, queue_id: i64) -> Result<GrabInfo> {
        let tracked = self
            .inner
            .tracker
            .lock()
            .await
            .find(queue_id)
            .ok_or_else(|| Error::not_found(format!("queue entry {queue_id}")))?;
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
    /// failed download another release is searched for.
    pub async fn retry(&self, queue_id: i64) -> Result<QueueItem> {
        self.inner.events.allow_change()?;
        let _running = self.inner.refreshing.lock().await;
        let (mut tracked, stored, client) = self.entry(queue_id).await?;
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
                    self.import(&stored, &*client, &mut tracked, &grab, &said).await;
                }
                self.save(&tracked).await;
            }
            TrackedState::Imported | TrackedState::Ignored => {
                return Err(Error::invalid("there is nothing to retry: the download was dealt with"));
            }
        }
        let names = title_names(&self.inner.db, &grab.title_id.into_iter().collect::<Vec<_>>()).await?;
        let item = Self::queue_item(&tracked, &names);
        {
            let mut tracker = self.inner.tracker.lock().await;
            if let Some(list) = tracker.clients.get_mut(&tracked.client_id) {
                if let Some(slot) = list.iter_mut().find(|t| t.queue_id() == queue_id) {
                    *slot = tracked;
                }
                list.retain(|t| !t.item.removed);
            }
        }
        self.inner.events.publish("queue", Action::Updated, Some(queue_id), &item);
        Ok(item)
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
