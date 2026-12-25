//! The importer as the rest of the program uses it: plans of installs, connection tests, runs
//! queued as a command, and the reports of past runs.
//!
//! A plan holds the addresses and keys of installs in memory only; nothing of it is stored,
//! and the command a run is queued as carries only the plan's id. Reports are stored, without
//! any secret.

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

use chrono::Utc;
use futures_util::future::join_all;
use mediarr_core::commands::{Priority, Trigger};
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, EntityTrait, QueryOrder, QuerySelect};
use mediarr_db::{DbConfig, SourceDb};
use mediarr_http::{HttpClient, ImportSource};
use serde_json::{Value, json};

use crate::apply;
use crate::ctx::{Ctx, PROGRESS_RESOURCE};
use crate::entity::run;
use crate::model::{
    Access, ConnectionTest, LiveSource, Plan, PlanInput, Progress, Report, RunDetail, RunRequest, RunSummary,
    SourceApp, SourceInput, SourceOutcome, Started, Status,
};
use crate::report::{Tally, markdown};
use crate::source::{self, Source, SourceData};

/// The name of the command a run is queued as.
pub const COMMAND: &str = "MigrateFromInstalls";

/// How many plans are kept; the oldest is forgotten first.
const PLANS_KEPT: usize = 20;

#[derive(Debug, Clone)]
struct StoredPlan {
    plan: Plan,
    sources: Vec<Source>,
}

#[derive(Debug)]
pub struct Migrator {
    core: Core,
    plans: Mutex<Vec<StoredPlan>>,
    running: Mutex<Option<i64>>,
    /// How far the run going on has come, for pages opened while it runs.
    progress: Mutex<Option<Progress>>,
    counter: AtomicU64,
}

/// The application a `.env.live` label is of, and the instance its number gives.
fn live_label(label: &str) -> Option<(SourceApp, String)> {
    let (prefix, number) = match label.rsplit_once('_') {
        Some((prefix, n)) if n.chars().all(|c| c.is_ascii_digit()) => (prefix, Some(n)),
        _ => (label, None),
    };
    let app = SourceApp::parse(prefix)?;
    Some((app, number.map(str::to_string).unwrap_or_else(|| crate::model::DEFAULT_INSTANCE.to_string())))
}

fn import_allowlist(app: SourceApp) -> mediarr_http::allowlist::ReadAllowlist {
    use mediarr_http::allowlist::services;
    match app {
        SourceApp::Radarr | SourceApp::Sonarr | SourceApp::Lidarr => services::arr(),
        SourceApp::Prowlarr => services::prowlarr(),
        SourceApp::Bazarr => services::bazarr(),
        SourceApp::Jellyseerr | SourceApp::Overseerr => services::seerr(),
    }
}

/// `host:port` of an address.
fn host_port(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    Some(format!("{}:{}", parsed.host_str()?.to_ascii_lowercase(), parsed.port_or_known_default()?))
}

