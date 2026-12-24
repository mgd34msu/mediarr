//! Releases that wait to be grabbed (upstream's `PendingReleaseService`): a release a delay
//! profile or the minimum age holds back, one no download client could take, and the
//! releases kept in reserve behind one that was grabbed or held back for the same thing.
//!
//! They are decided on again at every RSS sync, beside what the indexers' feeds bring, and
//! grabbed once nothing holds them back any more. The queue shows them beside the downloads;
//! from there a person can grab one at once or drop it.

use std::collections::{BTreeSet, HashMap, HashSet};
use std::sync::{Arc, Mutex};

use chrono::{DateTime, Duration, Utc};
use mediarr_core::Core;
use mediarr_core::scheduler::Task;
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use mediarr_downloads::Downloads;
use mediarr_downloads::blocklist::Block;
use mediarr_downloads::grab::GrabRequest;
use mediarr_downloads::model::{GrabTarget, ItemStatus, Release as GrabRelease, ReleaseSource};
use mediarr_downloads::tracking::{QueueItem, StatusMessage, TrackedState, TrackedStatus};
use mediarr_indexers::model::Release;
use mediarr_indexers::service::ReleaseResource;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::decision::DecisionSettings;
use crate::profiles::DelayProfile;
use crate::service::Releases;
use crate::store::pending_release as row;

/// Why a release waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = PendingReleaseReason)]
pub enum PendingReason {
    /// A delay profile or the minimum age holds it back.
    Delay,
    /// No download client could take it.
    DownloadClientUnavailable,
    /// Kept in reserve behind another release for the same thing.
    Fallback,
}

impl PendingReason {
    pub fn as_str(self) -> &'static str {
        match self {
            PendingReason::Delay => "delay",
            PendingReason::DownloadClientUnavailable => "downloadClientUnavailable",
            PendingReason::Fallback => "fallback",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "downloadClientUnavailable" => PendingReason::DownloadClientUnavailable,
            "fallback" => PendingReason::Fallback,
            _ => PendingReason::Delay,
        }
    }

    fn status(self) -> ItemStatus {
        match self {
            PendingReason::Delay => ItemStatus::Delay,
            PendingReason::DownloadClientUnavailable => ItemStatus::DownloadClientUnavailable,
            PendingReason::Fallback => ItemStatus::Fallback,
        }
    }
}

/// What is sent to a download client when a waiting release is grabbed.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct StoredGrab {
    pub release: GrabRelease,
    pub target: GrabTarget,
}

impl StoredGrab {
    /// Whether a person's search found it.
    fn asked_for(&self) -> bool {
        self.release.source == ReleaseSource::UserInvokedSearch
    }
}

/// A release to be kept waiting.
#[derive(Debug, Clone)]
pub struct NewPending {
    pub media_type: String,
    pub title_id: i64,
    pub version_id: i64,
    pub item_ids: Vec<i64>,
    pub resource: ReleaseResource,
    pub grab: StoredGrab,
    pub reason: PendingReason,
}

/// A release that waits.
#[derive(Debug, Clone)]
pub struct Pending {
    pub id: i64,
    pub media_type: String,
    pub title_id: i64,
    pub version_id: i64,
    pub item_ids: Vec<i64>,
    pub title: String,
    pub indexer: String,
    pub published_at: Option<DateTime<Utc>>,
    pub added: DateTime<Utc>,
    pub reason: PendingReason,
    pub quality: Option<String>,
    pub resource: Option<ReleaseResource>,
    pub grab: Option<StoredGrab>,
}

impl Pending {
    fn of(model: row::Model) -> Self {
        Self {
            id: model.id,
            media_type: model.media_type,
            title_id: model.title_id,
            version_id: model.version_id,
            item_ids: serde_json::from_value(model.item_ids).unwrap_or_default(),
            title: model.title,
            indexer: model.indexer,
            published_at: model.published_at,
            added: model.added,
            reason: PendingReason::parse(&model.reason),
            quality: model.quality,
            resource: serde_json::from_value(model.resource).ok(),
            grab: serde_json::from_value(model.grab).ok(),
        }
    }

    /// Whether a person searched for it. It is then wanted although what it holds is not
    /// monitored, not out yet, or subject to a delay.
    pub(crate) fn asked_for(&self) -> bool {
        self.grab.as_ref().is_some_and(StoredGrab::asked_for)
    }

    /// The same release, for this title.
    pub fn is_release(&self, title_id: i64, resource: &ReleaseResource) -> bool {
        self.title_id == title_id && self.is_of(&resource.indexer, &resource.release)
    }

