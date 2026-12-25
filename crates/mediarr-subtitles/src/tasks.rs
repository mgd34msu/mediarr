//! The subtitles' commands and scheduled tasks, what they follow on the event bus (media files
//! that come, change and go, and imports), and their health checks.

use std::collections::{BTreeSet, HashMap};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mediarr_core::Core;
use mediarr_core::announce::Body;
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity, Priority, Trigger};
use mediarr_core::events::{Action, Received};
use mediarr_core::files::MEDIA_FILE_RESOURCE;
use mediarr_core::health::{HealthCheck, HealthIssue, Level};
use mediarr_core::scheduler::TaskDefinition;
use mediarr_core::settings::Section;
use serde_json::{Value, json};
use tokio::sync::Notify;

use crate::media::{LibraryFiles, MediaKind};
use crate::service::{PROVIDER_RESOURCE, Subtitles};
use crate::settings::SubtitleSettings;

pub const SEARCH_WANTED: &str = "SubtitleSearchWanted";
pub const UPGRADE: &str = "SubtitleUpgrade";
pub const INDEX: &str = "SubtitleIndex";
pub const SEARCH_FILE: &str = "SubtitleSearchFile";
/// The search for a file that was just imported.
pub const SEARCH_IMPORTED: &str = "SubtitleSearchImported";
pub const SEARCH_TITLE: &str = "SubtitleSearchTitle";
pub const INDEX_TITLE: &str = "SubtitleIndexTitle";
pub const CLEANUP: &str = "SubtitleCacheCleanup";

const GROUP: Exclusivity = Exclusivity::Group("subtitles");

fn message(found: &[String]) -> Option<String> {
    Some(if found.is_empty() { "No subtitle was downloaded".into() } else { found.join(" ") })
}

fn id_of(body: &Value, key: &str) -> Result<i64, String> {
    body.get(key).and_then(Value::as_i64).ok_or_else(|| format!("the command needs {key}"))
}

fn kind_of(body: &Value) -> Option<MediaKind> {
    body.get("kind").and_then(Value::as_str).and_then(MediaKind::parse)
}

/// Searches for every missing subtitle (Bazarr's "Search for Missing Series/Movies
/// Subtitles").
#[derive(Debug)]
struct SearchWanted(Subtitles);

#[async_trait::async_trait]
impl CommandHandler for SearchWanted {
    fn name(&self) -> &'static str {
        SEARCH_WANTED
    }

    fn label(&self) -> String {
        "Search for Missing Subtitles".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        GROUP
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Result<Option<String>, String> {
        ctx.progress("Searching for missing subtitles").await;
        let (searched, downloaded, why) =
            self.0.search_wanted(ctx, kind_of(&body)).await.map_err(|e| e.to_string())?;
        let mut done = format!("{searched} media file(s) searched, {downloaded} subtitle(s) downloaded");
        if let Some(why) = why {
            done.push_str(". ");
            done.push_str(why);
        }
        Ok(Some(done))
    }
}

/// Looks for better subtitles than those downloaded lately (Bazarr's "Upgrade Previously
/// Downloaded Subtitles").
#[derive(Debug)]
struct Upgrade(Subtitles);

#[async_trait::async_trait]
impl CommandHandler for Upgrade {
    fn name(&self) -> &'static str {
        UPGRADE
    }

    fn label(&self) -> String {
        "Upgrade Previously Downloaded Subtitles".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        GROUP
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, _body: Value) -> Result<Option<String>, String> {
        ctx.progress("Looking for better subtitles").await;
        let (tried, upgraded) = self.0.upgrade(ctx).await.map_err(|e| e.to_string())?;
        Ok(Some(format!("{tried} subtitle(s) looked at, {upgraded} upgraded")))
    }
}

/// Looks at every media file's subtitles again (Bazarr's "Index All Series/Movies Subtitles
/// from Disk").
#[derive(Debug)]
struct Index(Subtitles);

