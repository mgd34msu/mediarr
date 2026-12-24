//! JSON API.
//!
//! Every endpoint answers with JSON. Errors have one shape, [`ErrorBody`], with a stable
//! `code` for programs and a `message` for people.
//!
//! The API describes itself. Each handler carries `#[utoipa::path]`, and [`described`] puts
//! handlers into the router with `routes!`, which adds them to the OpenAPI document in the
//! same step: a route cannot be served without being described. The document is what
//! [`openapi`] returns, what `GET /api/v1/openapi.json` serves and what the web interface's
//! types are generated from.

pub mod artist;
pub mod auth;
pub mod backups;
pub mod commands;
pub mod core_extras;
pub mod discover;
pub mod downloads;
pub mod events;
pub mod filesystem;
pub mod importlists;
pub mod indexers;
pub mod library;
pub mod library_files;
pub mod localization;
pub mod logs;
pub mod maintenance;
pub mod mediaservers;
pub mod metadata;
pub mod metafiles;
pub mod migration;
pub mod movies;
pub mod notifications;
pub mod platform;
pub mod releases;
pub mod resources;
pub mod subtitles;
pub mod system;
pub mod trash;
pub mod tv;
pub mod users;

use std::sync::LazyLock;
use std::sync::atomic::{AtomicUsize, Ordering};

use axum::extract::rejection::{JsonRejection, PathRejection, QueryRejection};
use axum::extract::{FromRequest, FromRequestParts};
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use mediarr_core::Core;
use mediarr_db::WriteError as _;
use utoipa::OpenApi as _;
use utoipa_axum::router::OpenApiRouter;
use utoipa_axum::routes;

/// What every reader of the description is told first.
const ABOUT: &str = "\
The HTTP API of Mediarr. Everything the web interface does, it does through this API.

Addresses are relative to `/api/v1` below the address the application is served at (its URL \
base, if one is configured). Bodies are JSON, sent with `Content-Type: application/json`. \
Times are RFC 3339 strings in UTC.

Every error has the same body, `ErrorBody`: a stable `code` for programs and a `message` for \
people. Besides the answers listed with each operation, any request can be answered with:

- `400` or `421`, code `refused`: the request does not name a host, or names one this server \
does not answer to (see `allowed-hosts` in the configuration);
- `404`, code `not_found`: there is no such address;
- `405`, code `invalid`: the address does not take that method.

Requests that change something, and the realtime channel, are only accepted from the \
application's own pages and from programs; a page of another site gets `403`, code `refused`.";

