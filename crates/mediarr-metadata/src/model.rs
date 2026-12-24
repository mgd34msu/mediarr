//! The shapes metadata is handed around in, whichever provider it came from.
//!
//! Each shape carries everything the applications this one replaces take from their own
//! metadata servers, so that the media types can build on them without going back to a
//! provider's own format. Identifiers are kept by scheme in [`Ids`]: the scheme is the name
//! of the provider that issued the identifier (`tmdb`, `tvdb`, `imdb`, `tvmaze`, `tvrage`,
//! `musicbrainz`, `anidb` and so on), and a shape holds the identifiers of every provider
//! that is known to list the same thing.
//!
//! Dates of films and episodes are calendar days. Dates of music are kept as the provider
//! writes them, because many are known only to the year or the month.

use std::collections::BTreeMap;

/// Identifiers of one thing at several providers, by scheme.
pub type Ids = BTreeMap<String, String>;

/// Identifiers with one entry.
pub fn id(scheme: &str, value: impl ToString) -> Ids {
    Ids::from([(scheme.to_string(), value.to_string())])
}

/// What a picture shows.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ImageKind {
    Poster,
    Fanart,
    Banner,
    Logo,
    Clearart,
    Thumb,
    Disc,
    Headshot,
    Screenshot,
    Cover,
    #[default]
    Other,
}

/// How a film was released.
#[derive(
    Debug,
    Clone,
    Copy,
    Default,
    PartialEq,
    Eq,
    Hash,
    PartialOrd,
    Ord,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum ReleaseKind {
    Premiere,
    LimitedTheatrical,
    #[default]
    Theatrical,
    Digital,
    Physical,
    Television,
}

/// Whether a person appears in a title or worked on it.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum CreditKind {
    #[default]
    Cast,
    Crew,
}

/// What became of asking one provider.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Outcome {
    /// The provider's answer is part of the result.
    Used,
    /// The provider does not know the item.
    Missing,
    /// The provider needs a key and none is set.
    NoKey,
    /// The provider refused the key that is set.
    KeyRejected,
    /// The provider's rate limit would have made the request wait longer than allowed.
    RateLimited,
    /// The provider could not be reached or answered with an error.
    Unreachable,
    /// The provider cannot be asked with the identifiers that are known.
    NoIdentifier,
    /// The provider was not needed, or the user took it out of the order.
    #[default]
    NotAsked,
}

/// A picture of a title, a person or an item, as a provider lists it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Image {
    pub kind: ImageKind,
    /// Where the provider serves the picture.
    pub url: String,
    /// Where this application serves its own copy, relative to the root of the API.
    pub local: String,
    /// The provider that listed the picture.
    pub source: String,
    #[schema(required = true)]
    pub language: Option<String>,
    /// The season the picture belongs to, when it is the picture of one season.
    #[schema(required = true)]
    pub season: Option<i32>,
    #[schema(required = true)]
    pub width: Option<u32>,
    #[schema(required = true)]
    pub height: Option<u32>,
    /// How the provider ranks the picture among its like; higher is better.
    #[schema(required = true)]
    pub score: Option<f64>,
}

/// A rating on a scale from 0 to 10, with the number of votes when the provider gives it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Rating {
    pub source: String,
    pub value: f64,
    #[schema(required = true)]
    pub votes: Option<i64>,
}

/// Another name a title goes by.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlternateTitle {
    pub title: String,
    /// ISO 639 code of the language of the name.
    #[schema(required = true)]
    pub language: Option<String>,
    /// ISO 3166 code of the country where the name is used.
    #[schema(required = true)]
    pub country: Option<String>,
    /// What the provider calls this kind of name, for example `working title`.
    #[schema(required = true)]
    pub kind: Option<String>,
    /// The season the name applies to, when it is the name of one season only.
    #[schema(required = true)]
    pub season: Option<i32>,
    pub source: String,
}

