//! One change at a time to the files of a title.
//!
//! Moving, renaming, scanning, deleting and importing each read where a title's files are and
//! then act on it, some of them for hours. Two at once lose files: a file imported into a
//! folder that is being copied to another disk goes with the old folder, and a scan of the old
//! path forgets every file that has just moved. So each of them takes the title's turn first
//! and reads the title once it has it:
//!
//! ```ignore
//! pipeline.for_title(title_id, Work::Changing, async {
//!     let detail = core.library().get_title(title_id).await?;
//!     // Nothing else moves, renames, scans, deletes or imports files of this title here.
//!     Ok(())
//! }).await
//! ```
//!
//! What runs inside may call the pipeline's own functions for the same title; it has the turn
//! already. That holds for the task that took it: work handed to `tokio::spawn` is not inside,
//! and waiting for such work from inside would wait for ever if it wants the same title.
//!
//! How long a caller waits:
//! - as long as it takes, by default. Commands, scheduled tasks and scans do.
//! - [`PERSON_WAITS`] inside [`answering_a_person`], for a request somebody is looking at. It
//!   then fails with [`Error::Conflict`], which says what is being done to the title.
//! - [`IMPORT_WAITS`] for an import, which is then refused for the time being (see
//!   [`BUSY`]). Only one import waits for one piece of work; the next ones are refused at
//!   once, so that a long move does not hold up the check of all other downloads.
//!
//! Titles are always taken in the order of their ids. Somebody who has one and wants another
//! with a lower id could be waiting for one who waits for him, so that wait is limited too.

use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use mediarr_core::Error;

use crate::pipeline::Pipeline;

/// How long an import waits for the title's turn.
pub const IMPORT_WAITS: Duration = Duration::from_secs(30);
/// How long a request a person waits for does.
pub const PERSON_WAITS: Duration = Duration::from_secs(10);
/// How long somebody who has a title waits for one with a lower id.
const OUT_OF_ORDER_WAITS: Duration = Duration::from_secs(30);
/// When waiting is written to the log.
const NOTED_AFTER: Duration = Duration::from_secs(30);

/// The reason of the temporary [`Rejection`](crate::local::Rejection) of a file whose title is
/// being worked on.
pub const BUSY: &str = "titleBusy";

tokio::task_local! {
    /// The titles this task has the turn of.
    static HELD: Vec<i64>;
    /// Set while a person waits for the answer.
    static PERSON: ();
}

/// Runs work a person is waiting for, such as the handler of a request of the interface: when
/// a title it needs is being worked on, it fails with [`Error::Conflict`] after
/// [`PERSON_WAITS`] instead of waiting for as long as that takes. Work it hands to
/// `tokio::spawn`, a command for one, waits as usual.
pub async fn answering_a_person<F: Future>(work: F) -> F::Output {
    PERSON.scope((), work).await
}

/// What is being done to a title's files, for those who have to wait.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Work {
    Moving,
    Renaming,
    Deleting,
    Scanning,
    Importing,
    /// Anything else that changes them, or needs them to stay as they are.
    Changing,
}

impl Work {
    /// What is being done, about files.
    fn doing(self) -> &'static str {
        match self {
            Work::Moving => "being moved to another folder",
            Work::Renaming => "being renamed",
            Work::Deleting => "being deleted",
            Work::Scanning => "being scanned",
            Work::Importing => "being imported",
            Work::Changing => "being changed",
        }
    }
}

/// The titles somebody works on or waits for. One that nobody needs is not in it.
#[derive(Debug, Default)]
pub(crate) struct Turns {
    titles: Mutex<HashMap<i64, Slot>>,
}

#[derive(Debug, Default)]
struct Slot {
    gate: Arc<tokio::sync::Mutex<()>>,
    /// How many have the turn or wait for it. The slot goes away with the last.
    users: usize,
    now: Option<Now>,
}

