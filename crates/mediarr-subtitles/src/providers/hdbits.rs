//! HDBits.org: subtitles attached to the private tracker's torrents, through its API with the
//! account's username and passkey.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked_as, jarr, jstr, re};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Guess, Video};
use mediarr_releases::ReleaseKind;

#[derive(Debug)]
pub struct HdBits;

const ALLOWED: &[&str] = &[".ass", ".srt", ".zip", ".rar"];

fn language_of(code: &str) -> Option<Language> {
    match code {
        "uk" => Language::from_code2("en"),
        "br" => Language::from_code2("pb"),
        "gr" => Language::from_code2("el"),
        "se" => Language::from_code2("sv"),
        other => Language::parse(other),
    }
}

impl HdBits {
    fn credentials(&self, cx: &Cx) -> PResult<Value> {
        let (user, key) = (cx.text("username"), cx.text("passkey"));
        if user.is_empty() || key.is_empty() {
            return Err(cx.config_error("the username and the passkey are needed"));
        }
        Ok(json!({ "username": user, "passkey": key }))
    }

    async fn post(&self, cx: &Cx, path: &str, body: Value) -> PResult<Value> {
        let req = cx
            .post(&format!("https://hdbits.org/api/{path}"))?
            .header("User-Agent", "Bazarr")
            .json(&body)
            .timeout(Duration::from_secs(30));
        let text = cx.text_of(req).await?;
        Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
    }
}

#[async_trait::async_trait]
impl Provider for HdBits {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("hdbits", "HDBits.org", "https://hdbits.org")
            .describe("Private Tracker Subtitles Provider")
            .message("You must have 2FA enabled and whitelist your IP if you are running from a server.")
            .kinds(BOTH)
            .fields(vec![F::text("username", "Username"), F::password("passkey", "Your profile's passkey")])
            .required(&["username", "passkey"])
            .read_posts(&["^/api/torrents$", "^/api/subtitles$"])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut body = self.credentials(cx)?;
        // What is found is taken to be for the id asked for, so nothing is asked without one.
        let (matches, episode): (&[&str], Option<i32>) = if video.is_movie() {
            let imdb = video.imdb_id.as_deref().unwrap_or_default().trim_start_matches("tt");
            if imdb.is_empty() {
                return Ok(Vec::new());
            }
            body["imdb"] = json!({ "id": imdb });
            (&["imdb_id", "title", "year"], None)
        } else {
            let Some(tvdb) = video.series_tvdb_id else { return Ok(Vec::new()) };
            body["tvdb"] = json!({ "id": tvdb, "season": video.season });
            (&["tvdb_id", "imdb_id", "series", "title", "episode", "season"], video.episode)
        };
        let torrents = self.post(cx, "torrents", body).await?;
        let Some(data) = torrents.get("data").and_then(|d| d.as_array()) else { return Ok(Vec::new()) };
        let ids: Vec<String> = data.iter().map(|t| jstr(t, "id")).collect();
        let filter = re("extra|commentary|lyrics|forced");
        let mut out = Vec::new();
        for (i, id) in ids.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            let mut body = self.credentials(cx)?;
            body["torrent_id"] = json!(id.parse::<i64>().unwrap_or_default());
            let subs = self.post(cx, "subtitles", body).await?;
            for sub in jarr(&subs, "data") {
                let filename = jstr(sub, "filename");
                let title = jstr(sub, "title");
                if !ALLOWED.iter().any(|e| filename.ends_with(e)) {
                    continue;
                }
                let Some(language) = language_of(&jstr(sub, "language")) else { continue };
                if filter.is_match(&title.to_lowercase()) || filter.is_match(&filename.to_lowercase()) {
                    continue;
                }
                let Some(lang) = asked_as(languages, &language, false, false) else { continue };
                if let Some(ep) = episode {
                    let guess = Guess::parse(ReleaseKind::Episode, &title);
                    if !guess.episodes.is_empty() && !guess.episodes.contains(&ep) {
                        continue;
                    }
                }
                let sid = jstr(sub, "id");
                out.push(
                    Found::new("hdbits", format!("hdbits_{sid}"), lang)
                        .release(title)
                        .matched(matches)
                        .data(json!({ "id": sid, "filename": filename })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let key = cx.text("passkey");
        if key.is_empty() {
            return Err(cx.config_error("the passkey is needed"));
        }
        let req = cx
            .get("https://hdbits.org/getdox.php")?
            .header("User-Agent", "Bazarr")
            .query(&[("id", found.data_str("id")), ("passkey", key)]);
        let bytes = cx.bytes_of(req).await?;
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "the download was empty"));
        }
        Ok(bytes)
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let mut body = self.credentials(cx)?;
        body["limit"] = json!(1);
        let answer = self.post(cx, "torrents", body).await?;
        match answer.get("status").and_then(|s| s.as_i64()) {
            Some(0) | None => Ok("HDBits accepted the username and passkey".into()),
            Some(code) => Err(cx.err(
                ProviderErrorKind::Authentication,
                format!("HDBits answered status {code}: {}", jstr(&answer, "message")),
            )),
        }
    }
}
