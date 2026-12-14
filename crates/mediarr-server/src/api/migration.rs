//! Migration from existing installs: plans of installs, read-only connection tests, dry runs
//! and imports queued as a command, and the reconciliation reports of past runs.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_migrate::Migrator;
use mediarr_migrate::model::{
    ConnectionTest, LiveSource, Plan, PlanInput, RunDetail, RunRequest, RunSummary, Started, Status,
};
use utoipa::OpenApi as _;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// What this file adds to the description: its tag.
#[derive(Debug, utoipa::OpenApi)]
#[openapi(
    tags((name = "Migration", description = "Importing the library, settings and history of existing Radarr, Sonarr, Lidarr, Prowlarr, Bazarr and Jellyseerr or Overseerr installs, read-only")),
    // What a running import announces on the realtime channel, as resource `migration`.
    components(schemas(mediarr_migrate::model::Progress))
)]
struct Description;

/// The routes of this file.
pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::with_openapi(Description::openapi())
        .routes(routes!(status))
        .routes(routes!(live_sources))
        .routes(routes!(create_plan))
        .routes(routes!(get_plan))
        .routes(routes!(test_plan))
        .routes(routes!(start))
        .routes(routes!(runs))
        .routes(routes!(run_detail))
        .routes(routes!(report_json))
        .routes(routes!(report_markdown))
}

fn service(core: &Core) -> Result<Arc<Migrator>, ApiError> {
    core.service::<Migrator>()
        .ok_or_else(|| mediarr_core::Error::Internal("the importer is not running".into()).into())
}

/// How many runs to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct MigrationRunQuery {
    /// At most this many runs, newest first; 1 to 500.
    pub limit: u64,
}

impl Default for MigrationRunQuery {
    fn default() -> Self {
        Self { limit: 50 }
    }
}

/// Whether imports can run now, and whether this instance is in safe mode.
#[utoipa::path(get, path = "/migration/status", operation_id = "getMigrationStatus", tag = "Migration",
    responses((status = 200, description = "What the importer can do now", body = Status), answers::Internal))]
pub async fn status(State(core): State<Core>) -> ApiResult<Status> {
    Ok(Json(service(&core)?.status()))
}

/// The installs the live environment file lists, by name only: their addresses and keys are
/// never given out.
#[utoipa::path(get, path = "/migration/live-source", operation_id = "listMigrationLiveSources", tag = "Migration",
    responses((status = 200, description = "The entries", body = Vec<LiveSource>), answers::Invalid, answers::Internal))]
pub async fn live_sources(State(core): State<Core>) -> ApiResult<Vec<LiveSource>> {
    Ok(Json(service(&core)?.live_sources()?))
}

/// Checks the installs given and holds them as a plan, in memory only.
#[utoipa::path(post, path = "/migration/plan", operation_id = "createMigrationPlan", tag = "Migration",
    request_body = PlanInput,
    responses((status = 201, description = "The plan", body = Plan), answers::Invalid, answers::OtherSite,
        answers::BodyTooLarge, answers::BodyNotJson, answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_plan(
    State(core): State<Core>,
    Body(input): Body<PlanInput>,
) -> Result<(StatusCode, Json<Plan>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_plan(input).await?)))
}

/// One plan, without keys.
#[utoipa::path(get, path = "/migration/plan/{id}", operation_id = "getMigrationPlan", tag = "Migration",
    params(("id", description = "Id of the plan")),
    responses((status = 200, description = "The plan", body = Plan), answers::NotFound, answers::Internal))]
pub async fn get_plan(State(core): State<Core>, Path(id): Path<String>) -> ApiResult<Plan> {
    Ok(Json(service(&core)?.plan(&id)?))
}

/// Asks each install of the plan what it is, with one GET request, or opens its database
/// copy read-only.
#[utoipa::path(post, path = "/migration/plan/{id}/test", operation_id = "testMigrationPlan", tag = "Migration",
    params(("id", description = "Id of the plan")),
    responses((status = 200, description = "What each install answered", body = Vec<ConnectionTest>),
        answers::Invalid, answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn test_plan(State(core): State<Core>, Path(id): Path<String>) -> ApiResult<Vec<ConnectionTest>> {
    Ok(Json(service(&core)?.test(&id).await?))
}

/// Queues a run of a plan: a dry run reports what would be done; a real run first puts this
/// instance into safe mode, and is refused when that does not hold.
#[utoipa::path(post, path = "/migration/run", operation_id = "startMigrationRun", tag = "Migration",
    request_body = RunRequest,
    responses((status = 202, description = "The command the run is queued as", body = Started), answers::Invalid,
        answers::OtherSite, answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson,
        answers::BodyOfWrongShape, answers::Internal))]
pub async fn start(
    State(core): State<Core>,
    Body(request): Body<RunRequest>,
) -> Result<(StatusCode, Json<Started>), ApiError> {
    Ok((StatusCode::ACCEPTED, Json(service(&core)?.start(request).await?)))
}

/// Past runs, newest first.
#[utoipa::path(get, path = "/migration/run", operation_id = "listMigrationRuns", tag = "Migration",
    params(MigrationRunQuery),
    responses((status = 200, description = "The runs", body = Vec<RunSummary>), answers::Invalid, answers::Internal))]
pub async fn runs(
    State(core): State<Core>,
    Query(query): Query<MigrationRunQuery>,
) -> ApiResult<Vec<RunSummary>> {
    Ok(Json(service(&core)?.runs(query.limit).await?))
}

/// One run with its reconciliation report.
#[utoipa::path(get, path = "/migration/run/{id}", operation_id = "getMigrationRun", tag = "Migration",
    params(("id", description = "Id of the run")),
    responses((status = 200, description = "The run", body = RunDetail), answers::NotFound, answers::Internal))]
pub async fn run_detail(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<RunDetail> {
    Ok(Json(service(&core)?.run_detail(id).await?))
}

/// The report of a run as a JSON file to save.
#[utoipa::path(get, path = "/migration/run/{id}/report.json", operation_id = "exportMigrationReportJson", tag = "Migration",
    params(("id", description = "Id of the run")),
    responses((status = 200, description = "The report", body = RunDetail, content_type = "application/json"),
        answers::NotFound, answers::Internal))]
pub async fn report_json(State(core): State<Core>, Path(id): Path<i64>) -> Result<Response, ApiError> {
    let text = service(&core)?.report_json(id).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/json".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"migration-report-{id}.json\"")),
        ],
        text,
    )
        .into_response())
}

/// The report of a run as a Markdown file to save.
#[utoipa::path(get, path = "/migration/run/{id}/report.md", operation_id = "exportMigrationReportMarkdown", tag = "Migration",
    params(("id", description = "Id of the run")),
    responses((status = 200, description = "The report", body = String, content_type = "text/markdown"),
        answers::NotFound, answers::Internal))]
pub async fn report_markdown(State(core): State<Core>, Path(id): Path<i64>) -> Result<Response, ApiError> {
    let text = service(&core)?.report_markdown(id).await?;
    Ok((
        [
            (header::CONTENT_TYPE, "text/markdown; charset=utf-8".to_string()),
            (header::CONTENT_DISPOSITION, format!("attachment; filename=\"migration-report-{id}.md\"")),
        ],
        text,
    )
        .into_response())
}
