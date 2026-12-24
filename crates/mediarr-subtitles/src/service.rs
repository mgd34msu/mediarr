//! The subtitles service: profiles, provider settings, and the lists (wanted, history,
//! blacklist). Finding, writing and changing subtitles is in [`crate::engine`].

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::{Arc, Mutex, Weak};
use std::time::{Duration, Instant};

use chrono::{Duration as ChronoDuration, Utc};
use mediarr_core::Core;
use mediarr_core::commands::{Priority, Status, Trigger};
use mediarr_core::entity::item;
use mediarr_core::events::Action;
use mediarr_core::paging::{Page, Paging};
use mediarr_db::sea_orm::sea_query::{Expr, OnConflict};
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, Set,
};
use serde_json::{Map, Value};
use tokio::sync::{OwnedMutexGuard, OwnedSemaphorePermit, Semaphore};

use crate::entity::{blacklist, file, history, profile, title_profile, wanted};
use crate::error::{Error, Result};
use crate::language::{Language, SubLang};
use crate::media::{LibraryFiles, MediaFiles, MediaKind, SubtitleMedia};
use crate::model::*;
use crate::pool::{FORCED_OFF, Pool};
use crate::profiles::{
    ProfileType, SubtitleProfile, SubtitleProfileGroup, SubtitleProfileInput, SubtitleProfileItem,
};
use crate::providers::{self, FieldKind, Found, Tools};
use crate::settings::{ProviderConfig, ProviderSettings, SubtitleSecrets, SubtitleSettings};

/// Event resources.
pub const PROFILE_RESOURCE: &str = "subtitleProfile";
pub const SUBTITLE_RESOURCE: &str = "subtitle";
pub const WANTED_RESOURCE: &str = "subtitleWanted";
pub const HISTORY_RESOURCE: &str = "subtitleHistory";
pub const BLACKLIST_RESOURCE: &str = "subtitleBlacklist";
pub const PROVIDER_RESOURCE: &str = "subtitleProvider";

/// A manual search's find, kept for an hour so that it can be downloaded.
#[derive(Debug, Clone)]
pub(crate) struct Kept {
    pub at: Instant,
    pub media_file_id: i64,
    pub found: Found,
    pub score: i32,
}

pub(crate) struct Inner {
    pub core: Core,
    pub files: Arc<dyn MediaFiles>,
    pub pool: Pool,
    pub kept: Mutex<HashMap<String, Kept>>,
    /// "Media files searched at once".
    pub jobs: Arc<Slots>,
    /// The media files that are being searched for: each by one search at a time, so that a
    /// second one sees what the first has downloaded.
    pub searched: OneEach,
    /// "Syncs at once".
    pub syncs: Arc<Slots>,
    /// The media files that came or changed and are being looked at: as many as are searched.
    pub probes: Arc<Slots>,
    pub anidb: tokio::sync::Mutex<crate::anidb::Cache>,
}

/// Lets one at a time work on each media file.
#[derive(Debug, Default)]
pub(crate) struct OneEach(Mutex<HashMap<i64, Weak<tokio::sync::Mutex<()>>>>);

impl OneEach {
    /// Waits until nobody else works on this media file, and keeps others from it until the
    /// answer is dropped.
    pub(crate) async fn take(&self, id: i64) -> OwnedMutexGuard<()> {
        let one = {
            let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
            all.retain(|_, one| one.strong_count() > 0);
            let one = all.get(&id).and_then(Weak::upgrade).unwrap_or_default();
            all.insert(id, Arc::downgrade(&one));
            one
        };
        one.lock_owned().await
    }
}

/// So many places for work that only so many may do at once. Their number is a setting, which
/// can change while Mediarr runs.
#[derive(Debug)]
pub(crate) struct Slots {
    free: Arc<Semaphore>,
    size: Mutex<SlotCount>,
}

#[derive(Debug)]
struct SlotCount {
    places: usize,
    /// Places in use that are no more: each goes when it is given back.
    too_many: usize,
}

/// A place taken in [`Slots`], until it is dropped.
#[derive(Debug)]
pub(crate) struct Slot {
    permit: Option<OwnedSemaphorePermit>,
    slots: Arc<Slots>,
}

impl Drop for Slot {
    fn drop(&mut self) {
        let mut size = self.slots.size.lock().unwrap_or_else(|e| e.into_inner());
        if size.too_many > 0
            && let Some(permit) = self.permit.take()
        {
            size.too_many -= 1;
            permit.forget();
        }
    }
}

impl Slots {
    fn new(places: u32) -> Arc<Self> {
        let places = places.max(1) as usize;
        Arc::new(Self {
            free: Arc::new(Semaphore::new(places)),
            size: Mutex::new(SlotCount { places, too_many: 0 }),
        })
    }

    pub(crate) fn resize(&self, places: u32) {
        let places = places.max(1) as usize;
        let mut size = self.size.lock().unwrap_or_else(|e| e.into_inner());
        if places > size.places {
            let more = places - size.places;
            let stay = more.min(size.too_many);
            size.too_many -= stay;
            self.free.add_permits(more - stay);
        } else {
            let fewer = size.places - places;
            size.too_many += fewer - self.free.forget_permits(fewer);
        }
        size.places = places;
    }

    /// Waits for a place, of as many as the setting says now.
    pub(crate) async fn take(self: &Arc<Self>, places: u32) -> Slot {
        self.resize(places);
        // The semaphore is never closed, so there always is a permit in the end.
        let permit = self.free.clone().acquire_owned().await.ok();
        Slot { permit, slots: self.clone() }
    }
}

/// What Plex names the film or episode it plays by.
struct Played {
    movie: bool,
    imdb: Option<String>,
    tmdb: Option<i64>,
    tvdb: Option<i64>,
    season: Option<i32>,
    episode: Option<i32>,
}

/// The subtitles of the library.
#[derive(Clone)]
pub struct Subtitles {
    pub(crate) inner: Arc<Inner>,
}

impl std::fmt::Debug for Subtitles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Subtitles").finish_non_exhaustive()
    }
}

fn json_strings(value: &Value) -> Vec<String> {
    value
        .as_array()
        .map(|a| a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect())
        .unwrap_or_default()
}

/// Whether two settings can differ in which subtitles media files have or are missing.
fn changes_missing(a: &SubtitleSettings, b: &SubtitleSettings) -> bool {
    a.default_profiles != b.default_profiles
        || a.remove_profile_tags != b.remove_profile_tags
        || a.excluded_tags != b.excluded_tags
        || a.excluded_series_types != b.excluded_series_types
        || a.exclude_specials != b.exclude_specials
        || a.language_equals != b.language_equals
        || a.enable_strm_support != b.enable_strm_support
        || a.single_language != b.single_language
        || a.folder != b.folder
        || a.folder_custom != b.folder_custom
        || a.use_embedded_subs != b.use_embedded_subs
        || a.embedded_subs_show_desired != b.embedded_subs_show_desired
        || a.ignore_pgs_subs != b.ignore_pgs_subs
        || a.ignore_vobsub_subs != b.ignore_vobsub_subs
        || a.ignore_ass_subs != b.ignore_ass_subs
        || a.embedded_parser != b.embedded_parser
        || a.parse_embedded_audio_track != b.parse_embedded_audio_track
        || a.default_und_audio_lang != b.default_und_audio_lang
        || a.default_und_embedded_subtitles_lang != b.default_und_embedded_subtitles_lang
        || a.tools != b.tools
}

