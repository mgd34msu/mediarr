//! Subtitles: their settings, language profiles and providers, the subtitles of each title,
//! searching, downloading, uploading and changing them, and what is wanted, done and
//! blacklisted.

use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_core::paging::Page;
use mediarr_subtitles::model::*;
use mediarr_subtitles::mods::SubtitleModInfo;
use mediarr_subtitles::pool::SubtitleProviderStatus;
use mediarr_subtitles::profiles::{SubtitleProfile, SubtitleProfileInput};
use mediarr_subtitles::settings::{SubtitleSecretsChange, SubtitleSecretsView, SubtitleSettings};
use mediarr_subtitles::{Error, Subtitles};
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

use super::library::LargeBody;
use super::{ApiError, ApiResult, Body, Path, Query, answers};

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match error {
            Error::NotFound(_) => Self::not_found(error.to_string()),
            Error::Invalid(_) => Self::invalid(error.to_string()),
            Error::Conflict(_) => {
                Self { status: StatusCode::CONFLICT, code: "conflict", message: error.to_string() }
            }
            Error::Unavailable(_) | Error::Provider(_) => Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "unavailable",
                message: error.to_string(),
            },
            Error::Fs(e) if e.is_safe_mode() => Self {
                status: StatusCode::FORBIDDEN,
                code: "safe_mode",
                message: format!("Safe mode is on, so this was not done: {e}"),
            },
            Error::Fs(e) => mediarr_core::Error::Fs(e).into(),
            Error::Core(error) => error.into(),
            Error::Db(error) => mediarr_core::Error::Query(error).into(),
            Error::Internal(message) => mediarr_core::Error::Internal(message).into(),
        }
    }
}

/// `unavailable`: a provider, a translator or a program could not do what was asked. The
/// message says which and why.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 503)]
pub struct Unavailable(pub super::ErrorBody);

/// `safe_mode`: safe mode is on, so no file was written or removed.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 403)]
pub struct SafeMode(pub super::ErrorBody);

type WantedPage = Page<SubtitleWantedItem>;
type HistoryPage = Page<SubtitleHistoryItem>;
type BlacklistPage = Page<SubtitleBlacklistItem>;

fn service(core: &Core) -> Result<Arc<Subtitles>, ApiError> {
    core.service::<Subtitles>()
        .ok_or_else(|| mediarr_core::Error::Internal("the subtitle service is not running".into()).into())
}

// ----- settings ----------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/subtitle/settings",
    operation_id = "getSubtitleSettings",
    tag = "Subtitles",
    responses((status = 200, description = "The settings", body = SubtitleSettings), answers::Internal)
)]
pub async fn get_settings(State(core): State<Core>) -> ApiResult<SubtitleSettings> {
    Ok(Json(service(&core)?.settings()))
}

#[utoipa::path(
    put,
    path = "/subtitle/settings",
    operation_id = "putSubtitleSettings",
    tag = "Subtitles",
    request_body = SubtitleSettings,
    responses(
        (status = 200, description = "The saved settings", body = SubtitleSettings),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn put_settings(
    State(core): State<Core>,
    Body(input): Body<SubtitleSettings>,
) -> ApiResult<SubtitleSettings> {
    Ok(Json(service(&core)?.save_settings(input).await?))
}

/// Which secrets (translator keys, captcha services, the webhook password) are set; never
/// what they are.
#[utoipa::path(
    get,
    path = "/subtitle/secrets",
    operation_id = "getSubtitleSecrets",
    tag = "Subtitles",
    responses((status = 200, description = "Which are set", body = SubtitleSecretsView), answers::Internal)
)]
pub async fn get_secrets(State(core): State<Core>) -> ApiResult<SubtitleSecretsView> {
    Ok(Json(service(&core)?.secrets_view()))
}

