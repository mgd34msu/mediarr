//! A Cardigann indexer: one definition with its settings. It makes the search requests the
//! definition describes, reads the answers with its selectors, logs in, and finds the file of a
//! release, as Prowlarr's `Cardigann` indexer does.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Datelike, Utc};
use mediarr_http::{Method, Url};
use serde_json::Value as Json;

use super::definition::{Definition, ErrorBlock, Filter, Login, Selector, SelectorField};
use super::dom::{Dom, NodeId};
use super::encoding::{self, Encoding};
use super::filters::{self, FilterContext};
use super::template::{self, TemplateError, Value, Variables};
use super::{is_torrent, json, selector};
use crate::categories::{self, CategoryMap};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    self, Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Capabilities, Protocol, Release};
use crate::search::{SearchQuery, SearchType};
use crate::{dates, magnet, parse_util};

/// Fields whose selectors may come up empty without failing the row.
const OPTIONAL_FIELDS: &[&str] = &[
    "imdb",
    "imdbid",
    "tmdbid",
    "rageid",
    "tvdbid",
    "tvmazeid",
    "traktid",
    "doubanid",
    "poster",
    "banner",
    "description",
    "genre",
];

/// The value of one setting of a definition.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SettingValue {
    Text(String),
    Bool(bool),
}

impl SettingValue {
    pub fn from_json(v: &Json) -> Option<Self> {
        match v {
            Json::String(s) => Some(SettingValue::Text(s.clone())),
            Json::Bool(b) => Some(SettingValue::Bool(*b)),
            Json::Number(n) => Some(SettingValue::Text(n.to_string())),
            _ => None,
        }
    }
}

/// What a user set for a Cardigann indexer.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct CardigannSettings {
    /// The site address chosen, one of the definition's links; the first when unset.
    pub base_url: Option<String>,
    pub values: HashMap<String, SettingValue>,
}

/// A failure of the engine on a definition.
fn fail(e: impl std::fmt::Display) -> IndexerError {
    IndexerError::Parse(e.to_string())
}

fn config(e: impl std::fmt::Display) -> IndexerError {
    IndexerError::Config(e.to_string())
}

impl From<TemplateError> for IndexerError {
    fn from(e: TemplateError) -> Self {
        IndexerError::Config(format!("template: {}", e.0))
    }
}

/// `new Uri(base, path)`: a path resolved against an address.
pub fn resolve(base: &str, path: &str) -> Result<Url, IndexerError> {
    let base = Url::parse(base).map_err(|_| fail(format!("{base:?} is not an address")))?;
    base.join(path.trim()).map_err(|_| fail(format!("{path:?} is not a path")))
}

/// Cookies written as a `Cookie` header, from `name=value` pairs.
pub fn cookie_header(pairs: &[(String, String)]) -> Option<String> {
    if pairs.is_empty() {
        None
    } else {
        Some(pairs.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("; "))
    }
}

/// `name=value; other=thing` as pairs.
pub fn parse_cookie_header(header: &str) -> Vec<(String, String)> {
    header
        .split(';')
        .filter_map(|p| {
            let (k, v) = p.split_once('=')?;
            let k = k.trim();
            if k.is_empty() { None } else { Some((k.to_string(), v.trim().to_string())) }
        })
        .collect()
}

fn merge_cookies(into: &mut Vec<(String, String)>, from: Vec<(String, String)>) {
    for (k, v) in from {
        into.retain(|(n, _)| *n != k);
        into.push((k, v));
    }
}

/// `string.Join(sep, NameValueCollection)` as the engine builds query strings: values encoded
/// in the site's encoding, names as they are.
fn query_string(pairs: &[(String, String)], encoding: &'static Encoding, separator: &str) -> String {
    pairs
        .iter()
        .map(|(k, v)| format!("{k}={}", encoding::url_encode(v, encoding)))
        .collect::<Vec<_>>()
        .join(separator)
}

fn number_text(f: f64) -> String {
    if f.fract() == 0.0 && f.abs() < 1e15 { format!("{}", f as i64) } else { format!("{f}") }
}

/// A Cardigann indexer.
pub struct Cardigann {
    def: Arc<Definition>,
    settings: CardigannSettings,
    site_link: String,
    encoding: &'static Encoding,
    info: IndexerInfo,
    default_categories: Vec<String>,
    /// The login page last fetched, for a form login and its captcha.
    landing: Mutex<Option<Landing>>,
}

#[derive(Debug, Clone)]
struct Landing {
    url: String,
    text: String,
    cookies: Vec<(String, String)>,
}

impl std::fmt::Debug for Cardigann {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Cardigann").field("id", &self.def.id).field("site", &self.site_link).finish()
    }
}

/// The categories of a definition.
pub fn definition_categories(def: &Definition) -> (CategoryMap, Vec<String>) {
    let mut map = CategoryMap::new();
    let mut defaults = Vec::new();
    for (id, name) in &def.caps.categories {
        if let Some(cat) = categories::by_name(name) {
            map.add(id, cat, None);
        }
    }
    for mapping in &def.caps.category_mappings {
        let Some(cat) = mapping.cat.as_deref().and_then(categories::by_name) else { continue };
        map.add(&mapping.id, cat, mapping.desc.as_deref());
        if mapping.default {
            defaults.push(mapping.id.clone());
        }
    }
    (map, defaults)
}

/// The capabilities a definition declares.
pub fn definition_capabilities(def: &Definition, map: &CategoryMap) -> Capabilities {
    let mut caps = Capabilities::from_modes(&def.caps.modes);
    caps.supports_raw_search = def.caps.allow_raw_search;
    caps.categories = map.tree(false);
    caps
}

/// What a definition offers before any settings: name, privacy, capabilities.
pub fn definition_info(def: &Definition) -> IndexerInfo {
    let (map, _) = definition_categories(def);
    IndexerInfo {
        name: def.name.clone(),
        description: def.description.clone(),
        language: def.language.clone(),
        protocol: Protocol::Torrent,
        privacy: def.privacy(),
        links: def.links.clone(),
        legacy_links: def.legacy_links.clone(),
        capabilities: definition_capabilities(def, &map),
        categories: map,
        supports_rss: true,
        supports_search: true,
        supports_pagination: false,
        supports_redirect: false,
    }
}

impl Cardigann {
    pub fn new(def: Arc<Definition>, settings: CardigannSettings) -> Self {
        let encoding = encoding::lookup(&def.encoding).unwrap_or(encoding_rs::UTF_8);
        let default_link = def.links.first().cloned().unwrap_or_default();
        let site_link = match settings.base_url.as_deref().map(str::trim).filter(|s| !s.is_empty()) {
            None => default_link,
            Some(url) if def.legacy_links.iter().any(|l| l == url) => default_link,
            Some(url) => url.to_string(),
        };
        let (_, default_categories) = definition_categories(&def);
        let mut info = definition_info(&def);
        info.links = def.links.clone();
        Self { def, settings, site_link, encoding, info, default_categories, landing: Mutex::new(None) }
    }

    pub fn definition(&self) -> &Definition {
        &self.def
    }

    pub fn site_link(&self) -> &str {
        &self.site_link
    }