#[async_trait::async_trait]
impl CommandHandler for Index {
    fn name(&self) -> &'static str {
        INDEX
    }

    fn label(&self) -> String {
        "Index Subtitles from Disk".into()
    }

    // Not of the subtitle group: what is missing changes with a profile or a setting, and a
    // search of the whole library, which takes hours, must not hold that back.
    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    async fn run(&self, ctx: &CommandContext, _body: Value) -> Result<Option<String>, String> {
        ctx.progress("Indexing subtitles").await;
        let count = self.0.index_all(ctx).await.map_err(|e| e.to_string())?;
        Ok(Some(format!("Subtitles of {count} media file(s) indexed")))
    }
}

/// Searches for one media file: because somebody asked or started to watch it, or, as a command
/// of its own, because it was imported.
#[derive(Debug)]
struct SearchFile {
    subtitles: Subtitles,
    imported: bool,
}

#[async_trait::async_trait]
impl CommandHandler for SearchFile {
    fn name(&self) -> &'static str {
        if self.imported { SEARCH_IMPORTED } else { SEARCH_FILE }
    }

    fn label(&self) -> String {
        if self.imported { "Search for Subtitles after Import" } else { "Search for Subtitles" }.into()
    }

    /// Nobody waits for the searches after an import: an imported season queues one for every
    /// episode, and together they would take every worker from the checks of the downloads and
    /// from the searches somebody does wait for.
    fn exclusivity(&self) -> Exclusivity {
        if self.imported { Exclusivity::Type } else { Exclusivity::None }
    }

    fn validate(&self, body: &Value) -> Result<(), String> {
        id_of(body, "mediaFileId").map(drop)
    }

    async fn run(&self, _ctx: &CommandContext, body: Value) -> Result<Option<String>, String> {
        let id = id_of(&body, "mediaFileId")?;
        let on_import = self.imported || body.get("onImport").and_then(Value::as_bool).unwrap_or(false);
        let found = self.subtitles.search_file(id, on_import).await.map_err(|e| e.to_string())?;
        Ok(message(&found))
    }
}

#[derive(Debug)]
struct SearchTitle(Subtitles);

#[async_trait::async_trait]
impl CommandHandler for SearchTitle {
    fn name(&self) -> &'static str {
        SEARCH_TITLE
    }

    fn label(&self) -> String {
        "Search for Title Subtitles".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::None
    }

    fn validate(&self, body: &Value) -> Result<(), String> {
        id_of(body, "titleId").map(drop)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Result<Option<String>, String> {
        let id = id_of(&body, "titleId")?;
        let found = self.0.search_title(ctx, id).await.map_err(|e| e.to_string())?;
        Ok(message(&found))
    }
}

#[derive(Debug)]
struct IndexTitle(Subtitles);

#[async_trait::async_trait]
impl CommandHandler for IndexTitle {
    fn name(&self) -> &'static str {
        INDEX_TITLE
    }

    fn label(&self) -> String {
        "Index Title Subtitles".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn validate(&self, body: &Value) -> Result<(), String> {
        id_of(body, "titleId").map(drop)
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> Result<Option<String>, String> {
        let id = id_of(&body, "titleId")?;
        self.0.index_title(ctx, id).await.map_err(|e| e.to_string())?;
        Ok(Some("Subtitles indexed".into()))
    }
}

/// Clears what the subtitles keep for a while: manual search finds, sync scratch files, and
/// probes of media files that are gone (Bazarr's "Cache Cleanup").
#[derive(Debug)]
struct Cleanup(Subtitles);

#[async_trait::async_trait]
impl CommandHandler for Cleanup {
    fn name(&self) -> &'static str {
        CLEANUP
    }

    fn label(&self) -> String {
        "Subtitle Cache Cleanup".into()
    }

    async fn run(&self, _ctx: &CommandContext, _body: Value) -> Result<Option<String>, String> {
        let removed = self.0.cleanup().await.map_err(|e| e.to_string())?;
        Ok(Some(format!("{removed} cached item(s) removed")))
    }
}

