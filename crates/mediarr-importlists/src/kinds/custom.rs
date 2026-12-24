//! A custom list: an address that answers with a JSON list of movies, each with its TMDb id
//! (`id`, as TMDb writes it, or `tmdbId`), optionally an IMDb id; or of series, each with
//! its TVDB id (`tvdbId`), as upstream Sonarr's custom lists; or of artists, each with its
//! MusicBrainz id (`MusicBrainzId`), as upstream Lidarr's.

use serde_json::Value;

use super::util::{self, int, string};
use super::{Context, Fetched, Implementation, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

pub const CUSTOM: Implementation = Implementation {
    id: "RadarrListImport",
    name: "Custom Lists",
    description: "An address that gives a JSON list of movies with their TMDb ids.",
    info_url: "",
    list_type: ListType::Advanced,
    min_refresh: hours(12),
    serves: &[ListKind::Movie],
    fields: || vec![Field::text("url", "List URL", "The address of the movie list.", "").required()],
    source: || Box::new(Custom),
};

pub const SERIES: Implementation = Implementation {
    id: "CustomImport",
    name: "Custom List",
    description: "An address that gives a JSON list of series with their TVDB ids, or of artists with their MusicBrainz ids.",
    info_url: "",
    list_type: ListType::Advanced,
    min_refresh: hours(6),
    serves: &[ListKind::Series, ListKind::Music],
    fields: || vec![Field::text("baseUrl", "List URL", "The address of the list.", "").required()],
    source: || Box::new(CustomSeries),
};

struct Custom;

struct CustomSeries;

/// The titles out of `entries` entries. When none has the `id` its title is known by, the
/// answer is not the list that is meant.
fn usable(items: Vec<ListItem>, entries: usize, id: &str) -> Result<Fetched> {
    if items.is_empty() && entries > 0 {
        return Err(Error::fetch(format!("no entry of the list has a {id}")));
    }
    let unusable = entries - items.len();
    Ok(Fetched::without(items, unusable, id))
}

#[async_trait::async_trait]
impl Source for CustomSeries {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        util::web_address("baseUrl", text(s, "baseUrl")).err().into_iter().collect()
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let url = text(s, "baseUrl");
        let answer = cx.json_with(&cx.typed(url)?, url, &[("accept", "application/json")]).await?;
        let entries =
            answer.as_array().ok_or_else(|| Error::fetch("the address did not answer with a JSON list"))?;
        if cx.kind == ListKind::Music {
            let items: Vec<ListItem> = entries
                .iter()
                .filter_map(|entry| {
                    let id = entry["MusicBrainzId"].as_str().or(entry["musicBrainzId"].as_str())?;
                    let item = ListItem::artist(&string(&entry["artistName"]), Some(id));
                    item.others.contains_key("musicbrainz").then_some(item)
                })
                .collect();
            return usable(items, entries.len(), "MusicBrainz id");
        }
        let items: Vec<ListItem> = entries
            .iter()
            .filter_map(|entry| {
                let tvdb = int(&entry["tvdbId"]).filter(|id| *id > 0)?;
                Some(
                    ListItem {
                        title: string(&entry["title"]),
                        year: int(&entry["year"]).map(|y| y as i32),
                        imdb_id: util::imdb_id(&string(&entry["imdbId"])),
                        ..ListItem::default()
                    }
                    .with("tvdb", Some(tvdb)),
                )
            })
            .collect();
        usable(items, entries.len(), "TVDB id")
    }
}

#[async_trait::async_trait]
impl Source for Custom {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        util::web_address("url", text(s, "url")).err().into_iter().collect()
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let url = text(s, "url");
        let answer = cx.json_with(&cx.typed(url)?, url, &[("accept", "application/json")]).await?;
        if let Some(errors) = answer["errors"].as_array().filter(|e| !e.is_empty()) {
            let said: Vec<String> = errors
                .iter()
                .filter_map(|e| e["message"].as_str().or(e.as_str()))
                .map(str::to_string)
                .collect();
            return Err(Error::fetch(format!("the list answered with an error: {}", said.join("; "))));
        }
        let entries =
            answer.as_array().ok_or_else(|| Error::fetch("the address did not answer with a JSON list"))?;
        let items: Vec<ListItem> = entries
            .iter()
            .filter_map(|entry| {
                let tmdb = int(&entry["id"]).or_else(|| int(&entry["tmdbId"])).filter(|id| *id > 0);
                let imdb = util::imdb_id(&string(&entry["imdb_id"]))
                    .or_else(|| util::imdb_id(&string(&entry["imdbId"])));
                let item = ListItem {
                    tmdb_id: tmdb,
                    imdb_id: imdb,
                    title: string(&entry["title"]),
                    year: int(&entry["year"]).map(|y| y as i32),
                    ..ListItem::default()
                };
                (item.tmdb_id.is_some() || item.imdb_id.is_some()).then_some(item)
            })
            .collect();
        usable(items, entries.len(), "TMDb or IMDb id")
    }
}
