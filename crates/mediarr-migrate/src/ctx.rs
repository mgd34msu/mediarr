//! What one run carries from step to step: the core, whether it is a dry run, the report as
//! it grows, and the importer's memory of what each source record became.
//!
//! The memory is the `migration_map` table: one row per source record, keyed by application,
//! instance, kind and the record's id at the source, with the fingerprint of what the source
//! said of it (see [`crate::print`]). A record found there is not made twice: when the source
//! still says the same, it stays as it is here, or stays removed; when the source changed it,
//! it is updated in place and counted as merged. In a dry run nothing is written, and a record
//! that would be made gets a stand-in id below zero, so that what refers to it (a version to
//! its profile, a title to its tags) is judged as it would be in a real run. What it would have
//! stored is kept here as well, so that the next install finds it as it would in the database.
//!
//! Two installs can have become one record. What their records say now is noted before the
//! first step ([`Ctx::say`]), so that a change of one of them is written to what they share only
//! when the others say the same.

use std::any::Any;
use std::collections::{HashMap, HashSet};

use mediarr_core::events::Action;
use mediarr_core::media::library::{Item, Version};
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter};
use serde_json::Value;

use crate::entity::map;
use crate::model::{Progress, SourceApp};
use crate::report::Tally;
use crate::source::SourceData;

/// The event resource progress is published under.
pub const PROGRESS_RESOURCE: &str = "migration";

/// The key of one source record.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct MapKey {
    pub app: String,
    pub instance: String,
    pub kind: String,
    pub source_id: String,
}

/// What is remembered of a source record.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Kept {
    /// The id of what it became.
    target: i64,
    /// What it said when it was last imported.
    print: Option<String>,
}

/// What is remembered of a setting Mediarr has once, in place of an id: the install set it, or
/// the value of another one was kept.
const SET: i64 = 1;
const LEFT: i64 = 2;

/// Whether an install sets a setting Mediarr has once.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Turn {
    /// It does.
    Sets,
    /// Its value is the one it had when it was last imported, so the setting stays as it is.
    Unchanged,
    /// Another install does.
    Others,
}

/// What a record of a source is to this run.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Since {
    /// It is new, or the source changed it since it was imported: it is taken in.
    Take,
    /// The source says the same as last time, and what it became is still here.
    Same(i64),
    /// The source says the same as last time, and what it became was removed here.
    Removed,
}

/// What stands in a stored fingerprint between what the source said of the record and what was
/// left out of it here. It is a word, as a fingerprint can hold any single sign.
const LACKS: &str = "|lacks:";

/// The fingerprint of a record that came over without something another record would have been
/// needed for: `what` tells the step what that was. The record counts as unchanged all the
/// same, and a later run that has the other record gives it what it lacks.
pub fn lacking(print: &str, what: impl std::fmt::Display) -> String {
    format!("{print}{LACKS}{what}")
}

/// What the source said of a record, of a stored fingerprint.
fn said_in(print: &str) -> &str {
    print.split_once(LACKS).map_or(print, |(said, _)| said)
}

/// Whether `label` is a copy of `name`, made beside another record of that name for the install
/// `key`.
pub fn is_copy(label: &str, name: &str, key: &str) -> bool {
    let start = format!("{name} ({key}").to_lowercase();
    label.to_lowercase().strip_prefix(&start).is_some_and(|rest| rest == ")" || rest.starts_with(' '))
}

/// How many remembered records are written together.
const FLUSH_AT: usize = 500;

/// A title as a dry run would have left it.
#[derive(Debug, Clone)]
pub struct PlannedTitle {
    pub id: i64,
    pub name: String,
    pub year: Option<i32>,
    pub versions: Vec<Version>,
    pub items: Vec<Item>,
}

