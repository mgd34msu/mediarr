//! Newznab (Usenet) and Torznab (torrent) indexers: the API both speak, its capabilities
//! document, and its RSS results, as Prowlarr's `Newznab` and `Torznab` read them.

use std::sync::{LazyLock, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use roxmltree::{Document, Node, ParsingOptions};
use serde::{Deserialize, Serialize};

use crate::categories::{self, Category, CategoryMap, PARENTS, STANDARD};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session};
use crate::magnet;
use crate::model::{Capabilities, IndexerFlag, Privacy, Protocol, Release, SearchParam};
use crate::search::{SearchQuery, SearchType};

pub const NEWZNAB_NS: &str = "http://www.newznab.com/DTD/2010/feeds/attributes/";
pub const TORZNAB_NS: &str = "http://torznab.com/schemas/2015/feed";
pub const NZB_MIME: &str = "application/x-nzb";
pub const TORRENT_MIME: &str = "application/x-bittorrent";
pub const MAGNET_MIME: &str = "application/x-bittorrent;x-scheme-handler/magnet";

/// How long capabilities are kept before they are asked for again.
const CAPS_TTL: Duration = Duration::from_secs(7 * 24 * 3600);

/// The settings of a Newznab or Torznab indexer.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NewznabSettings {
    pub base_url: String,
    #[serde(default = "default_api_path")]
    pub api_path: String,
    #[serde(default)]
    pub api_key: Option<String>,
    #[serde(default)]
    pub additional_parameters: Option<String>,
    /// Movie searches by name leave the year out.
    #[serde(default)]
    pub remove_year: bool,
}

fn default_api_path() -> String {
    "/api".into()
}

impl NewznabSettings {
    fn endpoint(&self) -> String {
        format!("{}{}", self.base_url.trim_end_matches('/'), self.api_path.trim_end_matches('/'))
    }

    /// Problems with the settings, by field.
    pub fn validate(&self) -> Vec<(String, String)> {
        static PARAMS: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"^(&.+?=.+?)+$").unwrap_or_else(|e| panic!("{e}")));
        let mut out = Vec::new();
        match url::Url::parse(self.base_url.trim()) {
            Ok(u) if matches!(u.scheme(), "http" | "https") && u.host_str().is_some() => {}
            _ => out.push(("baseUrl".into(), "must be an http or https address".into())),
        }
        if !self.api_path.starts_with('/') {
            out.push(("apiPath".into(), "must start with /".into()));
        }
        let needs_key =
            ["nzbs.org", "nzb.life", "dognzb.cr", "nzbplanet.net", "nzbid.org", "nzbndx.com", "nzbindex.in"];
        if needs_key.iter().any(|h| self.base_url.to_lowercase().contains(h))
            && self.api_key.as_deref().is_none_or(|k| k.trim().is_empty())
        {
            out.push(("apiKey".into(), "this indexer needs an API key".into()));
        }
        if let Some(p) = self.additional_parameters.as_deref().filter(|p| !p.trim().is_empty())
            && !PARAMS.is_match(p)
        {
            out.push(("additionalParameters".into(), "must look like &name=value".into()));
        }
        out
    }
}

/// Capabilities with the categories they map.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct NewznabCaps {
    pub capabilities: Capabilities,
    pub categories: CategoryMap,
}

fn standard_parent(name: &str, id: u32) -> Category {
    let parents = || PARENTS.iter().filter(|p| **p != 0).filter_map(|p| categories::standard(*p));
    parents()
        .find(|c| c.name.eq_ignore_ascii_case(name))
        .or_else(|| {
            STANDARD
                .iter()
                .find(|(c, n)| *c == id && n.to_lowercase().contains(&name.to_lowercase()))
                .map(|(c, n)| Category::new(*c, n))
        })
        .or_else(|| parents().find(|c| name.to_lowercase().contains(&c.name.to_lowercase())))
        .or_else(|| parents().find(|c| c.id == id))
        .unwrap_or_else(|| Category::new(8000, "Other"))
}

fn standard_sub(parent: &Category, name: &str, id: u32) -> Category {
    let full = format!("{}/{name}", parent.name);
    STANDARD
        .iter()
        .find(|(c, n)| *c >= 1000 && n.eq_ignore_ascii_case(&full))
        .or_else(|| STANDARD.iter().find(|(c, _)| *c == id && *c >= 1000))
        .map(|(c, n)| Category::new(*c, n))
        .or_else(|| {
            if parent.id == 8000 {
                return None;
            }
            let other = format!("{}/Other", parent.name);
            STANDARD
                .iter()
                .find(|(c, n)| *c >= 1000 && n.eq_ignore_ascii_case(&other))
                .map(|(c, n)| Category::new(*c, n))
        })
        .unwrap_or_else(|| Category::new(8010, "Other/Misc"))
}

