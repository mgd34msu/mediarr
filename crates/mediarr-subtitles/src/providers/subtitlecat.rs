//! SubtitleCat: subtitles in many languages, most of them machine translated from one
//! original; those are offered only when asked for.

use std::time::Duration;

use serde_json::json;

use super::util::{attr, doc_all, fix_line_ending, parse_html, re};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Guess, Video};

#[derive(Debug)]
pub struct SubtitleCat;

const SERVER: &str = "https://www.subtitlecat.com/";
const MAX_DETAIL_PAGES: usize = 5;
const MAX_SEARCH_TITLES: usize = 3;
const CODES: &[&str] = &[
    "af", "ak", "sq", "am", "ar", "hy", "az", "eu", "be", "bn", "bs", "bg", "ca", "ny", "zh", "hr", "cs",
    "da", "nl", "en", "et", "fi", "fr", "fy", "gl", "ka", "de", "el", "gu", "ht", "ha", "he", "hi", "hu",
    "is", "ig", "id", "ga", "it", "ja", "jv", "kn", "kk", "km", "rw", "ko", "ku", "ky", "lo", "la", "lv",
    "ln", "lt", "lg", "lb", "mk", "mg", "ms", "ml", "mt", "mi", "mr", "mn", "my", "ne", "no", "or", "om",
    "ps", "fa", "pl", "pt", "pa", "ro", "ru", "sr", "si", "sk", "sl", "so", "es", "su", "sw", "sv", "tg",
    "ta", "te", "th", "tr", "uk", "ur", "uz", "vi", "cy", "xh", "yo", "zu",
];

fn normalize(title: &str) -> String {
    re(r"[^a-z0-9]+").replace_all(&title.to_lowercase(), " ").trim().to_string()
}

fn overlap(candidate: &str, target: &str) -> f64 {
    let target: std::collections::HashSet<String> =
        normalize(target).split_whitespace().map(str::to_string).collect();
    if target.is_empty() {
        return 1.0;
    }
    let candidate: std::collections::HashSet<String> =
        normalize(candidate).split_whitespace().map(str::to_string).collect();
    candidate.intersection(&target).count() as f64 / target.len() as f64
}

fn candidate_fits(release: &str, video: &Video, target: &str) -> bool {
    let guess = Guess::parse(super::util::release_kind(video), release);
    if video.is_episode() {
        if video.season.is_some() && guess.season.is_some() && guess.season != video.season {
            return false;
        }
        if let Some(e) = video.episode
            && !guess.episodes.is_empty()
            && !guess.episodes.contains(&e)
        {
            return false;
        }
    } else if video.year.is_some() && guess.year.is_some() && guess.year != video.year {
        return false;
    }
    !guess.titles.first().is_some_and(|t| !target.is_empty() && overlap(t, target) <= 0.5)
}

impl SubtitleCat {
    fn req(&self, cx: &Cx, url: &str) -> PResult<super::Req> {
        Ok(cx
            .get(url)?
            .browser()
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", "en-US,en;q=0.5")
            .timeout(Duration::from_secs(15)))
    }

    /// The results of a search: release name, page and the language it was translated from.
    async fn results(&self, cx: &Cx, query: &str) -> PResult<Vec<(String, String, Option<Language>)>> {
        let page =
            cx.text_of(self.req(cx, &format!("{SERVER}index.php"))?.query(&[("search", query)])).await?;
        let html = parse_html(&page);
        let source = re(r"(?i)\(translated from ([^)]+)\)");
        Ok(doc_all(&html, "table.sub-table tbody tr")
            .into_iter()
            .filter_map(|row| {
                let link = super::util::first(row, "a[href]")?;
                let href = attr(link, "href")?;
                if !href.starts_with("subs/") {
                    return None;
                }
                let cell =
                    link.ancestors().filter_map(scraper::ElementRef::wrap).find(|e| e.value().name() == "td");
                let cell_text = cell.map(|c| c.text().collect::<Vec<_>>().join(" ")).unwrap_or_default();
                let from =
                    super::util::captured(&source, &cell_text).and_then(|n| Language::from_name(n.trim()));
                Some((super::util::text(link), href, from))
            })
            .collect())
    }
}

