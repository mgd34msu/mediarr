//! StevenLu's list of popular movies, as published at popular-movies-data.stevenlu.com:
//! one JSON file of titles with their IMDb identifiers. The file to read is given as an
//! address (the custom list), or chosen from the files StevenLu publishes by the rating that
//! filters them (IMDb, Metacritic, Rotten Tomatoes).
//!
//! Upstream's second kind reads these filtered lists through Radarr's API server. Mediarr
//! reads StevenLu's own files instead: `movies.json`, and `movies-imdb-minN.json`,
//! `movies-metacritic-minN.json` and `movies-rottentomatoes-minN.json` with N the minimum
//! score (IMDb on its 10 point scale, the others as percent).

use serde_json::Value;

use super::util::{self, string};
use super::{Context, Fetched, Implementation, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, number, text};
use crate::model::{ListItem, ListKind, ListType};

const BASE: &str = "https://popular-movies-data.stevenlu.com";

pub const CUSTOM: Implementation = Implementation {
    id: "StevenLuImport",
    name: "StevenLu Custom",
    description: "A JSON file of movies with IMDb identifiers, by default StevenLu's popular movies.",
    info_url: "https://popular-movies-data.stevenlu.com",
    list_type: ListType::Advanced,
    min_refresh: hours(24),
    serves: &[ListKind::Movie],
    fields: || {
        vec![
            Field::text(
                "link",
                "URL",
                "Don't change this unless you know what you are doing.",
                "https://popular-movies-data.stevenlu.com/movies.json",
            )
            .required(),
        ]
    },
    source: || Box::new(StevenLu { standard: false }),
};

pub const STANDARD: Implementation = Implementation {
    id: "StevenLu2Import",
    name: "StevenLu List",
    description: "StevenLu's list of popular movies, optionally limited by a minimum rating.",
    info_url: "https://popular-movies-data.stevenlu.com",
    list_type: ListType::Other,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || {
        vec![
            Field::select(
                "source",
                "Rating source",
                "StevenLu ratings source.",
                &[
                    ("standard", "Standard"),
                    ("imdb", "IMDb"),
                    ("metacritic", "Metacritic"),
                    ("rottentomatoes", "Rotten Tomatoes"),
                ],
                "standard",
            ),
            Field::number(
                "minScore",
                "Minimum score",
                "Only applies if the rating source is not Standard: 5 to 8 (times ten for Metacritic and Rotten Tomatoes).",
                5..=8,
                5,
            ),
        ]
    },
    source: || Box::new(StevenLu { standard: true }),
};

struct StevenLu {
    /// The list chosen by rating source, not by address.
    standard: bool,
}

#[async_trait::async_trait]
impl Source for StevenLu {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        if self.standard {
            return Vec::new();
        }
        util::web_address("link", text(s, "link")).err().into_iter().collect()
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let (http, url) = if self.standard {
            let score = number(s, "minScore");
            let url = match text(s, "source") {
                "imdb" => format!("{BASE}/movies-imdb-min{score}.json"),
                "metacritic" => format!("{BASE}/movies-metacritic-min{}.json", score * 10),
                "rottentomatoes" => format!("{BASE}/movies-rottentomatoes-min{}.json", score * 10),
                _ => format!("{BASE}/movies.json"),
            };
            (cx.http.clone(), url)
        } else {
            let link = text(s, "link");
            (cx.typed(link)?, link.to_string())
        };
        let answer = cx.json_with(&http, &url, &[("accept", "application/json")]).await?;
        let entries =
            answer.as_array().ok_or_else(|| Error::fetch("the list is not a JSON list of movies"))?;
        let items: Vec<ListItem> = entries
            .iter()
            .filter_map(|entry| {
                let item = ListItem {
                    tmdb_id: None,
                    imdb_id: util::imdb_id(&string(&entry["imdb_id"])),
                    title: string(&entry["title"]),
                    year: None,
                    ..ListItem::default()
                };
                item.is_valid().then_some(item)
            })
            .collect();
        if items.is_empty() && !entries.is_empty() {
            return Err(Error::fetch("no entry of the list has a title or an IMDb id"));
        }
        Ok(Fetched::of(items))
    }
}