/// Changes secrets: a field left out keeps what is saved, an empty one clears it.
#[utoipa::path(
    put,
    path = "/subtitle/secrets",
    operation_id = "putSubtitleSecrets",
    tag = "Subtitles",
    request_body = SubtitleSecretsChange,
    responses(
        (status = 200, description = "Which are set", body = SubtitleSecretsView),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn put_secrets(
    State(core): State<Core>,
    Body(input): Body<SubtitleSecretsChange>,
) -> ApiResult<SubtitleSecretsView> {
    Ok(Json(service(&core)?.save_secrets(input).await?))
}

/// Calls the external webhook with the settings given (or the saved ones).
#[utoipa::path(
    post,
    path = "/subtitle/settings/test-webhook",
    operation_id = "testSubtitleWebhook",
    tag = "Subtitles",
    request_body = SubtitleSettingsTestInput,
    responses(
        (status = 200, description = "How it went", body = SubtitleTestResult),
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn test_webhook(
    State(core): State<Core>,
    Body(input): Body<SubtitleSettingsTestInput>,
) -> ApiResult<SubtitleTestResult> {
    Ok(Json(service(&core)?.test_webhook(input.settings).await))
}

/// Translates a test line with the translator of the settings given (or the saved ones).
#[utoipa::path(
    post,
    path = "/subtitle/settings/test-translation",
    operation_id = "testSubtitleTranslation",
    tag = "Subtitles",
    request_body = SubtitleSettingsTestInput,
    responses(
        (status = 200, description = "How it went", body = SubtitleTestResult),
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn test_translation(
    State(core): State<Core>,
    Body(input): Body<SubtitleSettingsTestInput>,
) -> ApiResult<SubtitleTestResult> {
    Ok(Json(service(&core)?.test_translation(input.settings).await))
}

/// Asks the lapse aligner of the settings given (or the saved ones) for its version.
#[utoipa::path(
    post,
    path = "/subtitle/settings/test-lapse",
    operation_id = "testSubtitleLapse",
    tag = "Subtitles",
    request_body = SubtitleSettingsTestInput,
    responses(
        (status = 200, description = "How it went", body = SubtitleTestResult),
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn test_lapse(
    State(core): State<Core>,
    Body(input): Body<SubtitleSettingsTestInput>,
) -> ApiResult<SubtitleTestResult> {
    Ok(Json(service(&core)?.test_lapse(input.settings).await))
}

/// The `payload` field of a `multipart/form-data` body.
fn multipart_field(content_type: &str, body: &[u8], name: &str) -> Option<String> {
    let boundary =
        content_type.split(';').map(str::trim).find_map(|p| p.strip_prefix("boundary="))?.trim_matches('"');
    let delimiter = format!("--{boundary}");
    let text = String::from_utf8_lossy(body);
    for part in text.split(delimiter.as_str()) {
        let Some((head, value)) = part.split_once("\r\n\r\n") else { continue };
        let named = head.lines().any(|l| {
            l.to_ascii_lowercase().starts_with("content-disposition")
                && l.contains(&format!("name=\"{name}\""))
        });
        if named {
            return Some(value.strip_suffix("\r\n").unwrap_or(value).to_string());
        }
    }
    None
}

/// Plex calls this when something happens on its server; when playback of an episode or a
/// film starts, its missing subtitles are searched for. Give Plex this address with `apikey`
/// in its query.
#[utoipa::path(
    post,
    path = "/subtitle/webhook/plex",
    operation_id = "subtitlePlexWebhook",
    tag = "Subtitles",
    request_body(content = String, content_type = "multipart/form-data", description = "Plex's webhook form, the event as JSON in its `payload` field"),
    responses(
        (status = 200, description = "What the event led to", body = SubtitlePlexWebhookResult),
        answers::Invalid,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::Internal
    )
)]
pub async fn plex_webhook(
    State(core): State<Core>,
    headers: axum::http::HeaderMap,
    body: axum::body::Body,
) -> ApiResult<SubtitlePlexWebhookResult> {
    let bytes = axum::body::to_bytes(body, 32 * 1024 * 1024)
        .await
        .map_err(|_| ApiError::invalid("The webhook body could not be read"))?;
    let content_type = headers
        .get(axum::http::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or_default()
        .to_string();
    let payload = if content_type.starts_with("multipart/") {
        multipart_field(&content_type, &bytes, "payload")
    } else if content_type.starts_with("application/x-www-form-urlencoded") {
        url::form_urlencoded::parse(&bytes).find(|(k, _)| k == "payload").map(|(_, v)| v.into_owned())
    } else {
        Some(String::from_utf8_lossy(&bytes).into_owned())
    };
    let Some(payload) = payload.filter(|p| !p.trim().is_empty()) else {
        return Err(ApiError::invalid("No payload found in request"));
    };
    let payload: serde_json::Value =
        serde_json::from_str(&payload).map_err(|_| ApiError::invalid("Invalid JSON payload"))?;
    Ok(Json(service(&core)?.plex_webhook(&payload).await?))
}

/// The name of the API keys made for the Plex webhook.
const PLEX_WEBHOOK_KEY: &str = "Plex webhook";

/// The Plex webhook that starts subtitle searches when playback starts, as the Plex account
/// has it.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlexWebhookState {
    /// The Plex server whose account was asked.
    pub server: String,
    /// The address Plex calls, without its key; none until the application URL is set
    /// under General.
    #[schema(required = true)]
    pub address: Option<String>,
    /// The account has a webhook that calls this address.
    pub registered: bool,
    /// The account's other webhooks.
    pub others: Vec<String>,
}

fn plex_hook_address(core: &Core) -> Option<String> {
    let host: mediarr_core::host::HostSettings = core.settings().get();
    host.application_url().map(|url| format!("{url}/api/v1/subtitle/webhook/plex"))
}

fn plex_hook_state(core: &Core, server: String, hooks: &[String]) -> PlexWebhookState {
    let address = plex_hook_address(core);
    let ours = |hook: &String| address.as_deref().is_some_and(|a| hook.starts_with(a));
    PlexWebhookState {
        server,
        registered: hooks.iter().any(ours),
        others: hooks.iter().filter(|hook| !ours(hook)).cloned().collect(),
        address,
    }
}

fn media_servers(core: &Core) -> Result<Arc<mediarr_mediaservers::MediaServers>, ApiError> {
    core.service::<mediarr_mediaservers::MediaServers>()
        .ok_or_else(|| mediarr_core::Error::Internal("the media server service is not running".into()).into())
}

/// Whether the Plex account of the first Plex server has the webhook that starts subtitle
/// searches when playback starts (Bazarr's Plex webhook list).
#[utoipa::path(
    get,
    path = "/subtitle/plex/webhook",
    operation_id = "subtitlePlexWebhookState",
    tag = "Subtitles",
    responses(
        (status = 200, description = "The webhook as the account has it", body = PlexWebhookState),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn plex_webhook_state(State(core): State<Core>) -> ApiResult<PlexWebhookState> {
    let (server, hooks) = media_servers(&core)?.plex_webhooks().await?;
    Ok(Json(plex_hook_state(&core, server, &hooks)))
}

/// Adds the webhook that starts subtitle searches when playback starts to the Plex account of
/// the first Plex server, with an API key of its own made for the caller (Bazarr's Plex
/// webhook create). The application URL under General must be set, and reachable by Plex.
#[utoipa::path(
    post,
    path = "/subtitle/plex/webhook",
    operation_id = "createSubtitlePlexWebhook",
    tag = "Subtitles",
    responses(
        (status = 200, description = "The webhook as the account has it now", body = PlexWebhookState),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn create_plex_webhook(
    State(core): State<Core>,
    crate::auth::Caller(identity): crate::auth::Caller,
) -> ApiResult<PlexWebhookState> {
    let Some(address) = plex_hook_address(&core) else {
        return Err(ApiError::invalid(
            "Set the application URL under General first: Plex calls Mediarr at that address",
        ));
    };
    let servers = media_servers(&core)?;
    let (server, hooks) = servers.plex_webhooks().await?;
    if hooks.iter().any(|hook| hook.starts_with(&address)) {
        return Ok(Json(plex_hook_state(&core, server, &hooks)));
    }
    let users = super::auth::users(&core)?;
    let key = users.create_api_key(identity.id(), PLEX_WEBHOOK_KEY).await?;
    let mut wanted = hooks.clone();
    wanted.push(format!("{address}?apikey={}", key.secret));
    match servers.set_plex_webhooks(&wanted).await {
        Ok((server, hooks)) => Ok(Json(plex_hook_state(&core, server, &hooks))),
        Err(error) => {
            // The key is of no use without the webhook.
            if let Err(cleanup) = users.delete_api_key(identity.id(), key.key.id).await {
                tracing::warn!(error = %cleanup, "the API key made for the Plex webhook could not be removed");
            }
            Err(error.into())
        }
    }
}

/// Removes the webhook that starts subtitle searches from the Plex account of the first Plex
/// server, and the caller's API keys made for it (Bazarr's Plex webhook delete).
#[utoipa::path(
    delete,
    path = "/subtitle/plex/webhook",
    operation_id = "deleteSubtitlePlexWebhook",
    tag = "Subtitles",
    responses(
        (status = 200, description = "The webhook as the account has it now", body = PlexWebhookState),
        answers::Invalid,
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn delete_plex_webhook(
    State(core): State<Core>,
    crate::auth::Caller(identity): crate::auth::Caller,
) -> ApiResult<PlexWebhookState> {
    let servers = media_servers(&core)?;
    let (server, hooks) = servers.plex_webhooks().await?;
    let marker = "/api/v1/subtitle/webhook/plex";
    let (ours, kept): (Vec<String>, Vec<String>) = hooks.into_iter().partition(|hook| hook.contains(marker));
    if ours.is_empty() {
        return Ok(Json(plex_hook_state(&core, server, &kept)));
    }
    let (server, hooks) = servers.set_plex_webhooks(&kept).await?;
    let secrets: Vec<String> = ours
        .iter()
        .filter_map(|hook| url::Url::parse(hook).ok())
        .filter_map(|url| url.query_pairs().find(|(k, _)| k == "apikey").map(|(_, v)| v.into_owned()))
        .collect();
    let users = super::auth::users(&core)?;
    for key in users.api_keys(identity.id()).await? {
        if key.name == PLEX_WEBHOOK_KEY && secrets.iter().any(|secret| secret.starts_with(&key.prefix)) {
            users.delete_api_key(identity.id(), key.id).await?;
        }
    }
    Ok(Json(plex_hook_state(&core, server, &hooks)))
}

/// An autopulse configuration for the first Plex server, from the template autopulse serves at
/// the external webhook's address (Bazarr's Plex autopulse config).
#[utoipa::path(
    get,
    path = "/subtitle/plex/autopulse",
    operation_id = "subtitleAutopulseConfig",
    tag = "Subtitles",
    responses(
        (status = 200, description = "The configuration", body = mediarr_subtitles::output::AutopulseConfig),
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn autopulse_config(
    State(core): State<Core>,
) -> ApiResult<mediarr_subtitles::output::AutopulseConfig> {
    Ok(Json(service(&core)?.autopulse_config().await?))
}

/// The languages subtitles can be in.
#[utoipa::path(
    get,
    path = "/subtitle/language",
    operation_id = "listSubtitleLanguages",
    tag = "Subtitles",
    responses((status = 200, description = "The languages", body = Vec<SubtitleLanguageOption>), answers::Internal)
)]
pub async fn languages(State(core): State<Core>) -> ApiResult<Vec<SubtitleLanguageOption>> {
    Ok(Json(service(&core)?.languages()))
}

/// Reads the language, season and episode from the names of subtitle files, so that several
/// uploaded at once can each be put with the right episode (Bazarr's subtitles info).
#[utoipa::path(
    post,
    path = "/subtitle/info",
    operation_id = "subtitleNameInfo",
    tag = "Subtitles",
    request_body = SubtitleNames,
    responses(
        (status = 200, description = "What each name says", body = Vec<SubtitleNameInfo>),
        answers::Invalid,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::OtherSite,
        answers::Internal
    )
)]
pub async fn name_info(Body(names): Body<SubtitleNames>) -> ApiResult<Vec<SubtitleNameInfo>> {
    if names.file_names.len() > 1000 {
        return Err(ApiError::invalid("At most 1000 names are read at once"));
    }
    Ok(Json(names.file_names.iter().map(|name| SubtitleNameInfo::of(name)).collect()))
}

/// The modifications that can be made to subtitles, with their settings.
#[utoipa::path(
    get,
    path = "/subtitle/mod",
    operation_id = "listSubtitleMods",
    tag = "Subtitles",
    responses((status = 200, description = "The modifications", body = Vec<SubtitleModInfo>), answers::Internal)
)]
pub async fn mods(State(core): State<Core>) -> ApiResult<Vec<SubtitleModInfo>> {
    Ok(Json(service(&core)?.mod_infos()))
}