#[derive(Debug)]
pub struct Ctx {
    pub core: Core,
    pub dry_run: bool,
    /// Whether records are taken in again that the source has not changed since they were
    /// imported, over what was changed or removed here.
    pub overwrite: bool,
    pub run_id: i64,
    pub tally: Tally,
    maps: HashMap<MapKey, Kept>,
    pending: Vec<(MapKey, Kept)>,
    /// What the records of the installs of this run say, by record; see [`Ctx::say`].
    says: HashMap<MapKey, String>,
    /// The sorts of records of which `says` holds all an install has: its application and
    /// instance, and the kind.
    said_of: HashSet<(String, String, String)>,
    /// The noted source records that became another record in this run than before, or one at
    /// all.
    came_now: HashSet<MapKey>,
    /// What quality profiles were until this run, which are parted now from those of other
    /// installs.
    pub parted: HashMap<MapKey, i64>,
    /// What records that were removed here were found again as, by kind and former id.
    made_again: HashMap<(String, i64), i64>,
    /// The labels of the tags that stay removed here, for the records that turn out to need one.
    pub removed_tags: HashMap<MapKey, String>,
    /// The titles that stay removed here, and with them what the installs have of them, each
    /// with its folder.
    pub removed_titles: HashMap<MapKey, String>,
    next_placeholder: i64,
    /// The addresses of the installs read over their API, by the install's key.
    pub addresses: HashMap<String, String>,
    /// Things this run has done once already, such as setting a media type's naming.
    pub marks: HashSet<String>,
    /// The folders of the titles this run went through, with the instance of the application
    /// each is of.
    pub folders: HashMap<(SourceApp, String), String>,
    /// The titles a dry run would have added or changed, by media type and link.
    pub planned_titles: HashMap<(String, String), PlannedTitle>,
    /// Where the files a dry run would have recorded are.
    pub planned_files: HashSet<String>,
    /// Lists of records as a dry run has left them, by sort.
    planned: HashMap<String, Box<dyn Any + Send + Sync>>,
    /// The stand-ins of records a dry run would have stored, by sort and name.
    planned_names: HashMap<(String, String), i64>,
}

impl Ctx {
    pub async fn load(core: Core, dry_run: bool, overwrite: bool, run_id: i64) -> Result<Self> {
        let rows = map::Entity::find().all(core.db().conn()).await?;
        let maps = rows
            .into_iter()
            .map(|r| {
                (
                    MapKey { app: r.app, instance: r.instance, kind: r.kind, source_id: r.source_id },
                    Kept { target: r.target_id, print: r.fingerprint },
                )
            })
            .collect();
        Ok(Self {
            core,
            dry_run,
            overwrite,
            run_id,
            tally: Tally::default(),
            maps,
            pending: Vec::new(),
            says: Default::default(),
            said_of: Default::default(),
            came_now: Default::default(),
            parted: Default::default(),
            made_again: Default::default(),
            removed_tags: Default::default(),
            removed_titles: Default::default(),
            next_placeholder: -1,
            addresses: Default::default(),
            marks: Default::default(),
            folders: Default::default(),
            planned_titles: Default::default(),
            planned_files: Default::default(),
            planned: Default::default(),
            planned_names: Default::default(),
        })
    }

    pub fn key(src: &SourceData, kind: &str, source_id: &str) -> MapKey {
        MapKey {
            app: src.app.map(|a| a.as_str().to_string()).unwrap_or_default(),
            instance: src.instance.clone(),
            kind: kind.to_string(),
            source_id: source_id.to_string(),
        }
    }

    /// What a source record became, when it was imported before (or earlier in this run).
    pub fn mapped(&self, src: &SourceData, kind: &str, source_id: &str) -> Option<i64> {
        self.maps.get(&Self::key(src, kind, source_id)).map(|kept| kept.target)
    }

    /// What a source record became, when the source still says of it what it said when it was
    /// imported. Nothing when the run is to import such records again.
    pub fn same(&self, src: &SourceData, kind: &str, source_id: &str, print: &str) -> Option<i64> {
        let kept = self.maps.get(&Self::key(src, kind, source_id)).filter(|_| !self.overwrite)?;
        (kept.print.as_deref().map(said_in) == Some(print)).then_some(kept.target)
    }

    /// The fingerprint a source record had when it was imported. Nothing when the run is to
    /// import such records again.
    pub fn print_before(&self, src: &SourceData, kind: &str, source_id: &str) -> Option<&str> {
        let kept = self.maps.get(&Self::key(src, kind, source_id)).filter(|_| !self.overwrite)?;
        kept.print.as_deref().map(said_in)
    }

