//! The files of the library and what is done with them, for every media type: media files,
//! renaming, rescans, manual import, what is wanted, the calendar and the statistics of
//! titles; and adding a title from what a metadata provider knows of it.

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{Days, NaiveDate};
use mediarr_core::Core;
use mediarr_core::announce::DeleteReason;
use mediarr_core::files::{MediaFile, TitleStats};
use mediarr_core::media::library::{AddFromSource, Title, TitleDetail};
use mediarr_core::paging::Page;
use mediarr_import::Pipeline;
use mediarr_import::manual::{ManualImport, ManualImportItem, ManualImportQuery};
use mediarr_import::organize::RenamePreview;
use mediarr_import::pipeline::ImportResult;
use mediarr_import::scan::ScanResult;
use mediarr_import::views::{CalendarEntry, CalendarQuery, WantedEntry, WantedQuery};
use mediarr_releases::custom_formats::FileFormats;
use mediarr_releases::profiles::QualityProfile;
use mediarr_releases::service::Releases;
use serde::Deserialize;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use super::library::LargeBody;
use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// A page of wanted entries, under one name for the description.
type WantedPage = Page<WantedEntry>;

fn pipeline(core: &Core) -> Result<Arc<Pipeline>, ApiError> {
    core.service::<Pipeline>().ok_or_else(|| {
        ApiError::from(mediarr_core::Error::Internal("the import pipeline is not running".into()))
    })
}

fn releases(core: &Core) -> Result<Arc<Releases>, ApiError> {
    core.service::<Releases>().ok_or_else(|| {
        ApiError::from(mediarr_core::Error::Internal("the release pipeline is not running".into()))
    })
}

/// The files with the custom formats they match now, and what these score now in the quality
/// profile of the file's version. What was noted when a file was imported is out of date as
/// soon as a format, a score or a detail of the file changes.
async fn with_formats(core: &Core, mut files: Vec<MediaFile>) -> Result<Vec<MediaFile>, ApiError> {
    let ids: HashSet<i64> = files.iter().map(|file| file.title_id).collect();
    let titles = core.library().titles(&ids.into_iter().collect::<Vec<_>>()).await?;
    let mut known: HashMap<String, (FileFormats, Vec<QualityProfile>)> = HashMap::new();
    for title in &titles {
        if !known.contains_key(&title.media_type) {
            let formats = FileFormats::load(core, &title.media_type).await?;
            let profiles = releases(core)?.quality_profiles(&title.media_type).await?;
            known.insert(title.media_type.clone(), (formats, profiles));
        }
    }
    // A series can have thousands of files, and the patterns of every format run on each.
    tokio::task::spawn_blocking(move || {
        let titles: HashMap<i64, Title> = titles.into_iter().map(|title| (title.id, title)).collect();
        for file in &mut files {
            // The title was removed just now: what was noted of the file is all there is.
            let Some(title) = titles.get(&file.title_id) else { continue };
            let Some((formats, profiles)) = known.get(&title.media_type) else { continue };
            let version = title.versions.iter().find(|version| version.id == file.version_id);
            // A version without a profile is held to the first one, as in a search.
            let profile = match version.and_then(|version| version.profile_id) {
                Some(id) => profiles.iter().find(|profile| profile.id == id),
                None => profiles.first(),
            };
            file.custom_formats = formats.ids(file, title);
            file.custom_format_score =
                profile.map_or(0, |profile| profile.format_score(&file.custom_formats));
        }
        files
    })
    .await
    .map_err(|error| ApiError::internal(format!("the custom formats of the files: {error}")))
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
        super::metadata::Unavailable,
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
    Ok(Json(with_formats(&core, core.files().of_title(id).await?).await?))
}

