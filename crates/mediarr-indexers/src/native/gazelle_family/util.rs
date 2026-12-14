//! What the indexers of this group share: lenient JSON reading, query strings, site addresses,
//! settings fields, and the freeleech token handling of Gazelle downloads.

use chrono::{DateTime, Duration, NaiveDate, NaiveDateTime, Utc};
use serde_json::Value as Json;
use serde_json::json;

use crate::categories::{self, Category, CategoryMap};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{IndexerError, IndexerInfo, Session};
use crate::model::{Capabilities, Privacy, Protocol, Release, SearchParam};
use crate::native::NativeSettings;
use crate::search::SearchQuery;
use crate::service::{FieldOption, SchemaField};

/// A standard category by id.
pub(super) fn cat(id: u32) -> Category {
    categories::standard(id).unwrap_or_else(|| Category::new(id, ""))
}

/// A category map from `(tracker id, standard id, description)` entries.
pub(super) fn category_map(entries: &[(&str, u32, Option<&str>)]) -> CategoryMap {
    let mut map = CategoryMap::new();
    for (tracker, id, desc) in entries {
        map.add(tracker, cat(*id), *desc);
    }
    map
}

/// How a private torrent tracker presents itself, with Prowlarr's default capabilities.
pub(super) fn private_info(name: &str, description: &str, links: &[&str]) -> IndexerInfo {
    IndexerInfo {
        name: name.into(),
        description: description.into(),
        language: "en-US".into(),
        protocol: Protocol::Torrent,
        privacy: Privacy::Private,
        links: links.iter().map(|l| (*l).to_string()).collect(),
        legacy_links: Vec::new(),
        capabilities: Capabilities {
            limits_default: Some(100),
            limits_max: Some(100),
            search: vec![SearchParam::Q],
            ..Capabilities::default()
        },
        categories: CategoryMap::new(),
        supports_rss: true,
        supports_search: true,
        supports_pagination: false,
        supports_redirect: false,
    }
}

/// Puts the category map into the indexer's information and capabilities.
pub(super) fn set_categories(info: &mut IndexerInfo, map: CategoryMap) {
    info.capabilities.categories = map.tree(false);
    info.categories = map;
}

/// When freeleech tokens are spent on downloads.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TokenUse {
    Never,
    Preferred,
    Required,
}

impl TokenUse {
    pub(super) fn from_settings(settings: &NativeSettings) -> Self {
        match settings.int("useFreeleechToken") {
            Some(1) => TokenUse::Preferred,
            Some(2) => TokenUse::Required,
            _ => TokenUse::Never,
        }
    }

    /// Whether a download link asks for a token.
    pub(super) fn spends(self) -> bool {
        matches!(self, TokenUse::Preferred | TokenUse::Required)
    }
}

/// The `useFreeleechToken` setting.
pub(super) fn token_field() -> SchemaField {
    SchemaField::new("useFreeleechToken", "Use Freeleech Tokens", "select", json!(0))
        .help("When to use freeleech tokens")
        .options(vec![
            FieldOption { value: "0".into(), name: "Never (do not use tokens)".into() },
            FieldOption { value: "1".into(), name: "Preferred (use a token if possible)".into() },
            FieldOption {
                value: "2".into(),
                name: "Required (abort the download if unable to use a token)".into(),
            },
        ])
}

/// The username and password fields of a tracker login.
pub(super) fn credential_fields() -> Vec<SchemaField> {
    vec![
        SchemaField::new("username", "Username", "textbox", json!("")).help("Site Username"),
        SchemaField::new("password", "Password", "password", json!("")).help("Site Password").secret(),
    ]
}

/// A tracker's API key field.
pub(super) fn api_key_field(name: &str, help: &str) -> SchemaField {
    SchemaField::new(name, "API Key", "textbox", json!("")).help(help).secret()
}

/// A checkbox field.
pub(super) fn checkbox(name: &str, label: &str, help: &str) -> SchemaField {
    SchemaField::new(name, label, "checkbox", json!(false)).help(help)
}

/// A query string kept in order, as .NET's `NameValueCollection` keeps one.
#[derive(Debug, Clone, Default)]
pub(super) struct Params(Vec<(String, String)>);

impl Params {
    pub(super) fn new(pairs: &[(&str, &str)]) -> Self {
        Self(pairs.iter().map(|(k, v)| ((*k).to_string(), (*v).to_string())).collect())
    }

