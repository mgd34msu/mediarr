//! The four writers: what each is called, what it can be set to, which files it names and
//! what goes into them (upstream's `XbmcMetadata`, `MediaBrowserMetadata`, `RoksboxMetadata`
//! and `WdtvMetadata`).

use std::path::Path;

use mediarr_core::files::MediaFile;
use mediarr_core::media_info::MediaInfo;
use serde::Deserialize;
use serde_json::Value;

use crate::MetadataKind;
use crate::facts::{Facts, sort_title};
use crate::fields::{Field, FieldOption, Section, defaults};
use crate::xml::El;

/// A metadata writer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Consumer {
    Xbmc,
    MediaBrowser,
    Roksbox,
    Wdtv,
}

/// What a writer wants written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rendered {
    /// The path below the version's folder.
    pub relative_path: String,
    pub contents: String,
}

/// A picture a writer wants beside the media files.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImagePlan {
    /// The path below the version's folder.
    pub relative_path: String,
    pub url: String,
}

/// What an image or metadata file is, among the files a writer made.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileRole {
    /// A file of one media file, named after it.
    PerMediaFile,
    /// A file of the whole version.
    PerVersion,
}

/// Extensions of the files that belong to one media file.
const PER_FILE: [&str; 3] = ["nfo", "xml", "metathumb"];

/// Whether a metadata file with this extension is one of a single media file.
pub fn role_of_extension(extension: &str) -> FileRole {
    if PER_FILE.contains(&extension.to_ascii_lowercase().as_str()) {
        FileRole::PerMediaFile
    } else {
        FileRole::PerVersion
    }
}

const LANGUAGES: &[(&str, &str)] = &[
    ("en", "English"),
    ("fr", "French"),
    ("es", "Spanish"),
    ("de", "German"),
    ("it", "Italian"),
    ("da", "Danish"),
    ("nl", "Dutch"),
    ("ja", "Japanese"),
    ("is", "Icelandic"),
    ("zh", "Chinese"),
    ("ru", "Russian"),
    ("pl", "Polish"),
    ("vi", "Vietnamese"),
    ("sv", "Swedish"),
    ("no", "Norwegian"),
    ("fi", "Finnish"),
    ("tr", "Turkish"),
    ("pt", "Portuguese"),
    ("el", "Greek"),
    ("ko", "Korean"),
    ("hu", "Hungarian"),
    ("he", "Hebrew"),
    ("lt", "Lithuanian"),
    ("cs", "Czech"),
    ("hi", "Hindi"),
    ("ro", "Romanian"),
    ("th", "Thai"),
    ("bg", "Bulgarian"),
    ("pt-BR", "Portuguese (Brazil)"),
    ("ar", "Arabic"),
    ("uk", "Ukrainian"),
    ("fa", "Persian"),
    ("bn", "Bengali"),
    ("sk", "Slovak"),
    ("lv", "Latvian"),
    ("es-419", "Spanish (Latino)"),
    ("ca", "Catalan"),
    ("hr", "Croatian"),
    ("sr", "Serbian"),
    ("bs", "Bosnian"),
    ("et", "Estonian"),
    ("ta", "Tamil"),
    ("id", "Indonesian"),
    ("te", "Telugu"),
    ("mk", "Macedonian"),
    ("sl", "Slovenian"),
    ("ml", "Malayalam"),
    ("kn", "Kannada"),
    ("sq", "Albanian"),
    ("af", "Afrikaans"),
    ("mr", "Marathi"),
    ("tl", "Tagalog"),
    ("ur", "Urdu"),
    ("rm", "Romansh"),
    ("mn", "Mongolian"),
    ("ka", "Georgian"),
    ("ga", "Irish"),
];

fn language_options() -> Vec<FieldOption> {
    std::iter::once(("original", "Original"))
        .chain(LANGUAGES.iter().copied())
        .map(|(value, label)| FieldOption { value: value.into(), label: label.into() })
        .collect()
}

