//! Torrent RSS feeds read as Prowlarr's `RssParser`, `TorrentRssParser` and
//! `EzrssTorrentRssParser` read them: each item's link or enclosure, size from the enclosure,
//! an element or the description, seeders and peers from the description.

use std::sync::LazyLock;

use roxmltree::{Document, Node, ParsingOptions};
use sha1::Digest;

use super::common::category;
use crate::cardigann::dom::declares_entities;
use crate::http::HttpResponse;
use crate::indexer::IndexerError;
use crate::magnet;
use crate::model::Release;
use crate::newznab::{MAGNET_MIME, TORRENT_MIME, clean_xml, parse_feed_date};

/// The namespace of EZRSS feeds.
pub(super) const EZRSS_NS: &str = "http://xmlns.ezrss.it/0.1/";

/// How the items of a feed are read.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct TorrentRssParser {
    /// Reads the EZRSS elements (`infoHash`, `magnetURI`, `contentLength`, `seeds`, `peers`).
    pub ezrss: bool,
    /// Uses the `guid` element as the release's page.
    pub use_guid_info_url: bool,
    /// Downloads from the torrent enclosure instead of the `link` element.
    pub use_enclosure_url: bool,
    /// Takes the size from the torrent enclosure's length.
    pub use_enclosure_length: bool,
    /// Reads "Size: 1.3 GB" or "1.3 GB" in the description as the size.
    pub parse_size_in_description: bool,
    /// Reads seeders, leechers and peers in the description.
    pub parse_seeders_in_description: bool,
    /// The element that holds the size, when the other ways find none.
    pub size_element_name: Option<String>,
    /// The size in MB of releases the feed gives none for.
    pub default_release_size: Option<f64>,
    /// Seeders and peers of releases the feed gives none for.
    pub default_release_seeders: Option<i32>,
}

/// Why an item was not read.
enum ItemError {
    /// The whole feed cannot be read.
    Unsupported(String),
    /// Only this item is left out.
    Skip(String),
}

fn skip(why: impl std::fmt::Display) -> ItemError {
    ItemError::Skip(why.to_string())
}

/// An enclosure of an item.
#[derive(Debug, Clone)]
pub(super) struct Enclosure {
    pub url: Option<String>,
    pub kind: Option<String>,
    pub length: i64,
}

/// A child element without a namespace.
pub(super) fn child<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Option<Node<'a, 'i>> {
    node.children()
        .find(|c| c.is_element() && c.tag_name().name() == name && c.tag_name().namespace().is_none())
}

/// `XElement.Value`: the text of an element and everything in it.
pub(super) fn value(node: Node<'_, '_>) -> String {
    node.descendants().filter(|n| n.is_text()).filter_map(|n| n.text()).collect()
}

fn child_value(node: Node<'_, '_>, name: &str) -> Option<String> {
    child(node, name).map(value)
}

/// `FindDecendants(name).SingleOrDefault()`: the one element below `node` of that local name in
/// any namespace and case; more than one is an error.
fn single_descendant<'a, 'i>(node: Node<'a, 'i>, name: &str) -> Result<Option<Node<'a, 'i>>, ItemError> {
    let mut found = node
        .descendants()
        .skip(1)
        .filter(|n| n.is_element() && n.tag_name().name().eq_ignore_ascii_case(name));
    let first = found.next();
    if first.is_some() && found.next().is_some() {
        return Err(skip(format!("the item has more than one {name} element")));
    }
    Ok(first)
}

fn int_value<T: std::str::FromStr>(node: Node<'_, '_>) -> Result<T, ItemError> {
    let text = value(node);
    text.trim().parse().map_err(|_| skip(format!("{text:?} is not a number")))
}

/// The items of a feed's channel.
pub(super) fn items<'a, 'i>(doc: &'a Document<'i>) -> Vec<Node<'a, 'i>> {
    let Some(channel) = child(doc.root_element(), "channel") else { return Vec::new() };
    channel
        .children()
        .filter(|c| c.is_element() && c.tag_name().name() == "item" && c.tag_name().namespace().is_none())
        .collect()
}

/// The feed as XML, cleaned of entities and characters XML does not know.
pub(super) fn load(response: &HttpResponse) -> Result<String, IndexerError> {
    Ok(clean_xml(&response.text(encoding_rs::UTF_8)))
}

