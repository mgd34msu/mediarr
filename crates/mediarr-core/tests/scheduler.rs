//! Scheduled tasks and health checks on the database under test.
#![allow(clippy::disallowed_methods)] // Tests remove library folders directly.

mod common;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{DateTime, Utc};
use common::Bed;
use mediarr_core::Error;
use mediarr_core::commands::{CommandContext, CommandHandler, CommandQueue, Priority, Status, Trigger};
use mediarr_core::events::{Action, Received};
use mediarr_core::health::{
    AppDataCheck, CHECK_HEALTH, CheckHealthCommand, Health, HealthCheck, HealthIssue, Level, RootFolderCheck,
    SafeModeCheck,
};
use mediarr_core::scheduler::{Scheduler, TaskDefinition};
use serde_json::json;

const LONG: Duration = Duration::from_secs(20);
const HOUR: Duration = Duration::from_secs(3600);

/// A command that counts its runs and takes as long as it is told.
struct Counted {
    name: &'static str,
    runs: Arc<AtomicUsize>,
    takes: Duration,
    fails: bool,
}

#[async_trait::async_trait]
impl CommandHandler for Counted {
    fn name(&self) -> &'static str {
        self.name
    }

    async fn run(&self, ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        tokio::select! {
            () = tokio::time::sleep(self.takes) => {}
            () = ctx.cancelled() => return Err("stopped".into()),
        }
        if self.fails { Err("it did not work".into()) } else { Ok(None) }
    }
}

struct Tasks {
    bed: Bed,
    queue: CommandQueue,
    scheduler: Scheduler,
    runs: Arc<AtomicUsize>,
}

/// A queue with the commands `Tidy` (quick), `Sweep` (quick, fails) and `Crawl` (slow), and a
/// scheduler over it. Nothing is started.
async fn tasks() -> Tasks {
    let bed = Bed::new().await;
    let queue = CommandQueue::new(bed.db.db().clone(), bed.events.clone(), 2);
    let runs = Arc::new(AtomicUsize::new(0));
    for (name, takes, fails) in
        [("Tidy", Duration::from_millis(30), false), ("Sweep", Duration::ZERO, true), ("Crawl", LONG, false)]
    {
        queue.register(Arc::new(Counted { name, runs: runs.clone(), takes, fails })).unwrap();
    }
    let scheduler = Scheduler::new(bed.db.db().clone(), bed.events.clone(), queue.clone());
    Tasks { bed, queue, scheduler, runs }
}

fn at(base: DateTime<Utc>, minutes: i64) -> DateTime<Utc> {
    base + chrono::Duration::minutes(minutes)
}

#[tokio::test]
async fn new_tasks_count_from_when_they_first_appear_and_retired_tasks_are_forgotten() {
    let t = tasks().await;
    let start = mediarr_db::now();
    t.scheduler.register(TaskDefinition::every("Tidy", HOUR)).unwrap();
    t.scheduler.register(TaskDefinition::every("Sweep", 6 * HOUR).min(HOUR)).unwrap();
    assert!(
        matches!(t.scheduler.register(TaskDefinition::every("Tidy", HOUR)), Err(Error::Invalid(m)) if m.contains("registered twice"))
    );
    assert!(t.scheduler.list().await.unwrap().is_empty(), "tasks exist only once they are stored");
    t.scheduler.sync(start).await.unwrap();

    let listed = t.scheduler.list().await.unwrap();
    assert_eq!(
        listed
            .iter()
            .map(|x| (x.name.as_str(), x.label.as_str(), x.interval_secs, x.min_interval_secs))
            .collect::<Vec<_>>(),
        [("Sweep", "Sweep", 21600, 3600), ("Tidy", "Tidy", 3600, 60),]
    );
    let tidy = t.scheduler.get("Tidy").await.unwrap();
    // A fresh install does not run everything at once: the first run is one interval away.
    assert_eq!((tidy.last_execution, tidy.next_execution), (Some(start), Some(at(start, 60))));
    assert_eq!((tidy.last_start, tidy.last_duration_ms), (None, None));
    assert!(t.scheduler.tick(at(start, 59)).await.unwrap().is_empty());

    // Syncing again changes nothing; a later version without Sweep forgets it and keeps Tidy.
    t.scheduler.sync(at(start, 30)).await.unwrap();
    assert_eq!(t.scheduler.get("Tidy").await.unwrap(), tidy);
    let later = Scheduler::new(t.bed.db.db().clone(), t.bed.events.clone(), t.queue.clone());
    later.register(TaskDefinition::every("Tidy", 2 * HOUR)).unwrap();
    later.sync(at(start, 45)).await.unwrap();
    let listed = later.list().await.unwrap();
    assert_eq!(listed.len(), 1);
    // The stored interval is the user's to change; a new default does not overwrite it.
    assert_eq!(
        (listed[0].name.as_str(), listed[0].interval_secs, listed[0].last_execution),
        ("Tidy", 3600, Some(start))
    );
    assert!(matches!(later.get("Sweep").await, Err(Error::NotFound(_))));
}