    /// The same release: its name, its indexer, and when it came out (upstream's
    /// `MatchingReleasePredicate`) or its id there. An indexer that only says how old a release
    /// is, such as "2 hours ago", gives it another date at every look.
    pub(crate) fn is_of(&self, indexer: &str, release: &Release) -> bool {
        fn id(release: &Release) -> Option<&str> {
            release.guid.as_deref().filter(|id| !id.trim().is_empty())
        }
        // To the microsecond: a database keeps no more, and a date that was worked out here has
        // nanoseconds.
        let micros = |date: Option<DateTime<Utc>>| date.map(|d| d.timestamp_micros());
        let own_id = self.resource.as_ref().and_then(|r| id(&r.release));
        release.title.as_deref() == Some(self.title.as_str())
            && indexer == self.indexer
            && (micros(release.publish_date) == micros(self.published_at)
                || own_id.is_some() && own_id == id(release))
    }

    /// The release as the indexer gave it, with its age as of now.
    pub fn fresh_resource(&self, now: DateTime<Utc>) -> Option<ReleaseResource> {
        let mut resource = self.resource.clone()?;
        if let Some(published) = resource.release.publish_date {
            let age = now - published;
            resource.age = age.num_days().max(0);
            resource.age_hours = (age.num_minutes().max(0) as f64) / 60.0;
        }
        Some(resource)
    }

    /// The queue's id for it: negative, so that it is never a download's.
    pub fn queue_id(&self) -> i64 {
        -self.id
    }
}

/// A release on its way to a download client for a version: title, version, name and indexer.
type OnItsWay = (i64, i64, String, String);

/// The store of waiting releases.
#[derive(Debug, Clone)]
pub struct PendingStore {
    db: Db,
    sending: Arc<Mutex<HashSet<OnItsWay>>>,
}

/// Holds a release as being sent until it is dropped.
#[derive(Debug)]
pub(crate) struct Sending {
    of: Arc<Mutex<HashSet<OnItsWay>>>,
    release: OnItsWay,
}

impl Drop for Sending {
    fn drop(&mut self) {
        self.of.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.release);
    }
}

impl PendingStore {
    pub fn new(db: Db) -> Self {
        Self { db, sending: Arc::default() }
    }

    /// Claims a release for sending, so that a click in the queue and another one, or an RSS
    /// sync, do not send it twice. `None` when someone else is sending it right now.
    pub(crate) fn claim(
        &self,
        title_id: i64,
        version_id: i64,
        title: &str,
        indexer: &str,
    ) -> Option<Sending> {
        let release = (title_id, version_id, title.to_string(), indexer.to_string());
        let claimed = self.sending.lock().unwrap_or_else(|e| e.into_inner()).insert(release.clone());
        claimed.then(|| Sending { of: self.sending.clone(), release })
    }

    /// Every waiting release, or those of one media type, oldest first.
    pub async fn all(&self, media_type: Option<&str>) -> mediarr_core::Result<Vec<Pending>> {
        let mut query = row::Entity::find().order_by_asc(row::Column::Id);
        if let Some(media_type) = media_type {
            query = query.filter(row::Column::MediaType.eq(media_type));
        }
        Ok(query.all(self.db.conn()).await?.into_iter().map(Pending::of).collect())
    }

    /// The waiting releases of a title.
    pub async fn for_title(&self, title_id: i64) -> mediarr_core::Result<Vec<Pending>> {
        Ok(row::Entity::find()
            .filter(row::Column::TitleId.eq(title_id))
            .order_by_asc(row::Column::Id)
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(Pending::of)
            .collect())
    }

    pub async fn get(&self, id: i64) -> mediarr_core::Result<Option<Pending>> {
        Ok(row::Entity::find_by_id(id).one(self.db.conn()).await?.map(Pending::of))
    }

