//! The Romanian sites: RegieLive (its Bazarr API), Subtitrari-noi.ro and Titrari.ro.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{all, asked, asked_languages, attr, doc_all, first, parse_html, re, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::{Video, sanitize};

fn fix_naming(title: &str) -> String {
    let fixed = match title {
        "DC's Legends of Tomorrow" => "Legends of Tomorrow",
        "Marvel's Jessica Jones" => "Jessica Jones",
        other => other,
    };
    sanitize(fixed)
}

fn imdb_digits(video: &Video) -> Option<String> {
    let id = if video.is_episode() { video.series_imdb_id.as_deref() } else { video.imdb_id.as_deref() }?;
    id.get(2..).map(str::to_string)
}

/// Matches the Romanian sites share: year, release group, title or series with IMDb id, season.
fn listing_matches(
    video: &Video,
    title: &str,
    imdb: Option<&str>,
    year: Option<i32>,
    comments: &str,
    season_hit: bool,
) -> Vec<&'static str> {
    let mut matches = Vec::new();
    if year.is_some() && year == video.year {
        matches.push("year");
    }
    if video.release_group.as_deref().is_some_and(|g| comments.contains(g)) {
        matches.push("release_group");
    }
    if video.is_movie() {
        if sanitize(title) == fix_naming(&video.title) {
            matches.push("title");
        }
        if imdb.is_some() && imdb == video.imdb_id.as_deref() {
            matches.push("imdb_id");
        }
    } else {
        let seasonless = re(r"\s-\sSezonul\s\d+$").replace(title.trim_end(), "").to_string();
        if fix_naming(&video.title) == sanitize(&seasonless) {
            matches.push("series");
        }
        let imdb_hit = imdb.is_some() && imdb == video.series_imdb_id.as_deref();
        if imdb_hit {
            matches.push("imdb_id");
        }
        if season_hit {
            matches.push("season");
        }
        if imdb_hit && season_hit {
            matches.push("episode");
        }
    }
    matches
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct RegieLive;

const REGIELIVE_API: &str = "https://api.regielive.ro/bazarr/search.php";

impl RegieLive {
    async fn checked(&self, cx: &Cx, req: super::Req, url: &str) -> PResult<mediarr_http::Response> {
        let response = cx.send_any(req).await?;
        // A redirect away from the search is how RegieLive throttles.
        if url::Url::parse(url)
            .ok()
            .is_some_and(|u| u.host_str() != response.url().host_str() || u.path() != response.url().path())
        {
            return Err(cx.err(ProviderErrorKind::ApiThrottled, "RegieLive redirected the request"));
        }
        if response.status().as_u16() == 429 {
            return Err(cx.err(ProviderErrorKind::TooManyRequests, "RegieLive"));
        }
        Ok(response)
    }
}

