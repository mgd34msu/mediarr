//! The anime list: which AniDB anime is which series or film elsewhere, and how its episodes
//! are numbered there. Without a key.
//!
//! One file, `anime-list.xml` of the Anime-Lists project, read from
//! `raw.githubusercontent.com`. It is fetched once a day at most and asked for again with its
//! `ETag`, so an unchanged list costs one small request. GitHub publishes no limit for these
//! files; one request a second is what we allow ourselves.

use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};

use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{AnimeEntry, AnimeEpisodeMap, AnimeSeasonMap};
use crate::needs::Kind;
use crate::provider::{AnimeMappings, Host, Info, Provider};

const LIST: &str = "https://raw.githubusercontent.com/Anime-Lists/anime-lists/master/anime-list.xml";
const ID: &str = "animelists";

static INFO: Info = Info {
    id: ID,
    name: "Anime-Lists",
    website: "https://github.com/Anime-Lists/anime-lists",
    kinds: &[Kind::Series, Kind::Movie],
    hosts: &[Host::api("raw.githubusercontent.com", "/Anime-Lists/anime-lists")],
    credentials: &[],
    limit: Limit::new(1, Duration::from_secs(1), "chosen here: GitHub publishes no limit for raw files"),
    asks_for_contact: false,
};

/// The list as last read, with the time its text was fetched: it is taken apart once for
/// every new text, not once for every question.
/// The entries of the list, and when the text they were read from was fetched.
type Read = (DateTime<Utc>, Arc<Vec<AnimeEntry>>);

#[derive(Debug, Default)]
pub struct AnimeLists {
    read: Mutex<Option<Read>>,
}

fn numbers<T: std::str::FromStr>(written: Option<&str>) -> Vec<T> {
    written.into_iter().flat_map(|w| w.split(',')).filter_map(|part| part.trim().parse().ok()).collect()
}

/// `;1-1;2-2;3-4+5;11-0;`: AniDB episode, then the episodes it corresponds to; 0 is none.
fn episodes(written: &str) -> Vec<AnimeEpisodeMap> {
    written
        .split(';')
        .filter_map(|pair| {
            let (anidb, others) = pair.trim().split_once('-')?;
            Some(AnimeEpisodeMap {
                anidb: anidb.trim().parse().ok()?,
                others: others.split('+').filter_map(|n| n.trim().parse().ok()).filter(|n| *n != 0).collect(),
            })
        })
        .collect()
}

/// Takes the list apart. Entries without an AniDB identifier are not entries.
pub fn parse(xml: &str) -> Result<Vec<AnimeEntry>> {
    let document = roxmltree::Document::parse(xml)
        .map_err(|error| Error::unexpected(INFO.name, format!("the list is not well-formed XML: {error}")))?;
    let mut out = Vec::new();
    for anime in document.root_element().children().filter(|node| node.has_tag_name("anime")) {
        let Some(anidb) = anime.attribute("anidbid").and_then(|id| id.trim().parse::<i64>().ok()) else {
            continue;
        };
        let tvdb = anime.attribute("tvdbid").map(str::trim).filter(|id| !id.is_empty());
        let season = anime.attribute("defaulttvdbseason").map(str::trim);
        let number = |name: &str| anime.attribute(name).and_then(|value| value.trim().parse::<i32>().ok());
        let mut entry = AnimeEntry {
            anidb,
            name: anime
                .children()
                .find(|node| node.has_tag_name("name"))
                .and_then(|node| node.text())
                .map(|name| name.trim().to_string())
                .filter(|name| !name.is_empty()),
            tvdb: tvdb.and_then(|id| id.parse().ok()),
            tvdb_kind: tvdb.filter(|id| id.parse::<i64>().is_err() && *id != "unknown").map(str::to_string),
            tvdb_season: season.and_then(|s| s.parse().ok()),
            absolute: season == Some("a"),
            episode_offset: number("episodeoffset").unwrap_or(0),
            tmdb_series: anime.attribute("tmdbtv").and_then(|id| id.trim().parse().ok()),
            tmdb_season: number("tmdbseason"),
            tmdb_offset: number("tmdboffset").unwrap_or(0),
            tmdb_movies: numbers(anime.attribute("tmdbid")),
            imdb: anime
                .attribute("imdbid")
                .into_iter()
                .flat_map(|ids| ids.split(','))
                .map(str::trim)
                .filter(|id| id.starts_with("tt"))
                .map(str::to_string)
                .collect(),
            mappings: Vec::new(),
        };
        let lists = anime.children().filter(|node| node.has_tag_name("mapping-list"));
        for mapping in lists.flat_map(|list| list.children()).filter(|node| node.has_tag_name("mapping")) {
            let number =
                |name: &str| mapping.attribute(name).and_then(|value| value.trim().parse::<i32>().ok());
            let Some(anidb_season) = number("anidbseason") else { continue };
            entry.mappings.push(AnimeSeasonMap {
                anidb_season,
                tvdb_season: number("tvdbseason"),
                tmdb_season: number("tmdbseason"),
                start: number("start"),
                end: number("end"),
                offset: number("offset"),
                episodes: episodes(mapping.text().unwrap_or_default()),
            });
        }
        out.push(entry);
    }
    Ok(out)
}

