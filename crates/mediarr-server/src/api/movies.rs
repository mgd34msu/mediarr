//! What movies have besides what every title has: refreshing from TMDB, deleting with their
//! files, the movie editor, taking in folders already on disk, and collections.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::commands::Trigger;
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_movies::collections::{Collection, CollectionBulkChange, CollectionChange};
use mediarr_movies::service::{DeleteOptions, EditorChange, ImportCandidate, ImportExisting, MovieService};

use super::library::{Bulk, ImportFoldersQuery, LargeBody, folder_in, titles_named, titles_to_change};
use super::{ApiError, ApiResult, Body, Path, Query, answers};

pub(crate) fn movies(core: &Core) -> Result<Arc<MovieService>, ApiError> {
    core.service::<MovieService>()
        .ok_or_else(|| ApiError::not_found("movies are not part of this installation"))
}

/// Reads a movie from TMDB again, and rescans its folder when the media management settings
/// say so.
#[utoipa::path(
    post,
    path = "/movie/{id}/refresh",
    operation_id = "refreshMovie",
    tag = "Movies",
    params(("id", description = "Id of the movie's title")),
    responses(
        (status = 200, description = "The movie as it is now", body = Title),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        super::metadata::Unavailable,
        answers::Internal
    )
)]
pub async fn refresh(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Title> {
    Ok(Json(movies(&core)?.refresh(id, Trigger::Manual).await?))
}

/// The names a movie also goes by that were given by hand.
#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MovieUserAlternateTitles {
    /// Every name given by hand; those not listed are taken away.
    pub titles: Vec<String>,
}

/// Sets the names given by hand that a movie also goes by (upstream's user alternative
/// titles). They count when releases and files are matched to it, and refreshes keep them.
#[utoipa::path(
    put,
    path = "/movie/{id}/alternatetitles",
    operation_id = "setMovieAlternateTitles",
    tag = "Movies",
    params(("id", description = "Id of the movie's title")),
    request_body = MovieUserAlternateTitles,
    responses(
        (status = 200, description = "The movie as it is now", body = Title),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_alternate_titles(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<MovieUserAlternateTitles>,
) -> ApiResult<Title> {
    Ok(Json(movies(&core)?.set_user_alternate_titles(id, input.titles).await?))
}

/// Deletes a movie from the library, with its folders if asked, and keeps lists from adding it
/// again if asked.
#[utoipa::path(
    delete,
    path = "/movie/{id}",
    operation_id = "deleteMovie",
    tag = "Movies",
    params(("id", description = "Id of the movie's title"), DeleteOptions),
    responses(
        (status = 204, description = "The movie is gone"),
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
    movies(&core)?.delete(id, &options).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Debug, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = MovieEditorDelete)]
pub struct EditorDelete {
    pub title_ids: Vec<i64>,
    #[serde(default)]
    pub delete_files: bool,
    #[serde(default)]
    pub add_import_exclusion: bool,
}

