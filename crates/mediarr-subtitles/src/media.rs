//! What the subtitles need from the library's media files, and nothing more.
//!
//! Subtitles hang off media files. The library owns those files; this crate asks for them
//! through [`MediaFiles`], implemented here over the core's media files table and library by
//! [`LibraryFiles`]. Media types say whether their files are films or episodes through the
//! release kind they declare; files of other media types (music) have no subtitles.

use std::collections::HashMap;
use std::path::PathBuf;

use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, Title, TitleDetail};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// Whether a media file is a film or an episode: what decides the score table, the minimum
/// score and how providers are asked. Media types say which through their release kind.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleVideoKind)]
pub enum MediaKind {
    #[default]
    Movie,
    Episode,
}

impl MediaKind {
    pub fn as_str(self) -> &'static str {
        match self {
            MediaKind::Movie => "movie",
            MediaKind::Episode => "episode",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        match text {
            "movie" => Some(MediaKind::Movie),
            "episode" => Some(MediaKind::Episode),
            _ => None,
        }
    }
}

/// A subtitle track inside a media file, as the library's analysis found it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmbeddedTrack {
    /// The stream's index in the file.
    pub index: i32,
    /// `subrip`, `ass`, `hdmv_pgs_subtitle`...
    pub codec: String,
    /// The language as the file tags it: an ISO 639-2 code or a name.
    pub language: Option<String>,
    pub title: Option<String>,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub default: bool,
}

/// One media file, with what is known of it and of what it holds.
#[derive(Debug, Clone, Default)]
pub struct SubtitleMedia {
    pub file_id: i64,
    pub title_id: i64,
    pub version_id: i64,
    /// The media type's identifier.
    pub media_type: String,
    pub kind: MediaKind,
    /// Where the file is, in full.
    pub path: PathBuf,
    pub size: u64,
    /// The film's title, or the series' name.
    pub title: String,
    pub alternative_titles: Vec<String>,
    pub year: Option<i32>,
    pub original_language: Option<String>,
    pub monitored: bool,
    /// The labels of the title's tags.
    pub tags: Vec<String>,
    /// The library items the file holds: the episode or episodes.
    pub item_ids: Vec<i64>,
    pub season: Option<i32>,
    pub episode: Option<i32>,
    pub episodes: Vec<i32>,
    pub absolute_episode: Option<i32>,
    /// How many episodes the episode's season has in the library.
    pub season_episodes: Option<i32>,
    pub episode_title: Option<String>,
    pub imdb_id: Option<String>,
    pub series_imdb_id: Option<String>,
    pub tmdb_id: Option<i64>,
    pub series_tmdb_id: Option<i64>,
    pub tvdb_id: Option<i64>,
    pub series_tvdb_id: Option<i64>,
    pub anidb_id: Option<i64>,
    pub anidb_episode_id: Option<i64>,
    pub anilist_id: Option<i64>,
    pub is_anime: bool,
    /// The series' type (`standard`, `daily`, `anime`), for an episode.
    pub series_type: Option<String>,
    /// The release name the file was downloaded as.
    pub scene_name: Option<String>,
    pub release_group: Option<String>,
    pub edition: Option<String>,
    /// The languages of the audio tracks, as codes or names.
    pub audio_languages: Vec<String>,
    pub resolution: Option<String>,
    pub video_codec: Option<String>,
    pub audio_codec: Option<String>,
    pub fps: Option<f64>,
    /// Seconds.
    pub duration: Option<f64>,
    /// The subtitle tracks inside, when the library analysed the file. Empty when it did not:
    /// the subtitles then ask the file themselves.
    pub embedded: Vec<EmbeddedTrack>,
}

impl SubtitleMedia {
    /// `Movie (1999)` or `Series S01E02`, for messages.
    pub fn label(&self) -> String {
        match (self.kind, self.season, self.episode) {
            (MediaKind::Episode, Some(s), Some(e)) => format!("{} S{s:02}E{e:02}", self.title),
            _ => match self.year {
                Some(year) => format!("{} ({year})", self.title),
                None => self.title.clone(),
            },
        }
    }
}

/// The library's media files, as the subtitles see them.
#[async_trait::async_trait]
pub trait MediaFiles: Send + Sync + std::fmt::Debug {
    /// One media file.
    async fn file(&self, file_id: i64) -> crate::Result<Option<SubtitleMedia>>;

