//! What happened to the library (history), the filters people save for lists, the rules that
//! tag titles by themselves, and the pictures of the users.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::auto_tags::{AutoTag, AutoTagConditionSchema, AutoTagInput};
use mediarr_core::filters::{CustomFilter, CustomFilterInput};
use mediarr_core::history::{HistoryEventType, HistoryQuery, HistoryRecord};
use mediarr_core::paging::{Page, Paging};
use mediarr_db::sea_orm::EntityTrait;
use mediarr_downloads::Downloads;
use mediarr_downloads::tracking::QueueRemoval;
use mediarr_users::entity::user;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::auth::{Forbidden, Unauthorized, Unavailable, users};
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
        .routes(routes!(user_picture))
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

// ----- the pictures of the users -------------------------------------------------------------

/// Most bytes a picture of a user may have.
const LARGEST_PICTURE: usize = 5 * 1024 * 1024;

/// How often the address of a picture may lead on to another one: plex.tv sends on to where a
/// picture is kept, which may send on once more.
const PICTURE_REDIRECTS: usize = 5;

/// The picture of a user, read from where their account has it: the Jellyfin or Emby server,
/// plex.tv, or the single sign-on provider. The browser itself is never sent there: the pages
/// load pictures from this server only, and it may not reach the media server at all.
#[utoipa::path(
    get,
    path = "/avatarproxy/user/{id}",
    operation_id = "getUserPicture",
    tag = "Users",
    params(("id", description = "Id of the user")),
    responses(
        (status = 200, description = "The picture, as JPEG, PNG, GIF or WebP", content_type = "image/*"),
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn user_picture(State(core): State<Core>, Path(id): Path<i64>) -> Result<Response, ApiError> {
    let none = || ApiError::not_found(format!("user {id} has no picture"));
    let row = user::Entity::find_by_id(id)
        .one(core.db().conn())
        .await
        .map_err(|e| ApiError::from(mediarr_users::Error::from(e)))?
        .ok_or_else(none)?;
    let address = row.avatar.unwrap_or_default();
    // An account at a media server is named in the address of its picture there.
    let bytes = match row.media_server_user_id.filter(|account| address.contains(account.as_str())) {
        Some(account) => users(&core)?.media_server_avatar(&account).await?.1,
        None if address.starts_with("https://") => picture_at(&core, &address).await?,
        None => return Err(none()),
    };
    // What it is, is read from the picture and not from what was said about it: anything else
    // would be shown to the browser as something of this server.
    let kind = picture_kind(&bytes).ok_or_else(none)?;
    let headers = [
        (header::CONTENT_TYPE, kind),
        (header::CACHE_CONTROL, "private, max-age=86400"),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
    ];
    Ok((headers, bytes).into_response())
}

fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    match bytes {
        [0xff, 0xd8, 0xff, ..] => Some("image/jpeg"),
        [0x89, b'P', b'N', b'G', ..] => Some("image/png"),
        [b'G', b'I', b'F', b'8', ..] => Some("image/gif"),
        [b'R', b'I', b'F', b'F', _, _, _, _, b'W', b'E', b'B', b'P', ..] => Some("image/webp"),
        _ => None,
    }
}

/// Reads the picture at an address outside. Only https is asked, also where the address leads
/// on to: a single sign-on provider may let people choose the address of their own picture,
/// and the devices of a home network that act on a plain request are on http.
async fn picture_at(core: &Core, address: &str) -> Result<Vec<u8>, ApiError> {
    // The address is for the log: whoever looks at a page need not learn it.
    let unavailable = |why: String| {
        tracing::debug!(%address, %why, "the picture of a user could not be read");
        ApiError {
            status: StatusCode::SERVICE_UNAVAILABLE,
            code: "unavailable",
            message: "the picture could not be read from where it is kept".into(),
        }
    };
    let mut url = address.to_string();
    for _ in 0..=PICTURE_REDIRECTS {
        let request = mediarr_http::Request::get(&url)
            .and_then(|request| request.header("accept", "image/*"))
            .map_err(|e| unavailable(e.to_string()))?
            .timeout(std::time::Duration::from_secs(20))
            .without_redirects();
        // Asked beforehand, because a request that safe mode refuses is a warning in the log,
        // and a page of users would write one for every picture.
        if let mediarr_http::Decision::Rejected { reason, .. } = core.http().check(&request).await {
            return Err(unavailable(reason));
        }
        let mut response = core.http().execute(request).await.map_err(|e| unavailable(e.to_string()))?;
        let status = response.status();
        if status.is_redirection() {
            url = response
                .headers()
                .get(header::LOCATION)
                .and_then(|location| location.to_str().ok())
                .and_then(|location| response.url().join(location).ok())
                .filter(|next| next.scheme() == "https")
                .ok_or_else(|| unavailable("it leads to an address that is not https".into()))?
                .to_string();
            continue;
        }
        if !status.is_success() {
            return Err(unavailable(format!("the answer was {status}")));
        }
        let mut bytes = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|e| unavailable(e.to_string()))? {
            if bytes.len() + chunk.len() > LARGEST_PICTURE {
                return Err(unavailable("it is larger than 5 MB".into()));
            }
            bytes.extend_from_slice(&chunk);
        }
        return Ok(bytes);
    }
    Err(unavailable("its address leads on again and again".into()))
}