/// Providers that are throttled.
#[derive(Debug)]
struct ProviderStatusCheck(Subtitles);

#[async_trait::async_trait]
impl HealthCheck for ProviderStatusCheck {
    fn name(&self) -> &'static str {
        "SubtitleProviderStatusCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec![PROVIDER_RESOURCE]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let Ok(status) = self.0.provider_status().await else { return Vec::new() };
        let enabled: Vec<_> = status.iter().filter(|s| s.enabled).collect();
        let throttled: Vec<String> =
            enabled.iter().filter(|s| s.throttled_until.is_some()).map(|s| s.name.clone()).collect();
        if throttled.is_empty() {
            return Vec::new();
        }
        if throttled.len() == enabled.len() {
            return vec![HealthIssue::new(Level::Error, "All subtitle providers are throttled after errors")];
        }
        vec![HealthIssue::new(
            Level::Warning,
            format!("Subtitle providers throttled after errors: {}", throttled.join(", ")),
        )]
    }
}

/// The media programs the subtitles need.
#[derive(Debug)]
struct ToolsCheck(Subtitles);

#[async_trait::async_trait]
impl HealthCheck for ToolsCheck {
    fn name(&self) -> &'static str {
        "SubtitleToolsCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["settings/subtitles"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        let settings = self.0.settings();
        let tools = self.0.tools().await;
        let mut issues = Vec::new();
        if settings.use_embedded_subs && tools.ffprobe.is_none() {
            issues.push(HealthIssue::new(
                Level::Warning,
                "ffprobe was not found: subtitles inside media files are not seen (Settings › Subtitles › General)",
            ));
        }
        if settings.sync.enabled
            && tools.ffmpeg.is_none()
            && settings.sync.engine == crate::settings::SyncEngine::Builtin
        {
            issues.push(HealthIssue::new(
                Level::Warning,
                "ffmpeg was not found: subtitles cannot be synced to the audio",
            ));
        }
        issues
    }
}

/// Registers the commands, the scheduled tasks and the health checks.
pub fn register(core: &Core, subtitles: &Subtitles) -> mediarr_core::Result<()> {
    let commands = core.commands();
    commands.register(Arc::new(SearchWanted(subtitles.clone())))?;
    commands.register(Arc::new(Upgrade(subtitles.clone())))?;
    commands.register(Arc::new(Index(subtitles.clone())))?;
    commands.register(Arc::new(SearchFile { subtitles: subtitles.clone(), imported: false }))?;
    commands.register(Arc::new(SearchFile { subtitles: subtitles.clone(), imported: true }))?;
    commands.register(Arc::new(SearchTitle(subtitles.clone())))?;
    commands.register(Arc::new(IndexTitle(subtitles.clone())))?;
    commands.register(Arc::new(Cleanup(subtitles.clone())))?;
    let hour = Duration::from_secs(3600);
    let scheduler = core.scheduler();
    scheduler.register(TaskDefinition::every(SEARCH_WANTED, 6 * hour).min(hour))?;
    scheduler.register(TaskDefinition::every(UPGRADE, 12 * hour).min(hour))?;
    scheduler.register(TaskDefinition::every(INDEX, 24 * hour).min(hour))?;
    scheduler.register(TaskDefinition::every(CLEANUP, 24 * hour).min(hour))?;
    core.health().register(Arc::new(ProviderStatusCheck(subtitles.clone())));
    core.health().register(Arc::new(ToolsCheck(subtitles.clone())));
    Ok(())
}

/// Media files waiting for their subtitles to be looked at. A migration or a scan can announce
/// thousands at once, and looking at one runs ffprobe on it: each waits here once, and only as
/// many are looked at together as media files are searched at once.
#[derive(Default)]
struct Waiting {
    files: Mutex<Queued>,
    more: Notify,
}

#[derive(Default)]
struct Queued {
    waiting: BTreeSet<i64>,
    /// Those a worker is looking at.
    busy: BTreeSet<i64>,
    /// Those of `busy` that were removed meanwhile.
    gone: BTreeSet<i64>,
}

