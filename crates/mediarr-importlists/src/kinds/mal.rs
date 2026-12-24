//! The anime list of a MyAnimeList user.
//!
//! Upstream signs in through a Servarr host. Mediarr reads the list the user made public
//! from MyAnimeList's API with the client id of an application the user registered at
//! MyAnimeList (https://myanimelist.net/apiconfig), without signing in.

use serde_json::Value;

use super::util::{self, int, string};
use super::{Context, Fetched, Implementation, MAX_ITEMS, Source, hours};
use crate::error::Result;
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

const API: &str = "https://api.myanimelist.net/v2";

pub const MAL: Implementation = Implementation {
    id: "MyAnimeListImport",
    name: "MyAnimeList",
    description: "The anime of a MyAnimeList user's public list.",
    info_url: "https://myanimelist.net",
    list_type: ListType::Other,
    min_refresh: hours(12),
    serves: &[ListKind::Series],
    fields: || {
        vec![
            Field::text(
                "clientId",
                "Client ID",
                "The client id of an application you registered at myanimelist.net/apiconfig.",
                "",
            )
            .required(),
            Field::text("username", "Username", "The MyAnimeList user whose list is read.", "").required(),
            Field::select(
                "listStatus",
                "List status",
                "The entries of the list to read.",
                &[
                    ("all", "All"),
                    ("watching", "Watching"),
                    ("completed", "Completed"),
                    ("on_hold", "On hold"),
                    ("dropped", "Dropped"),
                    ("plan_to_watch", "Plan to watch"),
                ],
                "watching",
            ),
        ]
    },
    source: || Box::new(MyAnimeList),
};

struct MyAnimeList;

#[async_trait::async_trait]
impl Source for MyAnimeList {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        if text(s, "clientId").is_empty() {
            out.push(("clientId".into(), "must not be empty".into()));
        }
        let user = text(s, "username");
        if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            out.push(("username".into(), "must be a MyAnimeList user name".into()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let status = match text(s, "listStatus") {
            "completed" => "&status=completed",
            "on_hold" => "&status=on_hold",
            "dropped" => "&status=dropped",
            "plan_to_watch" => "&status=plan_to_watch",
            "all" => "",
            _ => "&status=watching",
        };
        let headers = [("x-mal-client-id", text(s, "clientId")), ("accept", "application/json")];
        let mut url = format!(
            "{API}/users/{}/animelist?fields=start_season,media_type,alternative_titles&limit=1000&nsfw=true{status}",
            text(s, "username")
        );
        let mut items = Vec::new();
        let mut more = true;
        for _ in 0..10 {
            let answer = cx.json(&url, &headers).await?;
            for entry in util::entries("MyAnimeList", &answer, &["data"])? {
                let node = &entry["node"];
                // Films are not series.
                if string(&node["media_type"]) == "movie" {
                    continue;
                }
                let item = ListItem {
                    title: string(&node["title"]),
                    year: int(&node["start_season"]["year"]).map(|y| y as i32),
                    ..ListItem::default()
                }
                .with("mal", int(&node["id"]))
                .with_names([string(&node["alternative_titles"]["en"])]);
                if item.is_valid() {
                    items.push(item);
                }
            }
            match answer["paging"]["next"].as_str() {
                Some(next) if next.starts_with(API) && items.len() < MAX_ITEMS => url = next.to_string(),
                next => {
                    more = next.is_some();
                    break;
                }
            }
        }
        Ok(Fetched::paged(items, more))
    }
}
