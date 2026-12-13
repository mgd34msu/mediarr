//! The command queue and scheduled tasks.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::{Command, Priority, Trigger};
use mediarr_core::scheduler::Task;

use super::{ApiError, ApiResult, Body, Path, Query};

#[derive(Debug, serde::Deserialize)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ListQuery {
    /// How many finished commands to include after the waiting and running ones.
    pub finished: u64,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self { finished: 50 }
    }
}

pub async fn list(State(core): State<Core>, Query(query): Query<ListQuery>) -> ApiResult<Vec<Command>> {
    Ok(Json(core.commands().list(query.finished.min(1000)).await?))
}

/// Names of the commands that can be queued.
pub async fn names(State(core): State<Core>) -> Json<Vec<&'static str>> {
    Json(core.commands().names())
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewCommand {
    pub name: String,
    #[serde(default)]
    pub body: serde_json::Value,
    #[serde(default)]
    pub priority: Priority,
}

pub async fn push(
    State(core): State<Core>,
    Body(new): Body<NewCommand>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    let command = core.commands().push(&new.name, new.body, new.priority, Trigger::Manual).await?;
    Ok((StatusCode::CREATED, Json(command)))
}

pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Command> {
    Ok(Json(core.commands().get(id).await?))
}

pub async fn cancel(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Command> {
    Ok(Json(core.commands().cancel(id).await?))
}

pub async fn tasks(State(core): State<Core>) -> ApiResult<Vec<Task>> {
    Ok(Json(core.scheduler().list().await?))
}

pub async fn task(State(core): State<Core>, Path(name): Path<String>) -> ApiResult<Task> {
    Ok(Json(core.scheduler().get(&name).await?))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TaskChange {
    pub interval_secs: i64,
}

pub async fn set_task(
    State(core): State<Core>,
    Path(name): Path<String>,
    Body(change): Body<TaskChange>,
) -> ApiResult<Task> {
    Ok(Json(core.scheduler().set_interval(&name, change.interval_secs).await?))
}

pub async fn run_task(
    State(core): State<Core>,
    Path(name): Path<String>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.scheduler().run_now(&name).await?)))
}