    /// Sets a parameter, keeping its place when it is already there.
    pub(super) fn set(&mut self, key: &str, value: impl Into<String>) {
        let value = value.into();
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some(pair) => pair.1 = value,
            None => self.0.push((key.to_string(), value)),
        }
    }

    pub(super) fn get(&self, key: &str) -> Option<&str> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v.as_str())
    }

    /// `key=value&...`, the values URL-encoded and the keys as they are.
    pub(super) fn query(&self) -> String {
        self.0
            .iter()
            .map(|(k, v)| format!("{k}={}", crate::cardigann::template::url_encode(v)))
            .collect::<Vec<_>>()
            .join("&")
    }
}

/// An address on the site: the path joined to the site address, with query parameters.
pub(super) fn site_url(base_url: &str, path: &str, query: &[(&str, &str)]) -> String {
    let mut out = format!("{}/{}", base_url.trim_end_matches('/'), path.trim_start_matches('/'));
    if !query.is_empty() {
        let mut serializer = url::form_urlencoded::Serializer::new(String::new());
        for (k, v) in query {
            serializer.append_pair(k, v);
        }
        out.push('?');
        out.push_str(&serializer.finish());
    }
    out
}

/// The `torrents.php?id=…&torrentid=…` page of a torrent of a group.
pub(super) fn torrent_page(base_url: &str, group_id: &str, torrent_id: &str) -> String {
    site_url(base_url, "torrents.php", &[("id", group_id), ("torrentid", torrent_id)])
}

/// A cover image: an address as it is, a path on the site joined to its address.
pub(super) fn poster_url(base_url: &str, cover: Option<&str>) -> Option<String> {
    let cover = cover.filter(|c| !c.is_empty())?;
    if cover.starts_with("http") {
        return Some(url::Url::parse(cover).map_or_else(|_| cover.to_string(), |u| u.to_string()));
    }
    Some(site_url(base_url, cover, &[]))
}

/// A member of a JSON object, its name matched without regard to case; `null` is no member.
pub(super) fn member<'a>(value: &'a Json, key: &str) -> Option<&'a Json> {
    let object = value.as_object()?;
    object
        .get(key)
        .or_else(|| object.iter().find(|(k, _)| k.eq_ignore_ascii_case(key)).map(|(_, v)| v))
        .filter(|v| !v.is_null())
}