/// What is being done to a title.
#[derive(Debug, Clone, Copy)]
struct Now {
    work: Work,
    /// An import has waited its full time for it.
    import_gave_up: bool,
}

/// How long to wait for a turn.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Patience {
    AsLongAsItTakes,
    For(Duration),
    /// For this long, but not at all when another import has already waited in vain.
    Import(Duration),
}

/// A place in the line of a title. The slot is there for as long as anybody has one, also when
/// the one who waits is dropped.
#[derive(Debug)]
struct Place {
    turns: Arc<Turns>,
    title_id: i64,
    gate: Arc<tokio::sync::Mutex<()>>,
}

/// The turn of a title, until dropped.
#[derive(Debug)]
struct Turn {
    // Dropped in this order: the next one can go on before the place is given up.
    _permit: tokio::sync::OwnedMutexGuard<()>,
    place: Place,
}

impl Turns {
    fn slots(&self) -> MutexGuard<'_, HashMap<i64, Slot>> {
        self.titles.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn now(&self, title_id: i64) -> Option<Now> {
        self.slots().get(&title_id).and_then(|slot| slot.now)
    }

    fn line_up(self: &Arc<Self>, title_id: i64) -> Place {
        let mut slots = self.slots();
        let slot = slots.entry(title_id).or_default();
        slot.users += 1;
        Place { turns: self.clone(), title_id, gate: slot.gate.clone() }
    }

    /// Waits for the turn of a title. The error is what is being done to it instead.
    async fn take(self: &Arc<Self>, title_id: i64, work: Work, patience: Patience) -> Result<Turn, Work> {
        let place = self.line_up(title_id);
        if matches!(patience, Patience::Import(_)) && place.now().is_some_and(|now| now.import_gave_up) {
            return Err(place.busy_with());
        }
        let gate = place.gate.clone().lock_owned();
        tokio::pin!(gate);
        let permit = match patience {
            Patience::AsLongAsItTakes => match tokio::time::timeout(NOTED_AFTER, &mut gate).await {
                Ok(permit) => permit,
                Err(_) => {
                    tracing::info!(title_id, wanted = ?work, now = ?place.busy_with(), "waiting for other work on the files of a title");
                    gate.await
                }
            },
            Patience::For(limit) | Patience::Import(limit) => {
                match tokio::time::timeout(limit, &mut gate).await {
                    Ok(permit) => permit,
                    Err(_) => {
                        if matches!(patience, Patience::Import(_)) {
                            place.change_now(|now| {
                                if let Some(now) = now {
                                    now.import_gave_up = true;
                                }
                            });
                        }
                        return Err(place.busy_with());
                    }
                }
            }
        };
        place.change_now(|now| *now = Some(Now { work, import_gave_up: false }));
        Ok(Turn { _permit: permit, place })
    }
}

impl Place {
    fn now(&self) -> Option<Now> {
        self.turns.now(self.title_id)
    }

    fn busy_with(&self) -> Work {
        self.now().map_or(Work::Changing, |now| now.work)
    }

    fn change_now(&self, change: impl FnOnce(&mut Option<Now>)) {
        if let Some(slot) = self.turns.slots().get_mut(&self.title_id) {
            change(&mut slot.now);
        }
    }
}

impl Drop for Place {
    fn drop(&mut self) {
        if let Entry::Occupied(mut slot) = self.turns.slots().entry(self.title_id) {
            slot.get_mut().users -= 1;
            if slot.get().users == 0 {
                slot.remove();
            }
        }
    }
}

impl Drop for Turn {
    fn drop(&mut self) {
        self.place.change_now(|now| *now = None);
    }
}

/// The titles of `wanted` this task does not have yet, each once, in the order they are taken
/// in, with those it has.
fn missing(wanted: &[i64]) -> (Vec<i64>, Vec<i64>) {
    let held = HELD.try_with(Clone::clone).unwrap_or_default();
    let mut missing: Vec<i64> = wanted.iter().copied().filter(|id| !held.contains(id)).collect();
    missing.sort_unstable();
    missing.dedup();
    (missing, held)
}