/// Title and overview in one language.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Translation {
    pub language: String,
    /// ISO 3166 code of the country the language is of, where a provider tells variants apart:
    /// Portuguese of Brazil and of Portugal.
    #[serde(default)]
    #[schema(required = true)]
    pub region: Option<String>,
    #[schema(required = true)]
    pub title: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
}

/// One release of a film in one country.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseDate {
    /// ISO 3166 code of the country.
    pub country: String,
    pub kind: ReleaseKind,
    pub date: chrono::NaiveDate,
    #[schema(required = true)]
    pub certification: Option<String>,
    #[schema(required = true)]
    pub note: Option<String>,
}

/// The age rating of a title in one country.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Certification {
    pub country: String,
    pub rating: String,
}

/// A network, studio or production company.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Company {
    pub name: String,
    #[schema(required = true)]
    pub country: Option<String>,
    /// `network`, `studio` or `production`.
    pub kind: String,
    pub ids: Ids,
}

/// A person's part in a title.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Credit {
    pub kind: CreditKind,
    pub name: String,
    #[schema(required = true)]
    pub character: Option<String>,
    #[schema(required = true)]
    pub job: Option<String>,
    #[schema(required = true)]
    pub department: Option<String>,
    /// Position in the billing; lower comes first.
    #[schema(required = true)]
    pub order: Option<i32>,
    pub ids: Ids,
    pub images: Vec<Image>,
}

/// The collection a film belongs to.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CollectionRef {
    pub ids: Ids,
    pub title: String,
    pub images: Vec<Image>,
}

/// A film with everything the providers know about it.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Movie {
    /// Identifiers of the film at every provider that knows it, by scheme (`tmdb`, `imdb`, `tvdb`).
    pub ids: Ids,
    pub title: String,
    #[schema(required = true)]
    pub original_title: Option<String>,
    /// ISO 639 code of the language the film was made in.
    #[schema(required = true)]
    pub original_language: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    #[schema(required = true)]
    pub tagline: Option<String>,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// The state of the film as the provider words it, for example `Released`.
    #[schema(required = true)]
    pub status: Option<String>,
    /// Length in minutes.
    #[schema(required = true)]
    pub runtime: Option<i32>,
    /// The earliest theatrical release.
    #[schema(required = true)]
    pub in_cinemas: Option<chrono::NaiveDate>,
    /// The earliest digital release.
    #[schema(required = true)]
    pub digital_release: Option<chrono::NaiveDate>,
    /// The earliest release on disc.
    #[schema(required = true)]
    pub physical_release: Option<chrono::NaiveDate>,
    /// Every release in every country, as far as the provider lists them.
    pub release_dates: Vec<ReleaseDate>,
    pub certifications: Vec<Certification>,
    pub genres: Vec<String>,
    pub keywords: Vec<String>,
    pub studios: Vec<Company>,
    pub ratings: Vec<Rating>,
    #[schema(required = true)]
    pub popularity: Option<f64>,
    #[schema(required = true)]
    pub website: Option<String>,
    /// The identifier of a trailer on YouTube.
    #[schema(required = true)]
    pub trailer: Option<String>,
    pub alternate_titles: Vec<AlternateTitle>,
    pub translations: Vec<Translation>,
    pub images: Vec<Image>,
    #[schema(required = true)]
    pub collection: Option<CollectionRef>,
    pub credits: Vec<Credit>,
    /// Identifiers of films the provider recommends beside this one.
    pub recommendations: Vec<Ids>,
    /// The providers this answer was put together from, the first being the one most of it comes from.
    pub sources: Vec<String>,
}

/// One season of a series.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Season {
    /// 0 is the season of specials.
    pub number: i32,
    #[schema(required = true)]
    pub title: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    #[schema(required = true)]
    pub air_date: Option<chrono::NaiveDate>,
    #[schema(required = true)]
    pub episode_count: Option<i32>,
    pub ids: Ids,
    pub images: Vec<Image>,
}

