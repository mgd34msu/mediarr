//! The lists of a Simkl account.
//!
//! Upstream signs in through a Servarr host that holds Radarr's Simkl application. Mediarr
//! does not: the user registers an application at Simkl (https://simkl.com/settings/developer)
//! and enters its client id, and the sign-in is Simkl's PIN flow, made directly with Simkl.
//! Simkl's tokens do not run out.

use chrono::{DateTime, Utc};
use serde_json::{Map, Value, json};

use super::util::{int, string};
use super::{ActionOutcome, Context, Fetched, Implementation, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

const API: &str = "https://api.simkl.com";

pub const USER: Implementation = Implementation {
    id: "SimklUserImport",
    name: "Simkl User Watchlist",
    description: "The movies or shows, or the anime, in one of the lists of a Simkl account.",
    info_url: "https://simkl.com",
    list_type: ListType::Simkl,
    min_refresh: hours(6),
    serves: &[ListKind::Movie, ListKind::Series],
    fields: || {
        vec![
            Field::text(
                "clientId",
                "Client ID",
                "The client id of an application you registered at simkl.com/settings/developer.",
                "",
            )
            .required(),
            Field::select(
                "movieType",
                "Type",
                "Whether to read movies (shows, for series) or anime; for movies only anime that are movies are added, for series only anime that are not.",
                &[("movies", "Movies or shows"), ("anime", "Anime")],
                "movies",
            ),
            Field::select(
                "listType",
                "List type",
                "The list of the account to read.",
                &[
                    ("watching", "Watching"),
                    ("plantowatch", "Plan to watch"),
                    ("hold", "On hold"),
                    ("completed", "Completed"),
                    ("dropped", "Dropped"),
                ],
                "watching",
            ),
            Field::kept("accessToken", "Access Token", true),
            Field::kept("authUser", "Auth User", false),
            Field::sign_in("Authenticate with Simkl", "Shows a code to enter at simkl.com/pin."),
        ]
    },
    source: || Box::new(Simkl),
};

struct Simkl;

fn headers<'a>(client_id: &'a str, bearer: &'a str) -> Vec<(&'a str, &'a str)> {
    let mut headers = vec![("simkl-api-key", client_id), ("content-type", "application/json")];
    if !bearer.is_empty() {
        headers.push(("authorization", bearer));
    }
    headers
}

fn parse(answer: &Value, kind: ListKind) -> Vec<ListItem> {
    let mut items = Vec::new();
    let mut push = |props: &Value| {
        let ids = &props["ids"];
        let item = ListItem {
            tmdb_id: int(&ids["tmdb"]).filter(|id| *id > 0),
            imdb_id: Some(string(&ids["imdb"])).filter(|id| !id.is_empty()),
            title: string(&props["title"]),
            year: int(&props["year"]).map(|y| y as i32),
            ..ListItem::default()
        }
        .with("tvdb", int(&ids["tvdb"]))
        .with("mal", int(&ids["mal"]))
        .with("anilist", int(&ids["anilist"]));
        if item.is_valid() {
            items.push(item);
        }
    };
    for entry in answer["anime"].as_array().into_iter().flatten() {
        let is_movie = entry["anime_type"].as_str() == Some("movie");
        match kind {
            // Only anime that are movies, and that Simkl knows at TMDb.
            ListKind::Movie if is_movie && int(&entry["show"]["ids"]["tmdb"]).is_some_and(|id| id > 0) => {
                push(&entry["show"])
            }
            ListKind::Series if !is_movie => push(&entry["show"]),
            _ => {}
        }
    }
    if kind == ListKind::Movie {
        for entry in answer["movies"].as_array().into_iter().flatten() {
            push(&entry["movie"]);
        }
    } else {
        for entry in answer["shows"].as_array().into_iter().flatten() {
            push(&entry["show"]);
        }
    }
    items
}