fn params(node: Option<Node<'_, '_>>) -> Vec<SearchParam> {
    let Some(node) = node else { return Vec::new() };
    if node.attribute("available") != Some("yes") {
        return Vec::new();
    }
    match node.attribute("supportedParams") {
        Some(list) => {
            let mut out = Vec::new();
            for p in list.split(',') {
                if let Some(param) = SearchParam::by_name(p.trim())
                    && !out.contains(&param)
                {
                    out.push(param);
                }
            }
            out
        }
        None => vec![SearchParam::Q],
    }
}

fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name && c.tag_name().namespace().is_none())
}

fn children<'a, 'i>(node: Node<'a, 'i>, name: &'a str) -> impl Iterator<Item = Node<'a, 'i>> + 'a {
    node.children()
        .filter(move |c| c.is_element() && c.tag_name().name() == name && c.tag_name().namespace().is_none())
}

/// Replaces HTML entities XML does not know and drops characters XML does not allow.
pub fn clean_xml(text: &str) -> String {
    static ENTITY: LazyLock<Regex> =
        LazyLock::new(|| Regex::new("(?i)&[a-z]+;").unwrap_or_else(|e| panic!("{e}")));
    let replaced = ENTITY.replace_all(text, |c: &regex::Captures<'_>| {
        let entity = &c[0];
        if ["&amp;", "&lt;", "&gt;", "&quot;", "&apos;"].contains(&entity) {
            return entity.to_string();
        }
        let decoded = crate::cardigann::filters::html_decode(entity);
        match decoded.chars().next() {
            Some(ch) if decoded != entity => format!("&#{};", ch as u32),
            _ => entity.to_string(),
        }
    });
    replaced
        .chars()
        .filter(|c| matches!(*c, '\u{9}' | '\u{A}' | '\u{D}' | '\u{20}'..='\u{D7FF}' | '\u{E000}'..='\u{FFFD}' | '\u{10000}'..))
        .collect()
}

/// Whether an XML document declares entities of its own. Every use of one is written out in
/// full, so a small answer can grow to gigabytes; no feed needs them.
fn declares_entities(xml: &str) -> bool {
    xml.contains("<!DOCTYPE") && xml.contains("<!ENTITY")
}

fn parse_document(text: &str) -> Result<Document<'_>, IndexerError> {
    if declares_entities(text) {
        return Err(IndexerError::Parse("the answer declares XML entities, which are not read".into()));
    }
    let options = ParsingOptions { allow_dtd: true, ..ParsingOptions::default() };
    Document::parse_with_options(text, options)
        .map_err(|e| IndexerError::Parse(format!("the answer is not XML: {e}")))
}

/// Turns an `<error>` answer into the error it reports.
fn check_error(doc: &Document<'_>, url: &str, torznab: bool) -> Result<(), IndexerError> {
    let Some(error) = doc.descendants().find(|n| n.is_element() && n.tag_name().name() == "error") else {
        return Ok(());
    };
    let code: i64 = error.attribute("code").and_then(|c| c.trim().parse().ok()).unwrap_or(0);
    let message = error.attribute("description").unwrap_or("").to_string();
    if (100..=199).contains(&code) {
        return Err(IndexerError::Auth(if torznab { "Invalid API key".into() } else { message }));
    }
    if !url.contains("apikey=")
        && (message == "Missing parameter" || (!torznab && message.contains("apikey")))
    {
        return Err(IndexerError::Auth("Indexer requires an API key".into()));
    }
    if message == "Request limit reached" {
        return Err(IndexerError::RequestLimit("API limit reached".into()));
    }
    Err(IndexerError::Status {
        status: 200,
        message: if torznab { format!("Torznab error detected: {message}") } else { message },
    })
}

/// Reads a capabilities document.
pub fn parse_caps(text: &str, url: &str) -> Result<NewznabCaps, IndexerError> {
    let cleaned = clean_xml(text);
    let doc = parse_document(&cleaned)?;
    check_error(&doc, url, false)?;
    let root = doc.root_element();
    if root.tag_name().name() != "caps" {
        return Err(IndexerError::Parse("the answer is not a capabilities document".into()));
    }
    match read_caps(root) {
        Ok(caps) => Ok(caps),
        Err(why) => {
            tracing::error!(url, %why, "the capabilities could not be read; using the defaults");
            Ok(default_caps())
        }
    }
}

/// The capabilities assumed when an indexer does not report its own.
pub fn default_caps() -> NewznabCaps {
    NewznabCaps {
        capabilities: Capabilities {
            search: vec![SearchParam::Q],
            limits_default: Some(100),
            limits_max: Some(100),
            ..Capabilities::default()
        },
        categories: CategoryMap::new(),
    }
}

