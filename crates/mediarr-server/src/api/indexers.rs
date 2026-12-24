//! Indexers: the ones added, what can be added, tests, searches, downloads, history,
//! statistics, app profiles, proxies, and each indexer as a Newznab or Torznab API.

use std::collections::HashMap;
use std::net::SocketAddr;
use std::sync::Arc;

use axum::Json;
use axum::extract::{ConnectInfo, State};
use axum::http::{Extensions, HeaderMap, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::paging::Paging;
use mediarr_indexers::categories::{self, Category};
use mediarr_indexers::feed;
use mediarr_indexers::indexer::{NO_MORE_PAGES, NO_SUCH_CATEGORY, UNSUPPORTED_SEARCH};
use mediarr_indexers::search::{SearchQuery, SearchType};
use mediarr_indexers::service::{
    AppProfile, AppProfileInput, BulkChange, Download, HistoryPage, HistoryRecord, IndexerInput,
    IndexerResource, IndexerSchema, IndexerStatus, Indexers, ProxyInput, ProxyResource, SearchMode,
    SearchRequest, SearchResults, Stats, TestResult,
};
use mediarr_users::Users;
use mediarr_users::auth::Credentials;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// The download clients, as the options of the indexers' download client setting.
async fn client_options(core: &Core) -> Option<Vec<mediarr_indexers::service::FieldOption>> {
    let downloads = core.service::<mediarr_downloads::Downloads>()?;
    let clients = downloads.clients().await.ok()?;
    Some(
        std::iter::once(mediarr_indexers::service::FieldOption { value: "0".into(), name: "Any".into() })
            .chain(clients.into_iter().map(|c| mediarr_indexers::service::FieldOption {
                value: c.id.to_string(),
                name: format!("{} ({})", c.name, c.protocol.as_str()),
            }))
            .collect(),
    )
}

/// Puts the download clients into an indexer's download client setting.
fn with_client_options(
    options: Option<&Vec<mediarr_indexers::service::FieldOption>>,
    fields: &mut [mediarr_indexers::service::SchemaField],
) {
    if let (Some(options), Some(field)) =
        (options, fields.iter_mut().find(|f| f.name == mediarr_indexers::service::DOWNLOAD_CLIENT_FIELD))
    {
        field.options = options.clone();
    }
}

fn service(core: &Core) -> Result<Arc<Indexers>, ApiError> {
    core.service::<Indexers>().ok_or_else(|| ApiError {
        status: StatusCode::SERVICE_UNAVAILABLE,
        code: "internal",
        message: "the indexers are not running".into(),
    })
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ListParams {
    /// Only the enabled indexers this media type searches: those with a category it uses.
    pub media_type: Option<String>,
}

/// Every indexer added, by name; or those a media type uses.
#[utoipa::path(get, path = "/indexer", operation_id = "listIndexers", tag = "Indexers", params(ListParams),
    responses((status = 200, description = "The indexers", body = [IndexerResource]), answers::Invalid, answers::Internal))]
pub async fn list(State(core): State<Core>, Query(p): Query<ListParams>) -> ApiResult<Vec<IndexerResource>> {
    let indexers = service(&core)?;
    let mut list = match p.media_type.as_deref() {
        None => indexers.list().await?,
        Some(id) => {
            core.media_types().require(id)?;
            indexers.for_media_type(id).await?
        }
    };
    let options = client_options(&core).await;
    for indexer in &mut list {
        with_client_options(options.as_ref(), &mut indexer.fields);
    }
    Ok(Json(list))
}

/// Everything that can be added: every definition, and the Newznab and Torznab presets, with
/// the settings each asks for.
#[utoipa::path(get, path = "/indexer/schema", operation_id = "indexerSchema", tag = "Indexers",
    responses((status = 200, description = "What can be added", body = [IndexerSchema]), answers::Internal))]
pub async fn schema(State(core): State<Core>) -> ApiResult<Vec<IndexerSchema>> {
    let mut list = service(&core)?.schema();
    let options = client_options(&core).await;
    for schema in &mut list {
        with_client_options(options.as_ref(), &mut schema.fields);
    }
    Ok(Json(list))
}

/// The standard categories every indexer's own are mapped onto.
#[utoipa::path(get, path = "/indexer/categories", operation_id = "indexerCategories", tag = "Indexers",
    responses((status = 200, description = "The standard categories", body = [Category])))]