pub(super) fn parse_document(text: &str) -> Result<Document<'_>, IndexerError> {
    if declares_entities(text) {
        return Err(IndexerError::Parse(
            "the feed declares XML entities of its own, which are not read".into(),
        ));
    }
    Document::parse_with_options(text, ParsingOptions { allow_dtd: true, ..ParsingOptions::default() })
        .map_err(|e| IndexerError::Parse(format!("the feed is not XML: {e}")))
}

/// The enclosures of an item.
pub(super) fn enclosures(item: Node<'_, '_>) -> Vec<Enclosure> {
    item.children()
        .filter(|c| {
            c.is_element() && c.tag_name().name() == "enclosure" && c.tag_name().namespace().is_none()
        })
        .map(|e| Enclosure {
            url: e.attribute("url").map(str::to_string),
            kind: e.attribute("type").map(str::to_string),
            length: e.attribute("length").and_then(|l| l.trim().parse().ok()).unwrap_or(0),
        })
        .collect()
}

/// The enclosure of one of the preferred types, the first type first.
pub(super) fn preferred(list: Vec<Enclosure>, mimes: &[&str]) -> Option<Enclosure> {
    mimes.iter().find_map(|m| list.iter().find(|e| e.kind.as_deref() == Some(*m)).cloned())
}

/// An address of the feed made absolute against the feed's own.
pub(super) fn parse_url(base: &url::Url, value: Option<&str>) -> Option<String> {
    let value = value?.trim();
    if value.is_empty() {
        return None;
    }
    base.join(value).ok().map(|u| u.to_string())
}

/// `RssParser.ParseSize`: a size in the text, units binary unless told otherwise.
pub(super) fn parse_size(text: &str, default_to_binary: bool) -> Result<i64, String> {
    // Prowlarr's expression is `(?<value>(?<!\.\d*)(?:\d+,)*\d+(?:\.\d{1,3})?)\W?(?<unit>[KMG]i?B)(?![\w/])`;
    // its look-behind and look-ahead are checked by hand around each match.
    static SIZE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"(?i)(?P<value>(?:\d+,)*\d+(?:\.\d{1,3})?)\W?(?P<unit>[KMG]i?B)")
            .unwrap_or_else(|e| panic!("{e}"))
    });
    if text.trim().is_empty() {
        return Ok(0);
    }
    if text.chars().all(|c| c.is_ascii_digit()) {
        return text.parse().map_err(|_| format!("{text:?} is not a size"));
    }
    let mut from = 0;
    let caps = loop {
        let Some(caps) = SIZE.captures_at(text, from) else { return Ok(0) };
        let Some(whole) = caps.get(0) else { return Ok(0) };
        let inside_fraction =
            text[..whole.start()].trim_end_matches(|c: char| c.is_ascii_digit()).ends_with('.');
        let word_follows =
            text[whole.end()..].chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_' || c == '/');
        if !inside_fraction && !word_follows {
            break caps;
        }
        from = whole.start() + text[whole.start()..].chars().next().map_or(1, char::len_utf8);
    };
    let number: f64 = caps
        .name("value")
        .map(|v| v.as_str().replace(',', ""))
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("{text:?} is not a size"))?;
    let unit = caps.name("unit").map(|u| u.as_str().to_lowercase()).unwrap_or_default();
    let bytes = |power: i32, binary: bool| {
        let prefix: f64 = if binary { 1024.0 } else { 1000.0 };
        (number * prefix.powi(power)).round_ties_even() as i64
    };
    Ok(match unit.as_str() {
        "kb" => bytes(1, default_to_binary),
        "mb" => bytes(2, default_to_binary),
        "gb" => bytes(3, default_to_binary),
        "kib" => bytes(1, true),
        "mib" => bytes(2, true),
        "gib" => bytes(3, true),
        _ => number as i64,
    })
}

/// A stand-in guid for an item without one.
fn stand_in_guid(item: Node<'_, '_>) -> String {
    let mut hasher = sha1::Sha1::new();
    for name in ["title", "link", "description", "pubDate"] {
        hasher.update(child_value(item, name).unwrap_or_default().as_bytes());
        hasher.update([0]);
    }
    for e in enclosures(item) {
        hasher.update(e.url.unwrap_or_default().as_bytes());
    }
    let hash: String = hasher.finalize().iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hash[0..8], &hash[8..12], &hash[12..16], &hash[16..20], &hash[20..32])
}

