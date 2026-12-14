//! Secret Cinema's reading of the Gazelle browse API: movie titles from the release name or the
//! group, music titles from the artist and album, times in the site's zone (UTC+2).

use std::sync::LazyLock;

use regex::Regex;
use serde_json::Value as Json;

use crate::categories::Category;
use crate::http::HttpResponse;
use crate::indexer::{Indexer, IndexerError};
use crate::model::Release;

use super::gazelle::Gazelle;
use super::util::{
    browse_results, flag, gazelle_categories, html_decode, int, json_answer, long, member, newest_first,
    present, site_time, site_url, text, text_or_empty, torrent_page,
};

/// Hours the site's times are ahead of UTC.
const SITE_ZONE: i64 = 2;

fn year() -> &'static Regex {
    static RE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(\b|[-._ ])((?:19|20)\d{2})(\b|[-._ ])").unwrap_or_else(|e| panic!("{e}"))
    });
    &RE
}

fn bdmv() -> &'static Regex {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bBDMV\b").unwrap_or_else(|e| panic!("{e}")));
    &RE
}

fn sd() -> &'static Regex {
    static RE: LazyLock<Regex> =
        LazyLock::new(|| Regex::new(r"(?i)\bSD\b").unwrap_or_else(|e| panic!("{e}")));
    &RE
}

/// Whether the categories are movies, the parent or one below it.
fn is_movie(categories: &[Category]) -> bool {
    categories.iter().any(|c| (2000..3000).contains(&c.id))
}

/// The download link; a token is asked for on every download when tokens are used.
fn download_url(gazelle: &Gazelle, torrent_id: &str) -> String {
    if gazelle.token.spends() {
        site_url(
            gazelle.base_url(),
            "torrents.php",
            &[("action", "download"), ("id", torrent_id), ("useToken", "1")],
        )
    } else {
        site_url(gazelle.base_url(), "torrents.php", &[("action", "download"), ("id", torrent_id)])
    }
}

fn movie_title(result: &Json, torrent: &Json, title: &str) -> String {
    if let Some(name) = present(torrent, "releaseName").filter(|n| year().is_match(n)) {
        return html_decode(&name).trim().to_string();
    }
    let mut out =
        format!("{title} ({}) {}", text_or_empty(result, "groupYear"), text_or_empty(torrent, "media"))
            .trim()
            .to_string();
    if let Some(remaster) = present(torrent, "remasterTitle") {
        out.push_str(&format!(" / {}", html_decode(&remaster).trim()));
    }
    let out = bdmv().replace_all(&out, "COMPLETE BLURAY");
    sd().replace_all(&out, "DVDRip").into_owned()
}

/// Reads a Secret Cinema browse answer.
pub(super) fn parse(gazelle: &Gazelle, response: &HttpResponse) -> Result<Vec<Release>, IndexerError> {
    let document = json_answer(response)?;
    let Some(results) = browse_results(&document) else { return Ok(Vec::new()) };
    let map = &gazelle.info().categories;
    let mut out = Vec::new();
    for result in results {
        let group_id = text_or_empty(result, "groupId");
        match member(result, "torrents").and_then(Json::as_array) {
            Some(torrents) => {
                for torrent in torrents {
                    let id = text_or_empty(torrent, "torrentId");
                    let info_url = torrent_page(gazelle.base_url(), &group_id, &id);
                    // In Secret Cinema's movies the artist is the director and the group the title.
                    let artist = html_decode(&text_or_empty(result, "artist"));
                    let title = html_decode(&text_or_empty(result, "groupName"));
                    let neutral = flag(torrent, "isNeutralLeech");
                    let free =
                        flag(torrent, "isFreeLeech") || neutral || flag(torrent, "isPersonalFreeLeech");
                    let seeders = int(torrent, "seeders").unwrap_or(0);
                    let categories = gazelle_categories(map, text(torrent, "category").as_deref());
                    let mut release = Release {
                        guid: Some(info_url.clone()),
                        info_url: Some(info_url),
                        download_url: Some(download_url(gazelle, &id)),
                        files: int(torrent, "fileCount"),
                        grabs: int(torrent, "snatches"),
                        size: long(torrent, "size"),
                        seeders: Some(seeders),
                        peers: Some(int(torrent, "leechers").unwrap_or(0) + seeders),
                        publish_date: site_time(torrent, "time", SITE_ZONE),
                        scene: Some(flag(torrent, "scene")),
                        download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                        upload_volume_factor: Some(if neutral { 0.0 } else { 1.0 }),
                        ..Release::default()
                    };
                    let mut name = if is_movie(&categories) {
                        movie_title(result, torrent, &title)
                    } else {
                        release.artist = Some(artist.clone());
                        release.album = Some(title.clone());
                        format!(
                            "{artist} - {title} ({}) [{} {}] [{}]",
                            text_or_empty(result, "groupYear"),
                            text_or_empty(torrent, "format"),
                            text_or_empty(torrent, "encoding"),
                            text_or_empty(torrent, "media"),
                        )
                    };
                    if flag(torrent, "hasCue") {
                        name.push_str(" [Cue]");
                    }
                    release.title = Some(name);
                    release.categories = categories;
                    out.push(release);
                }
            }
            None => {
                let id = text_or_empty(result, "torrentId");
                let info_url = torrent_page(gazelle.base_url(), &group_id, &id);
                let neutral = flag(result, "isNeutralLeech");
                let free = flag(result, "isFreeLeech") || neutral || flag(result, "isPersonalFreeLeech");
                let seeders = int(result, "seeders").unwrap_or(0);
                let published = text(result, "groupTime")
                    .and_then(|t| crate::parse_util::coerce_long(&t))
                    .and_then(crate::dates::from_unix);
                out.push(Release {
                    guid: Some(info_url.clone()),
                    info_url: Some(info_url),
                    download_url: Some(download_url(gazelle, &id)),
                    title: Some(html_decode(&text_or_empty(result, "groupName"))),
                    size: long(result, "size"),
                    seeders: Some(seeders),
                    peers: Some(int(result, "leechers").unwrap_or(0) + seeders),
                    files: int(result, "fileCount"),
                    grabs: int(result, "snatches"),
                    publish_date: published,
                    download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                    upload_volume_factor: Some(if neutral { 0.0 } else { 1.0 }),
                    categories: gazelle_categories(map, text(result, "category").as_deref()),
                    ..Release::default()
                });
            }
        }
    }
    Ok(newest_first(out))
}
