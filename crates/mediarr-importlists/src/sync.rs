//! Reading the lists into the library (upstream `ImportListSyncCommand`,
//! `ImportListSyncService`, `ListFetchAndParseImportList`).
//!
//! One round, in this order:
//!
//! 1. every enabled list that is due is read: not before its kind's least interval has gone
//!    by since it was last read, not while it is left alone after failures (a person asking
//!    for one list gets it read at once);
//! 2. titles that came without a TMDb id get one from the metadata providers when they can;
//! 3. the library is cleaned of titles on no list, as `listSyncLevel` says, but only when
//!    every list was read, so a list that was down cannot make the library look abandoned;
//! 4. what the lists that add automatically returned is added: not what is in the library
//!    already, not what is excluded, each title once.

use std::collections::{BTreeMap, HashMap, HashSet};

use chrono::Duration as Span;
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::media::library::AddFromSource;
use serde_json::{Value, json};

use crate::error::{Error, Result};
use crate::kinds;
use crate::model::ListItem;
use crate::service::{ImportLists, retry_of};
use crate::settings::CleanLevel;
use crate::store::{Stored, links_of};

/// The command, and the task that queues it.
pub const COMMAND: &str = "ImportListSync";

/// The least time between two rounds, and the interval of the task.
pub const ROUND: std::time::Duration = std::time::Duration::from_secs(6 * 3600);

/// The most titles of one round that are looked up at the metadata providers for lack of an
/// identifier; the rest are tried in a later round.
const MAX_LOOKUPS: usize = 150;

/// What a round did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListSyncReport)]
pub struct SyncReport {
    pub read: u64,
    pub failed: u64,
    pub skipped: u64,
    pub added: u64,
    pub unmonitored: u64,
    pub removed: u64,
}

impl SyncReport {
    pub fn summary(&self) -> String {
        format!(
            "{} lists read, {} failed, {} left out; {} titles added, {} unmonitored, {} removed",
            self.read, self.failed, self.skipped, self.added, self.unmonitored, self.removed
        )
    }
}

/// How a title is told apart from the others in one round.
fn key_of(links: &BTreeMap<String, String>, title: &str, year: Option<i32>) -> String {
    links
        .get("tmdb")
        .map(|v| format!("tmdb:{v}"))
        .or_else(|| links.get("imdb").map(|v| format!("imdb:{v}")))
        .unwrap_or_else(|| format!("title:{}:{}", title.to_lowercase(), year.unwrap_or(0)))
}

impl ImportLists {
    /// Reads the lists. With `only`, just that list, and at once.
    pub async fn sync(&self, only: Option<i64>, ctx: Option<&CommandContext>) -> Result<SyncReport> {
        let _round = self.inner.syncing.lock().await;
        let now = mediarr_db::now();
        let force = only.is_some();
        let all = self.stored().await?;
        if let Some(id) = only
            && !all.iter().any(|l| l.row.id == id)
        {
            return Err(Error::not_found(format!("import list {id}")));
        }
        let mut report = SyncReport::default();
        let mut any_failure = false;
        let mut lookups = 0usize;

        // Known matches from the last rounds, so that a title is looked up once.
        let mut known: HashMap<String, i64> = HashMap::new();
        for row in self.store().items().await? {
            let links = links_of(&row.links);
            if let (Some(tmdb), Some(imdb)) = (links.get("tmdb"), links.get("imdb"))
                && let Ok(tmdb) = tmdb.parse()
            {
                known.insert(imdb.clone(), tmdb);
            }
        }

        for list in all.iter().filter(|l| l.row.enabled && only.is_none_or(|id| id == l.row.id)) {
            if ctx.is_some_and(|c| c.is_cancelled()) {
                break;
            }
            let Some(kind) = kinds::find(&list.row.implementation) else {
                tracing::warn!(list = %list.row.name, "the kind of this import list is not known; it is left out");
                report.skipped += 1;
                any_failure = true;
                continue;
            };
            if !force {
                if list.blocked(now) {
                    tracing::debug!(list = %list.row.name, "left alone after failures");
                    report.skipped += 1;
                    any_failure = true;
                    continue;
                }
                let interval = Span::from_std(kind.min_refresh).unwrap_or_default();
                if list.last_sync().is_some_and(|at| at + interval > now) {
                    report.skipped += 1;
                    continue;
                }
            }
            if let Some(ctx) = ctx {
                ctx.progress(format!("Reading {}", list.row.name)).await;
            }
            let cx = self.context(&list.row.name, &list.row.media_type, list.last_sync());
            match (kind.source)().fetch(&cx, &list.row.settings).await {
                Ok(fetched) => {
                    if let Some(settings) = fetched.settings {
                        self.store().put_settings(list.row.id, settings).await?;
                    }
                    if !fetched.unchanged {
                        let items = self.resolve(list, fetched.items, &mut known, &mut lookups).await;
                        self.store().replace_items(list.row.id, &list.row.media_type, &items).await?;
                    }
                    self.store().record_success(list.row.id, true).await?;
                    report.read += 1;
                }
                Err(error) => {
                    tracing::warn!(list = %list.row.name, %error, "the import list could not be read");
                    self.store()
                        .record_failure(
                            list.row.id,
                            &error.to_string(),
                            retry_of(&error),
                            self.inner.started_at,
                        )
                        .await?;
                    report.failed += 1;
                    any_failure = true;
                }
            }
        }
        self.inner.events.publish(
            crate::service::RESOURCE,
            mediarr_core::events::Action::Sync,
            None,
            &json!({}),
        );

        if only.is_none() || report.read > 0 {
            let level = self.options().list_sync_level;
            if level != CleanLevel::Disabled && report.read > 0 && !any_failure {
                self.clean(level, &mut report).await?;
            }
        }
        self.add(&mut report).await?;
        Ok(report)
    }

