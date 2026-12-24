//! What the writers know of a title: read from the title and the data stored with it, which
//! is what the media type's module keeps from the metadata providers. Every part is optional;
//! a title that has none of it still gets files with what it has.

use std::collections::{HashMap, HashSet};
use std::sync::LazyLock;

use chrono::{DateTime, Utc};
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, Title};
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
    /// The ISO 639 code of the original language, else its name.
    pub original_language: Option<String>,
    pub overview: Option<String>,
    pub runtime: Option<i64>,
    pub genres: Vec<String>,
    pub studio: Option<String>,
    pub certification: Option<String>,
    pub status: Option<String>,
    pub tmdb_id: Option<String>,
    pub imdb_id: Option<String>,
    pub tvdb_id: Option<String>,
    pub tvmaze_id: Option<String>,
    /// The MusicBrainz id of an artist.
    pub musicbrainz_id: Option<String>,
    /// The rating of the first source that has one, for writers that keep a single rating.
    pub rating: Option<Rating>,
    pub imdb: Option<Rating>,
    pub tmdb: Option<Rating>,
    pub rotten_tomatoes: Option<f64>,
    pub collection_title: Option<String>,
    pub collection_tmdb_id: Option<String>,
    /// `YYYY-MM-DD`.
    pub in_cinemas: Option<String>,
    /// The day a series first aired, `YYYY-MM-DD`.
    pub first_aired: Option<String>,
    /// The day a series last aired, `YYYY-MM-DD`.
    pub last_aired: Option<String>,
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