/// The parts of the description that do not come from a handler: what the API is, how its
/// operations are grouped, and the schemas no operation names in its signature.
#[derive(Debug, utoipa::OpenApi)]
#[openapi(
    info(
        title = "Mediarr API",
        description = ABOUT,
        license(name = "GPL-3.0-or-later", identifier = "GPL-3.0-or-later")
    ),
    // Relative to where the description itself is served, so it is right under any URL base.
    servers((url = ".", description = "The server this description was fetched from")),
    tags(
        (name = "System", description = "What is running, and how it is doing"),
        (name = "Tags", description = "Short labels that can be attached to any resource"),
        (name = "Root folders", description = "The directories a media type's library lives under"),
        (name = "Settings", description = "Settings that can change while the application runs, by section"),
        (name = "Commands", description = "Background work: the queue and its history"),
        (name = "Tasks", description = "Commands that run on a schedule"),
        (name = "Library", description = "Titles, their items and the versions tracked of each"),
        (name = "Logs", description = "The stored log: records in the database, and the log files"),
        (name = "Backups", description = "Archives of the database and the configuration file"),
        (name = "Events", description = "The realtime channel"),
        (name = "Metadata", description = "What the metadata providers know about titles, through the gateway and its cache"),
        (name = "Notifications", description = "The services Mediarr tells about what happened: messengers, mail, scripts, webhooks, media servers"),
        (name = "Download clients", description = "The torrent and usenet clients releases are sent to"),
        (name = "Remote path mappings", description = "How folders a download client names are reached from this machine"),
        (name = "Queue", description = "Downloads that were grabbed and are followed until they are imported"),
        (name = "Blocklist", description = "Releases that are not grabbed again"),
        (name = "Indexers", description = "The indexers releases are searched on, their history and statistics"),
        (name = "Search", description = "Searches across indexers, and each indexer as a Newznab or Torznab API"),
        (name = "Library files", description = "Media files of titles, renaming, rescans, manual import, what is wanted, the calendar"),
        (name = "Movies", description = "Movies: refreshing from TMDB, the movie editor, importing existing folders, collections"),
        (name = "Music", description = "Music: refreshing from MusicBrainz, monitoring, the artist and album editors, albums on their own, metadata profiles, the tags inside audio files, importing existing folders"),
        (name = "Series", description = "Series: refreshing from TheTVDB, TMDB and TVmaze, monitoring, scene numbering, the series editor and season pass, importing existing folders"),
        (name = "Metadata files", description = "The writers of the files that media players read beside the media files: Kodi, Emby, Roksbox and WDTV"),
        (name = "History", description = "What happened to the titles of the library: grabs, imports, failures, deletions"),
        (name = "Custom filters", description = "Filters people save for the lists of the interface"),
        (name = "Auto tagging", description = "Rules that tag titles by themselves"),
        (name = "Releases", description = "Qualities, quality, release and delay profiles, custom formats, naming, parsing and decisions on releases"),
        (name = "Auth", description = "Signing in and out, the first owner, and one's own account"),
        (name = "Users", description = "Users, their permissions, settings and quotas, and importing them from media servers"),
        (name = "Requests", description = "Requests for titles, the rules that shape them, and the request blocklist"),
        (name = "Issues", description = "Problems reported with what is available"),
        (name = "Discover", description = "Lists to browse and request from, with what is requested and available"),
        (name = "Media servers", description = "Plex, Jellyfin and Emby: their libraries, syncing and scanning"),
        (name = "Subtitles", description = "Subtitles, as Bazarr does them: language profiles, providers, searching, syncing, translating, what is wanted, history and the blacklist"),
    ),
    components(schemas(
        ErrorBody,
        events::EventFrame<'static>,
        mediarr_core::backups::BackupSettings,
        mediarr_core::housekeeping::HistorySettings,
        mediarr_core::logs::LogSettings,
        mediarr_core::media_settings::MediaManagementSettings,
        mediarr_core::tokens::TokenEncryptionSettings,
        mediarr_downloads::settings::DownloadHandling,
        mediarr_indexers::service::IndexerSettings,
        mediarr_metadata::mirror::CopySettings,
        crate::update::UpdateSettings,
        mediarr_maintenance::clock::ClockCheckSettings,
        mediarr_releases::decision::DecisionSettings,
        mediarr_users::settings::AuthSettings,
        mediarr_users::settings::MediaRequestSettings,
        mediarr_users::model::NotificationEvent,
    ))
)]
struct Description;

