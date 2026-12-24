//! Subf2m: the Subscene mirror, by title and season, in a browser's clothes.

use std::time::Duration;

use serde_json::json;

use super::util::{all, asked, asked_languages, attr, doc_all, doc_first, first, parse_html, re, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::archive::similarity;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::{Guess, Video};
use mediarr_releases::ReleaseKind;

#[derive(Debug)]
pub struct Subf2m;

const BASE: &str = "https://subf2m.co";

const SEASONS: [&str; 20] = [
    "First",
    "Second",
    "Third",
    "Fourth",
    "Fifth",
    "Sixth",
    "Seventh",
    "Eighth",
    "Ninth",
    "Tenth",
    "Eleventh",
    "Twelfth",
    "Thirteenth",
    "Fourteenth",
    "Fifteenth",
    "Sixteenth",
    "Seventeenth",
    "Eighteenth",
    "Nineteenth",
    "Twentieth",
];

/// The site's language paths and the languages they hold.
const LANGUAGES: &[(&str, &str)] = &[
    ("brazillian-portuguese", "pb"),
    ("english", "en"),
    ("farsi_persian", "fa"),
    ("arabic", "ar"),
    ("spanish", "es"),
    ("portuguese", "pt"),
    ("italian", "it"),
    ("dutch", "nl"),
    ("hebrew", "he"),
    ("indonesian", "id"),
    ("danish", "da"),
    ("norwegian", "no"),
    ("bengali", "bn"),
    ("bulgarian", "bg"),
    ("croatian", "hr"),
    ("swedish", "sv"),
    ("vietnamese", "vi"),
    ("czech", "cs"),
    ("finnish", "fi"),
    ("french", "fr"),
    ("german", "de"),
    ("greek", "el"),
    ("hungarian", "hu"),
    ("icelandic", "is"),
    ("japanese", "ja"),
    ("macedonian", "mk"),
    ("malay", "ms"),
    ("polish", "pl"),
    ("romanian", "ro"),
    ("russian", "ru"),
    ("serbian", "sr"),
    ("thai", "th"),
    ("turkish", "tr"),
];

impl Subf2m {
    fn req(&self, cx: &Cx, url: &str) -> PResult<Req> {
        let agent = cx.text("user_agent");
        if agent.trim().is_empty() {
            return Err(cx.config_error("User-agent config missing"));
        }
        Ok(cx
            .get(url)?
            .header("authority", "subf2m.co")
            .header("accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,image/apng,*/*;q=0.8,application/signed-exchange;v=b3;q=0.7")
            .header("accept-language", "en-US,en;q=0.9")
            .header("referer", BASE)
            .header("sec-ch-ua", "\"Chromium\";v=\"111\", \"Not(A:Brand\";v=\"8\"")
            .header("sec-ch-ua-mobile", "?0")
            .header("sec-ch-ua-platform", "\"Unknown\"")
            .header("sec-fetch-dest", "document")
            .header("sec-fetch-mode", "navigate")
            .header("sec-fetch-site", "same-origin")
            .header("sec-fetch-user", "?1")
            .header("upgrade-insecure-requests", "1")
            .header("user-agent", agent.trim())
            .timeout(Duration::from_secs(30)))
    }

    /// A page's text without its empty lines; a 404 or 503 is tried again three times.
    async fn page(&self, cx: &Cx, url: &str) -> PResult<String> {
        let mut last = String::new();
        for _ in 0..3 {
            let response = cx.send_any(self.req(cx, url)?).await?;
            let status = response.status().as_u16();
            if matches!(status, 404 | 503) {
                tokio::time::sleep(Duration::from_secs(3)).await;
                continue;
            }
            if status != 403 && !response.status().is_success() {
                return Err(cx.status_error(response.status(), response).await);
            }
            last = response.text().await.map_err(|e| cx.transport_error(e))?;
            break;
        }
        Ok(last.lines().filter(|l| !l.is_empty()).collect::<Vec<_>>().join("\n"))
    }

    async fn results(&self, cx: &Cx, query: &str) -> PResult<Vec<(String, String)>> {
        let page = self
            .page(cx, &format!("{BASE}/subtitles/searchbytitle?query={}&l=", super::util::encode(query)))
            .await?;
        let html = parse_html(&page);
        Ok(doc_all(&html, "li div.title a")
            .into_iter()
            .map(|a| (text(a), attr(a, "href").unwrap_or_default()))
            .collect())
    }

    fn best(mut results: Vec<(String, f64)>) -> Vec<String> {
        results.sort_by(|a, b| b.1.total_cmp(&a.1));
        let mut out: Vec<String> = Vec::new();
        for (href, _) in results.into_iter().take(3) {
            if !out.contains(&href) {
                out.push(href);
            }
        }
        out
    }

    async fn search_movie(&self, cx: &Cx, title: &str, year: Option<i32>) -> PResult<Vec<String>> {
        let title = title.to_lowercase();
        let year = year.map(|y| y.to_string()).unwrap_or_else(|| "None".into());
        let pattern = re(r"^(.+?)(\s+\((\d{4})\))?$");
        let mut results = Vec::new();
        for (name, href) in self.results(cx, &title).await? {
            let name = name.trim().to_lowercase();
            let Some(c) = pattern.captures(&name) else { continue };
            if c.get(3).map(|m| m.as_str()) == Some(year.as_str()) {
                results.push((href, similarity(&title, &c[1])));
            }
        }
        Ok(Self::best(results))
    }

    async fn search_season(
        &self,
        cx: &Cx,
        title: &str,
        season: i32,
        year: Option<i32>,
    ) -> PResult<Vec<String>> {
        let Some(ordinal) = usize::try_from(season - 1).ok().and_then(|i| SEASONS.get(i)) else {
            return Ok(Vec::new());
        };
        let names = [ordinal.to_lowercase(), season.to_string()];
        let main = re(r"^(.+?)\s+[-\(]\s?(.*?)\s+(season|series)\)?(\s+\((\d{4})\))?$");
        let alt = re(r"(.+)\s(\d{1,2})(?:\s|$)");
        let mut results = Vec::new();
        for (name, href) in self.results(cx, title).await? {
            let name = name.trim().to_lowercase();
            let Some(c) = main.captures(&name).or_else(|| alt.captures(&name)) else { continue };
            let found_season = c[2].trim().to_lowercase();
            if names.contains(&found_season) || found_season.contains("complete") {
                let plus = if year.is_some_and(|y| name.contains(&y.to_string())) { 0.1 } else { 0.0 };
                results.push((href, similarity(title, c[1].trim()) + plus));
            }
        }
        Ok(Self::best(results))
    }

    /// The subtitles of one title page in one language, if the page is the title's.
    async fn subtitles(
        &self,
        cx: &Cx,
        video: &Video,
        path: &str,
        code: &str,
        lang: SubLang,
    ) -> PResult<Vec<Found>> {
        let Some((language_path, _)) = LANGUAGES.iter().find(|(_, c)| *c == code) else {
            return Ok(Vec::new());
        };
        let page = self.page(cx, &format!("{BASE}{path}/{language_path}")).await?;
        let html = parse_html(&page);
        let imdb =
            if video.is_episode() { video.series_imdb_id.as_deref() } else { video.imdb_id.as_deref() };
        let page_imdb = doc_first(
            &html,
            "#content > div.subtitles.byFilm > div.box.clearfix > div.top.left > div.header > h2 > a",
        )
        .and_then(|a| attr(a, "href"))
        .and_then(|h| h.rsplit('/').next().map(|s| s.trim().to_string()));
        if let Some(found_imdb) = &page_imdb
            && Some(found_imdb.as_str()) != imdb
        {
            return Ok(Vec::new());
        }
        let special = re(r"(?i)(season|s)\s*?(?P<x>\d{0,2})\s?[-−]\s?(?P<y>\d{0,2})");
        let mut out = Vec::new();
        for item in doc_all(&html, "li.item") {
            let clean =
                item.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
            if clean.is_empty() {
                continue;
            }
            if video.is_episode() {
                let (season, episode) = (video.season.unwrap_or(0), video.episode.unwrap_or(0));
                let (seasons, episodes): (Vec<i32>, Vec<i32>) = match special
                    .captures(&clean)
                    .and_then(|c| Some((c["x"].parse::<i32>().ok()?, c["y"].parse::<i32>().ok()?)))
                {
                    Some((x, y)) => (vec![x], vec![y]),
                    None => {
                        let guess = Guess::parse(ReleaseKind::Episode, &clean);
                        (guess.season.into_iter().collect(), guess.episodes)
                    }
                };
                let seasons = if seasons.is_empty() {
                    if clean.to_lowercase().contains("complete series") { vec![season] } else { continue }
                } else {
                    seasons
                };
                if !seasons.contains(&season) || !(episodes.is_empty() || episodes.contains(&episode)) {
                    continue;
                }
            }
            let mut releases: Vec<String> = first(item, "ul.scrolllist")
                .map(|u| all(u, "li").into_iter().map(text).collect())
                .unwrap_or_default();
            if let Some(comment) =
                first(item, "div.comment-col p").map(|p| text(p).replace('\n', " ").trim().to_string())
            {
                releases.push(comment);
            }
            releases.retain(|r| !r.is_empty());
            let Some(href) = first(item, "a.download.icon-download").and_then(|a| attr(a, "href")) else {
                continue;
            };
            let link = format!("{BASE}{href}");
            let matched: &[&str] = if video.is_episode() {
                &["title", "series", "year", "season", "episode", "imdb_id"]
            } else {
                &["title", "year", "imdb_id"]
            };
            out.push(
                Found::new("subf2m", link.clone(), lang)
                    .release(releases.join("\n"))
                    .releases(releases)
                    .link(link.clone())
                    .matched(matched)
                    .data(json!({ "url": link })),
            );
        }
        Ok(out)
    }
}

#[async_trait::async_trait]
impl Provider for Subf2m {
    fn info(&self) -> ProviderInfo {
        let codes: Vec<&'static str> = LANGUAGES.iter().map(|(_, c)| *c).collect();
        ProviderInfo::new("subf2m", "subf2m.co", BASE)
            .describe("Subscene Alternative Provider")
            .languages(&codes)
            .kinds(BOTH)
            .fields(vec![
                F::switch("verify_ssl", "Verify SSL", true).help("Check the site's certificate."),
                F::text("user_agent", "User-agent header").help("Your browser's user agent, as the site requires one; your browser shows it at about:support or chrome://version."),
            ])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let paths = if video.is_episode() {
            let Some(series) = video.titles().into_iter().next() else { return Ok(Vec::new()) };
            self.search_season(cx, &series, video.season.unwrap_or(0), video.year).await?
        } else {
            let Some(title) = video.titles().into_iter().next() else { return Ok(Vec::new()) };
            let mut paths = self.search_movie(cx, &title, video.year).await?;
            if paths.is_empty()
                && let Some(imdb) = &video.imdb_id
            {
                paths = self.search_movie(cx, imdb, video.year).await?;
            }
            paths
        };
        let wanted: Vec<(String, SubLang)> = asked_languages(languages)
            .into_iter()
            .filter(|l| LANGUAGES.iter().any(|(_, c)| *c == l.code2))
            .filter_map(|l| Some((l.code2.to_string(), asked(languages, l.code2)?)))
            .collect();
        let mut out = Vec::new();
        for path in paths {
            for (code, lang) in &wanted {
                out.extend(self.subtitles(cx, video, &path, code, *lang).await?);
            }
            if !out.is_empty() {
                break;
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let page_link = found.data_str("url");
        let page = self.page(cx, &page_link).await?;
        let button = {
            let html = parse_html(&page);
            doc_first(&html, "a[id='downloadButton']").and_then(|a| attr(a, "href"))
        };
        let Some(button) = button else {
            return Err(cx.err(
                ProviderErrorKind::ApiThrottled,
                format!("Couldn't get download url from {page_link}"),
            ));
        };
        let bytes = cx.bytes_of(self.req(cx, &format!("{BASE}{button}"))?).await?;
        if crate::archive::kind(&bytes).is_none() {
            return Err(cx.err(ProviderErrorKind::ApiThrottled, format!("Invalid archive: {page_link}")));
        }
        Ok(bytes)
    }
}