/// A member as text; numbers and booleans as they are written.
pub(super) fn text(value: &Json, key: &str) -> Option<String> {
    match member(value, key)? {
        Json::String(s) => Some(s.clone()),
        Json::Number(n) => Some(n.to_string()),
        Json::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

/// A member as text, empty when it is missing.
pub(super) fn text_or_empty(value: &Json, key: &str) -> String {
    text(value, key).unwrap_or_default()
}

/// A member as text, `None` when it is missing or blank.
pub(super) fn present(value: &Json, key: &str) -> Option<String> {
    text(value, key).filter(|s| !s.trim().is_empty())
}

/// A member as a whole number, written as a number or as text.
pub(super) fn long(value: &Json, key: &str) -> Option<i64> {
    match member(value, key)? {
        Json::Number(n) => n.as_i64().or_else(|| n.as_f64().map(|f| f as i64)),
        Json::String(s) => {
            let s = s.trim();
            s.parse::<i64>().ok().or_else(|| s.parse::<f64>().ok().map(|f| f as i64))
        }
        Json::Bool(b) => Some(i64::from(*b)),
        _ => None,
    }
}

/// A member as a 32-bit whole number.
pub(super) fn int(value: &Json, key: &str) -> Option<i32> {
    long(value, key).and_then(|n| i32::try_from(n).ok())
}

/// A member as a boolean: `true`, a number other than 0, or `"true"`/`"1"`.
pub(super) fn flag(value: &Json, key: &str) -> bool {
    match member(value, key) {
        Some(Json::Bool(b)) => *b,
        Some(Json::Number(n)) => n.as_f64().is_some_and(|f| f != 0.0),
        Some(Json::String(s)) => matches!(s.trim().to_ascii_lowercase().as_str(), "true" | "1" | "yes"),
        _ => false,
    }
}

/// A time as the sites write it (`2021-03-04 05:06:07`); one without a zone is in the site's
/// zone, `offset_hours` ahead of UTC.
pub(super) fn site_time(value: &Json, key: &str, offset_hours: i64) -> Option<DateTime<Utc>> {
    let raw = text(value, key)?;
    parse_time(&raw, offset_hours)
}

/// As [`site_time`], for text.
pub(super) fn parse_time(raw: &str, offset_hours: i64) -> Option<DateTime<Utc>> {
    let raw = raw.trim();
    if raw.is_empty() {
        return None;
    }
    if let Ok(d) = DateTime::parse_from_rfc3339(raw) {
        return Some(d.with_timezone(&Utc));
    }
    let naive = [
        "%Y-%m-%d %H:%M:%S",
        "%Y-%m-%dT%H:%M:%S",
        "%Y-%m-%d %H:%M:%S%.f",
        "%Y-%m-%dT%H:%M:%S%.f",
        "%Y-%m-%d %H:%M",
    ]
    .iter()
    .find_map(|f| NaiveDateTime::parse_from_str(raw, f).ok())
    .or_else(|| NaiveDate::parse_from_str(raw, "%Y-%m-%d").ok().and_then(|d| d.and_hms_opt(0, 0, 0)))?;
    Some(naive.and_utc() - Duration::hours(offset_hours))
}

/// HTML entities decoded.
pub(super) fn html_decode(s: &str) -> String {
    crate::cardigann::filters::html_decode(s)
}

/// The search term of a TV search: the sanitized term with the season and episode.
pub(super) fn tv_search_string(query: &SearchQuery) -> String {
    format!("{} {}", query.sanitized_term(), query.episode_search_string()).trim().to_string()
}

/// The `error` an API answer gives, if it gives one.
fn error_message(response: &HttpResponse) -> Option<String> {
    let parsed: Json = serde_json::from_slice(&response.body).ok()?;
    text(&parsed, "error")
}

/// Checks that an answer is a JSON document with status 200 and reads it.
pub(super) fn json_answer(response: &HttpResponse) -> Result<Json, IndexerError> {
    if response.status != 200 {
        let why = error_message(response).unwrap_or_else(|| "Check the logs for more information.".into());
        return Err(IndexerError::Status {
            status: response.status,
            message: format!(
                "Unexpected response status {} code from indexer request: {why}",
                response.status
            ),
        });
    }
    let content_type = response.content_type().unwrap_or("");
    if !content_type.contains("application/json") {
        return Err(IndexerError::Parse(format!(
            "Unexpected response header {content_type} from indexer request, expected application/json"
        )));
    }
    serde_json::from_slice(&response.body).map_err(IndexerError::parse)
}

/// The browse results of a Gazelle `ajax.php` answer, when it succeeded.
pub(super) fn browse_results(document: &Json) -> Option<&Vec<Json>> {
    if text(document, "status").as_deref() != Some("success") {
        return None;
    }
    let response = member(document, "response")?;
    member(response, "results")?.as_array()
}

/// The categories of a Gazelle result: by the description the site gives, or its first category
/// when it gives none.
pub(super) fn gazelle_categories(map: &CategoryMap, category: Option<&str>) -> Vec<Category> {
    match category {
        Some(c) if !c.contains("Select Category") => map.from_tracker_desc(c),
        _ => map.from_tracker("1"),
    }
}

/// Newest first, as the Gazelle parsers order their results.
pub(super) fn newest_first(mut releases: Vec<Release>) -> Vec<Release> {
    releases.sort_by_key(|r| std::cmp::Reverse(r.publish_date));
    releases
}

/// The answers a site gives when a freeleech token cannot be used.
const TOKEN_REFUSALS: [&str; 4] = [
    "You do not have any freeleech tokens left.",
    "You do not have enough freeleech tokens",
    "This torrent is too large.",
    "You cannot use tokens here",
];

/// The link without its `usetoken` parameter.
fn without_token(link: &str) -> String {
    let Ok(mut url) = url::Url::parse(link) else { return link.to_string() };
    let kept: Vec<(String, String)> = url
        .query_pairs()
        .filter(|(k, _)| k != "usetoken")
        .map(|(k, v)| (k.into_owned(), v.into_owned()))
        .collect();
    if kept.is_empty() {
        url.set_query(None);
    } else {
        url.query_pairs_mut().clear().extend_pairs(kept.iter().map(|(k, v)| (k.as_str(), v.as_str())));
    }
    url.to_string()
}

/// With the token preferred, a download that asks for a token is tried first; when the site
/// refuses the token, the request without it is the one to make.
pub(super) async fn prefer_token(
    session: &Session,
    request: HttpRequest,
    token: TokenUse,
    rate_limit: std::time::Duration,
) -> Result<HttpRequest, IndexerError> {
    if token != TokenUse::Preferred
        || !request.url.split_once('?').is_some_and(|(_, q)| q.contains("usetoken=1"))
    {
        return Ok(request);
    }
    let mut probe = request.clone();
    probe.rate_limit = probe.rate_limit.max(rate_limit);
    probe.timeout = probe.timeout.or(Some(session.timeout));
    let answer = session.http.send(&probe).await?;
    if answer.body.first().is_some_and(|b| *b != b'd') {
        let html = String::from_utf8_lossy(&answer.body);
        if TOKEN_REFUSALS.iter().any(|m| html.contains(m)) {
            let mut plain = request;
            plain.url = without_token(&plain.url);
            return Ok(plain);
        }
    }
    Ok(request)
}
