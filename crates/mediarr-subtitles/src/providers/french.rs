//! The French sites: Sous-Titres.eu (archives of a series' season or a film) and Subsynchro
//! (films).

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked, attr, doc_all, doc_first, first, fix_line_ending, jstr, parse_html, re, text};
use super::{BOTH, Cx, Found, MOVIES, PResult, Provider, ProviderInfo};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::{Guess, Video};

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SousTitresEu;

const SOUSTITRES: &str = "https://www.sous-titres.eu/";

impl SousTitresEu {
    async fn page(&self, cx: &Cx, url: &str, query: &[(&str, &str)]) -> PResult<String> {
        let bytes = cx
            .bytes_of(
                cx.get(url)?
                    .browser()
                    .header("Referer", SOUSTITRES)
                    .query(query)
                    .timeout(Duration::from_secs(30)),
            )
            .await?;
        Ok(String::from_utf8_lossy(&bytes).into_owned())
    }

    /// One find per subtitle of an archive that fits the video.
    fn finds(
        &self,
        video: &Video,
        bytes: &[u8],
        languages: &[SubLang],
        page: &str,
        download: &str,
        perfect: bool,
    ) -> Vec<Found> {
        let Ok(members) = archive::members(bytes) else { return Vec::new() };
        let mut out = Vec::new();
        for m in members {
            let base = m.name.rsplit('/').next().unwrap_or_default();
            if base.starts_with('.')
                || !archive::is_subtitle_name(&m.name)
                || m.name.to_lowercase().ends_with(".txt")
            {
                continue;
            }
            let lower = m.name.to_lowercase();
            let code = if lower.contains(".en.") { "en" } else { "fr" };
            let Some(lang) = asked(languages, code) else { continue };
            let stem = lower
                .get(..lower.len().saturating_sub(4))
                .unwrap_or(&lower)
                .trim_end_matches(['t', 'a', 'g'])
                .trim_end_matches(['e', 'n'])
                .trim_end_matches(['f', 'r'])
                .to_string();
            let guess = Guess::parse(super::util::release_kind(video), &stem);
            if video.is_episode()
                && (guess.season.is_none()
                    || guess.season != video.season
                    || !video.episode.is_some_and(|e| guess.episodes.contains(&e)))
            {
                continue;
            }
            let mut matches = Vec::new();
            if perfect {
                matches.push(if video.is_episode() { "series" } else { "title" });
            }
            out.push(
                Found::new("soustitreseu", m.name.clone(), lang)
                    .release(m.name.clone())
                    .link(page.to_string())
                    .matched(&matches)
                    .data(json!({ "url": download, "name": m.name })),
            );
        }
        out
    }
}