    /// What a source record came over without, as [`lacking`] noted it. Nothing when the run is
    /// to import such records again.
    pub fn lacks(&self, src: &SourceData, kind: &str, source_id: &str) -> Option<&str> {
        let kept = self.maps.get(&Self::key(src, kind, source_id)).filter(|_| !self.overwrite)?;
        kept.print.as_deref()?.split_once(LACKS).map(|(_, what)| what)
    }

    /// Whether a source record was imported by a version of Mediarr that did not note what the
    /// source said of it. No, when the run is to import such records again anyway.
    pub fn unnoted(&self, src: &SourceData, kind: &str, source_id: &str) -> bool {
        let kept = self.maps.get(&Self::key(src, kind, source_id));
        !self.overwrite && kept.is_some_and(|kept| kept.print.is_none())
    }

    /// Whether an install was last imported by a version of Mediarr that noted of no record what
    /// the install said, so that this run cannot tell what was changed there since. Every install
    /// has records of one of the kinds asked for, and each of those is noted with it now.
    pub fn never_noted(&self, src: &SourceData) -> bool {
        const NOTED: [&str; 4] = ["version", "indexer", "subtitleProfile", "user"];
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        let of_it = || self.maps.iter().filter(|(k, _)| k.app == app && k.instance == src.instance);
        !self.overwrite
            && of_it().all(|(_, kept)| kept.print.is_none())
            && of_it().any(|(key, _)| NOTED.contains(&key.kind.as_str()))
    }

    /// Whether the source says something else of a record than when it was imported.
    pub fn changed(&self, src: &SourceData, kind: &str, source_id: &str, print: &str) -> bool {
        let kept = self.maps.get(&Self::key(src, kind, source_id));
        kept.and_then(|kept| kept.print.as_deref()).is_some_and(|before| said_in(before) != said_in(print))
    }

    /// What a record is to this run, counted unless it is taken in. `here` tells whether what
    /// it became is still here. One that was removed is left out for the rest of the run, so
    /// that nothing else is brought in for it.
    pub fn since(
        &mut self,
        src: &SourceData,
        kind: &str,
        source_id: &str,
        name: &str,
        print: &str,
        here: impl FnOnce(i64) -> bool,
    ) -> Since {
        match self.same(src, kind, source_id, print) {
            Some(target) if here(target) => {
                self.tally.unchanged(&src.key, kind);
                Since::Same(target)
            }
            Some(_) => {
                self.tally.left_removed(&src.key, kind, name);
                self.set_aside(src, kind, source_id);
                Since::Removed
            }
            None => Since::Take,
        }
    }

    /// [`Ctx::since`] for records others refer to, with the ids and names of those that are here.
    /// One that was removed and made again under its name, or under that of its copy, is here
    /// under another id. A record of that name which another record of a source became, and
    /// which says something else, is not it.
    pub fn since_named(
        &mut self,
        src: &SourceData,
        kind: &str,
        source_id: &str,
        name: &str,
        print: &str,
        here: &[(i64, &str)],
    ) -> Since {
        let gone = self.same(src, kind, source_id, print).filter(|t| !here.iter().any(|(id, _)| id == t));
        if let Some(gone) = gone {
            let key = Self::key(src, kind, source_id);
            let copies = here.iter().filter(|(_, label)| is_copy(label, name, &src.key));
            let named = here.iter().filter(|(_, label)| label.eq_ignore_ascii_case(name));
            let again =
                copies.chain(named).map(|(id, _)| *id).find(|id| self.is_again(&key, gone, *id, print));
            if let Some(again) = again {
                self.tally.unchanged(&src.key, kind);
                self.made_again.insert((kind.to_string(), gone), again);
                let print = self.maps.get(&key).and_then(|kept| kept.print.clone());
                self.hold(key, Kept { target: again, print });
                return Since::Same(again);
            }
        }
        self.since(src, kind, source_id, name, print, |t| here.iter().any(|(id, _)| *id == t))
    }