pub async fn categories() -> Json<Vec<Category>> {
    Json(categories::standard_tree())
}

/// One indexer.
#[utoipa::path(get, path = "/indexer/{id}", operation_id = "getIndexer", tag = "Indexers",
    params(("id", description = "Id of the indexer")),
    responses((status = 200, description = "The indexer", body = IndexerResource), answers::NotFound, answers::Internal))]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<IndexerResource> {
    let mut indexer = service(&core)?.get(id).await?;
    with_client_options(client_options(&core).await.as_ref(), &mut indexer.fields);
    Ok(Json(indexer))
}

/// Adds an indexer.
///
/// Secret settings are never sent back: they come as `********`, and sending that back keeps
/// the stored value.
#[utoipa::path(post, path = "/indexer", operation_id = "createIndexer", tag = "Indexers", request_body = IndexerInput,
    responses((status = 201, description = "The new indexer", body = IndexerResource), answers::Invalid, answers::OtherSite, answers::Conflict,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create(
    State(core): State<Core>,
    Body(input): Body<IndexerInput>,
) -> Result<(StatusCode, Json<IndexerResource>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create(input).await?)))
}

/// Changes an indexer.
#[utoipa::path(put, path = "/indexer/{id}", operation_id = "updateIndexer", tag = "Indexers", request_body = IndexerInput,
    params(("id", description = "Id of the indexer")),
    responses((status = 200, description = "The changed indexer", body = IndexerResource), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<IndexerInput>,
) -> ApiResult<IndexerResource> {
    Ok(Json(service(&core)?.update(id, input).await?))
}

/// Deletes an indexer and its history.
#[utoipa::path(delete, path = "/indexer/{id}", operation_id = "deleteIndexer", tag = "Indexers",
    params(("id", description = "Id of the indexer")),
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn delete(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// A flag an indexer can put on a release (upstream's `/indexerflag`).
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IndexerFlagInfo {
    /// What releases and the `requiredFlags` setting carry.
    pub id: String,
    pub name: String,
}

/// The flags indexers put on releases, which an indexer's `requiredFlags` can ask for.
#[utoipa::path(get, path = "/indexer/flags", operation_id = "listIndexerFlags", tag = "Indexers",
    responses((status = 200, description = "The flags", body = [IndexerFlagInfo])))]
pub async fn flags() -> Json<Vec<IndexerFlagInfo>> {
    Json(
        mediarr_indexers::service::REQUIRED_FLAGS
            .iter()
            .map(|(id, name)| IndexerFlagInfo { id: (*id).into(), name: (*name).into() })
            .collect(),
    )
}

