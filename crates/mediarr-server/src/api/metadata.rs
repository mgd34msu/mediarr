//! The metadata gateway: providers, their keys, the order they are asked in, and what they
//! know about titles, served from the gateway's cache when they cannot be reached.

use std::collections::BTreeMap;
use std::sync::Arc;

use axum::Json;
use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use mediarr_core::Core;
use mediarr_core::commands::{Command, Priority, Trigger};
use mediarr_metadata::fetch::ProviderStatus;
use mediarr_metadata::gateway::{CacheStatistics, MediaSources, SettingsView, TestResult, Title};
use mediarr_metadata::mirror::{CopyStatus, SYNC as COPY_SYNC};
use mediarr_metadata::model::{
    Album, AnimeEntry, Artist, Credit, Freshness, Hit, Image, Movie, SceneName, SceneNumber, Series,
};
use mediarr_metadata::provider::Scope;
use mediarr_metadata::tasks::{PURGE, PurgeRequest, REFRESH, RefreshRequest};
use mediarr_metadata::{Error, Gateway};

use super::{ApiError, ApiResult, Body, Path, Query, answers};

impl From<Error> for ApiError {
    fn from(error: Error) -> Self {
        match &error {
            Error::NotFound(_) => Self::not_found(error.to_string()),
            Error::Invalid(_) => Self::invalid(error.to_string()),
            Error::NoKey { .. }
            | Error::KeyRejected { .. }
            | Error::RateLimited { .. }
            | Error::NotYet { .. }
            | Error::Unreachable { .. }
            | Error::Unexpected { .. }
            | Error::Unavailable { .. } => {
                // The gateway takes the user's keys out of everything it says.
                Self {
                    status: StatusCode::SERVICE_UNAVAILABLE,
                    code: "unavailable",
                    message: error.to_string(),
                }
            }
            Error::Internal(_) => mediarr_core::Error::Internal(error.to_string()).into(),
        }
    }
}

/// `unavailable`: no provider that could answer could be asked, and nothing of theirs is in
/// the cache: none has a key, their keys were refused, they asked to be left alone for now,
/// or they cannot be reached. The message says which and why.
#[derive(Debug, utoipa::IntoResponses)]
#[response(status = 503)]
pub struct Unavailable(pub super::ErrorBody);

fn gateway(core: &Core) -> Result<Arc<Gateway>, ApiError> {
    core.service::<Gateway>()
        .ok_or_else(|| mediarr_core::Error::Internal("the metadata gateway is not running".into()).into())
}

/// A media type named in the address: one that does not exist is a place that does not exist.
fn media_type(core: &Core, media_type: &str) -> Result<(), ApiError> {
    match core.media_types().get(media_type) {
        Some(_) => Ok(()),
        None => Err(ApiError::not_found(format!("there is no media type {media_type}"))),
    }
}

// ----- providers -----------------------------------------------------------------------------

/// Every metadata provider, with what it can do and how it is doing.
#[utoipa::path(
    get,
    path = "/metadata/provider",
    operation_id = "listMetadataProviders",
    tag = "Metadata",
    responses(
        (status = 200, description = "The providers", body = Vec<ProviderStatus>),
        answers::Internal
    )
)]
pub async fn list_providers(State(core): State<Core>) -> ApiResult<Vec<ProviderStatus>> {
    Ok(Json(gateway(&core)?.providers()))
}

/// One metadata provider.
#[utoipa::path(
    get,
    path = "/metadata/provider/{id}",
    operation_id = "getMetadataProvider",
    tag = "Metadata",
    params(("id", description = "Short name of the provider, for example `tmdb`")),
    responses(
        (status = 200, description = "The provider", body = ProviderStatus),
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn get_provider(State(core): State<Core>, Path(id): Path<String>) -> ApiResult<ProviderStatus> {
    Ok(Json(gateway(&core)?.provider(&id)?))
}

/// New values for some credentials of a provider.
#[derive(Debug, Clone, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct CredentialsChange {
    /// By the name of the credential (`credentials[].name` of the provider): the new value,
    /// or `null` or an empty text to clear it. Credentials left out stay as they are.
    pub credentials: BTreeMap<String, Option<String>>,
}