    /// Whether the record `here`, which has the name of a source record, is what that one's
    /// `gone` was made again as: no other source record became it, or only such as say the same
    /// or were `gone` too. A tag is nothing but its name. A fingerprint can hold ids of an
    /// install, so it decides only where nothing better was noted of both.
    fn is_again(&self, key: &MapKey, gone: i64, here: i64, print: &str) -> bool {
        let mut others =
            self.maps.iter().filter(|(k, kept)| kept.target == here && k.kind == key.kind && *k != key);
        key.kind == "tag"
            || self.made_again.get(&(key.kind.clone(), gone)) == Some(&here)
            || others.all(|(other, kept)| match (self.says.get(key), self.says.get(other)) {
                (None, _) => kept.print.as_deref().map(said_in) == Some(print),
                (mine, theirs) => mine == theirs,
            })
    }

    /// Notes what a record of a kind says at its install in this run: `text` is the same for two
    /// records that do the same, whatever ids their installs gave them. All records of the kind
    /// have to be noted, as one that is missing counts as deleted at its install.
    pub fn say(&mut self, src: &SourceData, kind: &str, source_id: &str, text: String) {
        let key = Self::key(src, kind, source_id);
        self.said_of.insert((key.app.clone(), key.instance.clone(), key.kind.clone()));
        self.says.insert(key, text);
    }

    /// What [`Ctx::say`] noted of a record.
    pub fn says(&self, src: &SourceData, kind: &str, source_id: &str) -> Option<&str> {
        self.says.get(&Self::key(src, kind, source_id)).map(String::as_str)
    }

    /// Whether a record is known to be deleted at its install.
    fn deleted_there(&self, key: &MapKey) -> bool {
        !self.says.contains_key(key)
            && self.said_of.contains(&(key.app.clone(), key.instance.clone(), key.kind.clone()))
    }

    /// Whether each record of another install that became `target` says what this one says, so
    /// that `target` can say it too. So it is when no other install has one.
    pub fn agreed(&self, src: &SourceData, kind: &str, source_id: &str, target: i64) -> bool {
        let mine = self.says(src, kind, source_id);
        self.sharing(src, kind, target)
            .all(|key| mine.is_some() && self.says.get(key).map(String::as_str) == mine)
    }

    /// Whether another record this install has became `target`.
    pub fn is_of_another(&self, src: &SourceData, kind: &str, source_id: &str, target: i64) -> bool {
        let mine = Self::key(src, kind, source_id);
        self.maps.iter().any(|(key, kept)| {
            kept.target == target
                && key.kind == kind
                && key.app == mine.app
                && key.instance == mine.instance
                && key.source_id != source_id
                && self.says.contains_key(key)
        })
    }

    /// Whether a noted source record became something else in this run than it was before, or
    /// has only now become anything.
    pub fn came_now(&self, src: &SourceData, kind: &str, source_id: &str) -> bool {
        self.came_now.contains(&Self::key(src, kind, source_id))
    }

    /// Whether what a record became is as the import left it: `updated_at` of it is no later
    /// than the last time the record was imported.
    pub async fn unchanged_since_import(
        &self,
        src: &SourceData,
        kind: &str,
        source_id: &str,
        updated_at: chrono::DateTime<chrono::Utc>,
    ) -> Result<bool> {
        let key = Self::key(src, kind, source_id);
        let row = map::Entity::find()
            .filter(map::Column::App.eq(key.app))
            .filter(map::Column::Instance.eq(key.instance))
            .filter(map::Column::Kind.eq(key.kind))
            .filter(map::Column::SourceId.eq(key.source_id))
            .one(self.core.db().conn())
            .await?;
        Ok(row.is_some_and(|row| updated_at <= row.updated_at))
    }

    /// The ids every record of one kind of one source became, by source id.
    pub fn mapped_all(&self, src: &SourceData, kind: &str) -> HashMap<String, i64> {
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        self.maps
            .iter()
            .filter(|(k, _)| k.app == app && k.instance == src.instance && k.kind == kind)
            .map(|(k, kept)| (k.source_id.clone(), kept.target))
            .collect()
    }

