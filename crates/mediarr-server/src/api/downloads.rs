//! Download clients, remote path mappings, the Activity queue, the blocklist and grabbing a
//! release.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::{Command, Priority, Trigger};
use mediarr_core::paging::{Page, Paging};
use mediarr_downloads::blocklist::BlocklistItem;
use mediarr_downloads::grab::{FetchError, Fetched, GrabRequest, GrabResult, IndexerFetch};
use mediarr_downloads::mappings::RemotePathMappingInput;
use mediarr_downloads::model::{GrabTarget, Protocol, Release, ReleaseSource, SeedConfig};
use mediarr_downloads::paths::RemotePathMapping;
use mediarr_downloads::service::DownloadClientTest;
use mediarr_downloads::store::{DownloadClientInput, DownloadClientKind, DownloadClientView};
use mediarr_downloads::tracking::{QueueItem, QueueRemoval, QueueSummary};
use mediarr_downloads::{Downloads, Error};
use mediarr_indexers::service::{Download, Indexers, ReleaseResource};
use mediarr_releases::ReleaseKind;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(_) => Self::not_found(error.to_string()),
            Error::Invalid(_) | Error::Unsupported(_) | Error::NoClient(_) => {
                Self::invalid(error.to_string())
            }
            Error::Conflict(_) | Error::ReleaseRejected(_) => {
                Self { status: StatusCode::CONFLICT, code: "conflict", message: error.to_string() }
            }
            Error::SafeMode(what) => Self {
                status: StatusCode::FORBIDDEN,
                code: "safe_mode",
                message: format!("Safe mode is on, so {what} was not done"),
            },
            Error::Unreachable { .. }
            | Error::Authentication { .. }
            | Error::Client { .. }
            | Error::ReleaseUnavailable(_)
            | Error::ReleaseGone(_) => Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "unavailable",
                message: error.to_string(),
            },
            Error::Core(error) => error.into(),
            Error::Fs(error) => mediarr_core::Error::Fs(error).into(),
            Error::Db(error) => mediarr_core::Error::Query(error).into(),
            Error::Internal(message) => mediarr_core::Error::Internal(message).into(),
        }
    }
}

/// `unavailable`: the download client, or the indexer the release is on, could not be
/// reached, refused the credentials or answered with an error. The message says which.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 503)]
pub struct Unavailable(pub super::ErrorBody);

/// `safe_mode`: safe mode is on, and this would change something in a download client.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 403)]
pub struct SafeMode(pub super::ErrorBody);

fn downloads(core: &Core) -> Result<Arc<Downloads>, ApiError> {
    core.service::<Downloads>()
        .ok_or_else(|| mediarr_core::Error::Internal("the download service is not running".into()).into())
}

// ----- download clients ----------------------------------------------------------------------

/// Every kind of download client, with the settings its form is built from.
#[utoipa::path(
    get,
    path = "/downloadclient/kind",
    operation_id = "listDownloadClientKinds",
    tag = "Download clients",
    responses(
        (status = 200, description = "The kinds", body = Vec<DownloadClientKind>),
        answers::Internal
    )
)]
pub async fn kinds(State(core): State<Core>) -> ApiResult<Vec<DownloadClientKind>> {
    Ok(Json(downloads(&core)?.kinds()))
}

/// Every download client, secrets masked.
#[utoipa::path(
    get,
    path = "/downloadclient",
    operation_id = "listDownloadClients",
    tag = "Download clients",
    responses(
        (status = 200, description = "The clients", body = Vec<DownloadClientView>),
        answers::Internal
    )
)]
pub async fn list_clients(State(core): State<Core>) -> ApiResult<Vec<DownloadClientView>> {
    Ok(Json(downloads(&core)?.clients().await?))
}

