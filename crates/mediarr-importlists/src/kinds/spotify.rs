//! Spotify: the artists and albums of a user's playlists, the artists they follow and the
//! albums they saved (upstream Lidarr's `SpotifyPlaylist`, `SpotifyFollowedArtists` and
//! `SpotifySavedAlbums`).
//!
//! Upstream signs in and renews tokens through a Servarr-operated host and maps Spotify ids
//! to MusicBrainz through another. Mediarr does neither: the user registers an application
//! at developer.spotify.com, enters its client id and secret and adds Mediarr's own sign-in
//! address as a redirect URI of it; the sign-in is Spotify's authorization code flow, made
//! directly with Spotify. Spotify artists are found at MusicBrainz by the links MusicBrainz
//! keeps to Spotify pages, through the metadata gateway, else by name.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use mediarr_http::StatusCode;
use serde_json::{Map, Value, json};

use super::signin::{self, Renewal, tokens_of};
use super::util::{self, string};
use super::{ActionOutcome, Context, Fetched, Implementation, MAX_ITEMS, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, text, texts};
use crate::model::{ListItem, ListKind, ListType};

const API: &str = "https://api.spotify.com/v1";
const ACCOUNTS: &str = "https://accounts.spotify.com";
const MUSICBRAINZ: &str = "https://musicbrainz.org/ws/2";

/// The most pages of one list read.
const PAGES: usize = 40;
/// The most Spotify artists looked up at MusicBrainz in one reading (one a second); the
/// others are found by name when the list is added from.
const MAPPED: usize = 120;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Variant {
    Playlist,
    FollowedArtists,
    SavedAlbums,
}

impl Variant {
    fn scope(self) -> &'static str {
        match self {
            Variant::Playlist => "playlist-read-private playlist-read-collaborative",
            Variant::FollowedArtists => "user-follow-read",
            Variant::SavedAlbums => "user-library-read",
        }
    }
}

fn fields(variant: Variant) -> Vec<Field> {
    let mut out = vec![
        Field::text(
            "clientId",
            "Client ID",
            "The client id of an application you created at developer.spotify.com/dashboard.",
            "",
        )
        .required(),
        Field::password("clientSecret", "Client secret", "The client secret of that application.").required(),
        Field::text(
            "redirectUri",
            "Redirect URI",
            "Mediarr's address followed by /api/v1/importlist/callback, for example http://127.0.0.1:7979/api/v1/importlist/callback. Add exactly this address to the Redirect URIs of the Spotify application.",
            "",
        )
        .required(),
        Field::kept("accessToken", "Access Token", true),
        Field::kept("refreshToken", "Refresh Token", true),
        Field::kept("expires", "Expires", false),
        Field::sign_in(
            "Authenticate with Spotify",
            "Signs in to Spotify in a new window; Spotify then sends you back to Mediarr.",
        ),
    ];
    if variant == Variant::Playlist {
        out.push(Field::multi_from_action(
            "playlistIds",
            "Playlists",
            "The playlists whose artists and albums are read. Spotify gives the contents only of playlists you own or collaborate on.",
            "getPlaylists",
        ));
    }
    out
}

pub const PLAYLIST: Implementation = Implementation {
    id: "SpotifyPlaylist",
    name: "Spotify Playlists",
    description: "The albums of the tracks of Spotify playlists.",
    info_url: "https://developer.spotify.com/dashboard",
    list_type: ListType::Spotify,
    min_refresh: hours(12),
    serves: &[ListKind::Music],
    fields: || fields(Variant::Playlist),
    source: || Box::new(Spotify(Variant::Playlist)),
};

pub const FOLLOWED_ARTISTS: Implementation = Implementation {
    id: "SpotifyFollowedArtists",
    name: "Spotify Followed Artists",
    description: "The artists a Spotify user follows.",
    info_url: "https://developer.spotify.com/dashboard",
    list_type: ListType::Spotify,
    min_refresh: hours(12),
    serves: &[ListKind::Music],
    fields: || fields(Variant::FollowedArtists),
    source: || Box::new(Spotify(Variant::FollowedArtists)),
};

pub const SAVED_ALBUMS: Implementation = Implementation {
    id: "SpotifySavedAlbums",
    name: "Spotify Saved Albums",
    description: "The albums a Spotify user saved.",
    info_url: "https://developer.spotify.com/dashboard",
    list_type: ListType::Spotify,
    min_refresh: hours(12),
    serves: &[ListKind::Music],
    fields: || fields(Variant::SavedAlbums),
    source: || Box::new(Spotify(Variant::SavedAlbums)),
};