#[tokio::test]
async fn a_due_task_is_queued_once_and_its_run_sets_the_next_one() {
    let t = tasks().await;
    let start = mediarr_db::now() - chrono::Duration::hours(2);
    t.scheduler.register(TaskDefinition::every("Tidy", HOUR)).unwrap();
    t.scheduler.register(TaskDefinition::every("Sweep", Duration::from_secs(150 * 60))).unwrap();
    t.scheduler.sync(start).await.unwrap();
    let mut events = t.bed.events.subscribe();

    assert_eq!(t.scheduler.tick(at(start, 61)).await.unwrap(), ["Tidy"]);
    let queued = t.queue.list(0).await.unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!(
        (queued[0].name.as_str(), queued[0].priority, queued[0].trigger, &queued[0].body),
        ("Tidy", Priority::Low, Trigger::Scheduled, &json!({}))
    );
    // Still due and still waiting: looking again does not queue it a second time.
    t.scheduler.tick(at(start, 62)).await.unwrap();
    assert_eq!(t.queue.pending_count().await.unwrap(), 1);

    t.queue.start().await.unwrap();
    let done = t.queue.wait(queued[0].id, LONG).await.unwrap();
    assert_eq!(done.status, Status::Completed);
    // The next look takes the run from the history and counts the interval from its end.
    assert!(t.scheduler.tick(mediarr_db::now()).await.unwrap().is_empty());
    let tidy = t.scheduler.get("Tidy").await.unwrap();
    assert_eq!(
        (tidy.last_execution, tidy.last_start, tidy.last_duration_ms),
        (done.ended_at, done.started_at, done.duration_ms)
    );
    assert_eq!(tidy.next_execution, Some(done.ended_at.unwrap() + chrono::Duration::hours(1)));
    assert!(tidy.last_duration_ms.unwrap() >= 30);
    assert_eq!(t.runs.load(Ordering::SeqCst), 1);
    let mut announced = false;
    while let Some(Received::Event(e)) = events.try_recv() {
        announced |= e.resource == "task"
            && e.action == Action::Updated
            && e.body["name"] == "Tidy"
            && e.body["lastDurationMs"].is_number();
    }
    assert!(announced, "the task's new times were not announced");

    // A failed run counts as a run: the task waits for its next turn instead of retrying at once.
    // (Half an hour from now: Sweep is due, and Tidy, which has just run, is not.)
    assert_eq!(t.scheduler.tick(at(start, 151)).await.unwrap(), ["Sweep"]);
    let sweep = t.queue.list(0).await.unwrap()[0].clone();
    assert_eq!(t.queue.wait(sweep.id, LONG).await.unwrap().status, Status::Failed);
    assert!(t.scheduler.tick(mediarr_db::now()).await.unwrap().is_empty());
    assert!(t.scheduler.get("Sweep").await.unwrap().last_execution.unwrap() > start);
    t.queue.shutdown(LONG).await;
}

