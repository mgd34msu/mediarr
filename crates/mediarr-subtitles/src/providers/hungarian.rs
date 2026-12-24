//! The Hungarian sites: Hosszupuska and Feliratok.eu (SuperSubtitles).

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};

use super::util::{all, asked, attr, doc_all, first, parse_html, re, text};
use super::{BOTH, Cx, EPISODES, Found, PResult, Provider, ProviderInfo};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Video, sanitize, sanitize_release_group};

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Hosszupuska;

const HOSSZUPUSKA: &str = "http://hosszupuskasub.com/";

fn hosszupuska_naming(title: &str) -> String {
    match title {
        "Stargate Origins" => "Stargate: Origins".into(),
        "Marvel's Agents of S.H.I.E.L.D." => "Marvels+Agents+of+S.H.I.E.L.D".into(),
        "Mayans M.C." => "Mayans MC".into(),
        other => other.into(),
    }
}

fn on_hosszupuska(link: &str) -> bool {
    url::Url::parse(link).is_ok_and(|u| {
        u.host_str().is_some_and(|h| h == "hosszupuskasub.com" || h.ends_with(".hosszupuskasub.com"))
    })
}

#[async_trait::async_trait]
impl Provider for Hosszupuska {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("hosszupuska", "Hosszupuska", "http://hosszupuskasub.com")
            .describe("Hungarian Subtitles Provider")
            .languages(&["hu", "en"])
            .kinds(EPISODES)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let (Some(season), Some(episode)) = (video.season, video.episode) else { return Ok(Vec::new()) };
        let url = format!(
            "{HOSSZUPUSKA}sorozatok.php?cim={}&evad={season:02}&resz={episode:02}&nyelvtipus=%25&x=24&y=8",
            video.title.replace(' ', "+")
        );
        let bytes = cx
            .bytes_of(cx.get(&url)?.header("User-Agent", "Sub-Zero/2").timeout(Duration::from_secs(10)))
            .await?;
        let page = match std::str::from_utf8(&bytes) {
            Ok(s) => s.to_string(),
            Err(_) => encoding_rs::WINDOWS_1250.decode(&bytes).0.into_owned(),
        };
        let html = parse_html(&page);
        let marker = "this.style.backgroundImage='url(css/over2.jpg)";
        let mut out = Vec::new();
        for table in doc_all(&html, "table") {
            let inner = table.html();
            if !inner.contains(marker) || !inner.contains("css/infooldal.png") {
                continue;
            }
            for row in all(table, "tr") {
                if !row.html().contains(marker) {
                    continue;
                }
                let cells = all(row, "td");
                let Some(name_cell) = cells.get(1) else { continue };
                let name_text = name_cell.text().collect::<String>();
                let parens = name_text.matches('(').count();
                let episode_re = re(r"s(\d{1,2})e(\d{1,2})");
                let (english, year, version) = match parens {
                    1 => {
                        let parts: Vec<&str> = episode_re.split(&name_text).collect();
                        (
                            parts.get(1).map(|s| s.to_string()),
                            None,
                            name_text.split('(').nth(1).and_then(|v| v.split(')').next()).map(str::to_string),
                        )
                    }
                    2 => {
                        let year = re(r"\((\d{4})\)")
                            .captures(name_text.trim())
                            .and_then(|c| c[1].parse::<i32>().ok());
                        let before = name_text.split('(').next().unwrap_or_default();
                        let name = episode_re.split(before).next().map(str::to_string);
                        (
                            name,
                            year,
                            name_text.split('(').nth(2).and_then(|v| v.split(')').next()).map(str::to_string),
                        )
                    }
                    _ => (None, None, None),
                };
                let Some(english) = english.map(|e| e.trim().to_string()).filter(|e| !e.is_empty()) else {
                    continue;
                };
                let bold = first(*name_cell, "b").map(text).unwrap_or_default();
                let sub_season =
                    super::util::captured(&re(r"s(\d{1,2})"), &bold).and_then(|s| s.parse::<i32>().ok());
                let sub_episode =
                    super::util::captured(&re(r"e(\d{1,2})"), &bold).and_then(|e| e.parse::<i32>().ok());
                if sub_season != Some(season) || sub_episode != Some(episode) {
                    continue;
                }
                let flag = cells
                    .get(2)
                    .and_then(|c| first(*c, "img"))
                    .and_then(|i| attr(i, "src"))
                    .and_then(|s| s.split('/').nth(1).map(str::to_string));
                let code = match flag.as_deref() {
                    Some("1.gif") => "hu",
                    Some("2.gif") => "en",
                    _ => continue,
                };
                let Some(lang) = asked(languages, code) else { continue };
                // The cell links to the file twice, first by way of an advertising service.
                let own_link = cells
                    .get(6)
                    .into_iter()
                    .flat_map(|c| all(*c, "a"))
                    .filter_map(|a| attr(a, "href"))
                    .map(|href| super::util::absolute(HOSSZUPUSKA, &href))
                    .find(|link| on_hosszupuska(link));
                let Some(link) = own_link else { continue };
                let id =
                    link.split('=').nth(1).and_then(|s| s.split('.').next()).unwrap_or(&link).to_string();
                let version = version.unwrap_or_default();
                let releases: Vec<String> = version.split(',').map(|s| s.trim().to_string()).collect();
                let mut matches = vec!["season", "episode"];
                let named = sanitize(&english) == sanitize(&hosszupuska_naming(&video.title))
                    || sanitize(&english) == sanitize(&video.title);
                if named {
                    matches.push("series");
                }
                if (named && year.is_none()) || (video.year.is_some() && video.year == year) {
                    matches.push("year");
                }
                if let Some(group) = &video.release_group
                    && sanitize_release_group(&version).contains(&sanitize_release_group(group))
                {
                    matches.push("release_group");
                }
                out.push(
                    Found::new("hosszupuska", id, lang)
                        .releases(releases)
                        .link(link.clone())
                        .matched(&matches)
                        .data(json!({ "url": link })),
                );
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
        if archive::kind(&bytes).is_none() {
            return Err(cx.err(ProviderErrorKind::Other, "Unidentified archive type"));
        }
        Ok(bytes)
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SuperSubtitles;

const FELIRATOK: &str = "https://www.feliratok.eu/";

fn feliratok_language(name: &str) -> Option<Language> {
    match name {
        "Magyar" => Language::from_code2("hu"),
        "Angol" => Language::from_code2("en"),
        _ => None,
    }
}

fn tv_naming(title: &str) -> String {
    let fixed = match title {
        "DC's Legends of Tomorrow" => "Legends of Tomorrow".to_string(),
        "Star Trek: The Next Generation" => "Star Trek TNG".to_string(),
        "Loki (aka. Marvel's Loki)" => "Loki".to_string(),
        other => other.replace("Marvel's", ""),
    };
    fixed.trim().to_string()
}

#[derive(Debug, Clone)]
struct Item {
    id: String,
    name: String,
    lang: Language,
    forced: bool,
    season: Option<i32>,
    episode: Option<i32>,
    uploader: String,
    releases: Vec<String>,
    year: Option<i32>,
    imdb: Option<String>,
    link: String,
}

impl SuperSubtitles {
    fn req(&self, cx: &Cx, url: &str) -> PResult<super::Req> {
        Ok(cx
            .get(url)?
            .browser()
            .header("Referer", "https://www.feliratok.eu/index.php")
            .timeout(Duration::from_secs(30)))
    }

    async fn imdb_of(&self, cx: &Cx, id: &str) -> PResult<Option<String>> {
        let page =
            cx.text_of(self.req(cx, &format!("{FELIRATOK}index.php?tipus=adatlap&azon=a_{id}"))?).await?;
        let html = parse_html(&page);
        Ok(doc_all(&html, "a")
            .into_iter()
            .map(|a| a.html())
            .find(|h| h.contains("imdb.com"))
            .map(|h| super::util::captured(&re(r#"www\.imdb\.com/title/(.*?)/""#), &h).unwrap_or_default()))
    }

    async fn series_id(
        &self,
        cx: &Cx,
        term: &str,
        year: Option<i32>,
        original: &str,
    ) -> PResult<Option<String>> {
        let response = cx
            .send_any(self.req(cx, &format!("{FELIRATOK}index.php?term={term}&nyelv=0&action=autoname"))?)
            .await?;
        let Ok(results) =
            serde_json::from_str::<Value>(&response.text().await.map_err(|e| cx.transport_error(e))?)
        else {
            return Ok(None);
        };
        let wanted = sanitize(&original.replace("& ", ""));
        for result in results.as_array().map(Vec::as_slice).unwrap_or_default() {
            let name = super::util::jstr(result, "name");
            let result_year =
                super::util::captured(&re(r"\((\d{4})\)"), &name).and_then(|y| y.parse::<i32>().ok());
            let Some(title) = super::util::captured(&re(r"^(.*)\(\d{4}\)"), &name) else { continue };
            let id = match result.get("ID") {
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::String(s)) => s.clone(),
                _ => continue,
            };
            for candidate in [title.clone(), tv_naming(&title)] {
                let candidate = candidate.trim().replace('\u{FFFD}', "").replace("& ", "");
                if candidate.is_empty() {
                    continue;
                }
                if sanitize(&candidate) == wanted
                    && (year.is_none() || (result_year.is_some() && result_year == year))
                {
                    return Ok(Some(id));
                }
            }
        }
        Ok(None)
    }

    /// The subtitles of a season (and episode) from the site's XBMC listing: those of the
    /// episode and the season packs.
    async fn listing(
        &self,
        cx: &Cx,
        series: &str,
        season: i32,
        episode: Option<i32>,
        wanted_episode: i32,
    ) -> PResult<(Vec<Item>, Vec<Item>)> {
        let mut url = format!("{FELIRATOK}index.php?action=xbmc&sid={series}&ev={season}");
        if let Some(e) = episode {
            url = format!("{url}&rtol={e}");
        }
        let response = cx.send_any(self.req(cx, &url)?).await?;
        let results: Value = serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .unwrap_or(Value::Null);
        let mut singles: BTreeMap<String, Item> = BTreeMap::new();
        let mut packs: BTreeMap<String, Item> = BTreeMap::new();
        for result in results.as_object().into_iter().flat_map(|o| o.values()) {
            let id = result
                .get("felirat")
                .map(|v| v.to_string().trim_matches('"').to_string())
                .unwrap_or_default();
            let caps = re(r"^(.*)\s(?:-\s\d+x\d+|(\(Season\s\d+\)))?\s\((.*)\)$")
                .captures(&super::util::jstr(result, "nev"))
                .map(|c| {
                    (
                        c.get(1).map(|m| m.as_str().to_string()).unwrap_or_default(),
                        c.get(3).map(|m| m.as_str().to_string()).unwrap_or_default(),
                    )
                });
            let (name, release) = caps.unwrap_or_default();
            let pack = result
                .get("evadpakk")
                .map(|v| v.to_string().trim_matches('"') != "0" && v != &json!(false))
                .unwrap_or(false);
            let target = if pack { &mut packs } else { &mut singles };
            if let Some(existing) = target.get_mut(&id) {
                existing.releases.push(release);
                continue;
            }
            let Some(lang) = feliratok_language(&super::util::jstr(result, "language")) else { continue };
            let num = |k: &str| {
                result
                    .get(k)
                    .and_then(|v| v.as_i64().or_else(|| v.as_str().and_then(|s| s.parse().ok())))
                    .map(|n| n as i32)
            };
            target.insert(
                id.clone(),
                Item {
                    link: format!("{FELIRATOK}/index.php?action=letolt&felirat={id}"),
                    id,
                    name,
                    lang,
                    forced: false,
                    season: num("evad"),
                    episode: if pack { Some(wanted_episode) } else { num("ep") },
                    uploader: super::util::jstr(result, "feltolto"),
                    releases: vec![release],
                    year: None,
                    imdb: None,
                },
            );
        }
        Ok((singles.into_values().collect(), packs.into_values().collect()))
    }

    async fn films(&self, cx: &Cx, title: &str) -> PResult<Vec<Item>> {
        let url = format!(
            "{FELIRATOK}index.php?search={}&soriSorszam=&nyelv=&tab=film",
            super::util::encode(title)
        );
        let page = cx.text_of(self.req(cx, &url)?).await?;
        let mut items = {
            let html = parse_html(&page);
            let Some(table) = super::util::doc_first(&html, "table") else { return Ok(Vec::new()) };
            let mut items = Vec::new();
            for (i, row) in all(table, "tr").into_iter().enumerate() {
                if i <= 1 || !row.html().contains("vilagit") {
                    continue;
                }
                let english =
                    first(row, "div.eredeti").map(|d| d.text().collect::<String>()).unwrap_or_default();
                let english_trim = english.trim().to_string();
                let year = super::util::captured(&re(r"\(((?:19|20)\d{2})\)"), &english_trim)
                    .and_then(|y| y.parse::<i32>().ok());
                let name = english_trim.split(" (").next().unwrap_or_default().replace("&amp;", "&");
                let version = if english.split('(').count() > 1 {
                    english
                        .rsplit_once('(')
                        .map(|(_, v)| v.split(')').next().unwrap_or_default().to_string())
                        .unwrap_or_default()
                } else {
                    "n/a".into()
                };
                let Some(lang) = first(row, "small").map(text).and_then(|l| feliratok_language(&l)) else {
                    continue;
                };
                let Some(href) = all(row, "a").last().and_then(|a| attr(*a, "href")) else { continue };
                let link = format!("{FELIRATOK}{}", href.trim_start_matches('/'));
                let forced = first(row, "div.magyar").is_some_and(|d| text(d).contains("szinkronoshoz"))
                    || link.contains("forced");
                let id = super::util::captured(&re(r"felirat=([^&]*)"), &href).unwrap_or_default();
                let cells: Vec<_> = row.children().filter_map(scraper::ElementRef::wrap).collect();
                let uploader =
                    cells.get(3).map(|c| c.text().collect::<String>().trim().to_string()).unwrap_or_default();
                items.push(Item {
                    id,
                    name,
                    lang,
                    forced,
                    season: None,
                    episode: None,
                    uploader,
                    releases: version.split(',').map(|s| s.trim().to_string()).collect(),
                    year,
                    imdb: None,
                    link,
                });
            }
            items
        };
        for item in &mut items {
            item.imdb = self.imdb_of(cx, &item.id).await?;
        }
        Ok(items)
    }
}

#[async_trait::async_trait]
impl Provider for SuperSubtitles {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("supersubtitles", "SuperSubtitles", "https://www.feliratok.eu")
            .describe("Hungarian Subtitles Provider")
            .languages(&["hu", "en"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let title = video.title.clone();
        let mut items = if video.is_episode() {
            let (Some(season), Some(episode)) = (video.season, video.episode) else { return Ok(Vec::new()) };
            let mut id = self.series_id(cx, &title, video.year, &title).await?;
            if id.is_none() {
                let modified = super::util::encode(&title.replace('\'', ""));
                id = self.series_id(cx, &modified, video.year, &title).await?;
                if id.is_none() && !modified.is_empty() {
                    let longest = modified.split('+').max_by_key(|p| p.len()).unwrap_or_default().to_string();
                    id = self.series_id(cx, &longest, video.year, &title).await?;
                }
            }
            let Some(id) = id else { return Ok(Vec::new()) };
            let (singles, _) = self.listing(cx, &id, season, Some(episode), episode).await?;
            let mut list = if singles.is_empty() {
                self.listing(cx, &id, season, None, episode).await?.1
            } else {
                singles
            };
            let mut imdb = None;
            for item in &mut list {
                if imdb.is_none() {
                    imdb = self.imdb_of(cx, &item.id).await?;
                }
                item.imdb = imdb.clone();
                item.year = video.year;
            }
            list
        } else {
            self.films(cx, &title).await?
        };
        let names: Vec<String> = video.titles().iter().map(|t| t.to_lowercase()).collect();
        items.retain(|i| {
            let fixed = if video.is_episode() { tv_naming(&i.name) } else { i.name.clone() };
            names.contains(&fixed.trim().to_lowercase()) || names.contains(&i.name.to_lowercase())
        });
        tokio::time::sleep(Duration::from_secs(2)).await;
        let mut out = Vec::new();
        for item in items {
            let Some(lang) = super::util::asked_as(languages, &item.lang, item.forced, false) else {
                continue;
            };
            let mut matches: Vec<&str> = Vec::new();
            if video.is_episode() {
                if sanitize(&item.name) == sanitize(&video.title) {
                    matches.push("series");
                }
                if item.imdb.is_some() && item.imdb == video.series_imdb_id {
                    matches.extend(["series_imdb_id", "series", "year"]);
                }
                if !matches.contains(&"year") && matches.contains(&"series") && item.year.is_none() {
                    matches.push("year");
                }
            } else {
                if video.titles().iter().any(|t| sanitize(t) == sanitize(&item.name)) {
                    matches.push("title");
                }
                if item.imdb.is_some() && item.imdb == video.imdb_id {
                    matches.extend(["imdb_id", "title", "year"]);
                }
                if item.year.is_some() && item.year == video.year {
                    matches.push("year");
                }
            }
            let mut heading = item.name.clone();
            if let Some(y) = item.year {
                heading = format!("{heading} ({y})");
            }
            if let (Some(s), Some(e)) = (item.season, item.episode) {
                heading = format!("{heading} S{s:02}E{e:02}");
            }
            let mut found = Found::new("supersubtitles", item.id.clone(), lang)
                .release(heading.trim().to_string())
                .releases(item.releases.clone())
                .link(item.link.clone())
                .uploader(item.uploader.clone())
                .matched(&matches)
                .data(json!({ "url": item.link, "episode": item.episode }));
            if let Some(group) = &video.release_group {
                let group = sanitize_release_group(group);
                for release in &item.releases {
                    if sanitize_release_group(release).contains(&group) {
                        found.matches.insert("release_group".into());
                    }
                }
            }
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        cx.bytes_of(self.req(cx, &found.data_str("url"))?).await
    }
}