    /// Gives the titles a TMDb id where the providers know one, and drops titles that tell
    /// nothing. Titles the library has are not looked up.
    async fn resolve(
        &self,
        list: &Stored,
        items: Vec<ListItem>,
        known: &mut HashMap<String, i64>,
        lookups: &mut usize,
    ) -> Vec<ListItem> {
        let media_type = &list.row.media_type;
        let in_library = self.inner.library.links_of(media_type, "imdb").await.unwrap_or_default();
        let tmdb_library = self.inner.library.links_of(media_type, "tmdb").await.unwrap_or_default();
        let mut out = Vec::with_capacity(items.len());
        for mut item in items {
            if item.tmdb_id.is_none()
                && let Some(imdb) = &item.imdb_id
                && let Some(tmdb) = known.get(imdb)
            {
                item.tmdb_id = Some(*tmdb);
            }
            let present = item.imdb_id.as_ref().is_some_and(|i| in_library.contains_key(i))
                || item.tmdb_id.is_some_and(|t| tmdb_library.contains_key(&t.to_string()));
            if item.tmdb_id.is_none() && !present && *lookups < MAX_LOOKUPS {
                *lookups += 1;
                if let Some(tmdb) = self.find_tmdb(media_type, &item).await {
                    item.tmdb_id = Some(tmdb);
                    if let Some(imdb) = &item.imdb_id {
                        known.insert(imdb.clone(), tmdb);
                    }
                }
            }
            if item.tmdb_id.is_some() || item.imdb_id.is_some() {
                out.push(item);
            } else {
                tracing::debug!(title = %item.title, "an import list title could not be identified and is left out");
            }
        }
        out
    }

    async fn find_tmdb(&self, media_type: &str, item: &ListItem) -> Option<i64> {
        let gateway = self.inner.gateway.as_ref()?;
        let hits = if let Some(imdb) = &item.imdb_id {
            gateway.lookup(media_type, "imdb", imdb).await.ok()?.0
        } else if !item.title.trim().is_empty() {
            let query = mediarr_metadata::provider::Query {
                term: item.title.clone(),
                year: item.year,
                limit: 5,
                ..Default::default()
            };
            let hits = gateway.search(media_type, &query).await.ok()?.0;
            // A search by title is only trusted when the year agrees, or none was given.
            hits.into_iter()
                .filter(|h| item.year.is_none() || h.year.is_none() || h.year == item.year)
                .filter(|h| h.title.eq_ignore_ascii_case(item.title.trim()))
                .collect()
        } else {
            return None;
        };
        hits.iter().find_map(|h| h.ids.get("tmdb")).and_then(|id| id.parse().ok())
    }

