//! Import lists, the titles they returned, and the exclusions that keep titles out.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::{Command, Priority, Status, Trigger};
use mediarr_core::paging::{Page, Paging};
use mediarr_importlists::exclusions::{ExclusionInput, ExclusionQuery, ExclusionView};
use mediarr_importlists::service::{ActionResult, ListedTitle, Schema, TestOutcome};
use mediarr_importlists::store::{ListInput, ListView};
use mediarr_importlists::{Error, ImportLists};
use utoipa::OpenApi as _;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::library::Bulk;
use super::{ApiError, ApiResult, Body, Path, Query, answers};

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(_) => Self::not_found(error.to_string()),
            Error::Invalid(_) | Error::NotSignedIn(_) => Self::invalid(error.to_string()),
            Error::Conflict(_) => {
                Self { status: StatusCode::CONFLICT, code: "conflict", message: error.to_string() }
            }
            // The error says itself that safe mode is on and what was left undone.
            Error::SafeMode(_) => {
                Self { status: StatusCode::FORBIDDEN, code: "safe_mode", message: error.to_string() }
            }
            Error::Fetch(_) | Error::RateLimited { .. } => Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "unavailable",
                message: error.to_string(),
            },
            Error::Core(error) => error.into(),
            Error::Db(error) => mediarr_core::Error::Query(error).into(),
            Error::Internal(message) => mediarr_core::Error::Internal(message).into(),
        }
    }
}

/// What this file adds to the description: its tags and the settings section it owns.
#[derive(Debug, utoipa::OpenApi)]
#[openapi(
    tags(
        (name = "Import lists", description = "Services and programs that tell what to add to the library, and what they returned"),
        (name = "Import list exclusions", description = "Titles that import lists do not add"),
    ),
    components(schemas(mediarr_importlists::settings::ImportListSettings))
)]
struct Description;

/// The routes of this file.
pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::with_openapi(Description::openapi())
        .routes(routes!(schema))
        .routes(routes!(list, create))
        .routes(routes!(bulk_update, bulk_delete))
        .routes(routes!(test))
        .routes(routes!(test_all))
        .routes(routes!(action))
        .routes(routes!(callback))
        .routes(routes!(sync))
        .routes(routes!(titles))
        .routes(routes!(get, update, delete))
        .routes(routes!(test_saved))
        .routes(routes!(list_exclusions, create_exclusion))
        .routes(routes!(create_exclusions, delete_exclusions))
        .routes(routes!(get_exclusion, update_exclusion, delete_exclusion))
}

fn service(core: &Core) -> Result<Arc<ImportLists>, ApiError> {
    core.service::<ImportLists>()
        .ok_or_else(|| mediarr_core::Error::Internal("the import list service is not running".into()).into())
}

// ----- lists ---------------------------------------------------------------------------------

/// The kinds of import list, with the settings their forms are built from, and the media
/// types that take lists.
#[utoipa::path(get, path = "/importlist/schema", operation_id = "getImportListSchema", tag = "Import lists",
    responses((status = 200, description = "The kinds and media types", body = Schema), answers::Internal))]
pub async fn schema(State(core): State<Core>) -> ApiResult<Schema> {
    Ok(Json(service(&core)?.schema()))
}

/// Every import list, secrets masked.
#[utoipa::path(get, path = "/importlist", operation_id = "listImportLists", tag = "Import lists",
    responses((status = 200, description = "The lists", body = Vec<ListView>), answers::Internal))]
pub async fn list(State(core): State<Core>) -> ApiResult<Vec<ListView>> {
    Ok(Json(service(&core)?.lists().await?))
}

/// Has a list read now that is in use and has not been read with the settings it has: its next
/// turn can be hours away.
async fn read_soon(core: &Core, list: &ListView) {
    if !list.enabled || list.health.last_sync.is_some() {
        return;
    }
    // The queue answers a command it already has with that one, also when it is reading the list
    // as it was before. A second one, told apart by its body, then waits for the first and reads
    // the list as it is now.
    let id = list.id;
    for body in [serde_json::json!({ "listId": id }), serde_json::json!({ "listId": id, "again": true })] {
        let pushed =
            core.commands().push(mediarr_importlists::sync::COMMAND, body, Priority::Normal, Trigger::System);
        match pushed.await {
            Ok(command) if command.status == Status::Started => {}
            Ok(_) => return,
            Err(error) => {
                // It is saved all the same, and read when its turn comes.
                tracing::warn!(list = %list.name, %error, "the import list is not read at once");
                return;
            }
        }
    }
}