fn read_caps(root: Node<'_, '_>) -> Result<NewznabCaps, String> {
    let mut caps = default_caps().capabilities;
    if let Some(limits) = child(root, "limits") {
        let number = |name: &str| -> Result<u32, String> {
            limits
                .attribute(name)
                .and_then(|v| v.trim().parse().ok())
                .ok_or_else(|| format!("limits {name} is not a number"))
        };
        caps.limits_default = Some(number("default")?);
        caps.limits_max = Some(number("max")?);
    }
    if let Some(searching) = child(root, "searching") {
        let basic = child(searching, "search");
        caps.search = params(basic);
        caps.supports_raw_search = basic.is_some_and(|b| {
            b.attribute("available") == Some("yes")
                && b.attribute("supportedParams").is_some()
                && b.attribute("searchEngine") == Some("raw")
        });
        caps.movie_search = params(child(searching, "movie-search"));
        caps.tv_search = params(child(searching, "tv-search"));
        caps.music_search = params(child(searching, "audio-search"));
        caps.book_search = params(child(searching, "book-search"));
    }
    let mut map = CategoryMap::new();
    if let Some(cats) = child(root, "categories") {
        for cat in children(cats, "category") {
            let name = cat.attribute("name").unwrap_or("");
            let id: u32 = cat
                .attribute("id")
                .and_then(|v| v.trim().parse().ok())
                .ok_or_else(|| format!("category {name:?} has no number"))?;
            let parent = standard_parent(name, id);
            for sub in children(cat, "subcat") {
                let sub_name = sub.attribute("name").unwrap_or("");
                let sub_id: u32 = sub
                    .attribute("id")
                    .and_then(|v| v.trim().parse().ok())
                    .ok_or_else(|| format!("category {sub_name:?} has no number"))?;
                let mapped = standard_sub(&parent, sub_name, sub_id);
                map.add(&sub_id.to_string(), mapped, Some(&format!("{name}/{sub_name}")));
            }
            map.add(&id.to_string(), parent, Some(name));
        }
    }
    caps.categories = map.tree(false);
    Ok(NewznabCaps { capabilities: caps, categories: map })
}

/// An RFC 822 date as feeds write them; a time zone abbreviation at the end is ignored.
pub fn parse_feed_date(text: &str) -> Option<DateTime<Utc>> {
    static ZONE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"\s[A-Z]{2,4}$").unwrap_or_else(|e| panic!("{e}")));
    let text = text.trim();
    if let Ok(d) = DateTime::parse_from_rfc2822(text) {
        return Some(d.with_timezone(&Utc));
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(text) {
        return Some(d.with_timezone(&Utc));
    }
    let stripped = ZONE.replace(text, "");
    for format in ["%a, %d %b %Y %H:%M:%S", "%d %b %Y %H:%M:%S", "%Y-%m-%d %H:%M:%S", "%Y-%m-%dT%H:%M:%S"] {
        if let Ok(d) = chrono::NaiveDateTime::parse_from_str(&stripped, format) {
            return Some(d.and_utc());
        }
    }
    crate::dates::from_unknown(&stripped, Utc::now()).ok()
}

struct Enclosure {
    url: Option<String>,
    kind: Option<String>,
    length: i64,
}

fn enclosures(item: Node<'_, '_>) -> Vec<Enclosure> {
    children(item, "enclosure")
        .map(|e| Enclosure {
            url: e.attribute("url").map(str::to_string),
            kind: e.attribute("type").map(str::to_string),
            length: e.attribute("length").and_then(|l| l.trim().parse().ok()).unwrap_or(0),
        })
        .collect()
}

fn preferred<'e>(list: &'e [Enclosure], mimes: &[&str]) -> Option<&'e Enclosure> {
    mimes.iter().find_map(|m| list.iter().find(|e| e.kind.as_deref() == Some(*m)))
}

fn text_of(item: Node<'_, '_>, name: &str) -> Option<String> {
    child(item, name).map(|n| n.text().unwrap_or("").to_string())
}

/// Reads an RSS answer of a Newznab or Torznab API.
#[derive(Debug, Clone)]
pub struct FeedParser<'a> {
    pub protocol: Protocol,
    pub categories: &'a CategoryMap,
}