fn change_extension(path: &str, extension: &str) -> String {
    match path.rfind('.') {
        Some(dot) if path[dot..].find('/').is_none() && dot > path.rfind('/').map_or(0, |s| s + 1) => {
            format!("{}.{extension}", &path[..dot])
        }
        _ => format!("{path}.{extension}"),
    }
}

fn directory_of(path: &str) -> &str {
    path.rfind('/').map_or("", |slash| &path[..slash])
}

fn in_directory(directory: &str, name: &str) -> String {
    if directory.is_empty() { name.to_string() } else { format!("{directory}/{name}") }
}

fn extension_of(url: &str) -> String {
    let path = url.split(['?', '#']).next().unwrap_or(url);
    Path::new(path)
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .filter(|e| matches!(e.as_str(), "jpg" | "jpeg" | "png" | "webp"))
        .unwrap_or_else(|| "jpg".into())
}

fn flag(settings: &Value, key: &str, default: bool) -> bool {
    settings.get(key).and_then(Value::as_bool).unwrap_or(default)
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", default)]
struct XbmcSettings {
    movie_metadata: bool,
    use_movie_nfo: bool,
    movie_metadata_language: String,
    movie_metadata_url: bool,
    add_collection_name: bool,
    movie_images: bool,
}

impl Default for XbmcSettings {
    fn default() -> Self {
        Self {
            movie_metadata: true,
            use_movie_nfo: false,
            movie_metadata_language: "en".into(),
            movie_metadata_url: false,
            add_collection_name: true,
            movie_images: true,
        }
    }
}

fn number(value: f64) -> String {
    value.to_string()
}

impl Consumer {
    pub const ALL: [Consumer; 4] =
        [Consumer::Xbmc, Consumer::MediaBrowser, Consumer::Roksbox, Consumer::Wdtv];

    /// The name the writer is stored under (upstream's implementation name).
    pub fn implementation(self) -> &'static str {
        match self {
            Consumer::Xbmc => "XbmcMetadata",
            Consumer::MediaBrowser => "MediaBrowserMetadata",
            Consumer::Roksbox => "RoksboxMetadata",
            Consumer::Wdtv => "WdtvMetadata",
        }
    }

    pub fn from_implementation(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|c| c.implementation() == name)
    }

    pub fn name(self) -> &'static str {
        match self {
            Consumer::Xbmc => "Kodi (XBMC) / Emby",
            Consumer::MediaBrowser => "Emby (Legacy)",
            Consumer::Roksbox => "Roksbox",
            Consumer::Wdtv => "WDTV",
        }
    }

    /// A word of warning shown with the writer.
    pub fn message(self) -> Option<&'static str> {
        match self {
            Consumer::MediaBrowser => Some(
                "Media Browser metadata is deprecated, support will be removed completely in a later version.",
            ),
            _ => None,
        }
    }

    /// The kinds of media the writer writes files for.
    pub fn kinds(self) -> &'static [MetadataKind] {
        &[MetadataKind::Movie]
    }

    pub fn fields(self) -> Vec<Field> {
        let metadata =
            |help: &str| Field::checkbox("movieMetadata", "Movie metadata", help, Section::Metadata, true);
        let images = |help: &str| Field::checkbox("movieImages", "Movie images", help, Section::Image, true);
        match self {
            Consumer::Xbmc => vec![
                metadata(".nfo with full movie metadata"),
                Field::checkbox(
                    "useMovieNfo",
                    "Use movie.nfo",
                    "Write metadata to movie.nfo instead of the default <movie-filename>.nfo",
                    Section::Metadata,
                    false,
                ),
                Field::select(
                    "movieMetadataLanguage",
                    "Movie metadata language",
                    "Include selected language if available in .nfo",
                    language_options(),
                    "en",
                ),
                Field::checkbox(
                    "movieMetadataUrl",
                    "Movie metadata URL",
                    "Include TMDb and IMDb movie URLs in .nfo",
                    Section::Metadata,
                    false,
                )
                .advanced(),
                Field::checkbox(
                    "addCollectionName",
                    "Movie collection name",
                    "Include collection name in .nfo",
                    Section::Metadata,
                    true,
                )
                .advanced(),
                images("poster.jpg, fanart.jpg and the other pictures of the movie"),
            ],
            Consumer::MediaBrowser => vec![metadata("movie.xml with the movie's metadata")],
            Consumer::Roksbox => {
                vec![metadata("<movie-filename>.xml with the movie's metadata"), images("<movie-folder>.jpg")]
            }
            Consumer::Wdtv => {
                vec![metadata("<movie-filename>.xml with the movie's metadata"), images("folder.jpg")]
            }
        }
    }

    pub fn default_settings(self) -> Value {
        defaults(&self.fields())
    }

    /// The path of the metadata file of a media file, when the settings ask for one.
    pub fn metadata_path(self, settings: &Value, media_relative: &str) -> Option<String> {
        match self {
            Consumer::Xbmc => {
                let s: XbmcSettings = serde_json::from_value(settings.clone()).unwrap_or_default();
                if !s.movie_metadata && !s.movie_metadata_url {
                    return None;
                }
                Some(if s.use_movie_nfo {
                    in_directory(directory_of(media_relative), "movie.nfo")
                } else {
                    change_extension(media_relative, "nfo")
                })
            }
            Consumer::MediaBrowser => flag(settings, "movieMetadata", true).then(|| "movie.xml".to_string()),
            Consumer::Roksbox | Consumer::Wdtv => {
                flag(settings, "movieMetadata", true).then(|| change_extension(media_relative, "xml"))
            }
        }
    }

    /// Whether what is written keeps something that was set in the file by the player.
    pub fn reads_watched(self) -> bool {
        self == Consumer::Xbmc
    }

    /// The contents of the metadata file of a media file. `watched` is whether the file that
    /// is there says the movie was watched.
    pub fn metadata(
        self,
        settings: &Value,
        facts: &Facts,
        file: &MediaFile,
        watched: bool,
    ) -> Option<Rendered> {
        let relative_path = self.metadata_path(settings, &file.relative_path)?;
        let contents = match self {
            Consumer::Xbmc => xbmc_contents(settings, facts, file, watched)?,
            Consumer::MediaBrowser => emby_contents(facts),
            Consumer::Roksbox => roksbox_contents(facts),
            Consumer::Wdtv => wdtv_contents(facts),
        };
        Some(Rendered { relative_path, contents })
    }

    /// The pictures the writer wants in the version's folder; `folder_name` is the name of
    /// that folder.
    pub fn images(self, settings: &Value, facts: &Facts, folder_name: &str) -> Vec<ImagePlan> {
        match self {
            Consumer::Xbmc => {
                if !flag(settings, "movieImages", true) {
                    return Vec::new();
                }
                // What the pictures are called is what upstream names its cover types.
                const NAMES: [(&str, &str); 8] = [
                    ("poster", "poster"),
                    ("fanart", "fanart"),
                    ("banner", "banner"),
                    ("logo", "clearlogo"),
                    ("clearart", "clearart"),
                    ("disc", "discart"),
                    ("thumb", "landscape"),
                    ("screenshot", "screenshot"),
                ];
                NAMES
                    .iter()
                    .filter_map(|(kind, name)| {
                        let picture = facts.picture(kind)?;
                        Some(ImagePlan {
                            relative_path: format!("{name}.{}", extension_of(&picture.url)),
                            url: picture.url.clone(),
                        })
                    })
                    .collect()
            }
            Consumer::MediaBrowser => Vec::new(),
            Consumer::Roksbox | Consumer::Wdtv => {
                if !flag(settings, "movieImages", true) {
                    return Vec::new();
                }
                // Only one picture is supported: the poster, or else the first there is.
                let Some(picture) = facts.picture("poster").or_else(|| facts.pictures.first()) else {
                    return Vec::new();
                };
                let name = if self == Consumer::Wdtv { "folder" } else { folder_name };
                if name.is_empty() {
                    return Vec::new();
                }
                vec![ImagePlan {
                    relative_path: format!("{name}.{}", extension_of(&picture.url)),
                    url: picture.url.clone(),
                }]
            }
        }
    }
}