impl Waiting {
    fn lock(&self) -> MutexGuard<'_, Queued> {
        self.files.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn add(&self, id: i64) {
        self.lock().waiting.insert(id);
        self.more.notify_one();
    }

    fn removed(&self, id: i64) {
        let mut queued = self.lock();
        queued.waiting.remove(&id);
        if queued.busy.contains(&id) {
            queued.gone.insert(id);
        }
    }

    /// The next file, leaving one that changed while a worker was at it until that is done.
    fn take(&self) -> Option<i64> {
        let mut queued = self.lock();
        let id = queued.waiting.iter().copied().find(|id| !queued.busy.contains(id))?;
        queued.waiting.remove(&id);
        queued.busy.insert(id);
        Some(id)
    }

    /// Whether the file was removed while it was looked at.
    fn done(&self, id: i64) -> bool {
        let mut queued = self.lock();
        queued.busy.remove(&id);
        queued.gone.remove(&id)
    }
}

/// Looks at what waits in [`Waiting`], as many files at once as media files are searched at
/// once. What still waits when the application closes is left to the next [`INDEX`].
async fn index_waiting(subtitles: Subtitles, waiting: Arc<Waiting>) {
    loop {
        let slot = subtitles.inner.probes.take(subtitles.settings().concurrent_jobs).await;
        if subtitles.core().closing() {
            return;
        }
        let Some(id) = waiting.take() else {
            drop(slot);
            waiting.more.notified().await;
            continue;
        };
        let subtitles = subtitles.clone();
        let waiting = waiting.clone();
        tokio::spawn(async move {
            let me = subtitles.clone();
            // A task of its own, so that a crash over one file leaves it done all the same.
            let looked = tokio::spawn(async move {
                match me.require_files().file(id).await? {
                    Some(media) => me.index_media(&media).await.map(drop),
                    None => Ok(()),
                }
            });
            match looked.await {
                Ok(Ok(())) => {}
                // The database was closed under it.
                _ if subtitles.core().closing() => return,
                Ok(Err(error)) => tracing::warn!(id, %error, "subtitles of a media file not indexed"),
                Err(error) => {
                    tracing::error!(id, %error, "indexing the subtitles of a media file stopped");
                }
            }
            // What was written of a file that is gone is taken away again.
            if waiting.done(id)
                && let Err(error) = subtitles.forget_media(id).await
            {
                tracing::warn!(id, %error, "subtitles of a removed media file not forgotten");
            }
            // It may have changed while it was looked at, and waits again.
            waiting.more.notify_one();
            drop(slot);
        });
    }
}

/// What of a title has a say in its subtitles, as it was last announced: a title is announced
/// far more often than any of it changes.
struct Announced {
    /// Its tags, those of each version, and its type, which can decide what it is missing.
    marks: [Value; 3],
    /// The folder of each version.
    folders: Value,
}

impl Announced {
    fn of(title: &Value) -> Self {
        let versions = title["versions"].as_array().map(Vec::as_slice).unwrap_or_default();
        let of_each = |key: &str| versions.iter().map(|version| version[key].clone()).collect();
        Self {
            marks: [title["tags"].clone(), of_each("tags"), title["data"]["seriesType"].clone()],
            folders: of_each("path"),
        }
    }
}

/// Whether the tags or the type of a title have a say in what it is missing.
fn marks_decide(settings: &SubtitleSettings) -> bool {
    settings.default_profiles.values().any(|default| default.enabled && default.by_tag)
        || !settings.excluded_tags.is_empty()
        || !settings.excluded_series_types.is_empty()
}

