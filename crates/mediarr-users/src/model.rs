//! What the API takes and gives for users, sign-in, requests, issues and discovery.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
use mediarr_mediaservers::model::MediaServerPresence;
use mediarr_metadata::discover::DiscoverHit;
use mediarr_metadata::model::{Artist, Movie, Series};

use crate::settings::{AuthMethod, UserQuotaLimit};

/// How a user signs in.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum UserType {
    #[default]
    Local,
    Plex,
    Jellyfin,
    Emby,
    /// Signs in with an OpenID Connect provider.
    Oidc,
}

impl UserType {
    pub fn as_str(self) -> &'static str {
        match self {
            UserType::Local => "local",
            UserType::Plex => "plex",
            UserType::Jellyfin => "jellyfin",
            UserType::Emby => "emby",
            UserType::Oidc => "oidc",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "plex" => UserType::Plex,
            "jellyfin" => UserType::Jellyfin,
            "emby" => UserType::Emby,
            "oidc" => UserType::Oidc,
            _ => UserType::Local,
        }
    }
}

/// A user as others see them on a request or a comment.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserBrief {
    pub id: i64,
    pub display_name: String,
    /// Where their picture is served, relative to the API.
    #[schema(required = true)]
    pub avatar: Option<String>,
}

/// What a user is told about events, and where.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct UserNotificationSettings {
    /// The events the user wants to hear about. Empty means every event that concerns them.
    pub types: Vec<NotificationType>,
    /// Where email goes, when it is not the user's own address.
    #[schema(required = true)]
    pub email: Option<String>,
    /// The user's Discord id, to be mentioned.
    #[schema(required = true)]
    pub discord_id: Option<String>,
    /// The Telegram chat to write to.
    #[schema(required = true)]
    pub telegram_chat_id: Option<String>,
    pub telegram_silent: bool,
    /// The Pushover user key.
    #[schema(required = true)]
    pub pushover_user_key: Option<String>,
    /// Whether the browser's push notifications are wanted.
    pub web_push: bool,
    /// The events wanted by each way of delivery (`email`, `discord`, `telegram`, `pushover`,
    /// `pushbullet`, `webpush`). A way left out takes `types`.
    pub agent_types: BTreeMap<String, Vec<NotificationType>>,
    /// More Discord user ids to mention, besides `discord_id`.
    pub discord_ids: Vec<String>,
    /// The thread (topic) of the Telegram chat to write in.
    #[schema(required = true)]
    pub telegram_thread_id: Option<String>,
    /// The Pushover application the user's own messages are sent through; the installation's
    /// when left empty. A saved one is shown as `********`, and sending that back keeps it.
    #[schema(required = true)]
    pub pushover_application_token: Option<String>,
    /// The Pushover sound; the device's own when left empty.
    #[schema(required = true)]
    pub pushover_sound: Option<String>,
    /// The Pushbullet access token messages to the user are sent with. A saved one is shown
    /// as `********`, and sending that back keeps it.
    #[schema(required = true)]
    pub pushbullet_access_token: Option<String>,
    /// The user's public PGP key, which email to them is encrypted with.
    #[schema(required = true)]
    pub pgp_key: Option<String>,
}

/// What a saved token is shown as: once stored it is not given out again.
const SECRET_MASK: &str = "********";

impl UserNotificationSettings {
    fn secrets(&mut self) -> [&mut Option<String>; 2] {
        [&mut self.pushover_application_token, &mut self.pushbullet_access_token]
    }

    /// Whether a token came back as it is shown, so that the stored one has to take its
    /// place.
    pub(crate) fn holds_mask(&mut self) -> bool {
        self.secrets().iter().any(|secret| secret.as_deref() == Some(SECRET_MASK))
    }

    /// Puts the stored tokens where the mask was sent.
    pub(crate) fn keep_secrets(&mut self, mut stored: Self) {
        for (sent, stored) in self.secrets().into_iter().zip(stored.secrets()) {
            if sent.as_deref() == Some(SECRET_MASK) {
                *sent = stored.take();
            }
        }
    }
}

/// A user's settings as they are given out, to them as well as to those who manage users.
fn without_secrets<S: serde::Serializer>(
    preferences: &UserPreferences,
    serializer: S,
) -> std::result::Result<S::Ok, S::Error> {
    let mut shown = preferences.clone();
    for secret in shown.notifications.secrets() {
        if secret.as_deref().is_some_and(|token| !token.is_empty()) {
            *secret = Some(SECRET_MASK.to_string());
        }
    }
    serde::Serialize::serialize(&shown, serializer)
}

/// The ways of delivering to a user that they can choose events for.
pub const USER_AGENTS: [&str; 6] = ["email", "webpush", "discord", "telegram", "pushover", "pushbullet"];

/// What a user's requests of one media type get unless they say otherwise.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct UserMediaDefaults {
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    #[schema(required = true)]
    pub four_k_profile_id: Option<i64>,
    #[schema(required = true)]
    pub four_k_root_folder_id: Option<i64>,
    pub tags: Vec<i64>,
}

