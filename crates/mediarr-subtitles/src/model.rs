//! What the API says about subtitles.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::media::MediaKind;
use crate::providers::SubtitleProviderField;

/// One subtitle a media file has.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTrack {
    pub id: i64,
    pub media_file_id: i64,
    /// `en`, `en:forced`, `en:hi`.
    pub language: String,
    pub language_name: String,
    pub forced: bool,
    pub hi: bool,
    /// The file beside the media file; none for a track inside it.
    #[schema(required = true)]
    pub path: Option<String>,
    pub size: i64,
    /// The stream index of a track inside the media file.
    #[schema(required = true)]
    pub embedded_track: Option<i32>,
    #[schema(required = true)]
    pub codec: Option<String>,
    #[schema(required = true)]
    pub provider: Option<String>,
    #[schema(required = true)]
    pub score: Option<i32>,
    /// `srt`, `ass`...
    #[schema(required = true)]
    pub format: Option<String>,
    pub added_at: DateTime<Utc>,
}

/// The subtitles of one media file: what it has and what it is missing.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleFileOverview {
    pub media_file_id: i64,
    pub version_id: i64,
    pub kind: MediaKind,
    pub label: String,
    pub path: String,
    #[schema(required = true)]
    pub season: Option<i32>,
    #[schema(required = true)]
    pub episode: Option<i32>,
    #[schema(required = true)]
    pub episode_title: Option<String>,
    pub subtitles: Vec<SubtitleTrack>,
    /// The subtitles the profile wants that are not there: `en`, `fr:forced`.
    pub missing: Vec<String>,
    /// The languages of the audio tracks.
    pub audio_languages: Vec<String>,
}

/// The subtitles of a title.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTitleOverview {
    pub title_id: i64,
    /// The profile in use; none when the title wants no subtitles.
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    #[schema(required = true)]
    pub profile_name: Option<String>,
    /// The profile comes from the media type's default, not from the title.
    pub uses_default: bool,
    pub files: Vec<SubtitleFileOverview>,
}

/// The profile a title is given.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTitleProfileInput {
    /// None: the title wants no subtitles.
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    /// Go back to the media type's default instead.
    #[serde(default)]
    pub use_default: bool,
}

/// A subtitle a manual search found.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearchResult {
    /// What to send back to download it.
    pub token: String,
    pub provider: String,
    pub provider_name: String,
    pub subtitle_id: String,
    pub language: String,
    pub language_name: String,
    pub forced: bool,
    pub hearing_impaired: bool,
    pub releases: Vec<String>,
    #[schema(required = true)]
    pub uploader: Option<String>,
    #[schema(required = true)]
    pub page_link: Option<String>,
    pub score: i32,
    /// The score as a percentage of the most a subtitle can get without a hash match.
    pub score_percent: f64,
    pub matches: Vec<String>,
    pub dont_match: Vec<String>,
    /// Made by a machine.
    pub machine: bool,
    /// Its release name fails the profile's must-contain or must-not-contain rules.
    pub filtered: bool,
}

/// A manual search's answer.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSearchAnswer {
    pub results: Vec<SubtitleSearchResult>,
    /// Providers that failed, and why.
    pub failures: Vec<String>,
    /// Providers left out because they are throttled.
    pub throttled: Vec<String>,
}

/// What a manual search looks for.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleSearchInput {
    /// Languages to look for (`en`, `en:hi`); empty for those of the profile.
    pub languages: Vec<String>,
}

/// A subtitle from a manual search to download.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleDownloadInput {
    pub token: String,
    /// Keep the original format instead of turning it into SubRip; the profile's setting when
    /// left out.
    #[serde(default)]
    pub original_format: Option<bool>,
}

/// A subtitle file sent by a person.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleUploadInput {
    /// `en`, `en:forced`, `en:hi`.
    pub language: String,
    /// The file's name, for its format.
    pub file_name: String,
    /// The file, in base64.
    pub content: String,
}

/// Modifications to apply to a subtitle file.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleModsInput {
    /// `remove_HI`, `shift_offset(s=2)`...
    pub mods: Vec<String>,
}

/// A sync of a subtitle file.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleSyncInput {
    /// `a:0` (the first audio track), `s:3` (stream 3, a subtitle track), or the path of
    /// another subtitle file; the audio when left out.
    pub reference: Option<String>,
    pub max_offset_seconds: Option<i32>,
    pub no_fix_framerate: Option<bool>,
    pub gss: Option<bool>,
}

/// A translation of a subtitle file.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTranslateInput {
    /// The language to translate to (`fr`, `fr:hi`).
    pub language: String,
}

