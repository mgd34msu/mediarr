//! The Plex watchlist of an account, read from Plex's discover service with the account's
//! token, and the same watchlist as the RSS feed Plex publishes for it.
//!
//! Signing in is Plex's PIN flow, made directly with plex.tv: a code is shown, entered at
//! plex.tv/link, and the token it gives is kept in the list's settings.

use mediarr_http::allowlist::services;
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::util::{self, FeedItem, int, string};
use super::{ActionOutcome, Context, Fetched, Implementation, MAX_ITEMS, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

const PLEX_TV: &str = "https://plex.tv";
const DISCOVER: &str = "https://discover.provider.plex.tv";
const PRODUCT: &str = "Mediarr";
/// Upstream reads at most this many pages of this many titles.
const PAGES: usize = 10;
const PAGE_SIZE: usize = 100;

pub const WATCHLIST: Implementation = Implementation {
    id: "PlexImport",
    name: "Plex Watchlist",
    description: "The movies on the watchlist of a Plex account.",
    info_url: "https://www.plex.tv",
    list_type: ListType::Plex,
    min_refresh: hours(6),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        vec![
            Field::kept("accessToken", "Access Token", true),
            Field::kept("clientIdentifier", "Client identifier", false),
            Field::sign_in("Authenticate with Plex.tv", "Shows a code to enter at plex.tv/link."),
        ]
    },
    source: || Box::new(PlexWatchlist),
};

pub const RSS: Implementation = Implementation {
    id: "PlexRssImport",
    name: "Plex Watchlist RSS",
    description: "The movies of the RSS feed of a Plex watchlist.",
    info_url: "https://app.plex.tv/desktop/#!/settings/watchlist",
    list_type: ListType::Plex,
    min_refresh: hours(6),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        vec![
            Field::text(
                "url",
                "URL",
                "The address of the RSS feed of the watchlist, from your Plex account settings.",
                "",
            )
            .required()
            .placeholder("https://rss.plex.tv/..."),
        ]
    },
    source: || Box::new(PlexRss),
};

struct PlexWatchlist;
struct PlexRss;

fn identifier(s: &Value, seed: &str) -> String {
    let held = text(s, "clientIdentifier");
    if !held.is_empty() {
        return held.to_string();
    }
    let now =
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_nanos()).unwrap_or(0);
    let digest = Sha256::digest(format!("{seed}:{now}:{}", std::process::id()));
    hex::encode(&digest[..16])
}

fn plex_headers(id: &str) -> Vec<(&str, &str)> {
    vec![
        ("accept", "application/json"),
        ("x-plex-client-identifier", id),
        ("x-plex-product", PRODUCT),
        ("x-plex-version", "1"),
        ("x-plex-device-name", PRODUCT),
        ("x-plex-platform", "Linux"),
    ]
}

fn guid_of(guids: &Value, scheme: &str) -> Option<String> {
    let prefix = format!("{scheme}://");
    guids
        .as_array()?
        .iter()
        .filter_map(|g| g["id"].as_str())
        .find_map(|id| id.strip_prefix(&prefix).map(str::to_string))
}