    fn setting_text(&self, name: &str) -> Option<String> {
        match self.settings.values.get(name) {
            Some(SettingValue::Text(t)) => Some(t.clone()),
            Some(SettingValue::Bool(b)) => Some(b.to_string()),
            None => None,
        }
    }

    /// The variables every template sees: the site, the settings, true and false and the year.
    pub fn base_variables(&self, now: DateTime<Utc>) -> Variables {
        let mut vars = Variables::new();
        vars.set_text(".Config.sitelink", self.site_link.clone());
        vars.set_text(".True", "True");
        vars.set(".False", Value::Null);
        vars.set_text(".Today.Year", now.year().to_string());
        for setting in &self.def.settings {
            let name = format!(".Config.{}", setting.name);
            match setting.kind.as_str() {
                "text" | "password" => {
                    vars.set_opt(&name, self.setting_text(&setting.name).or_else(|| setting.default.clone()))
                }
                "checkbox" => {
                    let on = match self.settings.values.get(&setting.name) {
                        Some(SettingValue::Bool(b)) => *b,
                        Some(SettingValue::Text(t)) => t.eq_ignore_ascii_case("true"),
                        None => setting.default.as_deref().is_some_and(|d| d.eq_ignore_ascii_case("true")),
                    };
                    vars.set(&name, if on { Value::text(".True") } else { Value::Null });
                }
                "select" => {
                    let chosen = self
                        .setting_text(&setting.name)
                        .filter(|v| setting.options.iter().any(|(k, _)| k == v));
                    let key = chosen.or_else(|| {
                        let default = setting.default.as_deref().unwrap_or("");
                        setting
                            .options
                            .iter()
                            .find(|(k, _)| k == default)
                            .or_else(|| setting.options.iter().find(|(k, _)| k.eq_ignore_ascii_case(default)))
                            .or_else(|| setting.options.first())
                            .map(|(k, _)| k.clone())
                    });
                    vars.set_opt(&name, key);
                }
                _ => {}
            }
        }
        vars
    }

