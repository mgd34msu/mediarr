//! What the trackers of this group share: their pages read with the engine's selectors (which
//! understand `:has()` and `:contains()` as AngleSharp does), the username and password
//! settings, category tables, cookie jars and form logins.

use std::time::Duration;

use serde_json::json;

use crate::cardigann::dom::{Dom, Kind, NodeId};
use crate::cardigann::selector;
use crate::categories::{self, Category, CategoryMap};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{IndexerError, IndexerInfo, Session, SessionUpdate};
use crate::model::{Capabilities, Privacy, Protocol, SearchParam};
use crate::native::{NativeSettings, required};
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
    pub const CONSOLE_PS4: u32 = 1180;
    pub const MOVIES: u32 = 2000;
    pub const MOVIES_FOREIGN: u32 = 2010;
    pub const MOVIES_OTHER: u32 = 2020;
    pub const MOVIES_SD: u32 = 2030;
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
    pub const PC_0DAY: u32 = 4010;
    pub const PC_ISO: u32 = 4020;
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
    pub const ADULT_XVID: u32 = 6030;
    pub const ADULT_X264: u32 = 6040;
    pub const ADULT_UHD: u32 = 6045;
    pub const ADULT_PACK: u32 = 6050;
    pub const ADULT_IMAGESET: u32 = 6060;
    pub const ADULT_OTHER: u32 = 6070;
    pub const BOOKS: u32 = 7000;
    pub const BOOKS_MAGS: u32 = 7010;
    pub const BOOKS_EBOOK: u32 = 7020;
    pub const BOOKS_COMICS: u32 = 7030;
    pub const BOOKS_OTHER: u32 = 7050;
    pub const OTHER: u32 = 8000;
    pub const OTHER_MISC: u32 = 8010;
}

/// `HttpAccept.Html`.
pub(super) const ACCEPT_HTML: &str = "text/html";

/// A standard category by id.
pub(super) fn standard(id: u32) -> Category {
    categories::standard(id).unwrap_or_else(|| Category::new(id, ""))
}

/// A category table: tracker id, standard category, and the tracker's own name when it has one.
pub(super) fn category_map(table: &[(&str, u32, Option<&str>)]) -> CategoryMap {
    let mut map = CategoryMap::new();
    for (tracker, id, desc) in table {
        map.add(tracker, standard(*id), *desc);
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
}

/// How a tracker of this group presents itself.
#[derive(Debug, Clone, Copy)]
pub(super) struct Meta {
    pub name: &'static str,
    pub description: &'static str,
    pub language: &'static str,
    pub links: &'static [&'static str],
    pub legacy_links: &'static [&'static str],
    pub pagination: bool,
}

/// The description of a private torrent tracker, with Prowlarr's default limits (100).
pub(super) fn torrent_info(meta: Meta, params: Params, categories: CategoryMap) -> IndexerInfo {
    let capabilities = Capabilities {
        limits_max: Some(100),
        limits_default: Some(100),
        search: vec![SearchParam::Q],
        tv_search: params.tv.to_vec(),
        movie_search: params.movie.to_vec(),
        music_search: params.music.to_vec(),
        book_search: params.book.to_vec(),
        supports_raw_search: false,
        categories: categories.tree(false),
    };
    IndexerInfo {
        name: meta.name.into(),
        description: meta.description.into(),
        language: meta.language.into(),
        protocol: Protocol::Torrent,
        privacy: Privacy::Private,
        links: meta.links.iter().map(|l| (*l).to_string()).collect(),
        legacy_links: meta.legacy_links.iter().map(|l| (*l).to_string()).collect(),
        capabilities,
        categories,
        supports_rss: true,
        supports_search: true,
        supports_pagination: meta.pagination,
        supports_redirect: false,
    }
}

/// The username and password every tracker of this group asks for.
pub(super) fn user_pass_fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("username", "Username", "textbox", json!("")).help("Site Username"),
        SchemaField::new("password", "Password", "password", json!("")).help("Site Password").secret(),
    ]
}

/// A checkbox setting, off unless set.
pub(super) fn checkbox(name: &str, label: &str, help: &str) -> SchemaField {
    SchemaField::new(name, label, "checkbox", json!(false)).help(help)
}

/// Username and password must be given.
pub(super) fn validate_user_pass(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("username", "Username"), ("password", "Password")])
}

/// The credentials of a tracker that logs in with a username and a password.
#[derive(Clone)]
pub(super) struct Credentials {
    pub username: String,
    pub password: String,
}