/// The files beside the media files of a title: subtitles, metadata files and other extras
/// (upstream's `/extrafile`).
#[utoipa::path(
    get,
    path = "/title/{id}/extras",
    operation_id = "listTitleExtraFiles",
    tag = "Library files",
    params(("id", description = "Id of the title")),
    responses(
        (status = 200, description = "The files", body = Vec<mediarr_core::files::ExtraFile>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn title_extras(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> ApiResult<Vec<mediarr_core::files::ExtraFile>> {
    core.library().get_title(id).await?;
    Ok(Json(core.files().extras_of_title(id).await?))
}

/// One item of a title (an episode, an album or a track), as the calendar and the wanted
/// lists name it by id.
#[utoipa::path(
    get,
    path = "/item/{id}",
    operation_id = "getItem",
    tag = "Library files",
    params(("id", description = "Id of the item")),
    responses(
        (status = 200, description = "The item", body = mediarr_core::media::library::Item),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_item(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> ApiResult<mediarr_core::media::library::Item> {
    let not_found = || ApiError::from(mediarr_core::Error::not_found(format!("item {id}")));
    let (_, title_id, _) =
        core.library().titles_of_items(&[id]).await?.into_iter().next().ok_or_else(not_found)?;
    let detail = core.library().get_title(title_id).await?;
    detail.items.into_iter().find(|item| item.id == id).map(Json).ok_or_else(not_found)
}

fn not_there(id: i64) -> ApiError {
    mediarr_core::Error::not_found(format!("media file {id}")).into()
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
    let files = with_formats(&core, vec![core.files().get(id).await?]).await?;
    files.into_iter().next().map(Json).ok_or_else(|| not_there(id))
}

/// What is changed of recorded media files; what is left out stays as it is. Nothing on
/// disk is touched.
#[derive(Debug, Clone, Default, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaFileChange {
    /// The quality's id in the media type's catalog (`/release/catalog`).
    #[serde(default)]
    pub quality: Option<i32>,
    /// The revision: 2 for a proper, more for later ones.
    #[serde(default)]
    pub revision: Option<i32>,
    /// Language names from the catalog, such as `English`.
    #[serde(default)]
    pub languages: Option<Vec<String>>,
    /// Empty clears it.
    #[serde(default)]
    pub release_group: Option<String>,
    /// Empty clears it.
    #[serde(default)]
    pub edition: Option<String>,
    /// Empty clears it.
    #[serde(default)]
    pub scene_name: Option<String>,
    #[serde(default)]
    pub indexer_flags: Option<Vec<String>>,
}

/// A change to several media files.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaFileBulkChange {
    pub ids: Vec<i64>,
    #[serde(flatten)]
    pub change: MediaFileChange,
}

/// Ids of media files.
#[derive(Debug, Clone, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaFileIds {
    pub ids: Vec<i64>,
}

/// The files with the change applied, checked against the catalogs of their media types.
async fn changed_files(
    core: &Core,
    ids: &[i64],
    change: &MediaFileChange,
) -> Result<Vec<(i64, mediarr_core::files::NewMediaFile)>, ApiError> {
    use mediarr_releases::language::Language;
    use mediarr_releases::quality::{Revision, StoredQuality};
    let releases = releases(core)?;
    let text = |value: &Option<String>, current: &Option<String>| match value {
        Some(v) if v.trim().is_empty() => None,
        Some(v) => Some(v.trim().to_string()),
        None => current.clone(),
    };
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        let file = core.files().get(*id).await?;
        let media_type = core.library().get_title(file.title_id).await?.title.media_type;
        let kind = releases.kind_of(&media_type)?;
        let mut new = mediarr_core::files::MediaFiles::as_new(&file);
        if change.quality.is_some() || change.revision.is_some() {
            let stored: StoredQuality = serde_json::from_value(file.quality.clone())
                .unwrap_or(StoredQuality { quality: 0, revision: Revision::default() });
            let quality_id = change.quality.unwrap_or(stored.quality);
            let quality = mediarr_releases::quality::find(kind, quality_id).ok_or_else(|| {
                ApiError::from(mediarr_core::Error::invalid(format!(
                    "there is no quality {quality_id} for {media_type}"
                )))
            })?;
            let mut revision = stored.revision;
            if let Some(version) = change.revision {
                if !(1..=10).contains(&version) {
                    return Err(mediarr_core::Error::invalid("the revision is 1 to 10").into());
                }
                revision.version = version;
            }
            let quality_value = StoredQuality { quality: quality_id, revision };
            new.quality = serde_json::to_value(quality_value)
                .map_err(|e| ApiError::from(mediarr_core::Error::Internal(e.to_string())))?;
            new.quality_name = quality.name.to_string();
        }
        if let Some(languages) = &change.languages {
            let mut names = Vec::new();
            for name in languages {
                let language = Language::by_name(name.trim()).ok_or_else(|| {
                    ApiError::from(mediarr_core::Error::invalid(format!("there is no language named {name}")))
                })?;
                names.push(language.name().to_string());
            }
            new.languages = names;
        }
        new.release_group = text(&change.release_group, &new.release_group);
        new.edition = text(&change.edition, &new.edition);
        new.scene_name = text(&change.scene_name, &new.scene_name);
        if let Some(flags) = &change.indexer_flags {
            new.indexer_flags =
                flags.iter().map(|f| f.trim().to_string()).filter(|f| !f.is_empty()).collect();
        }
        out.push((*id, new));
    }
    Ok(out)
}

/// Changes what is recorded of a media file: its quality, languages, release group,
/// edition, scene name or indexer flags.
#[utoipa::path(
    put,
    path = "/file/{id}",
    operation_id = "updateMediaFile",
    tag = "Library files",
    params(("id", description = "Id of the media file")),
    request_body = MediaFileChange,
    responses(
        (status = 200, description = "The file", body = MediaFile),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_file(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<MediaFileChange>,
) -> ApiResult<MediaFile> {
    let changes = changed_files(&core, &[id], &change).await?;
    let files = with_formats(&core, core.files().update_many(changes).await?).await?;
    files.into_iter().next().map(Json).ok_or_else(|| not_there(id))
}

/// Changes several media files at once (upstream's file editor): all of them or none.
#[utoipa::path(
    put,
    path = "/file/bulk",
    operation_id = "updateMediaFiles",
    tag = "Library files",
    request_body = MediaFileBulkChange,
    responses(
        (status = 200, description = "The files", body = [MediaFile]),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_files(
    State(core): State<Core>,
    Body(change): Body<MediaFileBulkChange>,
) -> ApiResult<Vec<MediaFile>> {
    let changes = changed_files(&core, &change.ids, &change.change).await?;
    Ok(Json(with_formats(&core, core.files().update_many(changes).await?).await?))
}

/// Deletes several media files from disk (into the recycle bin when one is set) and from
/// the library, each as `DELETE /file/{id}` would.
#[utoipa::path(
    delete,
    path = "/file/bulk",
    operation_id = "deleteMediaFiles",
    tag = "Library files",
    request_body = MediaFileIds,
    responses(
        (status = 204, description = "The files are gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Invalid,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn delete_files(
    State(core): State<Core>,
    Body(ids): Body<MediaFileIds>,
) -> Result<StatusCode, ApiError> {
    let pipeline = pipeline(&core)?;
    for id in &ids.ids {
        core.files().get(*id).await?;
    }
    for id in ids.ids {
        pipeline.delete_file(id, DeleteReason::Manual).await?;
    }
    Ok(StatusCode::NO_CONTENT)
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
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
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
    LargeBody(request): LargeBody<ManualImport>,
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

/// How far around today the feed reaches. A calendar application asks with the same address
/// for good, so what it is given moves with the day.
#[derive(Debug, Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct FeedSpan {
    /// Days before today.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub past_days: u64,
    /// Days after today.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub future_days: u64,
}

impl Default for FeedSpan {
    fn default() -> Self {
        Self { past_days: 7, future_days: 28 }
    }
}

/// The first and last day of a feed asked for on `today`.
fn feed_days(span: &FeedSpan, today: NaiveDate) -> (String, String) {
    // A calendar covers at most a year, so neither side is ever longer.
    let days = |count: u64| Days::new(count.min(366));
    let first = today.checked_sub_days(days(span.past_days)).unwrap_or(today);
    let last = today.checked_add_days(days(span.future_days)).unwrap_or(today);
    (first.to_string(), last.to_string())
}

/// The calendar as an iCalendar feed, for calendar applications.
///
/// Without `start` and `end` it holds the last 7 and the next 28 days, or what `pastDays`
/// and `futureDays` say.
#[utoipa::path(
    get,
    path = "/calendar/feed.ics",
    operation_id = "calendarFeed",
    tag = "Library files",
    params(CalendarQuery, FeedSpan),
    responses(
        (status = 200, description = "The feed", body = CalendarFeed, content_type = "text/calendar"),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn calendar_feed(
    State(core): State<Core>,
    Query(mut query): Query<CalendarQuery>,
    Query(span): Query<FeedSpan>,
) -> Result<Response, ApiError> {
    if query.start.is_none() && query.end.is_none() {
        let (first, last) = feed_days(&span, chrono::Utc::now().date_naive());
        (query.start, query.end) = (Some(first), Some(last));
    }
    let feed = pipeline(&core)?.calendar_feed(&query).await?;
    Ok(([(header::CONTENT_TYPE, "text/calendar; charset=utf-8")], feed).into_response())
}
