//! What series have besides what every title has: refreshing from their providers,
//! deleting with their files, the series type, the series editor and the season pass,
//! episode monitoring, scene numbering, figures, and taking in folders already on disk.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::Trigger;
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_tv::data::SeriesType;
use mediarr_tv::scene::{SceneName, SceneOverride};
use mediarr_tv::service::{
    DeleteOptions, EditorChange, EpisodeRefresh, ImportCandidate, ImportExisting, MonitorType, SeasonPass,
    SeriesService,
};
use mediarr_tv::stats::SeriesStatistics;

use super::library::LargeBody;
use super::{ApiError, ApiResult, Body, Path, Query, answers};

pub(crate) fn series(core: &Core) -> Result<Arc<SeriesService>, ApiError> {
    core.service::<SeriesService>()
        .ok_or_else(|| ApiError::not_found("series are not part of this installation"))
}

/// Reads a series from its providers again, with its seasons and episodes, and rescans its
/// folder when the media management settings say so.
#[utoipa::path(
    post,
    path = "/series/{id}/refresh",
    operation_id = "refreshSeries",
    tag = "Series",
    params(("id", description = "Id of the series' title")),
    responses(
        (status = 200, description = "The series as it is now", body = Title),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn refresh(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Title> {
    Ok(Json(series(&core)?.refresh(id, Trigger::Manual).await?))
}

/// Deletes a series from the library, with its folders if asked, and keeps lists from adding
/// it again if asked.
#[utoipa::path(
    delete,
    path = "/series/{id}",
    operation_id = "deleteSeries",
    tag = "Series",
    params(("id", description = "Id of the series' title"), DeleteOptions),
    responses(
        (status = 204, description = "The series is gone"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(options): Query<DeleteOptions>,
) -> Result<StatusCode, ApiError> {
    series(&core)?.delete(id, &options).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The figures of each version of a series: episodes, files, size, next and last airing,
/// and the same for each season.
#[utoipa::path(
    get,
    path = "/series/{id}/statistics",
    operation_id = "seriesStatistics",
    tag = "Series",
    params(("id", description = "Id of the series' title")),
    responses(
        (status = 200, description = "The figures, one per version", body = Vec<SeriesStatistics>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn statistics(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Vec<SeriesStatistics>> {
    let service = series(&core)?;
    service.detail(id).await?;
    Ok(Json(mediarr_tv::stats::of(&core, id).await?))
}

/// The figures of every series of the library.
#[utoipa::path(
    get,
    path = "/series/statistics",
    operation_id = "allSeriesStatistics",
    tag = "Series",
    responses(
        (status = 200, description = "The figures, one per version of each series", body = Vec<SeriesStatistics>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn all_statistics(State(core): State<Core>) -> ApiResult<Vec<SeriesStatistics>> {
    series(&core)?;
    let mut out = Vec::new();
    for id in core.library().title_ids(mediarr_tv::MEDIA_TYPE).await? {
        out.extend(mediarr_tv::stats::of(&core, id).await?);
    }
    Ok(Json(out))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeriesTypeChange {
    pub series_type: SeriesType,
}

/// Sets how a series numbers its episodes: standard, daily or anime.
#[utoipa::path(
    put,
    path = "/series/{id}/type",
    operation_id = "setSeriesType",
    tag = "Series",
    params(("id", description = "Id of the series' title")),
    request_body = SeriesTypeChange,
    responses(
        (status = 200, description = "The series as it is now", body = Title),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_type(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<SeriesTypeChange>,
) -> ApiResult<Title> {
    let service = series(&core)?;
    service.set_series_type(id, change.series_type).await?;
    Ok(Json(service.detail(id).await?.title))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SeriesMonitorChange {
    /// The version whose monitoring changes; every version when left out.
    #[serde(default)]
    pub version_id: Option<i64>,
    pub monitor: MonitorType,
}

/// Sets which episodes of a series are monitored by one of the monitoring options: all,
/// future, missing, existing, recent, pilot, first season, last season, specials or none.
#[utoipa::path(
    put,
    path = "/series/{id}/monitor",
    operation_id = "monitorSeries",
    tag = "Series",
    params(("id", description = "Id of the series' title")),
    request_body = SeriesMonitorChange,
    responses(
        (status = 200, description = "The series as it is now", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn monitor(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<SeriesMonitorChange>,
) -> ApiResult<TitleDetail> {
    let service = series(&core)?;
    let detail = service.detail(id).await?;
    for version in detail.title.versions.iter().filter(|v| change.version_id.is_none_or(|id| id == v.id)) {
        service.apply_monitoring(id, version.id, change.monitor).await?;
    }
    Ok(Json(service.detail(id).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct EpisodeMonitorChange {
    pub episode_ids: Vec<i64>,
    #[serde(default)]
    pub version_id: Option<i64>,
    pub monitored: bool,
}

/// Monitors episodes of a series, or stops monitoring them.
#[utoipa::path(
    put,
    path = "/series/{id}/episodes/monitor",
    operation_id = "monitorEpisodes",
    tag = "Series",
    params(("id", description = "Id of the series' title")),
    request_body = EpisodeMonitorChange,
    responses(
        (status = 200, description = "The series as it is now", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn monitor_episodes(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<EpisodeMonitorChange>,
) -> ApiResult<TitleDetail> {
    let service = series(&core)?;
    service.set_episodes_monitored(id, change.version_id, &change.episode_ids, change.monitored).await?;
    Ok(Json(service.detail(id).await?))
}

/// The names the scene and AniDB give a series, which releases are searched and matched by.
#[utoipa::path(
    get,
    path = "/series/{id}/scenenames",
    operation_id = "seriesSceneNames",
    tag = "Series",
    params(("id", description = "Id of the series' title")),
    responses(
        (status = 200, description = "The names", body = Vec<SceneName>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn scene_names(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Vec<SceneName>> {
    let detail = series(&core)?.detail(id).await?;
    Ok(Json(mediarr_tv::scene::names(&detail.title)))
}

/// Sets the scene numbers of an episode by hand; all left out takes them back to what
/// TheXEM says.
#[utoipa::path(
    put,
    path = "/series/{id}/episodes/{episodeId}/scene",
    operation_id = "setSceneNumbering",
    tag = "Series",
    params(("id", description = "Id of the series' title"), ("episodeId", description = "Id of the episode")),
    request_body = SceneOverride,
    responses(
        (status = 200, description = "The series as it is now", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_scene(
    State(core): State<Core>,
    Path((id, episode)): Path<(i64, i64)>,
    Body(numbers): Body<SceneOverride>,
) -> ApiResult<TitleDetail> {
    let service = series(&core)?;
    mediarr_tv::scene::set_override(&core, id, episode, &numbers).await?;
    Ok(Json(service.detail(id).await?))
}

/// Reads the episodes of a series from its providers again, without the rest of a refresh.
#[utoipa::path(
    post,
    path = "/series/{id}/episodes/refresh",
    operation_id = "refreshEpisodes",
    tag = "Series",
    params(("id", description = "Id of the series' title")),
    responses(
        (status = 200, description = "What changed", body = EpisodeRefresh),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn refresh_episodes(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<EpisodeRefresh> {
    let service = series(&core)?;
    let detail = service.detail(id).await?;
    let (source, key) = ["tvdb", "tmdb", "tvmaze"]
        .iter()
        .find_map(|s| detail.title.links.get(*s).map(|v| (*s, v.clone())))
        .ok_or_else(|| ApiError::invalid("the series has no id at a provider"))?;
    let fetched = service.fetch(source, &key, mediarr_metadata::fetch::Mode::Refresh).await?;
    let kind = SeriesType::of(&detail.title);
    Ok(Json(service.refresh_episodes(id, &fetched, kind).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = SeriesEditorDelete)]
pub struct EditorDelete {
    pub title_ids: Vec<i64>,
    #[serde(default)]
    pub delete_files: bool,
    #[serde(default)]
    pub add_import_exclusion: bool,
}

/// Changes many series at once: monitoring, new seasons, profile, series type, season
/// folders, root folder, tags.
#[utoipa::path(
    put,
    path = "/series/editor",
    operation_id = "editSeries",
    tag = "Series",
    request_body = EditorChange,
    responses(
        (status = 200, description = "The series as they are now", body = Vec<Title>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn edit(State(core): State<Core>, Body(change): Body<EditorChange>) -> ApiResult<Vec<Title>> {
    Ok(Json(series(&core)?.edit(change).await?))
}

/// Deletes many series at once.
#[utoipa::path(
    delete,
    path = "/series/editor",
    operation_id = "deleteManySeries",
    tag = "Series",
    request_body = EditorDelete,
    responses(
        (status = 204, description = "The series are gone"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn delete_many(
    State(core): State<Core>,
    Body(input): Body<EditorDelete>,
) -> Result<StatusCode, ApiError> {
    let service = series(&core)?;
    let options =
        DeleteOptions { delete_files: input.delete_files, add_import_exclusion: input.add_import_exclusion };
    for id in input.title_ids {
        service.delete(id, &options).await?;
    }
    Ok(StatusCode::NO_CONTENT)
}

/// The season pass: seasons monitored or not in many series at once, or a monitoring option
/// applied to them.
#[utoipa::path(
    post,
    path = "/seasonpass",
    operation_id = "seasonPass",
    tag = "Series",
    request_body = SeasonPass,
    responses(
        (status = 200, description = "The series as they are now", body = Vec<Title>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn season_pass(State(core): State<Core>, Body(pass): Body<SeasonPass>) -> ApiResult<Vec<Title>> {
    Ok(Json(series(&core)?.season_pass(pass).await?))
}

/// The folders of a root folder that no series uses, each with the series its name fits.
#[utoipa::path(
    get,
    path = "/series/import/{rootFolderId}",
    operation_id = "seriesImportCandidates",
    tag = "Series",
    params(("rootFolderId", description = "Id of the root folder")),
    responses(
        (status = 200, description = "The folders", body = Vec<ImportCandidate>),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn import_candidates(
    State(core): State<Core>,
    Path(root): Path<i64>,
) -> ApiResult<Vec<ImportCandidate>> {
    Ok(Json(series(&core)?.import_candidates(root).await?))
}

/// Takes in folders already on disk as series of the library.
#[utoipa::path(
    post,
    path = "/series/import",
    operation_id = "importExistingSeries",
    tag = "Series",
    request_body = Vec<ImportExisting>,
    responses(
        (status = 201, description = "The series added", body = Vec<TitleDetail>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn import_existing(
    State(core): State<Core>,
    LargeBody(folders): LargeBody<Vec<ImportExisting>>,
) -> Result<(StatusCode, Json<Vec<TitleDetail>>), ApiError> {
    Ok((StatusCode::CREATED, Json(series(&core)?.import_existing(folders).await?)))
}
