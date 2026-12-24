//! Which grab a download in a client came from.
//!
//! The client's id for the download is what connects them, however long ago the grab was and
//! also when the client it was sent to has since been deleted and added again. A download
//! without a grab of its own is looked up in the history of the library, which also holds what
//! was taken over from another application.

use std::collections::{HashMap, HashSet};
use std::sync::PoisonError;

use chrono::{DateTime, Duration, Utc};
use mediarr_core::entity::{history, item, title, title_version};
use mediarr_core::history::{HistoryEventType, HistoryRecord};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder, QuerySelect};

use crate::clients::folder::bare_name;
use crate::entity::grab;
use crate::error::{Error, Result};
use crate::model::{ClientItem, Protocol, Release, ReleaseSource};
use crate::service::Downloads;
use crate::store::Stored;
use crate::tracking::TrackedState;

/// How far back grabs are matched where the client's id may be used again for another
/// download.
const GRAB_MEMORY_DAYS: i64 = 180;

/// Ids asked for in one query.
const BATCH: usize = 300;

/// The media types whose history reads differently from that of series.
const FILM: &str = "movie";
const MUSIC: &str = "artist";

/// Whether an id names one download for good. A watch folder knows a download by its name
/// only, and some clients count from one: there a later download can come with the id of an
/// earlier one.
fn names_one_download(stored: &Stored, download_id: &str) -> bool {
    !is_watch_folder(stored)
        && stored.row.implementation != "pneumatic"
        && !download_id.bytes().all(|b| b.is_ascii_digit())
}

/// Whether an id is the info hash of a torrent.
fn is_hash(download_id: &str) -> bool {
    download_id.len() == 40 && download_id.bytes().all(|b| b.is_ascii_hexdigit())
}

fn is_watch_folder(stored: &Stored) -> bool {
    matches!(stored.row.implementation.as_str(), "torrentBlackhole" | "usenetBlackhole")
}

/// The ids as they may have been stored: clients do not agree on the case of a torrent's hash.
fn spellings<'a>(ids: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut all: Vec<String> =
        ids.flat_map(|id| [id.to_string(), id.to_ascii_lowercase(), id.to_ascii_uppercase()]).collect();
    all.sort_unstable();
    all.dedup();
    all
}

impl Downloads {
    /// The grabs of the downloads a client named, by id in lower case.
    pub(crate) async fn grabs_of(
        &self,
        stored: &Stored,
        items: &[ClientItem],
    ) -> Result<HashMap<String, Vec<grab::Model>>> {
        let now = mediarr_db::now();
        let since = now - Duration::days(GRAB_MEMORY_DAYS);
        let mut found: HashMap<String, Vec<grab::Model>> = HashMap::new();
        // Downloads another client's grab accounts for.
        let mut elsewhere = HashSet::new();
        let (mut adopted, mut touched) = (Vec::new(), Vec::new());
        for chunk in spellings(items.iter().map(|i| i.download_id.as_str())).chunks(BATCH) {
            let rows = grab::Entity::find()
                .filter(grab::Column::DownloadId.is_in(chunk.iter().cloned()))
                .all(self.inner.db.conn())
                .await?;
            for mut row in rows {
                let id = row.download_id.clone().unwrap_or_default();
                let key = id.to_ascii_lowercase();
                let unique = names_one_download(stored, &id);
                match row.client_id {
                    Some(client) if client == stored.row.id && (unique || row.grabbed_at > since) => {}
                    // Its client was deleted.
                    None if unique && row.protocol == stored.protocol().as_str() => {
                        adopted.push(row.id);
                        row.client_id = Some(stored.row.id);
                    }
                    _ => {
                        elsewhere.insert(key);
                        continue;
                    }
                }
                // Housekeeping forgets finished grabs that nothing has shown for a long time.
                if row.finished_at.is_some() && row.updated_at < now - Duration::days(1) {
                    touched.push(row.id);
                }
                let list = found.entry(key).or_default();
                // Two spellings of one id can find the same row in different batches.
                if !list.iter().any(|r| r.id == row.id) {
                    list.push(row);
                }
            }
        }
        for chunk in adopted.chunks(BATCH) {
            grab::Entity::update_many()
                .col_expr(grab::Column::ClientId, Expr::value(Some(stored.row.id)))
                .col_expr(grab::Column::ClientName, Expr::value(stored.row.name.clone()))
                .filter(grab::Column::Id.is_in(chunk.iter().copied()))
                .exec(self.inner.db.conn())
                .await?;
        }
        for chunk in touched.chunks(BATCH) {
            grab::Entity::update_many()
                .col_expr(grab::Column::UpdatedAt, Expr::value(now))
                .filter(grab::Column::Id.is_in(chunk.iter().copied()))
                .exec(self.inner.db.conn())
                .await?;
        }
        let mut unknown: Vec<&ClientItem> = items
            .iter()
            .filter(|item| {
                let key = item.download_id.to_ascii_lowercase();
                !found.contains_key(&key) && !elsewhere.contains(&key)
            })
            .collect();
        if is_watch_folder(stored) {
            self.grabs_by_bare_name(stored, items, &unknown, since, &mut found).await?;
        }
        unknown.retain(|item| names_one_download(stored, &item.download_id));
        self.grabs_from_history(stored, &unknown, &mut found).await?;
        self.release_from_the_deleted(stored, &mut found).await?;
        Ok(found)
    }

