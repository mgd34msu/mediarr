//! What the indexers of this group share: how they present themselves, search terms, query
//! strings, HTML selection, and the check of downloaded torrent files.

use scraper::{ElementRef, Selector};

use crate::cardigann::template::url_encode;
use crate::categories::{self, Category, CategoryMap};
use crate::http::HttpRequest;
use crate::indexer::{IndexerError, IndexerInfo, IndexerRequest};
use crate::model::{Capabilities, Privacy, Protocol, SearchParam};
use crate::search::SearchQuery;

pub(super) const ACCEPT_HTML: &str = "text/html";
pub(super) const ACCEPT_JSON: &str = "application/json";
pub(super) const ACCEPT_RSS: &str = "application/rss+xml, text/rss+xml, application/xml, text/xml";

/// A standard category by id.
pub(super) fn category(id: u32) -> Category {
    categories::standard(id).unwrap_or_else(|| Category::new(id, ""))
}

/// How an indexer presents itself, with the defaults of Prowlarr's `HttpIndexerBase`: English,
/// RSS and search, no pagination, no redirect.
pub(super) fn info(
    name: &str,
    description: &str,
    protocol: Protocol,
    privacy: Privacy,
    links: &[&str],
) -> IndexerInfo {
    IndexerInfo {
        name: name.into(),
        description: description.into(),
        language: "en-US".into(),
        protocol,
        privacy,
        links: strings(links),
        legacy_links: Vec::new(),
        capabilities: Capabilities::default(),
        categories: CategoryMap::new(),
        supports_rss: true,
        supports_search: true,
        supports_pagination: false,
        supports_redirect: false,
    }
}

pub(super) fn strings(list: &[&str]) -> Vec<String> {
    list.iter().map(|s| (*s).to_string()).collect()
}

/// Capabilities as Prowlarr's `IndexerCapabilities` starts them (basic search by term, limits
/// of 100) with the given search modes and categories.
pub(super) fn capabilities(
    tv: &[SearchParam],
    movie: &[SearchParam],
    music: &[SearchParam],
    book: &[SearchParam],
    categories: &CategoryMap,
) -> Capabilities {
    Capabilities {
        limits_max: Some(100),
        limits_default: Some(100),
        search: vec![SearchParam::Q],
        tv_search: tv.to_vec(),
        movie_search: movie.to_vec(),
        music_search: music.to_vec(),
        book_search: book.to_vec(),
        supports_raw_search: false,
        categories: categories.tree(false),
    }
}

/// `SanitizedTvSearchString`: the sanitized term followed by the season and episode.
pub(super) fn tv_search_string(query: &SearchQuery) -> String {
    format!("{} {}", query.sanitized_term(), query.episode_search_string()).trim().to_string()
}

/// `GetQueryString`: `name=value` pairs, the values URL-encoded.
pub(super) fn query_string(pairs: &[(&str, String)]) -> String {
    pairs.iter().map(|(k, v)| format!("{k}={}", url_encode(v))).collect::<Vec<_>>().join("&")
}

/// A GET request accepting the given type.
pub(super) fn get(url: String, accept: &str) -> IndexerRequest {
    IndexerRequest::new(HttpRequest::get(url).header("Accept", accept))
}

/// A selector written in the source.
pub(super) fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|e| panic!("{e:?}"))
}

/// `TextContent` of an element.
pub(super) fn text(el: ElementRef<'_>) -> String {
    el.text().collect()
}

/// The first element below `el` that matches.
pub(super) fn first<'a>(el: ElementRef<'a>, sel: &Selector) -> Option<ElementRef<'a>> {
    el.select(sel).next()
}

/// The error for an answer that is not 200 OK.
pub(super) fn unexpected_status(status: u16) -> IndexerError {
    IndexerError::Status {
        status,
        message: format!("Unexpected response status {status} code from indexer request"),
    }
}

/// The error for an answer of another type than JSON.
pub(super) fn expect_json(content_type: Option<&str>) -> Result<(), IndexerError> {
    match content_type {
        Some(ct) if ct.contains(ACCEPT_JSON) => Ok(()),
        other => Err(IndexerError::Parse(format!(
            "Unexpected response header {} from indexer request, expected {ACCEPT_JSON}",
            other.unwrap_or("")
        ))),
    }
}

/// A bencoded value, as far as the check of a torrent file needs it.
enum Bencode<'a> {
    Int,
    Bytes(&'a [u8]),
    List,
    Dict(Vec<(&'a [u8], Bencode<'a>)>),
}

fn position(data: &[u8], from: usize, byte: u8) -> Result<usize, &'static str> {
    data.get(from..)
        .and_then(|rest| rest.iter().position(|b| *b == byte))
        .map(|i| from + i)
        .ok_or("unexpected end of data")
}

fn decode<'a>(data: &'a [u8], pos: &mut usize, depth: usize) -> Result<Bencode<'a>, &'static str> {
    if depth > 64 {
        return Err("values are nested too deeply");
    }
    match data.get(*pos) {
        Some(b'i') => {
            let end = position(data, *pos + 1, b'e')?;
            let digits =
                std::str::from_utf8(&data[*pos + 1..end]).map_err(|_| "an integer is not a number")?;
            digits.parse::<i128>().map_err(|_| "an integer is not a number")?;
            *pos = end + 1;
            Ok(Bencode::Int)
        }
        Some(b'l') => {
            *pos += 1;
            loop {
                match data.get(*pos) {
                    Some(b'e') => {
                        *pos += 1;
                        return Ok(Bencode::List);
                    }
                    Some(_) => {
                        decode(data, pos, depth + 1)?;
                    }
                    None => return Err("unexpected end of data"),
                }
            }
        }
        Some(b'd') => {
            *pos += 1;
            let mut entries = Vec::new();
            loop {
                match data.get(*pos) {
                    Some(b'e') => {
                        *pos += 1;
                        return Ok(Bencode::Dict(entries));
                    }
                    Some(_) => {
                        let Bencode::Bytes(key) = decode(data, pos, depth + 1)? else {
                            return Err("a dictionary key is not a string");
                        };
                        let value = decode(data, pos, depth + 1)?;
                        entries.push((key, value));
                    }
                    None => return Err("unexpected end of data"),
                }
            }
        }
        Some(b'0'..=b'9') => {
            let colon = position(data, *pos, b':')?;
            let len: usize = std::str::from_utf8(&data[*pos..colon])
                .ok()
                .and_then(|d| d.parse().ok())
                .ok_or("a string length is not a number")?;
            let start = colon + 1;
            let end = start.checked_add(len).ok_or("a string is too long")?;
            let bytes = data.get(start..end).ok_or("unexpected end of data")?;
            *pos = end;
            Ok(Bencode::Bytes(bytes))
        }
        Some(_) => Err("unexpected byte"),
        None => Err("unexpected end of data"),
    }
}

/// Checks that a file is a torrent: a bencoded dictionary with an `info` dictionary in it.
pub(super) fn validate_torrent(data: &[u8]) -> Result<(), IndexerError> {
    let fail = |why: &str| IndexerError::Download(format!("Invalid torrent file contents. Reason: {why}"));
    let mut pos = 0;
    let Bencode::Dict(entries) = decode(data, &mut pos, 0).map_err(fail)? else {
        return Err(fail("the file is not a bencoded dictionary"));
    };
    match entries.iter().find(|(k, _)| *k == b"info") {
        Some((_, Bencode::Dict(info))) if info.iter().any(|(k, _)| *k == b"piece length") => Ok(()),
        Some(_) => Err(fail("the info dictionary is incomplete")),
        None => Err(fail("the file has no info dictionary")),
    }
}