/// Adds an import list. Its settings are checked before it is saved; when it is enabled, the
/// command `ImportListSync` then reads it at once. Test it to see first what it holds.
#[utoipa::path(post, path = "/importlist", operation_id = "createImportList", tag = "Import lists", request_body = ListInput,
    responses((status = 201, description = "The list", body = ListView), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::Internal))]
pub async fn create(
    State(core): State<Core>,
    Body(input): Body<ListInput>,
) -> Result<(StatusCode, Json<ListView>), ApiError> {
    let list = service(&core)?.create(input).await?;
    read_soon(&core, &list).await;
    Ok((StatusCode::CREATED, Json(list)))
}

/// One import list, secrets masked.
#[utoipa::path(get, path = "/importlist/{id}", operation_id = "getImportList", tag = "Import lists",
    params(("id", description = "Id of the list")),
    responses((status = 200, description = "The list", body = ListView), answers::NotFound, answers::Internal))]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<ListView> {
    Ok(Json(service(&core)?.list(id).await?))
}

/// Changes an import list. A secret sent as `********` keeps the stored one; the kind and the
/// media type cannot change. When its settings changed, the command `ImportListSync` reads it
/// again at once.
#[utoipa::path(put, path = "/importlist/{id}", operation_id = "updateImportList", tag = "Import lists", request_body = ListInput,
    params(("id", description = "Id of the list")),
    responses((status = 200, description = "The list", body = ListView), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::Internal))]
pub async fn update(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ListInput>,
) -> ApiResult<ListView> {
    let list = service(&core)?.update(id, input).await?;
    read_soon(&core, &list).await;
    Ok(Json(list))
}

/// Removes an import list and what it returned. Titles it added stay in the library.
#[utoipa::path(delete, path = "/importlist/{id}", operation_id = "deleteImportList", tag = "Import lists",
    params(("id", description = "Id of the list")),
    responses((status = 204, description = "The list is gone"), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn delete(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Changes several import lists at once; what is left out stays as it is.
#[utoipa::path(put, path = "/importlist/bulk", operation_id = "bulkUpdateImportLists", tag = "Import lists",
    request_body = mediarr_importlists::service::BulkChange,
    responses((status = 200, description = "The lists", body = Vec<ListView>), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn bulk_update(
    State(core): State<Core>,
    Body(mut change): Body<mediarr_importlists::service::BulkChange>,
) -> ApiResult<Vec<ListView>> {
    let service = service(&core)?;
    let ids = std::mem::take(&mut change.ids);
    // Every list has to be there before the first is changed.
    let mut names = Vec::new();
    for &id in &ids {
        names.push((id, service.list(id).await?.name));
    }
    let total = names.len();
    let mut changes = Bulk::new(&core);
    let mut changed = Vec::new();
    for (id, name) in names {
        if changes.give_up() {
            break;
        }
        let one = mediarr_importlists::service::BulkChange { ids: vec![id], ..change.clone() };
        changed.extend(changes.keep(name, service.bulk_update(one).await).into_iter().flatten());
    }
    for list in &changed {
        read_soon(&core, list).await;
    }
    changes.finish("Changed", total)?;
    Ok(Json(changed))
}

/// Ids of import lists.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportListIds)]
pub struct Ids {
    pub ids: Vec<i64>,
}

/// Removes several import lists.
#[utoipa::path(delete, path = "/importlist/bulk", operation_id = "bulkDeleteImportLists", tag = "Import lists",
    request_body = Ids,
    responses((status = 204, description = "Removed"), answers::OtherSite, answers::NotFound, answers::BodyNotJson,
        answers::BodyOfWrongShape, answers::Invalid, answers::BodyTooLarge, answers::Internal))]
pub async fn bulk_delete(State(core): State<Core>, Body(ids): Body<Ids>) -> Result<StatusCode, ApiError> {
    let service = service(&core)?;
    let total = ids.ids.len();
    let mut removals = Bulk::new(&core);
    for id in ids.ids {
        if removals.give_up() {
            break;
        }
        let outcome = match service.delete(id).await {
            // A list that is not there is already removed.
            Err(Error::NotFound(_)) => Ok(()),
            outcome => outcome,
        };
        removals.keep(format!("list {id}"), outcome);
    }
    removals.finish("Removed", total)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Tests settings for a new list by reading the list, without storing anything.
#[utoipa::path(post, path = "/importlist/test", operation_id = "testImportList", tag = "Import lists", request_body = ListInput,
    responses((status = 200, description = "What the test found", body = TestOutcome), answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid, answers::Internal))]