    /// The open grabs of the downloads in a watch folder that arrived under another name than
    /// they were grabbed with, by the ending of a media file: a magnet link gives the name of the
    /// release and the film comes as `<name>.mkv`, or the one file of a torrent is put into a
    /// folder.
    async fn grabs_by_bare_name(
        &self,
        stored: &Stored,
        items: &[ClientItem],
        unknown: &[&ClientItem],
        since: DateTime<Utc>,
        found: &mut HashMap<String, Vec<grab::Model>>,
    ) -> Result<()> {
        if unknown.is_empty() {
            return Ok(());
        }
        let open = grab::Entity::find()
            .filter(grab::Column::ClientId.eq(stored.row.id))
            .filter(grab::Column::FinishedAt.is_null())
            .filter(grab::Column::GrabbedAt.gt(since))
            .all(self.inner.db.conn())
            .await?;
        for mut row in open {
            let Some(id) = row.download_id.clone() else { continue };
            if items.iter().any(|item| item.download_id.eq_ignore_ascii_case(&id)) {
                continue;
            }
            let mut named = unknown
                .iter()
                .filter(|item| bare_name(&item.download_id).eq_ignore_ascii_case(bare_name(&id)));
            let (Some(item), None) = (named.next(), named.next()) else { continue };
            grab::Entity::update_many()
                .col_expr(grab::Column::DownloadId, Expr::value(item.download_id.clone()))
                .filter(grab::Column::Id.eq(row.id))
                .exec(self.inner.db.conn())
                .await?;
            row.download_id = Some(item.download_id.clone());
            found.entry(item.download_id.to_ascii_lowercase()).or_default().push(row);
        }
        Ok(())
    }

    /// Takes the title out of the open grabs whose title was deleted from the library, and the
    /// version where only that was. A finished download is then found by its name again when the
    /// title is added anew, which gets another number.
    async fn release_from_the_deleted(
        &self,
        stored: &Stored,
        found: &mut HashMap<String, Vec<grab::Model>>,
    ) -> Result<()> {
        // What is being worked on is left until that is over.
        let busy: HashSet<String> = {
            let busy = self.inner.busy.lock().unwrap_or_else(PoisonError::into_inner);
            busy.iter().filter(|(client, _)| *client == stored.row.id).map(|(_, id)| id.clone()).collect()
        };
        let is_open = |id: &str, row: &grab::Model| row.finished_at.is_none() && !busy.contains(id);
        let named: HashSet<i64> = found
            .iter()
            .flat_map(|(id, rows)| rows.iter().filter(|row| is_open(id, row)))
            .filter_map(|row| row.title_id)
            .collect();
        let titles = self.still_there(named.into_iter().collect()).await?;
        let versions = self.versions_of_titles(titles.iter().copied().collect()).await?;
        for (id, rows) in found.iter_mut() {
            for row in rows.iter_mut().filter(|row| is_open(id, row)) {
                let Some(title_id) = row.title_id else { continue };
                let there = titles.contains(&title_id);
                if there && row.version_id.is_none_or(|version| versions.contains(&version)) {
                    continue;
                }
                tracing::info!(download = %row.source_title, title_id, "what a download was grabbed for is no longer in the library");
                row.version_id = None;
                if !there {
                    row.title_id = None;
                    row.item_ids = serde_json::json!([]);
                }
                grab::ActiveModel {
                    id: Set(row.id),
                    title_id: Set(row.title_id),
                    version_id: Set(None),
                    item_ids: Set(row.item_ids.clone()),
                    ..Default::default()
                }
                .update(self.inner.db.conn())
                .await?;
            }
        }
        Ok(())
    }

