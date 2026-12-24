//! What artists have besides what every title has: refreshing from MusicBrainz, deleting
//! with their files, the monitoring options, the artist and album editors, albums added on
//! their own, metadata profiles, figures, the tags inside audio files (retag), and taking in
//! folders already on disk.

use std::collections::HashMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::Trigger;
use mediarr_core::media::library::{Item, Title, TitleDetail};
use mediarr_music::profiles::{MetadataProfile, MetadataProfileInput, MetadataProfiles};
use mediarr_music::retag::RetagPreview;
use mediarr_music::service::{
    AddAlbum, AlbumChange, AlbumStudio, AlbumsMonitored, ArtistService, DeleteOptions, EditorChange,
    ImportCandidate, ImportExisting, MonitorType,
};
use mediarr_music::stats::ArtistStatistics;
use mediarr_music::tags::FileTags;

use super::library::{
    Bulk, ImportFoldersQuery, LargeBody, StatisticsQuery, statistics_of, titles_named, titles_to_change,
};
use super::{ApiError, ApiResult, Body, Path, Query, answers};

pub(crate) fn artists(core: &Core) -> Result<Arc<ArtistService>, ApiError> {
    core.service::<ArtistService>()
        .ok_or_else(|| ApiError::not_found("music is not part of this installation"))
}