    /// The media files of a title, in every version.
    async fn of_title(&self, title_id: i64) -> crate::Result<Vec<SubtitleMedia>>;

    /// Every media file of the media types that have subtitles.
    async fn all(&self) -> crate::Result<Vec<SubtitleMedia>>;

    /// The indexer's page of the release a media file was downloaded as, when the grab kept
    /// it. Asked for apart from the file, as it takes the title's history to answer.
    async fn info_url(&self, media: &SubtitleMedia) -> Option<String>;
}

/// The media files of the core's files table, with what the library knows of their titles.
#[derive(Clone)]
pub struct LibraryFiles {
    core: mediarr_core::Core,
}

impl std::fmt::Debug for LibraryFiles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LibraryFiles").finish_non_exhaustive()
    }
}

fn link_number(links: &std::collections::BTreeMap<String, String>, key: &str) -> Option<i64> {
    links.get(key).and_then(|v| v.trim().parse().ok())
}

fn data_str(data: &serde_json::Value, keys: &[&str]) -> Option<String> {
    keys.iter()
        .find_map(|k| data.get(*k))
        .and_then(|v| match v {
            serde_json::Value::String(s) => Some(s.clone()),
            serde_json::Value::Number(n) => Some(n.to_string()),
            _ => None,
        })
        .filter(|s| !s.trim().is_empty())
}

fn data_int(data: &serde_json::Value, keys: &[&str]) -> Option<i64> {
    data_str(data, keys).and_then(|s| s.trim().parse().ok())
}

/// The first of the items a file holds: the episode that stands for the file where only one
/// can be named.
fn first_item<'a>(file: &MediaFile, items: &'a [Item]) -> Option<&'a Item> {
    items.iter().filter(|i| file.item_ids.contains(&i.id)).min_by_key(|i| i.number.unwrap_or(i32::MAX))
}

fn resolution_of(width: Option<i32>, height: Option<i32>) -> Option<String> {
    let (w, h) = (width.unwrap_or(0), height.unwrap_or(0));
    let label = match (w, h) {
        (w, h) if w >= 3200 || h >= 2000 => "2160p",
        (w, h) if w >= 1800 || h >= 1000 => "1080p",
        (w, h) if w >= 1200 || h >= 700 => "720p",
        (w, h) if w >= 900 || h >= 560 => "576p",
        (w, h) if w > 0 || h > 0 => "480p",
        _ => return None,
    };
    Some(label.to_string())
}

impl LibraryFiles {
    pub fn new(core: mediarr_core::Core) -> Self {
        Self { core }
    }

    /// Whether a media type's files are films or episodes; none for media types without
    /// subtitles.
    pub fn kind_of(&self, media_type: &str) -> Option<MediaKind> {
        let module = self.core.media_types().module(media_type)?;
        let used = module.declarations().get::<mediarr_releases::ReleasesUse>()?;
        match used.kind {
            mediarr_releases::ReleaseKind::Movie => Some(MediaKind::Movie),
            mediarr_releases::ReleaseKind::Episode => Some(MediaKind::Episode),
            _ => None,
        }
    }

    /// The media types whose files have subtitles.
    pub fn media_types(&self) -> Vec<(String, MediaKind)> {
        self.core
            .media_types()
            .descriptors()
            .into_iter()
            .filter_map(|d| self.kind_of(&d.id).map(|k| (d.id, k)))
            .collect()
    }

    async fn tag_labels(&self) -> HashMap<i64, String> {
        self.core
            .tags()
            .list()
            .await
            .map(|tags| tags.into_iter().map(|t| (t.id, t.label)).collect())
            .unwrap_or_default()
    }