struct Spotify(Variant);

fn basic(s: &Value) -> String {
    format!("Basic {}", BASE64.encode(format!("{}:{}", text(s, "clientId"), text(s, "clientSecret"))))
}

/// How long an access token is good when Spotify does not say, in seconds.
const LIFETIME: i64 = 3600;

/// The sign-in at Spotify.
struct SignIn;

#[async_trait::async_trait]
impl Renewal for SignIn {
    async fn renew(&self, cx: &Context, s: &Value) -> Result<Option<Map<String, Value>>> {
        let auth = basic(s);
        let (status, answer) = cx
            .post_form(
                &format!("{ACCOUNTS}/api/token"),
                &[("authorization", auth.as_str()), ("accept", "application/json")],
                &[("grant_type", "refresh_token"), ("refresh_token", text(s, "refreshToken"))],
            )
            .await?;
        if !status.is_success() {
            return Err(Error::fetch(format!(
                "Spotify did not renew the sign-in ({status}); sign in to Spotify again"
            )));
        }
        Ok(tokens_of(&answer, LIFETIME))
    }
}

/// What is wrong with the application the user registered at Spotify, as far as it shows.
fn application_problems(s: &Value) -> Vec<(String, String)> {
    let mut out = Vec::new();
    for (key, what) in [("clientId", "the client id"), ("clientSecret", "the client secret")] {
        if text(s, key).is_empty() {
            out.push((key.into(), format!("must be {what} of your Spotify application")));
        }
    }
    if let Err(error) = util::web_address("redirectUri", text(s, "redirectUri")) {
        out.push(error);
    } else if !text(s, "redirectUri").trim_end_matches('/').ends_with("/importlist/callback") {
        out.push(("redirectUri".into(), "must end with /api/v1/importlist/callback".into()));
    }
    out
}

/// Asks Spotify for `address`, answered with the status and the body, whatever the status.
async fn ask(cx: &Context, token: &str, address: &str) -> Result<(StatusCode, Value)> {
    let bearer = format!("Bearer {token}");
    cx.get_json_status(address, &[("authorization", bearer.as_str()), ("accept", "application/json")]).await
}

fn refused() -> Error {
    Error::fetch("Spotify refused the request: sign in to Spotify again")
}

/// Why Spotify did not give a playlist. It refuses the contents of one the user has no part
/// in, or says that it is not there.
async fn withheld(cx: &Context, token: &str, id: &str) -> Error {
    let named = ask(cx, token, &format!("{API}/playlists/{id}?fields=name")).await;
    let name = named.map(|(_, playlist)| string(&playlist["name"])).unwrap_or_default();
    let name = if name.is_empty() { id.to_string() } else { name };
    Error::fetch(format!(
        "Spotify does not give the contents of the playlist \"{name}\": it gives only those of playlists you own or collaborate on. Leave the playlist out of this list, or copy its tracks into one of your own"
    ))
}

/// The pages of a Spotify list: `items` at `list` (dotted), the next page at `next`. With
/// whether there were more pages than are read. Nothing when
/// Spotify does not give the list to this user.
async fn pages(cx: &Context, token: &str, first: String, list: &str) -> Result<Option<(Vec<Value>, bool)>> {
    let mut out = Vec::new();
    let mut next = Some(first);
    let mut read = 0;
    while let Some(address) = next.take() {
        if read == PAGES || out.len() >= MAX_ITEMS * 4 {
            return Ok(Some((out, true)));
        }
        read += 1;
        if !address.starts_with(API) {
            return Err(Error::fetch("Spotify sent a next page outside its API"));
        }
        let (status, answer) = ask(cx, token, &address).await?;
        if matches!(status, StatusCode::FORBIDDEN | StatusCode::NOT_FOUND) {
            return Ok(None);
        }
        if !status.is_success() {
            let said = string(&answer["error"]["message"]);
            let said = if said.is_empty() { said } else { format!(": {said}") };
            return Err(Error::fetch(format!("Spotify answered with {status}{said}")));
        }
        let mut page = &answer;
        for part in list.split('.').filter(|p| !p.is_empty()) {
            page = &page[part];
        }
        out.extend(util::entries("Spotify", page, &["items"])?.iter().cloned());
        next = page["next"].as_str().map(str::to_string);
    }
    Ok(Some((out, false)))
}

