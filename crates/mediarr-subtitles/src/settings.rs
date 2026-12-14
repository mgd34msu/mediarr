//! The settings of the subtitles, as Bazarr groups them: general, search and upgrades,
//! files, embedded tracks, processing, sync, translation and post-processing.
//!
//! [`SubtitleSettings`] holds nothing secret and is read and written as a settings section.
//! The keys and passwords of the translation services, the captcha solvers and the external
//! webhook are in [`SubtitleSecrets`], which the API never gives out in full.

use std::collections::BTreeMap;

use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::score::ScoreTables;

/// Where subtitle files are written.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SubtitleFolder {
    /// Beside the media file.
    #[default]
    Current,
    /// In a folder below the media file's folder.
    Relative,
    /// In one folder, whatever the media file.
    Absolute,
}

/// The mark written into the file names of subtitles for the hearing impaired.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleHiExtension)]
pub enum HiExtension {
    #[default]
    Hi,
    Cc,
    Sdh,
}

impl HiExtension {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Hi => "hi",
            Self::Cc => "cc",
            Self::Sdh => "sdh",
        }
    }
}

/// What finds the subtitle tracks inside media files.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleEmbeddedParser)]
pub enum EmbeddedParser {
    #[default]
    Ffprobe,
    Mediainfo,
}

/// The service that solves captchas for the providers that show them (addic7ed, zimuku).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleCaptchaService)]
pub enum CaptchaService {
    #[default]
    None,
    AntiCaptcha,
    DeathByCaptcha,
    CaptchaAi,
}

/// The default profile of one media type.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleDefaultProfile)]
pub struct DefaultProfile {
    /// New titles of the media type get the profile.
    pub enabled: bool,
    pub profile_id: Option<i64>,
    /// Titles carrying the tag a profile names get that profile.
    pub by_tag: bool,
}

/// What is done after a subtitle is written.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitlePostProcessing)]
pub struct PostProcessing {
    pub enabled: bool,
    /// The command, with `{{directory}}`, `{{episode}}`, `{{subtitles}}` and the other
    /// variables Bazarr offers.
    pub command: String,
    /// Run only for subtitles that scored below a threshold, per kind of video.
    pub use_threshold_episode: bool,
    pub threshold_episode: i32,
    pub use_threshold_movie: bool,
    pub threshold_movie: i32,
    /// Seconds the command may run.
    pub timeout: u64,
}

impl Default for PostProcessing {
    fn default() -> Self {
        Self {
            enabled: false,
            command: String::new(),
            use_threshold_episode: false,
            threshold_episode: 90,
            use_threshold_movie: false,
            threshold_movie: 70,
            timeout: 600,
        }
    }
}

/// The external webhook called when subtitles are added or removed (Bazarr's autopulse hook).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleExternalWebhook)]
pub struct ExternalWebhook {
    pub enabled: bool,
    pub url: String,
    pub username: String,
}

/// How subtitles are brought in time with their video.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleSyncEngine)]
pub enum SyncEngine {
    /// The aligner built into Mediarr.
    #[default]
    Builtin,
    /// An installed `ffsubsync`.
    Ffsubsync,
    /// An installed `alass`.
    Alass,
    /// An installed `lapse`, or a lapse service.
    Lapse,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleSyncSettings)]
pub struct SyncSettings {
    /// Sync every subtitle downloaded automatically.
    pub enabled: bool,
    pub engine: SyncEngine,
    /// Where the external program is: a file, a folder holding it, or empty for the `PATH`.
    pub ffsubsync_path: String,
    pub alass_path: String,
    pub lapse_path: String,
    /// A lapse service to send the work to instead of a program.
    pub lapse_url: String,
    /// Sync only subtitles that scored below a threshold, per kind of video.
    pub use_threshold_episode: bool,
    pub threshold_episode: i32,
    pub use_threshold_movie: bool,
    pub threshold_movie: i32,
    /// Keep the engine's own output in the log.
    pub debug: bool,
    /// Sync against the audio even when an embedded subtitle could be the reference.
    pub force_audio: bool,
    /// Prefer an embedded subtitle in the title's original language as the reference.
    pub use_original_language: bool,
    pub auto_use_original_language: bool,
    /// Subtitles from these providers are not synced.
    pub blacklisted_providers: Vec<String>,
    /// Subtitles in these languages are not synced.
    pub blacklisted_languages: Vec<String>,
    /// Do not try to correct the frame rate.
    pub no_fix_framerate: bool,
    /// Golden-section search for the frame rate ratio (ffsubsync `--gss`).
    pub gss: bool,
    /// The largest shift looked for, in seconds.
    pub max_offset_seconds: i32,
    /// A sync whose result is worse than these is not kept.
    pub quality_min_score: f64,
    pub quality_max_offset_seconds: i32,
    pub quality_max_framerate_deviation: f64,
    /// How many syncs run at once.
    pub concurrent_syncs: u32,
}