#[async_trait::async_trait]
impl Provider for RegieLive {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("regielive", "RegieLive", "https://subtitrari.regielive.ro")
            .describe("Romanian Subtitles Provider")
            .languages(&["ro"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "ro") else { return Ok(Vec::new()) };
        cx.pace(Duration::from_secs(8)).await;
        let mut params: Vec<(&str, String)> = vec![("nume", video.title.clone())];
        if video.is_episode() {
            params.push(("sezon", video.season.map(|s| s.to_string()).unwrap_or_default()));
            params.push(("episod", video.episode.map(|e| e.to_string()).unwrap_or_default()));
        }
        params.push(("an", video.year.map(|y| y.to_string()).unwrap_or_default()));
        let req = cx.get(REGIELIVE_API)?.header("RL-API", "API-BAZARR-YTZ-SL").query(&params).form(&params);
        let response = self.checked(cx, req, REGIELIVE_API).await?;
        if response.status().as_u16() != 200 {
            return Ok(Vec::new());
        }
        let body = response.text().await.map_err(|e| cx.transport_error(e))?;
        let results: Value =
            serde_json::from_str(&body).map_err(|_| cx.parse_error("Unable to parse JSON response"))?;
        let mut out = Vec::new();
        if let Some(films) = results.get("rezultate").and_then(Value::as_object) {
            for film in films.values() {
                let Some(subs) = film.get("subtitrari").and_then(Value::as_object) else { continue };
                for sub in subs.values() {
                    let name = super::util::jstr(sub, "titlu");
                    let link = super::util::jstr(sub, "url");
                    let lower = name.to_lowercase();
                    let mut matches = if video.is_episode() {
                        vec!["title", "series", "season", "episode", "year"]
                    } else {
                        vec!["title", "year"]
                    };
                    if video.release_group.as_deref().is_some_and(|g| lower.contains(&g.to_lowercase())) {
                        matches.extend(["release_group", "hash"]);
                    }
                    out.push(
                        Found::new("regielive", link.clone(), lang)
                            .release(name)
                            .link(link.clone())
                            .matched(&matches)
                            .data(json!({ "url": link })),
                    );
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = found.data_str("url");
        let req = cx
            .get(&url)?
            .browser()
            .header("Accept", "application/octet-stream, */*")
            .header("Referer", "https://subtitrari.regielive.ro");
        let response = cx.send_any(req).await?;
        if response.status().as_u16() == 429 {
            return Err(cx.err(ProviderErrorKind::TooManyRequests, "RegieLive"));
        }
        let status = response.status();
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if bytes == b"500" {
            return Err(
                cx.err(ProviderErrorKind::Other, "RegieLive download failed: server returned HTTP 500")
            );
        }
        if status.as_u16() != 200 {
            let detail: String =
                String::from_utf8_lossy(&bytes).trim().replace('\n', " ").chars().take(400).collect();
            return Err(cx.err(
                ProviderErrorKind::Other,
                format!("RegieLive download failed: unexpected status {status} ({detail})"),
            ));
        }
        if !matches!(archive::kind(&bytes), Some(archive::Kind::Zip)) {
            return Err(cx.err(
                ProviderErrorKind::Other,
                "RegieLive download failed: provider returned an invalid archive payload",
            ));
        }
        let member = archive::members(&bytes)
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
            .into_iter()
            .find(|m| {
                !m.name.rsplit('/').next().unwrap_or_default().starts_with('.')
                    && archive::is_subtitle_name(&m.name)
                    && !m.name.to_lowercase().ends_with(".txt")
            });
        member.map(|m| super::util::fix_line_ending(m.data)).ok_or_else(|| {
            cx.err(
                ProviderErrorKind::Other,
                "RegieLive download failed: archive did not contain a subtitle file",
            )
        })
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SubtitrariNoi;

const NOI: &str = "https://www.subtitrari-noi.ro/";
const NOI_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/93.0.4535.2 Safari/537.36";

#[async_trait::async_trait]
impl Provider for SubtitrariNoi {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subtitrarinoi", "Subtitrari-noi.ro", "https://www.subtitrari-noi.ro")
            .describe("Romanian Subtitles Provider")
            .languages(&["ro"])
            .kinds(BOTH)
            .read_posts(&["^/paginare_filme\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "ro") else { return Ok(Vec::new()) };
        let query = imdb_digits(video).unwrap_or_else(|| fix_naming(&video.title));
        let form = [
            ("search_q", "1"),
            ("tip", "2"),
            ("an", "Toti anii"),
            ("gen", "Toate"),
            ("cautare", query.as_str()),
            ("query_q", query.as_str()),
        ];
        let req = cx
            .post(&format!("{NOI}paginare_filme.php"))?
            .header("User-Agent", NOI_AGENT)
            .header("X-Requested-With", "XMLHttpRequest")
            .header("Referer", NOI)
            .form(&form)
            .timeout(Duration::from_secs(15));
        let bytes = cx.bytes_of(req).await?;
        let page = String::from_utf8_lossy(&bytes).into_owned();
        let html = parse_html(&page);
        let rows = doc_all(&html, "div[id=\"round\"]");
        let comment_rows: Vec<String> = doc_all(&html, "div")
            .into_iter()
            .filter(|d| {
                d.value().attr("class").is_none()
                    && d.value().attr("id").is_none()
                    && d.value().attr("align").is_none()
            })
            .map(|d| d.text().collect())
            .collect();
        let season_re = re(r"(?i)(s|(season|sezonul)\s)(?P<x>\d{1,2})");
        let mut listed: Vec<(i64, Found)> = Vec::new();
        for (index, row) in rows.into_iter().enumerate() {
            let Some(href) = first(row, ".buton a").and_then(|a| attr(a, "href")) else { continue };
            let download = format!("{NOI}{href}");
            let anchor = first(row, "#content-main a");
            let full_title = anchor.map(text).unwrap_or_default();
            let title = full_title.split('(').next().unwrap_or_default().to_string();
            let uploader = all(row, "#content-main p")
                .get(4)
                .map(|p| text(*p).chars().skip(10).collect::<String>())
                .unwrap_or_default();
            let downloads = first(row, "#content-right p")
                .and_then(|p| text(p).chars().skip(12).collect::<String>().trim().parse::<i64>().ok())
                .unwrap_or(0);
            let year = full_title
                .split('(')
                .nth(1)
                .and_then(|y| y.split(')').next())
                .and_then(|y| y.trim().parse::<i32>().ok());
            let imdb = all(row, "div[id=content-right] a")
                .last()
                .and_then(|a| first(*a, "[src*=\"imdb\"]").map(|_| *a))
                .and_then(|a| attr(a, "href"))
                .and_then(|h| h.rsplit("tt").next().map(|d| format!("tt{}", d.trim_end_matches('/'))));
            let comments =
                comment_rows.get(index).cloned().unwrap_or_default().split(';').collect::<Vec<_>>().join(",");
            let season_hit = season_re
                .captures(&comments)
                .and_then(|c| c["x"].parse::<i32>().ok())
                .is_some_and(|s| Some(s) == video.season);
            let matches = listing_matches(video, &title, imdb.as_deref(), year, &comments, season_hit);
            let page_link = anchor.and_then(|a| attr(a, "href")).unwrap_or_default();
            listed.push((
                downloads,
                // The id is the download link: the place in the list says nothing about which
                // subtitle it is.
                Found::new("subtitrarinoi", href, lang)
                    .release(comments)
                    .link(page_link)
                    .uploader(uploader.trim().to_string())
                    .matched(&matches)
                    .data(json!({ "url": download })),
            ));
        }
        listed.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
        Ok(listed.into_iter().map(|(_, f)| f).collect())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        cx.bytes_of(
            cx.get(&found.data_str("url"))?
                .header("User-Agent", NOI_AGENT)
                .header("Referer", &format!("{NOI}paginare_filme.php"))
                .timeout(Duration::from_secs(10)),
        )
        .await
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Titrari;

const TITRARI: &str = "https://www.titrari.ro/";
const TITRARI_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/141.0.0.0 Safari/537.36";
const TITRARI_SEARCH: &str = "numaicautamcaneiesepenas";

impl Titrari {
    /// The advanced search's page name, which the site changes; read from its front page.
    async fn search_page(&self, cx: &Cx) -> String {
        if let Some(p) = cx.recall_fresh("search_page", Duration::from_secs(86400)).await {
            return p;
        }
        let Ok(req) = cx.get(TITRARI) else { return TITRARI_SEARCH.into() };
        let Ok(page) =
            cx.text_of(req.header("User-Agent", TITRARI_AGENT).timeout(Duration::from_secs(15))).await
        else {
            return TITRARI_SEARCH.into();
        };
        let link = {
            let html = parse_html(&page);
            doc_all(&html, "a[href]").into_iter().find_map(|a| {
                let label = text(a).to_lowercase();
                (label.contains("cautare avansata") || label.contains("cautare avansată"))
                    .then(|| attr(a, "href"))
                    .flatten()
            })
        };
        match link.and_then(|l| super::util::captured(&re(r"[?&]page=([^&]+)"), &l)) {
            Some(p) => {
                cx.remember_fresh("search_page", p.clone()).await;
                p
            }
            None => TITRARI_SEARCH.into(),
        }
    }
}

#[async_trait::async_trait]
impl Provider for Titrari {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("titrari", "Titrari.ro", "https://www.titrari.ro")
            .describe("Mostly Romanian Subtitles Provider")
            .languages(&["ro", "en"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut out = Vec::new();
        let wanted = asked_languages(languages)
            .into_iter()
            .filter(|l| matches!(l.code2, "ro" | "en"))
            .filter_map(|l| asked(languages, l.code2));
        for lang in wanted {
            let page_param = self.search_page(cx).await;
            let mut params: Vec<(&str, String)> = vec![
                ("page", page_param),
                ("z7", String::new()),
                ("z2", String::new()),
                ("z5", String::new()),
                ("z3", "-1".into()),
                ("z4", "-1".into()),
                ("z8", if lang.language.code2 == "ro" { "1" } else { "2" }.into()),
                ("z9", "All".into()),
                ("z11", "0".into()),
                ("z6", "0".into()),
            ];
            match imdb_digits(video) {
                Some(id) => params[3].1 = id,
                None => params[1].1 = fix_naming(&video.title),
            }
            let response = cx
                .send_any(
                    cx.get(TITRARI)?
                        .header("User-Agent", TITRARI_AGENT)
                        .query(&params)
                        .timeout(Duration::from_secs(15)),
                )
                .await?;
            let status = response.status();
            let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?;
            let page = String::from_utf8_lossy(&bytes).into_owned();
            if status.as_u16() == 404 && page.contains("Too many requests") {
                return Err(cx.err(ProviderErrorKind::TooManyRequests, "Titrari.ro"));
            }
            if !status.is_success() {
                return Err(cx.err(ProviderErrorKind::Other, format!("Titrari.ro returned HTTP {status}")));
            }
            if page.is_empty() {
                continue;
            }
            let mut listed: Vec<(i64, Found)> = Vec::new();
            {
                let html = parse_html(&page);
                for (index, cell) in doc_all(&html, "td[rowspan=\"5\"]").into_iter().enumerate() {
                    let Some(href) = first(cell, "a").and_then(|a| attr(a, "href")) else { continue };
                    let Some(row) = cell.parent().and_then(scraper::ElementRef::wrap) else { continue };
                    let table = row.parent().and_then(scraper::ElementRef::wrap).unwrap_or(row);
                    let heading = first(row, "h1 a");
                    let full_title = heading.map(text).unwrap_or_default();
                    let title = full_title.split('(').next().unwrap_or_default().to_string();
                    let downloads = all(table, "span")
                        .get(index)
                        .and_then(|s| {
                            text(*s).chars().skip(12).collect::<String>().trim().parse::<i64>().ok()
                        })
                        .unwrap_or(0);
                    let year = full_title
                        .split('(')
                        .nth(1)
                        .and_then(|y| y.split(')').next())
                        .and_then(|y| y.trim().parse::<i32>().ok());
                    let imdb = all(table, "[src*=\"imdb\"]")
                        .first()
                        .and_then(|i| i.parent().and_then(scraper::ElementRef::wrap))
                        .and_then(|a| attr(a, "href"))
                        .and_then(|h| h.rsplit("tt").next().map(|d| format!("tt{d}")));
                    let comments = all(table, ".comment")
                        .get(index * 2 + 1)
                        .map(|c| c.text().collect::<String>())
                        .unwrap_or_default();
                    let page_link = heading
                        .and_then(|a| attr(a, "href"))
                        .map(|h| format!("{TITRARI}{h}"))
                        .unwrap_or_default();
                    let uploader = all(row, "td.row1.stanga a").last().map(|a| text(*a)).unwrap_or_default();
                    let season_hit = video.season.is_some_and(|s| title.contains(&format!("Sezonul {s}")));
                    let matches =
                        listing_matches(video, &title, imdb.as_deref(), year, &comments, season_hit);
                    listed.push((
                        downloads,
                        Found::new("titrari", format!("{}:{href}", lang.language.code2), lang)
                            .release(comments)
                            .link(page_link)
                            .uploader(uploader)
                            .matched(&matches)
                            .data(json!({ "url": format!("{TITRARI}{href}") })),
                    ));
                }
            }
            listed.sort_by_key(|(d, _)| std::cmp::Reverse(*d));
            out.extend(listed.into_iter().map(|(_, f)| f));
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .header("User-Agent", TITRARI_AGENT)
                    .header("Referer", TITRARI)
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if archive::kind(&bytes).is_none()
            && !crate::format::is_valid(&crate::format::encoding::decode(&bytes, None).0)
        {
            return Err(cx.err(ProviderErrorKind::Other, "Unidentified archive type"));
        }
        Ok(bytes)
    }
}
