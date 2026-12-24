//! Titles, their items and their tracked versions, for every media type.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::Json;
use axum::extract::{DefaultBodyLimit, FromRequest, Request, State};
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{
    ListQuery, NewItem, NewTitle, NewVersion, Page, Title, TitleDetail, Version, VersionChange,
};
use mediarr_core::paging::Paging;
use mediarr_core::root_folders::UnmappedFolder;
use mediarr_import::{Pipeline, Work};
use mediarr_metadata::Gateway;

use super::{ApiError, ApiResult, Body, Path, Query, answers};

/// A page of titles, under one name for the description.
type TitlePage = Page<Title>;

/// Most megabytes a [`LargeBody`] may have: room for a subtitle file of 20 MB, which grows by
/// a third when it is written as base64.
const LARGE_BODY_MB: usize = 32;

/// A JSON request body for what is sent in one piece however much it is: a subtitle file, or
/// every folder of a library that is taken in. [`Body`] stops at 2 MB.
#[derive(Debug)]
pub struct LargeBody<T>(pub T);

impl<T: serde::de::DeserializeOwned, S: Send + Sync> FromRequest<S> for LargeBody<T> {
    type Rejection = ApiError;

    async fn from_request(mut request: Request, state: &S) -> Result<Self, Self::Rejection> {
        DefaultBodyLimit::max(LARGE_BODY_MB * 1024 * 1024).apply(&mut request);
        match Json::from_request(request, state).await {
            Ok(Json(value)) => Ok(Self(value)),
            Err(rejection) => {
                let mut error = ApiError::from(rejection);
                if error.status == StatusCode::PAYLOAD_TOO_LARGE {
                    error.message = format!("what was sent is larger than the {LARGE_BODY_MB} MB taken here");
                }
                Err(error)
            }
        }
    }
}

/// The same change made to many things, one after another. One that fails does not keep the
/// others from being tried, and the answer then says which were done and which were not.
#[derive(Debug)]
pub(crate) struct Bulk {
    done: usize,
    failed: Vec<(String, ApiError)>,
    /// How many failed since the last that was done because something did not answer that the
    /// others need as well.
    unanswered: usize,
    /// When the one that is being tried was begun.
    begun: Instant,
    metadata: Option<Arc<Gateway>>,
}

/// After so many failures because something did not answer, the rest are not tried: each would
/// wait for it once more, which with a few hundred takes hours.
const UNANSWERED_BEFORE_GIVING_UP: usize = 3;

/// An internal error that took this long is one of waiting in vain: the database and the
/// providers are given up after 30 seconds, and other failures show much sooner.
const LONG_WAIT: Duration = Duration::from_secs(20);

/// The most failures an answer spells out.
const FAILURES_NAMED: usize = 10;

impl Bulk {
    pub(crate) fn new(core: &Core) -> Self {
        Self {
            done: 0,
            failed: Vec::new(),
            unanswered: 0,
            begun: Instant::now(),
            metadata: core.service::<Gateway>(),
        }
    }

    /// Takes note of what became of one.
    pub(crate) fn keep<T, E: Into<ApiError>>(
        &mut self,
        name: impl Into<String>,
        outcome: Result<T, E>,
    ) -> Option<T> {
        let took = std::mem::replace(&mut self.begun, Instant::now()).elapsed();
        match outcome {
            Ok(value) => {
                self.done += 1;
                self.unanswered = 0;
                Some(value)
            }
            Err(error) => {
                let error = error.into();
                let waited = error.status == StatusCode::INTERNAL_SERVER_ERROR && took >= LONG_WAIT;
                if waited || self.provider_away(&error) {
                    self.unanswered += 1;
                }
                self.failed.push((name.into(), error));
                None
            }
        }
    }

    /// Whether it failed because a metadata provider does not answer, which the gateway notes
    /// of the provider in the words it gives as the reason. A key that is missing or refused is
    /// not meant: nothing waits for it, and another provider may know the next title.
    fn provider_away(&self, error: &ApiError) -> bool {
        self.metadata.as_ref().is_some_and(|gateway| {
            gateway.providers().iter().filter(|provider| !provider.key_rejected).any(|provider| {
                provider.last_error.as_deref().is_some_and(|said| error.message.contains(said))
            })
        })
    }

    /// Whether the rest are to be left alone. A reason that lies with one of them, such as a
    /// folder that cannot be deleted, never leads to this, however often it occurs: the same
    /// ones would stand in the way of the others at every further try.
    pub(crate) fn give_up(&self) -> bool {
        self.unanswered >= UNANSWERED_BEFORE_GIVING_UP
    }