impl Default for SyncSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            engine: SyncEngine::Builtin,
            ffsubsync_path: String::new(),
            alass_path: String::new(),
            lapse_path: String::new(),
            lapse_url: String::new(),
            use_threshold_episode: false,
            threshold_episode: 90,
            use_threshold_movie: false,
            threshold_movie: 70,
            debug: false,
            force_audio: false,
            use_original_language: false,
            auto_use_original_language: false,
            blacklisted_providers: Vec::new(),
            blacklisted_languages: Vec::new(),
            no_fix_framerate: true,
            gss: true,
            max_offset_seconds: 60,
            quality_min_score: 0.0,
            quality_max_offset_seconds: 30,
            quality_max_framerate_deviation: 0.1,
            concurrent_syncs: 1,
        }
    }
}

/// The translation service.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleTranslatorKind)]
pub enum TranslatorKind {
    #[default]
    GoogleTranslate,
    Gemini,
    OpenaiCompatible,
    Lingarr,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleTranslationSettings)]
pub struct TranslationSettings {
    pub translator: TranslatorKind,
    /// The score a translated subtitle is recorded with, in percent.
    pub default_score: i32,
    /// Add a line saying the subtitle was translated, and by what.
    pub translator_info: bool,
    pub gemini_model: String,
    pub gemini_batch_size: u32,
    pub lingarr_url: String,
    pub lingarr_timeout: u64,
    pub openai_base_url: String,
    pub openai_model: String,
    pub openai_batch_size: u32,
    pub openai_timeout: u64,
    /// When no subtitle is found in a language, translate one found in another.
    pub fallback_enabled: bool,
    pub fallback_source_language: String,
}

impl Default for TranslationSettings {
    fn default() -> Self {
        Self {
            translator: TranslatorKind::GoogleTranslate,
            default_score: 50,
            translator_info: true,
            gemini_model: "gemini-2.0-flash".into(),
            gemini_batch_size: 300,
            lingarr_url: "http://lingarr:9876".into(),
            lingarr_timeout: 1920,
            openai_base_url: String::new(),
            openai_model: String::new(),
            openai_batch_size: 12,
            openai_timeout: 180,
            fallback_enabled: false,
            fallback_source_language: "en".into(),
        }
    }
}

/// Whisper as the last resort when no provider has a subtitle.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleWhisperFallback)]
pub struct WhisperFallback {
    pub movies: bool,
    pub episodes: bool,
    /// Also when searching right after an import.
    pub on_import: bool,
}

/// The AniDB client the anime providers find episodes with.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleAnidbIntegration)]
pub struct AnidbIntegration {
    pub enabled: bool,
    pub client: String,
    pub client_version: String,
}

/// Where the media programs are: a file, a folder holding it, or empty for the `PATH`.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = SubtitleToolPaths)]
pub struct ToolPaths {
    pub ffprobe: String,
    pub ffmpeg: String,
    pub mediainfo: String,
}