/// The API's routes together with their description.
///
/// A handler is added with `routes!`, never with a plain `route`: that is what keeps the
/// description complete. Handlers in one `routes!` share an address.
pub fn described() -> OpenApiRouter<Core> {
    OpenApiRouter::with_openapi(Description::openapi())
        .routes(routes!(system::ping))
        .routes(routes!(system::status))
        .routes(routes!(system::restart))
        .routes(routes!(system::shutdown))
        .routes(routes!(system::updates))
        .routes(routes!(system::update_status))
        .routes(routes!(system::update_log))
        .routes(routes!(system::prepare_update))
        .routes(routes!(system::upload_update_archive))
        .routes(routes!(system::install_update))
        .routes(routes!(system::discard_update))
        .routes(routes!(system::announcements, system::dismiss_announcement))
        .routes(routes!(system::routes))
        .routes(routes!(system::duplicate_routes))
        .routes(routes!(system::tls_password, system::set_tls_password))
        .routes(routes!(system::oidc_secret, system::set_oidc_secret))
        .routes(routes!(system::media_types))
        .routes(routes!(system::health))
        .routes(routes!(system::dns_cache))
        .routes(routes!(system::flush_dns_entry))
        .routes(routes!(system::openapi_document))
        .routes(routes!(resources::disk_space))
        .routes(routes!(filesystem::list))
        .routes(routes!(filesystem::kind))
        .routes(routes!(filesystem::media_files))
        .routes(routes!(events::connect))
        .routes(routes!(resources::list_tags, resources::create_tag))
        .routes(routes!(resources::tag_details))
        .routes(routes!(resources::get_tag, resources::rename_tag, resources::delete_tag))
        .routes(routes!(resources::list_root_folders, resources::add_root_folder))
        .routes(routes!(
            resources::get_root_folder,
            resources::rename_root_folder,
            resources::delete_root_folder
        ))
        .routes(routes!(resources::settings_sections))
        .routes(routes!(resources::get_settings, resources::put_settings))
        .routes(routes!(commands::list, commands::push))
        .routes(routes!(commands::names))
        .routes(routes!(commands::get, commands::cancel))
        .routes(routes!(commands::tasks))
        .routes(routes!(commands::task, commands::set_task))
        .routes(routes!(commands::run_task))
        .routes(routes!(logs::list, logs::clear))
        .routes(routes!(logs::files))
        .routes(routes!(logs::file))
        .routes(routes!(backups::list, backups::upload))
        .routes(routes!(backups::pending_restore, backups::cancel_restore))
        .routes(routes!(backups::get, backups::delete))
        .routes(routes!(backups::download))
        .routes(routes!(backups::restore))
        .routes(routes!(library::counts))
        .routes(routes!(library::list))
        .routes(routes!(library::add_title))
        .routes(routes!(library::get_title, library::delete_title))
        .routes(routes!(library::set_tags))
        .routes(routes!(library::add_version))
        .routes(routes!(library::add_items))
        .routes(routes!(library::update_version, library::delete_version))
        .routes(routes!(library::set_monitored))
        .routes(routes!(library_files::add_from_source))
        .routes(routes!(library_files::title_files))
        .routes(routes!(library_files::get_file, library_files::update_file, library_files::delete_file))
        .routes(routes!(library_files::update_files, library_files::delete_files))
        .routes(routes!(library_files::title_extras))
        .routes(routes!(library_files::get_item))
        .routes(routes!(library_files::rename_preview, library_files::rename_files))
        .routes(routes!(library_files::rescan))
        .routes(routes!(library_files::stats))
        .routes(routes!(library_files::manual_candidates, library_files::manual_import))
        .routes(routes!(library_files::missing))
        .routes(routes!(library_files::cutoff_unmet))
        .routes(routes!(library_files::calendar))
        .routes(routes!(library_files::calendar_feed))
        .routes(routes!(movies::refresh))
        .routes(routes!(movies::set_alternate_titles))
        .routes(routes!(movies::delete))
        .routes(routes!(movies::edit, movies::delete_many))
        .routes(routes!(movies::import_candidates))
        .routes(routes!(movies::import_existing))
        .routes(routes!(movies::collections, movies::edit_collections))
        .routes(routes!(movies::collection, movies::update_collection, movies::delete_collection))
        .routes(routes!(movies::refresh_collection))
        .routes(routes!(artist::refresh))
        .routes(routes!(artist::delete))
        .routes(routes!(artist::statistics))
        .routes(routes!(artist::all_statistics))
        .routes(routes!(artist::monitor))
        .routes(routes!(artist::album_studio))
        .routes(routes!(artist::edit, artist::delete_many))
        .routes(routes!(artist::import_candidates))
        .routes(routes!(artist::import_existing))
        .routes(routes!(artist::add_album))
        .routes(routes!(artist::update_album, artist::delete_album))
        .routes(routes!(artist::refresh_album))
        .routes(routes!(artist::monitor_albums))
        .routes(routes!(artist::list_profiles, artist::create_profile))
        .routes(routes!(artist::profile_schema))
        .routes(routes!(artist::get_profile, artist::update_profile, artist::delete_profile))
        .routes(routes!(artist::retag_preview, artist::retag))
        .routes(routes!(artist::file_tags))
        .routes(routes!(tv::refresh))
        .routes(routes!(tv::delete))
        .routes(routes!(tv::statistics))
        .routes(routes!(tv::all_statistics))
        .routes(routes!(tv::set_type))
        .routes(routes!(tv::monitor))
        .routes(routes!(tv::monitor_episodes))
        .routes(routes!(tv::scene_names))
        .routes(routes!(tv::set_scene))
        .routes(routes!(tv::refresh_episodes))
        .routes(routes!(tv::edit, tv::delete_many))
        .routes(routes!(tv::season_pass))
        .routes(routes!(tv::import_candidates))
        .routes(routes!(tv::import_existing))
        .routes(routes!(metadata::list_providers))
        .routes(routes!(metadata::get_provider, metadata::set_credentials))
        .routes(routes!(metadata::test_provider))
        .routes(routes!(metadata::media_types))
        .routes(routes!(metadata::get_settings, metadata::put_settings))
        .routes(routes!(metadata::search))
        .routes(routes!(metadata::lookup))
        .routes(routes!(metadata::title))
        .routes(routes!(metadata::album))
        .routes(routes!(metadata::credits))
        .routes(routes!(metadata::artwork))
        .routes(routes!(metadata::mappings))
        .routes(routes!(metadata::image))
        .routes(routes!(metadata::cache))
        .routes(routes!(metadata::purge))
        .routes(routes!(metadata::refresh))
        .routes(routes!(metadata::copies))
        .routes(routes!(metadata::update_copy))
        .routes(routes!(metadata::delete_copy))
        .routes(routes!(downloads::kinds))
        .routes(routes!(downloads::list_clients, downloads::create_client))
        .routes(routes!(downloads::get_client, downloads::update_client, downloads::delete_client))
        .routes(routes!(downloads::test_new_client))
        .routes(routes!(downloads::test_client))
        .routes(routes!(downloads::bulk_update_clients, downloads::bulk_delete_clients))
        .routes(routes!(downloads::test_all_clients))
        .routes(routes!(downloads::client_action))
        .routes(routes!(downloads::remove_many_from_queue))
        .routes(routes!(downloads::grab_many_from_queue))
        .routes(routes!(downloads::grab_from_queue))
        .routes(routes!(downloads::list_mappings, downloads::create_mapping))
        .routes(routes!(downloads::get_mapping, downloads::update_mapping, downloads::delete_mapping))
        .routes(routes!(downloads::queue))
        .routes(routes!(downloads::queue_status))
        .routes(routes!(downloads::refresh_queue))
        .routes(routes!(downloads::remove_from_queue))
        .routes(routes!(downloads::retry))
        .routes(routes!(downloads::blocklist, downloads::delete_blocked_many))
        .routes(routes!(downloads::delete_blocked))
        .routes(routes!(downloads::clear_blocklist))
        .routes(routes!(downloads::grab))
        .routes(routes!(downloads::grab_found))
        .routes(routes!(downloads::grab_found_bulk))
        .routes(routes!(releases::media_types))
        .routes(routes!(releases::catalog))
        .routes(routes!(releases::definitions, releases::update_definitions))
        .routes(routes!(releases::definition, releases::update_definition))
        .routes(routes!(releases::reset_definitions))
        .routes(routes!(releases::quality_profiles, releases::create_quality_profile))
        .routes(routes!(releases::quality_profile_schema))
        .routes(routes!(
            releases::quality_profile,
            releases::update_quality_profile,
            releases::delete_quality_profile
        ))
        .routes(routes!(releases::custom_formats, releases::create_custom_format))
        .routes(routes!(releases::custom_format_schema))
        .routes(routes!(releases::import_custom_formats))
        .routes(routes!(releases::delete_custom_formats, releases::update_custom_formats))
        .routes(routes!(
            releases::custom_format,
            releases::update_custom_format,
            releases::delete_custom_format
        ))
        .routes(routes!(releases::export_custom_format))
        .routes(routes!(releases::release_profiles, releases::create_release_profile))
        .routes(routes!(
            releases::release_profile,
            releases::update_release_profile,
            releases::delete_release_profile
        ))
        .routes(routes!(releases::delay_profiles, releases::create_delay_profile))
        .routes(routes!(
            releases::delay_profile,
            releases::update_delay_profile,
            releases::delete_delay_profile
        ))
        .routes(routes!(releases::reorder_delay_profile))
        .routes(routes!(releases::get_naming, releases::put_naming))
        .routes(routes!(releases::preview_naming))
        .routes(routes!(releases::naming_tokens))
        .routes(routes!(releases::parse_release))
        .routes(routes!(releases::search_releases))
        .routes(routes!(releases::push_release))
        .routes(routes!(releases::grab_found_release))
        .routes(routes!(releases::search_and_grab))
        .routes(routes!(indexers::list, indexers::create))
        .routes(routes!(indexers::schema))
        .routes(routes!(indexers::flags))
        .routes(routes!(indexers::categories))
        .routes(routes!(indexers::bulk_update, indexers::bulk_delete))
        .routes(routes!(indexers::test))
        .routes(routes!(indexers::test_all))
        .routes(routes!(indexers::get, indexers::update, indexers::delete))
        .routes(routes!(indexers::test_saved))
        .routes(routes!(indexers::download))
        .routes(routes!(indexers::newznab))
        .routes(routes!(indexers::statuses))
        .routes(routes!(indexers::stats))
        .routes(routes!(indexers::history))
        .routes(routes!(indexers::history_since))
        .routes(routes!(indexers::history_of))
        .routes(routes!(indexers::search, indexers::search_with))
        .routes(routes!(indexers::list_profiles, indexers::create_profile))
        .routes(routes!(indexers::profile_schema))
        .routes(routes!(indexers::get_profile, indexers::update_profile, indexers::delete_profile))
        .routes(routes!(indexers::list_proxies, indexers::create_proxy))
        .routes(routes!(indexers::proxy_schema))
        .routes(routes!(indexers::test_proxy))
        .routes(routes!(indexers::test_all_proxies))
        .routes(routes!(indexers::test_saved_proxy))
        .routes(routes!(indexers::action))
        .routes(routes!(indexers::proxy_action))
        .routes(routes!(indexers::get_proxy, indexers::update_proxy, indexers::delete_proxy))
        .routes(routes!(auth::status))
        .routes(routes!(auth::me))
        .routes(routes!(auth::setup))
        .routes(routes!(auth::login_local))
        .routes(routes!(auth::login_jellyfin))
        .routes(routes!(auth::login_emby))
        .routes(routes!(auth::plex_pin))
        .routes(routes!(auth::login_plex))
        .routes(routes!(auth::oidc_start))
        .routes(routes!(auth::oidc_callback))
        .routes(routes!(auth::logout))
        .routes(routes!(auth::profile, auth::update_profile))
        .routes(routes!(auth::change_password))
        .routes(routes!(auth::sessions))
        .routes(routes!(auth::revoke_session))
        .routes(routes!(auth::api_keys, auth::create_api_key))
        .routes(routes!(auth::delete_api_key))
        .routes(routes!(auth::watchlist, auth::add_watchlist))
        .routes(routes!(auth::remove_watchlist))
        .routes(routes!(users::permissions))
        .routes(routes!(users::roles))
        .routes(routes!(users::list, users::create))
        .routes(routes!(users::bulk))
        .routes(routes!(users::get, users::update, users::delete))
        .routes(routes!(users::revoke_sessions))
        .routes(routes!(users::import_candidates))
        .routes(routes!(users::import))
        .routes(routes!(users::list_requests, users::create_request))
        .routes(routes!(users::count_requests))
        .routes(routes!(users::list_request_users))
        .routes(routes!(users::list_rules, users::create_rule))
        .routes(routes!(users::update_rule, users::delete_rule))
        .routes(routes!(users::list_blocked, users::block))
        .routes(routes!(users::unblock))
        .routes(routes!(users::get_request, users::update_request, users::delete_request))
        .routes(routes!(users::approve_request))
        .routes(routes!(users::decline_request))
        .routes(routes!(users::retry_request))
        .routes(routes!(users::list_issues, users::create_issue))
        .routes(routes!(users::count_issues))
        .routes(routes!(users::update_comment, users::delete_comment))
        .routes(routes!(users::get_issue, users::delete_issue))
        .routes(routes!(users::set_issue_status))
        .routes(routes!(users::comment))
        .routes(routes!(discover::list))
        .routes(routes!(discover::music))
        .routes(routes!(discover::title))
        .routes(routes!(discover::title_ratings))
        .routes(routes!(discover::catalog))
        .routes(routes!(discover::company))
        .routes(routes!(discover::keyword))
        .routes(routes!(discover::named))
        .routes(routes!(discover::person))
        .routes(routes!(discover::collection))
        .routes(routes!(discover::recent))
        .routes(routes!(discover::watchlist))
        .routes(routes!(discover::sliders, discover::create_slider))
        .routes(routes!(discover::order_sliders))
        .routes(routes!(discover::reset_sliders))
        .routes(routes!(discover::update_slider, discover::delete_slider))
        .routes(routes!(mediaservers::list, mediaservers::create))
        .routes(routes!(mediaservers::test_new))
        .routes(routes!(mediaservers::plex_devices))
        .routes(routes!(mediaservers::encrypt_tokens))
        .routes(routes!(mediaservers::get, mediaservers::update, mediaservers::delete))
        .routes(routes!(mediaservers::test))
        .routes(routes!(mediaservers::refresh_libraries))
        .routes(routes!(mediaservers::set_library))
        .routes(routes!(mediaservers::scan_library))
        .routes(routes!(mediaservers::sync))
        .routes(routes!(mediaservers::accounts))
        .merge(metafiles::routes())
        .merge(core_extras::routes())
        .merge(notifications::routes())
        .merge(platform::routes())
        .merge(subtitles::routes())
        .merge(importlists::routes())
        .merge(trash::routes())
        .merge(maintenance::routes())
        .merge(migration::routes())
        .merge(localization::routes())
}

