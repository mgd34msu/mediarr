//! The command queue on the database under test: ordering, exclusivity, cancellation,
//! failures, history and what happens across a restart.

use std::collections::HashSet;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use mediarr_core::commands::{
    Command, CommandContext, CommandHandler, CommandQueue, Exclusivity, Priority, Status, Trigger,
};
use mediarr_core::events::{Action, EventBus, Received};
use mediarr_core::{Error, migrations};
use mediarr_db::MigrationSet;
use mediarr_testkit::TestDb;
use serde_json::json;
use tokio::sync::Notify;

const LONG: Duration = Duration::from_secs(20);

/// Lets a test decide when each running command may finish, and records what ran when.
#[derive(Default)]
struct Control {
    released: Mutex<HashSet<String>>,
    changed: Notify,
    log: Mutex<Vec<String>>,
}

impl Control {
    fn release(&self, tag: &str) {
        self.released.lock().unwrap().insert(tag.to_string());
        self.changed.notify_waiters();
    }

    async fn until_released(&self, tag: &str) {
        loop {
            let waiting = self.changed.notified();
            if self.released.lock().unwrap().contains(tag) {
                return;
            }
            waiting.await;
        }
    }

    fn note(&self, entry: String) {
        self.log.lock().unwrap().push(entry);
    }

    fn log(&self) -> Vec<String> {
        self.log.lock().unwrap().clone()
    }
}

/// A command that runs until the test releases the tag in its body.
struct Held {
    name: &'static str,
    exclusivity: Exclusivity,
    control: Arc<Control>,
    /// Whether the command stops when asked to.
    heeds_cancel: bool,
}

#[async_trait::async_trait]
impl CommandHandler for Held {
    fn name(&self) -> &'static str {
        self.name
    }

    fn exclusivity(&self) -> Exclusivity {
        self.exclusivity
    }

    fn validate(&self, body: &serde_json::Value) -> Result<(), String> {
        match body.get("tag") {
            Some(tag) if tag.is_string() => Ok(()),
            _ => Err(format!("{} needs a tag", self.name)),
        }
    }

    async fn run(&self, ctx: &CommandContext, body: serde_json::Value) -> Result<Option<String>, String> {
        let tag = body["tag"].as_str().unwrap_or_default().to_string();
        self.control.note(format!("start {tag}"));
        if let Some(progress) = body["progress"].as_str() {
            ctx.progress(progress).await;
        }
        if self.heeds_cancel {
            tokio::select! {
                () = self.control.until_released(&tag) => {}
                () = ctx.cancelled() => {
                    self.control.note(format!("stopped {tag}"));
                    return Err("stopped on request".into());
                }
            }
        } else {
            self.control.until_released(&tag).await;
        }
        self.control.note(format!("end {tag}"));
        match body["outcome"].as_str() {
            Some("fail") => Err(format!("{tag} could not be done")),
            Some("panic") => panic!("{tag} went wrong"),
            Some("silent") => Ok(None),
            _ => Ok(Some(format!("{tag} done"))),
        }
    }
}

struct Bed {
    db: TestDb,
    events: EventBus,
    control: Arc<Control>,
}

impl Bed {
    async fn new() -> Self {
        let db = TestDb::empty().await;
        db.migrate(MigrationSet::new().extend(migrations::all()).unwrap()).await.unwrap();
        Self { db, events: EventBus::default(), control: Arc::new(Control::default()) }
    }

    /// A queue with the test commands: `Free` (no exclusivity), `Single` (one of its name),
    /// `MoveA` and `MoveB` (one of the group `files`), `Alone` (runs with nothing else) and
    /// `Stubborn` (ignores requests to stop).
    fn queue(&self, workers: usize) -> CommandQueue {
        let queue = CommandQueue::new(self.db.db().clone(), self.events.clone(), workers);
        for (name, exclusivity, heeds_cancel) in [
            ("Free", Exclusivity::None, true),
            ("Single", Exclusivity::Type, true),
            ("MoveA", Exclusivity::Group("files"), true),
            ("MoveB", Exclusivity::Group("files"), true),
            ("Alone", Exclusivity::Global, true),
            ("Stubborn", Exclusivity::None, false),
        ] {
            queue
                .register(Arc::new(Held { name, exclusivity, control: self.control.clone(), heeds_cancel }))
                .unwrap();
        }
        queue
    }
}

