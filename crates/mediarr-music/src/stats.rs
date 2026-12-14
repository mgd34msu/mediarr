//! The figures an artist and its albums show (upstream Lidarr's `ArtistStatistics` and
//! `AlbumStatistics`): how many tracks of the wanted releases there are, how many have a
//! file, the room the files take, and the next and the last album.

use std::collections::HashSet;

use chrono::{DateTime, Utc};
use mediarr_core::Result;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, TitleDetail};
use serde::Serialize;
use utoipa::ToSchema;

use crate::data;

/// The figures of one album in one version.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumStatistics {
    pub album_id: i64,
    pub monitored: bool,
    /// The release that is wanted.
    #[schema(required = true)]
    pub release_id: Option<i64>,
    /// Tracks of the wanted release that have a file.
    pub track_file_count: usize,
    /// Tracks of the wanted release (when the album is monitored, or have a file).
    pub track_count: usize,
    pub total_track_count: usize,
    pub size_on_disk: i64,
    pub percent_of_tracks: f64,
}

/// The figures of an artist in one version.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ArtistStatistics {
    pub title_id: i64,
    pub version_id: i64,
    pub album_count: usize,
    pub track_file_count: usize,
    pub track_count: usize,
    pub total_track_count: usize,
    pub size_on_disk: i64,
    pub percent_of_tracks: f64,
    /// The next monitored album to come out, and the last that did.
    #[schema(required = true)]
    pub next_album: Option<AlbumMoment>,
    #[schema(required = true)]
    pub last_album: Option<AlbumMoment>,
    pub release_groups: Vec<String>,
    pub albums: Vec<AlbumStatistics>,
}

/// An album and when it comes or came out.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumMoment {
    pub album_id: i64,
    pub title: String,
    pub release_date: DateTime<Utc>,
}

fn percent(have: usize, want: usize) -> f64 {
    if want == 0 { 0.0 } else { have as f64 / want as f64 * 100.0 }
}

fn album_stats(
    detail: &TitleDetail,
    album: &Item,
    version_id: i64,
    files: &[&MediaFile],
    with_file: &HashSet<i64>,
) -> AlbumStatistics {
    let monitored = album.monitored_in.contains(&version_id);
    let release = data::monitored_release(detail, album.id, version_id);
    let tracks: Vec<&Item> = release.map(|r| data::tracks_of(detail, r.id)).unwrap_or_default();
    let all_tracks: HashSet<i64> = data::releases_of(detail, album.id)
        .iter()
        .flat_map(|r| data::tracks_of(detail, r.id))
        .map(|t| t.id)
        .collect();
    let have = all_tracks.iter().filter(|t| with_file.contains(t)).count();
    let want = if monitored { tracks.len().max(have) } else { have };
    AlbumStatistics {
        album_id: album.id,
        monitored,
        release_id: release.map(|r| r.id),
        track_file_count: have,
        track_count: want,
        total_track_count: tracks.len(),
        size_on_disk: files
            .iter()
            .filter(|f| f.item_ids.iter().any(|i| all_tracks.contains(i)))
            .map(|f| f.size)
            .sum(),
        percent_of_tracks: percent(have, want),
    }
}

/// The figures of each version of an artist.
pub fn of_title(detail: &TitleDetail, files: &[MediaFile]) -> Vec<ArtistStatistics> {
    let now = Utc::now();
    let albums = data::albums(detail);
    let mut out = Vec::new();
    for version in &detail.title.versions {
        let version_files: Vec<&MediaFile> = files.iter().filter(|f| f.version_id == version.id).collect();
        let with_file: HashSet<i64> = version_files.iter().flat_map(|f| f.item_ids.iter().copied()).collect();
        let album_stats: Vec<AlbumStatistics> =
            albums.iter().map(|a| album_stats(detail, a, version.id, &version_files, &with_file)).collect();
        let monitored_dates = || {
            albums
                .iter()
                .filter(|a| a.monitored_in.contains(&version.id))
                .filter_map(|a| data::release_date(a).map(|d| (a, d)))
        };
        let next = monitored_dates().filter(|(_, d)| *d > now).min_by_key(|(_, d)| *d);
        let last = monitored_dates().filter(|(_, d)| *d <= now).max_by_key(|(_, d)| *d);
        let moment = |(a, d): (&&Item, DateTime<Utc>)| AlbumMoment {
            album_id: a.id,
            title: a.name.clone(),
            release_date: d,
        };
        let mut groups: Vec<String> = version_files.iter().filter_map(|f| f.release_group.clone()).collect();
        groups.sort();
        groups.dedup();
        let have: usize = album_stats.iter().map(|a| a.track_file_count).sum();
        let want: usize = album_stats.iter().map(|a| a.track_count).sum();
        out.push(ArtistStatistics {
            title_id: detail.title.id,
            version_id: version.id,
            album_count: albums.len(),
            track_file_count: have,
            track_count: want,
            total_track_count: album_stats.iter().map(|a| a.total_track_count).sum(),
            size_on_disk: version_files.iter().map(|f| f.size).sum(),
            percent_of_tracks: percent(have, want),
            next_album: next.map(moment),
            last_album: last.map(moment),
            release_groups: groups,
            albums: album_stats,
        });
    }
    out
}

/// The figures of an artist of the library.
pub async fn of(core: &mediarr_core::Core, title_id: i64) -> Result<Vec<ArtistStatistics>> {
    let detail = core.library().get_title(title_id).await?;
    let files = core.files().of_title(title_id).await?;
    Ok(of_title(&detail, &files))
}