    fn filter_ctx<'a>(&self, vars: &'a Variables, now: DateTime<Utc>) -> FilterContext<'a> {
        FilterContext { variables: vars, encoding: self.encoding, now }
    }

    fn apply_filters(
        &self,
        data: &str,
        filters: &[Filter],
        vars: &Variables,
        now: DateTime<Utc>,
    ) -> Result<String, IndexerError> {
        filters::apply(data, filters, &self.filter_ctx(vars, now)).map_err(fail)
    }

    fn headers(
        &self,
        headers: &[(String, Vec<String>)],
        vars: &Variables,
    ) -> Result<Vec<(String, String)>, IndexerError> {
        let mut out = Vec::new();
        for (name, values) in headers {
            if let Some(first) = values.first() {
                out.push((name.clone(), template::apply(first, vars, None)?));
            }
        }
        Ok(out)
    }

    fn user_agent(&self) -> Option<String> {
        self.setting_text("useragent").filter(|u| !u.trim().is_empty())
    }

    fn apply_common(&self, req: &mut HttpRequest) {
        if let Some(ua) = self.user_agent() {
            req.set_header("User-Agent", &ua);
        }
        req.rate_limit = self.rate_limit();
    }

    /// The query variables of a search.
    pub fn query_variables(&self, query: &SearchQuery, now: DateTime<Utc>) -> Variables {
        let mut v = self.base_variables(now);
        v.set_text(".Query.Type", query.kind.as_str());
        v.set_opt(".Query.Q", query.term.clone());
        v.set(".Query.Categories", Value::List(query.categories.iter().map(u32::to_string).collect()));
        v.set_opt(".Query.Limit", query.limit.map(|l| l.to_string()));
        v.set_opt(".Query.Offset", query.offset.map(|l| l.to_string()));
        for name in [
            "Extended",
            "APIKey",
            "Genre",
            "Movie",
            "Year",
            "IMDBID",
            "IMDBIDShort",
            "TMDBID",
            "Series",
            "Ep",
            "Season",
            "TVDBID",
            "TVRageID",
            "TVMazeID",
            "TraktID",
            "DoubanID",
            "Episode",
            "Album",
            "Artist",
            "Label",
            "Track",
            "Author",
            "Title",
            "Publisher",
        ] {
            v.set(&format!(".Query.{name}"), Value::Null);
        }
        let id = |n: Option<i64>| n.map(|n| n.to_string());
        let imdb_short =
            query.imdb_id.as_ref().map(|s| s.trim_start_matches("tt").to_string()).filter(|s| !s.is_empty());
        match query.kind {
            SearchType::Movie => {
                v.set_opt(".Query.Year", query.year.map(|y| y.to_string()));
                v.set_opt(".Query.Genre", query.genre.clone());
                v.set_opt(".Query.IMDBID", query.full_imdb_id());
                v.set_opt(".Query.IMDBIDShort", imdb_short);
                v.set_opt(".Query.TMDBID", id(query.tmdb_id));
                v.set_opt(".Query.TraktID", id(query.trakt_id));
                v.set_opt(".Query.DoubanID", id(query.douban_id));
            }
            SearchType::Music => {
                v.set_opt(".Query.Album", query.album.clone());
                v.set_opt(".Query.Artist", query.artist.clone());
                v.set_opt(".Query.Label", query.label.clone());
                v.set_opt(".Query.Genre", query.genre.clone());
                v.set_opt(".Query.Year", query.year.map(|y| y.to_string()));
                v.set_opt(".Query.Track", query.track.clone());
            }
            SearchType::Tv => {
                v.set_opt(".Query.Ep", query.episode.clone());
                v.set_opt(".Query.Season", query.season.map(|s| s.to_string()));
                v.set_opt(".Query.Genre", query.genre.clone());
                v.set_opt(".Query.Year", query.year.map(|y| y.to_string()));
                v.set_opt(".Query.IMDBID", query.full_imdb_id());
                v.set_opt(".Query.IMDBIDShort", imdb_short);
                v.set_opt(".Query.TVDBID", id(query.tvdb_id));
                v.set_opt(".Query.TMDBID", id(query.tmdb_id));
                v.set_opt(".Query.TVRageID", id(query.rage_id));
                v.set_opt(".Query.TVMazeID", id(query.tvmaze_id));
                v.set_opt(".Query.TraktID", id(query.trakt_id));
                v.set_opt(".Query.DoubanID", id(query.douban_id));
                v.set_text(".Query.Episode", query.episode_search_string());
            }
            SearchType::Book => {
                v.set_opt(".Query.Author", query.author.clone());
                v.set_opt(".Query.Title", query.title.clone());
                v.set_opt(".Query.Genre", query.genre.clone());
                v.set_opt(".Query.Publisher", query.publisher.clone());
                v.set_opt(".Query.Year", query.year.map(|y| y.to_string()));
            }
            SearchType::Search => {}
        }
        v
    }

    /// The requests of a search, one per search path that applies.
    pub fn search_requests(
        &self,
        query: &SearchQuery,
        now: DateTime<Utc>,
    ) -> Result<Vec<IndexerRequest>, IndexerError> {
        let search = &self.def.search;
        let mut vars = self.query_variables(query, now);
        let mut mapped = self.info.categories.to_tracker(&query.categories, false);
        if mapped.is_empty() {
            mapped = self.default_categories.clone();
        }
        let mut tokens: Vec<String> = Vec::new();
        for key in ["Q", "Series", "Movie", "Year"] {
            if let Some(v) = vars.text(&format!(".Query.{key}")).filter(|v| !v.trim().is_empty()) {
                tokens.push(v.to_string());
            }
        }
        if let Some(e) = vars.text(".Query.Episode").filter(|v| !v.trim().is_empty()) {
            tokens.push(e.to_string());
        }
        let keywords = tokens.join(" ");
        vars.set_text(".Query.Keywords", keywords.clone());
        let filtered = self.apply_filters(&keywords, &search.keywords_filters, &vars, now)?;
        vars.set_text(".Keywords", filtered);

        let mut urls: Vec<String> = Vec::new();
        let mut out = Vec::new();
        for (index, path) in search.paths.iter().enumerate() {
            vars.set(".Categories", Value::List(mapped.clone()));
            if !path.categories.is_empty() && !mapped.is_empty() {
                let mut intersects = mapped.iter().any(|c| path.categories.contains(c));
                if path.categories[0] == "!" {
                    intersects = !intersects;
                }
                if !intersects {
                    continue;
                }
                vars.set(
                    ".Categories",
                    Value::List(mapped.iter().filter(|c| path.categories.contains(c)).cloned().collect()),
                );
            }
            let rendered =
                template::apply(&path.path, &vars, Some(template::url_encode))?.replace('+', "%20");
            let mut url = resolve(&self.site_link, &rendered)?.to_string();
            let post = path.method.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("post"));
            let mut pairs: Vec<(String, String)> = Vec::new();
            let mut lists: Vec<&[(String, Option<String>)]> = Vec::new();
            if path.inherit_inputs {
                lists.push(&search.inputs);
            }
            lists.push(&path.inputs);
            for inputs in lists {
                for (key, value) in inputs {
                    let value = value.as_deref().unwrap_or("");
                    if key == "$raw" {
                        let raw = template::apply(value, &vars, Some(template::url_encode))?;
                        for part in raw.split('&') {
                            let (k, v) = part.split_once('=').unwrap_or((part, ""));
                            if !k.is_empty() {
                                pairs.push((k.to_string(), v.to_string()));
                            }
                        }
                    } else {
                        let v = template::apply(value, &vars, None)?;
                        if !v.trim().is_empty() || search.allow_empty_inputs {
                            pairs.push((key.clone(), v));
                        }
                    }
                }
            }
            if !post && !pairs.is_empty() {
                url.push('?');
                url.push_str(&query_string(&pairs, self.encoding, "&"));
            }
            if !post && urls.contains(&url) {
                continue;
            }
            urls.push(url.clone());
            let mut req =
                if post { HttpRequest::post(url).form(&pairs, self.encoding) } else { HttpRequest::get(url) };
            for (k, v) in self.headers(&search.headers, &vars)? {
                req.set_header(&k, &v);
            }
            req.follow_redirects = path.follow_redirect;
            self.apply_common(&mut req);
            out.push(IndexerRequest { http: req, variables: Some(vars.clone()), path_index: Some(index) });
        }
        Ok(out)
    }

    // ----- reading answers -----------------------------------------------------------------

    /// A selector on the page: text, attribute or case, then its filters.
    fn handle_selector(
        &self,
        sel: &Selector,
        dom: &mut Dom,
        node: NodeId,
        vars: &Variables,
        required: bool,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, IndexerError> {
        if let Some(text) = &sel.text {
            let t = template::apply(text, vars, None)?;
            return self.apply_filters(&t, &sel.filters, vars, now).map(Some);
        }
        let mut selection = node;
        if let Some(s) = &sel.selector {
            let s = template::apply(s, vars, None)?;
            let found = if selector::is_match(dom, node, &s).map_err(fail)? {
                Some(node)
            } else {
                selector::query(dom, node, &s).map_err(fail)?
            };
            match found {
                Some(n) => selection = n,
                None if required => return Err(fail(format!("selector {s:?} did not match"))),
                None => return Ok(None),
            }
        }
        if let Some(remove) = &sel.remove {
            for n in selector::query_all(dom, selection, remove).map_err(fail)? {
                dom.remove(n);
            }
        }
        let value = if !sel.case.is_empty() {
            let mut value = None;
            for (key, v) in &sel.case {
                if selector::is_match(dom, selection, key).map_err(fail)?
                    || selector::query(dom, selection, key).map_err(fail)?.is_some()
                {
                    value = Some(template::apply(v, vars, None)?);
                    break;
                }
            }
            match value {
                Some(v) => v,
                None if required => return Err(fail("none of the case selectors matched")),
                None => return Ok(None),
            }
        } else if let Some(attr) = &sel.attribute {
            match dom.attr(selection, attr) {
                Some(v) => v.to_string(),
                None if required => return Err(fail(format!("attribute {attr:?} is not set"))),
                None => return Ok(None),
            }
        } else {
            dom.text(selection)
        };
        self.apply_filters(value.trim(), &sel.filters, vars, now).map(Some)
    }

    /// A selector on a JSON value.
    fn handle_json_selector(
        &self,
        sel: &Selector,
        parent: &Json,
        vars: &Variables,
        required: bool,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, IndexerError> {
        if let Some(text) = &sel.text {
            let t = template::apply(text, vars, None)?;
            return self.apply_filters(&t, &sel.filters, vars, now).map(Some);
        }
        let mut value: Option<String> = None;
        if let Some(s) = &sel.selector {
            let s = template::apply(s.trim_start_matches('.'), vars, None)?;
            let selection = json::field_path(parent, &s).and_then(|path| json::select(parent, &path));
            match selection {
                Some(found) => value = json::value_text(found).map_err(fail)?,
                None if required => return Err(fail(format!("selector {s:?} did not match"))),
                None => return Ok(None),
            }
        }
        if !sel.case.is_empty() {
            for (key, v) in &sel.case {
                if value.as_deref() == Some(key.as_str()) || key == "*" {
                    value = Some(template::apply(v, vars, None)?);
                    break;
                }
            }
            if value.is_none() {
                if required {
                    return Err(fail("none of the case selectors matched"));
                }
                return Ok(None);
            }
        }
        match value {
            Some(v) => self.apply_filters(v.trim(), &sel.filters, vars, now).map(Some),
            None if sel.filters.is_empty() => Ok(None),
            None => Err(fail("the selected value is empty")),
        }
    }

    /// Puts one field's value into the release; the value as the next templates see it.
    fn parse_field(
        &self,
        value: &str,
        field: &str,
        modifiers: &[&str],
        release: &mut Release,
        search_url: &str,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, IndexerError> {
        let bad = |what: &str| fail(format!("{field}: {value:?} is not {what}"));
        Ok(Some(match field {
            "download" => {
                if value.is_empty() {
                    release.download_url = None;
                    return Ok(None);
                }
                let v = if value.starts_with("magnet:") {
                    release.magnet_url = Some(value.to_string());
                    value.to_string()
                } else {
                    let url = resolve(search_url, value)?.to_string();
                    release.download_url = Some(url.clone());
                    url
                };
                release.guid = Some(v.clone());
                v
            }
            "magnet" => {
                release.magnet_url = Some(value.to_string());
                value.to_string()
            }
            "infohash" => {
                release.info_hash = Some(value.to_string());
                value.to_string()
            }
            "details" => {
                let url = resolve(search_url, value)?.to_string();
                release.info_url = Some(url.clone());
                url
            }
            "comments" => {
                let url = resolve(search_url, value)?.to_string();
                if release.comment_url.is_none() {
                    release.comment_url = Some(url.clone());
                }
                url
            }
            "title" => {
                if modifiers.contains(&"append") {
                    release.title = Some(format!("{}{value}", release.title.as_deref().unwrap_or("")));
                } else {
                    release.title = Some(value.to_string());
                }
                release.title.clone().unwrap_or_default()
            }
            "description" => {
                if modifiers.contains(&"append") {
                    release.description =
                        Some(format!("{}{value}", release.description.as_deref().unwrap_or("")));
                } else {
                    release.description = Some(value.to_string());
                }
                release.description.clone().unwrap_or_default()
            }
            "category" | "categorydesc" => {
                let mut cats: Vec<categories::Category> = Vec::new();
                for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
                    let found = if field == "category" {
                        self.info.categories.from_tracker(part)
                    } else {
                        self.info.categories.from_tracker_desc(part)
                    };
                    for c in found {
                        if !cats.iter().any(|x| x.id == c.id) {
                            cats.push(c);
                        }
                    }
                }
                if !cats.is_empty() {
                    if modifiers.contains(&"noappend") {
                        release.categories = cats;
                    } else {
                        for c in cats {
                            release.add_category(c);
                        }
                    }
                }
                if !value.trim().is_empty() && release.categories.is_empty() {
                    tracing::warn!(indexer = %self.def.id, %value, "invalid category");
                    value.to_string()
                } else {
                    release.categories.iter().map(|c| c.id.to_string()).collect::<Vec<_>>().join(",")
                }
            }
            "size" => {
                release.size = parse_util::bytes(value);
                release.size.map(|s| s.to_string()).unwrap_or_default()
            }
            "leechers" => {
                let mut l = parse_util::coerce_long(value).ok_or_else(|| bad("a number"))?;
                if l >= 5_000_000 {
                    l = 0;
                }
                release.peers = Some(release.peers.unwrap_or(0) + l as i32);
                l.to_string()
            }
            "seeders" => {
                let mut s = parse_util::coerce_int(value).ok_or_else(|| bad("a number"))?;
                if s >= 5_000_000 {
                    s = 0;
                }
                release.seeders = Some(s);
                release.peers = Some(release.peers.unwrap_or(0) + s);
                s.to_string()
            }
            "date" => {
                let d = dates::from_unknown(value, now).map_err(|e| fail(e.0))?;
                release.publish_date = Some(d);
                dates::rfc1123z(d)
            }
            "files" => {
                release.files = Some(parse_util::coerce_int(value).ok_or_else(|| bad("a number"))?);
                release.files.map(|n| n.to_string()).unwrap_or_default()
            }
            "grabs" => {
                release.grabs = Some(parse_util::coerce_int(value).ok_or_else(|| bad("a number"))?);
                release.grabs.map(|n| n.to_string()).unwrap_or_default()
            }
            "downloadvolumefactor" | "uploadvolumefactor" | "minimumratio" => {
                let f = parse_util::coerce_double(value).ok_or_else(|| bad("a number"))?;
                match field {
                    "downloadvolumefactor" => release.download_volume_factor = Some(f),
                    "uploadvolumefactor" => release.upload_volume_factor = Some(f),
                    _ => release.minimum_ratio = Some(f),
                }
                number_text(f)
            }
            "minimumseedtime" => {
                let n = parse_util::coerce_long(value).ok_or_else(|| bad("a number"))?;
                release.minimum_seed_time = Some(n);
                n.to_string()
            }
            "imdb" | "imdbid" | "tmdbid" | "rageid" | "tvdbid" | "tvmazeid" | "traktid" | "doubanid" => {
                let n = parse_util::long_from_string(Some(value)).unwrap_or(0) as i32 as i64;
                match field {
                    "imdb" | "imdbid" => release.imdb_id = n,
                    "tmdbid" => release.tmdb_id = n,
                    "rageid" => release.tv_rage_id = n,
                    "tvdbid" => release.tvdb_id = n,
                    "tvmazeid" => release.tv_maze_id = n,
                    "traktid" => release.trakt_id = n,
                    _ => release.douban_id = n,
                }
                n.to_string()
            }
            "poster" => {
                if !value.trim().is_empty() {
                    release.poster_url = Some(resolve(search_url, value)?.to_string());
                }
                return Ok(release.poster_url.clone());
            }
            "genre" => {
                let delimiters: &[char] = &[',', ' ', '/', ')', '(', '.', ';', '[', ']', '"', '|', ':'];
                let mut genres = std::mem::take(&mut release.genres);
                for g in value.split(delimiters).map(str::trim).filter(|g| !g.is_empty()) {
                    if !genres.iter().any(|x| x == g) {
                        genres.push(g.to_string());
                    }
                }
                release.genres = genres.into_iter().map(|g| g.replace('_', " ")).collect();
                release.genres.join(", ")
            }
            "year" => {
                release.year = parse_util::coerce_int(value).ok_or_else(|| bad("a number"))?;
                release.year.to_string()
            }
            "author" => {
                release.author = Some(value.to_string());
                value.to_string()
            }
            "booktitle" => {
                release.book_title = Some(value.to_string());
                value.to_string()
            }
            "publisher" => {
                release.publisher = Some(value.to_string());
                value.to_string()
            }
            "artist" => {
                release.artist = Some(value.to_string());
                value.to_string()
            }
            "album" => {
                release.album = Some(value.to_string());
                value.to_string()
            }
            "label" => {
                release.label = Some(value.to_string());
                value.to_string()
            }
            "track" => {
                release.track = Some(value.to_string());
                value.to_string()
            }
            _ => value.to_string(),
        }))
    }

    /// Reads one row's fields into a release. A field that fails ends the row for JSON and is
    /// passed over for HTML, as upstream does.
    fn read_fields<F>(
        &self,
        vars: &mut Variables,
        search_url: &str,
        now: DateTime<Utc>,
        strict: bool,
        mut select: F,
    ) -> Result<Release, IndexerError>
    where
        F: FnMut(&Self, &Selector, &Variables, bool) -> Result<Option<String>, IndexerError>,
    {
        let mut release = Release::default();
        for (key, field) in &self.def.search.fields {
            let mut parts = key.split('|');
            let name = parts.next().unwrap_or("");
            let modifiers: Vec<&str> = parts.collect();
            let var = format!(".Result.{name}");
            let optional =
                OPTIONAL_FIELDS.contains(&key.as_str()) || modifiers.contains(&"optional") || field.optional;
            let outcome = (|| -> Result<Option<Option<String>>, IndexerError> {
                let mut value = select(self, field, vars, !optional)?;
                if optional && value.as_deref().is_none_or(|v| v.trim().is_empty()) {
                    let default = match &field.default {
                        Some(d) => template::apply(d, vars, None)?,
                        None => String::new(),
                    };
                    if default.trim().is_empty() {
                        return Ok(None);
                    }
                    value = Some(default);
                }
                let value = value.unwrap_or_default();
                Ok(Some(self.parse_field(&value, name, &modifiers, &mut release, search_url, now)?))
            })();
            match outcome {
                Ok(None) => vars.set(&var, Value::Null),
                Ok(Some(v)) => vars.set(&var, Value::opt(v)),
                Err(e) => {
                    if !vars.contains(&var) || optional {
                        vars.set(&var, Value::Null);
                    }
                    if optional {
                        continue;
                    }
                    if strict {
                        return Err(fail(format!("field {key}: {e}")));
                    }
                    tracing::debug!(indexer = %self.def.id, field = %key, error = %e, "field could not be read");
                }
            }
        }
        Ok(release)
    }

    fn finish(&self, releases: &mut [Release]) {
        for r in releases.iter_mut() {
            if r.magnet_url.is_none()
                && let Some(hash) = r.info_hash.as_deref().filter(|h| !h.trim().is_empty())
                && self.def.kind != "private"
            {
                r.magnet_url = magnet::build_public(hash, r.title.as_deref().unwrap_or(""));
            }
            if let Some(m) = &r.magnet_url
                && r.info_hash.as_deref().is_none_or(|h| h.trim().is_empty())
            {
                r.info_hash = magnet::info_hash(m);
            }
            if r.description.as_deref().is_some_and(|d| d.starts_with("Internal")) {
                r.add_flag(crate::model::IndexerFlag::Internal);
            }
        }
    }

    /// Reads a search answer into releases.
    pub fn parse_response(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        if response.redirected() {
            let to = response.url.to_string();
            if to.to_lowercase().contains("/login.php") {
                return Err(IndexerError::Auth(
                    "the indexer redirects to its login page; the session expired or the cookie or credentials are wrong".into(),
                ));
            }
            if !request.http.follow_redirects {
                return Err(IndexerError::Status {
                    status: response.status,
                    message: format!("redirected to {to}"),
                });
            }
        }
        if response.status != 200 {
            return Err(IndexerError::Status {
                status: response.status,
                message: "unexpected answer to a search".into(),
            });
        }
        let text = response.text(self.encoding);
        let mut vars = request.variables.clone().unwrap_or_else(|| self.base_variables(now));
        let search = &self.def.search;
        let path = request.path_index.and_then(|i| search.paths.get(i));
        let response_type = path.and_then(|p| p.response.as_ref());
        let search_url = request.http.url.clone();
        let mut releases = Vec::new();
        if response_type.is_some_and(|r| r.kind == "json") {
            if let Some(message) = response_type.and_then(|r| r.no_results_message.as_deref()) {
                let empty =
                    if message.trim().is_empty() { text.trim().is_empty() } else { text.contains(message) };
                if empty {
                    return Ok(releases);
                }
            }
            let parsed: Json =
                serde_json::from_str(&text).map_err(|e| fail(format!("the answer is not JSON: {e}")))?;
            if let Some(count) = &search.rows.count
                && let Ok(Some(n)) = self.handle_json_selector(count, &parsed, &vars, true, now)
                && n.trim().parse::<i64>().is_ok_and(|n| n < 1)
            {
                return Ok(releases);
            }
            let rows_selector =
                template::apply(search.rows.selector.selector.as_deref().unwrap_or(""), &vars, None)?;
            let Some(rows) = json::rows(&parsed, &rows_selector) else {
                if search.rows.missing_attribute_equals_no_results {
                    return Ok(releases);
                }
                return Err(fail("the rows selector does not match"));
            };
            for row in rows {
                let mut selected = row;
                if let Some(attr) = &search.rows.selector.attribute {
                    match json::select(row, attr) {
                        Some(v) => selected = v,
                        None if search.rows.missing_attribute_equals_no_results => continue,
                        None => return Err(fail(format!("rows attribute {attr:?} is missing"))),
                    }
                }
                let items: Vec<&Json> = if search.rows.multiple {
                    match selected {
                        Json::Object(map) => map.values().collect(),
                        Json::Array(items) => items.iter().collect(),
                        _ => return Err(fail("multiple rows need an object or a list")),
                    }
                } else {
                    vec![selected]
                };
                for item in items {
                    if !item.is_object() {
                        return Err(fail("a row is not a JSON object"));
                    }
                    let release = self.read_fields(
                        &mut vars,
                        &search_url,
                        now,
                        true,
                        |this, field, vars, required| {
                            let parent = if field.selector.as_deref().is_some_and(|s| s.starts_with("..")) {
                                row
                            } else {
                                item
                            };
                            this.handle_json_selector(field, parent, vars, required, now)
                        },
                    )?;
                    releases.push(release);
                }
            }
        } else {
            let xml = response_type.is_some_and(|r| r.kind == "xml");
            let parse = |t: &str| if xml { Dom::parse_xml(t) } else { Dom::parse_html(t) };
            let mut dom = if search.preprocessing_filters.is_empty() {
                parse(&text)
            } else {
                parse(&self.apply_filters(&text, &search.preprocessing_filters, &vars, now)?)
            };
            let rows_selector =
                template::apply(search.rows.selector.selector.as_deref().unwrap_or(""), &vars, None)?;
            let mut rows = selector::query_all(&dom, dom.root(), &rows_selector).map_err(fail)?;
            let after = search.rows.after;
            if after > 0 {
                let mut i = 0;
                while i < rows.len() {
                    let current = rows[i];
                    let end = (i + 1 + after).min(rows.len());
                    let merged: Vec<_> = rows.drain(i + 1..end).collect();
                    for merge in merged {
                        dom.move_children(merge, current);
                    }
                    i += 1;
                }
            }
            for row in rows {
                let outcome = (|| -> Result<Option<Release>, IndexerError> {
                    let mut release = self.read_fields(
                        &mut vars,
                        &search_url,
                        now,
                        false,
                        |this, field, vars, required| {
                            this.handle_selector(field, &mut dom, row, vars, required, now)
                        },
                    )?;
                    if release.publish_date.is_none()
                        && let Some(headers) = &search.rows.date_headers
                    {
                        let mut prev = dom.previous_element_sibling(row).or_else(|| {
                            dom.parent_element(row).and_then(|p| dom.previous_element_sibling(p))
                        });
                        let mut value = None;
                        while let Some(current) = prev {
                            if let Ok(Some(v)) =
                                self.handle_selector(headers, &mut dom, current, &vars, true, now)
                            {
                                value = Some(v);
                                break;
                            }
                            prev = dom.previous_element_sibling(current).or_else(|| {
                                dom.parent_element(current).and_then(|p| dom.previous_element_sibling(p))
                            });
                        }
                        match value {
                            Some(v) => {
                                release.publish_date =
                                    Some(dates::from_unknown(&v, now).map_err(|e| fail(e.0))?)
                            }
                            None if !headers.optional => return Err(fail("no date header row found")),
                            None => {}
                        }
                    }
                    Ok(Some(release))
                })();
                match outcome {
                    Ok(Some(r)) => releases.push(r),
                    Ok(None) => {}
                    Err(e) => tracing::warn!(indexer = %self.def.id, error = %e, "a row could not be read"),
                }
            }
        }
        self.finish(&mut releases);
        Ok(releases)
    }

    // ----- logging in ------------------------------------------------------------------------

    fn login_block(&self) -> Option<&Login> {
        self.def.login.as_ref()
    }

    fn login_headers(&self, vars: &Variables) -> Result<Vec<(String, String)>, IndexerError> {
        match self.login_block() {
            Some(l) if !l.headers.is_empty() => self.headers(&l.headers, vars),
            _ => self.headers(&self.def.search.headers, vars),
        }
    }

    /// Whether an answer shows the session is gone.
    pub fn check_login_needed(&self, response: &HttpResponse) -> bool {
        let Some(login) = self.login_block() else { return false };
        if is_torrent(response) {
            return false;
        }
        if response.is_error() {
            return true;
        }
        // Where the definition says how a page of a logged in user looks, that decides, and
        // not the way to the page: some sites redirect a search while the session is good.
        if let Some(test) = login.test.as_ref().and_then(|t| t.selector.as_deref()) {
            let html = response.content_type().is_none_or(|ct| ct.contains("text/html"));
            if html {
                let dom = Dom::parse_html(&response.text(self.encoding));
                return selector::query_all(&dom, dom.root(), test)
                    .map(|found| found.is_empty())
                    .unwrap_or(true);
            }
        }
        // Without such a page a redirect is taken for the way to the login page, unless the
        // definition's searches expect to be redirected.
        response.redirected() && !self.def.search.paths.iter().any(|p| p.follow_redirect)
    }

    fn check_for_error(
        &self,
        response: &HttpResponse,
        errors: &[ErrorBlock],
        vars: &Variables,
        now: DateTime<Utc>,
    ) -> Result<(), IndexerError> {
        if response.status == 401 {
            return Err(IndexerError::Auth("the site refused the login".into()));
        }
        if errors.is_empty() {
            return Ok(());
        }
        let mut dom = Dom::parse_html(&response.text(self.encoding));
        for error in errors {
            if let Some(found) = selector::query(&dom, dom.root(), &error.selector).map_err(fail)? {
                let mut message = dom.text(found);
                if let Some(m) = &error.message {
                    let top = dom.document_element().unwrap_or(dom.root());
                    message = self.handle_selector(m, &mut dom, top, vars, true, now)?.unwrap_or_default();
                }
                return Err(IndexerError::Auth(format!("Error: {}", message.trim())));
            }
        }
        Ok(())
    }

    async fn fetch_landing(&self, session: &Session, login: &Login) -> Result<Landing, IndexerError> {
        let vars = self.base_variables(session.now);
        let url =
            resolve(&self.site_link, &template::apply(login.path.as_deref().unwrap_or(""), &vars, None)?)?
                .to_string();
        let mut req = HttpRequest::get(url.clone());
        for (k, v) in self.login_headers(&vars)? {
            req.set_header(&k, &v);
        }
        req.set_header("Referer", &self.site_link);
        let mut jar = parse_cookie_header(&login.cookies.join("; "));
        req.cookies = cookie_header(&jar);
        req.timeout = Some(session.timeout);
        self.apply_common(&mut req);
        let response = session.http.send(&req).await?;
        // The client keeps the cookies sites set; a request carrying its own `Cookie` header
        // sends only those, so cookies the definition adds travel with the ones the site set.
        if !jar.is_empty() {
            merge_cookies(&mut jar, response.set_cookies());
        }
        let landing = Landing { url, text: response.text(self.encoding), cookies: jar };
        if let Ok(mut slot) = self.landing.lock() {
            *slot = Some(landing.clone());
        }
        Ok(landing)
    }

    /// The captcha image of a form login, for a person to read.
    pub async fn captcha(&self, session: &Session) -> Result<Option<(String, Vec<u8>)>, IndexerError> {
        let Some(login) = self.login_block().filter(|l| l.method == "form") else { return Ok(None) };
        let Some(captcha) = &login.captcha else { return Ok(None) };
        let landing = self.fetch_landing(session, login).await?;
        let dom = Dom::parse_html(&landing.text);
        let Some(img) = selector::query(&dom, dom.root(), &captcha.selector).map_err(fail)? else {
            return Ok(None);
        };
        let src = dom.attr(img, "src").unwrap_or("");
        let url = resolve(&landing.url, src)?;
        let mut req = HttpRequest::get(url.as_str());
        req.cookies = cookie_header(&landing.cookies);
        req.set_header("Referer", &landing.url);
        req.timeout = Some(session.timeout);
        self.apply_common(&mut req);
        let response = session.http.send(&req).await?;
        let kind = response.content_type().unwrap_or("image/png").to_string();
        Ok(Some((kind, response.body.to_vec())))
    }

    async fn do_login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let Some(login) = self.login_block() else { return Ok(SessionUpdate::default()) };
        let now = session.now;
        let vars = self.base_variables(now);
        let headers = self.login_headers(&vars)?;
        let login_path = || -> Result<String, IndexerError> {
            template::apply(login.path.as_deref().unwrap_or(""), &vars, None).map_err(Into::into)
        };
        let input_value = |v: &Option<String>| -> Result<String, IndexerError> {
            Ok(template::apply(v.as_deref().unwrap_or(""), &vars, None)?)
        };
        match login.method.as_str() {
            "cookie" => {
                let cookie = self.setting_text("cookie").unwrap_or_default();
                Ok(SessionUpdate { cookies: Some(Some(cookie).filter(|c| !c.trim().is_empty())) })
            }
            "post" => {
                let mut pairs = Vec::new();
                for (k, v) in &login.inputs {
                    pairs.push((k.clone(), input_value(v)?));
                }
                let url = resolve(&self.site_link, &login_path()?)?.to_string();
                let mut req = HttpRequest::post(url).form(&pairs, self.encoding);
                req.cookies = cookie_header(&parse_cookie_header(&login.cookies.join("; ")));
                for (k, v) in &headers {
                    req.set_header(k, v);
                }
                req.set_header("Referer", &self.site_link);
                req.follow_redirects = true;
                req.timeout = Some(session.timeout);
                self.apply_common(&mut req);
                let response = session.http.send(&req).await?;
                self.check_for_error(&response, &login.error, &vars, now)?;
                Ok(SessionUpdate { cookies: Some(None) })
            }
            "get" | "oneurl" => {
                let url = if login.method == "get" {
                    let mut pairs = Vec::new();
                    for (k, v) in &login.inputs {
                        pairs.push((k.clone(), input_value(v)?));
                    }
                    resolve(
                        &self.site_link,
                        &format!("{}?{}", login_path()?, query_string(&pairs, encoding_rs::UTF_8, "&")),
                    )?
                } else {
                    let one = login
                        .inputs
                        .iter()
                        .find(|(k, _)| k == "oneurl")
                        .map(|(_, v)| v.clone())
                        .unwrap_or_default();
                    resolve(&self.site_link, &format!("{}{}", login_path()?, input_value(&one)?))?
                };
                let mut req = HttpRequest::get(url.as_str());
                for (k, v) in &headers {
                    req.set_header(k, v);
                }
                req.set_header("Referer", &self.site_link);
                req.timeout = Some(session.timeout);
                self.apply_common(&mut req);
                let response = session.http.send(&req).await?;
                self.check_for_error(&response, &login.error, &vars, now)?;
                Ok(SessionUpdate { cookies: Some(None) })
            }
            "form" => self.form_login(session, login, &vars, &headers).await,
            other => Err(config(format!("login method {other} is not supported"))),
        }
    }

    async fn form_login(
        &self,
        session: &Session,
        login: &Login,
        vars: &Variables,
        headers: &[(String, String)],
    ) -> Result<SessionUpdate, IndexerError> {
        let now = session.now;
        let existing = self.landing.lock().ok().and_then(|mut l| l.take());
        let landing = match existing {
            Some(l) => l,
            None => self.fetch_landing(session, login).await?,
        };
        let mut dom = Dom::parse_html(&landing.text);
        let form_selector = login.form.as_deref().unwrap_or("form");
        let form = selector::query(&dom, dom.root(), form_selector).map_err(fail)?.ok_or_else(|| {
            config(format!(
                "Login failed: no form found on {} using form selector {form_selector}",
                landing.url
            ))
        })?;
        if login.captcha.is_some()
            && self.setting_text("cardigannCaptcha").is_none_or(|c| c.trim().is_empty())
        {
            let dom_has = login
                .captcha
                .as_ref()
                .and_then(|c| selector::query(&dom, dom.root(), &c.selector).ok().flatten())
                .is_some();
            if dom_has {
                return Err(config("Found captcha during automatic login, aborting"));
            }
        }
        let mut pairs: Vec<(String, String)> = Vec::new();
        let set = |pairs: &mut Vec<(String, String)>, k: String, v: String| {
            if let Some(slot) = pairs.iter_mut().find(|(n, _)| *n == k) {
                slot.1 = v;
            } else {
                pairs.push((k, v));
            }
        };
        for input in selector::query_all(&dom, form, "input").map_err(fail)? {
            let Some(name) = dom.attr(input, "name").map(str::to_string) else { continue };
            if dom.attr(input, "disabled").is_some() {
                continue;
            }
            let kind = dom.attr(input, "type").unwrap_or("text").to_ascii_lowercase();
            if (kind == "checkbox" || kind == "radio") && dom.attr(input, "checked").is_none() {
                continue;
            }
            set(&mut pairs, name, dom.attr(input, "value").unwrap_or("").to_string());
        }
        let mut submit = dom.attr(form, "action").unwrap_or("").to_string();
        if let Some(s) = &login.submit_path {
            submit = s.clone();
        }
        for (key, value) in &login.inputs {
            let value = template::apply(value.as_deref().unwrap_or(""), vars, None)?;
            let mut name = key.clone();
            if login.selectors {
                let el = selector::query(&dom, dom.root(), key)
                    .map_err(fail)?
                    .ok_or_else(|| config(format!("Login failed: no input found using selector {key}")))?;
                name = dom.attr(el, "name").unwrap_or("").to_string();
            }
            set(&mut pairs, name, value);
        }
        let top = dom.document_element().unwrap_or(dom.root());
        for (key, sel) in &login.selector_inputs {
            let value = self
                .handle_selector(sel, &mut dom, top, vars, !sel.optional, now)
                .map_err(|e| config(format!("Error while parsing selector input={key}: {e}")))?;
            match value {
                None if sel.optional => continue,
                v => set(&mut pairs, key.clone(), v.unwrap_or_default()),
            }
        }
        let mut get_pairs: Vec<(String, String)> = Vec::new();
        for (key, sel) in &login.get_selector_inputs {
            let value = self
                .handle_selector(sel, &mut dom, top, vars, !sel.optional, now)
                .map_err(|e| config(format!("Error while parsing get selector input={key}: {e}")))?;
            match value {
                None if sel.optional => continue,
                v => set(&mut get_pairs, key.clone(), v.unwrap_or_default()),
            }
        }
        if !get_pairs.is_empty() {
            submit = format!("{submit}?{}", query_string(&get_pairs, encoding_rs::UTF_8, "&"));
        }
        let submit_url = resolve(&landing.url, &submit)?.to_string();
        let mut jar = landing.cookies.clone();
        if selector::query(&dom, dom.root(), "script[src*=\"simpleCaptcha\"]").map_err(fail)?.is_some() {
            let url = resolve(&self.site_link, "simpleCaptcha.php?numImages=1")?;
            let mut req = HttpRequest::get(url.as_str());
            req.cookies = cookie_header(&jar);
            for (k, v) in headers {
                req.set_header(k, v);
            }
            req.set_header("Referer", &landing.url);
            req.timeout = Some(session.timeout);
            self.apply_common(&mut req);
            let response = session.http.send(&req).await?;
            if !jar.is_empty() {
                merge_cookies(&mut jar, response.set_cookies());
            }
            let parsed: Json = serde_json::from_slice(&response.body)
                .map_err(|e| fail(format!("simpleCaptcha answer: {e}")))?;
            let hash = parsed["images"][0]["hash"]
                .as_str()
                .map(str::to_string)
                .unwrap_or_else(|| parsed["images"][0]["hash"].to_string());
            set(&mut pairs, "captchaSelection".into(), hash);
            set(&mut pairs, "submitme".into(), "X".into());
        }
        if let Some(captcha) = &login.captcha
            && let Some(text) = self.setting_text("cardigannCaptcha").filter(|c| !c.trim().is_empty())
        {
            let mut input = captcha.input.clone();
            if login.selectors {
                let el =
                    selector::query(&dom, dom.root(), &captcha.input).map_err(fail)?.ok_or_else(|| {
                        config(format!("Login failed: no captcha input found using {}", captcha.input))
                    })?;
                input = dom.attr(el, "name").unwrap_or("").to_string();
            }
            set(&mut pairs, input, text);
        }
        let mut req = if dom.attr(form, "enctype") == Some("multipart/form-data") {
            let boundary = format!("---------------------------{}", now.timestamp_micros());
            let mut parts: Vec<String> = pairs
                .iter()
                .map(|(k, v)| {
                    format!("--{boundary}\r\nContent-Disposition: form-data; name=\"{k}\"\r\n\r\n{v}")
                })
                .collect();
            parts.push(format!("--{boundary}--"));
            let body = encoding::encode(&parts.join("\r\n"), self.encoding);
            HttpRequest::post(submit_url).body(&format!("multipart/form-data; boundary={boundary}"), body)
        } else {
            HttpRequest::post(submit_url).form(&pairs, self.encoding)
        };
        req.cookies = cookie_header(&jar);
        for (k, v) in headers {
            req.set_header(k, v);
        }
        req.set_header("Referer", &landing.url);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        self.apply_common(&mut req);
        let response = session.http.send(&req).await?;
        self.check_for_error(&response, &login.error, vars, now)?;
        Ok(SessionUpdate { cookies: Some(None) })
    }

    // ----- downloads -------------------------------------------------------------------------

    fn match_selector(
        &self,
        text: &str,
        sel: &SelectorField,
        vars: &Variables,
        now: DateTime<Utc>,
    ) -> Result<Option<String>, IndexerError> {
        let selector_text = template::apply(sel.selector.as_deref().unwrap_or(""), vars, None)?;
        let dom = Dom::parse_html(text);
        let Some(el) = selector::query(&dom, dom.root(), &selector_text).map_err(fail)? else {
            return Ok(None);
        };
        let value = match &sel.attribute {
            Some(a) => dom
                .attr(el, a)
                .map(str::to_string)
                .ok_or_else(|| fail(format!("attribute {a:?} is not set")))?,
            None => dom.text(el),
        };
        self.apply_filters(&value, &sel.filters, vars, now).map(Some)
    }

    fn variables_from_uri(vars: &mut Variables, url: &Url, prefix: &str) {
        vars.set_text(&format!("{prefix}.AbsoluteUri"), url.as_str());
        vars.set_text(&format!("{prefix}.AbsolutePath"), url.path());
        vars.set_text(&format!("{prefix}.Scheme"), url.scheme());
        vars.set_text(&format!("{prefix}.Host"), url.host_str().unwrap_or(""));
        vars.set_text(
            &format!("{prefix}.Port"),
            url.port_or_known_default().map(|p| p.to_string()).unwrap_or_default(),
        );
        let path_and_query = match url.query() {
            Some(q) => format!("{}?{q}", url.path()),
            None => url.path().to_string(),
        };
        vars.set_text(&format!("{prefix}.PathAndQuery"), path_and_query);
        vars.set_text(&format!("{prefix}.Query"), url.query().map(|q| format!("?{q}")).unwrap_or_default());
        let mut seen: Vec<String> = Vec::new();
        for (k, v) in url.query_pairs() {
            if !seen.contains(&k.to_string()) {
                seen.push(k.to_string());
                vars.set_text(&format!("{prefix}.Query.{k}"), v.into_owned());
            }
        }
    }

    async fn find_download(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let now = session.now;
        let mut vars = self.base_variables(now);
        Self::variables_from_uri(&mut vars, link, ".DownloadUri");
        let headers = match &self.def.download {
            Some(d) if !d.headers.is_empty() => self.headers(&d.headers, &vars)?,
            _ => self.headers(&self.def.search.headers, &vars)?,
        };
        let cookies = self.cookies().or_else(|| session.cookies.clone());
        let make = |url: &str, method: Method| -> HttpRequest {
            let mut r = HttpRequest::get(url);
            r.method = method;
            r.cookies = cookies.clone();
            for (k, v) in &headers {
                r.set_header(k, v);
            }
            r.timeout = Some(session.timeout);
            r.follow_redirects = true;
            self.apply_common(&mut r);
            r
        };
        let Some(download) = &self.def.download else { return Ok(make(link.as_str(), Method::GET)) };
        let method = if download.method.as_deref() == Some("post") { Method::POST } else { Method::GET };
        let mut last: Option<HttpResponse> = None;
        if let Some(before) = &download.before {
            let mut path = before.path.clone().unwrap_or_default();
            if let Some(ps) = &before.path_selector {
                let response = session.http.send(&make(link.as_str(), Method::GET)).await?;
                path =
                    self.match_selector(&response.text(self.encoding), ps, &vars, now)?.unwrap_or_default();
            }
            let url = resolve(&self.site_link, &template::apply(&path, &vars, None)?)?;
            let post = before.method.as_deref().is_some_and(|m| m.eq_ignore_ascii_case("post"));
            let mut pairs = Vec::new();
            for (k, v) in &before.inputs {
                pairs.push((k.clone(), template::apply(v.as_deref().unwrap_or(""), &vars, None)?));
            }
            let mut url = url.to_string();
            let mut req = if post {
                make(&url, Method::POST).form(&pairs, self.encoding)
            } else {
                if !pairs.is_empty() {
                    if !url.contains('?') {
                        url.push('?');
                    }
                    url.push_str(&query_string(&pairs, self.encoding, &before.query_separator));
                }
                make(&url, Method::GET)
            };
            req.follow_redirects = false;
            req.set_header("Referer", link.as_str());
            last = Some(session.http.send(&req).await?);
        }
        if let Some(infohash) = &download.infohash {
            let attempt = async {
                let response = match (&last, infohash.use_before_response && download.before.is_some()) {
                    (Some(r), true) => r.clone(),
                    _ => session.http.send(&make(link.as_str(), Method::GET)).await?,
                };
                let text = response.text(self.encoding);
                let hash = match &infohash.hash {
                    Some(h) => self.match_selector(&text, h, &vars, now)?,
                    None => None,
                }
                .ok_or_else(|| fail("InfoHash selectors didn't match hash."))?;
                let title = match &infohash.title {
                    Some(t) => self.match_selector(&text, t, &vars, now)?,
                    None => None,
                }
                .ok_or_else(|| fail("InfoHash selectors didn't match title."))?;
                let magnet = magnet::build_public(&hash, &title)
                    .ok_or_else(|| fail(format!("{hash:?} is not an info hash")))?;
                Ok::<_, IndexerError>(magnet)
            };
            match attempt.await {
                Ok(magnet) => {
                    let mut r = make(&magnet, method.clone());
                    r.url = magnet;
                    return Ok(r);
                }
                Err(e) => tracing::warn!(indexer = %self.def.id, error = %e, "the infohash block failed"),
            }
        } else if !download.selectors.is_empty() {
            for sel in &download.selectors {
                let attempt = async {
                    let response = match (&last, sel.use_before_response && download.before.is_some()) {
                        (Some(r), true) => r.clone(),
                        _ => session.http.send(&make(link.as_str(), Method::GET)).await?,
                    };
                    let Some(href) = self.match_selector(&response.text(self.encoding), sel, &vars, now)?
                    else {
                        return Ok(None);
                    };
                    let target = resolve(link.as_str(), &href)?;
                    if target.scheme() != "magnet" && self.def.test_link_torrent {
                        let test = session.http.send(&make(target.as_str(), Method::GET)).await?;
                        if test.body.first().is_some_and(|b| *b != b'd') {
                            return Ok(None);
                        }
                    }
                    Ok::<_, IndexerError>(Some(target))
                };
                match attempt.await {
                    Ok(Some(target)) => return Ok(make(target.as_str(), method.clone())),
                    Ok(None) => {}
                    Err(e) => {
                        tracing::warn!(indexer = %self.def.id, error = %e, "a download selector failed; trying the next")
                    }
                }
            }
            return Err(IndexerError::Download("the definition's download selectors did not match".into()));
        }
        Ok(make(link.as_str(), method))
    }
}

#[async_trait]
impl Indexer for Cardigann {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn rate_limit(&self) -> Duration {
        let base = Duration::from_secs(2);
        match self.def.request_delay {
            Some(d) if d > base.as_secs_f64() => Duration::from_secs_f64(d),
            _ => base,
        }
    }

    fn page_size(&self) -> usize {
        1
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        Ok(vec![vec![self.search_requests(query, Utc::now())?]])
    }

    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        self.parse_response(request, response, now)
    }

    fn cookies(&self) -> Option<String> {
        self.setting_text("cookie").filter(|c| !c.trim().is_empty())
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        self.check_login_needed(response)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        self.do_login(session).await
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        self.find_download(session, link).await
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        let cleaned = indexer::cleanup(Protocol::Torrent, releases);
        if self.def.search.rows.selector.filters.iter().any(|f| f.name == "andmatch") {
            indexer::filter_by_query(cleaned, query)
        } else {
            cleaned
        }
    }
}
