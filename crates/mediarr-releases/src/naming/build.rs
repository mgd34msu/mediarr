//! File and folder names of every kind (upstream's `BuildFileName`, `GetMovieFolder`,
//! `GetSeriesFolder`, `GetSeasonFolder`, `BuildTrackFileName` and `GetArtistFolder`).

use super::config::{MultiEpisodeStyle, NamingConfig};
use super::engine::{self, Handlers, TokenMatch, patterns};
use super::error::NamingError;
use super::subject::{
    NamingAlbum, NamingEpisode, NamingFile, NamingMedium, NamingSubject, NamingTitle, NamingTrack,
    NamingTranslation, SeriesType,
};
use super::text;
use crate::kind::ReleaseKind;

/// The longest file or folder name (upstream's `LongPathSupport.MaxFileNameLength`).
pub const MAX_FILE_NAME_LENGTH: usize = 255;
/// The bytes the name of a file leaves free for the files that are named after it and have a
/// longer ending, such as the subtitle `<name>.zh-Hant.forced.srt`: they could not be written
/// beside it otherwise.
pub const ROOM_FOR_LONGER_ENDINGS: usize = 24;
/// The longest path (upstream's `LongPathSupport.MaxFilePathLength` on Linux).
pub const MAX_PATH_LENGTH: usize = 4096;

/// The fewest bytes a title is shortened to; what still does not fit is cut off at the end of
/// the name.
const SHORTEST_TITLE: usize = 30;
/// The room of titles that are not shortened.
const WHOLE: usize = usize::MAX;

/// What `{Release Group}` gives when the file has none and the token has no prefix or suffix.
const DEFAULT_RELEASE_GROUP: &str = "Mediarr";

fn format_of<'c>(value: &'c Option<String>, name: &'static str) -> Result<&'c str, NamingError> {
    value.as_deref().filter(|v| !v.trim().is_empty()).ok_or(NamingError::EmptyFormat(name))
}

fn split_pattern(pattern: &str) -> Vec<&str> {
    pattern.split(['/', '\\']).filter(|p| !p.is_empty()).collect()
}

/// The name of the file, made from the formats of the kind: with `/` in the format it holds
/// folders, joined with `/`. `extension` is added at the end (`.mkv`, or empty).
pub fn build_file_name(
    kind: ReleaseKind,
    config: &NamingConfig,
    subject: &NamingSubject,
    extension: &str,
) -> Result<String, NamingError> {
    build_file_name_within(kind, config, subject, extension, MAX_PATH_LENGTH)
}

/// [`build_file_name`] for a name that must fit in `max_path` bytes, the room the folder it
/// goes in leaves; episode and track titles are shortened to fit.
pub fn build_file_name_within(
    kind: ReleaseKind,
    config: &NamingConfig,
    subject: &NamingSubject,
    extension: &str,
    max_path: usize,
) -> Result<String, NamingError> {
    match kind {
        ReleaseKind::Movie => movie_file_name(config, subject, extension),
        ReleaseKind::Episode => episode_file_name(config, subject, extension, max_path),
        ReleaseKind::Music => track_file_name(config, subject, extension, max_path),
    }
}

/// The folder of the film, the series or the artist.
pub fn build_folder_name(
    kind: ReleaseKind,
    config: &NamingConfig,
    title: &NamingTitle,
) -> Result<String, NamingError> {
    match kind {
        ReleaseKind::Movie => {
            let pattern = format_of(&config.movie_folder_format, "movie folder format")?;
            Ok(folder_components(kind, pattern, config, |handlers, room| {
                add_movie_tokens(handlers, title, room);
                add_movie_id_tokens(handlers, title);
            }))
        }
        ReleaseKind::Episode => {
            let pattern = format_of(&config.series_folder_format, "series folder format")?;
            Ok(single_folder(kind, pattern, config, |handlers, room| {
                add_series_tokens(handlers, title, room);
                add_series_id_tokens(handlers, title);
            }))
        }
        ReleaseKind::Music => {
            let pattern = format_of(&config.artist_folder_format, "artist folder format")?;
            Ok(folder_components(kind, pattern, config, |handlers, room| {
                add_artist_tokens(handlers, title, room);
            }))
        }
    }
}

/// The folder of a season inside the series' folder: the specials folder for season 0.
pub fn build_season_folder(
    config: &NamingConfig,
    title: &NamingTitle,
    season_number: i32,
) -> Result<String, NamingError> {
    let pattern = if season_number == 0 {
        format_of(&config.specials_folder_format, "specials folder format")?
    } else {
        format_of(&config.season_folder_format, "season folder format")?
    };
    Ok(single_folder(ReleaseKind::Episode, pattern, config, |handlers, room| {
        add_series_tokens(handlers, title, room);
        add_series_id_tokens(handlers, title);
        handlers.value("{Season}", move |m| text::format_number(season_number, m.format()));
    }))
}

/// The folders a track goes in below the artist's folder: the folder part of the track
/// format (Lidarr puts the album folder there). Empty when files are not renamed or the
/// format has no folder.
pub fn build_album_folder(config: &NamingConfig, subject: &NamingSubject) -> Result<String, NamingError> {
    let name = build_file_name(ReleaseKind::Music, config, subject, "")?;
    Ok(name.rsplit_once('/').map(|(folder, _)| folder.to_string()).unwrap_or_default())
}

/// Whether the episode format the episodes would use holds the episode title (Sonarr's
/// `RequiresEpisodeTitle`): an import may wait for the title before renaming.
pub fn requires_episode_title(
    config: &NamingConfig,
    series_type: SeriesType,
    episodes: &[NamingEpisode],
) -> bool {
    if !config.rename {
        return false;
    }
    let mut pattern = config.standard_episode_format.as_deref();
    if series_type == SeriesType::Daily {
        pattern = config.daily_episode_format.as_deref();
    }
    if series_type == SeriesType::Anime && episodes.iter().all(|e| e.absolute_episode_number.is_some()) {
        pattern = config.anime_episode_format.as_deref();
    }
    let Some(pattern) = pattern else { return false };
    let title = engine::simplify_token("{Episode Title}");
    let clean = engine::simplify_token("{Episode CleanTitle}");
    engine::find_tokens(ReleaseKind::Episode, pattern).iter().any(|t| {
        let token = engine::simplify_token(&t.token);
        token == title || token == clean
    })
}

