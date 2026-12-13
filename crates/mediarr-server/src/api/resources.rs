//! Tags, root folders, disk space and settings.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::root_folders::{DiskSpace, NewRootFolder, RootFolder};
use mediarr_core::tags::{Tag, TagDetail};

use super::{ApiError, ApiResult, Body, Path, Query};

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TagInput {
    pub label: String,
}

pub async fn list_tags(State(core): State<Core>) -> ApiResult<Vec<Tag>> {
    Ok(Json(core.tags().list().await?))
}

pub async fn tag_details(State(core): State<Core>) -> ApiResult<Vec<TagDetail>> {
    Ok(Json(core.tags().details().await?))
}

pub async fn get_tag(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TagDetail> {
    Ok(Json(core.tags().detail(id).await?))
}

pub async fn create_tag(
    State(core): State<Core>,
    Body(input): Body<TagInput>,
) -> Result<(StatusCode, Json<Tag>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.tags().create(&input.label).await?)))
}

pub async fn rename_tag(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<TagInput>,
) -> ApiResult<Tag> {
    Ok(Json(core.tags().rename(id, &input.label).await?))
}

pub async fn delete_tag(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.tags().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, Default, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RootFolderQuery {
    pub media_type: Option<String>,
}

pub async fn list_root_folders(
    State(core): State<Core>,
    Query(query): Query<RootFolderQuery>,
) -> ApiResult<Vec<RootFolder>> {
    Ok(Json(core.root_folders().list(query.media_type.as_deref()).await?))
}

pub async fn get_root_folder(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<RootFolder> {
    Ok(Json(core.root_folders().get(id).await?))
}

pub async fn add_root_folder(
    State(core): State<Core>,
    Body(new): Body<NewRootFolder>,
) -> Result<(StatusCode, Json<RootFolder>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.root_folders().add(new).await?)))
}

pub async fn delete_root_folder(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    core.root_folders().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn disk_space(State(core): State<Core>) -> ApiResult<Vec<DiskSpace>> {
    Ok(Json(core.root_folders().disk_space().await?))
}

pub async fn settings_sections(State(core): State<Core>) -> Json<Vec<&'static str>> {
    Json(core.settings().sections())
}

pub async fn get_settings(
    State(core): State<Core>,
    Path(section): Path<String>,
) -> ApiResult<serde_json::Value> {
    Ok(Json(core.settings().get_named(&section)?))
}

pub async fn put_settings(
    State(core): State<Core>,
    Path(section): Path<String>,
    Body(value): Body<serde_json::Value>,
) -> ApiResult<serde_json::Value> {
    Ok(Json(core.settings().set_named(&section, value).await?))
}
