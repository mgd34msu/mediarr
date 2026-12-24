//! What a movie keeps of its metadata: the title's data, its identifiers and how names are
//! built from it (upstream's `MovieMetadata`).

use std::collections::BTreeMap;

use chrono::{DateTime, NaiveDate, Utc};
use mediarr_core::Core;
use mediarr_core::entity::title;
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::sea_query::extension::{postgres, sqlite};
use mediarr_db::sea_orm::{ColumnTrait, DbBackend, EntityTrait, QueryFilter, QueryOrder, QuerySelect};
use mediarr_metadata::model::{CreditKind, Freshness, ImageKind, Movie, Outcome, Translation};
use mediarr_releases::language::Language;
use mediarr_releases::naming::{NamingTitle, NamingTranslation};
use serde_json::{Value, json};

/// Most cast and crew members kept with a movie.
const CREDITS_KEPT: usize = 40;

/// One field of a title's data, as the database reads it out of the JSON.
fn field(core: &Core, key: &str) -> Expr {
    let data = Expr::col(title::Column::Data);
    match core.db().db_backend() {
        DbBackend::Postgres => postgres::PgExpr::cast_json_field(data, key),
        _ => sqlite::SqliteExpr::cast_json_field(data, key),
    }
}

/// A text or object field of the data of every film that has it, by film. Nothing else of the
/// films is loaded, which matters in a large library.
pub(crate) async fn field_of_all(core: &Core, key: &str) -> mediarr_core::Result<Vec<(i64, String)>> {
    use mediarr_db::sea_orm::sea_query::ExprTrait;
    Ok(title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .column_as(field(core, key), "value")
        .filter(title::Column::MediaType.eq(crate::MEDIA_TYPE))
        .filter(field(core, key).is_not_null())
        .into_tuple()
        .all(core.db().conn())
        .await?)
}

/// The films whose status is this one, in the order of their names, without their data.
pub(crate) async fn with_status(core: &Core, status: &str) -> mediarr_core::Result<Vec<(i64, String)>> {
    use mediarr_db::sea_orm::sea_query::ExprTrait;
    Ok(title::Entity::find()
        .select_only()
        .column(title::Column::Id)
        .column(title::Column::Name)
        .filter(title::Column::MediaType.eq(crate::MEDIA_TYPE))
        .filter(field(core, "status").eq(status))
        .order_by_asc(title::Column::SortKey)
        .into_tuple()
        .all(core.db().conn())
        .await?)
}

fn image_kind(kind: ImageKind) -> &'static str {
    match kind {
        ImageKind::Poster => "poster",
        ImageKind::Fanart => "fanart",
        ImageKind::Banner => "banner",
        ImageKind::Logo => "clearlogo",
        ImageKind::Clearart => "clearart",
        ImageKind::Thumb => "thumb",
        ImageKind::Disc => "disc",
        ImageKind::Headshot => "headshot",
        ImageKind::Screenshot => "screenshot",
        ImageKind::Cover => "cover",
        ImageKind::Other => "other",
    }
}

fn day(date: Option<NaiveDate>) -> Value {
    date.map(|d| Value::String(d.format("%Y-%m-%d").to_string())).unwrap_or(Value::Null)
}

/// Whether a rating is given by critics or by users (upstream's `RatingType`): Metacritic and
/// Rotten Tomatoes' score are critics', the others users'.
fn rating_type(source: &str) -> &'static str {
    let source = source.to_ascii_lowercase();
    if source.contains("metacritic") || source.contains("rottentomatoes") || source.contains("rotten") {
        "critic"
    } else {
        "user"
    }
}

/// Upstream's `MovieStatusType`, from what the provider says and the dates.
pub fn status_of(movie: &Movie) -> &'static str {
    let today = Utc::now().date_naive();
    let provider = movie.status.as_deref().unwrap_or("").to_ascii_lowercase();
    let out = [movie.digital_release, movie.physical_release].into_iter().flatten().any(|d| d <= today);
    if out
        || (provider == "released"
            && movie.in_cinemas.is_some_and(|d| d + chrono::Duration::days(90) <= today))
    {
        return "released";
    }
    if movie.in_cinemas.is_some_and(|d| d <= today) {
        return "inCinemas";
    }
    if provider == "rumored"
        || provider == "planned"
        || (movie.in_cinemas.is_none() && movie.digital_release.is_none())
    {
        return "tba";
    }
    "announced"
}

/// The certification of the film in the chosen country (the United States unless the movie
/// settings say otherwise, as upstream).
pub fn certification_of(movie: &Movie, country: &str) -> Option<String> {
    movie
        .certifications
        .iter()
        .find(|c| c.country.eq_ignore_ascii_case(country))
        .or_else(|| movie.certifications.iter().find(|c| c.country.eq_ignore_ascii_case("US")))
        .or_else(|| movie.certifications.first())
        .map(|c| c.rating.clone())
        .filter(|r| !r.is_empty())
}