/// Whether the anime format numbers episodes absolutely (Sonarr's `RequiresAbsoluteEpisodeNumber`).
pub fn requires_absolute_episode_number(config: &NamingConfig) -> bool {
    config.anime_episode_format.as_deref().is_some_and(|p| patterns::ABSOLUTE.is_match(p))
}

/// The steps upstream takes on each part of a file name once its tokens are replaced.
fn finish_file_component(component: &str) -> String {
    let component = text::collapse_separators(component.trim());
    let component = text::trim_separators(&component);
    let component = component.replace("{ellipsis}", "...");
    text::replace_reserved_device_names(&component)
}

fn finish_folder_component(component: &str) -> String {
    let component = text::clean_folder_name(component);
    let component = component.replace("{ellipsis}", "...");
    text::replace_reserved_device_names(&component)
}

/// A file or folder name cut to `max` bytes: file systems refuse a longer one, whatever it
/// holds.
fn within(name: String, max: usize) -> String {
    if name.len() <= max {
        return name;
    }
    text::truncate_bytes(&name, max).trim_end_matches([' ', '.', '-']).to_string()
}

/// A title as its token's format wants it (`:30`), in at most `room` bytes. The year at the end
/// of a series' title stays, for it tells the series from its namesakes.
fn title_in(title: &str, format: Option<&str>, room: usize) -> String {
    let wanted = text::truncate(title, format);
    if wanted.replace("{ellipsis}", "...").len() <= room {
        return wanted;
    }
    let (start, year) = title.split_at(text::year_at_end(title));
    let start = text::truncate_bytes(start, room.saturating_sub(3 + year.len()));
    format!("{}{{ellipsis}}{year}", start.trim_end_matches([' ', '.']))
}

/// A part of a name in at most `max` bytes. `render` builds it with the titles in at most as
/// many bytes as it is told, here as many as fit: what tells one file from the next, such as the
/// year, the numbers of the episodes and the quality, often comes after them and stays. Nothing
/// but the part itself counts, so that all tracks of an album get the same folder.
fn fit_titles(max: usize, render: impl Fn(usize) -> String) -> String {
    let whole = render(WHOLE);
    if whole.len() <= max {
        return whole;
    }
    let mut room = SHORTEST_TITLE;
    let mut too_much = max + 1;
    let mut name = render(room);
    while room + 1 < too_much {
        let between = room.midpoint(too_much);
        let longer = render(between);
        if longer.len() <= max {
            (room, name) = (between, longer);
        } else {
            too_much = between;
        }
    }
    // Windows drops the dots at the end of a folder's name.
    within(name, max).trim_end_matches([' ', '.']).to_string()
}

/// The folders a format makes. `tokens` adds the tokens, with the titles in at most as many
/// bytes as it is told.
fn folder_components<'t>(
    kind: ReleaseKind,
    pattern: &str,
    config: &NamingConfig,
    tokens: impl Fn(&mut Handlers<'t>, usize),
) -> String {
    split_pattern(pattern)
        .into_iter()
        .map(|part| single_folder(kind, part, config, &tokens))
        .filter(|c| !c.trim().is_empty())
        .collect::<Vec<_>>()
        .join("/")
}

fn single_folder<'t>(
    kind: ReleaseKind,
    pattern: &str,
    config: &NamingConfig,
    tokens: impl Fn(&mut Handlers<'t>, usize),
) -> String {
    fit_titles(MAX_FILE_NAME_LENGTH, |room| {
        let mut handlers = Handlers::new();
        tokens(&mut handlers, room);
        add_ellipsis(&mut handlers);
        finish_folder_component(&engine::replace_tokens(kind, pattern, &handlers, config, false))
    })
}

/// `{ellipsis}` written in a format stays until the end, where it becomes `...`.
fn add_ellipsis(handlers: &mut Handlers<'_>) {
    handlers.set("{ellipsis}", |_| None);
}

fn opt(value: &Option<String>) -> &str {
    value.as_deref().unwrap_or("")
}

// ---------------------------------------------------------------------------------------------
// Shared tokens

fn quality_parts(kind: ReleaseKind, file: &NamingFile, anime: bool) -> Option<(String, String, String)> {
    let quality = file.quality?;
    let title = file.quality_title.clone().unwrap_or_else(|| quality.quality.name.to_string());
    let revision = quality.revision;
    let proper = if revision.version > 1 {
        match kind {
            ReleaseKind::Music if revision.is_repack => "Repack".to_string(),
            ReleaseKind::Episode if anime => format!("v{}", revision.version),
            _ => "Proper".to_string(),
        }
    } else {
        String::new()
    };
    let real =
        if kind != ReleaseKind::Music && revision.real > 0 { "REAL".to_string() } else { String::new() };
    Some((title, proper, real))
}

fn add_quality_tokens(handlers: &mut Handlers<'_>, kind: ReleaseKind, file: &NamingFile, anime: bool) {
    let (title, proper, real) = quality_parts(kind, file, anime).unwrap_or_default();
    let full = if kind == ReleaseKind::Music { title.clone() } else { format!("{title} {proper} {real}") };
    handlers.text("{Quality Full}", full);
    handlers.text("{Quality Title}", title);
    handlers.text("{Quality Proper}", proper);
    handlers.text("{Quality Real}", real);
}

/// The name a video codec goes by in a file name (upstream's `FormatVideoCodec`). Media
/// analysis calls every H.264 stream `x264` and every H.265 stream `x265`, which are the names
/// of two encoders: the release or the file says which spelling is right, else `h264` and
/// `h265` are.
fn video_codec_name(codec: &str, file: &NamingFile) -> String {
    let spellings = match codec {
        "x264" | "h264" => ["AVC", "x264", "h264"],
        "x265" | "h265" | "hevc" => ["HEVC", "x265", "h265"],
        _ => return codec.to_string(),
    };
    let source = match file.scene_name.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(scene) => scene.to_lowercase(),
        None => original_file_name(file, true).to_lowercase(),
    };
    let [.., plain] = spellings;
    spellings.into_iter().find(|s| source.contains(&s.to_lowercase())).unwrap_or(plain).to_string()
}

