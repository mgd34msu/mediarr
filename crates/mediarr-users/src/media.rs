//! What a request needs to know of a title, read from the metadata gateway, and how such a
//! title becomes a library title.

use std::collections::BTreeMap;

use mediarr_core::media::library::{NewItem, NewTitle, NewVersion};
use mediarr_metadata::Kind;
use mediarr_metadata::fetch::Mode;
use mediarr_metadata::gateway::Title;
use mediarr_metadata::model::{Artist, Image, ImageKind, Movie, Series};
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::service::Users;

/// A part of a title that can be requested on its own: a season or an album.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    /// `season` or `album`.
    pub kind: &'static str,
    pub number: Option<i32>,
    pub foreign_id: Option<String>,
    pub name: String,
    /// Episodes in the season; 1 for an album.
    pub expected: i32,
}

/// A title as a request sees it.
#[derive(Debug, Clone, PartialEq)]
pub struct Summary {
    pub kind: Kind,
    pub ids: BTreeMap<String, String>,
    pub title: String,
    pub year: Option<i32>,
    pub poster: Option<String>,
    pub backdrop: Option<String>,
    pub genres: Vec<String>,
    pub language: Option<String>,
    pub keywords: Vec<String>,
    pub parts: Vec<Part>,
    pub full: Title,
}

/// The best picture of a kind, as this application serves it.
pub fn picture(images: &[Image], kinds: &[ImageKind]) -> Option<String> {
    for kind in kinds {
        let best = images
            .iter()
            .filter(|image| image.kind == *kind && image.season.is_none() && !image.local.is_empty())
            .max_by(|a, b| a.score.unwrap_or(0.0).total_cmp(&b.score.unwrap_or(0.0)));
        if let Some(best) = best {
            return Some(best.local.clone());
        }
    }
    None
}

fn date(value: Option<chrono::NaiveDate>) -> Value {
    value.map(|d| Value::String(d.format("%Y-%m-%d").to_string())).unwrap_or(Value::Null)
}

fn full_date(text: Option<&str>) -> Value {
    match text {
        Some(text) if chrono::NaiveDate::parse_from_str(text, "%Y-%m-%d").is_ok() => {
            Value::String(text.to_string())
        }
        _ => Value::Null,
    }
}

fn summary_movie(movie: &Movie, full: Title) -> Summary {
    Summary {
        kind: Kind::Movie,
        ids: movie.ids.clone(),
        title: movie.title.clone(),
        year: movie.year,
        poster: picture(&movie.images, &[ImageKind::Poster]),
        backdrop: picture(&movie.images, &[ImageKind::Fanart]),
        genres: movie.genres.clone(),
        language: movie.original_language.clone(),
        keywords: movie.keywords.clone(),
        parts: Vec::new(),
        full,
    }
}

fn summary_series(series: &Series, full: Title) -> Summary {
    let mut parts: Vec<Part> = series
        .seasons
        .iter()
        .map(|season| {
            let aired = series.episodes.iter().filter(|e| e.season == season.number).count() as i32;
            Part {
                kind: "season",
                number: Some(season.number),
                foreign_id: None,
                name: season.title.clone().unwrap_or_else(|| {
                    if season.number == 0 { "Specials".into() } else { format!("Season {}", season.number) }
                }),
                expected: season.episode_count.unwrap_or(aired).max(aired),
            }
        })
        .collect();
    parts.sort_by_key(|p| p.number);
    Summary {
        kind: Kind::Series,
        ids: series.ids.clone(),
        title: series.title.clone(),
        year: series.year,
        poster: picture(&series.images, &[ImageKind::Poster]),
        backdrop: picture(&series.images, &[ImageKind::Fanart]),
        genres: series.genres.clone(),
        language: series.original_language.clone(),
        keywords: series.keywords.clone(),
        parts,
        full,
    }
}

fn summary_artist(artist: &Artist, full: Title) -> Summary {
    Summary {
        kind: Kind::Music,
        ids: artist.ids.clone(),
        title: artist.name.clone(),
        year: artist.begin.as_deref().and_then(|b| b.get(..4)).and_then(|y| y.parse().ok()),
        poster: picture(&artist.images, &[ImageKind::Poster, ImageKind::Thumb, ImageKind::Cover]),
        backdrop: picture(&artist.images, &[ImageKind::Fanart]),
        genres: artist.genres.clone(),
        language: None,
        keywords: Vec::new(),
        parts: artist
            .albums
            .iter()
            .filter_map(|album| {
                Some(Part {
                    kind: "album",
                    number: None,
                    foreign_id: Some(album.ids.get("musicbrainz")?.clone()),
                    name: album.title.clone(),
                    expected: 1,
                })
            })
            .collect(),
        full,
    }
}