    /// The records of installs other than `src` that became `target`, but those their install
    /// has no more.
    fn sharing(&self, src: &SourceData, kind: &str, target: i64) -> impl Iterator<Item = &MapKey> {
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        self.maps
            .iter()
            .filter(move |(k, kept)| {
                kept.target == target
                    && k.kind == kind
                    && !(k.app == app && k.instance == src.instance)
                    && !self.deleted_there(k)
            })
            .map(|(k, _)| k)
    }

    /// The records of a kind of installs other than `src` which became `target`, each as the
    /// application and instance of its install and its id there.
    pub fn others_behind(
        &self,
        src: &SourceData,
        kind: &str,
        target: i64,
    ) -> Vec<(SourceApp, String, String)> {
        self.sharing(src, kind, target)
            .filter_map(|k| Some((SourceApp::parse(&k.app)?, k.instance.clone(), k.source_id.clone())))
            .collect()
    }

    /// The installs other than `src` that have a record of a kind which became `target`, each
    /// as its application and instance.
    pub fn other_owners(&self, src: &SourceData, kind: &str, target: i64) -> Vec<(SourceApp, String)> {
        let mut out: Vec<(SourceApp, String)> = self
            .others_behind(src, kind, target)
            .into_iter()
            .map(|(app, instance, _)| (app, instance))
            .collect();
        out.sort();
        out.dedup();
        out
    }

    /// What records of a kind became at the other installs of the same application: the
    /// instances each target belongs to. Only those count that their install still `has`, asked
    /// with the instance, the record's id there and what it said when it was imported.
    pub fn of_other_instances(
        &self,
        src: &SourceData,
        kind: &str,
        has: impl Fn(&str, &str, Option<&str>) -> bool,
    ) -> HashMap<i64, Vec<String>> {
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        let mut out: HashMap<i64, Vec<String>> = HashMap::new();
        for (key, kept) in &self.maps {
            if key.kind == kind
                && key.app == app
                && key.instance != src.instance
                && has(&key.instance, &key.source_id, kept.print.as_deref())
            {
                out.entry(kept.target).or_default().push(key.instance.clone());
            }
        }
        out
    }

    /// Leaves out for the rest of this run what a source record became before, so that nothing
    /// more is imported for it. The next run knows it again.
    pub fn set_aside(&mut self, src: &SourceData, kind: &str, source_id: &str) {
        self.maps.remove(&Self::key(src, kind, source_id));
    }

    /// Remembers what a source record became. Written with the next batch.
    pub async fn remember(
        &mut self,
        src: &SourceData,
        kind: &str,
        source_id: &str,
        target: i64,
    ) -> Result<()> {
        self.keep(Self::key(src, kind, source_id), target, None).await
    }

    /// Remembers what a source record became, and what the source says of it. When the source
    /// said something else before, the report names the record as brought up to date.
    pub async fn remember_as(
        &mut self,
        src: &SourceData,
        kind: &str,
        source_id: &str,
        target: i64,
        name: &str,
        print: &str,
    ) -> Result<()> {
        if self.changed(src, kind, source_id, print) {
            self.tally.updated(&src.key, kind, name);
        }
        self.keep(Self::key(src, kind, source_id), target, Some(print.to_string())).await
    }

    /// Remembers what a source record became and what the source says of it, without naming it
    /// in the report.
    pub async fn remember_quietly(
        &mut self,
        src: &SourceData,
        kind: &str,
        source_id: &str,
        target: i64,
        print: &str,
    ) -> Result<()> {
        self.keep(Self::key(src, kind, source_id), target, Some(print.to_string())).await
    }

    /// The settings of a kind Mediarr has once, by their key, that another install set in this
    /// run or an earlier one.
    pub fn set_by_others(&self, src: &SourceData, kind: &str) -> HashSet<String> {
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        self.maps
            .iter()
            .filter(|(k, kept)| k.kind == kind && kept.target == SET && kept.print.is_some())
            .filter(|(k, _)| !(k.app == app && k.instance == src.instance))
            .map(|(k, _)| k.source_id.clone())
            .collect()
    }

