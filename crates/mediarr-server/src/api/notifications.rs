//! Notifications: the services Mediarr tells about what happened, their forms, tests and the
//! actions of their forms (signing in, asking for choices).

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_notifications::types::{ActionInput, AppriseServiceView, Input, KindView, TestResult, View};
use mediarr_notifications::webpush::{self, PushSubscriptionInput, PushSubscriptionView};
use mediarr_notifications::{Error, Notifications};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::{ApiError, ApiResult, Body, Path, Query, answers};
use crate::auth::{Caller, MaybeCaller};

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(_) => Self::not_found(error.to_string()),
            Error::Invalid(_) => Self::invalid(error.to_string()),
            Error::Conflict(_) => {
                Self { status: StatusCode::CONFLICT, code: "conflict", message: error.to_string() }
            }
            Error::Refused(_) => Self {
                status: StatusCode::FORBIDDEN,
                code: "safe_mode",
                message: format!(
                    "Safe mode is on, or the destination is not allowed, so this was not done: {error}"
                ),
            },
            Error::Unreachable { .. } | Error::Authentication { .. } | Error::Service { .. } => Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "unavailable",
                message: error.to_string(),
            },
            Error::Core(error) => error.into(),
            Error::Db(error) => mediarr_core::Error::Query(error).into(),
            Error::Internal(message) => mediarr_core::Error::Internal(message).into(),
        }
    }
}

/// `unavailable`: the service the notification talks to could not be reached, refused the
/// credentials or answered with an error. The message says which.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 503)]
pub struct Unavailable(pub super::ErrorBody);

/// `safe_mode`: safe mode is on, or the destination is not allowed.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 403)]
pub struct SafeMode(pub super::ErrorBody);

fn service(core: &Core) -> Result<Arc<Notifications>, ApiError> {
    core.service::<Notifications>()
        .ok_or_else(|| mediarr_core::Error::Internal("the notification service is not running".into()).into())
}

/// Every kind of notification, with the settings its form is built from and the events it
/// supports.
#[utoipa::path(
    get,
    path = "/notification/kind",
    operation_id = "listNotificationKinds",
    tag = "Notifications",
    responses(
        (status = 200, description = "The kinds", body = Vec<KindView>),
        answers::Internal
    )
)]
pub async fn kinds(State(core): State<Core>) -> ApiResult<Vec<KindView>> {
    Ok(Json(service(&core)?.kinds()))
}

/// The notifications, with every secret shown as `********`.
#[utoipa::path(
    get,
    path = "/notification",
    operation_id = "listNotifications",
    tag = "Notifications",
    responses(
        (status = 200, description = "The notifications", body = Vec<View>),
        answers::Internal
    )
)]
pub async fn list(State(core): State<Core>) -> ApiResult<Vec<View>> {
    Ok(Json(service(&core)?.list().await?))
}

/// Adds a notification.
#[utoipa::path(
    post,
    path = "/notification",
    operation_id = "createNotification",
    tag = "Notifications",
    request_body = Input,
    responses(
        (status = 201, description = "The notification", body = View),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create(
    State(core): State<Core>,
    Body(input): Body<Input>,
) -> Result<(StatusCode, Json<View>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create(input).await?)))
}

