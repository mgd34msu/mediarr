//! TMDB's lists for browsing: trending, popular, upcoming and top rated titles, the discover
//! endpoint by genre, studio, network, keyword, language and streaming service, the
//! recommendations and similar titles of a title, people, collections, and the catalogs
//! (genres, languages, regions, certifications, streaming services) the lists are chosen by.

use serde_json::Value;

use super::{API, ID, LANGUAGE, picture, pictures};
use crate::cache::Class;
use crate::discover::{
    CollectionDetail, DiscoverCatalog, DiscoverCompany, DiscoverHit, DiscoverKeyword, DiscoverList,
    DiscoverMedia, DiscoverOption, DiscoverPage, DiscoverQuery, PersonCredit, PersonDetail,
};
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::model::{ImageKind, id};
use crate::provider::Discovery;
use crate::providers::{each, float, int, number_id, small, text, year_of};

/// TMDB serves at most this many pages of any list.
const MAX_PAGE: u32 = 500;

fn segment(kind: DiscoverMedia) -> Result<&'static str> {
    match kind {
        DiscoverMedia::Movie => Ok("movie"),
        DiscoverMedia::Series => Ok("tv"),
        other => Err(Error::invalid(format!("a list of {other:?} titles cannot be asked for"))),
    }
}

fn kind_of(name: Option<&str>, fallback: Option<DiscoverMedia>) -> Option<DiscoverMedia> {
    match name {
        Some("movie") => Some(DiscoverMedia::Movie),
        Some("tv") => Some(DiscoverMedia::Series),
        Some("person") => Some(DiscoverMedia::Person),
        Some("collection") => Some(DiscoverMedia::Collection),
        Some(_) => None,
        None => fallback,
    }
}

/// One entry of a TMDB list, of the kind it says it is or else of `fallback`. One that TMDB
/// marks as adult is none unless `adult` says that those are wanted: only some of its lists
/// leave them out on their own.
pub(super) fn hit(entry: &Value, fallback: Option<DiscoverMedia>, adult: bool) -> Option<DiscoverHit> {
    if !adult && entry["adult"].as_bool() == Some(true) {
        return None;
    }
    let media = kind_of(text(entry, "media_type").as_deref(), fallback)?;
    let number = int(entry, "id")?;
    let (title, original, date) = match media {
        DiscoverMedia::Movie => ("title", "original_title", text(entry, "release_date")),
        DiscoverMedia::Series => ("name", "original_name", text(entry, "first_air_date")),
        DiscoverMedia::Person | DiscoverMedia::Collection | DiscoverMedia::Artist => {
            ("name", "original_name", None)
        }
    };
    let mut images = pictures(&Value::Null, text(entry, "poster_path"), text(entry, "backdrop_path"));
    images.extend(picture(ImageKind::Headshot, text(entry, "profile_path")));
    Some(DiscoverHit {
        media,
        source: ID.into(),
        ids: id(ID, number),
        title: text(entry, title).or_else(|| text(entry, "title"))?,
        original_title: text(entry, original),
        original_language: text(entry, "original_language"),
        year: year_of(date.as_deref()),
        date,
        overview: text(entry, "overview"),
        genre_ids: each(entry, "genre_ids").filter_map(Value::as_i64).collect(),
        vote_average: float(entry, "vote_average"),
        vote_count: int(entry, "vote_count"),
        popularity: float(entry, "popularity"),
        images,
        known_for_department: text(entry, "known_for_department"),
        known_for: each(entry, "known_for").filter_map(|known| hit(known, None, adult)).collect(),
    })
}

fn page_of(found: &Value, fallback: Option<DiscoverMedia>, adult: bool) -> DiscoverPage {
    DiscoverPage {
        page: int(found, "page").and_then(|p| u32::try_from(p).ok()).unwrap_or(1),
        total_pages: int(found, "total_pages").and_then(|p| u32::try_from(p).ok()).unwrap_or(0).min(MAX_PAGE),
        total_results: int(found, "total_results").and_then(|p| u64::try_from(p).ok()).unwrap_or(0),
        results: each(found, "results").filter_map(|entry| hit(entry, fallback, adult)).collect(),
    }
}

fn day_after(days: i64) -> String {
    (chrono::Utc::now().date_naive() + chrono::Duration::days(days)).format("%Y-%m-%d").to_string()
}

fn localized(ask: Ask, query: &DiscoverQuery) -> Ask {
    let ask = ask.query("language", query.language.as_deref().unwrap_or(LANGUAGE));
    match &query.region {
        Some(region) => ask.query("region", region),
        None => ask,
    }
}

