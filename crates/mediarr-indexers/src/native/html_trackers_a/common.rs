//! What the trackers of this group share: reading their pages, query strings built the way
//! Prowlarr builds them, the settings fields they ask for and the shape of their capabilities.

use chrono::{DateTime, Utc};
use serde_json::json;

use crate::cardigann::dom::{Dom, NodeId};
use crate::cardigann::{encoding, selector};
use crate::categories::{self, Category, CategoryMap};
use crate::http::HttpRequest;
use crate::indexer::{IndexerError, IndexerInfo};
use crate::model::{Capabilities, Privacy, Protocol, SearchParam};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

/// A setting that is kept out of debug output.
#[derive(Clone, Default)]
pub(super) struct Secret(pub String);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(if self.0.is_empty() { "\"\"" } else { "\"<hidden>\"" })
    }
}

/// The `Accept` header Prowlarr sends with a page request.
pub(super) const ACCEPT_HTML: &str = "text/html";
/// The `Accept` header Prowlarr sends with a feed request.
pub(super) const ACCEPT_RSS: &str = "application/rss+xml, text/rss+xml, application/xml, text/xml";

/// A standard category by id.
pub(super) fn standard(id: u32) -> Category {
    categories::standard(id).unwrap_or_else(|| Category::new(id, ""))
}

/// A category map from `(tracker id, standard id, description)` entries, in upstream order.
pub(super) fn category_map(entries: &[(&str, u32, Option<&str>)]) -> CategoryMap {
    let mut map = CategoryMap::new();
    for (tracker, id, desc) in entries {
        map.add(tracker, standard(*id), *desc);
    }
    map
}

/// The search parameters of each kind of search, as upstream declares them.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Modes {
    pub tv: &'static [SearchParam],
    pub movie: &'static [SearchParam],
    pub music: &'static [SearchParam],
    pub book: &'static [SearchParam],
}

/// `q`, season, episode and IMDb id.
pub(super) const TV_Q_SEASON_EP_IMDB: &[SearchParam] =
    &[SearchParam::Q, SearchParam::Season, SearchParam::Ep, SearchParam::ImdbId];
/// `q` and IMDb id.
pub(super) const Q_IMDB: &[SearchParam] = &[SearchParam::Q, SearchParam::ImdbId];
/// `q` alone.
pub(super) const Q: &[SearchParam] = &[SearchParam::Q];

/// The description of a torrent tracker of this group.
pub(super) struct Describe<'a> {
    pub name: &'a str,
    pub description: &'a str,
    pub language: &'a str,
    pub links: &'a [&'a str],
    pub modes: Modes,
    pub categories: CategoryMap,
    pub pagination: bool,
}

/// The info of a private torrent tracker: Prowlarr's default capabilities (limits of 100, a
/// basic search by `q`) with the modes and categories given.
pub(super) fn torrent_info(d: Describe<'_>) -> IndexerInfo {
    let capabilities = Capabilities {
        limits_max: Some(100),
        limits_default: Some(100),
        search: vec![SearchParam::Q],
        tv_search: d.modes.tv.to_vec(),
        movie_search: d.modes.movie.to_vec(),
        music_search: d.modes.music.to_vec(),
        book_search: d.modes.book.to_vec(),
        supports_raw_search: false,
        categories: d.categories.tree(false),
    };
    IndexerInfo {
        name: d.name.to_string(),
        description: d.description.to_string(),
        language: d.language.to_string(),
        protocol: Protocol::Torrent,
        privacy: Privacy::Private,
        links: d.links.iter().map(|l| (*l).to_string()).collect(),
        legacy_links: Vec::new(),
        capabilities,
        categories: d.categories,
        supports_rss: true,
        supports_search: true,
        supports_pagination: d.pagination,
        supports_redirect: false,
    }
}

/// The cookie field of Prowlarr's `CookieTorrentBaseSettings`.
pub(super) fn cookie_field() -> SchemaField {
    SchemaField::new("cookie", "Cookie", "textbox", json!("")).help("Site Cookie").secret()
}

/// The user agent the cookie was taken with.
pub(super) fn user_agent_field() -> SchemaField {
    SchemaField::new("userAgent", "Cookie User-Agent", "textbox", json!(""))
        .help("User-Agent associated with cookie used from Browser")
}

/// The fields of Prowlarr's `UserPassTorrentBaseSettings`.
pub(super) fn user_pass_fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("username", "Username", "textbox", json!("")).help("Site Username"),
        SchemaField::new("password", "Password", "password", json!("")).help("Site Password").secret(),
    ]
}

/// A query string as .NET's `NameValueCollection` builds one: keys compare without regard to
/// case, a value added to a key that is there already is joined to it with a comma, and only
/// values are URL-encoded (UTF-8, `WebUtility.UrlEncode`).
#[derive(Debug, Clone, Default)]
pub(super) struct QueryString(Vec<(String, String)>);

