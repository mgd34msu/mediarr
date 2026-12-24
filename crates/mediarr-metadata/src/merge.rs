//! How the answers of several providers about one title become one answer.
//!
//! The providers of a media type are asked in the order of its settings. The first that
//! knows the title is the primary source: everything it says stands. Each later provider
//! that knows the title too only adds to it, by these rules:
//!
//! - a single value (a title, an overview, a date, a runtime, a status) is taken from a
//!   later provider only where every earlier one left it empty;
//! - a list (genres, alternate titles, translations, release dates, certifications, studios
//!   and networks, credits, links, seasons, episodes, albums) is taken whole from the first
//!   provider that has any entry in it. Lists of different providers are not mixed, because
//!   they count and name things differently;
//! - identifiers are the exception: every provider's identifiers are kept, and where two
//!   disagree about a scheme the earlier one stands;
//! - ratings are kept side by side, one per source;
//! - pictures are added to the end, without the ones already there;
//! - seasons and episodes that both providers have, by season number and by season and
//!   episode number, have their empty values filled the same way. An episode only a later
//!   provider has is not added: it may be the same episode under another number. The exact
//!   time of airing is taken only for an episode both have on about the same day, and the
//!   specials of TVmaze, which it does not number, are told by their day and title;
//! - `sources` names the providers that contributed, the primary one first.

use crate::model::{Album, Artist, Episode, Ids, Image, Movie, Rating, Season, Series};
use crate::providers::tvmaze;

fn fill<T>(into: &mut Option<T>, from: Option<T>) {
    if into.is_none() {
        *into = from;
    }
}

fn fill_list<T>(into: &mut Vec<T>, from: Vec<T>) {
    if into.is_empty() {
        *into = from;
    }
}

fn union(into: &mut Ids, from: Ids) {
    for (scheme, id) in from {
        into.entry(scheme).or_insert(id);
    }
}

fn ratings(into: &mut Vec<Rating>, from: Vec<Rating>) {
    for rating in from {
        if into.iter().all(|known| known.source != rating.source) {
            into.push(rating);
        }
    }
}

fn images(into: &mut Vec<Image>, from: Vec<Image>) {
    for image in from {
        if into.iter().all(|known| known.url != image.url) {
            into.push(image);
        }
    }
}

fn sources(into: &mut Vec<String>, from: Vec<String>) {
    for source in from {
        if !into.contains(&source) {
            into.push(source);
        }
    }
}

pub fn movie(into: &mut Movie, from: Movie) {
    union(&mut into.ids, from.ids);
    fill(&mut into.original_title, from.original_title);
    fill(&mut into.original_language, from.original_language);
    fill(&mut into.overview, from.overview);
    fill(&mut into.tagline, from.tagline);
    fill(&mut into.year, from.year);
    fill(&mut into.status, from.status);
    fill(&mut into.runtime, from.runtime);
    fill(&mut into.in_cinemas, from.in_cinemas);
    fill(&mut into.digital_release, from.digital_release);
    fill(&mut into.physical_release, from.physical_release);
    fill_list(&mut into.release_dates, from.release_dates);
    fill_list(&mut into.certifications, from.certifications);
    fill_list(&mut into.genres, from.genres);
    fill_list(&mut into.keywords, from.keywords);
    fill_list(&mut into.studios, from.studios);
    ratings(&mut into.ratings, from.ratings);
    fill(&mut into.popularity, from.popularity);
    fill(&mut into.website, from.website);
    fill(&mut into.trailer, from.trailer);
    fill_list(&mut into.alternate_titles, from.alternate_titles);
    fill_list(&mut into.translations, from.translations);
    images(&mut into.images, from.images);
    fill(&mut into.collection, from.collection);
    fill_list(&mut into.credits, from.credits);
    fill_list(&mut into.recommendations, from.recommendations);
    sources(&mut into.sources, from.sources);
}

fn season(into: &mut Season, from: Season) {
    union(&mut into.ids, from.ids);
    fill(&mut into.title, from.title);
    fill(&mut into.overview, from.overview);
    fill(&mut into.air_date, from.air_date);
    fill(&mut into.episode_count, from.episode_count);
    images(&mut into.images, from.images);
}

/// Whether an exact time of airing from another provider can be of this episode. Providers do
/// not number alike, so the same number can be another episode, aired on another day.
fn aired_together(episode: &Episode, other: &Episode) -> bool {
    let theirs = other.air_date.or_else(|| other.air_date_utc.map(|at| at.date_naive()));
    match (episode.air_date, theirs) {
        (Some(ours), Some(theirs)) => (ours - theirs).num_days().abs() <= 1,
        _ => true,
    }
}

/// The special among `episodes` that is `other`, for lists whose numbers of specials do not
/// agree: the one of the same day with the same title, or the only one of that day when the
/// day is also `alone` in the other list.
fn special<'a>(episodes: &'a mut [Episode], other: &Episode, alone: bool) -> Option<&'a mut Episode> {
    let day = other.air_date?;
    let title = |episode: &Episode| -> Option<String> {
        let title = episode.title.as_deref()?.chars().filter(|c| c.is_alphanumeric());
        Some(title.flat_map(char::to_lowercase).collect()).filter(|title: &String| !title.is_empty())
    };
    let named = title(other);
    let mut of_day: Vec<&mut Episode> =
        episodes.iter_mut().filter(|known| known.season == 0 && known.air_date == Some(day)).collect();
    let at = match of_day.iter().position(|known| named.is_some() && title(known) == named) {
        Some(at) => at,
        None if alone && of_day.len() == 1 => 0,
        None => return None,
    };
    Some(of_day.swap_remove(at))
}

