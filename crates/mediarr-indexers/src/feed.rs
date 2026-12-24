//! Each indexer as a Newznab or Torznab API of its own, for programs that speak it: the
//! capabilities document and search results as RSS.

use std::collections::HashMap;

use crate::categories::Category;
use crate::model::{Capabilities, IndexerFlag, Privacy, Protocol, SearchParam};
use crate::newznab::{NEWZNAB_NS, TORZNAB_NS};
use crate::search::{SearchQuery, SearchType};
use crate::service::ReleaseResource;

/// Text made safe inside XML.
pub fn escape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&apos;"),
            c if c.is_control() && !matches!(c, '\n' | '\r' | '\t') => {}
            c => out.push(c),
        }
    }
    out
}

fn params(list: &[SearchParam]) -> String {
    list.iter().map(|p| p.name()).collect::<Vec<_>>().join(",")
}

fn mode(out: &mut String, name: &str, list: &[SearchParam]) {
    let available = if list.is_empty() { "no" } else { "yes" };
    out.push_str(&format!("    <{name} available=\"{available}\" supportedParams=\"{}\" />\n", params(list)));
}

fn category(out: &mut String, c: &Category) {
    out.push_str(&format!("    <category id=\"{}\" name=\"{}\"", c.id, escape(&c.name)));
    if c.sub_categories.is_empty() {
        out.push_str(" />\n");
        return;
    }
    out.push_str(">\n");
    for s in &c.sub_categories {
        out.push_str(&format!("      <subcat id=\"{}\" name=\"{}\" />\n", s.id, escape(&s.name)));
    }
    out.push_str("    </category>\n");
}

/// The capabilities document of an indexer.
pub fn caps(caps: &Capabilities) -> String {
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<caps>\n");
    out.push_str(&format!("  <server title=\"Mediarr\" version=\"{}\" />\n", env!("CARGO_PKG_VERSION")));
    out.push_str(&format!(
        "  <limits default=\"{}\" max=\"{}\" />\n",
        caps.limits_default.unwrap_or(100),
        caps.limits_max.unwrap_or(100)
    ));
    out.push_str("  <searching>\n");
    let search = if caps.search.is_empty() { vec![SearchParam::Q] } else { caps.search.clone() };
    out.push_str(&format!(
        "    <search available=\"yes\" supportedParams=\"{}\"{} />\n",
        params(&search),
        if caps.supports_raw_search { " searchEngine=\"raw\"" } else { "" }
    ));
    mode(&mut out, "tv-search", &caps.tv_search);
    mode(&mut out, "movie-search", &caps.movie_search);
    mode(&mut out, "music-search", &caps.music_search);
    mode(&mut out, "audio-search", &caps.music_search);
    mode(&mut out, "book-search", &caps.book_search);
    out.push_str("  </searching>\n  <categories>\n");
    for c in &caps.categories {
        let indented = {
            let mut s = String::new();
            category(&mut s, c);
            s
        };
        out.push_str(&indented);
    }
    out.push_str("  </categories>\n</caps>\n");
    out
}

/// An error answer, as the APIs write them.
pub fn error(code: u32, description: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<error code=\"{code}\" description=\"{}\" />\n",
        escape(description)
    )
}

fn attr(out: &mut String, prefix: &str, name: &str, value: impl std::fmt::Display) {
    out.push_str(&format!(
        "      <{prefix}:attr name=\"{name}\" value=\"{}\" />\n",
        escape(&value.to_string())
    ));
}

/// The link a program fetches a release's file from: the short address each indexer has beside
/// its feed. The program may ask for it without any header, so the link carries the key.
fn download_link(link: &str, base: &str, key: Option<&str>) -> String {
    let link = link.strip_prefix("indexer/").unwrap_or(link);
    match key.zip(link.split_once('?')) {
        Some((key, (path, query))) => {
            format!("{base}{path}?apikey={}&{query}", crate::cardigann::template::url_encode(key))
        }
        None => format!("{base}{link}"),
    }
}

