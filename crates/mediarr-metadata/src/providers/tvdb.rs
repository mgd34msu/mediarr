//! TheTVDB, version 4 of its API: series and films, with the user's own key.
//!
//! Read from `api4.thetvdb.com/v4`; pictures are on `artworks.thetvdb.com`. TVDB does not
//! take the key with each request: the key (and the subscriber's PIN, for keys that need
//! one) is exchanged for a token with one POST to `/v4/login`, and the token is sent as a
//! bearer token from then on. The token is kept in memory only. When TVDB stops accepting
//! it, the exchange is made once more before the key is reported as refused. TVDB publishes
//! no limit; ten requests a second is what we allow ourselves.

use std::sync::Mutex;
use std::time::Duration;

use serde_json::{Value, json};

use super::{day, each, float, int, names, number_id, small, text, year_of};
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{
    AlternateTitle, Certification, Company, Credit, CreditKind, Episode, Hit, Ids, Image, ImageKind, Movie,
    ReleaseDate, ReleaseKind, Season, Series, Translation,
};
use crate::needs::Kind;
use crate::provider::{
    Credential, Credits, CrossReferences, Host, Info, Lookup, MovieDetails, Provider, Query, Search,
    SeriesDetails,
};

const API: &str = "https://api4.thetvdb.com/v4";
const LOGIN: &str = "https://api4.thetvdb.com/v4/login";
pub(crate) const ID: &str = "tvdb";
/// The language titles and overviews are taken in when TVDB has them in it.
const LANGUAGE: &str = "eng";

static INFO: Info = Info {
    id: ID,
    name: "TheTVDB",
    website: "https://thetvdb.com",
    kinds: &[Kind::Series, Kind::Movie],
    hosts: &[
        Host::api("api4.thetvdb.com", "/v4").with_login("/v4/login"),
        Host::images("artworks.thetvdb.com"),
    ],
    credentials: &[
        Credential { name: "apiKey", label: "API key", required: true },
        Credential { name: "pin", label: "Subscriber PIN, for keys that need one", required: false },
    ],
    limit: Limit::new(10, Duration::from_secs(1), "chosen here: TheTVDB publishes no limit"),
    asks_for_contact: false,
};

/// The token in use, with the key and PIN it was given for: a changed key gets a new token.
#[derive(Debug, Default)]
pub struct Tvdb {
    token: Mutex<Option<(String, String)>>,
}

impl Tvdb {
    fn held(&self) -> std::sync::MutexGuard<'_, Option<(String, String)>> {
        self.token.lock().unwrap_or_else(|e| e.into_inner())
    }

    async fn token(&self, session: &Session) -> Result<String> {
        let key = session.key("apiKey")?;
        let pin = session.credential("pin");
        let given_for = format!("{key}\n{}", pin.as_deref().unwrap_or_default());
        if let Some((known, token)) = self.held().clone()
            && known == given_for
        {
            return Ok(token);
        }
        let mut body = json!({ "apikey": key });
        if let Some(pin) = pin {
            body["pin"] = json!(pin);
        }
        let answer = session.sign_in(LOGIN, &body).await?;
        let token = text(&answer["data"], "token")
            .ok_or_else(|| Error::unexpected(INFO.name, "its sign-in gave no token"))?;
        session.conceal(&token);
        *self.held() = Some((given_for, token.clone()));
        Ok(token)
    }
}

fn picture(kind: ImageKind, url: Option<String>) -> Option<Image> {
    let url = url?;
    // Older records hold a path instead of an address, with or without the slash at its start.
    let url = if url.starts_with("http") {
        url
    } else {
        format!("https://artworks.thetvdb.com/{}", url.trim_start_matches('/'))
    };
    Some(Image::new(kind, url, ID))
}

/// The numbers TVDB gives its kinds of artwork.
fn artwork_kind(number: i64) -> ImageKind {
    match number {
        1 | 6 | 16 => ImageKind::Banner,
        2 | 7 | 14 => ImageKind::Poster,
        3 | 8 | 15 => ImageKind::Fanart,
        11 | 12 => ImageKind::Screenshot,
        13 => ImageKind::Headshot,
        22 | 24 => ImageKind::Clearart,
        23 | 25 => ImageKind::Logo,
        _ => ImageKind::Other,
    }
}

