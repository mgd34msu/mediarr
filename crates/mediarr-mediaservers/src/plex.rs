//! Plex Media Server: its libraries (sections), what is in them with the ids of the agents
//! that matched them, watch counts, and partial scans of one folder.
//!
//! Everything is asked for as JSON with the server's token in the `X-Plex-Token` header.
//! Sections are listed in pages. Plex scans on a GET of `/library/sections/{key}/refresh`,
//! which is a change: refused in safe mode, and not on the read allowlist either.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

use chrono::{DateTime, Utc};
use serde_json::Value;

use crate::client::{
    Http, MOST_REREAD, ServerApi, SyncedItem, UserWatch, each, from_epoch, guid_id, int, small, text,
};
use crate::error::{Error, Result};
use crate::model::{FoundLibrary, MediaServerAccount, MediaServerIdentity, MediaServerLibraryKind};

/// Items asked for in one page.
const PAGE: usize = 500;

/// Plex's numbers for kinds of items in a section listing.
const SEASON_TYPE: &str = "3";
const EPISODE_TYPE: &str = "4";
const ALBUM_TYPE: &str = "9";

#[derive(Debug, Clone)]
pub struct Plex {
    pub http: Http,
    pub token: String,
}

impl Plex {
    fn get(&self, path: &str) -> Result<mediarr_http::Request> {
        self.http
            .request("GET", path)?
            .header("Accept", "application/json")
            .and_then(|r| r.header("X-Plex-Token", &self.token))
            .and_then(|r| r.header("X-Plex-Product", "Mediarr"))
            .map_err(crate::client::request_error)
    }

    async fn container(&self, request: mediarr_http::Request) -> Result<Value> {
        let response = self.http.read(request).await?;
        let found = self.http.json(response).await?;
        Ok(found.get("MediaContainer").cloned().unwrap_or(Value::Null))
    }

    /// Every page of a section listing.
    async fn listing(&self, key: &str, kind: Option<&str>) -> Result<Vec<Value>> {
        self.pages(key, kind, None).await
    }

    /// What of a section listing was added since `since`.
    async fn added_since(&self, key: &str, kind: Option<&str>, since: DateTime<Utc>) -> Result<Vec<Value>> {
        self.pages(key, kind, Some(since)).await
    }

    async fn pages(&self, key: &str, kind: Option<&str>, since: Option<DateTime<Utc>>) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut start = 0usize;
        loop {
            let mut query: Vec<(&str, String)> = vec![
                ("includeGuids", "1".into()),
                ("X-Plex-Container-Start", start.to_string()),
                ("X-Plex-Container-Size", PAGE.to_string()),
            ];
            if let Some(kind) = kind {
                query.push(("type", kind.into()));
            }
            if since.is_some() {
                query.push(("sort", "addedAt:desc".into()));
            }
            let request = self.get(&format!("/library/sections/{key}/all"))?.query(&query);
            let container = self.container(request).await?;
            let page: Vec<Value> = each(&container, "Metadata").cloned().collect();
            let total = int(&container, "totalSize").and_then(|t| usize::try_from(t).ok());
            let got = page.len();
            let older = |entry: &Value| {
                let added = from_epoch(int(entry, "addedAt"));
                since.is_some_and(|since| added.is_some_and(|added| added < since))
            };
            // Newest first, so from the first that was there before on, all of them were.
            let new = page.iter().position(older);
            out.extend(page.into_iter().take(new.unwrap_or(got)));
            start += got;
            if new.is_some() || got < PAGE || total.is_some_and(|total| start >= total) {
                return Ok(out);
            }
        }
    }

    /// One item, unless it is gone by now.
    async fn entry(&self, rating_key: &str) -> Result<Option<Value>> {
        let request = self.get(&format!("/library/metadata/{rating_key}"))?.query(&[("includeGuids", "1")]);
        match self.container(request).await {
            Ok(container) => Ok(each(&container, "Metadata").next().cloned()),
            Err(Error::NotFound(_)) => Ok(None),
            Err(error) => Err(error),
        }
    }

    async fn children(&self, rating_key: &str) -> Result<Vec<Value>> {
        let request =
            self.get(&format!("/library/metadata/{rating_key}/children"))?.query(&[("includeGuids", "1")]);
        let container = self.container(request).await?;
        Ok(each(&container, "Metadata").cloned().collect())
    }

    /// Every episode of a series.
    async fn episodes(&self, rating_key: &str) -> Result<Vec<Value>> {
        let container =
            self.container(self.get(&format!("/library/metadata/{rating_key}/allLeaves"))?).await?;
        Ok(each(&container, "Metadata").cloned().collect())
    }
}

