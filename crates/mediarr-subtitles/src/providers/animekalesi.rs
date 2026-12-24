//! AnimeKalesi: Turkish subtitles for anime series, read from the site's pages.

use std::time::Duration;

use serde_json::json;

use super::util::{asked, attr, doc_all, doc_first, first, parse_html, re, text};
use super::{Cx, EPISODES, Found, PResult, Provider, ProviderInfo};
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct AnimeKalesi;

const SERVER: &str = "https://www.animekalesi.com";
const CACHE: Duration = Duration::from_secs(3600);

fn fix_turkish(text: &str) -> String {
    text.chars()
        .map(|c| match c {
            'İ' | 'I' | 'ı' => 'i',
            'Ğ' | 'ğ' => 'g',
            'Ü' | 'ü' => 'u',
            'Ş' | 'ş' => 's',
            'Ö' | 'ö' => 'o',
            'Ç' | 'ç' => 'c',
            other => other,
        })
        .collect()
}

fn normalize(series: &str) -> String {
    let s = re(r"[^\w\s-]").replace_all(series, "");
    let s = re(r"\s+").replace_all(&s, " ");
    fix_turkish(&s).to_lowercase().trim().to_string()
}

impl AnimeKalesi {
    async fn page(&self, cx: &Cx, url: &str, cache: bool) -> PResult<String> {
        if cache && let Some(p) = cx.recall_fresh(&format!("page:{url}"), CACHE).await {
            return Ok(p);
        }
        let req = cx
            .get(url)?
            .browser()
            .header("Accept-Language", "tr,en-US;q=0.7,en;q=0.3")
            .header("Referer", SERVER)
            .timeout(Duration::from_secs(10));
        let page = cx.text_of(req).await?;
        if cache {
            cx.remember_fresh(&format!("page:{url}"), page.clone()).await;
        }
        Ok(page)
    }
}

#[async_trait::async_trait]
impl Provider for AnimeKalesi {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("animekalesi", "AnimeKalesi", SERVER)
            .describe("Turkish Anime Series Subtitles Provider")
            .languages(&["tr"])
            .kinds(EPISODES)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "tr") else { return Ok(Vec::new()) };
        let (Some(season), Some(episode)) =
            (video.season.filter(|s| *s > 0), video.episode.filter(|e| *e > 0))
        else {
            return Ok(Vec::new());
        };
        if video.title.is_empty() {
            return Ok(Vec::new());
        }
        let list = self.page(cx, &format!("{SERVER}/tum-anime-serileri.html"), true).await?;
        let wanted = normalize(&video.title);
        let series = {
            let html = parse_html(&list);
            let mut exact = None;
            let mut possible = Vec::new();
            for td in doc_all(&html, "td#bolumler") {
                let Some(link) = first(td, "a") else { continue };
                let title = text(link);
                let href = attr(link, "href").unwrap_or_default();
                if href.is_empty() || !href.contains("bolumler-") {
                    continue;
                }
                let normalized = normalize(&title);
                if normalized == wanted {
                    exact = Some((title, href));
                    break;
                }
                if normalized.contains(&wanted) || wanted.contains(&normalized) {
                    possible.push((title, href));
                }
            }
            exact.or_else(|| possible.into_iter().next())
        };
        let Some((series_title, series_url)) = series else { return Ok(Vec::new()) };
        let episodes_page = self
            .page(cx, &format!("{SERVER}/{}", series_url.replace("bolumler-", "altyazib-")), true)
            .await?;
        let episodes: Vec<(String, String)> = {
            let html = parse_html(&episodes_page);
            doc_all(&html, "td#ayazi_indir")
                .into_iter()
                .filter_map(|td| first(td, "a[href]"))
                .filter_map(|a| {
                    let href = attr(a, "href")?;
                    let title = attr(a, "title").unwrap_or_default();
                    (href.contains("indir_bolum-") && title.contains("Bölüm Türkçe Altyazısı"))
                        .then(|| (title, format!("{SERVER}/{href}")))
                })
                .collect()
        };
        let mut out = Vec::new();
        for (title, link) in episodes {
            let current_episode =
                re(r"(\d+)\.\s*Bölüm").captures(&title).and_then(|c| c[1].parse::<i32>().ok());
            let Some(current_episode) = current_episode else { continue };
            let current_season =
                re(r"(\d+)\.\s*Sezon").captures(&title).and_then(|c| c[1].parse::<i32>().ok());
            let is_match = match current_season {
                Some(s) => s == season && current_episode == episode,
                None => match video.absolute_episode {
                    Some(abs) => current_episode == abs,
                    None => season == 1 && current_episode == episode,
                },
            };
            if !is_match {
                continue;
            }
            let page = self.page(cx, &link, false).await?;
            let (download, uploader) = {
                let html = parse_html(&page);
                let download = doc_first(&html, "div#altyazi_indir a[href]")
                    .and_then(|a| attr(a, "href"))
                    .map(|h| format!("{SERVER}/{h}"));
                let uploader = doc_all(&html, "strong")
                    .into_iter()
                    .find(|s| text(*s) == "Altyazı/Çeviri:")
                    .and_then(|s| {
                        s.next_sibling()
                            .and_then(|n| n.value().as_text().map(|t| t.trim().to_string()))
                            .filter(|t| !t.is_empty())
                    });
                (download, uploader)
            };
            let Some(download) = download else { continue };
            let mut version = format!("{series_title} - S{season:02}E{episode:02}");
            if let Some(u) = &uploader {
                version = format!("{version} by {u}");
            }
            let mut matches = vec!["season", "episode"];
            if video.titles().iter().any(|t| {
                t.to_lowercase() == series_title.to_lowercase() || normalize(t) == normalize(&series_title)
            }) {
                matches.push("series");
            }
            out.push(
                Found::new("animekalesi", download.clone(), lang)
                    .release(version.clone())
                    .link(link.clone())
                    .uploader(uploader.unwrap_or_default())
                    .matched(&matches)
                    .data(json!({ "url": download, "version": version })),
            );
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .browser()
                    .header("Referer", SERVER)
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if !bytes.starts_with(b"PK\x03\x04") {
            return Ok(super::util::fix_line_ending(bytes));
        }
        let members =
            crate::archive::members(&bytes).map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
        let subs: Vec<&crate::archive::Member> = members
            .iter()
            .filter(|m| m.name.to_lowercase().ends_with(".srt") || m.name.to_lowercase().ends_with(".ass"))
            .collect();
        let version = found.data_str("version").to_lowercase();
        let chosen =
            subs.iter().find(|m| subs.len() > 1 && m.name.to_lowercase().contains(&version)).or(subs.first());
        chosen
            .map(|m| super::util::fix_line_ending(m.data.clone()))
            .ok_or_else(|| cx.err(ProviderErrorKind::SubtitleUnavailable, "the archive holds no subtitle"))
    }
}
