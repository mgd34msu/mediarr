//! Prijevodi-Online: Croatian, Serbian and Bosnian subtitles through its API, with a `po_`
//! key. A download is fetched with a ticket asked for first; paid translations spend tokens
//! and are only offered when allowed.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked_as, jarr, jbool, jint, jstr, re, release_matches, simple};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct PrijevodiOnline;

const API: &str = "https://www.prijevodi-online.org/api/v1";

fn site_language(code: &str) -> Option<&'static str> {
    match code {
        "hr" => Some("hr"),
        "sr" | "sr-cyr" => Some("sr"),
        "bs" => Some("bs"),
        _ => None,
    }
}

fn year_of(date: &str) -> Option<i32> {
    date.get(..4)?.parse().ok()
}

impl PrijevodiOnline {
    fn key(&self, cx: &Cx) -> PResult<String> {
        let key = cx.text("api_key");
        if key.is_empty() {
            return Err(cx.config_error("the Prijevodi-Online API key is not set"));
        }
        if !key.starts_with("po_") {
            return Err(cx.config_error("the Prijevodi-Online API key must start with \"po_\""));
        }
        Ok(key)
    }

    async fn send(&self, cx: &Cx, build: impl Fn() -> PResult<Req>, retry: bool) -> PResult<Vec<u8>> {
        let key = self.key(cx)?;
        let attempts = if retry { 3 } else { 1 };
        let mut response = None;
        for attempt in 1..=attempts {
            let req = build()?
                .header("Authorization", &format!("Bearer {key}"))
                .header("Accept", "application/json")
                .header("User-Agent", "Bazarr");
            match cx.send_any(req).await {
                Ok(r) => {
                    response = Some(r);
                    break;
                }
                Err(e) if attempt == attempts => return Err(e),
                Err(_) => tokio::time::sleep(Duration::from_secs_f64(2.0 * attempt as f64)).await,
            }
        }
        let Some(response) = response else { return Err(cx.err(ProviderErrorKind::Connection, "no answer")) };
        let status = response.status().as_u16();
        let retry_after = response
            .headers()
            .get("Retry-After")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("unknown")
            .to_string();
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if status < 400 {
            return Ok(bytes);
        }
        let body: Value = serde_json::from_slice(&bytes).unwrap_or(Value::Null);
        let (code, message) = match body.get("error").filter(|e| e.is_object()) {
            Some(e) => (jstr(e, "code"), jstr(e, "message")),
            None => (String::new(), String::from_utf8_lossy(&bytes).chars().take(200).collect()),
        };
        let detail = format!("HTTP {status} {code}: {message}").trim().to_string();
        Err(match (status, code.as_str()) {
            (401, _) => cx.err(
                ProviderErrorKind::Authentication,
                format!("Prijevodi-Online rejected the API key ({detail})"),
            ),
            (403, "Tracking/TicketInvalid") => {
                cx.err(ProviderErrorKind::Other, format!("the download ticket was rejected ({detail})"))
            }
            (403, _) => cx.err(
                ProviderErrorKind::Forbidden,
                format!("the API key lacks the required permission ({detail})"),
            ),
            (429, _) => cx.err(
                ProviderErrorKind::TooManyRequests,
                format!("rate limit reached, Retry-After {retry_after} seconds"),
            ),
            (503, _) => cx.err(
                ProviderErrorKind::ServiceUnavailable,
                format!("Prijevodi-Online is unavailable ({detail})"),
            ),
            (_, "Tokens/InsufficientBalance" | "Tokens/SpendLocked") => {
                cx.err(ProviderErrorKind::DownloadLimitExceeded, format!("tokens cannot be spent ({detail})"))
            }
            _ => cx.err(ProviderErrorKind::Other, format!("API error ({detail})")),
        })
    }

    async fn json(&self, cx: &Cx, path: &str, params: &[(&str, String)]) -> PResult<Value> {
        let url = format!("{API}{path}");
        let bytes =
            self.send(cx, || Ok(cx.get(&url)?.query(params).timeout(Duration::from_secs(15))), true).await?;
        let value: Value = serde_json::from_slice(&bytes)
            .map_err(|_| cx.parse_error("Prijevodi-Online returned a body that is not JSON"))?;
        if !value.is_object() {
            return Err(cx.parse_error("Prijevodi-Online returned an unexpected JSON body"));
        }
        Ok(value)
    }

    async fn items(&self, cx: &Cx, path: &str, key: &str, params: &[(&str, String)]) -> PResult<Vec<Value>> {
        let mut items = Vec::new();
        let mut page = 1;
        loop {
            let mut p = params.to_vec();
            p.push(("page", page.to_string()));
            p.push(("perPage", "100".into()));
            let data = self.json(cx, path, &p).await?;
            let section = data.get(key).cloned().unwrap_or(Value::Null);
            let batch = jarr(&section, "items").to_vec();
            let empty = batch.is_empty();
            items.extend(batch);
            if empty || items.len() as i64 >= jint(&section, "total").unwrap_or(0) {
                return Ok(items);
            }
            page += 1;
        }
    }

