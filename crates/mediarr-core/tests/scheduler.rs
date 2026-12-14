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
use mediarr_core::entity::scheduled_task;
use mediarr_core::events::{Action, Received};
use mediarr_core::health::{
    AppDataCheck, CHECK_HEALTH, CheckHealthCommand, Health, HealthCheck, HealthIssue, Level, RootFolderCheck,
    SafeModeCheck,
};
use mediarr_core::scheduler::{Scheduler, TaskDefinition};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, EntityTrait, IntoActiveModel};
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
    // The queue runs, so the command may already have ended: it is looked for among the
    // finished ones too.
    let sweep = t.queue.list(5).await.unwrap().into_iter().find(|c| c.name == "Sweep").unwrap();
    assert_eq!(t.queue.wait(sweep.id, LONG).await.unwrap().status, Status::Failed);
    assert!(t.scheduler.tick(mediarr_db::now()).await.unwrap().is_empty());
    assert!(t.scheduler.get("Sweep").await.unwrap().last_execution.unwrap() > start);
    t.queue.shutdown(LONG).await;
}

/// Waits until the command has started.
async fn started(queue: &CommandQueue, id: i64) {
    let deadline = tokio::time::Instant::now() + LONG;
    while queue.get(id).await.unwrap().status != Status::Started {
        assert!(tokio::time::Instant::now() < deadline, "command {id} did not start");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// A second process on the same database: a queue and a scheduler of its own, started.
async fn next_process(t: &Tasks) -> (CommandQueue, Scheduler) {
    let queue = CommandQueue::new(t.bed.db.db().clone(), t.bed.events.clone(), 2);
    queue
        .register(Arc::new(Counted { name: "Crawl", runs: t.runs.clone(), takes: LONG, fails: false }))
        .unwrap();
    let scheduler = Scheduler::new(t.bed.db.db().clone(), t.bed.events.clone(), queue.clone());
    scheduler.register(TaskDefinition::every("Crawl", HOUR)).unwrap();
    queue.start().await.unwrap();
    scheduler.sync(mediarr_db::now()).await.unwrap();
    (queue, scheduler)
}

#[tokio::test]
async fn a_run_a_person_cancelled_waits_for_its_next_turn_and_one_the_application_stopped_runs_again_after_the_next_start()
 {
    let t = tasks().await;
    let start = mediarr_db::now() - chrono::Duration::hours(2);
    t.scheduler.register(TaskDefinition::every("Crawl", HOUR)).unwrap();
    t.scheduler.sync(start).await.unwrap();
    t.queue.start().await.unwrap();

    assert_eq!(t.scheduler.tick(mediarr_db::now()).await.unwrap(), ["Crawl"]);
    let first = t.queue.list(0).await.unwrap()[0].clone();
    started(&t.queue, first.id).await;
    t.queue.cancel(first.id).await.unwrap();
    assert_eq!(t.queue.wait(first.id, LONG).await.unwrap().status, Status::Cancelled);
    assert!(
        t.scheduler.tick(mediarr_db::now()).await.unwrap().is_empty(),
        "a run the user cancelled started again at once"
    );
    let after_cancel = t.scheduler.get("Crawl").await.unwrap().last_execution;
    assert!(after_cancel.unwrap() > start);

    // The task's next run is under way when the application is stopped, for real: the queue
    // asks the command to stop, and it does.
    let later = mediarr_db::now() + chrono::Duration::hours(2);
    assert_eq!(t.scheduler.tick(later).await.unwrap(), ["Crawl"]);
    let second = t.queue.list(0).await.unwrap()[0].clone();
    started(&t.queue, second.id).await;
    t.scheduler.shutdown();
    t.queue.shutdown(LONG).await;
    let stopped = t.queue.get(second.id).await.unwrap();
    assert_eq!(stopped.status, Status::Stopped, "stopped by the shutdown, which is not a person cancelling");

    // The next start. The run that was cut short does not count as a run, so the task is
    // still due, and this start's first look queues it again.
    let (queue, scheduler) = next_process(&t).await;
    assert_eq!(scheduler.get("Crawl").await.unwrap().last_execution, after_cancel);
    assert_eq!(scheduler.tick(later).await.unwrap(), ["Crawl"], "the interrupted run was not made up for");
    let third = queue.list(0).await.unwrap()[0].clone();
    assert_ne!(third.id, second.id);
    started(&queue, third.id).await;

    // The same when the application does not stop but dies: the run stays marked as started,
    // the next start marks it orphaned, and the task is due again.
    queue.shutdown(Duration::ZERO).await;
    scheduler.shutdown();
    mark_started(&t, third.id).await;
    let (queue, scheduler) = next_process(&t).await;
    assert_eq!(queue.get(third.id).await.unwrap().status, Status::Orphaned);
    assert_eq!(scheduler.get("Crawl").await.unwrap().last_execution, after_cancel);
    assert_eq!(scheduler.tick(later).await.unwrap(), ["Crawl"]);
    queue.shutdown(LONG).await;
}

/// Puts a command back to what a process that died while running it leaves: marked as
/// started, with no end.
async fn mark_started(t: &Tasks, id: i64) {
    use mediarr_core::entity::command;
    let row = command::Entity::find_by_id(id).one(t.bed.db.db().conn()).await.unwrap().unwrap();
    let mut row = row.into_active_model();
    row.status = Set("started".to_string());
    row.ended_at = Set(None);
    row.update(t.bed.db.db().conn()).await.unwrap();
}

/// Writes a task's row as no request could: what a damaged or hand-edited database holds.
async fn store(t: &Tasks, name: &str, interval_secs: i64, last_execution: Option<DateTime<Utc>>) {
    let row = scheduled_task::Entity::find_by_id(name.to_string())
        .one(t.bed.db.db().conn())
        .await
        .unwrap()
        .unwrap();
    let mut row = row.into_active_model();
    row.interval_secs = Set(interval_secs);
    row.last_execution = Set(last_execution);
    row.update(t.bed.db.db().conn()).await.unwrap();
}

#[tokio::test]
async fn a_stored_interval_or_last_run_that_makes_no_sense_stops_neither_the_scheduler_nor_a_start() {
    let t = tasks().await;
    let start = mediarr_db::now();
    t.scheduler.register(TaskDefinition::every("Tidy", HOUR).min(Duration::from_secs(600))).unwrap();
    t.scheduler.register(TaskDefinition::every("Crawl", HOUR)).unwrap();
    t.scheduler.sync(start).await.unwrap();

    // Every interval a row can hold is read as one within the task's limits, and the next
    // run is a time: listing, getting and looking for due tasks all go on.
    let mut checked = 0;
    for (stored, read) in [
        (i64::MAX, 30 * 86_400),
        (i64::MAX / 1000, 30 * 86_400),
        (8_639_999_999_913_600, 30 * 86_400),
        (30 * 86_400 + 1, 30 * 86_400),
        (599, 600),
        (-1, 600),
        (i64::MIN, 600),
        (0, 0),
        (900, 900),
    ] {
        store(&t, "Tidy", stored, Some(start)).await;
        let listed = t.scheduler.list().await.unwrap();
        let tidy = listed.iter().find(|task| task.name == "Tidy").unwrap();
        assert_eq!(tidy.interval_secs, read, "{stored}");
        let next = (read != 0).then(|| start + chrono::Duration::seconds(read));
        assert_eq!(tidy.next_execution, next, "{stored}");
        assert_eq!(t.scheduler.get("Tidy").await.unwrap(), *tidy);
        assert!(t.scheduler.tick(start).await.unwrap().is_empty(), "{stored}");
        checked += 1;
    }
    assert_eq!(checked, 9);

    // A last run in the future is a clock that was ahead. It counts as now: the task is due
    // one interval from now, not one interval after a date years away.
    let ahead = start + chrono::Duration::days(3650);
    store(&t, "Tidy", 900, Some(ahead)).await;
    let now = mediarr_db::now();
    let tidy = t.scheduler.get("Tidy").await.unwrap();
    assert!(tidy.last_execution.unwrap() <= mediarr_db::now(), "{:?}", tidy.last_execution);
    let next = tidy.next_execution.unwrap();
    assert!(
        next >= now + chrono::Duration::seconds(900)
            && next <= mediarr_db::now() + chrono::Duration::seconds(900)
    );
    // The first look sets the row right, and the task runs an interval after that look.
    let looked = mediarr_db::now();
    assert!(t.scheduler.tick(looked).await.unwrap().is_empty());
    let stored = scheduled_task::Entity::find_by_id("Tidy".to_string())
        .one(t.bed.db.db().conn())
        .await
        .unwrap()
        .unwrap();
    assert_eq!(stored.last_execution, Some(looked));
    assert_eq!(t.scheduler.tick(looked + chrono::Duration::seconds(901)).await.unwrap(), ["Tidy"]);
    t.queue.cancel(t.queue.list(0).await.unwrap()[0].id).await.unwrap();

    // With the worst of both in the table, the application still starts and its tasks run.
    store(&t, "Tidy", i64::MAX, Some(DateTime::<Utc>::MAX_UTC - chrono::Duration::days(1))).await;
    store(&t, "Crawl", i64::MIN, None).await;
    t.queue.start().await.unwrap();
    t.scheduler.start(Duration::from_millis(50)).await.unwrap();
    assert_eq!(t.scheduler.list().await.unwrap().len(), 2);
    let by_hand = t.scheduler.run_now("Tidy").await.unwrap();
    assert_eq!(t.queue.wait(by_hand.id, LONG).await.unwrap().status, Status::Completed);
    t.scheduler.shutdown();
    t.queue.shutdown(LONG).await;
}

#[tokio::test]
async fn a_task_that_cannot_be_queued_does_not_keep_the_others_from_their_turn() {
    let t = tasks().await;
    let start = mediarr_db::now() - chrono::Duration::hours(2);
    // `Absent` is a task whose command the queue does not have; it comes first by name.
    t.scheduler.register(TaskDefinition::every("Absent", HOUR)).unwrap();
    t.scheduler.register(TaskDefinition::every("Tidy", HOUR)).unwrap();
    t.scheduler.sync(start).await.unwrap();

    let tick = t.scheduler.tick_report(mediarr_db::now()).await.unwrap();
    assert_eq!(tick.queued, ["Tidy"]);
    assert_eq!(tick.failed.len(), 1);
    assert!(
        matches!(&tick.failed[0], (name, Error::Invalid(m)) if name == "Absent" && m.contains("unknown command")),
        "{:?}",
        tick.failed
    );
    assert_eq!(t.scheduler.tick(mediarr_db::now()).await.unwrap(), ["Tidy"], "the plain form says the same");

    // The same at start: a task that runs at start and cannot be queued does not stop it.
    let other = Scheduler::new(t.bed.db.db().clone(), t.bed.events.clone(), t.queue.clone());
    other.register(TaskDefinition::every("Absent", HOUR).at_start()).unwrap();
    other.register(TaskDefinition::every("Tidy", HOUR).at_start()).unwrap();
    other.start(Duration::from_secs(3600)).await.unwrap();
    assert!(t.queue.list(0).await.unwrap().iter().any(|c| c.name == "Tidy"));
    other.shutdown();
}

#[test]
fn a_task_whose_limits_make_no_sense_is_not_registered() {
    let queue_less = |definition: TaskDefinition| {
        let runtime = tokio::runtime::Builder::new_current_thread().enable_all().build().unwrap();
        runtime.block_on(async {
            let t = tasks().await;
            t.scheduler.register(definition).map_err(|e| e.to_string())
        })
    };
    let day = Duration::from_secs(86_400);
    assert!(queue_less(TaskDefinition::every("Tidy", HOUR)).is_ok());
    assert!(queue_less(TaskDefinition::every("Tidy", day * 365)).is_ok(), "a long default is its own limit");
    assert!(queue_less(TaskDefinition::every("Tidy", day * 3650)).is_ok());
    for bad in [
        TaskDefinition::every("Tidy", HOUR).max(day * 3651),
        TaskDefinition::every("Tidy", day * 3651),
        TaskDefinition::every("Tidy", Duration::MAX),
        TaskDefinition::every("Tidy", HOUR).min(day).max(HOUR),
        TaskDefinition::every("Tidy", HOUR).max(Duration::from_secs(60)),
        TaskDefinition::every("Tidy", HOUR).min(Duration::ZERO),
    ] {
        let refused = queue_less(bad.clone());
        assert!(matches!(&refused, Err(m) if m.contains("limits")), "{bad:?}: {refused:?}");
    }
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
    // There is a longest interval too, and nothing above it is taken: not a second more, and
    // none of the numbers a time cannot be moved by.
    assert_eq!((changed.min_interval_secs, changed.max_interval_secs), (600, 30 * 86_400));
    for too_long in [30 * 86_400 + 1, 315_360_001, 8_639_999_999_913_600, i64::MAX / 1000, i64::MAX] {
        assert!(
            matches!(t.scheduler.set_interval("Tidy", too_long).await, Err(Error::Invalid(m)) if m.contains("less often than every 2592000 seconds")),
            "{too_long} was taken"
        );
    }
    assert_eq!(t.scheduler.get("Tidy").await.unwrap().interval_secs, 900, "a refused change changed nothing");
    assert_eq!(t.scheduler.set_interval("Tidy", 30 * 86_400).await.unwrap().interval_secs, 30 * 86_400);
    t.scheduler.set_interval("Tidy", 900).await.unwrap();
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

/// A check that never comes back, as one looking at a network share that went away does.
struct Hangs {
    runs: Arc<AtomicUsize>,
}

#[async_trait::async_trait]
impl HealthCheck for Hangs {
    fn name(&self) -> &'static str {
        "HangingCheck"
    }

    fn triggers(&self) -> Vec<&'static str> {
        vec!["disk"]
    }

    async fn check(&self) -> Vec<HealthIssue> {
        self.runs.fetch_add(1, Ordering::SeqCst);
        std::future::pending().await
    }
}

#[tokio::test]
async fn a_check_that_does_not_finish_in_time_is_reported_and_holds_up_nothing() {
    let bed = Bed::new().await;
    let health = Health::with_time_limit(bed.events.clone(), Duration::from_millis(200));
    let (hung, quick) = (Arc::new(AtomicUsize::new(0)), Arc::new(AtomicUsize::new(0)));
    health.register(Arc::new(Hangs { runs: hung.clone() }));
    health.register(Arc::new(Scripted {
        name: "DiskCheck",
        findings: Arc::new(Mutex::new(vec![HealthIssue::new(Level::Warning, "Disk is filling up")])),
        crashes: false,
        watches: vec!["disk"],
        runs: quick.clone(),
    }));

    let issues = health.run_all().await;
    let shown: Vec<(Level, &str, &str)> =
        issues.iter().map(|i| (i.level, i.source.as_str(), i.message.as_str())).collect();
    assert_eq!(
        shown,
        [
            (Level::Warning, "DiskCheck", "Disk is filling up"),
            (
                Level::Warning,
                "HangingCheck",
                "The health check HangingCheck did not finish within a second; what it looks at may be unreachable"
            ),
        ]
    );

    // The loop that runs checks after changes goes on: every change reaches the checks again,
    // though one of them never finishes.
    health.start();
    let ran = |c: &Arc<AtomicUsize>| c.load(Ordering::SeqCst);
    for round in 2..=4 {
        bed.events.publish("disk", Action::Updated, Some(round), &json!({}));
        eventually("the checks ran again after a change", || ran(&quick) == round as usize).await;
        eventually("the hanging check was tried again", || ran(&hung) == round as usize).await;
    }
    health.shutdown();
}
