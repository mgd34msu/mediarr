//! Chinese subtitle sites: SubHD and Zimuku. Both serve archives that often hold simplified,
//! traditional and bilingual files side by side, so the file is picked here by the variant
//! asked for. Zimuku sits behind a "yunsuo" challenge with a digit captcha, read here from
//! the picture and handed to the captcha service when that fails.

use std::time::Duration;

use base64::Engine as _;
use serde_json::{Value, json};

use super::captcha::{self, Puzzle};
use super::util::{
    all, attr, doc_all, doc_first, first, fix_line_ending, jstr, parse_html, re, release_matches,
    set_cookies, text,
};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::archive::{self, Member};
use crate::error::{ProviderError, ProviderErrorKind};
use crate::language::{Language, SubLang};
use crate::video::Video;

const SUBTITLE_EXTENSIONS: &[&str] =
    &[".srt", ".sub", ".smi", ".txt", ".ssa", ".ass", ".mpl", ".vtt", ".idx"];

fn is_subtitle(name: &str) -> bool {
    let lower = name.to_lowercase();
    SUBTITLE_EXTENSIONS.iter().any(|e| lower.ends_with(e))
}

fn base_name(name: &str) -> &str {
    name.rsplit(['/', '\\']).next().unwrap_or(name)
}

/// Whether a file of the subtitle decodes and parses as a subtitle.
fn readable(data: &[u8], language: Option<&Language>) -> bool {
    !data.iter().all(u8::is_ascii_whitespace)
        && crate::format::is_valid(&crate::format::encoding::decode(data, language).0)
}

/// Whether a word is in a lowercase name with no other ASCII letter or digit next to it.
fn stands_alone(name: &str, word: &str) -> bool {
    let in_word = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
    name.match_indices(word)
        .any(|(at, _)| !name[..at].ends_with(in_word) && !name[at + word.len()..].starts_with(in_word))
}

/// Whether one of the words is in a lowercase name; plain ASCII words must stand alone.
fn has_keyword(name: &str, words: &[&str]) -> bool {
    words.iter().any(|w| {
        if w.chars().all(|c| c.is_ascii_alphanumeric()) { stands_alone(name, w) } else { name.contains(w) }
    })
}

/// The Chinese variants a subtitle shows, from the language flags or tags of its row.
fn variants(simplified: bool, traditional: bool, english: bool) -> Vec<&'static str> {
    let mut out = Vec::new();
    if simplified {
        out.push("zh");
    }
    if traditional {
        out.push("zt");
    }
    if english {
        out.push("en");
    }
    if out.is_empty() {
        out.push("zh");
    }
    out
}

fn year_of(text: &str) -> Option<i32> {
    super::util::captured(&re(r"\b(19\d{2}|20\d{2})\b"), text).and_then(|y| y.parse().ok())
}

/// The matches of a release name: those its name gives, the year, and for an episode without a
/// year the year once series, season and episode all match.
fn matches_of(video: &Video, release: &str, year: Option<i32>) -> Vec<String> {
    let mut matches = release_matches(video, &[release.to_string()]);
    if year.is_some() && video.year == year {
        matches.insert("year".into());
    }
    if video.is_episode()
        && video.year.is_none()
        && ["series", "season", "episode"].iter().all(|m| matches.contains(*m))
    {
        matches.insert("year".into());
    }
    matches.into_iter().collect()
}

