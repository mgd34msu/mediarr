//! The maintenance rules: storing them, running them on their schedule or on request, and
//! keeping each run's report.
//!
//! A run first finds what matches; exclusions keep some of it; the grace period keeps what has
//! not matched for long enough. A dry run stops there and writes its report. A real run acts on
//! the rest, one action after another, stopping at the first that fails for a thing. With safe
//! mode on, a rule whose actions delete anything does not act at all: its run is refused and
//! says what it would have done.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, Duration, Utc};
use mediarr_core::announce::{Body, DeleteReason};
use mediarr_core::commands::CommandContext;
use mediarr_core::entity::title;
use mediarr_core::events::Action as EventAction;
use mediarr_core::media::library::{Title, VersionChange};
use mediarr_core::paging::{Page, Paging};
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use mediarr_downloads::Downloads;
use mediarr_downloads::tracking::{QueueItem, QueueRemoval};
use mediarr_mediaservers::MediaServers;
use mediarr_mediaservers::model::MediaServerLibraryKind;
use mediarr_mediaservers::service::TitleIds;
use serde_json::Value;
use tokio::sync::Mutex;

use crate::cleanup::{self, RequestFact, TitleFacts};
use crate::entity::{candidate, download_watch, rule, run, run_item};
use crate::model::*;
use crate::stalled::{self, Sample};

/// The command that looks at the rules every few minutes.
pub const COMMAND: &str = "MaintenanceRules";
pub const RULE_RESOURCE: &str = "maintenanceRule";
pub const RUN_RESOURCE: &str = "maintenanceRun";

/// How many runs of each rule are kept.
const KEPT_RUNS: usize = 30;
/// How long a run that did something is kept beyond those: the record of what was deleted.
const KEPT_ACTING_DAYS: i64 = 90;

/// How old what is known of who watched what may be when a rule acts by it. Rules that are due
/// together share one reading of the media servers.
const WATCHED_MINUTES: i64 = 15;
/// How often the queue is looked at while the media servers are read.
const LOOK_EVERY: std::time::Duration = std::time::Duration::from_secs(5 * 60);

/// How many titles a cleanup rule holds at once. A title with its files can take 100 KB and
/// more, so those of a large library do not fit into the memory of a small server. Few, because
/// each thread that reads some of them may keep the memory it once needed.
const TITLES_AT_ONCE: usize = 100;

/// Media types whose titles cleanup rules can delete.
const CLEANUP_TYPES: [&str; 2] = [mediarr_movies::MEDIA_TYPE, mediarr_tv::MEDIA_TYPE];

/// The sources that titles of these types carry ratings from.
const RATING_SOURCES: [&str; 2] = ["tmdb", "tvmaze"];

/// Something a run found, before anything is done to it.
#[derive(Debug, Clone)]
struct Found {
    subject: &'static str,
    key: String,
    title_id: Option<i64>,
    name: String,
    reasons: Vec<String>,
    excluded: Option<String>,
    /// When the newest of its files arrived, for a title that has any.
    newest_file: Option<DateTime<Utc>>,
    target: Target,
}

/// What a rule remembers about what it matched.
#[derive(Debug, Default)]
struct Remembered {
    /// Still in their grace period, and until when.
    waiting: HashMap<String, DateTime<Utc>>,
    /// Dealt with already and with no newer file since: left alone and not counted.
    handled: HashSet<String>,
}

/// What a run found: a download, by its entries in the queue (one for each version that waits
/// for it), or a title.
#[derive(Debug, Clone)]
enum Target {
    Download { queue_ids: Vec<i64> },
    Title { title_id: i64 },
}

/// One thing of a run, as it is stored.
#[derive(Debug, Clone)]
struct Done {
    found: Found,
    outcome: Outcome,
    actions: Vec<ActionResult>,
    note: Option<String>,
}

/// What asked for a run.
#[derive(Debug, Clone, Copy)]
enum Asked {
    Schedule,
    /// A person, who may say whether it is a dry run; `was_dry` is what the rule said when
    /// they asked.
    Person {
        dry_run: Option<bool>,
        was_dry: bool,
    },
}

#[derive(Debug)]
struct Inner {
    core: Core,
    /// Held while a rule runs: one at a time.
    running: Mutex<()>,
    /// Held while the queue is sampled: the schedule and a run on request can both ask.
    sampling: Mutex<()>,
}

#[derive(Debug, Clone)]
pub struct Maintenance {
    inner: Arc<Inner>,
}

fn kind_of(row: &rule::Model) -> RuleKind {
    RuleKind::parse(&row.kind).unwrap_or_default()
}

/// A download of a requested title is running because of the request, and whoever asked is
/// waiting for it: rules for downloads do not keep their hands off it for that.
fn without_request_guard(kind: RuleKind, mut exclusions: Exclusions) -> Exclusions {
    if kind == RuleKind::Stalled {
        exclusions.active_requests = false;
    }
    exclusions
}

fn input_of(row: &rule::Model) -> RuleInput {
    let definition: Definition = serde_json::from_value(row.definition.clone()).unwrap_or_default();
    RuleInput {
        name: row.name.clone(),
        kind: kind_of(row),
        enabled: row.enabled,
        dry_run: row.dry_run,
        interval_minutes: row.interval_minutes,
        grace_hours: definition.grace_hours,
        combine: definition.combine,
        stalled: definition.stalled,
        cleanup: definition.cleanup,
        filters: definition.filters,
        exclusions: without_request_guard(kind_of(row), definition.exclusions),
        actions: definition.actions,
        add_import_exclusion: definition.add_import_exclusion,
    }
}

fn definition_of(input: &RuleInput) -> Definition {
    Definition {
        grace_hours: input.grace_hours,
        combine: input.combine,
        stalled: input.stalled.clone(),
        cleanup: input.cleanup.clone(),
        filters: input.filters.clone(),
        exclusions: input.exclusions.clone(),
        actions: input.actions.clone(),
        add_import_exclusion: input.add_import_exclusion,
    }
}

fn summary_of(row: run::Model) -> RunSummary {
    RunSummary {
        id: row.id,
        rule_id: row.rule_id,
        rule_name: row.rule_name,
        kind: RuleKind::parse(&row.kind).unwrap_or_default(),
        dry_run: row.dry_run,
        trigger: row.trigger,
        started_at: row.started_at,
        finished_at: row.finished_at,
        status: RunStatus::parse(&row.status),
        matched: row.matched,
        acted: row.acted,
        failed: row.failed,
        waiting: row.waiting,
        excluded: row.excluded,
        message: row.message,
    }
}

fn item_of(row: run_item::Model) -> RunItem {
    RunItem {
        id: row.id,
        subject: row.subject,
        title_id: row.title_id,
        name: row.name,
        reasons: serde_json::from_value(row.reasons).unwrap_or_default(),
        outcome: Outcome::parse(&row.outcome),
        actions: serde_json::from_value(row.actions).unwrap_or_default(),
        note: row.note,
    }
}

fn minutes_in(value: Option<i64>, what: &str) -> Result<()> {
    if let Some(minutes) = value
        && !(1..=MAX_WINDOW_MINUTES).contains(&minutes)
    {
        return Err(Error::invalid(format!("{what} is 1 to {MAX_WINDOW_MINUTES} minutes")));
    }
    Ok(())
}

fn days_in(value: Option<i64>, what: &str) -> Result<()> {
    if let Some(days) = value
        && !(0..=36_500).contains(&days)
    {
        return Err(Error::invalid(format!("{what} is 0 to 36500 days")));
    }
    Ok(())
}

/// A key as the candidate table holds it.
fn candidate_key(key: &str) -> String {
    key.chars().take(300).collect()
}

fn ids_of(title: &Title) -> TitleIds {
    TitleIds {
        tmdb: title.links.get("tmdb").cloned(),
        tvdb: title.links.get("tvdb").cloned(),
        imdb: title.links.get("imdb").cloned(),
        musicbrainz: title.links.get("musicbrainz").cloned(),
    }
}

fn server_kind(media_type: &str) -> MediaServerLibraryKind {
    if media_type == mediarr_tv::MEDIA_TYPE {
        MediaServerLibraryKind::Show
    } else {
        MediaServerLibraryKind::Movie
    }
}

