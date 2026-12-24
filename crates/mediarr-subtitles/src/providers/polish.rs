//! The Polish sites: NapiProjekt (by its file hash, and its catalogue's pages) and Napisy24
//! (by the OpenSubtitles hash).

use std::time::Duration;

use serde_json::json;

use super::util::{all, asked, attr, doc_all, first, fix_line_ending, parse_html, re, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

/// NapiProjekt's second hash, made from its first.
fn subhash(hash: &str) -> Option<String> {
    let idx = [0xe, 0x3, 0x6, 0x8, 0x2];
    let mul = [2, 2, 5, 4, 3];
    let add = [0, 0xd, 0x10, 0xb, 0x5];
    let mut out = String::new();
    for i in 0..5 {
        let t = add[i] + usize::from_str_radix(hash.get(idx[i]..idx[i] + 1)?, 16).ok()?;
        // From the hash's last place on there is only one digit to take.
        let v = u64::from_str_radix(hash.get(t..hash.len().min(t + 2))?, 16).ok()?;
        out.push(format!("{:x}", v * mul[i]).chars().last()?);
    }
    Some(out)
}

#[derive(Debug)]
pub struct NapiProjekt;

const NAPI_UNIT: &str = "https://napiprojekt.pl/unit_napisy/dl.php";

impl NapiProjekt {
    async fn retry(&self, cx: &Cx, req: super::Req) -> PResult<Vec<u8>> {
        let mut last = None;
        for attempt in 0..3 {
            match cx.bytes_of(req.clone()).await {
                Ok(b) => return Ok(b),
                Err(e)
                    if matches!(
                        e.kind,
                        ProviderErrorKind::Configuration | ProviderErrorKind::Authentication
                    ) =>
                {
                    return Err(e);
                }
                Err(e) => last = Some(e),
            }
            if attempt < 2 {
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
        }
        Err(last.unwrap_or_else(|| cx.err(ProviderErrorKind::Connection, "no answer")))
    }

    /// The subtitle kept under a hash, if there is one.
    async fn by_hash(&self, cx: &Cx, hash: &str) -> PResult<Option<Vec<u8>>> {
        let Some(second) = subhash(hash) else { return Ok(None) };
        let params = [
            ("v", "dreambox"),
            ("kolejka", "false"),
            ("nick", ""),
            ("pass", ""),
            ("napios", "Linux"),
            ("l", "PL"),
            ("f", hash),
            ("t", second.as_str()),
        ];
        let bytes =
            self.retry(cx, cx.get(NAPI_UNIT)?.query(&params).timeout(Duration::from_secs(10))).await?;
        Ok((!bytes.starts_with(b"NPc0")).then_some(bytes))
    }

    /// The catalogue's name for the title, and what finding it matched.
    async fn find_title(&self, cx: &Cx, video: &Video) -> PResult<Option<(String, Vec<&'static str>)>> {
        let form = [
            ("queryString", video.title.clone()),
            ("queryKind", if video.is_episode() { "1" } else { "2" }.to_string()),
            ("queryYear", video.year.map(|y| y.to_string()).unwrap_or_default()),
            ("associate", String::new()),
        ];
        let bytes = self
            .retry(cx, cx.post("https://www.napiprojekt.pl/ajax/search_catalog.php")?.form(&form))
            .await?;
        let page = String::from_utf8_lossy(&bytes).into_owned();
        let html = parse_html(&page);
        let imdb =
            if video.is_episode() { video.series_imdb_id.as_deref() } else { video.imdb_id.as_deref() };
        let slug = |a: scraper::ElementRef| {
            attr(a, "href").map(|h| h.strip_prefix("napisy-").unwrap_or(&h).to_string())
        };
        if let Some(imdb) = imdb {
            for entry in doc_all(&html, "div.greyBoxCatcher") {
                let hit = all(entry, "a[href]").into_iter().any(|a| {
                    attr(a, "href")
                        .is_some_and(|h| h.starts_with(&format!("https://www.imdb.com/title/{imdb}")))
                });
                if hit && let Some(s) = first(entry, "a.movieTitleCat[href]").and_then(slug) {
                    let matches = if video.is_episode() {
                        vec!["series", "year", "series_imdb_id"]
                    } else {
                        vec!["title", "year", "imdb_id"]
                    };
                    return Ok(Some((s, matches)));
                }
            }
        }
        let Some(link) = doc_all(&html, "a.movieTitleCat[href]").into_iter().next() else { return Ok(None) };
        let name = text(link);
        let mut matches = Vec::new();
        if video.year.is_some() {
            matches.push("year");
        }
        if name == video.title {
            matches.push(if video.is_episode() { "series" } else { "title" });
        }
        Ok(slug(link).map(|s| (s, matches)))
    }
}

#[async_trait::async_trait]
impl Provider for NapiProjekt {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("napiprojekt", "NapiProjekt", "https://www.napiprojekt.pl")
            .describe("Polish Subtitles Provider")
            .languages(&["pl"])
            .kinds(BOTH)
            .hashes(&["napiprojekt"])
            .fields(vec![
                F::switch("only_authors", "Skip subtitles without authors or possibly AI generated", false),
                F::switch("only_real_names", "Download subtitles only from authors that have a real name", false)
                    .help("Only subtitles from authors whose name has two capital letters, or a first and last name"),
                F::switch("hash_only", "Search by file hash only", false),
            ])
            .read_posts(&["^/ajax/search_catalog\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "pl") else { return Ok(Vec::new()) };
        let (hash_only, only_authors, only_real_names) =
            (cx.flag("hash_only"), cx.flag("only_authors"), cx.flag("only_real_names"));
        let mut out = Vec::new();
        if (hash_only || !(only_authors || only_real_names))
            && let Some(hash) = video.hashes.get("napiprojekt")
            && self.by_hash(cx, hash).await?.is_some()
        {
            out.push(
                Found::new("napiprojekt", hash.clone(), lang)
                    .release(hash.clone())
                    .matched(&["hash"])
                    .data(json!({ "hash": hash })),
            );
        }
        if hash_only {
            return Ok(out);
        }
        let Some((slug, matches)) = self.find_title(cx, video).await? else { return Ok(out) };
        let episode = match (video.is_episode(), video.season, video.episode) {
            (true, Some(s), Some(e)) => format!("-s{s:02}e{e:02}"),
            _ => String::new(),
        };
        let bytes = self
            .retry(cx, cx.get(&format!("https://www.napiprojekt.pl/napisy1,7,0-dla-{slug}{episode}"))?)
            .await?;
        let page = String::from_utf8_lossy(&bytes).into_owned();
        let html = parse_html(&page);
        let machine =
            ["brak", "automat", "si", "chatgpt", "ai", "robot", "maszynowe", "tłumaczenie maszynowe"];
        for row in doc_all(&html, "tr[title]") {
            let tooltip = attr(row, "title").unwrap_or_default();
            for link in all(row, "a.tableA[href]") {
                let hash =
                    attr(link, "href").unwrap_or_default().trim_start_matches("napiprojekt:").to_string();
                let cells: Vec<String> = all(row, "p")
                    .into_iter()
                    .map(|p| p.text().next().unwrap_or_default().trim().to_string())
                    .collect();
                let cell = |i: usize| cells.get(i).cloned().unwrap_or_default();
                let mut author = cell(4);
                if author.is_empty() {
                    author = super::util::captured(&re(r"<b>Autor:</b> (.*?)\("), &tooltip)
                        .map(|a| a.trim().to_string())
                        .unwrap_or_default();
                }
                if only_authors && machine.contains(&author.to_lowercase().as_str()) {
                    continue;
                }
                if only_real_names
                    && !(re(r"^(?:.*[A-Z]){2}").is_match(&author) && re(r"[a-z]").is_match(&author)
                        || re(r"^\w+\s\w+$").is_match(&author))
                {
                    continue;
                }
                let resolution = super::util::captured(&re(r"<b>Video rozdzielczość:</b> (.*?)<"), &tooltip)
                    .unwrap_or_default();
                let fps =
                    super::util::captured(&re(r"<b>Video FPS:</b> (.*?)<"), &tooltip).unwrap_or_default();
                let info = format!(
                    "Autor: {author} | {} | {} | {} | {} | {}",
                    resolution.trim(),
                    fps.trim(),
                    cell(1),
                    cell(5),
                    cell(3)
                );
                let mut m = matches.clone();
                if !episode.is_empty() {
                    m.extend(["season", "episode"]);
                }
                if out.iter().any(|f: &Found| f.id == hash) {
                    continue;
                }
                out.push(
                    Found::new("napiprojekt", hash.clone(), lang)
                        .release(info)
                        .uploader(author)
                        .matched(&m)
                        .fps(fps.trim().parse().ok())
                        .data(json!({ "hash": hash })),
                );
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        self.by_hash(cx, &found.data_str("hash"))
            .await?
            .ok_or_else(|| cx.err(ProviderErrorKind::Other, "NapiProjekt has no subtitle under this hash"))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Napisy24;

const NAPISY24: &str = "http://napisy24.pl/run/CheckSubAgent.php";

impl Napisy24 {
    async fn query(&self, cx: &Cx, video: &Video, hash: &str) -> PResult<Option<(String, Vec<u8>)>> {
        let (mut user, mut pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            user = "subliminal".into();
            pass = "lanimilbus".into();
        }
        let size = video.size.to_string();
        let name = video.file_name();
        let form = [
            ("postAction", "CheckSub"),
            ("ua", user.as_str()),
            ("ap", pass.as_str()),
            ("fs", size.as_str()),
            ("fh", hash),
            ("fn", name.as_str()),
            ("n24pref", "1"),
        ];
        let bytes = cx
            .bytes_of(
                cx.post(NAPISY24)?
                    .header("User-Agent", "Subliminal/2.1")
                    .form(&form)
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        let split = bytes.windows(2).position(|w| w == b"||");
        let (head, body) = match split {
            Some(i) => (&bytes[..i], &bytes[i + 2..]),
            None => (&bytes[..], &[][..]),
        };
        let head = String::from_utf8_lossy(head).into_owned();
        if !head.starts_with("OK") {
            if head.starts_with("login error") {
                return Err(cx.err(ProviderErrorKind::Authentication, "Login failed"));
            }
            return Ok(None);
        }
        if head.get(..4) != Some("OK-2") {
            return Ok(None);
        }
        let info: std::collections::HashMap<&str, &str> =
            head.split('|').skip(1).filter_map(|p| p.split_once(':')).collect();
        let imdb = info.get("imdb").map(|i| format!("tt{i:0>7}")).unwrap_or_default();
        let member = archive::members(body)
            .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
            .into_iter()
            .next();
        let Some(member) = member else { return Ok(None) };
        Ok(Some((imdb, fix_line_ending(member.data))))
    }
}

#[async_trait::async_trait]
impl Provider for Napisy24 {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("napisy24", "Napisy24", "https://napisy24.pl")
            .describe("Polish Subtitles Provider")
            .message("The provider now requires the username and password to be set. Use the same credentials as those registered on the website.")
            .languages(&["pl"])
            .kinds(BOTH)
            .hashes(&["opensubtitles"])
            .fields(vec![F::text("username", "Username"), F::password("password", "Password")])
            .read_posts(&["^/run/CheckSubAgent\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "pl") else { return Ok(Vec::new()) };
        let Some(hash) = video.hashes.get("opensubtitles") else { return Ok(Vec::new()) };
        let Some((imdb, _)) = self.query(cx, video, hash).await? else { return Ok(Vec::new()) };
        let mut matches = vec!["hash"];
        if video.imdb_id.as_deref() == Some(imdb.as_str()) {
            matches.push("imdb_id");
        }
        Ok(vec![
            Found::new("napisy24", hash.clone(), lang)
                .matched(&matches)
                .data(json!({ "hash": hash, "size": video.size, "name": video.file_name() })),
        ])
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let video = Video {
            size: found.data.get("size").and_then(serde_json::Value::as_u64).unwrap_or(0),
            path: std::path::PathBuf::from(found.data_str("name")),
            ..Video::default()
        };
        let hash = found.data_str("hash");
        self.query(cx, &video, &hash).await?.map(|(_, content)| content).ok_or_else(|| {
            cx.err(ProviderErrorKind::SubtitleUnavailable, "Napisy24 no longer has this subtitle")
        })
    }
}
