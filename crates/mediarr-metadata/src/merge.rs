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
//!   provider has is not added: it may be the same episode under another number;
//! - `sources` names the providers that contributed, the primary one first.

use crate::model::{Album, Artist, Episode, Ids, Image, Movie, Rating, Season, Series};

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

fn episode(into: &mut Episode, from: Episode) {
    union(&mut into.ids, from.ids);
    fill(&mut into.absolute_number, from.absolute_number);
    fill(&mut into.airs_after_season, from.airs_after_season);
    fill(&mut into.airs_before_season, from.airs_before_season);
    fill(&mut into.airs_before_episode, from.airs_before_episode);
    fill(&mut into.title, from.title);
    fill(&mut into.overview, from.overview);
    fill(&mut into.air_date, from.air_date);
    fill(&mut into.air_date_utc, from.air_date_utc);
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
        for other in from.episodes {
            let same = |known: &&mut Episode| known.season == other.season && known.number == other.number;
            if let Some(known) = into.episodes.iter_mut().find(same) {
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ImageKind, id};

    fn episode_of(season: i32, number: i32, title: Option<&str>) -> Episode {
        Episode { season, number, title: title.map(str::to_string), ..Episode::default() }
    }

    #[test]
    fn a_later_provider_only_fills_what_the_primary_left_empty() {
        let mut first = Movie {
            ids: Ids::from([
                ("tmdb".to_string(), "603".to_string()),
                ("imdb".to_string(), "tt0133093".to_string()),
            ]),
            title: "The Matrix".into(),
            overview: Some("From the first provider.".into()),
            genres: vec!["Action".into()],
            ratings: vec![Rating::new("tmdb", 8.2, Some(100))],
            images: vec![Image::new(ImageKind::Poster, "https://a.example/p.jpg", "tmdb")],
            sources: vec!["tmdb".into()],
            ..Movie::default()
        };
        let second = Movie {
            ids: Ids::from([
                ("tvdb".to_string(), "169".to_string()),
                ("imdb".to_string(), "tt9999999".to_string()),
            ]),
            title: "Matrix".into(),
            overview: Some("From the second provider.".into()),
            tagline: Some("Free your mind.".into()),
            runtime: Some(136),
            genres: vec!["Science Fiction".into(), "Adventure".into()],
            keywords: vec!["simulation".into()],
            ratings: vec![Rating::new("tvdb", 7.9, None), Rating::new("tmdb", 1.0, None)],
            images: vec![
                Image::new(ImageKind::Poster, "https://a.example/p.jpg", "tvdb"),
                Image::new(ImageKind::Fanart, "https://b.example/f.jpg", "tvdb"),
            ],
            sources: vec!["tvdb".into()],
            ..Movie::default()
        };
        movie(&mut first, second);

        assert_eq!(first.title, "The Matrix");
        assert_eq!(first.overview.as_deref(), Some("From the first provider."));
        assert_eq!((first.tagline.as_deref(), first.runtime), (Some("Free your mind."), Some(136)));
        // A list with entries is not mixed with another provider's; an empty one is taken whole.
        assert_eq!(first.genres, ["Action"]);
        assert_eq!(first.keywords, ["simulation"]);
        // Identifiers are united, and the earlier provider wins a disagreement.
        assert_eq!(first.ids.get("tvdb").map(String::as_str), Some("169"));
        assert_eq!(first.ids.get("imdb").map(String::as_str), Some("tt0133093"));
        let rated: Vec<(&str, f64)> = first.ratings.iter().map(|r| (r.source.as_str(), r.value)).collect();
        assert_eq!(rated, [("tmdb", 8.2), ("tvdb", 7.9)]);
        let pictures: Vec<&str> = first.images.iter().map(|i| i.url.as_str()).collect();
        assert_eq!(pictures, ["https://a.example/p.jpg", "https://b.example/f.jpg"]);
        assert_eq!(first.sources, ["tmdb", "tvdb"]);
    }

    #[test]
    fn episodes_are_matched_by_number_and_never_added_from_a_later_provider() {
        let mut first = Series {
            title: "Show".into(),
            seasons: vec![Season { number: 1, ..Season::default() }],
            episodes: vec![episode_of(1, 1, Some("Pilot")), episode_of(1, 2, None)],
            ..Series::default()
        };
        let mut second_one = episode_of(1, 1, Some("Another name"));
        second_one.absolute_number = Some(1);
        second_one.ids = id("tmdb", 11);
        let second = Series {
            title: "Show".into(),
            seasons: vec![
                Season { number: 1, title: Some("Season One".into()), ..Season::default() },
                Season { number: 2, ..Season::default() },
            ],
            episodes: vec![second_one, episode_of(1, 2, Some("Second")), episode_of(1, 3, Some("Third"))],
            ..Series::default()
        };
        series(&mut first, second);

        assert_eq!(first.seasons.len(), 1);
        assert_eq!(first.seasons[0].title.as_deref(), Some("Season One"));
        let told: Vec<(i32, Option<&str>)> =
            first.episodes.iter().map(|e| (e.number, e.title.as_deref())).collect();
        assert_eq!(told, [(1, Some("Pilot")), (2, Some("Second"))]);
        assert_eq!(first.episodes[0].absolute_number, Some(1));
        assert_eq!(first.episodes[0].ids.get("tmdb").map(String::as_str), Some("11"));

        // A primary without episodes takes the later provider's list whole.
        let mut bare = Series { title: "Show".into(), ..Series::default() };
        series(
            &mut bare,
            Series { episodes: vec![episode_of(1, 1, None), episode_of(1, 2, None)], ..Series::default() },
        );
        assert_eq!(bare.episodes.len(), 2);
    }

    #[test]
    fn music_is_merged_by_the_same_rules() {
        let mut first =
            Artist { name: "Portishead".into(), genres: vec!["trip hop".into()], ..Artist::default() };
        let second = Artist {
            name: "Other".into(),
            country: Some("GB".into()),
            genres: vec!["electronic".into()],
            albums: vec![Album { title: "Third".into(), ..Album::default() }],
            sources: vec!["second".into()],
            ..Artist::default()
        };
        artist(&mut first, second);
        assert_eq!((first.name.as_str(), first.country.as_deref()), ("Portishead", Some("GB")));
        assert_eq!((first.genres.len(), first.albums.len()), (1, 1));

        let mut record = Album { title: "Third".into(), ..Album::default() };
        album(
            &mut record,
            Album { kind: Some("Album".into()), release_date: Some("2008".into()), ..Album::default() },
        );
        assert_eq!((record.kind.as_deref(), record.release_date.as_deref()), (Some("Album"), Some("2008")));
    }
}