fn pictures(found: &Value, main: ImageKind) -> Vec<Image> {
    let mut out: Vec<Image> = picture(main, text(found, "image")).into_iter().collect();
    for entry in each(found, "artworks") {
        let Some(mut image) = picture(artwork_kind(int(entry, "type").unwrap_or(0)), text(entry, "image"))
        else {
            continue;
        };
        if out.iter().any(|known| known.url == image.url) {
            continue;
        }
        image.language = text(entry, "language");
        image.width = int(entry, "width").and_then(|w| u32::try_from(w).ok());
        image.height = int(entry, "height").and_then(|h| u32::try_from(h).ok());
        image.score = float(entry, "score");
        out.push(image);
    }
    out
}

/// The identifiers TVDB knows a title by elsewhere. Its own goes in under `tvdb`.
fn remote(found: &Value, list: &str, id_field: &str, ids: &mut Ids) {
    for entry in each(found, list) {
        let (Some(id), Some(source)) = (text(entry, id_field), text(entry, "sourceName")) else { continue };
        let Some(scheme) = scheme_of(&source) else { continue };
        ids.entry(scheme.to_string()).or_insert(id);
    }
}

/// The scheme of the identifiers of a site, by the name TheTVDB gives it.
fn scheme_of(source: &str) -> Option<&'static str> {
    Some(match source.to_ascii_lowercase().as_str() {
        "imdb" => "imdb",
        "themoviedb.com" | "themoviedb" | "tmdb" => "tmdb",
        "tv maze" | "tvmaze" => "tvmaze",
        "wikidata" => "wikidata",
        "eidr" => "eidr",
        _ => return None,
    })
}

/// Whether a record names `number` as its identifier at TMDB.
fn names_tmdb(record: &Value, number: &str) -> bool {
    each(record, "remoteIds").any(|entry| {
        text(entry, "id").as_deref() == Some(number)
            && text(entry, "sourceName").and_then(|source| scheme_of(&source)) == Some("tmdb")
    })
}

fn translations(found: &Value) -> Vec<Translation> {
    let part = &found["translations"];
    let mut out: Vec<Translation> = Vec::new();
    for entry in each(part, "nameTranslations") {
        let Some(language) = text(entry, "language") else { continue };
        out.push(Translation { language, title: text(entry, "name"), ..Translation::default() });
    }
    for entry in each(part, "overviewTranslations") {
        let Some(language) = text(entry, "language") else { continue };
        match out.iter_mut().find(|known| known.language == language) {
            Some(known) => known.overview = text(entry, "overview"),
            None => out.push(Translation {
                language,
                overview: text(entry, "overview"),
                ..Translation::default()
            }),
        }
    }
    out
}

fn aliases(found: &Value) -> Vec<AlternateTitle> {
    each(found, "aliases")
        .filter_map(|alias| {
            Some(AlternateTitle {
                title: text(alias, "name")?,
                language: text(alias, "language"),
                source: ID.into(),
                ..AlternateTitle::default()
            })
        })
        .collect()
}

fn people(found: &Value) -> Vec<Credit> {
    each(found, "characters")
        .filter_map(|entry| {
            let role = text(entry, "peopleType").unwrap_or_default();
            let cast = role.is_empty() || role == "Actor" || role == "Guest Star";
            Some(Credit {
                kind: if cast { CreditKind::Cast } else { CreditKind::Crew },
                name: text(entry, "personName")?,
                character: text(entry, "name").filter(|_| cast),
                job: Some(role).filter(|role| !cast && !role.is_empty()),
                department: None,
                order: small(entry, "sort"),
                ids: int(entry, "peopleId").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
                images: picture(
                    ImageKind::Headshot,
                    text(entry, "personImgURL").or_else(|| text(entry, "image")),
                )
                .into_iter()
                .collect(),
            })
        })
        .collect()
}

fn certifications(found: &Value) -> Vec<Certification> {
    each(found, "contentRatings")
        .filter_map(|entry| {
            Some(Certification { country: text(entry, "country")?, rating: text(entry, "name")? })
        })
        .collect()
}