#[async_trait::async_trait]
impl Provider for SubtitleCat {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subtitlecat", "Subtitle Cat", "https://www.subtitlecat.com")
            .describe("Subtitles from subtitlecat.com")
            .languages(CODES)
            .kinds(BOTH)
            .fields(vec![F::switch(
                "include_machine_translated",
                "Include machine translated subtitles",
                false,
            )])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let include_machine = cx.flag("include_machine_translated");
        let mut titles: Vec<String> = Vec::new();
        for t in video.titles() {
            if !t.is_empty() && !titles.iter().any(|s| s.to_lowercase() == t.to_lowercase()) {
                titles.push(t);
            }
        }
        titles.truncate(MAX_SEARCH_TITLES);
        let mut candidates = Vec::new();
        let mut fallback = Vec::new();
        for title in &titles {
            let query = match (video.is_episode(), video.season, video.episode, video.year) {
                (true, Some(s), Some(e), _) => format!("{title} S{s:02}E{e:02}"),
                (false, _, _, Some(y)) => format!("{title} {y}"),
                _ => title.clone(),
            };
            let results = self.results(cx, &query).await?;
            if fallback.is_empty() {
                fallback = results.clone();
            }
            candidates = results.into_iter().filter(|r| candidate_fits(&r.0, video, title)).collect();
            if !candidates.is_empty() {
                break;
            }
        }
        if candidates.is_empty() {
            candidates = fallback;
        }
        if !include_machine {
            candidates.retain(|c| {
                c.2.as_ref().is_none_or(|l| languages.iter().any(|w| w.language.code3 == l.code3))
            });
        }
        candidates.truncate(MAX_DETAIL_PAGES);
        let mut out = Vec::new();
        for (release, href, source) in candidates {
            let detail = format!("{SERVER}{href}");
            let Ok(page) = cx.text_of(self.req(cx, &detail)?).await else { continue };
            let html = parse_html(&page);
            for single in doc_all(&html, "div.sub-single") {
                let Some(link) = super::util::all(single, "a[id]")
                    .into_iter()
                    .find(|a| attr(*a, "id").is_some_and(|i| i.starts_with("download_")))
                else {
                    continue;
                };
                let code = attr(link, "id").unwrap_or_default().trim_start_matches("download_").to_string();
                let Some(language) =
                    Language::from_code2(code.trim().to_lowercase().split('-').next().unwrap_or_default())
                else {
                    continue;
                };
                let Some(lang) = super::util::asked_as(languages, &language, false, false) else { continue };
                let machine = source.as_ref().is_some_and(|s| s.code3 != language.code3);
                if machine && !include_machine {
                    continue;
                }
                let Some(href) = attr(link, "href").filter(|h| !h.is_empty()) else { continue };
                let download = if href.starts_with("http") {
                    href
                } else {
                    format!("{SERVER}{}", href.trim_start_matches('/'))
                };
                let shown = if machine { format!("{release} [machine translated]") } else { release.clone() };
                let mut found =
                    Found::new("subtitlecat", format!("{href}-{code}", href = href_id(&detail)), lang)
                        .release(shown)
                        .release(release.clone())
                        .link(detail.clone())
                        .data(json!({ "url": download }));
                found.machine = machine;
                out.push(found);
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let response = cx.send_any(self.req(cx, &found.data_str("url"))?).await?;
        if response.status().as_u16() == 404 {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the subtitle is gone"));
        }
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download is empty"));
        }
        Ok(fix_line_ending(bytes))
    }
}

fn href_id(detail: &str) -> &str {
    detail.strip_prefix(SERVER).unwrap_or(detail)
}
