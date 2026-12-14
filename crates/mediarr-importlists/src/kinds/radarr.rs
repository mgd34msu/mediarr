//! Another Radarr, Sonarr or Lidarr: the movies, series or artists it tracks, optionally only those of some
//! quality profiles, tags or root folders. Only reading requests are sent to it
//! (`GET /api/v3/...`), and in safe mode only those its read allowlist names.

use mediarr_http::HttpClient;
use mediarr_http::allowlist::services;
use serde_json::{Value, json};

use super::util::{self, int, string};
use super::{ActionOutcome, Context, Fetched, Implementation, MAX_ITEMS, Source};
use crate::error::{Error, Result};
use crate::fields::{Field, text, texts};
use crate::model::{ListItem, ListKind, ListType};

/// What tells one program of the family from the other.
struct Program {
    name: &'static str,
    /// The resource of its titles: `movie`, `series`.
    resource: &'static str,
    /// The key of a title's id at the provider titles are added by, and the provider.
    id_key: &'static str,
    scheme: &'static str,
    port: u16,
    /// The version of its API: `v3`, `v1`.
    api: &'static str,
    /// The key of a title's name.
    name_key: &'static str,
}

const RADARR_PROGRAM: Program = Program {
    name: "Radarr",
    resource: "movie",
    id_key: "tmdbId",
    scheme: "tmdb",
    port: 7878,
    api: "v3",
    name_key: "title",
};
const SONARR_PROGRAM: Program = Program {
    name: "Sonarr",
    resource: "series",
    id_key: "tvdbId",
    scheme: "tvdb",
    port: 8989,
    api: "v3",
    name_key: "title",
};
const LIDARR_PROGRAM: Program = Program {
    name: "Lidarr",
    resource: "artist",
    id_key: "foreignArtistId",
    scheme: "musicbrainz",
    port: 8686,
    api: "v1",
    name_key: "artistName",
};

fn fields(program: &Program) -> Vec<Field> {
    let (name, port) = (program.name, program.port);
    let titles = match program.resource {
        "movie" => "movies",
        "artist" => "artists",
        _ => "series",
    };
    let mut out = vec![
        Field::text(
            "baseUrl",
            "Full URL",
            &format!(
                "The address of the other {name}, including the URL base if it has one, for example http://127.0.0.1:{port}."
            ),
            "",
        )
        .required(),
        Field::password("apiKey", "API key", &format!("The API key of the other {name} (Settings > General)."))
            .required(),
        Field::multi_from_action(
            "profileIds",
            "Quality profiles",
            &format!("Only {titles} of these quality profiles. Left empty: all."),
            "getProfiles",
        ),
        Field::multi_from_action(
            "tagIds",
            "Tags",
            &format!("Only {titles} with any of these tags. Left empty: all."),
            "getTags",
        ),
        Field::multi_from_action(
            "rootFolderPaths",
            "Root folders",
            &format!("Only {titles} in these root folders. Left empty: all."),
            "getRootFolders",
        ),
    ];
    if program.resource == "series" {
        out.insert(
            2,
            Field::checkbox(
                "syncSeasonMonitoring",
                "Sync season monitoring",
                &format!("Sync season monitoring from the other {name}. When on, 'Monitor' is ignored."),
                false,
            ),
        );
    }
    out
}

/// Whether each season of a series of the other program is monitored.
fn seasons_of(series: &Value) -> Vec<(i32, bool)> {
    series["seasons"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|season| {
            let number = int(&season["seasonNumber"])?;
            Some((number as i32, season["monitored"].as_bool().unwrap_or(false)))
        })
        .collect()
}

pub const RADARR: Implementation = Implementation {
    id: "RadarrImport",
    name: "Radarr",
    description: "The movies of another Radarr.",
    info_url: "https://radarr.video",
    list_type: ListType::Program,
    min_refresh: std::time::Duration::from_secs(15 * 60),
    serves: &[ListKind::Movie],
    fields: || fields(&RADARR_PROGRAM),
    source: || Box::new(Radarr(&RADARR_PROGRAM)),
};