fn found(
    provider: &'static str,
    id: String,
    lang: SubLang,
    release: &str,
    link: &str,
    matches: &[String],
    data: Value,
) -> Found {
    let keys: Vec<&str> = matches.iter().map(String::as_str).collect();
    let mut found = Found::new(provider, id, lang)
        .release(release.to_string())
        .link(link.to_string())
        .matched(&keys)
        .data(data);
    found.own_matches = true;
    found
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SubHd;

impl SubHd {
    fn server(cx: &Cx) -> String {
        let base = cx.text("base_url");
        if base.is_empty() { "https://subhd.tv".to_string() } else { base.trim_end_matches('/').to_string() }
    }

    fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str) -> PResult<Req> {
        Ok(cx
            .request(method, url)?
            .browser()
            .header(
                "Accept",
                "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
            )
            .header("Accept-Language", "zh-CN,zh;q=0.9,en;q=0.8")
            .timeout(Duration::from_secs(15)))
    }

    async fn checked(
        &self,
        cx: &Cx,
        req: Req,
        kind: ProviderErrorKind,
        what: &str,
    ) -> PResult<mediarr_http::Response> {
        let response = cx.send_any(req).await?;
        if response.status().as_u16() == 429 {
            return Err(cx.err(kind, format!("SubHD rate limited ({what})")));
        }
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        Ok(response)
    }

    async fn query(&self, cx: &Cx, video: &Video, term: &str, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let server = Self::server(cx);
        let url = format!("{server}/search/{}", super::util::encode(term));
        let response = match self
            .checked(
                cx,
                self.req(cx, mediarr_http::Method::GET, &url)?,
                ProviderErrorKind::TooManyRequests,
                "search",
            )
            .await
        {
            Ok(r) => r,
            Err(e) if e.kind == ProviderErrorKind::TooManyRequests => return Err(e),
            Err(_) => return Ok(Vec::new()),
        };
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?;
        let page = String::from_utf8_lossy(&bytes).into_owned();
        let html = parse_html(&page);
        let mut out = Vec::new();
        for card in doc_all(&html, "div.shadow-sm.rounded-3") {
            let link = first(card, "div.view-text a").or_else(|| {
                all(card, "a[href]")
                    .into_iter()
                    .find(|a| re(r"^/a/[a-zA-Z0-9]+$").is_match(&attr(*a, "href").unwrap_or_default()))
            });
            let Some(link) = link else { continue };
            let Some(sid) =
                attr(link, "href").and_then(|h| super::util::captured(&re(r"/a/([a-zA-Z0-9]+)"), &h))
            else {
                continue;
            };
            let page_link = format!("{server}/a/{sid}");
            let release = text(link);
            let year = year_of(&release)
                .or_else(|| first(card, "div.float-start").and_then(|d| year_of(&text(d))))
                .or(video.year);
            let tags: Vec<String> = first(card, "div.text-truncate")
                .map(|c| all(c, "span").into_iter().map(text).collect())
                .unwrap_or_default();
            let formats: Vec<String> = tags
                .iter()
                .map(|t| t.to_uppercase())
                .filter(|t| ["SUP", "SRT", "ASS", "SSA", "VTT", "SUB"].contains(&t.as_str()))
                .collect();
            if !formats.is_empty() && formats.iter().all(|f| f == "SUP") {
                continue;
            }
            let lower = release.to_lowercase();
            if re(r"(?i)\.sup(?:\.|$|\s)").is_match(&release)
                && ![".srt", ".ass", ".ssa"].iter().any(|e| lower.contains(e))
            {
                continue;
            }
            let bilingual = tags.iter().any(|t| t.contains("双语"));
            let simplified = tags.iter().any(|t| t.contains("简体"));
            let traditional = tags.iter().any(|t| t.contains("繁体"));
            let english = tags.iter().any(|t| t.contains("英语") || t.contains("英文"));
            for code in variants(simplified || (bilingual && !traditional), traditional, bilingual || english)
            {
                let Some(language) = Language::from_code2(code) else { continue };
                let Some(lang) = super::util::asked_as(languages, &language, false, false) else { continue };
                let data = json!({ "sid": sid, "language": code, "episode": video.episode });
                out.push(found(
                    "subhd",
                    format!("{sid}:{code}"),
                    lang,
                    &release,
                    &page_link,
                    &matches_of(video, &release, year),
                    data,
                ));
            }
        }
        Ok(out)
    }

    /// What says which script a file is in: its own name, or the marks of the innermost folder
    /// that has any when its own name has none. In lower case.
    fn script_of(name: &str) -> String {
        const MARKS: &[&str] = &[
            "简", "簡", "chs", "gb", "gbk", "gb2312", "sc", "zh-cn", "zh-hans", "繁", "cht", "big5", "tc",
            "zh-tw", "zh-hant",
        ];
        let name = name.replace('\\', "/").to_lowercase();
        let base = base_name(&name);
        if has_keyword(base, MARKS) {
            return base.to_string();
        }
        name.rsplit('/')
            .skip(1)
            // In a release's name `TC` is a source, telecine.
            .map(|folder| if matches!(folder, "sc" | "tc") { vec![folder] } else { variant_labels(folder) })
            .find(|marks| !marks.is_empty())
            .map_or_else(|| base.to_string(), |marks| marks.join(" "))
    }

    /// The file of an archive for the language and episode asked for.
    fn pick(members: &[Member], code: &str, episode: Option<i64>) -> Option<Vec<u8>> {
        let mut best: Option<(&Member, i64)> = None;
        for member in members {
            let base = base_name(&member.name);
            if base.starts_with('.') || base.starts_with("__MACOSX") || !is_subtitle(&member.name) {
                continue;
            }
            let mut score = 0;
            if let Some(e) = episode {
                let patterns = [
                    format!(r"(?i)[Ss]\d+[Ee]{e:02}\b"),
                    format!(r"(?i)[Ee][Pp]?{e:02}\b"),
                    format!(r"(?i)[Ee][Pp]?{e}\b"),
                    format!(r"第{e}[集话話期]"),
                    format!(r"第{e:02}[集话話期]"),
                    format!(r"\[{e:02}\]"),
                    format!(r"\[{e}\]"),
                ];
                if patterns.iter().any(|p| re(p).is_match(base)) {
                    score += 50;
                } else if let Some(other) = super::util::captured(&re(r"(?i)[Ee][Pp]?(\d{1,3})\b"), base)
                    .and_then(|n| n.parse::<i64>().ok())
                    && other != e
                {
                    score -= 100;
                }
            }
            let lower = base.to_lowercase();
            let script = Self::script_of(&member.name);
            match code {
                "zh" => {
                    if has_keyword(
                        &script,
                        &["简", "簡", "chs", "gb", "gbk", "gb2312", "sc", "zh-cn", "zh-hans"],
                    ) {
                        score += 15;
                    }
                    if has_keyword(&lower, &["中英", "简英", "簡英", "双语", "雙語"]) {
                        score += 10;
                    }
                    if has_keyword(&script, &["繁体", "繁體", "cht", "big5", "tc", "zh-tw", "zh-hant"])
                        && !has_keyword(&script, &["简", "簡", "chs"])
                    {
                        score -= 10;
                    }
                }
                "zt" => {
                    if has_keyword(&script, &["繁", "cht", "big5", "tc", "zh-tw", "zh-hant"]) {
                        score += 15;
                    }
                    if has_keyword(&lower, &["繁英", "双语", "雙語"]) {
                        score += 10;
                    }
                    if has_keyword(
                        &script,
                        &["简体", "簡體", "chs", "gb", "gbk", "gb2312", "sc", "zh-cn", "zh-hans"],
                    ) && !has_keyword(&script, &["繁", "cht"])
                    {
                        score -= 10;
                    }
                }
                "en" => {
                    if has_keyword(&lower, &["eng", "en.", ".en", "english"]) {
                        score += 15;
                    }
                    if has_keyword(&lower, &["双语", "雙語", "中英", "简英", "簡英", "繁英"]) {
                        score += 10;
                    }
                }
                _ => {}
            }
            if lower.ends_with(".ass") || lower.ends_with(".ssa") {
                score += 3;
            } else if lower.ends_with(".srt") {
                score += 2;
            }
            if best.is_none_or(|(_, s)| score > s) {
                best = Some((member, score));
            }
        }
        // A file that scores below nothing is in the other script or of another episode.
        best.filter(|(_, s)| *s > -1).map(|(m, _)| m.data.clone())
    }
}

