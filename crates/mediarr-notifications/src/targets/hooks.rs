//! The targets that hand the whole event to another program: Custom Script (as environment
//! variables), Webhook and Notifiarr (as JSON).

use std::path::Path;
use std::sync::Mutex;
use std::time::Duration;

use mediarr_core::announce::{Announcement, Body, FileInfo, ItemInfo, ReleaseInfo, TitleInfo};
use mediarr_core::media::library::{Item, TitleDetail};
use mediarr_fs::{FsError, Program};
use mediarr_http::{Method, Request};
use serde_json::{Map, Value, json};

use crate::error::{Error, Result};
use crate::fields::{Cfg, Field};
use crate::message::reason_text;
use crate::model::{ALL, Ctx, Kind, Target};
use crate::net::{self, built};
use crate::usage::NotificationUse;

type Problems = Vec<(String, String)>;

/// The minutes a custom script may run when its settings do not say.
const SCRIPT_MINUTES: i64 = 60;

fn capitalised(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_uppercase().chain(chars).collect()).unwrap_or_default()
}

/// `MissingFromDisk` as upstream's webhooks write the values of a choice: `missingFromDisk`.
fn camel_case(text: &str) -> String {
    let mut chars = text.chars();
    chars.next().map(|c| c.to_lowercase().chain(chars).collect()).unwrap_or_default()
}

// ----- What a title holds -------------------------------------------------------------------

/// The media type an announcement is about. A request notice names it beside its title.
fn media_type_of(announcement: &Announcement) -> Option<&str> {
    match &announcement.body {
        Body::Request { notice } => notice.media.as_ref().map(|m| m.media_type.as_str()),
        _ => announcement.title().map(|t| t.media_type.as_str()),
    }
}

/// What the library holds about the title of an announcement beyond what the announcement
/// carries: a series' slug and type, the albums its tracks are on. `None` for media types
/// that need no more, and for a title that is gone.
async fn held(ctx: &Ctx, announcement: &Announcement) -> Option<TitleDetail> {
    let title = announcement.title()?;
    ctx.usage_of(announcement).items?;
    let detail = ctx.library.get_title(title.id).await.ok()?;
    (detail.title.foreign_id == title.foreign_id).then_some(detail)
}

/// What the library keeps of a title beyond what the announcement says; of one that was just
/// removed, what it kept.
fn data_of<'a>(title: &'a TitleInfo, detail: Option<&'a TitleDetail>) -> &'a Value {
    detail.map_or(&title.data, |detail| &detail.title.data)
}

fn text_of(data: &Value, key: &str) -> String {
    data.get(key).and_then(Value::as_str).unwrap_or_default().to_string()
}

/// When an episode airs. Of many series only the day is known, which then counts from midnight, as
/// upstream has it.
fn air_moment(item: &ItemInfo) -> Option<String> {
    let known = item.data["airDateUtc"].as_str().filter(|moment| !moment.is_empty());
    let day = || item.date.as_deref().and_then(|date| date.get(..10));
    known.map(str::to_string).or_else(|| Some(format!("{}T00:00:00Z", day()?)))
}

/// An album the items of an announcement are, or are on.
#[derive(Debug, Default)]
struct Album {
    id: i64,
    title: String,
    date: String,
    mbid: String,
    /// The MusicBrainz id of the release the tracks are on.
    release_mbid: String,
    data: Value,
}

/// The albums of `items`, each once, for a media type that tells by album.
fn albums_of(usage: &NotificationUse, detail: Option<&TitleDetail>, items: &[ItemInfo]) -> Vec<Album> {
    let Some(names) = usage.items.filter(|_| usage.by_album()) else { return Vec::new() };
    let find = |id: i64| detail.and_then(|d| d.items.iter().find(|i| i.id == id));
    let mbid = |item: &Item| item.data.get("mbId").and_then(Value::as_str).map(str::to_string);
    let mut albums: Vec<Album> = Vec::new();
    for info in items {
        let album = match find(info.id) {
            Some(item) => {
                // The album is what the others hang below.
                let chain: Vec<&Item> =
                    std::iter::successors(Some(item), |i| i.parent_id.and_then(find)).take(4).collect();
                let root = chain[chain.len() - 1];
                let between = chain.get(1..chain.len() - 1).unwrap_or_default();
                Album {
                    id: root.id,
                    title: root.name.clone(),
                    date: text_of(&root.data, "releaseDate"),
                    mbid: mbid(root).or_else(|| root.foreign_id.clone()).unwrap_or_default(),
                    release_mbid: between.iter().find_map(|i| mbid(i)).unwrap_or_default(),
                    data: root.data.clone(),
                }
            }
            // An album that was just removed is only what the announcement says of it.
            None if info.kind.eq_ignore_ascii_case(names.env) => Album {
                id: info.id,
                title: info.name.clone(),
                date: info.date.clone().unwrap_or_default(),
                mbid: Some(text_of(&info.data, "mbId"))
                    .filter(|id| !id.is_empty())
                    .or_else(|| info.foreign_id.clone())
                    .unwrap_or_default(),
                release_mbid: String::new(),
                data: info.data.clone(),
            },
            None => continue,
        };
        if !albums.iter().any(|a| a.id == album.id) {
            albums.push(album);
        }
    }
    albums
}

fn joined_by<T>(list: &[T], separator: &str, part: impl Fn(&T) -> String) -> String {
    list.iter().map(part).collect::<Vec<_>>().join(separator)
}

// ----- Custom Script ------------------------------------------------------------------------

pub const CUSTOM_SCRIPT: Kind = Kind {
    id: "CustomScript",
    name: "Custom Script",
    link: "",
    message: Some(
        "Testing will execute the script with the EventType set to Test, ensure your script handles this correctly",
    ),
    supports: ALL,
    fields: |_| {
        vec![
            Field::path("path", "Path", "").required(),
            Field::text("arguments", "Arguments", "Arguments to pass to the script").hidden(),
            Field::number(
                "timeout",
                "Timeout",
                "Minutes the script may run before it is stopped. Other events for this script wait until it has ended.",
                1..=1440,
                SCRIPT_MINUTES,
            )
            .advanced(),
        ]
    },
    validate: |settings| {
        let c = Cfg(settings.clone());
        let mut out: Problems = Vec::new();
        if !c.text("arguments").is_empty() {
            out.push(("arguments".into(), "Arguments are no longer supported for custom scripts".into()));
        }
        if !c.text("path").is_empty() && !Path::new(c.str("path")).is_absolute() {
            out.push(("path".into(), "must be the full path of the script".into()));
        }
        out
    },
    build: |settings| {
        Ok(Box::new(CustomScript { settings: Cfg(settings.clone()), complaint: Mutex::default() }))
    },
};

struct CustomScript {
    settings: Cfg,
    /// How the script ended, when it did not end well on an event.
    complaint: Mutex<Option<String>>,
}

/// The environment variables of a script.
struct Env {
    list: Vec<(String, String)>,
    /// What the names begin with: one application's, or all of them for what is about none.
    prefixes: Vec<&'static str>,
    title: String,
    file: String,
}

impl Env {
    fn new(usages: &[NotificationUse], ctx: &Ctx, event: &str) -> Self {
        let usage = usages[0];
        let mut env = Self {
            list: Vec::new(),
            prefixes: usages.iter().map(|u| u.env_prefix).collect(),
            title: usage.env_title.into(),
            file: usage.items.map(|i| i.file).unwrap_or(usage.env_title).into(),
        };
        env.put("EventType", event);
        env.put("InstanceName", &ctx.app_title());
        env.put("ApplicationUrl", &ctx.app_url());
        env
    }