/// Sets or clears the credentials of a provider, such as its API key.
///
/// The values are stored and used, never given out again: the provider shows only whether
/// each is set. Setting a credential forgets that the provider refused the one before.
#[utoipa::path(
    put,
    path = "/metadata/provider/{id}",
    operation_id = "setMetadataCredentials",
    tag = "Metadata",
    params(("id", description = "Short name of the provider, for example `tmdb`")),
    request_body = CredentialsChange,
    responses(
        (status = 200, description = "The provider with its credentials as they are now", body = ProviderStatus),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn set_credentials(
    State(core): State<Core>,
    Path(id): Path<String>,
    Body(change): Body<CredentialsChange>,
) -> ApiResult<ProviderStatus> {
    Ok(Json(gateway(&core)?.set_credentials(&id, change.credentials).await?))
}

/// Asks a provider for something small, past the cache, with the credentials that are set.
///
/// The answer says whether the provider accepted them; a provider that refuses its key is
/// marked so until its key is changed or it answers again.
#[utoipa::path(
    post,
    path = "/metadata/provider/{id}/test",
    operation_id = "testMetadataProvider",
    tag = "Metadata",
    params(("id", description = "Short name of the provider, for example `tmdb`")),
    responses(
        (status = 200, description = "What became of the test", body = TestResult),
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn test_provider(State(core): State<Core>, Path(id): Path<String>) -> ApiResult<TestResult> {
    Ok(Json(gateway(&core)?.test(&id).await?))
}

/// Every media type that has metadata, with the providers each of its lists can hold and
/// the order it uses until the user sets one.
#[utoipa::path(
    get,
    path = "/metadata/mediatype",
    operation_id = "listMetadataMediaTypes",
    tag = "Metadata",
    responses(
        (status = 200, description = "The media types that have metadata", body = Vec<MediaSources>),
        answers::Internal
    )
)]
pub async fn media_types(State(core): State<Core>) -> ApiResult<Vec<MediaSources>> {
    Ok(Json(gateway(&core)?.media_sources()))
}

// ----- settings ------------------------------------------------------------------------------

/// The settings of the gateway: the contact sent to providers that ask for one, how long to
/// wait for a rate limit, the order of providers for each media type and the cache limits.
#[utoipa::path(
    get,
    path = "/metadata/settings",
    operation_id = "getMetadataSettings",
    tag = "Metadata",
    responses(
        (status = 200, description = "The settings", body = SettingsView),
        answers::Internal
    )
)]
pub async fn get_settings(State(core): State<Core>) -> ApiResult<SettingsView> {
    Ok(Json(gateway(&core)?.settings()))
}

/// Changes the settings of the gateway, all at once.
///
/// Each order may name only providers that serve the media type and can do what the list is
/// for; nothing is saved when any part is refused.
#[utoipa::path(
    put,
    path = "/metadata/settings",
    operation_id = "putMetadataSettings",
    tag = "Metadata",
    request_body = SettingsView,
    responses(
        (status = 200, description = "The settings as they are now", body = SettingsView),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn put_settings(
    State(core): State<Core>,
    Body(view): Body<SettingsView>,
) -> ApiResult<SettingsView> {
    Ok(Json(gateway(&core)?.set_settings(view).await?))
}

// ----- asking ----------------------------------------------------------------------------------

/// What to search for.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct SearchQuery {
    /// The words to search for.
    pub term: String,
    /// Only titles of this year, where the provider can tell.
    pub year: Option<i32>,
    /// `title` to search titles; `item` to search what is below them (albums, for music).
    #[param(inline)]
    pub scope: Scope,
    /// For a search of albums: the artist they are by.
    pub artist: Option<String>,
    /// The most results wanted, 1 to 100; 10 when left out or 0.
    #[param(maximum = 100)]
    pub limit: u32,
}

/// Results of a search or lookup, with where they came from.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Hits {
    pub results: Vec<Hit>,
    pub freshness: Freshness,
}

