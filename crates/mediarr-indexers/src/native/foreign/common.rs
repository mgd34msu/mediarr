//! What the trackers of this group share: their pages read with the engine's selectors (which
//! understand `:contains()` as AngleSharp does), category tables, the username and password
//! settings, cookies, the title clean-up of the Russian and Ukrainian trackers, and the pages a
//! parser fetches on its own while it reads a search answer.

use std::sync::LazyLock;
use std::time::Duration;

use regex::Regex;
use serde_json::json;

use crate::cardigann::dom::{Dom, Kind, NodeId};
use crate::cardigann::is_torrent;
use crate::cardigann::selector;
use crate::categories::{self, Category, CategoryMap};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{IndexerError, IndexerInfo, Session};
use crate::model::{Capabilities, Privacy, Protocol, SearchParam};
use crate::native::{NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

/// Newznab standard category ids, by the names Prowlarr gives them.
pub(super) mod cat {
    pub const CONSOLE: u32 = 1000;
    pub const CONSOLE_NDS: u32 = 1010;
    pub const CONSOLE_PSP: u32 = 1020;
    pub const CONSOLE_WII: u32 = 1030;
    pub const CONSOLE_XBOX: u32 = 1040;
    pub const CONSOLE_XBOX360: u32 = 1050;
    pub const CONSOLE_PS3: u32 = 1080;
    pub const CONSOLE_OTHER: u32 = 1090;
    pub const CONSOLE_PS_VITA: u32 = 1120;
    pub const CONSOLE_PS4: u32 = 1180;
    pub const MOVIES: u32 = 2000;
    pub const MOVIES_FOREIGN: u32 = 2010;
    pub const MOVIES_OTHER: u32 = 2020;
    pub const MOVIES_HD: u32 = 2040;
    pub const MOVIES_UHD: u32 = 2045;
    pub const MOVIES_BLURAY: u32 = 2050;
    pub const MOVIES_3D: u32 = 2060;
    pub const MOVIES_DVD: u32 = 2070;
    pub const AUDIO: u32 = 3000;
    pub const AUDIO_MP3: u32 = 3010;
    pub const AUDIO_VIDEO: u32 = 3020;
    pub const AUDIO_AUDIOBOOK: u32 = 3030;
    pub const AUDIO_LOSSLESS: u32 = 3040;
    pub const AUDIO_OTHER: u32 = 3050;
    pub const PC: u32 = 4000;
    pub const PC_MAC: u32 = 4030;
    pub const PC_MOBILE_OTHER: u32 = 4040;
    pub const PC_GAMES: u32 = 4050;
    pub const PC_MOBILE_IOS: u32 = 4060;
    pub const PC_MOBILE_ANDROID: u32 = 4070;
    pub const TV: u32 = 5000;
    pub const TV_FOREIGN: u32 = 5020;
    pub const TV_SD: u32 = 5030;
    pub const TV_HD: u32 = 5040;
    pub const TV_UHD: u32 = 5045;
    pub const TV_OTHER: u32 = 5050;
    pub const TV_SPORT: u32 = 5060;
    pub const TV_ANIME: u32 = 5070;
    pub const TV_DOCUMENTARY: u32 = 5080;
    pub const ADULT: u32 = 6000;
    pub const ADULT_DVD: u32 = 6010;
    pub const ADULT_PACK: u32 = 6050;
    pub const ADULT_IMAGESET: u32 = 6060;
    pub const ADULT_OTHER: u32 = 6070;
    pub const BOOKS: u32 = 7000;
    pub const BOOKS_MAGS: u32 = 7010;
    pub const BOOKS_EBOOK: u32 = 7020;
    pub const BOOKS_COMICS: u32 = 7030;
    pub const BOOKS_TECHNICAL: u32 = 7040;
    pub const BOOKS_OTHER: u32 = 7050;
    pub const OTHER: u32 = 8000;
    pub const OTHER_MISC: u32 = 8010;
}

/// `HttpAccept.Html`.
pub(super) const ACCEPT_HTML: &str = "text/html";
/// `HttpAccept.Json`.
pub(super) const ACCEPT_JSON: &str = "application/json";

/// A regular expression written in the source.
pub(super) fn regex(pattern: &str) -> Regex {
    Regex::new(pattern).unwrap_or_else(|e| panic!("{e}"))
}

/// A standard category by id.
pub(super) fn standard(id: u32) -> Category {
    categories::standard(id).unwrap_or_else(|| Category::new(id, ""))
}

/// A category table: tracker id, standard category and the tracker's own name.
pub(super) fn category_map<K: std::fmt::Display>(table: &[(K, u32, &str)]) -> CategoryMap {
    let mut map = CategoryMap::new();
    for (tracker, id, desc) in table {
        map.add(&tracker.to_string(), standard(*id), Some(desc));
    }
    map
}

/// The search parameters of each search type.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Params {
    pub tv: &'static [SearchParam],
    pub movie: &'static [SearchParam],
    pub music: &'static [SearchParam],
    pub book: &'static [SearchParam],
    pub raw_search: bool,
}

