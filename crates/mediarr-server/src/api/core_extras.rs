//! What happened to the library (history), the filters people save for lists, and the rules
//! that tag titles by themselves.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::auto_tags::{AutoTag, AutoTagConditionSchema, AutoTagInput};
use mediarr_core::filters::{CustomFilter, CustomFilterInput};
use mediarr_core::history::{HistoryEventType, HistoryQuery, HistoryRecord};
use mediarr_core::paging::{Page, Paging};
use mediarr_downloads::Downloads;
use mediarr_downloads::tracking::QueueRemoval;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// The routes of this part of the API, described.
pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::new()
        .routes(routes!(list_history))
        .routes(routes!(history_since))
        .routes(routes!(history_of_title))
        .routes(routes!(get_history))
        .routes(routes!(mark_failed))
        .routes(routes!(list_custom_filters, create_custom_filter))
        .routes(routes!(get_custom_filter, update_custom_filter, delete_custom_filter))
        .routes(routes!(list_auto_tags, create_auto_tag))
        .routes(routes!(auto_tag_schema))
        .routes(routes!(apply_auto_tags))
        .routes(routes!(get_auto_tag, update_auto_tag, delete_auto_tag))
}

// ----- history -------------------------------------------------------------------------------

/// A page of the history, under one name for the description.
type MediaHistoryPage = Page<HistoryRecord>;

/// What happened to the titles of the library, newest first unless `ascending`.
#[utoipa::path(
    get,
    path = "/media-history",
    operation_id = "listMediaHistory",
    tag = "History",
    params(HistoryQuery),
    responses(
        (status = 200, description = "One page of the history", body = MediaHistoryPage),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn list_history(
    State(core): State<Core>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<Page<HistoryRecord>> {
    Ok(Json(core.history().list(&query).await?))
}

/// Which records since a moment to list.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct SinceQuery {
    /// Records from this moment on (RFC 3339).
    pub date: DateTime<Utc>,
    #[param(value_type = HistoryEventType, required = false)]
    pub event_type: Option<HistoryEventType>,
}

/// Which kind of record of a title to list.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct OfTitleQuery {
    #[param(value_type = HistoryEventType, required = false)]
    pub event_type: Option<HistoryEventType>,
}

