//! Sending a release to a download client (upstream `DownloadService`,
//! `TorrentClientBase`, `UsenetClientBase`).
//!
//! The client is chosen, the release is checked against the blocklist, its file is fetched
//! from the indexer (a magnet link is used where there is one and the client takes it; an
//! indexer that answers with a redirect to a magnet link is followed there), the client is
//! told to add it, and the grab is recorded so that the download can be followed until it is
//! imported.

use mediarr_core::events::Action;
use mediarr_db::sea_orm::ActiveModelTrait;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_http::Request;

use crate::clients::DownloadClient;
use crate::entity::grab;
use crate::error::{Error, Result};
use crate::model::{AddRequest, GrabTarget, ItemStatus, Payload, Protocol, Release, SeedConfig};
use crate::service::Downloads;
use crate::store::Stored;
use crate::torrent;
use crate::tracking::TrackedState;

/// The largest torrent or NZB file that is fetched.
const MAX_FILE: usize = 50 * 1024 * 1024;

/// What is asked for when a release is grabbed.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct GrabRequest {
    pub release: Release,
    #[serde(default)]
    #[schema(required = false)]
    pub target: GrabTarget,
    /// Use this download client instead of choosing one.
    #[serde(default)]
    #[schema(required = false)]
    pub download_client_id: Option<i64>,
}

/// What became of a grab.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct GrabResult {
    /// The grab's id in Mediarr.
    pub id: i64,
    pub download_client_id: i64,
    pub download_client: String,
    /// The client's id for the download.
    pub download_id: String,
}

fn is_magnet(url: &str) -> bool {
    url.trim_start().get(..7).is_some_and(|s| s.eq_ignore_ascii_case("magnet:"))
}

/// A number among an indexer's settings, when it is filled in.
async fn indexer_number(through: &dyn IndexerFetch, indexer_id: i64, name: &str) -> Option<f64> {
    let value = through.setting(indexer_id, name).await?;
    value.as_f64().or_else(|| value.as_str().and_then(|text| text.trim().parse().ok()))
}

/// How long the owner wants torrents of an indexer seeded (upstream `SeedConfigProvider`).
/// Nothing for what is not set there: then the download client's own limits apply.
async fn seed_goals(through: &dyn IndexerFetch, indexer_id: i64, season_pack: bool) -> SeedConfig {
    let mut minutes = None;
    if season_pack {
        minutes = indexer_number(through, indexer_id, "packSeedTime").await;
    }
    if minutes.is_none() {
        minutes = indexer_number(through, indexer_id, "seedTime").await;
    }
    SeedConfig {
        ratio: indexer_number(through, indexer_id, "seedRatio").await,
        seed_time: minutes.map(|m| m as i64),
    }
}

/// Hands a torrent to the client. A client that has it already may refuse it, for example when
/// two versions of a title want the same one: then the grab is for the download that is there.
async fn add_torrent(client: &dyn DownloadClient, request: &AddRequest<'_>) -> Result<String> {
    let error = match client.add(request).await {
        Err(error) if !error.is_safe_mode() => error,
        other => return other,
    };
    let hash = match &request.payload {
        Payload::Magnet { hash, .. } | Payload::TorrentFile { hash, .. } => hash,
        Payload::Nzb { .. } => return Err(error),
    };
    let listed = client.items().await.unwrap_or_default();
    match listed.into_iter().find(|item| item.download_id.eq_ignore_ascii_case(hash)) {
        Some(item) => {
            tracing::debug!(%error, download = %item.title, "the client has the torrent already");
            Ok(item.download_id)
        }
        None => Err(error),
    }
}

impl Downloads {
    /// Sends `request.release` to a download client.
    pub async fn grab(&self, request: GrabRequest) -> Result<GrabResult> {
        // In a task of its own: a web request that is closed after the client took the release
        // and before the grab was recorded would leave a download nobody knows about.
        let downloads = self.clone();
        tokio::spawn(async move { downloads.send_and_record(request).await })
            .await
            .map_err(|error| Error::Internal(format!("the grab did not finish: {error}")))?
    }

