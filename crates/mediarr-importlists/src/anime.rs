//! The ids the anime of AniList and MyAnimeList have at the providers a library is kept by.
//!
//! No metadata provider finds a title by its AniList or MyAnimeList id, and the names there
//! are mostly the Japanese ones in Latin letters. Upstream Sonarr has a server of its own
//! translate the ids. Mediarr reads the mapping the anime-lists project publishes
//! (<https://github.com/Fribb/anime-lists>, licence ODbL 1.0), only once a list needs it.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde_json::Value;

use crate::error::Result;
use crate::kinds::{Context, parse_json, util::int};
use crate::model::{ListItem, ListKind};

const ADDRESS: &str = "https://raw.githubusercontent.com/Fribb/anime-lists/master/anime-list-mini.json";

/// How long the mapping is used before it is read again.
const FRESH: Duration = Duration::from_secs(24 * 3600);

/// What one anime is at the other providers.
#[derive(Debug, Clone, Default)]
struct Ids {
    tvdb: Option<i64>,
    tmdb_series: Option<i64>,
    tmdb_movie: Option<i64>,
    imdb: Option<String>,
}

/// The mapping, by the ids of the two services.
#[derive(Debug, Default)]
pub struct AnimeIds {
    mal: HashMap<i64, Arc<Ids>>,
    anilist: HashMap<i64, Arc<Ids>>,
}

impl AnimeIds {
    fn read(answer: &Value) -> Result<Self> {
        let mut out = Self::default();
        for entry in crate::kinds::util::entries("The anime id mapping", answer, &[])? {
            // Several films can stand for one anime (its parts); then none is the right one.
            let films = entry["themoviedb_id"]["movie"].as_array();
            let ids = Arc::new(Ids {
                tvdb: int(&entry["tvdb_id"]).filter(|id| *id > 0),
                tmdb_series: int(&entry["themoviedb_id"]["tv"]).filter(|id| *id > 0),
                tmdb_movie: films.filter(|films| films.len() == 1).and_then(|films| int(&films[0])),
                imdb: entry["imdb_id"]
                    .as_array()
                    .filter(|ids| ids.len() == 1)
                    .and_then(|ids| ids[0].as_str().map(str::to_string)),
            });
            if let Some(id) = int(&entry["mal_id"]) {
                out.mal.insert(id, ids.clone());
            }
            if let Some(id) = int(&entry["anilist_id"]) {
                out.anilist.insert(id, ids);
            }
        }
        Ok(out)
    }

    /// Whether the mapping is about titles like this one.
    pub fn concerns(item: &ListItem) -> bool {
        item.others.contains_key("mal") || item.others.contains_key("anilist")
    }

    /// Gives an anime the ids it has at the other providers, as far as it has none there.
    pub fn put_into(&self, item: &mut ListItem, kind: ListKind) {
        let id = |scheme: &str| item.others.get(scheme).and_then(|id| id.parse::<i64>().ok());
        let found = id("mal")
            .and_then(|id| self.mal.get(&id))
            .or_else(|| id("anilist").and_then(|id| self.anilist.get(&id)));
        let Some(ids) = found else { return };
        let tmdb = match kind {
            ListKind::Movie => ids.tmdb_movie,
            ListKind::Series => ids.tmdb_series,
            ListKind::Music => None,
        };
        item.tmdb_id = item.tmdb_id.or(tmdb);
        if item.imdb_id.is_none() {
            item.imdb_id = ids.imdb.clone();
        }
        if let Some(tvdb) = ids.tvdb.filter(|_| kind == ListKind::Series) {
            item.others.entry("tvdb".into()).or_insert_with(|| tvdb.to_string());
        }
    }
}

/// The mapping as it was last read, shared by everything that needs it.
#[derive(Debug, Default)]
pub struct Shelf(tokio::sync::Mutex<Option<(Instant, Arc<AnimeIds>)>>);

impl Shelf {
    /// The mapping, read again when it is a day old. An old one is better than none.
    pub async fn get(&self, cx: &Context) -> Result<Arc<AnimeIds>> {
        let mut held = self.0.lock().await;
        if let Some((read, ids)) = &*held
            && read.elapsed() < FRESH
        {
            return Ok(ids.clone());
        }
        let read = async {
            let body = cx.text(ADDRESS, &[("accept", "application/json")]).await?;
            AnimeIds::read(&parse_json(ADDRESS, &body)?)
        };
        match (read.await, held.as_ref()) {
            (Ok(ids), _) => {
                let ids = Arc::new(ids);
                *held = Some((Instant::now(), ids.clone()));
                Ok(ids)
            }
            (Err(error), Some((_, ids))) => {
                tracing::warn!(%error, "the ids of anime could not be read again; those read before are used");
                Ok(ids.clone())
            }
            (Err(error), None) => Err(error),
        }
    }
}
