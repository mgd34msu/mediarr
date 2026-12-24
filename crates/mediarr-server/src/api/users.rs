//! Users, requests and issues.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_users::accounts::RequestUser;
use mediarr_users::model::{
    IssueCommentInput, IssueCounts, IssueInput, IssuePage, IssueQuery, IssueStatus, IssueView,
    MediaRequestApproval, MediaRequestBlock, MediaRequestBlockInput, MediaRequestChange, MediaRequestCounts,
    MediaRequestDecline, MediaRequestInput, MediaRequestPage, MediaRequestQuery, MediaRequestRule,
    MediaRequestRuleInput, MediaRequestView, UserBulkChange, UserChange, UserCreate, UserDetail, UserImport,
    UserImportCandidate, UserListQuery, UserPage,
};
use mediarr_users::permissions::{self as p, PermissionInfo, UserRole};

use super::auth::{Forbidden, Unauthorized, Unavailable, users};
use super::{ApiError, ApiResult, Body, Path, Query, answers};
use crate::auth::Caller;

// ----- users -----------------------------------------------------------------------------------

/// Every permission, with its value, as the user form offers them.
#[utoipa::path(
    get,
    path = "/user/permissions",
    operation_id = "listUserPermissions",
    tag = "Users",
    responses((status = 200, description = "The permissions", body = Vec<PermissionInfo>), Unauthorized)
)]
pub async fn permissions() -> Json<Vec<PermissionInfo>> {
    Json(p::catalogue())
}

/// The roles offered when a user is edited: named sets of permissions.
#[utoipa::path(
    get,
    path = "/user/roles",
    operation_id = "listUserRoles",
    tag = "Users",
    responses((status = 200, description = "The roles", body = Vec<UserRole>), Unauthorized)
)]
pub async fn roles() -> Json<Vec<UserRole>> {
    Json(p::roles())
}

/// One page of users.
#[utoipa::path(
    get,
    path = "/user",
    operation_id = "listUsers",
    tag = "Users",
    params(UserListQuery),
    responses((status = 200, description = "The page", body = UserPage), answers::Invalid, Unauthorized, Forbidden, answers::Internal)
)]
pub async fn list(State(core): State<Core>, Query(query): Query<UserListQuery>) -> ApiResult<UserPage> {
    Ok(Json(users(&core)?.list_users(&query).await?))
}

/// Adds a local user.
#[utoipa::path(
    post,
    path = "/user",
    operation_id = "createUser",
    tag = "Users",
    request_body = UserCreate,
    responses(
        (status = 201, description = "The user", body = UserDetail),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<UserCreate>,
) -> Result<(StatusCode, Json<UserDetail>), ApiError> {
    Ok((StatusCode::CREATED, Json(users(&core)?.create_user(input, &me).await?)))
}