    /// The answer, after `total` were asked for. `done` says what was to happen to them, such
    /// as `Removed`.
    pub(crate) fn finish(mut self, done: &str, total: usize) -> Result<(), ApiError> {
        if self.failed.is_empty() {
            return Ok(());
        }
        let untried = total.saturating_sub(self.done + self.failed.len());
        // Nothing done, all of them tried and one reason for it, such as a restart that is due or
        // a profile that is not there, is said as it is. What went wrong inside is said in the
        // same words whatever it was, so then the answer names them.
        let first = &self.failed[0].1;
        let one_reason = self.failed.len() == 1
            || (first.status != StatusCode::INTERNAL_SERVER_ERROR
                && self.failed.iter().all(|(_, error)| error.message == first.message));
        if self.done == 0 && untried == 0 && one_reason {
            return Err(self.failed.remove(0).1);
        }
        let mut named: Vec<String> = self
            .failed
            .iter()
            .take(FAILURES_NAMED)
            .map(|(name, error)| format!("{name}: {}", error.message))
            .collect();
        if self.failed.len() > FAILURES_NAMED {
            named.push(format!("{} more", self.failed.len() - FAILURES_NAMED));
        }
        if untried > 0 {
            named.push(format!("{untried} were not tried"));
        }
        let message =
            format!("{done} {} of {total}. Not {}: {}", self.done, done.to_lowercase(), named.join("; "));
        let mut error = self.failed.remove(0).1;
        error.message = message;
        Err(error)
    }
}

/// The titles of a list of ids, each once and with its name, all looked up before anything is
/// changed. The name is `None` for an id that no title has; a title of another media type is
/// refused.
pub(crate) async fn titles_named(
    core: &Core,
    media_type: &str,
    ids: &[i64],
) -> Result<Vec<(i64, Option<String>)>, ApiError> {
    let mut seen = HashSet::new();
    let mut out = Vec::new();
    for &id in ids.iter().filter(|id| seen.insert(**id)) {
        let name = match core.library().get_title(id).await {
            Ok(detail) if detail.title.media_type != media_type => {
                return Err(ApiError::invalid(format!("title {id} is not of the media type {media_type}")));
            }
            Ok(detail) => Some(detail.title.name),
            Err(mediarr_core::Error::NotFound(_)) => None,
            Err(error) => return Err(error.into()),
        };
        out.push((id, name));
    }
    Ok(out)
}

/// The titles an editor is to change, which all have to be there: nothing is changed when one
/// of them is not, when a tag is not, or when it is not said how tags are applied.
pub(crate) async fn titles_to_change(
    core: &Core,
    media_type: &str,
    ids: &[i64],
    tags: Option<&[i64]>,
    apply_tags: Option<&str>,
) -> Result<Vec<(i64, String)>, ApiError> {
    if let Some(tags) = tags {
        let way = apply_tags.unwrap_or("replace");
        if !matches!(way, "add" | "remove" | "replace") {
            return Err(ApiError::invalid(format!(
                "{way:?} is not a way to apply tags (add, remove, replace)"
            )));
        }
        let known: HashSet<i64> = core.tags().list().await?.into_iter().map(|tag| tag.id).collect();
        if let Some(unknown) = tags.iter().find(|tag| !known.contains(tag)) {
            return Err(ApiError::invalid(format!("tag {unknown} does not exist")));
        }
    }
    titles_named(core, media_type, ids)
        .await?
        .into_iter()
        .map(|(id, name)| match name {
            Some(name) => Ok((id, name)),
            None => Err(ApiError::not_found(format!("title {id} was not found"))),
        })
        .collect()
}

/// Changes what is known of a title while nothing else moves, renames, scans, deletes or imports
/// its files: something being imported at the same time would be recorded where it does not lie,
/// or not at all.
async fn in_turn<T>(
    core: &Core,
    title_id: i64,
    work: Work,
    change: impl Future<Output = mediarr_core::Result<T>>,
) -> mediarr_core::Result<T> {
    match core.service::<Pipeline>() {
        Some(pipeline) => pipeline.for_title(title_id, work, change).await,
        None => change.await,
    }
}

/// Which of the folders that no title uses are asked for, and whether with what they fit.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ImportFoldersQuery {
    /// `false` answers every folder at once, with no matches: looking one up at the metadata
    /// providers takes up to a second, and a root folder can hold thousands. `folder` then
    /// gives the matches of one after the other.
    pub look_up: bool,
    /// Only the folder of this name, looked up whatever `lookUp` says.
    #[param(value_type = String, required = false)]
    pub folder: Option<String>,
}

impl Default for ImportFoldersQuery {
    fn default() -> Self {
        Self { look_up: true, folder: None }
    }
}

