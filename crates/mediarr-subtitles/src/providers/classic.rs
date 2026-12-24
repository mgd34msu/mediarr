//! Older single-site providers: Shooter (by file hash), TVsubtitles.net and YIFY Subtitles.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{all, asked, attr, doc_all, doc_first, first, fix_line_ending, parse_html, re, text};
use super::{BOTH, Cx, EPISODES, Found, MOVIES, PResult, Provider, ProviderInfo};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Video, sanitize, sanitize_release_group};

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Shooter;

const SHOOTER: &str = "https://www.shooter.cn/api/subapi.php";

#[async_trait::async_trait]
impl Provider for Shooter {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("shooter", "Shooter", "https://www.shooter.cn")
            .describe("Chinese Subtitles Provider. Anti-captcha required.")
            .languages(&["en", "zh"])
            .kinds(BOTH)
            .hashes(&["shooter"])
            .read_posts(&["^/api/subapi\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(hash) = video.hashes.get("shooter") else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for (code, shooter) in [("en", "eng"), ("zh", "chn")] {
            let Some(lang) = asked(languages, code) else { continue };
            let name = video.file_name();
            let req = cx
                .post(SHOOTER)?
                .header("User-Agent", "Subliminal/2.1")
                .query(&[
                    ("filehash", hash.as_str()),
                    ("pathinfo", name.as_str()),
                    ("format", "json"),
                    ("lang", shooter),
                ])
                .timeout(Duration::from_secs(10));
            let bytes = cx.bytes_of(req).await?;
            if bytes == b"\xff" {
                continue;
            }
            let results: Value = serde_json::from_slice(&bytes).map_err(|e| cx.parse_error(e))?;
            for result in results.as_array().map(Vec::as_slice).unwrap_or_default() {
                for file in
                    result.get("Files").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default()
                {
                    let link = super::util::jstr(file, "Link");
                    if link.is_empty() {
                        continue;
                    }
                    out.push(
                        Found::new("shooter", link.clone(), lang)
                            .release(hash.clone())
                            .link(link.clone())
                            .matched(&["hash"])
                            .data(json!({ "url": link })),
                    );
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        Ok(fix_line_ending(
            cx.bytes_of(
                cx.get(&found.data_str("url"))?
                    .header("User-Agent", "Subliminal/2.1")
                    .timeout(Duration::from_secs(10)),
            )
            .await?,
        ))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct TvSubtitles;

const TVSUBTITLES: &str = "http://www.tvsubtitles.net/";
const SHOWS_CACHE: Duration = Duration::from_secs(7 * 24 * 3600);
const EPISODES_CACHE: Duration = Duration::from_secs(2 * 24 * 3600);

fn tvsubtitles_language(code: &str) -> Option<Language> {
    let mapped = match code {
        "br" => "pb",
        "ua" => "uk",
        "gr" => "el",
        "cn" => "zh",
        "jp" => "ja",
        "cz" => "cs",
        other => other,
    };
    Language::from_code2(mapped)
}

impl TvSubtitles {
    async fn page(&self, cx: &Cx, path: &str) -> PResult<String> {
        cx.text_of(cx.get(&format!("{TVSUBTITLES}{path}"))?.browser().timeout(Duration::from_secs(20))).await
    }

    /// Every show of the site: its name, id and first year.
    async fn shows(&self, cx: &Cx) -> PResult<Vec<(String, i64, Option<i32>)>> {
        let (page, downloaded) = match cx.recall_fresh("shows", SHOWS_CACHE).await {
            Some(p) => (p, false),
            None => (self.page(cx, "tvshows.html").await?, true),
        };
        let shows: Vec<(String, i64, Option<i32>)> = {
            let html = parse_html(&page);
            doc_all(&html, "a[href^=\"tvshow-\"]")
                .into_iter()
                .filter_map(|a| {
                    let id = super::util::captured(&re(r"^tvshow-(\d+)-\d+\.html$"), &attr(a, "href")?)?
                        .parse()
                        .ok()?;
                    let td = a
                        .ancestors()
                        .filter_map(scraper::ElementRef::wrap)
                        .find(|e| e.value().name() == "td")?;
                    let year = td
                        .next_siblings()
                        .filter_map(scraper::ElementRef::wrap)
                        .filter(|e| e.value().name() == "td")
                        .last()
                        .and_then(|c| super::util::captured(&re(r"^\s*(\d{4})"), &text(c)))
                        .and_then(|y| y.parse().ok());
                    Some((text(a), id, year))
                })
                .collect()
        };
        if shows.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "No shows found in tvshows.html"));
        }
        // Only a list just downloaded is stored, so that its age counts from the download.
        if downloaded {
            cx.remember_fresh("shows", page).await;
        }
        Ok(shows)
    }

    async fn show_id(&self, cx: &Cx, series: &str, year: Option<i32>) -> PResult<Option<i64>> {
        let wanted = sanitize(series);
        let (mut exact, mut close) = (None, None);
        for (name, id, first_year) in self.shows(cx).await? {
            let caps = re(r"^(?P<series>.+?)(?: \(?(?P<year>\d{4})\)?| \((?:US|UK)\))?$").captures(&name);
            let base = caps.as_ref().map(|c| sanitize(&c["series"])).unwrap_or_else(|| sanitize(&name));
            if base != wanted && sanitize(&name) != wanted {
                continue;
            }
            let show_year = caps
                .as_ref()
                .and_then(|c| c.name("year"))
                .and_then(|y| y.as_str().parse::<i32>().ok())
                .or(first_year);
            match year {
                None => {
                    exact = Some(id);
                    break;
                }
                Some(y) if show_year == Some(y) => {
                    exact = Some(id);
                    break;
                }
                Some(y) => {
                    if close.is_none() && show_year.is_some_and(|s| (s - y).abs() <= 1) {
                        close = Some(id);
                    }
                }
            }
        }
        Ok(exact.or(close))
    }

    async fn episode_ids(&self, cx: &Cx, show: i64, season: i32) -> PResult<Vec<(i32, i64)>> {
        let key = format!("episodes:{show}:{season}");
        let (page, downloaded) = match cx.recall_fresh(&key, EPISODES_CACHE).await {
            Some(p) => (p, false),
            None => (self.page(cx, &format!("tvshow-{show}-{season}.html")).await?, true),
        };
        let ids: Vec<(i32, i64)> = {
            let html = parse_html(&page);
            doc_all(&html, "table#table5 tr")
                .into_iter()
                .filter(|r| {
                    all(*r, "a[href]")
                        .iter()
                        .any(|a| re(r"^episode-\d+\.html$").is_match(&attr(*a, "href").unwrap_or_default()))
                })
                .filter_map(|r| {
                    let cells = all(r, "td");
                    let episode = text(*cells.first()?).split('x').nth(1)?.trim().parse().ok()?;
                    let href = first(*cells.get(1)?, "a").and_then(|a| attr(a, "href"))?;
                    let id = href.get(8..href.len().checked_sub(5)?)?.parse().ok()?;
                    Some((episode, id))
                })
                .collect()
        };
        if downloaded && !ids.is_empty() {
            cx.remember_fresh(&key, page).await;
        }
        Ok(ids)
    }
}

#[async_trait::async_trait]
impl Provider for TvSubtitles {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("tvsubtitles", "TVSubtitles", "http://www.tvsubtitles.net")
            .languages(&[
                "pb", "ar", "bg", "cs", "da", "de", "el", "en", "fi", "fr", "hu", "it", "ja", "ko", "nl",
                "pl", "pt", "ro", "ru", "es", "sv", "tr", "uk", "zh",
            ])
            .kinds(EPISODES)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let (Some(season), Some(episode)) = (video.season, video.episode) else { return Ok(Vec::new()) };
        let mut found = None;
        for title in video.titles() {
            if let Some(id) = self.show_id(cx, &title, video.year).await? {
                found = Some((id, title));
                break;
            }
        }
        let Some((show, series)) = found else { return Ok(Vec::new()) };
        let ids = self.episode_ids(cx, show, season).await?;
        let Some((_, episode_id)) = ids.into_iter().find(|(e, _)| *e == episode) else {
            return Ok(Vec::new());
        };
        let page = self.page(cx, &format!("episode-{episode_id}.html")).await?;
        let html = parse_html(&page);
        let mut out = Vec::new();
        for row in doc_all(&html, ".subtitlen") {
            let Some(code) = first(row, "h5 img")
                .and_then(|i| attr(i, "src"))
                .and_then(|s| s.get(13..s.len().saturating_sub(4)).map(str::to_string))
            else {
                continue;
            };
            let Some(language) = tvsubtitles_language(&code) else { continue };
            let Some(lang) = super::util::asked_as(languages, &language, false, false) else { continue };
            let Some(id) = row
                .parent()
                .and_then(scraper::ElementRef::wrap)
                .and_then(|p| attr(p, "href"))
                .and_then(|h| h.get(10..h.len().checked_sub(5)?).and_then(|i| i.parse::<i64>().ok()))
            else {
                continue;
            };
            let rip = first(row, "p[title=\"rip\"]").map(text).filter(|t| !t.is_empty());
            let release = first(row, "h5").map(text).filter(|t| !t.is_empty());
            let mut matches = vec!["season", "episode"];
            if video.titles().iter().any(|t| sanitize(t) == sanitize(&series)) {
                matches.push("series");
            }
            if video.year.is_none() {
                matches.push("year");
            }
            if let (Some(group), Some(r)) = (&video.release_group, &release)
                && sanitize_release_group(r).contains(&sanitize_release_group(group))
            {
                matches.push("release_group");
            }
            let shown =
                format!("{}, {}", rip.clone().unwrap_or_default(), release.clone().unwrap_or_default());
            out.push(
                Found::new("tvsubtitles", id.to_string(), lang)
                    .release(shown)
                    .releases(rip.into_iter().chain(release))
                    .link(format!("{TVSUBTITLES}subtitle-{id}.html"))
                    .matched(&matches)
                    .data(json!({ "id": id })),
            );
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let page = self.page(cx, &format!("download-{}.html", found.data_str("id"))).await?;
        let parts: Vec<String> =
            re(r"s\d=\s'(.*?)';\n").captures_iter(&page).map(|c| c[1].to_string()).collect();
        if parts.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "Cannot get download link"));
        }
        let bytes = cx
            .bytes_of(
                cx.get(&format!("{TVSUBTITLES}{}", parts.concat()))?
                    .browser()
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        let members =
            archive::members(&bytes).map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
        if members.len() > 1 {
            return Err(cx.err(ProviderErrorKind::Other, "More than one file to unzip"));
        }
        members
            .into_iter()
            .next()
            .map(|m| fix_line_ending(m.data))
            .ok_or_else(|| cx.parse_error("the archive is empty"))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct YifySubtitles;

const YIFY: &str = "https://yifysubtitles.ch";

const YIFY_LANGUAGES: &[(&str, &str)] = &[
    ("Albanian", "sq"),
    ("Arabic", "ar"),
    ("Bengali", "bn"),
    ("Brazilian Portuguese", "pb"),
    ("Bulgarian", "bg"),
    ("Chinese", "zh"),
    ("Croatian", "hr"),
    ("Czech", "cs"),
    ("Danish", "da"),
    ("Dutch", "nl"),
    ("English", "en"),
    ("Farsi/Persian", "fa"),
    ("Finnish", "fi"),
    ("French", "fr"),
    ("German", "de"),
    ("Greek", "el"),
    ("Hebrew", "he"),
    ("Hungarian", "hu"),
    ("Indonesian", "id"),
    ("Italian", "it"),
    ("Japanese", "ja"),
    ("Korean", "ko"),
    ("Lithuanian", "lt"),
    ("Macedonian", "mk"),
    ("Malay", "ms"),
    ("Norwegian", "no"),
    ("Polish", "pl"),
    ("Portuguese", "pt"),
    ("Romanian", "ro"),
    ("Russian", "ru"),
    ("Serbian", "sr"),
    ("Slovenian", "sl"),
    ("Spanish", "es"),
    ("Swedish", "sv"),
    ("Thai", "th"),
    ("Turkish", "tr"),
    ("Urdu", "ur"),
    ("Vietnamese", "vi"),
];

fn letters(name: &str) -> String {
    name.to_lowercase().chars().filter(char::is_ascii_lowercase).collect()
}

#[async_trait::async_trait]
impl Provider for YifySubtitles {
    fn info(&self) -> ProviderInfo {
        let codes: Vec<&'static str> = YIFY_LANGUAGES.iter().map(|(_, c)| *c).collect();
        ProviderInfo::new("yifysubtitles", "YIFY Subtitles", YIFY)
            .languages(&codes)
            .kinds(MOVIES)
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(imdb) = &video.imdb_id else { return Ok(Vec::new()) };
        let response = cx
            .send_any(
                cx.get(&format!("{YIFY}/movie-imdb/{imdb}"))?
                    .browser()
                    .header("Referer", YIFY)
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        let status = response.status().as_u16();
        if status == 404 {
            return Ok(Vec::new());
        }
        if status != 200 {
            return Err(cx.status_error(response.status(), response).await);
        }
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        let html = parse_html(&page);
        let mut rated = Vec::new();
        for row in doc_all(&html, "table.other-subs tbody tr") {
            let cells = all(row, "td");
            if cells.len() < 5 {
                continue;
            }
            let Ok(rating) = text(cells[0]).trim().parse::<i64>() else { continue };
            let target = letters(&text(cells[1]));
            let Some((_, code)) = YIFY_LANGUAGES.iter().find(|(name, _)| letters(name) == target) else {
                continue;
            };
            let Some(language) = Language::from_code2(code) else { continue };
            let hi = first(cells[3], "span.hi-subtitle").is_some();
            let Some(lang) = super::util::asked_as(languages, &language, false, hi) else { continue };
            let release = re(r"^\s*subtitle ")
                .replace(&cells[2].text().collect::<String>(), "")
                .trim()
                .replace('\n', ", ");
            let Some(href) = first(cells[2], "a").and_then(|a| attr(a, "href")) else { continue };
            let link =
                url::Url::parse(YIFY).and_then(|b| b.join(&href)).map(|u| u.to_string()).unwrap_or(href);
            rated.push((
                rating,
                Found::new("yifysubtitles", link.clone(), lang)
                    .release(release)
                    .link(link.clone())
                    .uploader(text(cells[4]))
                    .matched(&["imdb_id"])
                    .data(json!({ "url": link })),
            ));
        }
        rated.sort_by_key(|(r, _)| std::cmp::Reverse(*r));
        Ok(rated.into_iter().map(|(_, f)| f).collect())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let page_link = found.data_str("url");
        let page = cx.text_of(cx.get(&page_link)?.browser().header("Referer", &page_link)).await?;
        let button = {
            let html = parse_html(&page);
            doc_first(&html, "a.download-subtitle").and_then(|a| attr(a, "href"))
        };
        let Some(button) = button else {
            return Err(cx.err(ProviderErrorKind::Other, "the subtitle page has no download button"));
        };
        let url = url::Url::parse(YIFY).and_then(|b| b.join(&button)).map_err(|e| cx.parse_error(e))?;
        let bytes = cx.bytes_of(cx.get(url.as_str())?.browser().header("Referer", &page_link)).await?;
        if !matches!(archive::kind(&bytes), Some(archive::Kind::Zip)) {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download is not a zip archive"));
        }
        let members =
            archive::members(&bytes).map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
        let subs: Vec<&archive::Member> = members
            .iter()
            .filter(|m| m.name.to_lowercase().ends_with(".srt") || m.name.to_lowercase().ends_with(".sub"))
            .collect();
        let valid =
            |m: &&archive::Member| crate::format::is_valid(&crate::format::encoding::decode(&m.data, None).0);
        subs.iter()
            .copied()
            .find(valid)
            .or(subs.first().copied())
            .map(|m| fix_line_ending(m.data.clone()))
            .ok_or_else(|| cx.err(ProviderErrorKind::SubtitleUnavailable, "the archive holds no subtitle"))
    }
}
