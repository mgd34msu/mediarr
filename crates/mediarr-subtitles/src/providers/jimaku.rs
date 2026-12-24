//! Jimaku.cc: Japanese subtitles for anime (and live action by name), found by AniList id
//! through its API with a key.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked, jint, jstr, re, simple};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct Jimaku;

const API: &str = "https://jimaku.cc/api";
const CORRUPTED_SIZE: i64 = 500;
const ARCHIVES: &[&str] = &[".zip", ".rar"];

fn is_archive(name: &str) -> bool {
    ARCHIVES.iter().any(|a| name.ends_with(a))
}

/// The names an entry of the video's title, or of its season, may carry, the closest first.
/// Entries of later seasons are told apart only by their names.
fn entry_names(video: &Video) -> Vec<String> {
    let mut names = Vec::new();
    let season = video.season.filter(|_| video.is_episode());
    for title in video.titles() {
        match season {
            // Specials are filed under names of their own, which say nothing about ours.
            Some(0) => {}
            Some(n) if n > 1 => {
                let ordinal = match (n % 10, n % 100) {
                    (1, v) if v != 11 => "st",
                    (2, v) if v != 12 => "nd",
                    (3, v) if v != 13 => "rd",
                    _ => "th",
                };
                names.push(format!("{title} {n}"));
                names.push(format!("{title} season {n}"));
                names.push(format!("{title} {n}{ordinal} season"));
                if let Some(roman) = ["II", "III", "IV", "V", "VI"].get((n - 2) as usize) {
                    names.push(format!("{title} {roman}"));
                }
            }
            _ => {
                if let Some(year) = video.year {
                    names.push(format!("{title} {year}"));
                }
                names.push(title);
            }
        }
    }
    names.iter().map(|n| simple(n)).filter(|n| !n.is_empty()).collect()
}

/// The entry that is the video's: by AniList id when it is known, else by name, as a search
/// by name also lists other titles.
fn entry_of<'a>(entries: &'a [Value], video: &Video) -> Option<&'a Value> {
    if let Some(id) = video.anilist_id {
        return entries.iter().find(|e| jint(e, "anilist_id") == Some(id));
    }
    entry_names(video).iter().find_map(|name| {
        entries.iter().find(|e| {
            ["name", "english_name", "japanese_name"].iter().any(|key| simple(&jstr(e, key)) == *name)
        })
    })
}

/// The languages a file name says it holds; Japanese when it says nothing clear.
fn languages_of(name: &str) -> Vec<String> {
    let dots: Vec<&str> = name.split('.').collect();
    let brackets: Vec<&str> = re(r"[\[\]\(\)]+").split(name).collect();
    let candidate = if dots.len() > 2 {
        dots[dots.len() - 2].to_string()
    } else if brackets.len() > 2 {
        brackets[brackets.len() - 2].to_string()
    } else {
        String::new()
    };
    let mut candidates: Vec<String> = if candidate.is_empty() {
        Vec::new()
    } else {
        re(r"[,\-\+\& ]+").split(&candidate).map(str::to_string).collect()
    };
    if candidates.iter().any(|c| c.chars().any(|ch| ch.is_ascii_digit()))
        || candidates.iter().any(|c| c.chars().count() >= 5)
    {
        return vec!["ja".into()];
    }
    let mut found: Vec<String> = Vec::new();
    let mut i = 0;
    while i < candidates.len() {
        let mut c = candidates[i].to_lowercase();
        i += 1;
        if c == "ass" || c == "srt" {
            continue;
        }
        if c.chars().count() == 4 {
            let chars: Vec<char> = c.chars().collect();
            candidates.push(chars[..2].iter().collect());
            candidates.push(chars[2..].iter().collect());
            continue;
        }
        if dots.len() > 2 && c.contains(['[', ']', '(', ')']) {
            c = re(r"[\[\]\(\)]+").split(&c).next().unwrap_or_default().to_string();
        }
        let squashed = match c.as_str() {
            "jp" | "jap" => "ja".to_string(),
            "chs" | "cht" | "zhi" | "cn" => "zh".to_string(),
            _ => c.clone(),
        };
        let language = if squashed.len() > 2 {
            Language::from_code3(&squashed)
        } else {
            Language::from_code2(&squashed)
        };
        match language {
            Some(l) => {
                if !found.iter().any(|f| f == l.code2) {
                    found.push(l.code2.to_string());
                }
            }
            None => {
                if Language::from_name(&c).is_some() {
                    found.push("zu".into());
                }
            }
        }
    }
    if found.len() > 1 && found.iter().any(|f| f == "ja") { found } else { vec!["ja".into()] }
}

