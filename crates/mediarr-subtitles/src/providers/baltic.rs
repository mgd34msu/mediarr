//! The Baltic sites: Subtitri.id and Nekur (Latvian films), and Subclub.eu (Estonian).

use std::time::Duration;

use serde_json::json;

use super::util::{all, asked, attr, doc_all, doc_first, first, fix_line_ending, parse_html, re, text};
use super::{BOTH, Cx, Found, MOVIES, PResult, Provider, ProviderInfo};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::{Video, sanitize};

fn archive_or_subtitle(cx: &Cx, bytes: Vec<u8>) -> PResult<Vec<u8>> {
    if archive::kind(&bytes).is_some()
        || crate::format::is_valid(&crate::format::encoding::decode(&bytes, None).0)
    {
        Ok(bytes)
    } else {
        Err(cx.err(ProviderErrorKind::Other, "Unidentified archive type"))
    }
}

fn film_matches(video: &Video, title: &str, year: Option<i32>, imdb: &str) -> Vec<&'static str> {
    let mut matches = Vec::new();
    if sanitize(title) == sanitize(&video.title) {
        matches.push("title");
    }
    if year.is_some() && year == video.year {
        matches.push("year");
    }
    if video.imdb_id.as_deref() == Some(imdb) {
        matches.push("imdb_id");
    }
    matches
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SubtitriId;

const SUBTITRI: &str = "https://subtitri.do.am";