    /// Those of the titles that are in the library.
    async fn still_there(&self, ids: Vec<i64>) -> Result<HashSet<i64>> {
        let mut there = HashSet::new();
        for chunk in ids.chunks(BATCH) {
            let found = title::Entity::find()
                .select_only()
                .column(title::Column::Id)
                .filter(title::Column::Id.is_in(chunk.iter().copied()))
                .into_tuple::<i64>()
                .all(self.inner.db.conn())
                .await?;
            there.extend(found);
        }
        Ok(there)
    }

    async fn versions_of_titles(&self, titles: Vec<i64>) -> Result<HashSet<i64>> {
        let mut versions = HashSet::new();
        for chunk in titles.chunks(BATCH) {
            let found = title_version::Entity::find()
                .select_only()
                .column(title_version::Column::Id)
                .filter(title_version::Column::TitleId.is_in(chunk.iter().copied()))
                .into_tuple::<i64>()
                .all(self.inner.db.conn())
                .await?;
            versions.extend(found);
        }
        Ok(versions)
    }

    /// Records a grab for each download the history of the library has one of, so that it is
    /// followed like any other.
    async fn grabs_from_history(
        &self,
        stored: &Stored,
        items: &[&ClientItem],
        found: &mut HashMap<String, Vec<grab::Model>>,
    ) -> Result<()> {
        let mut records: HashMap<String, Vec<history::Model>> = HashMap::new();
        for chunk in spellings(items.iter().map(|i| i.download_id.as_str())).chunks(BATCH) {
            let rows = history::Entity::find()
                .filter(history::Column::DownloadId.is_in(chunk.iter().cloned()))
                .order_by_asc(history::Column::Date)
                .order_by_asc(history::Column::Id)
                .all(self.inner.db.conn())
                .await?;
            for row in rows {
                let key = row.download_id.as_deref().unwrap_or_default().to_ascii_lowercase();
                records.entry(key).or_default().push(row);
            }
        }
        let albums: HashSet<i64> = records
            .values()
            .flatten()
            .filter(|r| r.media_type == MUSIC && r.event_type == HistoryEventType::Grabbed.as_str())
            .flat_map(items_of)
            .collect();
        let albums = self.tracks_of(albums.into_iter().collect()).await?;
        for item in items {
            let key = item.download_id.to_ascii_lowercase();
            let Some(records) = records.get(&key) else { continue };
            for (title_id, version_id) in versions_in(records) {
                let Some(mut recorded) = Recorded::of(records, title_id, version_id, &albums) else {
                    continue;
                };
                recorded.release.protocol = stored.protocol();
                let row = self.record_grab(stored, item, recorded).await?;
                found.entry(key.clone()).or_default().push(row);
            }
        }
        Ok(())
    }

    /// The grabs of a download that is no longer followed, by the record of one in the history,
    /// the newest first. Grabs that are not kept any more, and those of another application, are
    /// stored anew from the history, as failed ones.
    pub(crate) async fn grabs_recorded(&self, record: &HistoryRecord) -> Result<Vec<grab::Model>> {
        let Some(download_id) = record.download_id.as_deref().filter(|id| !id.is_empty()) else {
            return Ok(Vec::new());
        };
        // A torrent's hash names one download. Of other ids a client can give one out again.
        let hash = is_hash(download_id);
        let same = |title_id: Option<i64>, name: &str| {
            title_id == record.title_id && (hash || name == record.source_title)
        };
        let ids = spellings(std::iter::once(download_id));
        let mut rows = grab::Entity::find()
            .filter(grab::Column::DownloadId.is_in(ids.iter().cloned()))
            .order_by_desc(grab::Column::Id)
            .all(self.inner.db.conn())
            .await?;
        rows.retain(|row| same(row.title_id, &row.source_title));
        if !rows.is_empty() {
            return Ok(rows);
        }
        let mut records = history::Entity::find()
            .filter(history::Column::DownloadId.is_in(ids))
            .filter(history::Column::EventType.eq(HistoryEventType::Grabbed.as_str()))
            .order_by_asc(history::Column::Date)
            .order_by_asc(history::Column::Id)
            .all(self.inner.db.conn())
            .await?;
        records.retain(|r| same(r.title_id, &r.source_title));
        for (title_id, version_id) in versions_in(&records) {
            let Some(mut recorded) = Recorded::of(&records, title_id, version_id, &Albums::new()) else {
                continue;
            };
            recorded.state = TrackedState::Failed;
            recorded.release.protocol = match record.data.get("protocol").map(|p| p.to_ascii_lowercase()) {
                // The other applications write its number.
                Some(name) if name == "2" || name.starts_with("torrent") => Protocol::Torrent,
                Some(name) if name == "1" || name.starts_with("usenet") => Protocol::Usenet,
                _ if hash => Protocol::Torrent,
                _ => Protocol::Usenet,
            };
            let client = record.data.get("downloadClientName").or_else(|| record.data.get("downloadClient"));
            rows.push(
                self.insert_grab(None, client.cloned().unwrap_or_default(), download_id, recorded).await?,
            );
        }
        Ok(rows)
    }