fn episode(into: &mut Episode, from: Episode) {
    if aired_together(into, &from) {
        fill(&mut into.air_date_utc, from.air_date_utc);
    }
    union(&mut into.ids, from.ids);
    fill(&mut into.absolute_number, from.absolute_number);
    fill(&mut into.airs_after_season, from.airs_after_season);
    fill(&mut into.airs_before_season, from.airs_before_season);
    fill(&mut into.airs_before_episode, from.airs_before_episode);
    fill(&mut into.title, from.title);
    fill(&mut into.overview, from.overview);
    fill(&mut into.air_date, from.air_date);
    fill(&mut into.runtime, from.runtime);
    fill(&mut into.finale, from.finale);
    ratings(&mut into.ratings, from.ratings);
    images(&mut into.images, from.images);
}

pub fn series(into: &mut Series, from: Series) {
    union(&mut into.ids, from.ids);
    fill(&mut into.original_title, from.original_title);
    fill(&mut into.original_language, from.original_language);
    fill(&mut into.original_country, from.original_country);
    fill(&mut into.overview, from.overview);
    fill(&mut into.status, from.status);
    fill(&mut into.first_aired, from.first_aired);
    fill(&mut into.last_aired, from.last_aired);
    fill(&mut into.year, from.year);
    fill(&mut into.runtime, from.runtime);
    fill(&mut into.air_time, from.air_time);
    fill_list(&mut into.air_days, from.air_days);
    fill_list(&mut into.networks, from.networks);
    fill_list(&mut into.certifications, from.certifications);
    fill_list(&mut into.genres, from.genres);
    fill_list(&mut into.keywords, from.keywords);
    ratings(&mut into.ratings, from.ratings);
    fill(&mut into.popularity, from.popularity);
    fill(&mut into.website, from.website);
    fill_list(&mut into.alternate_titles, from.alternate_titles);
    fill_list(&mut into.translations, from.translations);
    images(&mut into.images, from.images);
    fill_list(&mut into.credits, from.credits);
    if into.seasons.is_empty() {
        into.seasons = from.seasons;
    } else {
        for other in from.seasons {
            if let Some(known) = into.seasons.iter_mut().find(|known| known.number == other.number) {
                season(known, other);
            }
        }
    }
    if into.episodes.is_empty() {
        into.episodes = from.episodes;
    } else {
        // Specials that TVmaze numbered itself, on either side, are not matched by number.
        let counted =
            [&into.sources, &from.sources].iter().any(|s| s.first().is_some_and(|id| id == tvmaze::ID));
        let days: Vec<_> = from.episodes.iter().filter(|e| e.season == 0).map(|e| e.air_date).collect();
        for other in from.episodes {
            let known = if counted && other.season == 0 {
                let alone = days.iter().filter(|day| **day == other.air_date).count() == 1;
                special(&mut into.episodes, &other, alone)
            } else {
                into.episodes
                    .iter_mut()
                    .find(|known| known.season == other.season && known.number == other.number)
            };
            if let Some(known) = known {
                episode(known, other);
            }
        }
    }
    sources(&mut into.sources, from.sources);
}

pub fn album(into: &mut Album, from: Album) {
    union(&mut into.ids, from.ids);
    fill(&mut into.disambiguation, from.disambiguation);
    fill(&mut into.kind, from.kind);
    fill_list(&mut into.secondary_types, from.secondary_types);
    fill(&mut into.release_date, from.release_date);
    fill(&mut into.overview, from.overview);
    fill_list(&mut into.genres, from.genres);
    ratings(&mut into.ratings, from.ratings);
    fill_list(&mut into.links, from.links);
    images(&mut into.images, from.images);
    fill_list(&mut into.artists, from.artists);
    fill_list(&mut into.releases, from.releases);
    sources(&mut into.sources, from.sources);
}

pub fn artist(into: &mut Artist, from: Artist) {
    union(&mut into.ids, from.ids);
    fill(&mut into.sort_name, from.sort_name);
    fill(&mut into.disambiguation, from.disambiguation);
    fill(&mut into.kind, from.kind);
    fill(&mut into.gender, from.gender);
    fill(&mut into.country, from.country);
    fill(&mut into.area, from.area);
    fill(&mut into.begin, from.begin);
    fill(&mut into.end, from.end);
    fill(&mut into.overview, from.overview);
    fill_list(&mut into.genres, from.genres);
    ratings(&mut into.ratings, from.ratings);
    fill_list(&mut into.aliases, from.aliases);
    fill_list(&mut into.links, from.links);
    images(&mut into.images, from.images);
    fill_list(&mut into.albums, from.albums);
    sources(&mut into.sources, from.sources);
}
