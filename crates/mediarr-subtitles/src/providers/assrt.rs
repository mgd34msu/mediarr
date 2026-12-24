//! Assrt (射手网): Chinese subtitles through its API, with a token. The account's quota of
//! requests per minute paces every call.

use std::time::Duration;

use serde_json::{Value, json};
use unicode_normalization::UnicodeNormalization;

use super::util::{asked, jarr, jint, jstr, re, release_matches};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::{Guess, Video};
use mediarr_releases::ReleaseKind;

#[derive(Debug)]
pub struct Assrt;

const SERVER: &str = "https://api.assrt.net/v1";
const CACHE: Duration = Duration::from_secs(3600);

/// Assrt's language words and the two-letter code each stands for.
const LANGUAGE_WORDS: &[(&str, &str)] = &[
    ("简体", "zh"),
    ("繁体", "zt"),
    ("簡體", "zh"),
    ("繁體", "zt"),
    ("英文", "en"),
    ("chs", "zh"),
    ("cht", "zt"),
    ("chn", "zh"),
    ("twn", "zt"),
    ("eng", "en"),
];

fn language_of(word: &str) -> Option<&'static str> {
    LANGUAGE_WORDS.iter().find(|(w, _)| *w == word).map(|(_, c)| *c)
}

/// The season a pack's name says it is (`S2`, `Season 2`, `第二季`); 1 when it says none.
fn pack_season(name: &str) -> Option<i32> {
    let name: String = name.nfkc().collect();
    let name = re(r"\[[^\]]*\]|\([^)]*\)|【[^】]*】").replace_all(&name, " ").trim().to_string();
    if re(r"\d\s*\+\s*\d").is_match(&name) {
        return None;
    }
    let found = fancy_regex::Regex::new(r"(?i)(?<![a-z])(?:S|Season\s*)0*(\d{1,2})(?![\da-z])")
        .ok()
        .and_then(|r| r.captures(&name).ok().flatten().and_then(|c| c.get(1).map(|m| m.as_str().to_string())))
        .or_else(|| {
            fancy_regex::Regex::new(r"(?i)(?<!\d)(\d{1,2})(?:st|nd|rd|th)\s*season").ok().and_then(|r| {
                r.captures(&name).ok().flatten().and_then(|c| c.get(1).map(|m| m.as_str().to_string()))
            })
        })
        .or_else(|| {
            re(r"第\s*([\d〇一二三四五六七八九]{1,2})\s*季")
                .captures(&name)
                .and_then(|c| c.get(1))
                .map(|m| m.as_str().to_string())
        })
        .or_else(|| {
            re(r"[\s!?]0*(\d)$").captures(&name).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
        });
    let Some(text) = found else { return Some(1) };
    let digits: String = text
        .chars()
        .map(|c| match "〇一二三四五六七八九".chars().position(|d| d == c) {
            Some(i) => char::from(b'0' + i as u8),
            None => c,
        })
        .collect();
    digits.parse().ok()
}

fn search_query(text: &str) -> String {
    re(r"[^\w]+").replace_all(text, " ").split_whitespace().collect::<Vec<_>>().join(" ")
}

fn video_name(sub: &Value) -> Option<String> {
    let name = jstr(sub, "videoname");
    if !name.is_empty() && name != "不知道" {
        return Some(name);
    }
    match sub.get("native_name") {
        Some(Value::String(s)) if !s.is_empty() => return Some(s.clone()),
        Some(Value::Array(list)) => {
            if let Some(s) = list.iter().filter_map(|v| v.as_str()).find(|s| !s.is_empty()) {
                return Some(s.to_string());
            }
        }
        _ => {}
    }
    Some(jstr(sub, "sub_name")).filter(|s| !s.is_empty())
}

fn language_keys(sub: &Value) -> Vec<String> {
    let mut keys = Vec::new();
    if let Some(Value::Object(list)) = sub.get("lang").and_then(|l| l.get("langlist")) {
        for (key, present) in list {
            if present.as_bool().unwrap_or(false) {
                keys.push(key.clone());
            }
        }
    }
    match sub.get("m_langn") {
        Some(Value::String(s)) => keys.push(s.clone()),
        Some(Value::Array(list)) => keys.extend(list.iter().filter_map(|v| v.as_str().map(str::to_string))),
        _ => {}
    }
    let mut seen = Vec::new();
    for key in keys {
        if !seen.contains(&key) {
            seen.push(key);
        }
    }
    seen
}

impl Assrt {
    fn token(&self, cx: &Cx) -> PResult<String> {
        let token = cx.text("token");
        if token.is_empty() {
            return Err(cx.config_error("a token is needed"));
        }
        Ok(token)
    }

    fn checked(&self, cx: &Cx, value: Value) -> PResult<Value> {
        if value.get("status").is_some() && value.get("errmsg").is_some() && jint(&value, "status") != Some(0)
        {
            return Err(cx.err(
                crate::error::ProviderErrorKind::Other,
                format!("{} ({})", jstr(&value, "errmsg"), jstr(&value, "status")),
            ));
        }
        Ok(value)
    }