/// The request for one page of a list.
fn list_ask(query: &DiscoverQuery, adult: &str) -> Result<(Ask, Option<DiscoverMedia>)> {
    let page = query.page.clamp(1, MAX_PAGE).to_string();
    let kind = query.kind;
    let languages = query.original_language.as_deref().map(str::trim).filter(|codes| !codes.is_empty());
    let discover = |kind: DiscoverMedia| -> Result<Ask> {
        let ask = Ask::get(API, &["discover", segment(kind)?])?
            .query("include_adult", adult)
            .query("sort_by", "popularity.desc");
        // A list of one language names its own.
        Ok(match languages {
            Some(codes) if !matches!(query.list, DiscoverList::Language { .. }) => {
                ask.query("with_original_language", codes)
            }
            _ => ask,
        })
    };
    let need = |kind: Option<DiscoverMedia>| -> Result<DiscoverMedia> {
        kind.ok_or_else(|| Error::invalid("this list is of films or of series: say which"))
    };
    let ask = match &query.list {
        DiscoverList::Trending { week } => {
            let window = if *week { "week" } else { "day" };
            let of = match kind {
                Some(kind) => segment(kind)?,
                None => "all",
            };
            Ask::get(API, &["trending", of, window])?
        }
        // TMDB's list of popular titles cannot be limited by language; the same list made of
        // all titles can.
        DiscoverList::Popular if languages.is_some() => discover(need(kind)?)?,
        DiscoverList::Popular => Ask::get(API, &[segment(need(kind)?)?, "popular"])?,
        DiscoverList::TopRated => Ask::get(API, &[segment(need(kind)?)?, "top_rated"])?,
        DiscoverList::NowPlaying => match need(kind)? {
            DiscoverMedia::Movie => Ask::get(API, &["movie", "now_playing"])?,
            _ => Ask::get(API, &["tv", "on_the_air"])?,
        },
        DiscoverList::Upcoming => match need(kind)? {
            // Upcoming films, from tomorrow on, by when they come out in cinemas.
            DiscoverMedia::Movie => discover(DiscoverMedia::Movie)?
                .query("primary_release_date.gte", &day_after(1))
                .query("with_release_type", "2|3"),
            _ => discover(DiscoverMedia::Series)?.query("first_air_date.gte", &day_after(1)),
        },
        DiscoverList::Genre { id } => discover(need(kind)?)?.query("with_genres", &id.to_string()),
        DiscoverList::Studio { id } => {
            discover(DiscoverMedia::Movie)?.query("with_companies", &id.to_string())
        }
        DiscoverList::Network { id } => {
            discover(DiscoverMedia::Series)?.query("with_networks", &id.to_string())
        }
        DiscoverList::Keyword { id } => discover(need(kind)?)?.query("with_keywords", &id.to_string()),
        DiscoverList::Language { code } => {
            let code = code.trim().to_ascii_lowercase();
            if code.len() != 2 || !code.bytes().all(|b| b.is_ascii_lowercase()) {
                return Err(Error::invalid(format!("{code:?} is not a two-letter language code")));
            }
            discover(need(kind)?)?.query("with_original_language", &code)
        }
        DiscoverList::WatchProvider { id, region } => discover(need(kind)?)?
            .query("with_watch_providers", &id.to_string())
            .query("watch_region", &region.trim().to_ascii_uppercase()),
        DiscoverList::Recommendations { id } => {
            Ask::get(API, &[segment(need(kind)?)?, &number_id("TMDB", id)?, "recommendations"])?
        }
        DiscoverList::Similar { id } => {
            Ask::get(API, &[segment(need(kind)?)?, &number_id("TMDB", id)?, "similar"])?
        }
        DiscoverList::Search { term } => {
            let term = term.trim();
            if term.is_empty() {
                return Err(Error::invalid("a search needs at least one word"));
            }
            let of = match kind {
                Some(kind) => segment(kind)?,
                None => "multi",
            };
            Ask::get(API, &["search", of])?.query("query", term).query("include_adult", adult)
        }
    };
    Ok((localized(ask.query("page", &page), query), kind))
}