/// Changes several indexers at once.
#[utoipa::path(put, path = "/indexer/bulk", operation_id = "bulkUpdateIndexers", tag = "Indexers", request_body = BulkChange,
    responses((status = 200, description = "The changed indexers", body = [IndexerResource]), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn bulk_update(
    State(core): State<Core>,
    Body(change): Body<BulkChange>,
) -> ApiResult<Vec<IndexerResource>> {
    Ok(Json(service(&core)?.bulk_update(change).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Ids {
    pub ids: Vec<i64>,
}

/// Deletes several indexers.
#[utoipa::path(delete, path = "/indexer/bulk", operation_id = "bulkDeleteIndexers", tag = "Indexers", request_body = Ids,
    responses((status = 204, description = "Deleted"), answers::Invalid, answers::OtherSite, answers::NotFound, answers::BodyTooLarge,
        answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn bulk_delete(State(core): State<Core>, Body(ids): Body<Ids>) -> Result<StatusCode, ApiError> {
    service(&core)?.bulk_delete(&ids.ids).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SavedParams {
    /// The id of the saved entry the form edits, whose stored secrets `********` stands for.
    pub id: Option<i64>,
}

/// Tests settings before they are saved: the indexer must answer a search with releases.
#[utoipa::path(post, path = "/indexer/test", operation_id = "testIndexer", tag = "Indexers", request_body = IndexerInput,
    params(SavedParams),
    responses((status = 200, description = "How the test went", body = TestResult), answers::Invalid, answers::OtherSite, answers::BodyTooLarge,
        answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn test(
    State(core): State<Core>,
    Query(p): Query<SavedParams>,
    Body(input): Body<IndexerInput>,
) -> ApiResult<TestResult> {
    Ok(Json(service(&core)?.test(input, p.id).await?))
}

/// The outcome of testing one saved indexer.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TestOutcome {
    pub id: i64,
    #[serde(flatten)]
    pub result: TestResult,
}

/// Tests every enabled indexer.
#[utoipa::path(post, path = "/indexer/testall", operation_id = "testAllIndexers", tag = "Indexers",
    responses((status = 200, description = "How each test went", body = [TestOutcome]), answers::OtherSite, answers::Internal))]
pub async fn test_all(State(core): State<Core>) -> ApiResult<Vec<TestOutcome>> {
    let results = service(&core)?.test_all().await?;
    Ok(Json(results.into_iter().map(|(id, result)| TestOutcome { id, result }).collect()))
}

/// Tests one saved indexer.
#[utoipa::path(post, path = "/indexer/{id}/test", operation_id = "testSavedIndexer", tag = "Indexers",
    params(("id", description = "Id of the indexer")),
    responses((status = 200, description = "How the test went", body = TestResult), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn test_saved(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TestResult> {
    Ok(Json(service(&core)?.test_saved(id).await?))
}

/// The indexers that are failing or left alone after failing.
#[utoipa::path(get, path = "/indexerstatus", operation_id = "indexerStatuses", tag = "Indexers",
    responses((status = 200, description = "Statuses of failing indexers", body = [IndexerStatus]), answers::Internal))]
pub async fn statuses(State(core): State<Core>) -> ApiResult<Vec<IndexerStatus>> {
    Ok(Json(service(&core)?.statuses().await?))
}

fn id_list(text: Option<&str>) -> Result<Vec<i64>, ApiError> {
    match text.map(str::trim).filter(|t| !t.is_empty()) {
        None => Ok(Vec::new()),
        Some(t) => t
            .split(',')
            .map(|p| p.trim().parse::<i64>().map_err(|_| ApiError::invalid(format!("{p:?} is not an id"))))
            .collect(),
    }
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct StatsParams {
    /// Start of the period (RFC 3339).
    pub start_date: Option<DateTime<Utc>>,
    /// End of the period (RFC 3339).
    pub end_date: Option<DateTime<Utc>>,
    /// Indexer ids, separated by commas.
    pub indexers: Option<String>,
}

/// What the indexers did in a period: queries, grabs, failures and answer times.
#[utoipa::path(get, path = "/indexerstats", operation_id = "indexerStats", tag = "Indexers", params(StatsParams),
    responses((status = 200, description = "The statistics", body = Stats), answers::Invalid, answers::Internal))]
pub async fn stats(State(core): State<Core>, Query(p): Query<StatsParams>) -> ApiResult<Stats> {
    let ids = id_list(p.indexers.as_deref())?;
    Ok(Json(service(&core)?.stats(p.start_date, p.end_date, &ids).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct HistoryParams {
    pub page: Option<u64>,
    pub page_size: Option<u64>,
    /// Indexer ids, separated by commas.
    pub indexer_ids: Option<String>,
    /// `query`, `rss`, `grab`, `auth` or `info`.
    pub event_type: Option<String>,
    pub successful: Option<bool>,
}

fn event_type(t: Option<&str>) -> Result<Option<&str>, ApiError> {
    match t {
        None | Some("") => Ok(None),
        Some(t @ ("query" | "rss" | "grab" | "auth" | "info")) => Ok(Some(t)),
        Some(other) => Err(ApiError::invalid(format!(
            "{other:?} is not an event type; use query, rss, grab, auth or info"
        ))),
    }
}

/// The history of searches and grabs, newest first.
#[utoipa::path(get, path = "/history", operation_id = "indexerHistory", tag = "Indexers", params(HistoryParams),
    responses((status = 200, description = "A page of the history", body = HistoryPage), answers::Invalid, answers::Internal))]
pub async fn history(State(core): State<Core>, Query(p): Query<HistoryParams>) -> ApiResult<HistoryPage> {
    let paging = Paging::new(p.page.unwrap_or(1), p.page_size.unwrap_or(50))?;
    let ids = id_list(p.indexer_ids.as_deref())?;
    Ok(Json(service(&core)?.history(paging, &ids, event_type(p.event_type.as_deref())?, p.successful).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SinceParams {
    /// RFC 3339.
    pub date: DateTime<Utc>,
    pub event_type: Option<String>,
}

/// The history since a time, newest first (at most 10000 entries).
#[utoipa::path(get, path = "/history/since", operation_id = "indexerHistorySince", tag = "Indexers", params(SinceParams),
    responses((status = 200, description = "The entries", body = [HistoryRecord]), answers::Invalid, answers::Internal))]
pub async fn history_since(
    State(core): State<Core>,
    Query(p): Query<SinceParams>,
) -> ApiResult<Vec<HistoryRecord>> {
    Ok(Json(service(&core)?.history_since(p.date, event_type(p.event_type.as_deref())?).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct IndexerHistoryParams {
    pub indexer_id: i64,
    pub event_type: Option<String>,
    pub limit: Option<u64>,
}

/// The newest history of one indexer.
#[utoipa::path(get, path = "/history/indexer", operation_id = "historyOfIndexer", tag = "Indexers", params(IndexerHistoryParams),
    responses((status = 200, description = "The entries", body = [HistoryRecord]), answers::Invalid, answers::Internal))]
pub async fn history_of(
    State(core): State<Core>,
    Query(p): Query<IndexerHistoryParams>,
) -> ApiResult<Vec<HistoryRecord>> {
    let paging = Paging::new(1, p.limit.unwrap_or(100))?;
    let page =
        service(&core)?.history(paging, &[p.indexer_id], event_type(p.event_type.as_deref())?, None).await?;
    Ok(Json(page.records))
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SearchParams {
    pub query: Option<String>,
    /// `search`, `tvsearch`, `movie`, `music` or `book`.
    #[serde(rename = "type")]
    pub kind: Option<String>,
    /// Indexer ids, separated by commas; none searches every enabled indexer.
    pub indexer_ids: Option<String>,
    /// Category ids, separated by commas.
    pub categories: Option<String>,
    pub limit: Option<u32>,
    pub offset: Option<u32>,
    /// `usenet` or `torrent` to ask only indexers of that kind; both when left out.
    pub protocol: Option<String>,
}

/// Searches indexers, as on the search page.
#[utoipa::path(get, path = "/search", operation_id = "search", tag = "Search", params(SearchParams),
    responses((status = 200, description = "Releases and how each indexer did", body = SearchResults), answers::Invalid, answers::Internal))]
pub async fn search(State(core): State<Core>, Query(p): Query<SearchParams>) -> ApiResult<SearchResults> {
    let kind = match p.kind.as_deref() {
        None | Some("") => SearchType::Search,
        Some(t) => {
            SearchType::parse(t).ok_or_else(|| ApiError::invalid(format!("{t:?} is not a search type")))?
        }
    };
    let term = mediarr_core::text::optional("the search terms", p.query.as_deref(), 500)?;
    let categories = match p.categories.as_deref().map(str::trim).filter(|c| !c.is_empty()) {
        None => Vec::new(),
        Some(list) => list
            .split(',')
            .map(|c| {
                c.trim().parse::<u32>().map_err(|_| ApiError::invalid(format!("{c:?} is not a category")))
            })
            .collect::<Result<_, _>>()?,
    };
    let protocol = match p.protocol.as_deref().map(str::trim) {
        None | Some("") | Some("both") => None,
        Some("usenet") => Some(mediarr_indexers::model::Protocol::Usenet),
        Some("torrent") => Some(mediarr_indexers::model::Protocol::Torrent),
        Some(other) => return Err(ApiError::invalid(format!("{other:?} is not usenet, torrent or both"))),
    };
    let query = SearchQuery {
        kind,
        term,
        categories,
        limit: p.limit,
        offset: p.offset,
        interactive: true,
        protocol,
        ..SearchQuery::default()
    };
    let request = SearchRequest {
        query,
        indexer_ids: id_list(p.indexer_ids.as_deref())?,
        mode: SearchMode::Interactive,
    };
    answered(service(&core)?, request, "Search page").await
}

/// A search's results as they are answered: without the indexers' keys in their addresses.
async fn answered(indexers: Arc<Indexers>, request: SearchRequest, source: &str) -> ApiResult<SearchResults> {
    let mut results = indexers.search(request, source).await?;
    for found in &mut results.releases {
        indexers.conceal(found.indexer_id, &mut found.release);
    }
    Ok(Json(results))
}

/// Searches indexers with every parameter a search can have.
#[utoipa::path(post, path = "/search", operation_id = "searchWith", tag = "Search", request_body = SearchRequest,
    responses((status = 200, description = "Releases and how each indexer did", body = SearchResults), answers::Invalid, answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn search_with(
    State(core): State<Core>,
    Body(mut request): Body<SearchRequest>,
) -> ApiResult<SearchResults> {
    request.query.term =
        mediarr_core::text::optional("the search terms", request.query.term.as_deref(), 500)?;
    answered(service(&core)?, request, "API").await
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct DownloadParams {
    /// The link, as the search results give it.
    pub link: String,
    pub sig: String,
    /// The name to save the file as.
    pub file: Option<String>,
    /// The API key, in the links of a feed. It is checked before the link is looked at.
    pub apikey: Option<String>,
}

/// Fetches a release's file through its indexer. A magnet link is answered with a redirect, and
/// so is every link of an indexer that is set to redirect.
#[utoipa::path(get, path = "/indexer/{id}/download", operation_id = "downloadRelease", tag = "Search",
    params(("id", description = "Id of the indexer"), DownloadParams),
    responses((status = 200, description = "The torrent or NZB file", content_type = "application/octet-stream", body = Vec<u8>),
        (status = 302, description = "A redirect to the magnet link, or to the indexer when it is set to redirect"),
        answers::Invalid, answers::NotFound, answers::Conflict, answers::Internal))]
pub async fn download(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(p): Query<DownloadParams>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let indexers = service(&core)?;
    let link = indexers.open_link(id, &p.link, &p.sig)?;
    let source = headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("API").to_string();
    if let Some(address) = indexers.redirect(id, &link, &source, p.file.as_deref()).await? {
        return Ok((StatusCode::FOUND, [(header::LOCATION, address)]).into_response());
    }
    match indexers.download_titled(id, &link, &source, p.file.as_deref()).await? {
        Download::Magnet(m) => Ok((StatusCode::FOUND, [(header::LOCATION, m)]).into_response()),
        Download::File { data, content_type, file_name } => {
            let name = p
                .file
                .as_deref()
                .map(|f| {
                    let ext = if content_type.contains("nzb") { "nzb" } else { "torrent" };
                    let clean = mediarr_indexers::cardigann::filters::valid_file_name(f).replace('"', "'");
                    if clean.ends_with(&format!(".{ext}")) { clean } else { format!("{clean}.{ext}") }
                })
                .unwrap_or(file_name);
            let disposition = format!(
                "attachment; filename=\"{}\"",
                name.replace(|c: char| !c.is_ascii() || c.is_control(), "_")
            );
            Ok((
                StatusCode::OK,
                [(header::CONTENT_TYPE, content_type), (header::CONTENT_DISPOSITION, disposition)],
                data,
            )
                .into_response())
        }
    }
}

fn xml(status: StatusCode, body: String) -> Response {
    (status, [(header::CONTENT_TYPE, "application/rss+xml; charset=utf-8")], body).into_response()
}

/// The API key a request was signed in with: the one the sign-in hands on, or else the one
/// [`crate::auth::authenticate_feed`] finds. The sign-in may have taken it out of the address.
fn api_key<'a>(
    headers: &'a HeaderMap,
    params: &'a HashMap<String, String>,
    extensions: &'a Extensions,
) -> Option<&'a str> {
    let signed_in = extensions.get::<Credentials>().and_then(|c| c.api_key.as_deref());
    let given = headers.get("x-api-key").and_then(|v| v.to_str().ok()).map(str::trim);
    signed_in.or(given.filter(|key| !key.is_empty())).or_else(|| {
        params
            .iter()
            .find(|(name, key)| name.eq_ignore_ascii_case("apikey") && !key.is_empty())
            .map(|(_, key)| key.as_str())
    })
}

/// The address Mediarr is served at, as the asking program knows it: HTTPS when Mediarr's own
/// HTTPS port or a proxy was asked, and under the host a trusted proxy names.
fn own_address(core: &Core, headers: &HeaderMap, uri: &Uri, extensions: &Extensions) -> String {
    let tls = extensions.get::<ConnectInfo<crate::tls::TlsPeer>>();
    let peer = tls
        .map(|ConnectInfo(peer)| peer.0.ip())
        .or_else(|| extensions.get::<ConnectInfo<SocketAddr>>().map(|ConnectInfo(address)| address.ip()));
    let trusted = core.service::<Users>().is_some_and(|users| users.trusted_proxy(peer));
    // With a chain of proxies the first entry is the one the asking program reached.
    let first = |name: &str| {
        let value = headers.get(name)?.to_str().ok()?.split(',').next()?.trim();
        (!value.is_empty() && !value.contains(['/', ' ', '@'])).then_some(value)
    };
    let host = first("x-forwarded-host")
        .filter(|_| trusted)
        .or_else(|| first("host"))
        .or_else(|| uri.authority().map(|a| a.as_str()))
        .unwrap_or("localhost");
    let secure = tls.is_some() || first("x-forwarded-proto").is_some_and(|p| p.eq_ignore_ascii_case("https"));
    format!("{}://{host}{}/", if secure { "https" } else { "http" }, core.config().url_base)
}

/// One indexer as a Newznab (Usenet) or Torznab (torrent) API: `t=caps` for its
/// capabilities, `t=search`, `tvsearch`, `movie`, `music` or `book` to search it.
#[utoipa::path(get, path = "/indexer/{id}/newznab", operation_id = "indexerNewznab", tag = "Search",
    params(("id", description = "Id of the indexer"), ("t" = String, Query, description = "The function: caps, search, tvsearch, movie, music or book"),
        ("q" = Option<String>, Query, description = "Search terms"), ("cat" = Option<String>, Query, description = "Category ids, separated by commas")),
    responses((status = 200, description = "Capabilities or results, in XML", content_type = "application/rss+xml", body = String),
        (status = 400, description = "The request is not understood, said as a Newznab error document", content_type = "application/xml", body = String),
        answers::NotFound, answers::Internal))]
pub async fn newznab(
    State(core): State<Core>,
    Path(id): Path<i64>,
    axum::extract::Query(params): axum::extract::Query<HashMap<String, String>>,
    headers: HeaderMap,
    uri: Uri,
    extensions: Extensions,
) -> Result<Response, ApiError> {
    let indexers = service(&core)?;
    let mut indexer = indexers.get(id).await?;
    let query = match feed::query_from(&params) {
        Ok(q) => q,
        Err(message) => return Ok(xml(StatusCode::BAD_REQUEST, feed::error(201, &message))),
    };
    if query.is_none() {
        // The asking program keeps the answer for days, so it is not told that the indexer can do
        // nothing only because nobody has asked it yet.
        indexer = match indexers.learn_caps(indexer).await? {
            Ok(known) => known,
            Err(why) => return Ok(xml(StatusCode::OK, feed::error(900, &why))),
        };
    }
    let caps = mediarr_indexers::model::Capabilities {
        limits_max: indexer.capabilities.limits_max,
        limits_default: indexer.capabilities.limits_default,
        search: indexer.capabilities.search_params.clone(),
        tv_search: indexer.capabilities.tv_search_params.clone(),
        movie_search: indexer.capabilities.movie_search_params.clone(),
        music_search: indexer.capabilities.music_search_params.clone(),
        book_search: indexer.capabilities.book_search_params.clone(),
        supports_raw_search: indexer.capabilities.supports_raw_search,
        categories: indexer.capabilities.categories.clone(),
    };
    let Some(query) = query else { return Ok(xml(StatusCode::OK, feed::caps(&caps))) };
    if !indexer.enable {
        return Ok(xml(StatusCode::OK, feed::error(900, "Indexer is disabled")));
    }
    let source =
        headers.get(header::USER_AGENT).and_then(|v| v.to_str().ok()).unwrap_or("Newznab API").to_string();
    let mode = if query.is_rss() { SearchMode::Rss } else { SearchMode::Automatic };
    let mut results = indexers.search(SearchRequest { query, indexer_ids: vec![id], mode }, &source).await?;
    // A search the indexer has no answer to finds nothing; the asking program did nothing wrong.
    let nothing_to_ask = |why: &&str| [UNSUPPORTED_SEARCH, NO_MORE_PAGES, NO_SUCH_CATEGORY].contains(why);
    if let Some(outcome) = results.indexers.iter().find(|o| o.indexer_id == id)
        && let Some(e) =
            outcome.error.as_deref().or(outcome.skipped.as_deref().filter(|why| !nothing_to_ask(why)))
    {
        return Ok(xml(StatusCode::OK, feed::error(900, e)));
    }
    // The guid of a release can be its address, key and all.
    let magnets_first =
        indexer.fields.iter().any(|f| f.name == "preferMagnetUrl" && f.value.as_bool() == Some(true));
    for found in &mut results.releases {
        indexers.conceal(found.indexer_id, &mut found.release);
        let magnet = found.release.magnet_url.as_deref().filter(|m| m.starts_with("magnet:"));
        if let Some(magnet) = magnet.filter(|_| magnets_first) {
            let title = found.release.title.as_deref().unwrap_or("release");
            found.proxied_download_url = Some(indexers.proxied_link(found.indexer_id, magnet, title));
        }
    }
    Ok(xml(
        StatusCode::OK,
        feed::results(
            &indexer.name,
            indexer.protocol,
            &results.releases,
            &own_address(&core, &headers, &uri, &extensions),
            api_key(&headers, &params, &extensions),
        ),
    ))
}

// ----- app profiles -------------------------------------------------------------------------

/// Every app profile: which kinds of search indexers with it take part in.
#[utoipa::path(get, path = "/appprofile", operation_id = "listAppProfiles", tag = "Indexers",
    responses((status = 200, description = "The app profiles", body = [AppProfile]), answers::Internal))]