fn named(title: &Title) -> String {
    match title.year {
        Some(year) => format!("{} ({year})", title.name),
        None => title.name.clone(),
    }
}

fn ok(action: Action, message: impl Into<String>) -> ActionResult {
    ActionResult { action, ok: true, message: Some(message.into()) }
}

fn failed(action: Action, message: impl std::fmt::Display) -> ActionResult {
    ActionResult { action, ok: false, message: Some(message.to_string()) }
}

impl Maintenance {
    pub fn new(core: Core) -> Self {
        Self { inner: Arc::new(Inner { core, running: Mutex::new(()), sampling: Mutex::new(()) }) }
    }

    fn core(&self) -> &Core {
        &self.inner.core
    }

    fn downloads(&self) -> Result<Arc<Downloads>> {
        self.core()
            .service::<Downloads>()
            .ok_or_else(|| Error::Internal("the download clients are not running".into()))
    }

    fn servers(&self) -> Option<Arc<MediaServers>> {
        self.core().service::<MediaServers>()
    }

    // ----- rules ---------------------------------------------------------------------------

    /// Whether rules can act right now, and what they can be about.
    pub async fn status(&self) -> Result<Status> {
        let watch_status = match self.servers() {
            Some(servers) => servers
                .list()
                .await
                .map_err(|e| Error::Internal(e.to_string()))?
                .iter()
                .any(|s| s.enabled && s.sync_watch_status),
            None => false,
        };
        let media_types = self
            .core()
            .media_types()
            .descriptors()
            .into_iter()
            .filter(|d| CLEANUP_TYPES.contains(&d.id.as_str()))
            .map(|d| MediaTypeOption { media_type: d.id, label: d.label })
            .collect();
        Ok(Status {
            safe_mode: self.core().fs().safe_mode(),
            recycle_bin: self.core().recycle_bin().is_set(),
            watch_status,
            media_types,
        })
    }

    async fn view(&self, row: rule::Model) -> Result<Rule> {
        let last = run::Entity::find()
            .filter(run::Column::RuleId.eq(row.id))
            .order_by_desc(run::Column::StartedAt)
            .order_by_desc(run::Column::Id)
            .one(self.core().db().conn())
            .await?;
        Ok(Rule {
            id: row.id,
            rule: input_of(&row),
            last_run_at: row.last_run_at,
            next_run_at: row.next_run_at,
            last_run: last.map(summary_of),
            created_at: row.created_at,
            updated_at: row.updated_at,
        })
    }