pub fn router() -> Router<Core> {
    let (router, _) = described().split_for_parts();
    router.method_not_allowed_fallback(method_not_allowed).fallback(not_found)
}

/// Built once: the description is the same for the life of the process.
static DOCUMENT: LazyLock<utoipa::openapi::OpenApi> = LazyLock::new(|| described().into_openapi());

/// The OpenAPI description of the API.
pub fn openapi() -> &'static utoipa::openapi::OpenApi {
    &DOCUMENT
}

/// Error body returned by every API endpoint.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ErrorBody {
    /// Stable identifier of the kind of error: `not_found`, `invalid`, `conflict`,
    /// `safe_mode`, `refused`, `unavailable` or `internal`.
    pub code: String,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: StatusCode,
    pub code: &'static str,
    pub message: String,
}

impl ApiError {
    pub fn not_found(message: impl Into<String>) -> Self {
        Self { status: StatusCode::NOT_FOUND, code: "not_found", message: message.into() }
    }

    pub fn invalid(message: impl Into<String>) -> Self {
        Self { status: StatusCode::BAD_REQUEST, code: "invalid", message: message.into() }
    }

    pub fn conflict(message: impl Into<String>) -> Self {
        Self { status: StatusCode::CONFLICT, code: "conflict", message: message.into() }
    }

