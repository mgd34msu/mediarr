//! The files of the library and what is done with them, for every media type: media files,
//! renaming, rescans, manual import, what is wanted, the calendar and the statistics of
//! titles; and adding a title from what a metadata provider knows of it.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_core::announce::DeleteReason;
use mediarr_core::files::{MediaFile, TitleStats};
use mediarr_core::media::library::{AddFromSource, TitleDetail};
use mediarr_core::paging::Page;
use mediarr_import::Pipeline;
use mediarr_import::manual::{ManualImport, ManualImportItem, ManualImportQuery};
use mediarr_import::organize::RenamePreview;
use mediarr_import::pipeline::ImportResult;
use mediarr_import::scan::ScanResult;
use mediarr_import::views::{CalendarEntry, CalendarQuery, WantedEntry, WantedQuery};
use serde::Deserialize;
use std::sync::Arc;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// A page of wanted entries, under one name for the description.
type WantedPage = Page<WantedEntry>;

fn pipeline(core: &Core) -> Result<Arc<Pipeline>, ApiError> {
    core.service::<Pipeline>().ok_or_else(|| {
        ApiError::from(mediarr_core::Error::Internal("the import pipeline is not running".into()))
    })
}

/// Adds a title from what a metadata provider knows of it: its name, year, pictures and ids
/// come from the provider, the folder from the naming settings unless one is given.
#[utoipa::path(
    post,
    path = "/title/from-source",
    operation_id = "addTitleFromSource",
    tag = "Library",
    request_body = AddFromSource,
    responses(
        (status = 201, description = "The new title", body = TitleDetail),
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
pub async fn add_from_source(
    State(core): State<Core>,
    Body(request): Body<AddFromSource>,
) -> Result<(StatusCode, Json<TitleDetail>), ApiError> {
    Ok((StatusCode::CREATED, Json(core.library().add_from_source(request).await?)))
}

/// The media files of a title, across its versions.
#[utoipa::path(
    get,
    path = "/title/{id}/files",
    operation_id = "listTitleFiles",
    tag = "Library files",
    params(("id", description = "Id of the title")),
    responses(
        (status = 200, description = "The files", body = Vec<MediaFile>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn title_files(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Vec<MediaFile>> {
    core.library().get_title(id).await?;
    Ok(Json(core.files().of_title(id).await?))
}

/// One media file.
#[utoipa::path(
    get,
    path = "/file/{id}",
    operation_id = "getMediaFile",
    tag = "Library files",
    params(("id", description = "Id of the media file")),
    responses(
        (status = 200, description = "The file", body = MediaFile),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_file(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<MediaFile> {
    Ok(Json(core.files().get(id).await?))
}

/// Deletes a media file from disk (into the recycle bin when one is set) and from the
/// library.
#[utoipa::path(
    delete,
    path = "/file/{id}",
    operation_id = "deleteMediaFile",
    tag = "Library files",
    params(("id", description = "Id of the media file")),
    responses(
        (status = 204, description = "The file is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_file(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    pipeline(&core)?.delete_file(id, DeleteReason::Manual).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Which files of a title the naming settings would rename, and to what.
#[utoipa::path(
    get,
    path = "/title/{id}/rename",
    operation_id = "previewRename",
    tag = "Library files",
    params(("id", description = "Id of the title")),
    responses(
        (status = 200, description = "The files whose name would change", body = Vec<RenamePreview>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn rename_preview(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Vec<RenamePreview>> {
    Ok(Json(pipeline(&core)?.rename_preview(id, None).await?))
}

#[derive(Debug, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RenameInput {
    /// The files to rename; every file of the title when empty.
    #[serde(default)]
    pub file_ids: Vec<i64>,
}

/// Renames files of a title as the naming settings say.
#[utoipa::path(
    post,
    path = "/title/{id}/rename",
    operation_id = "renameFiles",
    tag = "Library files",
    params(("id", description = "Id of the title")),
    request_body = RenameInput,
    responses(
        (status = 200, description = "How many files were renamed", body = usize),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn rename_files(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<RenameInput>,
) -> ApiResult<usize> {
    Ok(Json(pipeline(&core)?.rename_files(id, &input.file_ids).await?))
}

/// Reads a title's folders again: new files are taken in, missing ones forgotten.
#[utoipa::path(
    post,
    path = "/title/{id}/rescan",
    operation_id = "rescanTitle",
    tag = "Library files",
    params(("id", description = "Id of the title")),
    responses(
        (status = 200, description = "What was found, by version", body = Vec<ScanResult>),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn rescan(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Vec<ScanResult>> {
    Ok(Json(pipeline(&core)?.rescan_title(id).await?))
}

/// The statistics of every title of a media type: files, size on disk, release groups.
#[utoipa::path(
    get,
    path = "/stats/{mediaType}",
    operation_id = "titleStats",
    tag = "Library files",
    params(("mediaType", description = "Id of the media type")),
    responses(
        (status = 200, description = "The statistics, one entry per title with files", body = Vec<TitleStats>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn stats(State(core): State<Core>, Path(media_type): Path<String>) -> ApiResult<Vec<TitleStats>> {
    if core.media_types().get(&media_type).is_none() {
        return Err(ApiError::not_found(format!("there is no media type {media_type}")));
    }
    let ids = core.library().title_ids(&media_type).await?;
    let mut stats: Vec<TitleStats> = core.files().stats(&ids).await?.into_values().collect();
    stats.sort_by_key(|s| s.title_id);
    Ok(Json(stats))
}

/// The files of a folder or a download, each with the title it is likely of and what would
/// keep it from being imported.
#[utoipa::path(
    get,
    path = "/manualimport",
    operation_id = "manualImportCandidates",
    tag = "Library files",
    params(ManualImportQuery),
    responses(
        (status = 200, description = "The files found", body = Vec<ManualImportItem>),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn manual_candidates(
    State(core): State<Core>,
    Query(query): Query<ManualImportQuery>,
) -> ApiResult<Vec<ManualImportItem>> {
    Ok(Json(pipeline(&core)?.manual_candidates(&query).await?))
}

/// Imports files by hand, as chosen on the manual import screen.
#[utoipa::path(
    post,
    path = "/manualimport",
    operation_id = "manualImport",
    tag = "Library files",
    request_body = ManualImport,
    responses(
        (status = 200, description = "What became of each file", body = Vec<ImportResult>),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn manual_import(
    State(core): State<Core>,
    Body(request): Body<ManualImport>,
) -> ApiResult<Vec<ImportResult>> {
    Ok(Json(pipeline(&core)?.manual_import(request).await?))
}

/// Titles or items that are monitored, available and have no file.
#[utoipa::path(
    get,
    path = "/wanted/missing",
    operation_id = "wantedMissing",
    tag = "Library files",
    params(WantedQuery),
    responses(
        (status = 200, description = "One page", body = WantedPage),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn missing(
    State(core): State<Core>,
    Query(query): Query<WantedQuery>,
) -> ApiResult<Page<WantedEntry>> {
    Ok(Json(pipeline(&core)?.missing(&query).await?))
}

/// Titles or items whose files have not reached the cutoff of their quality profile.
#[utoipa::path(
    get,
    path = "/wanted/cutoff",
    operation_id = "wantedCutoffUnmet",
    tag = "Library files",
    params(WantedQuery),
    responses(
        (status = 200, description = "One page", body = WantedPage),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn cutoff_unmet(
    State(core): State<Core>,
    Query(query): Query<WantedQuery>,
) -> ApiResult<Page<WantedEntry>> {
    Ok(Json(pipeline(&core)?.cutoff_unmet(&query).await?))
}

/// What comes out between two days, for every media type with release dates.
#[utoipa::path(
    get,
    path = "/calendar",
    operation_id = "calendar",
    tag = "Library files",
    params(CalendarQuery),
    responses(
        (status = 200, description = "The entries, by date", body = Vec<CalendarEntry>),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn calendar(
    State(core): State<Core>,
    Query(query): Query<CalendarQuery>,
) -> ApiResult<Vec<CalendarEntry>> {
    Ok(Json(pipeline(&core)?.calendar(&query).await?))
}

/// The bytes of an iCalendar feed.
#[derive(Debug, utoipa::ToSchema)]
#[schema(value_type = String)]
pub struct CalendarFeed(pub String);

/// The calendar as an iCalendar feed, for calendar applications.
#[utoipa::path(
    get,
    path = "/calendar/feed.ics",
    operation_id = "calendarFeed",
    tag = "Library files",
    params(CalendarQuery),
    responses(
        (status = 200, description = "The feed", body = CalendarFeed, content_type = "text/calendar"),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn calendar_feed(
    State(core): State<Core>,
    Query(query): Query<CalendarQuery>,
) -> Result<Response, ApiError> {
    let feed = pipeline(&core)?.calendar_feed(&query).await?;
    Ok(([(header::CONTENT_TYPE, "text/calendar; charset=utf-8")], feed).into_response())
}