    /// Keeps releases waiting. One already waiting is not added again: only its reason
    /// changes, unless it waits for a download client (upstream's `AddMany`), and that a person
    /// has asked for it now.
    pub async fn add_many(&self, entries: Vec<NewPending>) -> mediarr_core::Result<usize> {
        if entries.is_empty() {
            return Ok(0);
        }
        self.db
            .write(|txn| {
                let entries = entries.clone();
                async move {
                    let mut added = 0;
                    let titles: BTreeSet<i64> = entries.iter().map(|e| e.title_id).collect();
                    let mut waiting: Vec<Pending> = row::Entity::find()
                        .filter(row::Column::TitleId.is_in(titles))
                        .order_by_asc(row::Column::Id)
                        .all(&*txn)
                        .await?
                        .into_iter()
                        .map(Pending::of)
                        .collect();
                    for entry in entries {
                        // Each version waits for itself: another one's row is not its own.
                        let matching: Vec<&Pending> = waiting
                            .iter()
                            .filter(|p| {
                                p.version_id == entry.version_id
                                    && p.is_release(entry.title_id, &entry.resource)
                            })
                            .collect();
                        if let Some(first) = matching.first() {
                            if first.reason != entry.reason
                                && first.reason != PendingReason::DownloadClientUnavailable
                            {
                                row::ActiveModel {
                                    id: Set(first.id),
                                    reason: Set(entry.reason.as_str().to_string()),
                                    ..Default::default()
                                }
                                .update(&*txn)
                                .await?;
                            }
                            if entry.grab.asked_for() && !first.asked_for() {
                                row::ActiveModel {
                                    id: Set(first.id),
                                    grab: Set(json(&entry.grab)?),
                                    ..Default::default()
                                }
                                .update(&*txn)
                                .await?;
                            }
                            let duplicates: Vec<i64> = matching.iter().skip(1).map(|p| p.id).collect();
                            if !duplicates.is_empty() {
                                row::Entity::delete_many()
                                    .filter(row::Column::Id.is_in(duplicates.clone()))
                                    .exec(&*txn)
                                    .await?;
                                waiting.retain(|p| !duplicates.contains(&p.id));
                            }
                            continue;
                        }
                        let inserted = row::ActiveModel {
                            media_type: Set(entry.media_type.clone()),
                            title_id: Set(entry.title_id),
                            version_id: Set(entry.version_id),
                            item_ids: Set(serde_json::json!(entry.item_ids)),
                            title: Set(entry.resource.release.title.clone().unwrap_or_default()),
                            indexer: Set(entry.resource.indexer.clone()),
                            published_at: Set(entry.resource.release.publish_date),
                            added: Set(mediarr_db::now()),
                            reason: Set(entry.reason.as_str().to_string()),
                            quality: Set(entry.grab.release.quality.clone()),
                            resource: Set(json(&entry.resource)?),
                            grab: Set(json(&entry.grab)?),
                            ..Default::default()
                        }
                        .insert(&*txn)
                        .await?;
                        waiting.push(Pending::of(inserted));
                        added += 1;
                    }
                    Ok::<_, mediarr_core::Error>(added)
                }
            })
            .await
    }

    pub async fn delete(&self, ids: Vec<i64>) -> mediarr_core::Result<u64> {
        if ids.is_empty() {
            return Ok(0);
        }
        Ok(row::Entity::delete_many()
            .filter(row::Column::Id.is_in(ids))
            .exec(self.db.conn())
            .await?
            .rows_affected)
    }
}

fn json(value: &impl Serialize) -> mediarr_core::Result<serde_json::Value> {
    serde_json::to_value(value).map_err(|e| mediarr_core::Error::Internal(e.to_string()))
}

/// What the times of waiting releases are worked out from, read once for all of them.
struct Waits {
    delays: HashMap<String, Vec<DelayProfile>>,
    minimum_age: i32,
    rss: Option<Task>,
}

/// The waiting releases as the queue sees them.
#[derive(Debug)]
pub struct PendingQueue {
    pub core: Core,
    pub releases: Arc<Releases>,
    pub store: PendingStore,
}

impl PendingQueue {
    fn downloads(&self) -> mediarr_downloads::Result<Arc<Downloads>> {
        self.core
            .service::<Downloads>()
            .ok_or_else(|| mediarr_downloads::Error::Unsupported("no download clients are set up".into()))
    }

    async fn waits(&self, pending: &[Pending]) -> Waits {
        let mut delays = HashMap::new();
        for media_type in pending.iter().map(|p| &p.media_type).collect::<BTreeSet<_>>() {
            let profiles = self.releases.delay_profiles(media_type).await.unwrap_or_default();
            delays.insert(media_type.clone(), profiles);
        }
        Waits {
            delays,
            minimum_age: self.core.settings().get::<DecisionSettings>().minimum_age,
            rss: self.core.scheduler().get(crate::search::RSS_SYNC).await.ok(),
        }
    }

