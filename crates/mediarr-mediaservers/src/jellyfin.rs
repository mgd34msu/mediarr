//! Jellyfin and Emby, which share most of their API: virtual folders as libraries, items with
//! provider ids, the administrator's user data for watch status, sign-in by user name and
//! password, Jellyfin's Quick Connect, and the media-updated notice as a scan of one folder.

use std::collections::HashMap;

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::client::{Http, ServerApi, SyncedItem, UserWatch, each, int, request_error, small, text, time};
use crate::error::{Error, Result};
use crate::model::{FoundLibrary, MediaServerAccount, MediaServerIdentity, MediaServerLibraryKind};

/// Items asked for in one page.
const PAGE: usize = 500;

const CLIENT: &str = "Mediarr";

/// A video at least this wide is in 4K.
const FOUR_K_WIDTH: i32 = 3800;

#[derive(Debug, Clone)]
pub struct Jellyfin {
    pub http: Http,
    pub token: String,
    /// Emby rather than Jellyfin.
    pub emby: bool,
    /// The device id this installation signs in as.
    pub device_id: String,
    /// The administrator whose user data is read; found when not known.
    pub admin_user_id: Option<String>,
}

/// The value of the header that says which client is asking, and with which token.
pub fn authorization(device_id: &str, token: Option<&str>) -> String {
    let version = env!("CARGO_PKG_VERSION");
    let mut value = format!(
        r#"MediaBrowser Client="{CLIENT}", Device="{CLIENT}", DeviceId="{device_id}", Version="{version}""#
    );
    if let Some(token) = token {
        value.push_str(&format!(r#", Token="{token}""#));
    }
    value
}

/// What a sign-in at a Jellyfin or Emby server gives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SignedIn {
    pub account: MediaServerAccount,
    pub token: String,
    pub server_id: Option<String>,
}

impl Jellyfin {
    fn with_auth(
        &self,
        request: mediarr_http::Request,
        token: Option<&str>,
    ) -> Result<mediarr_http::Request> {
        let value = authorization(&self.device_id, token);
        let mut request = request.header("Accept", "application/json").map_err(request_error)?;
        request = if self.emby {
            request.header("X-Emby-Authorization", &value).map_err(request_error)?
        } else {
            request.header("Authorization", &value).map_err(request_error)?
        };
        if let Some(token) = token {
            request = request.header("X-Emby-Token", token).map_err(request_error)?;
        }
        Ok(request)
    }

    fn get(&self, path: &str) -> Result<mediarr_http::Request> {
        self.with_auth(self.http.request("GET", path)?, Some(&self.token))
    }

    async fn read(&self, request: mediarr_http::Request) -> Result<Value> {
        let response = self.http.read(request).await?;
        self.http.json(response).await
    }

    /// The administrator whose user data is read for watch status.
    async fn admin(&self) -> Result<String> {
        if let Some(id) = &self.admin_user_id {
            return Ok(id.clone());
        }
        let users = self.read(self.get("/Users")?).await?;
        users
            .as_array()
            .into_iter()
            .flatten()
            .find(|user| user["Policy"]["IsAdministrator"].as_bool() == Some(true))
            .and_then(|user| text(user, "Id"))
            .ok_or_else(|| {
                Error::server(self.http.name(), "the server has no administrator to read user data as")
            })
    }

    /// The administrator's id, as it is to be remembered.
    pub async fn admin_user_id(&self) -> Result<String> {
        self.admin().await
    }

    /// Every page of an item query.
    async fn paged(&self, path: &str, query: &[(&str, String)]) -> Result<Vec<Value>> {
        let mut out = Vec::new();
        let mut start = 0usize;
        loop {
            let mut page_query: Vec<(&str, String)> = query.to_vec();
            page_query.push(("StartIndex", start.to_string()));
            page_query.push(("Limit", PAGE.to_string()));
            let found = self.read(self.get(path)?.query(&page_query)).await?;
            let page: Vec<Value> = each(&found, "Items").cloned().collect();
            let total = int(&found, "TotalRecordCount").and_then(|t| usize::try_from(t).ok());
            let got = page.len();
            out.extend(page);
            start += got;
            if got < PAGE || total.is_some_and(|total| start >= total) {
                return Ok(out);
            }
        }
    }

    /// Signs a user in with a name and password. Neither is kept.
    pub async fn authenticate(&self, username: &str, password: &str) -> Result<SignedIn> {
        let request = self.with_auth(self.http.request("POST", "/Users/AuthenticateByName")?, None)?;
        let request =
            request.json(&json!({ "Username": username, "Pw": password })).map_err(request_error)?;
        let response = self.http.sign_in(request).await.map_err(|error| match error {
            Error::Authentication { server, .. } => {
                Error::Authentication { server, message: "the user name or password is wrong".into() }
            }
            other => other,
        })?;
        signed_in(self.http.json(response).await?, self.http.name())
    }

    /// Starts a Quick Connect sign-in: the code to show, and the secret to ask with.
    pub async fn quick_connect_initiate(&self) -> Result<(String, String)> {
        let request = self.with_auth(self.http.request("POST", "/QuickConnect/Initiate")?, None)?;
        let response = self.http.sign_in(request).await?;
        let found = self.http.json(response).await?;
        match (text(&found, "Code"), text(&found, "Secret")) {
            (Some(code), Some(secret)) => Ok((code, secret)),
            _ => Err(Error::server(self.http.name(), "Quick Connect is not enabled on the server")),
        }
    }

    /// Whether the code of a Quick Connect sign-in was accepted on the server yet.
    pub async fn quick_connect_check(&self, secret: &str) -> Result<bool> {
        let request = self
            .with_auth(self.http.request("GET", "/QuickConnect/Connect")?, None)?
            .query(&[("Secret", secret)]);
        let response = self.http.sign_in(request).await?;
        let found = self.http.json(response).await?;
        Ok(found["Authenticated"].as_bool().unwrap_or(false))
    }

    /// The picture of a user of the server, with its media type, for showing it to browsers
    /// that cannot reach the server themselves.
    pub async fn avatar(&self, user_id: &str) -> Result<(String, Vec<u8>)> {
        if user_id.is_empty() || !user_id.chars().all(|c| c.is_ascii_alphanumeric() || c == '-') {
            return Err(Error::invalid("not a user id of the server"));
        }
        let request = self
            .with_auth(self.http.request("GET", &format!("/Users/{user_id}/Images/Primary"))?, None)?
            .query(&[("quality", "90"), ("maxWidth", "300")]);
        let response = self.http.read(request).await?;
        let kind = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .filter(|v| v.starts_with("image/"))
            .unwrap_or("image/jpeg")
            .to_string();
        let bytes = response.bytes().await.map_err(request_error)?;
        if bytes.len() > 5 * 1024 * 1024 {
            return Err(Error::server(self.http.name(), "the picture is too large"));
        }
        Ok((kind, bytes.to_vec()))
    }

    /// Finishes a Quick Connect sign-in that was accepted.
    pub async fn quick_connect_authenticate(&self, secret: &str) -> Result<SignedIn> {
        let request =
            self.with_auth(self.http.request("POST", "/Users/AuthenticateWithQuickConnect")?, None)?;
        let request = request.json(&json!({ "Secret": secret })).map_err(request_error)?;
        let response = self.http.sign_in(request).await?;
        signed_in(self.http.json(response).await?, self.http.name())
    }
}

fn signed_in(found: Value, server: &str) -> Result<SignedIn> {
    let user = &found["User"];
    let token =
        text(&found, "AccessToken").ok_or_else(|| Error::server(server, "the sign-in gave no token"))?;
    Ok(SignedIn {
        account: MediaServerAccount {
            external_id: text(user, "Id")
                .ok_or_else(|| Error::server(server, "the sign-in named no user"))?,
            name: text(user, "Name").unwrap_or_default(),
            email: None,
            avatar: None,
            is_admin: user["Policy"]["IsAdministrator"].as_bool().unwrap_or(false),
        },
        token,
        server_id: text(&found, "ServerId").or_else(|| text(user, "ServerId")),
    })
}

fn library_kind(collection: Option<&str>) -> MediaServerLibraryKind {
    match collection {
        Some("movies") => MediaServerLibraryKind::Movie,
        Some("tvshows") => MediaServerLibraryKind::Show,
        Some("music") => MediaServerLibraryKind::Artist,
        _ => MediaServerLibraryKind::Other,
    }
}

/// How wide the videos of an entry's copies are: each source is one copy, and the entry's own
/// width is that of the first.
fn widths(entry: &Value) -> Vec<i32> {
    each(entry, "MediaSources")
        .filter_map(|source| {
            each(source, "MediaStreams")
                .filter(|stream| text(stream, "Type").as_deref() == Some("Video"))
                .filter_map(|stream| small(stream, "Width"))
                .max()
        })
        .chain(small(entry, "Width"))
        .collect()
}

/// Whether an entry has a copy that is not in 4K, and whether it has one in 4K. An entry whose
/// copies are not described counts as not in 4K.
fn copies(entry: &Value) -> (bool, bool) {
    let widths = widths(entry);
    let four_k = widths.iter().any(|w| *w >= FOUR_K_WIDTH);
    (!four_k || widths.iter().any(|w| *w < FOUR_K_WIDTH), four_k)
}

fn item(entry: &Value) -> Option<SyncedItem> {
    let (kind, parent) = match text(entry, "Type")?.as_str() {
        "Movie" => ("movie", None),
        "Series" => ("show", None),
        "Season" => ("season", text(entry, "SeriesId").or_else(|| text(entry, "ParentId"))),
        "MusicArtist" => ("artist", None),
        "MusicAlbum" => (
            "album",
            text(entry, "AlbumArtistId")
                .or_else(|| each(entry, "AlbumArtists").find_map(|artist| text(artist, "Id"))),
        ),
        _ => return None,
    };
    let providers = &entry["ProviderIds"];
    let provider =
        |names: &[&str]| -> Option<String> {
            names.iter().find_map(|name| {
                providers.as_object()?.iter().find(|(key, _)| key.eq_ignore_ascii_case(name)).and_then(
                    |(_, v)| v.as_str().map(str::trim).filter(|s| !s.is_empty()).map(str::to_string),
                )
            })
        };
    let data = &entry["UserData"];
    let child_count = small(entry, "RecursiveItemCount").or_else(|| small(entry, "ChildCount")).unwrap_or(0);
    let unplayed = small(data, "UnplayedItemCount");
    let (has_standard, is_4k) = copies(entry);
    let mut found = SyncedItem {
        external_id: text(entry, "Id")?,
        parent_external_id: parent,
        kind,
        title: text(entry, "Name").unwrap_or_default(),
        year: small(entry, "ProductionYear"),
        tmdb_id: provider(&["Tmdb"]),
        tvdb_id: provider(&["Tvdb"]),
        imdb_id: provider(&["Imdb"]),
        musicbrainz_id: provider(&["MusicBrainzReleaseGroup", "MusicBrainzArtist", "MusicBrainzAlbum"]),
        season_number: if kind == "season" { small(entry, "IndexNumber") } else { None },
        child_count,
        viewed_child_count: unplayed.map(|u| (child_count - u).max(0)).unwrap_or(0),
        is_4k,
        has_standard,
        play_count: small(data, "PlayCount").unwrap_or(0),
        last_played_at: time(data, "LastPlayedDate"),
        added_at: time(entry, "DateCreated"),
        ..SyncedItem::default()
    };
    if matches!(kind, "season" | "show") {
        found.set_episodes(child_count, 0);
    }
    Some(found)
}

#[async_trait::async_trait]
impl ServerApi for Jellyfin {
    async fn identity(&self) -> Result<MediaServerIdentity> {
        let info = self.read(self.get("/System/Info")?).await?;
        Ok(MediaServerIdentity {
            server_id: text(&info, "Id"),
            server_name: text(&info, "ServerName"),
            version: text(&info, "Version"),
        })
    }

    async fn libraries(&self) -> Result<Vec<FoundLibrary>> {
        let folders = self.read(self.get("/Library/VirtualFolders")?).await?;
        Ok(folders
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|folder| {
                Some(FoundLibrary {
                    key: text(folder, "ItemId")?,
                    name: text(folder, "Name").unwrap_or_default(),
                    kind: library_kind(text(folder, "CollectionType").as_deref()),
                    locations: each(folder, "Locations")
                        .filter_map(|l| l.as_str().map(str::to_string))
                        .collect(),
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
        let types = match kind {
            MediaServerLibraryKind::Movie => "Movie",
            MediaServerLibraryKind::Show => "Series,Season",
            MediaServerLibraryKind::Artist => "MusicArtist,MusicAlbum",
            MediaServerLibraryKind::Other => return Ok(Vec::new()),
        };
        let admin = self.admin().await?;
        let mut query: Vec<(&str, String)> = vec![
            ("ParentId", key.to_string()),
            ("Recursive", "true".into()),
            ("IncludeItemTypes", types.into()),
            ("Fields", "ProviderIds,DateCreated,MediaSources,ChildCount,RecursiveItemCount".into()),
            ("EnableUserData", "true".into()),
        ];
        if let Some(since) = since {
            query.push(("MinDateCreated", since.to_rfc3339()));
        }
        let entries = self.paged(&format!("/Users/{admin}/Items"), &query).await?;
        let mut out: Vec<SyncedItem> = entries.iter().filter_map(item).collect();
        if kind == MediaServerLibraryKind::Show {
            // Which episodes are in 4K the series and seasons do not say: ask for those alone.
            // The rest are not.
            let wide: Vec<(&str, String)> = vec![
                ("ParentId", key.to_string()),
                ("Recursive", "true".into()),
                ("IncludeItemTypes", "Episode".into()),
                ("MinWidth", FOUR_K_WIDTH.to_string()),
                ("Fields", "SeasonId,SeriesId,MediaSources".into()),
            ];
            let episodes = self.paged(&format!("/Users/{admin}/Items"), &wide).await?;
            // Of each season and series: its episodes in 4K, and those there in 4K alone.
            let mut in_4k: HashMap<String, (i32, i32)> = HashMap::new();
            for episode in &episodes {
                let alone = widths(episode).iter().all(|w| *w >= FOUR_K_WIDTH);
                for id in [text(episode, "SeasonId"), text(episode, "SeriesId")].into_iter().flatten() {
                    let slot = in_4k.entry(id).or_default();
                    slot.0 += 1;
                    slot.1 += i32::from(alone);
                }
            }
            for found in out.iter_mut().filter(|i| matches!(i.kind, "season" | "show")) {
                if let Some((four_k, alone)) = in_4k.get(&found.external_id) {
                    found.set_episodes((found.child_count - alone).max(0), *four_k);
                }
            }
        }
        Ok(out)
    }

    async fn accounts(&self) -> Result<Vec<MediaServerAccount>> {
        let users = self.read(self.get("/Users")?).await?;
        Ok(users
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|user| {
                let id = text(user, "Id")?;
                let avatar = text(user, "PrimaryImageTag")
                    .map(|_| self.http.url(&format!("/Users/{id}/Images/Primary")));
                Some(MediaServerAccount {
                    name: text(user, "Name").unwrap_or_default(),
                    email: None,
                    avatar,
                    is_admin: user["Policy"]["IsAdministrator"].as_bool().unwrap_or(false),
                    external_id: id,
                })
            })
            .collect())
    }

    async fn scan(&self, _key: &str, path: Option<&str>) -> Result<()> {
        let request = match path {
            Some(path) => self
                .with_auth(self.http.request("POST", "/Library/Media/Updated")?, Some(&self.token))?
                .json(&json!({ "Updates": [{ "Path": path, "UpdateType": "Created" }] }))
                .map_err(request_error)?,
            None => self.with_auth(self.http.request("POST", "/Library/Refresh")?, Some(&self.token))?,
        };
        self.http.change("a library scan", request).await?;
        Ok(())
    }

    async fn watches(&self) -> Result<(Vec<MediaServerAccount>, Vec<UserWatch>)> {
        let accounts = self.accounts().await?;
        let mut watches = Vec::new();
        for account in &accounts {
            let query: Vec<(&str, String)> = vec![
                ("Recursive", "true".into()),
                ("IsPlayed", "true".into()),
                ("IncludeItemTypes", "Movie,Episode".into()),
                ("Fields", "SeriesId".into()),
                ("EnableUserData", "true".into()),
            ];
            let played = self.paged(&format!("/Users/{}/Items", account.external_id), &query).await?;
            let mut by_top: std::collections::BTreeMap<String, UserWatch> = std::collections::BTreeMap::new();
            for entry in &played {
                let (top, episode) = match text(entry, "Type").as_deref() {
                    Some("Movie") => (text(entry, "Id"), false),
                    Some("Episode") => (text(entry, "SeriesId"), true),
                    _ => (None, false),
                };
                let Some(top) = top else { continue };
                let data = &entry["UserData"];
                let slot = by_top.entry(top.clone()).or_insert_with(|| UserWatch {
                    account_id: account.external_id.clone(),
                    item_external_id: top,
                    ..UserWatch::default()
                });
                slot.plays += small(data, "PlayCount").unwrap_or(1).max(1);
                if episode {
                    slot.watched_children += 1;
                }
                let last = time(data, "LastPlayedDate");
                if last > slot.last_played_at {
                    slot.last_played_at = last;
                }
            }
            watches.extend(by_top.into_values());
        }
        Ok((accounts, watches))
    }

    async fn remove_from_collections(&self, _key: &str, external_id: &str) -> Result<Vec<String>> {
        let admin = self.admin().await?;
        let query: Vec<(&str, String)> =
            vec![("Recursive", "true".into()), ("IncludeItemTypes", "BoxSet".into())];
        let collections = self.paged(&format!("/Users/{admin}/Items"), &query).await?;
        let mut removed = Vec::new();
        for collection in &collections {
            let Some(id) = text(collection, "Id") else { continue };
            let children = self.paged(&format!("/Users/{admin}/Items"), &[("ParentId", id.clone())]).await?;
            if !children.iter().any(|child| text(child, "Id").as_deref() == Some(external_id)) {
                continue;
            }
            let request = self
                .with_auth(
                    self.http.request("DELETE", &format!("/Collections/{id}/Items"))?,
                    Some(&self.token),
                )?
                .query(&[("Ids", external_id)]);
            self.http.change("taking an item out of a collection", request).await?;
            removed.push(text(collection, "Name").unwrap_or(id));
        }
        Ok(removed)
    }

    fn link(&self, external_url: Option<&str>, server_id: Option<&str>, external_id: &str) -> Option<String> {
        let base = external_url.map(str::to_string).unwrap_or_else(|| self.http.base().to_string());
        let base = base.trim_end_matches('/');
        let server = server_id.map(|s| format!("&serverId={s}")).unwrap_or_default();
        Some(if self.emby {
            format!("{base}/web/index.html#!/item?id={external_id}{server}")
        } else {
            format!("{base}/web/index.html#!/details?id={external_id}{server}")
        })
    }
}