/// Follows media files, titles and imports: a media file that comes or changes is indexed, one
/// that goes, also with its title or version, is forgotten, and one that is imported is searched
/// for at once.
pub fn follow(core: &Core, subtitles: &Subtitles) {
    let mut events = core.events().subscribe();
    let me = subtitles.clone();
    let waiting = Arc::new(Waiting::default());
    tokio::spawn(index_waiting(subtitles.clone(), waiting.clone()));
    let library = LibraryFiles::new(core.clone());
    let kinds = library.clone();
    tokio::spawn(async move {
        let saved = format!("settings/{}", SubtitleSettings::KEY);
        let mut settings = me.settings();
        let mut titles: HashMap<i64, Announced> = HashMap::new();
        loop {
            match events.recv().await {
                Received::Event(event) if event.resource == saved => {
                    let before = std::mem::replace(&mut settings, me.settings());
                    me.settings_changed(&before, &settings).await;
                }
                Received::Event(event) if event.resource == MEDIA_FILE_RESOURCE => {
                    let Some(id) = event.id else { continue };
                    match event.action {
                        Action::Created | Action::Updated => waiting.add(id),
                        Action::Deleted => {
                            waiting.removed(id);
                            let me = me.clone();
                            tokio::spawn(async move {
                                if let Err(error) = me.forget_media(id).await {
                                    tracing::warn!(id, %error, "subtitles of a removed media file not forgotten");
                                }
                            });
                        }
                        Action::Sync => {}
                    }
                }
                Received::Event(event) if event.resource == "title" => {
                    let Some(id) = event.id else { continue };
                    let deleted = match event.action {
                        Action::Deleted => true,
                        Action::Updated => false,
                        Action::Created | Action::Sync => continue,
                    };
                    let mut look = false;
                    if deleted {
                        titles.remove(&id);
                    } else if event.body["mediaType"].as_str().is_some_and(|t| kinds.kind_of(t).is_some()) {
                        let now = Announced::of(&event.body);
                        let before = titles.get(&id);
                        // Of a title not heard of before, only the files whose subtitles are recorded
                        // elsewhere are looked at: a refresh announces every title of the library.
                        look = before.is_some_and(|before| before.folders != now.folders)
                            || before.is_none_or(|before| before.marks != now.marks)
                                && marks_decide(&settings);
                        titles.insert(id, now);
                    }
                    let me = me.clone();
                    let waiting = waiting.clone();
                    tokio::spawn(async move {
                        match me.prune_title(id, deleted).await {
                            Ok(moved) => moved.into_iter().for_each(|file| waiting.add(file)),
                            Err(error) => {
                                tracing::debug!(id, %error, "subtitles of removed files not forgotten")
                            }
                        }
                        if look {
                            match me.core().files().of_title(id).await {
                                Ok(files) => files.iter().for_each(|file| waiting.add(file.id)),
                                Err(error) => {
                                    tracing::warn!(id, %error, "subtitles of a changed title not indexed")
                                }
                            }
                        }
                    });
                }
                Received::Event(_) => {}
                Received::Skipped(count) => {
                    tracing::warn!(
                        count,
                        "the subtitles fell behind on events; the library is indexed again"
                    );
                    settings = me.settings();
                    me.queue_index().await;
                }
                Received::Closed => break,
            }
        }
    });
    let mut announcements = core.events().subscribe_announcements();
    let commands = core.commands().clone();
    let me = subtitles.clone();
    tokio::spawn(async move {
        loop {
            match announcements.recv().await {
                Ok(announcement) => {
                    let Body::Download { title, file, .. } = &announcement.body else { continue };
                    // An album is announced song by song, and songs have no subtitles.
                    if !me.settings().search_on_import || library.kind_of(&title.media_type).is_none() {
                        continue;
                    }
                    let body = json!({ "mediaFileId": file.id });
                    if let Err(error) =
                        commands.push(SEARCH_IMPORTED, body, Priority::Normal, Trigger::System).await
                    {
                        tracing::debug!(%error, "subtitle search on import not queued");
                    }
                }
                Err(tokio::sync::broadcast::error::RecvError::Lagged(missed)) => {
                    tracing::warn!(missed, "the subtitles missed imports to search for");
                }
                Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
            }
        }
    });
}