impl Migrator {
    pub fn new(core: Core) -> Self {
        Self {
            core,
            plans: Mutex::new(Vec::new()),
            running: Mutex::new(None),
            progress: Mutex::new(None),
            counter: AtomicU64::new(1),
        }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    /// Announces how far a run has come on the realtime channel, and keeps it for `status`.
    pub(crate) fn tell(&self, progress: Progress) {
        self.core.events().publish(
            PROGRESS_RESOURCE,
            mediarr_core::events::Action::Updated,
            Some(progress.run_id),
            &progress,
        );
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = Some(progress);
    }

    pub fn status(&self) -> Status {
        Status {
            safe_mode: self.core.fs().safe_mode(),
            running_command: *self.running.lock().unwrap_or_else(|e| e.into_inner()),
            progress: self.progress.lock().unwrap_or_else(|e| e.into_inner()).clone(),
            apps: SourceApp::ALL.to_vec(),
        }
    }

    /// The installs `.env.live` lists, by name only: their addresses and keys stay unread
    /// until a plan takes one.
    pub fn live_sources(&self) -> Result<Vec<LiveSource>> {
        let files = mediarr_http::live_env::discovered().map_err(Error::invalid)?;
        let mut out = Vec::new();
        for (_, env) in files {
            for label in env.configured_services() {
                let Some((app, instance)) = live_label(&label) else { continue };
                if out.iter().any(|s: &LiveSource| s.name == label) {
                    continue;
                }
                out.push(LiveSource {
                    has_api_key: env.get(&format!("{label}_API_KEY")).is_some(),
                    name: label,
                    app,
                    instance,
                });
            }
        }
        out.sort_by(|a, b| a.name.cmp(&b.name));
        Ok(out)
    }

    fn live_entry(&self, name: &str) -> Result<(String, Option<String>)> {
        let files = mediarr_http::live_env::discovered().map_err(Error::invalid)?;
        for (_, env) in files {
            if let Some(url) = env.get(&format!("{name}_URL")) {
                return Ok((url.to_string(), env.get(&format!("{name}_API_KEY")).map(str::to_string)));
            }
        }
        Err(Error::invalid(format!("the live environment file has no address for {name}")))
    }

    /// Checks what the user gave and holds it as a plan.
    pub async fn create_plan(&self, input: PlanInput) -> Result<Plan> {
        if input.sources.is_empty() {
            return Err(Error::invalid("a plan needs at least one install to import from"));
        }
        if input.sources.len() > 30 {
            return Err(Error::invalid("a plan takes at most 30 installs"));
        }
        let mut given_sources: Vec<Source> = Vec::new();
        for given in input.sources {
            let source = self.source_of(given).await?;
            if given_sources.iter().any(|s| s.key == source.key) {
                return Err(Error::invalid(format!(
                    "{} is in the plan twice; give the second install of {} an instance name, such as 4k",
                    source.key,
                    source.app.label()
                )));
            }
            given_sources.push(source);
        }
        let folder_mappings = crate::paths::check(input.folder_mappings).map_err(Error::invalid)?;
        // Asked at the same time, so that several machines that do not answer cost one wait.
        let sources = join_all(given_sources.into_iter().map(|source| self.with_scheme(source)))
            .await
            .into_iter()
            .collect::<Result<Vec<_>>>()?;
        let n = self.counter.fetch_add(1, Ordering::Relaxed);
        let id = format!("{:x}{n:x}", Utc::now().timestamp_micros());
        let plan = Plan {
            id,
            sources: sources.iter().map(Source::view).collect(),
            folder_mappings,
            created_at: Utc::now(),
        };
        let mut plans = self.plans.lock().unwrap_or_else(|e| e.into_inner());
        plans.push(StoredPlan { plan: plan.clone(), sources });
        if plans.len() > PLANS_KEPT {
            plans.remove(0);
        }
        Ok(plan)
    }

    async fn source_of(&self, given: SourceInput) -> Result<Source> {
        let instance = source::instance_name(given.instance.as_deref()).map_err(Error::invalid)?;
        let key = source::key_of(given.app, &instance);
        let mut out =
            Source { app: given.app, instance, key, url: None, api_key: None, sqlite: None, live_env: None };
        if let Some(path) = given.sqlite_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
            let path = PathBuf::from(path);
            if !path.is_absolute() {
                return Err(Error::invalid(format!("{}: give the database copy as a full path", out.key)));
            }
            match tokio::fs::metadata(&path).await {
                Ok(meta) if meta.is_file() => {}
                Ok(_) => return Err(Error::invalid(format!("{} is not a file", path.display()))),
                Err(e) => return Err(Error::invalid(format!("cannot read {}: {e}", path.display()))),
            }
            out.sqlite = Some(path);
            return Ok(out);
        }
        if let Some(name) = given.live_env.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
            let name = name.to_ascii_uppercase();
            match live_label(&name) {
                Some((app, _)) if app == given.app => {}
                _ => {
                    return Err(Error::invalid(format!(
                        "{name} is not an entry of {} in the live environment file",
                        given.app.label()
                    )));
                }
            }
            let (url, key) = self.live_entry(&name)?;
            out.url = Some(url);
            out.api_key = key;
            out.live_env = Some(name);
        } else {
            out.url = given.url.map(|u| u.trim().to_string()).filter(|u| !u.is_empty());
            out.api_key = given.api_key.map(|k| k.trim().to_string()).filter(|k| !k.is_empty());
        }
        let Some(url) = out.url.as_deref() else {
            return Err(Error::invalid(format!(
                "{}: give the install's address, or a copy of its database",
                out.key
            )));
        };
        let checked = if url.contains("://") { url.to_string() } else { format!("https://{url}") };
        match url::Url::parse(&checked) {
            Ok(parsed) if matches!(parsed.scheme(), "http" | "https") && parsed.host_str().is_some() => {}
            _ => return Err(Error::invalid(format!("{}: {url:?} is not an http or https address", out.key))),
        }
        if out.api_key.is_none() {
            return Err(Error::invalid(format!("{}: the install's API key is needed to read it", out.key)));
        }
        Ok(out)
    }

    /// An address given without a scheme, such as `nas:8686`, is the one of https and http the
    /// install answers on, https first. Asking is one GET of its status.
    async fn with_scheme(&self, mut out: Source) -> Result<Source> {
        let Some(given) = out.url.clone().filter(|u| !u.contains("://")) else { return Ok(out) };
        let mut last = String::new();
        for scheme in ["https", "http"] {
            let mut trial = out.clone();
            trial.url = Some(format!("{scheme}://{given}"));
            let answered = match self.client(std::slice::from_ref(&trial)) {
                Ok(Some(client)) => match source::http::Api::new(client, &trial) {
                    Ok(api) => api.status(source::http::PROBE_LIMIT).await.map(|_| ()),
                    Err(e) => Err(e),
                },
                Ok(None) => Err("no address".to_string()),
                Err(e) => Err(e.to_string()),
            };
            match answered {
                Ok(()) => {
                    out.url = trial.url;
                    return Ok(out);
                }
                Err(e) => last = format!("{scheme}: {e}"),
            }
        }
        Err(Error::invalid(format!("{}: {given} answered neither on https nor on http ({last})", out.key)))
    }

    fn stored(&self, id: &str) -> Result<StoredPlan> {
        self.plans
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .iter()
            .find(|p| p.plan.id == id)
            .cloned()
            .ok_or_else(|| {
                Error::not_found(format!("import plan {id} (plans are forgotten when Mediarr restarts)"))
            })
    }

    pub fn plan(&self, id: &str) -> Result<Plan> {
        Ok(self.stored(id)?.plan)
    }

    /// A client that may send GET requests to the installs of the plan read over their API,
    /// and nothing else.
    fn client(&self, sources: &[Source]) -> Result<Option<HttpClient>> {
        let guarded: Vec<ImportSource> = sources
            .iter()
            .filter(|s| s.access() == Access::Api)
            .filter_map(|s| {
                Some(ImportSource {
                    label: s.guard_label(),
                    url: s.url.clone()?,
                    allow: import_allowlist(s.app),
                })
            })
            .collect();
        if guarded.is_empty() {
            return Ok(None);
        }
        self.core.http().for_import_sources(&guarded).map(Some).map_err(|e| Error::invalid(e.to_string()))
    }

    /// Asks each install of the plan what it is, with one read-only request, or opens its
    /// database copy.
    pub async fn test(&self, plan_id: &str) -> Result<Vec<ConnectionTest>> {
        let stored = self.stored(plan_id)?;
        let client = self.client(&stored.sources)?;
        let reads_prowlarr = stored.sources.iter().any(|s| s.app == SourceApp::Prowlarr);
        Ok(join_all(stored.sources.iter().map(|src| test_one(src, client.as_ref(), reads_prowlarr))).await)
    }

    /// Queues a run of the plan as a command.
    pub async fn start(&self, request: RunRequest) -> Result<Started> {
        self.stored(&request.plan_id)?;
        if let Some(command) = *self.running.lock().unwrap_or_else(|e| e.into_inner()) {
            return Err(Error::Conflict(format!("an import is running already (command {command})")));
        }
        let command = self
            .core
            .commands()
            .push(
                COMMAND,
                json!({
                    "planId": request.plan_id,
                    "dryRun": request.dry_run,
                    "overwrite": request.overwrite,
                }),
                Priority::High,
                Trigger::Manual,
            )
            .await?;
        Ok(Started { command_id: command.id })
    }

    /// Runs a plan to the end and stores its report. `command` is the command it runs as.
    pub async fn execute(&self, request: &RunRequest, command: Option<i64>) -> Result<RunDetail> {
        let stored = self.stored(&request.plan_id)?;
        {
            let mut running = self.running.lock().unwrap_or_else(|e| e.into_inner());
            if running.is_some() && command.is_none() {
                return Err(Error::Conflict("an import is running already".into()));
            }
            *running = Some(command.unwrap_or(0));
        }
        let outcome = self.execute_inner(&stored, request).await;
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
        outcome
    }

    async fn execute_inner(&self, stored: &StoredPlan, request: &RunRequest) -> Result<RunDetail> {
        let dry_run = request.dry_run;
        let started_at = mediarr_db::now();
        let keys: Vec<String> = stored.sources.iter().map(|s| s.key.clone()).collect();
        let row = run::ActiveModel {
            dry_run: Set(dry_run),
            status: Set("running".into()),
            sources: Set(json!(keys)),
            started_at: Set(started_at),
            finished_at: Set(None),
            imported: Set(0),
            merged: Set(0),
            skipped: Set(0),
            failed: Set(0),
            unchanged: Set(0),
            left_removed: Set(0),
            message: Set(String::new()),
            report: Set(json!({})),
            ..Default::default()
        }
        .insert(self.core.db().conn())
        .await?;
        let run_id = row.id;

        let mut report = Report {
            dry_run,
            started_at,
            finished_at: None,
            status: "running".into(),
            message: String::new(),
            sources: Vec::new(),
            counts: Vec::new(),
            unmapped: Vec::new(),
            masked: Vec::new(),
        };

        // A real import is only made into an instance that is in safe mode. The mark is set
        // once there is something to import, so that a run that reaches no install changes
        // nothing. A database that safe mode cannot be turned on for is refused at once, so
        // that nobody waits for a reading whose import is then refused.
        let live = stored.sources.iter().any(|s| s.access() == Access::Api);
        if !dry_run
            && !self.database_fits_safe_mode()
            && let Err(e) = self.hold_in_safe_mode().await
        {
            refused(&mut report, &e, live);
            return self.finish(run_id, report, Tally::default()).await;
        }

        // What will keep the import itself from being made, for a dry run to say.
        let mut hindrances: Vec<String> = Vec::new();
        if dry_run && let Err(e) = self.core.check_safe_mode_can_be_marked() {
            hindrances.push(e.to_string());
        }

        // Reading.
        let tell = |source: &str, kind: &str, done: u64, total: u64| {
            let progress = Progress {
                run_id,
                dry_run,
                stage: "reading".into(),
                source: source.into(),
                kind: kind.into(),
                done,
                total,
                message: format!("Reading {source}: {}", crate::report::label_of(kind)),
            };
            self.tell(progress);
        };
        let mut tally = Tally::default();
        let client = match self.client(&stored.sources) {
            Ok(client) => client,
            Err(e) => {
                report.status = "failed".into();
                report.message = e.to_string();
                return self.finish(run_id, report, tally).await;
            }
        };
        let mut data: Vec<SourceData> = Vec::new();
        // The installs nothing could be read of, each with why.
        let mut unread: Vec<String> = Vec::new();
        for src in &stored.sources {
            tell(&src.key, "connection", 0, 0);
            let read = match (&src.sqlite, &client) {
                (Some(path), _) => source::sqlite::read(path, src).await,
                (None, Some(client)) => match source::http::Api::new(client.clone(), src) {
                    Ok(api) => source::http::read(&api, src, &tell).await,
                    Err(e) => {
                        let mut d = SourceData {
                            key: src.key.clone(),
                            app: Some(src.app),
                            instance: src.instance.clone(),
                            ..Default::default()
                        };
                        d.problem("connection", e);
                        d
                    }
                },
                (None, None) => {
                    let mut d = SourceData {
                        key: src.key.clone(),
                        app: Some(src.app),
                        instance: src.instance.clone(),
                        ..Default::default()
                    };
                    d.problem("connection", "no address");
                    d
                }
            };
            let mut read = read;
            crate::paths::apply(&mut read, &stored.plan.folder_mappings);
            let unreachable = read.problems.iter().any(|(k, _)| k == "connection");
            for (kind, problem) in &read.problems {
                tally.failed(&src.key, kind, crate::report::label_of(kind), problem.clone());
            }
            for (area, why) in &read.unreadable {
                tally.unmapped(&src.key, area.clone(), "all", None, why.clone());
            }
            // An install that answers may still give out nothing, as Seerr does with a wrong key.
            let nothing = unreachable || read.lists.is_empty() && read.objects.is_empty();
            if nothing {
                let why = read.problems.iter().find(|(k, _)| k == "connection").or(read.problems.first());
                unread.push(match why {
                    Some((_, why)) => format!("{} ({why})", src.key),
                    None => src.key.clone(),
                });
            }
            report.sources.push(SourceOutcome {
                key: src.key.clone(),
                app: src.app,
                access: src.access(),
                read: read.problems.is_empty() && read.incomplete.is_empty(),
                version: read.version.clone(),
                message: if unreachable {
                    read.problems
                        .iter()
                        .find(|(k, _)| k == "connection")
                        .map(|(_, p)| p.clone())
                        .unwrap_or_default()
                } else if !read.problems.is_empty() {
                    format!("read, but {} parts could not be", read.problems.len())
                } else if !read.incomplete.is_empty() {
                    format!("read, but {} of the titles could not be read completely", read.incomplete.len())
                } else {
                    "read".into()
                },
            });
            if !nothing {
                data.push(read);
            }
        }
        let unread = unread.join("; ");
        if data.is_empty() {
            report.status = "failed".into();
            report.message = format!("no install could be read, so nothing was imported: {unread}");
            return self.finish(run_id, report, tally).await;
        }
        match apply::seerr::nobody_can_sign_in(&self.core, &data).await {
            Ok(None) => {}
            Ok(Some(why)) if dry_run => hindrances.push(why),
            Ok(Some(why)) => {
                report.status = "refused".into();
                report.message = format!("the import was refused, and nothing was changed: {why}");
                return self.finish(run_id, report, tally).await;
            }
            Err(e) => {
                report.status = "failed".into();
                report.message = e.to_string();
                return self.finish(run_id, report, tally).await;
            }
        }
        if !dry_run && let Err(e) = self.hold_in_safe_mode().await {
            refused(&mut report, &e, live);
            return self.finish(run_id, report, tally).await;
        }

        // Importing.
        let prowlarr_hosts: HashSet<String> = stored
            .sources
            .iter()
            .filter(|s| s.app == SourceApp::Prowlarr)
            .filter_map(|s| s.url.as_deref().and_then(host_port))
            .collect();
        let mut ctx = match Ctx::load(self.core.clone(), dry_run, request.overwrite, run_id).await {
            Ok(ctx) => ctx,
            Err(e) => {
                report.status = "failed".into();
                report.message = e.to_string();
                return self.finish(run_id, report, tally).await;
            }
        };
        ctx.tally = tally;
        let unnoted: Vec<&str> = data.iter().filter(|s| ctx.never_noted(s)).map(|s| s.key.as_str()).collect();
        let unnoted = unnoted.join(", ");
        ctx.addresses = stored.sources.iter().filter_map(|s| Some((s.key.clone(), s.url.clone()?))).collect();
        let applied = apply::apply(&mut ctx, &data, prowlarr_hosts).await;
        let tally = std::mem::take(&mut ctx.tally);
        let (imported, merged, skipped, failed) = tally.totals();
        let (unchanged, left_removed) = tally.left_alone();
        match applied {
            Ok(()) => {
                report.status = "completed".into();
                report.message = format!(
                    "{}{imported} imported, {merged} merged, {skipped} skipped, {failed} failed",
                    if dry_run { "Dry run: " } else { "" }
                );
                if unchanged > 0 {
                    report.message.push_str(&format!(", {unchanged} unchanged"));
                }
                if left_removed > 0 {
                    report.message.push_str(&format!(", {left_removed} left removed"));
                }
                if !unread.is_empty() {
                    report.message.push_str(&format!("; nothing was read of {unread}"));
                }
            }
            Err(e) => {
                report.status = "failed".into();
                report.message = format!("the import stopped: {e}");
            }
        }
        if !unnoted.is_empty() {
            tracing::warn!(
                installs = unnoted,
                "imported before by a version that did not note what they said"
            );
            report.message.push_str(&format!(
                "; an earlier version of Mediarr imported {unnoted} and did not note what was set there, so \
                 this import writes everything again, over what was changed in Mediarr since, and brings back \
                 what was removed in Mediarr, except titles; later imports leave both as they are"
            ));
        }
        if !hindrances.is_empty() {
            let why = hindrances.join("; ");
            report.message.push_str(&format!("; the import itself will be refused: {why}"));
        }
        ctx.progress("done", "", "", 1, 1);
        self.finish(run_id, report, tally).await
    }

    /// Whether safe mode can be turned on for the database there is.
    fn database_fits_safe_mode(&self) -> bool {
        match self.core.config().database.to_db_config() {
            DbConfig::Sqlite { path } => self.core.fs().database_fits_safe_mode(&path).unwrap_or(true),
            _ => true,
        }
    }

    /// Sets the mark that holds this instance in safe mode, and says why when it does not hold.
    async fn hold_in_safe_mode(&self) -> std::result::Result<(), String> {
        self.core.mark_safe_mode().await.map_err(|e| e.to_string())?;
        if self.core.fs().safe_mode() { Ok(()) } else { Err("the safe-mode mark does not hold".into()) }
    }

    async fn finish(&self, run_id: i64, mut report: Report, tally: Tally) -> Result<RunDetail> {
        let (imported, merged, skipped, failed) = tally.totals();
        let (unchanged, left_removed) = tally.left_alone();
        let (counts, unmapped, masked) = tally.into_parts();
        report.counts = counts;
        report.unmapped = unmapped;
        report.masked = masked;
        report.finished_at = Some(mediarr_db::now());
        let stored = run::Entity::find_by_id(run_id)
            .one(self.core.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("migration run {run_id}")))?;
        let mut active: run::ActiveModel = stored.into();
        active.status = Set(report.status.clone());
        active.finished_at = Set(report.finished_at);
        active.imported = Set(imported as i64);
        active.merged = Set(merged as i64);
        active.skipped = Set(skipped as i64);
        active.failed = Set(failed as i64);
        active.unchanged = Set(unchanged as i64);
        active.left_removed = Set(left_removed as i64);
        active.message = Set(report.message.chars().take(2000).collect());
        active.report = Set(serde_json::to_value(&report).map_err(|e| Error::Internal(e.to_string()))?);
        let saved = active.update(self.core.db().conn()).await?;
        let detail = RunDetail { summary: summary_of(&saved), report };
        // The run is over before pages hear of it, so what they read again says so.
        *self.running.lock().unwrap_or_else(|e| e.into_inner()) = None;
        *self.progress.lock().unwrap_or_else(|e| e.into_inner()) = None;
        self.core.events().publish(
            "migrationRun",
            mediarr_core::events::Action::Updated,
            Some(run_id),
            &detail.summary,
        );
        Ok(detail)
    }

    pub async fn runs(&self, limit: u64) -> Result<Vec<RunSummary>> {
        let rows = run::Entity::find()
            .order_by_desc(run::Column::StartedAt)
            .order_by_desc(run::Column::Id)
            .limit(limit.clamp(1, 500))
            .all(self.core.db().conn())
            .await?;
        Ok(rows.iter().map(summary_of).collect())
    }

    pub async fn run_detail(&self, id: i64) -> Result<RunDetail> {
        let row = run::Entity::find_by_id(id)
            .one(self.core.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("migration run {id}")))?;
        let report: Report = serde_json::from_value(row.report.clone()).unwrap_or_else(|_| Report {
            dry_run: row.dry_run,
            started_at: row.started_at,
            finished_at: row.finished_at,
            status: row.status.clone(),
            message: row.message.clone(),
            sources: Vec::new(),
            counts: Vec::new(),
            unmapped: Vec::new(),
            masked: Vec::new(),
        });
        Ok(RunDetail { summary: summary_of(&row), report })
    }

    pub async fn report_json(&self, id: i64) -> Result<String> {
        let detail = self.run_detail(id).await?;
        serde_json::to_string_pretty(&detail).map_err(|e| Error::Internal(e.to_string()))
    }

    pub async fn report_markdown(&self, id: i64) -> Result<String> {
        Ok(markdown(&self.run_detail(id).await?.report))
    }

    /// Runs whose process stopped while they went on: marked as failed when Mediarr starts.
    pub async fn settle_interrupted(&self) -> Result<()> {
        let rows = run::Entity::find().all(self.core.db().conn()).await?;
        for row in rows.into_iter().filter(|r| r.status == "running") {
            let mut active: run::ActiveModel = row.into();
            active.status = Set("failed".into());
            active.message = Set("Mediarr stopped while the import ran; run it again to finish it".into());
            active.finished_at = Set(Some(mediarr_db::now()));
            active.update(self.core.db().conn()).await?;
        }
        Ok(())
    }
}