pub async fn list_profiles(State(core): State<Core>) -> ApiResult<Vec<AppProfile>> {
    Ok(Json(service(&core)?.profiles().await?))
}

/// A new app profile's defaults.
#[utoipa::path(get, path = "/appprofile/schema", operation_id = "appProfileSchema", tag = "Indexers",
    responses((status = 200, description = "The defaults", body = AppProfileInput)))]
pub async fn profile_schema() -> Json<AppProfileInput> {
    Json(AppProfileInput {
        name: String::new(),
        enable_rss: true,
        enable_automatic_search: true,
        enable_interactive_search: true,
        minimum_seeders: 1,
    })
}

#[utoipa::path(get, path = "/appprofile/{id}", operation_id = "getAppProfile", tag = "Indexers", params(("id", description = "Id of the app profile")),
    responses((status = 200, description = "The app profile", body = AppProfile), answers::NotFound, answers::Internal))]
pub async fn get_profile(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<AppProfile> {
    Ok(Json(service(&core)?.profile(id).await?))
}

#[utoipa::path(post, path = "/appprofile", operation_id = "createAppProfile", tag = "Indexers", request_body = AppProfileInput,
    responses((status = 201, description = "The new app profile", body = AppProfile), answers::Invalid, answers::OtherSite, answers::Conflict,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_profile(
    State(core): State<Core>,
    Body(input): Body<AppProfileInput>,
) -> Result<(StatusCode, Json<AppProfile>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_profile(input).await?)))
}