    /// Whether an install sets a setting Mediarr has once, which every install has its own value
    /// of. The first one does, and goes on doing so when its value changes; the value of another
    /// one is not taken. `first` tells whether no other one of this run came before, and
    /// `others` are the keys of [`Ctx::set_by_others`].
    pub fn turn(
        &self,
        src: &SourceData,
        kind: &str,
        key: &str,
        print: &str,
        first: bool,
        others: &HashSet<String>,
    ) -> Turn {
        if self.same(src, kind, key, print).is_some() {
            return Turn::Unchanged;
        }
        let kept = self.maps.get(&Self::key(src, kind, key)).filter(|_| !self.overwrite);
        match kept {
            Some(kept) if kept.target == SET && kept.print.is_some() => Turn::Sets,
            _ if !self.overwrite && others.contains(key) => Turn::Others,
            _ if first => Turn::Sets,
            _ => Turn::Others,
        }
    }

    /// Remembers that an install set a setting Mediarr has once.
    pub async fn remember_set(
        &mut self,
        src: &SourceData,
        kind: &str,
        key: &str,
        name: &str,
        print: &str,
    ) -> Result<()> {
        self.remember_as(src, kind, key, SET, name, print).await
    }

    /// Remembers that the value of an install for a setting Mediarr has once was not taken,
    /// because another install set it: said once, and again when it changes.
    pub async fn remember_left(
        &mut self,
        src: &SourceData,
        kind: &str,
        key: &str,
        print: &str,
    ) -> Result<()> {
        self.remember_quietly(src, kind, key, LEFT, print).await
    }

    /// Whether the source says of a setting that is not taken what it said in an earlier run,
    /// which reported it; remembers what it says now.
    pub fn said(&mut self, src: &SourceData, kind: &str, key: &str, value: &Value) -> bool {
        let print = crate::print::of(value);
        if self.same(src, kind, key, &print).is_some() {
            return true;
        }
        self.hold(Self::key(src, kind, key), Kept { target: LEFT, print: Some(print) });
        false
    }

    /// Remembers something, which is written with the next batch.
    fn hold(&mut self, key: MapKey, kept: Kept) {
        self.maps.insert(key.clone(), kept.clone());
        if !self.dry_run && kept.target > 0 {
            self.pending.push((key, kept));
        }
    }

    async fn keep(&mut self, key: MapKey, target: i64, print: Option<String>) -> Result<()> {
        let before = self.maps.get(&key);
        let kept = Kept { target, print: print.or_else(|| before.and_then(|b| b.print.clone())) };
        if before == Some(&kept) {
            return Ok(());
        }
        if before.map(|b| b.target) != Some(target) && self.says.contains_key(&key) {
            self.came_now.insert(key.clone());
        }
        self.hold(key, kept);
        if self.pending.len() >= FLUSH_AT {
            self.flush().await?;
        }
        Ok(())
    }

    /// Notes in memory only what a record became, by its key: for records whose row and memory
    /// are written together by the caller.
    pub fn note_key(&mut self, key: MapKey, target: i64, print: Option<&str>) {
        self.maps.insert(key, Kept { target, print: print.map(str::to_string) });
    }

    /// Writes what was remembered and not written yet.
    pub async fn flush(&mut self) -> Result<()> {
        if self.pending.is_empty() {
            return Ok(());
        }
        let batch = std::mem::take(&mut self.pending);
        let batch = &batch;
        self.core
            .db()
            .write(|txn| async move {
                for (key, kept) in batch {
                    upsert(&txn, key, kept.target, kept.print.as_deref()).await?;
                }
                Ok::<_, Error>(())
            })
            .await
    }

    /// A stand-in id for a record a dry run would make.
    pub fn placeholder(&mut self) -> i64 {
        let id = self.next_placeholder;
        self.next_placeholder -= 1;
        id
    }