/// Ends a report as that of an import that safe mode could not be turned on for.
fn refused(report: &mut Report, why: &str, live: bool) {
    report.status = "refused".into();
    report.message = format!(
        "the import was refused: this instance could not be put into safe mode ({why}); an import {}is only made into an instance in safe mode",
        if live { "from a live install " } else { "" }
    );
}

/// Asks one install of a plan what it is, or opens its database copy.
async fn test_one(src: &Source, client: Option<&HttpClient>, reads_prowlarr: bool) -> ConnectionTest {
    let api = match (&src.sqlite, client) {
        (Some(path), _) => return test_sqlite(src, path).await,
        (None, Some(client)) => source::http::Api::new(client.clone(), src),
        (None, None) => Err("no address".into()),
    };
    let api = match api {
        Ok(api) => api,
        Err(e) => return failed_test(src, e),
    };
    match api.status(source::http::PROBE_LIMIT).await {
        Ok((name, version)) => ConnectionTest {
            source: src.key.clone(),
            ok: true,
            app_name: name,
            version,
            message: "the install answered".into(),
            prowlarr: if reads_prowlarr || src.app.media_type().is_none() {
                Vec::new()
            } else {
                prowlarr_of(&api).await
            },
        },
        Err(e) => failed_test(src, e),
    }
}