impl FeedParser<'_> {
    fn ns(&self) -> &'static str {
        if self.protocol == Protocol::Usenet { NEWZNAB_NS } else { TORZNAB_NS }
    }

    fn attrs<'a>(&self, item: Node<'a, '_>, key: &str) -> Vec<String> {
        item.children()
            .filter(|c| {
                c.is_element() && c.tag_name().name() == "attr" && c.tag_name().namespace() == Some(self.ns())
            })
            .filter(|c| c.attribute("name").is_some_and(|n| n.eq_ignore_ascii_case(key)))
            .filter_map(|c| c.attribute("value").map(str::to_string))
            .collect()
    }

    fn attr(&self, item: Node<'_, '_>, key: &str) -> Option<String> {
        self.attrs(item, key).into_iter().next()
    }

    fn int_attr(&self, item: Node<'_, '_>, keys: &[&str]) -> i64 {
        keys.iter()
            .find_map(|k| self.attr(item, k).and_then(|v| v.trim().parse::<i32>().ok()))
            .map_or(0, i64::from)
    }

    fn url(base: &url::Url, value: Option<&str>) -> Option<String> {
        let value = value?.trim();
        if value.is_empty() {
            return None;
        }
        if value.starts_with("magnet:") {
            return Some(value.to_string());
        }
        base.join(value).ok().map(|u| u.to_string())
    }

    fn mimes(&self) -> &'static [&'static str] {
        if self.protocol == Protocol::Usenet { &[NZB_MIME] } else { &[TORRENT_MIME, MAGNET_MIME] }
    }

    fn item(&self, item: Node<'_, '_>, base: &url::Url) -> Result<Option<Release>, IndexerError> {
        let encl = enclosures(item);
        if self.protocol == Protocol::Usenet
            && !encl.iter().any(|e| e.kind.as_deref().is_none_or(|k| k == NZB_MIME))
        {
            return Ok(None);
        }
        let mut r = Release {
            guid: Some(text_of(item, "guid").unwrap_or_else(|| format!("urn:mediarr:{}", uuid_like(item)))),
            title: Some(text_of(item, "title").unwrap_or_else(|| "Unknown".into())),
            description: text_of(item, "description"),
            ..Release::default()
        };
        let pub_date = text_of(item, "pubDate").filter(|d| !d.trim().is_empty());
        let usenet_date = if self.protocol == Protocol::Usenet {
            self.attr(item, "usenetdate").filter(|d| !d.trim().is_empty())
        } else {
            None
        };
        let date = usenet_date.or(pub_date).ok_or_else(|| {
            IndexerError::Parse(
                "Each item in the RSS feed must have a pubDate element with a valid publish date.".into(),
            )
        })?;
        r.publish_date = Some(
            parse_feed_date(&date).ok_or_else(|| IndexerError::Parse(format!("{date:?} is not a date")))?,
        );

        let enclosure = preferred(&encl, self.mimes());
        let mut download = enclosure.and_then(|e| Self::url(base, e.url.as_deref()));
        if download.as_deref().is_none_or(|u| url::Url::parse(u).is_err()) {
            let fallback = if self.protocol == Protocol::Usenet {
                encl.iter()
                    .find(|e| e.kind.as_deref().is_none_or(|k| k == NZB_MIME))
                    .and_then(|e| e.url.clone())
            } else {
                encl.first().and_then(|e| e.url.clone())
            };
            if let Some(f) = fallback {
                download = Self::url(base, Some(&f));
            }
        }
        r.download_url = download;
        let comments = text_of(item, "comments").unwrap_or_default();
        r.info_url = Self::url(base, Some(comments.strip_suffix("#comments").unwrap_or(&comments)));
        r.comment_url = Self::url(base, Some(&comments));

        let mut cats = self.attrs(item, "category");
        if cats.is_empty() {
            cats = children(item, "category").map(|c| c.text().unwrap_or("").to_string()).collect();
        }
        for cat in cats {
            for c in self.categories.from_tracker(cat.trim()) {
                r.add_category(c);
            }
        }
        let mut languages = self.attrs(item, "language");
        if languages.is_empty() {
            languages = children(item, "language").map(|c| c.text().unwrap_or("").to_string()).collect();
        }
        for l in languages {
            for part in l.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                r.languages.push(part.to_string());
            }
        }
        r.size = Some(
            self.attr(item, "size")
                .and_then(|s| s.trim().parse::<i64>().ok())
                .unwrap_or_else(|| enclosure.map_or(0, |e| e.length)),
        );
        r.imdb_id = self.int_attr(item, &["imdb", "imdbid"]);
        r.tmdb_id = self.int_attr(item, &["tmdbid", "tmdb"]);
        r.tvdb_id = self.int_attr(item, &["tvdbid", "tvdb"]);
        r.tv_maze_id = self.int_attr(item, &["tvmazeid", "tvmaze"]);
        r.trakt_id = self.int_attr(item, &["traktid", "trakt"]);
        r.tv_rage_id = self.int_attr(item, &["rageid"]);
        r.grabs = Some(self.int_attr(item, &["grabs"]) as i32);
        r.files = Some(self.int_attr(item, &["files"]) as i32);
        r.poster_url = Self::url(base, self.attr(item, "coverurl").as_deref());
        // Usenet indexers say this way that a release was announced by the scene.
        if self.protocol == Protocol::Usenet
            && ["prematch", "haspretime"].iter().any(|name| self.attr(item, name).as_deref() == Some("1"))
        {
            r.add_flag(IndexerFlag::Scene);
        }

        if self.protocol == Protocol::Torrent {
            let float =
                |k: &str| self.attr(item, k).and_then(|v| v.trim().parse::<f64>().ok()).unwrap_or(1.0);
            let down = float("downloadvolumefactor");
            let up = float("uploadvolumefactor");
            r.download_volume_factor = Some(down);
            r.upload_volume_factor = Some(up);
            if up == 2.0 {
                r.add_flag(IndexerFlag::DoubleUpload);
            }
            if down == 0.5 {
                r.add_flag(IndexerFlag::HalfLeech);
            }
            if down == 0.0 {
                r.add_flag(IndexerFlag::FreeLeech);
            }
            let tags = self.attrs(item, "tag");
            if tags.iter().any(|t| t.eq_ignore_ascii_case("internal")) {
                r.add_flag(IndexerFlag::Internal);
            }
            if tags.iter().any(|t| t.eq_ignore_ascii_case("scene")) {
                r.add_flag(IndexerFlag::Scene);
            }
            r.magnet_url = self
                .attr(item, "magneturl")
                .filter(|m| !m.trim().is_empty())
                .or_else(|| r.download_url.clone().filter(|u| u.starts_with("magnet:")));
            r.info_hash = self
                .attr(item, "infohash")
                .filter(|h| !h.trim().is_empty())
                .or_else(|| r.magnet_url.as_deref().and_then(magnet::info_hash));
            let seeders = self.attr(item, "seeders").and_then(|s| s.trim().parse::<i32>().ok());
            r.seeders = seeders;
            r.peers = self.attr(item, "peers").and_then(|p| p.trim().parse::<i32>().ok()).or_else(|| {
                let leechers = self.attr(item, "leechers").and_then(|l| l.trim().parse::<i32>().ok())?;
                Some(seeders? + leechers)
            });
            if let Some(t) = self.attr(item, "minimumratio").and_then(|v| v.trim().parse().ok()) {
                r.minimum_ratio = Some(t);
            }
            if let Some(t) = self.attr(item, "minimumseedtime").and_then(|v| v.trim().parse().ok()) {
                r.minimum_seed_time = Some(t);
            }
        }
        Ok(Some(r))
    }

    /// Reads the items of a feed.
    pub fn parse(&self, response: &HttpResponse) -> Result<Vec<Release>, IndexerError> {
        let xml = response.content_type().is_some_and(|c| c.contains("xml"));
        if response.is_error() && !xml {
            return Err(IndexerError::Status {
                status: response.status,
                message: "unexpected answer from the indexer API".into(),
            });
        }
        let text = clean_xml(&response.text(encoding_rs::UTF_8));
        let doc = parse_document(&text)?;
        check_error(&doc, response.request_url.as_str(), self.protocol == Protocol::Torrent)?;
        if response.status != 200 {
            return Err(IndexerError::Status {
                status: response.status,
                message: "unexpected answer from the indexer API".into(),
            });
        }
        if response.content_type().is_some_and(|c| c.contains("text/html")) {
            return Err(IndexerError::Parse(
                "Indexer responded with html content. Site is likely blocked or unavailable.".into(),
            ));
        }
        let base = &response.url;
        let Some(channel) = child(doc.root_element(), "channel") else { return Ok(Vec::new()) };
        let items: Vec<Node<'_, '_>> = children(channel, "item").collect();
        let mut out = Vec::new();
        for item in &items {
            match self.item(*item, base) {
                Ok(Some(r)) => out.push(r),
                Ok(None) => {}
                Err(e @ IndexerError::Parse(_)) if e.to_string().contains("pubDate") => return Err(e),
                Err(e) => tracing::warn!(error = %e, "a feed item could not be read"),
            }
        }
        let types: Vec<String> = items.iter().flat_map(|i| enclosures(*i)).filter_map(|e| e.kind).collect();
        if !types.is_empty() && !types.iter().any(|t| self.mimes().contains(&t.as_str())) {
            let other: &[&str] =
                if self.protocol == Protocol::Usenet { &[TORRENT_MIME, MAGNET_MIME] } else { &[NZB_MIME] };
            if types.iter().any(|t| other.contains(&t.as_str())) {
                tracing::warn!(url = %response.request_url, "the feed has releases of the other protocol");
                return Ok(Vec::new());
            }
        }
        Ok(out)
    }
}