fn company(entry: &Value, kind: &str) -> Option<Company> {
    Some(Company {
        name: text(entry, "name")?,
        country: text(entry, "country"),
        kind: kind.into(),
        ids: int(entry, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
    })
}

/// Title and overview in the preferred language when TVDB has them, else as first entered.
fn worded(found: &Value, translations: &[Translation]) -> (Option<String>, Option<String>) {
    let preferred = translations.iter().find(|t| t.language == LANGUAGE);
    (
        preferred.and_then(|t| t.title.clone()).or_else(|| text(found, "name")),
        preferred.and_then(|t| t.overview.clone()).or_else(|| text(found, "overview")),
    )
}

fn episode(entry: &Value) -> Option<Episode> {
    Some(Episode {
        ids: int(entry, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
        season: small(entry, "seasonNumber")?,
        number: small(entry, "number")?,
        absolute_number: small(entry, "absoluteNumber").filter(|n| *n > 0),
        airs_after_season: small(entry, "airsAfterSeason"),
        airs_before_season: small(entry, "airsBeforeSeason"),
        airs_before_episode: small(entry, "airsBeforeEpisode"),
        title: text(entry, "name"),
        overview: text(entry, "overview"),
        air_date: day(entry, "aired"),
        runtime: small(entry, "runtime").filter(|minutes| *minutes > 0),
        finale: text(entry, "finaleType"),
        images: picture(ImageKind::Screenshot, text(entry, "image")).into_iter().collect(),
        ..Episode::default()
    })
}

fn series(found: &Value, episodes: &[Value]) -> Result<Series> {
    let missing = || Error::unexpected(INFO.name, "a series without a name or identifier");
    let mut ids = crate::model::id(ID, int(found, "id").ok_or_else(missing)?);
    remote(found, "remoteIds", "id", &mut ids);
    let translations = translations(found);
    let (title, overview) = worded(found, &translations);
    let mut networks: Vec<Company> = Vec::new();
    for entry in [&found["originalNetwork"], &found["latestNetwork"]] {
        if let Some(network) =
            company(entry, "network").filter(|n| networks.iter().all(|known| known.name != n.name))
        {
            networks.push(network);
        }
    }
    let days = ["monday", "tuesday", "wednesday", "thursday", "friday", "saturday", "sunday"];
    let aired = day(found, "firstAired");
    Ok(Series {
        ids,
        title: title.ok_or_else(missing)?,
        original_title: text(found, "name"),
        original_language: text(found, "originalLanguage"),
        original_country: text(found, "originalCountry"),
        overview,
        status: text(&found["status"], "name"),
        first_aired: aired,
        last_aired: day(found, "lastAired"),
        year: aired.map(|d| chrono::Datelike::year(&d)).or_else(|| year_of(text(found, "year").as_deref())),
        runtime: small(found, "averageRuntime").filter(|minutes| *minutes > 0),
        air_time: text(found, "airsTime"),
        air_days: days
            .into_iter()
            .filter(|name| found["airsDays"][*name].as_bool() == Some(true))
            .map(|name| format!("{}{}", name[..1].to_ascii_uppercase(), &name[1..]))
            .collect(),
        networks,
        certifications: certifications(found),
        genres: names(found, "genres"),
        popularity: float(found, "score"),
        alternate_titles: aliases(found),
        images: pictures(found, ImageKind::Poster),
        // TVDB lists a season once for every way of ordering the series; the aired order is
        // the one the episodes below are numbered in.
        seasons: each(found, "seasons")
            .filter(|season| text(&season["type"], "type").is_none_or(|kind| kind == "official"))
            .filter_map(|season| {
                Some(Season {
                    number: small(season, "number")?,
                    title: text(season, "name"),
                    ids: int(season, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
                    images: picture(ImageKind::Poster, text(season, "image")).into_iter().collect(),
                    ..Season::default()
                })
            })
            .collect(),
        episodes: episodes.iter().filter_map(episode).collect(),
        credits: people(found),
        translations,
        sources: vec![ID.into()],
        ..Series::default()
    })
}

fn movie(found: &Value) -> Result<Movie> {
    let missing = || Error::unexpected(INFO.name, "a film without a name or identifier");
    let mut ids = crate::model::id(ID, int(found, "id").ok_or_else(missing)?);
    remote(found, "remoteIds", "id", &mut ids);
    let translations = translations(found);
    let (title, overview) = worded(found, &translations);
    let release_dates: Vec<ReleaseDate> = each(found, "releases")
        .filter_map(|entry| {
            Some(ReleaseDate {
                country: text(entry, "country")?,
                kind: ReleaseKind::Theatrical,
                date: day(entry, "date")?,
                certification: None,
                note: text(entry, "detail"),
            })
        })
        .collect();
    let mut studios: Vec<Company> =
        each(found, "studios").filter_map(|entry| company(entry, "studio")).collect();
    studios.extend(each(&found["companies"], "production").filter_map(|entry| company(entry, "production")));
    Ok(Movie {
        ids,
        title: title.ok_or_else(missing)?,
        original_title: text(found, "name"),
        original_language: text(found, "originalLanguage"),
        overview,
        year: year_of(text(found, "year").as_deref())
            .or_else(|| release_dates.iter().map(|r| chrono::Datelike::year(&r.date)).min()),
        status: text(&found["status"], "name"),
        runtime: small(found, "runtime").filter(|minutes| *minutes > 0),
        in_cinemas: release_dates.iter().map(|r| r.date).min(),
        certifications: certifications(found),
        genres: names(found, "genres"),
        studios,
        popularity: float(found, "score"),
        trailer: each(found, "trailers")
            .filter_map(|trailer| text(trailer, "url"))
            .find_map(|url| url.split_once("youtube.com/watch?v=").map(|(_, key)| key.to_string())),
        alternate_titles: aliases(found),
        images: pictures(found, ImageKind::Poster),
        credits: people(found),
        translations,
        release_dates,
        sources: vec![ID.into()],
        ..Movie::default()
    })
}

/// A result of TVDB's search.
fn search_hit(entry: &Value) -> Option<Hit> {
    let mut ids = crate::model::id(ID, text(entry, "tvdb_id")?);
    remote(entry, "remote_ids", "id", &mut ids);
    let english = text(&entry["translations"], LANGUAGE);
    let name = text(entry, "name")?;
    let aired = text(entry, "first_air_time");
    Some(Hit {
        source: ID.into(),
        ids,
        title: english.clone().unwrap_or_else(|| name.clone()),
        original_title: Some(name).filter(|name| english.as_ref().is_some_and(|e| e != name)),
        year: year_of(text(entry, "year").as_deref()).or_else(|| year_of(aired.as_deref())),
        date: aired,
        overview: text(&entry["overviews"], LANGUAGE).or_else(|| text(entry, "overview")),
        country: text(entry, "country"),
        status: text(entry, "status"),
        images: picture(ImageKind::Poster, text(entry, "image_url")).into_iter().collect(),
        ..Hit::default()
    })
}

/// A base record of a series or film, as lookups by identifier give it.
fn record_hit(record: &Value) -> Option<Hit> {
    let aired = text(record, "firstAired");
    Some(Hit {
        source: ID.into(),
        ids: crate::model::id(ID, int(record, "id")?),
        title: text(record, "name")?,
        year: year_of(text(record, "year").as_deref()).or_else(|| year_of(aired.as_deref())),
        date: aired,
        overview: text(record, "overview"),
        country: text(record, "originalCountry"),
        status: text(&record["status"], "name"),
        images: picture(ImageKind::Poster, text(record, "image")).into_iter().collect(),
        ..Hit::default()
    })
}

fn path(kind: Kind) -> Result<(&'static str, &'static str)> {
    match kind {
        Kind::Series => Ok(("series", "series")),
        Kind::Movie => Ok(("movies", "movie")),
        Kind::Music => Err(Error::invalid("TheTVDB has no music")),
    }
}

fn extended(kind: Kind, id: &str) -> Result<Ask> {
    Ok(Ask::get(API, &[path(kind)?.0, id, "extended"])?.query("meta", "translations").query("short", "false"))
}

const SCHEMES: &[&str] = &[ID, "imdb", "tmdb"];

/// The most records found by one number that are read to see whose number it is.
const MOST_OF_A_NUMBER: usize = 10;

/// Of the records a search for a TMDB number found, those that have it as their TMDB id. The
/// search takes a bare number and finds it whichever site it is an identifier of.
async fn of_tmdb(session: &Session, kind: Kind, found: Vec<Hit>, number: &str) -> Result<Vec<Hit>> {
    let mut theirs = Vec::new();
    for hit in found.into_iter().take(MOST_OF_A_NUMBER) {
        let Some(own) = hit.ids.get(ID) else { continue };
        match session.json(Class::Details, extended(kind, own)?).await {
            Ok(record) if names_tmdb(&record["data"], number) => theirs.push(hit),
            Ok(_) | Err(Error::NotFound(_)) => {}
            Err(other) => return Err(other),
        }
    }
    Ok(theirs)
}

#[async_trait::async_trait]
impl Provider for Tvdb {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn sign(&self, session: &Session, ask: Ask) -> Result<Ask> {
        let token = self.token(session).await?;
        Ok(ask.secret_header("authorization", &format!("Bearer {token}")))
    }

    async fn renew(&self, session: &Session) -> Result<bool> {
        *self.held() = None;
        self.token(session).await.map(|_| true)
    }

    async fn test(&self, session: &Session) -> Result<String> {
        // A token from before proves nothing about the key as it is now.
        *self.held() = None;
        self.token(session).await?;
        Ok("TheTVDB accepted the key".to_string())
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
}

#[async_trait::async_trait]
impl Search for Tvdb {
    async fn search(&self, session: &Session, kind: Kind, query: &Query) -> Result<Vec<Hit>> {
        let mut ask = Ask::get(API, &["search"])?
            .query("query", &query.term)
            .query("type", path(kind)?.1)
            .query("limit", &query.limit.clamp(1, 100).to_string());
        if let Some(year) = query.year {
            ask = ask.query("year", &year.to_string());
        }
        let found = session.json(Class::Search, ask).await?;
        Ok(each(&found, "data").filter_map(search_hit).collect())
    }
}

#[async_trait::async_trait]
impl Lookup for Tvdb {
    fn schemes(&self, _kind: Kind) -> &'static [&'static str] {
        SCHEMES
    }

    async fn lookup(&self, session: &Session, kind: Kind, scheme: &str, id: &str) -> Result<Vec<Hit>> {
        let (list, record) = path(kind)?;
        let ask = match scheme {
            ID => Ask::get(API, &[list, &number_id(INFO.name, id)?])?,
            "imdb" => Ask::get(API, &["search", "remoteid", &super::imdb_id(id)?])?,
            "tmdb" => Ask::get(API, &["search", "remoteid", &number_id("TMDB", id)?])?,
            other => {
                return Err(Error::invalid(format!("TheTVDB cannot find a title by its {other} identifier")));
            }
        };
        let found = match session.json(Class::CrossReference, ask).await {
            Ok(found) => found,
            Err(Error::NotFound(_)) => return Ok(Vec::new()),
            Err(other) => return Err(other),
        };
        if scheme == ID {
            return Ok(record_hit(&found["data"]).into_iter().collect());
        }
        let hits: Vec<Hit> = each(&found, "data").filter_map(|entry| record_hit(&entry[record])).collect();
        if scheme == "tmdb" {
            return of_tmdb(session, kind, hits, &number_id("TMDB", id)?).await;
        }
        Ok(hits)
    }
}

#[async_trait::async_trait]
impl CrossReferences for Tvdb {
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
                Error::not_found(format!("a title with the {scheme} identifier {id} at TheTVDB"))
            })?
        };
        let found = session.json(Class::Details, extended(kind, &own)?).await?;
        let mut ids = crate::model::id(ID, &own);
        remote(&found["data"], "remoteIds", "id", &mut ids);
        Ok(ids)
    }
}