#[async_trait::async_trait]
impl Provider for SubHd {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subhd", "SubHD", "https://subhd.tv")
            .describe("Chinese Subtitles Provider")
            .languages(&["zh", "zt", "en"])
            .kinds(BOTH)
            .fields(vec![
                F::text("base_url", "Base URL")
                    .with_default(json!("https://subhd.tv"))
                    .help("The address of the site, for when it moves to another domain."),
            ])
            .read_posts(&["^/api/sub/(prepare-download|down)$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut titles: Vec<String> = Vec::new();
        for t in video.titles() {
            if !t.is_empty() && !titles.contains(&t) {
                titles.push(t);
            }
        }
        let mut seen = std::collections::BTreeSet::new();
        let mut out = Vec::new();
        for title in &titles {
            let mut queries: Vec<(String, bool)> = Vec::new();
            if video.is_episode() {
                match (video.season, video.episode) {
                    (Some(s), Some(e)) => {
                        queries.push((format!("{title} S{s:02}E{e:02}"), true));
                        queries.push((format!("{title} S{s:02}"), false));
                    }
                    (Some(s), None) => queries.push((format!("{title} S{s:02}"), false)),
                    _ => queries.push((title.clone(), false)),
                }
            } else {
                if let Some(y) = video.year {
                    queries.push((format!("{title} {y}"), false));
                }
                queries.push((title.clone(), false));
            }
            for (query, episode_specific) in queries {
                let subs = self.query(cx, video, &query, languages).await?;
                let any = !subs.is_empty();
                for sub in subs {
                    if seen.insert(sub.id.clone()) {
                        out.push(sub);
                    }
                }
                if episode_specific && any {
                    break;
                }
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let server = Self::server(cx);
        let sid = found.data_str("sid");
        let detail = format!("{server}/a/{sid}");
        let ajax = |req: Req, referer: &str| {
            req.header("Referer", referer)
                .header("Origin", &server)
                .header("X-Requested-With", "XMLHttpRequest")
                .header("Accept", "application/json, text/javascript, */*; q=0.01")
        };
        self.checked(
            cx,
            self.req(cx, mediarr_http::Method::GET, &detail)?.header("Referer", &server),
            ProviderErrorKind::DownloadLimitExceeded,
            "detail page",
        )
        .await?;
        let prepared = self
            .checked(
                cx,
                ajax(
                    self.req(cx, mediarr_http::Method::POST, &format!("{server}/api/sub/prepare-download"))?
                        .json(&json!({ "sid": sid })),
                    &detail,
                ),
                ProviderErrorKind::DownloadLimitExceeded,
                "prepare-download",
            )
            .await?;
        let prepared: Value = prepared.json().await.map_err(|e| cx.parse_error(e))?;
        if prepared.get("success").and_then(Value::as_bool) != Some(true) || jstr(&prepared, "url").is_empty()
        {
            return Err(cx.err(ProviderErrorKind::Other, "SubHD did not prepare the download"));
        }
        let down_page = url::Url::parse(&server)
            .and_then(|b| b.join(&jstr(&prepared, "url")))
            .map_err(|e| cx.parse_error(e))?
            .to_string();
        self.checked(
            cx,
            self.req(cx, mediarr_http::Method::GET, &down_page)?.header("Referer", &detail),
            ProviderErrorKind::DownloadLimitExceeded,
            "down page",
        )
        .await?;
        let down = self
            .checked(
                cx,
                ajax(
                    self.req(cx, mediarr_http::Method::POST, &format!("{server}/api/sub/down"))?
                        .json(&json!({ "sid": sid })),
                    &down_page,
                ),
                ProviderErrorKind::DownloadLimitExceeded,
                "/api/sub/down",
            )
            .await?;
        let down: Value = down.json().await.map_err(|e| cx.parse_error(e))?;
        let file_url = jstr(&down, "url");
        if down.get("success").and_then(Value::as_bool) != Some(true) || file_url.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "SubHD did not give the file"));
        }
        let file = self
            .checked(
                cx,
                self.req(cx, mediarr_http::Method::GET, &file_url)?
                    .header("Referer", &server)
                    .header("Origin", &server)
                    .timeout(Duration::from_secs(30)),
                ProviderErrorKind::DownloadLimitExceeded,
                "file download",
            )
            .await?;
        let bytes = file.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if archive::kind(&bytes).is_some() {
            let members = archive::chinese_members(&bytes)
                .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
            let episode = found.data.get("episode").and_then(Value::as_i64);
            return Self::pick(&members, &found.data_str("language"), episode)
                .map(fix_line_ending)
                .ok_or_else(|| {
                    cx.err(
                        ProviderErrorKind::SubtitleUnavailable,
                        "the archive holds no usable subtitle (image subtitles are not supported)",
                    )
                });
        }
        if bytes.starts_with(b"PG") || file_url.to_lowercase().ends_with(".sup") {
            return Err(
                cx.err(ProviderErrorKind::SubtitleUnavailable, "the subtitle is a picture-based SUP file")
            );
        }
        Ok(fix_line_ending(bytes))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Zimuku;

const ZIMUKU: &str = "https://zimuku.org";
const YUNSUO_RETRIES: usize = 6;

/// The digits of the yunsuo captcha, 14 rows each, as bit masks `width` wide.
const DIGITS: [(char, u32, [u32; 14]); 10] = [
    ('0', 8, [0x3C, 0x7E, 0x66, 0xC3, 0xC3, 0xC3, 0xDB, 0xCB, 0xC3, 0xC3, 0xC3, 0x66, 0x7E, 0x3C]),
    ('1', 7, [0x18, 0x78, 0x68, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x08, 0x7F, 0x7F]),
    ('2', 8, [0x7C, 0xFE, 0x87, 0x03, 0x03, 0x03, 0x07, 0x06, 0x0C, 0x18, 0x30, 0x60, 0xFF, 0xFF]),
    ('3', 8, [0x7C, 0xFE, 0x87, 0x03, 0x03, 0x07, 0x1E, 0x1E, 0x03, 0x03, 0x03, 0x87, 0xFE, 0x7C]),
    (
        '4',
        9,
        [0x01C, 0x01C, 0x01C, 0x03C, 0x02C, 0x06C, 0x0CC, 0x0CC, 0x18C, 0x1FF, 0x1FF, 0x00E, 0x00C, 0x00C],
    ),
    ('5', 8, [0x7E, 0x7E, 0x60, 0x60, 0x60, 0x7E, 0x7F, 0x03, 0x03, 0x03, 0x03, 0x82, 0xFE, 0x7C]),
    ('6', 8, [0x3C, 0x3E, 0x62, 0x60, 0xC0, 0xC0, 0xFE, 0xFF, 0xC3, 0xC3, 0xC3, 0x43, 0x7E, 0x3C]),
    ('7', 8, [0xFF, 0xFF, 0x06, 0x06, 0x06, 0x0C, 0x0C, 0x0C, 0x08, 0x08, 0x18, 0x10, 0x18, 0x30]),
    ('8', 8, [0x3C, 0x7E, 0xE7, 0xC3, 0xC3, 0x66, 0x7E, 0x7E, 0xC3, 0xC3, 0xC3, 0xC3, 0x7E, 0x3C]),
    ('9', 8, [0x3C, 0x7E, 0xE6, 0xC3, 0xC3, 0xC3, 0xFF, 0x7F, 0x3B, 0x03, 0x06, 0x46, 0x7E, 0x3C]),
];

/// The pixels of an uncompressed BMP (8, 24 or 32 bits), top row first.
fn bmp(bytes: &[u8]) -> Option<(usize, usize, Vec<[u8; 3]>)> {
    let u16le = |at: usize| bytes.get(at..at + 2).map(|b| u16::from_le_bytes([b[0], b[1]]));
    let u32le = |at: usize| bytes.get(at..at + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]));
    if bytes.get(0..2)? != b"BM" {
        return None;
    }
    let offset = u32le(10)? as usize;
    let header = u32le(14)? as usize;
    let width = u32le(18)? as i32;
    let raw_height = u32le(22)? as i32;
    let bits = u16le(28)?;
    let compression = u32le(30)?;
    if width <= 0 || raw_height == 0 || !(compression == 0 || (compression == 3 && bits == 32)) {
        return None;
    }
    let (width, height) = (width as usize, raw_height.unsigned_abs() as usize);
    let palette: Vec<[u8; 3]> = if bits <= 8 {
        let count = match u32le(46)? {
            0 => 1usize << bits,
            n => n as usize,
        };
        (0..count)
            .filter_map(|i| {
                bytes.get(14 + header + i * 4..14 + header + i * 4 + 3).map(|c| [c[2], c[1], c[0]])
            })
            .collect()
    } else {
        Vec::new()
    };
    let stride = (usize::from(bits) * width).div_ceil(32) * 4;
    let mut pixels = Vec::with_capacity(width * height);
    for y in 0..height {
        let row = if raw_height > 0 { height - 1 - y } else { y };
        let start = offset + row * stride;
        let line = bytes.get(start..start + stride)?;
        for x in 0..width {
            let px = match bits {
                32 => {
                    let p = line.get(x * 4..x * 4 + 3)?;
                    [p[2], p[1], p[0]]
                }
                24 => {
                    let p = line.get(x * 3..x * 3 + 3)?;
                    [p[2], p[1], p[0]]
                }
                8 => *palette.get(usize::from(*line.get(x)?))?,
                4 => {
                    let b = *line.get(x / 2)?;
                    *palette.get(usize::from(if x % 2 == 0 { b >> 4 } else { b & 0x0F }))?
                }
                1 => {
                    let b = *line.get(x / 8)?;
                    *palette.get(usize::from((b >> (7 - x % 8)) & 1))?
                }
                _ => return None,
            };
            pixels.push(px);
        }
    }
    Some((width, height, pixels))
}

