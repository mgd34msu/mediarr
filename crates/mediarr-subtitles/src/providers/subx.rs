//! SubX: an API over Subdivx, for Spanish (Spain) and Latin American Spanish subtitles. It
//! needs an API key.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked, jarr, jint, jstr, re};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct Subx;

const BASE: &str = "https://subx-api.duckdns.org";

fn sanitize_series(title: &str) -> String {
    re(r"\s+").replace_all(&re(r"[._]+").replace_all(title, " "), " ").trim().to_string()
}

impl Subx {
    fn key(&self, cx: &Cx) -> PResult<String> {
        let key = cx.text("api_key");
        if key.is_empty() {
            return Err(cx.config_error("a SubX API key is needed"));
        }
        Ok(key)
    }

    async fn query(
        &self,
        cx: &Cx,
        query: &str,
        video: &Video,
        season: Option<i32>,
        episode: Option<i32>,
        languages: &[SubLang],
    ) -> PResult<Vec<Found>> {
        let kind = if video.is_episode() { "episode" } else { "movie" };
        let mut params: Vec<(&str, String)> = vec![("limit", "200".into()), ("video_type", kind.into())];
        if let Some(imdb) = &video.imdb_id {
            params.push(("imdb_id", imdb.clone()));
        } else if !query.is_empty() {
            params.push(("title", query.into()));
        } else {
            return Ok(Vec::new());
        }
        if let Some(year) = video.year {
            params.push(("year", year.to_string()));
        }
        let key = self.key(cx)?;
        let mut data: Option<Value> = None;
        for attempt in 0..3u32 {
            let req = cx
                .get(&format!("{BASE}/api/subtitles/search"))?
                .header("Authorization", &format!("Bearer {key}"))
                .header("User-Agent", "Sub-Zero/2")
                .query(&params)
                .timeout(Duration::from_secs(10));
            let response = match cx.send_any(req).await {
                Ok(r) => r,
                Err(_) if attempt < 2 => {
                    tokio::time::sleep(Duration::from_secs(2u64.pow(attempt))).await;
                    continue;
                }
                Err(_) => return Ok(Vec::new()),
            };
            let status = response.status().as_u16();
            match status {
                400 | 404 => return Ok(Vec::new()),
                401 => return Err(cx.config_error("the SubX API key was refused")),
                429 if attempt < 2 => {
                    let wait = response
                        .headers()
                        .get("Retry-After")
                        .and_then(|v| v.to_str().ok())
                        .and_then(|v| v.parse().ok())
                        .unwrap_or(60 * (attempt as u64 + 1));
                    tokio::time::sleep(Duration::from_secs(wait.min(300))).await;
                    continue;
                }
                429 => {
                    return Err(cx.err(ProviderErrorKind::ApiThrottled, "the SubX rate limit was exceeded"));
                }
                500.. if attempt < 2 => {
                    tokio::time::sleep(Duration::from_secs(2u64.pow(attempt))).await;
                    continue;
                }
                500.. => return Ok(Vec::new()),
                _ => {}
            }
            let header = |name: &str| {
                response.headers().get(name).and_then(|v| v.to_str().ok()).and_then(|v| v.parse::<i64>().ok())
            };
            let (remaining, limit, reset) =
                (header("X-RateLimit-Remaining"), header("X-RateLimit-Limit"), header("X-RateLimit-Reset"));
            let text = response.text().await.map_err(|e| cx.transport_error(e))?;
            data = serde_json::from_str(&text).ok();
            if let (Some(remaining), Some(limit)) = (remaining, limit)
                && (remaining as f64) < limit as f64 * 0.2
            {
                let now = chrono::Utc::now().timestamp();
                let wait = reset.map(|r| (r - now).max(0)).unwrap_or(2);
                tokio::time::sleep(Duration::from_secs(wait.min(120) as u64)).await;
            }
            break;
        }
        let Some(data) = data else { return Ok(Vec::new()) };
        let spain = re(r"(?i)españa|ib[eé]rico|castellano|gallego|castilla|europ[ae]");
        let make = |item: &Value| -> Option<Found> {
            let id = jstr(item, "id");
            let mut page = jstr(item, "page_url");
            if page.is_empty() && !id.is_empty() {
                page = format!("{BASE}/api/subtitles/{id}");
            }
            let description = jstr(item, "description");
            let code = if spain.is_match(&description.to_lowercase()) { "es" } else { "ea" };
            let lang = asked(languages, code)?;
            let mut release = jstr(item, "title").trim().to_string();
            if !description.is_empty() {
                release = format!("{release} | {description}");
            }
            let item_season = jint(item, "season").map(|s| s as i32);
            let item_episode = jint(item, "episode").map(|e| e as i32);
            let mut matches: Vec<&str> = Vec::new();
            if video.is_episode() {
                matches.extend(["title", "series", "year"]);
                if item_season == video.season {
                    matches.push("season");
                }
                if item_episode.is_none() || item_episode == video.episode {
                    matches.push("episode");
                }
            } else {
                matches.extend(["title", "year"]);
            }
            let mut uploader = jstr(item, "uploader_name");
            if uploader.is_empty() {
                uploader = "unknown".into();
            }
            Some(
                Found::new("subx", page.clone(), lang)
                    .release(release)
                    .link(page)
                    .uploader(uploader)
                    .matched(&matches)
                    .data(json!({ "url": format!("{BASE}/api/subtitles/{id}/download") })),
            )
        };
        let mut out = Vec::new();
        let mut packs = Vec::new();
        for item in jarr(&data, "items") {
            let item_season = jint(item, "season").map(|s| s as i32);
            let item_episode = jint(item, "episode").map(|e| e as i32);
            if season.is_some() && item_season != season {
                continue;
            }
            if let Some(ep) = episode {
                if item_episode == Some(ep) {
                } else if item_episode.is_none() && item_season == season {
                    packs.push(item);
                    continue;
                } else {
                    continue;
                }
            }
            out.extend(make(item));
        }
        if episode.is_some() && out.is_empty() {
            out.extend(packs.into_iter().filter_map(make));
        }
        Ok(out)
    }
}