#[utoipa::path(
    get,
    path = "/notification/{id}",
    operation_id = "getNotification",
    tag = "Notifications",
    params(("id", description = "Id of the notification")),
    responses(
        (status = 200, description = "The notification", body = View),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<View> {
    Ok(Json(service(&core)?.get(id).await?))
}

/// Changes a notification. A secret sent as `********` keeps its stored value.
#[utoipa::path(
    put,
    path = "/notification/{id}",
    operation_id = "updateNotification",
    tag = "Notifications",
    params(("id", description = "Id of the notification")),
    request_body = Input,
    responses(
        (status = 200, description = "The notification", body = View),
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
pub async fn update(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<Input>,
) -> ApiResult<View> {
    Ok(Json(service(&core)?.update(id, input).await?))
}

#[utoipa::path(
    delete,
    path = "/notification/{id}",
    operation_id = "deleteNotification",
    tag = "Notifications",
    params(("id", description = "Id of the notification")),
    responses(
        (status = 204, description = "The notification is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends a test message with settings that were not saved.
#[utoipa::path(
    post,
    path = "/notification/test",
    operation_id = "testNotification",
    tag = "Notifications",
    request_body = Input,
    responses(
        (status = 200, description = "What the test found", body = TestResult),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn test_new(
    State(core): State<Core>,
    MaybeCaller(me): MaybeCaller,
    Body(input): Body<Input>,
) -> ApiResult<TestResult> {
    let tester = tester(&core, me.as_ref()).await;
    Ok(Json(service(&core)?.test(None, input, tester).await?))
}

/// Whoever tries a notification, as request notices reach them: the test notice of the
/// request platform goes to their own channels too.
async fn tester(
    core: &Core,
    me: Option<&mediarr_users::Identity>,
) -> Option<mediarr_core::announce::NoticeRecipient> {
    let me = me?;
    let users = core.service::<mediarr_users::Users>()?;
    users.test_recipient(me.id()).await
}

/// Sends a test message with the settings of a saved notification, as changed in the form;
/// a secret sent as `********` is the stored one.
#[utoipa::path(
    post,
    path = "/notification/{id}/test",
    operation_id = "testStoredNotification",
    tag = "Notifications",
    params(("id", description = "Id of the notification")),
    request_body = Input,
    responses(
        (status = 200, description = "What the test found", body = TestResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn test_stored(
    State(core): State<Core>,
    MaybeCaller(me): MaybeCaller,
    Path(id): Path<i64>,
    Body(input): Body<Input>,
) -> ApiResult<TestResult> {
    let tester = tester(&core, me.as_ref()).await;
    Ok(Json(service(&core)?.test(Some(id), input, tester).await?))
}

/// Sends a test message with a notification as it is saved.
#[utoipa::path(
    post,
    path = "/notification/{id}/testsaved",
    operation_id = "testSavedNotification",
    tag = "Notifications",
    params(("id", description = "Id of the notification")),
    responses(
        (status = 200, description = "What the test found", body = TestResult),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn test_saved(
    State(core): State<Core>,
    MaybeCaller(me): MaybeCaller,
    Path(id): Path<i64>,
) -> ApiResult<TestResult> {
    let tester = tester(&core, me.as_ref()).await;
    Ok(Json(service(&core)?.test_saved(id, tester).await?))
}

/// Tests every saved notification.
#[utoipa::path(
    post,
    path = "/notification/testall",
    operation_id = "testAllNotifications",
    tag = "Notifications",
    responses(
        (status = 200, description = "What each test found", body = Vec<TestResult>),
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn test_all(State(core): State<Core>) -> ApiResult<Vec<TestResult>> {
    Ok(Json(service(&core)?.test_all().await?))
}

/// Runs an action of a kind's form: asking the service for choices (the devices of a
/// Pushbullet account, the servers of a Plex account) or a step of signing in.
#[utoipa::path(
    post,
    path = "/notification/action/{name}",
    operation_id = "runNotificationAction",
    tag = "Notifications",
    params(("name", description = "Name of the action, as the field names it")),
    request_body = ActionInput,
    responses(
        (status = 200, description = "What the action found", body = serde_json::Value),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn action(
    State(core): State<Core>,
    Path(name): Path<String>,
    Body(input): Body<ActionInput>,
) -> ApiResult<serde_json::Value> {
    match service(&core)?.action(&name, input).await {
        Ok(answer) => Ok(Json(answer)),
        // The rules for outgoing requests refuse some addresses with safe mode off as well.
        Err(Error::Refused(message)) if !core.fs().safe_mode() => {
            Err(ApiError { status: StatusCode::FORBIDDEN, code: "refused", message })
        }
        Err(error) => Err(error.into()),
    }
}

/// Every service the Apprise notification delivers to, with its URL schemes and the shapes
/// its URLs take.
#[utoipa::path(
    get,
    path = "/notification/apprise/service",
    operation_id = "listAppriseServices",
    tag = "Notifications",
    responses((status = 200, description = "The services", body = Vec<AppriseServiceView>))
)]
pub async fn apprise_services() -> Json<Vec<AppriseServiceView>> {
    Json(mediarr_notifications::apprise::SERVICES.iter().map(AppriseServiceView::from).collect())
}

/// The address of one browser's subscription.
#[derive(Debug, serde::Deserialize, utoipa::IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EndpointQuery {
    /// The address of the browser's push service.
    pub endpoint: String,
}

/// Where Web Push stands: the public key browsers subscribe with, and whether the Web Push
/// notification is set up.
#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebPushInfo {
    pub vapid_public: String,
    /// Whether there is a Web Push notification that sends request notices.
    pub enabled: bool,
}

/// The public key browsers subscribe with, and whether Web Push is set up.
#[utoipa::path(
    get,
    path = "/me/push",
    operation_id = "getWebPushInfo",
    tag = "Notifications",
    responses((status = 200, description = "Web Push", body = WebPushInfo), answers::Internal)
)]
pub async fn push_info(State(core): State<Core>) -> ApiResult<WebPushInfo> {
    let notifications = service(&core)?;
    Ok(Json(WebPushInfo {
        vapid_public: notifications.ctx().vapid.public_key().to_string(),
        enabled: notifications.web_push_enabled().await?,
    }))
}

/// The browsers that take one's own push messages.
#[utoipa::path(
    get,
    path = "/me/push-subscription",
    operation_id = "listMyPushSubscriptions",
    tag = "Notifications",
    responses((status = 200, description = "The browsers", body = Vec<PushSubscriptionView>), answers::Internal)
)]
pub async fn my_subscriptions(
    State(core): State<Core>,
    Caller(me): Caller,
) -> ApiResult<Vec<PushSubscriptionView>> {
    Ok(Json(webpush::subscriptions(&core.db().clone(), me.id()).await?))
}

/// Keeps this browser for one's own push messages (upstream's `registerPushSubscription`).
#[utoipa::path(
    post,
    path = "/me/push-subscription",
    operation_id = "registerPushSubscription",
    tag = "Notifications",
    request_body = PushSubscriptionInput,
    responses(
        (status = 200, description = "The browser", body = PushSubscriptionView),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn register_subscription(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<PushSubscriptionInput>,
) -> ApiResult<PushSubscriptionView> {
    Ok(Json(webpush::register(&core.db().clone(), me.id(), input).await?))
}

/// Forgets one of one's own browsers.
#[utoipa::path(
    delete,
    path = "/me/push-subscription",
    operation_id = "deleteMyPushSubscription",
    tag = "Notifications",
    params(EndpointQuery),
    responses((status = 204, description = "Forgotten"), answers::OtherSite, answers::NotFound, answers::Internal)
)]
pub async fn delete_my_subscription(
    State(core): State<Core>,
    Caller(me): Caller,
    Query(query): Query<EndpointQuery>,
) -> Result<StatusCode, ApiError> {
    webpush::unregister(&core.db().clone(), me.id(), &query.endpoint).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The browsers that take a user's push messages.
#[utoipa::path(
    get,
    path = "/user/{id}/push-subscription",
    operation_id = "listPushSubscriptions",
    tag = "Notifications",
    params(("id", description = "Id of the user")),
    responses((status = 200, description = "The browsers", body = Vec<PushSubscriptionView>), answers::Internal)
)]
pub async fn user_subscriptions(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> ApiResult<Vec<PushSubscriptionView>> {
    Ok(Json(webpush::subscriptions(&core.db().clone(), id).await?))
}

/// One browser of a user, by the address of its push service.
#[utoipa::path(
    get,
    path = "/user/{id}/push-subscription/one",
    operation_id = "getPushSubscription",
    tag = "Notifications",
    params(("id", description = "Id of the user"), EndpointQuery),
    responses((status = 200, description = "The browser", body = PushSubscriptionView), answers::NotFound, answers::Internal)
)]
pub async fn user_subscription(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(query): Query<EndpointQuery>,
) -> ApiResult<PushSubscriptionView> {
    webpush::subscriptions(&core.db().clone(), id)
        .await?
        .into_iter()
        .find(|s| s.endpoint == query.endpoint)
        .map(Json)
        .ok_or_else(|| ApiError::not_found("there is no such push subscription"))
}