/// One user with their settings and quotas.
#[utoipa::path(
    get,
    path = "/user/{id}",
    operation_id = "getUser",
    tag = "Users",
    params(("id", description = "Id of the user")),
    responses((status = 200, description = "The user", body = UserDetail), Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<UserDetail> {
    Ok(Json(users(&core)?.user_detail(id).await?))
}

/// Changes a user. Only permissions the changer holds can be given.
#[utoipa::path(
    put,
    path = "/user/{id}",
    operation_id = "updateUser",
    tag = "Users",
    params(("id", description = "Id of the user")),
    request_body = UserChange,
    responses(
        (status = 200, description = "The user", body = UserDetail),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(change): Body<UserChange>,
) -> ApiResult<UserDetail> {
    Ok(Json(users(&core)?.update_user(id, change, &me).await?))
}

/// Removes a user. Their requests and issues stay.
#[utoipa::path(
    delete,
    path = "/user/{id}",
    operation_id = "deleteUser",
    tag = "Users",
    params(("id", description = "Id of the user")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn delete(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.delete_user(id, &me).await?;
    // Their browsers no longer take push messages.
    if let Err(error) = mediarr_notifications::webpush::forget_user(&core.db().clone(), id).await {
        tracing::warn!(user = id, %error, "the push subscriptions of a removed user could not be forgotten");
    }
    Ok(StatusCode::NO_CONTENT)
}

/// Gives several users the same permissions. The owner and the changer are left as they are.
#[utoipa::path(
    put,
    path = "/user/bulk",
    operation_id = "updateUsersBulk",
    tag = "Users",
    request_body = UserBulkChange,
    responses(
        (status = 200, description = "The ids of the users changed", body = Vec<i64>),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn bulk(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(change): Body<UserBulkChange>,
) -> ApiResult<Vec<i64>> {
    Ok(Json(users(&core)?.bulk_permissions(change, &me).await?))
}

/// Ends every session of a user.
#[utoipa::path(
    delete,
    path = "/user/{id}/session",
    operation_id = "revokeUserSessions",
    tag = "Users",
    params(("id", description = "Id of the user")),
    responses((status = 200, description = "How many sessions ended", body = u64), answers::OtherSite, Unauthorized, Forbidden, answers::Internal)
)]
pub async fn revoke_sessions(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> ApiResult<u64> {
    let users = users(&core)?;
    users.ensure_can_manage(&me, id).await?;
    Ok(Json(users.revoke_sessions(id, None).await?))
}

/// The accounts of a media server, with the users they already are.
#[utoipa::path(
    get,
    path = "/user/import/{serverId}",
    operation_id = "listUserImportCandidates",
    tag = "Users",
    params(("serverId", description = "Id of the media server")),
    responses(
        (status = 200, description = "The accounts", body = Vec<UserImportCandidate>),
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn import_candidates(
    State(core): State<Core>,
    Path(server_id): Path<i64>,
) -> ApiResult<Vec<UserImportCandidate>> {
    Ok(Json(users(&core)?.import_candidates(server_id).await?))
}

/// Makes users of accounts of a media server.
#[utoipa::path(
    post,
    path = "/user/import",
    operation_id = "importUsers",
    tag = "Users",
    request_body = UserImport,
    responses(
        (status = 200, description = "The ids of the users made", body = Vec<i64>),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn import(State(core): State<Core>, Body(input): Body<UserImport>) -> ApiResult<Vec<i64>> {
    Ok(Json(users(&core)?.import_users(input).await?))
}

// ----- requests --------------------------------------------------------------------------------

/// One page of requests: the signed-in user's own, or everyone's for those who may see them.
#[utoipa::path(
    get,
    path = "/request",
    operation_id = "listMediaRequests",
    tag = "Requests",
    params(MediaRequestQuery),
    responses((status = 200, description = "The page", body = MediaRequestPage), answers::Invalid, Unauthorized, answers::Internal)
)]
pub async fn list_requests(
    State(core): State<Core>,
    Caller(me): Caller,
    Query(query): Query<MediaRequestQuery>,
) -> ApiResult<MediaRequestPage> {
    Ok(Json(users(&core)?.list_requests(&query, &me).await?))
}

/// Requests a title, some seasons of a series or some albums of an artist. It is approved at
/// once when the requester's permissions or a rule say so.
#[utoipa::path(
    post,
    path = "/request",
    operation_id = "createMediaRequest",
    tag = "Requests",
    request_body = MediaRequestInput,
    responses(
        (status = 201, description = "The request", body = MediaRequestView),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::BodyOfWrongShape,
        Unavailable,
        answers::Internal
    )
)]
pub async fn create_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<MediaRequestInput>,
) -> Result<(StatusCode, Json<MediaRequestView>), ApiError> {
    Ok((StatusCode::CREATED, Json(users(&core)?.create_request(input, &me).await?)))
}

/// How many requests there are by status.
#[utoipa::path(
    get,
    path = "/request/count",
    operation_id = "countMediaRequests",
    tag = "Requests",
    responses((status = 200, description = "The counts", body = MediaRequestCounts), Unauthorized, answers::Internal)
)]
pub async fn count_requests(State(core): State<Core>, Caller(me): Caller) -> ApiResult<MediaRequestCounts> {
    Ok(Json(users(&core)?.request_counts(&me).await?))
}

