//! What the writers know of a title: read from the title and the data stored with it, which
//! is what the media type's module keeps from the metadata providers. Every part is optional;
//! a title that has none of it still gets files with what it has.

use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use mediarr_core::media::library::Title;
use regex::Regex;
use serde_json::Value;

/// A rating on a scale of 0 to 10.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rating {
    pub value: f64,
    pub votes: i64,
}

/// A person's part in the title.
#[derive(Debug, Clone, PartialEq)]
pub struct Person {
    pub name: String,
    pub character: Option<String>,
    pub job: Option<String>,
    pub order: Option<i64>,
    pub headshot: Option<String>,
}

/// A picture of the title.
#[derive(Debug, Clone, PartialEq)]
pub struct Picture {
    /// `poster`, `fanart`, `banner`, `logo`, `clearart`, `thumb`, `disc`, `screenshot`...
    pub kind: String,
    pub url: String,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Translation {
    pub language: String,
    pub title: Option<String>,
    pub overview: Option<String>,
}

/// The title as the writers use it.
#[derive(Debug, Clone, PartialEq)]
pub struct Facts {
    pub id: i64,
    pub name: String,
    pub year: Option<i32>,
    pub original_title: Option<String>,
    pub original_language: Option<String>,
    pub overview: Option<String>,
    pub runtime: Option<i64>,
    pub genres: Vec<String>,
    pub studio: Option<String>,
    pub certification: Option<String>,
    pub status: Option<String>,
    pub tmdb_id: Option<String>,
    pub imdb_id: Option<String>,
    pub imdb: Option<Rating>,
    pub tmdb: Option<Rating>,
    pub rotten_tomatoes: Option<f64>,
    pub collection_title: Option<String>,
    pub collection_tmdb_id: Option<String>,
    /// `YYYY-MM-DD`.
    pub in_cinemas: Option<String>,
    /// The identifier of the trailer on YouTube.
    pub trailer: Option<String>,
    pub pictures: Vec<Picture>,
    pub people: Vec<Person>,
    pub translations: Vec<Translation>,
    /// The labels of the title's tags.
    pub tags: Vec<String>,
    pub added: DateTime<Utc>,
}

fn text(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) if !text.trim().is_empty() => Some(text.trim().to_string()),
        Value::Number(number) => Some(number.to_string()),
        _ => None,
    }
}