impl AnimeLists {
    async fn list(&self, session: &Session) -> Result<Arc<Vec<AnimeEntry>>> {
        let fetched = session.text(Class::AnimeList, Ask::at(LIST)?.accept("*/*")).await?;
        let known = self.read.lock().unwrap_or_else(|e| e.into_inner()).clone();
        if let Some((at, list)) = known
            && at == fetched.fetched_at
        {
            return Ok(list);
        }
        let list = Arc::new(parse(&fetched.body)?);
        *self.read.lock().unwrap_or_else(|e| e.into_inner()) = Some((fetched.fetched_at, list.clone()));
        Ok(list)
    }
}

#[async_trait::async_trait]
impl Provider for AnimeLists {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn test(&self, session: &Session) -> Result<String> {
        Ok(format!("the anime list has {} entries", self.list(session).await?.len()))
    }

    fn anime_mappings(&self) -> Option<&dyn AnimeMappings> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl AnimeMappings for AnimeLists {
    fn anime_schemes(&self) -> &'static [&'static str] {
        &["anidb", "tvdb", "tmdb", "imdb"]
    }

    async fn anime(&self, session: &Session, scheme: &str, id: &str) -> Result<Vec<AnimeEntry>> {
        let id = id.trim();
        let number = id.parse::<i64>().ok();
        let matches: fn(&AnimeEntry, &str, Option<i64>) -> bool = match scheme {
            "anidb" => |entry, _, number| Some(entry.anidb) == number,
            "tvdb" => |entry, _, number| number.is_some() && entry.tvdb == number,
            "tmdb" => |entry, _, number| {
                number.is_some_and(|n| entry.tmdb_series == Some(n) || entry.tmdb_movies.contains(&n))
            },
            "imdb" => |entry, id, _| entry.imdb.iter().any(|known| known == id),
            other => {
                return Err(Error::invalid(format!("the anime list has no {other} identifiers")));
            }
        };
        let list = self.list(session).await?;
        Ok(list.iter().filter(|entry| matches(entry, id, number)).cloned().collect())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_form_an_entry_takes_is_read() {
        let list = parse(
            r#"<?xml version="1.0" encoding="utf-8"?>
            <anime-list>
              <anime anidbid="9541" tvdbid="267440" defaulttvdbseason="1" tmdbtv="1429" tmdbseason="1">
                <name>Shingeki no Kyojin</name>
                <mapping-list>
                  <mapping anidbseason="0" tvdbseason="0">;1-1;7-8;11-0;12-3+4;</mapping>
                  <mapping anidbseason="1" tvdbseason="2" start="14" end="25" offset="-13"/>
                </mapping-list>
              </anime>
              <anime anidbid="14444" tvdbid="267440" defaulttvdbseason="3" episodeoffset="12" tmdbtv="1429" tmdbseason="3" tmdboffset="12">
                <name>Shingeki no Kyojin (2019)</name>
              </anime>
              <anime anidbid="15585" tvdbid="movie" tmdbid="711683,42" imdbid="tt12439268,tt0000001">
                <name>Gekijouban Bem</name>
              </anime>
              <anime anidbid="69" tvdbid="81797" defaulttvdbseason="a"><name>One Piece</name></anime>
              <anime anidbid="7" tvdbid="unknown" imdbid="unknown"><name> </name></anime>
              <anime tvdbid="1"><name>No AniDB identifier</name></anime>
            </anime-list>"#,
        )
        .unwrap();
        assert_eq!(list.len(), 5);
        let first = &list[0];
        assert_eq!(
            (first.anidb, first.tvdb, first.tvdb_season, first.absolute),
            (9541, Some(267440), Some(1), false)
        );
        assert_eq!((first.tmdb_series, first.tmdb_season), (Some(1429), Some(1)));
        assert_eq!(first.name.as_deref(), Some("Shingeki no Kyojin"));
        assert_eq!(first.mappings.len(), 2);
        let specials = &first.mappings[0];
        assert_eq!((specials.anidb_season, specials.tvdb_season), (0, Some(0)));
        let pairs: Vec<(i32, Vec<i32>)> =
            specials.episodes.iter().map(|e| (e.anidb, e.others.clone())).collect();
        assert_eq!(pairs, [(1, vec![1]), (7, vec![8]), (11, vec![]), (12, vec![3, 4])]);
        let ranged = &first.mappings[1];
        assert_eq!((ranged.start, ranged.end, ranged.offset), (Some(14), Some(25), Some(-13)));
        assert!(ranged.episodes.is_empty());

        assert_eq!((list[1].episode_offset, list[1].tmdb_offset), (12, 12));
        let film = &list[2];
        assert_eq!((film.tvdb, film.tvdb_kind.as_deref()), (None, Some("movie")));
        assert_eq!(film.tmdb_movies, [711683, 42]);
        assert_eq!(film.imdb, ["tt12439268", "tt0000001"]);
        assert!(list[3].absolute && list[3].tvdb_season.is_none());
        assert_eq!(
            (list[4].tvdb_kind.as_deref(), list[4].name.as_deref(), list[4].imdb.len()),
            (None, None, 0)
        );
    }

    #[test]
    fn text_that_is_not_xml_is_an_error_that_names_the_list() {
        let error = parse("<anime-list><anime").unwrap_err();
        assert!(matches!(&error, Error::Unexpected { provider, .. } if provider == "Anime-Lists"), "{error}");
    }
}