fn xbmc_contents(settings: &Value, facts: &Facts, file: &MediaFile, watched: bool) -> Option<String> {
    let s: XbmcSettings = serde_json::from_value(settings.clone()).unwrap_or_default();
    let mut out = String::new();
    if s.movie_metadata {
        let language = if s.movie_metadata_language == "original" {
            facts.original_language.clone().unwrap_or_default()
        } else {
            s.movie_metadata_language.clone()
        };
        let translation = if language.is_empty() { None } else { facts.translation(&language) };
        let title = translation.and_then(|t| t.title.clone()).unwrap_or_else(|| facts.name.clone());
        let mut movie = El::new("movie");
        movie.push(El::text("title", &title));
        movie.push(El::maybe("originaltitle", facts.original_title.as_ref()));
        movie.push(El::text("sorttitle", sort_title(&title)));

        let rotten = facts.rotten_tomatoes.filter(|v| *v > 0.0);
        let tmdb = facts.tmdb.filter(|r| r.votes > 0);
        let imdb = facts.imdb.filter(|r| r.votes > 0);
        if tmdb.is_some() || imdb.is_some() || rotten.is_some() {
            let mut ratings = El::new("ratings");
            let mut default_set = false;
            if let Some(imdb) = imdb {
                ratings.push(
                    El::new("rating")
                        .attr("name", "imdb")
                        .attr("max", 10)
                        .attr("default", "true")
                        .with(El::text("value", number(imdb.value)))
                        .with(El::text("votes", imdb.votes)),
                );
                default_set = true;
            }
            if let Some(tmdb) = tmdb {
                let mut rating = El::new("rating").attr("name", "themoviedb").attr("max", 10);
                rating.push(El::text("value", number(tmdb.value)));
                rating.push(El::text("votes", tmdb.votes));
                if !default_set {
                    default_set = true;
                    rating.set_attr("default", "true");
                }
                ratings.push(rating);
            }
            if let Some(rotten) = rotten {
                let mut rating = El::new("rating").attr("name", "tomatometerallcritics").attr("max", 100);
                rating.push(El::text("value", number(rotten)));
                if !default_set {
                    rating.set_attr("default", "true");
                }
                ratings.push(rating);
            }
            movie.push(ratings);
        }
        if let Some(tmdb) = tmdb {
            movie.push(El::text("rating", number(tmdb.value)));
        }
        if let Some(rotten) = rotten {
            movie.push(El::text("criticrating", number(rotten)));
        }
        movie.push(El::new("userrating"));
        movie.push(El::new("top250"));
        movie.push(El::new("outline"));
        movie.push(El::maybe(
            "plot",
            translation.and_then(|t| t.overview.as_ref()).or(facts.overview.as_ref()),
        ));
        movie.push(El::new("tagline"));
        movie.push(El::maybe("runtime", facts.runtime));
        if let Some(thumb) = facts.picture("screenshot") {
            movie.push(El::text("thumb", &thumb.url));
        }
        for poster in facts.pictures_of("poster") {
            movie.push(El::text("thumb", &poster.url).attr("aspect", "poster").attr("preview", &poster.url));
        }
        let mut fanarts = facts.pictures_of("fanart").peekable();
        if fanarts.peek().is_some() {
            let mut fanart = El::new("fanart");
            for picture in fanarts {
                fanart.push(El::text("thumb", &picture.url).attr("preview", &picture.url));
            }
            movie.push(fanart);
        }
        if let Some(certification) = &facts.certification {
            movie.push(El::text("mpaa", certification));
        }
        movie.push(El::new("playcount"));
        movie.push(El::new("lastplayed"));
        movie.push(El::maybe("id", facts.tmdb_id.as_ref()));
        movie
            .push(El::maybe("uniqueid", facts.tmdb_id.as_ref()).attr("type", "tmdb").attr("default", "true"));
        if let Some(imdb) = &facts.imdb_id {
            movie.push(El::text("uniqueid", imdb).attr("type", "imdb"));
        }
        for genre in &facts.genres {
            movie.push(El::text("genre", genre));
        }
        movie.push(El::new("country"));
        if s.add_collection_name
            && let Some(name) = &facts.collection_title
        {
            let mut set = El::new("set");
            if let Some(id) = &facts.collection_tmdb_id {
                set.set_attr("tmdbcolid", id);
            }
            set.push(El::text("name", name));
            set.push(El::new("overview"));
            movie.push(set);
        }
        for tag in &facts.tags {
            movie.push(El::text("tag", tag));
        }
        movie.push(El::maybe("status", facts.status.as_ref()));
        for person in facts.people.iter().filter(|p| p.job.as_deref() == Some("Screenplay")) {
            movie.push(El::text("credits", &person.name));
        }
        for person in facts.people.iter().filter(|p| p.job.as_deref() == Some("Director")) {
            movie.push(El::text("director", &person.name));
        }
        if let Some(premiered) = &facts.in_cinemas {
            movie.push(El::text("premiered", premiered));
        }
        movie.push(El::maybe("year", facts.year));
        movie.push(El::maybe("studio", facts.studio.as_ref()));
        movie.push(El::text(
            "trailer",
            format!(
                "plugin://plugin.video.youtube/play/?video_id={}",
                facts.trailer.as_deref().unwrap_or("")
            ),
        ));
        movie.push(El::text("watched", if watched { "true" } else { "false" }));
        if let Some(info) = &file.media_info {
            movie.push(El::new("fileinfo").with(stream_details(info)));
        }
        for person in &facts.people {
            let Some(character) = &person.character else { continue };
            let mut actor = El::new("actor");
            actor.push(El::text("name", &person.name));
            actor.push(El::text("role", character));
            actor.push(El::maybe("order", person.order));
            if let Some(headshot) = &person.headshot {
                actor.push(El::text("thumb", headshot));
            }
            movie.push(actor);
        }
        out.push_str(&movie.document());
        out.push('\n');
    }
    if s.movie_metadata_url {
        if let Some(tmdb) = &facts.tmdb_id {
            out.push_str(&format!("https://www.themoviedb.org/movie/{tmdb}\n"));
        }
        if let Some(imdb) = &facts.imdb_id {
            out.push_str(&format!("https://www.imdb.com/title/{imdb}\n"));
        }
    }
    let trimmed = out.trim_matches(['\r', '\n']);
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn stream_details(info: &MediaInfo) -> El {
    let mut details = El::new("streamdetails");
    let mut video = El::new("video");
    if let (Some(width), Some(height)) = (info.width, info.height)
        && height > 0
    {
        video.push(El::text("aspect", width as f32 / height as f32));
    } else {
        video.push(El::new("aspect"));
    }
    video.push(El::maybe("bitrate", info.video_bitrate));
    video.push(El::maybe("codec", info.video_codec.as_ref()));
    video.push(El::maybe("framerate", info.video_fps.map(number)));
    video.push(El::maybe("height", info.height));
    video.push(El::maybe("scantype", info.scan_type.as_ref()));
    video.push(El::maybe("width", info.width));
    if let Some(seconds) = info.run_time.filter(|s| *s > 0.0) {
        video.push(El::text("duration", number(seconds / 60.0)));
        video.push(El::text("durationinseconds", seconds.round() as i64));
    }
    let range = info.video_dynamic_range_type.as_deref().unwrap_or("");
    let upper = range.to_ascii_uppercase();
    if upper.contains("DV") || upper.contains("DOLBY") {
        video.push(El::text("hdrtype", "dolbyvision"));
    } else if upper.contains("HDR10") || upper.contains("PQ10") || upper == "HDR" {
        video.push(El::text("hdrtype", "hdr10"));
    } else if upper.contains("HLG") {
        video.push(El::text("hdrtype", "hlg"));
    } else if upper.is_empty() {
        video.push(El::new("hdrtype"));
    }
    details.push(video);
    // ffprobe's summary describes the first audio stream; the others are known by language.
    let streams = (info.audio_stream_count.max(0) as usize).max(info.audio_languages.len());
    for index in 0..streams {
        let mut audio = El::new("audio");
        if index == 0 {
            audio.push(El::maybe("bitrate", info.audio_bitrate));
            audio.push(El::maybe("channels", info.audio_channels.map(number)));
            audio.push(El::maybe("codec", info.audio_codec.as_ref()));
        } else {
            audio.push(El::new("bitrate"));
            audio.push(El::new("channels"));
            audio.push(El::new("codec"));
        }
        audio.push(El::maybe("language", info.audio_languages.get(index)));
        details.push(audio);
    }
    for language in &info.subtitles {
        details.push(El::new("subtitle").with(El::text("language", language)));
    }
    details
}

fn emby_contents(facts: &Facts) -> String {
    let mut movie = El::new("Movie");
    movie.push(El::maybe("id", facts.imdb_id.as_ref()));
    movie.push(El::maybe("Status", facts.status.as_ref()));
    movie.push(El::text("Added", facts.added.format("%m/%d/%Y %H:%M:%S %p")));
    movie.push(El::text("LockData", "false"));
    movie.push(El::maybe("Overview", facts.overview.as_ref()));
    movie.push(El::text("LocalTitle", &facts.name));
    movie.push(El::text("Rating", number(facts.tmdb.map_or(0.0, |r| r.value))));
    movie.push(El::maybe("ProductionYear", facts.year));
    movie.push(El::maybe("RunningTime", facts.runtime));
    movie.push(El::maybe("IMDB", facts.imdb_id.as_ref()));
    let mut genres = El::new("Genres");
    for genre in &facts.genres {
        genres.push(El::text("Genre", genre));
    }
    movie.push(genres);
    movie.render()
}

fn roksbox_contents(facts: &Facts) -> String {
    El::new("video")
        .with(El::text("title", &facts.name))
        .with(El::text("genre", facts.genres.join(" / ")))
        .with(El::maybe("description", facts.overview.as_ref()))
        .with(El::maybe("length", facts.runtime))
        .render()
}

fn wdtv_contents(facts: &Facts) -> String {
    El::new("details")
        .with(El::text("id", facts.id))
        .with(El::text("title", &facts.name))
        .with(El::text("genre", facts.genres.join(" / ")))
        .with(El::maybe("overview", facts.overview.as_ref()))
        .render()
}

/// What `path` is among the files the writer makes, when it is one of them: the name tells.
/// `siblings` are the names of the media files of the version, without their extensions.
pub fn recognises(
    consumer: Consumer,
    relative: &str,
    parent_name: &str,
    siblings: &[String],
    is_xbmc_nfo: bool,
) -> bool {
    let name = relative.rsplit('/').next().unwrap_or(relative);
    let lower = name.to_ascii_lowercase();
    let extension =
        Path::new(&lower).extension().map(|e| e.to_string_lossy().into_owned()).unwrap_or_default();
    let stem = Path::new(name).file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let movie_name =
        || siblings.iter().any(|s| s.eq_ignore_ascii_case(&stem)) || crate::recognise::looks_like_movie(name);
    match consumer {
        Consumer::Xbmc => {
            crate::recognise::XBMC_IMAGES.is_match(name)
                || crate::recognise::XBMC_FILE_IMAGES.is_match(name)
                || (extension == "nfo" && is_xbmc_nfo && (lower == "movie.nfo" || movie_name()))
        }
        Consumer::MediaBrowser => lower == "movie.xml",
        Consumer::Roksbox => {
            (extension == "xml" && movie_name())
                || (extension == "jpg"
                    && movie_name()
                    && stem.eq_ignore_ascii_case(parent_name)
                    && !parent_name.eq_ignore_ascii_case("metadata"))
        }
        Consumer::Wdtv => {
            lower == "folder.jpg" || (movie_name() && matches!(extension.as_str(), "xml" | "metathumb"))
        }
    }
}