/// One episode of a series.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Episode {
    pub ids: Ids,
    /// 0 for a special.
    pub season: i32,
    pub number: i32,
    /// Position in the series counted without seasons, as anime is numbered.
    #[schema(required = true)]
    pub absolute_number: Option<i32>,
    /// For a special: the season it is shown after.
    #[schema(required = true)]
    pub airs_after_season: Option<i32>,
    /// For a special: the season it is shown within, before the episode below.
    #[schema(required = true)]
    pub airs_before_season: Option<i32>,
    #[schema(required = true)]
    pub airs_before_episode: Option<i32>,
    #[schema(required = true)]
    pub title: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    #[schema(required = true)]
    pub air_date: Option<chrono::NaiveDate>,
    #[schema(required = true)]
    pub air_date_utc: Option<chrono::DateTime<chrono::Utc>>,
    /// Length in minutes.
    #[schema(required = true)]
    pub runtime: Option<i32>,
    /// `season`, `midseason` or `series` when the episode is a finale.
    #[schema(required = true)]
    pub finale: Option<String>,
    pub ratings: Vec<Rating>,
    pub images: Vec<Image>,
}

/// A series with its seasons and episodes.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Series {
    /// Identifiers of the series at every provider that knows it, by scheme (`tvdb`, `tmdb`, `imdb`, `tvmaze`, `tvrage`).
    pub ids: Ids,
    pub title: String,
    #[schema(required = true)]
    pub original_title: Option<String>,
    #[schema(required = true)]
    pub original_language: Option<String>,
    #[schema(required = true)]
    pub original_country: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    /// The state of the series as the provider words it, for example `Continuing` or `Ended`.
    #[schema(required = true)]
    pub status: Option<String>,
    #[schema(required = true)]
    pub first_aired: Option<chrono::NaiveDate>,
    #[schema(required = true)]
    pub last_aired: Option<chrono::NaiveDate>,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// Usual length of an episode in minutes.
    #[schema(required = true)]
    pub runtime: Option<i32>,
    /// Time of day of the first showing, in the network's own time zone.
    #[schema(required = true)]
    pub air_time: Option<String>,
    pub air_days: Vec<String>,
    pub networks: Vec<Company>,
    pub certifications: Vec<Certification>,
    pub genres: Vec<String>,
    #[serde(default)]
    #[schema(required = true)]
    pub keywords: Vec<String>,
    pub ratings: Vec<Rating>,
    #[schema(required = true)]
    pub popularity: Option<f64>,
    #[schema(required = true)]
    pub website: Option<String>,
    pub alternate_titles: Vec<AlternateTitle>,
    pub translations: Vec<Translation>,
    pub images: Vec<Image>,
    pub seasons: Vec<Season>,
    pub episodes: Vec<Episode>,
    pub credits: Vec<Credit>,
    pub sources: Vec<String>,
}

/// A page about an artist or an album somewhere else.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Link {
    /// What the page is, as the provider names it, for example `discogs`.
    pub kind: String,
    pub url: String,
}

/// One of the artists a release is credited to.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtistCredit {
    pub ids: Ids,
    /// The name as it is written on the release.
    pub name: String,
    /// What follows the name when several artists are credited, for example ` & `.
    pub join_phrase: String,
}

/// One track of one medium.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Track {
    /// Identifiers of the track (`musicbrainz`) and of the recording on it (`recording`).
    pub ids: Ids,
    pub title: String,
    /// The number as printed, for example `A2`.
    pub number: String,
    /// Position on its medium, from 1.
    pub position: i32,
    #[schema(required = true)]
    pub duration_ms: Option<i64>,
    pub artists: Vec<ArtistCredit>,
}

/// One disc, record or other medium of a release.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Medium {
    pub position: i32,
    #[schema(required = true)]
    pub title: Option<String>,
    #[schema(required = true)]
    pub format: Option<String>,
    pub track_count: i32,
    pub tracks: Vec<Track>,
}

/// The label that put a release out.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Label {
    pub name: String,
    #[schema(required = true)]
    pub catalog_number: Option<String>,
    pub ids: Ids,
}

/// Where and when a release came out.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseEvent {
    #[schema(required = true)]
    pub country: Option<String>,
    /// A date as far as it is known: a year, a year and month, or a day.
    #[schema(required = true)]
    pub date: Option<String>,
}

