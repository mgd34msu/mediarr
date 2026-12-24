//! Questions about folders on disk, each answered within a time limit.
//!
//! A folder can be on a share whose server no longer answers. Whoever asks such a share waits
//! without end, and keeps a thread of the process waiting too. So a question that takes too
//! long is given up, and a folder that did not answer is not asked again until the question
//! that hangs has come back. Work that asks the same folder for every title would otherwise
//! wait for each of them, and in the end use up the threads.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, SystemTime};

use mediarr_fs::{FolderState, Fs, Identity};
use tokio::sync::Semaphore;
use tokio::task::JoinSet;
use tokio::time::Instant;
use unicode_normalization::UnicodeNormalization as _;

use crate::text::order_key;

/// How long a folder may take to answer before it is given up.
pub const ANSWER_TIME_LIMIT: Duration = Duration::from_secs(20);

/// How many paths are followed at the same time by [`Folders::real_of_each`], counting those
/// that never answer: each of these keeps a thread waiting.
const FOLLOWED_AT_ONCE: usize = 16;

/// How two folders lie to each other.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Relation {
    Is,
    IsInside,
    Contains,
}

impl std::fmt::Display for Relation {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(match self {
            Relation::Is => "is",
            Relation::IsInside => "is inside",
            Relation::Contains => "contains",
        })
    }
}

/// How two folders lie to each other going by their paths as written, if they have anything
/// to do with each other.
pub fn relation(path: &Path, other: &Path) -> Option<Relation> {
    if path == other {
        Some(Relation::Is)
    } else if path.starts_with(other) {
        Some(Relation::IsInside)
    } else if other.starts_with(path) {
        Some(Relation::Contains)
    } else {
        None
    }
}

/// Whether one of the texts begins with the other when upper and lower case and the way an
/// accent is written do not count.
fn begins_alike(a: &str, b: &str) -> bool {
    let mut a = a.nfd().flat_map(char::to_lowercase);
    let mut b = b.nfd().flat_map(char::to_lowercase);
    loop {
        match (a.next(), b.next()) {
            (Some(x), Some(y)) if x != y => return false,
            (Some(_), Some(_)) => {}
            _ => return true,
        }
    }
}

/// A path under which a folder is found on disk.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Seen {
    pub path: PathBuf,
    /// The path leads to a part of the folder only.
    pub part: bool,
}

/// The links directly in a folder.
#[derive(Debug, Clone, Default)]
pub struct Links {
    /// Their names, each as its [`order_key`].
    names: HashSet<String>,
    /// Where each of them leads, by its path, which has no links in the folders above it.
    targets: HashMap<PathBuf, Target>,
}

/// Where a link leads.
#[derive(Debug, Clone)]
struct Target {
    /// As it is written in the link.
    written: PathBuf,
    /// With every further link followed. As long as what is there does not answer: where the
    /// link led when it last did, or else as it is written.
    place: PathBuf,
    answered: bool,
}

impl Links {
    /// Whether one of them may have this name; the disk decides whether upper and lower case
    /// count.
    pub fn may_have(&self, name: &str) -> bool {
        !self.names.is_empty() && self.names.contains(&order_key(name))
    }

    /// Whether one of them may lead to `real`, a path in which links were followed. One that
    /// leads to something that does not answer may lead anywhere.
    pub fn may_lead_to(&self, real: &Path) -> bool {
        self.targets.values().any(|target| !target.answered || target.place == real)
    }

    /// Where the link at `path` leads, as far as that is known.
    pub fn target(&self, path: &Path) -> Option<&Path> {
        self.targets.get(path).map(|target| target.place.as_path())
    }

    fn unanswered(&self) -> Vec<PathBuf> {
        self.targets.iter().filter(|(_, target)| !target.answered).map(|(path, _)| path.clone()).collect()
    }
}

/// The links of a folder, and the date the folder had when they were read.
type KnownLinks = (SystemTime, Arc<Links>);

