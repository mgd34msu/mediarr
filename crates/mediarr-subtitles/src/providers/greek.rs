//! The Greek sites: GreekSubs, Greek-Subtitles and XSubs.tv.

use std::time::Duration;

use serde_json::json;

use super::util::{
    all, asked, attr, doc_all, doc_first, first, fix_line_ending, parse_html, re, set_cookie, text,
};
use super::{BOTH, Cx, EPISODES, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Video, sanitize, sanitize_release_group};

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct GreekSubs;

const GREEKSUBS: &str = "https://greeksubs.net/";

impl GreekSubs {
    fn rows(page: &str, referer: &str, languages: &[SubLang]) -> Vec<Found> {
        let html = parse_html(page);
        let Some(sec_code) = doc_first(&html, "input#secCode").and_then(|i| attr(i, "value")) else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for row in doc_all(&html, "#elSub > tbody > tr") {
            let Some(button) = all(row, "button[onclick]")
                .into_iter()
                .find(|b| attr(*b, "onclick").is_some_and(|o| o.starts_with("downloadMe")))
            else {
                continue;
            };
            let Some(id) = re(r"downloadMe\('([^']+)'\)")
                .captures(&attr(button, "onclick").unwrap_or_default())
                .map(|c| c[1].to_string())
            else {
                continue;
            };
            let Some(code) = all(row, "img[src]")
                .into_iter()
                .find(|i| attr(*i, "src").is_some_and(|s| s.contains("/resources/lang/")))
                .and_then(|i| attr(i, "alt"))
            else {
                continue;
            };
            let Some(language) = Language::from_code2(&code) else { continue };
            let Some(lang) = super::util::asked_as(languages, &language, false, false) else { continue };
            let cells = all(row, "td");
            let Some(index) = cells.iter().position(|c| first(*c, "button[onclick]").is_some()) else {
                continue;
            };
            let Some(version) = cells.get(index + 2).map(|c| text(*c)) else { continue };
            let Some(uploader) = first(row, ".userNameBox").map(text) else { continue };
            let link = format!("{GREEKSUBS}dll/{id}/0/{sec_code}");
            out.push(
                Found::new("greeksubs", id.clone(), lang)
                    .release(version.replace('-', "."))
                    .link(link.clone())
                    .uploader(uploader)
                    .data(json!({ "url": link, "referer": referer, "id": id })),
            );
        }
        out
    }
}