/// Everything about subtitles that is not secret.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleSettings {
    /// Lowest score, in percent, a subtitle needs to be downloaded automatically.
    pub minimum_score_episode: i32,
    pub minimum_score_movie: i32,
    /// Match subtitles against the release the file was downloaded as, not only its name.
    pub use_scene_name: bool,
    /// Write `Movie.srt` instead of `Movie.en.srt`: one language only.
    pub single_language: bool,
    pub hi_extension: HiExtension,
    /// Write regional variants with UN M.49 codes (`es-419`).
    pub use_m49_language_tag: bool,
    pub folder: SubtitleFolder,
    pub folder_custom: String,
    pub chmod_enabled: bool,
    /// Octal, as `0640`.
    pub chmod: String,
    /// Convert downloaded subtitles to UTF-8.
    pub utf8_encode: bool,
    /// The modifications applied to every downloaded subtitle.
    pub mods: Vec<String>,
    /// Count subtitle tracks inside the media file as present.
    pub use_embedded_subs: bool,
    /// Show only the embedded tracks the profile wants.
    pub embedded_subs_show_desired: bool,
    pub ignore_pgs_subs: bool,
    pub ignore_vobsub_subs: bool,
    pub ignore_ass_subs: bool,
    pub embedded_parser: EmbeddedParser,
    /// The language assumed for audio tracks without one (a two-letter code).
    pub default_und_audio_lang: String,
    /// The language assumed for embedded subtitle tracks without one.
    pub default_und_embedded_subtitles_lang: String,
    /// Read the audio languages from the file instead of from the library.
    pub parse_embedded_audio_track: bool,
    /// Do not compute file hashes (for media on slow or remote storage).
    pub skip_hashing: bool,
    /// Accept provider certificates that cannot be verified, for every provider.
    pub disable_ssl_verify: bool,
    /// Accept `.strm` files as media.
    pub enable_strm_support: bool,
    /// Search less often for subtitles that were not found for a long time.
    pub adaptive_searching: bool,
    /// After how long without a find searches become rare: `3w`, `2d`.
    pub adaptive_searching_delay: String,
    /// How often a rare search runs then.
    pub adaptive_searching_delta: String,
    /// Look for better subtitles for those downloaded lately.
    pub upgrade_subs: bool,
    pub days_to_upgrade_subs: i32,
    /// Also upgrade subtitles picked or uploaded by hand.
    pub upgrade_manual: bool,
    /// Ask the providers at the same time.
    pub multithreading: bool,
    /// How many videos are searched at once by the automatic searches.
    pub concurrent_jobs: u32,
    /// Languages counted as one another: `pt:pb`, `en@hi:en`.
    pub language_equals: Vec<String>,
    /// The default profile of each media type, by its identifier.
    pub default_profiles: BTreeMap<String, DefaultProfile>,
    /// Tags removed from titles after their profile was set from them.
    pub remove_profile_tags: Vec<String>,
    /// Titles with any of these tags get no subtitles searched automatically.
    pub excluded_tags: Vec<String>,
    /// Series of these types (`standard`, `daily`, `anime`) get no subtitles searched
    /// automatically (Bazarr's `excluded_series_types`).
    pub excluded_series_types: Vec<String>,
    /// Specials (season 0) get no subtitles searched automatically.
    pub exclude_specials: bool,
    /// Only monitored titles and episodes get subtitles searched automatically.
    pub only_monitored: bool,
    /// Do not announce what a person did by hand.
    pub dont_notify_manual_actions: bool,
    /// Search for the missing subtitles of a media file as soon as it is imported (what
    /// Bazarr does when Sonarr or Radarr call its webhook).
    pub search_on_import: bool,
    /// Ask the media servers to look at the folder after a subtitle is written.
    pub refresh_media_servers: bool,
    /// Make a film count as just added on the Plex servers that have it once it has a new
    /// subtitle, so that it shows among what was added recently (Bazarr's Plex
    /// `set_movie_added`).
    pub plex_set_movie_added: bool,
    /// The same for an episode (Bazarr's Plex `set_episode_added`).
    pub plex_set_episode_added: bool,
    pub post_processing: PostProcessing,
    pub external_webhook: ExternalWebhook,
    pub whisper_fallback: WhisperFallback,
    pub captcha: CaptchaService,
    pub anidb: AnidbIntegration,
    pub sync: SyncSettings,
    pub translation: TranslationSettings,
    /// The points each match is worth, per kind of video.
    pub scores: ScoreTables,
    pub tools: ToolPaths,
}