#[async_trait::async_trait]
impl Provider for Subx {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subx", "SubX", BASE)
            .describe("SubX API is a search and download API for Subdivx, a LatAm Spanish / Spanish Subtitles Provider")
            .message("API key required. Get your key from SubX website: https://subx-api.duckdns.org/")
            .languages(&["es", "ea"])
            .kinds(BOTH)
            .fields(vec![F::password("api_key", "API Key")])
            .required(&["api_key"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut titles = video.titles();
        titles.retain(|t| !t.is_empty());
        titles.truncate(4);
        for (i, raw) in titles.iter().enumerate() {
            if i > 0 {
                tokio::time::sleep(Duration::from_secs(1)).await;
            }
            let found = if video.is_episode() {
                let title = sanitize_series(raw);
                let (s, e) = (video.season.unwrap_or(0), video.episode.unwrap_or(0));
                let mut found = self
                    .query(
                        cx,
                        &format!("{title} S{s:02}E{e:02}"),
                        video,
                        video.season,
                        video.episode,
                        languages,
                    )
                    .await?;
                if found.is_empty() {
                    found = self
                        .query(cx, &format!("{title} S{s:02}"), video, video.season, None, languages)
                        .await?;
                }
                if found.is_empty() {
                    found = self.query(cx, &title, video, video.season, None, languages).await?;
                }
                found
            } else {
                self.query(cx, raw, video, None, None, languages).await?
            };
            if !found.is_empty() {
                return Ok(found);
            }
        }
        Ok(Vec::new())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let req = cx
            .get(&found.data_str("url"))?
            .header("Authorization", &format!("Bearer {}", self.key(cx)?))
            .timeout(Duration::from_secs(30));
        let bytes = cx.bytes_of(req).await.map_err(|e| {
            cx.err(ProviderErrorKind::ApiThrottled, format!("the download failed: {}", e.message))
        })?;
        if crate::archive::kind(&bytes).is_none() {
            return Err(cx.err(ProviderErrorKind::ApiThrottled, "unknown or unsupported archive format"));
        }
        Ok(bytes)
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let req = cx
            .get(&format!("{BASE}/api/subtitles/search"))?
            .header("Authorization", &format!("Bearer {}", self.key(cx)?))
            .query(&[("title", "test"), ("limit", "1"), ("video_type", "movie")]);
        let response = cx.send_any(req).await?;
        match response.status().as_u16() {
            401 => Err(cx.config_error("the SubX API key was refused")),
            _ => Ok(format!("SubX answered {}", response.status())),
        }
    }
}
