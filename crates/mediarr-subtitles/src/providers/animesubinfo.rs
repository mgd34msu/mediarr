//! AnimeSub.info: Polish subtitles for anime, read from its search pages (ISO-8859-2).

use std::time::Duration;

use serde_json::json;

use super::util::{all, asked, attr, doc_all, first, parse_html, re, simple, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo};
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct AnimeSubInfo;

const SEARCH: &str = "http://animesub.info/szukaj.php";
const DOWNLOAD: &str = "http://animesub.info/sciagnij.php";

#[derive(Debug, Clone)]
struct Item {
    id: String,
    hash: String,
    title_org: String,
    title_eng: String,
    title_alt: String,
    author: String,
    format: String,
    description: String,
}

fn parse_results(page: &str) -> Vec<Item> {
    let html = parse_html(page);
    let mut out = Vec::new();
    for table in doc_all(&html, "table.Napisy") {
        if !attr(table, "style").unwrap_or_default().contains("text-align:center") {
            continue;
        }
        let rows = all(table, "tr.KNap");
        if rows.len() < 3 {
            continue;
        }
        let cells = |i: usize| all(rows[i], "td");
        let (r1, r2, r3) = (cells(0), cells(1), cells(2));
        let get = |row: &Vec<scraper::ElementRef>, i: usize| row.get(i).map(|c| text(*c)).unwrap_or_default();
        let author = r2
            .get(1)
            .map(|c| first(*c, "a").map(text).unwrap_or_else(|| text(*c)))
            .unwrap_or_default()
            .trim_start_matches('~')
            .to_string();
        let Some(download) = first(table, "tr.KKom") else { continue };
        let Some(form) = first(download, "form[method=\"POST\"]") else { continue };
        let (Some(id), Some(hash)) = (
            first(form, "input[name=\"id\"]").and_then(|i| attr(i, "value")),
            first(form, "input[name=\"sh\"]").and_then(|i| attr(i, "value")),
        ) else {
            continue;
        };
        let description = first(download, "td.KNap[align=\"left\"]")
            .map(|c| c.text().collect::<String>())
            .unwrap_or_default();
        out.push(Item {
            id,
            hash,
            title_org: get(&r1, 0),
            title_eng: get(&r2, 0),
            title_alt: get(&r3, 0),
            author,
            format: get(&r1, 3),
            description,
        });
    }
    out
}

fn release_groups(description: &str) -> Vec<String> {
    let Some(c) = re(r"(?i)Synchro[:\s]+([^\n<]+)").captures(description) else { return Vec::new() };
    let synchro = c[1].trim().to_string();
    let mut groups: Vec<String> =
        re(r"\[([^\]]+)\]").captures_iter(&synchro).map(|c| c[1].to_string()).collect();
    let cleaned = re(r"\[([^\]]+)\]").replace_all(&synchro, "$1");
    let cleaned = re(r"\([^)]+\)").replace_all(&cleaned, "");
    groups.extend(cleaned.split(',').map(|p| p.trim().to_string()).filter(|p| p.chars().count() > 2));
    groups.sort();
    groups.dedup();
    groups
}

impl AnimeSubInfo {
    async fn search_page(&self, cx: &Cx, title: &str, kind: &str) -> PResult<Option<String>> {
        let req = cx
            .get(SEARCH)?
            .browser()
            .header("Accept-Charset", "ISO-8859-2,utf-8;q=0.7,*;q=0.3")
            .query(&[("szukane", title), ("pTitle", kind), ("pSortuj", "pobrn")])
            .timeout(Duration::from_secs(10));
        match cx.bytes_of(req).await {
            Ok(bytes) => Ok(Some(encoding_rs::ISO_8859_2.decode(&bytes).0.into_owned())),
            Err(e) if matches!(e.kind, ProviderErrorKind::Configuration) => Err(e),
            Err(_) => Ok(None),
        }
    }
}