fn add_media_info_tokens<'a>(handlers: &mut Handlers<'a>, kind: ReleaseKind, file: &'a NamingFile) {
    let Some(info) = &file.media_info else { return };
    let channels =
        if info.audio_channels > 0.0 { format!("{:.1}", info.audio_channels) } else { String::new() };
    handlers.text("{MediaInfo AudioCodec}", info.audio_codec.clone());
    handlers.text("{MediaInfo AudioChannels}", channels);
    if kind == ReleaseKind::Music {
        handlers.text("{MediaInfo AudioBitRate}", format!("{} kbps", info.audio_bitrate));
        handlers.text(
            "{MediaInfo AudioBitsPerSample}",
            if info.audio_bits_per_sample > 0 {
                format!("{}bit", info.audio_bits_per_sample)
            } else {
                String::new()
            },
        );
        let khz = f64::from(info.audio_sample_rate) / 1000.0;
        let rate = format!("{khz:.1}");
        let rate = rate.strip_suffix(".0").unwrap_or(&rate);
        handlers.text("{MediaInfo AudioSampleRate}", format!("{rate}kHz"));
        return;
    }
    let video = video_codec_name(&info.video_codec, file);
    let audio = info.audio_codec.clone();
    let bit_depth = if info.video_bit_depth > 0 { info.video_bit_depth } else { 8 };
    handlers.text("{MediaInfo Video}", video.clone());
    handlers.text("{MediaInfo VideoCodec}", video.clone());
    handlers.text("{MediaInfo VideoBitDepth}", bit_depth.to_string());
    handlers.text("{MediaInfo Audio}", audio.clone());
    let audio_languages = &info.audio_languages;
    let subtitles = &info.subtitle_languages;
    handlers.value("{MediaInfo AudioLanguages}", move |m| {
        text::languages_token(audio_languages, m.format(), true, true)
    });
    handlers.value("{MediaInfo AudioLanguagesAll}", move |m| {
        text::languages_token(audio_languages, m.format(), false, true)
    });
    handlers.value("{MediaInfo SubtitleLanguages}", move |m| {
        text::languages_token(subtitles, m.format(), false, true)
    });
    handlers.value("{MediaInfo SubtitleLanguagesAll}", move |m| {
        text::languages_token(subtitles, m.format(), false, true)
    });
    if kind == ReleaseKind::Movie {
        handlers.text("{MediaInfo 3D}", if info.video_multi_view_count > 1 { "3D" } else { "" });
    }
    handlers.text("{MediaInfo Simple}", format!("{video} {audio}"));
    handlers.value("{MediaInfo Full}", move |m| {
        format!(
            "{video} {audio}{} {}",
            text::languages_token(audio_languages, m.format(), true, true),
            text::languages_token(subtitles, m.format(), false, true)
        )
    });
    handlers.text("{MediaInfo VideoDynamicRange}", info.video_dynamic_range.clone());
    handlers.text("{MediaInfo VideoDynamicRangeType}", info.video_dynamic_range_type.clone());
}

fn add_custom_format_tokens<'a>(handlers: &mut Handlers<'a>, kind: ReleaseKind, file: &'a NamingFile) {
    let included = || file.custom_formats.iter().filter(|f| f.include_when_renaming);
    handlers.value("{Custom Formats}", move |m| {
        let filter = if kind == ReleaseKind::Music { None } else { m.format() };
        let names: Vec<&str> = match filter {
            Some(f) if f.starts_with('-') => {
                let excluded: Vec<&str> = f[1..].split(',').collect();
                included().filter(|c| !excluded.contains(&c.name.as_str())).map(|c| c.name.as_str()).collect()
            }
            Some(f) => {
                let wanted: Vec<&str> = f.split(',').collect();
                included().filter(|c| wanted.contains(&c.name.as_str())).map(|c| c.name.as_str()).collect()
            }
            None => included().map(|c| c.name.as_str()).collect(),
        };
        names.join(" ")
    });
    handlers.value("{Custom Format}", move |m| {
        m.format()
            .and_then(|wanted| included().find(|c| c.name == wanted))
            .map(|c| c.name.clone())
            .unwrap_or_default()
    });
}

fn release_group_handler(handlers: &mut Handlers<'_>, file: &NamingFile) {
    let group = file.release_group.clone().filter(|g| !g.trim().is_empty());
    handlers.value("{Release Group}", move |m: &TokenMatch| match &group {
        Some(group) => text::truncate(group, m.format()),
        None => m.default_value(DEFAULT_RELEASE_GROUP),
    });
}

/// The preferred terms of the release profiles that the release of the file has in its name.
fn preferred_words_handler(handlers: &mut Handlers<'_>, file: &NamingFile) {
    handlers.text("{Preferred Words}", file.preferred_words.join(" "));
}

/// The file's name before renaming, from its relative path or its path.
fn original_file_name(file: &NamingFile, allowed: bool) -> String {
    if !allowed {
        return String::new();
    }
    match file.relative_path.as_deref().filter(|p| !p.trim().is_empty()) {
        Some(relative) => text::file_stem(relative),
        None => text::file_stem(opt(&file.path)),
    }
}

/// The release name, or else the file's name, cleaned with the default settings.
fn original_title(file: &NamingFile, allowed: bool) -> String {
    match file.scene_name.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(scene) => text::clean_file_name_default(scene),
        None => text::clean_file_name_default(&original_file_name(file, allowed)),
    }
}

fn unrenamed(name: String, extension: &str) -> Result<String, NamingError> {
    if name.trim().is_empty() {
        return Err(NamingError::MissingInput(
            "the file has neither a release name nor a file name to keep".into(),
        ));
    }
    let max = usize::try_from(segment_budget(MAX_PATH_LENGTH, true, extension)).unwrap_or(0);
    Ok(within(name, max) + extension)
}

