//! AvistaZ and CinemaZ (the AvistaZ network's private trackers): the subtitles attached to
//! the release the file was grabbed as, read from its page with the user's browser cookies.

use std::time::Duration;

use serde_json::json;

use super::util::{all, asked_as, attr, first, number_in, parse_html, re, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct AvistazNetwork {
    key: &'static str,
    name: &'static str,
    server: &'static str,
    description: &'static str,
}

pub const AVISTAZ: AvistazNetwork = AvistazNetwork {
    key: "avistaz",
    name: "AvistaZ",
    server: "https://avistaz.to/",
    description: "avistaz.to - AvistaZ is an Asian torrent tracker for HD movies, TV shows and music",
};

pub const CINEMAZ: AvistazNetwork = AvistazNetwork {
    key: "cinemaz",
    name: "CinemaZ",
    server: "https://cinemaz.to/",
    description: "cinemaz.to - CinemaZ is a private torrent tracker which is dedicated to little-known and cult films that you will not find on other popular torrent resources.",
};

const SUB_EXTS: &[&str] = &[".srt", ".ass", ".ssa", ".vtt"];

fn language_named(name: &str) -> Option<Language> {
    match name.trim() {
        "Brazilian Portuguese" => Language::from_code2("pb"),
        "Cantonese" | "Mandarin" => Language::from_code2("zh"),
        "Bokmål, Norwegian" => Language::from_code2("nb"),
        "Norwegian Nynorsk" => Language::from_code2("nn"),
        "Occitan (post 1500)" => Language::from_code2("oc"),
        "Central Khmer" => Language::from_code2("km"),
        "Filipino" => Language::from_code2("tl"),
        "Panjabi" => Language::from_code2("pa"),
        other => Language::from_name(other).or_else(|| Language::parse(other)),
    }
}

impl AvistazNetwork {
    fn agent(&self, cx: &Cx) -> String {
        let agent = cx.text("user_agent");
        if agent.is_empty() { super::BROWSER_AGENT.to_string() } else { agent }
    }

    async fn get(&self, cx: &Cx, url: &str) -> PResult<mediarr_http::Response> {
        let req = cx
            .get(url)?
            .header("User-Agent", &self.agent(cx))
            .cookies(&cx.text("cookies"))
            .header("Referer", self.server)
            .timeout(Duration::from_secs(30));
        cx.send_any(req).await
    }

    /// The subtitle file for an episode in a season pack: by the season's episode count when
    /// the pack has fewer files than episodes, else by `SxxEyy` or `.Exx.` in the name.
    fn pick_episode(
        members: &[archive::Member],
        episode: i32,
        season_episodes: Option<i32>,
    ) -> Option<Vec<u8>> {
        let mut subs: Vec<&archive::Member> =
            members.iter().filter(|m| SUB_EXTS.iter().any(|e| m.name.to_lowercase().ends_with(e))).collect();
        subs.sort_by(|a, b| a.name.rsplit('/').next().cmp(&b.name.rsplit('/').next()));
        if subs.is_empty() {
            return None;
        }
        if let Some(total) = season_episodes
            && total as usize > subs.len()
        {
            let ratio = total as f64 / subs.len() as f64;
            let index = ((episode as f64 / ratio).ceil() as i64 - 1).clamp(0, subs.len() as i64 - 1) as usize;
            return Some(subs[index].data.clone());
        }
        let sxxexx = re(r"[Ss](\d{1,2})[Ee](\d{1,3})");
        if let Some(m) = subs.iter().find(|m| {
            sxxexx.captures(&m.name).and_then(|c| c.get(2)).and_then(|e| e.as_str().parse::<i32>().ok())
                == Some(episode)
        }) {
            return Some(m.data.clone());
        }
        let exx = re(r"\.E(\d{1,3})\.");
        subs.iter()
            .find(|m| {
                exx.captures(&m.name).and_then(|c| c.get(1)).and_then(|e| e.as_str().parse::<i32>().ok())
                    == Some(episode)
            })
            .map(|m| m.data.clone())
    }
}

#[async_trait::async_trait]
impl Provider for AvistazNetwork {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new(self.key, self.name, self.server)
            .describe(self.description)
            .message("Subtitles are taken from the page of the release the file was grabbed as, so only grabs from this tracker are searched.")
            .kinds(BOTH)
            .fields(vec![
                F::text("cookies", "Cookies, you must copy the whole value from your browser"),
                F::text("user_agent", "User-Agent, e.g., Mozilla/5.0 (Windows NT 10.0; Win64; x64; rv:95.0) Gecko/20100101 Firefox/95.0"),
            ])
            .required(&["cookies"])
            .hash_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(info_url) = video.info_url.as_deref().filter(|u| u.starts_with(self.server)) else {
            return Ok(Vec::new());
        };
        let response = self.get(cx, info_url).await?;
        if response.status().as_u16() == 404 {
            return Ok(Vec::new());
        }
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?;
        let html = parse_html(&String::from_utf8_lossy(&bytes));
        let Some(table) =
            super::util::doc_first(&html, "#content-area > div.block > div.table-responsive > table > tbody")
        else {
            return Err(cx.parse_error("unexpected page layout: no release data table"));
        };
        let mut rows = std::collections::HashMap::new();
        for tr in table.children().filter_map(scraper::ElementRef::wrap).filter(|e| e.value().name() == "tr")
        {
            let cells: Vec<scraper::ElementRef> = tr
                .children()
                .filter_map(scraper::ElementRef::wrap)
                .filter(|e| e.value().name() == "td")
                .collect();
            if cells.len() >= 2 {
                rows.insert(text(cells[0]), cells[1]);
            }
        }
        let Some(subtitles) = rows.get("Subtitles").and_then(|cell| first(*cell, "table")) else {
            return Ok(Vec::new());
        };
        let release_name = rows.get("Title").map(|c| text(*c)).unwrap_or_default();
        let columns: Vec<String> = all(subtitles, "thead th").into_iter().map(text).collect();
        let mut found = Vec::new();
        for row in all(subtitles, "tbody > tr") {
            let cells: Vec<scraper::ElementRef> = row
                .children()
                .filter_map(scraper::ElementRef::wrap)
                .filter(|e| e.value().name() == "td")
                .collect();
            let cell =
                |name: &str| columns.iter().position(|c| c == name).and_then(|i| cells.get(i)).copied();
            let Some(language) = cell("Language").map(text).and_then(|n| language_named(&n)) else {
                continue;
            };
            let Some(link) = cell("Download").and_then(|c| first(c, "a")).and_then(|a| attr(a, "href"))
            else {
                continue;
            };
            let Some(lang) = asked_as(languages, &language, false, false) else { continue };
            let uploader = cell("Uploader").map(text).filter(|u| !u.is_empty());
            let downloads = cell("Downloads").map(text).and_then(|d| number_in(&d)).unwrap_or(0);
            let (mut likes, mut dislikes) = (0, 0);
            for c in &cells {
                if first(*c, ".subtitle-likes").is_some() {
                    likes = first(*c, "a[data-like=\"like\"] .count")
                        .map(text)
                        .and_then(|t| t.parse().ok())
                        .unwrap_or(0);
                    dislikes = first(*c, "a[data-like=\"dislike\"] .count")
                        .map(text)
                        .and_then(|t| t.parse().ok())
                        .unwrap_or(0);
                }
            }
            let ext = if link.ends_with(".zip") {
                "ZIP"
            } else if link.ends_with(".rar") {
                "RAR"
            } else {
                "SRT"
            };
            let rating = if likes != 0 || dislikes != 0 {
                format!("{likes}\u{1f44d} {dislikes}\u{1f44e}")
            } else {
                format!("{downloads}\u{2193}")
            };
            let display = format!(
                "{release_name} [{}] {ext} {rating}",
                uploader.clone().unwrap_or_else(|| "unknown".into())
            );
            let filename = link.rsplit('/').next().unwrap_or_default().to_string();
            let mut f = Found::new(self.key, filename.clone(), lang)
                .release(display)
                .link(info_url)
                .uploader(uploader.unwrap_or_default())
                .matched(&["hash"])
                .data(json!({ "url": link, "filename": filename, "episode": video.episode, "seasonEpisodes": video.season_episodes, "rank": [likes - dislikes, downloads] }));
            f.own_matches = true;
            f.hash_verifiable = true;
            found.push((if ext == "SRT" { 1 } else { 0 }, -(likes - dislikes), -downloads, f));
        }
        found.sort_by_key(|(a, b, c, _)| (*a, *b, *c));
        Ok(found.into_iter().map(|(_, _, _, f)| f).collect())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let response = self.get(cx, &found.data_str("url")).await?;
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        let episode = found.data.get("episode").and_then(|e| e.as_i64()).map(|e| e as i32);
        if archive::kind(&bytes).is_some()
            && let Some(episode) = episode
        {
            let members = archive::members(&bytes).map_err(|e| cx.parse_error(e))?;
            let season_episodes = found.data.get("seasonEpisodes").and_then(|e| e.as_i64()).map(|e| e as i32);
            if let Some(data) = Self::pick_episode(&members, episode, season_episodes) {
                return Ok(data);
            }
        }
        Ok(bytes)
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let req = cx
            .get(&format!("{}rules", self.server))?
            .header("User-Agent", &self.agent(cx))
            .cookies(&cx.text("cookies"))
            .header("Referer", self.server)
            .timeout(Duration::from_secs(10));
        let response = cx.send_any(req).await?;
        let status = response.status().as_u16();
        if matches!(status, 302 | 403 | 404) || response.url().path().contains("login") {
            return Err(cx.err(ProviderErrorKind::Authentication, "the cookies are not valid anymore"));
        }
        Ok(format!("{} accepted the cookies", self.name))
    }
}