// ----- profiles ----------------------------------------------------------------------------

#[utoipa::path(
    get,
    path = "/subtitle/profile",
    operation_id = "listSubtitleProfiles",
    tag = "Subtitles",
    responses((status = 200, description = "The language profiles", body = Vec<SubtitleProfile>), answers::Internal)
)]
pub async fn list_profiles(State(core): State<Core>) -> ApiResult<Vec<SubtitleProfile>> {
    Ok(Json(service(&core)?.profiles().await?))
}

#[utoipa::path(
    post,
    path = "/subtitle/profile",
    operation_id = "createSubtitleProfile",
    tag = "Subtitles",
    request_body = SubtitleProfileInput,
    responses(
        (status = 201, description = "The profile", body = SubtitleProfile),
        answers::Invalid,
        answers::OtherSite,
        answers::Conflict,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_profile(
    State(core): State<Core>,
    Body(input): Body<SubtitleProfileInput>,
) -> Result<(StatusCode, Json<SubtitleProfile>), ApiError> {
    Ok((StatusCode::CREATED, Json(service(&core)?.create_profile(input).await?)))
}

#[utoipa::path(
    get,
    path = "/subtitle/profile/{id}",
    operation_id = "getSubtitleProfile",
    tag = "Subtitles",
    params(("id", description = "Id of the profile")),
    responses((status = 200, description = "The profile", body = SubtitleProfile), answers::NotFound, answers::Internal)
)]
pub async fn get_profile(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<SubtitleProfile> {
    Ok(Json(service(&core)?.profile(id).await?))
}

#[utoipa::path(
    put,
    path = "/subtitle/profile/{id}",
    operation_id = "updateSubtitleProfile",
    tag = "Subtitles",
    params(("id", description = "Id of the profile")),
    request_body = SubtitleProfileInput,
    responses(
        (status = 200, description = "The profile", body = SubtitleProfile),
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
pub async fn update_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<SubtitleProfileInput>,
) -> ApiResult<SubtitleProfile> {
    Ok(Json(service(&core)?.update_profile(id, input).await?))
}

/// Removes a profile; the titles that had it are left without one.
#[utoipa::path(
    delete,
    path = "/subtitle/profile/{id}",
    operation_id = "deleteSubtitleProfile",
    tag = "Subtitles",
    params(("id", description = "Id of the profile")),
    responses(
        (status = 204, description = "The profile is gone"),
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn delete_profile(State(core): State<Core>, Path(id): Path<i64>) -> Result<StatusCode, ApiError> {
    service(&core)?.delete_profile(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- providers ---------------------------------------------------------------------------

/// Every provider, with its form and its saved settings (secrets only said to be set).
#[utoipa::path(
    get,
    path = "/subtitle/provider",
    operation_id = "listSubtitleProviders",
    tag = "Subtitles",
    responses((status = 200, description = "The providers", body = Vec<SubtitleProviderView>), answers::Internal)
)]
pub async fn list_providers(State(core): State<Core>) -> ApiResult<Vec<SubtitleProviderView>> {
    Ok(Json(service(&core)?.providers()))
}

/// Saves a provider's settings. A password left out or empty keeps its saved value.
#[utoipa::path(
    put,
    path = "/subtitle/provider/{key}",
    operation_id = "updateSubtitleProvider",
    tag = "Subtitles",
    params(("key", description = "The provider's key, such as `opensubtitlescom`")),
    request_body = SubtitleProviderInput,
    responses(
        (status = 200, description = "The provider", body = SubtitleProviderView),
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
pub async fn update_provider(
    State(core): State<Core>,
    Path(key): Path<String>,
    Body(input): Body<SubtitleProviderInput>,
) -> ApiResult<SubtitleProviderView> {
    Ok(Json(service(&core)?.save_provider(&key, input).await?))
}

/// Signs in to a provider, or reaches it, with the settings given over the saved ones.
#[utoipa::path(
    post,
    path = "/subtitle/provider/{key}/test",
    operation_id = "testSubtitleProvider",
    tag = "Subtitles",
    params(("key", description = "The provider's key")),
    request_body = SubtitleProviderInput,
    responses(
        (status = 200, description = "How it went", body = SubtitleTestResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn test_provider(
    State(core): State<Core>,
    Path(key): Path<String>,
    Body(input): Body<SubtitleProviderInput>,
) -> ApiResult<SubtitleTestResult> {
    Ok(Json(service(&core)?.test_provider(&key, input).await?))
}

/// How the enabled providers are doing: which are left alone after errors, until when and why.
#[utoipa::path(
    get,
    path = "/subtitle/provider/status",
    operation_id = "listSubtitleProviderStatus",
    tag = "Subtitles",
    responses((status = 200, description = "The providers' status", body = Vec<SubtitleProviderStatus>), answers::Internal)
)]
pub async fn provider_status(State(core): State<Core>) -> ApiResult<Vec<SubtitleProviderStatus>> {
    Ok(Json(service(&core)?.provider_status().await?))
}

/// Stops leaving a provider (or every provider) alone after errors.
#[utoipa::path(
    post,
    path = "/subtitle/provider/reset",
    operation_id = "resetSubtitleProviders",
    tag = "Subtitles",
    request_body = SubtitleThrottleResetInput,
    responses(
        (status = 204, description = "Done"),
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Invalid,
        answers::Internal
    )
)]
pub async fn reset_providers(
    State(core): State<Core>,
    Body(input): Body<SubtitleThrottleResetInput>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.reset_throttle(input.provider.as_deref()).await?;
    Ok(StatusCode::NO_CONTENT)
}

// ----- a title's subtitles -------------------------------------------------------------------

/// The subtitles of a title's media files, what each misses, and the title's profile.
#[utoipa::path(
    get,
    path = "/subtitle/title/{id}",
    operation_id = "getTitleSubtitles",
    tag = "Subtitles",
    params(("id", description = "Id of the title")),
    responses((status = 200, description = "The subtitles", body = SubtitleTitleOverview), answers::NotFound, answers::Internal)
)]
pub async fn title(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<SubtitleTitleOverview> {
    Ok(Json(service(&core)?.title_overview(id).await?))
}

/// Sets a title's language profile, or has it use its media type's default.
#[utoipa::path(
    put,
    path = "/subtitle/title/{id}/profile",
    operation_id = "setTitleSubtitleProfile",
    tag = "Subtitles",
    params(("id", description = "Id of the title")),
    request_body = SubtitleTitleProfileInput,
    responses(
        (status = 200, description = "The subtitles", body = SubtitleTitleOverview),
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
pub async fn set_title_profile(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<SubtitleTitleProfileInput>,
) -> ApiResult<SubtitleTitleOverview> {
    Ok(Json(service(&core)?.set_title_profile(id, input).await?))
}

/// Asks the providers for subtitles of a media file, without downloading any. The results
/// can be downloaded for an hour.
#[utoipa::path(
    post,
    path = "/subtitle/file/{id}/search",
    operation_id = "searchFileSubtitles",
    tag = "Subtitles",
    params(("id", description = "Id of the media file")),
    request_body = SubtitleSearchInput,
    responses(
        (status = 200, description = "What the providers have", body = SubtitleSearchAnswer),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn search_file(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<SubtitleSearchInput>,
) -> ApiResult<SubtitleSearchAnswer> {
    Ok(Json(service(&core)?.manual_search(id, input).await?))
}

/// Downloads a result of a manual search beside the media file.
#[utoipa::path(
    post,
    path = "/subtitle/file/{id}/download",
    operation_id = "downloadFileSubtitle",
    tag = "Subtitles",
    params(("id", description = "Id of the media file")),
    request_body = SubtitleDownloadInput,
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        Unavailable,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn download_file(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<SubtitleDownloadInput>,
) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.manual_download(id, input).await?))
}

