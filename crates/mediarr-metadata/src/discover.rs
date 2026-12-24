//! Discovery: lists of titles to browse rather than search for. Trending, popular and
//! upcoming titles, titles by genre, studio, network, keyword or language, recommendations
//! and similar titles, collections, and people with what they were in.
//!
//! A provider offers this through [`crate::provider::Discovery`]; TMDB is the one that does.
//! The gateway asks the first provider that can and is usable, through the cache like every
//! other question.

use crate::model::{Ids, Image};

/// What a result of a discovery list is.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum DiscoverMedia {
    #[default]
    Movie,
    Series,
    Person,
    Collection,
    /// An artist, from a search of music.
    Artist,
}

/// Which titles a list holds.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", tag = "list")]
pub enum DiscoverList {
    /// What is talked about most this day or week, films and series together.
    Trending { week: bool },
    /// The most popular titles of one kind.
    Popular,
    /// Titles that come out soon: films in cinemas soon, series that air soon.
    Upcoming,
    /// The best rated titles of one kind.
    TopRated,
    /// Films in cinemas now, series on the air now.
    NowPlaying,
    /// Titles of one genre, by the provider's genre id.
    Genre { id: i64 },
    /// Films made by one studio.
    Studio { id: i64 },
    /// Series shown on one network.
    Network { id: i64 },
    /// Titles that carry one keyword.
    Keyword { id: i64 },
    /// Titles first made in one language (ISO 639-1).
    Language { code: String },
    /// Titles available from one streaming service in a region.
    WatchProvider { id: i64, region: String },
    /// Titles the provider recommends to someone who liked one title.
    Recommendations { id: String },
    /// Titles like one title.
    Similar { id: String },
    /// Titles and people whose names match words.
    Search { term: String },
}

/// A question for a discovery list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoverQuery {
    /// Films or series. Trending and search lists without a kind hold both.
    pub kind: Option<DiscoverMedia>,
    pub list: DiscoverList,
    /// From 1.
    pub page: u32,
    /// ISO 639-1 code of the language titles and overviews are wanted in.
    pub language: Option<String>,
    /// ISO 3166-1 code of the country release dates are counted in.
    pub region: Option<String>,
    /// ISO 639-1 codes of the languages titles were first made in, separated by `|`; None for
    /// all. It holds for the lists a provider can limit so.
    pub original_language: Option<String>,
}

/// One entry of a discovery list.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverHit {
    pub media: DiscoverMedia,
    /// The provider that gave the result.
    pub source: String,
    pub ids: Ids,
    pub title: String,
    #[schema(required = true)]
    pub original_title: Option<String>,
    #[schema(required = true)]
    pub original_language: Option<String>,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// First release or first air date.
    #[schema(required = true)]
    pub date: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub genre_ids: Vec<i64>,
    /// Average rating from 0 to 10.
    #[schema(required = true)]
    pub vote_average: Option<f64>,
    #[schema(required = true)]
    pub vote_count: Option<i64>,
    #[schema(required = true)]
    pub popularity: Option<f64>,
    pub images: Vec<Image>,
    /// For a person: the department they are known for.
    #[schema(required = true)]
    pub known_for_department: Option<String>,
    /// For a person: the titles they are known for.
    #[schema(no_recursion)]
    pub known_for: Vec<DiscoverHit>,
}

/// One page of a discovery list.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverPage {
    pub page: u32,
    pub total_pages: u32,
    pub total_results: u64,
    pub results: Vec<DiscoverHit>,
}

/// A genre, a language, a region or another named choice of the provider.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverOption {
    /// The provider's id or code.
    pub id: String,
    pub name: String,
    /// The name in English, where it differs.
    #[schema(required = true)]
    pub english_name: Option<String>,
    /// Pictures that stand for it, such as backdrops of titles of a genre or a logo.
    pub images: Vec<Image>,
}

/// What can be chosen for a kind of title in one region.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum DiscoverCatalog {
    Genres,
    Languages,
    Regions,
    Certifications,
    WatchProviders,
    WatchRegions,
}

/// A studio or a network.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverCompany {
    pub id: i64,
    pub name: String,
    #[schema(required = true)]
    pub description: Option<String>,
    #[schema(required = true)]
    pub headquarters: Option<String>,
    #[schema(required = true)]
    pub homepage: Option<String>,
    #[schema(required = true)]
    pub origin_country: Option<String>,
    pub images: Vec<Image>,
}

/// A keyword titles are tagged with.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DiscoverKeyword {
    pub id: i64,
    pub name: String,
}

/// What one person did in one title.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersonCredit {
    pub title: DiscoverHit,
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

/// A person with everything they were in.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PersonDetail {
    pub ids: Ids,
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
    pub images: Vec<Image>,
    pub cast: Vec<PersonCredit>,
    pub crew: Vec<PersonCredit>,
}

/// A collection of films, such as the films of one series of films.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CollectionDetail {
    pub ids: Ids,
    pub name: String,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub images: Vec<Image>,
    /// The films of the collection, in the order they came out.
    pub parts: Vec<DiscoverHit>,
}

impl DiscoverQuery {
    pub fn new(kind: Option<DiscoverMedia>, list: DiscoverList, page: u32) -> Self {
        Self { kind, list, page: page.max(1), language: None, region: None, original_language: None }
    }
}
