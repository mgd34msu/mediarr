//! Subtis: Spanish subtitles for films, found by the file's hash, its size, its name, and
//! last by a looser name match.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked, encode, jstr};
use super::{Cx, Found, MOVIES, PResult, Provider, ProviderInfo};
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct Subtis;

const API: &str = "https://api.subt.is/v1";
const AGENT: &str = "Bazarr/Subtis/0.9.2";

impl Subtis {
    async fn fetch(&self, cx: &Cx, url: &str) -> PResult<Option<(String, String)>> {
        let req = cx
            .get(url)?
            .header("User-Agent", AGENT)
            .header("Accept", "application/json")
            .timeout(Duration::from_secs(10));
        let response = match cx.send_any(req).await {
            Ok(r) => r,
            Err(e) if matches!(e.kind, crate::error::ProviderErrorKind::Configuration) => return Err(e),
            Err(_) => return Ok(None),
        };
        if !response.status().is_success() {
            return Ok(None);
        }
        let Ok(data) = serde_json::from_str::<Value>(&response.text().await.unwrap_or_default()) else {
            return Ok(None);
        };
        let Some(subtitle) = data.get("subtitle").filter(|s| s.is_object()) else { return Ok(None) };
        let link = jstr(subtitle, "subtitle_link");
        if link.is_empty() {
            return Ok(None);
        }
        let mut title = data.get("title").map(|t| jstr(t, "title_name")).unwrap_or_default();
        if title.is_empty() {
            title = "Unknown".into();
        }
        Ok(Some((link, title)))
    }
}

#[async_trait::async_trait]
impl Provider for Subtis {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subtis", "Subtis", "https://subt.is")
            .describe("Spanish Subtitles Provider for Movies")
            .message("No configuration required. Spanish subtitles only.")
            .languages(&["es"])
            .kinds(MOVIES)
            .hashes(&["opensubtitles"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "es") else { return Ok(Vec::new()) };
        let filename = video.file_name();
        if filename.is_empty() {
            return Ok(Vec::new());
        }
        let mut steps: Vec<(String, bool, &str)> = Vec::new();
        if let Some(hash) = video.hashes.get("opensubtitles") {
            steps.push((format!("{API}/subtitle/find/file/hash/{hash}"), true, "hash"));
        }
        if video.size > 0 {
            steps.push((format!("{API}/subtitle/find/file/bytes/{}", video.size), true, "bytes"));
        }
        let encoded = encode(&filename).replace('+', "%20");
        steps.push((format!("{API}/subtitle/find/file/name/{encoded}"), true, "name"));
        steps.push((format!("{API}/subtitle/file/alternative/{encoded}"), false, "alternative"));
        for (url, synced, method) in steps {
            if let Some((link, title)) = self.fetch(cx, &url).await? {
                let release =
                    if synced { title.trim().to_string() } else { format!("{} [fuzzy match]", title.trim()) };
                let mut found = Found::new("subtis", url.clone(), lang)
                    .release(release)
                    .link(url)
                    .data(json!({ "url": link, "method": method }));
                // Subtis is asked for this very file, so its hash match is not checked against
                // the release name, which would take the points away again.
                if method == "hash" {
                    found = found.matched(&["hash"]);
                    found.own_matches = true;
                }
                return Ok(vec![found]);
            }
        }
        Ok(Vec::new())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        cx.bytes_of(
            cx.get(&found.data_str("url"))?.header("User-Agent", AGENT).timeout(Duration::from_secs(30)),
        )
        .await
    }
}