/// The code of a language, with the region it is of when that is known: `pt-BR`.
pub(crate) fn with_region(language: String, region: Option<String>) -> String {
    match region {
        Some(region) => format!("{language}-{region}"),
        None => language,
    }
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

/// The first rating that has votes, of whichever source.
fn first_rating(ratings: Option<&Value>) -> Option<Rating> {
    match ratings? {
        // One rating of its own (an artist's, an album's).
        single @ Value::Object(map) if map.contains_key("value") => {
            rating_from(single).filter(|r| r.votes > 0)
        }
        Value::Array(items) => items.iter().filter_map(rating_from).find(|r| r.votes > 0),
        Value::Object(map) => map.values().filter_map(rating_from).find(|r| r.votes > 0),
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
        let studio = text(data.get("studio"))
            .or_else(|| strings(data.get("studios")).into_iter().next())
            .or_else(|| text(data.get("network")));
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
                            .map(|p| p.url)
                            .or_else(|| text(item.get("image"))),
                    })
                })
                .collect(),
            _ => Vec::new(),
        };
        let translations = match data.get("translations") {
            Some(Value::Array(items)) => items
                .iter()
                .filter_map(|item| {
                    let language = text(item.get("language"))?;
                    Some(Translation {
                        language: with_region(language, text(item.get("region"))),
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
            // The code, which is how translations are told apart; the name where there is none.
            original_language: text(data.get("originalLanguageCode"))
                .or_else(|| text(data.get("originalLanguage"))),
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
            tvdb_id: link("tvdb").or_else(|| text(data.get("tvdbId"))),
            tvmaze_id: link("tvmaze").or_else(|| text(data.get("tvMazeId"))),
            musicbrainz_id: link("musicbrainz").or_else(|| text(data.get("mbId"))),
            rating: first_rating(ratings),
            imdb: rating_of(ratings, &["imdb"]),
            tmdb: rating_of(ratings, &["tmdb", "themoviedb"]),
            rotten_tomatoes: rating_of(ratings, &["rottentomatoes", "tomatometer"]).map(|r| r.value),
            collection_title,
            collection_tmdb_id,
            in_cinemas: day(data.get("inCinemas")),
            first_aired: day(data.get("firstAired")),
            last_aired: day(data.get("lastAired")),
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
    /// one of exactly that language, else that of the country the language is named after
    /// (`pt` alone stands for the Portuguese of Portugal), else the first of the same language.
    pub fn translation(&self, language: &str) -> Option<&Translation> {
        let base = |code: &str| code.split(['-', '_']).next().unwrap_or_default().to_ascii_lowercase();
        // TMDB has the Spanish of Latin America as that of Mexico.
        let wanted = if language == "es-419" { "es-MX".into() } else { language.replace('_', "-") };
        let language = base(&wanted);
        let into = |code: &str| {
            self.translations.iter().find(|t| t.language.replace('_', "-").eq_ignore_ascii_case(code))
        };
        into(&wanted)
            .or_else(|| into(&format!("{language}-{language}")))
            .or_else(|| self.translations.iter().find(|t| base(&t.language) == language))
    }
}

/// One item of a title that a media file holds (an episode), as the writers use it.
#[derive(Debug, Clone, PartialEq)]
pub struct ItemFacts {
    pub id: i64,
    /// The number of the item it belongs to (the season).
    pub parent_number: i32,
    pub number: i32,
    pub name: String,
    /// `YYYY-MM-DD`.
    pub air_date: Option<String>,
    pub overview: Option<String>,
    pub screenshot: Option<String>,
    pub rating: Option<Rating>,
    pub tvdb_id: Option<String>,
    pub airs_after_season: Option<i64>,
    pub airs_before_season: Option<i64>,
    pub airs_before_episode: Option<i64>,
}

/// An item that holds others (a season), as the writers use it.
#[derive(Debug, Clone, PartialEq)]
pub struct GroupFacts {
    pub id: i64,
    pub number: i32,
    pub name: String,
    /// `YYYY-MM-DD`: when an album came out.
    pub release_date: Option<String>,
    pub rating: Option<Rating>,
    /// The MusicBrainz id of an album (its release group).
    pub musicbrainz_id: Option<String>,
    /// The MusicBrainz id of the release of an album its files are of.
    pub release_id: Option<String>,
    /// The label of that release.
    pub label: Option<String>,
    pub pictures: Vec<Picture>,
    /// The folder below the version's folder its media files are in, when they are in one.
    pub folder: Option<String>,
}

/// The items of a title that has them, by the media files that hold them.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Contents {
    /// The items each media file holds, in order.
    pub by_file: HashMap<i64, Vec<ItemFacts>>,
    pub groups: Vec<GroupFacts>,
}

impl Contents {
    /// What the media files of a version hold, from the items of its title.
    pub fn of(items: &[Item], media: &[MediaFile]) -> Self {
        let by_id: HashMap<i64, &Item> = items.iter().map(|item| (item.id, item)).collect();
        let parent_number =
            |item: &Item| item.parent_id.and_then(|p| by_id.get(&p)).and_then(|p| p.number).unwrap_or(0);
        let facts_of = |item: &Item| {
            let data = &item.data;
            ItemFacts {
                id: item.id,
                parent_number: parent_number(item),
                number: item.number.unwrap_or(0),
                name: item.name.clone(),
                air_date: day(data.get("airDate")),
                overview: text(data.get("overview")),
                screenshot: pictures(data.get("images"))
                    .into_iter()
                    .find(|p| p.kind == "screenshot")
                    .map(|p| p.url),
                rating: first_rating(data.get("ratings")),
                tvdb_id: text(data.get("tvdbId")),
                airs_after_season: whole(data.get("airsAfterSeason")),
                airs_before_season: whole(data.get("airsBeforeSeason")),
                airs_before_episode: whole(data.get("airsBeforeEpisode")),
            }
        };
        let mut by_file = HashMap::new();
        let mut folders: HashMap<i64, String> = HashMap::new();
        for file in media {
            let mut held: Vec<ItemFacts> = file
                .item_ids
                .iter()
                .filter_map(|id| by_id.get(id))
                .filter(|item| item.parent_id.is_some())
                .map(|item| facts_of(item))
                .collect();
            held.sort_by_key(|item| (item.parent_number, item.number));
            let directory =
                file.relative_path.rfind('/').map(|slash| file.relative_path[..slash].to_string());
            for item in file.item_ids.iter().filter_map(|id| by_id.get(id)) {
                let Some(directory) = &directory else { continue };
                // Every item above the one the file holds (a season; an album's release and the
                // album) is in the folder all of its files share.
                let mut above = item.parent_id;
                while let Some(parent) = above {
                    folders
                        .entry(parent)
                        .and_modify(|shared| *shared = common_folder(shared, directory))
                        .or_insert_with(|| directory.clone());
                    above = by_id.get(&parent).and_then(|p| p.parent_id);
                }
            }
            if !held.is_empty() {
                by_file.insert(file.id, held);
            }
        }
        // An artist can have tens of thousands of tracks, so nothing below looks through all items
        // for each of them.
        let mut below: HashMap<i64, Vec<&Item>> = HashMap::new();
        for item in items {
            if let Some(parent) = item.parent_id {
                below.entry(parent).or_default().push(item);
            }
        }
        let held_items: HashSet<i64> = media.iter().flat_map(|f| f.item_ids.iter().copied()).collect();
        let mut groups: Vec<GroupFacts> = items
            .iter()
            .filter(|item| item.parent_id.is_none())
            .filter_map(|item| Some((item, below.get(&item.id)?)))
            .map(|(item, children)| {
                // The release whose tracks files hold, else the first (an album's).
                let held = |child: &&&Item| {
                    below
                        .get(&child.id)
                        .is_some_and(|tracks| tracks.iter().any(|t| held_items.contains(&t.id)))
                };
                let release = children.iter().find(held).or(children.first()).filter(|c| c.kind == "release");
                let label = release.and_then(|r| match r.data.get("labels") {
                    Some(Value::Array(labels)) => {
                        labels.iter().find_map(|l| text(Some(l)).or_else(|| text(l.get("name"))))
                    }
                    _ => None,
                });
                GroupFacts {
                    id: item.id,
                    number: item.number.unwrap_or(0),
                    name: item.name.clone(),
                    release_date: day(item.data.get("releaseDate")),
                    rating: first_rating(item.data.get("ratings")),
                    musicbrainz_id: musicbrainz(item.foreign_id.as_deref()),
                    release_id: release.and_then(|r| musicbrainz(r.foreign_id.as_deref())),
                    label,
                    pictures: pictures(item.data.get("images")),
                    folder: folders.get(&item.id).cloned(),
                }
            })
            .collect();
        groups.sort_by_key(|group| group.number);
        Self { by_file, groups }
    }

    pub fn of_file(&self, file_id: i64) -> &[ItemFacts] {
        self.by_file.get(&file_id).map(Vec::as_slice).unwrap_or_default()
    }
}

/// The folder two folders share, relative to the version's folder.
fn common_folder(a: &str, b: &str) -> String {
    a.split('/').zip(b.split('/')).take_while(|(x, y)| x == y).map(|(x, _)| x).collect::<Vec<_>>().join("/")
}

/// The MusicBrainz id of a stored foreign id (`musicbrainz:<id>`).
fn musicbrainz(foreign: Option<&str>) -> Option<String> {
    let id = foreign?.strip_prefix("musicbrainz:").unwrap_or(foreign?);
    (!id.trim().is_empty()).then(|| id.to_string())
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
