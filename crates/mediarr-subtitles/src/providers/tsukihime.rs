//! TsukiHime: anime subtitle tracks extracted from the releases it indexes, found by AniDB
//! (episodes) or AniList (films) id.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked_as, is_xz, jarr, jbool, jint, jstr, name_overlap, re, unxz};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Guess, Video};
use mediarr_releases::ReleaseKind;

#[derive(Debug)]
pub struct TsukiHime;

const API: &str = "https://api.tsukihime.org/v1";
const STORAGE: &str = "https://storage.tsukihime.org";
const MAX_TORRENTS: usize = 20;
const CODES: &[&str] = &[
    "af", "am", "ar", "az", "be", "bg", "bn", "bs", "ca", "cs", "da", "de", "el", "en", "eo", "es", "et",
    "eu", "fa", "fi", "fr", "gl", "he", "hi", "hr", "hu", "hy", "id", "is", "it", "ja", "ka", "kk", "ko",
    "lt", "lv", "mk", "ms", "nl", "no", "pl", "pt", "ro", "ru", "sk", "sl", "sq", "sr", "sv", "th", "tr",
    "uk", "ur", "uz", "vi", "zh", "ea", "pb", "zt",
];
const SUBTITLE_CODECS: &[&str] = &["ass", "srt", "ssa", "sub", "vtt"];

fn language_of(code: &str) -> Option<Language> {
    let normalized = code.trim().to_lowercase().replace('_', "-");
    if normalized.is_empty() {
        return None;
    }
    let alias = match normalized.as_str() {
        "es-419" => Some("ea"),
        "es-es" => Some("es"),
        "pt-br" => Some("pb"),
        "pt-pt" => Some("pt"),
        "zh-cn" | "zh-hans" => Some("zh"),
        "zh-hk" | "zh-hant" | "zh-tw" => Some("zt"),
        _ => None,
    };
    match alias {
        Some(a) => Language::from_code2(a),
        None => Language::parse(&normalized).or_else(|| Language::from_code3(&normalized)),
    }
}

impl TsukiHime {
    async fn json(&self, cx: &Cx, path: &str) -> PResult<Option<Value>> {
        let req =
            cx.get(&format!("{API}{path}"))?.header("User-Agent", "Bazarr").timeout(Duration::from_secs(10));
        let response = cx.send_any(req).await?;
        match response.status().as_u16() {
            404 => Ok(None),
            200 => Ok(Some(
                serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
                    .map_err(|_| cx.parse_error(format!("invalid JSON for {path}")))?,
            )),
            status => {
                Err(cx.err(ProviderErrorKind::Other, format!("TsukiHime returned HTTP {status} for {path}")))
            }
        }
    }

    fn matching_files(video: &Video, files: &[Value]) -> Vec<Value> {
        if files.len() <= 1 {
            return files.to_vec();
        }
        if video.is_movie() {
            let name = video.stem().to_lowercase();
            let best = files.iter().max_by(|a, b| {
                name_overlap(&jstr(a, "filename").to_lowercase(), &name)
                    .total_cmp(&name_overlap(&jstr(b, "filename").to_lowercase(), &name))
            });
            return best.into_iter().cloned().collect();
        }
        let expected: Vec<i32> =
            [video.anidb_episode_number(), video.episode].into_iter().flatten().collect();
        let matching: Vec<Value> = files
            .iter()
            .filter(|f| {
                Guess::parse(ReleaseKind::Episode, &jstr(f, "filename"))
                    .episodes
                    .iter()
                    .any(|e| expected.contains(e))
            })
            .cloned()
            .collect();
        if matching.is_empty() { files.to_vec() } else { matching }
    }
}