/// One edition of an album.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Release {
    pub ids: Ids,
    pub title: String,
    #[schema(required = true)]
    pub status: Option<String>,
    #[schema(required = true)]
    pub disambiguation: Option<String>,
    #[schema(required = true)]
    pub country: Option<String>,
    #[schema(required = true)]
    pub release_date: Option<String>,
    pub events: Vec<ReleaseEvent>,
    pub labels: Vec<Label>,
    #[schema(required = true)]
    pub barcode: Option<String>,
    #[schema(required = true)]
    pub packaging: Option<String>,
    #[schema(required = true)]
    pub language: Option<String>,
    pub artists: Vec<ArtistCredit>,
    pub media: Vec<Medium>,
    pub track_count: i32,
    #[schema(required = true)]
    pub duration_ms: Option<i64>,
}

/// An album: what MusicBrainz calls a release group, with its editions.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Album {
    /// Identifiers of the album by scheme; `musicbrainz` is the release group.
    pub ids: Ids,
    pub title: String,
    #[schema(required = true)]
    pub disambiguation: Option<String>,
    /// The primary type, for example `Album`, `Single` or `EP`.
    #[schema(required = true)]
    pub kind: Option<String>,
    pub secondary_types: Vec<String>,
    /// Date of the first release, as far as it is known.
    #[schema(required = true)]
    pub release_date: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub genres: Vec<String>,
    pub ratings: Vec<Rating>,
    pub links: Vec<Link>,
    pub images: Vec<Image>,
    pub artists: Vec<ArtistCredit>,
    /// The editions with their media and tracks. Empty in the list of an artist's albums.
    pub releases: Vec<Release>,
    pub sources: Vec<String>,
}

/// An artist with the list of their albums.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Artist {
    pub ids: Ids,
    pub name: String,
    #[schema(required = true)]
    pub sort_name: Option<String>,
    #[schema(required = true)]
    pub disambiguation: Option<String>,
    /// `Person`, `Group` and the like.
    #[schema(required = true)]
    pub kind: Option<String>,
    #[schema(required = true)]
    pub gender: Option<String>,
    #[schema(required = true)]
    pub country: Option<String>,
    #[schema(required = true)]
    pub area: Option<String>,
    #[schema(required = true)]
    pub begin: Option<String>,
    #[schema(required = true)]
    pub end: Option<String>,
    pub ended: bool,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub genres: Vec<String>,
    pub ratings: Vec<Rating>,
    pub aliases: Vec<AlternateTitle>,
    pub links: Vec<Link>,
    pub images: Vec<Image>,
    pub albums: Vec<Album>,
    pub sources: Vec<String>,
}

/// One result of a search or of a lookup by identifier.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Hit {
    /// The provider that gave the result.
    pub source: String,
    pub ids: Ids,
    pub title: String,
    #[schema(required = true)]
    pub original_title: Option<String>,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// First showing, first release or founding, as far as it is known.
    #[schema(required = true)]
    pub date: Option<String>,
    #[schema(required = true)]
    pub overview: Option<String>,
    /// What kind of thing this is in the provider's words, for example `Group` or `Album`.
    #[schema(required = true)]
    pub kind: Option<String>,
    #[schema(required = true)]
    pub disambiguation: Option<String>,
    /// For an album: the artists it is credited to, written out.
    #[schema(required = true)]
    pub artist: Option<String>,
    #[schema(required = true)]
    pub country: Option<String>,
    #[schema(required = true)]
    pub status: Option<String>,
    /// How well the result fits the search, when the provider says; higher is better.
    #[schema(required = true)]
    pub score: Option<f64>,
    pub images: Vec<Image>,
}

/// How one episode is numbered by the release scene.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SceneNumber {
    pub season: i32,
    pub episode: i32,
    #[schema(required = true)]
    pub absolute: Option<i32>,
    pub scene_season: i32,
    pub scene_episode: i32,
    #[schema(required = true)]
    pub scene_absolute: Option<i32>,
}