fn whole(value: Option<&Value>) -> Option<i64> {
    match value? {
        Value::Number(number) => number.as_i64().or_else(|| number.as_f64().map(|f| f.round() as i64)),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn float(value: Option<&Value>) -> Option<f64> {
    match value? {
        Value::Number(number) => number.as_f64(),
        Value::String(text) => text.trim().parse().ok(),
        _ => None,
    }
}

fn strings(value: Option<&Value>) -> Vec<String> {
    let Some(Value::Array(items)) = value else { return Vec::new() };
    items.iter().filter_map(|item| text(Some(item)).or_else(|| text(item.get("name")))).collect()
}

fn day(value: Option<&Value>) -> Option<String> {
    let text = text(value)?;
    let date: String = text.chars().take(10).collect();
    (date.len() == 10 && date.as_bytes()[4] == b'-' && date.as_bytes()[7] == b'-').then_some(date)
}

fn picture_kind(kind: &str) -> String {
    kind.to_ascii_lowercase()
}

fn pictures(value: Option<&Value>) -> Vec<Picture> {
    let Some(Value::Array(items)) = value else { return Vec::new() };
    items
        .iter()
        .filter_map(|item| {
            let url = text(item.get("url")).or_else(|| text(item.get("remoteUrl")))?;
            let kind = text(item.get("kind")).or_else(|| text(item.get("coverType")))?;
            Some(Picture { kind: picture_kind(&kind), url })
        })
        .collect()
}

fn rating_from(value: &Value) -> Option<Rating> {
    let value_of = float(value.get("value"))?;
    Some(Rating { value: value_of, votes: whole(value.get("votes")).unwrap_or(0) })
}

/// The rating of one source, whether ratings are kept as a list of `{source, value, votes}`
/// or as an object by source.
fn rating_of(ratings: Option<&Value>, sources: &[&str]) -> Option<Rating> {
    match ratings? {
        Value::Array(items) => items.iter().find_map(|item| {
            let source = text(item.get("source"))?.to_ascii_lowercase();
            sources.contains(&source.as_str()).then(|| rating_from(item)).flatten()
        }),
        Value::Object(map) => map
            .iter()
            .find(|(source, _)| sources.contains(&source.to_ascii_lowercase().as_str()))
            .and_then(|(_, item)| rating_from(item)),
        _ => None,
    }
}

fn certification(data: &Value) -> Option<String> {
    if let Some(one) = text(data.get("certification")) {
        return Some(one);
    }
    let Some(Value::Array(items)) = data.get("certifications") else { return None };
    let rating = |item: &Value| text(item.get("rating"));
    items
        .iter()
        .find(|item| text(item.get("country")).is_some_and(|c| c.eq_ignore_ascii_case("US")))
        .and_then(rating)
        .or_else(|| items.iter().find_map(rating))
}

fn id_of(ids: Option<&Value>, scheme: &str) -> Option<String> {
    text(ids?.get(scheme))
}

impl Facts {
    /// The facts of a title; `tags` are the labels of its tags.
    pub fn of(title: &Title, tags: Vec<String>) -> Self {
        let data = &title.data;
        let link = |source: &str| title.links.get(source).filter(|v| !v.trim().is_empty()).cloned();
        let tmdb_id = link("tmdb").or_else(|| text(data.get("tmdbId")));
        let imdb_id = link("imdb").or_else(|| text(data.get("imdbId")));
        let ratings = data.get("ratings");
        let collection = data.get("collection").filter(|c| c.is_object());
        let collection_title = collection
            .and_then(|c| text(c.get("title")).or_else(|| text(c.get("name"))))
            .or_else(|| text(data.get("collectionTitle")));
        let collection_tmdb_id = collection
            .and_then(|c| id_of(c.get("ids"), "tmdb").or_else(|| text(c.get("tmdbId"))))
            .or_else(|| text(data.get("collectionTmdbId")));
        let studio = text(data.get("studio")).or_else(|| strings(data.get("studios")).into_iter().next());
        let people = match data.get("credits") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| {
                    Some(Person {
                        name: text(item.get("name"))?,
                        character: text(item.get("character")),
                        job: text(item.get("job")),
                        order: whole(item.get("order")),
                        headshot: pictures(item.get("images"))
                            .into_iter()
                            .find(|p| p.kind == "headshot")
                            .map(|p| p.url),
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        let translations = match data.get("translations") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| {
                    Some(Translation {
                        language: text(item.get("language"))?,
                        title: text(item.get("title")),
                        overview: text(item.get("overview")),
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        Self {
            id: title.id,
            name: title.name.clone(),
            year: title.year,
            original_title: text(data.get("originalTitle")),
            original_language: text(data.get("originalLanguage")),
            overview: title
                .overview
                .clone()
                .filter(|o| !o.trim().is_empty())
                .or_else(|| text(data.get("overview"))),
            runtime: whole(data.get("runtime")),
            genres: strings(data.get("genres")),
            studio,
            certification: certification(data),
            status: text(data.get("status")),
            tmdb_id,
            imdb_id,
            imdb: rating_of(ratings, &["imdb"]),
            tmdb: rating_of(ratings, &["tmdb", "themoviedb"]),
            rotten_tomatoes: rating_of(ratings, &["rottentomatoes", "tomatometer"]).map(|r| r.value),
            collection_title,
            collection_tmdb_id,
            in_cinemas: day(data.get("inCinemas")),
            trailer: text(data.get("trailer")).or_else(|| text(data.get("youTubeTrailerId"))),
            pictures: pictures(data.get("images")),
            people,
            translations,
            tags,
            added: title.added_at,
        }
    }

    /// The first picture of a kind.
    pub fn picture(&self, kind: &str) -> Option<&Picture> {
        self.pictures.iter().find(|p| p.kind == kind)
    }

    pub fn pictures_of<'a>(&'a self, kind: &'a str) -> impl Iterator<Item = &'a Picture> {
        self.pictures.iter().filter(move |p| p.kind == kind)
    }

    /// The translation into `language` (an ISO 639 code, with a region when it has one): the
    /// one of exactly that language, else one of the same language in another region.
    pub fn translation(&self, language: &str) -> Option<&Translation> {
        let base = |code: &str| code.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
        let wanted = language.replace('_', "-");
        self.translations
            .iter()
            .find(|t| t.language.replace('_', "-").eq_ignore_ascii_case(&wanted))
            .or_else(|| self.translations.iter().find(|t| base(&t.language) == base(&wanted)))
    }
}

static PUNCTUATION: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"[^\w\s]").expect("a valid pattern"));
static ARTICLE: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"(?i)^(?:a|an|the)\s").expect("a valid pattern"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"\s{2,}").expect("a valid pattern"));

/// The title as sorting knows it: without punctuation and a leading article, lower case
/// (upstream's `NormalizeTitle`).
pub fn sort_title(name: &str) -> String {
    let name = PUNCTUATION.replace_all(name, "");
    let name = ARTICLE.replace(&name, "");
    SPACES.replace_all(&name, " ").trim().to_lowercase()
}
