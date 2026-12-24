//! Discovery for requesting: lists with the marks of what is requested and available, the
//! request page of a title, people, collections, the rows of the Discover page, and what was
//! recently added to the media servers.

use axum::Json;
use axum::extract::State;
use axum::http::StatusCode;
use mediarr_core::Core;
use mediarr_metadata::discover::{
    DiscoverCatalog, DiscoverCompany, DiscoverKeyword, DiscoverList, DiscoverMedia, DiscoverOption,
    DiscoverQuery,
};
use mediarr_users::model::{
    DiscoverCollection, DiscoverPerson, DiscoverRecent, DiscoverResults, DiscoverSlider, DiscoverSliderInput,
    DiscoverSliderKind, DiscoverSliderOrder, DiscoverTitle, UserWatchlistEntry,
};
use mediarr_users::permissions as p;

use super::auth::{Forbidden, Unauthorized, Unavailable, users};
use super::{ApiError, ApiResult, Body, Path, Query, answers};
use crate::auth::Caller;

fn gateway(core: &Core) -> Result<std::sync::Arc<mediarr_metadata::Gateway>, ApiError> {
    core.service::<mediarr_metadata::Gateway>()
        .ok_or_else(|| mediarr_core::Error::Internal("the metadata gateway is not running".into()).into())
}

/// Which list to show.
#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct DiscoverListQuery {
    /// `movie` or `series`; left out, trending and search lists hold both.
    pub media: Option<DiscoverMedia>,
    /// `trending`, `popular`, `upcoming`, `topRated`, `nowPlaying`, `genre`, `studio`,
    /// `network`, `keyword`, `language`, `watchProvider`, `recommendations`, `similar`,
    /// `search`.
    pub list: String,
    /// The genre, studio, network, keyword or streaming service; the title for
    /// recommendations and similar titles.
    pub id: Option<String>,
    /// The language, for `language`.
    pub code: Option<String>,
    /// The region, for `watchProvider` (the user's streaming region when left out), and the
    /// region release dates count in.
    pub region: Option<String>,
    /// The words, for `search`.
    pub term: Option<String>,
    /// For `trending`: the week rather than the day.
    pub week: bool,
    /// From 1.
    pub page: u32,
}

fn number(id: Option<&String>, what: &str) -> Result<i64, ApiError> {
    id.and_then(|id| id.trim().parse().ok())
        .ok_or_else(|| ApiError::invalid(format!("give the {what} as id")))
}

fn list_of(query: &DiscoverListQuery) -> Result<DiscoverList, ApiError> {
    let id = query.id.as_ref();
    Ok(match query.list.as_str() {
        "trending" | "" => DiscoverList::Trending { week: query.week },
        "popular" => DiscoverList::Popular,
        "upcoming" => DiscoverList::Upcoming,
        "topRated" => DiscoverList::TopRated,
        "nowPlaying" => DiscoverList::NowPlaying,
        "genre" => DiscoverList::Genre { id: number(id, "genre")? },
        "studio" => DiscoverList::Studio { id: number(id, "studio")? },
        "network" => DiscoverList::Network { id: number(id, "network")? },
        "keyword" => DiscoverList::Keyword { id: number(id, "keyword")? },
        "language" => DiscoverList::Language {
            code: query
                .code
                .clone()
                .filter(|c| !c.is_empty())
                .ok_or_else(|| ApiError::invalid("give the language as code"))?,
        },
        "watchProvider" => DiscoverList::WatchProvider {
            id: number(id, "streaming service")?,
            // Left empty, the user's streaming region is filled in.
            region: query.region.clone().unwrap_or_default(),
        },
        "recommendations" => DiscoverList::Recommendations {
            id: id
                .cloned()
                .filter(|i| !i.is_empty())
                .ok_or_else(|| ApiError::invalid("give the title as id"))?,
        },
        "similar" => DiscoverList::Similar {
            id: id
                .cloned()
                .filter(|i| !i.is_empty())
                .ok_or_else(|| ApiError::invalid("give the title as id"))?,
        },
        "search" => DiscoverList::Search {
            term: query
                .term
                .clone()
                .filter(|t| !t.trim().is_empty())
                .ok_or_else(|| ApiError::invalid("give the words to search for"))?,
        },
        other => return Err(ApiError::invalid(format!("there is no list {other}"))),
    })
}