/// Reads an artist from MusicBrainz again with its albums, and every album with its
/// releases and tracks; rescans its folder when the media management settings say so.
#[utoipa::path(
    post,
    path = "/artist/{id}/refresh",
    operation_id = "refreshArtist",
    tag = "Music",
    params(("id", description = "Id of the artist's title")),
    responses(
        (status = 200, description = "The artist as it is now", body = Title),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        super::metadata::Unavailable,
        answers::Internal
    )
)]
pub async fn refresh(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Title> {
    Ok(Json(artists(&core)?.refresh(id, Trigger::Manual, true).await?))
}

/// Deletes an artist from the library, with its folders if asked, and keeps lists from
/// adding it again if asked.
#[utoipa::path(
    delete,
    path = "/artist/{id}",
    operation_id = "deleteArtist",
    tag = "Music",
    params(("id", description = "Id of the artist's title"), DeleteOptions),
    responses(
        (status = 204, description = "The artist is gone"),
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
    artists(&core)?.delete(id, &options).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The figures of each version of an artist: tracks, files, size, the next and the last
/// album, and the same for each album.
#[utoipa::path(
    get,
    path = "/artist/{id}/statistics",
    operation_id = "artistStatistics",
    tag = "Music",
    params(("id", description = "Id of the artist's title")),
    responses(
        (status = 200, description = "The figures, one per version", body = Vec<ArtistStatistics>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn statistics(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Vec<ArtistStatistics>> {
    artists(&core)?.detail(id).await?;
    Ok(Json(mediarr_music::stats::of(&core, id).await?))
}

/// The figures of every artist of the library, or of a page of them.
///
/// With `pageSize` the artists are taken in the order of their ids, that many to a page; a
/// page past the last is empty.
#[utoipa::path(
    get,
    path = "/artist/statistics",
    operation_id = "allArtistStatistics",
    tag = "Music",
    params(StatisticsQuery),
    responses(
        (status = 200, description = "The figures, one per version of each artist", body = Vec<ArtistStatistics>),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn all_statistics(
    State(core): State<Core>,
    Query(query): Query<StatisticsQuery>,
) -> ApiResult<Vec<ArtistStatistics>> {
    artists(&core)?;
    Ok(Json(statistics_of(&core, mediarr_music::MEDIA_TYPE, &query, mediarr_music::stats::of_title).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtistMonitorChange {
    /// The version whose monitoring changes; every version when left out.
    #[serde(default)]
    pub version_id: Option<i64>,
    pub monitor: MonitorType,
    /// MusicBrainz ids of albums to monitor in place of the option.
    #[serde(default)]
    pub albums_to_monitor: Vec<String>,
}

/// Sets which albums of an artist are monitored by one of the monitoring options: all,
/// future, missing, existing, first, latest or none.
#[utoipa::path(
    put,
    path = "/artist/{id}/monitor",
    operation_id = "monitorArtist",
    tag = "Music",
    params(("id", description = "Id of the artist's title")),
    request_body = ArtistMonitorChange,
    responses(
        (status = 200, description = "The artist as it is now", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn monitor(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<ArtistMonitorChange>,
) -> ApiResult<TitleDetail> {
    let service = artists(&core)?;
    core.events().allow_change()?;
    let detail = service.detail(id).await?;
    for version in detail.title.versions.iter().filter(|v| change.version_id.is_none_or(|id| id == v.id)) {
        service.apply_monitoring(id, version.id, change.monitor, &change.albums_to_monitor).await?;
    }
    Ok(Json(service.detail(id).await?))
}

/// The album studio: albums monitored or not in many artists at once, or a monitoring
/// option and the monitoring of new albums applied to them.
#[utoipa::path(
    post,
    path = "/albumstudio",
    operation_id = "albumStudio",
    tag = "Music",
    request_body = AlbumStudio,
    responses(
        (status = 200, description = "The artists as they are now", body = Vec<Title>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn album_studio(
    State(core): State<Core>,
    Body(mut studio): Body<AlbumStudio>,
) -> ApiResult<Vec<Title>> {
    let service = artists(&core)?;
    let entries = std::mem::take(&mut studio.artists);
    let ids: Vec<i64> = entries.iter().map(|entry| entry.title_id).collect();
    let names: HashMap<i64, String> =
        titles_to_change(&core, mediarr_music::MEDIA_TYPE, &ids, None, None).await?.into_iter().collect();
    let total = entries.len();
    let mut changes = Bulk::new(&core);
    let mut changed = Vec::new();
    for entry in entries {
        if changes.give_up() {
            break;
        }
        let name = names.get(&entry.title_id).cloned().unwrap_or_default();
        let mut one = studio.clone();
        one.artists = vec![entry];
        changed.extend(changes.keep(name, service.album_studio(one).await).into_iter().flatten());
    }
    changes.finish("Changed", total)?;
    Ok(Json(changed))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ArtistEditorDelete {
    pub title_ids: Vec<i64>,
    #[serde(default)]
    pub delete_files: bool,
    #[serde(default)]
    pub add_import_exclusion: bool,
}

/// Changes many artists at once: monitoring, new albums, quality and metadata profile,
/// root folder, tags.
///
/// Nothing is changed when one of the ids is not there. A title that cannot be changed does not
/// keep the others; the answer then names it and says how many were changed.
///
/// With `moveFiles` and another root folder, the answer comes once the rest is saved. The command
/// `BulkMoveArtist` then moves the files, and each version has its new folder when its files are there.
#[utoipa::path(
    put,
    path = "/artist/editor",
    operation_id = "editArtists",
    tag = "Music",
    request_body = EditorChange,
    responses(
        (status = 200, description = "The artists as they are now", body = Vec<Title>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn edit(State(core): State<Core>, Body(mut change): Body<EditorChange>) -> ApiResult<Vec<Title>> {
    let service = artists(&core)?;
    let ids = std::mem::take(&mut change.title_ids);
    let titles = titles_to_change(
        &core,
        mediarr_music::MEDIA_TYPE,
        &ids,
        change.tags.as_deref(),
        change.apply_tags.as_deref(),
    )
    .await?;
    let total = titles.len();
    let mut changes = Bulk::new(&core);
    let mut changed = Vec::new();
    for (id, name) in titles {
        if changes.give_up() {
            break;
        }
        let one = EditorChange { title_ids: vec![id], ..change.clone() };
        changed.extend(changes.keep(name, service.edit(one).await).into_iter().flatten());
    }
    changes.finish("Changed", total)?;
    Ok(Json(changed))
}

/// Deletes many artists at once.
///
/// One that cannot be deleted does not keep the others; the answer then names it and says how
/// many were removed. Ids that no title has any more are passed over.
#[utoipa::path(
    delete,
    path = "/artist/editor",
    operation_id = "deleteManyArtists",
    tag = "Music",
    request_body = ArtistEditorDelete,
    responses(
        (status = 204, description = "The artists are gone"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn delete_many(
    State(core): State<Core>,
    Body(input): Body<ArtistEditorDelete>,
) -> Result<StatusCode, ApiError> {
    let service = artists(&core)?;
    let options =
        DeleteOptions { delete_files: input.delete_files, add_import_exclusion: input.add_import_exclusion };
    // An id that no title has any more is one that is already removed.
    let there: Vec<(i64, String)> = titles_named(&core, mediarr_music::MEDIA_TYPE, &input.title_ids)
        .await?
        .into_iter()
        .filter_map(|(id, name)| Some((id, name?)))
        .collect();
    let total = there.len();
    let mut removals = Bulk::new(&core);
    for (id, name) in there {
        if removals.give_up() {
            break;
        }
        removals.keep(name, service.delete(id, &options).await);
    }
    removals.finish("Removed", total)?;
    Ok(StatusCode::NO_CONTENT)
}

/// The folders of a root folder that no artist uses, each with the artists its name fits.
#[utoipa::path(
    get,
    path = "/artist/import/{rootFolderId}",
    operation_id = "artistImportCandidates",
    tag = "Music",
    params(("rootFolderId", description = "Id of the root folder"), ImportFoldersQuery),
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
    Query(query): Query<ImportFoldersQuery>,
) -> ApiResult<Vec<ImportCandidate>> {
    let service = artists(&core)?;
    Ok(Json(match query.folder {
        Some(name) => service.look_up_folders(root, &[name]).await?,
        None if query.look_up => service.import_candidates(root).await?,
        None => service.unmapped_folders(root).await?,
    }))
}

/// Takes in folders already on disk as artists of the library.
///
/// A folder that cannot be taken in does not keep the others; the answer then names it and says
/// how many were added. When three fail because a metadata provider cannot be reached, the rest
/// are not tried, and the answer says how many those are.
#[utoipa::path(
    post,
    path = "/artist/import",
    operation_id = "importExistingArtists",
    tag = "Music",
    request_body = Vec<ImportExisting>,
    responses(
        (status = 201, description = "The artists added", body = Vec<TitleDetail>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn import_existing(
    State(core): State<Core>,
    LargeBody(folders): LargeBody<Vec<ImportExisting>>,
) -> Result<(StatusCode, Json<Vec<TitleDetail>>), ApiError> {
    let service = artists(&core)?;
    let total = folders.len();
    let mut imports = Bulk::new(&core);
    let mut added = Vec::new();
    for folder in folders {
        if imports.give_up() {
            break;
        }
        let name = folder.folder.clone();
        added.extend(imports.keep(name, service.import_existing(vec![folder]).await).into_iter().flatten());
    }
    imports.finish("Imported", total)?;
    Ok((StatusCode::CREATED, Json(added)))
}

/// Adds one album from MusicBrainz: to its artist when the artist is in the library, else
/// with the artist, which then monitors only that album.
#[utoipa::path(
    post,
    path = "/album",
    operation_id = "addAlbum",
    tag = "Music",
    request_body = AddAlbum,
    responses(
        (status = 201, description = "The artist the album is in", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        super::metadata::Unavailable,
        answers::Internal
    )
)]
pub async fn add_album(
    State(core): State<Core>,
    Body(request): Body<AddAlbum>,
) -> Result<(StatusCode, Json<TitleDetail>), ApiError> {
    Ok((StatusCode::CREATED, Json(artists(&core)?.add_album(request).await?)))
}

/// Changes an album: whether it is monitored, whether any release is good enough, and which
/// release is the wanted one.
#[utoipa::path(
    put,
    path = "/album/{id}",
    operation_id = "updateAlbum",
    tag = "Music",
    params(("id", description = "Id of the album item")),
    request_body = AlbumChange,
    responses(
        (status = 200, description = "The album as it is now", body = Item),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn update_album(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<AlbumChange>,
) -> ApiResult<Item> {
    Ok(Json(artists(&core)?.update_album(id, &change).await?))
}

/// Deletes an album from the library, with its files if asked; it comes back at the next
/// refresh unless lists are kept from adding it.
#[utoipa::path(
    delete,
    path = "/album/{id}",
    operation_id = "deleteAlbum",
    tag = "Music",
    params(("id", description = "Id of the album item"), DeleteOptions),
    responses(
        (status = 204, description = "The album is gone"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_album(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(options): Query<DeleteOptions>,
) -> Result<StatusCode, ApiError> {
    artists(&core)?.delete_album(id, &options).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Reads an album from MusicBrainz again with its releases and tracks.
#[utoipa::path(
    post,
    path = "/album/{id}/refresh",
    operation_id = "refreshAlbum",
    tag = "Music",
    params(("id", description = "Id of the album item")),
    responses(
        (status = 200, description = "The artist as it is now", body = TitleDetail),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        super::metadata::Unavailable,
        answers::Internal
    )
)]
pub async fn refresh_album(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<TitleDetail> {
    let service = artists(&core)?;
    core.events().allow_change()?;
    let (detail, album) = service.album_detail(id).await?;
    service.refresh_album(detail.title.id, album.id, true).await?;
    Ok(Json(service.detail(detail.title.id).await?))
}

/// Monitors albums, of any artists, or stops monitoring them (the album editor).
#[utoipa::path(
    put,
    path = "/album/monitor",
    operation_id = "monitorAlbums",
    tag = "Music",
    request_body = AlbumsMonitored,
    responses(
        (status = 204, description = "The albums are as asked"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn monitor_albums(
    State(core): State<Core>,
    Body(change): Body<AlbumsMonitored>,
) -> Result<StatusCode, ApiError> {
    artists(&core)?.set_albums_monitored(&change).await?;
    Ok(StatusCode::NO_CONTENT)
}

fn profiles(core: &Core) -> Result<MetadataProfiles, ApiError> {
    Ok(artists(core)?.profiles().clone())
}

/// The metadata profiles: which albums of an artist the library keeps.
#[utoipa::path(
    get,
    path = "/metadataprofile",
    operation_id = "listMetadataProfiles",
    tag = "Music",
    responses(
        (status = 200, description = "The profiles", body = Vec<MetadataProfile>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn list_profiles(State(core): State<Core>) -> ApiResult<Vec<MetadataProfile>> {
    Ok(Json(profiles(&core)?.list().await?))
}

/// Adds a metadata profile.
#[utoipa::path(
    post,
    path = "/metadataprofile",
    operation_id = "createMetadataProfile",
    tag = "Music",
    request_body = MetadataProfileInput,
    responses(
        (status = 201, description = "The profile", body = MetadataProfile),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn create_profile(
    State(core): State<Core>,
    Body(input): Body<MetadataProfileInput>,
) -> Result<(StatusCode, Json<MetadataProfile>), ApiError> {
    Ok((StatusCode::CREATED, Json(profiles(&core)?.create(input).await?)))
}

/// Every type and status a metadata profile can keep, none of them kept.
#[utoipa::path(
    get,
    path = "/metadataprofile/schema",
    operation_id = "metadataProfileSchema",
    tag = "Music",
    responses(
        (status = 200, description = "An empty profile", body = MetadataProfile),
        answers::NotFound
    )
)]
pub async fn profile_schema(State(core): State<Core>) -> ApiResult<MetadataProfile> {
    artists(&core)?;
    Ok(Json(MetadataProfiles::schema()))
}

/// One metadata profile.
#[utoipa::path(
    get,
    path = "/metadataprofile/{id}",
    operation_id = "getMetadataProfile",
    tag = "Music",
    params(("id", description = "Id of the profile")),
    responses(
        (status = 200, description = "The profile", body = MetadataProfile),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_profile(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<MetadataProfile> {
    Ok(Json(profiles(&core)?.get(id).await?))
}

/// Changes a metadata profile; the `None` profile cannot be changed.
#[utoipa::path(
    put,
    path = "/metadataprofile/{id}",
    operation_id = "updateMetadataProfile",
    tag = "Music",
    params(("id", description = "Id of the profile")),
    request_body = MetadataProfileInput,
    responses(
        (status = 200, description = "The profile", body = MetadataProfile),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn update_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<MetadataProfileInput>,
) -> ApiResult<MetadataProfile> {
    Ok(Json(profiles(&core)?.update(id, input).await?))
}

/// Deletes a metadata profile no artist uses; the `None` profile cannot be deleted.
#[utoipa::path(
    delete,
    path = "/metadataprofile/{id}",
    operation_id = "deleteMetadataProfile",
    tag = "Music",
    params(("id", description = "Id of the profile")),
    responses(
        (status = 204, description = "The profile is gone"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_profile(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    profiles(&core)?.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct RetagQuery {
    /// The artist's title.
    pub artist_id: i64,
    /// Only the files of this album.
    #[serde(default)]
    pub album_id: Option<i64>,
}

/// What writing the library's metadata into the tags of an artist's files would change.
#[utoipa::path(
    get,
    path = "/retag",
    operation_id = "retagPreview",
    tag = "Music",
    params(RetagQuery),
    responses(
        (status = 200, description = "The files whose tags would change, with the changes", body = Vec<RetagPreview>),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn retag_preview(
    State(core): State<Core>,
    Query(query): Query<RetagQuery>,
) -> ApiResult<Vec<RetagPreview>> {
    artists(&core)?;
    Ok(Json(mediarr_music::retag::preview(&core, query.artist_id, query.album_id).await?))
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct RetagRequest {
    pub artist_id: i64,
    /// The files to write; every file of the artist when left out.
    #[serde(default)]
    pub file_ids: Option<Vec<i64>>,
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RetagOutcome {
    /// How many files had their tags written.
    pub written: usize,
}

/// Writes the library's metadata into the tags of an artist's files.
#[utoipa::path(
    post,
    path = "/retag",
    operation_id = "retagFiles",
    tag = "Music",
    request_body = RetagRequest,
    responses(
        (status = 200, description = "How many files changed", body = RetagOutcome),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn retag(State(core): State<Core>, Body(request): Body<RetagRequest>) -> ApiResult<RetagOutcome> {
    artists(&core)?;
    let written = mediarr_music::retag::retag(&core, request.artist_id, request.file_ids.as_deref()).await?;
    Ok(Json(RetagOutcome { written }))
}

/// What the tags and the audio properties of a track file say, read from the file.
#[utoipa::path(
    get,
    path = "/trackfile/{id}/tags",
    operation_id = "trackFileTags",
    tag = "Music",
    params(("id", description = "Id of the file")),
    responses(
        (status = 200, description = "The tags", body = FileTags),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn file_tags(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<FileTags> {
    artists(&core)?;
    let file = core.files().get(id).await?;
    Ok(Json(mediarr_music::tags::read(&core, std::path::Path::new(&file.path)).await?))
}