/// A stable stand-in guid for an item without one: a hash of its title and link.
fn uuid_like(item: Node<'_, '_>) -> String {
    use sha1::Digest;
    let mut hasher = sha1::Sha1::new();
    hasher.update(text_of(item, "title").unwrap_or_default().as_bytes());
    hasher.update(text_of(item, "link").unwrap_or_default().as_bytes());
    hasher.finalize().iter().map(|b| format!("{b:02x}")).collect()
}

/// A Newznab or Torznab indexer.
pub struct Newznab {
    settings: NewznabSettings,
    info: IndexerInfo,
    /// The capabilities, and until when they are taken as they are.
    caps: Mutex<Option<(std::time::Instant, NewznabCaps)>>,
    /// The capabilities document last read and when that was, to keep with the indexer's record.
    caps_xml: Mutex<Option<(String, DateTime<Utc>)>>,
}

impl std::fmt::Debug for Newznab {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Newznab")
            .field("protocol", &self.info.protocol)
            .field("url", &self.settings.base_url)
            .finish()
    }
}

impl Newznab {
    /// `known` is what the indexer said it can do, and when it said so.
    pub fn new(
        protocol: Protocol,
        settings: NewznabSettings,
        known: Option<(NewznabCaps, DateTime<Utc>)>,
    ) -> Self {
        let name = if protocol == Protocol::Usenet { "Newznab" } else { "Torznab" };
        let info = IndexerInfo {
            name: name.into(),
            description: if protocol == Protocol::Usenet {
                "Newznab is an API search specification for Usenet".into()
            } else {
                "Torznab is a Newznab-like API for torrent trackers".into()
            },
            language: "en-US".into(),
            protocol,
            privacy: Privacy::Private,
            links: vec![settings.base_url.clone()],
            legacy_links: Vec::new(),
            capabilities: known.as_ref().map(|(k, _)| k.capabilities.clone()).unwrap_or_default(),
            categories: known.as_ref().map(|(k, _)| k.categories.clone()).unwrap_or_default(),
            supports_rss: true,
            supports_search: true,
            supports_pagination: true,
            supports_redirect: true,
        };
        let caps = known.map(|(caps, read_at)| {
            let age = (Utc::now() - read_at).to_std().unwrap_or_default();
            (std::time::Instant::now() + CAPS_TTL.saturating_sub(age), caps)
        });
        Self { settings, info, caps: Mutex::new(caps), caps_xml: Mutex::new(None) }
    }