    /// Something inside went wrong: the detail goes to the log, not to whoever is asking.
    pub fn internal(message: impl Into<String>) -> Self {
        let message = message.into();
        tracing::error!(error = %message, "request failed with an internal error");
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal",
            message: "Something went wrong on the server; the log has the details".to_string(),
        }
    }
}

impl From<mediarr_core::Error> for ApiError {
    fn from(error: mediarr_core::Error) -> Self {
        use mediarr_core::Error;
        match &error {
            Error::NotFound(_) => Self::not_found(error.to_string()),
            Error::Invalid(_) => Self::invalid(error.to_string()),
            Error::Conflict(_) => {
                Self { status: StatusCode::CONFLICT, code: "conflict", message: error.to_string() }
            }
            Error::Unavailable(_) => Self {
                status: StatusCode::SERVICE_UNAVAILABLE,
                code: "unavailable",
                message: error.to_string(),
            },
            Error::Fs(e) if e.is_safe_mode() => Self {
                status: StatusCode::FORBIDDEN,
                code: "safe_mode",
                message: format!("Safe mode is on, so this was not done: {error}"),
            },
            Error::Fs(e)
                if matches!(
                    e.io_kind(),
                    Some(
                        std::io::ErrorKind::PermissionDenied
                            | std::io::ErrorKind::ReadOnlyFilesystem
                            | std::io::ErrorKind::StorageFull
                    )
                ) =>
            {
                // A change refused by the filesystem itself: a folder Mediarr may not write to, a
                // read-only disk, or a full one. The caller is told the path and the reason (as
                // the error names them) rather than a bare internal error.
                tracing::warn!(error = %error, "a filesystem change was refused");
                Self { status: StatusCode::CONFLICT, code: "conflict", message: error.to_string() }
            }
            Error::Http(e) if e.is_refused() => {
                Self { status: StatusCode::FORBIDDEN, code: "refused", message: error.to_string() }
            }
            _ => {
                // A value PostgreSQL will not store is bad input, not a fault inside: too long
                // for its column (22001), or a byte it cannot encode such as a NUL (22021, 22P05).
                // Answer 400, as the request extractors do for input that is wrong before it
                // reaches the database. SQLite does not enforce these and reports numeric result
                // codes, so its errors never match here and only PostgreSQL is answered this way.
                if let Some(code) = error.database_error().and_then(mediarr_db::engine_code)
                    && matches!(code.as_str(), "22001" | "22021" | "22P05")
                {
                    return Self::invalid(
                        "a value in the request is too long or has characters that cannot be stored",
                    );
                }
                // What went wrong inside is for the log, not for whoever is asking.
                tracing::error!(error = %error, "request failed with an internal error");
                Self {
                    status: StatusCode::INTERNAL_SERVER_ERROR,
                    code: "internal",
                    message: "Something went wrong on the server; the log has the details".to_string(),
                }
            }
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.status, Json(ErrorBody { code: self.code.to_string(), message: self.message })).into_response()
    }
}

