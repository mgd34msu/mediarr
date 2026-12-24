//! Jellyfin and Emby, which share most of their API: virtual folders as libraries, items with
//! provider ids, the administrator's user data for watch status, sign-in by user name and
//! password, Jellyfin's Quick Connect, and the media-updated notice as a scan of one folder.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use chrono::{DateTime, Utc};
use serde_json::{Value, json};

use crate::client::{
    Http, MOST_REREAD, ServerApi, SyncedItem, UserWatch, each, int, request_error, small, text, time,
};
use crate::error::{Error, Result};
use crate::model::{FoundLibrary, MediaServerAccount, MediaServerIdentity, MediaServerLibraryKind};

/// Items asked for in one page.
const PAGE: usize = 500;

const CLIENT: &str = "Mediarr";

/// What is asked about each item of a library.
const FIELDS: &str = "ProviderIds,DateCreated,MediaSources,ChildCount,RecursiveItemCount";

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
        self.pages(path, query, None).await
    }

    /// The pages of an item query; with `since`, of one sorted newest first, up to the first
    /// item that was created before it.
    async fn pages(
        &self,
        path: &str,
        query: &[(&str, String)],
        since: Option<DateTime<Utc>>,
    ) -> Result<Vec<Value>> {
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
            let older = |entry: &Value| {
                let created = time(entry, "DateCreated");
                since.is_some_and(|since| created.is_some_and(|created| created < since))
            };
            let new = page.iter().position(older);
            out.extend(page.into_iter().take(new.unwrap_or(got)));
            start += got;
            if new.is_some() || got < PAGE || total.is_some_and(|total| start >= total) {
                return Ok(out);
            }
        }
    }

    /// The entries of a library that are new since `since`.
    ///
    /// The server is asked for what it saved since then, which catches a file that is older
    /// than its place in the library. Not every server filters by that, so it is asked first
    /// for what was saved in a time still to come: one that answers with anything does not, and
    /// is read newest first up to what was created before `since`.
    async fn new_entries(&self, key: &str, types: &str, since: DateTime<Utc>) -> Result<Vec<Value>> {
        let path = format!("/Users/{}/Items", self.admin().await?);
        let mut query = library_query(key, types);
        query.push(("SortBy", "DateCreated".into()));
        query.push(("SortOrder", "Descending".into()));
        let mut probe = query.clone();
        probe.push(("MinDateLastSaved", "9999-01-01T00:00:00Z".into()));
        probe.push(("Limit", "1".into()));
        let answer = self.read(self.get(&path)?.query(&probe)).await?;
        if int(&answer, "TotalRecordCount") == Some(0) {
            query.push(("MinDateLastSaved", since.to_rfc3339()));
            self.paged(&path, &query).await
        } else {
            self.pages(&path, &query, Some(since)).await
        }
    }

    /// The series that something among `new` belongs to, each read whole. Nothing, when they
    /// are so many that reading the library is less work.
    async fn series_of(&self, new: &[Value]) -> Result<Option<Vec<SyncedItem>>> {
        let ids: BTreeSet<String> = new
            .iter()
            .filter_map(|entry| match text(entry, "Type")?.as_str() {
                "Series" => text(entry, "Id"),
                // A film belongs to none.
                _ => text(entry, "SeriesId"),
            })
            .collect();
        if ids.len() > MOST_REREAD {
            return Ok(None);
        }
        if ids.is_empty() {
            return Ok(Some(Vec::new()));
        }
        let mut out = Vec::new();
        for series in self.by_ids(&ids, "Series").await? {
            let Some(id) = text(&series, "Id") else { continue };
            let below = self
                .paged(
                    &format!("/Users/{}/Items", self.admin().await?),
                    &library_query(&id, "Season,Episode"),
                )
                .await?;
            let (episodes, seasons): (Vec<Value>, Vec<Value>) =
                below.into_iter().partition(|entry| text(entry, "Type").as_deref() == Some("Episode"));
            let mut read: Vec<SyncedItem> =
                std::iter::once(&series).chain(&seasons).filter_map(item).collect();
            let wide: HashMap<String, (bool, bool)> =
                episodes.iter().filter_map(|entry| Some((text(entry, "Id")?, copies(entry)))).collect();
            count_episodes(&mut read, &episodes, &wide);
            out.extend(read);
        }
        Ok(Some(out))
    }

    /// The artists and albums that are new, and the artists of the new albums, whose counts
    /// changed.
    async fn new_music(&self, key: &str, since: DateTime<Utc>) -> Result<Vec<SyncedItem>> {
        let new = self.new_entries(key, "MusicArtist,MusicAlbum", since).await?;
        let mut out: Vec<SyncedItem> = new.iter().filter_map(item).collect();
        self.add_album_artists(&mut out).await?;
        Ok(out)
    }

    /// Adds the artists that albums in `out` name and that are not in it: of what is new,
    /// those whose counts changed; of a whole library, those the server does not list as
    /// being in it, which have no folder of their own there.
    async fn add_album_artists(&self, out: &mut Vec<SyncedItem>) -> Result<()> {
        let listed: BTreeSet<&str> =
            out.iter().filter(|i| i.kind == "artist").map(|i| i.external_id.as_str()).collect();
        let ids: BTreeSet<String> = out
            .iter()
            .filter(|i| i.kind == "album")
            .filter_map(|i| i.parent_external_id.clone())
            .filter(|id| !listed.contains(id.as_str()))
            .collect();
        if !ids.is_empty() {
            out.extend(self.by_ids(&ids, "MusicArtist").await?.iter().filter_map(item));
        }
        Ok(())
    }

    /// The items with these ids that are of the given type.
    async fn by_ids(&self, ids: &BTreeSet<String>, types: &str) -> Result<Vec<Value>> {
        let path = format!("/Users/{}/Items", self.admin().await?);
        let ids: Vec<&str> = ids.iter().map(String::as_str).collect();
        let mut out = Vec::new();
        for chunk in ids.chunks(MOST_REREAD) {
            let query = vec![
                ("Ids", chunk.join(",")),
                ("IncludeItemTypes", types.to_string()),
                ("Fields", FIELDS.into()),
                ("EnableUserData", "true".into()),
            ];
            out.extend(self.paged(&path, &query).await?);
        }
        Ok(out)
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

/// The query for the items of the given types anywhere below `parent`.
fn library_query(parent: &str, types: &str) -> Vec<(&'static str, String)> {
    vec![
        ("ParentId", parent.to_string()),
        ("Recursive", "true".into()),
        ("IncludeItemTypes", types.into()),
        ("Fields", FIELDS.into()),
        ("EnableUserData", "true".into()),
    ]
}

fn library_kind(collection: Option<&str>) -> MediaServerLibraryKind {
    match collection {
        Some("movies") => MediaServerLibraryKind::Movie,
        Some("tvshows") => MediaServerLibraryKind::Show,
        Some("music") => MediaServerLibraryKind::Artist,
        // A library of films and series together names no type, or says that it is mixed.
        None | Some("mixed") => MediaServerLibraryKind::Mixed,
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

/// One episode of a series: its season, and its number there; its own id where the server
/// does not number it.
type Episode = (String, Option<i32>, String);

/// The episodes an entry stands for. A file that holds two or more is one entry, which says
/// the first and the last number.
fn episodes_of(entry: &Value) -> Vec<Episode> {
    let season = text(entry, "SeasonId").or_else(|| text(entry, "ParentIndexNumber")).unwrap_or_default();
    match small(entry, "IndexNumber") {
        Some(first) => {
            let last = small(entry, "IndexNumberEnd")
                .filter(|last| (first..first.saturating_add(100)).contains(last))
                .unwrap_or(first);
            (first..=last).map(|number| (season.clone(), Some(number), String::new())).collect()
        }
        None => vec![(season, None, text(entry, "Id").unwrap_or_default())],
    }
}

/// The episodes of one season or series.
#[derive(Debug, Default)]
struct Tally {
    there: BTreeSet<Episode>,
    standard: BTreeSet<Episode>,
    four_k: BTreeSet<Episode>,
    played: BTreeSet<Episode>,
}

/// Counts the episodes of every season and series in `found` from the episodes themselves,
/// which the server's own counts of entries do not say: how many there are, in which forms,
/// and how many were played. `wide` says of the entries that have a copy in 4K whether they
/// have another one too; the rest are not in 4K.
fn count_episodes(found: &mut [SyncedItem], episodes: &[Value], wide: &HashMap<String, (bool, bool)>) {
    let mut tallies: HashMap<String, Tally> = HashMap::new();
    for entry in episodes {
        // A missing episode is listed too when the server shows those.
        if text(entry, "LocationType").as_deref() == Some("Virtual") {
            continue;
        }
        let (standard, four_k) =
            text(entry, "Id").and_then(|id| wide.get(&id).copied()).unwrap_or((true, false));
        let played = entry["UserData"]["Played"].as_bool() == Some(true);
        let numbers = episodes_of(entry);
        for owner in [text(entry, "SeasonId"), text(entry, "SeriesId")].into_iter().flatten() {
            let tally = tallies.entry(owner).or_default();
            tally.there.extend(numbers.iter().cloned());
            if standard {
                tally.standard.extend(numbers.iter().cloned());
            }
            if four_k {
                tally.four_k.extend(numbers.iter().cloned());
            }
            if played {
                tally.played.extend(numbers.iter().cloned());
            }
        }
    }
    let count = |set: &BTreeSet<Episode>| i32::try_from(set.len()).unwrap_or(i32::MAX);
    for item in found.iter_mut().filter(|i| matches!(i.kind, "season" | "show")) {
        if let Some(tally) = tallies.get(&item.external_id) {
            item.child_count = count(&tally.there);
            item.viewed_child_count = count(&tally.played);
            item.set_episodes(count(&tally.standard), count(&tally.four_k));
        }
    }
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
    // An album can carry the id of its artist beside its own, and without the id of its release
    // group it has only that of the release its files are from.
    let musicbrainz: &[&str] = match kind {
        "album" => &["MusicBrainzReleaseGroup", "MusicBrainzAlbum"],
        _ => &["MusicBrainzArtist"],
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
        musicbrainz_id: provider(musicbrainz),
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
            MediaServerLibraryKind::Mixed => "Movie,Series,Season",
            MediaServerLibraryKind::Other => return Ok(Vec::new()),
        };
        // Whether the library can hold series, whose episodes are counted.
        let series = matches!(kind, MediaServerLibraryKind::Show | MediaServerLibraryKind::Mixed);
        if let Some(since) = since {
            match kind {
                MediaServerLibraryKind::Show | MediaServerLibraryKind::Mixed => {
                    let new = self.new_entries(key, &format!("{types},Episode"), since).await?;
                    // With very many series to read again, reading the library is less work.
                    if let Some(mut found) = self.series_of(&new).await? {
                        let films = new.iter().filter(|e| text(e, "Type").as_deref() == Some("Movie"));
                        found.extend(films.filter_map(item));
                        return Ok(found);
                    }
                }
                MediaServerLibraryKind::Artist => return self.new_music(key, since).await,
                _ => return Ok(self.new_entries(key, types, since).await?.iter().filter_map(item).collect()),
            }
        }
        let admin = self.admin().await?;
        let entries = self.paged(&format!("/Users/{admin}/Items"), &library_query(key, types)).await?;
        let mut out: Vec<SyncedItem> = entries.iter().filter_map(item).collect();
        if series {
            let listed: Vec<(&str, String)> = vec![
                ("ParentId", key.to_string()),
                ("Recursive", "true".into()),
                ("IncludeItemTypes", "Episode".into()),
                ("EnableUserData", "true".into()),
                ("EnableImages", "false".into()),
            ];
            let episodes = self.paged(&format!("/Users/{admin}/Items"), &listed).await?;
            // Describing every episode's copies is much to ask for, so which are in 4K is
            // asked for those alone.
            let wide: Vec<(&str, String)> = vec![
                ("ParentId", key.to_string()),
                ("Recursive", "true".into()),
                ("IncludeItemTypes", "Episode".into()),
                ("MinWidth", FOUR_K_WIDTH.to_string()),
                ("Fields", "MediaSources".into()),
            ];
            let wide: HashMap<String, (bool, bool)> = self
                .paged(&format!("/Users/{admin}/Items"), &wide)
                .await?
                .iter()
                .filter_map(|entry| {
                    let standard = widths(entry).iter().any(|w| *w < FOUR_K_WIDTH);
                    Some((text(entry, "Id")?, (standard, true)))
                })
                .collect();
            count_episodes(&mut out, &episodes, &wide);
        }
        if kind == MediaServerLibraryKind::Artist {
            self.add_album_artists(&mut out).await?;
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
            let mut by_top: BTreeMap<String, UserWatch> = BTreeMap::new();
            let mut seen: BTreeMap<String, BTreeSet<Episode>> = BTreeMap::new();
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
                    item_external_id: top.clone(),
                    ..UserWatch::default()
                });
                slot.plays += small(data, "PlayCount").unwrap_or(1).max(1);
                // An episode that is no longer there is still listed as played when the server
                // shows missing ones.
                if episode && text(entry, "LocationType").as_deref() != Some("Virtual") {
                    let episodes = seen.entry(top).or_default();
                    episodes.extend(episodes_of(entry));
                    slot.watched_children = i32::try_from(episodes.len()).unwrap_or(i32::MAX);
                }
                let last = time(data, "LastPlayedDate");
                if last > slot.last_played_at {
                    slot.last_played_at = last;
                }
            }
            // Something started and not finished was played too, though it counts as no play.
            let query: Vec<(&str, String)> = vec![
                ("Recursive", "true".into()),
                ("Filters", "IsResumable".into()),
                ("IncludeItemTypes", "Movie,Episode".into()),
                ("Fields", "SeriesId".into()),
                ("EnableUserData", "true".into()),
            ];
            let started = self.paged(&format!("/Users/{}/Items", account.external_id), &query).await?;
            for entry in &started {
                let top = match text(entry, "Type").as_deref() {
                    Some("Movie") => text(entry, "Id"),
                    Some("Episode") => text(entry, "SeriesId"),
                    _ => None,
                };
                let Some(top) = top else { continue };
                let last = time(&entry["UserData"], "LastPlayedDate");
                let slot = by_top.entry(top.clone()).or_insert_with(|| UserWatch {
                    account_id: account.external_id.clone(),
                    item_external_id: top,
                    ..UserWatch::default()
                });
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