/// The language name the library keeps for an ISO 639-1 code (`en` is `English`).
pub fn language_name(code: &str) -> Option<String> {
    let language = match code.to_ascii_lowercase().as_str() {
        // TheTVDB's codes for Cantonese and for the Chinese of Taiwan.
        "yue" | "zhtw" => Some(Language::CHINESE),
        code => Language::by_code(code),
    };
    language.map(|l| l.name().to_string())
}

/// The language a film was made in, by its code. A language the library does not know counts as
/// English, as upstream has it: without any, a profile that wants the original language refuses
/// every release that names one.
fn original_language(code: &str) -> Option<String> {
    let code = code.trim();
    (!code.is_empty()).then(|| language_name(code).unwrap_or_else(|| "English".into()))
}

/// The title data of a movie, every field the descriptor declares and what the rest of the
/// application reads (images, ratings, collection, credits).
pub fn title_data(movie: &Movie, country: &str) -> Value {
    let tmdb = movie.ids.get("tmdb").and_then(|v| v.parse::<i64>().ok());
    let ratings: serde_json::Map<String, Value> = movie
        .ratings
        .iter()
        .map(|r| {
            (r.source.clone(), json!({ "value": r.value, "votes": r.votes, "type": rating_type(&r.source) }))
        })
        .collect();
    let images: Vec<Value> = movie
        .images
        .iter()
        .filter(|i| i.season.is_none())
        .map(
            |i| json!({ "kind": image_kind(i.kind), "url": i.url, "local": i.local, "language": i.language }),
        )
        .collect();
    let mut credits: Vec<Value> = movie
        .credits
        .iter()
        .filter(|c| c.kind == CreditKind::Cast)
        .take(CREDITS_KEPT)
        .map(|c| {
            json!({
                "kind": "cast",
                "name": c.name,
                "character": c.character,
                "order": c.order,
                "tmdbId": c.ids.get("tmdb"),
                "image": c.images.iter().find(|i| i.kind == ImageKind::Headshot).map(|i| i.url.clone()),
            })
        })
        .collect();
    credits.extend(
        movie
            .credits
            .iter()
            .filter(|c| c.kind == CreditKind::Crew)
            .filter(|c| {
                matches!(
                    c.job.as_deref(),
                    Some(
                        "Director"
                            | "Screenplay"
                            | "Writer"
                            | "Producer"
                            | "Original Music Composer"
                            | "Director of Photography"
                    )
                )
            })
            .take(CREDITS_KEPT)
            .map(|c| {
                json!({
                    "kind": "crew",
                    "name": c.name,
                    "job": c.job,
                    "department": c.department,
                    "tmdbId": c.ids.get("tmdb"),
                    "image": c.images.iter().find(|i| i.kind == ImageKind::Headshot).map(|i| i.url.clone()),
                })
            }),
    );
    json!({
        "tmdbId": tmdb,
        "imdbId": movie.ids.get("imdb"),
        "originalTitle": movie.original_title,
        "originalLanguage": movie.original_language.as_deref().and_then(original_language),
        "originalLanguageCode": movie.original_language,
        "tagline": movie.tagline,
        "status": status_of(movie),
        "runtime": movie.runtime.unwrap_or(0),
        "certification": certification_of(movie, country),
        "inCinemas": day(movie.in_cinemas),
        "digitalRelease": day(movie.digital_release),
        "physicalRelease": day(movie.physical_release),
        "genres": movie.genres,
        "keywords": movie.keywords,
        "studio": movie.studios.first().map(|s| s.name.clone()),
        "studios": movie.studios.iter().map(|s| s.name.clone()).collect::<Vec<_>>(),
        "ratings": ratings,
        "popularity": movie.popularity,
        "website": movie.website,
        "youTubeTrailerId": movie.trailer,
        "images": images,
        "collection": movie.collection.as_ref().map(|c| json!({
            "tmdbId": c.ids.get("tmdb").and_then(|v| v.parse::<i64>().ok()),
            "title": c.title,
            "images": c.images.iter().map(|i| json!({ "kind": image_kind(i.kind), "url": i.url })).collect::<Vec<_>>(),
        })),
        "providerTitle": movie.title,
        "alternateTitles": movie.alternate_titles.iter().map(|a| json!({ "title": a.title, "country": a.country, "language": a.language, "sourceType": "tmdb" })).collect::<Vec<_>>(),
        "translations": movie.translations.iter().filter(|t| t.title.is_some()).map(|t| json!({ "language": t.language, "region": t.region, "title": t.title })).collect::<Vec<_>>(),
        "credits": credits,
        "recommendations": movie.recommendations.iter().filter_map(|r| r.get("tmdb").and_then(|v| v.parse::<i64>().ok())).collect::<Vec<_>>(),
        "sources": movie.sources,
    })
}