    /// The records of one sort as a dry run has left them so far; none before it has kept any,
    /// and none in a real run.
    pub fn planned<T: Clone + 'static>(&self, sort: &str) -> Option<Vec<T>> {
        self.planned.get(sort)?.downcast_ref::<Vec<T>>().cloned()
    }

    /// Keeps the records of one sort for the rest of a dry run.
    pub fn plan<T: Send + Sync + 'static>(&mut self, sort: impl Into<String>, records: Vec<T>) {
        if self.dry_run {
            self.planned.insert(sort.into(), Box::new(records));
        }
    }

    /// The stand-in of the record a dry run would have stored under `name`.
    pub fn planned_named(&self, sort: &str, name: &str) -> Option<i64> {
        self.planned_names.get(&(sort.to_string(), name.to_lowercase())).copied()
    }

    /// Notes that a dry run would have stored a record of a sort under `name`.
    pub fn plan_name(&mut self, sort: &str, name: &str, id: i64) {
        if self.dry_run {
            self.planned_names.insert((sort.to_string(), name.to_lowercase()), id);
        }
    }

    /// The tags a record is given. A dry run keeps the stand-ins, by which records are told
    /// apart as they are by real tags.
    pub fn kept_tags(&self, mut ids: Vec<i64>) -> Vec<i64> {
        if !self.dry_run {
            ids.retain(|id| *id > 0);
        }
        ids
    }

    /// Says how far the run has come.
    pub fn progress(&self, stage: &str, source: &str, kind: &str, done: u64, total: u64) {
        let message = match total {
            0 => format!("{} {}: {}", stage_label(stage), source, crate::report::label_of(kind)),
            _ => format!(
                "{} {}: {} {done} of {total}",
                stage_label(stage),
                source,
                crate::report::label_of(kind)
            ),
        };
        let progress = Progress {
            run_id: self.run_id,
            dry_run: self.dry_run,
            stage: stage.to_string(),
            source: source.to_string(),
            kind: kind.to_string(),
            done,
            total,
            message,
        };
        match self.core.service::<crate::Migrator>() {
            Some(migrator) => migrator.tell(progress),
            None => {
                self.core.events().publish(PROGRESS_RESOURCE, Action::Updated, Some(self.run_id), &progress);
            }
        }
    }
}

fn stage_label(stage: &str) -> &'static str {
    match stage {
        "reading" => "Reading",
        "importing" => "Importing",
        _ => "Done",
    }
}

/// Notes inside a transaction that what a record became was just brought up to date.
pub async fn touch(txn: &DatabaseTransaction, key: &MapKey) -> Result<()> {
    map::Entity::update_many()
        .col_expr(map::Column::UpdatedAt, Expr::value(mediarr_db::now()))
        .filter(map::Column::App.eq(key.app.clone()))
        .filter(map::Column::Instance.eq(key.instance.clone()))
        .filter(map::Column::Kind.eq(key.kind.clone()))
        .filter(map::Column::SourceId.eq(key.source_id.clone()))
        .exec(txn)
        .await?;
    Ok(())
}

/// Writes one remembered record inside a transaction. A new fingerprint alone says nothing of
/// what the record became, so it leaves the time of the last import as it is.
pub async fn upsert(txn: &DatabaseTransaction, key: &MapKey, target: i64, print: Option<&str>) -> Result<()> {
    let now = mediarr_db::now();
    let existing = map::Entity::find()
        .filter(map::Column::App.eq(key.app.clone()))
        .filter(map::Column::Instance.eq(key.instance.clone()))
        .filter(map::Column::Kind.eq(key.kind.clone()))
        .filter(map::Column::SourceId.eq(key.source_id.clone()))
        .one(txn)
        .await?;
    match existing {
        Some(row)
            if row.target_id == target && print.is_none_or(|p| row.fingerprint.as_deref() == Some(p)) => {}
        Some(row) => {
            let moved = row.target_id != target;
            let mut active: map::ActiveModel = row.into();
            if moved {
                active.target_id = Set(target);
                active.updated_at = Set(now);
            }
            if let Some(print) = print {
                active.fingerprint = Set(Some(print.to_string()));
            }
            active.update(txn).await?;
        }
        None => {
            map::ActiveModel {
                app: Set(key.app.clone()),
                instance: Set(key.instance.clone()),
                kind: Set(key.kind.clone()),
                source_id: Set(key.source_id.clone()),
                target_id: Set(target),
                fingerprint: Set(print.map(str::to_string)),
                created_at: Set(now),
                updated_at: Set(now),
                ..Default::default()
            }
            .insert(txn)
            .await?;
        }
    }
    Ok(())
}