impl Default for SubtitleSettings {
    fn default() -> Self {
        Self {
            minimum_score_episode: 90,
            minimum_score_movie: 70,
            use_scene_name: true,
            single_language: false,
            hi_extension: HiExtension::Hi,
            use_m49_language_tag: false,
            folder: SubtitleFolder::Current,
            folder_custom: String::new(),
            chmod_enabled: false,
            chmod: "0640".into(),
            utf8_encode: true,
            mods: Vec::new(),
            use_embedded_subs: true,
            embedded_subs_show_desired: true,
            ignore_pgs_subs: false,
            ignore_vobsub_subs: false,
            ignore_ass_subs: false,
            embedded_parser: EmbeddedParser::Ffprobe,
            default_und_audio_lang: String::new(),
            default_und_embedded_subtitles_lang: String::new(),
            parse_embedded_audio_track: false,
            skip_hashing: false,
            disable_ssl_verify: false,
            enable_strm_support: false,
            adaptive_searching: true,
            adaptive_searching_delay: "3w".into(),
            adaptive_searching_delta: "1w".into(),
            upgrade_subs: true,
            days_to_upgrade_subs: 7,
            upgrade_manual: true,
            multithreading: true,
            concurrent_jobs: 4,
            language_equals: Vec::new(),
            default_profiles: BTreeMap::new(),
            remove_profile_tags: Vec::new(),
            excluded_tags: Vec::new(),
            excluded_series_types: Vec::new(),
            exclude_specials: false,
            only_monitored: true,
            dont_notify_manual_actions: false,
            search_on_import: true,
            refresh_media_servers: true,
            plex_set_movie_added: false,
            plex_set_episode_added: false,
            post_processing: PostProcessing::default(),
            external_webhook: ExternalWebhook::default(),
            whisper_fallback: WhisperFallback::default(),
            captcha: CaptchaService::None,
            anidb: AnidbIntegration::default(),
            sync: SyncSettings::default(),
            translation: TranslationSettings::default(),
            scores: ScoreTables::default(),
            tools: ToolPaths::default(),
        }
    }
}

/// `3w`, `2d`, `12h` as seconds.
pub fn parse_period(text: &str) -> Option<i64> {
    let text = text.trim();
    let (number, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit())?);
    let number: i64 = number.parse().ok()?;
    let unit = match unit.trim() {
        "w" => 7 * 86_400,
        "d" => 86_400,
        "h" => 3600,
        "m" => 60,
        _ => return None,
    };
    Some(number * unit)
}

impl Section for SubtitleSettings {
    const KEY: &'static str = "subtitles";

    fn validate(&self) -> Result<(), String> {
        for (name, score) in [("episodes", self.minimum_score_episode), ("movies", self.minimum_score_movie)]
        {
            if !(0..=100).contains(&score) {
                return Err(format!("the minimum score for {name} is 0 to 100"));
            }
        }
        if !(0..=30).contains(&self.days_to_upgrade_subs) {
            return Err("subtitles are upgraded for 0 to 30 days after they were downloaded".into());
        }
        if self.folder != SubtitleFolder::Current && self.folder_custom.trim().is_empty() {
            return Err("a subtitle folder other than the media file's needs a folder name".into());
        }
        if self.chmod_enabled && u32::from_str_radix(self.chmod.trim(), 8).is_err() {
            return Err(format!("{} is not an octal permission such as 0640", self.chmod));
        }
        for period in [&self.adaptive_searching_delay, &self.adaptive_searching_delta] {
            if parse_period(period).is_none() {
                return Err(format!("{period} is not a period such as 3w, 2d or 12h"));
            }
        }
        for equal in &self.language_equals {
            if crate::profiles::parse_language_equal(equal).is_none() {
                return Err(format!("{equal} is not a pair of languages such as pt:pb or en@hi:en"));
            }
        }
        for name in &self.mods {
            if crate::mods::Mod::parse(name).is_none() {
                return Err(format!("{name} is not a subtitle modification"));
            }
        }
        if self.concurrent_jobs == 0 || self.concurrent_jobs > 32 {
            return Err("1 to 32 videos can be searched at once".into());
        }
        let threshold = |v: i32| (0..=100).contains(&v);
        if !threshold(self.post_processing.threshold_episode)
            || !threshold(self.post_processing.threshold_movie)
            || !threshold(self.sync.threshold_episode)
            || !threshold(self.sync.threshold_movie)
            || !threshold(self.translation.default_score)
        {
            return Err("thresholds and scores are percentages, 0 to 100".into());
        }
        if self.sync.max_offset_seconds < 1 || self.sync.max_offset_seconds > 3600 {
            return Err("the largest sync offset is 1 to 3600 seconds".into());
        }
        if self.sync.concurrent_syncs == 0 || self.sync.concurrent_syncs > 8 {
            return Err("1 to 8 syncs can run at once".into());
        }
        if self.external_webhook.enabled && url::Url::parse(self.external_webhook.url.trim()).is_err() {
            return Err(
                "the external webhook needs an address such as http://autopulse:2875/triggers/bazarr".into(),
            );
        }
        if Some(&self.translation.fallback_source_language).filter(|l| !l.is_empty()).is_some()
            && crate::language::Language::from_code2(&self.translation.fallback_source_language).is_none()
        {
            return Err("the fallback source language is a two-letter code".into());
        }
        self.scores.validate()
    }
}