/// Everyone a request can be made for: id and display name, ordered by name. For those who
/// manage requests, so the dialogs can offer another person to request for without the wider
/// right to manage users.
#[utoipa::path(
    get,
    path = "/request/user",
    operation_id = "listRequestUsers",
    tag = "Requests",
    responses(
        (status = 200, description = "The people", body = Vec<RequestUser>),
        Unauthorized,
        Forbidden,
        answers::Internal
    )
)]
pub async fn list_request_users(State(core): State<Core>, Caller(me): Caller) -> ApiResult<Vec<RequestUser>> {
    me.require(p::MANAGE_REQUESTS, "see who requests can be made for")?;
    Ok(Json(users(&core)?.request_users().await?))
}

/// One request.
#[utoipa::path(
    get,
    path = "/request/{id}",
    operation_id = "getMediaRequest",
    tag = "Requests",
    params(("id", description = "Id of the request")),
    responses((status = 200, description = "The request", body = MediaRequestView), Unauthorized, answers::NotFound, answers::Internal)
)]
pub async fn get_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> ApiResult<MediaRequestView> {
    Ok(Json(users(&core)?.get_request(id, &me).await?))
}

/// Changes a pending request.
#[utoipa::path(
    put,
    path = "/request/{id}",
    operation_id = "updateMediaRequest",
    tag = "Requests",
    params(("id", description = "Id of the request")),
    request_body = MediaRequestChange,
    responses(
        (status = 200, description = "The request", body = MediaRequestView),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(change): Body<MediaRequestChange>,
) -> ApiResult<MediaRequestView> {
    Ok(Json(users(&core)?.update_request(id, change, &me).await?))
}

/// Removes a request. What was added to the library stays there.
#[utoipa::path(
    delete,
    path = "/request/{id}",
    operation_id = "deleteMediaRequest",
    tag = "Requests",
    params(("id", description = "Id of the request")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn delete_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.delete_request(id, &me).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Approves a request: the title goes into the library as the version asked for, with the
/// profile, root folder and tags given here or worked out, and is searched for.
#[utoipa::path(
    post,
    path = "/request/{id}/approve",
    operation_id = "approveMediaRequest",
    tag = "Requests",
    params(("id", description = "Id of the request")),
    request_body = MediaRequestApproval,
    responses(
        (status = 200, description = "The request, approved or failed with why", body = MediaRequestView),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn approve_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(approval): Body<MediaRequestApproval>,
) -> ApiResult<MediaRequestView> {
    Ok(Json(users(&core)?.approve_request(id, approval, &me).await?))
}

/// Declines a pending request, with why.
#[utoipa::path(
    post,
    path = "/request/{id}/decline",
    operation_id = "declineMediaRequest",
    tag = "Requests",
    params(("id", description = "Id of the request")),
    request_body = MediaRequestDecline,
    responses(
        (status = 200, description = "The request", body = MediaRequestView),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn decline_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(decline): Body<MediaRequestDecline>,
) -> ApiResult<MediaRequestView> {
    Ok(Json(users(&core)?.decline_request(id, decline, &me).await?))
}

/// Tries a failed request again.
#[utoipa::path(
    post,
    path = "/request/{id}/retry",
    operation_id = "retryMediaRequest",
    tag = "Requests",
    params(("id", description = "Id of the request")),
    responses(
        (status = 200, description = "The request", body = MediaRequestView),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        Unavailable,
        answers::Internal
    )
)]
pub async fn retry_request(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> ApiResult<MediaRequestView> {
    Ok(Json(users(&core)?.retry_request(id, &me).await?))
}

/// The rules that give requests a profile, root folder, tags or approval.
#[utoipa::path(
    get,
    path = "/request/rule",
    operation_id = "listMediaRequestRules",
    tag = "Requests",
    responses((status = 200, description = "The rules", body = Vec<MediaRequestRule>), Unauthorized, Forbidden, answers::Internal)
)]
pub async fn list_rules(State(core): State<Core>, Caller(me): Caller) -> ApiResult<Vec<MediaRequestRule>> {
    me.require_any(&[p::MANAGE_SETTINGS, p::MANAGE_REQUESTS], "see the request rules")?;
    Ok(Json(users(&core)?.rules().await?))
}