impl QueryString {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add(&mut self, key: &str, value: &str) {
        match self.0.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            Some((_, existing)) => {
                existing.push(',');
                existing.push_str(value);
            }
            None => self.0.push((key.to_string(), value.to_string())),
        }
    }

    pub fn set(&mut self, key: &str, value: &str) {
        match self.0.iter_mut().find(|(k, _)| k.eq_ignore_ascii_case(key)) {
            Some((_, existing)) => *existing = value.to_string(),
            None => self.0.push((key.to_string(), value.to_string())),
        }
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn encode(&self) -> String {
        self.0.iter().map(|(k, v)| format!("{k}={}", url_encode(v))).collect::<Vec<_>>().join("&")
    }
}

/// `WebUtility.UrlEncode` of UTF-8 text.
pub(super) fn url_encode(text: &str) -> String {
    encoding::url_encode(text, encoding_rs::UTF_8)
}

/// An address as `new Uri(text).AbsoluteUri` writes it; text that is not an address stays.
pub(super) fn absolute(text: &str) -> String {
    url::Url::parse(text).map(|u| u.to_string()).unwrap_or_else(|_| text.to_string())
}

/// The term of a TV search with the episode as releases name it (`SanitizedTvSearchString`).
pub(super) fn tv_search_string(query: &SearchQuery) -> String {
    format!("{} {}", query.sanitized_term(), query.episode_search_string()).trim().to_string()
}

/// The IMDb id of a movie or TV search, in full (`tt0000000`).
pub(super) fn imdb_of(query: &SearchQuery) -> Option<String> {
    match query.kind {
        SearchType::Movie | SearchType::Tv => query.full_imdb_id(),
        _ => None,
    }
}

/// Seeders and leechers as peers, when both are known.
pub(super) fn peers(seeders: Option<i32>, leechers: Option<i32>) -> Option<i32> {
    Some(seeders?.saturating_add(leechers?))
}

/// "2 hours ago" as a time.
pub(super) fn time_ago(text: &str, now: DateTime<Utc>) -> Result<DateTime<Utc>, IndexerError> {
    crate::dates::from_time_ago(text, now).map_err(IndexerError::parse)
}

/// A request for a page, with the `Accept` header Prowlarr sends.
pub(super) fn page_request(url: &str, accept: &str) -> HttpRequest {
    HttpRequest::get(url).header("Accept", accept)
}

/// A page read into a tree, with the queries the parsers make of it.
#[derive(Debug)]
pub(super) struct Page {
    pub dom: Dom,
}

fn selector_error(e: selector::SelectorError) -> IndexerError {
    IndexerError::Parse(e.to_string())
}

impl Page {
    pub fn parse(text: &str) -> Self {
        Self { dom: Dom::parse_html(text) }
    }

    pub fn root(&self) -> NodeId {
        self.dom.root()
    }

    /// The first element below `scope` that matches.
    pub fn first(&self, scope: NodeId, css: &str) -> Result<Option<NodeId>, IndexerError> {
        selector::query(&self.dom, scope, css).map_err(selector_error)
    }

    /// Every element below `scope` that matches.
    pub fn all(&self, scope: NodeId, css: &str) -> Result<Vec<NodeId>, IndexerError> {
        selector::query_all(&self.dom, scope, css).map_err(selector_error)
    }

    pub fn text(&self, id: NodeId) -> String {
        self.dom.text(id)
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<&str> {
        self.dom.attr(id, name)
    }

    /// The attribute of the first element below `scope` that matches.
    pub fn first_attr(&self, scope: NodeId, css: &str, name: &str) -> Result<Option<String>, IndexerError> {
        Ok(self.first(scope, css)?.and_then(|el| self.attr(el, name)).map(str::to_string))
    }

    /// The text of the first element below `scope` that matches.
    pub fn first_text(&self, scope: NodeId, css: &str) -> Result<Option<String>, IndexerError> {
        Ok(self.first(scope, css)?.map(|el| self.text(el)))
    }

    /// The element children of an element.
    pub fn children(&self, id: NodeId) -> Vec<NodeId> {
        self.dom.element_children(id).collect()
    }

    /// The element child at `index`; a row without it cannot be read.
    pub fn child(&self, id: NodeId, index: usize) -> Result<NodeId, IndexerError> {
        self.dom
            .element_children(id)
            .nth(index)
            .ok_or_else(|| IndexerError::Parse(format!("a row of the results has no column {index}")))
    }

    pub fn first_element_child(&self, id: NodeId) -> Option<NodeId> {
        self.dom.element_children(id).next()
    }

    pub fn next_element_sibling(&self, id: NodeId) -> Option<NodeId> {
        let parent = self.dom.parent(id)?;
        let siblings = self.dom.children(parent);
        let at = siblings.iter().position(|c| *c == id)?;
        siblings[at + 1..].iter().copied().find(|c| self.dom.is_element(*c))
    }
}

/// A part every row of the results has; a row without it cannot be read.
pub(super) fn must<T>(value: Option<T>, what: &str) -> Result<T, IndexerError> {
    value.ok_or_else(|| IndexerError::Parse(format!("{what} is missing from a row of the results")))
}