    /// The names are in lower case, as upstream passes them: `radarr_movie_title`. Outside
    /// Windows a script written for upstream finds a variable under no other spelling.
    fn put(&mut self, name: &str, value: &str) {
        for prefix in &self.prefixes {
            self.list.push((format!("{prefix}_{name}").to_lowercase(), value.to_string()));
        }
    }

    /// `radarr_movie_<name>`.
    fn title_var(&mut self, name: &str, value: &str) {
        let key = format!("{}_{name}", self.title);
        self.put(&key, value);
    }

    /// `radarr_moviefile_<name>`.
    fn file_var(&mut self, name: &str, value: &str) {
        let key = format!("{}File_{name}", self.file);
        self.put(&key, value);
    }

    fn title(&mut self, usage: &NotificationUse, title: &TitleInfo, path: bool, overview: bool, dates: bool) {
        if usage.by_album() {
            self.title_var("Name", &title.name);
            self.title_var("MBId", title.links.get("musicbrainz").map(String::as_str).unwrap_or(""));
        }
        self.title_var("Id", &title.id.to_string());
        self.title_var("Title", &title.name);
        self.title_var("Year", &title.year.map(|y| y.to_string()).unwrap_or_default());
        self.title_var("OriginalLanguage", title.original_language_code.as_deref().unwrap_or(""));
        self.title_var("Genres", &title.genres.join("|"));
        let mut tags = title.tags.clone();
        tags.sort();
        self.title_var("Tags", &tags.join("|"));
        if path {
            self.title_var("Path", title.path.as_deref().unwrap_or(""));
        }
        for (source, id) in &title.links {
            self.title_var(&format!("{}Id", capitalised(source)), id);
        }
        if usage.items.is_some() && !usage.by_album() {
            self.title_var("TitleSlug", &text_of(&title.data, "titleSlug"));
            self.title_var("Type", &capitalised(&text_of(&title.data, "seriesType")));
            self.title_var("OriginalCountry", &text_of(&title.data, "originalCountry"));
        }
        if dates {
            for name in usage.date_variables {
                let value = match *name {
                    "In_Cinemas_Date" => text_of(&title.data, "inCinemas"),
                    "Physical_Release_Date" => text_of(&title.data, "physicalRelease"),
                    "First_Aired" => text_of(&title.data, "firstAired"),
                    _ => title.release_date.clone().unwrap_or_default(),
                };
                self.title_var(name, &value);
            }
        }
        if overview {
            self.title_var("Overview", title.overview.as_deref().unwrap_or(""));
        }
    }

    fn release(&mut self, release: &ReleaseInfo) {
        self.put("Release_Title", &release.title);
        self.put("Release_Indexer", release.indexer.as_deref().unwrap_or(""));
        self.put("Release_Size", &release.size.map(|s| s.to_string()).unwrap_or_default());
        self.release_type(release);
    }

    /// Known of releases of episodes alone.
    fn release_type(&mut self, release: &ReleaseInfo) {
        if let Some(name) = &release.release_type {
            self.put("Release_ReleaseType", &capitalised(name));
        }
    }

    /// The items a release or file holds: `sonarr_release_episodecount`,
    /// `sonarr_episodefile_episodenumbers` and the like, for media types that name them.
    fn items(&mut self, usage: &NotificationUse, group: &str, items: &[ItemInfo], ids: bool) {
        let Some(names) = usage.items else { return };
        if usage.by_album() {
            // The items are tracks; what is said of the albums is added by `albums`.
            if group != "Release" {
                let numbers = |i: &ItemInfo| i.number.map(|n| n.to_string()).unwrap_or_default();
                self.put(&format!("{group}_TrackCount"), &items.len().to_string());
                self.put(&format!("{group}_TrackIds"), &joined_by(items, ",", |i| i.id.to_string()));
                self.put(&format!("{group}_TrackNumbers"), &joined_by(items, ",", numbers));
                self.put(&format!("{group}_TrackTitles"), &joined_by(items, "|", |i| i.name.clone()));
            }
            return;
        }
        let item = names.env;
        let joined = |f: &dyn Fn(&ItemInfo) -> String| items.iter().map(f).collect::<Vec<_>>().join(",");
        let key = |name: &str| format!("{group}_{item}{name}");
        self.put(&key("Count"), &items.len().to_string());
        if ids {
            self.put(&key("Ids"), &joined(&|i| i.id.to_string()));
        }
        let parent = items.first().and_then(|i| i.parent_number).map(|n| n.to_string()).unwrap_or_default();
        self.put(&format!("{group}_{}Number", names.parent_env), &parent);
        self.put(&key("Numbers"), &joined(&|i| i.number.map(|n| n.to_string()).unwrap_or_default()));
        self.put(&key("AirDates"), &joined(&|i| i.date.clone().unwrap_or_default()));
        self.put(&key("AirDatesUtc"), &joined(&|i| air_moment(i).unwrap_or_default()));
        self.put(&key("Titles"), &joined_by(items, "|", |i| i.name.clone()));
        self.put(&key("Overviews"), &joined_by(items, "|", |i| text_of(&i.data, "overview")));
        self.put(&format!("{group}_FinaleTypes"), &joined_by(items, "|", |i| text_of(&i.data, "finaleType")));
        if group == "Release" {
            let absolute = |i: &ItemInfo| i.data["absoluteNumber"].as_i64().map(|n| n.to_string());
            self.put(
                &format!("{group}_Absolute{item}Numbers"),
                &joined(&|i| absolute(i).unwrap_or_default()),
            );
        }
    }

    /// The albums, under the names Lidarr gives them: of a release, or of the files.
    fn albums(&mut self, albums: &[Album], release: bool) {
        let all = |separator: &str, part: fn(&Album) -> String| joined_by(albums, separator, part);
        let overview: fn(&Album) -> String = |a| text_of(&a.data, "overview");
        if release {
            self.put("Release_AlbumCount", &albums.len().to_string());
            self.put("Release_AlbumReleaseDates", &all(",", |a| a.date.clone()));
            self.put("Release_AlbumTitles", &all("|", |a| a.title.clone()));
            self.put("Release_AlbumOverviews", &all("|", overview));
            self.put("Release_AlbumMBIds", &all("|", |a| a.mbid.clone()));
        } else if !albums.is_empty() {
            self.put("Album_Id", &all("|", |a| a.id.to_string()));
            self.put("Album_Title", &all("|", |a| a.title.clone()));
            self.put("Album_Overview", &all("|", overview));
            self.put("Album_MBId", &all("|", |a| a.mbid.clone()));
            self.put("AlbumRelease_MBId", &all("|", |a| a.release_mbid.clone()));
            self.put("Album_ReleaseDate", &all("|", |a| a.date.clone()));
        }
    }

    fn client(&mut self, release: Option<&ReleaseInfo>) {
        self.put("Download_Client", release.and_then(|r| r.download_client.as_deref()).unwrap_or(""));
        self.put(
            "Download_Client_Type",
            release.and_then(|r| r.download_client_type.as_deref()).unwrap_or(""),
        );
        self.put("Download_Id", release.and_then(|r| r.download_id.as_deref()).unwrap_or(""));
    }
}