#[async_trait::async_trait]
impl Provider for GreekSubs {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("greeksubs", "GreekSubs", "https://greeksubs.net")
            .describe("Greek Subtitles Provider")
            .languages(&["el"])
            .kinds(BOTH)
            .read_posts(&["^/dll/.*$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let imdb = if video.is_episode() { video.series_imdb_id.clone() } else { video.imdb_id.clone() };
        let Some(imdb) = imdb else { return Ok(Vec::new()) };
        let search = format!("{GREEKSUBS}en/view/{imdb}");
        let response = cx.send_any(cx.get(&search)?.browser().timeout(Duration::from_secs(30))).await?;
        match response.status().as_u16() {
            404 => return Ok(Vec::new()),
            200 => {}
            s => {
                return Err(cx
                    .status_error(mediarr_http::StatusCode::from_u16(s).unwrap_or_default(), response)
                    .await);
            }
        }
        let page =
            String::from_utf8_lossy(&response.bytes().await.map_err(|e| cx.transport_error(e))?).into_owned();
        let mut found = if video.is_movie() {
            Self::rows(&page, &search, languages)
        } else {
            let pages: Vec<String> = {
                let html = parse_html(&page);
                doc_all(&html, "div.col-lg-offset-2.col-md-8.text-center.top30.bottom10 > a")
                    .into_iter()
                    .filter_map(|a| {
                        let label = text(a);
                        let c = re(r"Season (\d+) Episode (\d+)").captures(&label)?;
                        let (s, e) = (c[1].parse::<i32>().ok()?, c[2].parse::<i32>().ok()?);
                        (Some(s) == video.season && Some(e) == video.episode)
                            .then(|| attr(a, "href"))
                            .flatten()
                    })
                    .collect()
            };
            let mut out = Vec::new();
            for episode_page in pages {
                let bytes =
                    cx.bytes_of(cx.get(&episode_page)?.browser().timeout(Duration::from_secs(30))).await?;
                out.extend(Self::rows(&String::from_utf8_lossy(&bytes), &episode_page, languages));
            }
            out
        };
        if video.is_episode() {
            for f in &mut found {
                f.matches.insert("year".into());
            }
        }
        Ok(found)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let referer = found.data_str("referer");
        let mut url = found.data_str("url");
        let mut response = cx
            .send_any(cx.get(&url)?.browser().header("Referer", &referer).timeout(Duration::from_secs(30)))
            .await?;
        // An expired security code sends the download back to the site's front page.
        if response.url().as_str() != url {
            let page = cx.text_of(cx.get(&referer)?.browser().timeout(Duration::from_secs(30))).await?;
            let code = {
                let html = parse_html(&page);
                doc_first(&html, "input#secCode").and_then(|i| attr(i, "value")).filter(|v| !v.is_empty())
            };
            let Some(code) = code else {
                return Err(cx.err(ProviderErrorKind::Other, "the download link could not be renewed"));
            };
            url = format!("{GREEKSUBS}dll/{}/0/{code}", found.data_str("id"));
            response = cx
                .send_any(
                    cx.get(&url)?.browser().header("Referer", &referer).timeout(Duration::from_secs(30)),
                )
                .await?;
            if response.url().as_str() != url {
                return Err(cx.err(ProviderErrorKind::Other, "the download link could not be renewed"));
            }
        }
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        let header = |name: &str| {
            response.headers().get(name).and_then(|v| v.to_str().ok()).unwrap_or_default().to_lowercase()
        };
        let (kind, disposition) = (header("content-type"), header("content-disposition"));
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if !bytes.is_empty()
            && (disposition.contains("attachment") || (!kind.is_empty() && !kind.starts_with("text/html")))
        {
            return Ok(fix_line_ending(bytes));
        }
        let form = {
            let html = parse_html(&String::from_utf8_lossy(&bytes));
            let value =
                |name: &str| doc_first(&html, &format!("[name=\"{name}\"]")).and_then(|e| attr(e, "value"));
            match (value("langcode"), value("uid"), value("output"), value("dll")) {
                (Some(a), Some(b), Some(c), Some(d)) => {
                    Some([("langcode", a), ("uid", b), ("output", c), ("dll", d)])
                }
                _ => None,
            }
        };
        let Some(form) = form else {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download form is missing"));
        };
        let bytes = cx
            .bytes_of(
                cx.post(&url)?.browser().header("Referer", &url).form(&form).timeout(Duration::from_secs(10)),
            )
            .await?;
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "the download is empty"));
        }
        Ok(fix_line_ending(bytes))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct GreekSubtitles;

const GREEK_SUBTITLES: &str = "http://gr.greek-subtitles.com/";