/// The folder of that name in a root folder of the media type.
pub(crate) async fn folder_in(
    core: &Core,
    root_folder_id: i64,
    media_type: &str,
    name: &str,
) -> Result<UnmappedFolder, ApiError> {
    // Asked once for every folder of the root folder: what else is in it must not be read each time.
    let root = core.root_folders().get_without_unmapped(root_folder_id).await?;
    if root.media_type != media_type {
        return Err(ApiError::invalid(format!("that root folder is not for the media type {media_type}")));
    }
    if std::path::Path::new(name).file_name() != Some(name.as_ref()) {
        return Err(ApiError::invalid(format!("{name:?} is not the name of a folder")));
    }
    let path = std::path::Path::new(&root.path).join(name);
    Ok(UnmappedFolder { name: name.to_string(), path: path.display().to_string() })
}

/// Which titles the figures of a whole media type are asked for.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct StatisticsQuery {
    /// From 1; counts only with `pageSize`.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    /// How many titles to a page, at most 1000. Left out, or 0, every title is answered at
    /// once, which takes long in a large library.
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
}

impl Default for StatisticsQuery {
    fn default() -> Self {
        Self { page: 1, page_size: 0 }
    }
}

/// The ids of the titles whose figures the query asks for, in order.
async fn statistics_ids(
    core: &Core,
    media_type: &str,
    query: &StatisticsQuery,
) -> Result<Vec<i64>, ApiError> {
    let ids = core.library().title_ids(media_type).await?;
    if query.page_size == 0 {
        return Ok(ids);
    }
    let paging = Paging::new(query.page, query.page_size)?;
    let skipped = usize::try_from(paging.offset()).unwrap_or(usize::MAX);
    Ok(ids.into_iter().skip(skipped).take(paging.page_size() as usize).collect())
}

/// The figures of the titles the query asks for, of a few of them at a time: reading each on its
/// own takes a dozen questions to the database for every one.
pub(crate) async fn statistics_of<T: Send + 'static>(
    core: &Core,
    media_type: &str,
    query: &StatisticsQuery,
    figures: fn(&TitleDetail, &[MediaFile]) -> Vec<T>,
) -> Result<Vec<T>, ApiError> {
    const AT_ONCE: usize = 50;
    let mut out = Vec::new();
    for ids in statistics_ids(core, media_type, query).await?.chunks(AT_ONCE) {
        // One that was removed since its id was read is not among the titles.
        let titles = core.library().details(ids).await?;
        let mut files = core.files().of_titles(ids).await?;
        // Long series have thousands of episodes to go through.
        let some = tokio::task::spawn_blocking(move || {
            titles
                .iter()
                .flat_map(|title| {
                    let mut files = files.remove(&title.title.id).unwrap_or_default();
                    files.sort_by(|a, b| a.relative_path.cmp(&b.relative_path));
                    figures(title, &files)
                })
                .collect::<Vec<T>>()
        });
        out.extend(
            some.await.map_err(|error| ApiError::internal(format!("the figures of titles: {error}")))?,
        );
    }
    Ok(out)
}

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
/// No folder is created: that happens when something is imported. A title whose foreign id
/// the media type already has (in any case) is a conflict, and so are two items with the
/// same number beside each other, two items with the same foreign id, and two versions with
/// the same name.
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
/// Its files are not touched. Answered with `409` while they are being moved, scanned, renamed
/// or imported for longer than a moment.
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
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_title(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    in_turn(&core, id, Work::Deleting, core.library().delete_title(id)).await?;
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
/// Every item starts in the version's monitored state, except items of an exclusive kind: of
/// those the version starts with the same ones monitored as the title's first version.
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
/// They start in each version's own monitored state. An item whose number another item of
/// its kind already has below the same parent, or whose foreign id another item of the title
/// has, is a conflict, and then none of the items is added.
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
        answers::Conflict,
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

/// Changes a version.
///
/// Its name, where it lives, whether it is monitored, its settings and its tags can change;
/// what is left out stays as it is. Nothing on disk is moved: giving a root folder or a
/// folder tells the application where the version's folder is. The folder must lie inside a
/// root folder of the title's media type. While files of the title are being moved, scanned,
/// renamed or imported for longer than a moment, a change of the folder is answered with `409`.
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
    let place = change.folder.is_some() || change.root_folder_id.is_some();
    let update = core.library().update_version(id, change);
    let version = if place {
        let (title, _) = core.library().version(id).await?;
        in_turn(&core, title.id, Work::Changing, update).await?
    } else {
        update.await?
    };
    Ok(Json(version))
}

/// Stops tracking a version.
///
/// Its files are not touched. A title's only version cannot be removed; delete the title
/// instead. Answered with `409` as well while files of the title are being moved, scanned,
/// renamed or imported for longer than a moment.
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
    let (title, _) = core.library().version(id).await?;
    in_turn(&core, title.id, Work::Deleting, core.library().delete_version(id)).await?;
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
///
/// Some kinds of item are exclusive (see the media type): of those below one parent, exactly
/// one is the monitored one. Monitoring one of them takes the place of the one that was;
/// asking for one of them not to be monitored is a conflict; and they keep their state when
/// a change is carried down to descendants.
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
        answers::Conflict,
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