/// Reads the five green digits of the yunsuo captcha.
fn solve_bmp_captcha(bytes: &[u8]) -> Option<String> {
    let (width, height, pixels) = bmp(bytes)?;
    if width < 90 || height < 22 {
        return None;
    }
    let green = |x: usize, y: usize| {
        let [r, g, b] = pixels[y * width + x];
        let (r, g, b) = (i32::from(r), i32::from(g), i32::from(b));
        g > 80 && g - r > 30 && g - b > 30
    };
    let mut digits = String::new();
    for slot in 0..5 {
        let points: Vec<(usize, usize)> = (6..22)
            .flat_map(|y| (slot * 20..(slot + 1) * 20).filter(move |x| *x < width).map(move |x| (x, y)))
            .filter(|(x, y)| green(*x, *y))
            .collect();
        let min_x = points.iter().map(|p| p.0).min()?;
        let min_y = points.iter().map(|p| p.1).min()?;
        let mut best = ('?', u32::MAX);
        for (digit, w, rows) in DIGITS {
            let mut diff = 0;
            for (dy, mask) in rows.iter().enumerate() {
                let py = min_y + dy;
                if py >= height {
                    diff += mask.count_ones();
                    continue;
                }
                let mut value = 0u32;
                let mut len = 0;
                for x in min_x..(min_x + w as usize).min(width) {
                    value = (value << 1) | u32::from(green(x, py));
                    len += 1;
                }
                value <<= w - len;
                diff += (value ^ mask).count_ones();
            }
            if diff < best.1 {
                best = (digit, diff);
            }
        }
        if best.1 > 15 {
            return None;
        }
        digits.push(best.0);
    }
    Some(digits)
}