pub(crate) fn language_name(key: &str) -> String {
    SubLang::parse_key(key).map(|l| l.label()).unwrap_or_else(|| key.to_string())
}

impl Subtitles {
    pub fn new(core: &Core) -> Self {
        let library = LibraryFiles::new(core.clone());
        let settings: SubtitleSettings = core.settings().get();
        Self {
            inner: Arc::new(Inner {
                core: core.clone(),
                files: Arc::new(library),
                pool: Pool::new(core.db().clone(), core.fs().clone(), core.http().clone()),
                kept: Mutex::default(),
                jobs: Slots::new(settings.concurrent_jobs),
                searched: OneEach::default(),
                syncs: Slots::new(settings.sync.concurrent_syncs),
                probes: Slots::new(settings.concurrent_jobs),
                anidb: tokio::sync::Mutex::default(),
            }),
        }
    }

    pub(crate) fn core(&self) -> &Core {
        &self.inner.core
    }

    pub(crate) fn db(&self) -> &mediarr_db::Db {
        self.inner.core.db()
    }

    pub fn settings(&self) -> SubtitleSettings {
        self.inner.core.settings().get()
    }

    pub fn secrets(&self) -> SubtitleSecrets {
        self.inner.core.settings().get()
    }

    pub fn provider_settings(&self) -> ProviderSettings {
        self.inner.core.settings().get()
    }

    pub fn safe_mode(&self) -> bool {
        self.inner.core.fs().safe_mode()
    }

    pub(crate) fn publish<T: serde::Serialize>(
        &self,
        resource: &str,
        action: Action,
        id: Option<i64>,
        body: &T,
    ) {
        self.inner.core.events().publish(resource, action, id, body);
    }

    /// Where the media programs are.
    pub async fn tools(&self) -> Tools {
        let settings = self.settings();
        let fs = self.inner.core.fs();
        Tools {
            ffprobe: crate::embedded::find_program(fs, &settings.tools.ffprobe, "ffprobe").await,
            ffmpeg: crate::embedded::find_program(fs, &settings.tools.ffmpeg, "ffmpeg").await,
            mediainfo: crate::embedded::find_program(fs, &settings.tools.mediainfo, "mediainfo").await,
        }
    }

    // ----- settings ---------------------------------------------------------------------------

    pub async fn save_settings(&self, settings: SubtitleSettings) -> Result<SubtitleSettings> {
        self.inner.core.events().allow_change()?;
        self.inner.core.settings().set(&settings).await?;
        Ok(settings)
    }

    /// Follows a change of the settings, whoever saved them: the general settings endpoint does
    /// not come by here.
    pub(crate) async fn settings_changed(&self, before: &SubtitleSettings, now: &SubtitleSettings) {
        // Whoever waits for a place gets one at once when there are more now.
        self.inner.jobs.resize(now.concurrent_jobs);
        self.inner.syncs.resize(now.sync.concurrent_syncs);
        self.inner.probes.resize(now.concurrent_jobs);
        if changes_missing(before, now) {
            self.queue_index().await;
        }
    }

    /// Has the whole library looked at again, as what is missing may have changed. One run that
    /// is still waiting is enough; one that is running has read some files already.
    pub(crate) async fn queue_index(&self) {
        let commands = self.inner.core.commands();
        let waiting = commands.list(0).await.is_ok_and(|list| {
            list.iter().any(|c| c.name == crate::tasks::INDEX && c.status == Status::Queued)
        });
        if waiting {
            return;
        }
        // A body of its own: a command equal to the running one would be taken for that one.
        let body = serde_json::json!({ "changed": Utc::now().timestamp_micros() });
        if let Err(error) = commands.push(crate::tasks::INDEX, body, Priority::Normal, Trigger::System).await
        {
            tracing::warn!(%error, "subtitle index not queued");
        }
    }

    pub fn secrets_view(&self) -> crate::settings::SubtitleSecretsView {
        crate::settings::SubtitleSecretsView::from(&self.secrets())
    }

    pub async fn save_secrets(
        &self,
        change: crate::settings::SubtitleSecretsChange,
    ) -> Result<crate::settings::SubtitleSecretsView> {
        self.inner.core.events().allow_change()?;
        let secrets = change.apply(self.secrets());
        self.inner.core.settings().set(&secrets).await?;
        Ok(crate::settings::SubtitleSecretsView::from(&secrets))
    }

    /// The modifications that can be made to subtitles.
    pub fn mod_infos(&self) -> Vec<crate::mods::SubtitleModInfo> {
        crate::mods::ModId::ALL.iter().map(|m| m.info()).collect()
    }

    /// Calls the external webhook's address with the settings given.
    pub async fn test_webhook(&self, settings: Option<SubtitleSettings>) -> SubtitleTestResult {
        let settings = settings.unwrap_or_else(|| self.settings());
        match crate::output::test_webhook(self.inner.core.http(), &settings, &self.secrets()).await {
            Ok(message) => SubtitleTestResult { ok: true, message },
            Err(message) => SubtitleTestResult { ok: false, message },
        }
    }

    /// An autopulse configuration for the first Plex server, from the template autopulse
    /// serves at the external webhook's address.
    pub async fn autopulse_config(&self) -> Result<crate::output::AutopulseConfig> {
        let servers = self
            .inner
            .core
            .service::<mediarr_mediaservers::MediaServers>()
            .ok_or_else(|| Error::Unavailable("the media server service is not running".into()))?;
        let plex = servers.plex_target().await.map_err(|error| Error::Invalid(error.to_string()))?;
        let kinds: HashMap<String, MediaKind> =
            LibraryFiles::new(self.inner.core.clone()).media_types().into_iter().collect();
        let mut movie_roots = Vec::new();
        let mut series_roots = Vec::new();
        for folder in self.inner.core.root_folders().list(None).await? {
            match kinds.get(&folder.media_type) {
                Some(MediaKind::Movie) => movie_roots.push(folder.path),
                Some(MediaKind::Episode) => series_roots.push(folder.path),
                None => {}
            }
        }
        crate::output::autopulse_config(
            self.inner.core.http(),
            &self.settings(),
            &self.secrets(),
            crate::output::AutopulsePlex {
                name: &plex.name,
                url: &plex.url,
                movie_paths: &plex.movie_paths,
                series_paths: &plex.series_paths,
            },
            &movie_roots,
            &series_roots,
        )
        .await
        .map_err(Error::Invalid)
    }

