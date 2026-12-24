//! SubSource: Subscene's successor, through its API with a key of the user's own. Its rate
//! limit headers decide how far apart requests are sent.

use std::time::Duration;

use serde_json::Value;

use super::names::{from_subsource, to_subsource};
use super::util::{asked_as, jarr, jint, jstr};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::error::{ProviderError, ProviderErrorKind};
use crate::language::{Language, SubLang};
use crate::video::{Guess, Video};
use mediarr_releases::ReleaseKind;

#[derive(Debug)]
pub struct SubSource;

const SERVER: &str = "https://api.subsource.net/api/v1/";
const MAX_INLINE_WAIT: f64 = 60.0;
const TITLES_TTL: Duration = Duration::from_secs(6 * 3600);

fn now() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

fn reset_at(response: &mediarr_http::Response) -> Option<f64> {
    let value = response.headers().get("X-RateLimit-Reset")?.to_str().ok()?;
    chrono::DateTime::parse_from_rfc3339(&value.replace('Z', "+00:00"))
        .ok()
        .map(|d| d.timestamp_millis() as f64 / 1000.0)
}

fn is_hi(item: &Value) -> bool {
    if item.get("hearingImpaired").and_then(|v| v.as_bool()).unwrap_or(false) {
        return true;
    }
    let comment = jstr(item, "commentary").to_lowercase();
    if ["hi remove", "non hi", "nonhi", "non-hi", "non-sdh", "non sdh", "nonsdh", "sdh remove"]
        .iter()
        .any(|t| comment.contains(t))
    {
        return false;
    }
    ["_hi_", " hi ", ".hi.", "hi ", " hi", "sdh", "𝓢𝓓𝓗", "_cc_", " cc ", ".cc.", "closed caption"]
        .iter()
        .any(|t| comment.contains(t))
}

fn is_forced(item: &Value) -> bool {
    if item.get("foreignParts").and_then(|v| v.as_bool()).unwrap_or(false) {
        return true;
    }
    let comment = jstr(item, "commentary").to_lowercase();
    comment.contains("forced") || comment.contains("foreign")
}

fn uploader(item: &Value) -> String {
    let id = item.get("uploaderId");
    jarr(item, "contributors")
        .iter()
        .find(|c| c.get("id") == id)
        .map(|c| jstr(c, "displayname"))
        .unwrap_or_default()
}

impl SubSource {
    fn key(&self, cx: &Cx) -> PResult<String> {
        let key = cx.text("apikey");
        if key.is_empty() {
            return Err(cx.config_error("an API key must be given"));
        }
        Ok(key)
    }

    async fn state(&self, cx: &Cx, name: &str) -> f64 {
        cx.recall(name).await.and_then(|v| v.parse().ok()).unwrap_or(0.0)
    }

    /// Waits for the request's turn, or fails when SubSource blocks requests for long.
    async fn throttle(&self, cx: &Cx) -> PResult<()> {
        let at = now();
        let blocked = self.state(cx, "blocked_until").await;
        if blocked - at > MAX_INLINE_WAIT {
            return Err(cx.err(
                ProviderErrorKind::TooManyRequests,
                format!("the rate limit is exceeded, blocked for {} more seconds", (blocked - at).ceil()),
            ));
        }
        let slot = at.max(self.state(cx, "last_sent").await + self.state(cx, "interval").await).max(blocked);
        cx.remember("last_sent", slot.to_string()).await;
        if slot > at {
            tokio::time::sleep(Duration::from_secs_f64(slot - at)).await;
        }
        Ok(())
    }