#[async_trait::async_trait]
impl Provider for AnimeSubInfo {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("animesubinfo", "AnimeSub.info", "http://animesub.info")
            .describe("Polish Anime Subtitles Provider")
            .languages(&["pl"])
            .kinds(BOTH)
            .read_posts(&["^/sciagnij\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "pl") else { return Ok(Vec::new()) };
        let mut strategies: Vec<(&str, String)> = Vec::new();
        let episode_strategies = |title: &str, eng: bool, out: &mut Vec<(&'static str, String)>| {
            let mut queries = Vec::new();
            if let Some(e) = video.episode {
                queries.push(format!("{title} ep{e:02}"));
            }
            if let Some(a) = video.absolute_episode {
                queries.push(format!("{title} ep{a}"));
            }
            if queries.is_empty() {
                queries.push(title.to_string());
            }
            for q in queries {
                if eng {
                    out.push(("en", q));
                } else {
                    out.push(("org", q.clone()));
                    out.push(("pl", q));
                }
            }
        };
        if video.is_episode() {
            episode_strategies(&video.title, true, &mut strategies);
            for alt in video.alternative_titles.iter().take(2) {
                episode_strategies(alt, false, &mut strategies);
            }
        } else {
            strategies.push(("en", video.title.clone()));
            for alt in video.alternative_titles.iter().take(2) {
                strategies.push(("org", alt.clone()));
                strategies.push(("pl", alt.clone()));
            }
        }
        let mut out: Vec<Found> = Vec::new();
        for (kind, title) in strategies {
            let Some(page) = self.search_page(cx, &title, kind).await? else { continue };
            for item in parse_results(&page) {
                if out.iter().any(|f| f.id == item.id) {
                    continue;
                }
                let titles = [&item.title_org, &item.title_eng, &item.title_alt];
                let mut episode = None;
                let mut season = None;
                for t in titles {
                    if episode.is_none() {
                        episode = re(r"(?i)(?:ep|episode)\s*(\d+)")
                            .captures(t)
                            .and_then(|c| c[1].parse::<i32>().ok());
                    }
                    if season.is_none() {
                        season = re(r"(?i)(?:Season|S)\s*(\d+)|(\d+)(?:nd|rd|th)\s+Season")
                            .captures(t)
                            .and_then(|c| c.get(1).or(c.get(2)))
                            .and_then(|m| m.as_str().parse::<i32>().ok());
                    }
                }
                let wanted = simple(&video.title);
                let in_title =
                    !wanted.is_empty() && titles.iter().any(|t| !t.is_empty() && simple(t).contains(&wanted));
                let mut matches = vec![if video.is_movie() { "movie" } else { "episode" }];
                if in_title {
                    matches.push("title");
                }
                if video.is_episode() {
                    if in_title {
                        matches.push("series");
                    }
                    let ep_match =
                        episode.is_some() && (episode == video.episode || episode == video.absolute_episode);
                    if !ep_match {
                        matches.retain(|m| *m != "episode");
                    }
                    if season.is_some() && season == video.season || season.is_none() && ep_match {
                        matches.push("season");
                    }
                    if let Some(group) = &video.release_group
                        && release_groups(&item.description).iter().any(|g| g.eq_ignore_ascii_case(group))
                    {
                        matches.push("release_group");
                    }
                } else if let Some(year) = video.year
                    && titles.iter().any(|t| super::util::year_in(t) == Some(year))
                {
                    matches.push("year");
                }
                if item.format.contains("Advanced SSA") {
                    matches.push("audio_codec");
                }
                out.push(
                    Found::new("animesubinfo", item.id.clone(), lang)
                        .release(format!("{} - {}", item.title_org, item.title_eng))
                        .link("http://animesub.info/")
                        .uploader(item.author.clone())
                        .matched(&matches)
                        .data(json!({ "hash": item.hash, "kind": kind, "title": title })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        // The download hash changes; it is read again from the search it came from.
        let mut hash = found.data_str("hash");
        if let Some(page) = self.search_page(cx, &found.data_str("title"), &found.data_str("kind")).await?
            && let Some(item) = parse_results(&page).into_iter().find(|i| i.id == found.id)
        {
            hash = item.hash;
        }
        if hash.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "no download hash"));
        }
        let req = cx
            .post(DOWNLOAD)?
            .browser()
            .form(&[("id", found.id.as_str()), ("sh", hash.as_str()), ("single_file", "Pobierz napisy")])
            .timeout(Duration::from_secs(10));
        let bytes = cx.bytes_of(req).await?;
        if bytes.len() < 50 {
            return Err(cx.err(ProviderErrorKind::Other, "the download was refused"));
        }
        Ok(super::util::fix_line_ending(bytes))
    }
}
