//! Another Radarr: the movies it tracks, optionally only those of some quality profiles,
//! tags or root folders. Only reading requests are sent to it (`GET /api/v3/...`), and in
//! safe mode only those its read allowlist names.

use mediarr_http::HttpClient;
use mediarr_http::allowlist::services;
use serde_json::{Value, json};

use super::util::{self, int, string};
use super::{ActionOutcome, Context, Fetched, Implementation, MAX_ITEMS, Source};
use crate::error::{Error, Result};
use crate::fields::{Field, text, texts};
use crate::model::{ListItem, ListKind, ListType};

pub const RADARR: Implementation = Implementation {
    id: "RadarrImport",
    name: "Radarr",
    description: "The movies of another Radarr.",
    info_url: "https://radarr.video",
    list_type: ListType::Program,
    min_refresh: std::time::Duration::from_secs(15 * 60),
    serves: &[ListKind::Movie],
    fields: || {
        vec![
            Field::text(
                "baseUrl",
                "Full URL",
                "The address of the other Radarr, including the URL base if it has one, for example http://127.0.0.1:7878.",
                "",
            )
            .required(),
            Field::password("apiKey", "API key", "The API key of the other Radarr (Settings > General).").required(),
            Field::multi_from_action(
                "profileIds",
                "Quality profiles",
                "Only movies of these quality profiles. Left empty: all.",
                "getProfiles",
            ),
            Field::multi_from_action("tagIds", "Tags", "Only movies with any of these tags. Left empty: all.", "getTags"),
            Field::multi_from_action(
                "rootFolderPaths",
                "Root folders",
                "Only movies in these root folders. Left empty: all.",
                "getRootFolders",
            ),
        ]
    },
    source: || Box::new(Radarr),
};

struct Radarr;

fn client(cx: &Context, s: &Value) -> Result<(HttpClient, String)> {
    let base = text(s, "baseUrl").trim_end_matches('/').to_string();
    util::web_address("baseUrl", &base).map_err(|(_, m)| Error::invalid(format!("the address {m}")))?;
    let http = cx
        .http
        .for_service("import list radarr", &base, services::arr())
        .map_err(|e| Error::from_http("the other Radarr", e))?;
    Ok((http, base))
}

#[async_trait::async_trait]
impl Source for Radarr {
    fn validate(&self, s: &Value) -> Vec<(String, String)> {
        let mut out: Vec<(String, String)> =
            util::web_address("baseUrl", text(s, "baseUrl")).err().into_iter().collect();
        if text(s, "apiKey").is_empty() {
            out.push(("apiKey".into(), "must not be empty".into()));
        }
        out
    }

    async fn fetch(&self, cx: &Context, s: &Value) -> Result<Fetched> {
        let (http, base) = client(cx, s)?;
        let key = text(s, "apiKey");
        let answer = cx
            .json_with(
                &http,
                &format!("{base}/api/v3/movie?excludeLocalCovers=true"),
                &[("x-api-key", key), ("accept", "application/json")],
            )
            .await?;
        let movies = answer
            .as_array()
            .ok_or_else(|| Error::fetch("the other Radarr did not answer with a list of movies"))?;
        let (profiles, tags, roots) =
            (texts(s, "profileIds"), texts(s, "tagIds"), texts(s, "rootFolderPaths"));
        let items = movies
            .iter()
            .filter(|m| {
                profiles.is_empty()
                    || int(&m["qualityProfileId"]).is_some_and(|p| profiles.contains(&p.to_string()))
            })
            .filter(|m| {
                tags.is_empty()
                    || m["tags"]
                        .as_array()
                        .is_some_and(|t| t.iter().filter_map(int).any(|t| tags.contains(&t.to_string())))
            })
            .filter(|m| {
                let path = string(&m["path"]).to_lowercase();
                roots.is_empty() || roots.iter().any(|r| path.contains(&r.to_lowercase()))
            })
            .filter_map(|m| {
                ListItem::tmdb(
                    int(&m["tmdbId"]).unwrap_or(0),
                    &string(&m["title"]),
                    int(&m["year"]).map(|y| y as i32),
                )
            })
            .collect();
        Ok(Fetched::of(util::capped(items, MAX_ITEMS)))
    }

    async fn action(&self, cx: &Context, name: &str, s: &Value, _query: &Value) -> Result<ActionOutcome> {
        if text(s, "apiKey").is_empty() || text(s, "baseUrl").is_empty() {
            return Ok(ActionOutcome::data(json!({ "options": [] })));
        }
        let (http, base) = client(cx, s)?;
        let headers = [("x-api-key", text(s, "apiKey")), ("accept", "application/json")];
        let (path, value, label) = match name {
            "getProfiles" => ("api/v3/qualityprofile", "id", "name"),
            "getTags" => ("api/v3/tag", "id", "label"),
            "getRootFolders" => ("api/v3/rootfolder", "path", "path"),
            other => return Err(Error::invalid(format!("this kind of list has no action named {other}"))),
        };
        let answer = cx.json_with(&http, &format!("{base}/{path}"), &headers).await?;
        let mut options: Vec<(String, String)> = answer
            .as_array()
            .into_iter()
            .flatten()
            .map(|o| {
                let v = o[value]
                    .as_str()
                    .map(str::to_string)
                    .or_else(|| int(&o[value]).map(|i| i.to_string()))
                    .unwrap_or_default();
                (v, string(&o[label]))
            })
            .filter(|(v, _)| !v.is_empty())
            .collect();
        options.sort_by_key(|(_, l)| l.to_lowercase());
        Ok(ActionOutcome::data(json!({
            "options": options.into_iter().map(|(v, l)| json!({ "value": v, "name": l })).collect::<Vec<_>>()
        })))
    }
}