    /// Describes a file by its title and the title's items: `items` has at least those the file
    /// holds and the seasons they are in, `below` how many episodes each such season has.
    fn describe(
        file: &MediaFile,
        title: &Title,
        items: &[Item],
        below: &HashMap<i64, i32>,
        kind: MediaKind,
        labels: &HashMap<i64, String>,
    ) -> SubtitleMedia {
        let data = &title.data;
        let version = title.versions.iter().find(|v| v.id == file.version_id);
        let mut tags: Vec<String> = title
            .tags
            .iter()
            .chain(version.map(|v| v.tags.as_slice()).unwrap_or_default())
            .filter_map(|t| labels.get(t).cloned())
            .collect();
        tags.sort();
        tags.dedup();
        let info = file.media_info.as_ref();
        let alternative_titles = data
            .get("alternateTitles")
            .or_else(|| data.get("alternativeTitles"))
            .and_then(serde_json::Value::as_array)
            .map(|list| {
                list.iter()
                    .filter_map(|t| t.get("title").and_then(serde_json::Value::as_str).or_else(|| t.as_str()))
                    .map(str::to_string)
                    .collect()
            })
            .unwrap_or_default();
        let genres: Vec<String> = data
            .get("genres")
            .and_then(serde_json::Value::as_array)
            .map(|g| g.iter().filter_map(|v| v.as_str().map(str::to_lowercase)).collect())
            .unwrap_or_default();
        let is_anime = data_str(data, &["seriesType"]).is_some_and(|t| t.eq_ignore_ascii_case("anime"))
            || genres.iter().any(|g| g == "anime");
        let mut media = SubtitleMedia {
            file_id: file.id,
            title_id: title.id,
            version_id: file.version_id,
            media_type: title.media_type.clone(),
            kind,
            path: PathBuf::from(&file.path),
            size: file.size.max(0) as u64,
            title: title.name.clone(),
            alternative_titles,
            year: title.year,
            original_language: data_str(data, &["originalLanguageCode", "originalLanguage"]),
            monitored: version.is_some_and(|v| v.monitored),
            tags,
            item_ids: file.item_ids.clone(),
            is_anime,
            series_type: (kind == MediaKind::Episode)
                .then(|| data_str(data, &["seriesType"]).unwrap_or_else(|| "standard".to_string())),
            scene_name: file.scene_name.clone(),
            release_group: file.release_group.clone(),
            edition: file.edition.clone(),
            audio_languages: info
                .map(|i| i.audio_languages.clone())
                .filter(|l| !l.is_empty())
                .unwrap_or_else(|| file.languages.clone()),
            resolution: info.and_then(|i| resolution_of(i.width, i.height)),
            video_codec: info.and_then(|i| i.video_codec.clone().or(i.video_format.clone())),
            audio_codec: info.and_then(|i| i.audio_codec.clone().or(i.audio_format.clone())),
            fps: info.and_then(|i| i.video_fps).filter(|f| *f > 0.0),
            duration: info.and_then(|i| i.run_time),
            ..SubtitleMedia::default()
        };
        let links = &title.links;
        match kind {
            MediaKind::Movie => {
                media.imdb_id = links.get("imdb").cloned().or_else(|| data_str(data, &["imdbId"]));
                media.tmdb_id = link_number(links, "tmdb").or_else(|| data_int(data, &["tmdbId"]));
            }
            MediaKind::Episode => {
                media.series_imdb_id = links.get("imdb").cloned().or_else(|| data_str(data, &["imdbId"]));
                media.series_tmdb_id = link_number(links, "tmdb").or_else(|| data_int(data, &["tmdbId"]));
                media.series_tvdb_id = link_number(links, "tvdb").or_else(|| data_int(data, &["tvdbId"]));
                media.anidb_id = link_number(links, "anidb");
                media.anilist_id = link_number(links, "anilist");
                let mut episodes: Vec<i32> = items
                    .iter()
                    .filter(|i| file.item_ids.contains(&i.id))
                    .filter_map(|i| i.number)
                    .collect();
                episodes.sort_unstable();
                if let Some(first) = first_item(file, items) {
                    media.episode = first.number;
                    media.episode_title = Some(first.name.clone()).filter(|n| !n.trim().is_empty());
                    media.season = first
                        .parent_id
                        .and_then(|p| items.iter().find(|i| i.id == p))
                        .and_then(|p| p.number)
                        .or_else(|| data_int(&first.data, &["seasonNumber", "season"]).map(|n| n as i32));
                    media.season_episodes = first.parent_id.and_then(|p| below.get(&p).copied());
                    media.absolute_episode =
                        data_int(&first.data, &["absoluteEpisodeNumber", "absoluteNumber"]).map(|n| n as i32);
                    media.imdb_id = data_str(&first.data, &["imdbId"]);
                    media.tvdb_id = data_int(&first.data, &["tvdbId"]).or_else(|| {
                        first
                            .foreign_id
                            .as_deref()
                            .and_then(|f| f.strip_prefix("tvdb:"))
                            .and_then(|n| n.parse().ok())
                    });
                    media.tmdb_id = data_int(&first.data, &["tmdbId"]);
                    media.anidb_episode_id = data_int(&first.data, &["anidbId", "anidbEpisodeId"]);
                }
                media.episodes = episodes;
            }
        }
        media
    }