pub type ApiResult<T> = Result<Json<T>, ApiError>;

/// Changes that outlived the request that started them: a move, delete or import still
/// running after the caller went away. Counted so a shutdown can wait for them.
static CHANGES_IN_FLIGHT: AtomicUsize = AtomicUsize::new(0);

/// Counts one running change-task for as long as it is held.
struct ChangeInFlight;

impl ChangeInFlight {
    fn start() -> Self {
        CHANGES_IN_FLIGHT.fetch_add(1, Ordering::SeqCst);
        Self
    }
}

impl Drop for ChangeInFlight {
    fn drop(&mut self) {
        CHANGES_IN_FLIGHT.fetch_sub(1, Ordering::SeqCst);
    }
}

/// Runs a request that changes something to its end even if the caller goes away: the browser
/// tab is closed, a phone sleeps, or a reverse proxy gives up (the shipped nginx and Caddy
/// files give up after 300 seconds). Without this a bulk move, bulk delete, manual import or
/// maintenance run is dropped mid-way when the connection closes, leaving a title split between
/// two folders or a file replaced but not recorded.
///
/// Reads (`GET`, `HEAD`, `OPTIONS`) are passed straight through. Every other request runs in a
/// task of its own, so dropping the connection does not drop the work; the task is counted so
/// the shutdown can wait for it, and a panic in it is raised again here, so the same answer and
/// log follow as for any other request.
pub async fn finish_changes(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    use axum::http::Method;
    if matches!(*request.method(), Method::GET | Method::HEAD | Method::OPTIONS) {
        return next.run(request).await;
    }
    // Counted before the task is spawned, so the count never lags behind a task that is already
    // scheduled; the guard moves into the task and releases the count when the work ends.
    let counted = ChangeInFlight::start();
    let handle = tokio::spawn(async move {
        let _counted = counted;
        next.run(request).await
    });
    match handle.await {
        Ok(response) => response,
        Err(joined) if joined.is_panic() => std::panic::resume_unwind(joined.into_panic()),
        // The task cannot be cancelled: its handle is dropped only when the caller leaves, and
        // then the task runs on undisturbed. A join error that is not a panic is unreachable.
        Err(_) => ApiError {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal",
            message: "Something went wrong on the server; the log has the details".to_string(),
        }
        .into_response(),
    }
}