/// How a tracker presents itself.
#[derive(Debug, Clone, Copy)]
pub(super) struct Meta {
    pub name: &'static str,
    pub description: &'static str,
    pub language: &'static str,
    pub privacy: Privacy,
    pub links: &'static [&'static str],
}

/// The description of a torrent tracker, with Prowlarr's default limits (100).
pub(super) fn torrent_info(meta: Meta, params: Params, categories: CategoryMap) -> IndexerInfo {
    let capabilities = Capabilities {
        limits_max: Some(100),
        limits_default: Some(100),
        search: vec![SearchParam::Q],
        tv_search: params.tv.to_vec(),
        movie_search: params.movie.to_vec(),
        music_search: params.music.to_vec(),
        book_search: params.book.to_vec(),
        supports_raw_search: params.raw_search,
        categories: categories.tree(false),
    };
    IndexerInfo {
        name: meta.name.into(),
        description: meta.description.into(),
        language: meta.language.into(),
        protocol: Protocol::Torrent,
        privacy: meta.privacy,
        links: meta.links.iter().map(|l| (*l).to_string()).collect(),
        legacy_links: Vec::new(),
        capabilities,
        categories,
        supports_rss: true,
        supports_search: true,
        supports_pagination: false,
        supports_redirect: false,
    }
}

/// The username and password every logged-in tracker of the group asks for.
pub(super) fn credential_fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("username", "Username", "textbox", json!("")).help("Site Username").secret(),
        SchemaField::new("password", "Password", "password", json!("")).help("Site Password").secret(),
    ]
}

/// A checkbox setting.
pub(super) fn checkbox(name: &str, label: &str, default: bool, help: Option<&str>) -> SchemaField {
    let field = SchemaField::new(name, label, "checkbox", json!(default));
    match help {
        Some(h) => field.help(h),
        None => field,
    }
}

/// Both credentials must be given.
pub(super) fn validate_credentials(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("username", "Username"), ("password", "Password")])
}

/// `SanitizedTvSearchString`: the sanitized term and the season and episode.
pub(super) fn tv_search_string(query: &SearchQuery) -> String {
    format!("{} {}", query.sanitized_term(), query.episode_search_string()).trim().to_string()
}

/// The term a search sends: `SanitizedTvSearchString` for TV, `SanitizedSearchTerm` otherwise.
pub(super) fn search_string(query: &SearchQuery) -> String {
    if query.kind == SearchType::Tv { tv_search_string(query) } else { query.sanitized_term() }
}