#[utoipa::path(put, path = "/appprofile/{id}", operation_id = "updateAppProfile", tag = "Indexers", request_body = AppProfileInput,
    params(("id", description = "Id of the app profile")),
    responses((status = 200, description = "The changed app profile", body = AppProfile), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<AppProfileInput>,
) -> ApiResult<AppProfile> {
    Ok(Json(service(&core)?.update_profile(id, input).await?))
}

/// Deletes an app profile no indexer uses; the last one stays.
#[utoipa::path(delete, path = "/appprofile/{id}", operation_id = "deleteAppProfile", tag = "Indexers", params(("id", description = "Id of the app profile")),
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound, answers::Conflict, answers::Internal))]
pub async fn delete_profile(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_profile(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- proxies ------------------------------------------------------------------------------

#[utoipa::path(get, path = "/indexerproxy", operation_id = "listIndexerProxies", tag = "Indexers",
    responses((status = 200, description = "The indexer proxies", body = [ProxyResource]), answers::Internal))]
pub async fn list_proxies(State(core): State<Core>) -> ApiResult<Vec<ProxyResource>> {
    Ok(Json(service(&core)?.proxies().await?))
}

/// The proxies that can be added, with their settings.
#[utoipa::path(get, path = "/indexerproxy/schema", operation_id = "indexerProxySchema", tag = "Indexers",
    responses((status = 200, description = "What can be added", body = [ProxyResource])))]