/// Writes a subtitle file sent as base64 (or an archive holding one) beside the media file.
#[utoipa::path(
    post,
    path = "/subtitle/file/{id}/upload",
    operation_id = "uploadFileSubtitle",
    tag = "Subtitles",
    params(("id", description = "Id of the media file")),
    request_body = SubtitleUploadInput,
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn upload_file(
    State(core): State<Core>,
    Path(id): Path<i64>,
    LargeBody(input): LargeBody<SubtitleUploadInput>,
) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.upload(id, input).await?))
}

// ----- one subtitle -------------------------------------------------------------------------

/// The text of a subtitle file.
#[utoipa::path(
    get,
    path = "/subtitle/track/{id}/content",
    operation_id = "getSubtitleContent",
    tag = "Subtitles",
    params(("id", description = "Id of the subtitle")),
    responses(
        (status = 200, description = "The text", body = SubtitleContent),
        answers::Invalid,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn content(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<SubtitleContent> {
    Ok(Json(service(&core)?.content(id).await?))
}

/// Deletes a subtitle file.
#[utoipa::path(
    delete,
    path = "/subtitle/track/{id}",
    operation_id = "deleteSubtitle",
    tag = "Subtitles",
    params(("id", description = "Id of the subtitle")),
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        answers::Internal
    )
)]
pub async fn delete_track(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.delete_track(id).await?))
}