    async fn send_and_record(&self, request: GrabRequest) -> Result<GrabResult> {
        self.inner.events.allow_change()?;
        if self.safe_mode() {
            tracing::warn!(target: "mediarr::safe_mode", release = %request.release.title, "a grab was refused");
            return Err(Error::SafeMode(format!("sending {} to a download client", request.release.title)));
        }
        let GrabRequest { mut release, target, download_client_id } = request;
        if release.title.trim().is_empty() {
            return Err(Error::invalid("the release has no title"));
        }
        if release.download_url.trim().is_empty()
            && release.magnet_url.as_deref().is_none_or(|m| m.trim().is_empty())
        {
            return Err(Error::invalid("the release has no download address"));
        }
        let stored = match download_client_id {
            Some(id) => {
                let stored = self.stored_clients().await?.into_iter().find(|c| c.row.id == id);
                let stored = stored.ok_or_else(|| Error::not_found(format!("download client {id}")))?;
                if stored.protocol() != release.protocol {
                    return Err(Error::invalid(format!(
                        "{} downloads {} releases, not {} releases",
                        stored.row.name,
                        stored.protocol().as_str(),
                        release.protocol.as_str()
                    )));
                }
                stored
            }
            None => {
                // The indexer can be set to send its releases to one download client.
                let preferred = match (release.download_client_id, release.indexer_id, self.indexer_fetch()) {
                    (Some(id), _, _) => Some(id),
                    (None, Some(indexer_id), Some(through)) => through
                        .setting(indexer_id, "downloadClientId")
                        .await
                        .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|t| t.trim().parse().ok())))
                        .filter(|id| *id > 0),
                    _ => None,
                };
                let clients = self.clients_for(release.protocol, preferred, &target.tags).await?;
                match self.client_with_another(&clients, &release, &target).await {
                    Some(stored) => stored,
                    None => self.next_of(clients),
                }
            }
        };
        if self.inner.blocklist.is_blocked(target.title_id, &release).await? {
            return Err(Error::ReleaseRejected(format!("{} is on the blocklist", release.title)));
        }
        let client = match self.instance(&stored).await {
            Ok(client) => client,
            Err(error) => {
                self.record_failure(stored.row.id, &error).await;
                return Err(error);
            }
        };
        if release.protocol == Protocol::Torrent
            && let (Some(indexer_id), Some(through)) = (release.indexer_id, self.indexer_fetch())
        {
            release.seed = seed_goals(&*through, indexer_id, release.season_pack).await;
        }
        let row = match self.join_download(&stored, &*client, &release, &target).await? {
            Some(row) => row,
            None => {
                let request = AddRequest {
                    payload: Payload::Magnet { uri: String::new(), hash: String::new() },
                    release: &release,
                    media_type: target.media_type.as_deref(),
                    recent: target.recent,
                };
                let download_id = match self.send(&*client, request, target.title_id).await {
                    Ok(id) => {
                        self.record_success(stored.row.id).await;
                        id
                    }
                    Err(error) => {
                        self.record_failure(stored.row.id, &error).await;
                        return Err(error);
                    }
                };
                let row = self.store_grab(&stored, &release, &target, &download_id).await?;
                let _book = self.inner.book.lock().await;
                self.follow(&stored, &row, release.size).await;
                row
            }
        };
        tracing::info!(release = %release.title, client = %stored.row.name, "grabbed a release");
        self.refresh_soon();
        let result = GrabResult {
            id: row.id,
            download_client_id: stored.row.id,
            download_client: stored.row.name.clone(),
            download_id: row.download_id.unwrap_or_default(),
        };
        self.inner.events.publish("grab", Action::Created, Some(row.id), &result);
        self.inner.events.publish("queue", Action::Sync, None, &serde_json::Value::Null);
        Ok(result)
    }

    /// The client that is at this very release already, for another version of the title.
    async fn client_with_another(
        &self,
        clients: &[Stored],
        release: &Release,
        target: &GrabTarget,
    ) -> Option<Stored> {
        let now = mediarr_db::now();
        for stored in clients.iter().filter(|c| !c.blocked(now)) {
            if self.download_for_another(stored, release, target).await.is_some() {
                return Some(stored.clone());
            }
        }
        None
    }

    /// Records the grab of a Usenet release with the download another version of the title has of
    /// it, when its client is still at that one. A client has a torrent only once, but it takes
    /// an NZB as often as it is sent, and would download the same files again.
    async fn join_download(
        &self,
        stored: &Stored,
        client: &dyn DownloadClient,
        release: &Release,
        target: &GrabTarget,
    ) -> Result<Option<grab::Model>> {
        if release.protocol != Protocol::Usenet {
            return Ok(None);
        }
        let Some(download_id) = self.download_for_another(stored, release, target).await else {
            return Ok(None);
        };
        // It can be filed under another category than the one it was sent with.
        let listed = client.items_and(std::slice::from_ref(&download_id)).await.unwrap_or_default();
        let under_way = listed.into_iter().any(|item| {
            item.download_id.eq_ignore_ascii_case(&download_id)
                && !matches!(item.status, ItemStatus::Completed | ItemStatus::Failed)
                && !item.is_encrypted
        });
        let _book = self.inner.book.lock().await;
        // It may have been finished and imported while the client was asked.
        if !under_way
            || self.download_for_another(stored, release, target).await.as_ref() != Some(&download_id)
        {
            return Ok(None);
        }
        let row = self.store_grab(stored, release, target, &download_id).await?;
        self.follow(stored, &row, release.size).await;
        Ok(Some(row))
    }

    async fn store_grab(
        &self,
        stored: &Stored,
        release: &Release,
        target: &GrabTarget,
        download_id: &str,
    ) -> Result<grab::Model> {
        let now = mediarr_db::now();
        let row = grab::ActiveModel {
            client_id: Set(Some(stored.row.id)),
            client_name: Set(stored.row.name.clone()),
            download_id: Set(Some(download_id.to_string())),
            protocol: Set(release.protocol.as_str().into()),
            media_type: Set(target.media_type.clone()),
            title_id: Set(target.title_id),
            version_id: Set(target.version_id),
            item_ids: Set(serde_json::json!(target.item_ids)),
            source_title: Set(release.title.clone()),
            indexer: Set(release.indexer.clone()),
            release: Set(serde_json::to_value(release).map_err(|e| Error::Internal(e.to_string()))?),
            state: Set(TrackedState::Downloading.as_str().into()),
            status: Set("ok".into()),
            status_messages: Set(serde_json::json!([])),
            output_path: Set(None),
            grabbed_at: Set(now),
            updated_at: Set(now),
            finished_at: Set(None),
            ..Default::default()
        }
        .insert(self.inner.db.conn())
        .await?;
        Ok(row)
    }

    /// Fetches what the client is to be handed, and hands it over.
    async fn send(
        &self,
        client: &dyn DownloadClient,
        mut request: AddRequest<'_>,
        title_id: Option<i64>,
    ) -> Result<String> {
        let release = request.release;
        match release.protocol {
            Protocol::Usenet => {
                let bytes = self.fetch(release, &release.download_url).await?;
                let bytes = match bytes {
                    Fetched::File(bytes) => bytes,
                    Fetched::Magnet(_) => {
                        return Err(Error::ReleaseUnavailable(format!(
                            "the indexer gave a magnet link for the NZB {}",
                            release.title
                        )));
                    }
                };
                let file_name = format!("{}.nzb", crate::paths::clean_file_name(&release.title));
                torrent::check_nzb(&file_name, &bytes)?;
                request.payload = Payload::Nzb { file_name, bytes };
                client.add(&request).await
            }
            Protocol::Torrent => {
                let magnet_url = release
                    .magnet_url
                    .clone()
                    .filter(|m| is_magnet(m))
                    .or_else(|| is_magnet(&release.download_url).then(|| release.download_url.clone()));
                let file_url =
                    Some(release.download_url.clone()).filter(|u| !u.trim().is_empty() && !is_magnet(u));
                // A magnet link first, unless the client wants the file and there is one. The
                // indexer can be set to have its magnet links taken even then.
                let prefer_magnet = match (release.indexer_id, self.indexer_fetch()) {
                    (Some(indexer_id), Some(through)) => through
                        .setting(indexer_id, "preferMagnetUrl")
                        .await
                        .and_then(|value| value.as_bool())
                        .unwrap_or(false),
                    _ => false,
                };
                if let Some(magnet) = &magnet_url
                    && (prefer_magnet || !client.prefers_torrent_file() || file_url.is_none())
                {
                    match self.add_magnet(client, &mut request, magnet, title_id).await {
                        Err(Error::Unsupported(why)) if file_url.is_some() => {
                            tracing::debug!(reason = %why, "the client does not take magnet links; the torrent file is fetched");
                        }
                        other => return other,
                    }
                }
                let Some(file_url) = file_url else {
                    return Err(Error::ReleaseUnavailable(format!(
                        "{} has neither a torrent file nor a magnet link",
                        release.title
                    )));
                };
                let fetched = match self.fetch(release, &file_url).await {
                    Ok(fetched) => fetched,
                    Err(error) => {
                        // The file is gone but a magnet link is known: use that instead.
                        if let Some(magnet) = &magnet_url {
                            tracing::debug!(%error, "the torrent file could not be fetched; the magnet link is used");
                            return self.add_magnet(client, &mut request, magnet, title_id).await;
                        }
                        return Err(error);
                    }
                };
                match fetched {
                    Fetched::Magnet(link) => self.add_magnet(client, &mut request, &link, title_id).await,
                    Fetched::File(bytes) => {
                        let hash = torrent::info_hash(&bytes).map_err(|e| {
                            Error::ReleaseUnavailable(format!(
                                "the indexer's file for {} is not a torrent: {e}",
                                release.title
                            ))
                        })?;
                        self.check_hash(release, &hash, title_id).await?;
                        let file_name = format!("{}.torrent", crate::paths::clean_file_name(&release.title));
                        request.payload = Payload::TorrentFile { file_name, bytes, hash };
                        add_torrent(client, &request).await
                    }
                }
            }
        }
    }

    async fn add_magnet(
        &self,
        client: &dyn DownloadClient,
        request: &mut AddRequest<'_>,
        link: &str,
        title_id: Option<i64>,
    ) -> Result<String> {
        let magnet = torrent::magnet(link)?;
        self.check_hash(request.release, &magnet.hash, title_id).await?;
        request.payload = Payload::Magnet { uri: link.trim().to_string(), hash: magnet.hash };
        add_torrent(client, request).await
    }

    /// Refuses a torrent whose hash differs from what the indexer said, or that is blocked.
    async fn check_hash(&self, release: &Release, hash: &str, title_id: Option<i64>) -> Result<()> {
        if let Some(said) = release.info_hash.as_deref().filter(|h| h.len() == 40)
            && !said.eq_ignore_ascii_case(hash)
        {
            tracing::debug!(said, found = hash, "the indexer gave another info hash than the torrent has");
        }
        // The indexer can be told to let torrents through whose hash is blocklisted: the same
        // torrent can be offered under another name by another tracker.
        let reject = match (release.indexer_id, self.indexer_fetch()) {
            (Some(indexer_id), Some(through)) => through
                .setting(indexer_id, "rejectBlocklistedTorrentHashesWhileGrabbing")
                .await
                .and_then(|value| value.as_bool())
                .unwrap_or(true),
            _ => true,
        };
        if reject && self.inner.blocklist.hash_blocked(title_id, hash).await? {
            return Err(Error::ReleaseRejected(format!("{} is on the blocklist", release.title)));
        }
        Ok(())
    }

    /// Fetches a release's file from its indexer.
    async fn fetch(&self, release: &Release, url: &str) -> Result<Fetched> {
        if let (Some(indexer_id), Some(through)) = (release.indexer_id, self.indexer_fetch()) {
            let fetched = through.fetch(indexer_id, url, &release.title).await.map_err(|error| {
                let said = |why: String| format!("the file of {} could not be fetched: {why}", release.title);
                match error {
                    FetchError::Gone(why) => Error::ReleaseGone(said(why)),
                    FetchError::Failed(why) => Error::ReleaseUnavailable(said(why)),
                }
            })?;
            if let Fetched::File(bytes) = &fetched {
                if bytes.is_empty() {
                    return Err(Error::ReleaseUnavailable(format!(
                        "the indexer gave an empty file for {}",
                        release.title
                    )));
                }
                if bytes.len() > MAX_FILE {
                    return Err(Error::ReleaseUnavailable(format!(
                        "the file of {} is larger than any release file should be",
                        release.title
                    )));
                }
            }
            return Ok(fetched);
        }
        let mut request = Request::get(url)
            .map_err(|e| Error::ReleaseUnavailable(format!("{url} is not a usable address: {e}")))?;
        for (name, value) in &release.download_headers {
            request = request
                .header(name, value)
                .map_err(|e| Error::invalid(format!("the download header {name} is not usable: {e}")))?;
        }
        let response = self.inner.http.execute(request).await.map_err(|e| {
            Error::ReleaseUnavailable(format!("the file of {} could not be fetched: {e}", release.title))
        })?;
        let status = response.status();
        if status.is_redirection() {
            let location =
                response.headers().get("location").and_then(|v| v.to_str().ok()).unwrap_or_default();
            if is_magnet(location) {
                return Ok(Fetched::Magnet(location.to_string()));
            }
            return Err(Error::ReleaseUnavailable(format!(
                "the indexer sent the file of {} to {location}",
                release.title
            )));
        }
        if status.as_u16() == 404 || status.as_u16() == 410 {
            return Err(Error::ReleaseGone(format!("the indexer no longer has {}", release.title)));
        }
        if status.as_u16() == 429 {
            return Err(Error::ReleaseUnavailable(format!(
                "the indexer refused to give {} for now: too many requests",
                release.title
            )));
        }
        if !status.is_success() {
            return Err(Error::ReleaseUnavailable(format!(
                "the indexer answered {status} for {}",
                release.title
            )));
        }
        let bytes = response.bytes().await.map_err(|e| {
            Error::ReleaseUnavailable(format!("the file of {} could not be read: {e}", release.title))
        })?;
        if bytes.is_empty() {
            return Err(Error::ReleaseUnavailable(format!(
                "the indexer gave an empty file for {}",
                release.title
            )));
        }
        if bytes.len() > MAX_FILE {
            return Err(Error::ReleaseUnavailable(format!(
                "the file of {} is larger than any release file should be",
                release.title
            )));
        }
        Ok(Fetched::File(bytes))
    }
}

/// A release's file as its indexer gave it.
#[derive(Debug, Clone)]
pub enum Fetched {
    /// The torrent or NZB file.
    File(bytes::Bytes),
    /// The indexer answered with a magnet link instead.
    Magnet(String),
}

/// Why an indexer gave no file for a release.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FetchError {
    /// The release, or the indexer it was found on, is no more.
    Gone(String),
    /// It could not be fetched this time.
    Failed(String),
}

/// Fetches a release's file through the indexer it was found on, with that indexer's sign-in,
/// limits and history. Set with [`Downloads::set_indexer_fetch`]; without it, or for a
/// release that does not name its indexer, the file is fetched from its address directly.
#[async_trait::async_trait]
pub trait IndexerFetch: Send + Sync + 'static {
    /// The file behind `link`. The indexer's history names the grab by `title`.
    async fn fetch(
        &self,
        indexer_id: i64,
        link: &str,
        title: &str,
    ) -> std::result::Result<Fetched, FetchError>;

    /// The value of one of the indexer's settings, when the indexer and the setting exist.
    async fn setting(&self, _indexer_id: i64, _name: &str) -> Option<serde_json::Value> {
        None
    }
}