/// Asks the disk about folders. Cheap to clone; all clones know which folders do not answer.
#[derive(Debug, Clone)]
pub struct Folders {
    fs: Fs,
    limit: Duration,
    /// Folders that did not answer in time, with the question that is still waiting.
    silent: Arc<Mutex<HashMap<PathBuf, tokio::task::AbortHandle>>>,
    /// See [`Folders::links_in`].
    links: Arc<Mutex<HashMap<PathBuf, KnownLinks>>>,
    /// The turns of [`Folders::real_of_each`].
    following: Arc<Semaphore>,
}

impl Folders {
    pub fn new(fs: Fs) -> Self {
        Self {
            fs,
            limit: ANSWER_TIME_LIMIT,
            silent: Arc::default(),
            links: Arc::default(),
            following: Arc::new(Semaphore::new(FOLLOWED_AT_ONCE)),
        }
    }

    fn is_silent(&self, folder: &Path) -> bool {
        let mut silent = self.silent.lock().unwrap_or_else(|e| e.into_inner());
        silent.retain(|_, question| !question.is_finished());
        silent.keys().any(|known| folder.starts_with(known))
    }

    /// The answer to a question about `folder`, or nothing when it does not answer in time.
    async fn ask<T: Send + 'static>(
        &self,
        folder: &Path,
        question: impl Future<Output = T> + Send + 'static,
    ) -> Option<T> {
        self.ask_until(Instant::now() + self.limit, folder, question).await
    }

    /// As [`Folders::ask`], for a question that is one of several with the same time limit.
    async fn ask_until<T: Send + 'static>(
        &self,
        end: Instant,
        folder: &Path,
        question: impl Future<Output = T> + Send + 'static,
    ) -> Option<T> {
        if self.is_silent(folder) {
            return None;
        }
        let (folders, folder) = (self.clone(), folder.to_path_buf());
        // Waited for in a task of its own: whoever asks may stop waiting before the time is up,
        // and it has to be noted all the same that the folder does not answer.
        let answer = tokio::spawn(async move {
            let mut asked = tokio::spawn(question);
            match tokio::time::timeout_at(end, &mut asked).await {
                Ok(answer) => answer.ok(),
                Err(_) => {
                    tracing::warn!(folder = %folder.display(), "a folder does not answer; is its server away?");
                    let mut silent = folders.silent.lock().unwrap_or_else(|e| e.into_inner());
                    silent.insert(folder, asked.abort_handle());
                    None
                }
            }
        });
        answer.await.ok().flatten()
    }

    /// Whether a folder is missing, empty or filled, or why that cannot be said. Reads one
    /// entry of the folder at most.
    pub async fn state(&self, folder: &Path) -> std::result::Result<FolderState, String> {
        let (fs, path) = (self.fs.clone(), folder.to_path_buf());
        match self.ask(folder, async move { fs.folder_state(&path).await }).await {
            Some(Ok(state)) => Ok(state),
            Some(Err(mediarr_fs::FsError::Io { source, .. })) => Err(source.to_string()),
            Some(Err(error)) => Err(error.to_string()),
            None => Err(format!("it did not answer within {} seconds", self.limit.as_secs())),
        }
    }

    /// What tells a folder from every other, whatever path it is reached by; nothing when it is
    /// not there or does not answer.
    pub async fn identity(&self, folder: &Path) -> Option<Identity> {
        let (fs, asked) = (self.fs.clone(), folder.to_path_buf());
        self.ask(folder, async move { fs.identity(&asked).await }).await?.ok()
    }

    /// Where a path leads once every link in it is followed; what does not exist stays as it is
    /// written. A folder that does not answer stays as it is written, too.
    pub async fn real(&self, path: &Path) -> PathBuf {
        let (fs, asked) = (self.fs.clone(), path.to_path_buf());
        self.ask(path, async move { fs.real_path(&asked).await }).await.unwrap_or_else(|| path.to_path_buf())
    }

    /// Where each of the paths leads, as [`Folders::real`] says it; those that do not answer are
    /// left out. They are asked at the same time, with one time limit for all of them: many can
    /// lead to the same share, and when its server is away, it is waited for once.
    pub async fn real_of_each(&self, paths: Vec<PathBuf>) -> HashMap<PathBuf, PathBuf> {
        self.real_of_each_until(Instant::now() + self.limit, paths).await
    }

    async fn real_of_each_until(&self, end: Instant, paths: Vec<PathBuf>) -> HashMap<PathBuf, PathBuf> {
        let mut found = HashMap::new();
        // With so many questions that hang there may be no turn left to wait for.
        if self.hanging() >= FOLLOWED_AT_ONCE {
            return found;
        }
        let mut asked = JoinSet::new();
        for path in paths.into_iter().filter(|path| !self.is_silent(path)) {
            let folders = self.clone();
            asked.spawn(async move {
                let turn = folders.following.clone().acquire_owned();
                let turn = tokio::time::timeout_at(end, turn).await.ok()?.ok()?;
                let (fs, asked) = (folders.fs.clone(), path.clone());
                let question = async move {
                    let _turn = turn;
                    fs.real_path(&asked).await
                };
                let real = folders.ask_until(end, &path, question).await?;
                Some((path, real))
            });
        }
        while let Some(answer) = asked.join_next().await {
            found.extend(answer.ok().flatten());
        }
        found
    }

    /// How many questions still wait for an answer that was given up.
    fn hanging(&self) -> usize {
        let mut silent = self.silent.lock().unwrap_or_else(|e| e.into_inner());
        silent.retain(|_, question| !question.is_finished());
        silent.len()
    }

    /// The links directly in `folder`; when it cannot be read or does not answer, those it had
    /// when it was last read. The folder is read again only when its date has changed, which
    /// happens with every link that is made or removed, so this can be asked for every title
    /// that is added. Links that lead to something that did not answer are asked again each
    /// time, once that is no longer waited for.
    pub async fn links_in(&self, folder: &Path) -> Arc<Links> {
        let end = Instant::now() + self.limit;
        let known = {
            let known = self.links.lock().unwrap_or_else(|e| e.into_inner());
            known.get(folder).cloned()
        };
        let (fs, asked) = (self.fs.clone(), folder.to_path_buf());
        let changed = async move { fs.metadata(&asked).await.ok()?.modified().ok() };
        let Some(Some(changed)) = self.ask_until(end, folder, changed).await else {
            return known.map(|(_, links)| links).unwrap_or_default();
        };
        let mut links = match known {
            Some((date, links)) if date == changed => links,
            known => {
                let (fs, asked) = (self.fs.clone(), folder.to_path_buf());
                let read = self.ask_until(end, folder, async move { fs.links_in(&asked).await }).await;
                let Some(Ok(read)) = read else {
                    return known.map(|(_, links)| links).unwrap_or_default();
                };
                let mut links = Links::default();
                for link in read {
                    let name = link.path.file_name().map(|name| name.to_string_lossy()).unwrap_or_default();
                    links.names.insert(order_key(&name));
                    let last = known.as_ref().and_then(|(_, links)| links.targets.get(&link.path));
                    let place = match last {
                        Some(last) if last.written == link.written => last.place.clone(),
                        _ => link.written.clone(),
                    };
                    let target = Target { written: link.written, place, answered: false };
                    links.targets.insert(link.path, target);
                }
                Arc::new(links)
            }
        };
        let unanswered = links.unanswered();
        if !unanswered.is_empty() {
            for (path, real) in self.real_of_each_until(end, unanswered).await {
                if let Some(target) = Arc::make_mut(&mut links).targets.get_mut(&path) {
                    target.place = real;
                    target.answered = true;
                }
            }
        }
        let mut known = self.links.lock().unwrap_or_else(|e| e.into_inner());
        known.insert(folder.to_path_buf(), (changed, links.clone()));
        links
    }

    /// Whether the path itself leaves no doubt which folder it is, whether or not the folder is
    /// there yet: it is no link, it is mounted once, and the disk tells its name from the same
    /// one in other letters. Then only a link can lead to it from another path (see
    /// [`Folders::links_in`]).
    pub async fn has_one_path(&self, path: &Path) -> bool {
        let Some(name) = path.file_name().map(|name| name.to_string_lossy()) else { return false };
        if self.real(path).await != path || self.seen(path).await.len() > 1 {
            return false;
        }
        let lower = name.to_lowercase();
        let other_case = if lower == name { name.to_uppercase() } else { lower };
        for other in [other_case, name.nfc().collect(), name.nfd().collect()] {
            let (fs, one, two) = (self.fs.clone(), path.to_path_buf(), path.with_file_name(&other));
            if other != name
                && self.ask(path, async move { fs.is_one_place(&one, &two).await }).await != Some(false)
            {
                return false;
            }
        }
        true
    }

    /// How two folders lie to each other on disk: links are followed, a folder that is mounted
    /// in several places is one folder, and upper and lower case count only where the disk
    /// tells them apart. A folder in which a part of the other one is mounted contains it.
    pub async fn relation(&self, path: &Path, other: &Path) -> Option<Relation> {
        let (path, other) = (self.real(path).await, self.real(other).await);
        if let Some(found) = self.relation_of_seen(&self.seen(&path).await, &other).await {
            return Some(found);
        }
        // Not every mount can be recognised by its name.
        let (fs, one, two) = (self.fs.clone(), path.clone(), other.clone());
        let same = self.ask(&path, async move { fs.is_one_place(&one, &two).await }).await;
        same.unwrap_or(false).then_some(Relation::Is)
    }

    /// Every path under which the folder at `real`, a path in which links were followed (see
    /// [`Folders::real`]), is found on disk, its own first. For [`Folders::relation_of_seen`].
    pub async fn seen(&self, real: &Path) -> Vec<Seen> {
        let mut seen = vec![Seen { path: real.to_path_buf(), part: false }];
        let (fs, asked) = (self.fs.clone(), real.to_path_buf());
        if let Some(also) = self.ask(real, async move { fs.also_at(&asked).await }).await {
            seen.extend(also.whole.into_iter().map(|path| Seen { path, part: false }));
            seen.extend(also.parts.into_iter().map(|path| Seen { path, part: true }));
        }
        seen
    }

    /// As [`Folders::relation`], for one folder and many others: `seen` is where the folder is
    /// found, and in `other` links were already followed (see [`Folders::real`]). Asks the disk
    /// only when two paths differ in nothing but how their letters are written, so it can be
    /// asked for every folder of a library.
    pub async fn relation_of_seen(&self, seen: &[Seen], other: &Path) -> Option<Relation> {
        for place in seen {
            if let Some(found) = self.relation_of_real(&place.path, other).await {
                return Some(if place.part { Relation::Contains } else { found });
            }
        }
        None
    }

    /// How two paths without links lie to each other. Upper and lower case count only where the
    /// disk tells them apart, and so do the two ways of writing an accent.
    async fn relation_of_real(&self, path: &Path, other: &Path) -> Option<Relation> {
        if let Some(found) = relation(path, other) {
            return Some(found);
        }
        if !begins_alike(&path.to_string_lossy(), &other.to_string_lossy()) {
            return None;
        }
        let (depth, other_depth) = (path.components().count(), other.components().count());
        let (outer, inner, found) = match depth.cmp(&other_depth) {
            std::cmp::Ordering::Less => (path, other, Relation::Contains),
            std::cmp::Ordering::Equal => (path, other, Relation::Is),
            std::cmp::Ordering::Greater => (other, path, Relation::IsInside),
        };
        let outer = outer.to_path_buf();
        let head: PathBuf = inner.components().take(depth.min(other_depth)).collect();
        if order_key(&head.to_string_lossy()) != order_key(&outer.to_string_lossy()) {
            return None;
        }
        let fs = self.fs.clone();
        let asked = outer.clone();
        let one = self.ask(&asked, async move { fs.is_one_place(&head, &outer).await }).await;
        one.unwrap_or(false).then_some(found)
    }
}