    /// Handles the titles of the library that no list returns.
    async fn clean(&self, level: CleanLevel, report: &mut SyncReport) -> Result<()> {
        let lists = self.stored().await?;
        let mut media_types: Vec<String> =
            lists.iter().filter(|l| l.row.enabled).map(|l| l.row.media_type.clone()).collect();
        media_types.sort();
        media_types.dedup();
        let enabled: HashSet<i64> = lists.iter().filter(|l| l.row.enabled).map(|l| l.row.id).collect();
        let items: Vec<_> =
            self.store().items().await?.into_iter().filter(|i| enabled.contains(&i.list_id)).collect();
        for media_type in media_types {
            let mut tmdb = HashSet::new();
            let mut imdb = HashSet::new();
            for item in items.iter().filter(|i| i.media_type == media_type) {
                let links = links_of(&item.links);
                tmdb.extend(links.get("tmdb").cloned());
                imdb.extend(links.get("imdb").cloned());
            }
            for title in self.inner.library.all_titles(&media_type).await? {
                let (t, i) = (title.links.get("tmdb"), title.links.get("imdb"));
                if t.is_none() && i.is_none() {
                    continue;
                }
                if t.is_some_and(|t| tmdb.contains(t)) || i.is_some_and(|i| imdb.contains(i)) {
                    continue;
                }
                match level {
                    CleanLevel::Disabled => {}
                    CleanLevel::LogOnly => {
                        tracing::info!(title = %title.name, "the title is on no import list (clean library: log only)");
                    }
                    CleanLevel::KeepAndUnmonitor => {
                        for version in title.versions.iter().filter(|v| v.monitored) {
                            let change = mediarr_core::media::library::VersionChange {
                                monitored: Some(false),
                                ..Default::default()
                            };
                            self.inner.library.update_version(version.id, change).await?;
                            report.unmonitored += 1;
                        }
                    }
                    CleanLevel::RemoveAndKeep | CleanLevel::RemoveAndDelete => {
                        if level == CleanLevel::RemoveAndDelete {
                            for version in &title.versions {
                                let Some(root) = version.root_folder_id else { continue };
                                let Ok(root) = self.inner.root_folders.get(root).await else { continue };
                                let folder = mediarr_core::files::join_path(&root.path, &version.path);
                                self.inner.recycle.delete_folder(std::path::Path::new(&folder)).await?;
                            }
                        }
                        self.inner.library.delete_title(title.id).await?;
                        report.removed += 1;
                    }
                }
            }
        }
        Ok(())
    }

    /// Adds what the lists that add automatically returned.
    async fn add(&self, report: &mut SyncReport) -> Result<()> {
        let lists: Vec<Stored> =
            self.stored().await?.into_iter().filter(|l| l.row.enabled && l.row.enable_auto).collect();
        if lists.is_empty() {
            return Ok(());
        }
        let mut seen: HashSet<String> = HashSet::new();
        let mut in_library: HashMap<String, (HashSet<String>, HashSet<String>)> = HashMap::new();
        let mut excluded = HashMap::new();
        for list in lists {
            let media_type = list.row.media_type.clone();
            if !in_library.contains_key(&media_type) {
                let tmdb = self.inner.library.links_of(&media_type, "tmdb").await?.into_keys().collect();
                let imdb = self.inner.library.links_of(&media_type, "imdb").await?.into_keys().collect();
                in_library.insert(media_type.clone(), (tmdb, imdb));
                excluded.insert(media_type.clone(), self.inner.exclusions.set(&media_type).await?);
            }
            let Some(root_folder_id) = list.row.root_folder_id else {
                tracing::warn!(list = %list.row.name, "the import list has no root folder, so nothing is added from it");
                continue;
            };
            let monitored = list.row.monitor != "none";
            for row in self.store().items_of(list.row.id).await? {
                let links: BTreeMap<String, String> = links_of(&row.links).into_iter().collect();
                let (source, id) = match (links.get("tmdb"), links.get("imdb")) {
                    (Some(id), _) if id != "0" => ("tmdb", id.clone()),
                    (_, Some(id)) => ("imdb", id.clone()),
                    _ => continue,
                };
                let (tmdb, imdb) = &in_library[&media_type];
                if links.get("tmdb").is_some_and(|v| tmdb.contains(v))
                    || links.get("imdb").is_some_and(|v| imdb.contains(v))
                    || excluded[&media_type].contains(&links)
                    || !seen.insert(key_of(&links, &row.title, row.year))
                {
                    continue;
                }
                let request = AddFromSource {
                    media_type: media_type.clone(),
                    source: source.into(),
                    id,
                    root_folder_id,
                    profile_id: list.row.profile_id,
                    monitored,
                    version_data: list.row.version_data.clone(),
                    version_name: None,
                    folder: None,
                    tags: list.tags.clone(),
                    search: monitored && list.row.search_on_add,
                    options: json!({ "monitor": list.row.monitor }),
                };
                match self.inner.library.add_from_source(request).await {
                    Ok(_) => {
                        report.added += 1;
                        if let Some((tmdb, imdb)) = in_library.get_mut(&media_type) {
                            tmdb.extend(links.get("tmdb").cloned());
                            imdb.extend(links.get("imdb").cloned());
                        }
                    }
                    Err(error) => {
                        tracing::warn!(title = %row.title, list = %list.row.name, %error, "a title of an import list could not be added");
                    }
                }
            }
        }
        Ok(())
    }
}

/// The command: reads the lists, all or the one named in `{"listId": 3}`.
#[derive(Debug)]
pub struct SyncCommand(pub ImportLists);

#[async_trait::async_trait]
impl CommandHandler for SyncCommand {
    fn name(&self) -> &'static str {
        COMMAND
    }

    fn label(&self) -> String {
        "Import list sync".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, ctx: &CommandContext, body: Value) -> std::result::Result<Option<String>, String> {
        let only = body.get("listId").and_then(Value::as_i64);
        self.0.sync(only, Some(ctx)).await.map(|r| Some(r.summary())).map_err(|e| e.to_string())
    }
}
