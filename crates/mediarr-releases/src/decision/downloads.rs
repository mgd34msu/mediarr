//! The engine's lookups over the download service (blocklist, queue, grab history) and the
//! core's filesystem gate (free space, missing files). All of them only read.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use async_trait::async_trait;
use mediarr_core::paging::{MAX_PAGE_SIZE, Paging};
use mediarr_core::{Core, Error, Result};
use mediarr_db::Db;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use mediarr_downloads::Downloads;
use mediarr_downloads::entity::grab;
use mediarr_downloads::model::{
    Protocol as DownloadProtocol, Release as GrabRelease, ReleaseSource, SeedConfig,
};
use mediarr_downloads::tracking::TrackedState;
use mediarr_indexers::model::Protocol;

use super::lookups::{
    BlocklistLookup, DecisionLookups, DiskLookup, GrabRecord, HistoryLookup, QueueLookup, QueuedRelease,
    ReleaseParsing,
};
use super::{Candidate, DecisionSource};
use crate::language::Language;

fn downloads_error(e: mediarr_downloads::Error) -> Error {
    match e {
        mediarr_downloads::Error::Core(core) => core,
        other => Error::Internal(other.to_string()),
    }
}

/// The download protocol of an indexer protocol.
pub fn download_protocol(protocol: Protocol) -> DownloadProtocol {
    match protocol {
        Protocol::Torrent => DownloadProtocol::Torrent,
        Protocol::Usenet => DownloadProtocol::Usenet,
    }
}

/// How the download service records where a release came from.
pub fn release_source(source: DecisionSource) -> ReleaseSource {
    match source {
        DecisionSource::Rss => ReleaseSource::Rss,
        DecisionSource::Search => ReleaseSource::Search,
        DecisionSource::UserInvokedSearch => ReleaseSource::UserInvokedSearch,
        DecisionSource::InteractiveSearch => ReleaseSource::InteractiveSearch,
        DecisionSource::ReleasePush => ReleaseSource::ReleasePush,
    }
}

/// The release as the download service grabs and blocklists it.
pub fn grab_release(candidate: &Candidate, source: DecisionSource) -> GrabRelease {
    let release = &candidate.release;
    let download_url =
        release.download_url.clone().or_else(|| release.magnet_url.clone()).unwrap_or_default();
    // A language nobody named is not recorded: the import would believe it over the audio of the
    // file, which is the first that can tell.
    let languages: &[Language] =
        if candidate.languages_assumed { &[Language::UNKNOWN] } else { &candidate.languages };
    GrabRelease {
        title: candidate.title().to_string(),
        protocol: download_protocol(candidate.protocol),
        download_url,
        guid: release.guid.clone(),
        magnet_url: release.magnet_url.clone(),
        info_hash: release.info_hash.clone(),
        indexer: Some(candidate.indexer.name.clone()).filter(|n| !n.is_empty()),
        indexer_id: Some(candidate.indexer.id).filter(|id| *id != 0),
        download_client_id: None,
        size: release.size,
        published_at: release.publish_date,
        // How long to seed is what is set on the indexer, which the grab fills in; with nothing
        // set there the client's own limits apply. What the feed states is the least the tracker
        // asks for, in seconds, and is not sent.
        seed: SeedConfig::default(),
        download_headers: Default::default(),
        quality: Some(candidate.parsed.quality.quality.name.to_string()),
        languages: languages.iter().map(|l| l.name().to_string()).collect(),
        indexer_flags: release.indexer_flags.iter().map(|f| f.name().to_string()).collect(),
        season_pack: candidate.parsed.episode.as_ref().is_some_and(|e| e.full_season)
            || candidate.parsed.album.as_ref().is_some_and(|a| a.discography),
        source: release_source(source),
    }
}

/// The blocklist of the download service.
#[derive(Debug, Clone)]
pub struct DownloadsBlocklist(pub Arc<Downloads>);

#[async_trait]
impl BlocklistLookup for DownloadsBlocklist {
    async fn is_blocked(&self, _media_type: &str, title_id: i64, candidate: &Candidate) -> Result<bool> {
        let release = grab_release(candidate, DecisionSource::Rss);
        self.0.blocklist().is_blocked(Some(title_id), &release).await.map_err(downloads_error)
    }
}

/// The download queue of the download service, and the database its grabs are recorded in.
#[derive(Debug, Clone)]
pub struct DownloadsQueue(pub Arc<Downloads>, pub Db);