    /// Translates a line with the translator the settings given name.
    pub async fn test_translation(&self, settings: Option<SubtitleSettings>) -> SubtitleTestResult {
        let settings = settings.unwrap_or_else(|| self.settings());
        match crate::translate::test(self.inner.core.http(), &settings.translation, &self.secrets()).await {
            Ok(message) => SubtitleTestResult { ok: true, message },
            Err(message) => SubtitleTestResult { ok: false, message },
        }
    }

    /// Asks the lapse of the settings given (or the saved ones) for its version.
    pub async fn test_lapse(&self, settings: Option<SubtitleSettings>) -> SubtitleTestResult {
        let settings = settings.unwrap_or_else(|| self.settings());
        match crate::sync::lapse_version(self.inner.core.fs(), self.inner.core.http(), &settings.sync).await {
            Ok(version) => SubtitleTestResult { ok: true, message: format!("lapse {version}") },
            Err(message) => SubtitleTestResult { ok: false, message },
        }
    }

    // ----- Plex playback ---------------------------------------------------------------------------

    /// A Plex webhook: when playback of an episode or a film starts, its missing subtitles are
    /// searched for (Bazarr's "search on playback"). The item is found by the IMDb, TMDb and
    /// TVDB ids Plex gives in its `Guid` list.
    pub async fn plex_webhook(&self, payload: &Value) -> Result<SubtitlePlexWebhookResult> {
        let skip = |message: &str| {
            Ok(SubtitlePlexWebhookResult { handled: false, message: message.to_string(), queued: Vec::new() })
        };
        let event = payload.get("event").and_then(Value::as_str).unwrap_or_default();
        if !matches!(event, "media.play" | "playback.started") {
            return skip("Unhandled event");
        }
        let Some(metadata) = payload.get("Metadata") else {
            return Err(Error::invalid("No Metadata found in the webhook"));
        };
        let media_type = metadata.get("type").and_then(Value::as_str).unwrap_or_default();
        if !matches!(media_type, "episode" | "movie") {
            return skip("Only episodes and films are searched");
        }
        let mut ids: Vec<(String, String)> = Vec::new();
        for guid in metadata.get("Guid").and_then(Value::as_array).map(Vec::as_slice).unwrap_or_default() {
            if let Some((scheme, id)) =
                guid.get("id").and_then(Value::as_str).and_then(|g| g.split_once("://"))
            {
                ids.push((scheme.to_string(), id.to_string()));
            }
        }
        if ids.is_empty() {
            return skip("No GUID found");
        }
        let id_of = |scheme: &str| ids.iter().find(|(s, _)| s == scheme).map(|(_, id)| id.clone());
        let (imdb, tmdb, tvdb) = (
            id_of("imdb"),
            id_of("tmdb").and_then(|t| t.parse::<i64>().ok()),
            id_of("tvdb").and_then(|t| t.parse::<i64>().ok()),
        );
        let played = Played {
            movie: media_type == "movie",
            imdb,
            tmdb,
            tvdb,
            season: metadata.get("parentIndex").and_then(Value::as_i64).map(|n| n as i32),
            episode: metadata.get("index").and_then(Value::as_i64).map(|n| n as i32),
        };
        let matched = self.played_files(&played).await?;
        if matched.is_empty() {
            return Err(Error::not_found("the played item in the library"));
        }
        for id in &matched {
            let body = serde_json::json!({ "mediaFileId": id, "onImport": false });
            self.inner
                .core
                .commands()
                .push(crate::tasks::SEARCH_FILE, body, Priority::High, Trigger::System)
                .await
                .map_err(|e| Error::Internal(e.to_string()))?;
        }
        Ok(SubtitlePlexWebhookResult {
            handled: true,
            message: format!("Searching subtitles for {} file(s)", matched.len()),
            queued: matched,
        })
    }

    /// The media files of what Plex is playing. They are found by its ids in the database:
    /// reading the whole library for each play takes minutes with a large one.
    async fn played_files(&self, played: &Played) -> Result<Vec<i64>> {
        let core = &self.inner.core;
        let library = core.library();
        let kind = if played.movie { MediaKind::Movie } else { MediaKind::Episode };
        let media_types: Vec<String> = LibraryFiles::new(core.clone())
            .media_types()
            .into_iter()
            .filter(|(_, k)| *k == kind)
            .map(|(media_type, _)| media_type)
            .collect();
        // The titles, with the episodes that were played. A film is the whole title.
        let mut titles: BTreeMap<i64, BTreeSet<i64>> = BTreeMap::new();
        if played.movie {
            let links = [("imdb", played.imdb.clone()), ("tmdb", played.tmdb.map(|n| n.to_string()))];
            for media_type in &media_types {
                for (source, value) in &links {
                    if let Some(value) = value
                        && let Some(title) = library.find_by_link(media_type, source, value).await?
                    {
                        titles.entry(title).or_default();
                    }
                }
            }
        } else {
            // By the episode's own ids.
            let keys: Vec<String> = [("tvdb", played.tvdb), ("tmdb", played.tmdb)]
                .into_iter()
                .filter_map(|(source, id)| Some(mediarr_core::text::id_key(&format!("{source}:{}", id?))))
                .collect();
            if !keys.is_empty() {
                for row in item::Entity::find()
                    .filter(item::Column::Kind.eq("episode"))
                    .filter(item::Column::ForeignKey.is_in(keys))
                    .all(self.db().conn())
                    .await?
                {
                    titles.entry(row.title_id).or_default().insert(row.id);
                }
            }
            // By the series' IMDb id, with the season and the episode's number in it.
            if let (Some(imdb), Some(season), Some(episode)) = (&played.imdb, played.season, played.episode) {
                for media_type in &media_types {
                    let Some(title) = library.find_by_link(media_type, "imdb", imdb).await? else { continue };
                    let seasons: Vec<i64> = item::Entity::find()
                        .filter(item::Column::TitleId.eq(title))
                        .filter(item::Column::Kind.eq("season"))
                        .filter(item::Column::Number.eq(season))
                        .all(self.db().conn())
                        .await?
                        .into_iter()
                        .map(|row| row.id)
                        .collect();
                    for row in item::Entity::find()
                        .filter(item::Column::ParentId.is_in(seasons))
                        .filter(item::Column::Number.eq(episode))
                        .all(self.db().conn())
                        .await?
                    {
                        titles.entry(title).or_default().insert(row.id);
                    }
                }
            }
        }
        let mut out = Vec::new();
        for (title_id, episodes) in titles {
            for file in core.files().of_title(title_id).await? {
                if (played.movie || file.item_ids.iter().any(|id| episodes.contains(id)))
                    && self.inner.files.file(file.id).await?.is_some_and(|m| m.kind == kind)
                {
                    out.push(file.id);
                }
            }
        }
        Ok(out)
    }

    // ----- languages and profiles -------------------------------------------------------------