    pub fn settings(&self) -> &NewznabSettings {
        &self.settings
    }

    /// The capabilities document the indexer sent last.
    pub fn caps_xml(&self) -> Option<(String, DateTime<Utc>)> {
        self.caps_xml.lock().ok().and_then(|c| c.clone())
    }

    /// The capabilities the indexer reported, once known.
    pub fn known_caps(&self) -> Option<NewznabCaps> {
        self.caps.lock().ok().and_then(|c| c.as_ref().map(|(_, k)| k.clone()))
    }

    pub fn caps_request(&self) -> HttpRequest {
        let mut url = format!("{}?t=caps", self.settings.endpoint());
        if let Some(key) = self.settings.api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            url.push_str("&apikey=");
            url.push_str(key);
        }
        let mut req = HttpRequest::get(url)
            .header("Accept", "application/rss+xml, text/rss+xml, application/xml, text/xml");
        req.follow_redirects = true;
        req.rate_limit = self.rate_limit();
        req
    }

    /// Fetches the capabilities document.
    pub async fn fetch_caps(&self, session: &Session) -> Result<NewznabCaps, IndexerError> {
        let mut req = self.caps_request();
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        if response.is_error() && !response.content_type().is_some_and(|c| c.contains("xml")) {
            return Err(IndexerError::Status {
                status: response.status,
                message: "the capabilities could not be fetched".into(),
            });
        }
        let text = response.text(encoding_rs::UTF_8);
        let caps = parse_caps(&text, &req.url)?;
        if let Ok(mut slot) = self.caps_xml.lock() {
            *slot = Some((text, Utc::now()));
        }
        if let Ok(mut slot) = self.caps.lock() {
            *slot = Some((std::time::Instant::now() + CAPS_TTL, caps.clone()));
        }
        Ok(caps)
    }

    fn current_caps(&self) -> NewznabCaps {
        self.known_caps().unwrap_or_else(default_caps)
    }

    /// Whether the capabilities allow any useful search, as the indexer test asks.
    pub fn check_caps(caps: &Capabilities) -> Result<(), IndexerError> {
        use SearchParam as P;
        let any = |list: &[P], want: &[P]| want.iter().any(|w| list.contains(w));
        if caps.search.contains(&P::Q)
            || any(&caps.movie_search, &[P::Q, P::ImdbId, P::TmdbId, P::TraktId])
            || (any(&caps.tv_search, &[P::Q, P::TvdbId, P::ImdbId, P::TmdbId, P::RId])
                && caps.tv_search.contains(&P::Season)
                && caps.tv_search.contains(&P::Ep))
            || any(&caps.music_search, &[P::Q, P::Artist, P::Album])
            || any(&caps.book_search, &[P::Q, P::Author, P::Title])
        {
            return Ok(());
        }
        Err(IndexerError::Unsupported(
            "This indexer does not support searching for tv, music, or movies. Ask the indexer's staff to enable it, or add the indexer with search disabled and enable it afterwards."
                .into(),
        ))
    }

    /// The search request for a query, as Prowlarr's request generator builds it.
    pub fn search_request(&self, query: &SearchQuery) -> IndexerRequest {
        let caps = self.current_caps();
        let c = &caps.capabilities;
        let has = |list: &[SearchParam], p: SearchParam| list.contains(&p);
        let mut params: Vec<(String, String)> = Vec::new();
        let present = |s: &Option<String>| s.as_deref().is_some_and(|s| !s.trim().is_empty());
        let mut kind = query.kind;
        // The id is sent without its "tt", seven digits at least, as the APIs expect it.
        let imdb_short = query.full_imdb_id().map(|i| i.trim_start_matches("tt").to_string());
        // The season and episode of a search on an indexer that takes no numbers for them.
        let mut episode_words = String::new();

        let mode_available = match query.kind {
            SearchType::Movie => {
                if let Some(id) = query.tmdb_id.filter(|_| has(&c.movie_search, SearchParam::TmdbId)) {
                    set(&mut params, "tmdbid", id.to_string());
                }
                if imdb_short.is_some() && has(&c.movie_search, SearchParam::ImdbId) {
                    set(&mut params, "imdbid", imdb_short.clone().unwrap_or_default());
                }
                if let Some(id) = query.trakt_id.filter(|_| has(&c.movie_search, SearchParam::TraktId)) {
                    set(&mut params, "traktid", id.to_string());
                }
                c.movie_search_available()
            }
            SearchType::Music => {
                if present(&query.artist) && has(&c.music_search, SearchParam::Artist) {
                    set(&mut params, "artist", query.artist.clone().unwrap_or_default());
                }
                if present(&query.album) && has(&c.music_search, SearchParam::Album) {
                    set(&mut params, "album", query.album.clone().unwrap_or_default());
                }
                c.music_search_available()
            }
            SearchType::Tv => {
                if let Some(id) = query.tvdb_id.filter(|_| has(&c.tv_search, SearchParam::TvdbId)) {
                    set(&mut params, "tvdbid", id.to_string());
                }
                if let Some(id) = query.tmdb_id.filter(|_| has(&c.tv_search, SearchParam::TmdbId)) {
                    set(&mut params, "tmdbid", id.to_string());
                }
                if imdb_short.is_some() && has(&c.tv_search, SearchParam::ImdbId) {
                    set(&mut params, "imdbid", imdb_short.clone().unwrap_or_default());
                }
                if let Some(id) = query.tvmaze_id.filter(|_| has(&c.tv_search, SearchParam::TvMazeId)) {
                    set(&mut params, "tvmazeid", id.to_string());
                }
                if let Some(id) = query.rage_id.filter(|_| has(&c.tv_search, SearchParam::RId)) {
                    set(&mut params, "rid", id.to_string());
                }
                if (query.season.is_some() && !has(&c.tv_search, SearchParam::Season))
                    || (present(&query.episode) && !has(&c.tv_search, SearchParam::Ep))
                {
                    if !query.term().trim().is_empty()
                        || (query.is_id_search() && has(&c.tv_search, SearchParam::Q))
                    {
                        episode_words = query.episode_words();
                    }
                } else {
                    if let Some(season) = query.season {
                        let season = if season == 0 { "00".into() } else { season.to_string() };
                        set(&mut params, "season", season);
                    }
                    if present(&query.episode) {
                        set(&mut params, "ep", query.episode.clone().unwrap_or_default());
                    }
                }
                c.tv_search_available()
            }
            SearchType::Book => {
                if present(&query.author) && has(&c.book_search, SearchParam::Author) {
                    set(&mut params, "author", query.author.clone().unwrap_or_default());
                }
                if present(&query.title) && has(&c.book_search, SearchParam::Title) {
                    set(&mut params, "title", query.title.clone().unwrap_or_default());
                }
                c.book_search_available()
            }
            SearchType::Search => !c.search.is_empty(),
        };
        let mut term = query.term().replace('+', " ");
        if !episode_words.is_empty() {
            term = format!("{} {episode_words}", term.trim()).trim().to_string();
        }
        if params.is_empty() {
            // A movie searched by its name only is told apart by its year, unless the indexer
            // is set to leave it out.
            if kind == SearchType::Movie
                && !self.settings.remove_year
                && let Some(year) = query.year.filter(|_| !term.trim().is_empty())
                && !term.contains(&year.to_string())
            {
                term = format!("{} {year}", term.trim());
            }
            // An indexer without a plain search takes the words in the one for the kind.
            let own = match kind {
                SearchType::Search => &c.search,
                SearchType::Tv => &c.tv_search,
                SearchType::Movie => &c.movie_search,
                SearchType::Music => &c.music_search,
                SearchType::Book => &c.book_search,
            };
            let own_words = c.search.is_empty() && has(own, SearchParam::Q);
            if !own_words {
                kind = SearchType::Search;
            }
            if !term.trim().is_empty() && (own_words || !c.search.is_empty()) {
                set(&mut params, "q", term);
            }
        } else if !term.trim().is_empty() && mode_available {
            set(&mut params, "q", term);
        }
        let mut url = format!("{}?t={}&extended=1", self.settings.endpoint(), kind.as_str());
        let mapped = caps.categories.to_tracker(&query.categories, false);
        if !mapped.is_empty() {
            let mut unique: Vec<String> = Vec::new();
            for m in mapped {
                if !unique.contains(&m) {
                    unique.push(m);
                }
            }
            url.push_str("&cat=");
            url.push_str(&unique.join(","));
        }
        if let Some(extra) = self.settings.additional_parameters.as_deref().filter(|p| !p.trim().is_empty()) {
            url.push_str(extra);
        }
        if let Some(key) = self.settings.api_key.as_deref().filter(|k| !k.trim().is_empty()) {
            url.push_str("&apikey=");
            url.push_str(key);
        }
        if let Some(limit) = query.limit.filter(|l| *l > 0) {
            set(&mut params, "limit", limit.to_string());
        }
        if let Some(offset) = query.offset {
            set(&mut params, "offset", offset.to_string());
        }
        if !params.is_empty() {
            url.push('&');
            url.push_str(
                &params
                    .iter()
                    .map(|(k, v)| format!("{k}={}", crate::cardigann::template::url_encode(v)))
                    .collect::<Vec<_>>()
                    .join("&"),
            );
        }
        let mut req = HttpRequest::get(url)
            .header("Accept", "application/rss+xml, text/rss+xml, application/xml, text/xml");
        req.follow_redirects = true;
        IndexerRequest::new(req)
    }
}