#[async_trait::async_trait]
impl SeriesDetails for Tvdb {
    async fn series(&self, session: &Session, id: &str) -> Result<Series> {
        let id = number_id(INFO.name, id)?;
        let found = session.json(Class::Details, extended(Kind::Series, &id)?).await?;
        let mut episodes: Vec<Value> = Vec::new();
        // No series has anywhere near this many pages of episodes; the bound is there so that
        // a link that never ends cannot keep us asking.
        for page in 0..200 {
            let ask = Ask::get(API, &["series", &id, "episodes", "default", LANGUAGE])?
                .query("page", &page.to_string());
            let listed = session.json(Class::Children, ask).await?;
            let came: Vec<Value> = each(&listed["data"], "episodes").cloned().collect();
            let more = text(&listed["links"], "next").is_some() && !came.is_empty();
            episodes.extend(came);
            if !more {
                break;
            }
        }
        series(&found["data"], &episodes)
    }
}

#[async_trait::async_trait]
impl MovieDetails for Tvdb {
    async fn movie(&self, session: &Session, id: &str) -> Result<Movie> {
        let found = session.json(Class::Details, extended(Kind::Movie, &number_id(INFO.name, id)?)?).await?;
        movie(&found["data"])
    }
}

#[async_trait::async_trait]
impl Credits for Tvdb {
    async fn credits(&self, session: &Session, kind: Kind, id: &str) -> Result<Vec<Credit>> {
        let found = session.json(Class::Details, extended(kind, &number_id(INFO.name, id)?)?).await?;
        Ok(people(&found["data"]))
    }
}