pub async fn test(State(core): State<Core>, Body(input): Body<ListInput>) -> ApiResult<TestOutcome> {
    Ok(Json(service(&core)?.test(input, None).await?))
}

/// Tests changed settings of a stored list; secrets sent as `********` are the stored ones.
#[utoipa::path(post, path = "/importlist/{id}/test", operation_id = "testStoredImportList", tag = "Import lists",
    request_body = ListInput, params(("id", description = "Id of the list")),
    responses((status = 200, description = "What the test found", body = TestOutcome), answers::OtherSite,
        answers::NotFound, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid,
        answers::Internal))]
pub async fn test_saved(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ListInput>,
) -> ApiResult<TestOutcome> {
    Ok(Json(service(&core)?.test(input, Some(id)).await?))
}

/// Tests every enabled list.
#[utoipa::path(post, path = "/importlist/testall", operation_id = "testAllImportLists", tag = "Import lists",
    responses((status = 200, description = "How each test went", body = Vec<TestOutcome>), answers::OtherSite,
        answers::Internal))]
pub async fn test_all(State(core): State<Core>) -> ApiResult<Vec<TestOutcome>> {
    Ok(Json(service(&core)?.test_all().await?))
}

/// An action of a list's form, with the settings as they stand in it.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportListActionRequest)]
pub struct ActionRequest {
    /// The kind of list.
    pub implementation: String,
    pub media_type: String,
    /// The saved list the form edits, when it edits one.
    #[serde(default)]
    #[schema(required = false)]
    pub id: Option<i64>,
    #[serde(default)]
    #[schema(required = false)]
    pub settings: serde_json::Value,
    /// What else the action takes (for example the code of a sign-in).
    #[serde(default)]
    #[schema(required = false)]
    pub query: serde_json::Value,
}

/// An action of a list's settings form: `startAuth` and `finishAuth` of the kinds that sign
/// in, `getProfiles`, `getTags` and `getRootFolders` of the Radarr kind.
#[utoipa::path(post, path = "/importlist/action/{name}", operation_id = "importListAction", tag = "Import lists",
    request_body = ActionRequest, params(("name", description = "The action")),
    responses((status = 200, description = "What the action found", body = ActionResult), answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid, answers::NotFound,
        answers::Internal))]
pub async fn action(
    State(core): State<Core>,
    Path(name): Path<String>,
    Body(request): Body<ActionRequest>,
) -> ApiResult<ActionResult> {
    Ok(Json(
        service(&core)?
            .action(
                &name,
                &request.implementation,
                &request.media_type,
                &request.settings,
                request.id,
                &request.query,
            )
            .await?,
    ))
}

/// What a service sends back to Mediarr's address at the end of a sign-in.
#[derive(Debug, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default)]
#[into_params(parameter_in = Query)]
pub struct CallbackQuery {
    /// The code the sign-in gave.
    #[param(required = false)]
    pub code: Option<String>,
    /// The random state the sign-in was started with.
    pub state: String,
    /// Why the sign-in did not happen.
    #[param(required = false)]
    pub error: Option<String>,
}

/// The page a sign-in ends on.
#[derive(Debug, utoipa::ToSchema)]
#[schema(as = ImportListSignInPage)]
pub struct SignInPage(pub String);