#[async_trait::async_trait]
impl Provider for SousTitresEu {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("soustitreseu", "Sous-Titres.eu", "https://www.sous-titres.eu")
            .describe("Mostly French Subtitles Provider")
            .languages(&["fr", "en"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let title = video.title.clone();
        let search = self.page(cx, &format!("{SOUSTITRES}search.html"), &[("q", title.as_str())]).await?;
        let pages: Vec<String> = {
            let html = parse_html(&search);
            let selector = if video.is_episode() { ".serie > h3 > a" } else { ".film > h3 > a" };
            doc_all(&html, selector)
                .into_iter()
                .filter(|a| {
                    if video.is_episode() {
                        text(*a).contains(&title)
                    } else {
                        text(*a).to_lowercase().contains(&title.to_lowercase())
                    }
                })
                .filter_map(|a| attr(a, "href"))
                .collect()
        };
        let perfect = !pages.is_empty();
        let mut out = Vec::new();
        for path in pages {
            let page_link = format!("{SOUSTITRES}{path}");
            let page = self.page(cx, &page_link, &[]).await?;
            let archives: Vec<String> = {
                let html = parse_html(&page);
                doc_all(&html, "a.subList")
                    .into_iter()
                    .filter_map(|item| {
                        let href = attr(item, "href")?;
                        if video.is_movie() {
                            return Some(format!("{SOUSTITRES}films/{href}"));
                        }
                        let number = first(item, ".episodenum").map(text).unwrap_or_default();
                        let (season, episode) = match number.split_once('×') {
                            Some((s, e)) => (s.trim().parse::<i32>().ok(), e.trim().parse::<i32>().ok()),
                            None => {
                                (number.chars().skip(1).collect::<String>().trim().parse::<i32>().ok(), None)
                            }
                        };
                        let fits = season == video.season && (episode.is_none() || episode == video.episode);
                        fits.then(|| format!("{SOUSTITRES}series/{href}"))
                    })
                    .collect()
            };
            for download in archives {
                let bytes = cx
                    .bytes_of(
                        cx.get(&download)?
                            .browser()
                            .header("Referer", SOUSTITRES)
                            .timeout(Duration::from_secs(30)),
                    )
                    .await?;
                if archive::kind(&bytes).is_none() {
                    continue;
                }
                out.extend(self.finds(video, &bytes, languages, &page_link, &download, perfect));
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .browser()
                    .header("Referer", SOUSTITRES)
                    .timeout(Duration::from_secs(30)),
            )
            .await?;
        let name = found.data_str("name");
        archive::members(&bytes)
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
            .into_iter()
            .find(|m| m.name == name)
            .map(|m| m.data)
            .ok_or_else(|| cx.err(ProviderErrorKind::Other, format!("{name} is no longer in the archive")))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Subsynchro;

const SUBSYNCHRO: &str = "https://www.subsynchro.com";

fn normalize(text: &str) -> String {
    re(r"[\W_]+").replace_all(&text.to_lowercase(), " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn title_matches(wanted: &str, candidate: &str) -> bool {
    let (w, f) = (normalize(wanted), normalize(candidate));
    if w.is_empty() || f.is_empty() {
        return false;
    }
    if w.chars().count() < 5 { w == f } else { format!(" {f} ").contains(&format!(" {w} ")) }
}

fn absolute(href: &str) -> String {
    url::Url::parse(&format!("{SUBSYNCHRO}/"))
        .and_then(|b| b.join(href))
        .map(|u| u.to_string())
        .unwrap_or_else(|_| href.to_string())
}

impl Subsynchro {
    fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str) -> PResult<super::Req> {
        Ok(cx
            .request(method, url)?
            .header("User-Agent", "Bazarr")
            .header("Referer", SUBSYNCHRO)
            .timeout(Duration::from_secs(10)))
    }

    /// The API's answer; none when it cannot be used and the pages are read instead.
    async fn api(&self, cx: &Cx, video: &Video, lang: SubLang) -> PResult<Option<Vec<Found>>> {
        let year = video.year.map(|y| y.to_string()).unwrap_or_default();
        let response = cx
            .send_any(
                self.req(cx, mediarr_http::Method::GET, &format!("{SUBSYNCHRO}/include/ajax/subMarin.php"))?
                    .query(&[("title", video.title.as_str()), ("year", year.as_str())]),
            )
            .await?;
        if !response.status().is_success() {
            return Ok(None);
        }
        let Ok(results) = serde_json::from_str::<Value>(&response.text().await.unwrap_or_default()) else {
            return Ok(None);
        };
        if !results.is_object() {
            return Ok(None);
        }
        if results.get("status").and_then(Value::as_i64) != Some(200) {
            return Ok(Some(Vec::new()));
        }
        let mut out = Vec::new();
        for entry in results.get("data").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            let url = jstr(entry, "telechargement");
            if url.is_empty() {
                continue;
            }
            let titled = [jstr(entry, "titre"), jstr(entry, "titre_original")]
                .iter()
                .any(|t| title_matches(&video.title, t));
            let release = entry.get("release").and_then(Value::as_str).unwrap_or("n/a").to_string();
            let filename = entry.get("filename").and_then(Value::as_str).unwrap_or("n/a").to_string();
            let shown = if release.len() > filename.len() { release } else { filename.clone() };
            out.push(
                Found::new("subsynchro", url.clone(), lang)
                    .release(shown)
                    .release(filename)
                    .link(url.clone())
                    .matched(if titled { &["title", "year"][..] } else { &[] })
                    .data(json!({ "url": url })),
            );
        }
        Ok(Some(out))
    }

    async fn soup(&self, cx: &Cx, url: &str) -> PResult<String> {
        cx.text_of(self.req(cx, mediarr_http::Method::GET, url)?).await
    }

    async fn film_entries(
        &self,
        cx: &Cx,
        page: &str,
        matches: &[&str],
        lang: SubLang,
    ) -> PResult<Vec<Found>> {
        let releases: Vec<(String, String)> = {
            let html = parse_html(page);
            doc_all(&html, "table.liste_release tr.ligne")
                .into_iter()
                .filter(|r| attr(*r, "class").is_some_and(|c| c.split_whitespace().any(|c| c == "fichier_1")))
                .filter_map(|r| first(r, "td.col3 a[title]"))
                .filter_map(|a| Some((absolute(&attr(a, "href")?), attr(a, "title")?)))
                .collect()
        };
        let mut out = Vec::new();
        for (url, info) in releases {
            let page = self.soup(cx, &url).await?;
            let html = parse_html(&page);
            for article in doc_all(&html, "article.fichier") {
                let (Some(name), Some(download)) =
                    (first(article, "h4 a"), first(article, "a.telecharger").and_then(|a| attr(a, "href")))
                else {
                    continue;
                };
                let name = text(name);
                let download = absolute(&download);
                let shown = if info.len() > name.len() { info.clone() } else { name.clone() };
                out.push(
                    Found::new("subsynchro", download.clone(), lang)
                        .release(shown)
                        .release(name)
                        .link(download.clone())
                        .matched(matches)
                        .data(json!({ "url": download })),
                );
            }
        }
        Ok(out)
    }

    async fn pages(&self, cx: &Cx, video: &Video, lang: SubLang) -> PResult<Vec<Found>> {
        let boundary = format!("----mediarr{:x}", chrono::Utc::now().timestamp_nanos_opt().unwrap_or(0));
        let body = format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"q\"\r\n\r\n{}\r\n--{boundary}--\r\n",
            video.title
        );
        let req = self
            .req(cx, mediarr_http::Method::POST, &format!("{SUBSYNCHRO}/tous-les-films.html"))?
            .body(&format!("multipart/form-data; boundary={boundary}"), body.into_bytes());
        let response = cx.send(req).await?;
        let landed = response.url().to_string();
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        let year_of = |u: &str| {
            url::Url::parse(u)
                .ok()
                .and_then(|u| super::util::captured(&re(r"/(\d{4})/\d+-"), u.path()))
                .and_then(|y| y.parse::<i32>().ok())
        };
        let (direct, candidates): (bool, Vec<(String, Vec<String>)>) = {
            let html = parse_html(&page);
            if doc_first(&html, "table.liste_release").is_some() {
                let og = doc_first(&html, "meta[property=\"og:title\"]")
                    .and_then(|m| attr(m, "content"))
                    .and_then(|c| super::util::captured(&re(r"«\s*(.+?)\s*»"), &c))
                    .unwrap_or_default();
                (true, vec![(landed.clone(), vec![og])])
            } else {
                let list = doc_all(&html, "li.col2")
                    .into_iter()
                    .filter_map(|item| {
                        let link = first(item, "h2 a[href]")?;
                        Some((
                            absolute(&attr(link, "href")?),
                            vec![text(link), attr(item, "title").unwrap_or_default()],
                        ))
                    })
                    .collect();
                (false, list)
            }
        };
        let mut out = Vec::new();
        for (url, titles) in candidates {
            if !titles.iter().any(|t| title_matches(&video.title, t)) {
                continue;
            }
            let mut matches = vec!["title"];
            if let (Some(v), Some(y)) = (video.year, year_of(&url)) {
                if v != y {
                    continue;
                }
                matches.push("year");
            }
            let film = if direct { page.clone() } else { self.soup(cx, &url).await? };
            out.extend(self.film_entries(cx, &film, &matches, lang).await?);
        }
        Ok(out)
    }
}

#[async_trait::async_trait]
impl Provider for Subsynchro {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subsynchro", "Subsynchro", SUBSYNCHRO)
            .describe("French Subtitles Provider")
            .languages(&["fr"])
            .kinds(MOVIES)
            .read_posts(&["^/tous-les-films\\.html$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "fr") else { return Ok(Vec::new()) };
        match self.api(cx, video, lang).await? {
            Some(found) => Ok(found),
            None => self.pages(cx, video, lang).await,
        }
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx.bytes_of(self.req(cx, mediarr_http::Method::GET, &found.data_str("url"))?).await?;
        if !matches!(archive::kind(&bytes), Some(archive::Kind::Zip)) {
            return Err(cx.err(
                ProviderErrorKind::ApiThrottled,
                format!("Unknown file type: {}", found.data_str("url")),
            ));
        }
        archive::members(&bytes)
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
            .into_iter()
            .find(|m| {
                !m.name.rsplit('/').next().unwrap_or_default().starts_with('.')
                    && archive::is_subtitle_name(&m.name)
            })
            .map(|m| fix_line_ending(m.data))
            .ok_or_else(|| {
                cx.err(ProviderErrorKind::ApiThrottled, "Can not find the subtitle in the zip file")
            })
    }
}