/// The titles of the episodes or tracks of a file, cut to the bytes left for them (upstream's
/// `GetEpisodeTitle` and `GetTrackTitle`).
fn title_within(
    titles: &[String],
    separator: &str,
    max_length: i64,
    formatter: Option<&str>,
    config: &NamingConfig,
) -> String {
    let from_format = text::max_length(formatter);
    let limit = if from_format > 0 { max_length.min(from_format) } else { max_length };
    // What is written for a colon can be longer than the colon. The disk counts that.
    let fits = |title: &str, more: i64| {
        title.len() as i64 + more <= limit
            && text::clean_file_name(title, config).len() as i64 + more <= max_length
    };
    let joined = titles.join(&format!(" {} ", separator.trim()));
    if fits(&joined, 0) {
        return joined;
    }
    let Some(first) = titles.first() else { return String::new() };
    if titles.len() >= 2 {
        let last = titles.last().map_or("", String::as_str);
        if fits(&format!("{first}{last}"), 3) {
            return format!("{}{{ellipsis}}{last}", first.trim_end_matches([' ', '.']));
        }
    }
    if titles.len() > 1 && fits(first, 3) {
        return format!("{}{{ellipsis}}", first.trim_end_matches([' ', '.']));
    }
    let mut start = text::truncate_bytes(first, usize::try_from(limit - 3).unwrap_or(0));
    while !start.is_empty() && !fits(start, 3) {
        start = text::truncate_bytes(start, start.len() - 1);
    }
    format!("{}{{ellipsis}}", start.trim_end_matches([' ', '.']))
}

/// The titles of the episodes or tracks of a file: one title as it is, several without their
/// `(1)` or `Part 1` and each once.
fn part_titles(kind: ReleaseKind, titles: &[&str]) -> Vec<String> {
    let trimmed: Vec<String> =
        titles.iter().map(|t| t.trim_end_matches([' ', '.', '?']).to_string()).collect();
    if trimmed.len() == 1 {
        return trimmed;
    }
    let distinct = |list: Vec<String>| {
        let mut out: Vec<String> = Vec::new();
        for t in list {
            if !out.contains(&t) {
                out.push(t);
            }
        }
        out
    };
    let cleaned = distinct(trimmed.iter().map(|t| text::cleanup_multi_part(kind, t)).collect());
    if cleaned.iter().all(|t| t.trim().is_empty()) {
        return distinct(trimmed);
    }
    cleaned
}

/// Length of a part of a name with the episode or track title left out (upstream's
/// `GetLengthWithoutEpisodeTitle`).
fn length_without_title(
    kind: ReleaseKind,
    component: &str,
    config: &NamingConfig,
    title_tokens: [&str; 2],
) -> i64 {
    let mut handlers = Handlers::new();
    handlers.text(title_tokens[0], "");
    handlers.text(title_tokens[1], "");
    handlers.text("{ellipsis}", "...");
    engine::replace_tokens(kind, component, &handlers, config, false).len() as i64
}

/// The bytes the episode or track title may take when the rest of the name leaves it `left`.
/// While the other titles are whole it gives way alone, as upstream has it. When they are
/// shortened to `room` bytes, enough of it stays to know it by.
fn title_budget(left: i64, room: usize) -> i64 {
    if room == WHOLE { left } else { left.max(SHORTEST_TITLE as i64) }
}

/// The bytes a part of a name may have; for the last one, the name of the file, without the
/// extension.
fn segment_budget(max_path: usize, last: bool, extension: &str) -> i64 {
    let budget = MAX_FILE_NAME_LENGTH.min(max_path) as i64;
    if !last {
        return budget;
    }
    (budget - extension.len() as i64).min((MAX_FILE_NAME_LENGTH - ROOM_FOR_LONGER_ENDINGS) as i64)
}

// ---------------------------------------------------------------------------------------------
// Films

/// Languages that films have other titles in abroad than in the country they are named after.
/// Their code alone stands for the titles of that country: `PT` is not the title of Brazil.
const NAMED_AFTER_COUNTRY: [&str; 4] = ["DE", "ES", "FR", "PT"];

/// The film's title in the first known language of `:DE|PT-BR`, or its title.
fn language_title<'t>(title: &'t NamingTitle, codes: Option<&str>) -> &'t str {
    if let Some(codes) = codes.filter(|c| !c.trim().is_empty()) {
        for code in codes.split('|') {
            let (code, region) = match code.split_once('-') {
                // TMDB has the Spanish of Latin America as that of Mexico.
                Some((code, "419")) => (code, Some("MX")),
                Some((code, region)) => (code, Some(region)),
                None => (code, None),
            };
            let Some(language) = text::language_code_two_letter(code) else { continue };
            let of_country = |t: &&NamingTranslation| match (region, t.region.as_deref()) {
                (Some(region), of) => of.is_some_and(|of| of.eq_ignore_ascii_case(region.trim())),
                (None, Some(of)) if NAMED_AFTER_COUNTRY.contains(&language.as_str()) => {
                    of.eq_ignore_ascii_case(&language)
                }
                (None, _) => true,
            };
            return title
                .translations
                .iter()
                .filter(|t| t.language.eq_ignore_ascii_case(&language))
                .find(of_country)
                .map_or(title.title.as_str(), |t| t.title.as_str());
        }
    }
    &title.title
}

/// The tokens of a film, with its titles in at most `room` bytes each.
fn add_movie_tokens<'a>(handlers: &mut Handlers<'a>, movie: &'a NamingTitle, room: usize) {
    let kind = ReleaseKind::Movie;
    handlers.value("{Movie Title}", move |m| title_in(language_title(movie, m.format()), m.format(), room));
    handlers.value("{Movie CleanTitle}", move |m| {
        let title = text::clean_title(kind, language_title(movie, m.format()));
        title_in(&title, m.format(), room)
    });
    handlers.value("{Movie TitleThe}", move |m| title_in(&text::title_the(&movie.title), m.format(), room));
    handlers.value("{Movie CleanTitleThe}", move |m| {
        title_in(&text::clean_title_the(kind, &movie.title), m.format(), room)
    });
    handlers.value("{Movie TitleFirstCharacter}", move |m| {
        text::title_first_character(&text::title_the(language_title(movie, m.format())))
    });
    handlers.value("{Movie OriginalTitle}", move |m| title_in(opt(&movie.original_title), m.format(), room));
    handlers.value("{Movie CleanOriginalTitle}", move |m| {
        let title = text::clean_title(kind, opt(&movie.original_title));
        title_in(&title, m.format(), room)
    });
    handlers.text("{Movie Certification}", opt(&movie.certification).to_string());
    handlers.value("{Movie Collection}", move |m| title_in(opt(&movie.collection), m.format(), room));
    handlers.value("{Movie CollectionThe}", move |m| {
        title_in(&text::title_the(opt(&movie.collection)), m.format(), room)
    });
    handlers.value("{Movie CleanCollectionThe}", move |m| {
        title_in(&text::clean_title_the(kind, opt(&movie.collection)), m.format(), room)
    });
    handlers.text("{Release Year}", if movie.year == 0 { String::new() } else { movie.year.to_string() });
}