    pub fn languages(&self) -> Vec<SubtitleLanguageOption> {
        let mut out: Vec<SubtitleLanguageOption> = Language::all()
            .iter()
            .map(|l| SubtitleLanguageOption { code: l.code2.to_string(), name: l.name.to_string() })
            .collect();
        out.sort_by(|a, b| a.name.cmp(&b.name));
        out
    }

    fn profile_view(row: profile::Model, titles: u64) -> SubtitleProfile {
        let items: Vec<SubtitleProfileItem> = serde_json::from_value(row.items.clone()).unwrap_or_default();
        let groups: Vec<SubtitleProfileGroup> =
            row.groups.clone().and_then(|g| serde_json::from_value(g).ok()).unwrap_or_default();
        SubtitleProfile {
            id: row.id,
            name: row.name,
            profile_type: ProfileType::parse(&row.profile_type),
            items,
            groups,
            cutoff: row.cutoff,
            original_format: row.original_format,
            must_contain: json_strings(&row.must_contain),
            must_not_contain: json_strings(&row.must_not_contain),
            tag: row.tag,
            titles,
        }
    }

    pub async fn profiles(&self) -> Result<Vec<SubtitleProfile>> {
        let rows = profile::Entity::find().order_by_asc(profile::Column::Name).all(self.db().conn()).await?;
        let assigned = title_profile::Entity::find().all(self.db().conn()).await?;
        let mut counts: HashMap<i64, u64> = HashMap::new();
        for a in assigned {
            if let Some(p) = a.profile_id {
                *counts.entry(p).or_default() += 1;
            }
        }
        Ok(rows
            .into_iter()
            .map(|r| {
                let n = counts.get(&r.id).copied().unwrap_or(0);
                Self::profile_view(r, n)
            })
            .collect())
    }