/// A user's own settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct UserPreferences {
    /// The language of the interface, as a code (`en`, `de`, `pt-BR`); empty for the installation's.
    pub locale: String,
    /// The region Discover lists for this user (ISO 3166); empty for the installation's.
    pub discover_region: String,
    /// The original languages Discover lists for this user, `|`-separated codes.
    pub original_language: String,
    pub notifications: UserNotificationSettings,
    /// Request defaults by media type.
    pub defaults: BTreeMap<String, UserMediaDefaults>,
    /// The user's own request limits by media type; a media type left out uses the
    /// installation's.
    pub quotas: BTreeMap<String, UserQuotaLimit>,
    /// Whether films on the user's Plex watchlist are requested by themselves.
    pub watchlist_sync_movies: bool,
    /// Whether series on the user's Plex watchlist are requested by themselves.
    pub watchlist_sync_series: bool,
}

/// A user, as managers and the user themselves see them.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserView {
    pub id: i64,
    pub username: String,
    pub display_name: String,
    #[schema(required = true)]
    pub email: Option<String>,
    /// Where their picture is served, relative to the API.
    #[schema(required = true)]
    pub avatar: Option<String>,
    pub user_type: UserType,
    pub permissions: i64,
    pub is_owner: bool,
    pub disabled: bool,
    pub has_password: bool,
    #[schema(required = true)]
    pub plex_username: Option<String>,
    #[schema(required = true)]
    pub media_server_username: Option<String>,
    pub request_count: u64,
    pub created_at: DateTime<Utc>,
    #[schema(required = true)]
    pub last_login_at: Option<DateTime<Utc>>,
}

/// A user with their settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserDetail {
    #[serde(flatten)]
    pub user: UserView,
    #[serde(serialize_with = "without_secrets")]
    pub preferences: UserPreferences,
    pub quotas: Vec<UserQuotaStatus>,
}

/// A new local user.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserCreate {
    pub username: String,
    #[serde(default)]
    pub email: Option<String>,
    #[serde(default)]
    pub display_name: Option<String>,
    /// At least 8 characters. Left out, the user cannot sign in with a password until one
    /// is set.
    #[serde(default)]
    pub password: Option<String>,
    /// Left out, the default permissions.
    #[serde(default)]
    pub permissions: Option<i64>,
}

/// A change to a user by someone who manages users. Fields left out stay.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct UserChange {
    pub username: Option<String>,
    pub email: Option<String>,
    pub display_name: Option<String>,
    pub permissions: Option<i64>,
    pub disabled: Option<bool>,
    /// A new password, at least 8 characters.
    pub password: Option<String>,
    pub preferences: Option<UserPreferences>,
}

/// Several users changed at once.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserBulkChange {
    pub ids: Vec<i64>,
    pub permissions: i64,
}

/// A user changing their own password.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserPasswordChange {
    /// The present password, when the user has one.
    #[serde(default)]
    pub current: Option<String>,
    pub password: String,
}

/// A user changing their own name, email and settings.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserProfileChange {
    #[serde(default)]
    pub display_name: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
    pub preferences: UserPreferences,
}

/// How much of a quota a user has used.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserQuotaStatus {
    pub media_type: String,
    /// 0 is no limit.
    pub limit: u32,
    pub days: u32,
    pub used: u32,
    /// Null without a limit.
    #[schema(required = true)]
    pub remaining: Option<u32>,
    /// Whether the user has reached the limit.
    pub restricted: bool,
    /// Whether the limit is the user's own rather than the installation's.
    pub own: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct UserListQuery {
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    /// `created`, `updated`, `requests`, `name`.
    pub sort: String,
    /// Part of a name or email.
    pub search: String,
}

/// A page of users.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserPage {
    pub page: u64,
    pub page_size: u64,
    pub total: u64,
    pub records: Vec<UserView>,
}

/// An account of a media server that can be imported as a user.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserImportCandidate {
    pub external_id: String,
    pub name: String,
    #[schema(required = true)]
    pub email: Option<String>,
    #[schema(required = true)]
    pub avatar: Option<String>,
    pub is_admin: bool,
    /// The user it already is, when imported before.
    #[schema(required = true)]
    pub user_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserImport {
    pub server_id: i64,
    /// The accounts to import; empty imports every account not imported yet.
    #[serde(default)]
    pub external_ids: Vec<String>,
}

// ---- sign-in ----