impl Pipeline {
    /// Does something with the files of a title while nobody else changes them. `change` runs
    /// once it is this caller's turn, so read the title inside it, not before: until then its
    /// folder can still change. See [`crate::turns`] for how long that takes and what happens
    /// when it takes too long.
    pub async fn for_title<T>(
        &self,
        title_id: i64,
        work: Work,
        change: impl Future<Output = mediarr_core::Result<T>>,
    ) -> mediarr_core::Result<T> {
        self.for_titles(&[title_id], work, change).await
    }

    /// As [`Pipeline::for_title`], for work that needs several titles to stay as they are.
    /// They are taken in one order whoever asks, so two such callers never wait for each
    /// other; take all of them here instead of one inside another.
    pub async fn for_titles<T>(
        &self,
        title_ids: &[i64],
        work: Work,
        change: impl Future<Output = mediarr_core::Result<T>>,
    ) -> mediarr_core::Result<T> {
        let patience = match PERSON.try_with(|()| ()) {
            Ok(()) => Patience::For(PERSON_WAITS),
            Err(_) => Patience::AsLongAsItTakes,
        };
        match self.in_turn(title_ids, work, patience, change).await {
            Ok(done) => done,
            Err((title_id, doing)) => Err(Error::conflict(self.busy_message(title_id, doing).await)),
        }
    }

    /// What is being done to the files of a title at this moment, if anything. It may be over,
    /// or something else begun, by the time the answer is used: this says whether it is worth
    /// waiting now, not whether the files can be touched.
    pub fn work_on(&self, title_id: i64) -> Option<Work> {
        self.turns().now(title_id).map(|now| now.work)
    }

    /// Imports files of a title in its turn. The error says why they cannot be imported now.
    pub(crate) async fn import_in_turn<T>(
        &self,
        title_id: i64,
        import: impl Future<Output = T>,
    ) -> Result<T, String> {
        let limit = PERSON.try_with(|()| PERSON_WAITS).unwrap_or(IMPORT_WAITS);
        match self.in_turn(&[title_id], Work::Importing, Patience::Import(limit), import).await {
            Ok(done) => Ok(done),
            Err((title_id, doing)) => Err(self.busy_message(title_id, doing).await),
        }
    }

    /// Runs `change` with the turns of the titles; the error is the title that was not to be
    /// had, and what is being done to it.
    async fn in_turn<F: Future>(
        &self,
        title_ids: &[i64],
        work: Work,
        patience: Patience,
        change: F,
    ) -> Result<F::Output, (i64, Work)> {
        // On the heap: these futures are large, and one can be inside another.
        let change = Box::pin(change);
        let (missing, mut held) = missing(title_ids);
        if missing.is_empty() {
            return Ok(change.await);
        }
        let highest = held.iter().copied().max();
        let mut turns = Vec::with_capacity(missing.len());
        for title_id in missing {
            let patience = match patience {
                Patience::AsLongAsItTakes if highest.is_some_and(|held| title_id < held) => {
                    Patience::For(OUT_OF_ORDER_WAITS)
                }
                patience => patience,
            };
            turns.push(self.turns().take(title_id, work, patience).await.map_err(|doing| (title_id, doing))?);
            held.push(title_id);
        }
        let done = HELD.scope(held, change).await;
        drop(turns);
        Ok(done)
    }

    /// Why something has to wait, naming the title.
    async fn busy_message(&self, title_id: i64, doing: Work) -> String {
        let name = match self.core().library().get_title(title_id).await {
            Ok(detail) => detail.title.name,
            Err(_) => format!("title {title_id}"),
        };
        let doing = doing.doing();
        format!("Files of {name} are {doing} right now. This is possible again when that is done.")
    }
}