/// The MusicBrainz artist a Spotify artist page is linked to, through the gateway.
async fn mapped_artist(cx: &Context, spotify_id: &str) -> Option<String> {
    let gateway = cx.gateway.as_ref()?;
    let resource = format!("https://open.spotify.com/artist/{spotify_id}");
    let found = gateway
        .provider_json(
            "musicbrainz",
            &format!("{MUSICBRAINZ}/url"),
            &[("resource", &resource), ("inc", "artist-rels"), ("fmt", "json")],
            &[],
            &[],
            mediarr_metadata::fetch::Mode::Normal,
        )
        .await
        .ok()?;
    found["relations"].as_array()?.iter().find_map(|r| r["artist"]["id"].as_str().map(str::to_string))
}

/// One entry of a list: the album's first artist, the album, their Spotify ids.
fn album_item(album: &Value, fallback_artist: Option<&Value>) -> Option<ListItem> {
    let artist = album["artists"].as_array().and_then(|a| a.first()).or(fallback_artist)?;
    let name = string(&artist["name"]);
    let title = string(&album["name"]);
    if name.trim().is_empty() || title.trim().is_empty() {
        return None;
    }
    let year = string(&album["release_date"]).get(..4).and_then(|y| y.parse().ok());
    let mut item =
        ListItem::artist(&name, None).with_text("spotify", &string(&artist["id"])).with_album(&title, None);
    item.year = year;
    Some(item)
}