/// What the sign-in page needs to know before anyone is signed in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthStatus {
    /// No user exists yet: the owner is to be made.
    pub setup_required: bool,
    pub method: AuthMethod,
    pub local_login: bool,
    /// Plex sign-in is on and a Plex server is set up.
    pub plex_login: bool,
    /// Single sign-on with an OpenID Connect provider is offered.
    pub oidc_login: bool,
    /// Jellyfin sign-in is on; the server's name when one is set up.
    #[schema(required = true)]
    pub jellyfin_server: Option<String>,
    #[schema(required = true)]
    pub emby_server: Option<String>,
    /// Whether this visitor is signed in.
    pub signed_in: bool,
    /// The installation's language of the interface; empty for the browser's.
    pub ui_language: String,
    /// The application's name; empty for Mediarr.
    pub application_title: String,
    /// Jellyfin Quick Connect is offered (Jellyfin sign-in is on and a server is set up).
    pub quick_connect: bool,
    /// The sign-in page offers to reset a forgotten password by email: it is on and an email
    /// notification can send the mail.
    pub password_reset: bool,
    /// An email notification can send mail (upstream's `emailEnabled`).
    pub email_enabled: bool,
    /// Every user is asked for an email address.
    pub user_email_required: bool,
    /// The address of the Jellyfin server that users see; empty for the one set up.
    pub jellyfin_external_host: String,
    /// Where someone who forgot their Jellyfin password is sent; empty for the server's own
    /// page.
    pub jellyfin_forgot_password_url: String,
    /// Browsers can subscribe to push messages (upstream's `enablePushRegistration`).
    pub enable_push_registration: bool,
    /// The public key browsers subscribe to push messages with (upstream's `vapidPublic`).
    pub vapid_public: String,
    /// Titles that are requested are hidden from Discover.
    pub hide_requested: bool,
    /// The region whose streaming services are shown; empty for the Discover region.
    pub streaming_region: String,
    /// Where YouTube trailers are opened, followed by the video id; empty for YouTube.
    pub youtube_url: String,
}

/// The signed-in user with what they may do.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthMe {
    pub user: UserView,
    #[serde(serialize_with = "without_secrets")]
    pub preferences: UserPreferences,
    /// How this visitor is signed in: `session`, `apiKey`, `basic`, `external`, `none`,
    /// `local`.
    pub via: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthLocalLogin {
    /// The user name or email.
    pub username: String,
    pub password: String,
    /// Keep the session for the configured number of days rather than until the browser closes.
    #[serde(default = "yes")]
    pub remember: bool,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthMediaServerLogin {
    pub username: String,
    #[serde(default)]
    pub password: String,
    #[serde(default = "yes")]
    pub remember: bool,
}

/// A Plex PIN to send the visitor to plex.tv with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthPlexPin {
    pub id: i64,
    pub code: String,
    /// Where the visitor signs in to Plex.
    pub auth_url: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthPlexLogin {
    pub pin_id: i64,
    #[serde(default = "yes")]
    pub remember: bool,
}

/// The owner, made on first run.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthSetup {
    pub username: String,
    pub password: String,
    #[serde(default)]
    pub email: Option<String>,
}

/// A signed-in browser.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthSessionView {
    /// The first characters of the session's hash, to name it.
    pub id: String,
    pub method: String,
    #[schema(required = true)]
    pub user_agent: Option<String>,
    #[schema(required = true)]
    pub address: Option<String>,
    pub created_at: DateTime<Utc>,
    pub last_seen_at: DateTime<Utc>,
    pub expires_at: DateTime<Utc>,
    /// The session of this browser.
    pub current: bool,
}

/// An API key of a user; the key itself is shown once, when made.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserApiKeyView {
    pub id: i64,
    pub name: String,
    /// The first characters of the key.
    pub prefix: String,
    pub created_at: DateTime<Utc>,
    #[schema(required = true)]
    pub last_used_at: Option<DateTime<Utc>>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserApiKeyCreated {
    #[serde(flatten)]
    pub key: UserApiKeyView,
    /// The key. It is not shown again.
    pub secret: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserApiKeyInput {
    pub name: String,
}

// ---- requests ----

/// Where a request stands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MediaRequestStatus {
    /// Waiting for someone to approve or decline it.
    Pending,
    /// Approved and in the library; nothing of it is available yet.
    Approved,
    Declined,
    /// Approved, but it could not be put into the library.
    Failed,
    /// Some of what was asked for is available.
    PartiallyAvailable,
    /// Everything asked for is available.
    Available,
    /// It was available, and none of it is on a media server or in the library any more. It
    /// can be asked for again.
    Deleted,
}

impl MediaRequestStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Pending => "pending",
            Self::Approved => "approved",
            Self::Declined => "declined",
            Self::Failed => "failed",
            Self::PartiallyAvailable => "partiallyAvailable",
            Self::Available => "available",
            Self::Deleted => "deleted",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "approved" => Self::Approved,
            "declined" => Self::Declined,
            "failed" => Self::Failed,
            "partiallyAvailable" => Self::PartiallyAvailable,
            "available" => Self::Available,
            "deleted" => Self::Deleted,
            _ => Self::Pending,
        }
    }

    /// Whether the request was approved (and so is in the library).
    pub fn approved(self) -> bool {
        matches!(self, Self::Approved | Self::PartiallyAvailable | Self::Available | Self::Deleted)
    }
}

/// A season of a series or an album of an artist in a request.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestItemView {
    pub id: i64,
    /// `season` or `album`.
    pub kind: String,
    #[schema(required = true)]
    pub number: Option<i32>,
    #[schema(required = true)]
    pub foreign_id: Option<String>,
    pub name: String,
    pub status: MediaRequestStatus,
}