fn summary_of(row: &run::Model) -> RunSummary {
    RunSummary {
        id: row.id,
        dry_run: row.dry_run,
        status: row.status.clone(),
        sources: serde_json::from_value(row.sources.clone()).unwrap_or_default(),
        started_at: row.started_at,
        finished_at: row.finished_at,
        imported: row.imported,
        merged: row.merged,
        skipped: row.skipped,
        failed: row.failed,
        unchanged: row.unchanged,
        left_removed: row.left_removed,
        message: row.message.clone(),
    }
}

fn failed_test(src: &Source, message: String) -> ConnectionTest {
    ConnectionTest {
        source: src.key.clone(),
        ok: false,
        app_name: None,
        version: None,
        message,
        prowlarr: Vec::new(),
    }
}

/// The Prowlarr installs the indexers of an install come from. Prowlarr syncs an indexer into
/// an application as a Torznab or Newznab indexer at `<prowlarr>/<indexer id>/`.
async fn prowlarr_of(api: &source::http::Api) -> Vec<String> {
    let Ok(Value::Array(indexers)) = api.get("/indexer", &[]).await else { return Vec::new() };
    let mut out: Vec<String> = Vec::new();
    for indexer in &indexers {
        let fields = indexer.get("fields").and_then(Value::as_array).map(Vec::as_slice).unwrap_or(&[]);
        let Some(base) = fields
            .iter()
            .find(|f| f.get("name").and_then(Value::as_str) == Some("baseUrl"))
            .and_then(|f| f.get("value"))
            .and_then(Value::as_str)
        else {
            continue;
        };
        let Some(prowlarr) = prowlarr_address(base) else { continue };
        if !out.contains(&prowlarr) {
            out.push(prowlarr);
        }
    }
    out
}