#[async_trait]
impl QueueLookup for DownloadsQueue {
    async fn queued(&self, media_type: &str, title_id: i64) -> Result<Vec<QueuedRelease>> {
        let mut out = Vec::new();
        // The grab behind each entry of `out`.
        let mut grabbed_as = Vec::new();
        let mut page = 1;
        loop {
            let paging = Paging::new(page, MAX_PAGE_SIZE)?;
            let found = self.0.queue(paging, Some(media_type), false).await.map_err(downloads_error)?;
            let count = found.records.len() as u64;
            // The queue also shows the releases that wait to be grabbed, under negative ids. They
            // are no downloads: one would stand in the way of its own grab, and of any better one.
            for item in found.records.into_iter().filter(|q| q.id >= 0 && q.title_id == Some(title_id)) {
                grabbed_as.push(item.grab_id);
                out.push(QueuedRelease {
                    title: item.title,
                    version_id: item.version_id,
                    item_ids: item.item_ids,
                    size: item.size,
                    quality: item.quality,
                    languages: item.languages,
                    indexer_flags: Vec::new(),
                    // A failed one stays in the queue until its client has let go of it.
                    failed_pending: matches!(
                        item.tracked_state,
                        TrackedState::FailedPending | TrackedState::Failed
                    ),
                });
            }
            if count == 0 || page.saturating_mul(MAX_PAGE_SIZE) >= found.total {
                break;
            }
            page += 1;
        }
        // The queue shows no indexer flags, and a format can ask for one: what was grabbed
        // has them.
        let ids: Vec<i64> = grabbed_as.iter().flatten().copied().collect();
        if !ids.is_empty() {
            let rows = grab::Entity::find().filter(grab::Column::Id.is_in(ids)).all(self.1.conn()).await?;
            let flags: HashMap<i64, Vec<String>> = rows
                .into_iter()
                .filter_map(|row| {
                    let release: GrabRelease = serde_json::from_value(row.release).ok()?;
                    Some((row.id, release.indexer_flags))
                })
                .collect();
            for (queued, id) in out.iter_mut().zip(grabbed_as) {
                queued.indexer_flags = id.and_then(|id| flags.get(&id).cloned()).unwrap_or_default();
            }
        }
        Ok(out)
    }
}

/// The grabs the download service recorded.
#[derive(Debug, Clone)]
pub struct DownloadsHistory(pub Db);

#[async_trait]
impl HistoryLookup for DownloadsHistory {
    async fn grabs(&self, media_type: &str, title_id: i64) -> Result<Vec<GrabRecord>> {
        let rows = grab::Entity::find()
            .filter(grab::Column::MediaType.eq(media_type))
            .filter(grab::Column::TitleId.eq(title_id))
            .order_by_desc(grab::Column::GrabbedAt)
            .order_by_desc(grab::Column::Id)
            .all(self.0.conn())
            .await?;
        Ok(rows
            .into_iter()
            .map(|row| {
                let release: Option<GrabRelease> = serde_json::from_value(row.release.clone()).ok();
                let item_ids: Vec<i64> = serde_json::from_value(row.item_ids.clone()).unwrap_or_default();
                let state = TrackedState::parse(&row.state);
                let imported = state == Some(TrackedState::Imported);
                let finished = row.finished_at.is_some()
                    || matches!(
                        state,
                        Some(TrackedState::Imported | TrackedState::Failed | TrackedState::Ignored)
                    );
                GrabRecord {
                    download_id: row.download_id,
                    source_title: row.source_title,
                    info_hash: release.as_ref().and_then(|r| r.info_hash.clone()),
                    version_id: row.version_id,
                    item_ids,
                    size: release.as_ref().and_then(|r| r.size).unwrap_or(0),
                    quality: release.as_ref().and_then(|r| r.quality.clone()),
                    languages: release.as_ref().map(|r| r.languages.clone()).unwrap_or_default(),
                    indexer_flags: release.as_ref().map(|r| r.indexer_flags.clone()).unwrap_or_default(),
                    grabbed_at: row.grabbed_at,
                    finished,
                    imported,
                }
            })
            .collect())
    }
}

/// The disk, through the core's filesystem gate.
#[derive(Clone)]
pub struct CoreDisk(pub Core);

impl std::fmt::Debug for CoreDisk {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CoreDisk").finish_non_exhaustive()
    }
}

#[async_trait]
impl DiskLookup for CoreDisk {
    async fn free_space(&self, path: &str) -> Option<u64> {
        // A title's folder is made by its first import: until then the disk is that of the
        // nearest folder above it that is there.
        let mut folder = Path::new(path);
        while !self.0.fs().exists(folder).await {
            folder = folder.parent()?;
        }
        self.0.fs().disk_space(folder).await.ok().map(|space| space.free)
    }

    async fn file_exists(&self, path: &str) -> bool {
        self.0.fs().exists(Path::new(path)).await
    }
}

/// The lookups over the services the core has: the download service for the blocklist, the
/// queue and the grab history, the filesystem gate for the disk. Errors when the download
/// service is not there.
pub fn lookups(core: &Core, parser: Arc<dyn ReleaseParsing>) -> Result<DecisionLookups> {
    let downloads = core
        .service::<Downloads>()
        .ok_or_else(|| Error::Internal("the download service is not running".into()))?;
    Ok(DecisionLookups {
        blocklist: Arc::new(DownloadsBlocklist(downloads.clone())),
        queue: Arc::new(DownloadsQueue(downloads, core.db().clone())),
        history: Arc::new(DownloadsHistory(core.db().clone())),
        disk: Arc::new(CoreDisk(core.clone())),
        parser,
    })
}
