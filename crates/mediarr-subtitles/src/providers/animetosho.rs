//! Anime Tosho (animetosho.org and animetosho.net): subtitle tracks extracted from the anime
//! releases it mirrors, found by the AniDB episode id.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked_as, is_xz, jarr, jbool, jint, jstr, re, unxz};
use super::{Cx, EPISODES, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Guess, Video};
use mediarr_releases::ReleaseKind;

const CODES: &[&str] = &[
    "ara", "eng", "fin", "fra", "deu", "heb", "ind", "ita", "jpn", "por", "pol", "rus", "spa", "swe", "tha",
    "tur", "vie",
];

fn codes2() -> Vec<&'static str> {
    let mut out: Vec<&'static str> =
        CODES.iter().filter_map(|c| Language::from_code3(c)).map(|l| l.code2).collect();
    out.push("pb");
    out
}

fn language_of(code: &str, brazil: bool) -> Option<Language> {
    let language = Language::from_code3(code).or_else(|| Language::from_code2(code))?;
    if language.code2 == "pt" && brazil { Language::from_code2("pb") } else { Some(language) }
}

/// The two Anime Tosho sites.
#[derive(Debug)]
pub struct AnimeTosho {
    net: bool,
}

pub const ORG: AnimeTosho = AnimeTosho { net: false };
pub const NET: AnimeTosho = AnimeTosho { net: true };

impl AnimeTosho {
    fn key(&self) -> &'static str {
        if self.net { "animetosho_net" } else { "animetosho" }
    }

    async fn json(&self, cx: &Cx, url: &str, params: &[(&str, String)]) -> PResult<Value> {
        let req = cx.get(url)?.header("User-Agent", "Bazarr").query(params).timeout(Duration::from_secs(10));
        let response = cx.send_any(req).await?;
        match response.status().as_u16() {
            200 => {}
            404 if self.net => return Err(cx.err(ProviderErrorKind::Other, "endpoint not found")),
            status => return Err(cx.err(ProviderErrorKind::Other, format!("HTTP error {status}"))),
        }
        serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .map_err(|e| cx.parse_error(e))
    }
}

