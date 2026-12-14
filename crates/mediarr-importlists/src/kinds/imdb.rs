//! IMDb lists: the Top 250 and most popular charts, a user's public watchlist and a public
//! list.
//!
//! Upstream reads these through Radarr's API server, which Mediarr never contacts. They are
//! read from IMDb itself, without an account:
//!
//! - `top250` and `popular` are the chart pages (`/chart/top/` and `/chart/moviemeter/`),
//!   whose titles are embedded in the page as a schema.org `ItemList` (JSON-LD). Where a page
//!   lacks it, the title identifiers in the page's links are taken in the order they appear.
//! - `ur12345678` is the public watchlist of a user, through IMDb's RSS feed of it
//!   (`rss.imdb.com/user/ur.../watchlist`).
//! - `ls12345678` is a public list, through the CSV export IMDb offers for it
//!   (`/list/ls.../export`); only rows that are movies are kept.

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value;

use super::util::{self, string};
use super::{Context, Fetched, Implementation, MAX_ITEMS, Source, hours, rss};
use crate::error::{Error, Result};
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

static LD_JSON: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r#"(?is)<script[^>]*type\s*=\s*["']application/ld\+json["'][^>]*>(.*?)</script>"#)
        .expect("a fixed pattern")
});
static TITLE_LINK: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"/title/(tt\d{7,10})").expect("a fixed pattern"));
static LIST_ID: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"^(?:top250|popular|(?:ur|ls)\d+)$").expect("a fixed pattern"));

pub const LISTS: Implementation = Implementation {
    id: "IMDbListImport",
    name: "IMDb Lists",
    description: "The IMDb Top 250 and most popular movies, the public watchlist of a user and public lists.",
    info_url: "https://www.imdb.com",
    list_type: ListType::Other,
    min_refresh: hours(12),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        vec![
            Field::text(
                "listId",
                "List or user ID",
                "An IMDb user id (ur12345678) for a public watchlist, a list id (ls12345678) for a public list, `top250` or `popular`.",
                "top250",
            )
            .required(),
        ]
    },
    source: || Box::new(Imdb),
};

struct Imdb;

/// The titles of the chart a page shows.
fn chart(page: &str) -> Vec<ListItem> {
    let mut items: Vec<ListItem> = Vec::new();
    for block in LD_JSON.captures_iter(page) {
        let Ok(document) = serde_json::from_str::<Value>(&block[1]) else { continue };
        let documents = if document.is_array() { document } else { Value::Array(vec![document]) };
        for entry in documents.as_array().into_iter().flatten() {
            for element in entry["itemListElement"].as_array().into_iter().flatten() {
                let movie = if element["item"].is_object() { &element["item"] } else { element };
                let Some(imdb_id) = util::imdb_id(&string(&movie["url"])) else { continue };
                items.push(ListItem {
                    others: Default::default(),
                    parts: Vec::new(),
                    tmdb_id: None,
                    imdb_id: Some(imdb_id),
                    title: string(&movie["name"]),
                    year: None,
                });
            }
        }
    }
    if items.is_empty() {
        for link in TITLE_LINK.captures_iter(page) {
            let id = link[1].to_string();
            if !items.iter().any(|i| i.imdb_id.as_deref() == Some(&id)) {
                items.push(ListItem {
                    others: Default::default(),
                    parts: Vec::new(),
                    tmdb_id: None,
                    imdb_id: Some(id),
                    title: String::new(),
                    year: None,
                });
            }
        }
    }
    items
}

/// Whether an IMDb title type is of the kind of title wanted.
fn is_of(title_type: &str, kind: ListKind) -> bool {
    let title_type = title_type.trim().to_lowercase();
    match kind {
        ListKind::Movie => matches!(title_type.as_str(), "movie" | "tv movie" | "video" | "short"),
        ListKind::Series => matches!(title_type.as_str(), "tv series" | "tv mini series" | "tv mini-series"),
        // IMDb lists no music.
        ListKind::Music => false,
    }
}

/// The titles of the CSV export of a list.
fn export(csv: &str, kind: ListKind) -> Vec<ListItem> {
    let rows = util::csv_rows(csv);
    let Some(header) = rows.first() else { return Vec::new() };
    let column = |name: &str| header.iter().position(|h| h.trim().eq_ignore_ascii_case(name));
    let wanted = kind;
    let (Some(id), title, year, kind) =
        (column("Const"), column("Title"), column("Year"), column("Title Type"))
    else {
        return Vec::new();
    };
    rows.iter()
        .skip(1)
        .filter_map(|row| {
            let imdb_id = util::imdb_id(row.get(id)?)?;
            if let Some(kind) = kind.and_then(|k| row.get(k))
                && !kind.is_empty()
                && !is_of(kind, wanted)
            {
                return None;
            }
            Some(ListItem {
                others: Default::default(),
                parts: Vec::new(),
                tmdb_id: None,
                imdb_id: Some(imdb_id),
                title: title.and_then(|t| row.get(t)).cloned().unwrap_or_default(),
                year: year.and_then(|y| row.get(y)).and_then(|y| y.trim().parse().ok()),
            })
        })
        .collect()
}

#[async_trait::async_trait]
impl Source for Imdb {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        if LIST_ID.is_match(text(s, "listId")) {
            Vec::new()
        } else {
            vec![(
                "listId".into(),
                "List ID must be 'top250', 'popular', an IMDb user id (ur12345678) or a list id (ls12345678)"
                    .into(),
            )]
        }
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let id = text(s, "listId");
        let page = [("accept-language", "en-US,en;q=0.9")];
        let items = match id {
            "top250" if cx.kind == ListKind::Series => {
                chart(&cx.text("https://www.imdb.com/chart/toptv/", &page).await?)
            }
            "popular" if cx.kind == ListKind::Series => {
                chart(&cx.text("https://www.imdb.com/chart/tvmeter/", &page).await?)
            }
            "top250" => chart(&cx.text("https://www.imdb.com/chart/top/", &page).await?),
            "popular" => chart(&cx.text("https://www.imdb.com/chart/moviemeter/", &page).await?),
            user if user.starts_with("ur") => {
                let feed = cx
                    .text(
                        &format!("https://rss.imdb.com/user/{user}/watchlist"),
                        &[("accept", "application/rss+xml, application/xml, text/xml")],
                    )
                    .await?;
                rss::movies(util::feed_items(&feed)?)
            }
            list if list.starts_with("ls") => {
                export(&cx.text(&format!("https://www.imdb.com/list/{list}/export"), &page).await?, cx.kind)
            }
            other => return Err(Error::invalid(format!("{other} is not an IMDb list"))),
        };
        if items.is_empty() {
            return Err(Error::fetch(
                "IMDb's page held no titles: the list is private or empty, or IMDb refused to show it",
            ));
        }
        Ok(Fetched::of(util::capped(items, MAX_ITEMS)))
    }
}