fn add_movie_id_tokens(handlers: &mut Handlers<'_>, movie: &NamingTitle) {
    handlers.text("{ImdbId}", opt(&movie.imdb_id).to_string());
    handlers.text("{TmdbId}", movie.tmdb_id.to_string());
}

fn movie_file_name(
    config: &NamingConfig,
    subject: &NamingSubject,
    extension: &str,
) -> Result<String, NamingError> {
    let file = &subject.file;
    if !config.rename {
        return unrenamed(original_title(file, true), extension);
    }
    let kind = ReleaseKind::Movie;
    let pattern = format_of(&config.standard_movie_format, "standard movie format")?;
    let multiple_tokens = engine::find_tokens(kind, pattern).len() > 1;
    let edition = file.edition.as_deref().filter(|e| !e.trim().is_empty()).map(text::edition_token);
    let parts = split_pattern(pattern);
    let mut components = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let budget = segment_budget(MAX_PATH_LENGTH, i == parts.len() - 1, extension);
        let max = usize::try_from(budget).unwrap_or(0);
        let component = fit_titles(max, |room| {
            let mut handlers = Handlers::new();
            add_movie_tokens(&mut handlers, &subject.title, room);
            add_movie_id_tokens(&mut handlers, &subject.title);
            add_quality_tokens(&mut handlers, kind, file, false);
            add_media_info_tokens(&mut handlers, kind, file);
            handlers.text("{Original Title}", original_title(file, !multiple_tokens));
            handlers.text("{Original Filename}", original_file_name(file, !multiple_tokens));
            release_group_handler(&mut handlers, file);
            preferred_words_handler(&mut handlers, file);
            if let Some(edition) = &edition {
                handlers.value("{Edition Tags}", move |m| text::truncate(edition, m.format()));
            }
            add_custom_format_tokens(&mut handlers, kind, file);
            add_ellipsis(&mut handlers);
            finish_file_component(&engine::replace_tokens(kind, part, &handlers, config, false))
        });
        if !component.trim().is_empty() {
            components.push(component);
        }
    }
    Ok(components.join("/") + extension)
}

// ---------------------------------------------------------------------------------------------
// Episodes

/// The tokens of a series, with its titles in at most `room` bytes each.
fn add_series_tokens<'a>(handlers: &mut Handlers<'a>, series: &'a NamingTitle, room: usize) {
    let title = series.title.as_str();
    let year = series.year;
    let t = |handlers: &mut Handlers<'a>, token: &str, make: fn(&str, i32) -> String| {
        handlers.value(token, move |m| title_in(&make(title, year), m.format(), room));
    };
    t(handlers, "{Series Title}", |t, _| t.to_string());
    t(handlers, "{Series CleanTitle}", |t, _| text::clean_title(ReleaseKind::Episode, t));
    t(handlers, "{Series TitleYear}", text::title_year);
    t(handlers, "{Series CleanTitleYear}", |t, y| {
        text::clean_title(ReleaseKind::Episode, &text::title_year(t, y))
    });
    t(handlers, "{Series TitleWithoutYear}", |t, _| text::title_without_year(t));
    t(handlers, "{Series CleanTitleWithoutYear}", |t, _| {
        text::clean_title(ReleaseKind::Episode, &text::title_without_year(t))
    });
    t(handlers, "{Series TitleThe}", |t, _| text::title_the(t));
    t(handlers, "{Series CleanTitleThe}", |t, _| text::clean_title_the(ReleaseKind::Episode, t));
    t(handlers, "{Series TitleTheYear}", |t, y| text::title_year(&text::title_the(t), y));
    t(handlers, "{Series CleanTitleTheYear}", |t, y| text::clean_title_the_year(ReleaseKind::Episode, t, y));
    t(handlers, "{Series TitleTheWithoutYear}", |t, _| text::title_without_year(&text::title_the(t)));
    t(handlers, "{Series CleanTitleTheWithoutYear}", |t, _| {
        text::clean_title_the(ReleaseKind::Episode, &text::title_without_year(t))
    });
    t(handlers, "{Series TitleFirstCharacter}", |t, _| text::title_first_character(&text::title_the(t)));
    handlers.text("{Series Year}", year.to_string());
}

fn add_series_id_tokens(handlers: &mut Handlers<'_>, series: &NamingTitle) {
    handlers.text("{ImdbId}", opt(&series.imdb_id).to_string());
    handlers.text("{TvdbId}", series.tvdb_id.to_string());
    handlers
        .text("{TvMazeId}", if series.tvmaze_id > 0 { series.tvmaze_id.to_string() } else { String::new() });
    handlers.text("{TmdbId}", if series.tmdb_id > 0 { series.tmdb_id.to_string() } else { String::new() });
}

/// One `S{season}E{episode}` of a format, with what surrounds it.
#[derive(Debug, Clone)]
struct EpisodeFormat {
    separator: String,
    episode_separator: String,
    episode_pattern: String,
    season_episode_pattern: String,
}

fn episode_formats(pattern: &str) -> Vec<EpisodeFormat> {
    let mut formats: Vec<EpisodeFormat> = Vec::new();
    for caps in patterns::SEASON_EPISODE_PATTERN.captures_iter(pattern) {
        let Ok(caps) = caps else { break };
        let group = |n: &str| caps.name(n).map_or(String::new(), |m| m.as_str().to_string());
        let separator =
            caps.name("separator2").or_else(|| caps.name("separator1")).map_or("", |m| m.as_str());
        let format = EpisodeFormat {
            separator: separator.to_string(),
            episode_separator: group("episodeSeparator"),
            episode_pattern: group("episode"),
            season_episode_pattern: group("seasonEpisode"),
        };
        if !formats.iter().any(|f| f.season_episode_pattern == format.season_episode_pattern) {
            formats.push(format);
        }
    }
    formats
}

