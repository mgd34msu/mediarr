//! What music adds to finding releases (upstream Lidarr's `ReleaseSearchService` for
//! artists): the names an artist's releases go by, and which albums a search of a whole
//! artist stands for.

use chrono::Utc;
use mediarr_core::media::library::{Title, TitleDetail};
use mediarr_releases::search::SearchPlanner;

use crate::data;

#[derive(Debug, Clone, Copy, Default)]
pub struct MusicPlanner;

impl SearchPlanner for MusicPlanner {
    /// The artist's aliases at MusicBrainz.
    fn release_names(&self, title: &Title) -> Vec<String> {
        data::names_of(title).into_iter().filter(|n| *n != title.name).collect()
    }

    /// A search of a whole artist stands for its monitored albums that are out; one of an
    /// album, a release or a track for the album.
    fn expand(&self, detail: &TitleDetail, version_id: i64, asked: &[i64]) -> Option<Vec<i64>> {
        if asked.is_empty() {
            let now = Utc::now();
            return Some(
                data::albums(detail)
                    .iter()
                    .filter(|a| a.monitored_in.contains(&version_id))
                    .filter(|a| data::release_date(a).is_some_and(|d| d <= now))
                    .map(|a| a.id)
                    .collect(),
            );
        }
        let mut albums: Vec<i64> = asked
            .iter()
            .filter_map(|id| detail.items.iter().find(|i| i.id == *id))
            .filter_map(|item| match item.kind.as_str() {
                "album" => Some(item.id),
                "release" => data::parent(detail, item).map(|a| a.id),
                "track" => data::album_of_track(detail, item).map(|(a, _)| a.id),
                _ => None,
            })
            .collect();
        albums.sort_unstable();
        albums.dedup();
        Some(albums)
    }
}