#[async_trait::async_trait]
impl Source for Simkl {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if text(s, "clientId").is_empty() {
            out.push(("clientId".to_string(), "must not be empty".to_string()));
        }
        if text(s, "accessToken").is_empty() {
            out.push(("signIn".to_string(), "Must authenticate with Simkl".to_string()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let client_id = text(s, "clientId");
        let bearer = format!("Bearer {}", text(s, "accessToken"));
        let anime = text(s, "movieType") == "anime";
        // As upstream: when the account shows no activity since the last read there is
        // nothing new to read.
        if let Some(last) = cx.last_sync {
            let activity = cx.json(&format!("{API}/sync/activities"), &headers(client_id, &bearer)).await;
            if let Ok(activity) = activity {
                let kind = match (anime, cx.kind) {
                    (true, _) => "anime",
                    (false, ListKind::Series) => "tv_shows",
                    // Simkl serves no music; its lists are never offered for it.
                    (false, ListKind::Movie | ListKind::Music) => "movies",
                };
                let at = DateTime::parse_from_rfc3339(&string(&activity[kind]["all"]))
                    .map(|d| d.with_timezone(&Utc));
                if at.is_ok_and(|at| at < last - chrono::Duration::hours(2)) {
                    return Ok(Fetched { unchanged: true, ..Fetched::default() });
                }
            }
        }
        let list = match text(s, "listType") {
            "plantowatch" => "plantowatch",
            "hold" => "hold",
            "completed" => "completed",
            "dropped" => "dropped",
            _ => "watching",
        };
        let url = format!("{API}/sync/all-items/{}/{list}", if anime { "anime" } else { cx.kind.segment() });
        let answer = cx.json(&url, &headers(client_id, &bearer)).await?;
        // Simkl answers with `null` or an empty object when there is nothing.
        let nothing = answer.is_null() || answer.as_object().is_some_and(Map::is_empty);
        if !nothing && !["anime", "movies", "shows"].iter().any(|key| answer[*key].is_array()) {
            return Err(Error::fetch("Simkl answered with something that is not a list of titles"));
        }
        Ok(Fetched::of(parse(&answer, cx.kind)))
    }

    async fn action(&self, cx: &Context, name: &str, s: &Value, query: &Value) -> Result<ActionOutcome> {
        let client_id = text(s, "clientId");
        if client_id.is_empty() {
            return Err(Error::invalid("enter the client ID of your Simkl application first"));
        }
        let encoded: String = url::form_urlencoded::byte_serialize(client_id.as_bytes()).collect();
        match name {
            "startAuth" => {
                let (status, answer) = cx
                    .get_json_status(&format!("{API}/oauth/pin?client_id={encoded}"), &headers(client_id, ""))
                    .await?;
                if !status.is_success() || string(&answer["user_code"]).is_empty() {
                    return Err(Error::fetch(format!(
                        "Simkl refused to start the sign-in ({status}); check the client ID"
                    )));
                }
                Ok(ActionOutcome::data(json!({
                    "userCode": string(&answer["user_code"]),
                    "url": string(&answer["verification_url"]),
                    "interval": int(&answer["interval"]).unwrap_or(5),
                    "expiresIn": int(&answer["expires_in"]).unwrap_or(900),
                })))
            }
            "finishAuth" => {
                let code = string(&query["userCode"]);
                if code.is_empty() || !code.bytes().all(|b| b.is_ascii_alphanumeric()) {
                    return Err(Error::invalid("userCode is required"));
                }
                let (_, answer) = cx
                    .get_json_status(
                        &format!("{API}/oauth/pin/{code}?client_id={encoded}"),
                        &headers(client_id, ""),
                    )
                    .await?;
                let token = string(&answer["access_token"]);
                if token.is_empty() {
                    return Ok(ActionOutcome::pending(
                        json!({ "message": "waiting for you to enter the code at Simkl" }),
                    ));
                }
                let bearer = format!("Bearer {token}");
                let user = cx
                    .json(&format!("{API}/users/settings"), &headers(client_id, &bearer))
                    .await
                    .map(|v| int(&v["account"]["id"]).map(|i| i.to_string()).unwrap_or_default())
                    .unwrap_or_default();
                let mut settings = Map::new();
                settings.insert("accessToken".into(), token.into());
                settings.insert("authUser".into(), user.into());
                Ok(ActionOutcome::signed_in(settings))
            }
            other => Err(Error::invalid(format!("this kind of list has no action named {other}"))),
        }
    }
}