/// The outcome of a change to a subtitle file.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleActionResult {
    pub message: String,
    #[schema(required = true)]
    pub subtitle: Option<SubtitleTrack>,
}

/// A subtitle file's text.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleContent {
    pub path: String,
    pub format: String,
    pub encoding: String,
    pub text: String,
}

/// A subtitle a media file is missing.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleWantedItem {
    pub id: i64,
    pub media_file_id: i64,
    pub title_id: i64,
    pub media_type: String,
    pub kind: MediaKind,
    pub label: String,
    pub language: String,
    pub language_name: String,
    pub added_at: DateTime<Utc>,
    #[schema(required = true)]
    pub last_search_at: Option<DateTime<Utc>>,
    pub searches: i32,
}

/// Which missing subtitles to list.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct SubtitleWantedQuery {
    pub page: u64,
    pub page_size: u64,
    /// `movie` or `episode`.
    #[param(required = false)]
    pub kind: Option<String>,
    /// Only those of one title.
    #[param(required = false)]
    pub title_id: Option<i64>,
}

/// Something that was done with subtitles.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleHistoryItem {
    pub id: i64,
    /// `downloaded`, `manual`, `upgraded`, `uploaded`, `deleted`, `synced`, `translated`,
    /// `extracted`, `modified`, `blacklisted`.
    pub action: String,
    #[schema(required = true)]
    pub media_file_id: Option<i64>,
    pub title_id: i64,
    pub media_type: String,
    pub kind: MediaKind,
    pub label: String,
    #[schema(required = true)]
    pub language: Option<String>,
    #[schema(required = true)]
    pub language_name: Option<String>,
    #[schema(required = true)]
    pub provider: Option<String>,
    #[schema(required = true)]
    pub subtitle_id: Option<String>,
    #[schema(required = true)]
    pub score: Option<i32>,
    #[schema(required = true)]
    pub score_percent: Option<f64>,
    pub description: String,
    #[schema(required = true)]
    pub subtitles_path: Option<String>,
    #[schema(required = true)]
    pub video_path: Option<String>,
    pub matched: Vec<String>,
    pub not_matched: Vec<String>,
    /// Whether this subtitle is on the blacklist.
    pub blacklisted: bool,
    pub created_at: DateTime<Utc>,
}

/// Which history to list.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct SubtitleHistoryQuery {
    pub page: u64,
    pub page_size: u64,
    #[param(required = false)]
    pub kind: Option<String>,
    #[param(required = false)]
    pub title_id: Option<i64>,
    #[param(required = false)]
    pub media_file_id: Option<i64>,
    /// One action only.
    #[param(required = false)]
    pub action: Option<String>,
    #[param(required = false)]
    pub provider: Option<String>,
}

/// History counts per day.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleHistoryDay {
    /// `2026-12-14`.
    pub date: String,
    pub movies: u64,
    pub episodes: u64,
}

/// Statistics of the history.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleHistoryStats {
    pub days: Vec<SubtitleHistoryDay>,
    /// Downloads per provider over the period.
    pub providers: Vec<SubtitleCount>,
    /// Downloads per language over the period.
    pub languages: Vec<SubtitleCount>,
}

/// A count of something named.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleCount {
    pub name: String,
    pub count: u64,
}

/// Over how long, and what, the statistics count.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct SubtitleStatsQuery {
    /// Days back from today; 30 when left out.
    #[param(required = false)]
    pub days: Option<u32>,
    #[param(required = false)]
    pub action: Option<String>,
    #[param(required = false)]
    pub provider: Option<String>,
    #[param(required = false)]
    pub language: Option<String>,
}

/// A subtitle that is not downloaded again.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleBlacklistItem {
    pub id: i64,
    pub title_id: i64,
    #[schema(required = true)]
    pub media_file_id: Option<i64>,
    pub media_type: String,
    pub provider: String,
    pub subtitle_id: String,
    pub language: String,
    pub language_name: String,
    pub label: String,
    pub created_at: DateTime<Utc>,
}

/// A subtitle to put on the blacklist.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleBlacklistInput {
    /// The history record of its download.
    pub history_id: i64,
    /// Also delete the file and search for another.
    #[serde(default)]
    pub delete_and_search: bool,
}