/// TMDB's translation of a film into a language, given by its code, with a region when a variant
/// of it is meant (`pt-BR`): the one into that variant, else the first into the language.
fn translation_into<'a>(movie: &'a Movie, language: &str) -> Option<&'a Translation> {
    let (base, region) = match language.split_once('-') {
        // TMDB has the Spanish of Latin America as that of Mexico.
        Some((base, "419")) => (base, Some("MX")),
        Some((base, region)) => (base, Some(region)),
        None => (language, None),
    };
    let into = || movie.translations.iter().filter(|t| t.language.eq_ignore_ascii_case(base));
    let of_region =
        |t: &&Translation| t.region.as_deref().zip(region).is_some_and(|(a, b)| a.eq_ignore_ascii_case(b));
    into().find(of_region).or_else(|| into().next())
}

/// The title and overview of a film in the language its information is shown in (upstream's
/// `MovieInfoLanguage`): TMDB's translation when it has one, the English ones when not.
pub fn shown_in(movie: &Movie, language: &str) -> (String, Option<String>) {
    if language.is_empty() || language == "en" {
        return (movie.title.clone(), movie.overview.clone());
    }
    let translation = translation_into(movie, language);
    let title = translation
        .and_then(|t| t.title.clone())
        .filter(|t| !t.trim().is_empty())
        .unwrap_or_else(|| movie.title.clone());
    let overview = translation
        .and_then(|t| t.overview.clone())
        .filter(|o| !o.trim().is_empty())
        .or_else(|| movie.overview.clone());
    (title, overview)
}

/// Where an alternate title comes from (upstream's `SourceType`): `tmdb`, `user` when given by
/// hand, `indexer` when learned from a release of the film that was grabbed and imported.
fn alternate_source(entry: &Value) -> &str {
    entry.get("sourceType").and_then(Value::as_str).unwrap_or("tmdb")
}

/// Carries the alternate titles that are the library's own (given by hand, learned from
/// releases) from the stored data into data read again from TMDB.
pub fn keep_own_alternates(new_data: &mut Value, old_data: &Value) {
    let Some(old) = old_data.get("alternateTitles").and_then(Value::as_array) else { return };
    let own: Vec<Value> =
        old.iter().filter(|a| matches!(alternate_source(a), "user" | "indexer")).cloned().collect();
    if own.is_empty() {
        return;
    }
    if let Some(list) = new_data.get_mut("alternateTitles").and_then(Value::as_array_mut) {
        for entry in own {
            let title = entry.get("title").and_then(Value::as_str).unwrap_or_default().to_lowercase();
            if !list
                .iter()
                .any(|a| a.get("title").and_then(Value::as_str).is_some_and(|t| t.to_lowercase() == title))
            {
                list.push(entry);
            }
        }
    } else {
        new_data["alternateTitles"] = Value::Array(own);
    }
}

/// Replaces the alternate titles given by hand with these.
pub fn set_user_alternates(data: &mut Value, names: &[String]) {
    let mut list: Vec<Value> = data
        .get("alternateTitles")
        .and_then(Value::as_array)
        .map(|l| l.iter().filter(|a| alternate_source(a) != "user").cloned().collect())
        .unwrap_or_default();
    for name in names {
        list.push(json!({ "title": name, "country": null, "language": null, "sourceType": "user" }));
    }
    data["alternateTitles"] = Value::Array(list);
}

/// The most names learned from releases a film keeps.
const INDEXER_NAMES: usize = 20;

/// Adds a name the indexers use for the film, learned from a release of it that was grabbed and
/// imported, unless it goes by that name already (`known` holds its names as the parser
/// normalises them). Whether it was added.
pub fn add_indexer_alternate(
    data: &mut Value,
    name: &str,
    known: &[String],
    normalise: impl Fn(&str) -> String,
) -> bool {
    let name = name.trim();
    let wanted = normalise(name);
    if name.is_empty() || wanted.is_empty() || known.contains(&wanted) {
        return false;
    }
    let mut list = data.get("alternateTitles").and_then(Value::as_array).cloned().unwrap_or_default();
    if list.iter().filter(|a| alternate_source(a) == "indexer").count() >= INDEXER_NAMES {
        return false;
    }
    list.push(json!({ "title": name, "country": null, "language": null, "sourceType": "indexer" }));
    data["alternateTitles"] = Value::Array(list);
    true
}

/// Where the data of a title says when it was last read from its providers.
pub const LAST_SYNC: &str = "lastInfoSync";

/// The value of [`LAST_SYNC`] for what has just been read.
pub fn synced_now() -> Value {
    json!(Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true))
}