/// A name the release scene uses for a series.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SceneName {
    pub title: String,
    /// The season the name is used for; none when it is used for all of them.
    #[schema(required = true)]
    pub season: Option<i32>,
    pub source: String,
}

/// Which episodes of another numbering one episode of an anime corresponds to.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnimeEpisodeMap {
    pub anidb: i32,
    /// The episodes it corresponds to; empty when it has no counterpart.
    pub others: Vec<i32>,
}

/// How one season of an anime maps to a season elsewhere.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnimeSeasonMap {
    pub anidb_season: i32,
    #[schema(required = true)]
    pub tvdb_season: Option<i32>,
    #[schema(required = true)]
    pub tmdb_season: Option<i32>,
    /// First and last episode the offset applies to.
    #[schema(required = true)]
    pub start: Option<i32>,
    #[schema(required = true)]
    pub end: Option<i32>,
    #[schema(required = true)]
    pub offset: Option<i32>,
    pub episodes: Vec<AnimeEpisodeMap>,
}

/// One anime as AniDB counts them, and where it is found elsewhere.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AnimeEntry {
    pub anidb: i64,
    #[schema(required = true)]
    pub name: Option<String>,
    #[schema(required = true)]
    pub tvdb: Option<i64>,
    /// What the anime is when it is not a series with a TVDB identifier, for example `movie` or `OVA`.
    #[schema(required = true)]
    pub tvdb_kind: Option<String>,
    /// The TVDB season this anime is; none with `absolute`.
    #[schema(required = true)]
    pub tvdb_season: Option<i32>,
    /// The anime is numbered across seasons, without season numbers.
    pub absolute: bool,
    /// Added to an AniDB episode number to get the TVDB one.
    pub episode_offset: i32,
    #[schema(required = true)]
    pub tmdb_series: Option<i64>,
    #[schema(required = true)]
    pub tmdb_season: Option<i32>,
    pub tmdb_offset: i32,
    pub tmdb_movies: Vec<i64>,
    pub imdb: Vec<String>,
    pub mappings: Vec<AnimeSeasonMap>,
}

/// What one provider contributed to an answer, or why it did not.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SourceReport {
    pub provider: String,
    pub outcome: Outcome,
    /// More about the outcome, in words.
    #[schema(required = true)]
    pub detail: Option<String>,
    /// The provider's part was served from the cache after it had expired.
    pub stale: bool,
    /// Since when the provider's part has been out of date.
    #[schema(required = true)]
    pub stale_since: Option<chrono::DateTime<chrono::Utc>>,
    /// When the oldest part taken from this provider was fetched.
    #[schema(required = true)]
    pub fetched_at: Option<chrono::DateTime<chrono::Utc>>,
}

/// How current an answer is and where it came from.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Freshness {
    /// At least one part of the answer is older than it should be, because its provider could not be asked.
    pub stale: bool,
    /// Since when the oldest such part has been out of date.
    #[schema(required = true)]
    pub stale_since: Option<chrono::DateTime<chrono::Utc>>,
    /// When the oldest part of the answer was fetched from its provider.
    #[schema(required = true)]
    pub fetched_at: Option<chrono::DateTime<chrono::Utc>>,
    /// Every provider that was considered, in the order of the settings.
    pub sources: Vec<SourceReport>,
}

impl Image {
    /// A picture at `url`, listed by the provider `source`.
    pub fn new(kind: ImageKind, url: impl Into<String>, source: &str) -> Self {
        let url = url.into();
        let local = local_image(&url);
        Self { kind, url, local, source: source.to_string(), ..Self::default() }
    }
}

/// Where this application serves its copy of the picture at `url`, relative to the root of
/// the API.
pub fn local_image(url: &str) -> String {
    let query: String = url::form_urlencoded::Serializer::new(String::new()).append_pair("url", url).finish();
    format!("metadata/image?{query}")
}

impl Rating {
    pub fn new(source: &str, value: f64, votes: Option<i64>) -> Self {
        Self { source: source.to_string(), value, votes }
    }
}
