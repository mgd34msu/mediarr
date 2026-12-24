//! AltyaziDB: Turkish and English subtitles through its JSON API, with an API key.

use serde_json::Value;

use super::util::{asked_as, episode_range, jarr, jbool, jint, jstr};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct AltyaziDb;

const SERVER: &str = "https://altyazidb.com/api/v1";
const MAX_PAGES: i64 = 3;

enum Answer {
    Json(Value),
    Bytes(Vec<u8>),
    /// The request was turned down (not found, or refused for this item): nothing here.
    Rejected,
}

impl AltyaziDb {
    fn request(&self, cx: &Cx, url: &str) -> PResult<Req> {
        let key = cx.text("api_key");
        if key.is_empty() {
            return Err(cx.config_error("an API key is needed"));
        }
        Ok(cx.get(url)?.header("User-Agent", "Bazarr").header("X-API-Key", &key))
    }

    async fn checked(&self, cx: &Cx, req: Req, json: bool) -> PResult<Answer> {
        let response = cx.send_any(req).await?;
        let status = response.status().as_u16();
        match status {
            401 => return Err(cx.err(ProviderErrorKind::Authentication, "the API key was refused")),
            403 => return Err(cx.err(ProviderErrorKind::ApiThrottled, "the request was refused with 403")),
            429 => return Err(cx.err(ProviderErrorKind::ApiThrottled, "the API's rate limit was hit")),
            400..=499 => return Ok(Answer::Rejected),
            500.. => {
                return Err(
                    cx.err(ProviderErrorKind::ServiceUnavailable, format!("the service answered {status}"))
                );
            }
            _ => {}
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if json {
            Ok(serde_json::from_slice(&bytes).map(Answer::Json).unwrap_or(Answer::Json(Value::Null)))
        } else {
            Ok(Answer::Bytes(bytes))
        }
    }

    async fn items(&self, cx: &Cx, params: &[(String, String)]) -> PResult<Vec<Value>> {
        let mut items = Vec::new();
        let mut page = 1;
        loop {
            let mut query = params.to_vec();
            if page > 1 {
                query.push(("page".into(), page.to_string()));
            }
            let req = self.request(cx, &format!("{SERVER}/search"))?.query(&query);
            let payload = match self.checked(cx, req, true).await {
                Ok(Answer::Json(v)) => v,
                Ok(_) => break,
                Err(e) if matches!(e.kind, ProviderErrorKind::Connection | ProviderErrorKind::Timeout) => {
                    break;
                }
                Err(e) => return Err(e),
            };
            if payload.get("success") == Some(&Value::Bool(false)) {
                break;
            }
            match payload.get("data") {
                Some(Value::Array(list)) => items.extend(list.iter().cloned()),
                Some(Value::Object(_)) => {
                    let data = &payload["data"];
                    let list = if !jarr(data, "subtitles").is_empty() {
                        jarr(data, "subtitles")
                    } else {
                        jarr(data, "results")
                    };
                    items.extend(list.iter().cloned());
                }
                _ => {}
            }
            let total = payload.get("pagination").and_then(|p| jint(p, "total_pages"));
            match total {
                Some(total) if page < MAX_PAGES && page < total => page += 1,
                _ => break,
            }
        }
        Ok(items)
    }

    fn found(
        item: &Value,
        code: &str,
        video: &Video,
        languages: &[SubLang],
        matched_id: bool,
    ) -> Option<Found> {
        let id = match item.get("id") {
            Some(Value::Null) | None => return None,
            Some(_) => jstr(item, "id"),
        };
        let item_lang = jstr(item, "language");
        let lang_code = if item_lang.is_empty() { code.to_string() } else { item_lang };
        let language = Language::from_code2(&lang_code).filter(|l| matches!(l.code2, "tr" | "en"))?;
        let lang = asked_as(languages, &language, jbool(item, "forced"), jbool(item, "hearing_impaired"))?;
        let mut matches: Vec<&str> = Vec::new();
        if video.is_episode() {
            let season = jint(item, "season").map(|s| s as i32);
            if season != video.season {
                return None;
            }
            let field = jstr(item, "episode");
            let start = jint(item, "episode_start").map(|v| v as i32);
            let end = jint(item, "episode_end").map(|v| v as i32);
            let target = video.episode?;
            if field == "PAKET" || jstr(item, "package_type") == "full" {
                matches.push("episode");
            } else if field.contains('-') || (start.is_some() && end.is_some()) {
                let (a, b) = match (start, end) {
                    (Some(a), Some(b)) => (a, b),
                    _ => episode_range(&field)?,
                };
                if !(a..=b).contains(&target) {
                    return None;
                }
                matches.push("episode");
            } else {
                let episode: i32 = field.trim().parse().ok()?;
                if episode != target {
                    return None;
                }
                matches.push("episode");
            }
            matches.push("season");
            if matched_id && video.series_imdb_id.is_some() {
                matches.extend(["series", "series_imdb_id"]);
                if video.year.is_some() {
                    matches.push("year");
                }
            } else if !matched_id {
                matches.push("series");
            }
        } else if matched_id {
            if video.imdb_id.is_some() {
                matches.push("imdb_id");
            }
            if video.tmdb_id.is_some() {
                matches.push("tmdb_id");
            }
            matches.push("title");
            if video.year.is_some() {
                matches.push("year");
            }
        } else {
            matches.push("title");
        }
        let mut releases: Vec<String> =
            jarr(item, "releases").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
        releases.extend(jarr(item, "versions").iter().map(|v| jstr(v, "file")).filter(|f| !f.is_empty()));
        let mut link = jstr(item, "download_url");
        if link.is_empty() {
            link = jstr(item, "archive_url");
        }
        if link.is_empty() {
            link = format!("{SERVER}/download?sub_id={id}");
        }
        let mut uploader = jstr(item, "translator");
        if uploader.is_empty() {
            uploader = jstr(item, "uploader");
        }
        let fps =
            item.get("fps").and_then(|f| f.as_f64().or_else(|| f.as_str().and_then(|s| s.parse().ok())));
        Some(
            Found::new("altyazidb", id.clone(), lang)
                .releases(releases)
                .link(format!("https://altyazidb.com/index.php?do=subtitle&id={id}"))
                .uploader(uploader)
                .matched(&matches)
                .fps(fps)
                .data(serde_json::json!({ "url": link })),
        )
    }
}

#[async_trait::async_trait]
impl Provider for AltyaziDb {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("altyazidb", "AltyaziDB", "https://altyazidb.com")
            .describe("Turkish Subtitles Provider")
            .message("An API key is required. It can be obtained on AltyaziDB.")
            .languages(&["tr", "en"])
            .kinds(BOTH)
            .fields(vec![F::password("api_key", "API Key")])
            .required(&["api_key"])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut codes: Vec<&str> =
            languages.iter().map(|l| l.language.code2).filter(|c| matches!(*c, "tr" | "en")).collect();
        codes.sort();
        codes.dedup();
        if codes.is_empty() {
            return Ok(Vec::new());
        }
        let mut params: Vec<(String, String)> = Vec::new();
        let mut matched_id = false;
        if video.is_episode() {
            if let Some(imdb) = &video.series_imdb_id {
                params.push(("imdb_id".into(), imdb.clone()));
                matched_id = true;
            } else {
                params.push(("title".into(), video.title.clone()));
                if let Some(year) = video.year {
                    params.push(("year".into(), year.to_string()));
                }
                params.push(("type".into(), "series".into()));
            }
            params.push(("season".into(), video.season.unwrap_or(0).to_string()));
            params.push(("episode".into(), video.episode.unwrap_or(0).to_string()));
        } else if let Some(imdb) = &video.imdb_id {
            params.push(("imdb_id".into(), imdb.clone()));
            matched_id = true;
        } else if let Some(tmdb) = video.tmdb_id {
            params.push(("tmdb_id".into(), tmdb.to_string()));
            matched_id = true;
        } else {
            params.push(("title".into(), video.title.clone()));
            if let Some(year) = video.year {
                params.push(("year".into(), year.to_string()));
            }
            params.push(("type".into(), "movie".into()));
        }
        let mut out = Vec::new();
        for code in codes {
            let mut query = params.clone();
            query.push(("lang".into(), code.into()));
            for item in self.items(cx, &query).await? {
                if let Some(found) = Self::found(&item, code, video, languages, matched_id) {
                    out.push(found);
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let req = self.request(cx, &found.data_str("url"))?;
        match self.checked(cx, req, false).await? {
            Answer::Bytes(bytes) => Ok(bytes),
            _ => Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the subtitle is no longer there")),
        }
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let req = self.request(cx, &format!("{SERVER}/search"))?.query(&[("title", "test"), ("lang", "tr")]);
        match self.checked(cx, req, true).await? {
            Answer::Json(_) | Answer::Rejected => Ok("The API key was accepted".into()),
            Answer::Bytes(_) => Ok("The API answered".into()),
        }
    }
}