/// Searches a media type's providers by words: the results of the first provider in the
/// media type's order that has any.
#[utoipa::path(
    get,
    path = "/metadata/{mediaType}/search",
    operation_id = "searchMetadata",
    tag = "Metadata",
    params(("mediaType", description = "Id of the media type, for example `movie`"), SearchQuery),
    responses(
        (status = 200, description = "The results, perhaps none", body = Hits),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn search(
    State(core): State<Core>,
    Path(kind): Path<String>,
    Query(query): Query<SearchQuery>,
) -> ApiResult<Hits> {
    media_type(&core, &kind)?;
    let limit = if query.limit == 0 { 10 } else { query.limit.min(100) };
    let asked = mediarr_metadata::provider::Query {
        term: mediarr_core::text::required("the search term", &query.term, 500)?,
        year: query.year,
        scope: query.scope,
        artist: mediarr_core::text::optional("the artist", query.artist.as_deref(), 500)?,
        limit: usize::try_from(limit).unwrap_or(10),
    };
    let (results, freshness) = gateway(&core)?.search(&kind, &asked).await?;
    Ok(Json(Hits { results, freshness }))
}

/// An identifier of some provider to look up.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct LookupQuery {
    /// Which provider's identifier `id` is: a provider's short name, or `imdb`.
    pub source: String,
    /// The identifier.
    pub id: String,
}

/// Finds a media type's titles by an identifier of some provider: the results of the first
/// provider in the media type's order that can look such identifiers up and knows it.
#[utoipa::path(
    get,
    path = "/metadata/{mediaType}/lookup",
    operation_id = "lookupMetadata",
    tag = "Metadata",
    params(("mediaType", description = "Id of the media type, for example `movie`"), LookupQuery),
    responses(
        (status = 200, description = "The titles found, perhaps none", body = Hits),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn lookup(
    State(core): State<Core>,
    Path(kind): Path<String>,
    Query(query): Query<LookupQuery>,
) -> ApiResult<Hits> {
    media_type(&core, &kind)?;
    let (results, freshness) = gateway(&core)?.lookup(&kind, &query.source, &query.id).await?;
    Ok(Json(Hits { results, freshness }))
}

/// One title in full. Exactly one of `movie`, `series` and `artist` is set: the one of the
/// media type's kind.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleAnswer {
    #[schema(required = true)]
    pub movie: Option<Movie>,
    #[schema(required = true)]
    pub series: Option<Series>,
    #[schema(required = true)]
    pub artist: Option<Artist>,
    pub freshness: Freshness,
}

/// One title in full, put together from the media type's providers in its order.
///
/// The first provider that has the title gives every field it has; the providers after it
/// fill only what is still empty, add identifiers, ratings and pictures, and fill in the
/// episodes the first one has with what they know of the same season and number.
#[utoipa::path(
    get,
    path = "/metadata/{mediaType}/title/{source}/{id}",
    operation_id = "getMetadataTitle",
    tag = "Metadata",
    params(
        ("mediaType", description = "Id of the media type, for example `movie`"),
        ("source", description = "Which provider's identifier `id` is, for example `tmdb`, or `imdb`"),
        ("id", description = "The identifier")
    ),
    responses(
        (status = 200, description = "The title", body = TitleAnswer),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn title(
    State(core): State<Core>,
    Path((kind, source, id)): Path<(String, String, String)>,
) -> ApiResult<TitleAnswer> {
    media_type(&core, &kind)?;
    let (title, freshness) =
        gateway(&core)?.title(&kind, &source, &id, mediarr_metadata::fetch::Mode::Normal).await?;
    let mut answer = TitleAnswer { movie: None, series: None, artist: None, freshness };
    match title {
        Title::Movie(movie) => answer.movie = Some(*movie),
        Title::Series(series) => answer.series = Some(*series),
        Title::Artist(artist) => answer.artist = Some(*artist),
    }
    Ok(Json(answer))
}

/// One album with its releases.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumAnswer {
    pub album: Album,
    pub freshness: Freshness,
}

