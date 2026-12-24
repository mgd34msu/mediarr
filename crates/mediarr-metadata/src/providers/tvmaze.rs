//! TVmaze: series, without a key.
//!
//! Read from `api.tvmaze.com`; pictures are on `static.tvmaze.com`. TVmaze publishes a limit
//! of 20 calls every 10 seconds per address.

use std::time::Duration;

use serde_json::Value;

use super::{day, each, float, int, number_id, small, text, without_tags, year_of};
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{
    AlternateTitle, Company, Credit, CreditKind, Episode, Hit, Ids, Image, ImageKind, Rating, Season, Series,
};
use crate::needs::Kind;
use crate::provider::{CrossReferences, Host, Info, Lookup, Provider, Query, Search, SeriesDetails};

pub(crate) const API: &str = "https://api.tvmaze.com";
pub(crate) const ID: &str = "tvmaze";

static INFO: Info = Info {
    id: ID,
    name: "TVmaze",
    website: "https://www.tvmaze.com",
    kinds: &[Kind::Series],
    hosts: &[Host::api("api.tvmaze.com", ""), Host::images("static.tvmaze.com")],
    credentials: &[],
    limit: Limit::new(20, Duration::from_secs(10), "published by TVmaze: 20 calls every 10 seconds"),
    asks_for_contact: false,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct Tvmaze;

fn ids(show: &Value) -> Ids {
    let mut ids = Ids::new();
    if let Some(id) = int(show, "id") {
        ids.insert(ID.into(), id.to_string());
    }
    let externals = &show["externals"];
    for (theirs, ours) in [("thetvdb", "tvdb"), ("tvrage", "tvrage")] {
        if let Some(id) = int(externals, theirs).filter(|id| *id > 0) {
            ids.insert(ours.into(), id.to_string());
        }
    }
    if let Some(id) = text(externals, "imdb") {
        ids.insert("imdb".into(), id);
    }
    ids
}

fn picture(value: &Value, kind: ImageKind) -> Option<Image> {
    text(&value["image"], "original").map(|url| Image::new(kind, url, ID))
}

fn network(show: &Value) -> Option<Company> {
    let from = ["network", "webChannel"].into_iter().map(|name| &show[name]).find(|v| v.is_object())?;
    Some(Company {
        name: text(from, "name")?,
        country: text(&from["country"], "code"),
        kind: "network".into(),
        ids: int(from, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
    })
}

fn hit(show: &Value, score: Option<f64>) -> Option<Hit> {
    let premiered = text(show, "premiered");
    Some(Hit {
        source: ID.into(),
        ids: ids(show),
        title: text(show, "name")?,
        original_title: None,
        year: year_of(premiered.as_deref()),
        date: premiered,
        overview: text(show, "summary").map(|s| without_tags(&s)),
        kind: text(show, "type"),
        disambiguation: None,
        artist: None,
        country: network(show).and_then(|n| n.country),
        status: text(show, "status"),
        score,
        images: picture(show, ImageKind::Poster).into_iter().collect(),
    })
}

fn rating(value: &Value) -> Vec<Rating> {
    float(&value["rating"], "average").map(|average| Rating::new(ID, average, None)).into_iter().collect()
}

/// TVmaze numbers only regular episodes. Specials are given the season 0 the other providers
/// use, numbered in the order they were shown.
fn episodes(listed: &Value) -> Vec<Episode> {
    let mut specials = 0;
    let mut out = Vec::new();
    for entry in listed.as_array().into_iter().flatten() {
        let (season, number) = match (small(entry, "season"), small(entry, "number")) {
            (Some(season), Some(number)) if text(entry, "type").as_deref() == Some("regular") => {
                (season, number)
            }
            _ => {
                specials += 1;
                (0, specials)
            }
        };
        out.push(Episode {
            ids: int(entry, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
            season,
            number,
            title: text(entry, "name"),
            overview: text(entry, "summary").map(|s| without_tags(&s)),
            air_date: day(entry, "airdate"),
            // For an episode without a time of day, as streaming services have them, TVmaze makes
            // one up in this field, mostly noon UTC. Only the day of those is known.
            air_date_utc: text(entry, "airtime")
                .and_then(|_| text(entry, "airstamp"))
                .and_then(|stamp| chrono::DateTime::parse_from_rfc3339(&stamp).ok())
                .map(|stamp| stamp.with_timezone(&chrono::Utc)),
            runtime: small(entry, "runtime"),
            ratings: rating(entry),
            images: picture(entry, ImageKind::Screenshot).into_iter().collect(),
            ..Episode::default()
        });
    }
    out
}

fn series(show: &Value, listed: &Value) -> Result<Series> {
    let title = text(show, "name").ok_or_else(|| Error::unexpected(INFO.name, "a show without a name"))?;
    let embedded = &show["_embedded"];
    let premiered = text(show, "premiered");
    let mut images: Vec<Image> = picture(show, ImageKind::Poster).into_iter().collect();
    for entry in each(embedded, "images") {
        let kind = match text(entry, "type").as_deref() {
            Some("poster") => ImageKind::Poster,
            Some("background") => ImageKind::Fanart,
            Some("banner") => ImageKind::Banner,
            Some("typography") => ImageKind::Logo,
            _ => ImageKind::Other,
        };
        let original = &entry["resolutions"]["original"];
        if let Some(url) = text(original, "url").filter(|url| images.iter().all(|known| known.url != *url)) {
            let mut image = Image::new(kind, url, ID);
            image.width = int(original, "width").and_then(|w| u32::try_from(w).ok());
            image.height = int(original, "height").and_then(|h| u32::try_from(h).ok());
            images.push(image);
        }
    }
    Ok(Series {
        ids: ids(show),
        title,
        overview: text(show, "summary").map(|s| without_tags(&s)),
        status: text(show, "status"),
        first_aired: day(show, "premiered"),
        last_aired: day(show, "ended"),
        year: year_of(premiered.as_deref()),
        runtime: small(show, "runtime").or_else(|| small(show, "averageRuntime")),
        air_time: text(&show["schedule"], "time"),
        air_days: each(&show["schedule"], "days").filter_map(|d| d.as_str().map(str::to_string)).collect(),
        original_country: network(show).and_then(|n| n.country),
        networks: network(show).into_iter().collect(),
        genres: each(show, "genres").filter_map(|g| g.as_str().map(str::to_string)).collect(),
        ratings: rating(show),
        website: text(show, "officialSite"),
        alternate_titles: each(embedded, "akas")
            .filter_map(|aka| {
                Some(AlternateTitle {
                    title: text(aka, "name")?,
                    country: text(&aka["country"], "code"),
                    source: ID.into(),
                    ..AlternateTitle::default()
                })
            })
            .collect(),
        images,
        seasons: each(embedded, "seasons")
            .filter_map(|season| {
                Some(Season {
                    number: small(season, "number")?,
                    title: text(season, "name"),
                    overview: text(season, "summary").map(|s| without_tags(&s)),
                    air_date: day(season, "premiereDate"),
                    episode_count: small(season, "episodeOrder"),
                    ids: int(season, "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
                    images: picture(season, ImageKind::Poster).into_iter().collect(),
                })
            })
            .collect(),
        episodes: episodes(listed),
        credits: each(embedded, "cast")
            .enumerate()
            .filter_map(|(order, entry)| {
                Some(Credit {
                    kind: CreditKind::Cast,
                    name: text(&entry["person"], "name")?,
                    character: text(&entry["character"], "name"),
                    order: i32::try_from(order).ok(),
                    ids: int(&entry["person"], "id").map(|id| crate::model::id(ID, id)).unwrap_or_default(),
                    images: picture(&entry["person"], ImageKind::Headshot).into_iter().collect(),
                    ..Credit::default()
                })
            })
            .collect(),
        sources: vec![ID.into()],
        ..Series::default()
    })
}

/// The request for a show with its seasons, cast, other names and pictures.
pub(crate) fn show_ask(id: &str) -> Result<Ask> {
    let mut ask = Ask::get(API, &["shows", id])?;
    for part in ["seasons", "cast", "akas", "images"] {
        ask = ask.query("embed[]", part);
    }
    Ok(ask)
}

/// The request for every episode of a show, specials too.
pub(crate) fn episodes_ask(id: &str) -> Result<Ask> {
    Ok(Ask::get(API, &["shows", id, "episodes"])?.query("specials", "1"))
}

/// The request that finds a show by an identifier of another provider.
fn by_identifier(scheme: &str, id: &str) -> Result<Ask> {
    match scheme {
        ID => Ask::get(API, &["shows", &number_id(INFO.name, id)?]),
        "tvdb" => Ok(Ask::get(API, &["lookup", "shows"])?.query("thetvdb", &number_id("TVDB", id)?)),
        "tvrage" => Ok(Ask::get(API, &["lookup", "shows"])?.query("tvrage", &number_id("TVRage", id)?)),
        "imdb" => Ok(Ask::get(API, &["lookup", "shows"])?.query("imdb", &super::imdb_id(id)?)),
        other => Err(Error::invalid(format!("TVmaze cannot find a show by its {other} identifier"))),
    }
}

const SCHEMES: &[&str] = &[ID, "tvdb", "imdb", "tvrage"];

#[async_trait::async_trait]
impl Provider for Tvmaze {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn test(&self, session: &Session) -> Result<String> {
        let show = session.json(Class::Details, Ask::get(API, &["shows", "1"])?).await?;
        Ok(format!("TVmaze answered with the show {}", text(&show, "name").unwrap_or_default()))
    }

    fn search(&self) -> Option<&dyn Search> {
        Some(self)
    }

    fn lookup(&self) -> Option<&dyn Lookup> {
        Some(self)
    }

    fn series(&self) -> Option<&dyn SeriesDetails> {
        Some(self)
    }

    fn cross_references(&self) -> Option<&dyn CrossReferences> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl Search for Tvmaze {
    async fn search(&self, session: &Session, _kind: Kind, query: &Query) -> Result<Vec<Hit>> {
        let found =
            session.json(Class::Search, Ask::get(API, &["search", "shows"])?.query("q", &query.term)).await?;
        let hits = found.as_array().into_iter().flatten();
        Ok(hits
            .filter_map(|entry| hit(&entry["show"], float(entry, "score")))
            .filter(|hit| query.year.is_none() || hit.year == query.year)
            .take(query.limit.max(1))
            .collect())
    }
}

#[async_trait::async_trait]
impl Lookup for Tvmaze {
    fn schemes(&self, _kind: Kind) -> &'static [&'static str] {
        SCHEMES
    }

    async fn lookup(&self, session: &Session, _kind: Kind, scheme: &str, id: &str) -> Result<Vec<Hit>> {
        match session.json(Class::CrossReference, by_identifier(scheme, id)?).await {
            Ok(show) => Ok(hit(&show, None).into_iter().collect()),
            Err(Error::NotFound(_)) => Ok(Vec::new()),
            Err(other) => Err(other),
        }
    }
}

#[async_trait::async_trait]
impl CrossReferences for Tvmaze {
    fn known_schemes(&self, _kind: Kind) -> &'static [&'static str] {
        SCHEMES
    }

    async fn cross_references(&self, session: &Session, _kind: Kind, scheme: &str, id: &str) -> Result<Ids> {
        let show = session.json(Class::CrossReference, by_identifier(scheme, id)?).await?;
        Ok(ids(&show))
    }
}

#[async_trait::async_trait]
impl SeriesDetails for Tvmaze {
    async fn series(&self, session: &Session, id: &str) -> Result<Series> {
        let id = number_id(INFO.name, id)?;
        let show = session.json(Class::Details, show_ask(&id)?).await?;
        let listed = session.json(Class::Children, episodes_ask(&id)?).await?;
        series(&show, &listed)
    }
}