#[async_trait::async_trait]
impl Source for Spotify {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out = application_problems(s);
        let chosen = texts(s, "playlistIds");
        if self.0 == Variant::Playlist
            && (chosen.is_empty() || !chosen.iter().all(|id| id.chars().all(|c| c.is_ascii_alphanumeric())))
        {
            out.push(("playlistIds".into(), "must be at least one of your playlists".into()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        if text(s, "refreshToken").is_empty() {
            return Err(Error::fetch("sign in to Spotify first"));
        }
        let (s, _) = &signin::current(cx, s, SignIn).await?;
        let token = text(s, "accessToken").to_string();
        let mut items: Vec<ListItem> = Vec::new();
        let mut more = false;
        match self.0 {
            Variant::Playlist => {
                let chosen = texts(s, "playlistIds");
                if chosen.is_empty() {
                    return Err(Error::fetch("no playlist is chosen"));
                }
                for id in chosen.iter().filter(|id| id.chars().all(|c| c.is_ascii_alphanumeric())) {
                    let first = format!(
                        "{API}/playlists/{id}/items?limit=100&fields=next,items(item(name,artists(id,name),album(id,name,release_date,artists(id,name))))"
                    );
                    let Some((entries, longer)) = pages(cx, &token, first, "").await? else {
                        return Err(withheld(cx, &token, id).await);
                    };
                    more |= longer;
                    for entry in entries {
                        // A track can be gone from Spotify, and then is null.
                        let track = &entry["item"];
                        let fallback = track["artists"].as_array().and_then(|a| a.first());
                        if let Some(item) = album_item(&track["album"], fallback) {
                            items.push(item);
                        }
                    }
                }
            }
            Variant::FollowedArtists => {
                let first = format!("{API}/me/following?type=artist&limit=50");
                let (artists, longer) = pages(cx, &token, first, "artists").await?.ok_or_else(refused)?;
                more = longer;
                for artist in artists {
                    let name = string(&artist["name"]);
                    if !name.trim().is_empty() {
                        items
                            .push(ListItem::artist(&name, None).with_text("spotify", &string(&artist["id"])));
                    }
                }
            }
            Variant::SavedAlbums => {
                let first = format!("{API}/me/albums?limit=50");
                let (albums, longer) = pages(cx, &token, first, "").await?.ok_or_else(refused)?;
                more = longer;
                for saved in albums {
                    if let Some(item) = album_item(&saved["album"], None) {
                        items.push(item);
                    }
                }
            }
        }
        // One entry for each artist and album.
        let mut seen = std::collections::HashSet::new();
        items.retain(|i| seen.insert((i.title.to_lowercase(), i.others.clone())));
        // The MusicBrainz artist of each Spotify artist, where MusicBrainz links them.
        let mut mapped: std::collections::HashMap<String, Option<String>> = std::collections::HashMap::new();
        for item in &mut items {
            let Some(spotify) = item.others.get("spotify").cloned() else { continue };
            if !mapped.contains_key(&spotify) {
                if mapped.len() >= MAPPED {
                    continue;
                }
                let found = mapped_artist(cx, &spotify).await;
                mapped.insert(spotify.clone(), found);
            }
            if let Some(Some(mbid)) = mapped.get(&spotify) {
                item.others.insert("musicbrainz".into(), mbid.clone());
            }
        }
        Ok(Fetched::paged(items, more))
    }

    async fn action(&self, cx: &Context, name: &str, s: &Value, query: &Value) -> Result<ActionOutcome> {
        match name {
            "startAuth" => {
                if !application_problems(s).is_empty() {
                    return Err(Error::invalid(
                        "enter the client id, client secret and redirect URI of your Spotify application first",
                    ));
                }
                let state = cx.callbacks.expect()?;
                let mut address = url::Url::parse(&format!("{ACCOUNTS}/authorize"))
                    .map_err(|e| Error::Internal(e.to_string()))?;
                address
                    .query_pairs_mut()
                    .append_pair("client_id", text(s, "clientId"))
                    .append_pair("response_type", "code")
                    .append_pair("redirect_uri", text(s, "redirectUri"))
                    .append_pair("scope", self.0.scope())
                    .append_pair("state", &state)
                    .append_pair("show_dialog", "true");
                Ok(ActionOutcome::data(json!({
                    "url": address.as_str(),
                    "state": state,
                    "interval": 3,
                    "expiresIn": 900,
                    "instructions": "Approve the request at Spotify; it then sends you back to Mediarr, and this form is signed in.",
                })))
            }
            "finishAuth" => {
                let state = string(&query["state"]);
                if state.is_empty() {
                    return Err(Error::invalid("state is required"));
                }
                let Some(reply) = cx.callbacks.take(&state) else {
                    if cx.callbacks.waiting(&state) {
                        return Ok(ActionOutcome::pending(
                            json!({ "message": "Waiting for Spotify to send you back." }),
                        ));
                    }
                    return Err(Error::invalid("the sign-in ran out; start it again"));
                };
                if let Some(error) = reply.error {
                    // Asking again cannot help: what Spotify sent back is used up.
                    return Err(Error::invalid(format!("Spotify did not sign in: {error}")));
                }
                let code = reply.code.unwrap_or_default();
                let auth = basic(s);
                let (status, answer) = cx
                    .post_form(
                        &format!("{ACCOUNTS}/api/token"),
                        &[("authorization", auth.as_str()), ("accept", "application/json")],
                        &[
                            ("grant_type", "authorization_code"),
                            ("code", code.as_str()),
                            ("redirect_uri", text(s, "redirectUri")),
                        ],
                    )
                    .await?;
                if !status.is_success() {
                    let why = format!(
                        "Spotify did not finish the sign-in ({status}); check the client id, secret and redirect URI"
                    );
                    return Err(if status.is_client_error() {
                        Error::invalid(why)
                    } else {
                        Error::fetch(why)
                    });
                }
                let settings = tokens_of(&answer, LIFETIME)
                    .ok_or_else(|| Error::fetch("Spotify gave no access token"))?;
                Ok(ActionOutcome::signed_in(settings))
            }
            "getPlaylists" => {
                if text(s, "refreshToken").is_empty() {
                    return Ok(ActionOutcome::data(json!({ "options": [] })));
                }
                let (s, unsaved) = &signin::current(cx, s, SignIn).await?;
                let token = text(s, "accessToken").to_string();
                let first = format!("{API}/me/playlists?limit=50");
                let (lists, _) = pages(cx, &token, first, "").await?.ok_or_else(refused)?;
                let mut options: Vec<(String, String)> = lists
                    .iter()
                    .map(|p| {
                        let name = string(&p["name"]);
                        // One whose contents Spotify does not give says nothing of them.
                        let given = p["items"].is_object() || p["tracks"].is_object();
                        let name =
                            if given { name } else { format!("{name} (contents not given by Spotify)") };
                        (string(&p["id"]), name)
                    })
                    .filter(|(id, _)| !id.is_empty())
                    .collect();
                options.sort_by_key(|(_, n)| n.to_lowercase());
                let mut outcome = ActionOutcome::data(json!({
                    "options": options.into_iter().map(|(v, n)| json!({ "value": v, "name": n })).collect::<Vec<_>>()
                }));
                outcome.settings = unsaved.clone();
                Ok(outcome)
            }
            other => Err(Error::invalid(format!("this kind of list has no action named {other}"))),
        }
    }
}