/// Each character's code point in hex, without padding, as the site's script writes it.
fn string_to_hex(s: &str) -> String {
    s.chars().map(|c| format!("{:x}", u32::from(c))).collect()
}

fn random_point() -> String {
    let x = 800 + getrandom::u32().unwrap_or(0) % 1120;
    let y = 600 + getrandom::u32().unwrap_or(0) % 480;
    format!("{x},{y}")
}

/// Chinese numerals for 1 to 99, as season names are written.
fn num_to_cn(n: i32) -> String {
    const D: [&str; 10] = ["", "一", "二", "三", "四", "五", "六", "七", "八", "九"];
    match n {
        1..=9 => D[n as usize].to_string(),
        10..=99 => {
            let tens = if n / 10 == 1 { "十".to_string() } else { format!("{}十", D[(n / 10) as usize]) };
            format!("{tens}{}", D[(n % 10) as usize])
        }
        _ => n.to_string(),
    }
}

/// The Latin part of a subtitle's name, without the Chinese around it.
fn extract_name(name: &str) -> String {
    let (stem, suffix) = match name.rfind('.') {
        Some(i) if i > 0 && !name[i..].contains(['/', '\\']) => (&name[..i], &name[i..]),
        _ => (name, ""),
    };
    let chars: Vec<char> = stem.chars().collect();
    let is_cjk = |c: char| ('\u{4e00}'..='\u{9fff}').contains(&c);
    let latin: Vec<usize> =
        chars.iter().enumerate().filter(|(_, c)| c.is_ascii_alphabetic()).map(|(i, _)| i).collect();
    let cjk: Vec<usize> = chars.iter().enumerate().filter(|(_, c)| is_cjk(**c)).map(|(i, _)| i).collect();
    let (Some(&first_latin), Some(&last_latin)) = (latin.first(), latin.last()) else { return String::new() };
    let first_cjk = cjk.first().map_or(-1, |i| *i as i64);
    let last_cjk = cjk.last().map_or(-1, |i| *i as i64);
    let picked: String = if last_cjk < first_latin as i64 {
        chars[first_latin..].iter().collect()
    } else if (last_latin as i64) < first_cjk {
        chars[..first_cjk as usize].iter().collect()
    } else {
        let (mut best, mut end) = ((0usize, 1usize), 0usize);
        while end < chars.len() {
            while end < chars.len() && !latin.contains(&end) {
                end += 1;
            }
            if end == chars.len() {
                break;
            }
            let start = end;
            while end < chars.len() && !cjk.contains(&end) {
                end += 1;
            }
            if end - start > best.1 - best.0 {
                best = (start, end);
            }
            end += 1;
        }
        chars[best.0..best.1.min(chars.len())].iter().collect()
    };
    format!("{}{suffix}", picked.trim())
}

