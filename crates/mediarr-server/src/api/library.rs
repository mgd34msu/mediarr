//! Titles, their items and their tracked versions, for every media type.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::media::library::{
    ListQuery, NewItem, NewTitle, NewVersion, Page, Title, TitleDetail, Version, VersionChange,
};

use super::{ApiError, ApiResult, Body, Path, Query};

pub async fn counts(State(core): State<Core>) -> ApiResult<BTreeMap<String, u64>> {
    Ok(Json(core.library().counts().await?))
}

pub async fn list(
    State(core): State<Core>,
    Path(media_type): Path<String>,
    Query(query): Query<ListQuery>,
) -> ApiResult<Page<Title>> {
    // In the address, a media type that does not exist is a place that does not exist.
    if core.media_types().get(&media_type).is_none() {
        return Err(ApiError::not_found(format!("there is no media type {media_type}")));
    }
    Ok(Json(core.library().list(&media_type, &query).await?))
}

pub async fn add_title(
    State(core): State<Core>,
    Body(new): Body<NewTitle>,
) -> Result<(StatusCode, Json<TitleDetail>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.library().add_title(new).await?)))
}

pub async fn get_title(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TitleDetail> {
    Ok(Json(core.library().get_title(id).await?))
}

/// Stops tracking a title. Its files are not touched.
pub async fn delete_title(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.library().delete_title(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TagsInput {
    pub tags: Vec<i64>,
}

pub async fn set_tags(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<TagsInput>,
) -> ApiResult<TitleDetail> {
    core.library().set_tags(id, &input.tags).await?;
    Ok(Json(core.library().get_title(id).await?))
}

pub async fn add_version(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(new): Body<NewVersion>,
) -> Result<(StatusCode, Json<Version>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.library().add_version(id, new).await?)))
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemsInput {
    #[serde(default)]
    pub parent_id: Option<i64>,
    pub items: Vec<NewItem>,
}

pub async fn add_items(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ItemsInput>,
) -> Result<(StatusCode, Json<TitleDetail>), ApiError> {
    core.library().add_items(id, input.parent_id, input.items).await?;
    Ok((StatusCode::CREATED, Json(core.library().get_title(id).await?)))
}

pub async fn update_version(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<VersionChange>,
) -> ApiResult<Version> {
    Ok(Json(core.library().update_version(id, change).await?))
}

/// Stops tracking a version. Its files are not touched.
pub async fn delete_version(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.library().delete_version(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MonitoredInput {
    pub item_ids: Vec<i64>,
    pub monitored: bool,
    #[serde(default)]
    pub with_descendants: bool,
}

pub async fn set_monitored(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<MonitoredInput>,
) -> Result<StatusCode, ApiError> {
    core.library().set_items_monitored(id, &input.item_ids, input.monitored, input.with_descendants).await?;
    Ok(StatusCode::NO_CONTENT)
}
