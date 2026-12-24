//! Last.fm: a user's top artists or albums, and the top artists of a tag (upstream Lidarr's
//! `LastFmUser` and `LastFmTag`).
//!
//! Upstream signs the requests with a key of its own. Mediarr has none: the user enters the
//! API key of an account they made at last.fm/api.

use serde_json::Value;

use super::util::{self, string};
use super::{Context, Fetched, Implementation, Source, hours};
use crate::error::{Error, Result};
use crate::fields::{Field, number, text};
use crate::model::{ListItem, ListKind, ListType};

const API: &str = "https://ws.audioscrobbler.com/2.0/";

/// The most entries one list gives (upstream's `Count` limit).
const MOST: i64 = 1000;

const METHODS: &[(&str, &str)] = &[("topArtists", "Top artists"), ("topAlbums", "Top albums")];

const PERIODS: &[(&str, &str)] = &[
    ("overall", "Overall"),
    ("7day", "Last week"),
    ("1month", "Last month"),
    ("3month", "Last 3 months"),
    ("6month", "Last 6 months"),
    ("12month", "Last 12 months"),
];

fn key_field() -> Field {
    Field::password(
        "apiKey",
        "API key",
        "The API key of a Last.fm API account you made (last.fm/api/account/create).",
    )
    .required()
}

fn count_field() -> Field {
    Field::number("count", "Count", "How many entries of the list are read (at most 1000).", 1..=MOST, 25)
}

pub const USER: Implementation = Implementation {
    id: "LastFmUser",
    name: "Last.fm User",
    description: "The top artists or albums of a Last.fm user.",
    info_url: "https://www.last.fm/api",
    list_type: ListType::LastFm,
    min_refresh: hours(24),
    serves: &[ListKind::Music],
    fields: || {
        vec![
            key_field(),
            Field::text(
                "userId",
                "Last.fm user",
                "The Last.fm user whose top artists or albums are read.",
                "",
            )
            .required(),
            Field::select("method", "List", "Which of the user's lists is read.", METHODS, "topArtists"),
            Field::select(
                "period",
                "Period",
                "The time over which the top entries are counted.",
                PERIODS,
                "overall",
            ),
            count_field(),
        ]
    },
    source: || Box::new(LastFm { tag: false }),
};

pub const TAG: Implementation = Implementation {
    id: "LastFmTag",
    name: "Last.fm Tag",
    description: "The top artists of a Last.fm tag.",
    info_url: "https://www.last.fm/api",
    list_type: ListType::LastFm,
    min_refresh: hours(24),
    serves: &[ListKind::Music],
    fields: || {
        vec![
            key_field(),
            Field::text("tagId", "Last.fm tag", "The tag whose top artists are read.", "").required(),
            count_field(),
        ]
    },
    source: || Box::new(LastFm { tag: true }),
};

struct LastFm {
    tag: bool,
}

/// The entries of an answer. A single one is not put into a list.
fn entries(value: &Value) -> Result<&[Value]> {
    match value {
        Value::Object(_) => Ok(std::slice::from_ref(value)),
        _ => Ok(util::entries("Last.fm", value, &[])?),
    }
}

#[async_trait::async_trait]
impl Source for LastFm {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out = Vec::new();
        let key = text(s, "apiKey");
        if key.is_empty() || !key.chars().all(|c| c.is_ascii_alphanumeric()) {
            out.push(("apiKey".into(), "must be a Last.fm API key".into()));
        }
        let (field, what) = if self.tag { ("tagId", "a tag") } else { ("userId", "a Last.fm user name") };
        if text(s, field).trim().is_empty() {
            out.push((field.into(), format!("must be {what}")));
        }
        if !(1..=MOST).contains(&number(s, "count")) {
            out.push(("count".into(), format!("must be between 1 and {MOST}")));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let count = number(s, "count").clamp(1, MOST).to_string();
        let mut address = url::Url::parse(API).map_err(|e| Error::Internal(e.to_string()))?;
        {
            let mut query = address.query_pairs_mut();
            if self.tag {
                query.append_pair("method", "tag.gettopartists").append_pair("tag", text(s, "tagId").trim());
            } else {
                let method =
                    if text(s, "method") == "topAlbums" { "user.gettopalbums" } else { "user.gettopartists" };
                let period =
                    PERIODS.iter().map(|(p, _)| *p).find(|p| *p == text(s, "period")).unwrap_or("overall");
                query
                    .append_pair("method", method)
                    .append_pair("user", text(s, "userId").trim())
                    .append_pair("period", period);
            }
            query
                .append_pair("limit", &count)
                .append_pair("api_key", text(s, "apiKey"))
                .append_pair("format", "json");
        }
        let answer = cx.json(address.as_str(), &[("accept", "application/json")]).await?;
        if let Some(message) = answer["message"].as_str().filter(|_| answer["error"].is_number()) {
            return Err(Error::fetch(format!("Last.fm refused the request: {message}")));
        }
        let mut items = Vec::new();
        if answer["topalbums"].is_object() {
            // Last.fm's album ids are of one release rather than of the release group, so the
            // album is named by its title (as upstream does).
            for album in entries(&answer["topalbums"]["album"])? {
                let artist = &album["artist"];
                let item = ListItem::artist(&string(&artist["name"]), artist["mbid"].as_str())
                    .with_album(&string(&album["name"]), None);
                if item.is_valid() {
                    items.push(item);
                }
            }
        } else {
            for artist in entries(&answer["topartists"]["artist"])? {
                let item = ListItem::artist(&string(&artist["name"]), artist["mbid"].as_str());
                if item.is_valid() {
                    items.push(item);
                }
            }
        }
        Ok(Fetched::of(items))
    }
}