/// `http://prowlarr:9696/12/` gives `http://prowlarr:9696`, with any URL base Prowlarr has.
fn prowlarr_address(base: &str) -> Option<String> {
    let parsed = url::Url::parse(base.trim()).ok()?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    let mut segments: Vec<&str> = parsed.path_segments()?.filter(|s| !s.is_empty()).collect();
    let last = segments.pop()?;
    if !last.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let mut address = format!("{}://{}", parsed.scheme(), parsed.host_str()?);
    if let Some(port) = parsed.port() {
        address.push_str(&format!(":{port}"));
    }
    for segment in segments {
        address.push('/');
        address.push_str(segment);
    }
    Some(address)
}

async fn test_sqlite(src: &Source, path: &std::path::Path) -> ConnectionTest {
    match SourceDb::open(path).await {
        Ok(db) => {
            let found = source::sqlite::detect(&db);
            let tables = db.tables().len();
            db.close().await;
            match found {
                Some(app) if app == src.app || (app.is_seerr() && src.app.is_seerr()) => ConnectionTest {
                    source: src.key.clone(),
                    ok: true,
                    app_name: Some(app.label().into()),
                    version: None,
                    message: format!("a database of {} with {tables} tables, opened read-only", app.label()),
                    prowlarr: Vec::new(),
                },
                Some(app) => failed_test(
                    src,
                    format!("this is a database of {}, not of {}", app.label(), src.app.label()),
                ),
                None => failed_test(src, format!("this is not a database of {}", src.app.label())),
            }
        }
        Err(e) => failed_test(src, e.to_string()),
    }
}

