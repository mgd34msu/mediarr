//! SubsDump: a self-hosted archive of Subscene's subtitles (D3lphi3r/SubsDump), searched on
//! its v1 API by IMDb id, or by title.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked_as, jarr, jbool, jint, jstr};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct SubsDump;

const CODES: &[&str] = &[
    "ara", "aze", "bel", "ben", "bos", "bul", "cat", "ces", "dan", "deu", "ell", "eng", "epo", "est", "eus",
    "fas", "fin", "fra", "heb", "hin", "hrv", "hun", "hye", "ind", "isl", "ita", "jpn", "kal", "kan", "kat",
    "khm", "kin", "kor", "kur", "lav", "lit", "mal", "mkd", "mni", "mon", "msa", "mya", "nep", "nld", "nor",
    "pan", "pol", "por", "pus", "ron", "rus", "sin", "slk", "slv", "som", "spa", "sqi", "srp", "sun", "swa",
    "swe", "tam", "tel", "tgl", "tha", "tur", "ukr", "urd", "vie", "yor", "zho",
];

fn code_of(language: &Language) -> Option<String> {
    if language.code2 == "pb" {
        return Some("por-BR".into());
    }
    CODES.contains(&language.code3).then(|| language.code3.to_string())
}

impl SubsDump {
    fn base(&self, cx: &Cx) -> PResult<String> {
        let base = cx.text("base_url");
        if base.is_empty() {
            return Err(cx.config_error("the SubsDump base URL is required"));
        }
        let parsed = url::Url::parse(&base)
            .map_err(|_| cx.config_error("the SubsDump base URL must begin with http:// or https://"))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
            return Err(cx.config_error("the SubsDump base URL must begin with http:// or https://"));
        }
        if !parsed.username().is_empty()
            || parsed.password().is_some()
            || parsed.query().is_some()
            || parsed.fragment().is_some()
        {
            return Err(
                cx.config_error("the SubsDump base URL cannot contain credentials, a query, or a fragment")
            );
        }
        Ok(base.trim_end_matches('/').to_string())
    }

    async fn fetch(&self, cx: &Cx, path: &str, params: &[(&str, String)], timeout: u64) -> PResult<Vec<u8>> {
        let mut req = cx
            .get(&format!("{}{path}", self.base(cx)?))?
            .header("Accept", "application/json")
            .header("User-Agent", "Bazarr SubsDump")
            .query(params)
            .timeout(Duration::from_secs(timeout));
        let key = cx.text("api_key");
        if !key.is_empty() {
            req = req.header("X-API-Key", &key);
        }
        let response = cx.send_any(req).await?;
        match response.status().as_u16() {
            401 | 403 => {
                return Err(cx.err(ProviderErrorKind::Authentication, "SubsDump rejected the API key"));
            }
            503 => return Err(cx.err(ProviderErrorKind::ServiceUnavailable, "SubsDump is not ready")),
            200 => {}
            other => return Err(cx.err(ProviderErrorKind::Other, format!("SubsDump returned HTTP {other}"))),
        }
        Ok(response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec())
    }

    async fn json(&self, cx: &Cx, path: &str, params: &[(&str, String)], timeout: u64) -> PResult<Value> {
        let bytes = self.fetch(cx, path, params, timeout).await?;
        if bytes.len() > 2 * 1024 * 1024 {
            return Err(cx.err(ProviderErrorKind::Other, "the SubsDump response exceeded the size limit"));
        }
        let value: Value =
            serde_json::from_slice(&bytes).map_err(|_| cx.parse_error("SubsDump returned malformed JSON"))?;
        if !value.is_object() {
            return Err(cx.parse_error("SubsDump returned an unexpected response"));
        }
        Ok(value)
    }

    fn valid(record: &Value, code: &str) -> Option<i64> {
        let id = record.get("id")?.as_i64().filter(|i| *i >= 1)?;
        record.get("media")?.get("title")?.as_str()?;
        if record.get("language")?.get("code")?.as_str()? != code {
            return None;
        }
        if !record.get("releases")?.as_array()?.iter().all(|r| r.is_string()) {
            return None;
        }
        let links = record.get("links")?;
        (jstr(links, "page") == format!("/subtitles/{id}")
            && jstr(links, "content") == format!("/api/v1/subtitles/{id}/content"))
        .then_some(id)
    }
}