/// Every record since a moment, oldest first.
#[utoipa::path(
    get,
    path = "/media-history/since",
    operation_id = "listMediaHistorySince",
    tag = "History",
    params(SinceQuery),
    responses(
        (status = 200, description = "The records", body = [HistoryRecord]),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn history_since(
    State(core): State<Core>,
    Query(query): Query<SinceQuery>,
) -> ApiResult<Vec<HistoryRecord>> {
    Ok(Json(core.history().since(query.date, query.event_type).await?))
}

/// The records of one title, newest first.
#[utoipa::path(
    get,
    path = "/media-history/title/{id}",
    operation_id = "listMediaHistoryOfTitle",
    tag = "History",
    params(("id", description = "Id of the title"), OfTitleQuery),
    responses(
        (status = 200, description = "The records", body = [HistoryRecord]),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn history_of_title(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(query): Query<OfTitleQuery>,
) -> ApiResult<Vec<HistoryRecord>> {
    Ok(Json(core.history().of_title(id, query.event_type).await?))
}

/// One record of the history.
#[utoipa::path(
    get,
    path = "/media-history/{id}",
    operation_id = "getMediaHistoryRecord",
    tag = "History",
    params(("id", description = "Id of the record")),
    responses(
        (status = 200, description = "The record", body = HistoryRecord),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_history(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<HistoryRecord> {
    Ok(Json(core.history().get(id).await?))
}

/// Marks the download a grab started as failed: it is removed from its client, the release is
/// blocklisted and another release is searched for, as for any failed download. This can only
/// be done while Mediarr still follows the download (it is in the queue); once it was
/// imported or removed there is nothing left to fail, and the answer says so.
#[utoipa::path(
    post,
    path = "/media-history/{id}/failed",
    operation_id = "markMediaHistoryFailed",
    tag = "History",
    params(("id", description = "Id of the record of the grab")),
    responses(
        (status = 200, description = "The record that was marked", body = HistoryRecord),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn mark_failed(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<HistoryRecord> {
    let record = core.history().get(id).await?;
    if record.event_type != HistoryEventType::Grabbed {
        return Err(ApiError::invalid("only the record of a grab can be marked as failed"));
    }
    let download_id = record.download_id.clone().ok_or_else(|| {
        ApiError::invalid("this grab has no download id, so the download cannot be found in a client")
    })?;
    let downloads: Arc<Downloads> = core
        .service::<Downloads>()
        .ok_or_else(|| mediarr_core::Error::Internal("the download service is not running".into()))?;
    let mut page = 1;
    let queue_id = loop {
        let found = downloads.queue(Paging::new(page, 1000)?, None, true).await?;
        if let Some(item) = found.records.iter().find(|i| i.download_id.eq_ignore_ascii_case(&download_id)) {
            break item.id;
        }
        if page * 1000 >= found.total {
            return Err(ApiError::invalid(
                "Mediarr no longer follows this download: it was imported, removed from the queue or its client no longer lists it, so there is nothing left to mark as failed",
            ));
        }
        page += 1;
    };
    downloads
        .remove_from_queue(
            queue_id,
            QueueRemoval {
                remove_from_client: true,
                blocklist: true,
                skip_redownload: false,
                change_category: false,
            },
        )
        .await?;
    Ok(Json(core.history().get(id).await?))
}

// ----- custom filters ------------------------------------------------------------------------

/// Which saved filters to list.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default)]
#[into_params(parameter_in = Query)]
pub struct FilterQuery {
    /// Only the filters of this list, for example `history`.
    #[param(required = false)]
    pub screen: Option<String>,
}

/// The saved filters, by name.
#[utoipa::path(
    get,
    path = "/customfilter",
    operation_id = "listCustomFilters",
    tag = "Custom filters",
    params(FilterQuery),
    responses((status = 200, description = "The filters", body = [CustomFilter]), answers::Invalid, answers::Internal)
)]
pub async fn list_custom_filters(
    State(core): State<Core>,
    Query(query): Query<FilterQuery>,
) -> ApiResult<Vec<CustomFilter>> {
    Ok(Json(core.custom_filters().list(query.screen.as_deref()).await?))
}

/// Saves a filter.
#[utoipa::path(
    post,
    path = "/customfilter",
    operation_id = "createCustomFilter",
    tag = "Custom filters",
    request_body = CustomFilterInput,
    responses(
        (status = 201, description = "The filter as saved", body = CustomFilter),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_custom_filter(
    State(core): State<Core>,
    Body(input): Body<CustomFilterInput>,
) -> Result<(StatusCode, Json<CustomFilter>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.custom_filters().create(input).await?)))
}

/// One saved filter.
#[utoipa::path(
    get,
    path = "/customfilter/{id}",
    operation_id = "getCustomFilter",
    tag = "Custom filters",
    params(("id", description = "Id of the filter")),
    responses((status = 200, description = "The filter", body = CustomFilter), answers::NotFound, answers::Internal)
)]
pub async fn get_custom_filter(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<CustomFilter> {
    Ok(Json(core.custom_filters().get(id).await?))
}

/// Replaces a saved filter.
#[utoipa::path(
    put,
    path = "/customfilter/{id}",
    operation_id = "updateCustomFilter",
    tag = "Custom filters",
    params(("id", description = "Id of the filter")),
    request_body = CustomFilterInput,
    responses(
        (status = 200, description = "The filter as saved", body = CustomFilter),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_custom_filter(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<CustomFilterInput>,
) -> ApiResult<CustomFilter> {
    Ok(Json(core.custom_filters().update(id, input).await?))
}

/// Deletes a saved filter.
#[utoipa::path(
    delete,
    path = "/customfilter/{id}",
    operation_id = "deleteCustomFilter",
    tag = "Custom filters",
    params(("id", description = "Id of the filter")),
    responses(
        (status = 204, description = "The filter is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_custom_filter(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    core.custom_filters().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- auto tagging --------------------------------------------------------------------------

/// The rules, by name.
#[utoipa::path(
    get,
    path = "/autotagging",
    operation_id = "listAutoTags",
    tag = "Auto tagging",
    responses((status = 200, description = "The rules", body = [AutoTag]), answers::Internal)
)]
pub async fn list_auto_tags(State(core): State<Core>) -> ApiResult<Vec<AutoTag>> {
    Ok(Json(core.auto_tags().list().await?))
}

/// Saves a rule.
#[utoipa::path(
    post,
    path = "/autotagging",
    operation_id = "createAutoTag",
    tag = "Auto tagging",
    request_body = AutoTagInput,
    responses(
        (status = 201, description = "The rule as saved", body = AutoTag),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_auto_tag(
    State(core): State<Core>,
    Body(input): Body<AutoTagInput>,
) -> Result<(StatusCode, Json<AutoTag>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.auto_tags().create(input).await?)))
}