/// The Chinese variants a file name says it holds (`chs`, `cht`), from its own name up.
fn variant_labels(name: &str) -> Vec<&'static str> {
    const SIMPLIFIED: &[&str] =
        &["chs", "chn", "zh-cn", "zh-sg", "zh-hans", "gb", "gb2312", "gbk", "gb18030"];
    const TRADITIONAL: &[&str] = &["cht", "twn", "zh-tw", "zh-hk", "zh-mo", "zh-hant", "big5"];
    for part in name.replace('\\', "/").to_lowercase().rsplit('/') {
        // `zh_cn` and `zh.cn` are the same mark as `zh-cn`.
        let dashed = part.replace(['_', '.'], "-");
        let marked = |words: &[&str]| words.iter().any(|w| stands_alone(&dashed, w));
        // One character alone is a mark only between separators: 繁花 is a title.
        let sign = |signs: &[&str]| part.split(|c: char| !c.is_alphanumeric()).any(|w| signs.contains(&w));
        let mut labels = Vec::new();
        if marked(SIMPLIFIED)
            || sign(&["简", "簡"])
            || ["简体", "簡體", "简中", "簡中", "简英", "簡英", "简日", "簡日"]
                .iter()
                .any(|m| part.contains(m))
        {
            labels.push("chs");
        }
        if marked(TRADITIONAL)
            || sign(&["繁"])
            || ["繁体", "繁體", "繁中", "繁英", "繁日"].iter().any(|m| part.contains(m))
        {
            labels.push("cht");
        }
        if !labels.is_empty() {
            return labels;
        }
    }
    Vec::new()
}

