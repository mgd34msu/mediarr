//! What many providers share: reading HTML, comparing titles, guessing matches from release
//! names.

use std::sync::LazyLock;

use mediarr_releases::ReleaseKind;
use scraper::{ElementRef, Html, Selector};

use crate::language::{Language, SubLang};
use crate::score::{Matches, guess_matches};
use crate::video::{Guess, Video, sanitize, sanitize_release_group};

/// A CSS selector known to be valid.
pub fn sel(selector: &str) -> Selector {
    Selector::parse(selector).unwrap_or_else(|e| panic!("invalid selector {selector:?}: {e}"))
}

pub fn parse_html(text: &str) -> Html {
    Html::parse_document(text)
}

/// The text of an element, its whitespace collapsed.
pub fn text(el: ElementRef<'_>) -> String {
    collapse(&el.text().collect::<Vec<_>>().join(" "))
}

pub fn collapse(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn attr(el: ElementRef<'_>, name: &str) -> Option<String> {
    el.value().attr(name).map(|v| v.trim().to_string())
}

/// The first element matching the selector under `el`.
pub fn first<'a>(el: ElementRef<'a>, selector: &str) -> Option<ElementRef<'a>> {
    el.select(&sel(selector)).next()
}

pub fn all<'a>(el: ElementRef<'a>, selector: &str) -> Vec<ElementRef<'a>> {
    el.select(&sel(selector)).collect()
}

pub fn doc_first<'a>(doc: &'a Html, selector: &str) -> Option<ElementRef<'a>> {
    doc.select(&sel(selector)).next()
}

pub fn doc_all<'a>(doc: &'a Html, selector: &str) -> Vec<ElementRef<'a>> {
    doc.select(&sel(selector)).collect()
}

/// A link made absolute against the page it was found on.
pub fn absolute(base: &str, href: &str) -> String {
    match url::Url::parse(base).and_then(|b| b.join(href)) {
        Ok(url) => url.to_string(),
        Err(_) => href.to_string(),
    }
}

/// Encodes a value for a URL path or query.
pub fn encode(text: &str) -> String {
    url::form_urlencoded::byte_serialize(text.as_bytes()).collect()
}

/// A title reduced to what tells titles apart: lower case, letters and digits only.
pub fn simple(text: &str) -> String {
    sanitize(text).replace(' ', "")
}

/// Whether a provider's title is one of the video's titles.
pub fn same_title(video: &Video, title: &str) -> bool {
    let wanted = simple(title);
    !wanted.is_empty() && video.titles().iter().any(|t| simple(t) == wanted)
}

/// The kind of release name a video has.
pub fn release_kind(video: &Video) -> ReleaseKind {
    if video.is_movie() { ReleaseKind::Movie } else { ReleaseKind::Episode }
}

/// The matches all of a subtitle's release names together give (Bazarr's `update_matches`).
pub fn release_matches(video: &Video, releases: &[String]) -> Matches {
    let kind = release_kind(video);
    let mut matches = Matches::new();
    let group = video.release_group.as_deref().map(sanitize_release_group).filter(|g| !g.is_empty());
    for release in releases {
        for part in release.split('\n').map(str::trim).filter(|p| !p.is_empty()) {
            let sanitized = sanitize_release_group(part);
            matches.extend(guess_matches(video, &Guess::parse(kind, part), false));
            if let Some(group) = &group
                && !matches.contains("release_group")
                && regex::Regex::new(&format!(r"\b({})\b", regex::escape(group)))
                    .map(|r| r.is_match(&sanitized))
                    .unwrap_or(false)
            {
                matches.insert("release_group".into());
            }
        }
    }
    matches
}

/// Matches a provider gives by the ids it searched with.
pub fn id_matches(video: &Video, imdb: bool, tvdb: bool) -> Vec<&'static str> {
    let mut out = Vec::new();
    if imdb {
        out.push(if video.is_movie() { "imdb_id" } else { "series_imdb_id" });
    }
    if tvdb && video.is_episode() {
        out.push("series_tvdb_id");
    }
    out
}

/// The season and episode numbers in a text like `S01E02`, `1x02`.
pub fn season_episode(text: &str) -> Option<(i32, i32)> {
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)s(\d{1,3})[ ._-]*e(\d{1,4})|\b(\d{1,2})x(\d{1,3})\b")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    let caps = RE.captures(text)?;
    let season = caps.get(1).or(caps.get(3))?.as_str().parse().ok()?;
    let episode = caps.get(2).or(caps.get(4))?.as_str().parse().ok()?;
    Some((season, episode))
}