/// A request.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestView {
    pub id: i64,
    pub media_type: String,
    /// The provider the foreign id is of (`tmdb`, `tvdb`, `musicbrainz`).
    pub source: String,
    pub foreign_id: String,
    /// The title's ids at every provider that knows it.
    pub ids: BTreeMap<String, String>,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// Address of the poster, served by this application.
    #[schema(required = true)]
    pub poster: Option<String>,
    #[schema(required = true)]
    pub backdrop: Option<String>,
    pub status: MediaRequestStatus,
    /// The version of the title the request is for.
    pub version_name: String,
    pub is_4k: bool,
    /// The whole title rather than some seasons or albums of it.
    pub whole: bool,
    pub items: Vec<MediaRequestItemView>,
    pub requested_by: UserBrief,
    #[schema(required = true)]
    pub modified_by: Option<UserBrief>,
    #[schema(required = true)]
    pub decline_reason: Option<String>,
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    pub tags: Vec<i64>,
    /// The library title, once approved.
    #[schema(required = true)]
    pub title_id: Option<i64>,
    #[schema(required = true)]
    pub version_id: Option<i64>,
    /// Made from a watchlist rather than by hand.
    pub auto_requested: bool,
    /// What happened last that the requester and approvers should know: why it failed, or
    /// that no search could be started.
    #[schema(required = true)]
    pub note: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// A new request.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaRequestInput {
    /// The media type (`movie`, `series`, `artist`).
    pub media_type: String,
    /// The provider of the foreign id; `tmdb` when left out for films and series,
    /// `musicbrainz` for music.
    #[serde(default)]
    pub source: Option<String>,
    pub foreign_id: String,
    /// Request the 4K version.
    #[serde(default)]
    pub is_4k: bool,
    /// For a series: the season numbers. Left out or empty: every season.
    #[serde(default)]
    pub seasons: Vec<i32>,
    /// For an artist: the albums' MusicBrainz ids. Left out or empty: the artist whole.
    #[serde(default)]
    pub albums: Vec<String>,
    /// Who the request is for; for those who manage requests.
    #[serde(default)]
    pub user_id: Option<i64>,
    /// Advanced: the quality profile.
    #[serde(default)]
    pub profile_id: Option<i64>,
    /// Advanced: the root folder.
    #[serde(default)]
    pub root_folder_id: Option<i64>,
    /// Advanced: tags.
    #[serde(default)]
    pub tags: Option<Vec<i64>>,
}

/// A change to a request. Fields left out stay.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct MediaRequestChange {
    pub is_4k: Option<bool>,
    pub seasons: Option<Vec<i32>>,
    pub albums: Option<Vec<String>>,
    pub user_id: Option<i64>,
    /// Null asks for the default: what the request would get with nothing chosen.
    #[serde(default, with = "mediarr_core::media::library::present")]
    pub profile_id: Option<Option<i64>>,
    /// Null asks for the default, as for the profile.
    #[serde(default, with = "mediarr_core::media::library::present")]
    pub root_folder_id: Option<Option<i64>>,
    pub tags: Option<Vec<i64>>,
}

/// Declining a request, with why.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct MediaRequestDecline {
    pub reason: Option<String>,
}

/// Approving a request, choosing what it gets.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct MediaRequestApproval {
    /// Left out, the request keeps its own; null asks for the default.
    #[serde(default, with = "mediarr_core::media::library::present")]
    pub profile_id: Option<Option<i64>>,
    /// Left out, the request keeps its own; null asks for the default.
    #[serde(default, with = "mediarr_core::media::library::present")]
    pub root_folder_id: Option<Option<i64>>,
    pub tags: Option<Vec<i64>>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct MediaRequestQuery {
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    /// `all`, `pending`, `approved`, `processing` (approved, nothing available yet),
    /// `available`, `unavailable` (not fully available), `declined`, `failed`, `deleted`.
    pub filter: String,
    /// `added` (newest first) or `modified`.
    pub sort: String,
    /// Only the requests of this user.
    pub requested_by: Option<i64>,
    pub media_type: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestPage {
    pub page: u64,
    pub page_size: u64,
    pub total: u64,
    pub records: Vec<MediaRequestView>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestCounts {
    pub total: u64,
    pub pending: u64,
    pub approved: u64,
    pub processing: u64,
    pub available: u64,
    pub declined: u64,
    pub failed: u64,
    /// By media type.
    pub by_media_type: BTreeMap<String, u64>,
}

/// A rule giving matching requests a profile, root folder, tags or approval.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestRule {
    pub id: i64,
    pub name: String,
    pub media_type: String,
    /// Only requests for this version; null for every version.
    #[schema(required = true)]
    pub version_name: Option<String>,
    /// Only requests of these users; empty for everyone.
    pub users: Vec<i64>,
    /// Only titles with one of these genres (by name, without regard to case).
    pub genres: Vec<String>,
    /// Only titles made in one of these languages (ISO 639).
    pub languages: Vec<String>,
    /// Only titles with one of these keywords.
    pub keywords: Vec<String>,
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    pub tags: Vec<i64>,
    /// Whether matching requests are approved at once.
    pub auto_approve: bool,
    /// How the episodes of a matching series are numbered when it is added for the request;
    /// null to tell anime by the title and take every other series as standard.
    #[serde(default)]
    #[schema(required = true)]
    pub series_type: Option<MediaRequestSeriesType>,
}

/// How the episodes of a series are numbered and named.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum MediaRequestSeriesType {
    Standard,
    Daily,
    Anime,
}