/// Applies modifications (Sub-Zero's mods) to a subtitle file.
#[utoipa::path(
    post,
    path = "/subtitle/track/{id}/mods",
    operation_id = "modifySubtitle",
    tag = "Subtitles",
    params(("id", description = "Id of the subtitle")),
    request_body = SubtitleModsInput,
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn modify(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<SubtitleModsInput>,
) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.apply_mods(id, input).await?))
}

/// Aligns a subtitle file to the media file's audio, or to another subtitle.
#[utoipa::path(
    post,
    path = "/subtitle/track/{id}/sync",
    operation_id = "syncSubtitle",
    tag = "Subtitles",
    params(("id", description = "Id of the subtitle")),
    request_body = SubtitleSyncInput,
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        Unavailable,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn sync(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<SubtitleSyncInput>,
) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.sync_track(id, input).await?))
}

/// Translates a subtitle file into another language, written beside it.
#[utoipa::path(
    post,
    path = "/subtitle/track/{id}/translate",
    operation_id = "translateSubtitle",
    tag = "Subtitles",
    params(("id", description = "Id of the subtitle")),
    request_body = SubtitleTranslateInput,
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        Unavailable,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn translate(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Body(input): Body<SubtitleTranslateInput>,
) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.translate_track(id, &input.language).await?))
}