/// Search results as RSS. `base` is the address Mediarr is served at, `key` the API key the
/// feed was asked for with.
pub fn results(
    title: &str,
    protocol: Protocol,
    releases: &[ReleaseResource],
    base: &str,
    key: Option<&str>,
) -> String {
    let (prefix, ns) =
        if protocol == Protocol::Usenet { ("newznab", NEWZNAB_NS) } else { ("torznab", TORZNAB_NS) };
    let mut out = String::from("<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n");
    out.push_str(&format!("<rss version=\"2.0\" xmlns:atom=\"http://www.w3.org/2005/Atom\" xmlns:{prefix}=\"{ns}\">\n  <channel>\n"));
    out.push_str(&format!(
        "    <title>{}</title>\n    <description>{} through Mediarr</description>\n",
        escape(title),
        escape(title)
    ));
    for r in releases {
        let rel = &r.release;
        let link = r.proxied_download_url.as_deref().map(|l| download_link(l, base, key)).unwrap_or_default();
        out.push_str("    <item>\n");
        out.push_str(&format!("      <title>{}</title>\n", escape(rel.title.as_deref().unwrap_or(""))));
        out.push_str(&format!(
            "      <guid isPermaLink=\"true\">{}</guid>\n",
            escape(rel.guid.as_deref().unwrap_or(""))
        ));
        out.push_str(&format!(
            "      <type>{}</type>\n",
            if r.privacy == Privacy::Public { "public" } else { "private" }
        ));
        if let Some(c) = rel.info_url.as_deref().or(rel.comment_url.as_deref()) {
            out.push_str(&format!("      <comments>{}</comments>\n", escape(c)));
        }
        if let Some(d) = rel.publish_date {
            // The offset has four digits: strict RSS readers take no shorter one.
            out.push_str(&format!("      <pubDate>{}</pubDate>\n", d.format("%a, %d %b %Y %H:%M:%S +0000")));
        }
        if let Some(s) = rel.size {
            out.push_str(&format!("      <size>{s}</size>\n"));
        }
        if let Some(d) = rel.description.as_deref() {
            out.push_str(&format!("      <description>{}</description>\n", escape(d)));
        }
        out.push_str(&format!("      <link>{}</link>\n", escape(&link)));
        for c in &rel.categories {
            out.push_str(&format!("      <category>{}</category>\n", c.id));
        }
        let mime =
            if protocol == Protocol::Usenet { "application/x-nzb" } else { "application/x-bittorrent" };
        out.push_str(&format!(
            "      <enclosure url=\"{}\" length=\"{}\" type=\"{mime}\" />\n",
            escape(&link),
            rel.size.unwrap_or(0)
        ));
        for c in &rel.categories {
            attr(&mut out, prefix, "category", c.id);
        }
        if rel.imdb_id > 0 {
            attr(&mut out, prefix, "imdb", format!("{:07}", rel.imdb_id));
            attr(&mut out, prefix, "imdbid", format!("tt{:07}", rel.imdb_id));
        }
        for (name, v) in [
            ("tmdbid", rel.tmdb_id),
            ("tvdbid", rel.tvdb_id),
            ("rageid", rel.tv_rage_id),
            ("tvmazeid", rel.tv_maze_id),
            ("traktid", rel.trakt_id),
            ("doubanid", rel.douban_id),
        ] {
            if v > 0 {
                attr(&mut out, prefix, name, v);
            }
        }
        if rel.year > 0 {
            attr(&mut out, prefix, "year", rel.year);
        }
        for g in &rel.genres {
            attr(&mut out, prefix, "genre", g);
        }
        for l in &rel.languages {
            attr(&mut out, prefix, "language", l);
        }
        for l in &rel.subs {
            attr(&mut out, prefix, "subs", l);
        }
        for (name, v) in [
            ("author", &rel.author),
            ("booktitle", &rel.book_title),
            ("artist", &rel.artist),
            ("album", &rel.album),
            ("label", &rel.label),
            ("track", &rel.track),
        ] {
            if let Some(v) = v.as_deref() {
                attr(&mut out, prefix, name, v);
            }
        }
        if let Some(p) = rel.poster_url.as_deref() {
            attr(&mut out, prefix, "coverurl", p);
        }
        if let Some(n) = rel.files {
            attr(&mut out, prefix, "files", n);
        }
        if let Some(n) = rel.grabs {
            attr(&mut out, prefix, "grabs", n);
        }
        if protocol == Protocol::Torrent {
            if let Some(s) = rel.seeders {
                attr(&mut out, prefix, "seeders", s);
            }
            if let Some(p) = rel.peers {
                attr(&mut out, prefix, "peers", p);
            }
            if let Some(h) = rel.info_hash.as_deref() {
                attr(&mut out, prefix, "infohash", h);
            }
            if let Some(m) = rel.magnet_url.as_deref() {
                attr(&mut out, prefix, "magneturl", m);
            }
            if let Some(f) = rel.download_volume_factor {
                attr(&mut out, prefix, "downloadvolumefactor", f);
            }
            if let Some(f) = rel.upload_volume_factor {
                attr(&mut out, prefix, "uploadvolumefactor", f);
            }
            if let Some(f) = rel.minimum_ratio {
                attr(&mut out, prefix, "minimumratio", f);
            }
            if let Some(f) = rel.minimum_seed_time {
                attr(&mut out, prefix, "minimumseedtime", f);
            }
        }
        for flag in &rel.indexer_flags {
            let tag = match flag {
                IndexerFlag::Internal => "internal",
                IndexerFlag::Scene => "scene",
                IndexerFlag::FreeLeech => "freeleech",
                IndexerFlag::HalfLeech => "halfleech",
                IndexerFlag::DoubleUpload => "doubleupload",
                IndexerFlag::NeutralLeech => "neutralleech",
                IndexerFlag::Exclusive => "exclusive",
            };
            attr(&mut out, prefix, "tag", tag);
        }
        out.push_str("    </item>\n");
    }
    out.push_str("  </channel>\n</rss>\n");
    out
}