/// Adds a download client. Its settings are checked, the client is not contacted; test it
/// for that.
#[utoipa::path(
    post,
    path = "/downloadclient",
    operation_id = "createDownloadClient",
    tag = "Download clients",
    request_body = DownloadClientInput,
    responses(
        (status = 201, description = "The client", body = DownloadClientView),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_client(
    State(core): State<Core>,
    Body(input): Body<DownloadClientInput>,
) -> Result<(StatusCode, Json<DownloadClientView>), ApiError> {
    Ok((StatusCode::CREATED, Json(downloads(&core)?.create_client(input).await?)))
}

/// One download client, secrets masked.
#[utoipa::path(
    get,
    path = "/downloadclient/{id}",
    operation_id = "getDownloadClient",
    tag = "Download clients",
    params(("id", description = "Id of the client")),
    responses(
        (status = 200, description = "The client", body = DownloadClientView),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_client(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<DownloadClientView> {
    Ok(Json(downloads(&core)?.client(id).await?))
}

/// Changes a download client. A secret sent as `********` keeps the stored one; the kind
/// cannot change.
#[utoipa::path(
    put,
    path = "/downloadclient/{id}",
    operation_id = "updateDownloadClient",
    tag = "Download clients",
    params(("id", description = "Id of the client")),
    request_body = DownloadClientInput,
    responses(
        (status = 200, description = "The client", body = DownloadClientView),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_client(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<DownloadClientInput>,
) -> ApiResult<DownloadClientView> {
    Ok(Json(downloads(&core)?.update_client(id, input).await?))
}

/// Removes a download client. Its downloads stay in the client.
#[utoipa::path(
    delete,
    path = "/downloadclient/{id}",
    operation_id = "deleteDownloadClient",
    tag = "Download clients",
    params(("id", description = "Id of the client")),
    responses(
        (status = 204, description = "The client is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_client(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    downloads(&core)?.delete_client(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tests settings for a new client against the client, without storing them. Only reading
/// requests and the sign-in are sent, apart from creating a missing category, which is not
/// done in safe mode.
#[utoipa::path(
    post,
    path = "/downloadclient/test",
    operation_id = "testDownloadClient",
    tag = "Download clients",
    request_body = DownloadClientInput,
    responses(
        (status = 200, description = "What the test found", body = DownloadClientTest),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn test_new_client(
    State(core): State<Core>,
    Body(input): Body<DownloadClientInput>,
) -> ApiResult<DownloadClientTest> {
    Ok(Json(downloads(&core)?.test_client(input, None).await?))
}

/// Which stored client an action is asked of, when its form edits one.
#[derive(Debug, Clone, Copy, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ClientActionQuery {
    /// The stored client being changed: its secrets stand in for those sent as `********`.
    pub id: Option<i64>,
}

/// Asks a client, with the settings of its form, for what a field offers to choose from
/// (upstream's provider action). `categories` lists the categories the client has.
#[utoipa::path(
    post,
    path = "/downloadclient/action/{name}",
    operation_id = "downloadClientAction",
    tag = "Download clients",
    params(("name", description = "The action: `categories`"), ClientActionQuery),
    request_body = DownloadClientInput,
    responses(
        (status = 200, description = "The choices", body = Vec<mediarr_downloads::service::ActionOption>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        Unavailable,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn client_action(
    State(core): State<Core>,
    Path(name): Path<String>,
    Query(query): Query<ClientActionQuery>,
    Body(input): Body<DownloadClientInput>,
) -> ApiResult<Vec<mediarr_downloads::service::ActionOption>> {
    Ok(Json(downloads(&core)?.client_action(&name, input, query.id).await?))
}

/// Tests changed settings of a stored client; secrets sent as `********` are the stored ones.
#[utoipa::path(
    post,
    path = "/downloadclient/{id}/test",
    operation_id = "testStoredDownloadClient",
    tag = "Download clients",
    params(("id", description = "Id of the client")),
    request_body = DownloadClientInput,
    responses(
        (status = 200, description = "What the test found", body = DownloadClientTest),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn test_client(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<DownloadClientInput>,
) -> ApiResult<DownloadClientTest> {
    Ok(Json(downloads(&core)?.test_client(input, Some(id)).await?))
}

// ----- remote path mappings ------------------------------------------------------------------

/// Every remote path mapping.
#[utoipa::path(
    get,
    path = "/remotepathmapping",
    operation_id = "listRemotePathMappings",
    tag = "Remote path mappings",
    responses(
        (status = 200, description = "The mappings", body = Vec<RemotePathMapping>),
        answers::Internal
    )
)]
pub async fn list_mappings(State(core): State<Core>) -> ApiResult<Vec<RemotePathMapping>> {
    Ok(Json(downloads(&core)?.mappings().await?))
}

/// Adds a remote path mapping. The local path must exist.
#[utoipa::path(
    post,
    path = "/remotepathmapping",
    operation_id = "createRemotePathMapping",
    tag = "Remote path mappings",
    request_body = RemotePathMappingInput,
    responses(
        (status = 201, description = "The mapping", body = RemotePathMapping),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_mapping(
    State(core): State<Core>,
    Body(input): Body<RemotePathMappingInput>,
) -> Result<(StatusCode, Json<RemotePathMapping>), ApiError> {
    Ok((StatusCode::CREATED, Json(downloads(&core)?.add_mapping(input).await?)))
}

/// One remote path mapping.
#[utoipa::path(
    get,
    path = "/remotepathmapping/{id}",
    operation_id = "getRemotePathMapping",
    tag = "Remote path mappings",
    params(("id", description = "Id of the mapping")),
    responses(
        (status = 200, description = "The mapping", body = RemotePathMapping),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_mapping(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<RemotePathMapping> {
    Ok(Json(downloads(&core)?.mapping(id).await?))
}

/// Changes a remote path mapping.
#[utoipa::path(
    put,
    path = "/remotepathmapping/{id}",
    operation_id = "updateRemotePathMapping",
    tag = "Remote path mappings",
    params(("id", description = "Id of the mapping")),
    request_body = RemotePathMappingInput,
    responses(
        (status = 200, description = "The mapping", body = RemotePathMapping),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_mapping(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<RemotePathMappingInput>,
) -> ApiResult<RemotePathMapping> {
    Ok(Json(downloads(&core)?.update_mapping(id, input).await?))
}

/// Removes a remote path mapping.
#[utoipa::path(
    delete,
    path = "/remotepathmapping/{id}",
    operation_id = "deleteRemotePathMapping",
    tag = "Remote path mappings",
    params(("id", description = "Id of the mapping")),
    responses(
        (status = 204, description = "The mapping is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_mapping(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    downloads(&core)?.delete_mapping(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- queue ---------------------------------------------------------------------------------

/// Which part of the queue to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct QueueQuery {
    /// Page to return, counted from 1.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    /// Entries per page, at most 1000.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    /// Only downloads for titles of this media type.
    #[param(value_type = String, required = false)]
    pub media_type: Option<String>,
    /// Also downloads in Mediarr's categories that Mediarr did not grab.
    pub include_unknown: bool,
}

impl Default for QueueQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 50, media_type: None, include_unknown: true }
    }
}

/// A page of the queue, under one name for the description.
type QueuePage = Page<QueueItem>;

/// The downloads Mediarr follows that are not dealt with yet, oldest first.
#[utoipa::path(
    get,
    path = "/queue",
    operation_id = "listQueue",
    tag = "Queue",
    params(QueueQuery),
    responses(
        (status = 200, description = "One page of the queue", body = QueuePage),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn queue(State(core): State<Core>, Query(query): Query<QueueQuery>) -> ApiResult<Page<QueueItem>> {
    let paging = Paging::new(query.page, query.page_size)?;
    Ok(Json(downloads(&core)?.queue(paging, query.media_type.as_deref(), query.include_unknown).await?))
}

/// How many entries the queue has, and how many have warnings or errors.
#[utoipa::path(
    get,
    path = "/queue/status",
    operation_id = "getQueueStatus",
    tag = "Queue",
    responses(
        (status = 200, description = "The counts", body = QueueSummary),
        answers::Internal
    )
)]
pub async fn queue_status(State(core): State<Core>) -> ApiResult<QueueSummary> {
    Ok(Json(downloads(&core)?.queue_summary().await))
}

/// Removes an entry from the queue: from the client too unless `removeFromClient=false`,
/// and blocklisted with `blocklist=true`.
#[utoipa::path(
    delete,
    path = "/queue/{id}",
    operation_id = "removeFromQueue",
    tag = "Queue",
    params(("id", description = "Id of the entry"), QueueRemoval),
    responses(
        (status = 204, description = "The entry is gone"),
        answers::Invalid,
        SafeMode,
        answers::NotFound,
        answers::Conflict,
        Unavailable,
        answers::Internal
    )
)]
pub async fn remove_from_queue(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(removal): Query<QueueRemoval>,
) -> Result<StatusCode, ApiError> {
    downloads(&core)?.remove_from_queue(id, removal).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a release that waits in the queue (held back by a delay, or refused by every
/// download client for now) to a download client at once.
#[utoipa::path(
    post,
    path = "/queue/grab/{id}",
    operation_id = "grabFromQueue",
    tag = "Queue",
    params(("id", description = "Id of the waiting entry")),
    responses(
        (status = 204, description = "The release was sent to a download client"),
        answers::Invalid,
        answers::OtherSite,
        SafeMode,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn grab_from_queue(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    downloads(&core)?.grab_from_queue(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends several waiting releases of the queue to download clients, each as
/// `POST /queue/grab/{id}` would.
#[utoipa::path(
    post,
    path = "/queue/grab/bulk",
    operation_id = "grabManyFromQueue",
    tag = "Queue",
    request_body = Ids,
    responses(
        (status = 204, description = "The releases were sent to download clients"),
        answers::Invalid,
        answers::OtherSite,
        SafeMode,
        answers::NotFound,
        Unavailable,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn grab_many_from_queue(
    State(core): State<Core>,
    Body(ids): Body<Ids>,
) -> Result<StatusCode, ApiError> {
    let downloads = downloads(&core)?;
    for id in ids.ids {
        downloads.grab_from_queue(id).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Tries an entry again: a blocked import is checked and imported again; for a failed
/// download another release is searched for.
#[utoipa::path(
    post,
    path = "/queue/{id}/retry",
    operation_id = "retryQueueItem",
    tag = "Queue",
    params(("id", description = "Id of the entry")),
    responses(
        (status = 200, description = "The entry as it is now", body = QueueItem),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        Unavailable,
        answers::Internal
    )
)]
pub async fn retry(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<QueueItem> {
    let downloads = downloads(&core)?;
    // It can import, so it goes on when the request is closed: half an import must not be
    // left. Somebody still waits for the answer, which the new task has to be told.
    let retried = tokio::spawn(mediarr_import::answering_a_person(async move { downloads.retry(id).await }));
    let item = retried
        .await
        .map_err(|error| mediarr_core::Error::Internal(format!("the retry did not finish: {error}")))??;
    Ok(Json(item))
}

/// Asks the clients about the downloads now instead of at the next scheduled time.
#[utoipa::path(
    post,
    path = "/queue/refresh",
    operation_id = "refreshQueue",
    tag = "Queue",
    responses(
        (status = 201, description = "The command that does it", body = Command),
        answers::OtherSite,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn refresh_queue(State(core): State<Core>) -> Result<(StatusCode, Json<Command>), ApiError> {
    let command = core
        .commands()
        .push(mediarr_downloads::tasks::REFRESH, serde_json::json!({}), Priority::High, Trigger::Manual)
        .await?;
    Ok((StatusCode::CREATED, Json(command)))
}

// ----- blocklist -----------------------------------------------------------------------------

/// Which part of the blocklist to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct BlocklistQuery {
    /// Page to return, counted from 1.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    /// Entries per page, at most 1000.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    /// Only releases of titles of this media type.
    #[param(value_type = String, required = false)]
    pub media_type: Option<String>,
    /// Only releases of this title.
    #[param(value_type = i64, required = false)]
    pub title_id: Option<i64>,
}

impl Default for BlocklistQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 50, media_type: None, title_id: None }
    }
}

/// A page of the blocklist, under one name for the description.
type BlocklistPage = Page<BlocklistItem>;

/// The blocked releases, newest first.
#[utoipa::path(
    get,
    path = "/blocklist",
    operation_id = "listBlocklist",
    tag = "Blocklist",
    params(BlocklistQuery),
    responses(
        (status = 200, description = "One page of the blocklist", body = BlocklistPage),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn blocklist(
    State(core): State<Core>,
    Query(query): Query<BlocklistQuery>,
) -> ApiResult<Page<BlocklistItem>> {
    let paging = Paging::new(query.page, query.page_size)?;
    Ok(Json(downloads(&core)?.blocklist().page(paging, query.media_type.as_deref(), query.title_id).await?))
}

/// Which entries to remove.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct BlocklistRemoval {
    pub ids: Vec<i64>,
}

/// How many entries were removed.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct BlocklistRemoved {
    pub removed: u64,
}

/// Removes several entries from the blocklist; their releases may be grabbed again.
#[utoipa::path(
    delete,
    path = "/blocklist",
    operation_id = "removeFromBlocklist",
    tag = "Blocklist",
    request_body = BlocklistRemoval,
    responses(
        (status = 200, description = "How many were removed", body = BlocklistRemoved),
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn delete_blocked_many(
    State(core): State<Core>,
    Body(removal): Body<BlocklistRemoval>,
) -> ApiResult<BlocklistRemoved> {
    Ok(Json(BlocklistRemoved { removed: downloads(&core)?.delete_blocked_many(&removal.ids).await? }))
}

/// Removes one entry from the blocklist.
#[utoipa::path(
    delete,
    path = "/blocklist/{id}",
    operation_id = "deleteBlocklistEntry",
    tag = "Blocklist",
    params(("id", description = "Id of the entry")),
    responses(
        (status = 204, description = "The entry is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_blocked(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    downloads(&core)?.delete_blocked(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Empties the blocklist.
#[utoipa::path(
    post,
    path = "/blocklist/clear",
    operation_id = "clearBlocklist",
    tag = "Blocklist",
    responses(
        (status = 200, description = "How many were removed", body = BlocklistRemoved),
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn clear_blocklist(State(core): State<Core>) -> ApiResult<BlocklistRemoved> {
    Ok(Json(BlocklistRemoved { removed: downloads(&core)?.clear_blocklist().await? }))
}

// ----- grabbing ------------------------------------------------------------------------------

/// Sends a release to a download client: the one given, or the one chosen by protocol,
/// tags and priority. Refused in safe mode.
#[utoipa::path(
    post,
    path = "/download/grab",
    operation_id = "grabRelease",
    tag = "Queue",
    request_body = GrabRequest,
    responses(
        (status = 201, description = "The grab", body = GrabResult),
        answers::Invalid,
        SafeMode,
        answers::NotFound,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        Unavailable,
        answers::Internal
    )
)]
pub async fn grab(
    State(core): State<Core>,
    Body(request): Body<GrabRequest>,
) -> Result<(StatusCode, Json<GrabResult>), ApiError> {
    Ok((StatusCode::CREATED, Json(downloads(&core)?.grab(request).await?)))
}

// ----- grabbing from a search of the indexers ---------------------------------------------

/// Fetches releases' files through the indexer service, so that the indexer's sign-in, grab
/// limit and history apply.
#[derive(Debug)]
pub struct IndexerFiles(pub Arc<Indexers>);

#[async_trait::async_trait]
impl IndexerFetch for IndexerFiles {
    async fn fetch(&self, indexer_id: i64, link: &str, title: &str) -> Result<Fetched, FetchError> {
        match self.0.download_titled(indexer_id, link, "Mediarr", Some(title)).await {
            Ok(Download::Magnet(magnet)) => Ok(Fetched::Magnet(magnet)),
            Ok(Download::File { data, .. }) => Ok(Fetched::File(data.into())),
            Err(error @ mediarr_core::Error::NotFound(_)) => Err(FetchError::Gone(error.to_string())),
            Err(error) => Err(FetchError::Failed(error.to_string())),
        }
    }

    async fn setting(&self, indexer_id: i64, name: &str) -> Option<serde_json::Value> {
        let indexer = self.0.get(indexer_id).await.ok()?;
        indexer.fields.into_iter().find(|field| field.name == name).map(|field| field.value)
    }
}

/// A release from search results, as the download clients take it.
fn release_of(found: &ReleaseResource) -> Result<Release, ApiError> {
    let release = &found.release;
    let title = release
        .title
        .clone()
        .filter(|t| !t.trim().is_empty())
        .ok_or_else(|| ApiError::invalid("the release has no title"))?;
    let download_url = release
        .download_url
        .clone()
        .or_else(|| release.magnet_url.clone())
        .ok_or_else(|| ApiError::invalid(format!("{title} has no download address")))?;
    let protocol = match found.protocol {
        mediarr_indexers::model::Protocol::Torrent => Protocol::Torrent,
        mediarr_indexers::model::Protocol::Usenet => Protocol::Usenet,
    };
    let season_pack = mediarr_releases::parser::parse(ReleaseKind::Episode, &title)
        .episode
        .is_some_and(|episode| episode.full_season);
    let flags = release
        .indexer_flags
        .iter()
        .filter_map(|flag| serde_json::to_value(flag).ok().and_then(|v| v.as_str().map(str::to_string)))
        .collect();
    Ok(Release {
        title,
        protocol,
        download_url,
        guid: release.guid.clone(),
        magnet_url: release.magnet_url.clone(),
        info_hash: release.info_hash.clone(),
        indexer: Some(found.indexer.clone()),
        indexer_id: Some(found.indexer_id),
        download_client_id: None,
        size: release.size,
        published_at: release.publish_date,
        // The goals set on the indexer are filled in when it is grabbed. What the feed states is
        // only the least the tracker asks for, and would take the place of the owner's own limits.
        seed: SeedConfig::default(),
        download_headers: Default::default(),
        quality: None,
        languages: release.languages.clone(),
        indexer_flags: flags,
        season_pack,
        source: ReleaseSource::InteractiveSearch,
    })
}

/// A release from search results to send to a download client.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchGrab {
    /// The release as the search gave it.
    pub release: ReleaseResource,
    /// Use this download client instead of choosing one by protocol and priority.
    #[serde(default)]
    #[schema(required = false)]
    pub download_client_id: Option<i64>,
}

/// Several releases from search results to send to download clients.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchGrabBulk {
    pub releases: Vec<ReleaseResource>,
    #[serde(default)]
    #[schema(required = false)]
    pub download_client_id: Option<i64>,
}

/// What became of one release of a bulk grab.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SearchGrabOutcome {
    pub title: String,
    #[schema(required = true)]
    pub grab: Option<GrabResult>,
    /// Why it was not sent.
    #[schema(required = true)]
    pub error: Option<String>,
}

/// Sends a release found by a search to a download client. The file is fetched through its
/// indexer. Refused in safe mode.
#[utoipa::path(
    post,
    path = "/search/grab",
    operation_id = "grabSearchRelease",
    tag = "Search",
    request_body = SearchGrab,
    responses(
        (status = 201, description = "The grab", body = GrabResult),
        answers::Invalid,
        SafeMode,
        answers::NotFound,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        Unavailable,
        answers::Internal
    )
)]
pub async fn grab_found(
    State(core): State<Core>,
    Body(request): Body<SearchGrab>,
) -> Result<(StatusCode, Json<GrabResult>), ApiError> {
    let release = release_of(&request.release)?;
    let grab = GrabRequest {
        release,
        target: GrabTarget::default(),
        download_client_id: request.download_client_id,
    };
    Ok((StatusCode::CREATED, Json(downloads(&core)?.grab(grab).await?)))
}

/// Sends several releases found by a search to download clients, one after the other. Each
/// is answered on its own: one that fails does not stop the others.
#[utoipa::path(
    post,
    path = "/search/grab/bulk",
    operation_id = "grabSearchReleases",
    tag = "Search",
    request_body = SearchGrabBulk,
    responses(
        (status = 200, description = "What became of each", body = Vec<SearchGrabOutcome>),
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn grab_found_bulk(
    State(core): State<Core>,
    Body(request): Body<SearchGrabBulk>,
) -> ApiResult<Vec<SearchGrabOutcome>> {
    let service = downloads(&core)?;
    let mut outcomes = Vec::with_capacity(request.releases.len());
    for found in &request.releases {
        let title = found.release.title.clone().unwrap_or_default();
        let outcome = match release_of(found) {
            Err(error) => SearchGrabOutcome { title, grab: None, error: Some(error.message) },
            Ok(release) => {
                let grab = GrabRequest {
                    release,
                    target: GrabTarget::default(),
                    download_client_id: request.download_client_id,
                };
                match service.grab(grab).await {
                    Ok(result) => SearchGrabOutcome { title, grab: Some(result), error: None },
                    Err(error) => {
                        SearchGrabOutcome { title, grab: None, error: Some(ApiError::from(error).message) }
                    }
                }
            }
        };
        outcomes.push(outcome);
    }
    Ok(Json(outcomes))
}

/// Changes several download clients at once: all of them or none.
#[utoipa::path(
    put,
    path = "/downloadclient/bulk",
    operation_id = "bulkUpdateDownloadClients",
    tag = "Download clients",
    request_body = mediarr_downloads::store::ClientBulkChange,
    responses(
        (status = 200, description = "The clients as they are now", body = [DownloadClientView]),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn bulk_update_clients(
    State(core): State<Core>,
    Body(change): Body<mediarr_downloads::store::ClientBulkChange>,
) -> ApiResult<Vec<DownloadClientView>> {
    Ok(Json(downloads(&core)?.bulk_update(change).await?))
}

/// The ids of several entries.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = DownloadIds)]
pub struct Ids {
    pub ids: Vec<i64>,
}

/// Deletes several download clients: all of them or none.
#[utoipa::path(
    delete,
    path = "/downloadclient/bulk",
    operation_id = "bulkDeleteDownloadClients",
    tag = "Download clients",
    request_body = Ids,
    responses(
        (status = 204, description = "They are gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn bulk_delete_clients(
    State(core): State<Core>,
    Body(ids): Body<Ids>,
) -> Result<StatusCode, ApiError> {
    downloads(&core)?.bulk_delete(&ids.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// How the test of one saved client went.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DownloadClientTestOutcome {
    pub id: i64,
    #[serde(flatten)]
    pub result: DownloadClientTest,
}

/// Tests every enabled download client as it is saved.
#[utoipa::path(
    post,
    path = "/downloadclient/testall",
    operation_id = "testAllDownloadClients",
    tag = "Download clients",
    responses(
        (status = 200, description = "How each test went", body = [DownloadClientTestOutcome]),
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn test_all_clients(State(core): State<Core>) -> ApiResult<Vec<DownloadClientTestOutcome>> {
    let results = downloads(&core)?.test_all().await?;
    Ok(Json(results.into_iter().map(|(id, result)| DownloadClientTestOutcome { id, result }).collect()))
}

/// Removes several entries from the queue, each as `DELETE /queue/{id}` would.
#[utoipa::path(
    delete,
    path = "/queue/bulk",
    operation_id = "removeManyFromQueue",
    tag = "Queue",
    params(QueueRemoval),
    request_body = Ids,
    responses(
        (status = 204, description = "The entries are gone"),
        answers::Invalid,
        SafeMode,
        answers::NotFound,
        answers::Conflict,
        Unavailable,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn remove_many_from_queue(
    State(core): State<Core>,
    Query(removal): Query<QueueRemoval>,
    Body(ids): Body<Ids>,
) -> Result<StatusCode, ApiError> {
    let downloads = downloads(&core)?;
    // In a task of its own, so that a closed request does not leave the rest of them; and one
    // that cannot be removed does not keep the others in the queue.
    let all = tokio::spawn(async move {
        let mut failed = Ok(());
        for id in ids.ids {
            let removed = downloads.remove_from_queue(id, removal).await;
            failed = failed.and(removed);
        }
        failed
    });
    all.await
        .map_err(|error| mediarr_core::Error::Internal(format!("the removal did not finish: {error}")))??;
    Ok(StatusCode::NO_CONTENT)
}