/// Adds a request rule.
#[utoipa::path(
    post,
    path = "/request/rule",
    operation_id = "createMediaRequestRule",
    tag = "Requests",
    request_body = MediaRequestRuleInput,
    responses(
        (status = 201, description = "The rule", body = MediaRequestRule),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_rule(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<MediaRequestRuleInput>,
) -> Result<(StatusCode, Json<MediaRequestRule>), ApiError> {
    me.require(p::MANAGE_SETTINGS, "change the request rules")?;
    Ok((StatusCode::CREATED, Json(users(&core)?.save_rule(None, input).await?)))
}

/// Changes a request rule.
#[utoipa::path(
    put,
    path = "/request/rule/{id}",
    operation_id = "updateMediaRequestRule",
    tag = "Requests",
    params(("id", description = "Id of the rule")),
    request_body = MediaRequestRuleInput,
    responses(
        (status = 200, description = "The rule", body = MediaRequestRule),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_rule(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(input): Body<MediaRequestRuleInput>,
) -> ApiResult<MediaRequestRule> {
    me.require(p::MANAGE_SETTINGS, "change the request rules")?;
    Ok(Json(users(&core)?.save_rule(Some(id), input).await?))
}

/// Removes a request rule.
#[utoipa::path(
    delete,
    path = "/request/rule/{id}",
    operation_id = "deleteMediaRequestRule",
    tag = "Requests",
    params(("id", description = "Id of the rule")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn delete_rule(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    me.require(p::MANAGE_SETTINGS, "change the request rules")?;
    users(&core)?.delete_rule(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The titles that cannot be requested.
#[utoipa::path(
    get,
    path = "/request/blocklist",
    operation_id = "listMediaRequestBlocklist",
    tag = "Requests",
    responses((status = 200, description = "The blocklist", body = Vec<MediaRequestBlock>), Unauthorized, Forbidden, answers::Internal)
)]
pub async fn list_blocked(State(core): State<Core>, Caller(me): Caller) -> ApiResult<Vec<MediaRequestBlock>> {
    me.require_any(&[p::MANAGE_BLOCKLIST, p::VIEW_BLOCKLIST], "see the blocklist")?;
    Ok(Json(users(&core)?.blocklist().await?))
}

/// Puts a title on the request blocklist.
#[utoipa::path(
    post,
    path = "/request/blocklist",
    operation_id = "blockMediaRequestTitle",
    tag = "Requests",
    request_body = MediaRequestBlockInput,
    responses(
        (status = 201, description = "The entry", body = MediaRequestBlock),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::Conflict,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn block(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<MediaRequestBlockInput>,
) -> Result<(StatusCode, Json<MediaRequestBlock>), ApiError> {
    me.require(p::MANAGE_BLOCKLIST, "change the blocklist")?;
    Ok((StatusCode::CREATED, Json(users(&core)?.block(input, &me).await?)))
}

/// Takes a title off the request blocklist.
#[utoipa::path(
    delete,
    path = "/request/blocklist/{id}",
    operation_id = "unblockMediaRequestTitle",
    tag = "Requests",
    params(("id", description = "Id of the entry")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn unblock(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    me.require(p::MANAGE_BLOCKLIST, "change the blocklist")?;
    users(&core)?.unblock(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- issues ----------------------------------------------------------------------------------

/// One page of issues: the signed-in user's own, or everyone's for those who may see them.
#[utoipa::path(
    get,
    path = "/issue",
    operation_id = "listIssues",
    tag = "Issues",
    params(IssueQuery),
    responses((status = 200, description = "The page", body = IssuePage), answers::Invalid, Unauthorized, answers::Internal)
)]
pub async fn list_issues(
    State(core): State<Core>,
    Caller(me): Caller,
    Query(query): Query<IssueQuery>,
) -> ApiResult<IssuePage> {
    Ok(Json(users(&core)?.list_issues(&query, &me).await?))
}

/// Reports a problem with a title that is available.
#[utoipa::path(
    post,
    path = "/issue",
    operation_id = "createIssue",
    tag = "Issues",
    request_body = IssueInput,
    responses(
        (status = 201, description = "The issue", body = IssueView),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::Conflict,
        Unavailable,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_issue(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<IssueInput>,
) -> Result<(StatusCode, Json<IssueView>), ApiError> {
    Ok((StatusCode::CREATED, Json(users(&core)?.create_issue(input, &me).await?)))
}

/// How many issues there are by status and kind.
#[utoipa::path(
    get,
    path = "/issue/count",
    operation_id = "countIssues",
    tag = "Issues",
    responses((status = 200, description = "The counts", body = IssueCounts), Unauthorized, answers::Internal)
)]
pub async fn count_issues(State(core): State<Core>, Caller(me): Caller) -> ApiResult<IssueCounts> {
    Ok(Json(users(&core)?.issue_counts(&me).await?))
}

/// One issue with its comments.
#[utoipa::path(
    get,
    path = "/issue/{id}",
    operation_id = "getIssue",
    tag = "Issues",
    params(("id", description = "Id of the issue")),
    responses((status = 200, description = "The issue", body = IssueView), Unauthorized, answers::NotFound, answers::Internal)
)]
pub async fn get_issue(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> ApiResult<IssueView> {
    Ok(Json(users(&core)?.get_issue(id, &me).await?))
}

/// Removes an issue with its comments.
#[utoipa::path(
    delete,
    path = "/issue/{id}",
    operation_id = "deleteIssue",
    tag = "Issues",
    params(("id", description = "Id of the issue")),
    responses((status = 204, description = "Removed"), answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn delete_issue(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    users(&core)?.delete_issue(id, &me).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// What an issue's status is changed to.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IssueStatusChange {
    pub status: IssueStatus,
}

/// Resolves or reopens an issue.
#[utoipa::path(
    put,
    path = "/issue/{id}/status",
    operation_id = "setIssueStatus",
    tag = "Issues",
    params(("id", description = "Id of the issue")),
    request_body = IssueStatusChange,
    responses(
        (status = 200, description = "The issue", body = IssueView),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_issue_status(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(change): Body<IssueStatusChange>,
) -> ApiResult<IssueView> {
    Ok(Json(users(&core)?.set_issue_status(id, change.status, &me).await?))
}

/// Adds a comment to an issue.
#[utoipa::path(
    post,
    path = "/issue/{id}/comment",
    operation_id = "commentIssue",
    tag = "Issues",
    params(("id", description = "Id of the issue")),
    request_body = IssueCommentInput,
    responses(
        (status = 200, description = "The issue", body = IssueView),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        answers::NotFound,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn comment(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(input): Body<IssueCommentInput>,
) -> ApiResult<IssueView> {
    Ok(Json(users(&core)?.comment_issue(id, input, &me).await?))
}

/// Changes one's own comment.
#[utoipa::path(
    put,
    path = "/issue/comment/{id}",
    operation_id = "updateIssueComment",
    tag = "Issues",
    params(("id", description = "Id of the comment")),
    request_body = IssueCommentInput,
    responses(
        (status = 200, description = "The issue", body = IssueView),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_comment(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(input): Body<IssueCommentInput>,
) -> ApiResult<IssueView> {
    Ok(Json(users(&core)?.edit_comment(id, input, &me).await?))
}

/// Removes a comment.
#[utoipa::path(
    delete,
    path = "/issue/comment/{id}",
    operation_id = "deleteIssueComment",
    tag = "Issues",
    params(("id", description = "Id of the comment")),
    responses(
        (status = 200, description = "The issue", body = IssueView),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_comment(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> ApiResult<IssueView> {
    Ok(Json(users(&core)?.delete_comment(id, &me).await?))
}
