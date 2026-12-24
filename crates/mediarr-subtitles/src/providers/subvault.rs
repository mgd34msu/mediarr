//! SubVault: an API of TV subtitles by TVDB id, in Addic7ed's language names.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{jarr, jstr, re};
use super::{Cx, EPISODES, Found, PResult, Provider, ProviderInfo};
use crate::language::{Language, SubLang};
use crate::video::{Video, equivalent_release_groups, sanitize_release_group};

#[derive(Debug)]
pub struct Subvault;

const BASE: &str = "https://api.subvault.tv";

/// Whether the video's release group, or one that releases the same cuts, is among what a
/// subtitle says it fits. SubVault often gives nothing but group names.
fn names_the_group(video: &Video, releases: &[String]) -> bool {
    let Some(group) = video.release_group.as_deref().map(sanitize_release_group) else { return false };
    equivalent_release_groups(&group).iter().filter(|g| !g.is_empty()).any(|group| {
        let word = re(&format!(r"\b{}\b", regex::escape(group)));
        releases.iter().any(|release| word.is_match(&sanitize_release_group(release)))
    })
}

/// Addic7ed's name of a language, which SubVault takes.
fn addic7ed_name(language: &Language) -> String {
    match language.code2 {
        "ca" => "Català".into(),
        "zh" => "Chinese (Simplified)".into(),
        "eu" => "Euskera".into(),
        "gl" => "Galego".into(),
        "el" => "Greek".into(),
        "ms" => "Malay".into(),
        "pb" => "Portuguese (Brazilian)".into(),
        _ => language.name.to_string(),
    }
}

/// What one call of the API answered.
enum Answer {
    Body(Value),
    Missing,
    /// The API asked to wait (423).
    Locked,
}

enum Outcome {
    Done(Vec<Found>),
    /// The API asked to wait (423).
    Locked,
}

impl Subvault {
    async fn call(&self, cx: &Cx, url: &str) -> PResult<Answer> {
        let response =
            cx.send_any(cx.get(url)?.header("User-Agent", "Bazarr").timeout(Duration::from_secs(30))).await?;
        match response.status().as_u16() {
            404 => Ok(Answer::Missing),
            423 => Ok(Answer::Locked),
            s if (200..300).contains(&s) => {
                Ok(response.json::<Value>().await.map_or(Answer::Missing, Answer::Body))
            }
            _ => Err(cx.status_error(response.status(), response).await),
        }
    }

    async fn attempt(&self, cx: &Cx, video: &Video, tvdb: i64, languages: &[SubLang]) -> PResult<Outcome> {
        let shows = match self.call(cx, &format!("{BASE}/shows/external/tvdb/{tvdb}")).await? {
            Answer::Body(v) => jarr(&v, "shows").to_vec(),
            Answer::Missing => return Ok(Outcome::Done(Vec::new())),
            Answer::Locked => return Ok(Outcome::Locked),
        };
        let (season, episode) = (video.season.unwrap_or(0), video.episode.unwrap_or(0));
        let mut asked: Vec<Language> = Vec::new();
        for l in languages {
            if !asked.iter().any(|a| a.code2 == l.language.code2) {
                asked.push(l.language);
            }
        }
        let mut out = Vec::new();
        for language in asked {
            let name = addic7ed_name(&language);
            for show in &shows {
                let id =
                    show.get("id").map(|v| v.to_string().trim_matches('"').to_string()).unwrap_or_default();
                let url =
                    format!("{BASE}/subtitles/get/{id}/{season}/{episode}/{}", super::util::encode(&name));
                let subtitles = match self.call(cx, &url).await? {
                    Answer::Body(v) => jarr(&v, "matchingSubtitles").to_vec(),
                    Answer::Missing => return Ok(Outcome::Done(Vec::new())),
                    Answer::Locked => return Ok(Outcome::Locked),
                };
                let tvdb_matching = show.get("tvDbId").and_then(Value::as_i64) == Some(tvdb);
                for sub in subtitles {
                    if sub.get("completed").and_then(Value::as_bool) != Some(true) {
                        continue;
                    }
                    let hi = sub.get("hearingImpaired").and_then(Value::as_bool).unwrap_or(false);
                    let Some(lang) = super::util::asked_as(languages, &language, false, hi) else { continue };
                    let mut releases: Vec<String> = jstr(&sub, "version")
                        .split(',')
                        .map(|v| v.trim().to_string())
                        .filter(|v| !v.is_empty())
                        .collect();
                    let info = releases.join("\n");
                    releases
                        .extend(jarr(&sub, "qualities").iter().filter_map(Value::as_str).map(str::to_string));
                    let mut matches = vec!["title", "series", "season", "episode", "tvdb_id"];
                    if tvdb_matching {
                        matches.push("year");
                    }
                    if names_the_group(video, &releases) {
                        matches.push("release_group");
                    }
                    let id = sub
                        .get("subtitleId")
                        .map(|v| v.to_string().trim_matches('"').to_string())
                        .unwrap_or_default();
                    let link = format!("{BASE}{}", jstr(&sub, "downloadUri"));
                    out.push(
                        Found::new("subvault", id, lang)
                            .release(info)
                            .releases(releases)
                            .link(link.clone())
                            .matched(&matches)
                            .data(json!({ "url": link })),
                    );
                }
            }
        }
        Ok(Outcome::Done(out))
    }
}

#[async_trait::async_trait]
impl Provider for Subvault {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subvault", "SubVault", "https://subvault.tv")
            .describe("TV subtitles by TVDB id")
            .languages(&[
                "pb", "ar", "az", "bn", "bs", "bg", "ca", "cs", "da", "de", "el", "en", "eu", "fa", "fi",
                "fr", "gl", "he", "hr", "hu", "hy", "id", "it", "ja", "ko", "mk", "ms", "nl", "no", "pl",
                "pt", "ro", "ru", "sk", "sl", "es", "sq", "sr", "sv", "th", "tr", "uk", "vi", "zh",
            ])
            .kinds(EPISODES)
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(tvdb) = video.series_tvdb_id else { return Ok(Vec::new()) };
        for attempt in 0..3 {
            match self.attempt(cx, video, tvdb, languages).await? {
                Outcome::Done(found) => return Ok(found),
                Outcome::Locked if attempt < 2 => tokio::time::sleep(Duration::from_secs(30)).await,
                Outcome::Locked => {}
            }
        }
        Ok(Vec::new())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        cx.bytes_of(
            cx.get(&found.data_str("url"))?.header("User-Agent", "Bazarr").timeout(Duration::from_secs(30)),
        )
        .await
    }
}
