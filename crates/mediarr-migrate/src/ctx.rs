//! What one run carries from step to step: the core, whether it is a dry run, the report as
//! it grows, and the importer's memory of what each source record became.
//!
//! The memory is the `migration_map` table: one row per source record, keyed by application,
//! instance, kind and the record's id at the source. A record found there is updated in place
//! and counted as merged; nothing is made twice. In a dry run nothing is written, and a record
//! that would be made gets a stand-in id below zero, so that what refers to it (a version to
//! its profile, a title to its tags) is judged as it would be in a real run. What it would have
//! stored is kept here as well, so that the next install finds it as it would in the database.

use std::any::Any;
use std::collections::{HashMap, HashSet};

use mediarr_core::events::Action;
use mediarr_core::media::library::{Item, Version};
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, DatabaseTransaction, EntityTrait, QueryFilter};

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
    pub run_id: i64,
    pub tally: Tally,
    maps: HashMap<MapKey, i64>,
    pending: Vec<(MapKey, i64)>,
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
    pub async fn load(core: Core, dry_run: bool, run_id: i64) -> Result<Self> {
        let rows = map::Entity::find().all(core.db().conn()).await?;
        let maps = rows
            .into_iter()
            .map(|r| {
                (
                    MapKey { app: r.app, instance: r.instance, kind: r.kind, source_id: r.source_id },
                    r.target_id,
                )
            })
            .collect();
        Ok(Self {
            core,
            dry_run,
            run_id,
            tally: Tally::default(),
            maps,
            pending: Vec::new(),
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
        self.maps.get(&Self::key(src, kind, source_id)).copied()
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
            .map(|(k, id)| (k.source_id.clone(), *id))
            .collect()
    }

    /// The source record another install's record of a kind became the target of, if any
    /// other than `src` did.
    pub fn owner_other_than(&self, src: &SourceData, kind: &str, target: i64) -> Option<String> {
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        self.maps
            .iter()
            .find(|(k, id)| **id == target && k.kind == kind && !(k.app == app && k.instance == src.instance))
            .map(|(k, _)| crate::source::key_of_raw(&k.app, &k.instance))
    }

    /// The records of a kind of installs other than `src` which became `target`, each as the
    /// application and instance of its install and its id there.
    pub fn others_behind(
        &self,
        src: &SourceData,
        kind: &str,
        target: i64,
    ) -> Vec<(SourceApp, String, String)> {
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        self.maps
            .iter()
            .filter(|(k, id)| {
                **id == target && k.kind == kind && !(k.app == app && k.instance == src.instance)
            })
            .filter_map(|(k, _)| Some((SourceApp::parse(&k.app)?, k.instance.clone(), k.source_id.clone())))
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
    /// instances each target belongs to.
    pub fn of_other_instances(&self, src: &SourceData, kind: &str) -> HashMap<i64, Vec<String>> {
        let app = src.app.map(|a| a.as_str()).unwrap_or_default();
        let mut out: HashMap<i64, Vec<String>> = HashMap::new();
        for (key, id) in &self.maps {
            if key.kind == kind && key.app == app && key.instance != src.instance {
                out.entry(*id).or_default().push(key.instance.clone());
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
        let key = Self::key(src, kind, source_id);
        if self.maps.get(&key) == Some(&target) {
            return Ok(());
        }
        self.maps.insert(key.clone(), target);
        if !self.dry_run && target > 0 {
            self.pending.push((key, target));
            if self.pending.len() >= FLUSH_AT {
                self.flush().await?;
            }
        }
        Ok(())
    }

    /// Notes in memory only what a record became: for records whose row and memory are
    /// written together by the caller.
    pub fn note(&mut self, src: &SourceData, kind: &str, source_id: &str, target: i64) {
        self.maps.insert(Self::key(src, kind, source_id), target);
    }

    /// Notes in memory what a record became, by its key.
    pub fn note_key(&mut self, key: MapKey, target: i64) {
        self.maps.insert(key, target);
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
                for (key, target) in batch {
                    upsert(&txn, key, *target).await?;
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

/// Writes one remembered record inside a transaction.
pub async fn upsert(txn: &DatabaseTransaction, key: &MapKey, target: i64) -> Result<()> {
    let now = mediarr_db::now();
    let existing = map::Entity::find()
        .filter(map::Column::App.eq(key.app.clone()))
        .filter(map::Column::Instance.eq(key.instance.clone()))
        .filter(map::Column::Kind.eq(key.kind.clone()))
        .filter(map::Column::SourceId.eq(key.source_id.clone()))
        .one(txn)
        .await?;
    match existing {
        Some(row) if row.target_id == target => {}
        Some(row) => {
            let mut active: map::ActiveModel = row.into();
            active.target_id = Set(target);
            active.updated_at = Set(now);
            active.update(txn).await?;
        }
        None => {
            map::ActiveModel {
                app: Set(key.app.clone()),
                instance: Set(key.instance.clone()),
                kind: Set(key.kind.clone()),
                source_id: Set(key.source_id.clone()),
                target_id: Set(target),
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