/// One album with its releases, media and tracks. Only music has items that are looked up on
/// their own.
#[utoipa::path(
    get,
    path = "/metadata/{mediaType}/album/{source}/{id}",
    operation_id = "getMetadataAlbum",
    tag = "Metadata",
    params(
        ("mediaType", description = "Id of the media type, for example `artist`"),
        ("source", description = "Which provider's identifier `id` is, for example `musicbrainz`"),
        ("id", description = "The identifier of the album (a release group, for MusicBrainz)")
    ),
    responses(
        (status = 200, description = "The album", body = AlbumAnswer),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn album(
    State(core): State<Core>,
    Path((kind, source, id)): Path<(String, String, String)>,
) -> ApiResult<AlbumAnswer> {
    media_type(&core, &kind)?;
    let (album, freshness) =
        gateway(&core)?.album(&kind, &source, &id, mediarr_metadata::fetch::Mode::Normal).await?;
    Ok(Json(AlbumAnswer { album, freshness }))
}

/// The people of a title.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CreditsAnswer {
    pub credits: Vec<Credit>,
    pub freshness: Freshness,
}

/// The cast and crew of a title, from the first provider in the media type's order that
/// lists any.
#[utoipa::path(
    get,
    path = "/metadata/{mediaType}/credits/{source}/{id}",
    operation_id = "getMetadataCredits",
    tag = "Metadata",
    params(
        ("mediaType", description = "Id of the media type, for example `movie`"),
        ("source", description = "Which provider's identifier `id` is, for example `tmdb`, or `imdb`"),
        ("id", description = "The identifier")
    ),
    responses(
        (status = 200, description = "The people, perhaps none", body = CreditsAnswer),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn credits(
    State(core): State<Core>,
    Path((kind, source, id)): Path<(String, String, String)>,
) -> ApiResult<CreditsAnswer> {
    media_type(&core, &kind)?;
    let (credits, freshness) = gateway(&core)?.credits(&kind, &source, &id).await?;
    Ok(Json(CreditsAnswer { credits, freshness }))
}

/// Which pictures.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ArtworkQuery {
    /// `title` for pictures of the title; `item` for those of an item below it (an album).
    #[param(inline)]
    pub scope: Scope,
}

/// Pictures of a title or an item.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtworkAnswer {
    /// Each with the address of its provider and the address it is served at here (`local`).
    pub images: Vec<Image>,
    pub freshness: Freshness,
}

/// Pictures of a title, or of an item below it, from every artwork provider of the media type
/// that can be asked, in the order of the settings.
#[utoipa::path(
    get,
    path = "/metadata/{mediaType}/artwork/{source}/{id}",
    operation_id = "getMetadataArtwork",
    tag = "Metadata",
    params(
        ("mediaType", description = "Id of the media type, for example `movie`"),
        ("source", description = "Which provider's identifier `id` is, for example `tmdb`, or `imdb`"),
        ("id", description = "The identifier"),
        ArtworkQuery
    ),
    responses(
        (status = 200, description = "The pictures, perhaps none", body = ArtworkAnswer),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn artwork(
    State(core): State<Core>,
    Path((kind, source, id)): Path<(String, String, String)>,
    Query(query): Query<ArtworkQuery>,
) -> ApiResult<ArtworkAnswer> {
    media_type(&core, &kind)?;
    let (images, freshness) = gateway(&core)?.artwork(&kind, query.scope, &source, &id).await?;
    Ok(Json(ArtworkAnswer { images, freshness }))
}

/// How the release scene and AniDB number a series.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct MappingsAnswer {
    /// Episodes whose scene numbering differs from the provider's (TheXEM).
    pub scene_numbers: Vec<SceneNumber>,
    /// The names the scene gives the series, by season (TheXEM).
    pub scene_names: Vec<SceneName>,
    /// The AniDB entries of the series with their numbering (Anime-Lists).
    pub anime: Vec<AnimeEntry>,
    pub freshness: Freshness,
}