/// Whether a series is anime: listed as such, or animation first made in Japanese.
pub(crate) fn is_anime(summary: &Summary) -> bool {
    let named = |list: &[String], name: &str| list.iter().any(|item| item.eq_ignore_ascii_case(name));
    let japanese = summary
        .language
        .as_deref()
        .is_some_and(|l| ["ja", "jpn"].iter().any(|code| l.eq_ignore_ascii_case(code)));
    named(&summary.keywords, "anime")
        || named(&summary.genres, "anime")
        || (japanese && named(&summary.genres, "animation"))
}

/// The scheme a media kind's library titles are known by first.
pub fn preferred_schemes(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Movie => &["tmdb", "imdb", "tvdb"],
        Kind::Series => &["tvdb", "tmdb", "imdb", "tvmaze"],
        Kind::Music => &["musicbrainz"],
    }
}

/// The providers an id can be of when a title is asked for.
fn sources(kind: Kind) -> &'static [&'static str] {
    match kind {
        Kind::Movie => &["tmdb", "imdb", "tvdb"],
        Kind::Series => &["tvdb", "tmdb", "imdb", "tvmaze", "tvrage"],
        Kind::Music => &["musicbrainz"],
    }
}

/// The source and id of a title as a caller gave them, when they fit where they are kept:
/// PostgreSQL answers a longer text with an internal error.
pub(crate) fn kept_id(source: &str, id: &str) -> Result<(String, String)> {
    Ok((
        mediarr_core::text::required("the source of an id", source, 40)?,
        mediarr_core::text::required("the id of a title", id, 190)?,
    ))
}

/// The provider ids are of when a request names none.
pub fn default_source(kind: Kind) -> &'static str {
    match kind {
        Kind::Movie | Kind::Series => "tmdb",
        Kind::Music => "musicbrainz",
    }
}

impl Users {
    /// The kind of metadata a media type has.
    pub(crate) fn kind_of(&self, media_type: &str) -> Result<Kind> {
        self.gateway()?
            .media_types()
            .iter()
            .find(|media| media.id == media_type)
            .map(|media| media.needs.kind)
            .ok_or_else(|| Error::invalid(format!("{media_type} is not a media type that can be requested")))
    }

    /// The media type of a kind: the first one there is.
    pub(crate) fn media_type_of(&self, kind: Kind) -> Option<String> {
        self.gateway()
            .ok()?
            .media_types()
            .iter()
            .find(|media| media.needs.kind == kind)
            .map(|media| media.id.clone())
    }

    /// A title read from the metadata gateway.
    pub(crate) async fn summary(&self, media_type: &str, source: &str, id: &str) -> Result<(Summary, bool)> {
        // Asked with an id of an unknown kind, the gateway would answer with whatever the
        // last provider it tried lacks, such as a key.
        let known = sources(self.kind_of(media_type)?);
        if !known.contains(&source) {
            return Err(Error::invalid(format!(
                "{source} is not a source of ids for {media_type}: name one of {}",
                known.join(", ")
            )));
        }
        let (title, freshness) = self.gateway()?.title(media_type, source, id, Mode::Normal).await?;
        let summary = match &title {
            Title::Movie(movie) => summary_movie(movie, title.clone()),
            Title::Series(series) => summary_series(series, title.clone()),
            Title::Artist(artist) => summary_artist(artist, title.clone()),
        };
        Ok((summary, freshness.stale))
    }
}