/// The first four-digit year in a text.
pub fn year_in(text: &str) -> Option<i32> {
    static RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"\b(19\d{2}|20\d{2})\b").unwrap_or_else(|e| panic!("{e}")));
    RE.captures(text).and_then(|c| c.get(1)).and_then(|m| m.as_str().parse().ok())
}

/// Matches on the series, season and episode, when the provider's ones are the video's.
pub fn episode_matches(
    video: &Video,
    series: Option<&str>,
    season: Option<i32>,
    episode: Option<i32>,
) -> Vec<&'static str> {
    let mut out = Vec::new();
    if video.is_episode() {
        if series.is_some_and(|s| same_title(video, s)) {
            out.push("series");
        }
        if season.is_some() && season == video.season {
            out.push("season");
        }
        if episode.is_some() && episode == video.episode {
            out.push("episode");
        }
    }
    out
}

/// Matches on the film's title and year.
pub fn movie_matches(video: &Video, title: Option<&str>, year: Option<i32>) -> Vec<&'static str> {
    let mut out = Vec::new();
    if title.is_some_and(|t| same_title(video, t)) {
        out.push(if video.is_movie() { "title" } else { "series" });
    }
    if year.is_some() && year == video.year {
        out.push("year");
    }
    out
}

/// The IMDb id with its `tt`, zero-padded to seven digits.
pub fn imdb_tt(number: u64) -> String {
    format!("tt{number:07}")
}

/// A value from a JSON object as text, whatever its type.
pub fn jstr(value: &serde_json::Value, key: &str) -> String {
    match value.get(key) {
        Some(serde_json::Value::String(s)) => s.clone(),
        Some(serde_json::Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    }
}

pub fn jint(value: &serde_json::Value, key: &str) -> Option<i64> {
    match value.get(key) {
        Some(serde_json::Value::Number(n)) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Some(serde_json::Value::String(s)) => s.trim().parse().ok(),
        _ => None,
    }
}

pub fn jbool(value: &serde_json::Value, key: &str) -> bool {
    match value.get(key) {
        Some(serde_json::Value::Bool(b)) => *b,
        Some(serde_json::Value::Number(n)) => n.as_i64().unwrap_or(0) != 0,
        Some(serde_json::Value::String(s)) => matches!(s.to_lowercase().as_str(), "true" | "1" | "yes"),
        _ => false,
    }
}

/// The items of a JSON array under a key.
pub fn jarr<'a>(value: &'a serde_json::Value, key: &str) -> &'a [serde_json::Value] {
    value.get(key).and_then(|v| v.as_array()).map(Vec::as_slice).unwrap_or(&[])
}

/// The number in a text such as `12 downloads`.
pub fn number_in(text: &str) -> Option<i64> {
    let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
    digits.parse().ok()
}

/// Whether a release name or comment says the subtitle is for the hearing impaired.
pub fn says_hi(text: &str) -> bool {
    static RE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)\b(hi|sdh|cc|hearing[ ._-]?impaired|closed[ ._-]?captions?)\b")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    RE.is_match(text)
}

/// Whether a release name or comment says the subtitle is forced.
pub fn says_forced(text: &str) -> bool {
    static RE: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)\b(forced|foreign)\b").unwrap_or_else(|e| panic!("{e}")));
    RE.is_match(text)
}

/// The query a name search uses: title, and the season and episode for an episode.
pub fn name_query(video: &Video) -> String {
    match (video.is_episode(), video.season, video.episode) {
        (true, Some(s), Some(e)) => format!("{} S{s:02}E{e:02}", video.title),
        _ => match video.year {
            Some(y) => format!("{} {y}", video.title),
            None => video.title.clone(),
        },
    }
}

/// The language to give a find on a site that does not say which of its subtitles are forced
/// or for the hearing impaired: the plain one with this two-letter code. Nothing when only a
/// forced or hearing-impaired variant is asked for, as such a site cannot answer that.
pub fn asked(languages: &[SubLang], code2: &str) -> Option<SubLang> {
    languages.iter().find(|l| l.language.code2 == code2 && !l.forced && !l.hi).copied()
}

/// The asked-for language matching this one, with the marks the provider gave it when they
/// were asked for, else the plain one.
pub fn asked_as(languages: &[SubLang], language: &Language, forced: bool, hi: bool) -> Option<SubLang> {
    languages
        .iter()
        .find(|l| l.language.code2 == language.code2 && l.forced == forced && l.hi == hi)
        .copied()
        .or_else(|| {
            let other = languages.iter().find(|l| l.language.code2 == language.code2)?;
            Some(SubLang::new(other.language, forced, hi))
        })
}