    /// Describes some files of a title by all of its items.
    fn describe_all<'a>(
        files: &'a [MediaFile],
        detail: &'a TitleDetail,
        kind: MediaKind,
        labels: &'a HashMap<i64, String>,
    ) -> impl Iterator<Item = SubtitleMedia> + 'a {
        let mut below: HashMap<i64, i32> = HashMap::new();
        for parent in detail.items.iter().filter_map(|i| i.parent_id) {
            *below.entry(parent).or_default() += 1;
        }
        files.iter().map(move |f| Self::describe(f, &detail.title, &detail.items, &below, kind, labels))
    }

    async fn of_detail(&self, title_id: i64) -> crate::Result<Option<(TitleDetail, MediaKind)>> {
        let detail = match self.core.library().get_title(title_id).await {
            Ok(detail) => detail,
            Err(mediarr_core::Error::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        Ok(self.kind_of(&detail.title.media_type).map(|k| (detail, k)))
    }
}

#[async_trait::async_trait]
impl MediaFiles for LibraryFiles {
    async fn file(&self, file_id: i64) -> crate::Result<Option<SubtitleMedia>> {
        let file = match self.core.files().get(file_id).await {
            Ok(file) => file,
            Err(mediarr_core::Error::NotFound(_)) => return Ok(None),
            Err(error) => return Err(error.into()),
        };
        let library = self.core.library();
        let Some(title) = library.titles(&[file.title_id]).await?.pop() else { return Ok(None) };
        let Some(kind) = self.kind_of(&title.media_type) else { return Ok(None) };
        // Only what the file holds is read, not every item of the title: this is asked for each
        // file that comes, and a series can have thousands of episodes.
        let mut items = Vec::new();
        let mut below = HashMap::new();
        if kind == MediaKind::Episode {
            items = library.items_with_parents(&file.item_ids).await?;
            if let Some(season) = first_item(&file, &items).and_then(|i| i.parent_id) {
                below.insert(season, library.count_below(season).await? as i32);
            }
        }
        let labels = self.tag_labels().await;
        Ok(Some(Self::describe(&file, &title, &items, &below, kind, &labels)))
    }

    async fn of_title(&self, title_id: i64) -> crate::Result<Vec<SubtitleMedia>> {
        let Some((detail, kind)) = self.of_detail(title_id).await? else {
            return Ok(Vec::new());
        };
        let labels = self.tag_labels().await;
        let files = self.core.files().of_title(title_id).await?;
        Ok(Self::describe_all(&files, &detail, kind, &labels).collect())
    }

    async fn all(&self) -> crate::Result<Vec<SubtitleMedia>> {
        let labels = self.tag_labels().await;
        let mut out = Vec::new();
        for (media_type, kind) in self.media_types() {
            let ids = self.core.library().title_ids(&media_type).await?;
            let files = self.core.files().of_titles(&ids).await?;
            // A film is described by its title alone, so the films are read together. An
            // episode also needs its series' items, which are read series by series.
            if kind == MediaKind::Movie {
                let with_files: Vec<i64> = files.keys().copied().collect();
                for title in self.core.library().titles(&with_files).await? {
                    let Some(files) = files.get(&title.id) else { continue };
                    let detail = TitleDetail { title, items: Vec::new() };
                    out.extend(Self::describe_all(files, &detail, kind, &labels));
                }
                continue;
            }
            for (title_id, files) in files {
                if files.is_empty() {
                    continue;
                }
                let detail = match self.core.library().get_title(title_id).await {
                    Ok(detail) => detail,
                    Err(mediarr_core::Error::NotFound(_)) => continue,
                    Err(error) => return Err(error.into()),
                };
                out.extend(Self::describe_all(&files, &detail, kind, &labels));
            }
        }
        Ok(out)
    }

    /// The grab's guid, when it is a web address.
    async fn info_url(&self, media: &SubtitleMedia) -> Option<String> {
        let scene = media.scene_name.as_deref().filter(|s| !s.trim().is_empty())?;
        let grabs = self
            .core
            .history()
            .of_title(media.title_id, Some(mediarr_core::history::HistoryEventType::Grabbed))
            .await
            .ok()?;
        grabs.iter().filter(|g| g.source_title.eq_ignore_ascii_case(scene)).find_map(|g| {
            g.data.get("guid").filter(|u| u.starts_with("http://") || u.starts_with("https://")).cloned()
        })
    }
}