/// Scene numbering, scene names and anime mappings of a series, each from the first mapping
/// provider of the media type that has them. A series nobody maps has empty lists.
#[utoipa::path(
    get,
    path = "/metadata/{mediaType}/mapping/{source}/{id}",
    operation_id = "getMetadataMappings",
    tag = "Metadata",
    params(
        ("mediaType", description = "Id of the media type, for example `series`"),
        ("source", description = "Which provider's identifier `id` is, for example `tvdb`, `anidb` or `imdb`"),
        ("id", description = "The identifier")
    ),
    responses(
        (status = 200, description = "The mappings, perhaps none", body = MappingsAnswer),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn mappings(
    State(core): State<Core>,
    Path((kind, source, id)): Path<(String, String, String)>,
) -> ApiResult<MappingsAnswer> {
    media_type(&core, &kind)?;
    let (mappings, freshness) = gateway(&core)?.mappings(&kind, &source, &id).await?;
    Ok(Json(MappingsAnswer {
        scene_numbers: mappings.scene_numbers,
        scene_names: mappings.scene_names,
        anime: mappings.anime,
        freshness,
    }))
}

// ----- pictures ----------------------------------------------------------------------------

/// Which picture, at what size.
#[derive(Debug, Clone, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[into_params(parameter_in = Query)]
pub struct ImageQuery {
    /// The address a provider gives the picture under (`url` of an image). It must be an
    /// https address on a picture host of a metadata provider.
    pub url: String,
    /// The height to have it at: 35, 70, 180, 250, 360 or 500 pixels. Its own size when left
    /// out. A picture is never made larger than it is.
    pub height: Option<u32>,
}

/// The bytes of a picture.
#[derive(Debug, utoipa::ToSchema)]
#[schema(value_type = String, format = Binary)]
pub struct Picture(pub Vec<u8>);

/// The answer for a picture that could not be had: with the time after which it is worth asking
/// for again, when that is known.
pub(super) fn without_picture(error: Error) -> Response {
    let wait = error.retry_after();
    let mut response = ApiError::from(error).into_response();
    if let Some(wait) = wait {
        response.headers_mut().insert(header::RETRY_AFTER, HeaderValue::from(wait.as_secs().max(1)));
    }
    response
}

/// A picture of a provider, served from the data directory: fetched once and kept, so that
/// the browser never has to contact a provider. One that does not come within two seconds is
/// answered with 503 and `Retry-After`, and is fetched on meanwhile.
#[utoipa::path(
    get,
    path = "/metadata/image",
    operation_id = "getMetadataImage",
    tag = "Metadata",
    params(ImageQuery),
    responses(
        (status = 200, description = "The picture, as JPEG, PNG or WebP", body = Picture, content_type = "image/*"),
        answers::Invalid,
        answers::NotFound,
        answers::Internal,
        Unavailable
    )
)]
pub async fn image(State(core): State<Core>, Query(query): Query<ImageQuery>) -> Result<Response, ApiError> {
    let picture = match gateway(&core)?.image_soon(&query.url, query.height).await {
        Ok(picture) => picture,
        Err(error) => {
            let mut answer = without_picture(error);
            // A page asks for the same pictures over and over; one that does not exist will
            // hardly do so within the hour.
            if answer.status() == StatusCode::NOT_FOUND {
                let kept = HeaderValue::from_static("private, max-age=3600");
                answer.headers_mut().insert(header::CACHE_CONTROL, kept);
            }
            return Ok(answer);
        }
    };
    Ok((
        [
            (header::CONTENT_TYPE, picture.content_type.to_string()),
            (header::CACHE_CONTROL, "private, max-age=86400".to_string()),
        ],
        picture.bytes,
    )
        .into_response())
}

// ----- the cache -------------------------------------------------------------------------------

/// What the cache holds, by provider and class, and the pictures kept.
#[utoipa::path(
    get,
    path = "/metadata/cache",
    operation_id = "getMetadataCache",
    tag = "Metadata",
    responses(
        (status = 200, description = "The cache", body = CacheStatistics),
        answers::Internal
    )
)]
pub async fn cache(State(core): State<Core>) -> ApiResult<CacheStatistics> {
    Ok(Json(gateway(&core)?.statistics().await?))
}

