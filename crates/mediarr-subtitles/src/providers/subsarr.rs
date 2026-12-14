//! Subsarr: a self-hosted copy of Subscene's subtitles (slimcdk/subsarr), searched by IMDb id
//! or by title on its API.

use std::time::Duration;

use serde_json::{Value, json};

use super::names::{from_subsarr, to_subsarr};
use super::util::{asked_as, jarr, jbool, jstr, simple};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct Subsarr;

impl Subsarr {
    fn base(&self, cx: &Cx) -> PResult<String> {
        let base = cx.text("base_url");
        if base.is_empty() {
            return Err(cx.config_error("the base URL must be given"));
        }
        if !base.starts_with("http://") && !base.starts_with("https://") {
            return Err(cx.config_error("the base URL must start with http:// or https://"));
        }
        Ok(format!("{}/api/v1", base.trim_end_matches('/')))
    }

    /// Sends a request, tried three times five seconds apart when it cannot be sent.
    async fn get(
        &self,
        cx: &Cx,
        url: &str,
        params: &[(&str, String)],
        timeout: u64,
    ) -> PResult<mediarr_http::Response> {
        let mut last = None;
        for attempt in 0..3 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            let req = cx
                .get(url)?
                .header("User-Agent", "Subliminal/2 Bazarr/1")
                .query(params)
                .timeout(Duration::from_secs(timeout));
            match cx.send_any(req).await {
                Ok(response) => return Ok(response),
                Err(e) => last = Some(e),
            }
        }
        Err(last.unwrap_or_else(|| cx.err(ProviderErrorKind::Connection, "Subsarr could not be reached")))
    }

    async fn items(&self, cx: &Cx, params: &[(&str, String)]) -> PResult<Vec<Value>> {
        let response = self.get(cx, &format!("{}/subtitles/search", self.base(cx)?), params, 30).await?;
        if response.status().as_u16() != 200 {
            return Err(cx.status_error(response.status(), response).await);
        }
        let value: Value = serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .map_err(|e| cx.parse_error(e))?;
        Ok(jarr(&value, "items").to_vec())
    }
}

#[async_trait::async_trait]
impl Provider for Subsarr {
    fn info(&self) -> ProviderInfo {
        let mut codes: Vec<&'static str> = super::names::SUBSOURCE.iter().map(|(_, c)| *c).collect();
        codes.extend(["rw", "pa", "su", "yo"]);
        ProviderInfo::new("subsarr", "Subsarr", "https://github.com/slimcdk/subsarr")
            .describe("Self-hosted Subscene subtitle provider. (requires slimcdk/subsarr https://github.com/slimcdk/subsarr)")
            .languages(&codes)
            .kinds(BOTH)
            .fields(vec![F::text("base_url", "Base URL")])
            .required(&["base_url"])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let (title, imdb) = if video.is_episode() {
            (video.title.clone(), video.series_imdb_id.clone())
        } else {
            (video.title.clone(), video.imdb_id.clone())
        };
        let mut names: Vec<String> = languages.iter().filter_map(|l| to_subsarr(l.language.code2)).collect();
        names.sort();
        names.dedup();
        let mut out = Vec::new();
        for name in names {
            let mut params: Vec<(&str, String)> =
                vec![("language", name.clone()), ("per_page", "100".into())];
            if video.is_episode() {
                params.push(("season", video.season.unwrap_or(0).to_string()));
                params.push(("episode", video.episode.unwrap_or(0).to_string()));
            }
            let mut items = Vec::new();
            if let Some(imdb) = &imdb {
                let mut p = params.clone();
                p.push(("imdb_id", imdb.clone()));
                if video.is_movie()
                    && let Some(year) = video.year
                {
                    p.push(("year", year.to_string()));
                }
                items = self.items(cx, &p).await?;
            }
            if items.is_empty() && !title.is_empty() {
                let mut p = params.clone();
                p.push(("query", title.clone()));
                items = self.items(cx, &p).await?;
            }
            for item in items {
                let Some(language) = from_subsarr(&jstr(&item, "language")).and_then(Language::from_code2)
                else {
                    continue;
                };
                let hi = jbool(&item, "hi");
                let Some(lang) = asked_as(languages, &language, false, hi) else { continue };
                let releases: Vec<String> =
                    jarr(&item, "releases").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
                let releases = if releases.is_empty() { vec![jstr(&item, "filename")] } else { releases };
                let item_title = jstr(&item, "title");
                let mut matches = Vec::new();
                if !item_title.is_empty() && simple(&item_title) == simple(&video.title) {
                    matches.push(if video.is_episode() { "series" } else { "title" });
                }
                if video.is_episode() {
                    matches.extend(["season", "episode"]);
                }
                let url = jstr(&item, "download_url");
                out.push(
                    Found::new("subsarr", jstr(&item, "id"), lang)
                        .releases(releases)
                        .matched(&matches)
                        .data(json!({ "url": url })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let response = self.get(cx, &found.data_str("url"), &[], 30).await?;
        if response.status().as_u16() != 200 {
            return Err(cx.err(
                ProviderErrorKind::Other,
                format!("the download failed with status {}", response.status()),
            ));
        }
        Ok(super::util::fix_line_ending(response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec()))
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let response = self.get(cx, &format!("{}/info", self.base(cx)?), &[], 10).await?;
        if response.status().as_u16() == 200 {
            Ok("Subsarr answered".into())
        } else {
            Err(cx.err(
                ProviderErrorKind::ServiceUnavailable,
                format!("Subsarr answered {}", response.status()),
            ))
        }
    }
}
