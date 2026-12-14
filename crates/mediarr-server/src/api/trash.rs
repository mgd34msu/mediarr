//! TRaSH guide sync: where the guide comes from, what is picked from it, the preview of what a
//! sync changes, applying it, and the history of applied syncs.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::paging::{Page, Paging};
use mediarr_trash::Trash;
use mediarr_trash::model::{
    TrashApplyRequest, TrashCatalog, TrashMediaSelection, TrashMediaSelectionView, TrashOverride,
    TrashOverrideInput, TrashSettings, TrashSettingsInput, TrashSettingsView, TrashSyncPlan, TrashSyncRecord,
};
use utoipa::OpenApi as _;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// What this file adds to the description: its tag and the settings section it owns.
#[derive(Debug, utoipa::OpenApi)]
#[openapi(
    tags((name = "TRaSH Guides", description = "Custom formats, quality profiles, quality sizes and naming from the TRaSH guides, previewed and synced")),
    components(schemas(TrashSettings))
)]
struct Description;

/// The routes of this file.
pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::with_openapi(Description::openapi())
        .routes(routes!(settings, set_settings))
        .routes(routes!(catalog))
        .routes(routes!(selections))
        .routes(routes!(set_selection))
        .routes(routes!(overrides, create_override))
        .routes(routes!(delete_override))
        .routes(routes!(last_preview, preview))
        .routes(routes!(apply))
        .routes(routes!(history))
        .routes(routes!(history_entry))
}

fn service(core: &Core) -> Result<Arc<Trash>, ApiError> {
    core.service::<Trash>()
        .ok_or_else(|| mediarr_core::Error::Internal("the TRaSH guide sync is not running".into()).into())
}

/// Whether to read the guide again instead of using what was read last.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct RefreshQuery {
    /// Ask GitHub whether the guide changed (it is only downloaded when it did).
    pub refresh: bool,
}

/// Which page of the sync history.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    /// Page to return, counted from 1.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    /// Entries per page, at most 1000.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
}

impl Default for HistoryQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 20 }
    }
}

/// A page of the sync history, under one name for the description.
type TrashHistoryPage = Page<TrashSyncRecord>;

/// Where the guide comes from, how often it is synced, and which guide was read last.
#[utoipa::path(get, path = "/trash/settings", operation_id = "getTrashSettings", tag = "TRaSH Guides",
    responses((status = 200, description = "The settings", body = TrashSettingsView), answers::Internal))]
pub async fn settings(State(core): State<Core>) -> ApiResult<TrashSettingsView> {
    Ok(Json(service(&core)?.settings_view().await?))
}

/// Changes where the guide comes from and how often it is synced.
#[utoipa::path(put, path = "/trash/settings", operation_id = "setTrashSettings", tag = "TRaSH Guides",
    request_body = TrashSettingsInput,
    responses((status = 200, description = "The settings", body = TrashSettingsView), answers::Invalid,
        answers::OtherSite, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson,
        answers::BodyOfWrongShape, answers::Internal))]
pub async fn set_settings(
    State(core): State<Core>,
    Body(input): Body<TrashSettingsInput>,
) -> ApiResult<TrashSettingsView> {
    Ok(Json(service(&core)?.set_settings(input).await?))
}

/// What the guide offers, per media type: profiles, format groups, formats, quality sizes and
/// naming.
#[utoipa::path(get, path = "/trash/catalog", operation_id = "getTrashCatalog", tag = "TRaSH Guides",
    params(RefreshQuery),
    responses((status = 200, description = "The guide, per media type", body = Vec<TrashCatalog>), answers::Invalid,
        answers::Internal))]
pub async fn catalog(
    State(core): State<Core>,
    Query(query): Query<RefreshQuery>,
) -> ApiResult<Vec<TrashCatalog>> {
    let trash = service(&core)?;
    if query.refresh {
        trash.guide(true).await?;
    }
    Ok(Json(trash.catalogs().await?))
}

/// What is picked from the guide, per media type.
#[utoipa::path(get, path = "/trash/selection", operation_id = "listTrashSelections", tag = "TRaSH Guides",
    responses((status = 200, description = "The picks", body = Vec<TrashMediaSelectionView>), answers::Internal))]
pub async fn selections(State(core): State<Core>) -> ApiResult<Vec<TrashMediaSelectionView>> {
    Ok(Json(service(&core)?.selections().await?))
}

/// Changes what is picked from the guide for one media type. Nothing is synced until a
/// preview is applied.
#[utoipa::path(put, path = "/trash/selection/{mediaType}", operation_id = "setTrashSelection", tag = "TRaSH Guides",
    request_body = TrashMediaSelection, params(("mediaType", description = "The media type")),
    responses((status = 200, description = "The picks", body = TrashMediaSelectionView), answers::Invalid,
        answers::OtherSite, answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson,
        answers::BodyOfWrongShape, answers::Internal))]