impl MediaRequestSeriesType {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Standard => "standard",
            Self::Daily => "daily",
            Self::Anime => "anime",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "standard" => Self::Standard,
            "daily" => Self::Daily,
            "anime" => Self::Anime,
            _ => return None,
        })
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaRequestRuleInput {
    pub name: String,
    pub media_type: String,
    #[serde(default)]
    pub version_name: Option<String>,
    #[serde(default)]
    pub users: Vec<i64>,
    #[serde(default)]
    pub genres: Vec<String>,
    #[serde(default)]
    pub languages: Vec<String>,
    #[serde(default)]
    pub keywords: Vec<String>,
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default)]
    pub root_folder_id: Option<i64>,
    #[serde(default)]
    pub tags: Vec<i64>,
    #[serde(default)]
    pub auto_approve: bool,
    #[serde(default)]
    pub series_type: Option<MediaRequestSeriesType>,
}

/// A title that cannot be requested.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestBlock {
    pub id: i64,
    pub media_type: String,
    pub source: String,
    pub foreign_id: String,
    pub title: String,
    #[schema(required = true)]
    pub user: Option<UserBrief>,
    #[schema(required = true)]
    pub reason: Option<String>,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaRequestBlockInput {
    pub media_type: String,
    #[serde(default)]
    pub source: Option<String>,
    pub foreign_id: String,
    pub title: String,
    #[serde(default)]
    pub reason: Option<String>,
}

// ---- issues ----

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum IssueKind {
    Video,
    Audio,
    Subtitles,
    Other,
}

impl IssueKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Video => "video",
            Self::Audio => "audio",
            Self::Subtitles => "subtitles",
            Self::Other => "other",
        }
    }

    pub fn parse(text: &str) -> Self {
        match text {
            "video" => Self::Video,
            "audio" => Self::Audio,
            "subtitles" => Self::Subtitles,
            _ => Self::Other,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum IssueStatus {
    Open,
    Resolved,
}

impl IssueStatus {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Open => "open",
            Self::Resolved => "resolved",
        }
    }

    pub fn parse(text: &str) -> Self {
        if text == "resolved" { Self::Resolved } else { Self::Open }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IssueCommentView {
    pub id: i64,
    pub user: UserBrief,
    pub message: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IssueView {
    pub id: i64,
    pub media_type: String,
    pub source: String,
    pub foreign_id: String,
    pub title: String,
    #[schema(required = true)]
    pub poster: Option<String>,
    pub kind: IssueKind,
    pub status: IssueStatus,
    /// The season, for a series; null for the whole series.
    #[schema(required = true)]
    pub season: Option<i32>,
    #[schema(required = true)]
    pub episode: Option<i32>,
    pub is_4k: bool,
    pub created_by: UserBrief,
    #[schema(required = true)]
    pub modified_by: Option<UserBrief>,
    pub comments: Vec<IssueCommentView>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IssueInput {
    pub media_type: String,
    #[serde(default)]
    pub source: Option<String>,
    pub foreign_id: String,
    pub kind: IssueKind,
    #[serde(default)]
    pub season: Option<i32>,
    #[serde(default)]
    pub episode: Option<i32>,
    #[serde(default)]
    pub is_4k: bool,
    /// What is wrong.
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct IssueCommentInput {
    pub message: String,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct IssueQuery {
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page: u64,
    #[serde(deserialize_with = "mediarr_core::paging::count")]
    pub page_size: u64,
    /// `all`, `open` or `resolved`.
    pub filter: String,
    /// `added` or `modified`.
    pub sort: String,
    pub created_by: Option<i64>,
    pub media_type: Option<String>,
    pub foreign_id: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IssuePage {
    pub page: u64,
    pub page_size: u64,
    pub total: u64,
    pub records: Vec<IssueView>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct IssueCounts {
    pub total: u64,
    pub open: u64,
    pub resolved: u64,
    pub video: u64,
    pub audio: u64,
    pub subtitles: u64,
    pub other: u64,
}

// ---- notifications ----

/// The events users can be told about. They are raised on the event bus as the resource
/// `notification` for the interface, and announced for the notification services to deliver.
pub use mediarr_core::announce::NotificationType;

/// One notification, as raised on the event bus.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NotificationEvent {
    #[serde(rename = "type")]
    pub kind: NotificationType,
    pub subject: String,
    pub message: String,
    #[schema(required = true)]
    pub image: Option<String>,
    /// The users it is for: the requester or reporter, and those who approve or manage.
    pub recipients: Vec<i64>,
    #[schema(required = true)]
    pub request: Option<MediaRequestView>,
    #[schema(required = true)]
    pub issue: Option<IssueView>,
    #[schema(required = true)]
    pub comment: Option<IssueCommentView>,
}

// ---- discovery ----

/// How much of a title there is, as the marks on Discover show it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MediaAvailability {
    /// Nothing is known of it here.
    #[default]
    Unknown,
    /// Requested and waiting for approval.
    Pending,
    /// Approved or in the library, not available yet.
    Processing,
    PartiallyAvailable,
    Available,
    /// On the request blocklist.
    Blocklisted,
    /// Its files were deleted from the library (marked so by hand, or when they were deleted
    /// from the request platform).
    Deleted,
}

impl MediaAvailability {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaAvailability::Unknown => "unknown",
            MediaAvailability::Pending => "pending",
            MediaAvailability::Processing => "processing",
            MediaAvailability::PartiallyAvailable => "partiallyAvailable",
            MediaAvailability::Available => "available",
            MediaAvailability::Blocklisted => "blocklisted",
            MediaAvailability::Deleted => "deleted",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Some(match text {
            "unknown" => MediaAvailability::Unknown,
            "pending" => MediaAvailability::Pending,
            "processing" => MediaAvailability::Processing,
            "partiallyAvailable" | "partial" => MediaAvailability::PartiallyAvailable,
            "available" => MediaAvailability::Available,
            "blocklisted" => MediaAvailability::Blocklisted,
            "deleted" => MediaAvailability::Deleted,
            _ => return None,
        })
    }
}

/// The marks a title carries on Discover.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverMediaStatus {
    pub availability: MediaAvailability,
    pub availability_4k: MediaAvailability,
    /// The library title, when it is in the library.
    #[schema(required = true)]
    pub title_id: Option<i64>,
    /// The media type it would be requested as.
    #[schema(required = true)]
    pub media_type: Option<String>,
}

/// A title on Discover with its marks.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverEntry {
    #[serde(flatten)]
    pub hit: DiscoverHit,
    pub status: DiscoverMediaStatus,
}

/// A page of Discover.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverResults {
    pub page: u32,
    pub total_pages: u32,
    pub total_results: u64,
    pub results: Vec<DiscoverEntry>,
    /// Whether some of it came from the cache because a provider could not be reached.
    pub stale: bool,
}

/// How much of a season or an album there is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverPartStatus {
    /// The season number, for a series.
    #[schema(required = true)]
    pub number: Option<i32>,
    /// The album's MusicBrainz id, for an artist.
    #[schema(required = true)]
    pub foreign_id: Option<String>,
    pub availability: MediaAvailability,
    pub availability_4k: MediaAvailability,
}

/// A version of a title as it is in the library, and whether it is the one 4K requests go to.
/// The request page uses this to say exactly which files a delete takes.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LibraryVersion {
    pub name: String,
    pub is_4k: bool,
}