/// `GetQueryString`: names as they are, values URL-encoded as UTF-8.
pub(super) fn query_string(pairs: &[(&str, String)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", crate::cardigann::template::url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// The value of an argument in a link's query string.
pub(super) fn query_argument(url: Option<&str>, argument: &str) -> Option<String> {
    crate::parse_util::query_argument(url?, argument)
}

/// The tracker categories of a link's category argument.
pub(super) fn categories_of(map: &CategoryMap, tracker: Option<&str>) -> Vec<Category> {
    tracker.map(|t| map.from_tracker(t)).unwrap_or_default()
}

/// Whether any category is TV or below it.
pub(super) fn is_tv(categories: &[Category]) -> bool {
    categories.iter().any(|c| categories::parent_of(c.id) == Some(cat::TV))
}

/// Whether any category is Movies or below it.
pub(super) fn is_movie(categories: &[Category]) -> bool {
    categories.iter().any(|c| categories::parent_of(c.id) == Some(cat::MOVIES))
}

/// A whole number as `CoerceInt` reads it, 0 when there is none.
pub(super) fn int(text: Option<&str>) -> i32 {
    text.and_then(crate::parse_util::coerce_int).unwrap_or(0)
}

/// `int.TryParse`: the trimmed text as a whole number, 0 when it is not one.
pub(super) fn try_int(text: Option<&str>) -> i32 {
    text.and_then(|t| t.trim().parse().ok()).unwrap_or(0)
}

// ---------------------------------------------------------------------------------------------
// Pages

/// A page and the selectors run on it.
#[derive(Debug, Clone)]
pub(super) struct Page {
    pub dom: Dom,
}

impl Page {
    pub fn parse(text: &str) -> Self {
        Self { dom: Dom::parse_html(text) }
    }

    pub fn root(&self) -> NodeId {
        self.dom.root()
    }

    /// The first element below `scope` that matches.
    pub fn find(&self, scope: NodeId, css: &str) -> Option<NodeId> {
        selector::query(&self.dom, scope, css).ok().flatten()
    }

    /// Every element below `scope` that matches.
    pub fn find_all(&self, scope: NodeId, css: &str) -> Vec<NodeId> {
        selector::query_all(&self.dom, scope, css).unwrap_or_default()
    }

    /// The text of a node and everything below it.
    pub fn text(&self, id: NodeId) -> String {
        self.dom.text(id)
    }

    /// The text of the first match.
    pub fn text_of(&self, scope: NodeId, css: &str) -> Option<String> {
        self.find(scope, css).map(|n| self.dom.text(n))
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<String> {
        self.dom.attr(id, name).map(str::to_string)
    }

    /// An attribute of the first match.
    pub fn attr_of(&self, scope: NodeId, css: &str, name: &str) -> Option<String> {
        self.find(scope, css).and_then(|n| self.attr(n, name))
    }

    /// The element children of a node.
    pub fn children(&self, id: NodeId) -> Vec<NodeId> {
        self.dom.element_children(id).collect()
    }

    /// The HTML inside an element.
    pub fn inner_html(&self, id: NodeId) -> String {
        self.dom.children(id).iter().map(|c| self.dom.outer_html(*c)).collect()
    }

    /// The text of the last child node, when it is text.
    pub fn last_text_child(&self, id: NodeId) -> Option<String> {
        let last = *self.dom.children(id).last()?;
        match self.dom.kind(last) {
            Kind::Text(t) => Some(t.clone()),
            _ => None,
        }
    }

    /// The text of the first child node, element or text.
    pub fn first_child_text(&self, id: NodeId) -> Option<String> {
        self.dom.children(id).first().map(|c| self.dom.text(*c))
    }
}

/// Whether an answer is a page (as opposed to a torrent file), so that its words say whether the
/// session is logged in.
pub(super) fn is_page(response: &HttpResponse) -> bool {
    if is_torrent(response) {
        return false;
    }
    if response.content_type().is_some_and(|c| {
        let c = c.to_ascii_lowercase();
        c.contains("html") || c.contains("json") || c.contains("xml") || c.starts_with("text/")
    }) {
        return true;
    }
    matches!(response.body.iter().find(|b| !b.is_ascii_whitespace()), Some(b'<' | b'{' | b'['))
}

/// Turns error answers of a page fetched on the side into the errors they are.
pub(super) fn check_status(response: &HttpResponse, url: &str) -> Result<(), IndexerError> {
    if response.status == 429 {
        let retry = response.header("retry-after").and_then(|v| v.trim().parse::<u64>().ok()).unwrap_or(3600);
        return Err(IndexerError::TooManyRequests { retry_after: Duration::from_secs(retry) });
    }
    if response.is_error() {
        return Err(IndexerError::Status {
            status: response.status,
            message: format!("HTTP Error - {}. {url}", response.status),
        });
    }
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// Cookies

/// `name=value` pairs of a `Cookie` header.
pub(super) fn parse_cookies(header: Option<&str>) -> Vec<(String, String)> {
    header
        .unwrap_or("")
        .split(';')
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_string(), v.trim().to_string()))
        })
        .collect()
}