pub const LIDARR: Implementation = Implementation {
    id: "LidarrImport",
    name: "Lidarr",
    description: "The artists of another Lidarr.",
    info_url: "https://lidarr.audio",
    list_type: ListType::Program,
    min_refresh: std::time::Duration::from_secs(15 * 60),
    serves: &[ListKind::Music],
    fields: || fields(&LIDARR_PROGRAM),
    source: || Box::new(Radarr(&LIDARR_PROGRAM)),
};

pub const SONARR: Implementation = Implementation {
    id: "SonarrImport",
    name: "Sonarr",
    description: "The series of another Sonarr.",
    info_url: "https://sonarr.tv",
    list_type: ListType::Program,
    min_refresh: std::time::Duration::from_secs(15 * 60),
    serves: &[ListKind::Series],
    fields: || fields(&SONARR_PROGRAM),
    source: || Box::new(Radarr(&SONARR_PROGRAM)),
};

struct Radarr(&'static Program);

fn client(cx: &Context, s: &Value, program: &Program) -> Result<(HttpClient, String)> {
    let base = text(s, "baseUrl").trim_end_matches('/').to_string();
    util::web_address("baseUrl", &base).map_err(|(_, m)| Error::invalid(format!("the address {m}")))?;
    let http = cx
        .http
        .for_service(&format!("import list {}", program.name.to_lowercase()), &base, services::arr())
        .map_err(|e| Error::from_http(&format!("the other {}", program.name), e))?;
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
        let program = self.0;
        let (http, base) = client(cx, s, program)?;
        let key = text(s, "apiKey");
        let answer = cx
            .json_with(
                &http,
                &format!("{base}/api/{}/{}?excludeLocalCovers=true", program.api, program.resource),
                &[("x-api-key", key), ("accept", "application/json")],
            )
            .await?;
        let movies = answer.as_array().ok_or_else(|| {
            Error::fetch(format!(
                "the other {} did not answer with a list of {}",
                program.name, program.resource
            ))
        })?;
        let (profiles, tags, roots) =
            (texts(s, "profileIds"), texts(s, "tagIds"), texts(s, "rootFolderPaths"));
        let sync_seasons =
            program.resource == "series" && s["syncSeasonMonitoring"].as_bool().unwrap_or(false);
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
                if program.scheme == "musicbrainz" {
                    let id = m[program.id_key].as_str()?;
                    let item = ListItem::artist(&string(&m[program.name_key]), Some(id));
                    return item.others.contains_key("musicbrainz").then_some(item);
                }
                let id = int(&m[program.id_key]).filter(|id| *id > 0)?;
                let item = ListItem {
                    imdb_id: Some(string(&m["imdbId"])).filter(|i| !i.is_empty()),
                    title: string(&m["title"]),
                    year: int(&m["year"]).map(|y| y as i32),
                    parts: if sync_seasons { seasons_of(m) } else { Vec::new() },
                    ..ListItem::default()
                };
                Some(if program.scheme == "tmdb" {
                    ListItem { tmdb_id: Some(id), ..item }
                } else {
                    item.with(program.scheme, Some(id))
                })
            })
            .collect();
        Ok(Fetched::of(util::capped(items, MAX_ITEMS)))
    }

    async fn action(&self, cx: &Context, name: &str, s: &Value, _query: &Value) -> Result<ActionOutcome> {
        if text(s, "apiKey").is_empty() || text(s, "baseUrl").is_empty() {
            return Ok(ActionOutcome::data(json!({ "options": [] })));
        }
        let (http, base) = client(cx, s, self.0)?;
        let headers = [("x-api-key", text(s, "apiKey")), ("accept", "application/json")];
        let (path, value, label) = match name {
            "getProfiles" => ("qualityprofile", "id", "name"),
            "getTags" => ("tag", "id", "label"),
            "getRootFolders" => ("rootfolder", "path", "path"),
            other => return Err(Error::invalid(format!("this kind of list has no action named {other}"))),
        };
        let answer = cx.json_with(&http, &format!("{base}/api/{}/{path}", self.0.api), &headers).await?;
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