/// A list to browse, with the marks of what is requested and available.
#[utoipa::path(
    get,
    path = "/discover/list",
    operation_id = "discoverList",
    tag = "Discover",
    params(DiscoverListQuery),
    responses(
        (status = 200, description = "One page of the list", body = DiscoverResults),
        answers::Invalid,
        Unauthorized,
        Unavailable,
        answers::Internal
    )
)]
pub async fn list(
    State(core): State<Core>,
    Caller(me): Caller,
    Query(query): Query<DiscoverListQuery>,
) -> ApiResult<DiscoverResults> {
    let mut asked = DiscoverQuery::new(query.media, list_of(&query)?, query.page.clamp(1, 500));
    if query.list == "watchProvider" {
        asked.region = query.region.clone().filter(|region| !region.trim().is_empty());
    }
    Ok(Json(users(&core)?.discover(asked, &me).await?))
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct DiscoverMusicQuery {
    /// An artist's name.
    pub term: String,
}

/// Artists found by name, for requesting music.
#[utoipa::path(
    get,
    path = "/discover/music",
    operation_id = "discoverMusic",
    tag = "Discover",
    params(DiscoverMusicQuery),
    responses((status = 200, description = "The artists", body = DiscoverResults), answers::Invalid, Unauthorized, Unavailable, answers::Internal)
)]
pub async fn music(
    State(core): State<Core>,
    Query(query): Query<DiscoverMusicQuery>,
) -> ApiResult<DiscoverResults> {
    Ok(Json(users(&core)?.discover_music(&query.term).await?))
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct DiscoverTitleQuery {
    /// The provider the id is of; `tmdb` for films and series, `musicbrainz` for music
    /// when left out.
    pub source: Option<String>,
}

/// Everything the request page of a title shows: the title in full, what is requested and
/// available of it, where the media servers have it.
#[utoipa::path(
    get,
    path = "/discover/title/{mediaType}/{id}",
    operation_id = "discoverTitle",
    tag = "Discover",
    params(("mediaType", description = "The media type"), ("id", description = "The title's id at the source"), DiscoverTitleQuery),
    responses(
        (status = 200, description = "The title", body = DiscoverTitle),
        answers::Invalid,
        Unauthorized,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn title(
    State(core): State<Core>,
    Caller(me): Caller,
    Path((media_type, id)): Path<(String, String)>,
    Query(query): Query<DiscoverTitleQuery>,
) -> ApiResult<DiscoverTitle> {
    Ok(Json(users(&core)?.discover_title(&media_type, query.source.as_deref(), &id, &me).await?))
}

/// The ratings of a title on IMDb, Rotten Tomatoes and Metacritic, from OMDb with the key in
/// the metadata settings. `404` without a key or an IMDb id of the title.
#[utoipa::path(
    get,
    path = "/discover/title/{mediaType}/{id}/ratings",
    operation_id = "discoverTitleRatings",
    tag = "Discover",
    params(("mediaType", description = "The media type"), ("id", description = "The title's id at the source"), DiscoverTitleQuery),
    responses(
        (status = 200, description = "The ratings", body = mediarr_metadata::providers::omdb::ExternalRatings),
        answers::Invalid,
        Unauthorized,
        answers::NotFound,
        Unavailable,
        answers::Internal
    )
)]
pub async fn title_ratings(
    State(core): State<Core>,
    Path((media_type, id)): Path<(String, String)>,
    Query(query): Query<DiscoverTitleQuery>,
) -> ApiResult<mediarr_metadata::providers::omdb::ExternalRatings> {
    Ok(Json(users(&core)?.title_ratings(&media_type, query.source.as_deref(), &id).await?))
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct DiscoverCatalogQuery {
    /// `movie` or `series`.
    pub media: Option<DiscoverMedia>,
    pub region: Option<String>,
}

/// The choices of a catalog: genres, languages, regions, certifications, streaming services.
#[utoipa::path(
    get,
    path = "/discover/catalog/{catalog}",
    operation_id = "discoverCatalog",
    tag = "Discover",
    params(("catalog", description = "`genres`, `languages`, `regions`, `certifications`, `watchProviders` or `watchRegions`"), DiscoverCatalogQuery),
    responses((status = 200, description = "The choices", body = Vec<DiscoverOption>), answers::Invalid, Unauthorized, Unavailable, answers::Internal)
)]
pub async fn catalog(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(catalog): Path<String>,
    Query(query): Query<DiscoverCatalogQuery>,
) -> ApiResult<Vec<DiscoverOption>> {
    let catalog: DiscoverCatalog = serde_json::from_value(serde_json::Value::String(catalog.clone()))
        .map_err(|_| ApiError::not_found(format!("there is no catalog {catalog}")))?;
    // Streaming services are those of the streaming region unless a region is asked for.
    let mut region = query.region.filter(|r| !r.is_empty());
    if region.is_none() && catalog == DiscoverCatalog::WatchProviders {
        region = Some(users(&core)?.streaming_region(&me));
    }
    let (options, _) =
        gateway(&core)?.discover_catalog(catalog, query.media.unwrap_or_default(), region.as_deref()).await?;
    Ok(Json(options))
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct DiscoverCompanyQuery {
    /// A network rather than a studio.
    pub network: bool,
}

/// A studio or a network.
#[utoipa::path(
    get,
    path = "/discover/company/{id}",
    operation_id = "discoverCompany",
    tag = "Discover",
    params(("id", description = "The company's id"), DiscoverCompanyQuery),
    responses((status = 200, description = "The company", body = DiscoverCompany), Unauthorized, answers::NotFound, Unavailable, answers::Internal)
)]
pub async fn company(
    State(core): State<Core>,
    Path(id): Path<i64>,
    Query(query): Query<DiscoverCompanyQuery>,
) -> ApiResult<DiscoverCompany> {
    Ok(Json(gateway(&core)?.discover_company(query.network, id).await?.0))
}