#[tokio::test]
async fn a_cancelled_run_waits_for_its_next_turn_and_an_interrupted_one_is_made_up_for() {
    let t = tasks().await;
    let start = mediarr_db::now() - chrono::Duration::hours(2);
    t.scheduler.register(TaskDefinition::every("Crawl", HOUR)).unwrap();
    t.scheduler.sync(start).await.unwrap();
    t.queue.start().await.unwrap();

    assert_eq!(t.scheduler.tick(mediarr_db::now()).await.unwrap(), ["Crawl"]);
    let first = t.queue.list(0).await.unwrap()[0].clone();
    let deadline = tokio::time::Instant::now() + LONG;
    while t.queue.get(first.id).await.unwrap().status != Status::Started {
        assert!(tokio::time::Instant::now() < deadline);
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    t.queue.cancel(first.id).await.unwrap();
    assert_eq!(t.queue.wait(first.id, LONG).await.unwrap().status, Status::Cancelled);
    assert!(
        t.scheduler.tick(mediarr_db::now()).await.unwrap().is_empty(),
        "a run the user cancelled started again at once"
    );
    assert!(t.scheduler.get("Crawl").await.unwrap().last_execution.unwrap() > start);

    // Interrupted by the application stopping: nothing is recorded, so it is due again.
    let later = mediarr_db::now() + chrono::Duration::hours(2);
    assert_eq!(t.scheduler.tick(later).await.unwrap(), ["Crawl"]);
    let second = t.queue.list(0).await.unwrap()[0].clone();
    while t.queue.get(second.id).await.unwrap().status != Status::Started {
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    // The next process finds the run still marked as started.
    let after = CommandQueue::new(t.bed.db.db().clone(), t.bed.events.clone(), 1);
    after.start().await.unwrap();
    assert_eq!(after.get(second.id).await.unwrap().status, Status::Orphaned);
    let before = t.scheduler.get("Crawl").await.unwrap().last_execution;
    t.scheduler.reconcile().await.unwrap();
    assert_eq!(t.scheduler.get("Crawl").await.unwrap().last_execution, before);
    t.queue.shutdown(LONG).await;
    after.shutdown(LONG).await;
}

#[tokio::test]
async fn intervals_can_be_changed_within_limits_and_a_task_can_be_run_by_hand() {
    let t = tasks().await;
    let start = mediarr_db::now();
    t.scheduler.register(TaskDefinition::every("Tidy", HOUR).min(Duration::from_secs(600))).unwrap();
    t.scheduler.sync(start).await.unwrap();
    let mut events = t.bed.events.subscribe();

    let changed = t.scheduler.set_interval("Tidy", 900).await.unwrap();
    assert_eq!((changed.interval_secs, changed.next_execution), (900, Some(at(start, 15))));
    assert!(
        matches!(events.recv().await, Received::Event(e) if e.resource == "task" && e.body["intervalSecs"] == 900)
    );
    assert!(
        matches!(t.scheduler.set_interval("Tidy", 599).await, Err(Error::Invalid(m)) if m.contains("every 600 seconds"))
    );
    assert!(matches!(t.scheduler.set_interval("Tidy", -5).await, Err(Error::Invalid(_))));
    assert!(matches!(t.scheduler.set_interval("Nope", 900).await, Err(Error::NotFound(_))));
    assert_eq!(t.scheduler.tick(at(start, 16)).await.unwrap(), ["Tidy"]);
    t.queue.cancel(t.queue.list(0).await.unwrap()[0].id).await.unwrap();

    // 0 means by hand only.
    let off = t.scheduler.set_interval("Tidy", 0).await.unwrap();
    assert_eq!((off.interval_secs, off.next_execution), (0, None));
    assert!(t.scheduler.tick(at(start, 100_000)).await.unwrap().is_empty());
    let by_hand = t.scheduler.run_now("Tidy").await.unwrap();
    assert_eq!(
        (by_hand.trigger, by_hand.priority, by_hand.status),
        (Trigger::Manual, Priority::Normal, Status::Queued)
    );
    assert!(
        matches!(t.scheduler.run_now("Sweep").await, Err(Error::NotFound(_))),
        "Sweep is a command but not a task"
    );

    // The same command run with parameters is other work and leaves the task's times alone.
    t.queue.start().await.unwrap();
    t.queue.wait(by_hand.id, LONG).await.unwrap();
    t.scheduler.reconcile().await.unwrap();
    let recorded = t.scheduler.get("Tidy").await.unwrap().last_execution;
    assert!(recorded > Some(start));
    let with_parameters = t.queue.run("Tidy", json!({ "titleId": 5 }), LONG).await.unwrap();
    assert_eq!(with_parameters.status, Status::Completed);
    t.scheduler.record_finished(&with_parameters).await.unwrap();
    t.scheduler.reconcile().await.unwrap();
    assert_eq!(t.scheduler.get("Tidy").await.unwrap().last_execution, recorded);
    t.queue.shutdown(LONG).await;
}

#[tokio::test]
async fn a_running_scheduler_runs_tasks_at_start_and_again_at_their_interval() {
    let t = tasks().await;
    t.scheduler
        .register(
            TaskDefinition::every("Tidy", Duration::from_secs(1)).min(Duration::from_secs(1)).at_start(),
        )
        .unwrap();
    t.scheduler.register(TaskDefinition::every("Sweep", HOUR)).unwrap();
    t.queue.start().await.unwrap();
    t.scheduler.start(Duration::from_millis(100)).await.unwrap();
    // Starting twice does not queue the start-up tasks twice.
    t.scheduler.start(Duration::from_millis(100)).await.unwrap();

    let deadline = tokio::time::Instant::now() + LONG;
    loop {
        let tidy: Vec<_> = t
            .queue
            .list(50)
            .await
            .unwrap()
            .into_iter()
            .filter(|c| c.name == "Tidy" && c.status == Status::Completed)
            .collect();
        if tidy.len() >= 3 {
            let mut by_id = tidy.clone();
            by_id.sort_by_key(|c| c.id);
            assert_eq!(by_id[0].trigger, Trigger::System, "the first run is the one at start");
            assert!(by_id[1..].iter().all(|c| c.trigger == Trigger::Scheduled));
            // Each run starts an interval after the one before ended, not sooner.
            for pair in by_id.windows(2) {
                let gap = pair[1].queued_at - pair[0].ended_at.unwrap();
                assert!(gap >= chrono::Duration::milliseconds(990), "runs were {gap} apart");
            }
            break;
        }
        assert!(tokio::time::Instant::now() < deadline, "the task ran {} times", tidy.len());
        tokio::time::sleep(Duration::from_millis(50)).await;
    }
    // The hourly task was left alone.
    assert!(t.queue.list(50).await.unwrap().iter().all(|c| c.name != "Sweep"));
    let tidy = t.scheduler.get("Tidy").await.unwrap();
    assert!(tidy.last_start.is_some() && tidy.last_duration_ms.is_some());

    t.scheduler.shutdown();
    t.queue.shutdown(LONG).await;
    let runs = t.runs.load(Ordering::SeqCst);
    tokio::time::sleep(Duration::from_millis(1500)).await;
    assert_eq!(t.runs.load(Ordering::SeqCst), runs, "a task ran after shutdown");
}

/// A check whose findings the test sets.
struct Scripted {
    name: &'static str,
    findings: Arc<Mutex<Vec<HealthIssue>>>,
    crashes: bool,
    watches: Vec<&'static str>,
    runs: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl HealthCheck for Scripted {
    fn name(&self) -> &'static str {
        self.name
    }

    fn triggers(&self) -> Vec<&'static str> {
        self.watches.clone()
    }

    async fn check(&self) -> Vec<HealthIssue> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        assert!(!self.crashes, "this check always crashes");
        self.findings.lock().unwrap().clone()
    }
}

