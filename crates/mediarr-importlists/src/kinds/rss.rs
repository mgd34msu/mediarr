//! A feed of movies in RSS: the titles of its items, with the IMDb identifier in their
//! address when they have one (the IMDb list and watchlist feeds do).

use serde_json::Value;

use super::util::{self, FeedItem};
use super::{Context, Fetched, Implementation, MAX_ITEMS, Source, hours};
use crate::error::Result;
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

pub const RSS: Implementation = Implementation {
    id: "RSSImport",
    name: "RSS List",
    description: "The titles of any RSS feed, such as the IMDb list and watchlist feeds.",
    info_url: "https://help.imdb.com/article/imdb/track-movies-tv/exporting-your-ratings-lists-and-checkins/",
    list_type: ListType::Advanced,
    min_refresh: hours(12),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        vec![
            Field::text("link", "RSS link", "Link to the RSS feed of movies.", "https://rss.yoursite.com")
                .required()
                .placeholder("https://rss.imdb.com/list/ls000000000"),
        ]
    },
    source: || Box::new(RssList),
};

struct RssList;

/// The movies of a feed. Items that say they are series or episodes are left out, as are
/// items that give neither a title nor an identifier.
pub fn movies(feed: Vec<FeedItem>) -> Vec<ListItem> {
    feed.into_iter()
        .filter_map(|item| {
            let lower = item.title.to_lowercase();
            if ["tv series", "mini-series", "tv episode"].iter().any(|kind| lower.contains(kind)) {
                return None;
            }
            let (title, year) = util::split_year(&item.title);
            let imdb_id = util::imdb_id(&item.link).or_else(|| util::imdb_id(&item.guid));
            let item = ListItem {
                others: Default::default(),
                parts: Vec::new(),
                tmdb_id: None,
                imdb_id,
                title,
                year,
            };
            item.is_valid().then_some(item)
        })
        .collect()
}

#[async_trait::async_trait]
impl Source for RssList {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        util::web_address("link", text(s, "link")).err().into_iter().collect()
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let body =
            cx.text(text(s, "link"), &[("accept", "application/rss+xml, application/xml, text/xml")]).await?;
        Ok(Fetched::of(util::capped(movies(util::feed_items(&body)?), MAX_ITEMS)))
    }
}