    /// When the release will be grabbed, if nothing better comes: once its delay is over, at
    /// the RSS sync after (upstream's estimated completion time of a pending release).
    fn grabbed_at(pending: &Pending, waits: &Waits, now: DateTime<Utc>) -> Option<DateTime<Utc>> {
        let published = pending.published_at?;
        let resource = pending.resource.as_ref()?;
        let tags = pending.grab.as_ref().map(|g| g.target.tags.clone()).unwrap_or_default();
        let delay = waits
            .delays
            .get(&pending.media_type)
            .into_iter()
            .flatten()
            .filter(|d| d.tags.is_empty() || d.tags.iter().any(|t| tags.contains(t)))
            .min_by_key(|d| d.order)
            .map(|d| d.delay(resource.protocol))
            .unwrap_or(0);
        let mut eta = published + Duration::minutes(i64::from(delay.max(waits.minimum_age)));
        match waits.rss.as_ref().and_then(|t| t.next_execution) {
            Some(next) if eta < next => eta = next,
            _ => eta += Duration::seconds(waits.rss.as_ref().map(|t| t.interval_secs).unwrap_or(0)),
        }
        Some(eta.max(now))
    }

    fn item(pending: &Pending, names: &HashMap<i64, String>, waits: &Waits, now: DateTime<Utc>) -> QueueItem {
        let release = pending.grab.as_ref().map(|g| &g.release);
        let eta = Self::grabbed_at(pending, waits, now);
        let size = release.and_then(|r| r.size).unwrap_or(0);
        let mut messages = Vec::new();
        if pending.reason == PendingReason::DownloadClientUnavailable {
            messages.push(StatusMessage {
                title: pending.title.clone(),
                messages: vec![
                    "This release could not be sent to a download client; it is tried again at the next RSS sync"
                        .into(),
                ],
            });
        }
        QueueItem {
            id: pending.queue_id(),
            download_client_id: 0,
            download_client: String::new(),
            download_id: String::new(),
            protocol: release.map(|r| r.protocol).unwrap_or(mediarr_downloads::model::Protocol::Torrent),
            title: pending.title.clone(),
            grabbed: false,
            grab_id: None,
            media_type: Some(pending.media_type.clone()),
            title_id: Some(pending.title_id),
            title_name: names.get(&pending.title_id).cloned(),
            version_id: Some(pending.version_id),
            item_ids: pending.item_ids.clone(),
            quality: pending.quality.clone(),
            languages: release.map(|r| r.languages.clone()).unwrap_or_default(),
            indexer: Some(pending.indexer.clone()).filter(|i| !i.is_empty()),
            category: None,
            size,
            size_left: size,
            time_left: eta.map(|e| (e - now).num_seconds().max(0)),
            estimated_completion: eta,
            seed_ratio: None,
            added: pending.added,
            status: pending.reason.status(),
            tracked_state: TrackedState::Downloading,
            tracked_status: if pending.reason == PendingReason::DownloadClientUnavailable {
                TrackedStatus::Warning
            } else {
                TrackedStatus::Ok
            },
            status_messages: messages,
            error_message: None,
            output_path: None,
            seeds: pending.resource.as_ref().and_then(|r| r.release.seeders).map(i64::from),
            peers: pending.resource.as_ref().and_then(|r| r.release.peers).map(i64::from),
            fetching_metadata: false,
        }
    }

    /// The waiting releases the queue shows: not those in reserve, and one for each thing
    /// waited for (upstream's `GetPendingQueue`).
    async fn shown(&self, media_type: Option<&str>) -> mediarr_core::Result<Vec<Pending>> {
        let mut seen = BTreeSet::new();
        Ok(self
            .store
            .all(media_type)
            .await?
            .into_iter()
            .filter(|p| p.reason != PendingReason::Fallback)
            .filter(|p| {
                let mut items = p.item_ids.clone();
                items.sort_unstable();
                seen.insert((p.title_id, p.version_id, items))
            })
            .collect())
    }

    /// The release and every other one its version waits for in its place: of the same
    /// episodes or albums, or of the film (upstream's `RemovePendingQueueItems`).
    async fn waiting_for_the_same(&self, pending: &Pending) -> mediarr_core::Result<Vec<i64>> {
        let items: BTreeSet<i64> = pending.item_ids.iter().copied().collect();
        Ok(self
            .store
            .for_title(pending.title_id)
            .await?
            .into_iter()
            .filter(|p| {
                p.id == pending.id
                    || (p.version_id == pending.version_id
                        && p.item_ids.iter().copied().collect::<BTreeSet<_>>() == items)
            })
            .map(|p| p.id)
            .collect())
    }

    async fn find(&self, queue_id: i64) -> mediarr_core::Result<Option<Pending>> {
        // The smallest number has no opposite, and no entry either.
        let Some(id) = queue_id.checked_neg().filter(|id| *id > 0) else { return Ok(None) };
        self.store.get(id).await
    }

    /// The release and the others kept for the same thing with the same name.
    async fn with_reserve(&self, pending: &Pending) -> mediarr_core::Result<Vec<i64>> {
        Ok(self
            .store
            .for_title(pending.title_id)
            .await?
            .into_iter()
            .filter(|p| {
                p.id == pending.id || (p.version_id == pending.version_id && p.title == pending.title)
            })
            .map(|p| p.id)
            .collect())
    }
}