fn environment(ctx: &Ctx, announcement: &Announcement, detail: Option<&TitleDetail>) -> Env {
    let usages = ctx.usages(media_type_of(announcement));
    let usage = &usages[0];
    let mut env = variables(ctx, announcement, &usages);
    if let Some(title) = announcement.title().filter(|_| usage.by_album()) {
        env.title_var("Type", &text_of(data_of(title, detail), "artistType"));
    }
    match &announcement.body {
        Body::Grab { items, .. } if usage.by_album() => {
            env.albums(&albums_of(usage, detail, items), true);
        }
        Body::ImportFailure { items, .. } if usage.by_album() => {
            env.albums(&albums_of(usage, detail, items), true);
        }
        Body::Download { items, file, .. } if usage.by_album() => {
            env.albums(&albums_of(usage, detail, items), false);
            env.put("AddedTrackPaths", &file.path);
        }
        Body::ImportComplete { items, files, .. } if usage.by_album() => {
            env.albums(&albums_of(usage, detail, items), false);
            env.put("AddedTrackPaths", &joined_by(files, "|", |f| f.path.clone()));
        }
        Body::FileDelete { items, .. } | Body::ItemDelete { items, .. } | Body::Retag { items, .. } => {
            env.albums(&albums_of(usage, detail, items), false);
        }
        _ => {}
    }
    env
}