/// A keyword.
#[utoipa::path(
    get,
    path = "/discover/keyword/{id}",
    operation_id = "discoverKeyword",
    tag = "Discover",
    params(("id", description = "The keyword's id")),
    responses((status = 200, description = "The keyword", body = DiscoverKeyword), Unauthorized, answers::NotFound, Unavailable, answers::Internal)
)]
pub async fn keyword(State(core): State<Core>, Path(id): Path<i64>) -> ApiResult<DiscoverKeyword> {
    Ok(Json(gateway(&core)?.discover_keyword(id).await?.0))
}

#[derive(Debug, Clone, Default, serde::Deserialize, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct DiscoverNamedQuery {
    /// Keywords rather than studios.
    pub keywords: bool,
    pub term: String,
    pub page: u32,
}

/// Keywords or studios found by name.
#[derive(Debug, Clone, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverNamed {
    pub results: Vec<DiscoverOption>,
    pub total_pages: u32,
}

/// Keywords or studios whose names match words, for making Discover rows.
#[utoipa::path(
    get,
    path = "/discover/named",
    operation_id = "discoverNamed",
    tag = "Discover",
    params(DiscoverNamedQuery),
    responses((status = 200, description = "The matches", body = DiscoverNamed), answers::Invalid, Unauthorized, Unavailable, answers::Internal)
)]
pub async fn named(
    State(core): State<Core>,
    Query(query): Query<DiscoverNamedQuery>,
) -> ApiResult<DiscoverNamed> {
    if query.term.trim().is_empty() {
        return Err(ApiError::invalid("give the words to search for"));
    }
    let ((results, total_pages), _) =
        gateway(&core)?.discover_named(query.keywords, query.term.trim(), query.page.max(1)).await?;
    Ok(Json(DiscoverNamed { results, total_pages }))
}

/// A person with what they were in, each title with the marks of what is requested and available.
#[utoipa::path(
    get,
    path = "/discover/person/{id}",
    operation_id = "discoverPerson",
    tag = "Discover",
    params(("id", description = "The person's id")),
    responses((status = 200, description = "The person", body = DiscoverPerson), Unauthorized, answers::NotFound, Unavailable, answers::Internal)
)]
pub async fn person(State(core): State<Core>, Path(id): Path<String>) -> ApiResult<DiscoverPerson> {
    Ok(Json(users(&core)?.discover_person(&id).await?))
}

/// A collection of films, with the marks of each.
#[utoipa::path(
    get,
    path = "/discover/collection/{id}",
    operation_id = "discoverCollection",
    tag = "Discover",
    params(("id", description = "The collection's id")),
    responses((status = 200, description = "The collection", body = DiscoverCollection), Unauthorized, answers::NotFound, Unavailable, answers::Internal)
)]
pub async fn collection(State(core): State<Core>, Path(id): Path<String>) -> ApiResult<DiscoverCollection> {
    Ok(Json(users(&core)?.discover_collection(&id).await?))
}

/// What was added to the media servers lately.
#[utoipa::path(
    get,
    path = "/discover/recent",
    operation_id = "discoverRecentlyAdded",
    tag = "Discover",
    responses((status = 200, description = "The titles, newest first", body = Vec<DiscoverRecent>), Unauthorized, Forbidden, answers::Internal)
)]
pub async fn recent(State(core): State<Core>, Caller(me): Caller) -> ApiResult<Vec<DiscoverRecent>> {
    me.require_any(&[p::RECENT_VIEW, p::MANAGE_REQUESTS], "see what was recently added")?;
    Ok(Json(users(&core)?.recently_added(20).await?))
}

/// A user's watchlist: one's own, or another's with the permission to see watchlists.
#[utoipa::path(
    get,
    path = "/discover/watchlist/{userId}",
    operation_id = "discoverWatchlist",
    tag = "Discover",
    params(("userId", description = "Id of the user")),
    responses((status = 200, description = "The watchlist", body = Vec<UserWatchlistEntry>), Unauthorized, Forbidden, answers::Internal)
)]
pub async fn watchlist(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(user_id): Path<i64>,
) -> ApiResult<Vec<UserWatchlistEntry>> {
    Ok(Json(users(&core)?.watchlist(user_id, &me).await?))
}