impl Jimaku {
    fn key(&self, cx: &Cx) -> PResult<String> {
        let key = cx.text("api_key");
        if key.is_empty() {
            return Err(cx.config_error("an API key is needed"));
        }
        Ok(key)
    }

    async fn request(&self, cx: &Cx, path: &str, params: &[(&str, String)]) -> PResult<Option<Value>> {
        let key = self.key(cx)?;
        for _ in 0..3 {
            let req = cx
                .get(&format!("{API}/{path}"))?
                .header("Content-Type", "application/json")
                .header("Authorization", &key)
                .query(params)
                .timeout(Duration::from_secs(10));
            let response = cx.send_any(req).await?;
            match response.status().as_u16() {
                429 => {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
                401 => {
                    return Err(
                        cx.err(ProviderErrorKind::Authentication, "unauthorized; the API key may be invalid")
                    );
                }
                s if !(200..300).contains(&s) => {
                    return Err(cx.status_error(response.status(), response).await);
                }
                _ => {}
            }
            let data: Value =
                serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
                    .map_err(|e| cx.parse_error(e))?;
            if data.as_array().is_some_and(|a| a.is_empty()) || data.as_object().is_some_and(|o| o.is_empty())
            {
                return Ok(None);
            }
            if data.get("error").is_some() {
                return Err(cx.err(
                    ProviderErrorKind::ServiceUnavailable,
                    format!(
                        "Jimaku returned an error: '{}', code '{}'",
                        jstr(&data, "error"),
                        jstr(&data, "code")
                    ),
                ));
            }
            return Ok(Some(data));
        }
        Err(cx.err(ProviderErrorKind::ApiThrottled, "Jimaku's rate limit backoff of 3 was reached"))
    }
}

#[async_trait::async_trait]
impl Provider for Jimaku {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("jimaku", "Jimaku.cc", "https://jimaku.cc")
            .describe("Japanese Subtitles Provider")
            .message("API key required. Subtitles stem from various sources and might have quality/timing issues.")
            .languages(&["ja"])
            .kinds(BOTH)
            .integration("anidb")
            .fields(vec![
                F::password("api_key", "API key"),
                F::switch("enable_name_search_fallback", "Search by name if no AniList ID was determined (Less accurate, required for live action)", false),
                F::switch("enable_archives_download", "Also consider archives alongside uncompressed subtitles", false),
                F::switch("enable_ai_subs", "Download AI generated subtitles", false),
            ])
            .required(&["api_key"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "ja") else { return Ok(Vec::new()) };
        let mut name = video.title.to_lowercase();
        if video.is_episode() && video.season.is_some_and(|s| s > 1) {
            name = format!("{name} {}", video.season.unwrap_or(1));
        }
        let mut extra: Vec<(&str, String)> = Vec::new();
        let mut data = None;
        for attempt in 0..2 {
            let mut params: Vec<(&str, String)> = if let Some(id) = video.anilist_id {
                vec![("anilist_id", id.to_string())]
            } else if cx.flag("enable_name_search_fallback") || video.is_movie() {
                vec![("query", name.clone())]
            } else {
                return Ok(Vec::new());
            };
            let by_name = params.iter().any(|(k, _)| *k == "query");
            params.extend(extra.iter().cloned());
            data = self.request(cx, "entries/search", &params).await?;
            if data.is_some() {
                break;
            }
            if by_name && attempt == 0 {
                extra = vec![("anime", "false".into())];
            } else {
                return Ok(Vec::new());
            }
        }
        let Some(data) = data else { return Ok(Vec::new()) };
        let entries = data.as_array().cloned().unwrap_or_default();
        let Some(entry) = entry_of(&entries, video) else { return Ok(Vec::new()) };
        let entry_id = jstr(entry, "id");
        let entry_name = jstr(entry, "name");
        let is_movie =
            entry.get("flags").and_then(|f| f.get("movie")).and_then(|m| m.as_bool()).unwrap_or(false);
        let episodic = video.is_episode() && !is_movie;
        let mut episode = video.episode;
        let mut params: Vec<(&str, String)> =
            if episodic { vec![("episode", episode.unwrap_or(0).to_string())] } else { Vec::new() };
        let offset = video.anidb_season_offset.filter(|_| video.is_episode());
        let mut only_archives = false;
        let mut files = None;
        // The number the entry files the episode under, when it is not the library's.
        let mut entry_number = None;
        for retry in 0..2 {
            let mut adjusted = None;
            if episodic
                && retry == 0
                && video.season.is_some_and(|s| s > 1)
                && let (Some(off), Some(ep)) = (offset, episode)
            {
                let off = off.abs();
                if ep < off {
                    adjusted = Some(ep + off);
                    params = vec![("episode", (ep + off).to_string())];
                }
            }
            files = self.request(cx, &format!("entries/{entry_id}/files"), &params).await?;
            if files.is_some() {
                if adjusted.is_some() {
                    episode = adjusted;
                    entry_number = adjusted;
                }
                break;
            }
            if episodic && offset.is_some() && retry == 0 {
                params = vec![("episode", episode.unwrap_or(0).to_string())];
            } else if episodic && retry == 0 {
                params = Vec::new();
                only_archives = true;
            } else {
                return Ok(Vec::new());
            }
        }
        let Some(files) = files else { return Ok(Vec::new()) };
        let items: Vec<Value> = files
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|i| !jstr(i, "name").ends_with(".7z"))
            .collect();
        let has_only_archives = items.iter().any(|i| is_archive(&jstr(i, "name")))
            && items.iter().all(|i| is_archive(&jstr(i, "name")));
        let whisper = re(r"(?i)[\[\(]?(whisperai)[\]\)]?|[\[\(]whisper[\]\)]");
        let mut out = Vec::new();
        for item in items {
            let filename = jstr(&item, "name");
            let archive = is_archive(&filename);
            if only_archives && !archive {
                continue;
            }
            if archive && !has_only_archives && !cx.flag("enable_archives_download") {
                continue;
            }
            if !cx.flag("enable_ai_subs") && whisper.is_match(&filename) {
                continue;
            }
            if languages_of(&filename).len() > 1 {
                continue;
            }
            if jint(&item, "size").unwrap_or(CORRUPTED_SIZE) < CORRUPTED_SIZE {
                continue;
            }
            let url = jstr(&item, "url");
            let mut matches = vec![if video.is_movie() { "movie" } else { "episode" }];
            if video.is_episode() {
                if !simple(&entry_name).is_empty()
                    && video.titles().iter().any(|t| simple(t) == simple(&video.title))
                {
                    matches.push("series");
                }
                if video.season.is_some() {
                    matches.push("season");
                }
            } else {
                matches.push("title");
            }
            if video.year.is_some() {
                matches.push("year");
            }
            if filename.ends_with(".srt") {
                matches.push("audio_codec");
            }
            if let Some(group) = &video.release_group
                && filename.to_lowercase().contains(&group.to_lowercase())
            {
                matches.push("release_group");
            }
            let mut found = Found::new("jimaku", url.clone(), lang)
                .release(filename.clone())
                .link(url.clone())
                .matched(&matches)
                .data(json!({ "url": url, "episode": episode, "entryNumber": entry_number }));
            found.own_matches = true;
            found.machine = whisper.is_match(&filename);
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let req = cx
            .get(&found.data_str("url"))?
            .header("Authorization", &self.key(cx)?)
            .timeout(Duration::from_secs(10));
        let bytes = cx.bytes_of(req).await?;
        // A season pack numbers its files as the entry does.
        if let Some(number) = found.data.get("entryNumber").and_then(|n| n.as_i64())
            && crate::archive::kind(&bytes).is_some()
        {
            let members = crate::archive::members(&bytes)
                .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
            if let Some(member) = crate::archive::numbered(&members, number as i32, found.forced) {
                return Ok(member.data.clone());
            }
        }
        Ok(bytes)
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        self.request(cx, "entries/search", &[("query", "test".to_string())]).await?;
        Ok("The API key was accepted".into())
    }
}