#[tokio::test]
async fn health_issues_are_listed_most_severe_first_and_announced_when_they_change() {
    let bed = Bed::new().await;
    let health = Health::new(bed.events.clone());
    let disk = Arc::new(Mutex::new(vec![HealthIssue::new(Level::Warning, "Disk is filling up")]));
    let indexers = Arc::new(Mutex::new(vec![
        HealthIssue::new(Level::Error, "No indexers"),
        HealthIssue::new(Level::Notice, "An update is available"),
    ]));
    let runs = Arc::new(AtomicUsize::new(0));
    health.register(Arc::new(Scripted {
        name: "DiskCheck",
        findings: disk.clone(),
        crashes: false,
        watches: vec![],
        runs: runs.clone(),
    }));
    health.register(Arc::new(Scripted {
        name: "IndexerCheck",
        findings: indexers.clone(),
        crashes: false,
        watches: vec!["indexer"],
        runs: runs.clone(),
    }));
    health.register(Arc::new(Scripted {
        name: "BrokenCheck",
        findings: Arc::default(),
        crashes: true,
        watches: vec![],
        runs: runs.clone(),
    }));
    assert!(health.issues().is_empty(), "nothing is known before the first run");
    let mut events = bed.events.subscribe();

    let issues = health.run_all().await;
    let shown: Vec<(Level, &str, &str)> =
        issues.iter().map(|i| (i.level, i.source.as_str(), i.message.as_str())).collect();
    assert_eq!(
        shown,
        [
            (Level::Error, "IndexerCheck", "No indexers"),
            // A check that crashes is itself an issue and does not take the others with it.
            (Level::Warning, "BrokenCheck", "The health check BrokenCheck could not run"),
            (Level::Warning, "DiskCheck", "Disk is filling up"),
            (Level::Notice, "IndexerCheck", "An update is available"),
        ]
    );
    assert_eq!(health.issues(), issues);
    assert!(
        matches!(events.try_recv(), Some(Received::Event(e)) if e.resource == "health" && e.action == Action::Sync && e.body.as_array().unwrap().len() == 4)
    );

    // Nothing changed: nothing is announced.
    health.run_all().await;
    assert!(events.try_recv().is_none());

    // Only the checks that watch a resource run again when it changes.
    indexers.lock().unwrap().clear();
    disk.lock().unwrap().clear();
    let before = runs.load(Ordering::SeqCst);
    health.run_triggered_by("indexer").await;
    assert_eq!(runs.load(Ordering::SeqCst), before + 1);
    assert_eq!(
        health.issues().iter().map(|i| i.source.as_str()).collect::<Vec<_>>(),
        ["BrokenCheck", "DiskCheck"]
    );
    assert!(
        matches!(events.try_recv(), Some(Received::Event(e)) if e.resource == "health" && e.body.as_array().unwrap().len() == 2)
    );
    health.run_triggered_by("somethingElse").await;
    assert!(events.try_recv().is_none());
}