    async fn row(&self, id: i64) -> Result<rule::Model> {
        rule::Entity::find_by_id(id)
            .one(self.core().db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("maintenance rule {id}")))
    }

    pub async fn rules(&self) -> Result<Vec<Rule>> {
        let rows = rule::Entity::find().order_by_asc(rule::Column::Name).all(self.core().db().conn()).await?;
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            out.push(self.view(row).await?);
        }
        Ok(out)
    }

    pub async fn rule(&self, id: i64) -> Result<Rule> {
        let row = self.row(id).await?;
        self.view(row).await
    }

    async fn checked(&self, mut input: RuleInput, except: Option<i64>) -> Result<RuleInput> {
        input.name = input.name.trim().to_string();
        if input.name.is_empty() || input.name.chars().count() > 200 {
            return Err(Error::invalid("a rule needs a name of at most 200 characters"));
        }
        let taken = rule::Entity::find()
            .filter(rule::Column::Name.eq(input.name.clone()))
            .one(self.core().db().conn())
            .await?
            .is_some_and(|other| Some(other.id) != except);
        if taken {
            return Err(Error::conflict(format!("a rule called {} exists already", input.name)));
        }
        if !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&input.interval_minutes) {
            return Err(Error::invalid(format!(
                "a rule runs every {MIN_INTERVAL_MINUTES} to {MAX_INTERVAL_MINUTES} minutes"
            )));
        }
        if !(0..=MAX_GRACE_HOURS).contains(&input.grace_hours) {
            return Err(Error::invalid(format!("the grace period is 0 to {MAX_GRACE_HOURS} hours")));
        }
        let mut actions = input.actions.clone();
        actions.sort();
        actions.dedup();
        if actions.is_empty() {
            return Err(Error::invalid("a rule needs at least one action"));
        }
        if let Some(wrong) = actions.iter().find(|a| !a.applies_to(input.kind)) {
            return Err(Error::invalid(format!(
                "{} is not something a {} rule can do",
                wrong.label(),
                input.kind.as_str()
            )));
        }
        input.actions = actions;
        for media_type in &input.filters.media_types {
            if self.core().media_types().get(media_type).is_none() {
                return Err(Error::invalid(format!("there is no media type {media_type}")));
            }
            if input.kind == RuleKind::Cleanup && !CLEANUP_TYPES.contains(&media_type.as_str()) {
                return Err(Error::invalid(format!("titles of {media_type} cannot be cleaned up")));
            }
        }
        match input.kind {
            RuleKind::Stalled => {
                let c = &mut input.stalled;
                if !c.any_set() {
                    return Err(Error::invalid("a stalled-download rule needs at least one condition"));
                }
                minutes_in(c.no_progress_minutes, "the time without progress")?;
                minutes_in(c.no_peers_minutes, "the time without peers")?;
                minutes_in(c.metadata_minutes, "the time fetching metadata")?;
                if c.slow_below_kib.is_some() {
                    if c.slow_minutes == 0 {
                        c.slow_minutes = 30;
                    }
                    minutes_in(Some(c.slow_minutes), "the window the speed is averaged over")?;
                }
                if c.slow_below_kib.is_some_and(|k| k <= 0) {
                    return Err(Error::invalid("the slowest speed allowed is more than 0 KiB/s"));
                }
            }
            RuleKind::Cleanup => {
                let c = &mut input.cleanup;
                if !c.any_set() {
                    return Err(Error::invalid("a cleanup rule needs at least one condition"));
                }
                days_in(c.added_days, "the age")?;
                days_in(c.unwatched_days, "the time unwatched")?;
                for size in [c.size_above_gib, c.size_below_gib].into_iter().flatten() {
                    if !size.is_finite() || size < 0.0 {
                        return Err(Error::invalid("a size is a number of GiB, 0 or more"));
                    }
                }
                c.qualities =
                    c.qualities.iter().map(|q| q.trim().to_string()).filter(|q| !q.is_empty()).collect();
                if let Some(rating) = &mut c.rating {
                    rating.source = rating.source.trim().to_lowercase();
                    if rating.source.is_empty() || (rating.below.is_none() && rating.above.is_none()) {
                        return Err(Error::invalid("a rating condition needs a source and a bound"));
                    }
                    // A rule stored with another source can still be changed or switched off.
                    if !RATING_SOURCES.contains(&rating.source.as_str()) {
                        let stored = match except {
                            Some(id) => input_of(&self.row(id).await?).cleanup.rating,
                            None => None,
                        };
                        if stored.is_none_or(|stored| stored.source != rating.source) {
                            return Err(Error::invalid(format!(
                                "no film or series has a rating from {}; the sources are {}",
                                rating.source,
                                RATING_SOURCES.join(", ")
                            )));
                        }
                    }
                }
            }
        }
        days_in(input.exclusions.requested_within_days, "the request window")?;
        input.exclusions = without_request_guard(input.kind, input.exclusions);
        Ok(input)
    }

    pub async fn create(&self, input: RuleInput) -> Result<Rule> {
        self.core().events().allow_change()?;
        let input = self.checked(input, None).await?;
        let now = mediarr_db::now();
        let saved = rule::ActiveModel {
            name: Set(input.name.clone()),
            kind: Set(input.kind.as_str().to_string()),
            enabled: Set(input.enabled),
            dry_run: Set(input.dry_run),
            interval_minutes: Set(input.interval_minutes),
            definition: Set(serde_json::to_value(definition_of(&input)).unwrap_or(Value::Null)),
            last_run_at: Set(None),
            next_run_at: Set(Some(now + Duration::minutes(input.interval_minutes))),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        }
        .insert(self.core().db().conn())
        .await?;
        let view = self.view(saved).await?;
        self.core().events().publish(RULE_RESOURCE, EventAction::Created, Some(view.id), &view);
        Ok(view)
    }

    pub async fn update(&self, id: i64, input: RuleInput) -> Result<Rule> {
        self.core().events().allow_change()?;
        let row = self.row(id).await?;
        let input = self.checked(input, Some(id)).await?;
        if input.kind != kind_of(&row) {
            return Err(Error::invalid("a rule keeps its kind; make a new rule for the other kind"));
        }
        let next = row.last_run_at.unwrap_or(row.created_at) + Duration::minutes(input.interval_minutes);
        let other_actions = input_of(&row).actions != input.actions;
        let mut active: rule::ActiveModel = row.into();
        active.name = Set(input.name.clone());
        active.enabled = Set(input.enabled);
        active.dry_run = Set(input.dry_run);
        active.interval_minutes = Set(input.interval_minutes);
        active.definition = Set(serde_json::to_value(definition_of(&input)).unwrap_or(Value::Null));
        active.next_run_at = Set(Some(next));
        active.updated_at = Set(mediarr_db::now());
        let saved = active.update(self.core().db().conn()).await?;
        // With other actions there is something new to do to what was dealt with before.
        if other_actions {
            candidate::Entity::delete_many()
                .filter(candidate::Column::RuleId.eq(id))
                .filter(candidate::Column::ActedAt.is_not_null())
                .exec(self.core().db().conn())
                .await?;
        }
        let view = self.view(saved).await?;
        self.core().events().publish(RULE_RESOURCE, EventAction::Updated, Some(id), &view);
        Ok(view)
    }

    /// Deletes a rule. Its runs stay in the history.
    pub async fn delete(&self, id: i64) -> Result<()> {
        self.core().events().allow_change()?;
        self.row(id).await?;
        self.core()
            .db()
            .write(|txn| async move {
                candidate::Entity::delete_many().filter(candidate::Column::RuleId.eq(id)).exec(&*txn).await?;
                rule::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.core().events().deleted(RULE_RESOURCE, id);
        Ok(())
    }

    // ----- runs ----------------------------------------------------------------------------

    /// Runs newest first: of one rule or of all, only dry runs or only real ones or both.
    pub async fn runs(
        &self,
        paging: Paging,
        rule_id: Option<i64>,
        dry_run: Option<bool>,
    ) -> Result<Page<RunSummary>> {
        let mut select = run::Entity::find();
        if let Some(rule_id) = rule_id {
            select = select.filter(run::Column::RuleId.eq(rule_id));
        }
        if let Some(dry_run) = dry_run {
            select = select.filter(run::Column::DryRun.eq(dry_run));
        }
        let total = select.clone().count(self.core().db().conn()).await?;
        let rows = select
            .order_by_desc(run::Column::StartedAt)
            .order_by_desc(run::Column::Id)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.core().db().conn())
            .await?;
        Ok(paging.page_of(total, rows.into_iter().map(summary_of).collect()))
    }

    pub async fn run_detail(&self, id: i64) -> Result<RunDetail> {
        let row = run::Entity::find_by_id(id)
            .one(self.core().db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("maintenance run {id}")))?;
        let items = run_item::Entity::find()
            .filter(run_item::Column::RunId.eq(id))
            .order_by_asc(run_item::Column::Id)
            .all(self.core().db().conn())
            .await?;
        Ok(RunDetail { run: summary_of(row), items: items.into_iter().map(item_of).collect() })
    }

    /// One page of what a run found, in the order it was found.
    pub async fn run_items(&self, id: i64, paging: Paging) -> Result<Page<RunItem>> {
        run::Entity::find_by_id(id)
            .one(self.core().db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("maintenance run {id}")))?;
        let select = run_item::Entity::find().filter(run_item::Column::RunId.eq(id));
        let total = select.clone().count(self.core().db().conn()).await?;
        let rows = select
            .order_by_asc(run_item::Column::Id)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.core().db().conn())
            .await?;
        Ok(paging.page_of(total, rows.into_iter().map(item_of).collect()))
    }

    /// Removes old runs: of each rule the newest are kept, and for a while longer every real
    /// run that did something. Says how many were removed.
    pub(crate) async fn trim_runs(&self) -> Result<usize> {
        let runs: Vec<(i64, i64, bool, i32, i32, DateTime<Utc>)> = run::Entity::find()
            .select_only()
            .column(run::Column::Id)
            .column(run::Column::RuleId)
            .column(run::Column::DryRun)
            .column(run::Column::Acted)
            .column(run::Column::Failed)
            .column(run::Column::StartedAt)
            .order_by_desc(run::Column::StartedAt)
            .order_by_desc(run::Column::Id)
            .into_tuple()
            .all(self.core().db().conn())
            .await?;
        let since = mediarr_db::now() - Duration::days(KEPT_ACTING_DAYS);
        let mut seen: HashMap<i64, usize> = HashMap::new();
        let mut old = Vec::new();
        for (id, rule_id, dry_run, acted, failed, started_at) in runs {
            let newer = seen.entry(rule_id).or_default();
            *newer += 1;
            let did_something = !dry_run && (acted > 0 || failed > 0) && started_at > since;
            if *newer > KEPT_RUNS && !did_something {
                old.push(id);
            }
        }
        // A few at a time: a run can have very many items, and others want to write too.
        for chunk in old.chunks(20) {
            self.delete_runs(chunk.to_vec()).await?;
        }
        Ok(old.len())
    }

    async fn delete_runs(&self, ids: Vec<i64>) -> Result<()> {
        let ids = &ids;
        self.core()
            .db()
            .write(|txn| async move {
                for chunk in ids.chunks(500) {
                    run_item::Entity::delete_many()
                        .filter(run_item::Column::RunId.is_in(chunk.to_vec()))
                        .exec(&*txn)
                        .await?;
                    run::Entity::delete_many()
                        .filter(run::Column::Id.is_in(chunk.to_vec()))
                        .exec(&*txn)
                        .await?;
                }
                Ok::<_, Error>(())
            })
            .await
    }

    /// Deletes the stored runs of a rule, or every run.
    pub async fn clear_runs(&self, rule_id: Option<i64>) -> Result<()> {
        self.core().events().allow_change()?;
        let mut runs = run::Entity::find().select_only().column(run::Column::Id);
        if let Some(rule_id) = rule_id {
            runs = runs.filter(run::Column::RuleId.eq(rule_id));
        }
        let ids: Vec<i64> = runs.into_tuple().all(self.core().db().conn()).await?;
        self.delete_runs(ids).await?;
        self.core().events().publish(RUN_RESOURCE, EventAction::Sync, None, &Value::Null);
        Ok(())
    }

    /// What the scheduled command does: takes a look at the queue's downloads, then runs
    /// every enabled rule whose time has come.
    pub async fn tick(&self) -> Result<String> {
        self.tick_for(None).await
    }

    /// [`Self::tick`] as a command, which can be asked to stop.
    pub(crate) async fn tick_for(&self, command: Option<&CommandContext>) -> Result<String> {
        if let Err(error) = self.sample().await {
            tracing::warn!(%error, "the queue could not be looked at for stalled downloads");
        }
        let now = mediarr_db::now();
        let due = rule::Entity::find()
            .filter(rule::Column::Enabled.eq(true))
            .order_by_asc(rule::Column::Id)
            .all(self.core().db().conn())
            .await?
            .into_iter()
            .filter(|r| r.next_run_at.is_none_or(|next| next <= now))
            .collect::<Vec<_>>();
        let mut lines = Vec::new();
        for row in due {
            if command.is_some_and(CommandContext::is_cancelled) {
                break;
            }
            match self.run_rule(row.id, Asked::Schedule, command).await {
                Ok(Some(detail)) => lines.push(format!("{}: {}", row.name, detail.run.message)),
                Ok(None) => {}
                Err(error) => lines.push(format!("{}: {error}", row.name)),
            }
        }
        Ok(if lines.is_empty() { "No rule was due".into() } else { lines.join("; ") })
    }

    /// Runs a rule now; `dry_run` overrides the rule's own setting for this run.
    pub async fn run_now(&self, id: i64, request: RunRequest) -> Result<RunDetail> {
        let row = self.row(id).await?;
        let dry_run = request.dry_run.unwrap_or(row.dry_run);
        let input = input_of(&row);
        if !dry_run && self.core().fs().safe_mode() && input.actions.iter().any(|a| a.deletes()) {
            return Err(Error::conflict(
                "Safe mode is on and this rule deletes: only a dry run can be done. Turn safe mode off to let it act.",
            ));
        }
        if !dry_run {
            self.core().events().allow_change()?;
        }
        let asked = Asked::Person { dry_run: request.dry_run, was_dry: row.dry_run };
        self.run_rule(id, asked, None)
            .await?
            .ok_or_else(|| Error::not_found(format!("maintenance rule {id}")))
    }

    /// Why a run must not act on anything more, when it must not.
    async fn stop_reason(&self, row: &rule::Model, command: Option<&CommandContext>) -> Option<String> {
        if command.is_some_and(CommandContext::is_cancelled) {
            return Some("the run was stopped".into());
        }
        match self.row(row.id).await {
            Ok(now) if now.updated_at == row.updated_at => None,
            Ok(_) | Err(Error::NotFound(_)) => Some("the rule was changed or deleted while it ran".into()),
            Err(error) => Some(format!("the rule could not be read again: {error}")),
        }
    }

    /// Runs a rule as it is when its turn has come: another rule may have been running for a
    /// long while, and this one changed meanwhile. Nothing, for a scheduled run of a rule that
    /// is gone, switched off or no longer due.
    async fn run_rule(
        &self,
        id: i64,
        asked: Asked,
        command: Option<&CommandContext>,
    ) -> Result<Option<RunDetail>> {
        let _one_at_a_time = self.inner.running.lock().await;
        let row = match (self.row(id).await, asked) {
            (Ok(row), Asked::Schedule)
                if !row.enabled || row.next_run_at.is_some_and(|next| next > mediarr_db::now()) =>
            {
                return Ok(None);
            }
            (Err(Error::NotFound(_)), Asked::Schedule) => return Ok(None),
            (row, _) => row?,
        };
        let input = input_of(&row);
        let (dry_run, trigger) = match asked {
            Asked::Schedule => (row.dry_run, "scheduled"),
            // Unless the person said which, a rule that was a dry run when they asked, or is
            // one now, only reports.
            Asked::Person { dry_run, was_dry } => (dry_run.unwrap_or(was_dry || row.dry_run), "manual"),
        };
        let started = mediarr_db::now();
        let refused = !dry_run && input.actions.iter().any(|a| a.deletes()) && self.core().fs().safe_mode();
        // Asked first, so that the queue is not older than this. After a start it is empty until the
        // clients have answered, which says nothing about their downloads yet.
        let answered: Option<HashSet<i64>> = match (input.kind, self.downloads()) {
            (RuleKind::Stalled, Ok(downloads)) => {
                Some(downloads.client_answers().await.into_keys().collect())
            }
            _ => None,
        };
        let found = match input.kind {
            RuleKind::Stalled => self.stalled_found(&input, started).await.map(|found| (found, None)),
            RuleKind::Cleanup => self.cleanup_found(&input, started, !dry_run && !refused).await,
        };
        let (status, done, message) = match found {
            Err(error) => {
                (RunStatus::Failed, Vec::new(), format!("The rule could not look at everything: {error}"))
            }
            Ok((found, note)) => {
                let remembered = self.grace(row.id, &input, &found, answered.as_ref(), started).await?;
                let waiting = &remembered.waiting;
                let mut done = Vec::with_capacity(found.len());
                let mut stopped: Option<String> = None;
                let mut handled = 0;
                for item in found {
                    if item.excluded.is_none() && remembered.handled.contains(&item.key) {
                        handled += 1;
                        continue;
                    }
                    let acts =
                        !dry_run && !refused && item.excluded.is_none() && !waiting.contains_key(&item.key);
                    if acts && stopped.is_none() {
                        stopped = self.stop_reason(&row, command).await;
                    }
                    done.push(match &stopped {
                        Some(why) if acts => Done {
                            found: item,
                            outcome: Outcome::Refused,
                            actions: Vec::new(),
                            note: Some(format!("not done: {why}")),
                        },
                        _ => self.decide(&input, item, waiting, dry_run, refused).await,
                    });
                    // Kept at once, so that a restart in the middle of a run does not forget it.
                    if let Some(acted) = done.last().filter(|d| d.outcome == Outcome::Acted) {
                        self.remember_acted(row.id, &acted.found.key).await?;
                    }
                }
                let status = if refused { RunStatus::Refused } else { RunStatus::Completed };
                let mut message = Self::message(&input, &done, dry_run, refused);
                if handled > 0 {
                    message.push_str(&format!(", {handled} dealt with before"));
                }
                if let Some(why) = stopped {
                    message.push_str(&format!(", stopped: {why}"));
                }
                if let Some(note) = note {
                    message.push_str(&format!(", {note}"));
                }
                (status, done, message)
            }
        };
        let finished = mediarr_db::now();
        let count = |outcome: Outcome| done.iter().filter(|d| d.outcome == outcome).count() as i32;
        let summary = run::ActiveModel {
            rule_id: Set(row.id),
            rule_name: Set(row.name.clone()),
            kind: Set(row.kind.clone()),
            dry_run: Set(dry_run),
            trigger: Set(trigger.to_string()),
            started_at: Set(started),
            finished_at: Set(finished),
            status: Set(status.as_str().to_string()),
            matched: Set(done.iter().filter(|d| d.outcome != Outcome::Excluded).count() as i32),
            acted: Set(count(Outcome::Acted) + count(Outcome::WouldAct)),
            failed: Set(count(Outcome::Failed)),
            waiting: Set(count(Outcome::Waiting)),
            excluded: Set(count(Outcome::Excluded)),
            message: Set(message.clone()),
            ..Default::default()
        };
        let rule_id = row.id;
        let next = finished + Duration::minutes(row.interval_minutes);
        let scheduled = trigger == "scheduled";
        let (summary, done_ref) = (&summary, &done);
        let run_id = self
            .core()
            .db()
            .write(|txn| async move {
                let saved = summary.clone().insert(&*txn).await?;
                for chunk in done_ref.chunks(200) {
                    let rows = chunk.iter().map(|d| run_item::ActiveModel {
                        run_id: Set(saved.id),
                        subject: Set(d.found.subject.to_string()),
                        subject_key: Set(d.found.key.chars().take(300).collect()),
                        title_id: Set(d.found.title_id),
                        name: Set(d.found.name.chars().take(500).collect()),
                        reasons: Set(serde_json::to_value(&d.found.reasons).unwrap_or(Value::Null)),
                        outcome: Set(d.outcome.as_str().to_string()),
                        actions: Set(serde_json::to_value(&d.actions).unwrap_or(Value::Null)),
                        note: Set(d.note.clone()),
                        ..Default::default()
                    });
                    run_item::Entity::insert_many(rows).exec(&*txn).await?;
                }
                if let Some(rule) = rule::Entity::find_by_id(rule_id).one(&*txn).await? {
                    // A run on request leaves the schedule as it is.
                    let reschedule = scheduled || rule.next_run_at.is_none();
                    let mut active: rule::ActiveModel = rule.into();
                    active.last_run_at = Set(Some(finished));
                    if reschedule {
                        active.next_run_at = Set(Some(next));
                    }
                    active.update(&*txn).await?;
                }
                Ok::<_, Error>(saved.id)
            })
            .await?;
        let detail = self.run_detail(run_id).await?;
        self.core().events().publish(RUN_RESOURCE, EventAction::Created, Some(run_id), &detail.run);
        if let Ok(view) = self.rule(rule_id).await {
            self.core().events().publish(RULE_RESOURCE, EventAction::Updated, Some(rule_id), &view);
        }
        if !dry_run && !refused && input.actions.contains(&Action::Notify) {
            self.notify(&input, &done);
        }
        tracing::info!(rule = %row.name, dry_run, status = status.as_str(), "{message}");
        Ok(Some(detail))
    }

    fn message(input: &RuleInput, done: &[Done], dry_run: bool, refused: bool) -> String {
        let count = |outcome: Outcome| done.iter().filter(|d| d.outcome == outcome).count();
        let noun = if input.kind == RuleKind::Stalled { "download" } else { "title" };
        let plural = |n: usize| if n == 1 { noun.to_string() } else { format!("{noun}s") };
        let mut parts = Vec::new();
        if refused {
            let n = count(Outcome::Refused);
            parts.push(format!("Safe mode is on: {n} {} would have been acted on", plural(n)));
        } else if dry_run {
            let n = count(Outcome::WouldAct);
            parts.push(format!("Dry run: {n} {} would be acted on", plural(n)));
        } else {
            let n = count(Outcome::Acted);
            parts.push(format!("{n} {} acted on", plural(n)));
            let failed = count(Outcome::Failed);
            if failed > 0 {
                parts.push(format!("{failed} failed"));
            }
        }
        let waiting = count(Outcome::Waiting);
        if waiting > 0 {
            parts.push(format!("{waiting} in their grace period"));
        }
        let excluded = count(Outcome::Excluded);
        if excluded > 0 {
            parts.push(format!("{excluded} excluded"));
        }
        parts.join(", ")
    }

    fn notify(&self, input: &RuleInput, done: &[Done]) {
        let acted: Vec<&Done> =
            done.iter().filter(|d| matches!(d.outcome, Outcome::Acted | Outcome::Failed)).collect();
        if acted.is_empty() {
            return;
        }
        let lines = acted
            .iter()
            .map(|d| {
                let what: Vec<String> = d
                    .actions
                    .iter()
                    .filter(|a| a.action != Action::Notify)
                    .map(|a| {
                        if a.ok {
                            a.action.label().to_string()
                        } else {
                            format!("{} failed: {}", a.action.label(), a.message.clone().unwrap_or_default())
                        }
                    })
                    .collect();
                format!("{} — {} ({})", d.found.name, d.found.reasons.join("; "), what.join(", "))
            })
            .collect();
        let failed = acted.iter().filter(|d| d.outcome == Outcome::Failed).count();
        let noun = if input.kind == RuleKind::Stalled { "download" } else { "title" };
        let subject = if failed > 0 {
            format!("{} {noun}(s) handled, {failed} with failures", acted.len())
        } else {
            format!("{} {noun}(s) handled", acted.len())
        };
        self.core().events().announce(Body::Maintenance { source: input.name.clone(), subject, lines });
    }

    /// Which of what was found is still in its grace period, and which the rule has dealt
    /// with already. What matches is remembered from the first time it matched; what no longer
    /// matches is forgotten, so its grace starts over. Something dealt with starts over too
    /// when a newer file arrives. A download that is not found because its client is not among those
    /// that have `answered` since the start stays remembered for a day, as long as its looks are.
    async fn grace(
        &self,
        rule_id: i64,
        input: &RuleInput,
        found: &[Found],
        answered: Option<&HashSet<i64>>,
        now: DateTime<Utc>,
    ) -> Result<Remembered> {
        let forgotten = now - Duration::minutes(MAX_WINDOW_MINUTES);
        let unheard = |c: &candidate::Model| {
            let client = c.subject_key.split_once(':').and_then(|(client, _)| client.parse::<i64>().ok());
            c.last_matched_at >= forgotten
                && answered.zip(client).is_some_and(|(answered, client)| !answered.contains(&client))
        };
        let unheard = &unheard;
        let (firsts, handled) = self
            .core()
            .db()
            .write(|txn| async move {
                let known = candidate::Entity::find()
                    .filter(candidate::Column::RuleId.eq(rule_id))
                    .all(&*txn)
                    .await?;
                let listed: HashMap<String, &Found> =
                    found.iter().map(|f| (candidate_key(&f.key), f)).collect();
                let (kept, known): (Vec<_>, Vec<_>) =
                    known.into_iter().partition(|c| !listed.contains_key(&c.subject_key) && unheard(c));
                let kept: Vec<i64> = kept.into_iter().map(|c| c.id).collect();
                // What was dealt with is remembered while an exclusion keeps it, too.
                let gone: Vec<i64> = known
                    .iter()
                    .filter(|c| {
                        listed
                            .get(&c.subject_key)
                            .is_none_or(|f| f.excluded.is_some() && c.acted_at.is_none())
                    })
                    .map(|c| c.id)
                    .collect();
                for chunk in gone.chunks(500) {
                    candidate::Entity::delete_many()
                        .filter(candidate::Column::Id.is_in(chunk.to_vec()))
                        .exec(&*txn)
                        .await?;
                }
                candidate::Entity::update_many()
                    .col_expr(candidate::Column::LastMatchedAt, Expr::value(now))
                    .filter(candidate::Column::RuleId.eq(rule_id))
                    .filter(candidate::Column::Id.is_not_in(kept))
                    .exec(&*txn)
                    .await?;
                let mut firsts = HashMap::new();
                let mut handled = HashSet::new();
                let mut new = Vec::new();
                let mut again = Vec::new();
                let known: HashMap<&str, &candidate::Model> =
                    known.iter().map(|c| (c.subject_key.as_str(), c)).collect();
                for item in found.iter().filter(|f| f.excluded.is_none()) {
                    let key = candidate_key(&item.key);
                    let first = match known.get(key.as_str()) {
                        Some(row) => match row.acted_at {
                            None => row.first_matched_at,
                            Some(acted) if item.newest_file.is_some_and(|added| added > acted) => {
                                again.push(row.id);
                                now
                            }
                            Some(_) => {
                                handled.insert(item.key.clone());
                                continue;
                            }
                        },
                        None => {
                            new.push(candidate::ActiveModel {
                                rule_id: Set(rule_id),
                                subject_key: Set(key),
                                first_matched_at: Set(now),
                                last_matched_at: Set(now),
                                acted_at: Set(None),
                                ..Default::default()
                            });
                            now
                        }
                    };
                    firsts.insert(item.key.clone(), first);
                }
                for chunk in again.chunks(500) {
                    candidate::Entity::update_many()
                        .col_expr(candidate::Column::FirstMatchedAt, Expr::value(now))
                        .col_expr(candidate::Column::ActedAt, Expr::value(Option::<DateTime<Utc>>::None))
                        .filter(candidate::Column::Id.is_in(chunk.to_vec()))
                        .exec(&*txn)
                        .await?;
                }
                while !new.is_empty() {
                    let rest = new.split_off(new.len().min(200));
                    candidate::Entity::insert_many(new).exec(&*txn).await?;
                    new = rest;
                }
                Ok::<_, Error>((firsts, handled))
            })
            .await?;
        let grace = Duration::hours(input.grace_hours);
        let waiting = firsts
            .into_iter()
            .filter(|(_, first)| now - *first < grace)
            .map(|(key, first)| (key, first + grace))
            .collect();
        Ok(Remembered { waiting, handled })
    }

    async fn remember_acted(&self, rule_id: i64, key: &str) -> Result<()> {
        candidate::Entity::update_many()
            .col_expr(candidate::Column::ActedAt, Expr::value(Some(mediarr_db::now())))
            .filter(candidate::Column::RuleId.eq(rule_id))
            .filter(candidate::Column::SubjectKey.eq(candidate_key(key)))
            .exec(self.core().db().conn())
            .await?;
        Ok(())
    }

    async fn decide(
        &self,
        input: &RuleInput,
        found: Found,
        waiting: &HashMap<String, DateTime<Utc>>,
        dry_run: bool,
        refused: bool,
    ) -> Done {
        if let Some(why) = found.excluded.clone() {
            return Done { found, outcome: Outcome::Excluded, actions: Vec::new(), note: Some(why) };
        }
        if let Some(until) = waiting.get(&found.key) {
            let note = format!("in its grace period until {}", until.format("%Y-%m-%d %H:%M UTC"));
            return Done { found, outcome: Outcome::Waiting, actions: Vec::new(), note: Some(note) };
        }
        let planned: Vec<ActionResult> =
            input.actions.iter().map(|a| ActionResult { action: *a, ok: true, message: None }).collect();
        if refused {
            let note = "safe mode is on, so nothing was done".to_string();
            return Done { found, outcome: Outcome::Refused, actions: planned, note: Some(note) };
        }
        if dry_run {
            return Done { found, outcome: Outcome::WouldAct, actions: planned, note: None };
        }
        let actions = match &found.target {
            Target::Download { queue_ids } => self.act_on_download(input, queue_ids).await,
            Target::Title { title_id } => match self.title(*title_id).await {
                Ok(title) => self.act_on_title(input, &title).await,
                Err(error) => input.actions.iter().map(|a| failed(*a, &error)).collect(),
            },
        };
        let outcome = if actions.iter().all(|a| a.ok) { Outcome::Acted } else { Outcome::Failed };
        Done { found, outcome, actions, note: None }
    }

    // ----- stalled downloads ---------------------------------------------------------------

    async fn queue(&self) -> Result<Vec<QueueItem>> {
        let downloads = self.downloads()?;
        let mut out = Vec::new();
        let mut page = 1;
        loop {
            let paging = Paging::new(page, mediarr_core::paging::MAX_PAGE_SIZE)?;
            let found =
                downloads.queue(paging, None, false).await.map_err(|e| Error::Internal(e.to_string()))?;
            let got = found.records.len();
            out.extend(found.records);
            if got == 0 || out.len() as u64 >= found.total {
                break;
            }
            page += 1;
        }
        // The queue also lists releases that wait to be grabbed. They have negative ids and no
        // download yet, so there is nothing to look at. An entry can move from one page to the
        // next between two readings.
        let mut seen = HashSet::new();
        out.retain(|item| item.id >= 0 && !item.download_id.is_empty() && seen.insert(item.id));
        Ok(out)
    }

    /// The longest time between two looks at a download that still counts as watching it: a
    /// few rounds of the schedule, so that one late round does not start everything over. New
    /// things are seen as often as the clients are asked, when that is less often.
    async fn max_sample_gap(&self) -> Duration {
        let mut every = 0;
        for task in [COMMAND, mediarr_downloads::tasks::REFRESH] {
            every = self.core().scheduler().get(task).await.map_or(0, |task| task.interval_secs).max(every);
        }
        Duration::seconds(every.saturating_mul(3).max(15 * 60))
    }

    /// Takes one more look at each download in the queue and keeps what it saw. A look is as
    /// old as the client's answer: while a client cannot be reached the queue goes on showing
    /// what it last said, and seeing that again is no look at the download. However short it
    /// was, a time without answers between two looks is not held against the download.
    async fn sample(&self) -> Result<()> {
        let _one_at_a_time = self.inner.sampling.lock().await;
        // Asked first, so that what the queue shows is not older than this.
        let answers = self.downloads()?.client_answers().await;
        let items = self.queue().await?;
        let max_gap = self.max_sample_gap().await;
        let (items, answers) = (&items, &answers);
        let forgotten = mediarr_db::now() - Duration::minutes(MAX_WINDOW_MINUTES);
        self.core()
            .db()
            .write(|txn| async move {
                let known = download_watch::Entity::find().all(&*txn).await?;
                let present = stalled::keys(items);
                let mut by_key: HashMap<String, download_watch::Model> = HashMap::new();
                for row in known {
                    let key = format!("{}:{}", row.client_id, row.download_id);
                    // After a start the queue is empty until the clients have answered, which says
                    // nothing about their downloads yet.
                    let answered = answers.contains_key(&row.client_id);
                    if present.contains(&key) {
                        by_key.insert(key, row);
                    } else if answered || row.sampled_at < forgotten {
                        download_watch::Entity::delete_by_id(row.id).exec(&*txn).await?;
                    }
                }
                for (key, item) in stalled::by_key(items) {
                    let Some(answered) = answers.get(&item.download_client_id) else { continue };
                    let at = answered.last;
                    match by_key.remove(&key) {
                        Some(row) if row.sampled_at == at => {}
                        Some(row) => {
                            let previous = stalled::parse_samples(&row.samples);
                            let watched = answered.since <= row.sampled_at;
                            let samples = stalled::next_samples(previous, item, at, max_gap, watched);
                            let restarted = samples.len() <= 1;
                            let mut active: download_watch::ActiveModel = row.into();
                            active.samples = Set(serde_json::to_value(&samples).unwrap_or(Value::Null));
                            active.sampled_at = Set(at);
                            if restarted {
                                active.first_seen_at = Set(at);
                            }
                            active.update(&*txn).await?;
                        }
                        None => {
                            let samples = stalled::next_samples(Vec::new(), item, at, max_gap, true);
                            download_watch::ActiveModel {
                                client_id: Set(item.download_client_id),
                                download_id: Set(item.download_id.chars().take(300).collect()),
                                first_seen_at: Set(at),
                                sampled_at: Set(at),
                                samples: Set(serde_json::to_value(&samples).unwrap_or(Value::Null)),
                                ..Default::default()
                            }
                            .insert(&*txn)
                            .await?;
                        }
                    }
                }
                Ok::<_, Error>(())
            })
            .await
    }

    async fn stalled_found(&self, input: &RuleInput, now: DateTime<Utc>) -> Result<Vec<Found>> {
        self.sample().await?;
        let items = self.queue().await?;
        let samples: HashMap<String, Vec<Sample>> = download_watch::Entity::find()
            .all(self.core().db().conn())
            .await?
            .into_iter()
            .map(|row| {
                (format!("{}:{}", row.client_id, row.download_id), stalled::parse_samples(&row.samples))
            })
            .collect();
        let title_ids: Vec<i64> = items.iter().filter_map(|i| i.title_id).collect();
        let titles: HashMap<i64, Title> =
            self.core().library().titles(&title_ids).await?.into_iter().map(|t| (t.id, t)).collect();
        let requests = self.requests(&title_ids).await?;
        let tag_names = self.tag_names().await?;
        let max_gap = self.max_sample_gap().await;
        let filters = &input.filters;
        let empty_files = Vec::new();
        let no_requests = Vec::new();
        let title_filters = !filters.include_tags.is_empty()
            || !filters.exclude_tags.is_empty()
            || !filters.root_folders.is_empty()
            || !filters.profiles.is_empty()
            || filters.monitored.is_some();
        // Why the rule matches an entry of the queue, when it does.
        let reasons_of = |item: &QueueItem| {
            if !filters.media_types.is_empty()
                && !item.media_type.as_ref().is_some_and(|m| filters.media_types.contains(m))
            {
                return None;
            }
            if !filters.download_clients.is_empty()
                && !filters.download_clients.contains(&item.download_client_id)
            {
                return None;
            }
            if title_filters {
                let title = item.title_id.and_then(|id| titles.get(&id))?;
                let requests = requests.get(&title.id).unwrap_or(&no_requests);
                let facts = TitleFacts { title, files: &empty_files, requests, watches: None };
                if !cleanup::passes(filters, &facts) {
                    return None;
                }
            }
            // How a download is doing whose client has not answered for a while, nobody knows.
            let seen = samples
                .get(&stalled::key_of(item))
                .filter(|seen| seen.last().is_some_and(|last| now - last.at <= max_gap))
                .map(Vec::as_slice)
                .unwrap_or(&[]);
            stalled::matches(&input.stalled, input.combine, item, seen)
        };
        let mut out: Vec<Found> = Vec::new();
        // Where each download is in `out`: several versions can wait for one.
        let mut places: HashMap<String, usize> = HashMap::new();
        // Downloads that a version waits for which the rule does not match.
        let mut needed: HashSet<String> = HashSet::new();
        for item in &items {
            let key = stalled::key_of(item);
            let Some(reasons) = reasons_of(item) else {
                if !item.tracked_state.is_finished() {
                    needed.insert(key);
                }
                continue;
            };
            let excluded = item.title_id.and_then(|id| titles.get(&id)).and_then(|title| {
                let mut tags = title.tags.clone();
                title.versions.iter().for_each(|v| tags.extend(v.tags.iter().copied()));
                let requests = requests.get(&title.id).unwrap_or(&no_requests);
                cleanup::excluded(&input.exclusions, title.id, &tags, requests, &tag_names, now)
            });
            if let Some(same) = places.get(&key).and_then(|place| out.get_mut(*place)) {
                for reason in reasons {
                    if !same.reasons.contains(&reason) {
                        same.reasons.push(reason);
                    }
                }
                same.excluded = same.excluded.take().or(excluded);
                if let Target::Download { queue_ids } = &mut same.target {
                    queue_ids.push(item.id);
                }
                continue;
            }
            let name = match &item.title_name {
                Some(title_name) => format!("{} ({title_name})", item.title),
                None => item.title.clone(),
            };
            places.insert(key.clone(), out.len());
            out.push(Found {
                subject: "download",
                key,
                title_id: item.title_id,
                name,
                reasons,
                excluded,
                newest_file: None,
                target: Target::Download { queue_ids: vec![item.id] },
            });
        }
        // Out of the client, it is gone for every version.
        if input.actions.contains(&Action::RemoveFromClient) {
            for found in out.iter_mut().filter(|found| needed.contains(&found.key)) {
                found.excluded.get_or_insert_with(|| {
                    "another title or version that this rule does not match still waits for this download"
                        .into()
                });
            }
        }
        Ok(out)
    }

    /// Acts on a download for each version that waits for it. The first removal from the
    /// client is that of all, and each version has a search of its own.
    async fn act_on_download(&self, input: &RuleInput, queue_ids: &[i64]) -> Vec<ActionResult> {
        let mut out: Vec<ActionResult> = Vec::new();
        for queue_id in queue_ids {
            for result in self.act_on_queue_entry(input, *queue_id).await {
                match out.iter_mut().find(|said| said.action == result.action) {
                    Some(said) if said.ok => *said = result,
                    Some(_) => {}
                    None => out.push(result),
                }
            }
            // Still in the client, and in the queue for each version: left for the next run.
            if out.iter().any(|result| !result.ok && result.action == Action::RemoveFromClient) {
                break;
            }
        }
        out
    }

    async fn act_on_queue_entry(&self, input: &RuleInput, queue_id: i64) -> Vec<ActionResult> {
        let has = |a: Action| input.actions.contains(&a);
        let mut out = Vec::new();
        let downloads = match self.downloads() {
            Ok(downloads) => downloads,
            Err(error) => {
                return input.actions.iter().map(|a| failed(*a, &error)).collect();
            }
        };
        // What it was grabbed for, kept before the entry leaves the queue.
        let grab = if has(Action::Research) { Some(downloads.grab_of(queue_id).await) } else { None };
        if has(Action::Blocklist) || has(Action::RemoveFromClient) {
            let removal = QueueRemoval {
                remove_from_client: has(Action::RemoveFromClient),
                blocklist: has(Action::Blocklist),
                skip_redownload: true,
                change_category: false,
            };
            match downloads.remove_from_queue(queue_id, removal).await {
                Ok(()) => {
                    if has(Action::RemoveFromClient) {
                        out.push(ok(Action::RemoveFromClient, "removed from the client with its data"));
                    }
                    if has(Action::Blocklist) {
                        out.push(ok(Action::Blocklist, "the release is blocklisted"));
                    }
                }
                Err(error) => {
                    for action in [Action::RemoveFromClient, Action::Blocklist] {
                        if has(action) {
                            out.push(failed(action, &error));
                        }
                    }
                    return out;
                }
            }
        }
        if let Some(grab) = grab {
            let result = match grab {
                Ok(grab) => downloads.search_instead_of(&grab).await,
                Err(error) => Err(error),
            };
            out.push(match result {
                Ok(()) => ok(Action::Research, "searching for another release"),
                Err(error) => failed(Action::Research, error),
            });
        }
        if has(Action::Notify) {
            out.push(ok(Action::Notify, "in the notification"));
        }
        out
    }

    // ----- library cleanup -----------------------------------------------------------------

    async fn tag_names(&self) -> Result<BTreeMap<i64, String>> {
        Ok(self.core().tags().list().await?.into_iter().map(|t| (t.id, t.label)).collect())
    }

    /// The ids of every title of a media type, in the order of the titles' names: the order a
    /// report lists them in.
    async fn title_ids_by_name(&self, media_type: &str) -> Result<Vec<i64>> {
        Ok(title::Entity::find()
            .select_only()
            .column(title::Column::Id)
            .filter(title::Column::MediaType.eq(media_type))
            .order_by_asc(title::Column::SortKey)
            .order_by_asc(title::Column::Id)
            .into_tuple()
            .all(self.core().db().conn())
            .await?)
    }

    /// A title as it is now, without its items.
    async fn title(&self, id: i64) -> Result<Title> {
        self.core()
            .library()
            .titles(&[id])
            .await?
            .pop()
            .ok_or_else(|| Error::not_found(format!("title {id}")))
    }

    /// The requests made for each of the titles, with who made them.
    async fn requests(&self, title_ids: &[i64]) -> Result<HashMap<i64, Vec<RequestFact>>> {
        use mediarr_users::entity::{request, user};
        let mut out: HashMap<i64, Vec<RequestFact>> = HashMap::new();
        if title_ids.is_empty() {
            return Ok(out);
        }
        let users: HashMap<i64, String> = user::Entity::find()
            .all(self.core().db().conn())
            .await?
            .into_iter()
            .map(|u| (u.id, u.display_name.clone().filter(|d| !d.trim().is_empty()).unwrap_or(u.username)))
            .collect();
        let mut ids = title_ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        for chunk in ids.chunks(500) {
            let rows = request::Entity::find()
                .filter(request::Column::TitleId.is_in(chunk.to_vec()))
                .all(self.core().db().conn())
                .await?;
            for row in rows {
                let Some(title_id) = row.title_id else { continue };
                out.entry(title_id).or_default().push(RequestFact {
                    user_id: row.requested_by,
                    user_name: users
                        .get(&row.requested_by)
                        .cloned()
                        .unwrap_or_else(|| format!("user {}", row.requested_by)),
                    status: row.status,
                    created_at: row.created_at,
                });
            }
        }
        Ok(out)
    }

    /// Has the media servers say what was watched until now. Between two full syncs, which are
    /// a day apart, what was played since the last one counts as not played, and a rule that
    /// acts by it would delete what somebody has just watched or is in the middle of.
    async fn read_watched(&self, servers: &MediaServers, now: DateTime<Utc>) -> Result<()> {
        let since = now - Duration::minutes(WATCHED_MINUTES);
        let reader = servers.clone();
        let mut reading = tokio::spawn(async move { reader.read_watched_since(since).await });
        // A large server takes long to read, and downloads nobody looks at for a while start
        // over for the stalled rules.
        let read = loop {
            match tokio::time::timeout(LOOK_EVERY, &mut reading).await {
                Ok(read) => break read,
                Err(_) => {
                    if let Err(error) = self.sample().await {
                        tracing::warn!(%error, "the queue could not be looked at for stalled downloads");
                    }
                }
            }
        };
        let failures = read
            .map_err(|error| Error::Internal(error.to_string()))?
            .map_err(|error| Error::Internal(error.to_string()))?;
        if !failures.is_empty() {
            return Err(Error::Conflict(format!(
                "what was watched until now could not be read, and a rule acts by nothing older ({}); a server that is gone for good can be turned off",
                failures.join("; ")
            )));
        }
        // Not kept when the settings of the server were changed while it was read.
        self.history_is_newer(servers, since).await
    }

    /// A rule that goes by who watched what must not take an old history for today's: what
    /// was played since it was read would count as not played. Where a rule only reports, a
    /// history is current for two rounds of the full sync, and for two days at least.
    async fn watch_history_is_current(&self, servers: &MediaServers, now: DateTime<Utc>) -> Result<()> {
        let every = self
            .core()
            .scheduler()
            .get(mediarr_mediaservers::tasks::FULL_SYNC)
            .await
            .map(|task| task.interval_secs)
            .unwrap_or(0);
        let oldest = now - Duration::seconds(every.saturating_mul(2)).max(Duration::days(2));
        self.history_is_newer(servers, oldest).await
    }

    /// Fails when what was watched on one of the servers was last read before `oldest`.
    async fn history_is_newer(&self, servers: &MediaServers, oldest: DateTime<Utc>) -> Result<()> {
        let stale =
            servers.stale_histories(oldest).await.map_err(|error| Error::Internal(error.to_string()))?;
        if stale.is_empty() {
            return Ok(());
        }
        let named: Vec<String> = stale
            .into_iter()
            .map(|(name, read)| match read {
                Some(read) => format!(
                    "what was watched on {name} was last read on {}",
                    read.format("%Y-%m-%d %H:%M UTC")
                ),
                None => format!("what was watched on {name} has not been read yet"),
            })
            .collect();
        Err(Error::Conflict(format!(
            "{}; see the media server for why, or stop syncing its watch status",
            named.join("; ")
        )))
    }

    /// The titles that match, and what the report has to say about the conditions. `acts`:
    /// something is going to be done to them.
    async fn cleanup_found(
        &self,
        input: &RuleInput,
        now: DateTime<Utc>,
        acts: bool,
    ) -> Result<(Vec<Found>, Option<String>)> {
        let media_types: Vec<String> = if input.filters.media_types.is_empty() {
            CLEANUP_TYPES
                .iter()
                .filter(|m| self.core().media_types().get(m).is_some())
                .map(|m| m.to_string())
                .collect()
        } else {
            input.filters.media_types.clone()
        };
        let conditions = &input.cleanup;
        let wants_watch = conditions.watched_by.is_some() || conditions.unwatched_days.is_some();
        let servers = if wants_watch { self.servers() } else { None };
        match &servers {
            Some(servers) if acts => self.read_watched(servers, now).await?,
            Some(servers) => self.watch_history_is_current(servers, now).await?,
            None => {}
        }
        let tag_names = self.tag_names().await?;
        let mut out = Vec::new();
        let (mut looked_at, mut rated) = (false, false);
        for media_type in media_types {
            let ids = self.title_ids_by_name(&media_type).await?;
            let requests = self.requests(&ids).await?;
            let history = match &servers {
                Some(servers) => Some(
                    servers
                        .watch_history(server_kind(&media_type))
                        .await
                        .map_err(|e| Error::Internal(e.to_string()))?,
                ),
                None => None,
            };
            let (no_files, no_requests) = (Vec::new(), Vec::new());
            for portion in ids.chunks(TITLES_AT_ONCE) {
                let titles = self.core().library().titles(portion).await?;
                let files = self.core().files().of_titles(portion).await?;
                for title in &titles {
                    let mut facts = TitleFacts {
                        title,
                        files: files.get(&title.id).unwrap_or(&no_files),
                        requests: requests.get(&title.id).unwrap_or(&no_requests),
                        watches: None,
                    };
                    if !cleanup::passes(&input.filters, &facts) {
                        continue;
                    }
                    looked_at = true;
                    if let Some(rating) = &conditions.rating {
                        rated |= cleanup::rating_of(title, &rating.source).is_some();
                    }
                    facts.watches = history.as_ref().map(|history| history.of(&ids_of(title)));
                    let Some(reasons) = cleanup::matches(conditions, input.combine, &facts, now) else {
                        continue;
                    };
                    let excluded = cleanup::excluded(
                        &input.exclusions,
                        title.id,
                        &facts.tags(),
                        facts.requests,
                        &tag_names,
                        now,
                    );
                    out.push(Found {
                        subject: "title",
                        key: format!("title:{}", title.id),
                        title_id: Some(title.id),
                        name: named(title),
                        reasons,
                        excluded,
                        newest_file: facts.files.iter().map(|f| f.added_at).max(),
                        target: Target::Title { title_id: title.id },
                    });
                }
            }
        }
        let note = conditions
            .rating
            .as_ref()
            .filter(|_| looked_at && !rated)
            .map(|rating| format!("no title has a rating from {}", rating.source));
        Ok((out, note))
    }

    async fn act_on_title(&self, input: &RuleInput, title: &Title) -> Vec<ActionResult> {
        let has = |a: Action| input.actions.contains(&a);
        let mut out = Vec::new();
        let core = self.core();
        let deletes_files = has(Action::DeleteFiles);
        if deletes_files && !core.recycle_bin().is_set() {
            out.push(failed(
                Action::DeleteFiles,
                "no recycle bin is set; set one in Media Management so deleted files can be got back",
            ));
            return out;
        }
        if has(Action::RemoveFromCollections) {
            let result = match self.servers() {
                Some(servers) => servers
                    .remove_from_collections(&ids_of(title), server_kind(&title.media_type))
                    .await
                    .map_err(|e| e.to_string()),
                None => Err("no media servers are set up".to_string()),
            };
            match result {
                Ok(names) if names.is_empty() => {
                    out.push(ok(Action::RemoveFromCollections, "in no collection"))
                }
                Ok(names) => {
                    out.push(ok(Action::RemoveFromCollections, format!("taken out of {}", names.join(", "))))
                }
                Err(error) => {
                    out.push(failed(Action::RemoveFromCollections, error));
                    return out;
                }
            }
        }
        if has(Action::Unmonitor) {
            let mut error = None;
            let mut changed = 0;
            for version in title.versions.iter().filter(|v| v.monitored) {
                let change = VersionChange { monitored: Some(false), ..Default::default() };
                match core.library().update_version(version.id, change).await {
                    Ok(_) => changed += 1,
                    Err(e) => {
                        error = Some(e);
                        break;
                    }
                }
            }
            match error {
                None => out.push(ok(Action::Unmonitor, format!("{changed} version(s) unmonitored"))),
                Some(error) => {
                    out.push(failed(Action::Unmonitor, error));
                    return out;
                }
            }
        }
        if deletes_files && !has(Action::DeleteTitle) {
            let result = self.delete_files(title).await;
            match result {
                Ok(count) => {
                    out.push(ok(Action::DeleteFiles, format!("{count} file(s) moved to the recycle bin")))
                }
                Err(error) => {
                    out.push(failed(Action::DeleteFiles, error));
                    return out;
                }
            }
        }
        if has(Action::DeleteTitle) {
            let result = self.delete_title(title, deletes_files, input.add_import_exclusion).await;
            match result {
                Ok(()) => {
                    if deletes_files {
                        out.push(ok(Action::DeleteFiles, "the folders went to the recycle bin"));
                    }
                    out.push(ok(Action::DeleteTitle, "removed from the library"));
                }
                Err(error) => {
                    out.push(failed(Action::DeleteTitle, error));
                    return out;
                }
            }
        }
        if has(Action::Notify) {
            out.push(ok(Action::Notify, "in the notification"));
        }
        out
    }

    async fn delete_files(&self, title: &Title) -> Result<usize> {
        let pipeline = self
            .core()
            .service::<mediarr_import::Pipeline>()
            .ok_or_else(|| Error::Internal("the import pipeline is not running".into()))?;
        let files = self.core().files().of_title(title.id).await?;
        let count = files.len();
        for file in files {
            pipeline
                .delete_file(file.id, DeleteReason::Manual)
                .await
                .map_err(|e| Error::Internal(e.to_string()))?;
        }
        Ok(count)
    }

    async fn delete_title(
        &self,
        title: &Title,
        delete_files: bool,
        add_import_exclusion: bool,
    ) -> Result<()> {
        if title.media_type == mediarr_movies::MEDIA_TYPE {
            let movies = self
                .core()
                .service::<mediarr_movies::service::MovieService>()
                .ok_or_else(|| Error::Internal("movies are not running".into()))?;
            let options = mediarr_movies::service::DeleteOptions { delete_files, add_import_exclusion };
            movies.delete(title.id, &options).await
        } else if title.media_type == mediarr_tv::MEDIA_TYPE {
            let series = self
                .core()
                .service::<mediarr_tv::service::SeriesService>()
                .ok_or_else(|| Error::Internal("series are not running".into()))?;
            let options = mediarr_tv::service::DeleteOptions { delete_files, add_import_exclusion };
            series.delete(title.id, &options).await
        } else {
            Err(Error::invalid(format!("titles of {} cannot be deleted by a rule", title.media_type)))
        }
    }
}