/// A count in a description, such as "Seeders: 12" or "12 seeders".
fn count(text: &str, re: &regex::Regex) -> Option<Result<i32, ItemError>> {
    let caps = re.captures(text)?;
    let digits = caps.name("a").or_else(|| caps.name("b"))?.as_str();
    Some(digits.parse().map_err(|_| skip(format!("{digits:?} is not a number"))))
}

static SEEDERS: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)Seeders?:\s+(?P<a>\d+)|(?P<b>\d+)\s+seeders?").unwrap_or_else(|e| panic!("{e}"))
});
static LEECHERS: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)Leechers?:\s+(?P<a>\d+)|(?P<b>\d+)\s+leechers?").unwrap_or_else(|e| panic!("{e}"))
});
static PEERS: LazyLock<regex::Regex> = LazyLock::new(|| {
    regex::Regex::new(r"(?i)Peers?:\s+(?P<a>\d+)|(?P<b>\d+)\s+peers?").unwrap_or_else(|e| panic!("{e}"))
});

impl TorrentRssParser {
    /// The parser of EZRSS feeds.
    pub fn ezrss() -> Self {
        Self {
            ezrss: true,
            use_guid_info_url: true,
            use_enclosure_url: true,
            use_enclosure_length: false,
            ..Self::default()
        }
    }

    fn enclosure(item: Node<'_, '_>) -> Option<Enclosure> {
        preferred(enclosures(item), &[TORRENT_MIME, MAGNET_MIME])
    }

    fn download_url(&self, item: Node<'_, '_>, base: &url::Url) -> Option<String> {
        if self.use_enclosure_url {
            return Self::enclosure(item).and_then(|e| parse_url(base, e.url.as_deref()));
        }
        parse_url(base, child_value(item, "link").as_deref())
    }

    fn magnet_url(
        &self,
        item: Node<'_, '_>,
        download_url: Option<&str>,
    ) -> Result<Option<String>, ItemError> {
        if self.ezrss {
            return Ok(single_descendant(item, "magnetURI")?.map(value));
        }
        Ok(download_url.filter(|u| u.starts_with("magnet:")).map(str::to_string))
    }

    fn info_hash(&self, item: Node<'_, '_>, magnet_url: Option<&str>) -> Result<Option<String>, ItemError> {
        if self.ezrss {
            return Ok(single_descendant(item, "infoHash")?.map(value));
        }
        Ok(magnet_url.and_then(magnet::info_hash).and_then(|h| magnet::normalize_hash(&h)))
    }

    fn size(&self, item: Node<'_, '_>) -> Result<i64, ItemError> {
        if self.ezrss
            && let Some(length) = single_descendant(item, "contentLength")?
        {
            return int_value(length);
        }
        let mut size = if self.use_enclosure_length {
            Self::enclosure(item).map_or(0, |e| e.length)
        } else if self.parse_size_in_description
            && let Some(description) = child_value(item, "description")
        {
            parse_size(&description, true).map_err(skip)?
        } else {
            0
        };
        if size == 0
            && let Some(name) = self.size_element_name.as_deref().filter(|n| !n.trim().is_empty())
            && let Some(element) = single_descendant(item, name)?
        {
            size = parse_size(&value(element), true).map_err(skip)?;
        }
        if size == 0
            && let Some(default) = self.default_release_size.filter(|d| *d > 0.0)
        {
            return Ok((default * 1024.0 * 1024.0) as i64);
        }
        Ok(size)
    }

    fn seeders(&self, item: Node<'_, '_>) -> Result<Option<i32>, ItemError> {
        if self.ezrss
            && let Some(seeds) = single_descendant(item, "seeds")?
        {
            return int_value(seeds).map(Some);
        }
        if self.parse_seeders_in_description
            && let Some(description) = child_value(item, "description")
        {
            if let Some(seeders) = count(&description, &SEEDERS) {
                return seeders.map(Some);
            }
            if let (Some(peers), Some(leechers)) =
                (count(&description, &PEERS), count(&description, &LEECHERS))
            {
                return Ok(Some(peers? - leechers?));
            }
        }
        Ok(self.default_release_seeders)
    }