/// The sources the CLI was given, ready for a plan.
pub async fn cli_sources(from: &[String], sqlite: &[String]) -> Result<Vec<SourceInput>> {
    let mut out = Vec::new();
    for given in from {
        let (name, rest) = match given.split_once('=') {
            Some((name, rest)) => (name.trim(), Some(rest.trim())),
            None => (given.trim(), None),
        };
        let (app_text, instance) = match name.split_once('-') {
            Some((app, instance)) => (app, Some(instance.to_string())),
            None => (name, None),
        };
        match rest {
            Some(rest) => {
                let app = SourceApp::parse(app_text).ok_or_else(|| {
                    Error::invalid(format!("{app_text} is not an application Mediarr imports from"))
                })?;
                let (url, key) = rest.rsplit_once(',').ok_or_else(|| {
                    Error::invalid(format!("--from {name}=URL,KEY: the API key is missing"))
                })?;
                out.push(SourceInput {
                    app,
                    instance,
                    url: Some(url.trim().to_string()),
                    api_key: Some(key.trim().to_string()),
                    sqlite_path: None,
                    live_env: None,
                });
            }
            None => {
                // A name of `.env.live`, such as RADARR or RADARR_2.
                let label = name.to_ascii_uppercase();
                let (app, number) = live_label(&label).ok_or_else(|| {
                    Error::invalid(format!("{name} is neither NAME=URL,KEY nor an entry of .env.live"))
                })?;
                out.push(SourceInput {
                    app,
                    instance: Some(number),
                    url: None,
                    api_key: None,
                    sqlite_path: None,
                    live_env: Some(label),
                });
            }
        }
    }
    for given in sqlite {
        let (name, path) = match given.split_once('=') {
            Some((n, p)) => (Some(n.trim()), p.trim()),
            None => (None, given.trim()),
        };
        let (app, instance) = match name {
            Some(name) => {
                let (app_text, instance) = match name.split_once('-') {
                    Some((app, instance)) => (app, Some(instance.to_string())),
                    None => (name, None),
                };
                let app = SourceApp::parse(app_text).ok_or_else(|| {
                    Error::invalid(format!("{app_text} is not an application Mediarr imports from"))
                })?;
                (app, instance)
            }
            None => {
                // The application is told from the tables of the copy.
                let db = SourceDb::open(std::path::Path::new(path))
                    .await
                    .map_err(|e| Error::invalid(e.to_string()))?;
                let app = source::sqlite::detect(&db);
                db.close().await;
                let app = app.ok_or_else(|| {
                    Error::invalid(format!("{path} is not a database of an application Mediarr imports from"))
                })?;
                let taken = out.iter().filter(|s: &&SourceInput| s.app == app).count();
                (app, (taken > 0).then(|| (taken + 1).to_string()))
            }
        };
        out.push(SourceInput {
            app,
            instance,
            url: None,
            api_key: None,
            sqlite_path: Some(path.to_string()),
            live_env: None,
        });
    }
    Ok(out)
}