async fn push(queue: &CommandQueue, name: &str, tag: &str) -> Command {
    queue.push(name, json!({ "tag": tag }), Priority::Normal, Trigger::Manual).await.unwrap()
}

/// Waits until the command has the status, or fails after a generous timeout.
async fn until(queue: &CommandQueue, id: i64, status: Status) -> Command {
    let deadline = tokio::time::Instant::now() + LONG;
    loop {
        let command = queue.get(id).await.unwrap();
        if command.status == status {
            return command;
        }
        assert!(
            tokio::time::Instant::now() < deadline,
            "command {id} is {:?}, expected {status:?}",
            command.status
        );
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Gives the queue time to start anything it is going to start.
async fn settle() {
    tokio::time::sleep(Duration::from_millis(250)).await;
}

async fn statuses(queue: &CommandQueue, ids: &[i64]) -> Vec<Status> {
    let mut out = Vec::new();
    for id in ids {
        out.push(queue.get(*id).await.unwrap().status);
    }
    out
}

#[tokio::test]
async fn a_command_runs_and_its_status_times_message_and_events_are_recorded() {
    let bed = Bed::new().await;
    let queue = bed.queue(2);
    assert_eq!(queue.names(), ["Alone", "Free", "MoveA", "MoveB", "Single", "Stubborn"]);
    let mut events = bed.events.subscribe();
    queue.start().await.unwrap();

    let queued = queue
        .push("Free", json!({ "tag": "a", "progress": "Halfway" }), Priority::Normal, Trigger::Scheduled)
        .await
        .unwrap();
    assert_eq!(
        (queued.name.as_str(), queued.label.as_str(), queued.status, queued.trigger),
        ("Free", "Free", Status::Queued, Trigger::Scheduled)
    );
    assert_eq!(
        (queued.started_at, queued.ended_at, queued.duration_ms, &queued.message),
        (None, None, None, &None)
    );

    // While it runs, its progress is visible.
    let deadline = tokio::time::Instant::now() + LONG;
    let running = loop {
        let now = queue.get(queued.id).await.unwrap();
        if now.status == Status::Started && now.message.is_some() {
            break now;
        }
        assert!(tokio::time::Instant::now() < deadline, "the command never reported progress");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    assert_eq!(running.message.as_deref(), Some("Halfway"));
    assert!(running.started_at.is_some() && running.ended_at.is_none());
    assert_eq!(queue.pending_count().await.unwrap(), 1);

    bed.control.release("a");
    let done = queue.wait(queued.id, LONG).await.unwrap();
    assert_eq!((done.status, done.message.as_deref()), (Status::Completed, Some("a done")));
    let (started, ended) = (done.started_at.unwrap(), done.ended_at.unwrap());
    assert!(done.queued_at <= started && started <= ended);
    assert_eq!(done.duration_ms, Some((ended - started).num_milliseconds()));
    assert_eq!(queue.pending_count().await.unwrap(), 0);

    // Created, started, progress, ended: each change is announced with the command as it then was.
    let mut seen = Vec::new();
    while let Some(Received::Event(e)) = events.try_recv() {
        assert_eq!((e.resource.as_str(), e.id), ("command", Some(queued.id)));
        seen.push((
            e.action,
            e.body["status"].as_str().unwrap().to_string(),
            e.body["message"].as_str().map(str::to_string),
        ));
    }
    assert_eq!(
        seen,
        [
            (Action::Created, "queued".to_string(), None),
            (Action::Updated, "started".to_string(), None),
            (Action::Updated, "started".to_string(), Some("Halfway".to_string())),
            (Action::Updated, "completed".to_string(), Some("a done".to_string())),
        ]
    );

    // A command that ends without a closing message keeps its last progress message.
    let silent = queue
        .run("Free", json!({ "tag": "a", "progress": "Nearly there", "outcome": "silent" }), LONG)
        .await
        .unwrap();
    assert_eq!(
        (silent.status, silent.message.as_deref(), silent.priority),
        (Status::Completed, Some("Nearly there"), Priority::High)
    );
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn commands_nobody_can_run_are_refused_before_they_are_queued() {
    let bed = Bed::new().await;
    let queue = bed.queue(1);
    match queue.push("Reticulate", json!({}), Priority::Normal, Trigger::Manual).await {
        Err(Error::Invalid(message)) => assert!(message.contains("known commands: Alone, Free"), "{message}"),
        other => panic!("{other:?}"),
    }
    assert!(
        matches!(queue.push("Free", json!({}), Priority::Normal, Trigger::Manual).await, Err(Error::Invalid(m)) if m == "Free needs a tag")
    );
    assert!(matches!(
        queue.push("Free", serde_json::Value::Null, Priority::Normal, Trigger::Manual).await,
        Err(Error::Invalid(_))
    ));
    assert_eq!(queue.pending_count().await.unwrap(), 0);
    assert!(matches!(queue.get(1).await, Err(Error::NotFound(_))));
    assert!(matches!(queue.cancel(1).await, Err(Error::NotFound(_))));
    // A name can only mean one thing.
    let again = Held {
        name: "Free",
        exclusivity: Exclusivity::None,
        control: bed.control.clone(),
        heeds_cancel: true,
    };
    assert!(
        matches!(queue.register(Arc::new(again)), Err(Error::Invalid(m)) if m.contains("registered twice"))
    );
}

#[tokio::test]
async fn the_same_work_is_queued_once_while_it_is_waiting_or_running() {
    let bed = Bed::new().await;
    let queue = bed.queue(1);
    let first = queue
        .push(
            "Free",
            json!({ "tag": "a", "ids": [1, 2], "deep": { "x": 1, "y": 2 } }),
            Priority::Low,
            Trigger::Manual,
        )
        .await
        .unwrap();
    // The same body with its keys in another order is the same work.
    let same = queue
        .push(
            "Free",
            json!({ "deep": { "y": 2, "x": 1 }, "ids": [1, 2], "tag": "a" }),
            Priority::High,
            Trigger::Scheduled,
        )
        .await
        .unwrap();
    assert_eq!(same.id, first.id);
    assert_eq!(
        (same.priority, same.trigger),
        (Priority::Low, Trigger::Manual),
        "the waiting command is returned as it is"
    );
    // Other bodies, and other commands with the same body, are other work.
    let other_order = queue
        .push(
            "Free",
            json!({ "tag": "a", "ids": [2, 1], "deep": { "x": 1, "y": 2 } }),
            Priority::Normal,
            Trigger::Manual,
        )
        .await
        .unwrap();
    let other_name = queue
        .push(
            "Single",
            json!({ "tag": "a", "ids": [1, 2], "deep": { "x": 1, "y": 2 } }),
            Priority::Normal,
            Trigger::Manual,
        )
        .await
        .unwrap();
    assert_eq!(HashSet::from([first.id, other_order.id, other_name.id]).len(), 3);
    assert_eq!(queue.pending_count().await.unwrap(), 3);

    queue.start().await.unwrap();
    until(&queue, first.id, Status::Queued).await;
    let running_first = until(&queue, other_order.id, Status::Started).await;
    assert_eq!(
        queue.push("Free", running_first.body.clone(), Priority::Normal, Trigger::Manual).await.unwrap().id,
        other_order.id
    );
    bed.control.release("a");
    for id in [first.id, other_order.id, other_name.id] {
        assert_eq!(queue.wait(id, LONG).await.unwrap().status, Status::Completed);
    }
    // Once it has ended, the same work can be asked for again.
    let again = queue.push("Free", first.body.clone(), Priority::Normal, Trigger::Manual).await.unwrap();
    assert_ne!(again.id, first.id);
    assert_eq!(queue.wait(again.id, LONG).await.unwrap().status, Status::Completed);
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn waiting_commands_run_by_priority_then_in_the_order_they_were_queued() {
    let bed = Bed::new().await;
    let queue = bed.queue(1);
    let mut ids = Vec::new();
    for (tag, priority) in [
        ("low-1", Priority::Low),
        ("normal-1", Priority::Normal),
        ("high-1", Priority::High),
        ("normal-2", Priority::Normal),
        ("high-2", Priority::High),
        ("low-2", Priority::Low),
    ] {
        bed.control.release(tag);
        ids.push(queue.push("Free", json!({ "tag": tag }), priority, Trigger::Manual).await.unwrap().id);
    }
    // The list shows what will run next first.
    let listed: Vec<String> =
        queue.list(0).await.unwrap().iter().map(|c| c.body["tag"].as_str().unwrap().to_string()).collect();
    assert_eq!(listed, ["high-1", "high-2", "normal-1", "normal-2", "low-1", "low-2"]);

    queue.start().await.unwrap();
    for id in &ids {
        queue.wait(*id, LONG).await.unwrap();
    }
    let starts: Vec<String> =
        bed.control.log().into_iter().filter_map(|l| l.strip_prefix("start ").map(str::to_string)).collect();
    assert_eq!(starts, ["high-1", "high-2", "normal-1", "normal-2", "low-1", "low-2"]);
    // One worker: nothing overlapped.
    let log = bed.control.log();
    for pair in log.chunks(2) {
        assert_eq!(pair[0].replace("start ", ""), pair[1].replace("end ", ""), "{log:?}");
    }

    // Finished commands are listed newest first, as many as asked for.
    let history: Vec<String> =
        queue.list(4).await.unwrap().iter().map(|c| c.body["tag"].as_str().unwrap().to_string()).collect();
    assert_eq!(history, ["low-2", "low-1", "normal-2", "normal-1"]);
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn exclusive_commands_do_not_overlap_with_what_they_exclude() {
    let bed = Bed::new().await;
    let queue = bed.queue(8);
    queue.start().await.unwrap();

    // No exclusivity: both run. One of a name: the second waits. One of a group: likewise,
    // across names.
    let free = [push(&queue, "Free", "free-1").await.id, push(&queue, "Free", "free-2").await.id];
    let single = [push(&queue, "Single", "single-1").await.id, push(&queue, "Single", "single-2").await.id];
    let moves = [
        push(&queue, "MoveA", "move-1").await.id,
        push(&queue, "MoveB", "move-2").await.id,
        push(&queue, "MoveA", "move-3").await.id,
    ];
    settle().await;
    assert_eq!(statuses(&queue, &free).await, [Status::Started, Status::Started]);
    assert_eq!(statuses(&queue, &single).await, [Status::Started, Status::Queued]);
    assert_eq!(statuses(&queue, &moves).await, [Status::Started, Status::Queued, Status::Queued]);

    // A command that must run alone waits for everything running, and holds back what was
    // queued behind it even though that could otherwise start.
    let alone = push(&queue, "Alone", "alone").await.id;
    let behind = push(&queue, "Free", "behind").await.id;
    settle().await;
    assert_eq!(statuses(&queue, &[alone, behind]).await, [Status::Queued, Status::Queued]);

    // What was queued ahead of it still takes its turn first.
    bed.control.release("single-1");
    until(&queue, single[1], Status::Started).await;
    bed.control.release("move-1");
    until(&queue, moves[1], Status::Started).await;
    assert_eq!(queue.get(moves[2]).await.unwrap().status, Status::Queued);
    for tag in ["free-1", "free-2", "single-2", "move-2"] {
        bed.control.release(tag);
    }
    until(&queue, moves[2], Status::Started).await;
    settle().await;
    assert_eq!(statuses(&queue, &[alone, behind]).await, [Status::Queued, Status::Queued]);
    bed.control.release("move-3");

    // Now it runs, alone.
    until(&queue, alone, Status::Started).await;
    let late = push(&queue, "Single", "late").await.id;
    settle().await;
    assert_eq!(statuses(&queue, &[behind, late]).await, [Status::Queued, Status::Queued]);
    let log = bed.control.log();
    let position = |entry: &str| {
        log.iter().position(|l| l == entry).unwrap_or_else(|| panic!("{entry} is not in {log:?}"))
    };
    for earlier in ["end free-1", "end free-2", "end single-2", "end move-2", "end move-3"] {
        assert!(position(earlier) < position("start alone"), "{log:?}");
    }
    assert!(
        position("end single-1") < position("start single-2")
            && position("end move-1") < position("start move-2"),
        "{log:?}"
    );
    assert!(position("end move-2") < position("start move-3"), "{log:?}");

    bed.control.release("alone");
    bed.control.release("behind");
    bed.control.release("late");
    for id in [alone, behind, late] {
        assert_eq!(queue.wait(id, LONG).await.unwrap().status, Status::Completed);
    }
    let log = bed.control.log();
    let position = |entry: &str| log.iter().position(|l| l == entry).unwrap();
    assert!(
        position("end alone") < position("start behind") && position("end alone") < position("start late"),
        "{log:?}"
    );
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn no_more_commands_run_at_once_than_there_are_workers() {
    let bed = Bed::new().await;
    let queue = bed.queue(2);
    queue.start().await.unwrap();
    let ids = [
        push(&queue, "Free", "a").await.id,
        push(&queue, "Free", "b").await.id,
        push(&queue, "Free", "c").await.id,
    ];
    settle().await;
    assert_eq!(statuses(&queue, &ids).await, [Status::Started, Status::Started, Status::Queued]);
    bed.control.release("b");
    until(&queue, ids[2], Status::Started).await;
    assert_eq!(queue.get(ids[0]).await.unwrap().status, Status::Started);
    bed.control.release("a");
    bed.control.release("c");
    for id in ids {
        queue.wait(id, LONG).await.unwrap();
    }
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn a_waiting_command_is_cancelled_at_once_and_a_running_one_when_it_stops() {
    let bed = Bed::new().await;
    let queue = bed.queue(1);
    queue.start().await.unwrap();
    let running = push(&queue, "Single", "running").await;
    let waiting = push(&queue, "Single", "waiting").await;
    until(&queue, running.id, Status::Started).await;

    let cancelled = queue.cancel(waiting.id).await.unwrap();
    assert_eq!(
        (cancelled.status, cancelled.message.as_deref()),
        (Status::Cancelled, Some("Cancelled before it started"))
    );
    assert!(
        cancelled.started_at.is_none() && cancelled.ended_at.is_some() && cancelled.duration_ms.is_none()
    );
    assert!(matches!(queue.cancel(waiting.id).await, Err(Error::Conflict(m)) if m.contains("already ended")));

    // Asking a running command to stop returns it as it is; it ends when the work notices.
    assert_eq!(queue.cancel(running.id).await.unwrap().status, Status::Started);
    let stopped = queue.wait(running.id, LONG).await.unwrap();
    assert_eq!((stopped.status, stopped.message.as_deref()), (Status::Cancelled, Some("Cancelled")));
    assert!(bed.control.log().contains(&"stopped running".to_string()));
    assert!(!bed.control.log().contains(&"start waiting".to_string()), "a cancelled command ran");

    // A command that finishes its work despite being asked to stop is still reported cancelled.
    let stubborn = push(&queue, "Stubborn", "stubborn").await;
    until(&queue, stubborn.id, Status::Started).await;
    queue.cancel(stubborn.id).await.unwrap();
    settle().await;
    assert_eq!(queue.get(stubborn.id).await.unwrap().status, Status::Started);
    bed.control.release("stubborn");
    let ended = queue.wait(stubborn.id, LONG).await.unwrap();
    assert_eq!((ended.status, ended.message.as_deref()), (Status::Cancelled, Some("stubborn done")));
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn a_command_that_fails_or_crashes_is_recorded_and_the_queue_carries_on() {
    let bed = Bed::new().await;
    let queue = bed.queue(1);
    queue.start().await.unwrap();
    for tag in ["bad", "worse", "fine"] {
        bed.control.release(tag);
    }
    let failed = queue.run("Single", json!({ "tag": "bad", "outcome": "fail" }), LONG).await.unwrap();
    assert_eq!((failed.status, failed.message.as_deref()), (Status::Failed, Some("bad could not be done")));
    let crashed = queue
        .run("Single", json!({ "tag": "worse", "outcome": "panic", "progress": "Working" }), LONG)
        .await
        .unwrap();
    assert_eq!(crashed.status, Status::Failed);
    assert_eq!(crashed.message.as_deref(), Some("The command stopped unexpectedly (internal error)"));
    assert!(crashed.ended_at.is_some());
    // The same kind of command runs again afterwards: nothing was left marked as running.
    let fine = queue.run("Single", json!({ "tag": "fine" }), LONG).await.unwrap();
    assert_eq!(fine.status, Status::Completed);
    assert_eq!(queue.pending_count().await.unwrap(), 0);
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn after_a_restart_interrupted_commands_are_orphaned_and_waiting_ones_run() {
    let bed = Bed::new().await;
    // The first process: one command running, two waiting, when it stops without warning.
    let before = bed.queue(1);
    let retired = Held {
        name: "Retired",
        exclusivity: Exclusivity::None,
        control: bed.control.clone(),
        heeds_cancel: true,
    };
    before.register(Arc::new(retired)).unwrap();
    before.start().await.unwrap();
    let interrupted = push(&before, "Stubborn", "interrupted").await;
    until(&before, interrupted.id, Status::Started).await;
    let waiting = push(&before, "Single", "waiting").await;
    let unknown = push(&before, "Retired", "unknown").await;
    // Stops dispatching; the running command ignores the request and is never released, as
    // if the process had died under it.
    before.shutdown(Duration::ZERO).await;
    assert_eq!(
        statuses(&before, &[interrupted.id, waiting.id, unknown.id]).await,
        [Status::Started, Status::Queued, Status::Queued]
    );

    // The second process, which no longer has one of the commands.
    let after = bed.queue(1);
    let mut events = bed.events.subscribe();
    bed.control.release("waiting");
    after.start().await.unwrap();
    // Starting twice changes nothing.
    after.start().await.unwrap();

    let orphaned = after.get(interrupted.id).await.unwrap();
    assert_eq!(
        (orphaned.status, orphaned.message.as_deref()),
        (Status::Orphaned, Some("The application stopped while this was running"))
    );
    assert!(orphaned.ended_at.is_some());
    assert!(
        matches!(events.recv().await, Received::Event(e) if e.id == Some(interrupted.id) && e.body["status"] == "orphaned")
    );

    let ran = after.wait(waiting.id, LONG).await.unwrap();
    assert_eq!((ran.status, ran.message.as_deref()), (Status::Completed, Some("waiting done")));
    let dropped = after.wait(unknown.id, LONG).await.unwrap();
    assert_eq!(dropped.status, Status::Failed);
    assert!(dropped.message.as_deref().unwrap().contains("does not know this command"));
    assert_eq!(dropped.label, "Retired");
    assert_eq!(after.pending_count().await.unwrap(), 0);
    after.shutdown(LONG).await;
}

#[tokio::test]
async fn shutting_down_stops_running_commands_and_starts_no_more() {
    let bed = Bed::new().await;
    let queue = bed.queue(1);
    queue.start().await.unwrap();
    let running = push(&queue, "Single", "running").await;
    let waiting = push(&queue, "Single", "waiting").await;
    until(&queue, running.id, Status::Started).await;
    queue.shutdown(LONG).await;
    assert_eq!(queue.get(running.id).await.unwrap().status, Status::Cancelled);
    bed.control.release("waiting");
    settle().await;
    // Still waiting, to run at the next start.
    assert_eq!(queue.get(waiting.id).await.unwrap().status, Status::Queued);
    assert!(!bed.control.log().contains(&"start waiting".to_string()));
}

#[tokio::test]
async fn old_history_is_trimmed_and_unfinished_commands_are_kept() {
    let bed = Bed::new().await;
    let queue = bed.queue(1);
    queue.start().await.unwrap();
    bed.control.release("old");
    let old = queue.run("Free", json!({ "tag": "old" }), LONG).await.unwrap();
    let cutoff = mediarr_db::now() + chrono::Duration::milliseconds(1);
    tokio::time::sleep(Duration::from_millis(20)).await;
    bed.control.release("recent");
    let recent = queue.run("Free", json!({ "tag": "recent" }), LONG).await.unwrap();
    let running = push(&queue, "Single", "running").await;
    until(&queue, running.id, Status::Started).await;
    let waiting = push(&queue, "Single", "waiting").await;

    assert_eq!(queue.trim_history(cutoff).await.unwrap(), 1);
    assert!(matches!(queue.get(old.id).await, Err(Error::NotFound(_))));
    // Trimming everything finished still leaves what is waiting or running.
    assert_eq!(queue.trim_history(mediarr_db::now() + chrono::Duration::days(1)).await.unwrap(), 1);
    assert!(matches!(queue.get(recent.id).await, Err(Error::NotFound(_))));
    let left: Vec<i64> = queue.list(50).await.unwrap().iter().map(|c| c.id).collect();
    assert_eq!(left, [running.id, waiting.id]);
    queue.shutdown(LONG).await;
}

#[test]
fn command_names_are_shown_as_words() {
    use mediarr_core::commands::split_words;
    assert_eq!(split_words("RefreshMonitoredDownloads"), "Refresh Monitored Downloads");
    assert_eq!(split_words("RssSync"), "Rss Sync");
    assert_eq!(split_words("CheckHealth"), "Check Health");
    assert_eq!(split_words("TRaSHSync"), "T Ra SH Sync");
    assert_eq!(split_words("Backup"), "Backup");
}