#[async_trait]
impl Indexer for Newznab {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn capabilities(&self) -> Capabilities {
        self.current_caps().capabilities
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn page_size(&self) -> usize {
        let caps = self.current_caps().capabilities;
        let max = caps.limits_max.unwrap_or(100);
        let default = caps.limits_default.unwrap_or(100);
        default.clamp(max.min(100), max) as usize
    }

    async fn prepare(&self, session: &Session) -> Result<(), IndexerError> {
        let fresh = self
            .caps
            .lock()
            .is_ok_and(|c| c.as_ref().is_some_and(|(until, _)| *until > std::time::Instant::now()));
        if !fresh {
            match self.fetch_caps(session).await {
                Ok(_) => {}
                Err(e @ (IndexerError::Auth(_) | IndexerError::Http(_))) => return Err(e),
                Err(e) => {
                    tracing::warn!(url = %self.settings.base_url, error = %e, "capabilities could not be read; using those known, or the defaults");
                    // Those known go on for an hour before the indexer is asked again.
                    if let Ok(mut slot) = self.caps.lock()
                        && let Some((until, _)) = slot.as_mut()
                    {
                        *until = std::time::Instant::now() + Duration::from_secs(3600);
                    }
                }
            }
        }
        Ok(())
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        Ok(vec![vec![vec![self.search_request(query)]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let caps = self.current_caps();
        FeedParser { protocol: self.info.protocol, categories: &caps.categories }.parse(response)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        if self.info.protocol == Protocol::Usenet { validate_nzb(data) } else { Ok(()) }
    }
}

fn set(params: &mut Vec<(String, String)>, key: &str, value: String) {
    params.retain(|(n, _)| n != key);
    params.push((key.to_string(), value));
}

/// Checks that a file is an NZB with files in it.
pub fn validate_nzb(data: &[u8]) -> Result<(), IndexerError> {
    let text = String::from_utf8_lossy(data);
    if declares_entities(&text) {
        return Err(IndexerError::Download("the NZB declares XML entities, which are not read".into()));
    }
    let doc =
        Document::parse_with_options(&text, ParsingOptions { allow_dtd: true, ..ParsingOptions::default() })
            .map_err(|e| IndexerError::Download(format!("the NZB is not valid XML: {e}")))?;
    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("nzb") {
        return Err(IndexerError::Download("the file is not an NZB".into()));
    }
    if !root.children().any(|c| c.is_element() && c.tag_name().name().eq_ignore_ascii_case("file")) {
        return Err(IndexerError::Download("the NZB has no files".into()));
    }
    Ok(())
}