/// Where a service sends the browser at the end of a sign-in that comes back to Mediarr (the
/// redirect URI of an OAuth authorization code flow, such as Spotify's). The list's form,
/// still open, finishes the sign-in with what arrived; this page only says so.
#[utoipa::path(get, path = "/importlist/callback", operation_id = "importListSignInCallback", tag = "Import lists",
    params(CallbackQuery),
    responses((status = 200, description = "A page saying how the sign-in went", body = SignInPage, content_type = "text/html"),
        answers::Internal))]
pub async fn callback(
    State(core): State<Core>,
    Query(query): Query<CallbackQuery>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse as _;
    let taken = service(&core)?.sign_in_returned(&query.state, query.code.clone(), query.error.clone());
    let message = match (taken, query.error.is_some()) {
        (false, _) => {
            "This sign-in is not one Mediarr is waiting for, or it ran out. Start it again from the import list."
        }
        (true, true) => "The sign-in was not approved. You can close this window.",
        (true, false) => "Signed in. You can close this window and return to Mediarr.",
    };
    let page = format!(
        "<!DOCTYPE html><html lang=\"en\"><head><meta charset=\"utf-8\"><title>Mediarr</title></head><body><p>{message}</p></body></html>"
    );
    Ok(([(axum::http::header::CONTENT_TYPE, "text/html; charset=utf-8")], page).into_response())
}

/// Which list to read.
#[derive(Debug, Default, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ImportListSyncRequest)]
pub struct SyncRequest {
    /// Only this list, and at once; all lists that are due when left out.
    #[serde(default)]
    #[schema(required = false)]
    pub list_id: Option<i64>,
}

/// Reads the lists now: all that are due, or the one named.
#[utoipa::path(post, path = "/importlist/sync", operation_id = "syncImportLists", tag = "Import lists",
    request_body = SyncRequest,
    responses((status = 201, description = "The command that does it", body = Command), answers::OtherSite,
        answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid, answers::Internal))]
pub async fn sync(
    State(core): State<Core>,
    Body(request): Body<SyncRequest>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    let body = match request.list_id {
        Some(id) => serde_json::json!({ "listId": id }),
        None => serde_json::json!({}),
    };
    let command = core
        .commands()
        .push(mediarr_importlists::sync::COMMAND, body, Priority::High, Trigger::Manual)
        .await?;
    Ok((StatusCode::CREATED, Json(command)))
}

/// Which titles to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct TitlesQuery {
    /// The media type.
    pub media_type: String,
}

/// The titles the enabled lists of a media type returned the last time they were read, each
/// once, with whether the library has it and whether it is excluded.
#[utoipa::path(get, path = "/importlist/movie", operation_id = "listImportListTitles", tag = "Import lists",
    params(TitlesQuery),
    responses((status = 200, description = "The titles", body = Vec<ListedTitle>), answers::Invalid, answers::Internal))]
pub async fn titles(
    State(core): State<Core>,
    Query(query): Query<TitlesQuery>,
) -> ApiResult<Vec<ListedTitle>> {
    core.media_types().require(&query.media_type)?;
    Ok(Json(service(&core)?.titles(&query.media_type).await?))
}

// ----- exclusions ----------------------------------------------------------------------------

/// Which exclusions to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ExclusionsQuery {
    /// Page to return, counted from 1.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    /// Exclusions per page, at most 1000.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    /// Only exclusions of this media type.
    #[param(value_type = String, required = false)]
    pub media_type: Option<String>,
    /// Only titles that contain this text.
    #[param(value_type = String, required = false)]
    pub search: Option<String>,
    /// `title`, `year` or `createdAt`; `title` when left out.
    #[param(value_type = String, required = false)]
    pub sort_by: Option<String>,
    /// Largest first.
    pub descending: bool,
}

impl Default for ExclusionsQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 50, media_type: None, search: None, sort_by: None, descending: false }
    }
}

/// A page of exclusions, under one name for the description.
type ExclusionPage = Page<ExclusionView>;

/// The exclusions, by title.
#[utoipa::path(get, path = "/exclusions", operation_id = "listImportListExclusions", tag = "Import list exclusions",
    params(ExclusionsQuery),
    responses((status = 200, description = "One page of exclusions", body = ExclusionPage), answers::Invalid,
        answers::Internal))]