/// The variables that follow from the announcement alone.
fn variables(ctx: &Ctx, announcement: &Announcement, usages: &[NotificationUse]) -> Env {
    let usage = &usages[0];
    let label = usage.env_title;
    // Lidarr's scripts act on an import of its own name.
    let imported = if usage.by_album() { "AlbumDownload" } else { "Download" };
    match &announcement.body {
        Body::Grab { title, items, release } => {
            let mut env = Env::new(usages, ctx, "Grab");
            env.title(usage, title, true, true, true);
            env.items(usage, "Release", items, false);
            env.put("Release_Title", &release.title);
            env.put("Release_Indexer", release.indexer.as_deref().unwrap_or(""));
            env.put("Release_Size", &release.size.map(|s| s.to_string()).unwrap_or_default());
            env.put("Release_ReleaseGroup", release.release_group.as_deref().unwrap_or(""));
            env.put("Release_Quality", release.quality.as_deref().unwrap_or(""));
            env.put("Release_QualityVersion", &release.quality_version.to_string());
            env.put("IndexerFlags", &release.indexer_flags.join(", "));
            if usage.items.is_some() {
                env.put("Release_IndexerFlags", &release.indexer_flags.join(", "));
            }
            env.release_type(release);
            env.client(Some(release));
            env.put("Release_CustomFormat", &release.custom_formats.join("|"));
            env.put("Release_CustomFormatScore", &release.custom_format_score.to_string());
            env
        }
        Body::ReleaseGrab { release } => {
            let mut env = Env::new(usages, ctx, "Grab");
            env.put("Release_Title", &release.title);
            env.put("Release_Indexer", release.indexer.as_deref().unwrap_or(""));
            env.put("Release_Size", &release.size.map(|s| s.to_string()).unwrap_or_default());
            env.put("Release_Quality", release.quality.as_deref().unwrap_or(""));
            env.put("IndexerFlags", &release.indexer_flags.join(", "));
            env.client(Some(release));
            env
        }
        Body::ImportComplete { title, items, files, release, source_path, destination_path } => {
            let mut env = Env::new(usages, ctx, imported);
            env.title(usage, title, true, false, false);
            let group = format!("{}File", usage.file_label());
            let joined = |f: &dyn Fn(&FileInfo) -> String| files.iter().map(f).collect::<Vec<_>>().join("|");
            env.file_var("Ids", &joined(&|f| f.id.to_string()));
            env.file_var("Count", &files.len().to_string());
            env.file_var("RelativePaths", &joined(&|f| f.relative_path.clone()));
            env.file_var("Paths", &joined(&|f| f.path.clone()));
            env.items(usage, &group, items, true);
            env.file_var("Qualities", &joined(&|f| f.quality.clone().unwrap_or_default()));
            env.file_var("QualityVersions", &joined(&|f| f.quality_version.to_string()));
            env.file_var("ReleaseGroups", &joined(&|f| f.release_group.clone().unwrap_or_default()));
            env.file_var("SceneNames", &joined(&|f| f.scene_name.clone().unwrap_or_default()));
            env.client(release.as_ref());
            let first = files.first();
            env.put(
                "Release_Group",
                release
                    .as_ref()
                    .and_then(|r| r.release_group.as_deref())
                    .or_else(|| first.and_then(|f| f.release_group.as_deref()))
                    .unwrap_or(""),
            );
            env.put(
                "Release_Quality",
                release
                    .as_ref()
                    .and_then(|r| r.quality.as_deref())
                    .or_else(|| first.and_then(|f| f.quality.as_deref()))
                    .unwrap_or(""),
            );
            env.put(
                "Release_QualityVersion",
                &release
                    .as_ref()
                    .map(|r| r.quality_version)
                    .or_else(|| first.map(|f| f.quality_version))
                    .unwrap_or(1)
                    .to_string(),
            );
            match release {
                Some(release) => env.release(release),
                None => {
                    env.put("Release_Indexer", "");
                    env.put("Release_Size", "");
                    env.put("Release_Title", "");
                }
            }
            let folder_of =
                |path: &str| Path::new(path).parent().and_then(Path::to_str).unwrap_or("").to_string();
            env.put("SourcePath", source_path);
            env.put("SourceFolder", &folder_of(source_path));
            env.put("DestinationPath", destination_path);
            env.put("DestinationFolder", &folder_of(destination_path));
            env
        }
        Body::Download { title, items, file, release, deleted_files, is_upgrade } => {
            let mut env = Env::new(usages, ctx, imported);
            env.put("IsUpgrade", if *is_upgrade { "True" } else { "False" });
            env.title(usage, title, true, true, true);
            env.items(usage, &format!("{}File", usage.file_label()), items, true);
            env.file_var("Id", &file.id.to_string());
            env.file_var("RelativePath", &file.relative_path);
            env.file_var("Path", &file.path);
            env.file_var("Quality", file.quality.as_deref().unwrap_or(""));
            env.file_var("QualityVersion", &file.quality_version.to_string());
            env.file_var("ReleaseGroup", file.release_group.as_deref().unwrap_or(""));
            env.file_var("SceneName", file.scene_name.as_deref().unwrap_or(""));
            let source = file.source_path.as_deref().unwrap_or("");
            env.file_var("SourcePath", source);
            env.file_var("SourceFolder", Path::new(source).parent().and_then(Path::to_str).unwrap_or(""));
            env.client(release.as_ref());
            if let Some(info) = &file.media_info {
                env.file_var(
                    "MediaInfo_AudioChannels",
                    &info.audio_channels.map(|c| format!("{c:.1}")).unwrap_or_default(),
                );
                env.file_var("MediaInfo_AudioCodec", info.audio_codec.as_deref().unwrap_or(""));
                let mut distinct: Vec<&str> = Vec::new();
                for language in &info.audio_languages {
                    if !distinct.contains(&language.as_str()) {
                        distinct.push(language);
                    }
                }
                env.file_var("MediaInfo_AudioLanguages", &distinct.join(" / "));
                env.file_var("MediaInfo_Languages", &info.audio_languages.join(" / "));
                env.file_var("MediaInfo_Height", &info.height.map(|h| h.to_string()).unwrap_or_default());
                env.file_var("MediaInfo_Width", &info.width.map(|w| w.to_string()).unwrap_or_default());
                env.file_var("MediaInfo_Subtitles", &info.subtitles.join(" / "));
                env.file_var("MediaInfo_VideoCodec", info.video_codec.as_deref().unwrap_or(""));
                env.file_var(
                    "MediaInfo_VideoDynamicRangeType",
                    info.video_dynamic_range.as_deref().unwrap_or(""),
                );
            }
            env.file_var("CustomFormat", &file.custom_formats.join("|"));
            env.file_var("CustomFormatScore", &file.custom_format_score.to_string());
            if let Some(release) = release {
                env.release(release);
            }
            if !deleted_files.is_empty() {
                env.put(
                    "DeletedRelativePaths",
                    &deleted_files.iter().map(|f| f.relative_path.clone()).collect::<Vec<_>>().join("|"),
                );
                env.put(
                    "DeletedPaths",
                    &deleted_files.iter().map(|f| f.path.clone()).collect::<Vec<_>>().join("|"),
                );
                env.put(
                    "DeletedDateAdded",
                    &deleted_files.iter().map(|f| f.added_at.to_rfc3339()).collect::<Vec<_>>().join("|"),
                );
                env.put(
                    "DeletedRecycleBinPaths",
                    &joined_by(deleted_files, "|", |f| f.recycle_bin_path.clone().unwrap_or_default()),
                );
            }
            env
        }
        Body::Rename { title, files } => {
            let mut env = Env::new(usages, ctx, "Rename");
            env.title(usage, title, true, false, true);
            env.file_var("Ids", &files.iter().map(|f| f.file.id.to_string()).collect::<Vec<_>>().join(","));
            env.file_var(
                "RelativePaths",
                &files.iter().map(|f| f.file.relative_path.clone()).collect::<Vec<_>>().join("|"),
            );
            env.file_var("Paths", &files.iter().map(|f| f.file.path.clone()).collect::<Vec<_>>().join("|"));
            env.file_var(
                "PreviousRelativePaths",
                &files.iter().map(|f| f.previous_relative_path.clone()).collect::<Vec<_>>().join("|"),
            );
            env.file_var(
                "PreviousPaths",
                &files.iter().map(|f| f.previous_path.clone()).collect::<Vec<_>>().join("|"),
            );
            env
        }
        Body::TitleAdded { title } => {
            let mut env = Env::new(usages, ctx, &usage.added_event());
            env.title(usage, title, true, false, false);
            env.title_var("AddMethod", "");
            env
        }
        Body::FileDelete { title, items, file, reason } => {
            let mut env = Env::new(usages, ctx, &format!("{}FileDelete", usage.file_label()));
            env.items(usage, &format!("{}File", usage.file_label()), items, true);
            env.file_var("DeleteReason", reason_text(*reason));
            env.title(usage, title, true, true, false);
            env.file_var("Id", &file.id.to_string());
            env.file_var("RelativePath", &file.relative_path);
            env.file_var("Path", &file.path);
            env.file_var("Size", &file.size.to_string());
            env.file_var("Quality", file.quality.as_deref().unwrap_or(""));
            env.file_var("QualityVersion", &file.quality_version.to_string());
            env.file_var("ReleaseGroup", file.release_group.as_deref().unwrap_or(""));
            env.file_var("SceneName", file.scene_name.as_deref().unwrap_or(""));
            env
        }
        Body::TitleDelete { title, deleted_files, size } => {
            let event = if usage.by_album() { "Deleted" } else { "Delete" };
            let mut env = Env::new(usages, ctx, &format!("{label}{event}"));
            env.title(usage, title, true, true, false);
            env.title_var("DeletedFiles", if *deleted_files { "True" } else { "False" });
            if *deleted_files {
                env.title_var("Folder_Size", &size.to_string());
            }
            env
        }
        Body::HealthIssue { issue } => {
            let mut env = Env::new(usages, ctx, "HealthIssue");
            env.put("Health_Issue_Level", &capitalised(&issue.level));
            env.put("Health_Issue_Message", &issue.message);
            env.put("Health_Issue_Type", &issue.source);
            env.put("Health_Issue_Wiki", "");
            env
        }
        Body::HealthRestored { issue } => {
            let mut env = Env::new(usages, ctx, "HealthRestored");
            env.put("Health_Restored_Level", &capitalised(&issue.level));
            env.put("Health_Restored_Message", &issue.message);
            env.put("Health_Restored_Type", &issue.source);
            env.put("Health_Restored_Wiki", "");
            env
        }
        Body::ApplicationUpdate { message, previous_version, new_version } => {
            let mut env = Env::new(usages, ctx, "ApplicationUpdate");
            env.put("Update_Message", message);
            env.put("Update_NewVersion", new_version);
            env.put("Update_PreviousVersion", previous_version);
            env
        }
        Body::Request { notice } => {
            let mut env = Env::new(usages, ctx, "Request");
            env.put("Request_NotificationType", notice.event.upstream_name());
            env.put("Request_Event", notice.event.label());
            env.put("Request_Subject", &notice.subject);
            env.put("Request_Message", &notice.message);
            env.put("Request_Image", &crate::request::image(ctx, notice).unwrap_or_default());
            env.put("Request_Url", &crate::request::link(ctx, notice));
            if let Some(media) = &notice.media {
                env.put("Request_Media_Type", &media.media_type);
                env.put("Request_Media_Title", &media.title);
                env.put("Request_Media_ForeignId", &media.foreign_id);
                env.put("Request_Media_TmdbId", &media.tmdb_id.map(|i| i.to_string()).unwrap_or_default());
                env.put("Request_Media_TvdbId", &media.tvdb_id.map(|i| i.to_string()).unwrap_or_default());
                env.put("Request_Media_Status", &media.status);
            }
            if let Some(request) = &notice.request {
                env.put("Request_Id", &request.id.to_string());
                env.put("Request_RequestedBy", &request.requested_by.display_name);
                env.put("Request_Is4k", &request.is_4k.to_string());
                env.put("Request_Status", &request.status);
            }
            if let Some(issue) = &notice.issue {
                env.put("Issue_Id", &issue.id.to_string());
                env.put("Issue_Type", &issue.kind);
                env.put("Issue_Status", &issue.status);
                env.put("Issue_ReportedBy", &issue.reported_by.display_name);
            }
            if let Some(comment) = &notice.comment {
                env.put("Comment_Message", &comment.message);
                env.put("Comment_User", &comment.user.display_name);
            }
            env
        }
        Body::Maintenance { source, subject, lines } => {
            let mut env = Env::new(usages, ctx, "Maintenance");
            env.put("Maintenance_Source", source);
            env.put("Maintenance_Subject", subject);
            env.put("Maintenance_Lines", &lines.join("\n"));
            env
        }
        Body::SubtitleDownload { title, items, subtitle } => {
            let mut env = Env::new(usages, ctx, "SubtitleDownload");
            env.title(usage, title, true, false, false);
            env.put("Subtitle_Language", &subtitle.language);
            env.put("Subtitle_LanguageCode", &subtitle.language_code);
            env.put("Subtitle_Forced", if subtitle.forced { "True" } else { "False" });
            env.put("Subtitle_HearingImpaired", if subtitle.hearing_impaired { "True" } else { "False" });
            env.put("Subtitle_Action", &subtitle.action);
            env.put("Subtitle_Message", &subtitle.message);
            env.put("Subtitle_Path", subtitle.path.as_deref().unwrap_or(""));
            env.put("Subtitle_VideoPath", &subtitle.video_path);
            env.put("Subtitle_Items", &items.iter().map(|i| i.name.clone()).collect::<Vec<_>>().join("|"));
            env
        }
        Body::ManualInteractionRequired { title, release, .. } => {
            let mut env = Env::new(usages, ctx, "ManualInteractionRequired");
            if let Some(title) = title {
                env.title(usage, title, true, true, false);
            }
            env.client(Some(release));
            env.put("Download_Size", &release.size.map(|s| s.to_string()).unwrap_or_default());
            env.put("Download_Title", &release.title);
            env
        }
        Body::ItemDelete { title, items, deleted_files, .. } => {
            let kind = capitalised(items.first().map(|i| i.kind.as_str()).unwrap_or("item"));
            let mut env = Env::new(usages, ctx, &format!("{kind}Deleted"));
            env.title(usage, title, true, false, false);
            if let Some(item) = items.first() {
                env.put(&format!("{kind}_Id"), &item.id.to_string());
                env.put(&format!("{kind}_Title"), &item.name);
                env.put(&format!("{kind}_ReleaseDate"), item.date.as_deref().unwrap_or(""));
            }
            env.title_var("DeletedFiles", if *deleted_files { "True" } else { "False" });
            env
        }
        Body::Retag { title, items, file, .. } => {
            let mut env = Env::new(usages, ctx, &format!("{}Retag", usage.file_label()));
            env.title(usage, title, true, false, false);
            env.items(usage, &format!("{}File", usage.file_label()), items, true);
            env.file_var("Id", &file.id.to_string());
            env.file_var("Path", &file.path);
            env.file_var("Quality", file.quality.as_deref().unwrap_or(""));
            env.file_var("QualityVersion", &file.quality_version.to_string());
            env.file_var("ReleaseGroup", file.release_group.as_deref().unwrap_or(""));
            env.file_var("SceneName", file.scene_name.as_deref().unwrap_or(""));
            env
        }
        Body::DownloadFailure { title, release, message, .. } => {
            let mut env = Env::new(usages, ctx, "DownloadFailure");
            if let Some(title) = title {
                env.title(usage, title, true, false, false);
            }
            env.client(Some(release));
            env.put("Download_Quality", release.quality.as_deref().unwrap_or(""));
            env.put("Download_QualityVersion", &release.quality_version.to_string());
            env.put("Download_Message", message);
            env.release(release);
            env
        }
        Body::ImportFailure { title, items, release, messages, source_path } => {
            let mut env = Env::new(usages, ctx, "ImportFailure");
            if let Some(title) = title {
                env.title(usage, title, true, false, false);
            }
            env.items(usage, "Release", items, true);
            env.client(release.as_ref());
            if let Some(release) = release {
                env.release(release);
            }
            env.put("SourcePath", source_path);
            env.put("Import_Messages", &messages.join("|"));
            env
        }
    }
}