/// A provider, its settings and what they are set to.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProviderView {
    pub key: String,
    pub name: String,
    pub description: String,
    pub message: String,
    pub url: String,
    pub enabled: bool,
    pub priority: i32,
    pub fields: Vec<SubtitleProviderField>,
    /// The values of the settings; passwords are given as whether they are set.
    #[schema(value_type = Object)]
    pub values: serde_json::Map<String, serde_json::Value>,
    /// Languages it has (two-letter codes); empty for any.
    pub languages: Vec<String>,
    pub movies: bool,
    pub episodes: bool,
    pub hashes: Vec<String>,
    /// Its site has closed: it is still listed, and never asked.
    pub retired: bool,
    #[schema(required = true)]
    pub integration: Option<String>,
}

/// A provider's settings as they are changed. A password left out (or empty) keeps the one
/// that is saved.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProviderInput {
    pub enabled: bool,
    #[serde(default)]
    pub priority: i32,
    #[schema(value_type = Object)]
    #[serde(default)]
    pub values: serde_json::Map<String, serde_json::Value>,
}

/// What a Plex webhook led to.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitlePlexWebhookResult {
    /// Whether the event was one that starts a search.
    pub handled: bool,
    pub message: String,
    /// The media files a search was queued for.
    pub queued: Vec<i64>,
}

/// What a test found.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleTestResult {
    pub ok: bool,
    pub message: String,
}

/// The language list for the profile editor.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleLanguageOption {
    pub code: String,
    pub name: String,
}

/// What a subtitle file's name says about it (Bazarr's subtitles info): read so that several
/// files uploaded at once can each be put with the right episode.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleNameInfo {
    pub file_name: String,
    /// The language as the upload takes it: `en`, `en:forced`, `en:hi`.
    #[schema(required = true)]
    pub language: Option<String>,
    #[schema(required = true)]
    pub season: Option<i32>,
    #[schema(required = true)]
    pub episode: Option<i32>,
}

impl SubtitleNameInfo {
    /// Reads a subtitle file's name.
    pub fn of(file_name: &str) -> Self {
        let name = file_name.rsplit(['/', '\\']).next().unwrap_or(file_name);
        let language = crate::language::parse_file_name("", &tags_of(name)).map(|l| l.key());
        let stem = name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name);
        let parsed = mediarr_releases::parser::parse(mediarr_releases::kind::ReleaseKind::Episode, stem);
        let found = parsed.episode.as_ref();
        let episode = found.and_then(|e| e.episode_numbers.first().copied());
        let season = found.filter(|e| episode.is_some() || e.season_number > 0).map(|e| e.season_number);
        Self { file_name: file_name.to_string(), language, season, episode }
    }
}

/// The end of a subtitle file's name that tags it: its language and marks, without the title
/// before them. Words of a title can be language codes as well ("It Comes Back", "My Way").
fn tags_of(name: &str) -> String {
    use crate::language::{FILE_TAGS, FORCED_MARKS, HI_MARKS, name_words, parse_file_name};
    let stem = name.rsplit_once('.').map(|(stem, _)| stem).unwrap_or(name).to_lowercase();
    let mut tags: Vec<String> = name_words(&stem)
        .into_iter()
        .rev()
        .take_while(|word| {
            let digits = word.strip_suffix('p').unwrap_or(word);
            FORCED_MARKS.contains(&word.as_str())
                || HI_MARKS.contains(&word.as_str())
                // Words that say nothing about the language: `.default`, a dash, a count, a
                // resolution. A longer number is a year, which belongs to the title.
                || FILE_TAGS.contains(&word.as_str())
                || word.chars().all(|c| !c.is_alphanumeric())
                || (!digits.is_empty()
                    && (digits.len() <= 2 || digits.len() < word.len())
                    && digits.chars().all(|c| c.is_ascii_digit()))
                || parse_file_name("", &format!("{word}.srt")).is_some()
        })
        .collect();
    tags.reverse();
    // The last part stands for the extension, which is not read.
    tags.push("srt".into());
    tags.join(".")
}

/// The names of subtitle files to read.
#[derive(Debug, Clone, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SubtitleNames {
    pub file_names: Vec<String>,
}

/// How many subtitles are missing, for the menu.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleWantedCounts {
    pub movies: u64,
    pub episodes: u64,
}

/// A page of the blacklist.
#[derive(Debug, Clone, Default, Serialize, Deserialize, IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
pub struct SubtitleBlacklistQuery {
    pub page: u64,
    pub page_size: u64,
}

/// Which provider to stop leaving alone; all of them when none is named.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleThrottleResetInput {
    #[schema(required = false)]
    pub provider: Option<String>,
}

/// Settings to try before they are saved; the saved ones when left out.
#[derive(Debug, Clone, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleSettingsTestInput {
    #[schema(required = false)]
    pub settings: Option<crate::settings::SubtitleSettings>,
}