/// The library title made for a request.
pub fn new_title(
    media_type: &str,
    summary: &Summary,
    version: NewVersion,
    tags: Vec<i64>,
) -> Result<NewTitle> {
    let scheme = preferred_schemes(summary.kind)
        .iter()
        .find(|scheme| summary.ids.contains_key(**scheme))
        .ok_or_else(|| Error::invalid(format!("{} has no id the library can keep it by", summary.title)))?;
    let foreign_id = format!("{scheme}:{}", summary.ids[*scheme]);
    let mut data = json!({ "ids": summary.ids });
    let mut items = Vec::new();
    let overview;
    match &summary.full {
        Title::Movie(movie) => {
            overview = movie.overview.clone();
            data["studio"] =
                movie.studios.first().map(|s| Value::String(s.name.clone())).unwrap_or(Value::Null);
            data["runtime"] = movie.runtime.map(Value::from).unwrap_or(Value::Null);
            data["certification"] = movie
                .certifications
                .iter()
                .find(|c| c.country == "US")
                .or_else(|| movie.certifications.first())
                .map(|c| Value::String(c.rating.clone()))
                .unwrap_or(Value::Null);
            data["inCinemas"] = date(movie.in_cinemas);
            data["digitalRelease"] = date(movie.digital_release);
            data["physicalRelease"] = date(movie.physical_release);
        }
        Title::Series(series) => {
            overview = series.overview.clone();
            data["network"] =
                series.networks.first().map(|n| Value::String(n.name.clone())).unwrap_or(Value::Null);
            data["status"] = series.status.clone().map(Value::String).unwrap_or(Value::Null);
            data["firstAired"] = date(series.first_aired);
            data["runtime"] = series.runtime.map(Value::from).unwrap_or(Value::Null);
            for part in &summary.parts {
                let Some(number) = part.number else { continue };
                let children = series
                    .episodes
                    .iter()
                    .filter(|episode| episode.season == number)
                    .map(|episode| NewItem {
                        kind: "episode".into(),
                        number: Some(episode.number),
                        name: episode.title.clone().unwrap_or_else(|| format!("Episode {}", episode.number)),
                        foreign_id: None,
                        data: json!({
                            "airDate": date(episode.air_date),
                            "runtime": episode.runtime,
                            "absoluteNumber": episode.absolute_number,
                        }),
                        children: Vec::new(),
                    })
                    .collect();
                items.push(NewItem {
                    kind: "season".into(),
                    number: Some(number),
                    name: part.name.clone(),
                    foreign_id: None,
                    data: Value::Null,
                    children,
                });
            }
        }
        Title::Artist(artist) => {
            overview = artist.overview.clone();
            data["artistType"] = artist.kind.clone().map(Value::String).unwrap_or(Value::Null);
            data["disambiguation"] = artist.disambiguation.clone().map(Value::String).unwrap_or(Value::Null);
            data["status"] = Value::String(if artist.ended { "ended".into() } else { "continuing".into() });
            let mut seen = std::collections::HashSet::new();
            for album in &artist.albums {
                // Albums are kept by the bare id, which is what a refresh knows them by.
                let Some(mbid) = album.ids.get("musicbrainz").map(|id| id.trim().to_lowercase()) else {
                    continue;
                };
                if !seen.insert(mbid.clone()) {
                    continue;
                }
                items.push(NewItem {
                    kind: "album".into(),
                    number: None,
                    name: album.title.chars().take(500).collect(),
                    foreign_id: Some(mbid),
                    data: json!({
                        "albumType": album.kind,
                        "releaseDate": full_date(album.release_date.as_deref()),
                    }),
                    children: Vec::new(),
                });
            }
        }
    }
    strip_nulls(&mut data);
    for item in &mut items {
        strip_nulls(&mut item.data);
        for child in &mut item.children {
            strip_nulls(&mut child.data);
        }
    }
    Ok(NewTitle {
        media_type: media_type.to_string(),
        foreign_id,
        name: summary.title.chars().take(500).collect(),
        sort_name: None,
        year: summary.year.filter(|y| (1..=9999).contains(y)),
        overview: overview.map(|o| o.chars().take(20_000).collect()),
        data,
        items,
        versions: vec![version],
        tags,
        links: summary
            .ids
            .iter()
            .filter(|(scheme, id)| {
                !id.is_empty()
                    && matches!(
                        scheme.as_str(),
                        "tmdb" | "imdb" | "tvdb" | "musicbrainz" | "trakt" | "wikidata"
                    )
            })
            .map(|(scheme, id)| (scheme.clone(), id.clone()))
            .collect(),
    })
}

fn strip_nulls(value: &mut Value) {
    if let Value::Object(map) = value {
        map.retain(|_, v| !v.is_null());
    } else if value.is_null() {
        *value = Value::Object(Default::default());
    }
}
