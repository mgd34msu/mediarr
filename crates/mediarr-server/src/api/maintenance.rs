//! Maintenance rules: stalled downloads and library cleanup, their dry-run reports and the
//! history of their runs.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::paging::{Page, Paging};
use mediarr_maintenance::Maintenance;
use mediarr_maintenance::model::{Rule, RuleInput, RunDetail, RunItem, RunRequest, RunSummary, Status};
use utoipa::OpenApi as _;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// What this file adds to the description: its tag.
#[derive(Debug, utoipa::OpenApi)]
#[openapi(tags((name = "Maintenance rules", description = "Rules that deal with stalled downloads and clean up the library, with dry runs and history")))]
struct Description;

/// The routes of this file.
pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::with_openapi(Description::openapi())
        .routes(routes!(status))
        .routes(routes!(list, create))
        .routes(routes!(get, update, delete))
        .routes(routes!(run))
        .routes(routes!(runs, clear_runs))
        .routes(routes!(run_detail))
        .routes(routes!(run_items))
}

fn service(core: &Core) -> Result<Arc<Maintenance>, ApiError> {
    core.service::<Maintenance>()
        .ok_or_else(|| mediarr_core::Error::Internal("the maintenance rules are not running".into()).into())
}

/// Which runs to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct RunQuery {
    /// Page to return, counted from 1.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    /// Runs per page, at most 1000.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    /// Only the runs of this rule.
    #[param(value_type = i64, required = false)]
    pub rule_id: Option<i64>,
    /// Only dry runs (true) or only real runs (false).
    #[param(value_type = bool, required = false)]
    pub dry_run: Option<bool>,
}

impl Default for RunQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 20, rule_id: None, dry_run: None }
    }
}

/// Whose runs to delete.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ClearQuery {
    /// Only the runs of this rule; every run when left out.
    #[param(value_type = i64, required = false)]
    pub rule_id: Option<i64>,
}

/// A page of runs, under one name for the description.
type MaintenanceRunPage = Page<RunSummary>;

/// Which of the entries of a run to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct RunItemsQuery {
    /// Page to return, counted from 1.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    /// Entries per page, at most 1000.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
}

impl Default for RunItemsQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 50 }
    }
}

/// A page of what a run found, under one name for the description.
type MaintenanceRunItemPage = Page<RunItem>;

/// Whether rules can act now: safe mode, the recycle bin, watch status from media servers.
#[utoipa::path(get, path = "/maintenance/status", operation_id = "getMaintenanceStatus", tag = "Maintenance rules",
    responses((status = 200, description = "What rules can do now", body = Status), answers::Internal))]
pub async fn status(State(core): State<Core>) -> ApiResult<Status> {
    Ok(Json(service(&core)?.status().await?))
}

/// Every rule.
#[utoipa::path(get, path = "/maintenance/rule", operation_id = "listMaintenanceRules", tag = "Maintenance rules",
    responses((status = 200, description = "The rules", body = Vec<Rule>), answers::Internal))]
pub async fn list(State(core): State<Core>) -> ApiResult<Vec<Rule>> {
    Ok(Json(service(&core)?.rules().await?))
}

/// Adds a rule. A new rule only does dry runs unless `dryRun` is false.
#[utoipa::path(post, path = "/maintenance/rule", operation_id = "createMaintenanceRule", tag = "Maintenance rules",
    request_body = RuleInput,
    responses((status = 201, description = "The rule", body = Rule), answers::Invalid, answers::OtherSite,
        answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create(
    State(core): State<Core>,
    Body(input): Body<RuleInput>,
) -> Result<(StatusCode, Json<Rule>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create(input).await?)))
}

/// One rule.
#[utoipa::path(get, path = "/maintenance/rule/{id}", operation_id = "getMaintenanceRule", tag = "Maintenance rules",
    params(("id", description = "Id of the rule")),
    responses((status = 200, description = "The rule", body = Rule), answers::NotFound, answers::Internal))]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Rule> {
    Ok(Json(service(&core)?.rule(id).await?))
}

/// Changes a rule. Its kind stays.
#[utoipa::path(put, path = "/maintenance/rule/{id}", operation_id = "updateMaintenanceRule", tag = "Maintenance rules",
    request_body = RuleInput, params(("id", description = "Id of the rule")),
    responses((status = 200, description = "The rule", body = Rule), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::Internal))]
pub async fn update(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<RuleInput>,
) -> ApiResult<Rule> {
    Ok(Json(service(&core)?.update(id, input).await?))
}

/// Deletes a rule. Its runs stay in the history.
#[utoipa::path(delete, path = "/maintenance/rule/{id}", operation_id = "deleteMaintenanceRule", tag = "Maintenance rules",
    params(("id", description = "Id of the rule")),
    responses((status = 204, description = "The rule is gone"), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn delete(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Runs a rule now and returns its report. A real run of a rule that deletes is refused in
/// safe mode.
#[utoipa::path(post, path = "/maintenance/rule/{id}/run", operation_id = "runMaintenanceRule", tag = "Maintenance rules",
    request_body = RunRequest, params(("id", description = "Id of the rule")),
    responses((status = 200, description = "The run", body = RunDetail), answers::Invalid, answers::OtherSite,
        answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape,
        answers::Internal))]
pub async fn run(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(request): Body<RunRequest>,
) -> ApiResult<RunDetail> {
    Ok(Json(service(&core)?.run_now(id, request).await?))
}

/// Runs newest first: dry-run reports and real runs.
#[utoipa::path(get, path = "/maintenance/run", operation_id = "listMaintenanceRuns", tag = "Maintenance rules",
    params(RunQuery),
    responses((status = 200, description = "One page of runs", body = MaintenanceRunPage), answers::Invalid,
        answers::Internal))]
pub async fn runs(State(core): State<Core>, Query(query): Query<RunQuery>) -> ApiResult<MaintenanceRunPage> {
    let paging = Paging::new(query.page, query.page_size)?;
    Ok(Json(service(&core)?.runs(paging, query.rule_id, query.dry_run).await?))
}

/// Deletes stored runs: of one rule, or all of them.
#[utoipa::path(delete, path = "/maintenance/run", operation_id = "clearMaintenanceRuns", tag = "Maintenance rules",
    params(ClearQuery),
    responses((status = 204, description = "The runs are gone"), answers::OtherSite, answers::Internal))]
pub async fn clear_runs(
    State(core): State<Core>,
    Query(query): Query<ClearQuery>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.clear_runs(query.rule_id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// One run with everything it found and did, which can be tens of thousands of entries. The
/// address with `/items` gives them by page.
#[utoipa::path(get, path = "/maintenance/run/{id}", operation_id = "getMaintenanceRun", tag = "Maintenance rules",
    params(("id", description = "Id of the run")),
    responses((status = 200, description = "The run", body = RunDetail), answers::NotFound, answers::Internal))]
pub async fn run_detail(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<RunDetail> {
    Ok(Json(service(&core)?.run_detail(id).await?))
}

/// What a run found and did, by page, in the order it was found.
#[utoipa::path(get, path = "/maintenance/run/{id}/items", operation_id = "listMaintenanceRunItems", tag = "Maintenance rules",
    params(("id", description = "Id of the run"), RunItemsQuery),
    responses((status = 200, description = "One page of entries", body = MaintenanceRunItemPage), answers::Invalid,
        answers::NotFound, answers::Internal))]
pub async fn run_items(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(query): Query<RunItemsQuery>,
) -> ApiResult<MaintenanceRunItemPage> {
    let paging = Paging::new(query.page, query.page_size)?;
    Ok(Json(service(&core)?.run_items(id, paging).await?))
}