    /// The tracks of each release of the albums.
    async fn tracks_of(&self, albums: Vec<i64>) -> Result<Albums> {
        let conn = self.inner.db.conn();
        // The items below others, each with the one it is below.
        let below = |parents: Vec<i64>| async move {
            let mut found: HashMap<i64, i64> = HashMap::new();
            for chunk in parents.chunks(BATCH) {
                let rows = item::Entity::find()
                    .select_only()
                    .columns([item::Column::Id, item::Column::ParentId])
                    .filter(item::Column::ParentId.is_in(chunk.iter().copied()))
                    .into_tuple::<(i64, Option<i64>)>()
                    .all(conn)
                    .await?;
                found.extend(rows.into_iter().filter_map(|(id, parent)| Some((id, parent?))));
            }
            Ok::<_, Error>(found)
        };
        let releases = below(albums).await?;
        let mut tracks: HashMap<i64, HashSet<i64>> = HashMap::new();
        for (track, release) in below(releases.keys().copied().collect()).await? {
            tracks.entry(release).or_default().insert(track);
        }
        let mut found = Albums::new();
        for (release, tracks) in tracks {
            if let Some(album) = releases.get(&release) {
                found.entry(*album).or_default().push(tracks);
            }
        }
        Ok(found)
    }

    /// Stores the grab of a download that was not sent to its client by this application.
    pub(crate) async fn record_grab(
        &self,
        stored: &Stored,
        item: &ClientItem,
        recorded: Recorded,
    ) -> Result<grab::Model> {
        self.insert_grab(Some(stored.row.id), stored.row.name.clone(), &item.download_id, recorded).await
    }

    async fn insert_grab(
        &self,
        client_id: Option<i64>,
        client_name: String,
        download_id: &str,
        recorded: Recorded,
    ) -> Result<grab::Model> {
        let now = mediarr_db::now();
        let release = serde_json::to_value(&recorded.release).map_err(|e| Error::Internal(e.to_string()))?;
        Ok(grab::ActiveModel {
            client_id: Set(client_id),
            client_name: Set(client_name),
            download_id: Set(Some(download_id.to_string())),
            protocol: Set(recorded.release.protocol.as_str().into()),
            media_type: Set(recorded.media_type),
            title_id: Set(recorded.title_id),
            version_id: Set(recorded.version_id),
            item_ids: Set(serde_json::json!(recorded.item_ids)),
            source_title: Set(recorded.release.title.clone()),
            indexer: Set(recorded.release.indexer.clone()),
            release: Set(release),
            state: Set(recorded.state.as_str().into()),
            status: Set("ok".into()),
            status_messages: Set(serde_json::json!([])),
            output_path: Set(None),
            grabbed_at: Set(recorded.grabbed_at),
            updated_at: Set(now),
            finished_at: Set(recorded.state.is_finished().then_some(now)),
            ..Default::default()
        }
        .insert(self.inner.db.conn())
        .await?)
    }
}

/// The tracks of each release that has any, by album.
type Albums = HashMap<i64, Vec<HashSet<i64>>>;

fn items_of(record: &history::Model) -> Vec<i64> {
    serde_json::from_value(record.item_ids.clone()).unwrap_or_default()
}