    async fn find(&self, cx: &Cx, video: &Video) -> PResult<Option<Value>> {
        let (path, key, tmdb, imdb) = if video.is_episode() {
            ("/series", "series", video.series_tmdb_id, video.series_imdb_id.clone())
        } else {
            ("/movies", "movies", video.tmdb_id, video.imdb_id.clone())
        };
        if let Some(tmdb) = tmdb {
            for item in self.items(cx, path, key, &[("tmdbId", tmdb.to_string())]).await? {
                if jstr(&item, "tmdbId") == tmdb.to_string() {
                    return Ok(Some(item));
                }
            }
        }
        for title in video.titles() {
            let items = self.items(cx, path, key, &[("search", title.clone())]).await?;
            if let Some(imdb) = &imdb
                && let Some(item) = items.iter().find(|i| &jstr(i, "imdbId") == imdb)
            {
                return Ok(Some(item.clone()));
            }
            let wanted = simple(&title);
            for item in items {
                let same = wanted == simple(&jstr(&item, "title"))
                    || wanted == simple(&jstr(&item, "originalTitle"));
                let year_ok = video.is_episode()
                    || video.year.is_none()
                    || year_of(&jstr(&item, "releaseDate")).is_none_or(|y| Some(y) == video.year);
                if same && year_ok {
                    return Ok(Some(item));
                }
            }
        }
        Ok(None)
    }

    fn usable(&self, cx: &Cx, item: &Value, languages: &[SubLang]) -> Option<(SubLang, bool)> {
        if jstr(item, "status") != "approved" || jbool(item, "isRevoked") || !jbool(item, "isPublished") {
            return None;
        }
        let paid = jbool(item, "behindTokens") && !jbool(item, "isPurchased");
        if paid && !cx.flag("allow_paid_translations") {
            return None;
        }
        let code = site_language(&jstr(item, "languageCode"))?;
        let hi = jbool(item, "hearingImpaired");
        // Serbo-Croatian asked for takes any of them.
        let language = if languages.iter().any(|l| l.language.code2 == "sh") {
            Language::from_code2("sh")?
        } else {
            Language::from_code2(code)?
        };
        Some((asked_as(languages, &language, false, hi)?, paid))
    }
}