/// The languages asked for, each once, whatever their marks.
pub fn asked_languages(languages: &[SubLang]) -> Vec<Language> {
    let mut out: Vec<Language> = Vec::new();
    for l in languages {
        if !out.iter().any(|o| o.code2 == l.language.code2) {
            out.push(l.language);
        }
    }
    out
}

/// The OpenSubtitles three-letter code of a language (`pob` for Brazilian Portuguese).
pub fn opensubtitles_code(language: &Language) -> &'static str {
    match language.code2 {
        "pb" => "pob",
        "zt" => "zht",
        "ea" => "spl",
        _ => language.code3b,
    }
}

/// The language an OpenSubtitles three-letter code names.
pub fn from_opensubtitles_code(code: &str) -> Option<Language> {
    match code.to_lowercase().as_str() {
        "pob" | "pb" => Language::from_code2("pb"),
        "zht" | "zh-tw" => Language::from_code2("zt"),
        "spl" | "spn" | "ea" => Language::from_code2("ea"),
        "scc" => Language::from_code2("sr"),
        other => Language::from_code3(other).or_else(|| Language::parse(other)),
    }
}

/// Integers in a text like `1-12` or `PAKET`: the range it covers.
pub fn episode_range(text: &str) -> Option<(i32, i32)> {
    let (a, b) = text.split_once('-')?;
    Some((a.trim().parse().ok()?, b.trim().parse().ok()?))
}

/// Line endings made `\n`, as subliminal's `fix_line_ending`. Text in UTF-16, known by its zero
/// bytes, stays as it is: a 0x0D byte is also half of other characters there, such as 不.
pub fn fix_line_ending(bytes: Vec<u8>) -> Vec<u8> {
    if !bytes.contains(&b'\r') || bytes.contains(&0) {
        return bytes;
    }
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'\r' {
            out.push(b'\n');
            if bytes.get(i + 1) == Some(&b'\n') {
                i += 1;
            }
        } else {
            out.push(bytes[i]);
        }
        i += 1;
    }
    out
}

/// The `Cookie` header value a user pasted, its separators made `; `.
pub fn cookie_header(text: &str) -> String {
    text.split(';').map(str::trim).filter(|p| p.contains('=')).collect::<Vec<_>>().join("; ")
}

/// The first number captured by a regular expression.
pub fn captured(re: &regex::Regex, text: &str) -> Option<String> {
    re.captures(text).and_then(|c| c.get(1)).map(|m| m.as_str().to_string())
}

/// A regular expression known to be valid.
pub fn re(pattern: &str) -> regex::Regex {
    regex::Regex::new(pattern).unwrap_or_else(|e| panic!("invalid regex {pattern:?}: {e}"))
}

/// Whether the bytes are an xz stream.
pub fn is_xz(bytes: &[u8]) -> bool {
    bytes.starts_with(b"\xFD\x37\x7A\x58\x5A\x00")
}

/// The bytes of an xz stream, unpacked.
pub fn unxz(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut lzma_rust2::XzReader::new(bytes, true), &mut out)
        .map_err(|e| format!("the xz stream could not be unpacked: {e}"))?;
    Ok(out)
}

/// The share of `candidate`'s words that are also in `reference`.
pub fn name_overlap(candidate: &str, reference: &str) -> f64 {
    let split =
        |t: &str| -> std::collections::HashSet<String> { re(r"\W+").split(t).map(str::to_string).collect() };
    let (a, b) = (split(candidate), split(reference));
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    a.intersection(&b).count() as f64 / a.len() as f64
}

/// The value of a cookie a response sets.
pub fn set_cookie(response: &mediarr_http::Response, name: &str) -> Option<String> {
    response.headers().get_all("set-cookie").iter().filter_map(|v| v.to_str().ok()).find_map(|v| {
        let pair = v.split(';').next()?;
        let (k, value) = pair.split_once('=')?;
        (k.trim() == name).then(|| value.trim().to_string())
    })
}

/// Every cookie a response sets, by name.
pub fn set_cookies(response: &mediarr_http::Response) -> Vec<(String, String)> {
    response
        .headers()
        .get_all("set-cookie")
        .iter()
        .filter_map(|v| v.to_str().ok())
        .filter_map(|v| {
            let (k, value) = v.split(';').next()?.split_once('=')?;
            Some((k.trim().to_string(), value.trim().to_string()))
        })
        .collect()
}

/// Whether two frame rates are the same, NTSC's 1000/1001 included.
pub fn framerate_equal(a: f64, b: f64) -> bool {
    if a <= 0.0 || b <= 0.0 {
        return false;
    }
    let (hi, lo) = if a > b { (a, b) } else { (b, a) };
    (hi - lo).abs() < 0.01 || (hi / lo - 1.001).abs() < 0.0005
}