/// Takes a text subtitle track out of the media file into a file beside it.
#[utoipa::path(
    post,
    path = "/subtitle/track/{id}/extract",
    operation_id = "extractSubtitle",
    tag = "Subtitles",
    params(("id", description = "Id of the subtitle track")),
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        Unavailable,
        answers::Internal
    )
)]
pub async fn extract(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.extract_track(id).await?))
}

// ----- lists --------------------------------------------------------------------------------

/// The subtitles media files miss, as their profiles say.
#[utoipa::path(
    get,
    path = "/subtitle/wanted",
    operation_id = "listWantedSubtitles",
    tag = "Subtitles",
    params(SubtitleWantedQuery),
    responses((status = 200, description = "A page of them", body = WantedPage), answers::Invalid, answers::Internal)
)]
pub async fn wanted(
    State(core): State<Core>,
    Query(query): Query<SubtitleWantedQuery>,
) -> ApiResult<Page<SubtitleWantedItem>> {
    Ok(Json(service(&core)?.wanted(&query).await?))
}

/// How many films and episodes miss subtitles.
#[utoipa::path(
    get,
    path = "/subtitle/wanted/count",
    operation_id = "countWantedSubtitles",
    tag = "Subtitles",
    responses((status = 200, description = "The counts", body = SubtitleWantedCounts), answers::Internal)
)]
pub async fn wanted_count(State(core): State<Core>) -> ApiResult<SubtitleWantedCounts> {
    Ok(Json(service(&core)?.wanted_counts().await?))
}