/// One title in full, with everything a request page shows.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverTitle {
    pub media_type: String,
    pub source: String,
    pub foreign_id: String,
    #[schema(required = true)]
    pub movie: Option<Box<Movie>>,
    #[schema(required = true)]
    pub series: Option<Box<Series>>,
    #[schema(required = true)]
    pub artist: Option<Box<Artist>>,
    pub status: DiscoverMediaStatus,
    pub parts: Vec<DiscoverPartStatus>,
    /// The requests of the title that the visitor may see.
    pub requests: Vec<MediaRequestView>,
    /// Where the media servers have it.
    pub presence: Vec<MediaServerPresence>,
    /// The versions of the title that are in the library, with whether each is the 4K one.
    /// Empty when the title is not in the library.
    pub library_versions: Vec<LibraryVersion>,
    pub open_issues: u64,
    pub blocklisted: bool,
    /// The version names a request can go to: the standard one and, when allowed, 4K.
    pub version_name: String,
    #[schema(required = true)]
    pub four_k_version_name: Option<String>,
    /// Whether seasons can be asked for one by one; otherwise a request is for every season.
    pub partial_requests: bool,
    /// Whether the specials can be asked for.
    pub allow_specials: bool,
    pub stale: bool,
}

/// What a row of the Discover page shows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum DiscoverSliderKind {
    RecentlyAdded,
    RecentRequests,
    PlexWatchlist,
    Trending,
    PopularMovies,
    MovieGenres,
    UpcomingMovies,
    Studios,
    PopularSeries,
    SeriesGenres,
    UpcomingSeries,
    Networks,
    /// Films with a keyword (`data` is the keyword id).
    MovieKeyword,
    SeriesKeyword,
    /// Films of a genre (`data` is the genre id).
    MovieGenre,
    SeriesGenre,
    /// Films of a studio (`data` is the company id).
    Studio,
    /// Series of a network (`data` is the network id).
    Network,
    /// The results of a search (`data` is the search).
    Search,
    /// Films on a streaming service (`data` is `region:provider id`).
    MovieStreaming,
    SeriesStreaming,
}

