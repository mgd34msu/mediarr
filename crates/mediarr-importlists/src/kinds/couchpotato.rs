//! A CouchPotato: the movies it still wants (or all of them). Only its movie list is read.

use mediarr_http::ReadAllowlist;
use serde_json::Value;

use super::util::{self, int, string};
use super::{Context, Fetched, Implementation, MAX_ITEMS, Source};
use crate::error::{Error, Result};
use crate::fields::{Field, flag, number, text};
use crate::model::{ListItem, ListKind, ListType};

pub const COUCHPOTATO: Implementation = Implementation {
    id: "CouchPotatoImport",
    name: "CouchPotato",
    description: "The movies of a CouchPotato.",
    info_url: "https://couchpota.to",
    list_type: ListType::Program,
    min_refresh: std::time::Duration::from_secs(30 * 60),
    serves: &[ListKind::Movie],
    fields: || {
        vec![
            Field::text("link", "CouchPotato URL", "URL to access your CouchPotato.", "http://localhost").required(),
            Field::number("port", "CouchPotato port", "Port your CouchPotato uses.", 1..=65535, 5050),
            Field::text(
                "urlBase",
                "URL base",
                "If you have CouchPotato behind a reverse proxy put the base path here, for example couchpotato. Leave blank for none.",
                "",
            )
            .advanced(),
            Field::password("apiKey", "API key", "The API key of your CouchPotato (Settings > General).").required(),
            Field::checkbox("onlyActive", "Only wanted", "Only add wanted movies.", true),
        ]
    },
    source: || Box::new(CouchPotato),
};

struct CouchPotato;

fn base(s: &Value) -> String {
    let url_base = text(s, "urlBase").trim_matches('/');
    let url_base = if url_base.is_empty() { String::new() } else { format!("/{url_base}") };
    format!("{}:{}", text(s, "link").trim_end_matches('/'), number(s, "port")) + &url_base
}

#[async_trait::async_trait]
impl Source for CouchPotato {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> =
            util::web_address("link", text(s, "link")).err().into_iter().collect();
        if text(s, "apiKey").is_empty() {
            out.push(("apiKey".into(), "must not be empty".into()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let service = format!("{}:{}", text(s, "link").trim_end_matches('/'), number(s, "port"));
        let allow = ReadAllowlist::builder("couchpotato")
            .get("movie list", r"(/[^/]+)*/api/[^/]+/movie\.list/?")
            .build();
        let http = cx
            .http
            .for_service("import list couchpotato", &service, allow)
            .map_err(|e| Error::from_http("CouchPotato", e))?;
        let status = if flag(s, "onlyActive") { "?status=active" } else { "" };
        let url = format!("{}/api/{}/movie.list/{status}", base(s), text(s, "apiKey"));
        let answer = cx.json_with(&http, &url, &[("accept", "application/json")]).await?;
        if int(&answer["total"]).unwrap_or(0) == 0 {
            return Ok(Fetched::default());
        }
        let mut items = Vec::new();
        for movie in answer["movies"].as_array().into_iter().flatten() {
            let (Some(kind), Some(releases)) = (movie["type"].as_str(), movie["releases"].as_array()) else {
                continue;
            };
            // Movies that are not done: with no release at all (CouchPotato did not find
            // it), or with none that finished.
            let wanted = if releases.is_empty() {
                kind == "movie"
            } else {
                !releases.iter().any(|r| matches!(r["status"].as_str(), Some("done" | "seeding")))
            };
            if !wanted {
                continue;
            }
            let item = ListItem {
                others: Default::default(),
                parts: Vec::new(),
                tmdb_id: int(&movie["info"]["tmdb_id"]).filter(|id| *id > 0),
                imdb_id: util::imdb_id(&string(&movie["info"]["imdb"])),
                title: string(&movie["title"]),
                year: int(&movie["info"]["year"]).map(|y| y as i32),
            };
            if item.is_valid() {
                items.push(item);
            }
        }
        Ok(Fetched::of(util::capped(items, MAX_ITEMS)))
    }
}
