//! Subtitulamos.tv: English and Spanish subtitles for series, read from its show pages.

use std::time::Duration;

use serde_json::json;

use super::util::{all, asked, attr, doc_all, first, fix_line_ending, jstr, parse_html, text};
use super::{Cx, EPISODES, Found, PResult, Provider, ProviderInfo};
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct SubtitulamosTv;

const SERVER: &str = "https://www.subtitulamos.tv";

/// The page reached by following the choice labelled `label` in a list of choices, unless it
/// is already the selected one; none when there is no such choice.
fn choice(page: &str, list: &str, label: &str) -> Option<Option<String>> {
    let html = parse_html(page);
    let a = doc_all(&html, &format!("{list} a")).into_iter().find(|a| text(*a).trim() == label)?;
    let selected = attr(a, "class").is_some_and(|c| c.split_whitespace().any(|c| c == "selected"));
    Some(if selected { None } else { attr(a, "href") })
}

#[async_trait::async_trait]
impl Provider for SubtitulamosTv {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subtitulamostv", "Subtitulamos.tv", SERVER)
            .describe("Spanish Subtitles Provider")
            .languages(&["en", "es"])
            .kinds(EPISODES)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let (Some(season), Some(episode)) = (video.season, video.episode) else { return Ok(Vec::new()) };
        let get = |url: String| async move {
            cx.send(cx.get(&url)?.header("User-Agent", "Sub-Zero/2").timeout(Duration::from_secs(10))).await
        };
        let result = cx
            .json_of(
                cx.get(&format!("{SERVER}/search/query"))?
                    .header("User-Agent", "Sub-Zero/2")
                    .query(&[("q", video.title.as_str())])
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        let mut out = Vec::new();
        for show in result.as_array().map(Vec::as_slice).unwrap_or_default() {
            if jstr(show, "show_name").to_lowercase() != video.title.to_lowercase() {
                continue;
            }
            let id = show.get("show_id").map(|v| v.to_string()).unwrap_or_default();
            let response = get(format!("{SERVER}/shows/{id}")).await?;
            let mut url = response.url().to_string();
            let mut page = response.text().await.map_err(|e| cx.transport_error(e))?;
            for (list, label) in
                [("#season-choices", season.to_string()), ("#episode-choices", episode.to_string())]
            {
                let Some(next) = choice(&page, list, &label) else {
                    page.clear();
                    break;
                };
                if let Some(href) = next {
                    let response = get(format!("{SERVER}{href}")).await?;
                    url = response.url().to_string();
                    page = response.text().await.map_err(|e| cx.transport_error(e))?;
                }
            }
            if page.is_empty() {
                continue;
            }
            let html = parse_html(&page);
            for container in doc_all(&html, "div.language-container") {
                let name = first(container, "div.language-name").map(text).unwrap_or_default();
                let code = if name.contains("English") {
                    "en"
                } else if name.contains("Español") {
                    "es"
                } else {
                    continue;
                };
                let Some(lang) = asked(languages, code) else { continue };
                for release in all(container, "div.version-container") {
                    let links = all(release, "a[href*=\"/download\"]");
                    if links.len() != 1 {
                        continue;
                    }
                    let name = all(release, "p").get(1).map(|p| text(*p)).unwrap_or_default();
                    let download = format!("{SERVER}{}", attr(links[0], "href").unwrap_or_default());
                    let mut matches = vec!["series", "season", "episode", "year", "title"];
                    if video
                        .release_group
                        .as_deref()
                        .is_some_and(|g| name.to_lowercase().contains(&g.to_lowercase()))
                    {
                        matches.push("release_group");
                    }
                    out.push(
                        Found::new("subtitulamostv", download.clone(), lang)
                            .release(name)
                            .link(url.clone())
                            .matched(&matches)
                            .data(json!({ "url": download })),
                    );
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .header("User-Agent", "Sub-Zero/2")
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "the download is empty"));
        }
        Ok(fix_line_ending(bytes))
    }
}