pub async fn proxy_schema() -> Json<Vec<ProxyResource>> {
    Json(Indexers::proxy_schema())
}

#[utoipa::path(get, path = "/indexerproxy/{id}", operation_id = "getIndexerProxy", tag = "Indexers", params(("id", description = "Id of the proxy")),
    responses((status = 200, description = "The proxy", body = ProxyResource), answers::NotFound, answers::Internal))]
pub async fn get_proxy(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<ProxyResource> {
    Ok(Json(service(&core)?.proxy(id).await?))
}

/// Adds a proxy. Indexers with a tag in common with it send their requests through it.
#[utoipa::path(post, path = "/indexerproxy", operation_id = "createIndexerProxy", tag = "Indexers", request_body = ProxyInput,
    responses((status = 201, description = "The new proxy", body = ProxyResource), answers::Invalid, answers::OtherSite, answers::Conflict,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_proxy(
    State(core): State<Core>,
    Body(input): Body<ProxyInput>,
) -> Result<(StatusCode, Json<ProxyResource>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_proxy(input).await?)))
}

#[utoipa::path(put, path = "/indexerproxy/{id}", operation_id = "updateIndexerProxy", tag = "Indexers", request_body = ProxyInput,
    params(("id", description = "Id of the proxy")),
    responses((status = 200, description = "The changed proxy", body = ProxyResource), answers::Invalid, answers::OtherSite, answers::NotFound,
        answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn update_proxy(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ProxyInput>,
) -> ApiResult<ProxyResource> {
    Ok(Json(service(&core)?.update_proxy(id, input).await?))
}

#[utoipa::path(delete, path = "/indexerproxy/{id}", operation_id = "deleteIndexerProxy", tag = "Indexers", params(("id", description = "Id of the proxy")),
    responses((status = 204, description = "Deleted"), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn delete_proxy(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_proxy(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tests every saved proxy.
#[utoipa::path(post, path = "/indexerproxy/testall", operation_id = "testAllIndexerProxies", tag = "Indexers",
    responses((status = 200, description = "How each test went", body = [TestOutcome]), answers::OtherSite, answers::Internal))]
pub async fn test_all_proxies(State(core): State<Core>) -> ApiResult<Vec<TestOutcome>> {
    let results = service(&core)?.test_all_proxies().await?;
    Ok(Json(results.into_iter().map(|(id, result)| TestOutcome { id, result }).collect()))
}

/// Tests one saved proxy with its stored settings.
#[utoipa::path(post, path = "/indexerproxy/{id}/test", operation_id = "testSavedIndexerProxy", tag = "Indexers",
    params(("id", description = "Id of the proxy")),
    responses((status = 200, description = "How the test went", body = TestResult), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn test_saved_proxy(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TestResult> {
    Ok(Json(service(&core)?.test_saved_proxy(id).await?))
}

/// An action of an indexer's settings form: `checkCaptcha` (the captcha of a site's login, as
/// an image to read) or `getUrls` (the addresses the site can be reached at).
#[utoipa::path(post, path = "/indexer/action/{name}", operation_id = "indexerAction", tag = "Indexers", request_body = IndexerInput,
    params(("name", description = "The action"), SavedParams),
    responses((status = 200, description = "What the action found", body = serde_json::Value), answers::OtherSite, answers::BodyTooLarge,
        answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid, answers::Internal))]
pub async fn action(
    State(core): State<Core>,
    Path(name): Path<String>,
    Query(p): Query<SavedParams>,
    Body(input): Body<IndexerInput>,
) -> ApiResult<serde_json::Value> {
    Ok(Json(service(&core)?.action(&name, input, p.id).await?))
}

/// An action of a proxy's settings form. No proxy kind has one, so the answer is empty, as
/// upstream's is.
#[utoipa::path(post, path = "/indexerproxy/action/{name}", operation_id = "indexerProxyAction", tag = "Indexers", request_body = ProxyInput,
    params(("name", description = "The action")),
    responses((status = 200, description = "Nothing", body = serde_json::Value), answers::Invalid, answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn proxy_action(
    State(core): State<Core>,
    Path(_name): Path<String>,
    Body(_input): Body<ProxyInput>,
) -> ApiResult<serde_json::Value> {
    service(&core)?;
    Ok(Json(serde_json::Value::Null))
}

/// Asks the proxy whether it is there.
#[utoipa::path(post, path = "/indexerproxy/test", operation_id = "testIndexerProxy", tag = "Indexers", request_body = ProxyInput,
    params(SavedParams),
    responses((status = 200, description = "How the test went", body = TestResult), answers::Invalid, answers::OtherSite, answers::BodyTooLarge,
        answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn test_proxy(
    State(core): State<Core>,
    Query(p): Query<SavedParams>,
    Body(input): Body<ProxyInput>,
) -> ApiResult<TestResult> {
    Ok(Json(service(&core)?.test_proxy(input, p.id).await?))
}