/// Waits until no change-task started by [`finish_changes`] is still running, or until `within`
/// passes. Run as the server stops, before the core is closed, so a change that outlived its
/// request still finishes against a live core.
pub async fn wait_for_finishing_changes(within: std::time::Duration) {
    let start = std::time::Instant::now();
    loop {
        let remaining = CHANGES_IN_FLIGHT.load(Ordering::SeqCst);
        if remaining == 0 {
            return;
        }
        if start.elapsed() >= within {
            tracing::warn!(remaining, "some background changes did not finish before shutting down");
            return;
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
}

/// Answers a request whose handling panicked. Without this the connection would be closed
/// with no answer at all; with it the caller gets the same `internal` error as for any other
/// failure inside, the panic is in the log with the request it belongs to, and the server
/// goes on answering.
pub async fn answer_panics(request: axum::extract::Request, next: axum::middleware::Next) -> Response {
    use futures_util::FutureExt;

    let (method, path) = (request.method().clone(), request.uri().path().to_string());
    match std::panic::AssertUnwindSafe(next.run(request)).catch_unwind().await {
        Ok(response) => response,
        Err(panic) => {
            let said = panic
                .downcast_ref::<&str>()
                .map(|text| (*text).to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "nothing that can be shown".to_string());
            tracing::error!(%method, %path, panic = %said, "handling a request panicked");
            ApiError {
                status: StatusCode::INTERNAL_SERVER_ERROR,
                code: "internal",
                message: "Something went wrong on the server; the log has the details".to_string(),
            }
            .into_response()
        }
    }
}

/// A JSON request body; anything that does not fit is answered in the API's error shape. A
/// body that carries the escape `\u0000`, which stands for a NUL, is refused before it is
/// parsed: a NUL is never meaningful in the text the API takes, and not every database can
/// store one, so it is bad input rather than a fault inside.
#[derive(Debug)]
pub struct Body<T>(pub T);

impl<T, S> FromRequest<S> for Body<T>
where
    T: serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request(request: axum::extract::Request, state: &S) -> Result<Self, Self::Rejection> {
        // Buffer the body under the size limit it already carries in the request, then hand the
        // same bytes to `Json`: the content type is still checked and the same error shapes come
        // back, with only the NUL check added in between. The headers are kept for `Json` because
        // reading the bytes consumes the request.
        let (parts, body) = request.into_parts();
        let headers = parts.headers.clone();
        let bytes = axum::body::Bytes::from_request(axum::extract::Request::from_parts(parts, body), state)
            .await
            .map_err(|rejection| {
                let status = rejection.status();
                let message = if status == StatusCode::PAYLOAD_TOO_LARGE {
                    "what was sent is larger than the 2 MB taken here".to_string()
                } else {
                    rejection.body_text()
                };
                ApiError { status, code: "invalid", message }
            })?;
        if has_nul_escape(&bytes) {
            return Err(ApiError::invalid("a value in the request holds a character that cannot be stored"));
        }
        let mut rebuilt = axum::extract::Request::new(axum::body::Body::from(bytes));
        *rebuilt.headers_mut() = headers;
        // The size limit was already applied while buffering, so it is turned off here; otherwise
        // `Json` would read the bytes through the 2 MB default again and could refuse a body a
        // larger per-route limit had just allowed.
        axum::extract::DefaultBodyLimit::disable().apply(&mut rebuilt);
        let Json(value) = Json::<T>::from_request(rebuilt, state).await?;
        Ok(Self(value))
    }
}

/// Whether a JSON text holds the escape `\u0000`, which decodes to a NUL. The `u0000` is an
/// escape only when the backslash before it introduces one, that is when the run of backslashes
/// ending just before it has an odd length; an even run is literal backslashes followed by the
/// letters `u0000`.
fn has_nul_escape(bytes: &[u8]) -> bool {
    let mut from = 0;
    while let Some(offset) = bytes[from..].windows(5).position(|window| window == b"u0000") {
        let at = from + offset;
        let backslashes = bytes[..at].iter().rev().take_while(|&&byte| byte == b'\\').count();
        if backslashes % 2 == 1 {
            return true;
        }
        from = at + 5;
    }
    false
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        let status = rejection.status();
        let message = if status == StatusCode::PAYLOAD_TOO_LARGE {
            "what was sent is larger than the 2 MB taken here".to_string()
        } else {
            rejection.body_text()
        };
        Self { status, code: "invalid", message }
    }
}