/// An episode as the watch history names it.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord)]
struct Watched {
    rating_key: String,
    season: Option<i32>,
    number: Option<i32>,
}

/// The episodes the libraries of series have now.
#[derive(Debug, Default)]
struct Episodes {
    keys: HashSet<String>,
    /// By series, season and number, for one that was removed and added again.
    numbered: HashMap<(String, i32, i32), String>,
}

impl Episodes {
    /// The key of the episode there is for one of the history.
    fn find<'a>(&'a self, series: &str, watched: &'a Watched) -> Option<&'a str> {
        if self.keys.contains(&watched.rating_key) {
            return Some(&watched.rating_key);
        }
        let number = (series.to_string(), watched.season?, watched.number?);
        self.numbered.get(&number).map(String::as_str)
    }
}

impl Plex {
    async fn episodes_there(&self) -> Result<Episodes> {
        let mut there = Episodes::default();
        for library in self.libraries().await? {
            if library.kind != MediaServerLibraryKind::Show {
                continue;
            }
            for entry in self.listing(&library.key, Some(EPISODE_TYPE)).await? {
                let Some(key) = text(&entry, "ratingKey") else { continue };
                if let (Some(series), Some(season), Some(number)) = (
                    text(&entry, "grandparentRatingKey"),
                    small(&entry, "parentIndex"),
                    small(&entry, "index"),
                ) {
                    there.numbered.insert((series, season, number), key.clone());
                }
                there.keys.insert(key);
            }
        }
        Ok(there)
    }
}

/// The ids of the agents that matched an item: from its `Guid` list, and from the legacy
/// `guid` of the old agents.
fn ids(entry: &Value, item: &mut SyncedItem) {
    let mut guids: Vec<String> = each(entry, "Guid").filter_map(|g| text(g, "id")).collect();
    guids.extend(text(entry, "guid"));
    for guid in guids {
        let Some((scheme, id)) = guid_id(&guid) else { continue };
        let slot = match scheme {
            "tmdb" => &mut item.tmdb_id,
            "tvdb" => &mut item.tvdb_id,
            "imdb" => &mut item.imdb_id,
            _ => &mut item.musicbrainz_id,
        };
        if slot.is_none() {
            *slot = Some(id);
        }
    }
}

/// Whether an entry has a copy that is not in 4K, and whether it has one in 4K. An entry whose
/// copies are not described counts as not in 4K.
fn copies(entry: &Value) -> (bool, bool) {
    let (mut standard, mut four_k) = (false, false);
    for media in each(entry, "Media") {
        if text(media, "videoResolution").is_some_and(|r| r.eq_ignore_ascii_case("4k"))
            || int(media, "width").is_some_and(|w| w >= 3800)
        {
            four_k = true;
        } else {
            standard = true;
        }
    }
    (standard || !four_k, four_k)
}

/// Counts the episodes of every season and series in `found` by the forms they are there in,
/// which the seasons and series themselves do not say.
fn count_copies(found: &mut [SyncedItem], episodes: &[Value]) {
    let mut seasons: HashMap<String, (i32, i32)> = HashMap::new();
    for episode in episodes {
        let Some(season) = text(episode, "parentRatingKey") else { continue };
        let (standard, four_k) = copies(episode);
        let slot = seasons.entry(season).or_default();
        slot.0 += i32::from(standard);
        slot.1 += i32::from(four_k);
    }
    let mut shows: HashMap<String, (i32, i32)> = HashMap::new();
    for season in found.iter_mut().filter(|i| i.kind == "season") {
        let (standard, four_k) = seasons.get(&season.external_id).copied().unwrap_or_default();
        season.set_episodes(standard, four_k);
        if let Some(show) = &season.parent_external_id {
            let slot = shows.entry(show.clone()).or_default();
            slot.0 += season.standard_count;
            slot.1 += season.four_k_count;
        }
    }
    for show in found.iter_mut().filter(|i| i.kind == "show") {
        let (standard, four_k) = shows.get(&show.external_id).copied().unwrap_or_default();
        show.set_episodes(standard, four_k);
    }
}