impl CustomScript {
    /// Runs the script to its end. `Some` says how it ended when not with code 0.
    async fn run(&self, ctx: &Ctx, env: Env) -> Result<Option<String>> {
        let minutes = Some(self.settings.int("timeout")).filter(|m| *m > 0).unwrap_or(SCRIPT_MINUTES);
        let mut program = Program::new().timeout(Duration::from_secs(minutes.unsigned_abs() * 60));
        for (name, value) in env.list {
            program = program.env(name, value);
        }
        let path = self.settings.text("path");
        let output = ctx.fs.run_program(Path::new(&path), program).await.map_err(|error| match &error {
            FsError::Io { source, .. } if source.kind() == std::io::ErrorKind::TimedOut => Error::service(
                "the script",
                format!("{path} ran longer than its Timeout of {minutes} min and was stopped"),
            ),
            _ => Error::from(error),
        })?;
        if output.status == Some(0) {
            return Ok(None);
        }
        let said =
            String::from_utf8_lossy(if output.stderr.is_empty() { &output.stdout } else { &output.stderr })
                .trim()
                .to_string();
        let said: String = said.chars().take(300).collect();
        Ok(Some(match output.status {
            Some(code) if said.is_empty() => format!("exited with code {code}"),
            Some(code) => format!("exited with code {code}: {said}"),
            None => "was stopped by a signal".to_string(),
        }))
    }
}

#[async_trait::async_trait]
impl Target for CustomScript {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let detail = held(ctx, announcement).await;
        // A script that ran was told. What it exits with is shown, and, as upstream, does not
        // count against it: many scripts end with a test that is false for events they skip.
        if let Some(said) = self.run(ctx, environment(ctx, announcement, detail.as_ref())).await? {
            *self.complaint.lock().unwrap_or_else(|e| e.into_inner()) = Some(format!("the script: {said}"));
        }
        Ok(())
    }

    fn complaint(&self) -> Option<String> {
        self.complaint.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }

    fn keeps_its_own_time(&self) -> bool {
        true
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        let path = self.settings.text("path");
        if !Path::new(&path).is_file() {
            return Err(Error::invalid("the script does not exist: File does not exist"));
        }
        match self.run(ctx, Env::new(&ctx.usages(None), ctx, "Test")).await? {
            Some(said) => Err(Error::service("the script", said)),
            None => Ok(()),
        }
    }
}

// ----- Webhook and Notifiarr ----------------------------------------------------------------

/// The items of a payload, as upstream lists episodes.
fn item_list(title: &TitleInfo, items: &[ItemInfo]) -> Value {
    items
        .iter()
        .map(|i| {
            json!({
                "id": i.id,
                "episodeNumber": i.number,
                "seasonNumber": i.parent_number,
                "title": i.name,
                "overview": text_of(&i.data, "overview"),
                "airDate": i.date,
                "airDateUtc": air_moment(i),
                "finaleType": i.data["finaleType"],
                "tvdbId": i.data["tvdbId"].as_i64().unwrap_or(0),
                "seriesId": title.id,
            })
        })
        .collect::<Vec<_>>()
        .into()
}

fn image_list(title: &TitleInfo) -> Vec<Value> {
    title.images.iter().map(|i| image_object(&i.kind, &i.url)).collect()
}

fn image_object(kind: &str, url: &str) -> Value {
    json!({ "coverType": camel_case(kind), "url": url, "remoteUrl": url })
}

fn language(name: &str) -> Value {
    json!({ "name": name })
}

/// The identifiers of a title, under the names upstream's payloads give them.
fn insert_ids(object: &mut Map<String, Value>, title: &TitleInfo) {
    for (source, id) in &title.links {
        let value: Value = match id.parse::<i64>() {
            Ok(n) if source != "imdb" => n.into(),
            _ => id.clone().into(),
        };
        let name = if source == "tvmaze" { "tvMazeId".into() } else { format!("{source}Id") };
        object.insert(name, value);
    }
}

fn title_object(title: &TitleInfo, usage: &NotificationUse, detail: Option<&TitleDetail>) -> Value {
    let mut object = Map::new();
    object.insert("id".into(), title.id.into());
    object.insert("title".into(), title.name.clone().into());
    object.insert("year".into(), title.year.unwrap_or(0).into());
    object.insert("releaseDate".into(), title.release_date.clone().unwrap_or_default().into());
    // Radarr calls a title's folder folderPath; Sonarr and Lidarr call it path.
    let folder = if usage.items.is_some() { "path" } else { "folderPath" };
    object.insert(folder.into(), title.path.clone().unwrap_or_default().into());
    insert_ids(&mut object, title);
    let data = data_of(title, detail);
    if usage.by_album() {
        object.insert("name".into(), title.name.clone().into());
        let mbid = title.links.get("musicbrainz").cloned().unwrap_or_default();
        object.insert("mbId".into(), mbid.into());
        object.insert("type".into(), text_of(data, "artistType").into());
        object.insert("disambiguation".into(), text_of(data, "disambiguation").into());
    } else if usage.items.is_some() {
        object.insert("titleSlug".into(), text_of(data, "titleSlug").into());
        object.insert("type".into(), text_of(data, "seriesType").into());
        object.insert("originalCountry".into(), text_of(data, "originalCountry").into());
    }
    object.insert("overview".into(), title.overview.clone().unwrap_or_default().into());
    object.insert("genres".into(), title.genres.clone().into());
    object.insert("images".into(), image_list(title).into());
    let mut tags = title.tags.clone();
    tags.sort();
    object.insert("tags".into(), tags.into());
    object.insert("originalLanguage".into(), language(title.original_language.as_deref().unwrap_or("")));
    Value::Object(object)
}