    fn peers(&self, item: Node<'_, '_>) -> Result<Option<i32>, ItemError> {
        if self.ezrss
            && let Some(peers) = single_descendant(item, "peers")?
        {
            return int_value(peers).map(Some);
        }
        if self.parse_seeders_in_description
            && let Some(description) = child_value(item, "description")
        {
            if let Some(peers) = count(&description, &PEERS) {
                return peers.map(Some);
            }
            if let (Some(seeders), Some(leechers)) =
                (count(&description, &SEEDERS), count(&description, &LEECHERS))
            {
                return Ok(Some(seeders? + leechers?));
            }
        }
        Ok(self.default_release_seeders)
    }

    fn item(&self, item: Node<'_, '_>, base: &url::Url) -> Result<Release, ItemError> {
        let guid = child_value(item, "guid").unwrap_or_else(|| stand_in_guid(item));
        let title = child_value(item, "title").unwrap_or_else(|| "Unknown".into());
        let date = child_value(item, "pubDate").filter(|d| !d.trim().is_empty()).ok_or_else(|| {
            ItemError::Unsupported(
                "Each item in the RSS feed must have a pubDate element with a valid publish date.".into(),
            )
        })?;
        let publish_date = parse_feed_date(&date).ok_or_else(|| skip(format!("Unable to parse {date}")))?;
        let download_url = self.download_url(item, base);
        let info_url =
            if self.use_guid_info_url { parse_url(base, child_value(item, "guid").as_deref()) } else { None };
        let size = self.size(item).map_err(|e| match e {
            ItemError::Skip(_) => skip(format!("Unable to parse size from: {title}")),
            other => other,
        })?;
        let magnet_url = self.magnet_url(item, download_url.as_deref())?;
        let info_hash = self.info_hash(item, magnet_url.as_deref())?;
        Ok(Release {
            guid: Some(guid),
            title: Some(title),
            description: child_value(item, "description"),
            publish_date: Some(publish_date),
            download_url,
            info_url,
            comment_url: parse_url(base, child_value(item, "comments").as_deref()),
            categories: vec![category(8000)],
            size: Some(size),
            info_hash,
            magnet_url,
            seeders: self.seeders(item)?,
            peers: self.peers(item)?,
            ..Release::default()
        })
    }

    /// Reads the releases of a feed.
    pub fn parse(&self, response: &HttpResponse) -> Result<Vec<Release>, IndexerError> {
        let checks_answer = if self.ezrss { response.is_error() } else { true };
        if checks_answer {
            if response.status != 200 {
                return Err(IndexerError::Status {
                    status: response.status,
                    message: format!(
                        "Indexer API call resulted in an unexpected StatusCode [{}]",
                        response.status
                    ),
                });
            }
            if response.content_type().is_some_and(|c| c.contains("text/html")) {
                return Err(IndexerError::Parse(
                    "Indexer responded with html content. Site is likely blocked or unavailable.".into(),
                ));
            }
        }
        let text = load(response)?;
        let doc = parse_document(&text)?;
        let items = items(&doc);
        if self.ezrss
            && items.len() == 1
            && child_value(items[0], "title").as_deref().unwrap_or("Unknown")
                == "No items exist - Try again later"
        {
            return Err(IndexerError::Parse("No results were found".into()));
        }
        let base = &response.request_url;
        let mut out = Vec::new();
        for item in items {
            match self.item(item, base) {
                Ok(r) => out.push(r),
                Err(ItemError::Unsupported(why)) => return Err(IndexerError::Parse(why)),
                Err(ItemError::Skip(why)) => {
                    tracing::error!(url = %response.request_url, error = %why, "An error occurred while processing feed item");
                }
            }
        }
        Ok(out)
    }

    /// Whether the feed's first item has an enclosure; `None` for a feed without items.
    pub fn first_item_has_enclosure(response: &HttpResponse) -> Result<Option<bool>, IndexerError> {
        let text = load(response)?;
        let doc = parse_document(&text)?;
        Ok(items(&doc).first().map(|item| child(*item, "enclosure").is_some()))
    }
}