/// The kinds of condition a rule can have, and what value each takes.
#[utoipa::path(
    get,
    path = "/autotagging/schema",
    operation_id = "getAutoTagSchema",
    tag = "Auto tagging",
    responses((status = 200, description = "The kinds of condition", body = [AutoTagConditionSchema]))
)]
pub async fn auto_tag_schema() -> Json<Vec<AutoTagConditionSchema>> {
    Json(mediarr_core::auto_tags::schema())
}

/// Which titles to apply the rules to.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::ToSchema)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
pub struct ApplyAutoTags {
    /// Titles to apply the rules to. Empty: all titles of `mediaType`, or of every media
    /// type when that is not given either.
    pub title_ids: Vec<i64>,
    #[schema(required = false)]
    pub media_type: Option<String>,
}

/// How many titles the rules changed.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AutoTagsApplied {
    /// Titles whose tags changed.
    pub changed: u64,
    /// Titles the rules were applied to.
    pub checked: u64,
}

/// Applies the rules to titles now, adding the tags of the rules they meet and removing those
/// of rules with `removeTagsAutomatically` that they no longer meet.
#[utoipa::path(
    post,
    path = "/autotagging/apply",
    operation_id = "applyAutoTags",
    tag = "Auto tagging",
    request_body = ApplyAutoTags,
    responses(
        (status = 200, description = "What changed", body = AutoTagsApplied),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn apply_auto_tags(
    State(core): State<Core>,
    Body(input): Body<ApplyAutoTags>,
) -> ApiResult<AutoTagsApplied> {
    let ids = if input.title_ids.is_empty() {
        let media_types: Vec<String> = match input.media_type {
            Some(media_type) => vec![media_type],
            None => core.library().counts().await?.into_keys().collect(),
        };
        let mut ids = Vec::new();
        for media_type in media_types {
            ids.extend(core.library().title_ids(&media_type).await?);
        }
        ids
    } else {
        input.title_ids
    };
    let changed = core.apply_auto_tags(&ids).await?;
    Ok(Json(AutoTagsApplied { changed: changed as u64, checked: ids.len() as u64 }))
}

/// One rule.
#[utoipa::path(
    get,
    path = "/autotagging/{id}",
    operation_id = "getAutoTag",
    tag = "Auto tagging",
    params(("id", description = "Id of the rule")),
    responses((status = 200, description = "The rule", body = AutoTag), answers::NotFound, answers::Internal)
)]
pub async fn get_auto_tag(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<AutoTag> {
    Ok(Json(core.auto_tags().get(id).await?))
}

/// Replaces a rule.
#[utoipa::path(
    put,
    path = "/autotagging/{id}",
    operation_id = "updateAutoTag",
    tag = "Auto tagging",
    params(("id", description = "Id of the rule")),
    request_body = AutoTagInput,
    responses(
        (status = 200, description = "The rule as saved", body = AutoTag),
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
pub async fn update_auto_tag(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<AutoTagInput>,
) -> ApiResult<AutoTag> {
    Ok(Json(core.auto_tags().update(id, input).await?))
}

/// Deletes a rule. Tags it gave stay where they are.
#[utoipa::path(
    delete,
    path = "/autotagging/{id}",
    operation_id = "deleteAutoTag",
    tag = "Auto tagging",
    params(("id", description = "Id of the rule")),
    responses(
        (status = 204, description = "The rule is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_auto_tag(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    core.auto_tags().delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}