impl DiscoverSliderKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::RecentlyAdded => "recentlyAdded",
            Self::RecentRequests => "recentRequests",
            Self::PlexWatchlist => "plexWatchlist",
            Self::Trending => "trending",
            Self::PopularMovies => "popularMovies",
            Self::MovieGenres => "movieGenres",
            Self::UpcomingMovies => "upcomingMovies",
            Self::Studios => "studios",
            Self::PopularSeries => "popularSeries",
            Self::SeriesGenres => "seriesGenres",
            Self::UpcomingSeries => "upcomingSeries",
            Self::Networks => "networks",
            Self::MovieKeyword => "movieKeyword",
            Self::SeriesKeyword => "seriesKeyword",
            Self::MovieGenre => "movieGenre",
            Self::SeriesGenre => "seriesGenre",
            Self::Studio => "studio",
            Self::Network => "network",
            Self::Search => "search",
            Self::MovieStreaming => "movieStreaming",
            Self::SeriesStreaming => "seriesStreaming",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    pub const ALL: [Self; 21] = [
        Self::RecentlyAdded,
        Self::RecentRequests,
        Self::PlexWatchlist,
        Self::Trending,
        Self::PopularMovies,
        Self::MovieGenres,
        Self::UpcomingMovies,
        Self::Studios,
        Self::PopularSeries,
        Self::SeriesGenres,
        Self::UpcomingSeries,
        Self::Networks,
        Self::MovieKeyword,
        Self::SeriesKeyword,
        Self::MovieGenre,
        Self::SeriesGenre,
        Self::Studio,
        Self::Network,
        Self::Search,
        Self::MovieStreaming,
        Self::SeriesStreaming,
    ];

    /// The rows every installation starts with.
    pub const BUILTIN: [Self; 12] = [
        Self::RecentlyAdded,
        Self::RecentRequests,
        Self::PlexWatchlist,
        Self::Trending,
        Self::PopularMovies,
        Self::MovieGenres,
        Self::UpcomingMovies,
        Self::Studios,
        Self::PopularSeries,
        Self::SeriesGenres,
        Self::UpcomingSeries,
        Self::Networks,
    ];

    /// Whether the row needs `data`.
    pub fn custom(self) -> bool {
        !Self::BUILTIN.contains(&self)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverSlider {
    pub id: i64,
    pub kind: DiscoverSliderKind,
    pub builtin: bool,
    pub enabled: bool,
    pub position: i32,
    #[schema(required = true)]
    pub title: Option<String>,
    #[schema(required = true)]
    pub data: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscoverSliderInput {
    pub kind: DiscoverSliderKind,
    pub title: String,
    pub data: String,
    #[serde(default = "yes")]
    pub enabled: bool,
}

/// The rows in their new order, with whether each is shown.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscoverSliderOrder {
    pub sliders: Vec<DiscoverSliderPlace>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DiscoverSliderPlace {
    pub id: i64,
    pub enabled: bool,
}

/// What was added to the media servers lately, matched to what can be requested.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverRecent {
    pub media_type: String,
    pub source: String,
    pub foreign_id: String,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    pub added_at: DateTime<Utc>,
    pub server_name: String,
}

/// A title on a user's watchlist.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserWatchlistEntry {
    pub id: i64,
    /// Whose watchlist it is on.
    pub user_id: i64,
    pub media_type: String,
    pub source: String,
    pub foreign_id: String,
    pub title: String,
    pub created_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserWatchlistInput {
    pub media_type: String,
    #[serde(default)]
    pub source: Option<String>,
    pub foreign_id: String,
    pub title: String,
}

/// A collection of films with the marks of each.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverCollection {
    pub ids: BTreeMap<String, String>,
    pub name: String,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub images: Vec<mediarr_metadata::model::Image>,
    pub parts: Vec<DiscoverEntry>,
}

/// What one person did in one title, with the marks of the title.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverCredit {
    pub title: DiscoverEntry,
    /// The part played, for cast.
    #[schema(required = true)]
    pub character: Option<String>,
    /// The job done, for crew.
    #[schema(required = true)]
    pub job: Option<String>,
    #[schema(required = true)]
    pub department: Option<String>,
    /// For a series: in how many episodes.
    #[schema(required = true)]
    pub episode_count: Option<i32>,
}

/// A person with everything they were in and the marks of each title.
#[derive(Debug, Clone, PartialEq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverPerson {
    pub ids: BTreeMap<String, String>,
    pub name: String,
    #[schema(required = true)]
    pub biography: Option<String>,
    #[schema(required = true)]
    pub birthday: Option<String>,
    #[schema(required = true)]
    pub deathday: Option<String>,
    #[schema(required = true)]
    pub place_of_birth: Option<String>,
    #[schema(required = true)]
    pub known_for_department: Option<String>,
    #[schema(required = true)]
    pub homepage: Option<String>,
    pub also_known_as: Vec<String>,
    #[schema(required = true)]
    pub popularity: Option<f64>,
    pub images: Vec<mediarr_metadata::model::Image>,
    pub cast: Vec<DiscoverCredit>,
    pub crew: Vec<DiscoverCredit>,
}

// ---- linked accounts, Quick Connect, password resets ----