#[async_trait::async_trait]
impl Provider for PrijevodiOnline {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("prijevodionline", "Prijevodi Online", "https://www.prijevodi-online.org")
            .message("API key required, in the form po_... Paid translations spend tokens from your account when downloaded.")
            .languages(&["hr", "sr", "bs", "sh"])
            .kinds(BOTH)
            .fields(vec![
                F::password("api_key", "API key"),
                F::switch("allow_paid_translations", "Allow paid translations (downloading one spends tokens from your account)", false),
            ])
            .required(&["api_key"])
            .read_posts(&["^/api/v1/downloads/ticket$"])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(found_item) = self.find(cx, video).await? else { return Ok(Vec::new()) };
        let id = jstr(&found_item, "id");
        let mut out = Vec::new();
        let titles_match = |names: [String; 2]| {
            video.titles().iter().any(|t| names.iter().any(|n| !n.is_empty() && simple(n) == simple(t)))
        };
        if video.is_episode() {
            let data = self.json(cx, &format!("/series/{id}/episodes"), &[]).await?;
            let episodes = data.get("episodes").map(|e| jarr(e, "items").to_vec()).unwrap_or_default();
            let Some(episode) = episodes.iter().find(|e| {
                jint(e, "seasonNumber").map(|s| s as i32) == video.season
                    && jint(e, "episodeNumber").map(|n| n as i32) == video.episode
            }) else {
                return Ok(Vec::new());
            };
            let items = self
                .items(cx, "/translations/series", "translations", &[("episodeId", jstr(episode, "id"))])
                .await?;
            let year = year_of(&jstr(&found_item, "premiereDate"));
            for item in items {
                let Some((lang, paid)) = self.usable(cx, &item, languages) else { continue };
                let releases: Vec<String> = re(r"[/\r\n]+")
                    .split(&jstr(&item, "description"))
                    .map(str::trim)
                    .filter(|r| !r.is_empty())
                    .map(str::to_string)
                    .collect();
                let mut matches = Vec::new();
                if video.series_imdb_id.as_deref().is_some_and(|i| i == jstr(&found_item, "imdbId")) {
                    matches.push("series_imdb_id");
                }
                if video.series_tmdb_id.is_some_and(|t| t.to_string() == jstr(&found_item, "tmdbId")) {
                    matches.push("series_tmdb_id");
                }
                if titles_match([jstr(&item, "seriesTitle"), jstr(&item, "seriesOriginalTitle")]) {
                    matches.push("series");
                }
                if year.is_some() && year == video.year {
                    matches.push("year");
                }
                if jint(&item, "seasonNumber").map(|s| s as i32) == video.season {
                    matches.push("season");
                }
                if jint(&item, "episodeNumber").map(|e| e as i32) == video.episode {
                    matches.push("episode");
                }
                let tid = jstr(&item, "id");
                let mut found = Found::new("prijevodionline", tid.clone(), lang)
                    .releases(releases.clone())
                    .link(format!("{API}/translations/series/{tid}/download"))
                    .matched(&matches)
                    .data(json!({ "section": "series", "path": "translations/series", "paid": paid }));
                found.matches.extend(release_matches(video, &releases));
                if paid {
                    found.releases.insert(0, "paid".into());
                }
                out.push(found);
            }
        } else {
            let items =
                self.items(cx, "/translations/movies", "movieTranslations", &[("movieId", id)]).await?;
            for item in items {
                let Some((lang, paid)) = self.usable(cx, &item, languages) else { continue };
                let release = ["title", "fileName"]
                    .iter()
                    .map(|f| re(r"(?i)\.(zip|rar)$").replace(&jstr(&item, f), "").trim().to_string())
                    .find(|n| !n.is_empty())
                    .unwrap_or_else(|| jstr(&item, "releaseFormatName"));
                let mut matches = Vec::new();
                if video.imdb_id.as_deref().is_some_and(|i| i == jstr(&found_item, "imdbId")) {
                    matches.push("imdb_id");
                }
                if video.tmdb_id.is_some_and(|t| t.to_string() == jstr(&found_item, "tmdbId")) {
                    matches.push("tmdb_id");
                }
                if titles_match([jstr(&item, "movieTitle"), jstr(&item, "movieOriginalTitle")]) {
                    matches.push("title");
                }
                if jint(&item, "movieYear").is_some_and(|y| Some(y as i32) == video.year) {
                    matches.push("year");
                }
                let tid = jstr(&item, "id");
                let mut found = Found::new("prijevodionline", tid.clone(), lang)
                    .release(release)
                    .link(format!("{API}/translations/movies/{tid}/download"))
                    .matched(&matches)
                    .data(json!({ "section": "movie", "path": "translations/movies", "paid": paid }));
                if paid {
                    found.releases.insert(0, "paid".into());
                }
                out.push(found);
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let id: i64 = found.id.parse().map_err(|_| cx.parse_error("the translation id is not a number"))?;
        let body = json!({ "section": found.data_str("section"), "translationIds": [id] });
        let ticket_url = format!("{API}/downloads/ticket");
        let bytes = self
            .send(cx, || Ok(cx.post(&ticket_url)?.json(&body).timeout(Duration::from_secs(15))), false)
            .await?;
        let answer: Value = serde_json::from_slice(&bytes).map_err(|e| cx.parse_error(e))?;
        let outcome = answer.get("download").cloned().unwrap_or(Value::Null);
        if jstr(&outcome, "outcome") != "ticket" {
            let refusal = outcome.get("refusal").cloned().unwrap_or(Value::Null);
            let reason = jstr(&refusal, "reason");
            return Err(match reason.as_str() {
                "cooldown" => cx.err(
                    ProviderErrorKind::TooManyRequests,
                    format!("download cooldown: retry after {} seconds", jstr(&refusal, "retryAfterSeconds")),
                ),
                "daily_cap" | "movie_cap" => cx.err(
                    ProviderErrorKind::DownloadLimitExceeded,
                    format!("{reason} reached, resets at {}", jstr(&refusal, "resetsAt")),
                ),
                "blocked" | "temporarily_blocked" => cx.err(
                    ProviderErrorKind::IpAddressBlocked,
                    format!(
                        "downloads blocked ({reason}, cause {}): {}",
                        jstr(&refusal, "cause"),
                        jstr(&refusal, "message")
                    ),
                ),
                _ => cx.err(ProviderErrorKind::Other, format!("the download was refused: {reason}")),
            });
        }
        let ticket = jstr(&outcome, "ticket");
        let url = format!("{API}/{}/{}/download", found.data_str("path"), found.id);
        let bytes = self
            .send(
                cx,
                || Ok(cx.get(&url)?.query(&[("ticket", ticket.as_str())]).timeout(Duration::from_secs(30))),
                false,
            )
            .await?;
        if crate::archive::kind(&bytes).is_none() {
            return Err(cx.err(
                ProviderErrorKind::SubtitleUnavailable,
                format!("unrecognized archive format for subtitle {}", found.id),
            ));
        }
        Ok(bytes)
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        self.json(cx, "/movies", &[("search", "test".to_string()), ("perPage", "1".into())]).await?;
        Ok("The API key was accepted".into())
    }
}