#[async_trait::async_trait]
impl Provider for GreekSubtitles {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("greeksubtitles", "Greek-Subtitles", "http://gr.greek-subtitles.com")
            .describe("Greek Subtitles Provider")
            .languages(&["el", "en"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut out: Vec<Found> = Vec::new();
        for title in video.titles() {
            let mut keyword = title.clone();
            if let (true, Some(s), Some(e)) = (video.is_episode(), video.season, video.episode) {
                keyword = format!("{keyword} S{s:02}E{e:02}");
            } else if let Some(y) = video.year {
                keyword = format!("{keyword} {y:4}");
            }
            let mut link = format!("{GREEK_SUBTITLES}search.php?name={}", super::util::encode(&keyword));
            let mut pages = 0;
            loop {
                pages += 1;
                let bytes = cx.bytes_of(cx.get(&link)?.browser().timeout(Duration::from_secs(30))).await?;
                if bytes.is_empty() {
                    break;
                }
                let page = String::from_utf8_lossy(&bytes).into_owned();
                let next = {
                    let html = parse_html(&page);
                    for cell in doc_all(&html, "td.latest_name > a:nth-of-type(1)") {
                        let Some(href) = attr(cell, "href") else { continue };
                        let Some(id) = href.rsplit('/').nth(1).and_then(|i| i.parse::<i64>().ok()) else {
                            continue;
                        };
                        let code = cell
                            .parent()
                            .and_then(scraper::ElementRef::wrap)
                            .and_then(|p| first(p, "img"))
                            .and_then(|i| attr(i, "src"))
                            .and_then(|s| {
                                s.rsplit('/').next().and_then(|f| f.split('.').next()).map(str::to_string)
                            })
                            .unwrap_or_default();
                        let code = match code.as_str() {
                            "gr" => "el",
                            "uk" | "gb" => "en",
                            other => other,
                        };
                        let Some(lang) = asked(languages, code) else { continue };
                        let download = format!("http://www.greeksubtitles.info/getp.php?id={id}");
                        if out.iter().any(|f| f.id == download) {
                            continue;
                        }
                        let mut found = Found::new("greeksubtitles", download.clone(), lang)
                            .release(text(cell))
                            .link(href.clone())
                            .data(json!({ "url": download, "page": href }));
                        if video.is_episode() {
                            found.matches.insert("year".into());
                        }
                        out.push(found);
                    }
                    doc_all(&html, "td a").into_iter().find_map(|a| {
                        let href = attr(a, "href")?;
                        (text(a).contains("Next") && href.contains("search.php"))
                            .then(|| format!("{GREEK_SUBTITLES}{href}"))
                    })
                };
                match next {
                    Some(n) if pages < 50 => link = n,
                    _ => break,
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .browser()
                    .header("Referer", &found.data_str("page"))
                    .timeout(Duration::from_secs(30)),
            )
            .await?;
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "the download is empty"));
        }
        let member = archive::members(&bytes)
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
            .into_iter()
            .find(|m| {
                !m.name.rsplit('/').next().unwrap_or_default().starts_with('.')
                    && archive::is_subtitle_name(&m.name)
            });
        let Some(member) = member else {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the archive holds no subtitle"));
        };
        let data = match std::str::from_utf8(&member.data) {
            Ok(_) => member.data,
            Err(_) => encoding_rs::WINDOWS_1253.decode(&member.data).0.into_owned().into_bytes(),
        };
        Ok(fix_line_ending(data))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct XSubs;

const XSUBS: &str = "http://xsubs.tv";
const SHOWS_CACHE: Duration = Duration::from_secs(7 * 24 * 3600);

fn named<'a, 'i, 'n>(
    node: roxmltree::Node<'a, 'i>,
    name: &'n str,
) -> impl Iterator<Item = roxmltree::Node<'a, 'i>> + use<'a, 'i, 'n> {
    node.descendants().filter(move |n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(name))
}

fn attr_of(node: roxmltree::Node<'_, '_>, name: &str) -> String {
    node.attributes()
        .find(|a| a.name().eq_ignore_ascii_case(name))
        .map(|a| a.value().to_string())
        .unwrap_or_default()
}

fn node_text(node: roxmltree::Node<'_, '_>) -> String {
    node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect::<String>().trim().to_string()
}

/// XML that is not well formed only for an ampersand written as itself, made readable. A
/// document that reads as it is stays untouched.
fn with_ampersands_escaped(text: String) -> String {
    if roxmltree::Document::parse(&text).is_ok() {
        return text;
    }
    re(r"&(amp;|lt;|gt;|quot;|apos;|#[0-9]+;|#x[0-9A-Fa-f]+;)?")
        .replace_all(
            &text,
            |c: &regex::Captures| {
                if c.get(1).is_some() { c[0].to_string() } else { "&amp;".to_string() }
            },
        )
        .into_owned()
}