impl std::fmt::Debug for Credentials {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Credentials").field("username", &self.username).finish_non_exhaustive()
    }
}

impl Credentials {
    pub fn of(settings: &NativeSettings) -> Self {
        Self { username: settings.text("username"), password: settings.text("password") }
    }
}

/// An HTML page and the selectors run on it.
#[derive(Debug, Clone)]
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

    /// The first element below `scope` matching the selector.
    pub fn find(&self, scope: NodeId, sel: &str) -> Result<Option<NodeId>, IndexerError> {
        selector::query(&self.dom, scope, sel).map_err(selector_error)
    }

    /// Every element below `scope` matching the selector.
    pub fn find_all(&self, scope: NodeId, sel: &str) -> Result<Vec<NodeId>, IndexerError> {
        selector::query_all(&self.dom, scope, sel).map_err(selector_error)
    }

    /// `TextContent` of a node.
    pub fn text(&self, id: NodeId) -> String {
        self.dom.text(id)
    }

    pub fn attr(&self, id: NodeId, name: &str) -> Option<String> {
        self.dom.attr(id, name).map(str::to_string)
    }

    /// `TextContent` of the first match, when there is one.
    pub fn text_of(&self, scope: NodeId, sel: &str) -> Result<Option<String>, IndexerError> {
        Ok(self.find(scope, sel)?.map(|n| self.text(n)))
    }

    /// An attribute of the first match, when both exist.
    pub fn attr_of(&self, scope: NodeId, sel: &str, name: &str) -> Result<Option<String>, IndexerError> {
        Ok(self.find(scope, sel)?.and_then(|n| self.attr(n, name)))
    }

    /// `TextContent` of the node's first child, element or text.
    pub fn first_child_text(&self, id: NodeId) -> Option<String> {
        self.dom.children(id).first().map(|c| self.text(*c))
    }

    /// The value of the node's first child when that is text: `FirstChild.NodeValue`.
    pub fn first_text_node(&self, id: NodeId) -> Option<String> {
        match self.dom.kind(*self.dom.children(id).first()?) {
            Kind::Text(t) => Some(t.clone()),
            _ => None,
        }
    }

    /// The text of the node before its first child element: `InnerHtml.Split('<').First()`.
    pub fn leading_text(&self, id: NodeId) -> String {
        let mut out = String::new();
        for child in self.dom.children(id) {
            match self.dom.kind(*child) {
                Kind::Text(t) => out.push_str(t),
                Kind::Element { .. } => break,
                Kind::Document | Kind::Other => {}
            }
        }
        out
    }

    /// The node's text with each `<br>` read as a space.
    pub fn text_with_breaks(&self, id: NodeId) -> String {
        let mut out = String::new();
        for child in self.dom.children(id) {
            match self.dom.kind(*child) {
                Kind::Text(t) => out.push_str(t),
                Kind::Element { name, .. } if name == "br" => out.push(' '),
                Kind::Element { .. } => out.push_str(&self.text(*child)),
                Kind::Document | Kind::Other => {}
            }
        }
        out
    }

    /// The text of the node's own text children, for the first one that is not blank.
    pub fn first_text_child(&self, id: NodeId) -> Option<String> {
        self.dom.children(id).iter().find_map(|c| match self.dom.kind(*c) {
            Kind::Text(t) if !t.trim().is_empty() => Some(t.trim().to_string()),
            _ => None,
        })
    }

    /// The element just before the node, if any.
    pub fn previous_element(&self, id: NodeId) -> Option<NodeId> {
        self.dom.previous_element_sibling(id)
    }

    pub fn name(&self, id: NodeId) -> Option<&str> {
        self.dom.name(id)
    }
}

/// A link of a page made absolute against the site address.
pub(super) fn resolve(base: &str, href: &str) -> String {
    let href = href.trim();
    match url::Url::parse(base).and_then(|b| b.join(href)) {
        Ok(u) => u.to_string(),
        Err(_) => format!("{base}{}", href.trim_start_matches('/')),
    }
}

/// A query string as Prowlarr's `GetQueryString` writes one: names as they are, values
/// encoded as `WebUtility.UrlEncode` does in UTF-8.
pub(super) fn query_string(pairs: &[(String, String)]) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", crate::cardigann::template::url_encode(v)))
        .collect::<Vec<_>>()
        .join("&")
}