/// One `{absolute}` of a format, with its separator.
#[derive(Debug, Clone)]
struct AbsoluteFormat {
    separator: String,
    absolute_pattern: String,
}

fn absolute_formats(pattern: &str) -> Vec<AbsoluteFormat> {
    let mut formats: Vec<AbsoluteFormat> = Vec::new();
    for caps in patterns::ABSOLUTE_EPISODE_PATTERN.captures_iter(pattern) {
        let Ok(caps) = caps else { break };
        let separator = caps
            .name("separator2")
            .or_else(|| caps.name("separator1"))
            .map(|m| m.as_str())
            .filter(|s| !s.trim().is_empty())
            .unwrap_or("-");
        let absolute = caps.name("absolute").map_or(String::new(), |m| m.as_str().to_string());
        if !formats.iter().any(|f| f.absolute_pattern == absolute) {
            formats.push(AbsoluteFormat { separator: separator.to_string(), absolute_pattern: absolute });
        }
    }
    formats
}

fn replace_season_tokens(pattern: &str, season: i32) -> String {
    patterns::SEASON
        .replace_all(pattern, |c: &regex::Captures<'_>| text::replace_number_token(&c["season"], season))
        .into_owned()
}

/// Upstream's `FormatNumberTokens`: the first episode in `base`, every other in `format`.
fn format_number_tokens(base: &str, format: &str, episodes: &[&NamingEpisode]) -> String {
    let mut pattern = String::new();
    for (i, episode) in episodes.iter().enumerate() {
        let piece = if i == 0 { base } else { format };
        pattern.push_str(&patterns::EPISODE.replace_all(piece, |c: &regex::Captures<'_>| {
            text::replace_number_token(&c["episode"], episode.episode_number)
        }));
    }
    replace_season_tokens(&pattern, episodes.first().map_or(0, |e| e.season_number))
}

fn format_absolute_number_tokens(base: &str, format: &str, episodes: &[&NamingEpisode]) -> String {
    let mut pattern = String::new();
    for (i, episode) in episodes.iter().enumerate() {
        let piece = if i == 0 { base } else { format };
        pattern.push_str(&patterns::ABSOLUTE.replace_all(piece, |c: &regex::Captures<'_>| {
            text::replace_number_token(&c["absolute"], episode.absolute_episode_number.unwrap_or(0))
        }));
    }
    replace_season_tokens(&pattern, episodes.first().map_or(0, |e| e.season_number))
}

/// The first and last episodes, for the range styles.
fn ends<'e>(episodes: &[&'e NamingEpisode]) -> Vec<&'e NamingEpisode> {
    let mut out: Vec<&NamingEpisode> = episodes.first().copied().into_iter().collect();
    if episodes.len() > 1
        && let Some(last) = episodes.last()
    {
        out.push(last);
    }
    out
}

/// Upstream's `AddSeasonEpisodeNumberingTokens`: each `S{season}E{episode}` becomes a token
/// numbering every episode in the multi-episode style.
fn add_season_episode_numbering<'a>(
    pattern: &str,
    handlers: &mut Handlers<'a>,
    episodes: &[&'a NamingEpisode],
    config: &NamingConfig,
) -> String {
    let mut pattern = pattern.to_string();
    for (index, format) in episode_formats(&pattern).into_iter().enumerate() {
        let base = format.season_episode_pattern.as_str();
        let numbered = match config.multi_episode_style {
            MultiEpisodeStyle::Duplicate => {
                format_number_tokens(base, &format!("{}{}", format.separator, base), episodes)
            }
            MultiEpisodeStyle::Repeat => format_number_tokens(
                base,
                &format!("{}{}", format.episode_separator, format.episode_pattern),
                episodes,
            ),
            MultiEpisodeStyle::Scene => format_number_tokens(
                base,
                &format!("-{}{}", format.episode_separator, format.episode_pattern),
                episodes,
            ),
            MultiEpisodeStyle::Range => {
                format_number_tokens(base, &format!("-{}", format.episode_pattern), &ends(episodes))
            }
            MultiEpisodeStyle::PrefixedRange => format_number_tokens(
                base,
                &format!("-{}{}", format.episode_separator, format.episode_pattern),
                &ends(episodes),
            ),
            MultiEpisodeStyle::Extend => {
                format_number_tokens(base, &format!("-{}", format.episode_pattern), episodes)
            }
        };
        let token = format!("{{Season Episode{}}}", index + 1);
        pattern = pattern.replace(base, &token);
        handlers.text(&token, numbered);
    }
    let first = episodes.first().copied();
    let last = episodes.last().copied();
    let season = first.map_or(0, |e| e.season_number);
    handlers.value("{Season}", move |m| text::format_number(season, m.format()));
    let many = episodes.len() > 1;
    handlers.value("{Episode}", move |m| {
        let number =
            |e: Option<&NamingEpisode>| text::format_number(e.map_or(0, |e| e.episode_number), m.format());
        if many { format!("{}-{}", number(first), number(last)) } else { number(first) }
    });
    pattern
}

/// Upstream's `AddAbsoluteNumberingTokens`: each `{absolute}` becomes a token numbering every
/// episode, or goes when the series is not anime or an episode has no absolute number.
fn add_absolute_numbering(
    pattern: &str,
    handlers: &mut Handlers<'_>,
    series_type: SeriesType,
    episodes: &[&NamingEpisode],
    config: &NamingConfig,
) -> String {
    let mut pattern = pattern.to_string();
    let mut index = 1;
    for format in absolute_formats(&pattern) {
        let base = format.absolute_pattern.as_str();
        if series_type != SeriesType::Anime || episodes.iter().any(|e| e.absolute_episode_number.is_none()) {
            pattern = pattern.replace(base, "");
            continue;
        }
        let numbered = match config.multi_episode_style {
            MultiEpisodeStyle::Duplicate => {
                format_absolute_number_tokens(base, &format!("{}{}", format.separator, base), episodes)
            }
            MultiEpisodeStyle::Repeat => {
                let separator = format.separator.trim();
                let separator = if separator.is_empty() { " " } else { separator };
                format_absolute_number_tokens(base, &format!("{separator}{base}"), episodes)
            }
            MultiEpisodeStyle::Range | MultiEpisodeStyle::PrefixedRange => {
                format_absolute_number_tokens(base, &format!("-{base}"), &ends(episodes))
            }
            MultiEpisodeStyle::Scene | MultiEpisodeStyle::Extend => {
                format_absolute_number_tokens(base, &format!("-{base}"), episodes)
            }
        };
        let token = format!("{{Absolute Pattern{index}}}");
        index += 1;
        pattern = pattern.replace(base, &token);
        handlers.text(&token, numbered);
    }
    pattern
}