fn album_object(album: &Album) -> Value {
    let of = |key: &str| album.data.get(key).cloned().unwrap_or(Value::Null);
    let kept = album.data.get("images").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default();
    let images: Vec<Value> =
        kept.iter().map(|image| image_object(&text_of(image, "kind"), &text_of(image, "url"))).collect();
    json!({
        "id": album.id,
        "mbId": album.mbid,
        "title": album.title,
        "disambiguation": of("disambiguation"),
        "overview": of("overview"),
        "albumType": of("albumType"),
        "secondaryAlbumTypes": of("secondaryTypes"),
        "releaseDate": (!album.date.is_empty()).then_some(&album.date),
        "genres": of("genres"),
        "images": images,
    })
}

fn track_list(items: &[ItemInfo], detail: Option<&TitleDetail>) -> Value {
    items
        .iter()
        .map(|i| {
            let item = detail.and_then(|d| d.items.iter().find(|t| t.id == i.id));
            let number = item
                .map(|t| text_of(&t.data, "trackNumber"))
                .filter(|n| !n.is_empty())
                .or_else(|| i.number.map(|n| n.to_string()));
            json!({ "id": i.id, "title": i.name, "trackNumber": number })
        })
        .collect::<Vec<_>>()
        .into()
}

fn remote_title(title: &TitleInfo) -> Value {
    let mut object = Map::new();
    insert_ids(&mut object, title);
    object.insert("title".into(), title.name.clone().into());
    object.insert("year".into(), title.year.unwrap_or(0).into());
    Value::Object(object)
}

fn file_object(file: &FileInfo) -> Value {
    let mut object = json!({
        "id": file.id,
        "relativePath": file.relative_path,
        "path": file.path,
        "quality": file.quality,
        "qualityVersion": file.quality_version,
        "releaseGroup": file.release_group,
        "sceneName": file.scene_name,
        "indexerFlags": "",
        "size": file.size,
        "dateAdded": file.added_at,
        "languages": file.languages.iter().map(|l| language(l)).collect::<Vec<_>>(),
    });
    if let Some(info) = &file.media_info {
        object["mediaInfo"] = json!({
            "audioChannels": info.audio_channels.unwrap_or(0.0),
            "audioCodec": info.audio_codec,
            "audioLanguages": info.audio_languages,
            "height": info.height.unwrap_or(0),
            "width": info.width.unwrap_or(0),
            "subtitles": info.subtitles,
            "videoCodec": info.video_codec,
            "videoDynamicRange": info.video_dynamic_range,
            "videoDynamicRangeType": info.video_dynamic_range,
        });
    }
    object
}

fn grab_release(release: &ReleaseInfo) -> Value {
    json!({
        "quality": release.quality,
        "qualityVersion": release.quality_version,
        "releaseGroup": release.release_group,
        "releaseTitle": release.title,
        "indexer": release.indexer,
        "size": release.size.unwrap_or(0),
        "customFormatScore": release.custom_format_score,
        "customFormats": release.custom_formats,
        "languages": release.languages.iter().map(|l| language(l)).collect::<Vec<_>>(),
        "indexerFlags": release.indexer_flags,
    })
}

fn grabbed_release(release: Option<&ReleaseInfo>) -> Value {
    match release {
        Some(r) => {
            let mut value = json!({
                "releaseTitle": r.title,
                "indexer": r.indexer,
                "size": r.size.unwrap_or(0),
                "indexerFlags": r.indexer_flags,
            });
            if let Some(name) = &r.release_type {
                value["releaseType"] = name.clone().into();
            }
            value
        }
        None => json!({ "releaseTitle": null, "indexer": null, "size": 0, "indexerFlags": [] }),
    }
}

fn format_info(names: &[String], score: i32) -> Value {
    json!({
        "customFormats": names.iter().enumerate().map(|(i, n)| json!({ "id": i + 1, "name": n })).collect::<Vec<_>>(),
        "customFormatScore": score,
    })
}