#[async_trait::async_trait]
impl Provider for SubsDump {
    fn info(&self) -> ProviderInfo {
        let mut codes: Vec<&'static str> =
            CODES.iter().filter_map(|c| Language::from_code3(c)).map(|l| l.code2).collect();
        codes.push("pb");
        ProviderInfo::new("subsdump", "SubsDump", "https://github.com/D3lphi3r/SubsDump")
            .describe("Connect to a self-hosted SubsDump instance for fast subtitle search and downloads from your local Subscene archive.")
            .languages(&codes)
            .kinds(BOTH)
            .fields(vec![F::text("base_url", "Base URL"), F::password("api_key", "API Key (optional)")])
            .required(&["base_url"])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let base = self.base(cx)?;
        let mut out = Vec::new();
        for language in super::util::asked_languages(languages) {
            let Some(code) = code_of(&language) else { continue };
            let mut params: Vec<(&str, String)> =
                vec![("language", code.clone()), ("per_page", "100".into())];
            if let Some(scene) = video.scene_name.as_deref().filter(|s| !s.is_empty()) {
                params.push(("release", scene.chars().take(512).collect()));
            }
            let path = if video.is_episode() {
                let (s, e) = (video.season.unwrap_or(0), video.episode.unwrap_or(0));
                if let Some(imdb) = &video.series_imdb_id {
                    format!("/api/v1/series/{imdb}/seasons/{s}/episodes/{e}/subtitles")
                } else {
                    params.extend([
                        ("title", video.title.clone()),
                        ("media_type", "episode".into()),
                        ("season", s.to_string()),
                        ("episode", e.to_string()),
                    ]);
                    "/api/v1/subtitles".into()
                }
            } else {
                if let Some(year) = video.year {
                    params.push(("year", year.to_string()));
                }
                if let Some(imdb) = &video.imdb_id {
                    format!("/api/v1/movies/{imdb}/subtitles")
                } else {
                    params.extend([("title", video.title.clone()), ("media_type", "movie".into())]);
                    "/api/v1/subtitles".into()
                }
            };
            let payload = self.json(cx, &path, &params, 30).await?;
            let records = payload
                .get("subtitles")
                .and_then(|s| s.as_array())
                .ok_or_else(|| cx.parse_error("the SubsDump response is missing subtitles"))?;
            for record in records {
                let Some(id) = Self::valid(record, &code) else { continue };
                let hi = jbool(record, "hearing_impaired");
                let Some(lang) = asked_as(languages, &language, false, hi) else { continue };
                let media = &record["media"];
                let title = jstr(media, "title");
                let mut matches = Vec::new();
                if video.is_episode() {
                    if title.to_lowercase() == video.title.to_lowercase() {
                        matches.push("series");
                    }
                    if jint(media, "season").map(|s| s as i32) == video.season {
                        matches.push("season");
                    }
                    if jint(media, "episode").map(|e| e as i32) == video.episode {
                        matches.push("episode");
                    }
                } else {
                    if title.to_lowercase() == video.title.to_lowercase() {
                        matches.push("title");
                    }
                    if jint(media, "year").is_some_and(|y| Some(y as i32) == video.year) {
                        matches.push("year");
                    }
                }
                let releases: Vec<String> =
                    jarr(record, "releases").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
                out.push(
                    Found::new("subsdump", id.to_string(), lang)
                        .releases(releases)
                        .link(format!("{base}/subtitles/{id}"))
                        .uploader(jstr(record, "uploader"))
                        .matched(&matches)
                        .data(json!({ "content": format!("/api/v1/subtitles/{id}/content") })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = self.fetch(cx, &found.data_str("content"), &[], 30).await?;
        if bytes.is_empty() || bytes.len() > 10 * 1024 * 1024 {
            return Err(cx.err(ProviderErrorKind::Other, "SubsDump returned an invalid subtitle file"));
        }
        Ok(super::util::fix_line_ending(bytes))
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let info = self.json(cx, "/api/v1/info", &[], 10).await?;
        if jstr(&info, "name") != "SubsDump" || jstr(&info, "api_version") != "v1" {
            return Err(cx.config_error("the server does not provide the SubsDump v1 API"));
        }
        Ok("SubsDump v1 answered".into())
    }
}