fn episode_file_name(
    config: &NamingConfig,
    subject: &NamingSubject,
    extension: &str,
    max_path: usize,
) -> Result<String, NamingError> {
    let kind = ReleaseKind::Episode;
    let file = &subject.file;
    let series = &subject.title;
    if !config.rename {
        return unrenamed(original_title(file, true), extension);
    }
    let series_type = series.series_type;
    match series_type {
        SeriesType::Standard => {
            format_of(&config.standard_episode_format, "standard episode format").map(|_| ())?
        }
        SeriesType::Daily => format_of(&config.daily_episode_format, "daily episode format").map(|_| ())?,
        SeriesType::Anime => format_of(&config.anime_episode_format, "anime episode format").map(|_| ())?,
    }
    let mut episodes: Vec<&NamingEpisode> = subject.episodes.iter().collect();
    if episodes.is_empty() {
        return Err(NamingError::MissingInput("an episode file needs at least one episode".into()));
    }
    episodes.sort_by_key(|e| (e.season_number, e.episode_number));
    let mut pattern = config.standard_episode_format.as_deref();
    if series_type == SeriesType::Daily && episodes[0].season_number > 0 {
        pattern = config.daily_episode_format.as_deref();
    }
    if series_type == SeriesType::Anime
        && (episodes.iter().all(|e| e.absolute_episode_number.is_some())
            || !requires_absolute_episode_number(config))
    {
        pattern = config.anime_episode_format.as_deref();
    }
    let pattern = pattern
        .filter(|p| !p.trim().is_empty())
        .ok_or(NamingError::EmptyFormat("standard episode format"))?;
    let anime = series_type == SeriesType::Anime;
    let parts = split_pattern(pattern);
    let mut components = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let has_identifier = patterns::fancy_matches(&patterns::SEASON_EPISODE_PATTERN, part)
            || patterns::fancy_matches(&patterns::ABSOLUTE_EPISODE_PATTERN, part)
            || patterns::AIR_DATE.is_match(part);
        let budget = segment_budget(max_path, i == parts.len() - 1, extension);
        let component = fit_titles(usize::try_from(budget).unwrap_or(0), |room| {
            let mut handlers = Handlers::new();
            let part = add_season_episode_numbering(part, &mut handlers, &episodes, config);
            let part = add_absolute_numbering(&part, &mut handlers, series_type, &episodes, config);
            let part = part.replace("...", "{{ellipsis}}");
            add_series_tokens(&mut handlers, series, room);
            add_series_id_tokens(&mut handlers, series);
            let air_date = episodes[0].air_date.as_deref().filter(|d| !d.trim().is_empty());
            handlers
                .text("{Air Date}", air_date.map_or_else(|| "Unknown".to_string(), |d| d.replace('-', " ")));
            handlers.set("{Episode Title}", |_| None);
            handlers.set("{Episode CleanTitle}", |_| None);
            let fallback = !has_identifier || !file.existing;
            handlers.text("{Original Title}", title_in(&original_title(file, fallback), None, room));
            handlers.text("{Original Filename}", title_in(&original_file_name(file, fallback), None, room));
            release_group_handler(&mut handlers, file);
            preferred_words_handler(&mut handlers, file);
            handlers.text("{Release Hash}", opt(&file.release_hash).to_string());
            add_quality_tokens(&mut handlers, kind, file, anime);
            add_media_info_tokens(&mut handlers, kind, file);
            add_custom_format_tokens(&mut handlers, kind, file);
            add_ellipsis(&mut handlers);

            let component = engine::replace_tokens(kind, &part, &handlers, config, true).trim().to_string();
            let without =
                length_without_title(kind, &component, config, ["{Episode Title}", "{Episode CleanTitle}"]);
            let max_title = title_budget(budget - without, room);
            let raw: Vec<&str> = episodes.iter().map(|e| e.title.as_str()).collect();
            let titles = part_titles(kind, &raw);
            let clean: Vec<String> = titles.iter().map(|t| text::clean_title(kind, t)).collect();
            handlers
                .value("{Episode Title}", move |m| title_within(&titles, "+", max_title, m.format(), config));
            handlers.value("{Episode CleanTitle}", move |m| {
                title_within(&clean, "and", max_title, m.format(), config)
            });
            finish_file_component(&engine::replace_tokens(kind, &component, &handlers, config, false))
        });
        if !component.trim().is_empty() {
            components.push(component);
        }
    }
    Ok(components.join("/") + extension)
}

// ---------------------------------------------------------------------------------------------
// Music

/// The tokens of an artist, with its names in at most `room` bytes each.
fn add_artist_tokens<'a>(handlers: &mut Handlers<'a>, artist: &'a NamingTitle, room: usize) {
    let kind = ReleaseKind::Music;
    let name = artist.title.as_str();
    handlers.value("{Artist Name}", move |m| title_in(name, m.format(), room));
    handlers.value("{Artist CleanName}", move |m| title_in(&text::clean_title(kind, name), m.format(), room));
    handlers.value("{Artist NameThe}", move |m| title_in(&text::title_the(name), m.format(), room));
    handlers.value("{Artist CleanNameThe}", move |m| {
        title_in(&text::clean_title_the(kind, name), m.format(), room)
    });
    handlers.text("{Artist Genre}", artist.genres.first().cloned().unwrap_or_default());
    handlers.text("{Artist NameFirstCharacter}", text::title_first_character(&text::title_the(name)));
    handlers.text("{Artist MbId}", opt(&artist.mb_id).to_string());
    if let Some(disambiguation) = &artist.disambiguation {
        handlers.text("{Artist Disambiguation}", title_in(disambiguation, None, room));
    }
}