#[async_trait::async_trait]
impl Provider for AnimeTosho {
    fn info(&self) -> ProviderInfo {
        let description = "A free, completely automated service which mirrors most torrents posted on TokyoTosho's anime category, Nyaa.si's English translated anime category and AniDex's anime category.";
        let info = if self.net {
            ProviderInfo::new("animetosho_net", "AnimeTosho.net", "https://animetosho.net")
                .describe(description)
        } else {
            ProviderInfo::new("animetosho", "Anime Tosho", "https://animetosho.org").describe(description).fields(vec![F::number(
                "search_threshold",
                "Search Threshold. Increase if you often cannot find subtitles for your Anime. Note that increasing the value will decrease the performance of the search for each Episode.",
                6,
            )])
        };
        info.languages(&codes2()).kinds(EPISODES).integration("anidb")
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(episode_id) = video.anidb_episode_id else { return Ok(Vec::new()) };
        let (feed, detail) = if self.net {
            ("https://feed.animetosho.net/feed/json", "https://feed.animetosho.net/json")
        } else {
            ("https://feed.animetosho.org/json", "https://feed.animetosho.org/json")
        };
        let list = self.json(cx, feed, &[("eid", episode_id.to_string())]).await?;
        let mut entries: Vec<Value> = list
            .as_array()
            .cloned()
            .unwrap_or_default()
            .into_iter()
            .filter(|t| jstr(t, "status") == "complete")
            .collect();
        if !self.net {
            entries.truncate(cx.number("search_threshold", 6.0).max(1.0) as usize);
        }
        entries.sort_by_key(|t| std::cmp::Reverse(jint(t, "timestamp").unwrap_or(0)));
        let mut out = Vec::new();
        for entry in entries {
            let torrent =
                self.json(cx, detail, &[("show", "torrent".into()), ("id", jstr(&entry, "id"))]).await?;
            let title = jstr(&entry, "title");
            if self.net {
                let files: Vec<&Value> =
                    jarr(&torrent, "files").iter().filter(|f| !jstr(f, "filename").is_empty()).collect();
                let mut releases = Vec::new();
                if !files.is_empty() {
                    let primary = torrent.get("primary_file_id");
                    let file = files.iter().find(|f| f.get("id") == primary).unwrap_or(&files[0]);
                    releases.push(jstr(file, "filename"));
                }
                let name = jstr(&torrent, "torrent_name");
                if !name.is_empty() {
                    releases.push(name);
                }
                let seasons: Vec<i32> =
                    releases.iter().filter_map(|r| Guess::parse(ReleaseKind::Episode, r).season).collect();
                let other_season = video.season.is_some_and(|s| !seasons.is_empty() && !seasons.contains(&s));
                let mut attachments: Vec<Value> = jarr(&torrent, "attachments").to_vec();
                for file in jarr(&torrent, "files") {
                    attachments.extend(jarr(file, "attachments").iter().cloned());
                }
                let mut seen = Vec::new();
                for attachment in attachments.iter().filter(|a| jstr(a, "type") == "subtitle") {
                    let key = (jstr(attachment, "id"), jstr(attachment, "url"));
                    if seen.contains(&key) {
                        continue;
                    }
                    seen.push(key);
                    let info = attachment.get("info").cloned().unwrap_or(Value::Null);
                    let mut code = jstr(&info, "language_code");
                    if code.is_empty() {
                        code = "eng".into();
                    }
                    let brazil = re(r"(?i)brazil|\bbr\b").is_match(&jstr(&info, "language"));
                    let Some(language) = language_of(&code, brazil) else { continue };
                    let Some(lang) = asked_as(languages, &language, jbool(&info, "forced"), false) else {
                        continue;
                    };
                    let url = jstr(attachment, "url");
                    let mut matches = vec!["series", "episode"];
                    if !other_season {
                        matches.push("season");
                    }
                    let mut found = Found::new(self.key(), format!("{}:{url}", jstr(&torrent, "id")), lang)
                        .releases(releases.clone())
                        .link(url.clone())
                        .matched(&matches)
                        .data(json!({ "url": url }));
                    found.releases.insert(0, title.clone());
                    out.push(found);
                }
            } else {
                for file in jarr(&torrent, "files") {
                    for attachment in
                        jarr(file, "attachments").iter().filter(|a| jstr(a, "type") == "subtitle")
                    {
                        let Some(id) = jint(attachment, "id") else { continue };
                        let info = attachment.get("info").cloned().unwrap_or(Value::Null);
                        let mut code = jstr(&info, "lang");
                        if code.is_empty() {
                            code = "eng".into();
                        }
                        let brazil = jstr(&info, "name").to_lowercase().contains("brazil");
                        let Some(language) = language_of(&code, brazil) else { continue };
                        let Some(lang) = asked_as(languages, &language, jbool(&info, "forced"), false) else {
                            continue;
                        };
                        let url = format!("https://animetosho.org/storage/attach/{id:08x}/{id}.xz");
                        out.push(
                            Found::new(self.key(), format!("{}:{url}", jstr(&entry, "id")), lang)
                                .release(title.clone())
                                .release(jstr(file, "filename"))
                                .link(url.clone())
                                .matched(&["title", "series", "tvdb_id", "season", "episode"])
                                .data(json!({ "url": url })),
                        );
                    }
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = cx
            .bytes_of(
                cx.get(&found.data_str("url"))?
                    .header("User-Agent", "Bazarr")
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if !is_xz(&bytes) {
            return Err(cx.err(ProviderErrorKind::Other, "unidentified archive type"));
        }
        unxz(&bytes).map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))
    }
}