fn option(entry: &Value, id_field: &str, name_field: &str) -> Option<DiscoverOption> {
    let id = text(entry, id_field).or_else(|| int(entry, id_field).map(|n| n.to_string()))?;
    Some(DiscoverOption {
        id,
        name: text(entry, name_field).or_else(|| text(entry, "english_name"))?,
        english_name: text(entry, "english_name"),
        images: picture(ImageKind::Logo, text(entry, "logo_path")).into_iter().collect(),
    })
}

fn credit(entry: &Value, adult: bool) -> Option<PersonCredit> {
    Some(PersonCredit {
        title: hit(entry, None, adult)?,
        character: text(entry, "character"),
        job: text(entry, "job"),
        department: text(entry, "department"),
        episode_count: small(entry, "episode_count"),
    })
}

#[async_trait::async_trait]
impl Discovery for super::Tmdb {
    async fn list(&self, session: &Session, query: &DiscoverQuery) -> Result<DiscoverPage> {
        let (ask, kind) = list_ask(query, session.include_adult())?;
        let found = session.json(Class::Search, ask).await?;
        Ok(page_of(&found, kind, session.wants_adult()))
    }

    async fn catalog(
        &self,
        session: &Session,
        catalog: DiscoverCatalog,
        kind: DiscoverMedia,
        region: Option<&str>,
    ) -> Result<Vec<DiscoverOption>> {
        let kind_path = segment(kind)?;
        Ok(match catalog {
            DiscoverCatalog::Genres => {
                let ask = Ask::get(API, &["genre", kind_path, "list"])?.query("language", LANGUAGE);
                let found = session.json(Class::Details, ask).await?;
                each(&found, "genres").filter_map(|entry| option(entry, "id", "name")).collect()
            }
            DiscoverCatalog::Languages => {
                let found =
                    session.json(Class::Details, Ask::get(API, &["configuration", "languages"])?).await?;
                let mut out: Vec<DiscoverOption> = found
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| option(entry, "iso_639_1", "english_name"))
                    .collect();
                out.sort_by(|a, b| a.name.cmp(&b.name));
                out
            }
            DiscoverCatalog::Regions => {
                let found =
                    session.json(Class::Details, Ask::get(API, &["configuration", "countries"])?).await?;
                let mut out: Vec<DiscoverOption> = found
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|entry| option(entry, "iso_3166_1", "english_name"))
                    .collect();
                out.sort_by(|a, b| a.name.cmp(&b.name));
                out
            }
            DiscoverCatalog::Certifications => {
                let found = session
                    .json(Class::Details, Ask::get(API, &["certification", kind_path, "list"])?)
                    .await?;
                let wanted = region.unwrap_or("US").to_ascii_uppercase();
                let mut out: Vec<(i64, DiscoverOption)> = each(&found["certifications"], &wanted)
                    .filter_map(|entry| {
                        let name = text(entry, "certification")?;
                        Some((
                            int(entry, "order").unwrap_or(0),
                            DiscoverOption {
                                id: name.clone(),
                                name,
                                english_name: text(entry, "meaning"),
                                images: Vec::new(),
                            },
                        ))
                    })
                    .collect();
                out.sort_by_key(|(order, _)| *order);
                out.into_iter().map(|(_, option)| option).collect()
            }
            DiscoverCatalog::WatchProviders => {
                let mut ask = Ask::get(API, &["watch", "providers", kind_path])?.query("language", LANGUAGE);
                if let Some(region) = region {
                    ask = ask.query("watch_region", &region.to_ascii_uppercase());
                }
                let found = session.json(Class::Details, ask).await?;
                each(&found, "results")
                    .filter_map(|entry| option(entry, "provider_id", "provider_name"))
                    .collect()
            }
            DiscoverCatalog::WatchRegions => {
                let ask = Ask::get(API, &["watch", "providers", "regions"])?.query("language", LANGUAGE);
                let found = session.json(Class::Details, ask).await?;
                each(&found, "results")
                    .filter_map(|entry| option(entry, "iso_3166_1", "english_name"))
                    .collect()
            }
        })
    }

    async fn company(&self, session: &Session, network: bool, id: i64) -> Result<DiscoverCompany> {
        let what = if network { "network" } else { "company" };
        let found = session.json(Class::Details, Ask::get(API, &[what, &id.to_string()])?).await?;
        Ok(DiscoverCompany {
            id: int(&found, "id").unwrap_or(id),
            name: text(&found, "name")
                .ok_or_else(|| Error::unexpected("TMDB", format!("a {what} without a name")))?,
            description: text(&found, "description"),
            headquarters: text(&found, "headquarters"),
            homepage: text(&found, "homepage"),
            origin_country: text(&found, "origin_country"),
            images: picture(ImageKind::Logo, text(&found, "logo_path")).into_iter().collect(),
        })
    }

    async fn keyword(&self, session: &Session, id: i64) -> Result<DiscoverKeyword> {
        let found = session.json(Class::Details, Ask::get(API, &["keyword", &id.to_string()])?).await?;
        Ok(DiscoverKeyword {
            id: int(&found, "id").unwrap_or(id),
            name: text(&found, "name")
                .ok_or_else(|| Error::unexpected("TMDB", "a keyword without a name"))?,
        })
    }

    async fn search_named(
        &self,
        session: &Session,
        keywords: bool,
        term: &str,
        page: u32,
    ) -> Result<(Vec<DiscoverOption>, u32)> {
        let term = term.trim();
        if term.is_empty() {
            return Err(Error::invalid("a search needs at least one word"));
        }
        let what = if keywords { "keyword" } else { "company" };
        let ask = Ask::get(API, &["search", what])?
            .query("query", term)
            .query("page", &page.clamp(1, MAX_PAGE).to_string());
        let found = session.json(Class::Search, ask).await?;
        let pages = int(&found, "total_pages").and_then(|p| u32::try_from(p).ok()).unwrap_or(0);
        Ok((each(&found, "results").filter_map(|entry| option(entry, "id", "name")).collect(), pages))
    }

    async fn person(&self, session: &Session, id: &str) -> Result<PersonDetail> {
        let number = number_id("TMDB", id)?;
        let ask = Ask::get(API, &["person", &number])?
            .query("language", LANGUAGE)
            .query("append_to_response", "combined_credits,external_ids,images");
        let found = session.json(Class::Details, ask).await?;
        let mut ids = id_of(&number);
        for (theirs, ours) in [("imdb_id", "imdb"), ("wikidata_id", "wikidata")] {
            if let Some(value) = text(&found["external_ids"], theirs) {
                ids.insert(ours.into(), value);
            }
        }
        let mut images: Vec<_> =
            picture(ImageKind::Headshot, text(&found, "profile_path")).into_iter().collect();
        for entry in each(&found["images"], "profiles") {
            if let Some(image) = picture(ImageKind::Headshot, text(entry, "file_path"))
                && images.iter().all(|known| known.url != image.url)
            {
                images.push(image);
            }
        }
        let adult = session.wants_adult();
        Ok(PersonDetail {
            ids,
            name: text(&found, "name").ok_or_else(|| Error::unexpected("TMDB", "a person without a name"))?,
            biography: text(&found, "biography"),
            birthday: text(&found, "birthday"),
            deathday: text(&found, "deathday"),
            place_of_birth: text(&found, "place_of_birth"),
            known_for_department: text(&found, "known_for_department"),
            homepage: text(&found, "homepage"),
            also_known_as: each(&found, "also_known_as")
                .filter_map(|v| v.as_str().map(str::to_string))
                .collect(),
            popularity: float(&found, "popularity"),
            images,
            cast: each(&found["combined_credits"], "cast").filter_map(|c| credit(c, adult)).collect(),
            crew: each(&found["combined_credits"], "crew").filter_map(|c| credit(c, adult)).collect(),
        })
    }

    async fn collection(&self, session: &Session, id: &str) -> Result<CollectionDetail> {
        let number = number_id("TMDB", id)?;
        let ask = Ask::get(API, &["collection", &number])?.query("language", LANGUAGE);
        let found = session.json(Class::Details, ask).await?;
        let adult = session.wants_adult();
        let mut parts: Vec<DiscoverHit> =
            each(&found, "parts").filter_map(|entry| hit(entry, Some(DiscoverMedia::Movie), adult)).collect();
        parts.sort_by(|a, b| match (&a.date, &b.date) {
            (Some(a), Some(b)) => a.cmp(b),
            (Some(_), None) => std::cmp::Ordering::Less,
            (None, Some(_)) => std::cmp::Ordering::Greater,
            (None, None) => a.title.cmp(&b.title),
        });
        Ok(CollectionDetail {
            ids: id_of(&number),
            name: text(&found, "name")
                .ok_or_else(|| Error::unexpected("TMDB", "a collection without a name"))?,
            overview: text(&found, "overview"),
            images: pictures(&Value::Null, text(&found, "poster_path"), text(&found, "backdrop_path")),
            parts,
        })
    }
}

fn id_of(number: &str) -> crate::model::Ids {
    id(ID, number)
}
