//! Titles, their items and their tracked versions, for every media type.

use std::collections::BTreeMap;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::media::library::{
    ListQuery, NewItem, NewTitle, NewVersion, Page, Title, TitleDetail, Version, VersionChange,
};

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// A page of titles, under one name for the description.
type TitlePage = Page<Title>;

/// How many titles each media type has.
#[utoipa::path(
    get,
    path = "/library/counts",
    operation_id = "countTitles",
    tag = "Library",
    responses(
        (status = 200, description = "Media type id to number of titles", body = BTreeMap<String, u64>),
        answers::Internal
    )
)]
pub async fn counts(State(core): State<Core>) -> ApiResult<BTreeMap<String, u64>> {
    Ok(Json(core.library().counts().await?))
}

/// One page of a media type's titles.
#[utoipa::path(
    get,
    path = "/library/{mediaType}",
    operation_id = "listTitles",
    tag = "Library",
    params(("mediaType", description = "Id of the media type, for example `movie`"), ListQuery),
    responses(
        (status = 200, description = "One page of titles", body = TitlePage),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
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

/// Adds a title with its items and at least one version to track.
///
/// No folder is created: that happens when something is imported.
#[utoipa::path(
    post,
    path = "/title",
    operation_id = "addTitle",
    tag = "Library",
    request_body = NewTitle,
    responses(
        (status = 201, description = "The new title", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn add_title(
    State(core): State<Core>,
    Body(new): Body<NewTitle>,
) -> Result<(StatusCode, Json<TitleDetail>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.library().add_title(new).await?)))
}

/// One title with its versions and items.
#[utoipa::path(
    get,
    path = "/title/{id}",
    operation_id = "getTitle",
    tag = "Library",
    params(("id", description = "Id of the title")),
    responses(
        (status = 200, description = "The title", body = TitleDetail),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_title(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TitleDetail> {
    Ok(Json(core.library().get_title(id).await?))
}

/// Stops tracking a title.
///
/// Its files are not touched.
#[utoipa::path(
    delete,
    path = "/title/{id}",
    operation_id = "deleteTitle",
    tag = "Library",
    params(("id", description = "Id of the title")),
    responses(
        (status = 204, description = "The title is no longer tracked"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_title(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.library().delete_title(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TagsInput {
    /// Ids of the tags the title carries from now on; every one must exist.
    pub tags: Vec<i64>,
}

/// Makes a title carry exactly the given tags.
#[utoipa::path(
    put,
    path = "/title/{id}/tags",
    operation_id = "setTitleTags",
    tag = "Library",
    params(("id", description = "Id of the title")),
    request_body = TagsInput,
    responses(
        (status = 200, description = "The title with its new tags", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_tags(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<TagsInput>,
) -> ApiResult<TitleDetail> {
    core.library().set_tags(id, &input.tags).await?;
    Ok(Json(core.library().get_title(id).await?))
}

/// Adds another tracked version to a title.
///
/// Every item starts in the version's monitored state.
#[utoipa::path(
    post,
    path = "/title/{id}/version",
    operation_id = "addVersion",
    tag = "Library",
    params(("id", description = "Id of the title")),
    request_body = NewVersion,
    responses(
        (status = 201, description = "The new version", body = Version),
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
pub async fn add_version(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(new): Body<NewVersion>,
) -> Result<(StatusCode, Json<Version>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.library().add_version(id, new).await?)))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemsInput {
    /// The item the new ones go below; left out or null, they go directly below the title.
    #[serde(default)]
    pub parent_id: Option<i64>,
    pub items: Vec<NewItem>,
}

/// Adds items to a title, below one of its items or directly below the title.
///
/// They start in each version's own monitored state.
#[utoipa::path(
    post,
    path = "/title/{id}/items",
    operation_id = "addItems",
    tag = "Library",
    params(("id", description = "Id of the title")),
    request_body = ItemsInput,
    responses(
        (status = 201, description = "The title with its new items", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn add_items(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<ItemsInput>,
) -> Result<(StatusCode, Json<TitleDetail>), ApiError> {
    core.library().add_items(id, input.parent_id, input.items).await?;
    Ok((StatusCode::CREATED, Json(core.library().get_title(id).await?)))
}

/// Changes a version's name, profile or monitored state.
///
/// What is left out stays as it is.
#[utoipa::path(
    put,
    path = "/version/{id}",
    operation_id = "updateVersion",
    tag = "Library",
    params(("id", description = "Id of the version")),
    request_body = VersionChange,
    responses(
        (status = 200, description = "The version as it is now", body = Version),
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
pub async fn update_version(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<VersionChange>,
) -> ApiResult<Version> {
    Ok(Json(core.library().update_version(id, change).await?))
}

/// Stops tracking a version.
///
/// Its files are not touched. A title's only version cannot be removed; delete the title
/// instead.
#[utoipa::path(
    delete,
    path = "/version/{id}",
    operation_id = "deleteVersion",
    tag = "Library",
    params(("id", description = "Id of the version")),
    responses(
        (status = 204, description = "The version is no longer tracked"),
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_version(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.library().delete_version(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MonitoredInput {
    /// Items of the version's title.
    pub item_ids: Vec<i64>,
    pub monitored: bool,
    /// Whether everything below each item follows.
    #[serde(default)]
    pub with_descendants: bool,
}

/// Sets whether items are monitored in one version.
#[utoipa::path(
    put,
    path = "/version/{id}/monitored",
    operation_id = "setItemsMonitored",
    tag = "Library",
    params(("id", description = "Id of the version")),
    request_body = MonitoredInput,
    responses(
        (status = 204, description = "The items are monitored as asked"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_monitored(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<MonitoredInput>,
) -> Result<StatusCode, ApiError> {
    core.library().set_items_monitored(id, &input.item_ids, input.monitored, input.with_descendants).await?;
    Ok(StatusCode::NO_CONTENT)
}