#[async_trait::async_trait]
impl Provider for TsukiHime {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("tsukihime", "TsukiHime", "https://tsukihime.org")
            .describe("Anime subtitle tracks extracted from the releases indexed by TsukiHime.")
            .languages(CODES)
            .kinds(BOTH)
            .integration("anidb")
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let anime = if video.is_episode() {
            let Some(id) = video.anidb_id else { return Ok(Vec::new()) };
            self.json(cx, &format!("/animes/anidb/{id}")).await?
        } else {
            let Some(id) = video.anilist_id else { return Ok(Vec::new()) };
            self.json(cx, &format!("/animes/anilist/{id}")).await?
        };
        let Some(anime) = anime else { return Ok(Vec::new()) };
        let anime_id = jstr(&anime, "id");
        let data = if video.is_episode() {
            let number = video.anidb_episode_number().or(video.episode).unwrap_or(0);
            self.json(cx, &format!("/animes/{anime_id}/episodes/{number}")).await?
        } else {
            self.json(cx, &format!("/animes/{anime_id}")).await?
        };
        let asked: Vec<&str> = languages.iter().map(|l| l.language.code3).collect();
        let reference = video.stem();
        let mut entries: Vec<Value> = data
            .map(|d| jarr(&d, "results").to_vec())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| jstr(e, "state") == "completed")
            .filter(|e| {
                jarr(e, "sublangs")
                    .iter()
                    .filter_map(|c| c.as_str())
                    .filter_map(language_of)
                    .any(|l| asked.contains(&l.code3))
            })
            .collect();
        entries.sort_by(|a, b| {
            let score =
                |e: &Value| (name_overlap(&jstr(e, "name"), &reference), jint(e, "source_date").unwrap_or(0));
            let (sa, sb) = (score(a), score(b));
            sb.0.total_cmp(&sa.0).then(sb.1.cmp(&sa.1))
        });
        let hi_marker = re(r"(?i)(?:^|[\s_.\-\[(])(?:cc|sdh|hearing[\s_.\-]*impaired)(?:$|[\s_.\-)\]])");
        let signs = re(r"(?i)\bsigns?\b");
        let mut out: Vec<Found> = Vec::new();
        for entry in entries.into_iter().take(MAX_TORRENTS) {
            let entry_id = jstr(&entry, "id");
            if entry_id.is_empty() {
                continue;
            }
            let Some(detail) = self.json(cx, &format!("/torrents/{entry_id}")).await? else { continue };
            for file in Self::matching_files(video, jarr(&detail, "files")) {
                for attachment in jarr(&file, "attachments") {
                    if jint(attachment, "type") != Some(1) {
                        continue;
                    }
                    let info = attachment.get("info").cloned().unwrap_or(Value::Null);
                    if jint(&info, "cached") == Some(0) {
                        continue;
                    }
                    let Some(language) = language_of(&jstr(&info, "lang")) else { continue };
                    let name = jstr(&info, "name");
                    let forced = jbool(&info, "forced") || signs.is_match(&name);
                    let hi = !forced && hi_marker.is_match(&name);
                    let Some(lang) = asked_as(languages, &language, forced, hi) else { continue };
                    let codec = jstr(&info, "codec").to_lowercase();
                    let Some(attachment_id) = jint(attachment, "id").filter(|i| *i > 0) else { continue };
                    if !SUBTITLE_CODECS.contains(&codec.as_str()) {
                        continue;
                    }
                    let path = if jbool(&entry, "animetosho") { "tosho/attach" } else { "attach" };
                    let url = format!("{STORAGE}/{path}/{attachment_id:08X}/{attachment_id}.xz");
                    let mut matches = Vec::new();
                    if video.is_movie() {
                        matches.push("title");
                        if video.year.is_some()
                            && jint(&anime, "release_year").map(|y| y as i32) == video.year
                        {
                            matches.push("year");
                        }
                    } else {
                        matches.extend(["series", "season", "episode", "year"]);
                    }
                    let mut release = jstr(&entry, "name");
                    if release.is_empty() {
                        release = jstr(&file, "filename");
                    }
                    let kind = if video.is_movie() { ReleaseKind::Movie } else { ReleaseKind::Episode };
                    let difference = Guess::parse(kind, &release).streaming_service.or_else(|| {
                        Some(name.trim().to_string())
                            .filter(|n| !n.is_empty() && Language::from_name(n).is_none())
                    });
                    if let Some(d) = difference {
                        release = format!("[{d}] {release}");
                    }
                    let id = format!("{entry_id}:{url}");
                    if out.iter().any(|f| f.id == id) {
                        continue;
                    }
                    out.push(
                        Found::new("tsukihime", id, lang)
                            .release(release)
                            .link(url.clone())
                            .matched(&matches)
                            .data(json!({ "url": url, "format": codec })),
                    );
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let response = cx
            .send_any(
                cx.get(&found.data_str("url"))?
                    .header("User-Agent", "Bazarr")
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if response.status().as_u16() != 200 {
            return Err(
                cx.err(ProviderErrorKind::Other, format!("TsukiHime returned HTTP {}", response.status()))
            );
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if !is_xz(&bytes) {
            return Err(cx.err(ProviderErrorKind::Other, "TsukiHime returned an unidentified archive type"));
        }
        unxz(&bytes).map_err(|_| {
            cx.err(ProviderErrorKind::SubtitleUnavailable, "TsukiHime subtitle decompression failed")
        })
    }
}
