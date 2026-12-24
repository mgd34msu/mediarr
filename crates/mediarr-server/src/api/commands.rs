//! The command queue and scheduled tasks.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::{Command, Priority, Trigger};
use mediarr_core::scheduler::Task;
use mediarr_users::permissions as p;

use super::{ApiError, ApiResult, Body, Path, Query, answers};
use crate::auth::{Caller, forbidden};

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// How many finished commands to include after the waiting and running ones; 50 unless
    /// given, and never more than 1000.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub finished: u64,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self { finished: 50 }
    }
}

/// The commands that are waiting or running, then the most recently finished ones.
#[utoipa::path(
    get,
    path = "/command",
    operation_id = "listCommands",
    tag = "Commands",
    params(ListQuery),
    responses(
        (status = 200, description = "The commands", body = [Command]),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn list(State(core): State<Core>, Query(query): Query<ListQuery>) -> ApiResult<Vec<Command>> {
    Ok(Json(core.commands().list(query.finished.min(1000)).await?))
}

/// Names of the commands that can be queued.
#[utoipa::path(
    get,
    path = "/command/names",
    operation_id = "listCommandNames",
    tag = "Commands",
    responses((status = 200, description = "The command names", body = [String]))
)]
pub async fn names(State(core): State<Core>) -> Json<Vec<&'static str>> {
    Json(core.commands().names())
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCommand {
    /// One of the names the command name list gives.
    pub name: String,
    /// What the command should work on; each command says what it takes. Most take nothing.
    #[serde(default)]
    pub body: serde_json::Value,
    #[serde(default)]
    pub priority: Priority,
}

/// Whether a command is for administrators only. Preparing an update runs programs, so
/// queueing it needs what `POST /system/update/prepare` needs.
fn for_administrators(name: &str) -> bool {
    name == crate::update::PREPARE
}

/// Queues a command.
///
/// If the same command with the same body is already waiting or running, that one is
/// returned instead of queueing the work twice.
///
/// `PrepareUpdate` is for administrators; anyone else is answered with `403`.
///
/// Answered with `409` while a backup is being restored, and after a restore that requires a
/// restart, until the restart.
#[utoipa::path(
    post,
    path = "/command",
    operation_id = "pushCommand",
    tag = "Commands",
    request_body = NewCommand,
    responses(
        (status = 201, description = "The queued command, or the one already doing this work", body = Command),
        answers::Invalid,
        (status = 403, description = "`refused`: a page of another site asked; `forbidden`: the command is for administrators", body = super::ErrorBody),
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn push(
    State(core): State<Core>,
    Caller(caller): Caller,
    Body(new): Body<NewCommand>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    if for_administrators(&new.name) && !caller.has(p::ADMIN) {
        return Err(forbidden(format!("only an administrator may queue {}", new.name)));
    }
    let command = core.commands().push(&new.name, new.body, new.priority, Trigger::Manual).await?;
    Ok((StatusCode::CREATED, Json(command)))
}

/// One command, waiting, running or finished.
#[utoipa::path(
    get,
    path = "/command/{id}",
    operation_id = "getCommand",
    tag = "Commands",
    params(("id", description = "Id of the command")),
    responses(
        (status = 200, description = "The command", body = Command),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Command> {
    Ok(Json(core.commands().get(id).await?))
}

/// Cancels a command.
///
/// A waiting command is cancelled at once and is returned as `cancelled`. A running one is
/// asked to stop and is returned as it is, still `started`: what becomes of it is seen when it
/// ends. It ends as `cancelled` if it stopped because it was asked to, and as `completed` (or
/// `failed`) if it finished its work without looking at the request. A command that has
/// already ended is answered with `409`.
///
/// The statuses a command ends with say what happened: `completed`, `failed`, `cancelled`
/// (stopped because a person asked), `stopped` (stopped because the application was shutting
/// down; a scheduled task stopped this way runs again after the next start) and `orphaned`
/// (the application went away while it ran, or it was unfinished in a backup that was
/// restored).
#[utoipa::path(
    delete,
    path = "/command/{id}",
    operation_id = "cancelCommand",
    tag = "Commands",
    params(("id", description = "Id of the command")),
    responses(
        (status = 200, description = "The command as it is now", body = Command),
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn cancel(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Command> {
    Ok(Json(core.commands().cancel(id).await?))
}

/// The scheduled tasks, with when each last ran and when it runs next.
#[utoipa::path(
    get,
    path = "/task",
    operation_id = "listTasks",
    tag = "Tasks",
    responses((status = 200, description = "The tasks", body = [Task]), answers::Internal)
)]
pub async fn tasks(State(core): State<Core>) -> ApiResult<Vec<Task>> {
    Ok(Json(core.scheduler().list().await?))
}

/// One scheduled task.
#[utoipa::path(
    get,
    path = "/task/{name}",
    operation_id = "getTask",
    tag = "Tasks",
    params(("name", description = "Name of the task, which is the name of its command")),
    responses((status = 200, description = "The task", body = Task), answers::NotFound, answers::Internal)
)]
pub async fn task(State(core): State<Core>, Path(name): Path<String>) -> ApiResult<Task> {
    Ok(Json(core.scheduler().get(&name).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskChange {
    /// Seconds between runs, no fewer than the task's `minIntervalSecs` and no more than its
    /// `maxIntervalSecs`; 0 turns scheduling off for the task. Anything else is answered
    /// with `400`.
    pub interval_secs: i64,
}

/// Changes how often a task runs.
#[utoipa::path(
    put,
    path = "/task/{name}",
    operation_id = "setTask",
    tag = "Tasks",
    params(("name", description = "Name of the task, which is the name of its command")),
    request_body = TaskChange,
    responses(
        (status = 200, description = "The task with its new interval", body = Task),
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
pub async fn set_task(
    State(core): State<Core>,
    Path(name): Path<String>,
    Body(change): Body<TaskChange>,
) -> ApiResult<Task> {
    Ok(Json(core.scheduler().set_interval(&name, change.interval_secs).await?))
}

/// Queues a task's command now, whatever its schedule says.
#[utoipa::path(
    post,
    path = "/task/{name}/run",
    operation_id = "runTask",
    tag = "Tasks",
    params(("name", description = "Name of the task, which is the name of its command")),
    responses(
        (status = 201, description = "The queued command, or the one already doing this work", body = Command),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn run_task(
    State(core): State<Core>,
    Path(name): Path<String>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.scheduler().run_now(&name).await?)))
}