    pub async fn profile(&self, id: i64) -> Result<SubtitleProfile> {
        let row = profile::Entity::find_by_id(id)
            .one(self.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("subtitle profile {id}")))?;
        let titles = title_profile::Entity::find()
            .filter(title_profile::Column::ProfileId.eq(id))
            .count(self.db().conn())
            .await?;
        Ok(Self::profile_view(row, titles))
    }

    fn normalized(input: &SubtitleProfileInput) -> SubtitleProfileInput {
        let mut input = input.clone();
        input.name = input.name.trim().to_string();
        input.must_contain.retain(|p| !p.trim().is_empty());
        input.must_not_contain.retain(|p| !p.trim().is_empty());
        input.tag = input.tag.map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty());
        if input.profile_type == ProfileType::Enhanced {
            input.items = input.groups.iter().flat_map(|g| g.items.clone()).collect();
        } else {
            input.groups.clear();
        }
        input
    }

    async fn name_taken(&self, name: &str, except: Option<i64>) -> Result<bool> {
        let key = name.to_lowercase();
        Ok(profile::Entity::find()
            .all(self.db().conn())
            .await?
            .iter()
            .any(|p| p.name.to_lowercase() == key && Some(p.id) != except))
    }

    pub async fn create_profile(&self, input: SubtitleProfileInput) -> Result<SubtitleProfile> {
        self.inner.core.events().allow_change()?;
        let input = Self::normalized(&input);
        input.check().map_err(Error::Invalid)?;
        if self.name_taken(&input.name, None).await? {
            return Err(Error::Conflict(format!("a subtitle profile is already named {}", input.name)));
        }
        let now = mediarr_db::now();
        let row = profile::ActiveModel {
            name: Set(input.name.clone()),
            profile_type: Set(input.profile_type.as_str().into()),
            items: Set(serde_json::to_value(&input.items).unwrap_or_default()),
            groups: Set((input.profile_type == ProfileType::Enhanced)
                .then(|| serde_json::to_value(&input.groups).unwrap_or_default())),
            cutoff: Set(input.cutoff),
            original_format: Set(input.original_format),
            must_contain: Set(serde_json::to_value(&input.must_contain).unwrap_or_default()),
            must_not_contain: Set(serde_json::to_value(&input.must_not_contain).unwrap_or_default()),
            tag: Set(input.tag.clone()),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(self.db().conn())
        .await?;
        let view = Self::profile_view(row, 0);
        self.publish(PROFILE_RESOURCE, Action::Created, Some(view.id), &view);
        // Titles can get it at once, by their tag.
        if view.tag.is_some() && self.settings().default_profiles.values().any(|d| d.enabled && d.by_tag) {
            self.queue_index().await;
        }
        Ok(view)
    }

    pub async fn update_profile(&self, id: i64, input: SubtitleProfileInput) -> Result<SubtitleProfile> {
        self.inner.core.events().allow_change()?;
        let input = Self::normalized(&input);
        input.check().map_err(Error::Invalid)?;
        let row = profile::Entity::find_by_id(id)
            .one(self.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("subtitle profile {id}")))?;
        if self.name_taken(&input.name, Some(id)).await? {
            return Err(Error::Conflict(format!("a subtitle profile is already named {}", input.name)));
        }
        let mut active: profile::ActiveModel = row.into();
        active.name = Set(input.name.clone());
        active.profile_type = Set(input.profile_type.as_str().into());
        active.items = Set(serde_json::to_value(&input.items).unwrap_or_default());
        active.groups = Set((input.profile_type == ProfileType::Enhanced)
            .then(|| serde_json::to_value(&input.groups).unwrap_or_default()));
        active.cutoff = Set(input.cutoff);
        active.original_format = Set(input.original_format);
        active.must_contain = Set(serde_json::to_value(&input.must_contain).unwrap_or_default());
        active.must_not_contain = Set(serde_json::to_value(&input.must_not_contain).unwrap_or_default());
        active.tag = Set(input.tag.clone());
        active.updated_at = Set(mediarr_db::now());
        active.update(self.db().conn()).await?;
        let view = self.profile(id).await?;
        self.publish(PROFILE_RESOURCE, Action::Updated, Some(id), &view);
        // What is missing changed for its titles, and tags can give it to others.
        self.queue_index().await;
        Ok(view)
    }

    pub async fn delete_profile(&self, id: i64) -> Result<()> {
        self.inner.core.events().allow_change()?;
        self.profile(id).await?;
        let settings = self.settings();
        if settings.default_profiles.values().any(|d| d.profile_id == Some(id)) {
            return Err(Error::Conflict(
                "the profile is a media type's default; choose another default first".into(),
            ));
        }
        self.db()
            .write(|txn| async move {
                // Its titles are left with no profile: going back to the default would have
                // them searched for languages nobody chose for them.
                title_profile::Entity::update_many()
                    .col_expr(title_profile::Column::ProfileId, Expr::value(None::<i64>))
                    .filter(title_profile::Column::ProfileId.eq(id))
                    .exec(&*txn)
                    .await?;
                profile::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.inner.core.events().deleted(PROFILE_RESOURCE, id);
        self.queue_index().await;
        Ok(())
    }

    /// The profile a title uses, and whether it comes from the default.
    pub async fn profile_of(&self, media: &SubtitleMedia) -> Result<(Option<SubtitleProfile>, bool)> {
        if let Some(row) = title_profile::Entity::find_by_id(media.title_id).one(self.db().conn()).await? {
            return Ok((
                match row.profile_id {
                    Some(id) => self.profile(id).await.ok(),
                    None => None,
                },
                false,
            ));
        }
        let settings = self.settings();
        let Some(default) = settings.default_profiles.get(&media.media_type).filter(|d| d.enabled) else {
            return Ok((None, true));
        };
        if default.by_tag {
            let profiles = self.profiles().await?;
            let tags: Vec<String> = media.tags.iter().map(|t| t.to_lowercase()).collect();
            if let Some(found) =
                profiles.into_iter().find(|p| p.tag.as_ref().is_some_and(|t| tags.contains(t)))
            {
                let tag = found.tag.clone().unwrap_or_default();
                if settings.remove_profile_tags.iter().any(|t| t.trim().eq_ignore_ascii_case(&tag)) {
                    // The tag did its work: the profile becomes the title's own, and the tag
                    // goes, as Bazarr does with Sonarr's and Radarr's tags.
                    self.keep_tagged_profile(media.title_id, found.id, &tag).await?;
                    return Ok((Some(found), false));
                }
                return Ok((Some(found), true));
            }
        }
        Ok((
            match default.profile_id {
                Some(id) => self.profile(id).await.ok(),
                None => None,
            },
            true,
        ))
    }

    async fn keep_tagged_profile(&self, title_id: i64, profile_id: i64, tag: &str) -> Result<()> {
        self.inner.core.events().allow_change()?;
        let kept = title_profile::ActiveModel { title_id: Set(title_id), profile_id: Set(Some(profile_id)) }
            .insert(self.db().conn())
            .await;
        // Two files of one title can be looked at at the same moment: the other one was first.
        if let Err(error) = kept
            && title_profile::Entity::find_by_id(title_id).one(self.db().conn()).await?.is_none()
        {
            return Err(error.into());
        }
        let core = &self.inner.core;
        if let Some(found) = core.tags().find_by_label(tag).await? {
            let detail = core.library().get_title(title_id).await?;
            let kept: Vec<i64> = detail.title.tags.iter().copied().filter(|t| *t != found.id).collect();
            if kept.len() != detail.title.tags.len() {
                core.library().set_tags(title_id, &kept).await?;
            }
        }
        Ok(())
    }

    pub async fn set_title_profile(
        &self,
        title_id: i64,
        input: SubtitleTitleProfileInput,
    ) -> Result<SubtitleTitleOverview> {
        self.inner.core.events().allow_change()?;
        if let Some(id) = input.profile_id.filter(|_| !input.use_default) {
            self.profile(id).await?;
        }
        title_profile::Entity::delete_by_id(title_id).exec(self.db().conn()).await?;
        if !input.use_default {
            title_profile::ActiveModel { title_id: Set(title_id), profile_id: Set(input.profile_id) }
                .insert(self.db().conn())
                .await?;
        }
        self.index_title_soon(title_id).await;
        self.title_overview(title_id).await
    }

    /// The titles whose profile was chosen, with `None` for those that are to have none.
    pub async fn chosen_profiles(&self) -> Result<HashMap<i64, Option<i64>>> {
        let rows = title_profile::Entity::find().all(self.db().conn()).await?;
        Ok(rows.into_iter().map(|row| (row.title_id, row.profile_id)).collect())
    }

    /// Chooses the profiles of many titles at once, such as those they had in another program,
    /// in place of what was chosen for them before.
    pub async fn choose_profiles(&self, chosen: &BTreeMap<i64, Option<i64>>) -> Result<()> {
        self.inner.core.events().allow_change()?;
        let rows: Vec<title_profile::ActiveModel> = chosen
            .iter()
            .map(|(title, profile)| title_profile::ActiveModel {
                title_id: Set(*title),
                profile_id: Set(*profile),
            })
            .collect();
        for rows in rows.chunks(500) {
            title_profile::Entity::insert_many(rows.to_vec())
                .on_conflict(
                    OnConflict::column(title_profile::Column::TitleId)
                        .update_column(title_profile::Column::ProfileId)
                        .to_owned(),
                )
                .exec_without_returning(self.db().conn())
                .await?;
        }
        self.queue_index().await;
        Ok(())
    }

    /// Has a title's files looked at, and waits a moment for it. Each file not read yet takes a
    /// run of ffprobe, minutes for a long series, so it is a command: when it takes longer the
    /// request is answered with what is known, and the page hears of the rest as it is found.
    async fn index_title_soon(&self, title_id: i64) {
        let commands = self.inner.core.commands();
        // A body of its own: one still running for the title has read some files already.
        let body = serde_json::json!({ "titleId": title_id, "changed": Utc::now().timestamp_micros() });
        match commands.push(crate::tasks::INDEX_TITLE, body, Priority::High, Trigger::Manual).await {
            Ok(command) => drop(commands.wait(command.id, Duration::from_secs(5)).await),
            Err(error) => tracing::warn!(title_id, %error, "subtitle index of a title not queued"),
        }
    }

    // ----- providers --------------------------------------------------------------------------

    fn masked(
        fields: &[providers::SubtitleProviderField],
        values: &Map<String, Value>,
    ) -> Map<String, Value> {
        let mut out = Map::new();
        for field in fields {
            let value = values.get(&field.key).cloned().unwrap_or_else(|| field.default.clone());
            let value = if field.kind == FieldKind::Password {
                Value::Bool(value.as_str().is_some_and(|s| !s.is_empty()))
            } else {
                value
            };
            out.insert(field.key.clone(), value);
        }
        out
    }

    pub fn providers(&self) -> Vec<SubtitleProviderView> {
        let config = self.provider_settings();
        let mut out: Vec<SubtitleProviderView> = providers::all()
            .iter()
            .map(|p| {
                let info = p.info();
                let saved = config.providers.get(info.key);
                SubtitleProviderView {
                    key: info.key.into(),
                    name: info.name.into(),
                    description: info.description.into(),
                    message: info.message.into(),
                    url: info.url.into(),
                    enabled: saved.is_some_and(|s| s.enabled),
                    priority: saved.map(|s| s.priority).unwrap_or(0),
                    values: Self::masked(&info.fields, saved.map(|s| &s.values).unwrap_or(&Map::new())),
                    languages: info.languages.iter().map(|l| l.to_string()).collect(),
                    movies: info.kinds.contains(&MediaKind::Movie),
                    episodes: info.kinds.contains(&MediaKind::Episode),
                    hashes: info.hashes.iter().map(|h| h.to_string()).collect(),
                    retired: FORCED_OFF.contains(&info.key),
                    integration: info.integration.map(str::to_string),
                    fields: info.fields,
                }
            })
            .collect();
        out.sort_by(|a, b| b.enabled.cmp(&a.enabled).then(a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        out
    }

    /// Merges what was given over what is saved: passwords left out or empty stay, and a
    /// null one is removed.
    fn merged(&self, key: &str, input: &SubtitleProviderInput) -> Result<ProviderConfig> {
        let provider =
            providers::by_key(key).ok_or_else(|| Error::not_found(format!("subtitle provider {key}")))?;
        let info = provider.info();
        let saved = self.provider_settings().providers.get(key).cloned().unwrap_or_default();
        let mut values = Map::new();
        for field in &info.fields {
            let given = input.values.get(&field.key).cloned();
            let value = match (field.kind, given) {
                (FieldKind::Password, Some(Value::String(s))) if !s.is_empty() => Value::String(s),
                (FieldKind::Password, Some(Value::Null)) => field.default.clone(),
                (FieldKind::Password, _) => {
                    saved.values.get(&field.key).cloned().unwrap_or_else(|| field.default.clone())
                }
                (FieldKind::Switch, Some(v @ Value::Bool(_))) => v,
                (FieldKind::Number, Some(v @ Value::Number(_))) => v,
                (FieldKind::Number, Some(Value::String(s))) => s
                    .trim()
                    .parse::<f64>()
                    .map(|n| serde_json::json!(n))
                    .map_err(|_| Error::invalid(format!("{} is a number", field.label)))?,
                (FieldKind::Chips, Some(v @ Value::Array(_))) => v,
                (FieldKind::Select, Some(Value::String(s))) => {
                    if !field.options.iter().any(|(v, _)| *v == s) {
                        return Err(Error::invalid(format!("{s} is not a choice of {}", field.label)));
                    }
                    Value::String(s)
                }
                (FieldKind::Text, Some(Value::String(s))) => Value::String(s.trim().to_string()),
                (_, Some(Value::Null) | None) => {
                    saved.values.get(&field.key).cloned().unwrap_or_else(|| field.default.clone())
                }
                (_, Some(_)) => {
                    return Err(Error::invalid(format!("{} has a value of the wrong kind", field.label)));
                }
            };
            values.insert(field.key.clone(), value);
        }
        if input.enabled {
            for required in info.required {
                if values.get(*required).and_then(Value::as_str).is_none_or(|v| v.trim().is_empty()) {
                    let label = info
                        .fields
                        .iter()
                        .find(|f| f.key == *required)
                        .map(|f| f.label.clone())
                        .unwrap_or_default();
                    return Err(Error::invalid(format!("{} needs {label}", info.name)));
                }
            }
        }
        Ok(ProviderConfig { enabled: input.enabled, priority: input.priority, values })
    }

    pub async fn save_provider(
        &self,
        key: &str,
        input: SubtitleProviderInput,
    ) -> Result<SubtitleProviderView> {
        self.inner.core.events().allow_change()?;
        let config = self.merged(key, &input)?;
        let mut all = self.provider_settings();
        all.providers.insert(key.to_string(), config);
        self.inner.core.settings().set(&all).await?;
        self.inner.pool.reset_context(key);
        let view =
            self.providers().into_iter().find(|p| p.key == key).ok_or_else(|| Error::not_found(key))?;
        self.publish(PROVIDER_RESOURCE, Action::Updated, None, &view);
        Ok(view)
    }

    /// Tries a provider with the settings given (over the saved ones).
    pub async fn test_provider(&self, key: &str, input: SubtitleProviderInput) -> Result<SubtitleTestResult> {
        let config = self.merged(key, &SubtitleProviderInput { enabled: false, ..input })?;
        let provider =
            providers::by_key(key).ok_or_else(|| Error::not_found(format!("subtitle provider {key}")))?;
        let mut settings = ProviderSettings::default();
        settings.providers.insert(key.to_string(), config);
        let tools = self.tools().await;
        // A context of its own, so that a failed test leaves the saved sign-in alone.
        let pool = Pool::new(self.db().clone(), self.inner.core.fs().clone(), self.inner.core.http().clone());
        let cx = pool.context(provider.as_ref(), &settings, &self.settings(), &self.secrets(), &tools);
        Ok(match provider.test(&cx).await {
            Ok(message) => SubtitleTestResult { ok: true, message },
            Err(error) => SubtitleTestResult { ok: false, message: error.to_string() },
        })
    }

    pub async fn provider_status(&self) -> Result<Vec<crate::pool::SubtitleProviderStatus>> {
        self.inner.pool.status(&self.provider_settings()).await
    }

    pub async fn reset_throttle(&self, key: Option<&str>) -> Result<()> {
        self.inner.pool.reset(key).await?;
        if let Some(key) = key {
            self.inner.pool.reset_context(key);
        }
        self.publish(PROVIDER_RESOURCE, Action::Sync, None, &Value::Null);
        Ok(())
    }

    // ----- lists ------------------------------------------------------------------------------

    fn track_view(row: file::Model) -> SubtitleTrack {
        let key = SubLang::parse_key(&row.language)
            .map(|l| SubLang { forced: row.forced, hi: row.hi, ..l }.key())
            .unwrap_or_else(|| row.language.clone());
        let format = row
            .path
            .as_deref()
            .and_then(|p| p.rsplit('.').next())
            .map(str::to_lowercase)
            .or_else(|| row.codec.clone());
        SubtitleTrack {
            id: row.id,
            media_file_id: row.media_file_id,
            language_name: language_name(&key),
            language: key,
            forced: row.forced,
            hi: row.hi,
            path: row.path,
            size: row.size,
            embedded_track: row.embedded_track,
            codec: row.codec,
            provider: row.provider,
            score: row.score,
            format,
            added_at: row.added_at,
        }
    }

    pub(crate) async fn tracks_of(&self, media_file_id: i64) -> Result<Vec<SubtitleTrack>> {
        Ok(file::Entity::find()
            .filter(file::Column::MediaFileId.eq(media_file_id))
            .order_by_asc(file::Column::Language)
            .all(self.db().conn())
            .await?
            .into_iter()
            .map(Self::track_view)
            .collect())
    }

    pub async fn track(&self, id: i64) -> Result<(file::Model, SubtitleTrack)> {
        let row = file::Entity::find_by_id(id)
            .one(self.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("subtitle {id}")))?;
        Ok((row.clone(), Self::track_view(row)))
    }

    pub async fn title_overview(&self, title_id: i64) -> Result<SubtitleTitleOverview> {
        let medias = self.inner.files.of_title(title_id).await?;
        let explicit = title_profile::Entity::find_by_id(title_id).one(self.db().conn()).await?;
        let (profile, uses_default) = match medias.first() {
            Some(media) => self.profile_of(media).await?,
            None => match &explicit {
                Some(row) => (
                    match row.profile_id {
                        Some(id) => self.profile(id).await.ok(),
                        None => None,
                    },
                    false,
                ),
                None => (None, true),
            },
        };
        let wanted_rows =
            wanted::Entity::find().filter(wanted::Column::TitleId.eq(title_id)).all(self.db().conn()).await?;
        let mut files = Vec::new();
        for media in &medias {
            let missing = wanted_rows
                .iter()
                .filter(|w| w.media_file_id == media.file_id)
                .map(|w| {
                    SubLang::parse_key(&w.language)
                        .map(|l| SubLang { forced: w.forced, hi: w.hi, ..l }.key())
                        .unwrap_or_else(|| w.language.clone())
                })
                .collect();
            files.push(SubtitleFileOverview {
                media_file_id: media.file_id,
                version_id: media.version_id,
                kind: media.kind,
                label: media.label(),
                path: media.path.display().to_string(),
                season: media.season,
                episode: media.episode,
                episode_title: media.episode_title.clone(),
                subtitles: self.tracks_of(media.file_id).await?,
                missing,
                audio_languages: media.audio_languages.clone(),
            });
        }
        files.sort_by(|a, b| (a.season, a.episode, &a.path).cmp(&(b.season, b.episode, &b.path)));
        Ok(SubtitleTitleOverview {
            title_id,
            profile_id: profile.as_ref().map(|p| p.id),
            profile_name: profile.map(|p| p.name),
            uses_default,
            files,
        })
    }

    fn wanted_view(row: wanted::Model) -> SubtitleWantedItem {
        let key = SubLang::parse_key(&row.language)
            .map(|l| SubLang { forced: row.forced, hi: row.hi, ..l }.key())
            .unwrap_or_else(|| row.language.clone());
        SubtitleWantedItem {
            id: row.id,
            media_file_id: row.media_file_id,
            title_id: row.title_id,
            media_type: row.media_type,
            kind: MediaKind::parse(&row.kind).unwrap_or_default(),
            label: row.label,
            language_name: language_name(&key),
            language: key,
            added_at: row.added_at,
            last_search_at: row.last_search_at,
            searches: row.searches,
        }
    }

    pub async fn wanted(&self, query: &SubtitleWantedQuery) -> Result<Page<SubtitleWantedItem>> {
        let paging = Paging::new(query.page, if query.page_size == 0 { 50 } else { query.page_size })?;
        let mut select = wanted::Entity::find();
        if let Some(kind) = query.kind.as_deref().filter(|k| !k.is_empty()) {
            select = select.filter(wanted::Column::Kind.eq(kind));
        }
        if let Some(title) = query.title_id {
            select = select.filter(wanted::Column::TitleId.eq(title));
        }
        let total = select.clone().count(self.db().conn()).await?;
        let rows = select
            .order_by_asc(wanted::Column::Label)
            .order_by_asc(wanted::Column::Language)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.db().conn())
            .await?;
        Ok(Page {
            page: paging.page(),
            page_size: paging.page_size(),
            total,
            records: rows.into_iter().map(Self::wanted_view).collect(),
        })
    }

    pub async fn wanted_counts(&self) -> Result<SubtitleWantedCounts> {
        let count = |kind: &'static str| {
            wanted::Entity::find()
                .filter(wanted::Column::Kind.eq(kind))
                .select_only()
                .column(wanted::Column::MediaFileId)
                .distinct()
                .count(self.db().conn())
        };
        Ok(SubtitleWantedCounts { movies: count("movie").await?, episodes: count("episode").await? })
    }

    pub(crate) fn history_view(row: history::Model, blacklisted: bool) -> SubtitleHistoryItem {
        let kind = MediaKind::parse(&row.kind).unwrap_or_default();
        SubtitleHistoryItem {
            id: row.id,
            action: row.action,
            media_file_id: row.media_file_id,
            title_id: row.title_id,
            media_type: row.media_type,
            kind,
            label: row.label,
            language_name: row.language.as_deref().map(language_name),
            language: row.language,
            provider: row.provider,
            subtitle_id: row.subtitle_id,
            score_percent: match (row.score, row.score_out_of) {
                (Some(s), Some(o)) if o > 0 => Some((f64::from(s) * 10_000.0 / f64::from(o)).round() / 100.0),
                _ => None,
            },
            score: row.score,
            description: row.description,
            subtitles_path: row.subtitles_path,
            video_path: row.video_path,
            matched: json_strings(&row.matched),
            not_matched: json_strings(&row.not_matched),
            blacklisted,
            created_at: row.created_at,
        }
    }

    async fn blacklist_keys(&self) -> Result<std::collections::HashSet<(String, String)>> {
        Ok(blacklist::Entity::find()
            .all(self.db().conn())
            .await?
            .into_iter()
            .map(|b| (b.provider, b.subtitle_id))
            .collect())
    }

    pub async fn history(&self, query: &SubtitleHistoryQuery) -> Result<Page<SubtitleHistoryItem>> {
        let paging = Paging::new(query.page, if query.page_size == 0 { 50 } else { query.page_size })?;
        let mut select = history::Entity::find();
        if let Some(kind) = query.kind.as_deref().filter(|k| !k.is_empty()) {
            select = select.filter(history::Column::Kind.eq(kind));
        }
        if let Some(title) = query.title_id {
            select = select.filter(history::Column::TitleId.eq(title));
        }
        if let Some(media) = query.media_file_id {
            select = select.filter(history::Column::MediaFileId.eq(media));
        }
        if let Some(action) = query.action.as_deref().filter(|a| !a.is_empty()) {
            select = select.filter(history::Column::Action.eq(action));
        }
        if let Some(provider) = query.provider.as_deref().filter(|p| !p.is_empty()) {
            select = select.filter(history::Column::Provider.eq(provider));
        }
        let total = select.clone().count(self.db().conn()).await?;
        let rows = select
            .order_by_desc(history::Column::CreatedAt)
            .order_by_desc(history::Column::Id)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.db().conn())
            .await?;
        let listed = self.blacklist_keys().await?;
        let records = rows
            .into_iter()
            .map(|r| {
                let black =
                    r.provider.clone().zip(r.subtitle_id.clone()).is_some_and(|k| listed.contains(&k));
                Self::history_view(r, black)
            })
            .collect();
        Ok(Page { page: paging.page(), page_size: paging.page_size(), total, records })
    }

    pub async fn history_stats(&self, query: &SubtitleStatsQuery) -> Result<SubtitleHistoryStats> {
        let days = i64::from(query.days.unwrap_or(30).clamp(1, 3650));
        let since = Utc::now() - ChronoDuration::days(days);
        let mut select = history::Entity::find().filter(history::Column::CreatedAt.gte(since));
        if let Some(action) = query.action.as_deref().filter(|a| !a.is_empty()) {
            select = select.filter(history::Column::Action.eq(action));
        } else {
            select = select.filter(history::Column::Action.is_in(["downloaded", "manual", "upgraded"]));
        }
        if let Some(provider) = query.provider.as_deref().filter(|p| !p.is_empty()) {
            select = select.filter(history::Column::Provider.eq(provider));
        }
        let rows = select.all(self.db().conn()).await?;
        let rows: Vec<history::Model> = match query.language.as_deref().filter(|l| !l.is_empty()) {
            Some(language) => rows
                .into_iter()
                .filter(|r| r.language.as_deref().is_some_and(|l| l.split(':').next() == Some(language)))
                .collect(),
            None => rows,
        };
        let mut by_day: BTreeMap<String, (u64, u64)> = BTreeMap::new();
        for offset in 0..days {
            let day = (Utc::now() - ChronoDuration::days(offset)).format("%Y-%m-%d").to_string();
            by_day.insert(day, (0, 0));
        }
        let mut providers: BTreeMap<String, u64> = BTreeMap::new();
        let mut languages: BTreeMap<String, u64> = BTreeMap::new();
        for row in &rows {
            let entry = by_day.entry(row.created_at.format("%Y-%m-%d").to_string()).or_default();
            if row.kind == "movie" {
                entry.0 += 1;
            } else {
                entry.1 += 1;
            }
            if let Some(p) = &row.provider {
                *providers.entry(p.clone()).or_default() += 1;
            }
            if let Some(l) = &row.language {
                *languages.entry(language_name(l)).or_default() += 1;
            }
        }
        let sorted = |map: BTreeMap<String, u64>| {
            let mut v: Vec<SubtitleCount> =
                map.into_iter().map(|(name, count)| SubtitleCount { name, count }).collect();
            v.sort_by(|a, b| b.count.cmp(&a.count).then(a.name.cmp(&b.name)));
            v
        };
        Ok(SubtitleHistoryStats {
            days: by_day
                .into_iter()
                .map(|(date, (movies, episodes))| SubtitleHistoryDay { date, movies, episodes })
                .collect(),
            providers: sorted(providers),
            languages: sorted(languages),
        })
    }

    pub async fn blacklist(&self, page: u64, page_size: u64) -> Result<Page<SubtitleBlacklistItem>> {
        let paging = Paging::new(page, if page_size == 0 { 50 } else { page_size })?;
        let total = blacklist::Entity::find().count(self.db().conn()).await?;
        let rows = blacklist::Entity::find()
            .order_by_desc(blacklist::Column::CreatedAt)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.db().conn())
            .await?;
        Ok(Page {
            page: paging.page(),
            page_size: paging.page_size(),
            total,
            records: rows
                .into_iter()
                .map(|r| SubtitleBlacklistItem {
                    id: r.id,
                    title_id: r.title_id,
                    media_file_id: r.media_file_id,
                    media_type: r.media_type,
                    provider: r.provider,
                    subtitle_id: r.subtitle_id,
                    language_name: language_name(&r.language),
                    language: r.language,
                    label: r.label,
                    created_at: r.created_at,
                })
                .collect(),
        })
    }

    pub async fn remove_blacklisted(&self, id: Option<i64>) -> Result<()> {
        self.inner.core.events().allow_change()?;
        match id {
            Some(id) => {
                blacklist::Entity::delete_by_id(id).exec(self.db().conn()).await?;
                self.inner.core.events().deleted(BLACKLIST_RESOURCE, id);
            }
            None => {
                self.db()
                    .write(|txn| async move {
                        blacklist::Entity::delete_many().exec(&*txn).await?;
                        Ok::<_, Error>(())
                    })
                    .await?;
                self.publish(BLACKLIST_RESOURCE, Action::Sync, None, &Value::Null);
            }
        }
        Ok(())
    }

    pub(crate) async fn is_blacklisted(&self, provider: &str, subtitle_id: &str) -> Result<bool> {
        Ok(blacklist::Entity::find()
            .filter(blacklist::Column::Provider.eq(provider))
            .filter(blacklist::Column::SubtitleId.eq(subtitle_id))
            .one(self.db().conn())
            .await?
            .is_some())
    }

    pub(crate) async fn add_blacklist(
        &self,
        media: &SubtitleMedia,
        provider: &str,
        subtitle_id: &str,
        language: &str,
    ) -> Result<()> {
        if self.is_blacklisted(provider, subtitle_id).await? {
            return Ok(());
        }
        let row = blacklist::ActiveModel {
            title_id: Set(media.title_id),
            media_file_id: Set(Some(media.file_id)),
            media_type: Set(media.media_type.clone()),
            provider: Set(provider.to_string()),
            subtitle_id: Set(subtitle_id.to_string()),
            language: Set(language.to_string()),
            label: Set(media.label()),
            created_at: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(self.db().conn())
        .await?;
        self.publish(BLACKLIST_RESOURCE, Action::Created, Some(row.id), &Value::Null);
        Ok(())
    }

    /// Clears the manual search finds that are over an hour old. Returns how many went.
    pub(crate) fn prune_kept(&self) -> usize {
        let mut kept = self.inner.kept.lock().unwrap_or_else(|e| e.into_inner());
        let before = kept.len();
        kept.retain(|_, k| k.at.elapsed().as_secs() < 3600);
        before - kept.len()
    }

    /// Clears what is kept for a while: manual search finds, scratch files older than a day,
    /// and probes of media files that are gone. Returns how many items went.
    pub async fn cleanup(&self) -> Result<usize> {
        let mut removed = self.prune_kept();
        let fs = self.inner.core.fs();
        let scratch = fs.app_data().join("cache").join("subtitles");
        let mut dirs = vec![scratch];
        let day = Duration::from_secs(86_400);
        while let Some(dir) = dirs.pop() {
            let Ok(entries) = fs.read_dir(&dir).await else { continue };
            for entry in entries {
                if entry.is_dir {
                    dirs.push(entry.path.clone());
                    continue;
                }
                let old = fs
                    .metadata(&entry.path)
                    .await
                    .ok()
                    .and_then(|m| m.modified().ok())
                    .and_then(|m| m.elapsed().ok())
                    .is_some_and(|age| age > day);
                if old && fs.remove_file(&entry.path).await.is_ok() {
                    removed += 1;
                }
            }
        }
        let known: std::collections::HashSet<i64> =
            self.inner.files.all().await?.iter().map(|m| m.file_id).collect();
        let gone: Vec<i64> = crate::entity::probe::Entity::find()
            .all(self.db().conn())
            .await?
            .into_iter()
            .map(|p| p.media_file_id)
            .filter(|id| !known.contains(id))
            .collect();
        removed += gone.len();
        // In parts: a database takes only so many values in one statement, and a removed
        // library leaves more behind than that.
        for part in gone.chunks(1000) {
            self.db()
                .write(|txn| {
                    let part = part.to_vec();
                    async move {
                        crate::entity::probe::Entity::delete_many()
                            .filter(crate::entity::probe::Column::MediaFileId.is_in(part))
                            .exec(&*txn)
                            .await?;
                        Ok::<_, Error>(())
                    }
                })
                .await?;
        }
        Ok(removed)
    }
}