impl XSubs {
    async fn login(&self, cx: &Cx) -> PResult<()> {
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() && pass.is_empty() || cx.recall("signed_in").await.is_some() {
            return Ok(());
        }
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("Username and password must be specified"));
        }
        let url = format!("{XSUBS}/xforum/account/signin/");
        let response = cx.send_any(cx.get(&url)?.header("User-Agent", "Subliminal/2.1")).await?;
        let Some(token) = set_cookie(&response, "csrftoken") else {
            return Err(cx.err(ProviderErrorKind::Authentication, "the sign-in page gave no CSRF token"));
        };
        let response = cx
            .send_any(
                cx.post(&url)?
                    .header("User-Agent", "Subliminal/2.1")
                    .form(&[
                        ("username", user.as_str()),
                        ("password", pass.as_str()),
                        ("csrfmiddlewaretoken", token.as_str()),
                    ])
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if response.url().path().ends_with("/signin/") {
            return Err(cx.err(ProviderErrorKind::Authentication, user));
        }
        cx.remember("signed_in", "1").await;
        Ok(())
    }

    async fn xml(&self, cx: &Cx, path: &str) -> PResult<String> {
        let text = cx
            .text_of(
                cx.get(&format!("{XSUBS}{path}"))?
                    .header("User-Agent", "Subliminal/2.1")
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        Ok(with_ampersands_escaped(text))
    }

    async fn show_ids(&self, cx: &Cx) -> PResult<Vec<(String, i64)>> {
        let (text, downloaded) = match cx.recall_fresh("shows", SHOWS_CACHE).await {
            Some(t) => (t, false),
            None => (self.xml(cx, "/series/all.xml").await?, true),
        };
        let doc = roxmltree::Document::parse(&text).map_err(|e| cx.parse_error(e))?;
        let mut ids = Vec::new();
        if let Some(category) = named(doc.root(), "seriesl").find(|c| attr_of(*c, "category") == "Σειρές")
        {
            for show in named(category, "series") {
                let name = node_text(show);
                let name =
                    re(r"^(.*?)( \[\D+\])*$").captures(&name).map(|c| c[1].to_string()).unwrap_or(name);
                if let Ok(id) = attr_of(show, "srsid").parse() {
                    ids.push((sanitize(&name), id));
                }
            }
        }
        // Only a list just downloaded is stored, so that its age counts from the download.
        if downloaded && !ids.is_empty() {
            cx.remember_fresh("shows", text).await;
        }
        Ok(ids)
    }
}

