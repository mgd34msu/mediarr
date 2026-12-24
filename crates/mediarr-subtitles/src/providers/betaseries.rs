//! BetaSeries: French and English subtitles for episodes, found by TVDB id through its API.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked, jarr, jint, jstr};
use super::{Cx, EPISODES, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct BetaSeries;

const SERVER: &str = "https://api.betaseries.com/";

impl BetaSeries {
    fn token(&self, cx: &Cx) -> PResult<String> {
        let token = cx.text("token");
        if token.is_empty() {
            return Err(cx.config_error("an API key is needed"));
        }
        Ok(token)
    }

    /// Asks the API; `None` when it says the episode is not known.
    async fn ask(&self, cx: &Cx, path: &str, params: &[(&str, String)]) -> PResult<Option<Value>> {
        let req = cx
            .get(&format!("{SERVER}{path}"))?
            .header("User-Agent", "Sub-Zero/2")
            .query(params)
            .timeout(Duration::from_secs(10));
        let response = cx.send_any(req).await?;
        let status = response.status();
        let text = response.text().await.map_err(|e| cx.transport_error(e))?;
        let value: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if status.as_u16() == 400 {
            let code = value.get("errors").and_then(|e| e.get(0)).and_then(|e| jint(e, "code"));
            match code {
                Some(4001) => return Ok(None),
                Some(1001) => {
                    return Err(cx.err(ProviderErrorKind::Authentication, "the API key was refused"));
                }
                _ => {}
            }
        }
        if !status.is_success() {
            return Err(cx.err(
                if status.is_server_error() {
                    ProviderErrorKind::ServiceUnavailable
                } else {
                    ProviderErrorKind::Other
                },
                format!("answered {status}"),
            ));
        }
        if value.is_null() {
            return Err(cx.parse_error("the answer is not JSON"));
        }
        Ok(Some(value))
    }
}

fn language_of(code: &str) -> Option<&'static str> {
    match code.to_lowercase().as_str() {
        "vo" => Some("en"),
        "vf" => Some("fr"),
        _ => None,
    }
}

#[async_trait::async_trait]
impl Provider for BetaSeries {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("betaseries", "BetaSeries", "https://www.betaseries.com")
            .describe("French / English Provider for TV Shows Only")
            .languages(&["fr", "en"])
            .kinds(EPISODES)
            .fields(vec![F::password("token", "API KEY")])
            .required(&["token"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let token = self.token(cx)?;
        let (result, matched) = if let Some(tvdb) = video.tvdb_id {
            let params = [
                ("key", token),
                ("thetvdb_id", tvdb.to_string()),
                ("v", "3.0".into()),
                ("subtitles", "1".into()),
            ];
            (self.ask(cx, "episodes/display", &params).await?, "tvdb_id")
        } else if let Some(series) = video.series_tvdb_id {
            let params = [
                ("key", token),
                ("thetvdb_id", series.to_string()),
                ("season", video.season.unwrap_or(0).to_string()),
                ("episode", video.episode.unwrap_or(0).to_string()),
                ("subtitles", "1".into()),
                ("v", "3.0".into()),
            ];
            (self.ask(cx, "shows/episodes", &params).await?, "series_tvdb_id")
        } else {
            return Ok(Vec::new());
        };
        let Some(result) = result else { return Ok(Vec::new()) };
        if !jarr(&result, "errors").is_empty() {
            return Ok(Vec::new());
        }
        let subs = if let Some(episode) = result.get("episode").filter(|e| e.get("subtitles").is_some()) {
            jarr(episode, "subtitles").to_vec()
        } else if let Some(first) = result.get("episodes").and_then(|e| e.get(0)) {
            jarr(first, "subtitles").to_vec()
        } else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for sub in subs {
            let Some(code) = language_of(&jstr(&sub, "language")) else { continue };
            let Some(lang) = asked(languages, code) else { continue };
            if jstr(&sub, "source") == "seriessub" {
                continue;
            }
            let url = jstr(&sub, "url");
            out.push(
                Found::new("betaseries", jstr(&sub, "id"), lang)
                    .release(jstr(&sub, "file"))
                    .link(url.clone())
                    .matched(&[matched])
                    .data(json!({ "url": url, "group": video.release_group })),
            );
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let response = cx.send_any(cx.get(&found.data_str("url"))?.timeout(Duration::from_secs(10))).await?;
        if response.status().as_u16() == 404 {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the subtitle is no longer there"));
        }
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if archive::kind(&bytes).is_none() {
            return Ok(bytes);
        }
        // From an archive, the file named after the release group, else the first.
        let members: Vec<archive::Member> = archive::members(&bytes)
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
            .into_iter()
            .filter(|m| !m.name.rsplit('/').next().unwrap_or_default().starts_with('.'))
            .collect();
        let group = found.data_str("group");
        let chosen =
            members.iter().find(|m| !group.is_empty() && m.name.contains(&group)).or(members.first());
        chosen
            .map(|m| m.data.clone())
            .ok_or_else(|| cx.err(ProviderErrorKind::SubtitleUnavailable, "the archive holds no subtitle"))
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let token = self.token(cx)?;
        match self
            .ask(cx, "shows/display", &[("key", token), ("thetvdb_id", "81189".into()), ("v", "3.0".into())])
            .await?
        {
            Some(_) => Ok("The API key was accepted".into()),
            None => Ok("The API answered".into()),
        }
    }
}