/// The rows of the Discover page, in order.
#[utoipa::path(
    get,
    path = "/discover/slider",
    operation_id = "listDiscoverSliders",
    tag = "Discover",
    responses((status = 200, description = "The rows", body = Vec<DiscoverSlider>), Unauthorized, answers::Internal)
)]
pub async fn sliders(State(core): State<Core>) -> ApiResult<Vec<DiscoverSlider>> {
    Ok(Json(users(&core)?.sliders().await?))
}

/// A row of a keyword, genre, studio or network shows the list of one id: a row saved with
/// several could never be shown.
fn one_id(input: &DiscoverSliderInput) -> Result<(), ApiError> {
    use DiscoverSliderKind as Kind;
    let by_id = matches!(
        input.kind,
        Kind::MovieKeyword
            | Kind::SeriesKeyword
            | Kind::MovieGenre
            | Kind::SeriesGenre
            | Kind::Studio
            | Kind::Network
    );
    if by_id && input.data.trim().parse::<i64>().is_err() {
        return Err(ApiError::invalid("give one id, as a number"));
    }
    Ok(())
}

/// Adds a row to the Discover page.
#[utoipa::path(
    post,
    path = "/discover/slider",
    operation_id = "createDiscoverSlider",
    tag = "Discover",
    request_body = DiscoverSliderInput,
    responses(
        (status = 201, description = "The row", body = DiscoverSlider),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn create_slider(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(input): Body<DiscoverSliderInput>,
) -> Result<(StatusCode, Json<DiscoverSlider>), ApiError> {
    me.require(p::MANAGE_SETTINGS, "change the Discover page")?;
    one_id(&input)?;
    Ok((StatusCode::CREATED, Json(users(&core)?.create_slider(input).await?)))
}

/// Changes a row of the Discover page.
#[utoipa::path(
    put,
    path = "/discover/slider/{id}",
    operation_id = "updateDiscoverSlider",
    tag = "Discover",
    params(("id", description = "Id of the row")),
    request_body = DiscoverSliderInput,
    responses(
        (status = 200, description = "The row", body = DiscoverSlider),
        answers::Invalid,
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn update_slider(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
    Body(input): Body<DiscoverSliderInput>,
) -> ApiResult<DiscoverSlider> {
    me.require(p::MANAGE_SETTINGS, "change the Discover page")?;
    one_id(&input)?;
    Ok(Json(users(&core)?.update_slider(id, input).await?))
}

/// Removes a row of the Discover page.
#[utoipa::path(
    delete,
    path = "/discover/slider/{id}",
    operation_id = "deleteDiscoverSlider",
    tag = "Discover",
    params(("id", description = "Id of the row")),
    responses((status = 204, description = "Removed"), answers::Invalid, answers::OtherSite, Unauthorized, Forbidden, answers::NotFound, answers::Internal)
)]
pub async fn delete_slider(
    State(core): State<Core>,
    Caller(me): Caller,
    Path(id): Path<i64>,
) -> Result<StatusCode, ApiError> {
    me.require(p::MANAGE_SETTINGS, "change the Discover page")?;
    users(&core)?.delete_slider(id).await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Puts the rows of the Discover page in a new order and turns them on or off.
#[utoipa::path(
    put,
    path = "/discover/slider/order",
    operation_id = "orderDiscoverSliders",
    tag = "Discover",
    request_body = DiscoverSliderOrder,
    responses(
        (status = 200, description = "The rows", body = Vec<DiscoverSlider>),
        answers::OtherSite,
        Unauthorized,
        Forbidden,
        answers::NotFound,
        answers::Invalid,
        answers::BodyTooLarge,
        answers::BodyNotJson,
        answers::BodyOfWrongShape,
        answers::Internal
    )
)]
pub async fn order_sliders(
    State(core): State<Core>,
    Caller(me): Caller,
    Body(order): Body<DiscoverSliderOrder>,
) -> ApiResult<Vec<DiscoverSlider>> {
    me.require(p::MANAGE_SETTINGS, "change the Discover page")?;
    Ok(Json(users(&core)?.order_sliders(order).await?))
}

/// Puts the Discover page back as it was at first.
#[utoipa::path(
    post,
    path = "/discover/slider/reset",
    operation_id = "resetDiscoverSliders",
    tag = "Discover",
    responses((status = 200, description = "The rows", body = Vec<DiscoverSlider>), answers::OtherSite, Unauthorized, Forbidden, answers::Internal)
)]
pub async fn reset_sliders(State(core): State<Core>, Caller(me): Caller) -> ApiResult<Vec<DiscoverSlider>> {
    me.require(p::MANAGE_SETTINGS, "change the Discover page")?;
    Ok(Json(users(&core)?.reset_sliders().await?))
}
