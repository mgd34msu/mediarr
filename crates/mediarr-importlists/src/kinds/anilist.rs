//! The anime list of an AniList user.
//!
//! Upstream signs in through a Servarr host. Mediarr reads the list the user made public
//! straight from AniList's GraphQL API, by the user's name, without signing in.

use mediarr_http::ReadAllowlist;
use serde_json::{Value, json};

use super::util::{self, int, string};
use super::{Context, Fetched, Implementation, MAX_ITEMS, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, flag, text};
use crate::model::{ListItem, ListKind, ListType};

const API: &str = "https://graphql.anilist.co";

/// The most pages of 50 entries read.
const PAGES: i64 = 20;

/// The statuses of an entry of the list that can be read: setting and AniList's name.
const LIST_STATUSES: &[(&str, &str, &str, bool)] = &[
    ("importCurrent", "Import watching", "CURRENT", true),
    ("importPlanning", "Import planning", "PLANNING", true),
    ("importCompleted", "Import completed", "COMPLETED", false),
    ("importDropped", "Import dropped", "DROPPED", false),
    ("importPaused", "Import paused", "PAUSED", false),
    ("importRepeating", "Import repeating", "REPEATING", false),
];

/// How far along its airing an anime must be: setting and AniList's name.
const MEDIA_STATUSES: &[(&str, &str, &str)] = &[
    ("importFinished", "Import finished", "FINISHED"),
    ("importReleasing", "Import currently releasing", "RELEASING"),
    ("importUnreleased", "Import not yet released", "NOT_YET_RELEASED"),
    ("importCancelled", "Import cancelled", "CANCELLED"),
    ("importHiatus", "Import on hiatus", "HIATUS"),
];

pub const ANILIST: Implementation = Implementation {
    id: "AniListImport",
    name: "AniList List",
    description: "The anime of an AniList user's public list.",
    info_url: "https://anilist.co",
    list_type: ListType::Other,
    min_refresh: hours(12),
    serves: &[ListKind::Series],
    fields: || {
        let mut fields =
            vec![Field::text("username", "Username", "The AniList user whose list is read.", "").required()];
        for (key, label, _, default) in LIST_STATUSES {
            fields.push(Field::checkbox(
                key,
                label,
                "Read the entries of the list with this status.",
                *default,
            ));
        }
        for (key, label, _) in MEDIA_STATUSES {
            fields.push(
                Field::checkbox(key, label, "Read the anime that are this far along their airing.", true)
                    .advanced(),
            );
        }
        fields
    },
    source: || Box::new(AniList),
};

struct AniList;

const QUERY: &str = "query ($user: String, $page: Int, $statuses: [MediaListStatus]) {
  Page(page: $page, perPage: 50) {
    pageInfo { hasNextPage }
    mediaList(userName: $user, type: ANIME, status_in: $statuses) {
      media { id idMal format status title { userPreferred romaji english } startDate { year } }
    }
  }
}";

#[async_trait::async_trait]
impl Source for AniList {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let user = text(s, "username");
        if user.is_empty() || !user.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-') {
            out.push(("username".into(), "must be an AniList user name".into()));
        }
        if !LIST_STATUSES.iter().any(|(key, ..)| flag(s, key)) {
            out.push(("importCurrent".into(), "at least one status of the list must be read".into()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let statuses: Vec<&str> =
            LIST_STATUSES.iter().filter(|(key, ..)| flag(s, key)).map(|(_, _, name, _)| *name).collect();
        let airing: Vec<&str> =
            MEDIA_STATUSES.iter().filter(|(key, ..)| flag(s, key)).map(|(_, _, name)| *name).collect();
        // Every question is a POST there, so in safe mode this one is allowed by its text.
        let allow = ReadAllowlist::builder("AniList")
            .post_json_field("list", "/", "query", &[QUERY], &["query", "variables"])
            .build();
        let http =
            cx.http.for_service("import list anilist", API, allow).map_err(|e| cx.failed("AniList", e))?;
        let mut items = Vec::new();
        let mut more = false;
        for page in 1..=PAGES {
            let body = json!({
                "query": QUERY,
                "variables": { "user": text(s, "username"), "page": page, "statuses": statuses },
            });
            let (status, answer) = cx
                .post_json_with(
                    &http,
                    API,
                    &[("accept", "application/json"), ("content-type", "application/json")],
                    &body,
                )
                .await?;
            if !status.is_success() {
                let said = answer["errors"][0]["message"].as_str().unwrap_or("").to_string();
                return Err(Error::fetch(format!(
                    "AniList answered with {status}{}",
                    if said.is_empty() { String::new() } else { format!(": {said}") }
                )));
            }
            for entry in util::entries("AniList", &answer, &["data", "Page", "mediaList"])? {
                let media = &entry["media"];
                // Films are not series.
                if string(&media["format"]) == "MOVIE" || !airing.contains(&string(&media["status"]).as_str())
                {
                    continue;
                }
                let names = ["userPreferred", "english", "romaji"].map(|name| string(&media["title"][name]));
                let item = ListItem {
                    title: names.iter().find(|name| !name.is_empty()).cloned().unwrap_or_default(),
                    year: int(&media["startDate"]["year"]).map(|y| y as i32),
                    ..ListItem::default()
                }
                .with("anilist", int(&media["id"]))
                .with("mal", int(&media["idMal"]))
                .with_names(names);
                if item.is_valid() {
                    items.push(item);
                }
            }
            more = answer["data"]["Page"]["pageInfo"]["hasNextPage"].as_bool() == Some(true);
            if !more || items.len() >= MAX_ITEMS {
                break;
            }
        }
        Ok(Fetched::paged(items, more))
    }
}