fn number<T: std::str::FromStr>(params: &HashMap<String, String>, name: &str) -> Result<Option<T>, String> {
    match params.get(name).map(|v| v.trim()).filter(|v| !v.is_empty()) {
        None => Ok(None),
        Some(v) => v.parse().map(Some).map_err(|_| format!("Incorrect parameter: {name}")),
    }
}

fn text(params: &HashMap<String, String>, name: &str) -> Option<String> {
    params.get(name).map(|v| v.trim().to_string()).filter(|v| !v.is_empty())
}

/// A search as a Newznab client asks for it (`t=search&q=...`). `None` for `t=caps`.
pub fn query_from(params: &HashMap<String, String>) -> Result<Option<SearchQuery>, String> {
    let t = params.get("t").map(|t| t.trim().to_ascii_lowercase()).unwrap_or_default();
    if t.is_empty() {
        return Err("Missing parameter (t)".into());
    }
    if t == "caps" {
        return Ok(None);
    }
    let kind = SearchType::parse(&t).ok_or_else(|| format!("Function not available: {t}"))?;
    let categories = match params.get("cat").map(|c| c.trim()).filter(|c| !c.is_empty()) {
        None => Vec::new(),
        Some(list) => list
            .split(',')
            .map(|c| c.trim().parse::<u32>().map_err(|_| "Incorrect parameter: cat".to_string()))
            .collect::<Result<_, _>>()?,
    };
    let imdb = text(params, "imdbid").map(|i| if i.starts_with("tt") { i } else { format!("tt{i}") });
    Ok(Some(SearchQuery {
        kind,
        term: text(params, "q"),
        categories,
        limit: number(params, "limit")?,
        offset: number(params, "offset")?,
        season: number(params, "season")?,
        episode: text(params, "ep"),
        imdb_id: imdb,
        tvdb_id: number(params, "tvdbid")?,
        rage_id: number(params, "rid")?,
        tvmaze_id: number(params, "tvmazeid")?,
        trakt_id: number(params, "traktid")?,
        tmdb_id: number(params, "tmdbid")?,
        douban_id: number(params, "doubanid")?,
        year: number(params, "year")?,
        genre: text(params, "genre"),
        album: text(params, "album"),
        artist: text(params, "artist"),
        label: text(params, "label"),
        track: text(params, "track"),
        title: text(params, "title"),
        author: text(params, "author"),
        publisher: text(params, "publisher"),
        interactive: false,
        anime: false,
        daily: false,
        protocol: None,
    }))
}
