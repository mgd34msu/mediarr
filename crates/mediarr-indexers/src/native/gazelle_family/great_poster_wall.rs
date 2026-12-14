//! GreatPosterWall's reading of the Gazelle browse API: one release per torrent file, its
//! category from the resolution, partial freeleech, times in China's zone (UTC+8).

use serde_json::Value as Json;

use crate::categories::Category;
use crate::http::HttpResponse;
use crate::indexer::IndexerError;
use crate::model::Release;

use super::gazelle::Gazelle;
use super::util::{
    TokenUse, browse_results, cat, flag, html_decode, int, json_answer, long, member, newest_first,
    poster_url, site_time, text, text_or_empty, torrent_page,
};

/// Hours the site's times are ahead of UTC.
const SITE_ZONE: i64 = 8;

fn categories(resolution: &str) -> Vec<Category> {
    let quality = match resolution {
        "1080p" | "1080i" | "720p" => 2040,
        "2160p" => 2045,
        _ => 2030,
    };
    vec![cat(2000), cat(quality)]
}

/// Reads a GreatPosterWall browse answer.
pub(super) fn parse(gazelle: &Gazelle, response: &HttpResponse) -> Result<Vec<Release>, IndexerError> {
    if response.redirected() {
        if response.url.as_str().to_ascii_lowercase().contains("/login.php") {
            return Err(IndexerError::Auth(
                "We are being redirected to the login page. Most likely your session expired or was killed. Recheck your cookie or credentials and try testing the indexer."
                    .into(),
            ));
        }
        return Err(IndexerError::Status {
            status: response.status,
            message: format!("Redirected to {} from indexer request", response.url),
        });
    }
    let document = json_answer(response)?;
    let Some(results) = browse_results(&document) else { return Ok(Vec::new()) };
    let mut out = Vec::new();
    for result in results {
        let group_id = text_or_empty(result, "groupId");
        let poster = poster_url(gazelle.base_url(), text(result, "cover").as_deref());
        let imdb = text(result, "imdbId").and_then(|i| crate::parse_util::imdb_id(Some(i.trim())));
        let Some(torrents) = member(result, "torrents").and_then(Json::as_array) else { continue };
        for torrent in torrents {
            let neutral = flag(torrent, "isNeutralLeech");
            let free = flag(torrent, "isFreeleech") || neutral || flag(torrent, "isPersonalFreeleech");
            let can_use_token = flag(torrent, "canUseToken");
            if gazelle.token == TokenUse::Required && !can_use_token && !free {
                continue;
            }
            let id = text_or_empty(torrent, "torrentId");
            let info_url = torrent_page(gazelle.base_url(), &group_id, &id);
            let seeders = int(torrent, "seeders").unwrap_or(0);
            let mut release = Release {
                guid: Some(info_url.clone()),
                info_url: Some(info_url),
                download_url: Some(gazelle.download_url(&id, can_use_token && !free)),
                title: Some(html_decode(&text_or_empty(torrent, "fileName")).trim().to_string()),
                poster_url: poster.clone(),
                publish_date: site_time(torrent, "time", SITE_ZONE),
                categories: categories(&text_or_empty(torrent, "resolution")),
                size: long(torrent, "size"),
                seeders: Some(seeders),
                peers: Some(seeders + int(torrent, "leechers").unwrap_or(0)),
                grabs: int(torrent, "snatches"),
                files: int(torrent, "fileCount"),
                scene: Some(flag(torrent, "scene")),
                download_volume_factor: Some(if free { 0.0 } else { 1.0 }),
                upload_volume_factor: Some(if neutral { 0.0 } else { 1.0 }),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(172_800),
                imdb_id: imdb.map_or(0, i64::from),
                ..Release::default()
            };
            match text(torrent, "freeType").as_deref() {
                Some("11") => release.download_volume_factor = Some(0.75),
                Some("12") => release.download_volume_factor = Some(0.5),
                Some("13") => release.download_volume_factor = Some(0.25),
                Some("1") => release.download_volume_factor = Some(0.0),
                Some("2") => {
                    release.download_volume_factor = Some(0.0);
                    release.upload_volume_factor = Some(0.0);
                }
                _ => {}
            }
            out.push(release);
        }
    }
    Ok(newest_first(out))
}