/// The JSON a webhook is sent for an announcement, as upstream's applications write it.
pub fn payload(ctx: &Ctx, announcement: &Announcement, detail: Option<&TitleDetail>) -> Value {
    let usage = ctx.usage_of(announcement);
    let (label, camel) = (usage.label, usage.camel());
    let title_object = |title: &TitleInfo| title_object(title, &usage, detail);
    // What an announcement's items are listed as: episodes, or the albums Lidarr's tracks are on.
    let listed = |title: &TitleInfo, items: &[ItemInfo]| -> Option<(&'static str, Value)> {
        let names = usage.items?;
        Some(if usage.by_album() {
            let albums: Vec<Value> = albums_of(&usage, detail, items).iter().map(album_object).collect();
            (names.list, albums.into())
        } else {
            (names.list, item_list(title, items))
        })
    };
    // What a payload about files says of what they hold: for Lidarr the album and the tracks,
    // one album as upstream sends it.
    let held_by_files = |title: &TitleInfo, items: &[ItemInfo]| -> Vec<(&'static str, Value)> {
        if !usage.by_album() {
            return listed(title, items).into_iter().collect();
        }
        let albums = albums_of(&usage, detail, items);
        let mut out = vec![("tracks", track_list(items, detail))];
        match albums.as_slice() {
            [] => {}
            [one] => out.push(("album", album_object(one))),
            more => out.push(("albums", more.iter().map(album_object).collect::<Vec<_>>().into())),
        }
        out
    };
    let mut out = Map::new();
    let mut put = |key: &str, value: Value| {
        out.insert(key.to_string(), value);
    };
    let event = |name: &str| -> Value { name.into() };
    match &announcement.body {
        Body::Grab { title, items, release } => {
            put("eventType", event("Grab"));
            put(&camel, title_object(title));
            if let Some((key, list)) = listed(title, items) {
                put(key, list);
            }
            put(&format!("remote{label}"), remote_title(title));
            put("release", grab_release(release));
            put("downloadClient", release.download_client.clone().into());
            put("downloadClientType", release.download_client_type.clone().into());
            put("downloadId", release.download_id.clone().into());
            put("customFormatInfo", format_info(&release.custom_formats, release.custom_format_score));
        }
        Body::ReleaseGrab { release } => {
            put("eventType", event("Grab"));
            put("release", grab_release(release));
            put("downloadClient", release.download_client.clone().into());
            put("downloadClientType", release.download_client_type.clone().into());
            put("downloadId", release.download_id.clone().into());
        }
        Body::ImportComplete { title, items, files, release, source_path, destination_path } => {
            put("eventType", event("Download"));
            put(&camel, title_object(title));
            for (key, value) in held_by_files(title, items) {
                put(key, value);
            }
            put(
                &format!("{}Files", usage.file_camel()),
                files.iter().map(file_object).collect::<Vec<_>>().into(),
            );
            put("fileCount", files.len().into());
            put("release", grabbed_release(release.as_ref()));
            put("downloadClient", release.as_ref().and_then(|r| r.download_client.clone()).into());
            put("downloadClientType", release.as_ref().and_then(|r| r.download_client_type.clone()).into());
            put("downloadId", release.as_ref().and_then(|r| r.download_id.clone()).into());
            put("sourcePath", source_path.clone().into());
            put("destinationPath", destination_path.clone().into());
        }
        Body::Download { title, items, file, release, deleted_files, is_upgrade } => {
            put("eventType", event("Download"));
            put(&camel, title_object(title));
            for (key, value) in held_by_files(title, items) {
                put(key, value);
            }
            put(&format!("remote{label}"), remote_title(title));
            let mut file_value = file_object(file);
            file_value["sourcePath"] = file.source_path.clone().into();
            // Lidarr sends the files as a list.
            if usage.by_album() {
                put(&format!("{}Files", usage.file_camel()), vec![file_value.clone()].into());
            }
            put(&format!("{}File", usage.file_camel()), file_value);
            put("release", grabbed_release(release.as_ref()));
            put("isUpgrade", (*is_upgrade).into());
            put("downloadClient", release.as_ref().and_then(|r| r.download_client.clone()).into());
            put("downloadClientType", release.as_ref().and_then(|r| r.download_client_type.clone()).into());
            put("downloadId", release.as_ref().and_then(|r| r.download_id.clone()).into());
            if !deleted_files.is_empty() {
                let gone = |file: &FileInfo| {
                    let mut value = file_object(file);
                    value["recycleBinPath"] = file.recycle_bin_path.clone().into();
                    value
                };
                put("deletedFiles", deleted_files.iter().map(gone).collect::<Vec<_>>().into());
            }
            put("customFormatInfo", format_info(&file.custom_formats, file.custom_format_score));
        }
        Body::Rename { title, files } => {
            put("eventType", event("Rename"));
            put(&camel, title_object(title));
            let renamed: Vec<Value> = files
                .iter()
                .map(|f| {
                    let mut value = file_object(&f.file);
                    value["previousRelativePath"] = f.previous_relative_path.clone().into();
                    value["previousPath"] = f.previous_path.clone().into();
                    value
                })
                .collect();
            put(&format!("renamed{}Files", usage.file_label()), renamed.into());
        }
        Body::TitleAdded { title } => {
            put("eventType", event(&usage.added_event()));
            put(&camel, title_object(title));
            put("addMethod", "unknown".into());
        }
        Body::TitleDelete { title, deleted_files, size } => {
            put("eventType", event(&format!("{label}Delete")));
            put(&camel, title_object(title));
            put("deletedFiles", (*deleted_files).into());
            if *deleted_files {
                put(&format!("{camel}FolderSize"), (*size).into());
            }
        }
        Body::FileDelete { title, items, file, reason } => {
            put("eventType", event(&format!("{}FileDelete", usage.file_label())));
            put(&camel, title_object(title));
            for (key, value) in held_by_files(title, items) {
                put(key, value);
            }
            put(&format!("{}File", usage.file_camel()), file_object(file));
            put("deleteReason", camel_case(reason_text(*reason)).into());
        }
        Body::HealthIssue { issue } => {
            put("eventType", event("Health"));
            put("level", issue.level.clone().into());
            put("message", issue.message.clone().into());
            put("type", issue.source.clone().into());
            put("wikiUrl", Value::Null);
        }
        Body::HealthRestored { issue } => {
            put("eventType", event("HealthRestored"));
            put("level", issue.level.clone().into());
            put("message", issue.message.clone().into());
            put("type", issue.source.clone().into());
            put("wikiUrl", Value::Null);
        }
        Body::ApplicationUpdate { message, previous_version, new_version } => {
            put("eventType", event("ApplicationUpdate"));
            put("message", message.clone().into());
            put("previousVersion", previous_version.clone().into());
            put("newVersion", new_version.clone().into());
        }
        Body::Request { notice } => {
            put("eventType", event("Request"));
            if let Ok(Value::Object(seerr)) = crate::request::webhook_payload(ctx, "", notice) {
                for (key, value) in seerr {
                    put(&key, value);
                }
            }
            put("url", crate::request::link(ctx, notice).into());
        }
        Body::Maintenance { source, subject, lines } => {
            put("eventType", event("Maintenance"));
            put("source", source.clone().into());
            put("message", subject.clone().into());
            put("lines", lines.clone().into());
        }
        Body::SubtitleDownload { title, items, subtitle } => {
            put("eventType", event("SubtitleDownload"));
            put(&camel, title_object(title));
            put(
                "items",
                items
                    .iter()
                    .map(|i| json!({ "id": i.id, "kind": i.kind, "parentNumber": i.parent_number, "number": i.number, "title": i.name }))
                    .collect::<Vec<_>>()
                    .into(),
            );
            put("subtitle", serde_json::to_value(subtitle).unwrap_or(Value::Null));
        }
        Body::ManualInteractionRequired { title, release, messages } => {
            put("eventType", event("ManualInteractionRequired"));
            put(&camel, title.as_ref().map(title_object).unwrap_or(Value::Null));
            put(
                "downloadInfo",
                json!({
                    "quality": release.quality,
                    "qualityVersion": release.quality_version,
                    "title": release.title,
                    "indexer": release.indexer,
                    "size": release.size.unwrap_or(0),
                }),
            );
            put("downloadClient", release.download_client.clone().into());
            put("downloadClientType", release.download_client_type.clone().into());
            put("downloadId", release.download_id.clone().into());
            put("downloadStatus", "Warning".into());
            put("downloadStatusMessages", json!([{ "title": release.title, "messages": messages }]));
            put("customFormatInfo", format_info(&release.custom_formats, release.custom_format_score));
            put("release", grabbed_release(Some(release)));
        }
        Body::ItemDelete { title, items, deleted_files, .. } => {
            let kind = items.first().map(|i| i.kind.clone()).unwrap_or_else(|| "item".into());
            put("eventType", event(&format!("{}Delete", capitalised(&kind))));
            put(&camel, title_object(title));
            if let Some(album) = albums_of(&usage, detail, items).first() {
                put(&kind, album_object(album));
            } else if let Some(item) = items.first() {
                put(&kind, json!({ "id": item.id, "title": item.name, "releaseDate": item.date }));
            }
            put("deletedFiles", (*deleted_files).into());
        }
        Body::Retag { title, file, .. } => {
            put("eventType", event("Retag"));
            put(&camel, title_object(title));
            put(&format!("{}File", usage.file_camel()), file_object(file));
        }
        Body::DownloadFailure { release, .. } => {
            put("eventType", event("DownloadFailure"));
            put("downloadClient", release.download_client.clone().into());
            put("downloadId", release.download_id.clone().into());
            put("quality", release.quality.clone().into());
            put("qualityVersion", release.quality_version.into());
            put("releaseTitle", release.title.clone().into());
        }
        Body::ImportFailure { title, items, release, .. } => {
            put("eventType", event("ImportFailure"));
            put(&camel, title.as_ref().map(title_object).unwrap_or(Value::Null));
            if let Some((key, list)) = title.as_ref().and_then(|title| listed(title, items)) {
                put(key, list);
            }
            put("isUpgrade", false.into());
            put("downloadClient", release.as_ref().and_then(|r| r.download_client.clone()).into());
            put("downloadClientType", release.as_ref().and_then(|r| r.download_client_type.clone()).into());
            put("downloadId", release.as_ref().and_then(|r| r.download_id.clone()).into());
        }
    }
    let mut full = Map::new();
    full.insert("eventType".into(), out.remove("eventType").unwrap_or(Value::Null));
    full.insert("instanceName".into(), ctx.app_title().into());
    full.insert("applicationUrl".into(), ctx.app_url().into());
    full.extend(out);
    Value::Object(full)
}