/// Adds cookies to a jar, a newer value replacing an older one.
pub(super) fn merge_cookies(into: &mut Vec<(String, String)>, from: Vec<(String, String)>) {
    for (k, v) in from {
        into.retain(|(n, _)| *n != k);
        into.push((k, v));
    }
}

/// A jar as a `Cookie` header, `None` when it is empty.
pub(super) fn cookie_header(jar: &[(String, String)]) -> Option<String> {
    (!jar.is_empty()).then(|| jar.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
}

/// What a login leaves for the session: the cookies its answer set when that answer came
/// straight back, or none at all after redirects, so that the client's own jar (which kept the
/// cookies every hop set) is used rather than a partial set that would hide it.
pub(super) fn login_cookies(response: &HttpResponse) -> Option<Option<String>> {
    if response.redirected() { Some(None) } else { Some(cookie_header(&response.set_cookies())) }
}

// ---------------------------------------------------------------------------------------------
// Pages a search reads besides its own

/// Fetches a page of the site with the search's session (its cookies and timeout) and turns
/// error answers into the errors they are, as the upstream parsers do for release pages.
pub(super) async fn fetch_page(
    session: &Session,
    mut req: HttpRequest,
) -> Result<HttpResponse, IndexerError> {
    if req.timeout.is_none() {
        req.timeout = Some(session.timeout);
    }
    if req.cookies.is_none() {
        req.cookies = session.cookies.clone();
    }
    let response = session.http.send(&req).await?;
    check_status(&response, &req.url)?;
    Ok(response)
}

// ---------------------------------------------------------------------------------------------
// Titles

/// The bracketed tags of a title, as the balancing-group expressions of the trackers find them:
/// each opening bracket with its matching close, outermost first, left to right. Positions are
/// in characters.
pub(super) fn balanced_tags(text: &str, open: char, close: char) -> Vec<(usize, String)> {
    let chars: Vec<char> = text.chars().collect();
    let mut out = Vec::new();
    let mut i = 0;
    while i < chars.len() {
        if chars[i] == open {
            let mut depth = 0usize;
            let mut found = None;
            for (j, c) in chars.iter().enumerate().skip(i + 1) {
                if *c == open {
                    depth += 1;
                } else if *c == close {
                    if depth == 0 {
                        found = Some(j);
                        break;
                    }
                    depth -= 1;
                }
            }
            if let Some(j) = found {
                out.push((i, chars[i..=j].iter().collect()));
                i = j + 1;
                continue;
            }
        }
        i += 1;
    }
    out
}

const TAG_BRACKETS: [(char, char); 2] = [('(', ')'), ('[', ']')];

/// Moves every round and square bracketed tag of the title to its end.
pub(super) fn move_all_tags_to_end(input: &str) -> String {
    let mut output = input.to_string();
    for (open, close) in TAG_BRACKETS {
        for (_, tag) in balanced_tags(input, open, close) {
            output = format!("{} {tag}", output.replace(&tag, "")).trim().to_string();
        }
    }
    output.trim().to_string()
}

/// Moves the tags the title starts with to its end.
pub(super) fn move_first_tags_to_end(input: &str) -> String {
    let mut output = input.to_string();
    for (open, close) in TAG_BRACKETS {
        let mut expected = 0usize;
        for (index, tag) in balanced_tags(&output.clone(), open, close) {
            if index > expected {
                let chars: Vec<char> = output.chars().collect();
                let Some(between) = chars.get(expected..index) else { break };
                if between.iter().all(|c| c.is_whitespace()) {
                    expected = index;
                } else {
                    break;
                }
            }
            output = format!("{} {tag}", output.replacen(&tag, "", 1)).trim().to_string();
            expected += tag.chars().count();
        }
    }
    output.trim().to_string()
}

static STRIP_CYRILLIC: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(?i)(\([\x{0400}-\x{04FF}\W]+\))|(^[\x{0400}-\x{04FF}\W\d]+/ )|([\x{0400}-\x{04FF} \-]+,+)|([\x{0400}-\x{04FF}]+)",
    )
});
static STRIP_CYRILLIC_CASED: LazyLock<Regex> = LazyLock::new(|| {
    regex(
        r"(\([\x{0400}-\x{04FF}\W]+\))|(^[\x{0400}-\x{04FF}\W\d]+/ )|([\x{0400}-\x{04FF} \-]+,+)|([\x{0400}-\x{04FF}]+)",
    )
});