/// Waits until `done`, failing after a generous time.
async fn eventually(what: &str, done: impl Fn() -> bool) {
    let deadline = std::time::Instant::now() + LONG;
    while !done() {
        assert!(std::time::Instant::now() < deadline, "never happened: {what}");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

#[tokio::test]
async fn every_change_in_a_burst_reaches_the_checks_that_watch_it() {
    let bed = Bed::new().await;
    let health = Health::new(bed.events.clone());
    let counter = || Arc::new(AtomicUsize::new(0));
    let (indexers, disks, both, neither) = (counter(), counter(), counter(), counter());
    for (name, watches, runs) in [
        ("IndexerCheck", vec!["indexer"], &indexers),
        ("DiskCheck", vec!["disk"], &disks),
        ("BothCheck", vec!["indexer", "disk"], &both),
        ("QuietCheck", vec![], &neither),
    ] {
        health.register(Arc::new(Scripted {
            name,
            findings: Arc::new(Mutex::new(Vec::new())),
            crashes: false,
            watches,
            runs: runs.clone(),
        }));
    }
    health.start();
    let ran = |c: &Arc<AtomicUsize>| c.load(Ordering::SeqCst);

    // Two different things change one right after the other.
    bed.events.publish("indexer", Action::Updated, Some(1), &serde_json::json!({}));
    bed.events.publish("disk", Action::Updated, Some(1), &serde_json::json!({}));
    eventually("the check that watches what changed second ran", || ran(&disks) == 1).await;
    eventually("the check that watches what changed first ran", || ran(&indexers) == 1).await;
    eventually("the check that watches both ran", || ran(&both) >= 1).await;

    // Something nobody watches, then something watched: the first does not hide the second.
    bed.events.publish("somethingElse", Action::Updated, Some(1), &serde_json::json!({}));
    bed.events.publish("disk", Action::Updated, Some(2), &serde_json::json!({}));
    eventually("a watched change after an unwatched one was noticed", || ran(&disks) == 2).await;
    eventually("the checks came to rest", || ran(&both) == 2).await;
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!((ran(&indexers), ran(&disks), ran(&both)), (1, 2, 2), "one run per burst for each check");
    assert_eq!(ran(&neither), 0, "a check that watches nothing only runs with all the others");
    health.shutdown();
}

#[tokio::test]
async fn the_built_in_checks_report_lost_root_folders_low_space_and_safe_mode() {
    let bed = Bed::new().await;
    let films = bed.root("film", "films").await;
    let shows = bed.root("show", "shows").await;
    let health = Health::new(bed.events.clone());
    health.register(Arc::new(RootFolderCheck(bed.roots.clone())));
    health.register(Arc::new(AppDataCheck { fs: bed.fs.clone(), low_space: 1 }));
    health.register(Arc::new(SafeModeCheck { fs: bed.fs.clone() }));
    assert!(health.run_all().await.is_empty(), "{:?}", health.issues());
    // The write test in the data directory cleans up after itself.
    assert_eq!(std::fs::read_dir(bed.fs.app_data()).unwrap().count(), 0);

    // The check runs again by itself when root folders change.
    health.start();
    let mut events = bed.events.subscribe();
    std::fs::remove_dir(&shows.path).unwrap();
    bed.roots.delete(films.id).await.unwrap();
    let deadline = tokio::time::Instant::now() + LONG;
    loop {
        match tokio::time::timeout_at(deadline, events.recv())
            .await
            .expect("the root folder check did not run again")
        {
            Received::Event(e) if e.resource == "health" => break,
            _ => {}
        }
    }
    let issues = health.issues();
    assert_eq!(issues.len(), 1);
    assert_eq!((issues[0].level, issues[0].source.as_str()), (Level::Error, "RootFolderCheck"));
    assert_eq!(issues[0].message, format!("Root folder {} is missing or cannot be read", shows.path));
    health.shutdown();

    // Through the command, as the scheduler and the interface run it.
    let queue = CommandQueue::new(bed.db.db().clone(), bed.events.clone(), 1);
    queue.register(Arc::new(CheckHealthCommand(health.clone()))).unwrap();
    queue.start().await.unwrap();
    let ran = queue.run(CHECK_HEALTH, json!({}), LONG).await.unwrap();
    assert_eq!(
        (ran.status, ran.label.as_str(), ran.message.as_deref()),
        (Status::Completed, "Check Health", Some("1 issue"))
    );
    queue.shutdown(LONG).await;

    // Low space is measured against a threshold; more than any disk has always trips it.
    let tight = Health::new(bed.events.clone());
    tight.register(Arc::new(AppDataCheck { fs: bed.fs.clone(), low_space: u64::MAX }));
    let issues = tight.run_all().await;
    assert_eq!(issues.len(), 1);
    assert!(issues[0].level == Level::Warning && issues[0].message.contains("MiB free"), "{issues:?}");

    let safe = Bed::with(true).await;
    let health = Health::new(safe.events.clone());
    health.register(Arc::new(SafeModeCheck { fs: safe.fs.clone() }));
    health.register(Arc::new(AppDataCheck { fs: safe.fs.clone(), low_space: 1 }));
    let issues = health.run_all().await;
    assert_eq!(issues.len(), 1, "{issues:?}");
    assert_eq!(issues[0].level, Level::Notice);
    assert!(issues[0].message.starts_with("Safe mode is on"));
}