fn add_album_tokens<'a>(handlers: &mut Handlers<'a>, album: &'a NamingAlbum, room: usize) {
    let kind = ReleaseKind::Music;
    let title = album.title.as_str();
    handlers.value("{Album Title}", move |m| title_in(title, m.format(), room));
    handlers
        .value("{Album CleanTitle}", move |m| title_in(&text::clean_title(kind, title), m.format(), room));
    handlers.value("{Album TitleThe}", move |m| title_in(&text::title_the(title), m.format(), room));
    handlers.value("{Album CleanTitleThe}", move |m| {
        title_in(&text::clean_title_the(kind, title), m.format(), room)
    });
    handlers.text("{Album Type}", album.album_type.clone());
    handlers.text("{Album Genre}", album.genres.first().cloned().unwrap_or_default());
    handlers.text("{Album MbId}", opt(&album.mb_id).to_string());
    if let Some(disambiguation) = &album.disambiguation {
        handlers.text("{Album Disambiguation}", title_in(disambiguation, None, room));
    }
    handlers
        .text("{Release Year}", album.release_year.map_or_else(|| "Unknown".to_string(), |y| y.to_string()));
}

fn add_medium_tokens(handlers: &mut Handlers<'_>, medium: Option<&NamingMedium>, room: usize) {
    handlers.text("{Medium Name}", medium.map(|m| title_in(&m.name, None, room)).unwrap_or_default());
    handlers.text("{Medium Format}", medium.map(|m| m.format.clone()).unwrap_or_default());
}

fn add_track_artist_tokens<'a>(
    handlers: &mut Handlers<'a>,
    track: &'a NamingTrack,
    artist: &'a NamingTitle,
    room: usize,
) {
    let kind = ReleaseKind::Music;
    let name = track.artist_name.as_deref().unwrap_or(&artist.title);
    let mb_id = track.artist_mb_id.as_ref().or(artist.mb_id.as_ref());
    handlers.value("{Track ArtistName}", move |m| title_in(name, m.format(), room));
    handlers.value("{Track ArtistCleanName}", move |m| {
        title_in(&text::clean_title(kind, name), m.format(), room)
    });
    handlers.value("{Track ArtistNameThe}", move |m| title_in(&text::title_the(name), m.format(), room));
    handlers.value("{Track ArtistCleanNameThe}", move |m| {
        title_in(&text::clean_title_the(kind, name), m.format(), room)
    });
    handlers.text("{Track ArtistMbId}", mb_id.cloned().unwrap_or_default());
}

fn track_file_name(
    config: &NamingConfig,
    subject: &NamingSubject,
    extension: &str,
    max_path: usize,
) -> Result<String, NamingError> {
    let kind = ReleaseKind::Music;
    let file = &subject.file;
    if !config.rename {
        let original = match file.scene_name.as_deref().filter(|s| !s.trim().is_empty()) {
            Some(scene) => scene.to_string(),
            None => text::file_stem(opt(&file.path)),
        };
        return unrenamed(original, extension);
    }
    let standard = format_of(&config.standard_track_format, "standard track format")?;
    let multi_disc = format_of(&config.multi_disc_track_format, "multi-disc track format")?;
    let pattern = if subject.media.len() > 1 { multi_disc } else { standard };
    let album = subject
        .album
        .as_ref()
        .ok_or_else(|| NamingError::MissingInput("a track file needs its album".into()))?;
    let mut tracks: Vec<&NamingTrack> = subject.tracks.iter().collect();
    tracks.sort_by_key(|t| (t.medium_number, t.absolute_track_number));
    let first = *tracks
        .first()
        .ok_or_else(|| NamingError::MissingInput("a track file needs at least one track".into()))?;
    let medium = subject.media.iter().find(|m| m.number == first.medium_number);
    let original_file = text::file_stem(opt(&file.path));
    let original = match file.scene_name.as_deref().filter(|s| !s.trim().is_empty()) {
        Some(scene) => scene,
        None => &original_file,
    };
    let parts = split_pattern(pattern);
    let mut components = Vec::with_capacity(parts.len());
    for (i, part) in parts.iter().enumerate() {
        let part = patterns::TRACK
            .replace_all(part, |c: &regex::Captures<'_>| {
                text::replace_number_token(&c["track"], first.absolute_track_number)
            })
            .into_owned();
        let part = patterns::MEDIUM
            .replace_all(&part, |c: &regex::Captures<'_>| {
                text::replace_number_token(&c["medium"], first.medium_number)
            })
            .into_owned();
        let budget = segment_budget(max_path, i == parts.len() - 1, extension);
        let component = fit_titles(usize::try_from(budget).unwrap_or(0), |room| {
            let mut handlers = Handlers::new();
            add_artist_tokens(&mut handlers, &subject.title, room);
            add_album_tokens(&mut handlers, album, room);
            add_medium_tokens(&mut handlers, medium, room);
            add_track_artist_tokens(&mut handlers, first, &subject.title, room);
            handlers.set("{Track Title}", |_| None);
            handlers.set("{Track CleanTitle}", |_| None);
            handlers.text("{Original Title}", title_in(original, None, room));
            handlers.text("{Original Filename}", title_in(&original_file, None, room));
            release_group_handler(&mut handlers, file);
            preferred_words_handler(&mut handlers, file);
            add_quality_tokens(&mut handlers, kind, file, false);
            add_media_info_tokens(&mut handlers, kind, file);
            add_custom_format_tokens(&mut handlers, kind, file);
            add_ellipsis(&mut handlers);

            let component = engine::replace_tokens(kind, &part, &handlers, config, true).trim().to_string();
            let without =
                length_without_title(kind, &component, config, ["{Track Title}", "{Track CleanTitle}"]);
            let max_title = title_budget(budget - without, room);
            let raw: Vec<&str> = tracks.iter().map(|t| t.title.as_str()).collect();
            let titles = part_titles(kind, &raw);
            let clean: Vec<String> = titles.iter().map(|t| text::clean_title(kind, t)).collect();
            handlers
                .value("{Track Title}", move |m| title_within(&titles, "+", max_title, m.format(), config));
            handlers.value("{Track CleanTitle}", move |m| {
                title_within(&clean, "and", max_title, m.format(), config)
            });
            finish_file_component(&engine::replace_tokens(kind, &component, &handlers, config, false))
        });
        if !component.trim().is_empty() {
            components.push(component);
        }
    }
    Ok(components.join("/") + extension)
}