    async fn record(&self, cx: &Cx, response: &mediarr_http::Response) {
        let Some(remaining) = response
            .headers()
            .get("X-RateLimit-Remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok())
        else {
            return;
        };
        let Some(reset) = reset_at(response) else { return };
        if remaining <= 0 {
            let blocked = self.state(cx, "blocked_until").await.max(reset);
            cx.remember("blocked_until", blocked.to_string()).await;
        }
        let left = reset - now();
        if left > 0.0 {
            cx.remember("interval", (left / remaining.max(1) as f64).to_string()).await;
        }
    }

    async fn checked(&self, cx: &Cx, build: impl Fn() -> PResult<Req>) -> PResult<Vec<u8>> {
        let key = self.key(cx)?;
        for retry in 0..2 {
            let mut response = None;
            for attempt in 0..3 {
                self.throttle(cx).await?;
                match cx
                    .send_any(
                        build()?
                            .header("User-Agent", "Sub-Zero/2")
                            .header("X-API-Key", &key)
                            .timeout(Duration::from_secs(30)),
                    )
                    .await
                {
                    Ok(r) => {
                        response = Some(r);
                        break;
                    }
                    Err(e) if attempt == 2 => return Err(e),
                    Err(_) => tokio::time::sleep(Duration::from_secs(5)).await,
                }
            }
            let Some(response) = response else { continue };
            self.record(cx, &response).await;
            let status = response.status().as_u16();
            if status == 429 {
                let delay = reset_at(&response).map(|r| r - now());
                let body = response.text().await.unwrap_or_default();
                let delay = delay.or_else(|| {
                    serde_json::from_str::<Value>(&body)
                        .ok()
                        .and_then(|v| v.get("retryAfter").and_then(|r| r.as_f64()))
                });
                let wait = delay.map(|d| d.ceil().max(1.0));
                if let Some(wait) = wait {
                    let blocked = self.state(cx, "blocked_until").await.max(now() + wait);
                    cx.remember("blocked_until", blocked.to_string()).await;
                }
                if retry == 0 && wait.is_some_and(|w| w <= MAX_INLINE_WAIT) {
                    continue;
                }
                return Err(cx.err(ProviderErrorKind::TooManyRequests, "the rate limit is exceeded"));
            }
            return match status {
                200 => Ok(response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec()),
                400 => Err(cx.err(ProviderErrorKind::ApiThrottled, "invalid request parameters")),
                401 => Err(cx.err(ProviderErrorKind::Authentication, "authentication required")),
                403 => Err(cx.err(ProviderErrorKind::Forbidden, "access denied")),
                _ => Err(cx.status_error(response.status(), response).await),
            };
        }
        Err(cx.err(ProviderErrorKind::TooManyRequests, "the rate limit is exceeded"))
    }

    async fn payload(&self, cx: &Cx, build: impl Fn() -> PResult<Req>, what: &str) -> PResult<Value> {
        let bytes = self.checked(cx, build).await?;
        let value: Value = serde_json::from_slice(&bytes).map_err(|e| cx.parse_error(e))?;
        if value.get("success") == Some(&Value::Bool(false)) {
            return Err(
                cx.err(ProviderErrorKind::Other, format!("SubSource answered unsuccessfully to {what}"))
            );
        }
        Ok(value)
    }

    async fn title_id(&self, cx: &Cx, video: &Video, imdb: &str) -> PResult<Option<i64>> {
        let season = if video.is_episode() { video.season.filter(|s| *s > 0) } else { None };
        let key = format!("title:{imdb}:{season:?}");
        if let Some(id) = cx.recall_fresh(&key, TITLES_TTL).await.and_then(|v| v.parse().ok()) {
            return Ok(Some(id));
        }
        let search = |params: Vec<(&'static str, String)>| async move {
            let mut params = params;
            if let Some(s) = season {
                params.push(("season", s.to_string()));
            }
            let value = self
                .payload(
                    cx,
                    || Ok(cx.get(&format!("{SERVER}movies/search"))?.query(&params)),
                    &format!("a title search for {}", video.title),
                )
                .await?;
            Ok::<Vec<Value>, super::ProviderError>(jarr(&value, "data").to_vec())
        };
        let mut results = search(vec![("searchType", "imdb".into()), ("imdb", imdb.into())]).await?;
        if results.is_empty() {
            results = search(vec![("searchType", "text".into()), ("q", video.title.to_lowercase())]).await?;
        }
        let titles: Vec<String> =
            video.titles().iter().map(|t| t.to_lowercase()).filter(|t| !t.is_empty()).collect();
        for result in results {
            if result.get("title").is_none() || result.get("releaseYear").is_none() {
                continue;
            }
            let mut names = vec![jstr(&result, "title").to_lowercase()];
            let alternate = jstr(&result, "alternateTitle");
            if !alternate.is_empty() {
                names.push(alternate.to_lowercase());
            }
            if !titles.iter().any(|t| names.iter().any(|n| n.contains(t.as_str()))) {
                continue;
            }
            if video.year.is_none() || video.year.map(i64::from) == jint(&result, "releaseYear") {
                let id = jint(&result, "movieId");
                if let Some(id) = id {
                    cx.remember_fresh(&key, id.to_string()).await;
                }
                return Ok(id);
            }
        }
        Ok(None)
    }
}

#[async_trait::async_trait]
impl Provider for SubSource {
    fn info(&self) -> ProviderInfo {
        let codes: Vec<&'static str> = super::names::SUBSOURCE.iter().map(|(_, c)| *c).collect();
        ProviderInfo::new("subsource", "subsource.net", "https://subsource.net")
            .message("API key is required. You can create your own API key on your Subsource profile page.")
            .languages(&codes)
            .kinds(BOTH)
            .fields(vec![F::password("apikey", "API key")])
            .required(&["apikey"])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let imdb = if video.is_episode() { video.series_imdb_id.clone() } else { video.imdb_id.clone() };
        let Some(imdb) = imdb else { return Ok(Vec::new()) };
        let Some(title_id) = self.title_id(cx, video, &imdb).await? else { return Ok(Vec::new()) };
        let mut names: Vec<String> = languages
            .iter()
            .filter_map(|l| to_subsource(l.language.code2))
            .map(|n| n.to_lowercase())
            .collect();
        names.sort();
        names.dedup();
        if names.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        let mut page = 1;
        loop {
            let mut params: Vec<(&str, String)> = vec![
                ("language", names.join(",")),
                ("limit", "100".into()),
                ("page", page.to_string()),
                ("movieId", title_id.to_string()),
            ];
            if video.is_episode() {
                params.push(("seasonNumber", video.season.unwrap_or(0).to_string()));
                params.push(("episodeNumber", video.episode.unwrap_or(0).to_string()));
            }
            let result = self
                .payload(
                    cx,
                    || Ok(cx.get(&format!("{SERVER}subtitles"))?.query(&params)),
                    &format!("a subtitles search on page {page}"),
                )
                .await?;
            let data = jarr(&result, "data");
            for item in data {
                let name = jstr(item, "language");
                let mut capitalized = name.to_lowercase();
                if let Some(first) = capitalized.get(0..1) {
                    capitalized = format!("{}{}", first.to_uppercase(), &capitalized[1..]);
                }
                let Some(language) = from_subsource(&capitalized).and_then(Language::from_code2) else {
                    continue;
                };
                let (forced, hi) = (is_forced(item), is_hi(item));
                let variants: Vec<&SubLang> =
                    languages.iter().filter(|l| l.language.code2 == language.code2).collect();
                let accepted = variants.iter().any(|v| v.forced == forced && !(v.hi && !hi));
                if !accepted {
                    continue;
                }
                let Some(lang) = asked_as(languages, &language, forced, hi) else { continue };
                let releases: Vec<String> =
                    jarr(item, "releaseInfo").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
                let mut matches = Vec::new();
                if video.is_episode() {
                    let (mut season, mut episode) = (None, None);
                    for release in &releases {
                        if season.is_some() && episode.is_some() {
                            break;
                        }
                        let guess = Guess::parse(ReleaseKind::Episode, release);
                        if season.is_none() {
                            season = guess.season.filter(|s| *s > 0);
                        }
                        if episode.is_none() {
                            episode = guess.episodes.first().copied().filter(|e| *e > 0);
                        }
                    }
                    if season != video.season || episode.is_some_and(|e| Some(e) != video.episode) {
                        continue;
                    }
                    matches.extend(["series", "series_imdb_id"]);
                    if episode.is_none() {
                        matches.push("episode");
                    }
                } else {
                    matches.extend(["title", "imdb_id"]);
                }
                let id = jstr(item, "subtitleId");
                out.push(
                    Found::new("subsource", id, lang)
                        .releases(releases)
                        .link(format!("https://subsource.net{}", jstr(item, "link")))
                        .uploader(uploader(item))
                        .matched(&matches),
                );
            }
            let pages = result.get("pagination").and_then(|p| jint(p, "pages")).unwrap_or(1);
            if data.is_empty() || page >= pages {
                break;
            }
            page += 1;
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = format!("{SERVER}subtitles/{}/download", found.id);
        // What is left of "other" is a refusal of this one file, such as one that is gone.
        let bytes = self.checked(cx, || cx.get(&url)).await.map_err(|e| match e.kind {
            ProviderErrorKind::Other => ProviderError { kind: ProviderErrorKind::SubtitleUnavailable, ..e },
            _ => e,
        })?;
        if crate::archive::kind(&bytes).is_none() {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download is not an archive"));
        }
        Ok(bytes)
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        self.payload(
            cx,
            || {
                Ok(cx
                    .get(&format!("{SERVER}movies/search"))?
                    .query(&[("searchType", "imdb"), ("imdb", "tt0133093")]))
            },
            "a test search",
        )
        .await?;
        Ok("The API key was accepted".into())
    }
}