    /// The account's requests per minute, asked once.
    async fn quota(&self, cx: &Cx) -> PResult<i64> {
        if let Some(q) = cx.recall("quota").await.and_then(|q| q.parse().ok()) {
            return Ok(q);
        }
        let req = cx
            .get(&format!("{SERVER}/user/quota"))?
            .header("User-Agent", "Sub-Zero/2")
            .query(&[("token", self.token(cx)?)]);
        let result = self.checked(cx, cx.json_of(req).await?)?;
        let quota = result
            .get("user")
            .and_then(|u| jint(u, "quota"))
            .ok_or_else(|| cx.parse_error(format!("no request quota in {result}")))?;
        if quota <= 0 {
            return Err(cx.config_error(format!("the request quota is not a positive number: {quota}")));
        }
        cx.remember("quota", quota.to_string()).await;
        Ok(quota)
    }

    async fn call(&self, cx: &Cx, path: &str, params: &[(&str, String)]) -> PResult<Value> {
        let quota = self.quota(cx).await?;
        cx.pace(Duration::from_secs((60.0 / quota as f64).ceil() as u64)).await;
        let mut query: Vec<(&str, String)> = vec![("token", self.token(cx)?)];
        query.extend(params.iter().cloned());
        let req = cx
            .get(&format!("{SERVER}{path}"))?
            .header("User-Agent", "Sub-Zero/2")
            .query(&query)
            .timeout(Duration::from_secs(15));
        self.checked(cx, cx.json_of(req).await?)
    }

    async fn search_subs(&self, cx: &Cx, query: &str) -> PResult<Vec<Value>> {
        let key = format!("search:{query}");
        let result =
            match cx.recall_fresh(&key, CACHE).await.and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                Some(v) => v,
                None => {
                    let v = self
                        .call(cx, "/sub/search", &[("q", search_query(query)), ("is_file", "1".into())])
                        .await?;
                    cx.remember_fresh(&key, v.to_string()).await;
                    v
                }
            };
        Ok(result.get("sub").map(|s| jarr(s, "subs").to_vec()).unwrap_or_default())
    }

    /// The file of the subtitle to take: the one for the episode, in the language.
    fn pick_file(files: &[Value], found: &Found) -> Option<Value> {
        let episode = found.data.get("episode").and_then(|e| e.as_i64()).map(|e| e as i32);
        let mut files: Vec<&Value> = files.iter().collect();
        if let Some(ep) = episode {
            let for_episode: Vec<&Value> = files
                .iter()
                .copied()
                .filter(|f| Guess::parse(ReleaseKind::Episode, &jstr(f, "f")).episodes.contains(&ep))
                .collect();
            if !for_episode.is_empty() {
                files = for_episode;
            } else if found.data.get("titleOnly").and_then(|t| t.as_bool()).unwrap_or(false) {
                return None;
            }
        }
        let mut keyword: Vec<&Value> = files
            .iter()
            .copied()
            .filter(|f| {
                let name = jstr(f, "f").to_lowercase();
                LANGUAGE_WORDS.iter().any(|(w, c)| {
                    name.contains(w) && (*c == found.language || (found.language == "zh" && *c == "zh"))
                })
            })
            .collect();
        if keyword.is_empty() {
            let want = if found.language == "zt" { "tc" } else { "sc" };
            let pattern = fancy_regex::Regex::new(&format!(r"(?i)(?<![a-z]){want}(?![a-z])")).ok()?;
            keyword =
                files.iter().copied().filter(|f| pattern.is_match(&jstr(f, "f")).unwrap_or(false)).collect();
        }
        if !keyword.is_empty() {
            let bilingual = re(r"(?i)eng|英|双语|雙語|&");
            keyword.sort_by_key(|f| bilingual.is_match(&jstr(f, "f")));
            return keyword.first().map(|f| (*f).clone());
        }
        files.first().map(|f| (*f).clone())
    }
}