/// The titles and versions something was grabbed for: each of them gets a grab.
fn versions_in(records: &[history::Model]) -> Vec<(i64, Option<i64>)> {
    let mut versions: Vec<(i64, Option<i64>)> = records
        .iter()
        .filter(|r| r.event_type == HistoryEventType::Grabbed.as_str())
        .filter_map(|r| Some((r.title_id?, r.version_id)))
        .collect();
    versions.sort_unstable();
    versions.dedup();
    versions
}

/// What is to be stored as the grab of a download.
pub(crate) struct Recorded {
    pub media_type: Option<String>,
    pub title_id: Option<i64>,
    pub version_id: Option<i64>,
    pub item_ids: Vec<i64>,
    pub release: Release,
    pub state: TrackedState,
    pub grabbed_at: DateTime<Utc>,
}

impl Recorded {
    /// The grab of one version as the history tells it, `records` being those of one download
    /// with the oldest first.
    fn of(
        records: &[history::Model],
        title_id: i64,
        version_id: Option<i64>,
        albums: &Albums,
    ) -> Option<Self> {
        let of_version: Vec<&history::Model> =
            records.iter().filter(|r| r.title_id == Some(title_id) && r.version_id == version_id).collect();
        let is = |r: &&history::Model, event: HistoryEventType| r.event_type == event.as_str();
        let grabs = || of_version.iter().filter(|r| is(r, HistoryEventType::Grabbed));
        let grabbed = grabs().next_back()?;
        // A season is recorded episode by episode.
        let mut item_ids: Vec<i64> = grabs().flat_map(|r| items_of(r)).collect();
        item_ids.sort_unstable();
        item_ids.dedup();
        let since: Vec<&&history::Model> = of_version.iter().filter(|r| r.date >= grabbed.date).collect();
        let imported: HashSet<i64> = since
            .iter()
            .filter(|r| is(r, HistoryEventType::DownloadFolderImported))
            .flat_map(|r| items_of(r))
            .collect();
        // Music is grabbed by the album and imported by the track, and the record of a track can
        // name its album as well. An album is there once all tracks of one of its releases are.
        let is_imported = |id: &i64| match grabbed.media_type.as_str() {
            MUSIC => albums.get(id).is_some_and(|releases| releases.iter().any(|t| t.is_subset(&imported))),
            _ => imported.contains(id),
        };
        // Only a film is grabbed without saying which items of it. Elsewhere the library did
        // not know what the release was for, so nothing says that all of it arrived.
        let all_known = grabbed.media_type == FILM || grabs().all(|r| !items_of(r).is_empty());
        let ended = since.iter().rev().find(|r| {
            is(r, HistoryEventType::DownloadFolderImported)
                || is(r, HistoryEventType::DownloadFailed)
                || is(r, HistoryEventType::DownloadIgnored)
        });
        let state = match ended {
            Some(r) if is(r, HistoryEventType::DownloadFailed) => TrackedState::Failed,
            Some(r) if is(r, HistoryEventType::DownloadIgnored) => TrackedState::Ignored,
            // Not everything of it in the library: the import is tried for the rest.
            Some(_) if all_known && item_ids.iter().all(is_imported) => TrackedState::Imported,
            _ => TrackedState::Downloading,
        };
        let data = |name: &str| grabbed.data.get(name).and_then(serde_json::Value::as_str);
        let source = data("releaseSource")
            .map(|text| {
                let mut chars = text.chars();
                chars.next().map(|c| c.to_ascii_lowercase()).into_iter().chain(chars).collect::<String>()
            })
            .and_then(|text| serde_json::from_value::<ReleaseSource>(serde_json::Value::String(text)).ok())
            .unwrap_or_default();
        let release = serde_json::json!({
            "title": grabbed.source_title,
            // Set from the client the download is in.
            "protocol": "torrent",
            "downloadUrl": data("downloadUrl").unwrap_or_default(),
            "guid": data("guid"),
            "infoHash": data("torrentInfoHash"),
            "indexer": data("indexer"),
            "size": data("size").and_then(|s| s.parse::<i64>().ok()),
            "quality": grabbed.quality_name,
            "languages": serde_json::from_value::<Vec<String>>(grabbed.languages.clone()).unwrap_or_default(),
        });
        let mut release: Release = serde_json::from_value(release).ok()?;
        release.source = source;
        release.published_at = data("publishedDate").and_then(|date| date.parse().ok());
        Some(Self {
            media_type: Some(grabbed.media_type.clone()),
            title_id: Some(title_id),
            version_id,
            item_ids,
            release,
            state,
            grabbed_at: grabbed.date,
        })
    }
}