/// The file of a Zimuku archive for the language asked for.
fn zimuku_pick(members: &[Member], code: &str, mixed: bool) -> Option<Vec<u8>> {
    let wanted = match code {
        "zh" => Some("chs"),
        "zt" => Some("cht"),
        _ => None,
    };
    let mut candidates: Vec<(u8, i32, &Member, Vec<&'static str>)> = Vec::new();
    for member in members {
        if base_name(&member.name).starts_with('.') || !is_subtitle(&member.name) {
            continue;
        }
        let lower = member.name.to_lowercase();
        let priority = u8::from(!lower.ends_with(".txt"));
        let mut score = 0;
        if lower.contains("简体") || lower.contains("chs") || lower.contains(".gb.") {
            score += 2;
        }
        if lower.contains("繁体") || lower.contains("cht") || lower.contains(".big5.") {
            score += 2;
        }
        if ["chs.eng", "chs&eng", "cht.eng", "cht&eng", "zh-en"].iter().any(|w| lower.contains(w)) {
            score += 2;
        }
        if ["中英", "简英", "繁英", "双语", "简体&英文", "繁体&英文"].iter().any(|w| lower.contains(w))
        {
            score += 4;
        }
        let labels = if wanted.is_some() { variant_labels(&member.name) } else { Vec::new() };
        candidates.push((priority, score, member, labels));
    }
    if let Some(w) = wanted
        && (mixed || candidates.iter().any(|c| !c.3.is_empty()))
    {
        candidates.retain(|c| c.3 == [w]);
    }
    candidates.sort_by_key(|c| std::cmp::Reverse((c.0, c.1)));
    let language = Language::from_code2(code);
    candidates.into_iter().map(|c| c.2).find(|m| readable(&m.data, language.as_ref())).map(|m| m.data.clone())
}

/// The failure an error status from Zimuku is.
fn answered(cx: &Cx, status: u16) -> ProviderError {
    let kind = match status {
        429 => ProviderErrorKind::TooManyRequests,
        401 => ProviderErrorKind::Authentication,
        403 => ProviderErrorKind::Forbidden,
        400..=499 => ProviderErrorKind::Other,
        _ => ProviderErrorKind::ServiceUnavailable,
    };
    cx.err(kind, format!("Zimuku answered HTTP {status}"))
}

/// What a yunsuo-guarded page answered.
struct Page {
    url: String,
    body: Vec<u8>,
    disposition: String,
}

impl Page {
    fn text(&self) -> String {
        String::from_utf8_lossy(&self.body).into_owned()
    }
}

impl Zimuku {
    async fn jar(&self, cx: &Cx) -> Vec<(String, String)> {
        cx.recall("jar")
            .await
            .unwrap_or_default()
            .split("; ")
            .filter_map(|p| p.split_once('='))
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    async fn keep(&self, cx: &Cx, cookies: Vec<(String, String)>) {
        if cookies.is_empty() {
            return;
        }
        let mut jar = self.jar(cx).await;
        for (k, v) in cookies {
            jar.retain(|(name, _)| *name != k);
            jar.push((k, v));
        }
        cx.remember("jar", jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; ")).await;
    }

    async fn req(&self, cx: &Cx, url: &str, referer: Option<&str>, timeout: Duration) -> PResult<Req> {
        let mut req = cx.get(url)?.browser().timeout(timeout);
        if let Some(r) = referer {
            req = req.header("Referer", r);
        }
        let jar = cx.recall("jar").await.unwrap_or_default();
        Ok(req.cookies(&jar))
    }

    /// Reads one hop at a time so every cookie the guard sets is kept.
    async fn fetch_once(
        &self,
        cx: &Cx,
        url: &str,
        referer: Option<&str>,
        timeout: Duration,
    ) -> PResult<(u16, Page)> {
        let mut url = url.to_string();
        let mut referer = referer.map(str::to_string);
        for _ in 0..10 {
            let response = cx
                .send_any(self.req(cx, &url, referer.as_deref(), timeout).await?.without_redirects())
                .await?;
            self.keep(cx, set_cookies(&response)).await;
            let status = response.status();
            let location =
                response.headers().get("location").and_then(|v| v.to_str().ok()).map(str::to_string);
            if status.is_redirection()
                && let Some(next) = location.and_then(|l| url::Url::parse(&url).ok()?.join(&l).ok())
            {
                referer = Some(url.clone());
                url = next.to_string();
                continue;
            }
            let disposition = response
                .headers()
                .get("content-disposition")
                .and_then(|v| v.to_str().ok())
                .unwrap_or_default()
                .to_lowercase();
            let body = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
            return Ok((status.as_u16(), Page { url, body, disposition }));
        }
        Err(cx.err(ProviderErrorKind::Other, "too many redirects"))
    }

    /// Gets a page past the yunsuo challenge. Only a page the site answered with success is
    /// given back: an error page holds no rows and would read as a search that found nothing.
    async fn fetch(&self, cx: &Cx, url: &str, referer: Option<&str>, timeout: Duration) -> PResult<Page> {
        let location = re(r#"self\.location = "(.*)" \+ stringToHex\("#);
        let image = re(r#"<img.*?src="data:image/bmp;base64,(.*?)".*?>"#);
        let mut external_tried = false;
        let mut paid_pending = false;
        // A 404 with no challenge on it, on the last try.
        let mut missing = false;
        for _ in 0..YUNSUO_RETRIES {
            let (status, page) = self.fetch_once(cx, url, referer, timeout).await?;
            let body = page.text();
            missing = status == 404 && !location.is_match(&body) && !image.is_match(&body);
            if status == 404 {
                if paid_pending {
                    cx.remember(
                        "captcha_cooldown",
                        (std::time::SystemTime::now()
                            .duration_since(std::time::UNIX_EPOCH)
                            .map(|d| d.as_secs())
                            .unwrap_or(0)
                            + 15 * 60)
                            .to_string(),
                    )
                    .await;
                    paid_pending = false;
                }
                let code = match image
                    .captures(&body)
                    .and_then(|c| base64::engine::general_purpose::STANDARD.decode(c[1].trim()).ok())
                {
                    Some(picture) => match solve_bmp_captcha(&picture) {
                        Some(digits) => digits,
                        None if !external_tried && captcha::configured(cx) => {
                            external_tried = true;
                            match captcha::solve(cx, Puzzle::Image(&picture)).await? {
                                Some(answer) => {
                                    paid_pending = true;
                                    answer
                                }
                                None => random_point(),
                            }
                        }
                        None => random_point(),
                    },
                    None => random_point(),
                };
                self.keep(cx, vec![("srcurl".into(), string_to_hex(&page.url))]).await;
                if let Some(path) = super::util::captured(&location, &body) {
                    let verify = url::Url::parse(ZIMUKU)
                        .and_then(|b| b.join(&format!("{path}{}", string_to_hex(&code))))
                        .map_err(|e| cx.parse_error(e))?;
                    let response = cx
                        .send_any(
                            self.req(cx, verify.as_str(), Some(&page.url), Duration::from_secs(30))
                                .await?
                                .without_redirects(),
                        )
                        .await?;
                    self.keep(cx, set_cookies(&response)).await;
                }
                continue;
            }
            if !location.is_match(&body) {
                return if (200..300).contains(&status) { Ok(page) } else { Err(answered(cx, status)) };
            }
        }
        Err(if missing {
            answered(cx, 404)
        } else {
            cx.err(ProviderErrorKind::Other, "Zimuku's challenge was not passed")
        })
    }

    fn absolute(base: &str, href: &str) -> Option<String> {
        if let Some(rest) = href.strip_prefix("//") {
            return Some(format!("https://{rest}"));
        }
        url::Url::parse(base).ok()?.join(href).ok().map(|u| u.to_string())
    }

    async fn episode_page(
        &self,
        cx: &Cx,
        video: &Video,
        link: &str,
        year: Option<i32>,
        languages: &[SubLang],
    ) -> PResult<Vec<Found>> {
        let page = self.fetch(cx, link, None, Duration::from_secs(30)).await?;
        let body = page.text();
        let html = parse_html(&body);
        let Some(tbody) = doc_first(&html, "tbody") else { return Ok(Vec::new()) };
        let mut out = Vec::new();
        for row in all(tbody, "tr") {
            let Some(a) = first(row, "a") else { continue };
            if first(row, "span.label-info").is_some_and(|s| text(s).to_uppercase() == "SUP") {
                continue;
            }
            let title = text(a);
            let lower = title.to_lowercase();
            if re(r"(?i)\.sup(?:\.|$|\s)").is_match(&title)
                && ![".srt", ".ass", ".ssa"].iter().any(|e| lower.contains(e))
            {
                continue;
            }
            let name = extract_name(&title);
            let name = name.rsplit_once('.').map(|(s, _)| s.to_string()).unwrap_or(name);
            let Some(lang_td) = first(row, "td.tac.lang") else { continue };
            let flags: Vec<String> = all(lang_td, "img").into_iter().filter_map(|i| attr(i, "src")).collect();
            let china = flags.iter().any(|s| s.contains("china") || s.contains("jollyroger"));
            let hongkong = flags.iter().any(|s| s.contains("hongkong"));
            let english = flags.iter().any(|s| s.contains("uk") || s.contains("en"));
            let Some(sub_page) = attr(a, "href").and_then(|h| Self::absolute(ZIMUKU, &h)) else { continue };
            for code in variants(china, hongkong, english) {
                let Some(language) = Language::from_code2(code) else { continue };
                let Some(lang) = super::util::asked_as(languages, &language, false, false) else { continue };
                let data = json!({ "page": sub_page, "referer": link, "language": code, "mixed": china && hongkong });
                out.push(found(
                    "zimuku",
                    format!("{sub_page}#{code}"),
                    lang,
                    &name,
                    &sub_page,
                    &matches_of(video, &name, year),
                    data,
                ));
            }
        }
        Ok(out)
    }

    async fn query(
        &self,
        cx: &Cx,
        video: &Video,
        keyword: &str,
        languages: &[SubLang],
    ) -> PResult<Vec<Found>> {
        let mut term = keyword.to_string();
        // Specials are not listed as a season of their own: they are searched like a film.
        let numbered = video.season.filter(|s| video.is_episode() && *s > 0);
        if let Some(s) = numbered {
            term.push_str(&format!(".S{s:02}"));
        } else if let Some(y) = video.year {
            term.push_str(&format!(" {y:4}"));
        }
        let mut search = url::Url::parse(&format!("{ZIMUKU}/search")).map_err(|e| cx.parse_error(e))?;
        search.query_pairs_mut().append_pair("q", &term);
        let mut page = self.fetch(cx, search.as_str(), None, Duration::from_secs(30)).await?;
        let hops = re(r"url\s*=\s*'([^']*)'\s*\+\s*url");
        for _ in 0..5 {
            let body = page.text();
            let mut parts: Vec<String> = hops.captures_iter(&body).map(|c| c[1].to_string()).collect();
            if parts.is_empty() {
                break;
            }
            parts.reverse();
            let Some(next) = Self::absolute(ZIMUKU, &parts.concat()) else { break };
            page = self.fetch(cx, &next, None, Duration::from_secs(30)).await?;
        }
        let body = page.text();
        let items: Vec<(String, String)> = {
            let html = parse_html(&body);
            doc_all(&html, "div.item")
                .into_iter()
                .filter_map(|item| {
                    first(item, "p.tt.clearfix a").map(|a| (text(a), attr(a, "href").unwrap_or_default()))
                })
                .collect()
        };
        let mut out = Vec::new();
        for (title, href) in items {
            let mut year = video.year;
            if let Some(season) = numbered {
                if let Some(y) =
                    super::util::captured(&re(r"(\d{4})"), &title).and_then(|y| y.parse::<i32>().ok())
                {
                    year = Some(y - season + 1);
                }
                let named = super::util::captured(&re(r"第(.*)季"), &title)
                    .map(|s| s.trim().to_string())
                    .unwrap_or_else(|| "一".to_string());
                if named != num_to_cn(season) {
                    continue;
                }
            }
            let Some(link) = Self::absolute(ZIMUKU, &href) else { continue };
            out.extend(self.episode_page(cx, video, &link, year, languages).await?);
        }
        Ok(out)
    }
}

#[async_trait::async_trait]
impl Provider for Zimuku {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("zimuku", "Zimuku", ZIMUKU)
            .describe("Chinese Subtitles Provider. Anti-captcha required")
            .languages(&["zh", "zt", "en"])
            .kinds(BOTH)
            .read_posts(captcha::SOLVER_POSTS)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut out = Vec::new();
        for title in video.titles() {
            out.extend(self.query(cx, video, &title, languages).await?);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let sub_page = found.data_str("page");
        let page =
            self.fetch(cx, &sub_page, Some(&found.data_str("referer")), Duration::from_secs(30)).await?;
        let down1 = {
            let body = page.text();
            let html = parse_html(&body);
            doc_first(&html, "a#down1").and_then(|a| attr(a, "href"))
        };
        let Some(down_page) = down1.and_then(|h| Self::absolute(&sub_page, &h)) else {
            return Err(cx.err(ProviderErrorKind::Other, "the subtitle page has no download link"));
        };
        let page = self.fetch(cx, &down_page, Some(&sub_page), Duration::from_secs(30)).await?;
        let link = {
            let body = page.text();
            let html = parse_html(&body);
            doc_first(&html, "a[rel=\"nofollow\"]").and_then(|a| attr(a, "href"))
        };
        let Some(link) = link.and_then(|h| Self::absolute(&down_page, &h)) else {
            return Err(cx.err(ProviderErrorKind::Other, "the download page has no file link"));
        };
        let file = self.fetch(cx, &link, Some(&down_page), Duration::from_secs(30)).await?;
        if file.body.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "Zimuku sent an empty file"));
        }
        let code = found.data_str("language");
        if archive::kind(&file.body).is_some() {
            let members = archive::chinese_members(&file.body)
                .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
            let mixed = found.data.get("mixed").and_then(Value::as_bool).unwrap_or(false);
            return zimuku_pick(&members, &code, mixed).map(fix_line_ending).ok_or_else(|| {
                cx.err(
                    ProviderErrorKind::SubtitleUnavailable,
                    "the archive holds no usable subtitle for the language",
                )
            });
        }
        if !SUBTITLE_EXTENSIONS.iter().any(|e| file.disposition.contains(e)) {
            if file.disposition.ends_with(".sup") || file.body.starts_with(b"PG") {
                return Err(cx.err(
                    ProviderErrorKind::SubtitleUnavailable,
                    "the subtitle is a picture-based SUP file",
                ));
            }
            return Err(cx.err(
                ProviderErrorKind::Other,
                format!("unknown subtitle file in the download: {}", file.disposition),
            ));
        }
        Ok(fix_line_ending(file.body))
    }
}
