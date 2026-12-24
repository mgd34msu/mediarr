//! The Movie Database: films and series, with the user's own key.
//!
//! Read from `api.themoviedb.org/3`; pictures are on `image.tmdb.org`. The key is either the
//! short API key of version 3, sent as the `api_key` parameter, or the long read access
//! token, sent as a bearer token; TMDB accepts both for everything asked here. TMDB documents
//! an upper bound of about 50 requests a second; we stay at 20.

use std::time::Duration;

use chrono::NaiveDate;
use mediarr_http::StatusCode;
use serde_json::Value;

use super::{day, each, float, int, names, number_id, small, text, year_of};
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{
    AlternateTitle, Certification, CollectionRef, Company, Credit, CreditKind, Episode, Hit, Ids, Image,
    ImageKind, Movie, Rating, ReleaseDate, ReleaseKind, Season, Series, Translation,
};
use crate::needs::Kind;
use crate::provider::{
    Credential, Credits, CrossReferences, Host, Info, Lookup, MovieDetails, Provider, Query, Refusal, Search,
    SeriesDetails,
};

pub(crate) const API: &str = "https://api.themoviedb.org/3";
const PICTURES: &str = "https://image.tmdb.org/t/p/original";
pub(crate) const ID: &str = "tmdb";
const LANGUAGE: &str = "en-US";

static INFO: Info = Info {
    id: ID,
    name: "TMDB",
    website: "https://www.themoviedb.org",
    kinds: &[Kind::Movie, Kind::Series],
    hosts: &[
        Host::api("api.themoviedb.org", "/3"),
        // Version 4 serves the lists of a user's account, read with that user's own token.
        Host::api("api.themoviedb.org", "/4"),
        Host::images("image.tmdb.org"),
        // The daily lists of every title, read for the local copy.
        Host::api("files.tmdb.org", "/p/exports"),
    ],
    credentials: &[Credential { name: "apiKey", label: "API key or API read access token", required: true }],
    limit: Limit::new(20, Duration::from_secs(1), "chosen here: TMDB documents a bound of about 50 a second"),
    asks_for_contact: false,
};

#[path = "tmdb_discover.rs"]
mod discover;

#[derive(Debug, Clone, Copy, Default)]
pub struct Tmdb;

fn picture(kind: ImageKind, path: Option<String>) -> Option<Image> {
    path.map(|path| Image::new(kind, format!("{PICTURES}{path}"), ID))
}

/// The pictures of the `images` part of an answer, the best rated first within each kind.
fn pictures(value: &Value, poster: Option<String>, backdrop: Option<String>) -> Vec<Image> {
    let mut out: Vec<Image> = Vec::new();
    out.extend(picture(ImageKind::Poster, poster));
    out.extend(picture(ImageKind::Fanart, backdrop));
    for (list, kind) in
        [("posters", ImageKind::Poster), ("backdrops", ImageKind::Fanart), ("logos", ImageKind::Logo)]
    {
        for entry in each(&value["images"], list) {
            // Some logos are drawings in SVG, which is not a picture that can be stored here.
            let path = text(entry, "file_path").filter(|path| !path.ends_with(".svg"));
            let Some(mut image) = picture(kind, path) else { continue };
            if out.iter().any(|known| known.url == image.url) {
                continue;
            }
            image.language = text(entry, "iso_639_1");
            image.width = int(entry, "width").and_then(|w| u32::try_from(w).ok());
            image.height = int(entry, "height").and_then(|h| u32::try_from(h).ok());
            image.score = float(entry, "vote_average");
            out.push(image);
        }
    }
    out
}

fn rating(value: &Value) -> Vec<Rating> {
    match (float(value, "vote_average"), int(value, "vote_count")) {
        (Some(average), votes) if votes.unwrap_or(0) > 0 => vec![Rating::new(ID, average, votes)],
        _ => Vec::new(),
    }
}