/// Forgets a browser of a user.
#[utoipa::path(
    delete,
    path = "/user/{id}/push-subscription",
    operation_id = "deletePushSubscription",
    tag = "Notifications",
    params(("id", description = "Id of the user"), EndpointQuery),
    responses((status = 204, description = "Forgotten"), answers::OtherSite, answers::NotFound, answers::Internal)
)]
pub async fn delete_user_subscription(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(query): Query<EndpointQuery>,
) -> Result<StatusCode, ApiError> {
    webpush::unregister(&core.db().clone(), id, &query.endpoint).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// The variables a webhook's JSON template and address can hold, and the template a new one
/// starts with.
#[utoipa::path(
    get,
    path = "/notification/webhook/variables",
    operation_id = "listWebhookVariables",
    tag = "Notifications",
    responses((status = 200, description = "The variables", body = WebhookVariables))
)]
pub async fn webhook_variables() -> Json<WebhookVariables> {
    Json(WebhookVariables {
        variables: mediarr_notifications::request::WEBHOOK_VARIABLES.iter().map(|v| v.to_string()).collect(),
        template: mediarr_notifications::request::DEFAULT_WEBHOOK_TEMPLATE.into(),
    })
}

#[derive(Debug, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct WebhookVariables {
    pub variables: Vec<String>,
    pub template: String,
}

pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::new()
        .routes(routes!(push_info))
        .routes(routes!(my_subscriptions, register_subscription, delete_my_subscription))
        .routes(routes!(user_subscriptions, delete_user_subscription))
        .routes(routes!(user_subscription))
        .routes(routes!(webhook_variables))
        .routes(routes!(kinds))
        .routes(routes!(apprise_services))
        .routes(routes!(list, create))
        .routes(routes!(test_new))
        .routes(routes!(test_all))
        .routes(routes!(action))
        .routes(routes!(get, update, delete))
        .routes(routes!(test_stored))
        .routes(routes!(test_saved))
}
