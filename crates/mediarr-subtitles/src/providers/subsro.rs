//! Subs.ro: Romanian and English subtitles through its API, found by IMDb id. Several API
//! keys may be given, separated by commas; the next one is used when one is used up.

use serde_json::{Value, json};

use super::util::{asked, jarr, jint, jstr, re};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct SubsRo;

const BASE: &str = "https://api.subs.ro/v1.0";

impl SubsRo {
    fn keys(&self, cx: &Cx) -> PResult<Vec<String>> {
        let keys: Vec<String> =
            cx.text("api_key").split(',').map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
        if keys.is_empty() {
            return Err(cx.config_error("an API key is needed"));
        }
        Ok(keys)
    }

    /// Sends a request with the current key, moving on to the next on 429.
    async fn request(&self, cx: &Cx, build: impl Fn() -> PResult<Req>) -> PResult<mediarr_http::Response> {
        let keys = self.keys(cx)?;
        let mut index: usize = cx.recall("key").await.and_then(|k| k.parse().ok()).unwrap_or(0) % keys.len();
        for attempt in 0..keys.len() {
            let req = build()?.header("Accept", "application/json").header("X-Subs-Api-Key", &keys[index]);
            let response =
                cx.send_any(req).await.map_err(|e| cx.err(ProviderErrorKind::ApiThrottled, e.message))?;
            match response.status().as_u16() {
                429 => {
                    if attempt + 1 < keys.len() {
                        index = (index + 1) % keys.len();
                        cx.remember("key", index.to_string()).await;
                        continue;
                    }
                    return Err(
                        cx.err(ProviderErrorKind::TooManyRequests, "too many requests (all keys used up)")
                    );
                }
                401 => {
                    return Err(cx.err(
                        ProviderErrorKind::Authentication,
                        format!("the API key #{} was refused", index + 1),
                    ));
                }
                500.. => {
                    return Err(cx.err(
                        ProviderErrorKind::ApiThrottled,
                        format!("server error {}", response.status()),
                    ));
                }
                _ => return Ok(response),
            }
        }
        Err(cx.err(ProviderErrorKind::TooManyRequests, "too many requests (all keys used up)"))
    }
}

fn season_of(title: &str, release: &str) -> Option<i32> {
    if let Some(c) = re(r"[Ss]ezon(?:ul)?\s*(\d{1,2})").captures(title) {
        return c.get(1)?.as_str().parse().ok();
    }
    let c = re(r"[Ss]ezon(?:ul)?\s*(\d{1,2})|[Ss](\d{1,2})[Ee]\d+").captures(release)?;
    c.get(1).or(c.get(2))?.as_str().parse().ok()
}

#[async_trait::async_trait]
impl Provider for SubsRo {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subsro", "Subs.ro", "https://subs.ro")
            .describe("Romanian Subtitles Provider")
            .message("API key required. Get your key from Subs.ro website: https://subs.ro/api")
            .languages(&["ro", "en"])
            .kinds(BOTH)
            .fields(vec![F::password("api_key", "API Key")])
            .required(&["api_key"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let imdb = if video.is_episode() { video.series_imdb_id.clone() } else { video.imdb_id.clone() };
        let Some(imdb) = imdb.map(|i| i.trim_start_matches("tt").to_string()).filter(|i| !i.is_empty())
        else {
            return Ok(Vec::new());
        };
        let mut out = Vec::new();
        for code in ["ro", "en"] {
            let Some(lang) = asked(languages, code) else { continue };
            let url = format!("{BASE}/search/imdbid/{imdb}");
            let response = self.request(cx, || Ok(cx.get(&url)?.query(&[("language", code)]))).await?;
            let text = response.text().await.map_err(|e| cx.transport_error(e))?;
            let Ok(data) = serde_json::from_str::<Value>(&text) else { continue };
            if jint(&data, "status") != Some(200) {
                continue;
            }
            for item in jarr(&data, "items") {
                let title = jstr(item, "title");
                let link = jstr(item, "downloadLink");
                if title.is_empty() || link.is_empty() {
                    continue;
                }
                let release = jstr(item, "description");
                let year = jint(item, "year").map(|y| y as i32);
                let season = season_of(&title, &release);
                let mut matches: Vec<&str> = Vec::new();
                if year.is_some() && year == video.year {
                    matches.push("year");
                }
                if video.is_movie() {
                    matches.push("title");
                    if video.imdb_id.is_some() {
                        matches.push("imdb_id");
                    }
                } else {
                    matches.extend(["series", "imdb_id"]);
                    if season.is_some() && season == video.season {
                        matches.extend(["season", "episode"]);
                    }
                }
                let id = jstr(item, "id");
                let releases = vec![format!("{title} {release}").trim().to_string()];
                out.push(
                    Found::new("subsro", if id.is_empty() { link.clone() } else { id }, lang)
                        .releases(releases)
                        .link(link.clone())
                        .matched(&matches)
                        .data(json!({ "url": link })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = found.data_str("url");
        let response = self.request(cx, || cx.get(&url)).await?;
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        Ok(response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec())
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let response = self
            .request(cx, || {
                Ok(cx.get(&format!("{BASE}/search/imdbid/0133093"))?.query(&[("language", "ro")]))
            })
            .await?;
        Ok(format!("The API answered {}", response.status()))
    }
}