fn item(entry: &Value, kind: &'static str) -> Option<SyncedItem> {
    let (has_standard, is_4k) = copies(entry);
    let mut found = SyncedItem {
        external_id: text(entry, "ratingKey")?,
        parent_external_id: text(entry, "parentRatingKey"),
        kind,
        title: text(entry, "title").unwrap_or_default(),
        year: small(entry, "year"),
        season_number: if kind == "season" { small(entry, "index") } else { None },
        child_count: small(entry, "leafCount").unwrap_or(0),
        viewed_child_count: small(entry, "viewedLeafCount").unwrap_or(0),
        is_4k,
        has_standard,
        play_count: small(entry, "viewCount").unwrap_or(0),
        last_played_at: from_epoch(int(entry, "lastViewedAt")),
        added_at: from_epoch(int(entry, "addedAt")),
        ..SyncedItem::default()
    };
    ids(entry, &mut found);
    Some(found)
}

fn library_kind(kind: &str) -> MediaServerLibraryKind {
    match kind {
        "movie" => MediaServerLibraryKind::Movie,
        "show" => MediaServerLibraryKind::Show,
        "artist" => MediaServerLibraryKind::Artist,
        _ => MediaServerLibraryKind::Other,
    }
}

#[async_trait::async_trait]
impl ServerApi for Plex {
    async fn identity(&self) -> Result<MediaServerIdentity> {
        let identity = self.container(self.get("/identity")?).await?;
        let root = self.container(self.get("/")?).await?;
        Ok(MediaServerIdentity {
            server_id: text(&identity, "machineIdentifier"),
            server_name: text(&root, "friendlyName"),
            version: text(&identity, "version").or_else(|| text(&root, "version")),
        })
    }

    async fn libraries(&self) -> Result<Vec<FoundLibrary>> {
        let container = self.container(self.get("/library/sections")?).await?;
        Ok(each(&container, "Directory")
            .filter_map(|section| {
                Some(FoundLibrary {
                    key: text(section, "key")?,
                    name: text(section, "title").unwrap_or_default(),
                    kind: library_kind(&text(section, "type").unwrap_or_default()),
                    locations: each(section, "Location").filter_map(|l| text(l, "path")).collect(),
                })
            })
            .collect())
    }