/// Query parameters; anything that does not fit is answered in the API's error shape. A query
/// that percent-encodes a NUL (`%00`) is refused as bad input: a NUL is never meaningful here,
/// and not every database can store one.
#[derive(Debug)]
pub struct Query<T>(pub T);

impl<T, S> FromRequestParts<S> for Query<T>
where
    T: serde::de::DeserializeOwned,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        if parts.uri.query().is_some_and(|query| query.contains("%00")) {
            return Err(ApiError::invalid("a value in the request holds a character that cannot be stored"));
        }
        let axum::extract::Query(value) = axum::extract::Query::<T>::from_request_parts(parts, state).await?;
        Ok(Self(value))
    }
}

impl From<QueryRejection> for ApiError {
    fn from(rejection: QueryRejection) -> Self {
        Self::invalid(rejection.body_text())
    }
}

/// A path parameter; one that does not parse names something that does not exist. A path that
/// percent-encodes a NUL (`%00`) is refused as bad input: a NUL is never meaningful here, and
/// not every database can store one.
#[derive(Debug)]
pub struct Path<T>(pub T);

impl<T, S> FromRequestParts<S> for Path<T>
where
    T: serde::de::DeserializeOwned + Send,
    S: Send + Sync,
{
    type Rejection = ApiError;

    async fn from_request_parts(
        parts: &mut axum::http::request::Parts,
        state: &S,
    ) -> Result<Self, Self::Rejection> {
        if parts.uri.path().contains("%00") {
            return Err(ApiError::invalid("a value in the request holds a character that cannot be stored"));
        }
        let axum::extract::Path(value) = axum::extract::Path::<T>::from_request_parts(parts, state).await?;
        Ok(Self(value))
    }
}

impl From<PathRejection> for ApiError {
    fn from(_: PathRejection) -> Self {
        Self::not_found("nothing has that id")
    }
}

/// The error answers operations share, each described once. An operation lists the ones it
/// can actually give.
pub mod answers {
    use super::ErrorBody;

    /// `invalid`: the request cannot be carried out as given: a value that is not accepted, a
    /// parameter that does not parse, a body that is not JSON. The message says what to change.
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 400)]
    pub struct Invalid(pub ErrorBody);

    /// `refused`: the request was made by a page of another site.
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 403)]
    pub struct OtherSite(pub ErrorBody);

    /// `not_found`: what the address names does not exist.
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 404)]
    pub struct NotFound(pub ErrorBody);

    /// `conflict`: the request cannot be carried out in the current state, for example
    /// because the name is taken.
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 409)]
    pub struct Conflict(pub ErrorBody);

    /// `invalid`: the body is larger than the server reads (2 MiB; 32 MiB for subtitle files,
    /// imports of existing folders and manual imports).
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 413)]
    pub struct BodyTooLarge(pub ErrorBody);

    /// `invalid`: the body was not sent as JSON (`Content-Type: application/json`).
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 415)]
    pub struct BodyNotJson(pub ErrorBody);

    /// `invalid`: the body is JSON but not of the described shape: a field is missing, has the
    /// wrong type, or is not one the operation knows. (One wrong type is answered with `400`
    /// instead: anything but text where one of a fixed set of words is expected.)
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 422)]
    pub struct BodyOfWrongShape(pub ErrorBody);

    /// `internal`: something went wrong on the server; its log has the details.
    #[derive(Debug, utoipa::IntoResponses)]
    #[response(status = 500)]
    pub struct Internal(pub ErrorBody);
}

async fn not_found(uri: axum::http::Uri) -> ApiError {
    ApiError::not_found(format!("no API endpoint at {}", uri.path()))
}

async fn method_not_allowed(method: axum::http::Method, uri: axum::http::Uri) -> ApiError {
    ApiError {
        status: StatusCode::METHOD_NOT_ALLOWED,
        code: "invalid",
        message: format!("{} does not accept {method}", uri.path()),
    }
}
