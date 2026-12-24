//! Which of the videos in the folder of a film is the film: an interview or a making-of can be
//! the larger file. The one that is recorded gives the film its quality, and is deleted when a
//! better release comes.

use std::cmp::Reverse;
use std::path::{Path, PathBuf};

use mediarr_core::Result;
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{TitleDetail, Version};
use mediarr_releases::{ReleaseKind, parser};

use crate::pipeline::Pipeline;
use crate::scan::is_extra_video;

/// How many videos of one folder are analysed at most: a copied disc has hundreds.
const ANALYSED: usize = 20;

/// A video that can be the film.
#[derive(Debug)]
struct Video {
    path: PathBuf,
    /// What it is called, and the folders it lies in below the folder of the title.
    names: Vec<String>,
    size: u64,
    is_link: bool,
    /// How long it runs, when that is known.
    seconds: Option<f64>,
}

/// Letters and digits in lower case, so that names can be compared.
pub(crate) fn plain(name: &str) -> String {
    name.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Leaves those that `fits` is true for, or all of them when it is true for none.
fn narrow(videos: &mut Vec<Video>, fits: impl Fn(&Video) -> bool) {
    if videos.iter().any(&fits) {
        videos.retain(fits);
    }
}

fn last_part(path: &str) -> String {
    path.rsplit(['/', '\\']).next().unwrap_or(path).to_string()
}

impl Pipeline {
    /// Of several files on disk, the one that is the film.
    pub(crate) async fn film_of_found(
        &self,
        detail: &TitleDetail,
        version: &Version,
        found: &[PathBuf],
    ) -> Result<Option<PathBuf>> {
        let mut videos = Vec::new();
        for path in found {
            let below = path.strip_prefix(&version.path).unwrap_or(path);
            let names = below.iter().map(|part| part.to_string_lossy().into_owned()).collect();
            videos.push(self.video(path, names, None).await);
        }
        Ok(self.the_film(detail, version, videos).await?.map(|video| video.path))
    }

    /// Of several recorded files, the one that is the film. One that was renamed goes by its
    /// first name, because the new one only says what it was taken for.
    pub(crate) async fn film_of_recorded(
        &self,
        detail: &TitleDetail,
        version: &Version,
        recorded: &[&MediaFile],
    ) -> Result<Option<i64>> {
        let mut videos = Vec::new();
        for file in recorded {
            let names = match file.original_path.as_deref().filter(|path| !path.trim().is_empty()) {
                Some(first) => vec![last_part(first)],
                None => file.relative_path.split('/').map(str::to_string).collect(),
            };
            let seconds = file.media_info.as_ref().and_then(|info| info.run_time);
            videos.push(self.video(Path::new(&file.path), names, seconds).await);
        }
        let film = self.the_film(detail, version, videos).await?;
        Ok(film.and_then(|film| recorded.iter().find(|f| Path::new(&f.path) == film.path).map(|f| f.id)))
    }

    async fn video(&self, path: &Path, names: Vec<String>, seconds: Option<f64>) -> Video {
        let fs = self.core().fs();
        Video {
            size: fs.metadata(path).await.map_or(0, |meta| meta.len()),
            is_link: fs.symlink_metadata(path).await.is_ok_and(|meta| meta.file_type().is_symlink()),
            path: path.to_path_buf(),
            names,
            seconds,
        }
    }

    /// What is as long as the film should be goes first, then what is called like it, then what
    /// is not much shorter than the longest of those, and of what is left the largest.
    async fn the_film(
        &self,
        detail: &TitleDetail,
        version: &Version,
        mut videos: Vec<Video>,
    ) -> Result<Option<Video>> {
        if videos.len() < 2 {
            return Ok(videos.pop());
        }
        let handler = self.handler(&detail.title.media_type)?;
        let titles = std::slice::from_ref(&detail.title);
        let folder = Path::new(&version.path).file_name().unwrap_or_default().to_string_lossy();
        let called = [plain(&detail.title.name), plain(&folder)];
        let is_named = |video: &Video| {
            video.names.iter().any(|name| {
                let stem = name.rsplit_once('.').map_or(name.as_str(), |(stem, _)| stem);
                called.contains(&plain(stem))
                    || handler.find_title(titles, &parser::parse(ReleaseKind::Movie, name)).is_some()
            })
        };
        narrow(&mut videos, |video| {
            !video.names.last().is_some_and(|name| is_extra_video(ReleaseKind::Movie, name))
        });
        videos.sort_by_cached_key(|video| Reverse((is_named(video), video.size)));
        for video in videos.iter_mut().take(ANALYSED).filter(|video| video.seconds.is_none()) {
            video.seconds = self.analyze(&video.path).await.and_then(|info| info.run_time);
        }
        let runtime = handler.runtime(detail, &[]).map(|minutes| minutes as f64 * 60.0);
        if let Some(runtime) = runtime {
            narrow(&mut videos, |v| v.seconds.is_none_or(|s| s >= runtime / 2.0 && s <= runtime * 2.0));
        }
        narrow(&mut videos, is_named);
        // The title can run longer than this cut of it does.
        let longest = videos.iter().filter_map(|video| video.seconds).fold(0.0, f64::max);
        let enough = runtime.unwrap_or(f64::MAX).min(longest) * 0.9;
        narrow(&mut videos, |video| video.seconds.is_none_or(|seconds| seconds >= enough));
        // A link to the film is as large as the film.
        Ok(videos.into_iter().max_by_key(|v| {
            (v.size, !v.is_link, Reverse(v.path.components().count()), Reverse(v.path.clone()))
        }))
    }
}