/// Changes many movies at once: monitoring, profile, minimum availability, root folder, tags.
///
/// Nothing is changed when one of the ids is not there. A title that cannot be changed does not
/// keep the others; the answer then names it and says how many were changed.
///
/// With `moveFiles` and another root folder, the answer comes once the rest is saved. The command
/// `BulkMoveMovie` then moves the files, and each version has its new folder when its files are there.
#[utoipa::path(
    put,
    path = "/movie/editor",
    operation_id = "editMovies",
    tag = "Movies",
    request_body = EditorChange,
    responses(
        (status = 200, description = "The movies as they are now", body = Vec<Title>),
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
    let service = movies(&core)?;
    let ids = std::mem::take(&mut change.title_ids);
    let titles = titles_to_change(
        &core,
        mediarr_movies::MEDIA_TYPE,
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

/// Deletes many movies at once.
///
/// One that cannot be deleted does not keep the others; the answer then names it and says how
/// many were removed. Ids that no title has any more are passed over.
#[utoipa::path(
    delete,
    path = "/movie/editor",
    operation_id = "deleteMovies",
    tag = "Movies",
    request_body = EditorDelete,
    responses(
        (status = 204, description = "The movies are gone"),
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
    Body(input): Body<EditorDelete>,
) -> Result<StatusCode, ApiError> {
    let service = movies(&core)?;
    let options =
        DeleteOptions { delete_files: input.delete_files, add_import_exclusion: input.add_import_exclusion };
    // An id that no title has any more is one that is already removed.
    let there: Vec<(i64, String)> = titles_named(&core, mediarr_movies::MEDIA_TYPE, &input.title_ids)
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

/// The folders of a root folder that no movie uses, each with the films its name fits.
#[utoipa::path(
    get,
    path = "/movie/import/{rootFolderId}",
    operation_id = "movieImportCandidates",
    tag = "Movies",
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
    let service = movies(&core)?;
    let folders = match &query.folder {
        Some(name) => vec![folder_in(&core, root, mediarr_movies::MEDIA_TYPE, name).await?],
        None => service.import_folders(root).await?,
    };
    if query.look_up || query.folder.is_some() {
        return Ok(Json(service.look_up_folders(folders).await?));
    }
    let unmatched = folders.into_iter().map(|folder| ImportCandidate {
        name: folder.name,
        path: folder.path,
        matches: Vec::new(),
        existing_title_id: None,
    });
    Ok(Json(unmatched.collect()))
}

/// Takes in folders already on disk as movies of the library.
///
/// A folder that cannot be taken in does not keep the others; the answer then names it and says
/// how many were added. When three fail because a metadata provider cannot be reached, the rest
/// are not tried, and the answer says how many those are.
#[utoipa::path(
    post,
    path = "/movie/import",
    operation_id = "importExistingMovies",
    tag = "Movies",
    request_body = Vec<ImportExisting>,
    responses(
        (status = 201, description = "The movies added", body = Vec<TitleDetail>),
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
    let service = movies(&core)?;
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

/// Every collection the movies of the library belong to.
#[utoipa::path(
    get,
    path = "/collection",
    operation_id = "listCollections",
    tag = "Movies",
    responses(
        (status = 200, description = "The collections", body = Vec<Collection>),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn collections(State(core): State<Core>) -> ApiResult<Vec<Collection>> {
    Ok(Json(movies(&core)?.collections.list().await?))
}

/// Changes several collections at once.
#[utoipa::path(
    put,
    path = "/collection",
    operation_id = "editCollections",
    tag = "Movies",
    request_body = CollectionBulkChange,
    responses(
        (status = 200, description = "The collections as they are now", body = Vec<Collection>),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn edit_collections(
    State(core): State<Core>,
    Body(change): Body<CollectionBulkChange>,
) -> ApiResult<Vec<Collection>> {
    Ok(Json(movies(&core)?.collections.update_many(change).await?))
}

/// One collection.
#[utoipa::path(
    get,
    path = "/collection/{id}",
    operation_id = "getCollection",
    tag = "Movies",
    params(("id", description = "Id of the collection")),
    responses(
        (status = 200, description = "The collection", body = Collection),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn collection(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Collection> {
    Ok(Json(movies(&core)?.collections.get(id).await?))
}

/// Changes a collection. Monitoring one adds its films that are not in the library yet.
#[utoipa::path(
    put,
    path = "/collection/{id}",
    operation_id = "updateCollection",
    tag = "Movies",
    params(("id", description = "Id of the collection")),
    request_body = CollectionChange,
    responses(
        (status = 200, description = "The collection as it is now", body = Collection),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn update_collection(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(change): Body<CollectionChange>,
) -> ApiResult<Collection> {
    Ok(Json(movies(&core)?.collections.update(id, change).await?))
}

/// Forgets a collection. It comes back when a movie of it is refreshed.
#[utoipa::path(
    delete,
    path = "/collection/{id}",
    operation_id = "deleteCollection",
    tag = "Movies",
    params(("id", description = "Id of the collection")),
    responses(
        (status = 204, description = "The collection is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_collection(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    movies(&core)?.collections.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Reads a collection from TMDB again.
#[utoipa::path(
    post,
    path = "/collection/{id}/refresh",
    operation_id = "refreshCollection",
    tag = "Movies",
    params(("id", description = "Id of the collection")),
    responses(
        (status = 200, description = "The collection as it is now", body = Collection),
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        super::metadata::Unavailable,
        answers::Internal
    )
)]
pub async fn refresh_collection(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<Collection> {
    Ok(Json(movies(&core)?.collections.refresh(id).await?))
}