/// A Quick Connect sign-in that was started: the code to enter on the Jellyfin server, and
/// the secret to ask about it with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthQuickConnect {
    pub code: String,
    pub secret: String,
}

/// Whether the code of a Quick Connect sign-in was accepted on the server.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AuthQuickConnectState {
    pub authenticated: bool,
}

/// Finishes a Quick Connect sign-in.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthQuickConnectLogin {
    pub secret: String,
    #[serde(default = "yes")]
    pub remember: bool,
}

/// Asks for a mail with a link that sets a new password.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthPasswordResetRequest {
    pub email: String,
}

/// Sets a new password with the secret of a reset link.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AuthPasswordResetFinish {
    pub password: String,
}

/// A password reset that was made, for the mail that carries its link.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PasswordReset {
    pub email: String,
    pub username: String,
    /// The secret of the link; only its digest is stored.
    pub token: String,
}

/// Links an account of the Jellyfin or Emby server to a user, by its user name and password.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserLinkMediaServer {
    pub username: String,
    #[serde(default)]
    pub password: String,
}

/// Links the Jellyfin account of a Quick Connect sign-in that was accepted.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserLinkQuickConnect {
    pub secret: String,
}

/// Links the Plex account that claimed a PIN (from `POST /auth/plex/pin`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct UserLinkPlex {
    pub pin_id: i64,
}

/// The outcome of linking a Plex account: the user, or nothing yet while the PIN is not
/// claimed.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserLinkPlexResult {
    pub linked: bool,
    #[schema(required = true)]
    pub user: Option<UserDetail>,
}

/// What putting a collection on the blocklist (or taking it off) did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestBlockBatch {
    /// The entries added (or removed).
    pub added: u64,
    /// The films of the collection.
    pub total: u64,
}

/// What the blocklisted keywords task did.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestKeywordBlocks {
    pub added: u64,
    /// Entries of keywords no longer named, taken off.
    pub removed: u64,
    pub failures: Vec<String>,
}

/// Sets the status of a title by hand, or clears it with `unknown`.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaStatusInput {
    pub media_type: String,
    #[serde(default)]
    pub source: Option<String>,
    pub foreign_id: String,
    /// `available`, `partiallyAvailable`, `processing`, `pending`, `deleted`, or `unknown` to
    /// clear the status set by hand.
    pub status: MediaAvailability,
    /// The 4K version rather than the standard one.
    #[serde(default)]
    pub is_4k: bool,
}

/// A title whose status was set by hand.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaStatusMark {
    pub id: i64,
    pub media_type: String,
    pub source: String,
    pub foreign_id: String,
    pub is_4k: bool,
    pub status: MediaAvailability,
    pub title: String,
    #[schema(required = true)]
    pub user: Option<UserBrief>,
    pub created_at: DateTime<Utc>,
}

/// Names one title of the request platform.
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct MediaTitleRef {
    pub media_type: String,
    #[serde(default)]
    pub source: Option<String>,
    pub foreign_id: String,
    /// The 4K version, for the deletion of files.
    #[serde(default)]
    pub is_4k: bool,
}

/// A request that might be made, for seeing what it would get (upstream's
/// `POST /overrideRule/advancedRequest`).
#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct MediaRequestPreviewInput {
    pub media_type: String,
    #[serde(default)]
    pub source: Option<String>,
    pub foreign_id: String,
    #[serde(default)]
    pub is_4k: bool,
    /// The user it would be made for; the caller when left out.
    #[serde(default)]
    pub user_id: Option<i64>,
}

/// What a request would get: the rule that fits it best, and the profile, root folder, tags
/// and approval that follow.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaRequestPreview {
    #[schema(required = true)]
    pub rule: Option<MediaRequestRule>,
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    pub tags: Vec<i64>,
    pub auto_approve: bool,
}

/// Which titles the list of known titles keeps (upstream's `GET /media` filter).
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MediaListFilter {
    #[default]
    All,
    Available,
    Partial,
    /// Available or partly available.
    AllAvailable,
    Processing,
    Pending,
    Deleted,
}

/// How the list of known titles is ordered.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum MediaListSort {
    /// First asked for or marked, newest first.
    #[default]
    Added,
    /// Last changed, newest first.
    Modified,
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct MediaListQuery {
    #[param(inline)]
    pub filter: Option<MediaListFilter>,
    #[param(inline)]
    pub sort: Option<MediaListSort>,
    /// Only this media type.
    pub media_type: Option<String>,
    pub page: Option<u64>,
    pub page_size: Option<u64>,
}

/// A title the request platform knows: one that was requested or whose status was set.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaListEntry {
    pub media_type: String,
    pub source: String,
    pub foreign_id: String,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    #[schema(required = true)]
    pub poster: Option<String>,
    pub status: MediaAvailability,
    pub status_4k: MediaAvailability,
    /// The title in the library, once it is there.
    #[schema(required = true)]
    pub title_id: Option<i64>,
    pub requests: u32,
    pub added_at: DateTime<Utc>,
    pub modified_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MediaList {
    pub page: u64,
    pub page_size: u64,
    pub total: u64,
    pub records: Vec<MediaListEntry>,
}