/// Removes Cyrillic words, and the bracketed and slash-separated parts written in them.
pub(super) fn strip_cyrillic(title: &str, ignore_case: bool) -> String {
    let re = if ignore_case { &STRIP_CYRILLIC } else { &STRIP_CYRILLIC_CASED };
    re.replace_all(title, "").into_owned()
}

/// Trims any of the characters from both ends.
pub(super) fn trim_chars<'a>(s: &'a str, chars: &[char]) -> &'a str {
    s.trim_matches(|c| chars.contains(&c))
}

static DASHES: LazyLock<Regex> = LazyLock::new(|| regex(r"\p{Pd}"));
static RIP: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\b-Rip\b"));
static HDTV_RIP: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bHDTVRip\b"));
static WEB_DL_RIP: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bWEB-DLRip\b"));
static WEBDL_RIP: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bWEBDLRip\b"));
static WEBDL: LazyLock<Regex> = LazyLock::new(|| regex(r"(?i)\bWEBDL\b"));
static OPEN_SLASH: LazyLock<Regex> = LazyLock::new(|| regex(r"\(\s*/\s*"));
static SLASH_CLOSE: LazyLock<Regex> = LazyLock::new(|| regex(r"\s*/\s*\)"));
static EMPTY_BRACKETS: LazyLock<Regex> = LazyLock::new(|| regex(r"[\[\(]\s*[\)\]]"));
static SPACES: LazyLock<Regex> = LazyLock::new(|| regex(r"\s+"));

/// Every kind of dash as `-`.
pub(super) fn plain_dashes(title: &str) -> String {
    DASHES.replace_all(title, "-").into_owned()
}

/// The rip names the trackers write as the parsers of the media managers know them.
pub(super) fn normalize_rips(title: &str) -> String {
    let t = RIP.replace_all(title, "Rip");
    let t = HDTV_RIP.replace_all(&t, "HDTV");
    let t = WEB_DL_RIP.replace_all(&t, "WEB-DL");
    let t = WEBDL_RIP.replace_all(&t, "WEB-DL");
    WEBDL.replace_all(&t, "WEB-DL").into_owned()
}

/// Drops slashes left at the edges of brackets and brackets left empty.
pub(super) fn tidy_brackets(title: &str) -> String {
    let t = OPEN_SLASH.replace_all(title, "(");
    let t = SLASH_CLOSE.replace_all(&t, ")");
    EMPTY_BRACKETS.replace_all(&t, "").into_owned()
}

/// Every run of white space as one space, trimmed.
pub(super) fn collapse_spaces(title: &str) -> String {
    SPACES.replace_all(title, " ").trim().to_string()
}