/// When the data of a title was last read from its providers, if that is recorded.
pub fn last_sync(data: &Value) -> Option<DateTime<Utc>> {
    let raw = data.get(LAST_SYNC)?.as_str()?;
    DateTime::parse_from_rfc3339(raw).ok().map(|d| d.with_timezone(&Utc))
}

/// Whether no source failed to answer. One that was not asked, or does not know the film, has
/// answered as far as it ever will.
pub fn all_answered(freshness: &Freshness) -> bool {
    !freshness
        .sources
        .iter()
        .any(|r| matches!(r.outcome, Outcome::Unreachable | Outcome::RateLimited | Outcome::KeyRejected))
}

/// Keeps the identifiers the library had and an answer lacks because a source did not answer:
/// without them media servers and requests no longer know the title until the next refresh.
pub fn keep_identifiers(
    links: &mut BTreeMap<String, String>,
    old_links: &BTreeMap<String, String>,
    data: &mut Value,
    old_data: &Value,
) {
    for (scheme, id) in old_links {
        links.entry(scheme.clone()).or_insert_with(|| id.clone());
    }
    for key in ["tmdbId", "imdbId"] {
        if data.get(key).is_none_or(Value::is_null)
            && let Some(old) = old_data.get(key).filter(|v| !v.is_null())
        {
            data[key] = old.clone();
        }
    }
}

/// The identifiers a movie is linked to its providers by.
pub fn links_of(movie: &Movie) -> BTreeMap<String, String> {
    movie
        .ids
        .iter()
        .filter(|(k, v)| {
            !v.is_empty() && matches!(k.as_str(), "tmdb" | "imdb" | "tvdb" | "trakt" | "wikidata")
        })
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect()
}

/// The foreign id a movie is stored under: its TMDB id, as upstream keys movies.
pub fn foreign_id(movie: &Movie) -> Option<String> {
    movie.ids.get("tmdb").map(|id| format!("tmdb:{id}"))
}

fn text(data: &Value, key: &str) -> Option<String> {
    data.get(key).and_then(Value::as_str).map(str::to_string).filter(|s| !s.is_empty())
}

/// The movie as names are built from it.
pub fn naming_title(title: &Title) -> NamingTitle {
    let data = &title.data;
    NamingTitle {
        // Names keep the English title whatever language the information is shown in.
        title: text(data, "providerTitle").unwrap_or_else(|| title.name.clone()),
        year: title.year.unwrap_or(0),
        original_title: text(data, "originalTitle"),
        translations: data
            .get("translations")
            .and_then(Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|t| {
                        Some(NamingTranslation {
                            language: t.get("language")?.as_str()?.to_string(),
                            region: t.get("region").and_then(Value::as_str).map(str::to_string),
                            title: t.get("title")?.as_str()?.to_string(),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default(),
        certification: text(data, "certification"),
        collection: data
            .get("collection")
            .and_then(|c| c.get("title"))
            .and_then(Value::as_str)
            .map(str::to_string),
        imdb_id: title.links.get("imdb").cloned().or_else(|| text(data, "imdbId")),
        tmdb_id: title
            .links
            .get("tmdb")
            .and_then(|v| v.parse().ok())
            .or_else(|| data.get("tmdbId").and_then(Value::as_i64).and_then(|v| i32::try_from(v).ok()))
            .unwrap_or(0),
        genres: data
            .get("genres")
            .and_then(Value::as_array)
            .map(|g| g.iter().filter_map(Value::as_str).map(str::to_string).collect())
            .unwrap_or_default(),
        ..Default::default()
    }
}

/// The names a movie goes by, for telling which movie a file or release is of.
pub fn names_of(title: &Title) -> Vec<String> {
    let mut names = vec![title.name.clone()];
    names.extend(text(&title.data, "providerTitle").filter(|t| *t != title.name));
    names.extend(text(&title.data, "originalTitle"));
    if let Some(list) = title.data.get("alternateTitles").and_then(Value::as_array) {
        names.extend(list.iter().filter_map(|a| {
            a.as_str()
                .map(str::to_string)
                .or_else(|| a.get("title").and_then(Value::as_str).map(str::to_string))
        }));
    }
    if let Some(list) = title.data.get("translations").and_then(Value::as_array) {
        names.extend(list.iter().filter_map(|t| t.get("title").and_then(Value::as_str).map(str::to_string)));
    }
    names
}

/// The TMDB id of a movie in the library.
pub fn tmdb_id(detail: &TitleDetail) -> Option<i64> {
    detail
        .title
        .links
        .get("tmdb")
        .and_then(|v| v.parse().ok())
        .or_else(|| detail.title.data.get("tmdbId").and_then(Value::as_i64))
}