/// Queues the removal of cached answers, and of the kept pictures when asked.
#[utoipa::path(
    post,
    path = "/metadata/cache/purge",
    operation_id = "purgeMetadataCache",
    tag = "Metadata",
    request_body = PurgeRequest,
    responses(
        (status = 201, description = "The queued command, or the one already doing this work", body = Command),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn purge(
    State(core): State<Core>,
    Body(request): Body<PurgeRequest>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    let body = serde_json::to_value(&request).map_err(|e| mediarr_core::Error::Internal(e.to_string()))?;
    let command = core.commands().push(PURGE, body, Priority::Normal, Trigger::Manual).await?;
    Ok((StatusCode::CREATED, Json(command)))
}

/// Queues asking the providers again for cached answers: those past their time, or all of
/// them. Each is asked with its validators, so an unchanged answer costs the provider little.
#[utoipa::path(
    post,
    path = "/metadata/cache/refresh",
    operation_id = "refreshMetadataCache",
    tag = "Metadata",
    request_body = RefreshRequest,
    responses(
        (status = 201, description = "The queued command, or the one already doing this work", body = Command),
        answers::Invalid,
        answers::OtherSite,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn refresh(
    State(core): State<Core>,
    Body(request): Body<RefreshRequest>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    let body = serde_json::to_value(&request).map_err(|e| mediarr_core::Error::Internal(e.to_string()))?;
    let command = core.commands().push(REFRESH, body, Priority::Normal, Trigger::Manual).await?;
    Ok((StatusCode::CREATED, Json(command)))
}

// ----- local copies ----------------------------------------------------------------------------

/// The local copies of metadata sources: how each is read, how far it is, how big it is.
#[utoipa::path(
    get,
    path = "/metadata/copies",
    operation_id = "listMetadataCopies",
    tag = "Metadata",
    responses(
        (status = 200, description = "Every source that can be copied", body = Vec<CopyStatus>),
        answers::Internal
    )
)]
pub async fn copies(State(core): State<Core>) -> ApiResult<Vec<CopyStatus>> {
    Ok(Json(gateway(&core)?.copies().statuses().await))
}

/// Queues an update of one copy now, whether it is due or not. A copy that is being updated
/// already goes on with that update.
#[utoipa::path(
    post,
    path = "/metadata/copies/{source}/update",
    operation_id = "updateMetadataCopy",
    tag = "Metadata",
    params(("source" = String, Path, description = "tmdb, tvmaze, thexem or animelists")),
    responses(
        (status = 201, description = "The queued command", body = Command),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Conflict,
        answers::Internal
    )
)]
pub async fn update_copy(
    State(core): State<Core>,
    Path(source): Path<String>,
) -> Result<(StatusCode, Json<Command>), ApiError> {
    if !matches!(source.as_str(), "tmdb" | "tvmaze" | "thexem" | "animelists") {
        return Err(ApiError::not_found(format!("there is no local copy of {source}")));
    }
    let body = serde_json::json!({ "source": source });
    let command = core.commands().push(COPY_SYNC, body, Priority::Normal, Trigger::Manual).await?;
    Ok((StatusCode::CREATED, Json(command)))
}

/// Deletes a copy: its file is removed, and the copy is read again from the start at its
/// next update, unless it is set to live.
#[utoipa::path(
    delete,
    path = "/metadata/copies/{source}",
    operation_id = "deleteMetadataCopy",
    tag = "Metadata",
    params(("source" = String, Path, description = "tmdb, tvmaze, thexem or animelists")),
    responses(
        (status = 204, description = "The copy is gone"),
        answers::Invalid,
        answers::OtherSite,
        answers::NotFound,
        answers::Internal
    )
)]
pub async fn delete_copy(
    State(core): State<Core>,
    Path(source): Path<String>,
) -> Result<StatusCode, ApiError> {
    gateway(&core)?.copies().delete(&source).await?;
    Ok(StatusCode::NO_CONTENT)
}
