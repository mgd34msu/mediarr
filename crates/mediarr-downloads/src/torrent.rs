//! Reading what is needed out of torrent files, magnet links and NZB files: the info hash a
//! torrent is known by in every client, the name a magnet link carries, and whether an NZB
//! file is one.

use sha1::{Digest, Sha1};

/// How deep lists and dictionaries may nest before a torrent file is refused.
const MAX_DEPTH: usize = 64;

/// Where one bencoded value ends, starting at `at`.
fn skip(data: &[u8], at: usize, depth: usize) -> Option<usize> {
    if depth > MAX_DEPTH {
        return None;
    }
    match *data.get(at)? {
        b'i' => {
            let end = data[at..].iter().position(|&b| b == b'e')?;
            Some(at + end + 1)
        }
        b'l' => {
            let mut pos = at + 1;
            while *data.get(pos)? != b'e' {
                pos = skip(data, pos, depth + 1)?;
            }
            Some(pos + 1)
        }
        b'd' => {
            let mut pos = at + 1;
            while *data.get(pos)? != b'e' {
                pos = skip(data, pos, depth + 1)?;
                pos = skip(data, pos, depth + 1)?;
            }
            Some(pos + 1)
        }
        b'0'..=b'9' => {
            let colon = data[at..].iter().position(|&b| b == b':')?;
            let len: usize = std::str::from_utf8(&data[at..at + colon]).ok()?.parse().ok()?;
            let start = at + colon + 1;
            let end = start.checked_add(len)?;
            (end <= data.len()).then_some(end)
        }
        _ => None,
    }
}

/// The bytes of a bencoded string at `at`, and where it ends.
fn string_at(data: &[u8], at: usize) -> Option<(&[u8], usize)> {
    let colon = data[at..].iter().position(|&b| b == b':')?;
    let len: usize = std::str::from_utf8(&data[at..at + colon]).ok()?.parse().ok()?;
    let start = at + colon + 1;
    let end = start.checked_add(len)?;
    Some((data.get(start..end)?, end))
}

/// The span of the value of `key` in the top-level dictionary of a torrent file.
fn top_level(data: &[u8], key: &[u8]) -> Option<(usize, usize)> {
    if data.first() != Some(&b'd') {
        return None;
    }
    let mut pos = 1;
    while *data.get(pos)? != b'e' {
        let (name, after) = string_at(data, pos)?;
        let end = skip(data, after, 1)?;
        if name == key {
            return Some((after, end));
        }
        pos = end;
    }
    None
}

/// The info hash of a torrent file, in upper-case hex, as every client names the torrent.
pub fn info_hash(torrent: &[u8]) -> crate::Result<String> {
    let (start, end) = top_level(torrent, b"info").ok_or_else(|| {
        crate::Error::ReleaseUnavailable("what the indexer sent is not a torrent file".into())
    })?;
    let digest = Sha1::digest(&torrent[start..end]);
    Ok(hex::encode_upper(digest))
}

/// The name a torrent file gives its content.
pub fn name(torrent: &[u8]) -> Option<String> {
    let (start, end) = top_level(torrent, b"info")?;
    let info = &torrent[start..end];
    let mut pos = 1;
    while *info.get(pos)? != b'e' {
        let (key, after) = string_at(info, pos)?;
        let value_end = skip(info, after, 1)?;
        if key == b"name" {
            let (value, _) = string_at(info, after)?;
            return Some(String::from_utf8_lossy(value).into_owned());
        }
        pos = value_end;
    }
    None
}

/// What a magnet link says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Magnet {
    /// Upper-case hex.
    pub hash: String,
    pub name: Option<String>,
    pub trackers: Vec<String>,
}

/// Reads a magnet link. Both forms of a version 1 info hash are taken (hex and base 32), and
/// a version 2 hash when there is no version 1 hash.
pub fn magnet(link: &str) -> crate::Result<Magnet> {
    let bad =
        || crate::Error::ReleaseUnavailable(format!("{link} is not a magnet link that names a torrent"));
    let url = url::Url::parse(link.trim()).map_err(|_| bad())?;
    if url.scheme() != "magnet" {
        return Err(bad());
    }
    let mut v1 = None;
    let mut v2 = None;
    let mut name = None;
    let mut trackers = Vec::new();
    for (key, value) in url.query_pairs() {
        match key.as_ref() {
            "xt" => {
                if let Some(hash) = value.strip_prefix("urn:btih:") {
                    v1 = match hash.len() {
                        40 if hash.bytes().all(|b| b.is_ascii_hexdigit()) => Some(hash.to_ascii_uppercase()),
                        32 => data_encoding::BASE32
                            .decode(hash.to_ascii_uppercase().as_bytes())
                            .ok()
                            .map(hex::encode_upper),
                        _ => None,
                    };
                } else if let Some(hash) = value.strip_prefix("urn:btmh:1220")
                    && hash.len() == 64
                    && hash.bytes().all(|b| b.is_ascii_hexdigit())
                {
                    v2 = Some(hash.to_ascii_uppercase());
                }
            }
            "dn" => name = Some(value.into_owned()),
            "tr" => trackers.push(value.into_owned()),
            _ => {}
        }
    }
    let hash = v1.or(v2).ok_or_else(bad)?;
    Ok(Magnet { hash, name, trackers })
}

/// Refuses what is not an NZB file with at least one file in it, as upstream does before a
/// usenet client is bothered with it.
pub fn check_nzb(file_name: &str, data: &[u8]) -> crate::Result<()> {
    let text = String::from_utf8_lossy(data);
    let refuse =
        |why: &str| crate::Error::ReleaseUnavailable(format!("{file_name} is not a usable NZB file: {why}"));
    // Entities of its own can make a small file expand to gigabytes. An NZB declares none.
    if text.contains("<!DOCTYPE") && text.contains("<!ENTITY") {
        return Err(refuse("it declares XML entities of its own, which are not read"));
    }
    // NZB files carry a DOCTYPE, which the XML reader refuses unless it is allowed.
    let options = roxmltree::ParsingOptions { allow_dtd: true, ..Default::default() };
    let doc = roxmltree::Document::parse_with_options(&text, options).map_err(|e| refuse(&e.to_string()))?;
    let root = doc.root_element();
    if !root.tag_name().name().eq_ignore_ascii_case("nzb") {
        return Err(refuse("its root element is not <nzb>"));
    }
    if !root.descendants().any(|n| n.tag_name().name().eq_ignore_ascii_case("file")) {
        return Err(refuse("it lists no files"));
    }
    Ok(())
}