#[async_trait::async_trait]
impl Provider for XSubs {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("xsubs", "XSubs", XSUBS)
            .describe("Greek Subtitles Provider")
            .languages(&["el"])
            .kinds(EPISODES)
            .fields(vec![F::text("username", "Username"), F::password("password", "Password")])
            .read_posts(&["^/xforum/account/signin/$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "el") else { return Ok(Vec::new()) };
        let (Some(season), Some(episode)) = (video.season, video.episode) else { return Ok(Vec::new()) };
        self.login(cx).await?;
        let shows = self.show_ids(cx).await?;
        let lookup = |name: &str| shows.iter().find(|(n, _)| n == name).map(|(_, id)| *id);
        let mut names = Vec::new();
        for title in video.titles() {
            let s = sanitize(&title);
            names.push(s.clone());
            if let Some(c) = re(r"^([A-Za-z]{1,3}) (.*)$").captures(&s) {
                names.push(format!("{} {}", &c[2], &c[1]));
            }
        }
        let mut show_id = None;
        for name in &names {
            if let Some(y) = video.year {
                show_id = lookup(&format!("{name} {y}")).or_else(|| lookup(&format!("{name} [{y}]")));
            }
            show_id = show_id.or_else(|| lookup(name));
            if show_id.is_some() {
                break;
            }
        }
        let Some(show_id) = show_id else { return Ok(Vec::new()) };
        let main = self.xml(cx, &format!("/series/{show_id}/main.xml")).await?;
        let (series, season_id) = {
            let doc = roxmltree::Document::parse(&main).map_err(|e| cx.parse_error(e))?;
            let name = named(doc.root(), "name").next().map(node_text).unwrap_or_default();
            let series =
                re(r"^(.*?)( [\[(].{2,4}[\])])*$").captures(&name).map(|c| c[1].to_string()).unwrap_or(name);
            let season_id = named(doc.root(), "series_group")
                .find(|g| attr_of(*g, "ssnnum").parse::<i32>().ok() == Some(season))
                .and_then(|g| attr_of(g, "ssnid").parse::<i64>().ok());
            (series, season_id)
        };
        let Some(season_id) = season_id else { return Ok(Vec::new()) };
        let listing = self.xml(cx, &format!("/series/{show_id}/{season_id}.xml")).await?;
        let doc = roxmltree::Document::parse(&listing).map_err(|e| cx.parse_error(e))?;
        let mut out = Vec::new();
        for group in named(doc.root(), "subg") {
            let Some(info) = named(group, "etitle").next() else { continue };
            let episodes: Vec<i32> = re(r"^(\d+)(-(\d+))*$")
                .captures(&attr_of(info, "number"))
                .map(|c| {
                    [c.get(1), c.get(3)]
                        .into_iter()
                        .flatten()
                        .filter_map(|m| m.as_str().parse().ok())
                        .collect()
                })
                .unwrap_or_default();
            let Some(sgt) = named(group, "sgt").next() else { continue };
            let (Ok(sub_season), Ok(episode_id)) =
                (attr_of(sgt, "ssnnum").parse::<i32>(), attr_of(sgt, "epsid").parse::<i64>())
            else {
                continue;
            };
            if sub_season != season || !episodes.contains(&episode) {
                continue;
            }
            let title = attr_of(info, "title");
            for sr in named(group, "sr") {
                if attr_of(sr, "published_on").is_empty() {
                    continue;
                }
                let Ok(release_id) = attr_of(sr, "rlsid").parse::<i64>() else { continue };
                let version = format!(
                    "{} {}",
                    named(sr, "fmt").next().map(node_text).unwrap_or_default(),
                    named(sr, "team").next().map(node_text).unwrap_or_default()
                );
                let page =
                    format!("{XSUBS}/ice/xsw.xml?srsid={show_id}#{season_id};{sub_season};{episode_id}");
                let download = format!("{XSUBS}/xthru/getsub/{release_id}");
                let mut matches = vec!["season", "episode"];
                if video.titles().iter().any(|t| sanitize(t) == sanitize(&series)) {
                    matches.push("series");
                }
                if video.episode_title.as_deref().is_some_and(|t| sanitize(t) == sanitize(&title)) {
                    matches.push("title");
                }
                // The show was looked up with the video's year; a video without one matches a
                // series that release names carry no year for.
                if video.year.is_some() || video.original_series {
                    matches.push("year");
                }
                if let Some(group) = &video.release_group
                    && sanitize_release_group(&version).contains(&sanitize_release_group(group))
                {
                    matches.push("release_group");
                }
                out.push(
                    Found::new("xsubs", download.clone(), lang)
                        .release(version.trim().to_string())
                        .link(page.clone())
                        .matched(&matches)
                        .data(json!({ "url": download, "page": page })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        self.login(cx).await?;
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .header("User-Agent", "Subliminal/2.1")
                    .header("Referer", &found.data_str("page"))
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "the download is empty"));
        }
        let data = match std::str::from_utf8(&bytes) {
            Ok(_) => bytes,
            Err(_) => encoding_rs::WINDOWS_1253.decode(&bytes).0.into_owned().into_bytes(),
        };
        Ok(fix_line_ending(data))
    }
}