/// `Uri.EscapeDataString`: everything but the unreserved characters percent-encoded.
pub(super) fn escape_data_string(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 3);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => out.push(b as char),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Sets a query parameter, replacing one of the same name in place, as
/// `NameValueCollection.Set` does.
pub(super) fn set_param(pairs: &mut Vec<(String, String)>, key: &str, value: impl Into<String>) {
    let value = value.into();
    match pairs.iter_mut().find(|(k, _)| k == key) {
        Some(slot) => slot.1 = value,
        None => pairs.push((key.to_string(), value)),
    }
}

/// An answer that is an error page becomes an error.
pub(super) fn check_status(response: &HttpResponse) -> Result<(), IndexerError> {
    if response.is_error() {
        return Err(IndexerError::Status {
            status: response.status,
            message: format!("the indexer could not answer {}", response.request_url),
        });
    }
    Ok(())
}

/// Cookies as `name=value` pairs, the later of the same name replacing the earlier.
#[derive(Debug, Clone, Default)]
pub(super) struct CookieJar {
    cookies: Vec<(String, String)>,
    /// Whether an answer came after a redirect. Only the cookies of the last page are seen then,
    /// not the ones the redirect itself set.
    partial: bool,
}

impl CookieJar {
    /// The cookies of a `Cookie` header.
    pub fn from_header(header: Option<&str>) -> Self {
        let mut jar = Self::default();
        if let Some(header) = header {
            jar.merge(
                header
                    .split(';')
                    .filter_map(|p| {
                        let (k, v) = p.split_once('=')?;
                        let k = k.trim();
                        if k.is_empty() { None } else { Some((k.to_string(), v.trim().to_string())) }
                    })
                    .collect(),
            );
        }
        jar
    }

    pub fn merge(&mut self, cookies: Vec<(String, String)>) {
        for (k, v) in cookies {
            self.cookies.retain(|(n, _)| *n != k);
            self.cookies.push((k, v));
        }
    }

    /// The cookies a response sets, added to the jar.
    pub fn take_from(&mut self, response: &HttpResponse) {
        self.partial |= response.redirected();
        self.merge(response.set_cookies());
    }

    /// The jar as a `Cookie` header; none when it is empty, so the client sends what it keeps.
    pub fn header(&self) -> Option<String> {
        if self.cookies.is_empty() {
            return None;
        }
        Some(self.cookies.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
    }

    /// The session a login leaves: these cookies, or the ones the client keeps when there are
    /// none or not all of them are here. A partial set would be sent in place of the client's.
    pub fn session(&self) -> SessionUpdate {
        SessionUpdate { cookies: Some(if self.partial { None } else { self.header() }) }
    }
}

/// A request of a login, as `ExecuteAuth` sends it: within the indexer's rate limit and the
/// session's time limit, following redirects. It names no cookies: the client sends the ones it
/// keeps, and so takes a cookie set by a redirect along to the page the redirect leads to.
pub(super) fn auth_request(mut req: HttpRequest, rate_limit: Duration, session: &Session) -> HttpRequest {
    req.rate_limit = req.rate_limit.max(rate_limit);
    req.timeout = Some(session.timeout);
    req.follow_redirects = true;
    req
}

/// Sends a login request and adds the cookies the answer sets to the jar.
pub(super) async fn send_auth(
    session: &Session,
    req: &HttpRequest,
    jar: &mut CookieJar,
) -> Result<HttpResponse, IndexerError> {
    let response = session.http.send(req).await?;
    jar.take_from(&response);
    Ok(response)
}

/// A search request for an HTML page.
pub(super) fn html_get(url: String) -> HttpRequest {
    let mut req = HttpRequest::get(url).header("Accept", ACCEPT_HTML);
    req.follow_redirects = true;
    req
}

/// The trimmed text of the first match of a selector on a page, when it is not blank.
pub(super) fn page_message(text: &str, sel: &str) -> Option<String> {
    let page = Page::parse(text);
    page.text_of(page.root(), sel).ok().flatten().map(|t| t.trim().to_string()).filter(|t| !t.is_empty())
}

/// The error of a login the site refused.
pub(super) fn auth_failed(message: Option<String>) -> IndexerError {
    IndexerError::Auth(message.unwrap_or_else(|| "Unknown error message, please report.".into()))
}

/// The number of a page of results asked for by offset and limit, from 1.
pub(super) fn page_number(limit: Option<u32>, offset: Option<u32>) -> Option<u32> {
    match (limit, offset) {
        (Some(limit), Some(offset)) if limit > 0 && offset > 0 => Some(offset / limit + 1),
        _ => None,
    }
}