/// The secret part of the settings. Never given out: the API says which are set.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleSecrets {
    pub gemini_keys: Vec<String>,
    pub openai_api_key: String,
    pub lingarr_token: String,
    pub anti_captcha_key: String,
    pub death_by_captcha_username: String,
    pub death_by_captcha_password: String,
    pub captchaai_key: String,
    pub external_webhook_password: String,
}

impl Section for SubtitleSecrets {
    const KEY: &'static str = "subtitleSecrets";
}

/// The secrets as the API shows them: which are set, never what they are.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleSecretsView {
    pub gemini_keys: usize,
    pub openai_api_key: bool,
    pub lingarr_token: bool,
    pub anti_captcha_key: bool,
    pub death_by_captcha_username: String,
    pub death_by_captcha_password: bool,
    pub captchaai_key: bool,
    pub external_webhook_password: bool,
}

impl From<&SubtitleSecrets> for SubtitleSecretsView {
    fn from(s: &SubtitleSecrets) -> Self {
        Self {
            gemini_keys: s.gemini_keys.iter().filter(|k| !k.is_empty()).count(),
            openai_api_key: !s.openai_api_key.is_empty(),
            lingarr_token: !s.lingarr_token.is_empty(),
            anti_captcha_key: !s.anti_captcha_key.is_empty(),
            death_by_captcha_username: s.death_by_captcha_username.clone(),
            death_by_captcha_password: !s.death_by_captcha_password.is_empty(),
            captchaai_key: !s.captchaai_key.is_empty(),
            external_webhook_password: !s.external_webhook_password.is_empty(),
        }
    }
}

/// A change to the secrets: a field left out keeps what is saved, an empty one clears it.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct SubtitleSecretsChange {
    pub gemini_keys: Option<Vec<String>>,
    pub openai_api_key: Option<String>,
    pub lingarr_token: Option<String>,
    pub anti_captcha_key: Option<String>,
    pub death_by_captcha_username: Option<String>,
    pub death_by_captcha_password: Option<String>,
    pub captchaai_key: Option<String>,
    pub external_webhook_password: Option<String>,
}

impl SubtitleSecretsChange {
    pub fn apply(self, mut secrets: SubtitleSecrets) -> SubtitleSecrets {
        if let Some(v) = self.gemini_keys {
            secrets.gemini_keys =
                v.into_iter().map(|k| k.trim().to_string()).filter(|k| !k.is_empty()).collect();
        }
        let set = |slot: &mut String, value: Option<String>| {
            if let Some(v) = value {
                *slot = v.trim().to_string();
            }
        };
        set(&mut secrets.openai_api_key, self.openai_api_key);
        set(&mut secrets.lingarr_token, self.lingarr_token);
        set(&mut secrets.anti_captcha_key, self.anti_captcha_key);
        set(&mut secrets.death_by_captcha_username, self.death_by_captcha_username);
        set(&mut secrets.death_by_captcha_password, self.death_by_captcha_password);
        set(&mut secrets.captchaai_key, self.captchaai_key);
        set(&mut secrets.external_webhook_password, self.external_webhook_password);
        secrets
    }
}

/// How the providers are set up: which are on, in what order, with what settings.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderSettings {
    pub providers: BTreeMap<String, ProviderConfig>,
}

impl Section for ProviderSettings {
    const KEY: &'static str = "subtitleProviders";
}

/// One provider's setup.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ProviderConfig {
    pub enabled: bool,
    /// Lower comes first: when two subtitles score the same, the one from the provider with
    /// the lower priority wins.
    pub priority: i32,
    /// The provider's own settings by key, as its fields say.
    pub values: serde_json::Map<String, serde_json::Value>,
}