/// What a test sends: an example of a title as each of `usages` words it, so that a receiver
/// written for any of them finds what it looks for.
fn test_payload(ctx: &Ctx, usages: &[NotificationUse]) -> Value {
    let mut out = Map::new();
    out.insert("eventType".into(), "Test".into());
    out.insert("instanceName".into(), ctx.app_title().into());
    out.insert("applicationUrl".into(), ctx.app_url().into());
    for usage in usages {
        let folder = if usage.items.is_some() { "path" } else { "folderPath" };
        let mut title = json!({
            "id": 1,
            "title": "Test Title",
            "year": 1970,
            "releaseDate": "1970-01-01",
            "tags": ["test-tag"],
        });
        title[folder] = "C:\\testpath".into();
        if usage.by_album() {
            title["name"] = "Test Name".into();
            title["mbId"] = "aaaaa-aaa-aaaa-aaaaaa".into();
        }
        out.insert(usage.camel(), title);
        if let Some(names) = usage.items {
            let item = if usage.by_album() {
                json!({ "id": 123, "title": "Test title" })
            } else {
                json!({ "id": 123, "episodeNumber": 1, "seasonNumber": 1, "title": "Test title" })
            };
            out.insert(names.list.into(), vec![item].into());
        }
        out.insert(
            format!("remote{}", usage.label),
            json!({ "tmdbId": 1234, "imdbId": "5678", "title": "Test title", "year": 1970 }),
        );
    }
    out.insert(
        "release".into(),
        json!({
            "indexer": "Test Indexer",
            "quality": "Test Quality",
            "qualityVersion": 1,
            "releaseGroup": "Test Group",
            "releaseTitle": "Test Title",
            "size": 9999999,
        }),
    );
    Value::Object(out)
}

pub const WEBHOOK: Kind = Kind {
    id: "Webhook",
    name: "Webhook",
    link: "",
    message: None,
    supports: ALL,
    fields: |_| {
        vec![
            Field::url("url", "Webhook URL", "").required().secret(),
            Field::select(
                "method",
                "Method",
                "Which HTTP method to use submit to the Webservice",
                &[("POST", "POST"), ("PUT", "PUT")],
                "POST",
            ),
            Field::text("username", "Username", ""),
            Field::password("password", "Password", ""),
            Field::key_values("headers", "Headers", "").advanced().secret(),
            Field::password(
                "authHeader",
                "Authorization Header",
                "Sent as the Authorization header of every request, when given",
            )
            .advanced(),
            Field::text_area(
                "jsonPayload",
                "Request JSON Payload",
                "The JSON sent for request and issue notices, with {{variables}} put in (upstream Seerr's template); empty for the default template",
            )
            .default_value(crate::request::DEFAULT_WEBHOOK_TEMPLATE)
            .advanced(),
            Field::checkbox(
                "supportVariables",
                "Variables in the URL",
                "Put {{variables}} of request notices into the webhook URL too",
                false,
            )
            .advanced(),
        ]
    },
    validate: |settings| match crate::request::check_template(Cfg(settings.clone()).str("jsonPayload")) {
        Some(problem) => vec![("jsonPayload".into(), problem)],
        None => Vec::new(),
    },
    build: |settings| Ok(Box::new(Webhook(Cfg(settings.clone())))),
};

struct Webhook(Cfg);

impl Webhook {
    async fn post(&self, ctx: &Ctx, body: &Value) -> Result<()> {
        self.post_to(ctx, self.0.str("url"), body).await
    }

    async fn post_to(&self, ctx: &Ctx, url: &str, body: &Value) -> Result<()> {
        let c = &self.0;
        let method = if c.str("method") == "PUT" { Method::PUT } else { Method::POST };
        let mut request = built(Request::new(method, url))?.json(body).map_err(Error::from)?;
        if !c.str("authHeader").is_empty() {
            request = built(request.header("Authorization", c.str("authHeader")))?;
        }
        if !c.str("username").is_empty() || !c.str("password").is_empty() {
            request =
                built(request.header("Authorization", &net::basic(c.str("username"), c.str("password"))))?;
        }
        for pair in c.pairs("headers") {
            request = built(request.header(&pair.key, &pair.value))?;
        }
        net::send(ctx, "the webhook", request).await.map(drop)
    }
}

#[async_trait::async_trait]
impl Target for Webhook {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        if let Body::Request { notice } = &announcement.body {
            let body = crate::request::webhook_payload(ctx, self.0.str("jsonPayload"), notice)?;
            let url = if self.0.flag("supportVariables") {
                crate::request::fill_variables(ctx, notice, self.0.str("url"), true)
            } else {
                self.0.text("url")
            };
            return self.post_to(ctx, &url, &body).await;
        }
        let detail = held(ctx, announcement).await;
        self.post(ctx, &payload(ctx, announcement, detail.as_ref())).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        self.post(ctx, &test_payload(ctx, &ctx.usages(None))).await
    }
}

pub const NOTIFIARR: Kind = Kind {
    id: "Notifiarr",
    name: "Notifiarr",
    link: "https://notifiarr.com",
    message: None,
    supports: ALL,
    fields: |ctx| {
        let usages = ctx.usages(None);
        let applications: Vec<(&str, &str)> =
            usages.iter().map(|u| (u.notifiarr_app, u.env_prefix)).collect();
        vec![
            Field::password("apiKey", "API Key", "Your API key from your profile")
                .required()
                .link("https://notifiarr.com"),
            Field::select(
                "application",
                "Application",
                "The Notifiarr integration that is sent what is about no movie, series or artist: health, updates and the test",
                &applications,
                applications.first().map(|(app, _)| *app).unwrap_or_default(),
            ),
        ]
    },
    validate: |_| Vec::new(),
    build: |settings| Ok(Box::new(Notifiarr(Cfg(settings.clone())))),
};

struct Notifiarr(Cfg);

impl Notifiarr {
    /// Whose integration at Notifiarr an announcement about `media_type` goes to: its own, and
    /// for what is about none the one the settings name.
    fn application(&self, ctx: &Ctx, media_type: Option<&str>) -> NotificationUse {
        let usages = ctx.usages(media_type);
        let chosen = self.0.str("application");
        match usages.as_slice() {
            [own] => *own,
            all => *all.iter().find(|u| u.notifiarr_app == chosen).unwrap_or(&all[0]),
        }
    }

    async fn post(&self, ctx: &Ctx, app: &str, body: &Value) -> Result<()> {
        let request = built(Request::post(&format!("https://notifiarr.com/api/v1/notification/{app}")))?
            .header("X-API-Key", self.0.str("apiKey"))
            .and_then(|r| r.header("Accept", "application/json"))
            .and_then(|r| r.json(body))
            .map_err(Error::from)?;
        let answer = net::exchange(ctx, "Notifiarr", request).await?;
        match answer.status.as_u16() {
            200..=299 => Ok(()),
            401 => Err(Error::Authentication {
                service: "Notifiarr".into(),
                message: "API key is invalid".into(),
            }),
            400 => Err(Error::invalid(format!(
                "Notifiarr: {}",
                answer.body.chars().take(300).collect::<String>()
            ))),
            502 | 503 | 504 | 520..=524 => {
                Err(Error::service("Notifiarr", "the service is not working right now; try again later"))
            }
            _ => Err(net::failure("Notifiarr", answer.status, &answer.body)),
        }
    }
}

#[async_trait::async_trait]
impl Target for Notifiarr {
    async fn send(&self, ctx: &Ctx, announcement: &Announcement) -> Result<()> {
        let app = self.application(ctx, media_type_of(announcement)).notifiarr_app;
        let detail = held(ctx, announcement).await;
        self.post(ctx, app, &payload(ctx, announcement, detail.as_ref())).await
    }

    async fn test(&self, ctx: &Ctx) -> Result<()> {
        let usage = self.application(ctx, None);
        self.post(ctx, usage.notifiarr_app, &test_payload(ctx, &[usage])).await
    }
}