/// What was done with subtitles, newest first.
#[utoipa::path(
    get,
    path = "/subtitle/history",
    operation_id = "listSubtitleHistory",
    tag = "Subtitles",
    params(SubtitleHistoryQuery),
    responses((status = 200, description = "A page of it", body = HistoryPage), answers::Invalid, answers::Internal)
)]
pub async fn history(
    State(core): State<Core>,
    Query(query): Query<SubtitleHistoryQuery>,
) -> ApiResult<Page<SubtitleHistoryItem>> {
    Ok(Json(service(&core)?.history(&query).await?))
}

/// Downloads by day, provider and language.
#[utoipa::path(
    get,
    path = "/subtitle/history/stats",
    operation_id = "getSubtitleHistoryStats",
    tag = "Subtitles",
    params(SubtitleStatsQuery),
    responses((status = 200, description = "The statistics", body = SubtitleHistoryStats), answers::Internal)
)]
pub async fn history_stats(
    State(core): State<Core>,
    Query(query): Query<SubtitleStatsQuery>,
) -> ApiResult<SubtitleHistoryStats> {
    Ok(Json(service(&core)?.history_stats(&query).await?))
}

/// Puts the subtitle a history record is of on the blacklist; optionally deletes it and
/// searches for another.
#[utoipa::path(
    post,
    path = "/subtitle/history/blacklist",
    operation_id = "blacklistSubtitle",
    tag = "Subtitles",
    request_body = SubtitleBlacklistInput,
    responses(
        (status = 200, description = "What was done", body = SubtitleActionResult),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        SafeMode,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn blacklist_history(
    State(core): State<Core>,
    Body(input): Body<SubtitleBlacklistInput>,
) -> ApiResult<SubtitleActionResult> {
    Ok(Json(service(&core)?.blacklist_history(input).await?))
}

/// The subtitles that are not downloaded again.
#[utoipa::path(
    get,
    path = "/subtitle/blacklist",
    operation_id = "listSubtitleBlacklist",
    tag = "Subtitles",
    params(SubtitleBlacklistQuery),
    responses((status = 200, description = "A page of it", body = BlacklistPage), answers::Invalid, answers::Internal)
)]
pub async fn blacklist(
    State(core): State<Core>,
    Query(query): Query<SubtitleBlacklistQuery>,
) -> ApiResult<Page<SubtitleBlacklistItem>> {
    Ok(Json(service(&core)?.blacklist(query.page, query.page_size).await?))
}

