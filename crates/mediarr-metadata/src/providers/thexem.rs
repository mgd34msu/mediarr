//! TheXEM: how the release scene numbers and names series, without a key.
//!
//! Read from `thexem.info/map`, with TVDB identifiers, the way Sonarr reads it. TheXEM
//! publishes no rate limit; it is a small site run by volunteers, and one request a second
//! is what we allow ourselves.

use std::time::Duration;

use serde_json::Value;

use super::{each, number_id, small, text};
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{SceneName, SceneNumber};
use crate::needs::Kind;
use crate::provider::{Host, Info, Provider, SceneMappings};

const API: &str = "https://thexem.info/map";
const ID: &str = "thexem";

static INFO: Info = Info {
    id: ID,
    name: "TheXEM",
    website: "https://thexem.info",
    kinds: &[Kind::Series],
    hosts: &[Host::api("thexem.info", "/map")],
    credentials: &[],
    limit: Limit::new(1, Duration::from_secs(1), "chosen here: TheXEM publishes no limit"),
    asks_for_contact: false,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct TheXem;

/// The `data` of an answer. TheXEM reports a series it has no mapping for as a failure with
/// one of two messages; that is an empty answer, not an error.
fn data(answer: Value) -> Result<Option<Value>> {
    if text(&answer, "result").is_some_and(|result| result.eq_ignore_ascii_case("failure")) {
        let message = text(&answer, "message").unwrap_or_default();
        let nothing = ["no single connection", "no show with the tvdb_id"];
        if nothing.iter().any(|known| message.contains(known)) {
            return Ok(None);
        }
        return Err(Error::unexpected(INFO.name, format!("it reported a failure: {message}")));
    }
    Ok(answer.get("data").cloned())
}

/// A list TheXEM keeps for everybody is not one a series can be missing from: without it,
/// nothing is known about the numbering.
fn failed(error: Error) -> Error {
    match error {
        Error::NotFound(what) => Error::unexpected(INFO.name, format!("it has no {what}")),
        other => other,
    }
}

/// The request for the list of series TheXEM has numbering for.
pub(crate) fn havemap_ask() -> Result<Ask> {
    Ok(Ask::get(API, &["havemap"])?.query("origin", "tvdb"))
}

/// The request for the numbering of one series.
pub(crate) fn all_ask(id: &str) -> Result<Ask> {
    Ok(Ask::get(API, &["all"])?.query("id", id).query("origin", "tvdb"))
}

/// The request for the scene names of every series.
pub(crate) fn names_ask() -> Result<Ask> {
    Ok(Ask::get(API, &["allNames"])?.query("origin", "tvdb").query("seasonNumbers", "1"))
}

/// The series of an answer of `havemap`.
pub(crate) fn mapped_ids(answer: Value) -> Result<Vec<String>> {
    let listed = data(answer)?.unwrap_or_default();
    Ok(listed.as_array().into_iter().flatten().filter_map(|id| id.as_str().map(str::to_string)).collect())
}

async fn mapped(session: &Session) -> Result<Vec<String>> {
    mapped_ids(session.json(Class::SceneMapping, havemap_ask()?).await.map_err(failed)?)
}

#[async_trait::async_trait]
impl Provider for TheXem {
    fn info(&self) -> &Info {
        &INFO
    }

    /// A failure TheXEM reports, other than that it does not map a series, comes with status
    /// 200.
    fn unusable_answer(&self, body: &[u8]) -> Option<String> {
        let answer = serde_json::from_slice(body).ok()?;
        match data(answer) {
            Err(Error::Unexpected { detail, .. }) => Some(detail),
            _ => None,
        }
    }

    async fn test(&self, session: &Session) -> Result<String> {
        Ok(format!("TheXEM lists scene numbering for {} series", mapped(session).await?.len()))
    }

    fn scene_mappings(&self) -> Option<&dyn SceneMappings> {
        Some(self)
    }
}

#[async_trait::async_trait]
impl SceneMappings for TheXem {
    fn scene_scheme(&self) -> &'static str {
        "tvdb"
    }

    /// Every episode TheXEM gives a scene number for. Series it has no mapping for are not
    /// asked about one by one: the list of mapped series is read first.
    async fn scene_numbers(&self, session: &Session, id: &str) -> Result<Vec<SceneNumber>> {
        let id = number_id("TVDB", id)?;
        if !mapped(session).await?.contains(&id) {
            return Ok(Vec::new());
        }
        let found = session.json(Class::SceneMapping, all_ask(&id)?).await.map_err(failed)?;
        let Some(listed) = data(found)? else {
            return Ok(Vec::new());
        };
        Ok(listed
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let (scene, tvdb) = (entry.get("scene")?, entry.get("tvdb")?);
                Some(SceneNumber {
                    season: small(tvdb, "season")?,
                    episode: small(tvdb, "episode")?,
                    absolute: small(tvdb, "absolute"),
                    scene_season: small(scene, "season")?,
                    scene_episode: small(scene, "episode")?,
                    scene_absolute: small(scene, "absolute"),
                })
            })
            .collect())
    }

    /// The names TheXEM lists for the series, each with the season it is used for.
    async fn scene_names(&self, session: &Session, id: &str) -> Result<Vec<SceneName>> {
        let id = number_id("TVDB", id)?;
        let found = session.json(Class::SceneMapping, names_ask()?).await.map_err(failed)?;
        let Some(all) = data(found)? else {
            return Ok(Vec::new());
        };
        let mut names = Vec::new();
        for entry in each(&all, &id) {
            for (title, season) in entry.as_object().into_iter().flatten() {
                let Some(season) = season.as_i64().or_else(|| season.as_str().and_then(|s| s.parse().ok()))
                else {
                    continue;
                };
                // TheXEM lists the second season of Fate/Zero under names that match other
                // series; Sonarr leaves them out, and so do we.
                if id == "79151" && season > 1 {
                    continue;
                }
                names.push(SceneName {
                    title: title.clone(),
                    season: i32::try_from(season).ok().filter(|season| *season >= 0),
                    source: ID.into(),
                });
            }
        }
        Ok(names)
    }
}