#[async_trait::async_trait]
impl Provider for SubtitriId {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subtitriid", "Subtitri.id.lv", SUBTITRI)
            .describe("Latvian Subtitles Provider")
            .languages(&["lv"])
            .kinds(MOVIES)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "lv") else { return Ok(Vec::new()) };
        let mut out: Vec<Found> = Vec::new();
        for title in video.titles() {
            let bytes = cx
                .bytes_of(
                    cx.get(&format!("{SUBTITRI}/search/"))?
                        .browser()
                        .header("Referer", SUBTITRI)
                        .query(&[("q", title.as_str())])
                        .timeout(Duration::from_secs(10)),
                )
                .await?;
            if bytes.is_empty() {
                continue;
            }
            let pages: Vec<String> = {
                let html = parse_html(&String::from_utf8_lossy(&bytes));
                doc_all(&html, ".eBlock")
                    .into_iter()
                    .filter_map(|r| first(r, ".eTitle > a"))
                    .filter_map(|a| attr(a, "href"))
                    .collect()
            };
            for page_link in pages {
                let bytes = cx
                    .bytes_of(
                        cx.get(&page_link)?
                            .browser()
                            .header("Referer", SUBTITRI)
                            .timeout(Duration::from_secs(10)),
                    )
                    .await?;
                let parsed = {
                    let html = parse_html(&String::from_utf8_lossy(&bytes));
                    let name = doc_first(&html, ".main-header")
                        .map(text)
                        .and_then(|h| h.split(" / ").last().map(str::to_string));
                    let year = doc_first(&html, "#film-page-year")
                        .map(text)
                        .and_then(|y| y.trim().parse::<i32>().ok());
                    let imdb = doc_first(&html, "#actors-page > a")
                        .and_then(|a| attr(a, "href"))
                        .and_then(|h| h.trim_end_matches('/').rsplit('/').next().map(str::to_string));
                    let href = doc_first(&html, ".hvr").and_then(|a| attr(a, "href"));
                    match (name, href) {
                        (Some(n), Some(h)) => Some((n, year, imdb.unwrap_or_default(), h)),
                        _ => None,
                    }
                };
                let Some((name, year, imdb, href)) = parsed else { continue };
                let download = format!("{SUBTITRI}{href}");
                if out.iter().any(|f| f.id == download) {
                    continue;
                }
                let matches = film_matches(video, &name, year, &imdb);
                out.push(
                    Found::new("subtitriid", download.clone(), lang)
                        .link(page_link)
                        .matched(&matches)
                        .data(json!({ "url": download })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .browser()
                    .header("Referer", SUBTITRI)
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        archive_or_subtitle(cx, bytes)
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Nekur;

const NEKUR: &str = "http://subtitri.nekur.net/";

#[async_trait::async_trait]
impl Provider for Nekur {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("nekur", "Nekur", "http://subtitri.nekur.net")
            .describe("Latvian Subtitles Provider")
            .languages(&["lv"])
            .kinds(MOVIES)
            .read_posts(&["^/modules/Subtitles\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "lv") else { return Ok(Vec::new()) };
        let mut out: Vec<Found> = Vec::new();
        for title in video.titles() {
            let req = cx
                .post(&format!("{NEKUR}modules/Subtitles.php"))?
                .browser()
                .header("Referer", NEKUR)
                .form(&[("ajax", "1"), ("sSearch", title.as_str())])
                .timeout(Duration::from_secs(10));
            let bytes = cx.bytes_of(req).await?;
            if bytes.is_empty() {
                continue;
            }
            let html = parse_html(&String::from_utf8_lossy(&bytes));
            for row in doc_all(&html, "tbody > tr") {
                let Some(anchor) = first(row, ".title > a") else { continue };
                let name = anchor
                    .children()
                    .find_map(|c| c.value().as_text().map(|t| t.trim().to_string()))
                    .unwrap_or_default();
                let year = first(row, ".year")
                    .map(text)
                    .and_then(|y| y.trim_matches(|c| c == '(' || c == ')').parse::<i32>().ok());
                let Some(href) = attr(anchor, "href") else { continue };
                let download = format!("{NEKUR}{href}");
                let imdb = first(row, "td:nth-of-type(4) a")
                    .and_then(|a| attr(a, "href"))
                    .and_then(|h| h.trim_end_matches('/').rsplit('/').next().map(str::to_string))
                    .unwrap_or_default();
                let fps = first(row, ".fps").map(text).and_then(|f| f.trim().parse::<f64>().ok());
                let notes = first(row, ".notes").map(text).unwrap_or_default();
                if out.iter().any(|f| f.id == download) {
                    continue;
                }
                let matches = film_matches(video, &name, year, &imdb);
                out.push(
                    Found::new("nekur", download.clone(), lang)
                        .release(notes)
                        .link(download.clone())
                        .matched(&matches)
                        .fps(fps)
                        .data(json!({ "url": download })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .browser()
                    .header("Referer", NEKUR)
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        archive_or_subtitle(cx, bytes)
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Subclub;

const SUBCLUB: &str = "https://www.subclub.eu";

#[derive(Debug, Clone)]
struct Hit {
    archive_id: String,
    title: String,
    year: i32,
    season: Option<i32>,
    episode: Option<i32>,
    imdb: Option<String>,
    fps: Option<f64>,
    rating: f64,
    uploader: String,
}

fn parse_float(text: &str) -> Option<f64> {
    text.trim().replace(',', ".").split_whitespace().next()?.parse().ok()
}

impl Subclub {
    fn req(&self, cx: &Cx, url: &str) -> PResult<super::Req> {
        Ok(cx.get(url)?.browser().header("Referer", &format!("{SUBCLUB}/")))
    }

    async fn hits(&self, cx: &Cx, title: &str) -> PResult<Vec<Hit>> {
        let bytes = cx
            .bytes_of(
                self.req(cx, &format!("{SUBCLUB}/jutud.php"))?
                    .query(&[("otsing", title)])
                    .timeout(Duration::from_secs(30)),
            )
            .await?;
        let html = parse_html(&String::from_utf8_lossy(&bytes));
        let title_re =
            re(r"^(?P<title>.+?)\s*\((?P<year>\d{4})\)(?:\s*\[(?P<season>\d+)x(?P<episode>\d+)\])?\s*$");
        let mut hits = Vec::new();
        for row in doc_all(&html, "table#tale_list tbody > tr") {
            let tds: Vec<_> = row
                .children()
                .filter_map(scraper::ElementRef::wrap)
                .filter(|e| e.value().name() == "td")
                .collect();
            if tds.len() < 9 {
                continue;
            }
            let Some(link) = all(tds[1], "a.sc_link[href]")
                .into_iter()
                .find(|a| attr(*a, "href").is_some_and(|h| h.contains("down.php?id=")))
            else {
                continue;
            };
            let Some(archive_id) =
                super::util::captured(&re(r"down\.php\?id=(\d+)"), &attr(link, "href").unwrap_or_default())
            else {
                continue;
            };
            let anchor =
                link.text().collect::<Vec<_>>().join(" ").split_whitespace().collect::<Vec<_>>().join(" ");
            let Some(c) = title_re.captures(&anchor) else { continue };
            let imdb = first(tds[3], "a[href]")
                .and_then(|a| attr(a, "href"))
                .and_then(|h| super::util::captured(&re(r"(tt\d+)"), &h));
            let rating = first(tds[7], "span")
                .map(|s| s.text().collect::<String>())
                .unwrap_or_else(|| tds[7].text().collect());
            hits.push(Hit {
                archive_id,
                title: c["title"].trim().to_string(),
                year: c["year"].parse().unwrap_or(0),
                season: c.name("season").and_then(|m| m.as_str().parse().ok()),
                episode: c.name("episode").and_then(|m| m.as_str().parse().ok()),
                imdb,
                fps: parse_float(&tds[6].text().collect::<String>()),
                rating: parse_float(&rating).unwrap_or(0.0),
                uploader: text(tds[8]),
            });
        }
        hits.sort_by(|a, b| b.rating.total_cmp(&a.rating));
        Ok(hits)
    }

    fn fits(hit: &Hit, video: &Video) -> bool {
        if video.is_episode() {
            hit.season.is_some()
                && hit.episode.is_some()
                && (video.season.is_none() || hit.season == video.season)
                && (video.episode.is_none() || hit.episode == video.episode)
                && sanitize(&hit.title) == sanitize(&video.title)
        } else {
            hit.season.is_none()
                && hit.episode.is_none()
                && sanitize(&hit.title) == sanitize(&video.title)
                && video.year.is_none_or(|y| y == hit.year)
        }
    }
}

#[async_trait::async_trait]
impl Provider for Subclub {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subclub", "Subclub.eu", SUBCLUB)
            .describe("Estonian Subtitles Provider")
            .languages(&["et"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "et") else { return Ok(Vec::new()) };
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for title in video.titles().into_iter().filter(|t| !t.is_empty()) {
            let Ok(hits) = self.hits(cx, &title).await else { continue };
            for hit in hits {
                if seen.contains(&hit.archive_id) || !Self::fits(&hit, video) {
                    continue;
                }
                seen.push(hit.archive_id.clone());
                let Ok(bytes) = cx
                    .bytes_of(
                        self.req(cx, &format!("{SUBCLUB}/subtitles_archivecontent.php"))?
                            .query(&[("id", hit.archive_id.as_str())])
                            .timeout(Duration::from_secs(30)),
                    )
                    .await
                else {
                    continue;
                };
                let files: Vec<(String, Option<String>)> = {
                    let html = parse_html(&String::from_utf8_lossy(&bytes));
                    doc_all(&html, "a[href*=\"down.php\"]")
                        .into_iter()
                        .filter_map(|a| {
                            let href = attr(a, "href")?;
                            let name = text(a);
                            (href.contains("filename=") && archive::is_subtitle_name(&name)).then(|| {
                                (name, Some(format!("{SUBCLUB}/{}", href.trim_start_matches(['.', '/']))))
                            })
                        })
                        .collect()
                };
                let files = if files.is_empty() {
                    // No listing: the archive itself says what it holds.
                    let Ok(bytes) = cx
                        .bytes_of(
                            self.req(cx, &format!("{SUBCLUB}/down.php"))?
                                .query(&[("id", hit.archive_id.as_str())])
                                .timeout(Duration::from_secs(60)),
                        )
                        .await
                    else {
                        continue;
                    };
                    let Ok(members) = archive::members(&bytes) else { continue };
                    members
                        .into_iter()
                        .map(|m| m.name.rsplit('/').next().unwrap_or_default().to_string())
                        .filter(|n| !n.is_empty() && !n.starts_with('.') && archive::is_subtitle_name(n))
                        .map(|n| (n, None))
                        .collect()
                } else {
                    files
                };
                for (filename, link) in files {
                    let mut matches = Vec::new();
                    if video.is_movie() {
                        matches.push("title");
                    } else {
                        matches.extend(["series", "season", "episode"]);
                    }
                    if video.year == Some(hit.year) {
                        matches.push("year");
                    }
                    if let Some(imdb) = &hit.imdb {
                        if video.is_movie() && video.imdb_id.as_ref() == Some(imdb) {
                            matches.push("imdb_id");
                        } else if video.is_episode() && video.series_imdb_id.as_ref() == Some(imdb) {
                            matches.push("series_imdb_id");
                        }
                    }
                    let page = format!("{SUBCLUB}/down.php?id={}", hit.archive_id);
                    out.push(
                        Found::new("subclub", format!("{}/{filename}", hit.archive_id), lang)
                            .release(filename.clone())
                            .link(page)
                            .uploader(hit.uploader.clone())
                            .matched(&matches)
                            .fps(hit.fps)
                            .data(json!({ "archive": hit.archive_id, "filename": filename, "url": link })),
                    );
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = found.data_str("url");
        if !url.is_empty() {
            let bytes = cx.bytes_of(self.req(cx, &url)?.timeout(Duration::from_secs(30))).await?;
            if bytes.is_empty() {
                return Err(cx.err(
                    ProviderErrorKind::Other,
                    format!(
                        "subclub: empty response for id={} file={}",
                        found.data_str("archive"),
                        found.data_str("filename")
                    ),
                ));
            }
            return Ok(fix_line_ending(bytes));
        }
        let bytes = cx
            .bytes_of(
                self.req(cx, &format!("{SUBCLUB}/down.php"))?
                    .query(&[("id", found.data_str("archive"))])
                    .timeout(Duration::from_secs(60)),
            )
            .await?;
        let name = found.data_str("filename");
        archive::members(&bytes)
            .map_err(|_| cx.err(ProviderErrorKind::Other, "subclub: unsupported archive format"))?
            .into_iter()
            .find(|m| m.name.rsplit('/').next() == Some(name.as_str()))
            .map(|m| fix_line_ending(m.data))
            .ok_or_else(|| cx.err(ProviderErrorKind::Other, format!("{name} is no longer in the archive")))
    }
}