#[async_trait::async_trait]
impl Provider for Assrt {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("assrt", "Assrt", "https://assrt.net")
            .describe("Chinese Subtitles Provider")
            .languages(&["zh", "zt", "en"])
            .kinds(BOTH)
            .fields(vec![F::password("token", "Token")])
            .required(&["token"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut suffix = Vec::new();
        let titles: Vec<String> = video.titles().into_iter().filter(|t| !t.is_empty()).collect();
        if video.is_movie() {
            if let Some(y) = video.year {
                suffix.push(y.to_string());
            }
        } else {
            match (video.season, video.episode) {
                (Some(s), Some(e)) if s > 0 => suffix.push(format!("S{s:02}E{e:02}")),
                (_, Some(e)) => suffix.push(format!("E{e:02}")),
                _ => {}
            }
        }
        let titles = if titles.is_empty() { vec![String::new()] } else { titles };
        let show_key = format!("pack:{}", titles.join("|"));
        let known_pack = cx.recall_fresh(&show_key, CACHE).await.is_some();
        let mut subs = Vec::new();
        if !known_pack {
            for title in &titles {
                let mut parts = vec![title.clone()];
                parts.extend(suffix.iter().cloned());
                subs = self.search_subs(cx, parts.join(" ").trim()).await?;
                if !subs.is_empty() {
                    break;
                }
            }
        }
        let mut title_only = false;
        if video.is_episode() && !suffix.is_empty() && subs.is_empty() {
            for title in titles.iter().filter(|t| !t.is_empty()) {
                subs = self.search_subs(cx, title).await?;
                if !subs.is_empty() {
                    title_only = true;
                    // Stored only when the episode was asked for and missed, so that it ages.
                    if !known_pack {
                        cx.remember_fresh(&show_key, "1").await;
                    }
                    break;
                }
            }
        }
        let mut out = Vec::new();
        for sub in subs {
            let mut id = jstr(&sub, "id");
            if id.is_empty() {
                id = jstr(&sub, "fileid");
            }
            if id.is_empty() {
                continue;
            }
            let name = video_name(&sub);
            for key in language_keys(&sub) {
                let Some(code) = key.strip_prefix("lang").and_then(language_of) else { continue };
                // Simplified Chinese stands for Chinese asked for without a script.
                let Some(lang) = asked(languages, code) else { continue };
                let mut found = Found::new("assrt", id.clone(), lang).data(json!({
                    "episode": video.episode,
                    "titleOnly": title_only,
                }));
                if let Some(name) = &name {
                    let releases = vec![name.clone()];
                    let mut matches = release_matches(video, &releases);
                    if video.is_episode() {
                        let guess = Guess::parse(ReleaseKind::Episode, name);
                        if !["series", "season", "episode"].iter().all(|k| matches.contains(*k)) {
                            let cleaned = re(r"^[\x{4e00}-\x{9fff}]+[.\s]+").replace(name, "").to_string();
                            if &cleaned != name {
                                matches.extend(release_matches(video, &[cleaned]));
                            }
                        }
                        if matches.contains("series")
                            && matches.contains("season")
                            && !matches.contains("episode")
                            && guess.episodes.is_empty()
                        {
                            matches.insert("episode".into());
                        }
                        if title_only && guess.episodes.is_empty() {
                            matches.remove("season");
                            matches.remove("episode");
                            if matches.contains("series") && pack_season(name) == video.season {
                                matches.insert("season".into());
                                matches.insert("episode".into());
                            } else {
                                matches.remove("series");
                            }
                        }
                    }
                    found.matches = matches;
                    found.own_matches = true;
                    found = found.release(name.clone());
                }
                out.push(found);
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let key = format!("detail:{}", found.id);
        let result =
            match cx.recall_fresh(&key, CACHE).await.and_then(|t| serde_json::from_str::<Value>(&t).ok()) {
                Some(v) => v,
                None => {
                    let v = self.call(cx, "/sub/detail", &[("id", found.id.clone())]).await?;
                    cx.remember_fresh(&key, v.to_string()).await;
                    v
                }
            };
        let subs = result.get("sub").map(|s| jarr(s, "subs").to_vec()).unwrap_or_default();
        let sub = subs
            .first()
            .ok_or_else(|| cx.err(crate::error::ProviderErrorKind::Other, "the subtitle has no files"))?;
        let files = jarr(sub, "filelist");
        let archive_url = jstr(sub, "url");
        if files.is_empty() {
            if archive_url.is_empty() {
                return Err(cx.err(crate::error::ProviderErrorKind::Other, "the subtitle has no files"));
            }
            let quota = self.quota(cx).await?;
            cx.pace(Duration::from_secs((60.0 / quota as f64).ceil() as u64)).await;
            return cx.bytes_of(cx.get(&archive_url)?.timeout(Duration::from_secs(30))).await;
        }
        let file = Self::pick_file(files, found).ok_or_else(|| {
            cx.err(crate::error::ProviderErrorKind::Other, "no file of the pack is for this episode")
        })?;
        let title_only = found.data.get("titleOnly").and_then(|t| t.as_bool()).unwrap_or(false);
        let quota = self.quota(cx).await?;
        let gap = Duration::from_secs((60.0 / quota as f64).ceil() as u64);
        if !(title_only && !archive_url.is_empty()) {
            cx.pace(gap).await;
            let response = cx.send_any(cx.get(&jstr(&file, "url"))?.timeout(Duration::from_secs(15))).await?;
            if response.status().is_success() {
                return Ok(response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec());
            }
            if archive_url.is_empty() {
                return Err(cx.status_error(response.status(), response).await);
            }
        }
        cx.pace(gap).await;
        let bytes = cx.bytes_of(cx.get(&archive_url)?.timeout(Duration::from_secs(30))).await?;
        let wanted = jstr(&file, "f");
        let members = archive::chinese_members(&bytes)
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
        members
            .into_iter()
            .find(|m| m.name.replace('\\', "/").rsplit('/').next() == Some(wanted.as_str()))
            .map(|m| m.data)
            .ok_or_else(|| {
                cx.err(crate::error::ProviderErrorKind::Other, format!("{wanted} is not in the archive"))
            })
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        cx.forget("quota").await;
        let quota = self.quota(cx).await?;
        Ok(format!("Signed in; the account may make {quota} requests a minute"))
    }
}