/// Empties the blacklist.
#[utoipa::path(
    delete,
    path = "/subtitle/blacklist",
    operation_id = "clearSubtitleBlacklist",
    tag = "Subtitles",
    responses((status = 204, description = "The blacklist is empty"), answers::OtherSite, answers::Conflict, answers::Internal)
)]
pub async fn clear_blacklist(State(core): State<Core>) -> Result<StatusCode, ApiError> {
    service(&core)?.remove_blacklisted(None).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Takes one subtitle off the blacklist.
#[utoipa::path(
    delete,
    path = "/subtitle/blacklist/{id}",
    operation_id = "removeSubtitleBlacklistItem",
    tag = "Subtitles",
    params(("id", description = "Id of the blacklist item")),
    responses((status = 204, description = "It is off the blacklist"), answers::OtherSite, answers::Conflict, answers::Internal)
)]
pub async fn remove_blacklisted(
    State(core): State<Core>,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    service(&core)?.remove_blacklisted(Some(id)).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn routes() -> OpenApiRouter<Core> {
    OpenApiRouter::new()
        .routes(routes!(get_settings, put_settings))
        .routes(routes!(get_secrets, put_secrets))
        .routes(routes!(test_webhook))
        .routes(routes!(test_translation))
        .routes(routes!(test_lapse))
        .routes(routes!(plex_webhook))
        .routes(routes!(languages))
        .routes(routes!(name_info))
        .routes(routes!(plex_webhook_state, create_plex_webhook, delete_plex_webhook))
        .routes(routes!(autopulse_config))
        .routes(routes!(mods))
        .routes(routes!(list_profiles, create_profile))
        .routes(routes!(get_profile, update_profile, delete_profile))
        .routes(routes!(list_providers))
        .routes(routes!(provider_status))
        .routes(routes!(reset_providers))
        .routes(routes!(update_provider))
        .routes(routes!(test_provider))
        .routes(routes!(title))
        .routes(routes!(set_title_profile))
        .routes(routes!(search_file))
        .routes(routes!(download_file))
        .routes(routes!(upload_file))
        .routes(routes!(content))
        .routes(routes!(delete_track))
        .routes(routes!(modify))
        .routes(routes!(sync))
        .routes(routes!(translate))
        .routes(routes!(extract))
        .routes(routes!(wanted))
        .routes(routes!(wanted_count))
        .routes(routes!(history))
        .routes(routes!(history_stats))
        .routes(routes!(blacklist_history))
        .routes(routes!(blacklist, clear_blacklist))
        .routes(routes!(remove_blacklisted))
}