#[async_trait::async_trait]
impl Source for PlexWatchlist {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        if text(s, "accessToken").is_empty() {
            vec![("signIn".into(), "Must authenticate with Plex".into())]
        } else {
            Vec::new()
        }
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let http = cx
            .http
            .for_service("import list plex", DISCOVER, services::plex_tv())
            .map_err(|e| cx.failed("plex", e))?;
        let id = identifier(s, &cx.name);
        let token = text(s, "accessToken");
        let mut items = Vec::new();
        let mut more = false;
        for page in 0..PAGES {
            let size = PAGE_SIZE.to_string();
            let start = (page * PAGE_SIZE).to_string();
            let mut url = url::Url::parse(&format!("{DISCOVER}/library/sections/watchlist/all"))
                .map_err(|e| Error::Internal(e.to_string()))?;
            url.query_pairs_mut()
                .append_pair("clientID", &id)
                .append_pair("includeFields", "title,type,year,ratingKey")
                .append_pair("excludeElements", "Image")
                .append_pair("includeGuids", "1")
                .append_pair("sort", "watchlistedAt:desc")
                .append_pair("type", if cx.kind == ListKind::Series { "2" } else { "1" })
                .append_pair("X-Plex-Container-Size", &size)
                .append_pair("X-Plex-Container-Start", &start)
                .append_pair("X-Plex-Token", token);
            let answer = cx.json_with(&http, url.as_str(), &plex_headers(&id)).await?;
            let container = &answer["MediaContainer"];
            let total = int(&container["totalSize"]).and_then(|n| usize::try_from(n).ok());
            // An empty page has no `Metadata`.
            let none = Vec::new();
            let entries = if container.is_object()
                && container["Metadata"].is_null()
                && int(&container["size"]).unwrap_or(0) == 0
                && total.is_none_or(|total| total <= page * PAGE_SIZE)
            {
                &none
            } else {
                util::entries("Plex", container, &["Metadata"])?
            };
            let count = entries.len();
            for entry in entries {
                let item = ListItem {
                    tmdb_id: guid_of(&entry["Guid"], "tmdb").and_then(|v| v.parse().ok()).filter(|v| *v > 0),
                    imdb_id: guid_of(&entry["Guid"], "imdb"),
                    title: string(&entry["title"]),
                    year: int(&entry["year"]).map(|y| y as i32),
                    ..ListItem::default()
                }
                .with("tvdb", guid_of(&entry["Guid"], "tvdb").and_then(|v| v.parse().ok()));
                if item.is_valid() {
                    items.push(item);
                }
            }
            more = count == PAGE_SIZE && total.is_none_or(|total| total > (page + 1) * PAGE_SIZE);
            if !more || items.len() >= MAX_ITEMS {
                break;
            }
        }
        Ok(Fetched::paged(items, more))
    }

    async fn action(&self, cx: &Context, name: &str, s: &Value, query: &Value) -> Result<ActionOutcome> {
        let http = cx
            .http
            .for_service("import list plex", PLEX_TV, services::plex_tv())
            .map_err(|e| cx.failed("plex", e))?;
        let id = identifier(s, &cx.name);
        match name {
            "startAuth" => {
                let request = mediarr_http::Request::post(&format!("{PLEX_TV}/api/v2/pins?strong=false"))
                    .map_err(|e| cx.failed("plex.tv", e))?;
                let mut request = request.timeout(std::time::Duration::from_secs(30));
                for (name, value) in plex_headers(&id) {
                    request = request.header(name, value).map_err(|e| cx.failed("plex.tv", e))?;
                }
                let response = http.execute(request).await.map_err(|e| cx.failed("plex.tv", e))?;
                if !response.status().is_success() {
                    return Err(Error::fetch(format!(
                        "plex.tv refused to start the sign-in ({})",
                        response.status()
                    )));
                }
                let answer: Value = response.json().await.map_err(|e| cx.failed("plex.tv", e))?;
                Ok(ActionOutcome::data(json!({
                    "pinId": int(&answer["id"]).unwrap_or(0).to_string(),
                    "userCode": string(&answer["code"]),
                    "url": "https://plex.tv/link",
                    "clientIdentifier": id,
                })))
            }
            "finishAuth" => {
                let pin = string(&query["pinId"]);
                if pin.is_empty() || !pin.bytes().all(|b| b.is_ascii_digit()) {
                    return Err(Error::invalid("pinId is required"));
                }
                let id = match string(&query["clientIdentifier"]) {
                    given if !given.is_empty() => given,
                    _ => id,
                };
                let answer =
                    cx.json_with(&http, &format!("{PLEX_TV}/api/v2/pins/{pin}"), &plex_headers(&id)).await?;
                let token = string(&answer["authToken"]);
                if token.is_empty() {
                    return Ok(ActionOutcome::pending(
                        json!({ "message": "waiting for you to enter the code at plex.tv/link" }),
                    ));
                }
                let mut settings = Map::new();
                settings.insert("accessToken".into(), token.into());
                settings.insert("clientIdentifier".into(), id.into());
                Ok(ActionOutcome::signed_in(settings))
            }
            other => Err(Error::invalid(format!("this kind of list has no action named {other}"))),
        }
    }
}

#[async_trait::async_trait]
impl Source for PlexRss {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        util::web_address("url", text(s, "url")).err().into_iter().collect()
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let url = text(s, "url");
        let accept = [("accept", "application/rss+xml, application/xml, text/xml")];
        let body = cx.text_with(&cx.typed(url)?, url, &accept).await?;
        let mut items = Vec::new();
        let mut unusable = 0;
        for FeedItem { title, guid, category, .. } in util::feed_items(&body)? {
            let wanted = if cx.kind == ListKind::Series { "show" } else { "movie" };
            if category != wanted {
                continue;
            }
            let imdb = guid.strip_prefix("imdb://").and_then(util::imdb_id);
            let tmdb =
                guid.strip_prefix("tmdb://").and_then(|v| v.trim().parse::<i64>().ok()).filter(|v| *v > 0);
            let tvdb =
                guid.strip_prefix("tvdb://").and_then(|v| v.trim().parse::<i64>().ok()).filter(|v| *v > 0);
            if imdb.is_none() && tmdb.is_none() && tvdb.is_none() {
                tracing::warn!(item = %title, "an item of the Plex feed has no IMDb, TMDb or TVDB identifier");
                unusable += 1;
                continue;
            }
            items.push(
                ListItem { tmdb_id: tmdb, imdb_id: imdb, title, year: None, ..ListItem::default() }
                    .with("tvdb", tvdb),
            );
        }
        Ok(Fetched::without(items, unusable, "IMDb, TMDb or TVDB id"))
    }
}
