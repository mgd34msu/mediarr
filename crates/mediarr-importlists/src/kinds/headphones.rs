//! A Headphones: the artists it tracks (upstream Lidarr's `HeadphonesImport`). Only its
//! index is read (`/api?cmd=getIndex`), and in safe mode only what the read allowlist names.

use mediarr_http::ReadAllowlist;
use serde_json::Value;

use super::util::{self, string};
use super::{Context, Fetched, Implementation, MAX_ITEMS, Source};
use crate::error::{Error, Result};
use crate::fields::{Field, text};
use crate::model::{ListItem, ListKind, ListType};

pub const HEADPHONES: Implementation = Implementation {
    id: "HeadphonesImport",
    name: "Headphones",
    description: "The artists of a Headphones.",
    info_url: "https://github.com/rembo10/headphones",
    list_type: ListType::Program,
    min_refresh: std::time::Duration::from_secs(15 * 60),
    serves: &[ListKind::Music],
    fields: || {
        vec![
            Field::text(
                "baseUrl",
                "Headphones URL",
                "The address of the Headphones, with its URL base.",
                "http://localhost:8181/",
            )
            .required(),
            Field::password("apiKey", "API key", "The API key of the Headphones (Settings > Web Interface).")
                .required(),
        ]
    },
    source: || Box::new(Headphones),
};

struct Headphones;

#[async_trait::async_trait]
impl Source for Headphones {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> =
            util::web_address("baseUrl", text(s, "baseUrl")).err().into_iter().collect();
        if text(s, "apiKey").is_empty() {
            out.push(("apiKey".into(), "must not be empty".into()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let base = text(s, "baseUrl").trim_end_matches('/').to_string();
        util::web_address("baseUrl", &base).map_err(|(_, m)| Error::invalid(format!("the address {m}")))?;
        let allow = ReadAllowlist::builder("headphones").get("index", r"(/[^/]+)*/api/?").build();
        let http = cx
            .http
            .for_service("import list headphones", &base, allow)
            .map_err(|e| Error::from_http("Headphones", e))?;
        let mut address = url::Url::parse(&format!("{base}/api"))
            .map_err(|_| Error::invalid("the Headphones address is not valid"))?;
        address.query_pairs_mut().append_pair("cmd", "getIndex").append_pair("apikey", text(s, "apiKey"));
        let answer = cx.json_with(&http, address.as_str(), &[("accept", "application/json")]).await?;
        let artists = answer
            .as_array()
            .ok_or_else(|| Error::fetch("Headphones did not answer with a list of artists"))?;
        let items = artists
            .iter()
            .map(|a| {
                let id = a["ArtistID"].as_str().or(a["ArtistId"].as_str());
                ListItem::artist(&string(&a["ArtistName"]), id)
            })
            .filter(ListItem::is_valid)
            .collect();
        Ok(Fetched::of(util::capped(items, MAX_ITEMS)))
    }
}