#[async_trait::async_trait]
impl mediarr_downloads::service::PendingQueue for PendingQueue {
    async fn queue_items(&self, media_type: Option<&str>) -> mediarr_downloads::Result<Vec<QueueItem>> {
        let shown = self.shown(media_type).await?;
        if shown.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = shown.iter().map(|p| p.title_id).collect();
        let names = mediarr_downloads::blocklist::title_names(self.core.db(), &ids).await?;
        let now = mediarr_db::now();
        let waits = self.waits(&shown).await;
        // What waits for a title that was deleted is never sent, and goes with the housekeeping.
        let of_a_title = shown.iter().filter(|p| names.contains_key(&p.title_id));
        Ok(of_a_title.map(|pending| Self::item(pending, &names, &waits, now)).collect())
    }

    async fn remove(&self, queue_id: i64, blocklist: bool) -> mediarr_downloads::Result<bool> {
        let Some(pending) = self.find(queue_id).await? else { return Ok(false) };
        if blocklist && let Some(grab) = &pending.grab {
            self.downloads()?
                .blocklist()
                .add(Block {
                    release: &grab.release,
                    media_type: Some(&pending.media_type),
                    title_id: Some(pending.title_id),
                    version_id: Some(pending.version_id),
                    item_ids: &pending.item_ids,
                    message: "Pending release manually blocklisted",
                    info_hash: grab.release.info_hash.as_deref(),
                    download_client: None,
                })
                .await?;
        }
        // A person who drops the release shown does not want the next one in its place.
        let ids = self.waiting_for_the_same(&pending).await?;
        self.store.delete(ids).await?;
        Ok(true)
    }

    async fn grab(&self, queue_id: i64) -> mediarr_downloads::Result<bool> {
        let Some(pending) = self.find(queue_id).await? else { return Ok(false) };
        let Some(_sending) =
            self.store.claim(pending.title_id, pending.version_id, &pending.title, &pending.indexer)
        else {
            return Ok(false);
        };
        // Whoever had the claim before may have sent it since it was read.
        let Some(pending) = self.find(queue_id).await? else { return Ok(false) };
        let Some(grab) = pending.grab.clone() else {
            self.store.delete(vec![pending.id]).await?;
            return Err(mediarr_downloads::Error::invalid(
                "the waiting release was stored by an older Mediarr and cannot be grabbed; it was dropped",
            ));
        };
        let mut release = grab.release;
        // Seeding goals are the indexer's as they are now, not ones stored with the release.
        release.seed = Default::default();
        self.downloads()?
            .grab(GrabRequest { release, target: grab.target, download_client_id: None })
            .await?;
        let ids = self.with_reserve(&pending).await?;
        self.store.delete(ids).await?;
        Ok(true)
    }
}

/// Drops waiting releases whose title is gone (upstream's `CleanupOrphanedPendingReleases`).
#[derive(Debug)]
pub struct OrphanedPendingJob(pub Db);

#[async_trait::async_trait]
impl mediarr_core::housekeeping::HousekeepingJob for OrphanedPendingJob {
    fn name(&self) -> &'static str {
        "orphaned pending releases"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        let removed = self
            .0
            .write(|txn| async move {
                mediarr_db::cleanup::orphaned_pending_releases(&txn).await.map_err(mediarr_core::Error::from)
            })
            .await
            .map_err(|error| error.to_string())?;
        Ok(format!("removed {removed} pending releases"))
    }
}

/// Drops releases that have waited two weeks for a download client, and those kept in reserve
/// as long (upstream's `CleanupDownloadClientUnavailablePendingReleases`).
#[derive(Debug)]
pub struct StalePendingJob(pub Db);

#[async_trait::async_trait]
impl mediarr_core::housekeeping::HousekeepingJob for StalePendingJob {
    fn name(&self) -> &'static str {
        "pending releases no download client took"
    }

    async fn run(&self) -> std::result::Result<String, String> {
        let before = mediarr_db::now() - Duration::days(14);
        let removed =
            row::Entity::delete_many()
                .filter(row::Column::Added.lt(before))
                .filter(row::Column::Reason.is_in([
                    PendingReason::DownloadClientUnavailable.as_str(),
                    PendingReason::Fallback.as_str(),
                ]))
                .exec(self.0.conn())
                .await
                .map_err(|error| error.to_string())?
                .rows_affected;
        Ok(format!("removed {removed} pending releases"))
    }
}