pub async fn list_exclusions(
    State(core): State<Core>,
    Query(query): Query<ExclusionsQuery>,
) -> ApiResult<Page<ExclusionView>> {
    let paging = Paging::new(query.page, query.page_size)?;
    if let Some(media_type) = &query.media_type {
        core.media_types().require(media_type)?;
    }
    if let Some(search) = &query.search {
        mediarr_core::text::without_nul("what is searched for", search)?;
    }
    let filter = ExclusionQuery {
        media_type: query.media_type,
        search: query.search,
        sort_by: query.sort_by,
        descending: query.descending,
    };
    Ok(Json(service(&core)?.exclusions().page(paging, &filter).await?))
}

/// Excludes a title. A title that is excluded already is not added twice; the exclusion that
/// is there is returned.
#[utoipa::path(post, path = "/exclusions", operation_id = "createImportListExclusion", tag = "Import list exclusions",
    request_body = ExclusionInput,
    responses((status = 201, description = "The exclusion", body = ExclusionView), answers::Invalid, answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_exclusion(
    State(core): State<Core>,
    Body(input): Body<ExclusionInput>,
) -> Result<(StatusCode, Json<ExclusionView>), ApiError> {
    core.media_types().require(input.media_type.trim())?;
    Ok((StatusCode::CREATED, Json(service(&core)?.exclusions().add(input).await?)))
}

/// Excludes several titles.
#[utoipa::path(post, path = "/exclusions/bulk", operation_id = "bulkCreateImportListExclusions",
    tag = "Import list exclusions", request_body = Vec<ExclusionInput>,
    responses((status = 200, description = "The exclusions", body = Vec<ExclusionView>), answers::Invalid,
        answers::OtherSite, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_exclusions(
    State(core): State<Core>,
    Body(inputs): Body<Vec<ExclusionInput>>,
) -> ApiResult<Vec<ExclusionView>> {
    for input in &inputs {
        core.media_types().require(input.media_type.trim())?;
    }
    Ok(Json(service(&core)?.exclusions().add_many(inputs).await?))
}

/// How many exclusions were removed.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListExclusionsRemoved)]
pub struct Removed {
    pub removed: u64,
}

/// Removes several exclusions; ids that do not exist are passed over.
#[utoipa::path(delete, path = "/exclusions/bulk", operation_id = "bulkDeleteImportListExclusions",
    tag = "Import list exclusions", request_body = Ids,
    responses((status = 200, description = "How many went", body = Removed), answers::OtherSite, answers::BodyTooLarge,
        answers::BodyNotJson, answers::BodyOfWrongShape, answers::Invalid, answers::Internal))]
pub async fn delete_exclusions(State(core): State<Core>, Body(ids): Body<Ids>) -> ApiResult<Removed> {
    Ok(Json(Removed { removed: service(&core)?.exclusions().delete_many(&ids.ids).await? }))
}

/// One exclusion.
#[utoipa::path(get, path = "/exclusions/{id}", operation_id = "getImportListExclusion", tag = "Import list exclusions",
    params(("id", description = "Id of the exclusion")),
    responses((status = 200, description = "The exclusion", body = ExclusionView), answers::NotFound, answers::Internal))]
pub async fn get_exclusion(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<ExclusionView> {
    Ok(Json(service(&core)?.exclusions().get(id).await?))
}

/// Changes an exclusion.
#[utoipa::path(put, path = "/exclusions/{id}", operation_id = "updateImportListExclusion",
    tag = "Import list exclusions", request_body = ExclusionInput, params(("id", description = "Id of the exclusion")),
    responses((status = 200, description = "The exclusion", body = ExclusionView), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::Internal))]
pub async fn update_exclusion(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ExclusionInput>,
) -> ApiResult<ExclusionView> {
    core.media_types().require(input.media_type.trim())?;
    Ok(Json(service(&core)?.exclusions().update(id, input).await?))
}

/// Removes an exclusion; lists may add the title again.
#[utoipa::path(delete, path = "/exclusions/{id}", operation_id = "deleteImportListExclusion",
    tag = "Import list exclusions", params(("id", description = "Id of the exclusion")),
    responses((status = 204, description = "The exclusion is gone"), answers::OtherSite, answers::NotFound,
        answers::Internal))]
pub async fn delete_exclusion(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.exclusions().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}