pub async fn set_selection(
    State(core): State<Core>,
    Path(media_type): Path<String>,
    Body(selection): Body<TrashMediaSelection>,
) -> ApiResult<TrashMediaSelectionView> {
    Ok(Json(service(&core)?.set_selection(&media_type, selection).await?))
}

/// The values of synced profiles that later syncs leave alone.
#[utoipa::path(get, path = "/trash/override", operation_id = "listTrashOverrides", tag = "TRaSH Guides",
    responses((status = 200, description = "The pinned values", body = Vec<TrashOverride>), answers::Internal))]
pub async fn overrides(State(core): State<Core>) -> ApiResult<Vec<TrashOverride>> {
    Ok(Json(service(&core)?.overrides().await?))
}

/// Pins a value of a synced profile, or a custom format's score in it. Without a value, the
/// one Mediarr has now is pinned.
#[utoipa::path(post, path = "/trash/override", operation_id = "createTrashOverride", tag = "TRaSH Guides",
    request_body = TrashOverrideInput,
    responses((status = 201, description = "The pinned value", body = TrashOverride), answers::Invalid,
        answers::OtherSite, answers::NotFound, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson,
        answers::BodyOfWrongShape, answers::Internal))]
pub async fn create_override(
    State(core): State<Core>,
    Body(input): Body<TrashOverrideInput>,
) -> Result<(StatusCode, Json<TrashOverride>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.set_override(input).await?)))
}

/// Unpins a value: the next sync writes the guide's again.
#[utoipa::path(delete, path = "/trash/override/{id}", operation_id = "deleteTrashOverride", tag = "TRaSH Guides",
    params(("id", description = "Id of the pinned value")),
    responses((status = 204, description = "Unpinned"), answers::OtherSite, answers::NotFound, answers::Internal))]
pub async fn delete_override(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_override(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The last preview of what a sync would change; one is made when there is none yet.
#[utoipa::path(get, path = "/trash/preview", operation_id = "getTrashPreview", tag = "TRaSH Guides",
    responses((status = 200, description = "The preview", body = TrashSyncPlan), answers::Internal))]
pub async fn last_preview(State(core): State<Core>) -> ApiResult<TrashSyncPlan> {
    let trash = service(&core)?;
    match trash.last_preview().await? {
        Some(plan) => Ok(Json(plan)),
        None => Ok(Json(trash.preview(false, "manual").await?)),
    }
}

/// Compares the picks with what Mediarr has now and keeps that as the preview.
#[utoipa::path(post, path = "/trash/preview", operation_id = "previewTrashSync", tag = "TRaSH Guides",
    params(RefreshQuery),
    responses((status = 200, description = "The preview", body = TrashSyncPlan), answers::Invalid,
        answers::OtherSite, answers::Internal))]
pub async fn preview(
    State(core): State<Core>,
    Query(query): Query<RefreshQuery>,
) -> ApiResult<TrashSyncPlan> {
    Ok(Json(service(&core)?.preview(query.refresh, "manual").await?))
}

/// Applies the preview: every change, or those named. What a named change needs (the formats
/// a profile scores) is applied with it.
#[utoipa::path(post, path = "/trash/apply", operation_id = "applyTrashSync", tag = "TRaSH Guides",
    request_body = TrashApplyRequest,
    responses((status = 200, description = "What was applied", body = TrashSyncRecord), answers::Invalid,
        answers::OtherSite, answers::Conflict, answers::BodyTooLarge, answers::BodyNotJson,
        answers::BodyOfWrongShape, answers::Internal))]
pub async fn apply(
    State(core): State<Core>,
    Body(request): Body<TrashApplyRequest>,
) -> ApiResult<TrashSyncRecord> {
    Ok(Json(service(&core)?.apply(request, "manual").await?))
}

/// The syncs that were applied, newest first.
#[utoipa::path(get, path = "/trash/history", operation_id = "listTrashHistory", tag = "TRaSH Guides",
    params(HistoryQuery),
    responses((status = 200, description = "One page of the history", body = TrashHistoryPage), answers::Invalid,
        answers::Internal))]
pub async fn history(
    State(core): State<Core>,
    Query(query): Query<HistoryQuery>,
) -> ApiResult<TrashHistoryPage> {
    let paging = Paging::new(query.page, query.page_size)?;
    Ok(Json(service(&core)?.history(paging).await?))
}

/// One applied sync with every change it made.
#[utoipa::path(get, path = "/trash/history/{id}", operation_id = "getTrashHistoryEntry", tag = "TRaSH Guides",
    params(("id", description = "Id of the sync")),
    responses((status = 200, description = "The sync", body = TrashSyncRecord), answers::NotFound, answers::Internal))]
pub async fn history_entry(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TrashSyncRecord> {
    Ok(Json(service(&core)?.history_entry(id).await?))
}