fn external(value: &Value, ids: &mut Ids) {
    for (theirs, ours) in [("imdb_id", "imdb"), ("wikidata_id", "wikidata")] {
        if let Some(id) = text(value, theirs) {
            ids.insert(ours.into(), id);
        }
    }
    for (theirs, ours) in [("tvdb_id", "tvdb"), ("tvrage_id", "tvrage")] {
        if let Some(id) = int(value, theirs).filter(|id| *id > 0) {
            ids.insert(ours.into(), id.to_string());
        }
    }
}

fn people(value: &Value) -> Vec<Credit> {
    let person = |entry: &Value, kind: CreditKind| -> Option<Credit> {
        // A series lists every role a person had; a film lists one character.
        let roles: Vec<String> = each(entry, "roles").filter_map(|role| text(role, "character")).collect();
        let jobs: Vec<String> = each(entry, "jobs").filter_map(|job| text(job, "job")).collect();
        Some(Credit {
            kind,
            name: text(entry, "name")?,
            character: text(entry, "character").or_else(|| (!roles.is_empty()).then(|| roles.join(" / "))),
            job: text(entry, "job").or_else(|| (!jobs.is_empty()).then(|| jobs.join(", "))),
            department: text(entry, "department"),
            order: small(entry, "order"),
            ids: int(entry, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
            images: picture(ImageKind::Headshot, text(entry, "profile_path")).into_iter().collect(),
        })
    };
    let cast = each(value, "cast").filter_map(|entry| person(entry, CreditKind::Cast));
    cast.chain(each(value, "crew").filter_map(|entry| person(entry, CreditKind::Crew))).collect()
}

/// The translations into every language. Of several into one language, that of the country it is
/// named after comes first: Portuguese of Portugal (`pt`, `PT`) is what `pt` alone stands for.
fn translations(value: &Value, title: &str) -> Vec<Translation> {
    let mut found: Vec<Translation> = each(&value["translations"], "translations")
        .filter_map(|entry| {
            let (name, overview) = (text(&entry["data"], title), text(&entry["data"], "overview"));
            (name.is_some() || overview.is_some()).then(|| Translation {
                language: text(entry, "iso_639_1").unwrap_or_default(),
                region: text(entry, "iso_3166_1"),
                title: name,
                overview,
            })
        })
        .collect();
    let elsewhere = |t: &Translation| !t.region.as_ref().is_some_and(|r| r.eq_ignore_ascii_case(&t.language));
    found.sort_by_key(elsewhere);
    found
}

fn alternate_titles(value: &Value, list: &str) -> Vec<AlternateTitle> {
    each(&value["alternative_titles"], list)
        .filter_map(|entry| {
            Some(AlternateTitle {
                title: text(entry, "title")?,
                country: text(entry, "iso_3166_1"),
                kind: text(entry, "type"),
                source: ID.into(),
                ..AlternateTitle::default()
            })
        })
        .collect()
}

fn companies(value: &Value, list: &str, kind: &str) -> Vec<Company> {
    each(value, list)
        .filter_map(|entry| {
            Some(Company {
                name: text(entry, "name")?,
                country: text(entry, "origin_country"),
                kind: kind.into(),
                ids: int(entry, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
            })
        })
        .collect()
}

fn movie_hit(entry: &Value) -> Option<Hit> {
    let released = text(entry, "release_date");
    let mut ids = crate::model::id(ID, int(entry, "id")?);
    external(entry, &mut ids);
    Some(Hit {
        source: ID.into(),
        ids,
        title: text(entry, "title")?,
        original_title: text(entry, "original_title"),
        year: year_of(released.as_deref()),
        date: released,
        overview: text(entry, "overview"),
        status: text(entry, "status"),
        score: float(entry, "popularity"),
        images: pictures(&Value::Null, text(entry, "poster_path"), text(entry, "backdrop_path")),
        ..Hit::default()
    })
}

fn series_hit(entry: &Value) -> Option<Hit> {
    let aired = text(entry, "first_air_date");
    let mut ids = crate::model::id(ID, int(entry, "id")?);
    external(&entry["external_ids"], &mut ids);
    Some(Hit {
        source: ID.into(),
        ids,
        title: text(entry, "name")?,
        original_title: text(entry, "original_name"),
        year: year_of(aired.as_deref()),
        date: aired,
        overview: text(entry, "overview"),
        country: each(entry, "origin_country").find_map(|c| c.as_str().map(str::to_string)),
        status: text(entry, "status"),
        score: float(entry, "popularity"),
        images: pictures(&Value::Null, text(entry, "poster_path"), text(entry, "backdrop_path")),
        ..Hit::default()
    })
}

fn release_kind(number: i64) -> ReleaseKind {
    match number {
        1 => ReleaseKind::Premiere,
        2 => ReleaseKind::LimitedTheatrical,
        4 => ReleaseKind::Digital,
        5 => ReleaseKind::Physical,
        6 => ReleaseKind::Television,
        _ => ReleaseKind::Theatrical,
    }
}

fn movie(found: &Value) -> Result<Movie> {
    let missing = || Error::unexpected(INFO.name, "a film without a title or identifier");
    let mut ids = crate::model::id(ID, int(found, "id").ok_or_else(missing)?);
    external(found, &mut ids);
    external(&found["external_ids"], &mut ids);
    let mut release_dates = Vec::new();
    let mut certifications = Vec::new();
    for country in each(&found["release_dates"], "results") {
        let Some(code) = text(country, "iso_3166_1") else { continue };
        for entry in each(country, "release_dates") {
            let Some(date) = day(entry, "release_date") else { continue };
            let certification = text(entry, "certification");
            if let Some(rating) = &certification
                && certifications.iter().all(|known: &Certification| known.country != code)
            {
                certifications.push(Certification { country: code.clone(), rating: rating.clone() });
            }
            release_dates.push(ReleaseDate {
                country: code.clone(),
                kind: release_kind(int(entry, "type").unwrap_or(3)),
                date,
                certification,
                note: text(entry, "note"),
            });
        }
    }
    let earliest = |kinds: &[ReleaseKind]| -> Option<NaiveDate> {
        release_dates.iter().filter(|r| kinds.contains(&r.kind)).map(|r| r.date).min()
    };
    let released = day(found, "release_date");
    let collection = &found["belongs_to_collection"];
    Ok(Movie {
        ids,
        title: text(found, "title").ok_or_else(missing)?,
        original_title: text(found, "original_title"),
        original_language: text(found, "original_language"),
        overview: text(found, "overview"),
        tagline: text(found, "tagline"),
        year: released.map(|d| chrono::Datelike::year(&d)),
        status: text(found, "status"),
        runtime: small(found, "runtime").filter(|minutes| *minutes > 0),
        in_cinemas: earliest(&[ReleaseKind::Theatrical, ReleaseKind::LimitedTheatrical]).or(released),
        digital_release: earliest(&[ReleaseKind::Digital]),
        physical_release: earliest(&[ReleaseKind::Physical]),
        certifications,
        genres: names(found, "genres"),
        keywords: names(&found["keywords"], "keywords"),
        studios: companies(found, "production_companies", "production"),
        ratings: rating(found),
        popularity: float(found, "popularity"),
        website: text(found, "homepage"),
        trailer: each(&found["videos"], "results")
            .find(|v| {
                text(v, "site").as_deref() == Some("YouTube") && text(v, "type").as_deref() == Some("Trailer")
            })
            .and_then(|v| text(v, "key")),
        alternate_titles: alternate_titles(found, "titles"),
        translations: translations(found, "title"),
        images: pictures(found, text(found, "poster_path"), text(found, "backdrop_path")),
        collection: int(collection, "id").map(|id| CollectionRef {
            ids: crate::model::id(ID, id),
            title: text(collection, "name").unwrap_or_default(),
            images: pictures(
                &Value::Null,
                text(collection, "poster_path"),
                text(collection, "backdrop_path"),
            ),
        }),
        credits: people(&found["credits"]),
        recommendations: each(&found["recommendations"], "results")
            .filter_map(|entry| int(entry, "id").map(|id| crate::model::id(ID, id)))
            .collect(),
        release_dates,
        sources: vec![ID.into()],
    })
}

fn episode(entry: &Value) -> Option<Episode> {
    Some(Episode {
        ids: int(entry, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
        season: small(entry, "season_number")?,
        number: small(entry, "episode_number")?,
        title: text(entry, "name"),
        overview: text(entry, "overview"),
        air_date: day(entry, "air_date"),
        runtime: small(entry, "runtime"),
        finale: text(entry, "episode_type")
            .filter(|kind| kind.contains("finale"))
            .map(|kind| if kind.contains("mid") { "midseason".to_string() } else { "season".to_string() }),
        ratings: rating(entry),
        images: picture(ImageKind::Screenshot, text(entry, "still_path")).into_iter().collect(),
        ..Episode::default()
    })
}

fn series(found: &Value, seasons: &[Value]) -> Result<Series> {
    let missing = || Error::unexpected(INFO.name, "a series without a name or identifier");
    let mut ids = crate::model::id(ID, int(found, "id").ok_or_else(missing)?);
    external(&found["external_ids"], &mut ids);
    let aired = day(found, "first_air_date");
    Ok(Series {
        ids,
        title: text(found, "name").ok_or_else(missing)?,
        original_title: text(found, "original_name"),
        original_language: text(found, "original_language"),
        original_country: each(found, "origin_country").find_map(|c| c.as_str().map(str::to_string)),
        overview: text(found, "overview"),
        status: text(found, "status"),
        first_aired: aired,
        last_aired: day(found, "last_air_date"),
        year: aired.map(|d| chrono::Datelike::year(&d)),
        runtime: each(found, "episode_run_time").find_map(|m| m.as_i64()).and_then(|m| i32::try_from(m).ok()),
        networks: companies(found, "networks", "network"),
        certifications: each(&found["content_ratings"], "results")
            .filter_map(|entry| {
                Some(Certification { country: text(entry, "iso_3166_1")?, rating: text(entry, "rating")? })
            })
            .collect(),
        genres: names(found, "genres"),
        keywords: names(&found["keywords"], "results"),
        ratings: rating(found),
        popularity: float(found, "popularity"),
        website: text(found, "homepage"),
        alternate_titles: alternate_titles(found, "results"),
        translations: translations(found, "name"),
        images: pictures(found, text(found, "poster_path"), text(found, "backdrop_path")),
        seasons: each(found, "seasons")
            .filter_map(|season| {
                Some(Season {
                    number: small(season, "season_number")?,
                    title: text(season, "name"),
                    overview: text(season, "overview"),
                    air_date: day(season, "air_date"),
                    episode_count: small(season, "episode_count"),
                    ids: int(season, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
                    images: picture(ImageKind::Poster, text(season, "poster_path")).into_iter().collect(),
                })
            })
            .collect(),
        episodes: seasons.iter().flat_map(|season| each(season, "episodes")).filter_map(episode).collect(),
        credits: people(&found["aggregate_credits"]),
        sources: vec![ID.into()],
        ..Series::default()
    })
}

fn path(kind: Kind) -> Result<&'static str> {
    match kind {
        Kind::Movie => Ok("movie"),
        Kind::Series => Ok("tv"),
        Kind::Music => Err(Error::invalid("TMDB has no music")),
    }
}

pub(crate) fn movie_ask(id: &str) -> Result<Ask> {
    Ok(Ask::get(API, &["movie", id])?
        .query("language", LANGUAGE)
        .query(
            "append_to_response",
            "alternative_titles,credits,external_ids,images,keywords,release_dates,translations,videos,recommendations",
        )
        .query("include_image_language", "en,null"))
}

pub(crate) fn series_ask(id: &str) -> Result<Ask> {
    Ok(Ask::get(API, &["tv", id])?
        .query("language", LANGUAGE)
        .query(
            "append_to_response",
            "alternative_titles,aggregate_credits,content_ratings,external_ids,images,keywords,translations",
        )
        .query("include_image_language", "en,null"))
}

/// The request for one season of a series, with its episodes.
pub(crate) fn season_ask(id: &str, number: i64) -> Result<Ask> {
    Ok(Ask::get(API, &["tv", id, "season", &number.to_string()])?.query("language", LANGUAGE))
}

/// The request for TMDB's configuration: where its pictures are.
pub(crate) fn configuration_ask() -> Result<Ask> {
    Ask::get(API, &["configuration"])
}

/// The request that finds titles by an identifier of another provider.
fn find_ask(scheme: &str, id: &str) -> Result<Ask> {
    let (id, source) = match scheme {
        "imdb" => (super::imdb_id(id)?, "imdb_id"),
        "tvdb" => (number_id("TVDB", id)?, "tvdb_id"),
        other => return Err(Error::invalid(format!("TMDB cannot find a title by its {other} identifier"))),
    };
    Ok(Ask::get(API, &["find", &id])?.query("external_source", source).query("language", LANGUAGE))
}

const SCHEMES: &[&str] = &[ID, "imdb", "tvdb"];

#[async_trait::async_trait]
impl Provider for Tmdb {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn sign(&self, session: &Session, ask: Ask) -> Result<Ask> {
        let key = session.key("apiKey")?;
        // The read access token is a signed token in three parts; the API key is 32 characters.
        Ok(if key.len() > 60 && key.matches('.').count() == 2 {
            ask.secret_header("authorization", &format!("Bearer {key}"))
        } else {
            ask.secret_query("api_key", &key)
        })
    }

    /// TMDB answers 401 for a key it does not know and also for what a good key may not see,
    /// such as somebody's private list; its own code tells them apart.
    fn refusal(&self, status: StatusCode, body: &str) -> Option<Refusal> {
        if status != StatusCode::UNAUTHORIZED {
            return None;
        }
        let answer: Value = serde_json::from_str(body).ok()?;
        Some(match int(&answer, "status_code")? {
            // Invalid API key, suspended API key, authentication failed, invalid token.
            7 | 10 | 14 | 35 => Refusal::Key,
            code => Refusal::Question(
                text(&answer, "status_message").unwrap_or_else(|| format!("it refused with its code {code}")),
            ),
        })
    }

    async fn test(&self, session: &Session) -> Result<String> {
        let configuration = session.json(Class::Details, configuration_ask()?).await?;
        match text(&configuration["images"], "secure_base_url") {
            Some(base) => Ok(format!("TMDB accepted the key and serves pictures from {base}")),
            None => Err(Error::unexpected(INFO.name, "its configuration names no picture host")),
        }
    }

    fn search(&self) -> Option<&dyn Search> {
        Some(self)
    }

    fn lookup(&self) -> Option<&dyn Lookup> {
        Some(self)
    }

    fn movies(&self) -> Option<&dyn MovieDetails> {
        Some(self)
    }

    fn series(&self) -> Option<&dyn SeriesDetails> {
        Some(self)
    }

    fn credits(&self) -> Option<&dyn Credits> {
        Some(self)
    }

    fn cross_references(&self) -> Option<&dyn CrossReferences> {
        Some(self)
    }

    fn discovery(&self) -> Option<&dyn crate::provider::Discovery> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl Search for Tmdb {
    async fn search(&self, session: &Session, kind: Kind, query: &Query) -> Result<Vec<Hit>> {
        let mut ask = Ask::get(API, &["search", path(kind)?])?
            .query("query", &query.term)
            .query("include_adult", session.include_adult())
            .query("language", LANGUAGE)
            .query("page", "1");
        if let Some(year) = query.year {
            ask = ask
                .query(if kind == Kind::Movie { "year" } else { "first_air_date_year" }, &year.to_string());
        }
        let found = session.json(Class::Search, ask).await?;
        let hit = if kind == Kind::Movie { movie_hit } else { series_hit };
        Ok(each(&found, "results").filter_map(hit).take(query.limit.max(1)).collect())
    }
}

#[async_trait::async_trait]
impl Lookup for Tmdb {
    fn schemes(&self, _kind: Kind) -> &'static [&'static str] {
        SCHEMES
    }

    async fn lookup(&self, session: &Session, kind: Kind, scheme: &str, id: &str) -> Result<Vec<Hit>> {
        let (hit, list): (fn(&Value) -> Option<Hit>, _) =
            if kind == Kind::Movie { (movie_hit, "movie_results") } else { (series_hit, "tv_results") };
        path(kind)?;
        if scheme == ID {
            let id = number_id(INFO.name, id)?;
            let ask = if kind == Kind::Movie { movie_ask(&id)? } else { series_ask(&id)? };
            return match session.json(Class::Details, ask).await {
                Ok(found) => Ok(hit(&found).into_iter().collect()),
                Err(Error::NotFound(_)) => Ok(Vec::new()),
                Err(other) => Err(other),
            };
        }
        let found = session.json(Class::CrossReference, find_ask(scheme, id)?).await?;
        Ok(each(&found, list).filter_map(hit).collect())
    }
}

#[async_trait::async_trait]
impl CrossReferences for Tmdb {
    fn known_schemes(&self, _kind: Kind) -> &'static [&'static str] {
        SCHEMES
    }

    async fn cross_references(&self, session: &Session, kind: Kind, scheme: &str, id: &str) -> Result<Ids> {
        let own = if scheme == ID {
            number_id(INFO.name, id)?
        } else {
            let hits = Lookup::lookup(self, session, kind, scheme, id).await?;
            let found = hits.first().and_then(|hit| hit.ids.get(ID).cloned());
            found.ok_or_else(|| {
                Error::not_found(format!("a title with the {scheme} identifier {id} at TMDB"))
            })?
        };
        let listed =
            session.json(Class::CrossReference, Ask::get(API, &[path(kind)?, &own, "external_ids"])?).await?;
        let mut ids = crate::model::id(ID, &own);
        external(&listed, &mut ids);
        Ok(ids)
    }
}

#[async_trait::async_trait]
impl MovieDetails for Tmdb {
    async fn movie(&self, session: &Session, id: &str) -> Result<Movie> {
        movie(&session.json(Class::Details, movie_ask(&number_id(INFO.name, id)?)?).await?)
    }
}

#[async_trait::async_trait]
impl SeriesDetails for Tmdb {
    async fn series(&self, session: &Session, id: &str) -> Result<Series> {
        let id = number_id(INFO.name, id)?;
        let found = session.json(Class::Details, series_ask(&id)?).await?;
        let mut seasons = Vec::new();
        for number in each(&found, "seasons").filter_map(|season| int(season, "season_number")) {
            match session.json(Class::Children, season_ask(&id, number)?).await {
                Ok(season) => seasons.push(season),
                // A season that is listed and then not there has no episodes to give.
                Err(Error::NotFound(_)) => {}
                Err(other) => return Err(other),
            }
        }
        series(&found, &seasons)
    }
}

#[async_trait::async_trait]
impl Credits for Tmdb {
    async fn credits(&self, session: &Session, kind: Kind, id: &str) -> Result<Vec<Credit>> {
        let id = number_id(INFO.name, id)?;
        Ok(match kind {
            Kind::Movie => people(&session.json(Class::Details, movie_ask(&id)?).await?["credits"]),
            Kind::Series => {
                people(&session.json(Class::Details, series_ask(&id)?).await?["aggregate_credits"])
            }
            Kind::Music => return Err(Error::invalid("TMDB has no music")),
        })
    }
}