    async fn items(
        &self,
        key: &str,
        kind: MediaServerLibraryKind,
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<SyncedItem>> {
        let (top, child_type, child) = match kind {
            MediaServerLibraryKind::Movie => ("movie", None, ""),
            MediaServerLibraryKind::Show => ("show", Some(SEASON_TYPE), "season"),
            MediaServerLibraryKind::Artist => ("artist", Some(ALBUM_TYPE), "album"),
            // Plex has no libraries of mixed content.
            MediaServerLibraryKind::Mixed | MediaServerLibraryKind::Other => return Ok(Vec::new()),
        };
        let Some(since) = since else {
            let mut out: Vec<SyncedItem> =
                self.listing(key, None).await?.iter().filter_map(|entry| item(entry, top)).collect();
            if let Some(child_type) = child_type {
                out.extend(self.listing(key, Some(child_type)).await?.iter().filter_map(|e| item(e, child)));
            }
            if kind == MediaServerLibraryKind::Show {
                let episodes = self.listing(key, Some(EPISODE_TYPE)).await?;
                count_copies(&mut out, &episodes);
            }
            return Ok(out);
        };
        let new: Vec<SyncedItem> =
            self.added_since(key, None, since).await?.iter().filter_map(|entry| item(entry, top)).collect();
        if child_type.is_none() {
            return Ok(new);
        }
        // A series or artist keeps the day it was added when something is added to it, so what
        // is new below them is asked for too.
        let mut parents: BTreeMap<String, Option<SyncedItem>> =
            new.into_iter().map(|found| (found.external_id.clone(), Some(found))).collect();
        let (newest, parent_field) = match kind {
            MediaServerLibraryKind::Show => (EPISODE_TYPE, "grandparentRatingKey"),
            _ => (ALBUM_TYPE, "parentRatingKey"),
        };
        for entry in self.added_since(key, Some(newest), since).await? {
            if let Some(parent) = text(&entry, parent_field) {
                parents.entry(parent).or_insert(None);
            }
        }
        if parents.len() > MOST_REREAD {
            return self.items(key, kind, None).await;
        }
        let mut out = Vec::new();
        for (id, found) in parents {
            let found = match found {
                Some(found) => found,
                None => match self.entry(&id).await? {
                    Some(entry) => match item(&entry, top) {
                        Some(found) => found,
                        None => continue,
                    },
                    None => continue,
                },
            };
            let mut read = Vec::new();
            for entry in self.children(&found.external_id).await? {
                if let Some(mut below) = item(&entry, child) {
                    below.parent_external_id.get_or_insert_with(|| found.external_id.clone());
                    read.push(below);
                }
            }
            let episodes = if kind == MediaServerLibraryKind::Show {
                self.episodes(&found.external_id).await?
            } else {
                Vec::new()
            };
            read.push(found);
            count_copies(&mut read, &episodes);
            out.extend(read);
        }
        Ok(out)
    }

    async fn accounts(&self) -> Result<Vec<MediaServerAccount>> {
        // The accounts of a Plex server are the owner's friends at plex.tv; see `PlexTv`.
        Ok(Vec::new())
    }

    async fn scan(&self, key: &str, path: Option<&str>) -> Result<()> {
        let mut request = self.get(&format!("/library/sections/{key}/refresh"))?;
        if let Some(path) = path {
            request = request.query(&[("path", path)]);
        }
        self.http.change("a library scan", request).await?;
        Ok(())
    }

    async fn watches(&self) -> Result<(Vec<MediaServerAccount>, Vec<UserWatch>)> {
        let container = self.container(self.get("/accounts")?).await?;
        let accounts: Vec<MediaServerAccount> = each(&container, "Account")
            .filter_map(|account| {
                let id = text(account, "id")?;
                // Account 0 is the server's own, which nobody watches with.
                if id == "0" {
                    return None;
                }
                Some(MediaServerAccount {
                    name: text(account, "name").unwrap_or_else(|| format!("Account {id}")),
                    is_admin: id == "1",
                    external_id: id,
                    email: None,
                    avatar: text(account, "thumb"),
                })
            })
            .collect();
        // Everything every account watched, newest first, in pages.
        let mut seen: BTreeMap<(String, String), (UserWatch, BTreeSet<Watched>)> = BTreeMap::new();
        let mut start = 0usize;
        loop {
            let request = self.get("/status/sessions/history/all")?.query(&[
                ("sort", "viewedAt:desc".to_string()),
                ("X-Plex-Container-Start", start.to_string()),
                ("X-Plex-Container-Size", PAGE.to_string()),
            ]);
            let container = self.container(request).await?;
            let page: Vec<Value> = each(&container, "Metadata").cloned().collect();
            for entry in &page {
                let Some(account) = text(entry, "accountID") else { continue };
                let (top, episode) = match text(entry, "type").as_deref() {
                    Some("movie") => (text(entry, "ratingKey"), None),
                    Some("episode") => (
                        text(entry, "grandparentRatingKey").or_else(|| {
                            text(entry, "grandparentKey")
                                .and_then(|k| k.rsplit('/').next().map(str::to_string))
                        }),
                        text(entry, "ratingKey").map(|rating_key| Watched {
                            rating_key,
                            season: small(entry, "parentIndex"),
                            number: small(entry, "index"),
                        }),
                    ),
                    _ => (None, None),
                };
                let Some(top) = top else { continue };
                let viewed = from_epoch(int(entry, "viewedAt"));
                let slot = seen.entry((account.clone(), top.clone())).or_insert_with(|| {
                    (
                        UserWatch { account_id: account, item_external_id: top, ..UserWatch::default() },
                        BTreeSet::new(),
                    )
                });
                slot.0.plays += 1;
                if viewed > slot.0.last_played_at {
                    slot.0.last_played_at = viewed;
                }
                if let Some(episode) = episode {
                    slot.1.insert(episode);
                }
            }
            let total = int(&container, "totalSize").and_then(|t| usize::try_from(t).ok());
            start += page.len();
            if page.len() < PAGE || total.is_some_and(|total| start >= total) {
                break;
            }
        }
        // The history keeps episodes that are gone. Counted, a series whose watched seasons were
        // removed would look watched to the end with as many new ones.
        let there = if seen.values().any(|(_, episodes)| !episodes.is_empty()) {
            self.episodes_there().await?
        } else {
            Episodes::default()
        };
        let watches = seen
            .into_values()
            .map(|(mut watch, episodes)| {
                let still: BTreeSet<&str> =
                    episodes.iter().filter_map(|e| there.find(&watch.item_external_id, e)).collect();
                watch.watched_children = i32::try_from(still.len()).unwrap_or(i32::MAX);
                watch
            })
            .collect();
        Ok((accounts, watches))
    }

    async fn remove_from_collections(&self, key: &str, external_id: &str) -> Result<Vec<String>> {
        let collections = self.container(self.get(&format!("/library/sections/{key}/collections"))?).await?;
        let mut removed = Vec::new();
        for collection in each(&collections, "Metadata") {
            let Some(collection_key) = text(collection, "ratingKey") else { continue };
            let children =
                self.container(self.get(&format!("/library/collections/{collection_key}/children"))?).await?;
            if !each(&children, "Metadata")
                .any(|child| text(child, "ratingKey").as_deref() == Some(external_id))
            {
                continue;
            }
            let request = self
                .http
                .request("DELETE", &format!("/library/collections/{collection_key}/items/{external_id}"))?
                .header("Accept", "application/json")
                .and_then(|r| r.header("X-Plex-Token", &self.token))
                .map_err(crate::client::request_error)?;
            self.http.change("taking an item out of a collection", request).await?;
            removed.push(text(collection, "title").unwrap_or(collection_key));
        }
        Ok(removed)
    }

    async fn mark_added(
        &self,
        key: &str,
        external_id: &str,
        episode: Option<(i32, i32)>,
        at: DateTime<Utc>,
    ) -> Result<()> {
        // Plex's search types: 1 a film, 4 an episode.
        let (rating_key, kind) = match episode {
            None => (external_id.to_string(), "1"),
            Some((season, number)) => {
                let seasons = self.children(external_id).await?;
                let season_key = seasons
                    .iter()
                    .find(|s| small(s, "index") == Some(season))
                    .and_then(|s| text(s, "ratingKey"))
                    .ok_or_else(|| {
                        Error::NotFound(format!("season {season} of the series on {}", self.http.name()))
                    })?;
                let episodes = self.children(&season_key).await?;
                let episode_key = episodes
                    .iter()
                    .find(|e| small(e, "index") == Some(number))
                    .and_then(|e| text(e, "ratingKey"))
                    .ok_or_else(|| {
                        Error::NotFound(format!(
                            "episode {season}x{number:02} of the series on {}",
                            self.http.name()
                        ))
                    })?;
                (episode_key, "4")
            }
        };
        let request = self
            .http
            .request("PUT", &format!("/library/sections/{key}/all"))?
            .header("Accept", "application/json")
            .and_then(|r| r.header("X-Plex-Token", &self.token))
            .map_err(crate::client::request_error)?
            .query(&[
                ("type", kind.to_string()),
                ("id", rating_key),
                ("addedAt.value", at.timestamp().to_string()),
                ("addedAt.locked", "1".to_string()),
            ]);
        self.http.change("changing when an item was added", request).await?;
        Ok(())
    }

    fn link(&self, external_url: Option<&str>, server_id: Option<&str>, external_id: &str) -> Option<String> {
        let server_id = server_id?;
        let base = external_url
            .map(|u| u.trim_end_matches('/').to_string())
            .unwrap_or_else(|| "https://app.plex.tv/desktop".into());
        Some(format!("{base}#!/server/{server_id}/details?key=%2Flibrary%2Fmetadata%2F{external_id}"))
    }
}
