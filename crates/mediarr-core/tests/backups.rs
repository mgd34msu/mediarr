//! Backups and restores on the database under test, with real archives in a temporary data
//! directory.
#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build and inspect files with std::fs and read the database with statements of their own.

mod common;

use std::collections::BTreeMap;
use std::io::Cursor;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

use common::{Bed, episode, film, season, show, text, version};
use mediarr_core::Error;
use mediarr_core::backups::zip::{Limits, ZipReader, ZipWriter};
use mediarr_core::backups::{
    BACKUP_COMMAND, BackupInfo, BackupKind, BackupSettings, Backups, ConfigCopy, Manifest, StartupRestore,
};
use mediarr_core::commands::{
    CommandContext, CommandHandler, CommandQueue, FROM_BACKUP, Priority, Status, Trigger,
};
use mediarr_core::entity::command;
use mediarr_core::events::{Action, EventBus, Received, Subscription};
use mediarr_core::media::library::{Library, TitleDetail, VersionChange};
use mediarr_core::migrations;
use mediarr_core::scheduler::{Scheduler, TaskDefinition};
use mediarr_core::settings::SettingsStore;
use mediarr_core::tags::Tags;
use mediarr_db::sea_orm::{ConnectionTrait, DbErr, EntityTrait, QueryOrder, Statement};
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;
use mediarr_db::{Backend, Db, DbConfig, MigrationSet};
use mediarr_testkit::backend_under_test;
use serde_json::json;
use tokio::io::AsyncReadExt;

const LONG: Duration = Duration::from_secs(60);
const HOUR: Duration = Duration::from_secs(3600);

/// Limits wide enough to read any archive a test builds.
const ROOMY: Limits = Limits { max_entries: 100_000, max_directory_bytes: 64 << 20, max_name_bytes: 4096 };

fn core_migrations() -> MigrationSet {
    MigrationSet::new().extend(migrations::all()).unwrap()
}

/// A migration from a later version of the application: one more table and one more column.
struct Notes;
impl MigrationName for Notes {
    fn name(&self) -> &str {
        "later_0001_notes"
    }
}
#[async_trait::async_trait]
impl MigrationTrait for Notes {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(Table::create().table("note").col(big_pk_auto("id")).col(string("body")).to_owned())
            .await?;
        m.alter_table(Table::alter().table("tag").add_column(string_null("colour")).to_owned()).await
    }
}

fn later_migrations() -> MigrationSet {
    core_migrations().extend(vec![Box::new(Notes)]).unwrap()
}

struct Kit {
    bed: Bed,
    settings: SettingsStore,
    backups: Backups,
}

impl Kit {
    fn data(&self) -> PathBuf {
        self.bed.base().join("data")
    }

    fn dir(&self, kind: BackupKind) -> PathBuf {
        self.data().join("backups").join(kind.as_str())
    }

    /// Puts a file into a backup folder the way a person copying it there would.
    async fn drop_in(&self, kind: BackupKind, name: &str, bytes: &[u8]) -> BackupInfo {
        std::fs::create_dir_all(self.dir(kind)).unwrap();
        std::fs::write(self.dir(kind).join(name), bytes).unwrap();
        let listed = self.backups.list().await.unwrap();
        listed.into_iter().find(|b| b.kind == kind && b.name == name).expect("the file is listed as a backup")
    }

    fn archive(&self, backup: &BackupInfo) -> Vec<u8> {
        std::fs::read(self.dir(backup.kind).join(&backup.name)).unwrap()
    }
}

async fn kit() -> Kit {
    kit_in(false).await
}

async fn kit_in(safe_mode: bool) -> Kit {
    let bed = Bed::with(safe_mode).await;
    let settings = SettingsStore::load(bed.db.db().clone(), bed.events.clone()).await.unwrap();
    let backups = Backups::new(
        bed.db.db().clone(),
        bed.fs.clone(),
        settings.clone(),
        bed.events.clone(),
        core_migrations,
    );
    Kit { bed, settings, backups }
}

async fn exec(db: &Db, sql: &str) {
    db.conn().execute_unprepared(sql).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// The first column of every row, as text.
async fn texts(db: &Db, sql: &str) -> Vec<String> {
    let rows = db.conn().query_all_raw(Statement::from_string(db.db_backend(), sql)).await.unwrap();
    rows.iter().map(|r| r.try_get_by_index::<String>(0).unwrap()).collect()
}

/// Every row of every table, written out by the database itself in a form that keeps apart
/// what must not be confused: no value, an empty text, the JSON value `null`, numbers and
/// texts, true and false. Two databases with the same dump hold the same data.
async fn dump(db: &Db) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for table in db.tables().await.unwrap() {
        let mut rows = match db.backend() {
            Backend::Postgres => texts(db, &format!("SELECT t::text FROM \"{table}\" AS t")).await,
            Backend::Sqlite => {
                let columns = texts(db, &format!("SELECT name FROM pragma_table_info('{table}')")).await;
                let cells: Vec<String> = columns.iter().map(|c| format!("quote(\"{c}\")")).collect();
                texts(db, &format!("SELECT {} FROM \"{table}\"", cells.join(" || ',' || "))).await
            }
        };
        rows.sort();
        out.insert(table, rows);
    }
    out
}

/// Every command row, by id.
async fn command_rows(db: &Db) -> Vec<command::Model> {
    command::Entity::find().order_by_asc(command::Column::Id).all(db.conn()).await.unwrap()
}

/// Checks that `db` holds what a database held at the moment of a backup (`at_backup`, with
/// its commands `commands`), as a restore of that backup leaves it: every row as it was,
/// except that the commands that were waiting or running then have been ended as left behind
/// by the backup, so that none of them answers for work asked for later. Returns how many
/// were ended so.
async fn assert_restored(
    db: &Db,
    at_backup: &BTreeMap<String, Vec<String>>,
    commands: &[command::Model],
) -> usize {
    let mut now = dump(db).await;
    let mut then = at_backup.clone();
    now.remove("command");
    then.remove("command");
    assert_eq!(now, then, "the data of the backup, to the last timestamp");
    let restored = command_rows(db).await;
    assert_eq!(restored.len(), commands.len());
    let mut ended = 0;
    for (now, then) in restored.iter().zip(commands) {
        if matches!(then.status.as_str(), "queued" | "started") {
            assert_eq!(
                (now.status.as_str(), now.message.as_deref()),
                ("orphaned", Some(FROM_BACKUP)),
                "{now:?}"
            );
            assert!(now.ended_at.is_some_and(|ended| ended >= then.queued_at), "{now:?}");
            let otherwise = command::Model {
                status: now.status.clone(),
                ended_at: now.ended_at,
                message: now.message.clone(),
                ..then.clone()
            };
            assert_eq!(now, &otherwise);
            ended += 1;
        } else {
            assert_eq!(now, then);
        }
    }
    ended
}

/// Names of what is in `dir`, sorted; nothing when there is no such folder.
fn names(dir: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(dir) else { return Vec::new() };
    let mut names: Vec<String> =
        entries.map(|e| e.unwrap().file_name().to_string_lossy().into_owned()).collect();
    names.sort();
    names
}

/// Every file below `dir` with its size, by path relative to `dir`. Links are not followed.
fn tree(dir: &Path) -> BTreeMap<String, u64> {
    fn walk(base: &Path, dir: &Path, out: &mut BTreeMap<String, u64>) {
        for entry in std::fs::read_dir(dir).unwrap() {
            let entry = entry.unwrap();
            let path = entry.path();
            let meta = std::fs::symlink_metadata(&path).unwrap();
            if meta.is_dir() {
                walk(base, &path, out);
            } else {
                out.insert(path.strip_prefix(base).unwrap().display().to_string(), meta.len());
            }
        }
    }
    let mut out = BTreeMap::new();
    walk(dir, dir, &mut out);
    out
}

/// Whether `name` is `mediarr_backup_v<version>_<YYYY.MM.DD_HH.MM.SS>.zip`, with a counter
/// before `.zip` when the plain name was taken.
fn is_backup_name(name: &str) -> bool {
    let prefix = format!("mediarr_backup_v{}_", env!("CARGO_PKG_VERSION"));
    let Some(rest) = name.strip_prefix(&prefix).and_then(|r| r.strip_suffix(".zip")) else { return false };
    let Some((stamp, counter)) = rest.split_at_checked(19) else { return false };
    chrono::NaiveDateTime::parse_from_str(stamp, "%Y.%m.%d_%H.%M.%S").is_ok()
        && (counter.is_empty()
            || counter.strip_prefix('_').is_some_and(|n| n.parse::<u32>().is_ok_and(|n| n >= 2)))
}

/// What a restart does: the old connections go, a restore that waits is put in place, and
/// the database is opened again.
async fn restart(bed: &Bed) -> (StartupRestore, Db) {
    bed.db.close().await.unwrap();
    let applied = Backups::apply_pending_restore(&bed.fs, bed.db.config()).await.unwrap();
    let db = Db::connect(bed.db.config(), &mediarr_testkit::fs()).await.unwrap();
    // As the application's start does after a restore was put in place.
    if matches!(applied, StartupRestore::Applied { .. }) {
        CommandQueue::end_unfinished_from_backup(&db).await.unwrap();
    }
    (applied, db)
}

struct Services {
    tags: Tags,
    library: Library,
    settings: SettingsStore,
}

async fn services(db: &Db) -> Services {
    let events = EventBus::default();
    let tags = Tags::new(db.clone(), events.clone());
    let library = Library::new(db.clone(), events.clone(), tags.clone(), common::registry());
    let settings = SettingsStore::load(db.clone(), events).await.unwrap();
    Services { tags, library, settings }
}

/// The entries of an archive in order: name and unpacked data.
async fn unpack(bytes: &[u8]) -> Vec<(String, Vec<u8>)> {
    let mut zip = ZipReader::open(Cursor::new(bytes.to_vec()), ROOMY).await.unwrap();
    let names: Vec<String> = zip.entries().iter().map(|e| e.name.clone()).collect();
    let mut out = Vec::new();
    for (index, name) in names.into_iter().enumerate() {
        let data = zip.read(index).await.unwrap().read_all(1 << 30).await.unwrap();
        out.push((name, data));
    }
    out
}

async fn pack(entries: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut zip = ZipWriter::new(Vec::new(), mediarr_db::now());
    for (name, data) in entries {
        zip.start(name).await.unwrap();
        zip.write(data).await.unwrap();
        zip.end().await.unwrap();
    }
    zip.finish().await.unwrap()
}

fn manifest_in(entries: &[(String, Vec<u8>)]) -> Manifest {
    let (_, data) = entries.iter().find(|(name, _)| name == "backup.json").expect("a manifest");
    serde_json::from_slice(data).unwrap()
}

/// The same archive with its manifest and entries changed by `change`.
async fn altered(good: &[u8], change: impl FnOnce(&mut Manifest, &mut Vec<(String, Vec<u8>)>)) -> Vec<u8> {
    let mut entries = unpack(good).await;
    let mut manifest = manifest_in(&entries);
    change(&mut manifest, &mut entries);
    for (name, data) in &mut entries {
        if name == "backup.json" {
            *data = serde_json::to_vec_pretty(&manifest).unwrap();
        }
    }
    pack(&entries).await
}

fn entry<'a>(entries: &'a mut [(String, Vec<u8>)], name: &str) -> &'a mut Vec<u8> {
    &mut entries.iter_mut().find(|(n, _)| n == name).unwrap_or_else(|| panic!("no entry {name}")).1
}

fn add_line(entries: &mut [(String, Vec<u8>)], name: &str, line: &str) {
    let data = entry(entries, name);
    data.extend_from_slice(line.as_bytes());
    data.push(b'\n');
}

fn backup_events(events: &mut Subscription) -> Vec<(Action, Option<i64>, serde_json::Value)> {
    let mut out = Vec::new();
    while let Some(received) = events.try_recv() {
        if let Received::Event(e) = received
            && e.resource == "backup"
        {
            out.push((e.action, e.id, e.body.clone()));
        }
    }
    out
}

fn refused_with(result: Result<impl std::fmt::Debug, Error>, part: &str, what: &str) {
    match result {
        Err(Error::Invalid(message)) => {
            assert!(
                message.contains(part),
                "{what}: refused, but with {message:?} instead of something about {part:?}"
            )
        }
        other => panic!("{what}: expected a refusal about {part:?}, got {other:?}"),
    }
}

/// A command that does nothing much, to have rows in the command and task tables.
struct Note;

#[async_trait::async_trait]
impl CommandHandler for Note {
    fn name(&self) -> &'static str {
        "Note"
    }

    async fn run(&self, _ctx: &CommandContext, body: serde_json::Value) -> Result<Option<String>, String> {
        Ok(Some(format!("noted {}", body["n"])))
    }
}

struct Ids {
    alien: i64,
    columbo: i64,
    /// The largest tag and title ids handed out so far.
    last_tag: i64,
    last_title: i64,
}

/// Fills every table the core owns.
async fn populate(k: &Kit) -> Ids {
    let bed = &k.bed;
    let hd = bed.root("film", "films-hd").await;
    let uhd = bed.root("film", "films-uhd").await;
    let shows = bed.root("show", "shows").await;
    let sharp = bed.tags.create("sharp").await.unwrap();
    let kids = bed.tags.create("kids").await.unwrap();
    let spare = bed.tags.create("spare").await.unwrap();

    let mut alien = film("Alien", 1979, "tt0078748", vec![version("1080p", hd.id), version("4K", uhd.id)]);
    alien.overview = Some("In space\nno one can hear you \"scream\"; it's quiet, ünïcödé 🎬".into());
    alien.data = json!({"runtime": 117, "ratings": [8.5, null, "n/a"], "nested": {"ok": true, "none": null}});
    alien.tags = vec![sharp.id];
    let alien = bed.library.add_title(alien).await.unwrap();
    // No overview, no year worth mentioning, and the JSON value null as its data.
    bed.library.add_title(film("Brazil", 1985, "tt0088846", vec![version("1080p", hd.id)])).await.unwrap();
    let mut columbo = show(
        "Columbo",
        "tv-71",
        vec![
            season(1, vec![episode(1, "Prescription: Murder"), episode(2, "Ransom for a Dead Man")]),
            season(2, vec![episode(1, "Étude in Black")]),
        ],
        vec![version("Standard", shows.id)],
    );
    columbo.tags = vec![sharp.id, kids.id];
    let columbo = bed.library.add_title(columbo).await.unwrap();
    let first_episode = columbo.items.iter().find(|i| i.kind == "episode").unwrap().id;
    bed.library
        .set_items_monitored(columbo.title.versions[0].id, &[first_episode], false, false)
        .await
        .unwrap();

    k.settings.set(&BackupSettings { retention_days: 14, ..Default::default() }).await.unwrap();
    k.settings
        .set_raw("ui", json!({"theme": "dark", "columns": ["name", null, 3.5], "empty": "", "none": null}))
        .await
        .unwrap();
    k.settings.set_raw("nothing-yet", serde_json::Value::Null).await.unwrap();

    let queue = CommandQueue::new(bed.db.db().clone(), bed.events.clone(), 1);
    queue.register(Arc::new(Note)).unwrap();
    queue.start().await.unwrap();
    assert_eq!(queue.run("Note", json!({"n": 1}), LONG).await.unwrap().status, Status::Completed);
    queue.shutdown(LONG).await;
    // One that never ran: no start, no end, no message.
    queue.push("Note", json!({"n": 2, "why": null}), Priority::Low, Trigger::Manual).await.unwrap();
    let scheduler = Scheduler::new(bed.db.db().clone(), bed.events.clone(), queue);
    scheduler.register(TaskDefinition::every("Note", HOUR)).unwrap();
    scheduler.sync(mediarr_db::now()).await.unwrap();

    Ids { alien: alien.title.id, columbo: columbo.title.id, last_tag: spare.id, last_title: columbo.title.id }
}

/// Changes or removes something in every table `populate` filled.
async fn change_everything(k: &Kit, ids: &Ids) {
    let bed = &k.bed;
    let columbo = bed.library.get_title(ids.columbo).await.unwrap();
    bed.library.delete_title(ids.alien).await.unwrap();
    bed.library
        .update_version(
            columbo.title.versions[0].id,
            VersionChange { name: Some("Renamed".into()), monitored: Some(false), ..Default::default() },
        )
        .await
        .unwrap();
    bed.library
        .add_items(ids.columbo, None, vec![season(3, vec![episode(1, "Lovely but Lethal")])])
        .await
        .unwrap();
    let all: Vec<i64> = columbo.items.iter().map(|i| i.id).collect();
    bed.library.set_items_monitored(columbo.title.versions[0].id, &all, false, true).await.unwrap();
    let sharp = bed.tags.find_by_label("sharp").await.unwrap().unwrap();
    bed.tags.rename(sharp.id, "blunt").await.unwrap();
    let late = bed.tags.create("late").await.unwrap();
    bed.tags.create("later").await.unwrap();
    bed.library.set_tags(ids.columbo, &[late.id]).await.unwrap();
    let more = bed.root("film", "more-films").await;
    bed.library.add_title(film("Dune", 1984, "tt0087182", vec![version("1080p", more.id)])).await.unwrap();
    k.settings.set(&BackupSettings { retention_days: 3, ..Default::default() }).await.unwrap();
    k.settings.set_raw("ui", json!({"theme": "light"})).await.unwrap();
    exec(&bed.db, "UPDATE command SET message = 'changed afterwards'").await;
    exec(&bed.db, "UPDATE scheduled_task SET interval_secs = 7200").await;
}

const FILLED_TABLES: [&str; 10] = [
    "command",
    "item",
    "root_folder",
    "scheduled_task",
    "setting",
    "tag",
    "tag_link",
    "title",
    "title_version",
    "version_item",
];

/// The ids the next tag and the next title get.
async fn next_ids(s: &Services, root: i64) -> (i64, i64) {
    let tag = s.tags.create("made-after-the-restore").await.unwrap().id;
    let title = s
        .library
        .add_title(film("Eraserhead", 1977, "tt0074486", vec![version("1080p", root)]))
        .await
        .unwrap();
    (tag, title.title.id)
}

async fn first_root(db: &Db) -> i64 {
    texts(db, "SELECT CAST(MIN(id) AS TEXT) FROM root_folder").await[0].parse().unwrap()
}

#[tokio::test]
async fn a_restored_backup_brings_back_exactly_the_data_it_was_made_from() {
    let k = kit().await;
    let ids = populate(&k).await;
    let before = dump(&k.bed.db).await;
    let before_commands = command_rows(&k.bed.db).await;
    for table in FILLED_TABLES {
        assert!(!before[table].is_empty(), "{table} has no rows to prove anything with");
    }
    let alien: TitleDetail = k.bed.library.get_title(ids.alien).await.unwrap();
    let columbo = k.bed.library.get_title(ids.columbo).await.unwrap();

    let backup = k.backups.create(BackupKind::Manual).await.unwrap();
    change_everything(&k, &ids).await;
    let changed = dump(&k.bed.db).await;
    for table in FILLED_TABLES {
        assert_ne!(changed[table], before[table], "{table} was not changed, so restoring it proves nothing");
    }

    let outcome = k.backups.restore(backup.id).await.unwrap();
    assert!(outcome.restart_required);
    assert_eq!(outcome.backup, backup);
    assert_eq!(outcome.engine, k.bed.db.backend().name());
    assert!(outcome.message.contains("Restart"), "{}", outcome.message);
    match backend_under_test() {
        Backend::Sqlite => {
            assert!(outcome.pending);
            assert_eq!(k.backups.pending_restore().await.unwrap().unwrap().backup, backup.name);
            assert_eq!(
                dump(&k.bed.db).await,
                changed,
                "until the restart the running database is left alone"
            );
        }
        Backend::Postgres => {
            assert!(!outcome.pending);
            assert_eq!(k.backups.pending_restore().await.unwrap(), None);
            // The data is replaced when the restore returns.
            assert_eq!(assert_restored(&k.bed.db, &before, &before_commands).await, 1);
        }
    }

    let (applied, db) = restart(&k.bed).await;
    match backend_under_test() {
        Backend::Sqlite => {
            let mut kept = k.bed.db.sqlite_path().unwrap().as_os_str().to_owned();
            kept.push(".before-restore");
            assert_eq!(
                applied,
                StartupRestore::Applied { backup: backup.name.clone(), previous: Some(PathBuf::from(&kept)) }
            );
            // What was replaced is still there, complete.
            let previous =
                Db::connect(&DbConfig::Sqlite { path: kept.into() }, &mediarr_testkit::fs()).await.unwrap();
            assert_eq!(dump(&previous).await, changed);
            previous.close().await.unwrap();
        }
        Backend::Postgres => assert_eq!(applied, StartupRestore::Nothing),
    }
    // The one command that was waiting in the backup is ended; everything else is as it was.
    assert_eq!(assert_restored(&db, &before, &before_commands).await, 1);
    assert!(db.migrate(core_migrations()).await.unwrap().is_empty(), "a restored database is up to date");
    assert_restored(&db, &before, &before_commands).await;
    assert_eq!(names(&k.data().join("restore")), Vec::<String>::new(), "nothing is left waiting");

    // The services read what they read before.
    let s = services(&db).await;
    assert_eq!(s.library.get_title(ids.alien).await.unwrap(), alien);
    assert_eq!(s.library.get_title(ids.columbo).await.unwrap(), columbo);
    assert_eq!(s.settings.get::<BackupSettings>().retention_days, 14);
    assert_eq!(s.settings.get_raw("nothing-yet"), Some(serde_json::Value::Null));
    let labels: Vec<String> = s.tags.list().await.unwrap().into_iter().map(|t| t.label).collect();
    assert_eq!(labels, ["kids", "sharp", "spare"]);

    // New rows get the ids that follow the restored ones, not the ones that follow what was
    // handed out after the backup (two more tags and one more title had been made).
    assert_eq!(next_ids(&s, first_root(&db).await).await, (ids.last_tag + 1, ids.last_title + 1));
    // And the database still holds its rows to their promises.
    let orphan = db
        .conn()
        .execute_unprepared(
            "INSERT INTO tag_link (tag_id, resource_kind, resource_id) VALUES (987654, 'title', 1)",
        )
        .await;
    assert!(orphan.is_err(), "a link to a tag that does not exist was accepted after the restore");
}

#[tokio::test]
async fn a_backup_restores_into_another_installation_through_download_and_upload() {
    let from = kit().await;
    let ids = populate(&from).await;
    let backup = from.backups.create(BackupKind::Scheduled).await.unwrap();
    let source = dump(&from.bed.db).await;
    let source_commands = command_rows(&from.bed.db).await;

    // Downloaded: the bytes of the archive, as they are on disk.
    let (info, mut file) = from.backups.open(backup.id).await.unwrap();
    assert_eq!(info, backup);
    let mut bytes = Vec::new();
    file.read_to_end(&mut bytes).await.unwrap();
    assert_eq!(bytes, from.archive(&backup));
    assert_eq!(bytes.len() as u64, backup.size);

    // Uploaded into an installation that has run for a while with other data.
    let to = kit().await;
    to.bed.tags.create("will-be-gone").await.unwrap();
    let root = to.bed.root("film", "other-films").await;
    to.bed
        .library
        .add_title(film("Zardoz", 1974, "tt0070948", vec![version("1080p", root.id)]))
        .await
        .unwrap();
    let uploaded = to.backups.import("from-the-other-one.zip", Cursor::new(bytes.clone())).await.unwrap();
    assert_eq!((uploaded.name.as_str(), uploaded.kind), ("from-the-other-one.zip", BackupKind::Manual));
    assert_eq!(to.archive(&uploaded), bytes);
    assert_eq!(
        to.backups.manifest(uploaded.id).await.unwrap(),
        from.backups.manifest(backup.id).await.unwrap()
    );

    assert!(to.backups.restore(uploaded.id).await.unwrap().restart_required);
    let (_, db) = restart(&to.bed).await;
    assert_eq!(assert_restored(&db, &source, &source_commands).await, 1);
    assert!(db.migrate(core_migrations()).await.unwrap().is_empty());
    let s = services(&db).await;
    assert_eq!(next_ids(&s, first_root(&db).await).await, (ids.last_tag + 1, ids.last_title + 1));
}

#[tokio::test]
async fn data_larger_than_any_buffer_survives_backup_and_restore() {
    let k = kit().await;
    populate(&k).await;
    // More rows than are read or loaded at a time, a value larger than a block of the archive,
    // and one larger than a whole batch of rows.
    for chunk in 0..6 {
        let values: Vec<String> = (0..500).map(|n| format!("('tag-{chunk}-{n}')")).collect();
        exec(&k.bed.db, &format!("INSERT INTO tag (label) VALUES {}", values.join(", "))).await;
    }
    let long = |len: usize, seed: u64| -> String {
        // Text that does not compress to nothing.
        let mut state = seed;
        (0..len)
            .map(|_| {
                state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
                char::from(b'a' + ((state >> 59) as u8 % 26))
            })
            .collect()
    };
    k.settings
        .set_raw("large", json!({"text": long(700_000, 1), "list": [long(300_000, 2), null]}))
        .await
        .unwrap();
    k.settings.set_raw("huge", json!(long(5_000_000, 3))).await.unwrap();
    let before = dump(&k.bed.db).await;
    let before_commands = command_rows(&k.bed.db).await;
    assert_eq!(before["tag"].len(), 3003);

    let backup = k.backups.create(BackupKind::Manual).await.unwrap();
    assert!(backup.size > 1_000_000, "the archive is only {} bytes", backup.size);
    let manifest = k.backups.manifest(backup.id).await.unwrap();
    assert_eq!(manifest.tables["tag"], 3003);
    assert_eq!(manifest.tables["setting"], before["setting"].len() as u64);

    exec(&k.bed.db, "DELETE FROM tag WHERE label LIKE 'tag-%'").await;
    exec(&k.bed.db, "DELETE FROM setting").await;
    k.backups.restore(backup.id).await.unwrap();
    let (_, db) = restart(&k.bed).await;
    assert_restored(&db, &before, &before_commands).await;
    let s = services(&db).await;
    assert_eq!(s.settings.get_raw("huge"), Some(json!(long(5_000_000, 3))));
    assert_eq!(s.tags.create("one-more").await.unwrap().id, 3004);
}

#[tokio::test]
async fn an_older_backup_is_restored_and_migrated_forward_and_a_newer_one_is_refused() {
    let k = kit().await;
    let ids = populate(&k).await;
    let old = k.backups.create(BackupKind::Update).await.unwrap();
    let old_dump = dump(&k.bed.db).await;
    let old_commands = command_rows(&k.bed.db).await;
    let core: Vec<String> = core_migrations().names();
    assert_eq!(k.backups.manifest(old.id).await.unwrap().migrations, core);

    // The application is updated: its database gains a table and a column, and data in both.
    assert_eq!(k.bed.db.migrate(later_migrations()).await.unwrap(), ["later_0001_notes"]);
    exec(&k.bed.db, "INSERT INTO note (body) VALUES ('written by the newer version')").await;
    exec(&k.bed.db, "UPDATE tag SET colour = 'red'").await;
    let updated = Backups::new(
        k.bed.db.db().clone(),
        k.bed.fs.clone(),
        k.settings.clone(),
        k.bed.events.clone(),
        later_migrations,
    );
    let new = updated.create(BackupKind::Manual).await.unwrap();
    let new_dump = dump(&k.bed.db).await;
    let mut with_notes = core.clone();
    with_notes.push("later_0001_notes".into());
    assert_eq!(updated.manifest(new.id).await.unwrap().migrations, with_notes);

    // The version before the update cannot take the newer backup, and leaves everything alone.
    let refused = k.backups.restore(new.id).await;
    refused_with(refused, "newer version of Mediarr", "a backup with a migration this build does not have");
    assert_eq!(k.backups.pending_restore().await.unwrap(), None);
    assert_eq!(dump(&k.bed.db).await, new_dump);

    // The updated version takes the older backup.
    let outcome = updated.restore(old.id).await.unwrap();
    assert!(outcome.restart_required);
    let (_, db) = restart(&k.bed).await;
    assert_eq!(db.applied_migrations().await.unwrap(), core, "the schema is the backup's");
    assert_eq!(assert_restored(&db, &old_dump, &old_commands).await, 1);
    assert!(!db.tables().await.unwrap().contains(&"note".to_string()));

    // The start after the restore brings it up to date, over the restored data.
    assert_eq!(db.migrate(later_migrations()).await.unwrap(), ["later_0001_notes"]);
    let migrated = dump(&db).await;
    // The migration changes no row; the command rows are as the restore left them.
    for table in FILLED_TABLES {
        if !matches!(table, "tag" | "command") {
            assert_eq!(migrated[table], old_dump[table], "{table}");
        }
    }
    assert_restored(&db, &migrated, &old_commands).await;
    assert!(migrated["note"].is_empty());
    assert_eq!(
        texts(&db, "SELECT label || ' ' || COALESCE(colour, 'no colour') FROM tag ORDER BY id").await,
        ["sharp no colour", "kids no colour", "spare no colour"]
    );
    exec(&db, "INSERT INTO note (body) VALUES ('first')").await;
    assert_eq!(texts(&db, "SELECT CAST(id AS TEXT) FROM note").await, ["1"]);
    let s = services(&db).await;
    assert_eq!(next_ids(&s, first_root(&db).await).await, (ids.last_tag + 1, ids.last_title + 1));
}

/// A backup as the other engine makes it, with the same manifest otherwise.
async fn of_the_other_engine(good: &[u8]) -> Vec<u8> {
    let entries = unpack(good).await;
    let mut manifest = manifest_in(&entries);
    let mut out: Vec<(String, Vec<u8>)> = Vec::new();
    match backend_under_test() {
        Backend::Sqlite => {
            manifest.engine = "postgres".into();
            for (table, rows) in &mut manifest.tables {
                *rows = 0;
                out.push((format!("tables/{table}.jsonl"), Vec::new()));
            }
        }
        Backend::Postgres => {
            manifest.engine = "sqlite".into();
            let mut database = b"SQLite format 3\0".to_vec();
            database.resize(4096, 0);
            out.push(("mediarr.db".into(), database));
        }
    }
    out.push(("backup.json".into(), serde_json::to_vec(&manifest).unwrap()));
    pack(&out).await
}

/// The same archive with one byte changed in the middle of its first entry's data.
async fn damaged(good: &[u8]) -> Vec<u8> {
    let zip = ZipReader::open(Cursor::new(good.to_vec()), ROOMY).await.unwrap();
    let first = &zip.entries()[0];
    let name_len = usize::from(u16::from_le_bytes([good[26], good[27]]));
    let extra_len = usize::from(u16::from_le_bytes([good[28], good[29]]));
    assert_eq!(
        &good[30..30 + name_len],
        first.name.as_bytes(),
        "the first entry is at the start of the file"
    );
    let at = 30 + name_len + extra_len + (first.compressed_size / 2) as usize;
    let mut bytes = good.to_vec();
    bytes[at] ^= 0x55;
    bytes
}

#[tokio::test]
async fn a_restore_that_cannot_succeed_changes_nothing() {
    let k = kit().await;
    populate(&k).await;
    let good = k.backups.create(BackupKind::Manual).await.unwrap();
    let at_backup = dump(&k.bed.db).await;
    let commands_at_backup = command_rows(&k.bed.db).await;
    let bytes = k.archive(&good);
    // The installation moves on: this is the state every failed restore has to leave alone.
    k.bed.tags.create("since-the-backup").await.unwrap();
    exec(&k.bed.db, "DELETE FROM title WHERE name = 'Brazil'").await;
    let before = dump(&k.bed.db).await;
    assert_ne!(before, at_backup);

    // What is tried, the archive, what the refusal says, and whether the archive's shape alone
    // gives it away (in which case an upload refuses it too).
    let mut cases: Vec<(&str, Vec<u8>, &str, bool)> = vec![
        (
            "a file that is no archive",
            b"this was never a zip archive. ".repeat(200),
            "not a usable backup archive",
            true,
        ),
        ("an empty file", Vec::new(), "not a usable backup archive", true),
        ("an archive cut in half", bytes[..bytes.len() / 2].to_vec(), "not a usable backup archive", true),
        (
            "an archive missing its last byte",
            bytes[..bytes.len() - 1].to_vec(),
            "not a usable backup archive",
            true,
        ),
        ("an archive with a damaged byte", damaged(&bytes).await, "not a usable backup archive", true),
        (
            "a backup of the other database engine",
            of_the_other_engine(&bytes).await,
            "can only be restored on the engine it was made on",
            false,
        ),
        (
            "a backup with a migration from the future",
            altered(&bytes, |m, _| m.migrations.push("core_9999_from_the_future".into())).await,
            "newer version of Mediarr",
            false,
        ),
        (
            "a backup whose migrations are in another order",
            altered(&bytes, |m, _| m.migrations.swap(0, 1)).await,
            "order this version does not use",
            false,
        ),
        (
            "a backup in a format from the future",
            altered(&bytes, |m, _| m.format = 2).await,
            "backup format 2",
            true,
        ),
        (
            "a backup of an engine nobody has heard of",
            altered(&bytes, |m, _| m.engine = "oracle".into()).await,
            "unknown database engine",
            true,
        ),
        (
            "an archive without a manifest",
            altered(&bytes, |_, entries| entries.retain(|(name, _)| name != "backup.json")).await,
            "has no backup.json",
            true,
        ),
        (
            "an archive whose manifest is not a manifest",
            pack(&[("backup.json".to_string(), b"{\"format\": \"one\"}".to_vec())]).await,
            "backup.json cannot be read",
            true,
        ),
        (
            "an archive with a file that does not belong",
            altered(&bytes, |_, entries| entries.push(("readme.txt".into(), b"hello".to_vec()))).await,
            "does not belong in a backup",
            true,
        ),
        (
            "a table this database does not have",
            altered(&bytes, |m, entries| {
                m.tables.insert("intruder".into(), 1);
                entries.push(("tables/intruder.jsonl".into(), b"{\"id\": 1}\n".to_vec()));
            })
            .await,
            match backend_under_test() {
                Backend::Postgres => "the table intruder, which this database does not have",
                // A SQLite backup has no rows beside its database file at all.
                Backend::Sqlite => "does not belong in a backup",
            },
            backend_under_test() == Backend::Sqlite,
        ),
    ];
    match backend_under_test() {
        Backend::Postgres => {
            let row = "nothing was changed: the backup could not be loaded";
            cases.extend([
                (
                    "a row that points at a row that is not there",
                    altered(&bytes, |m, entries| {
                        *m.tables.get_mut("tag_link").unwrap() += 1;
                        add_line(
                            entries,
                            "tables/tag_link.jsonl",
                            r#"{"tag_id": 424242, "resource_kind": "title", "resource_id": 1}"#,
                        );
                    })
                    .await,
                    row,
                    false,
                ),
                (
                    "a row that repeats a key",
                    altered(&bytes, |m, entries| {
                        *m.tables.get_mut("tag").unwrap() += 1;
                        add_line(entries, "tables/tag.jsonl", r#"{"id": 1, "label": "again"}"#);
                    })
                    .await,
                    row,
                    false,
                ),
                (
                    "a row with a value missing",
                    altered(&bytes, |m, entries| {
                        *m.tables.get_mut("tag").unwrap() += 1;
                        add_line(entries, "tables/tag.jsonl", r#"{"id": 77, "label": null}"#);
                    })
                    .await,
                    row,
                    false,
                ),
                (
                    "a row that is not a row",
                    altered(&bytes, |m, entries| {
                        *m.tables.get_mut("tag").unwrap() += 1;
                        add_line(entries, "tables/tag.jsonl", r#"{"id": 78, "label": "#);
                    })
                    .await,
                    row,
                    false,
                ),
                (
                    "fewer rows than the manifest counts",
                    altered(&bytes, |_, entries| {
                        let data = entry(entries, "tables/title.jsonl");
                        let cut = data[..data.len() - 1].iter().rposition(|b| *b == b'\n').unwrap();
                        data.truncate(cut + 1);
                    })
                    .await,
                    row,
                    false,
                ),
                (
                    "more rows than the manifest counts",
                    altered(&bytes, |_, entries| {
                        add_line(entries, "tables/tag.jsonl", r#"{"id": 79, "label": "uncounted"}"#);
                    })
                    .await,
                    row,
                    false,
                ),
                (
                    "a table without its rows",
                    altered(&bytes, |_, entries| entries.retain(|(name, _)| name != "tables/item.jsonl"))
                        .await,
                    "the rows of the table item are missing",
                    true,
                ),
                (
                    "rows that are not text",
                    altered(&bytes, |m, entries| {
                        *m.tables.get_mut("tag").unwrap() += 1;
                        entry(entries, "tables/tag.jsonl")
                            .extend_from_slice(b"{\"id\": 80, \"label\": \"\xff\xfe\"}\n");
                    })
                    .await,
                    "not valid UTF-8",
                    false,
                ),
                (
                    "a manifest that leaves out a migration the rows come from",
                    altered(&bytes, |m, _| {
                        m.migrations.pop();
                    })
                    .await,
                    "nothing was changed",
                    false,
                ),
            ]);
        }
        Backend::Sqlite => {
            let database = entry(&mut unpack(&bytes).await, "mediarr.db").clone();
            assert!(database.len() > 16_384);
            cases.extend([
                (
                    "a database file that is something else",
                    altered(&bytes, |_, entries| {
                        *entry(entries, "mediarr.db") = b"not a database ".repeat(500)
                    })
                    .await,
                    "the database in this backup is not usable",
                    false,
                ),
                (
                    "half a database file",
                    altered(&bytes, |_, entries| entry(entries, "mediarr.db").truncate(database.len() / 2))
                        .await,
                    "the database in this backup is not usable",
                    false,
                ),
                (
                    "a database file with its pages overwritten",
                    altered(&bytes, |_, entries| {
                        let data = entry(entries, "mediarr.db");
                        let end = data.len();
                        for byte in &mut data[4096..end] {
                            *byte = byte.wrapping_mul(31).wrapping_add(7);
                        }
                    })
                    .await,
                    "the database in this backup is not usable",
                    false,
                ),
                (
                    "a database that is not the one the manifest describes",
                    altered(&bytes, |m, _| *m.tables.get_mut("tag").unwrap() += 1).await,
                    "not the one its manifest describes",
                    false,
                ),
                (
                    "a database with other migrations than the manifest names",
                    altered(&bytes, |m, _| {
                        m.migrations.pop();
                    })
                    .await,
                    "not the one its manifest describes",
                    false,
                ),
            ]);
        }
    }

    for (number, (what, archive, part, shape)) in cases.iter().enumerate() {
        let dropped = k.drop_in(BackupKind::Manual, &format!("case-{number}.zip"), archive).await;
        refused_with(k.backups.restore(dropped.id).await, part, what);
        assert_eq!(dump(&k.bed.db).await, before, "{what}: the data changed");
        assert_eq!(k.backups.pending_restore().await.unwrap(), None, "{what}: a restore is waiting");
        assert!(names(&k.data().join("restore")).is_empty(), "{what}: something was left to be restored");
        assert_eq!(std::fs::read(k.dir(BackupKind::Manual).join(&dropped.name)).unwrap(), *archive, "{what}");
        if *shape {
            refused_with(k.backups.import("upload.zip", Cursor::new(archive.clone())).await, part, what);
        }
    }
    assert_eq!(
        names(&k.dir(BackupKind::Manual)).len(),
        cases.len() + 1,
        "only the dropped files and the good one"
    );
    assert_eq!(dump(&k.bed.db).await, before);

    // The installation works as before, and the good backup still restores.
    let unknown = k.backups.restore(123_456).await;
    assert!(matches!(unknown, Err(Error::NotFound(_))), "{unknown:?}");
    k.bed.tags.create("still-working").await.unwrap();
    k.backups.restore(good.id).await.unwrap();
    let (_, db) = restart(&k.bed).await;
    assert_eq!(assert_restored(&db, &at_backup, &commands_at_backup).await, 1);
}

#[tokio::test]
async fn entries_with_hostile_names_are_refused_and_nothing_is_written_anywhere() {
    let k = kit().await;
    populate(&k).await;
    std::fs::write(k.data().join("config.toml"), "[server]\nport = 7000\n").unwrap();
    let good = k.backups.create(BackupKind::Manual).await.unwrap();
    let bytes = k.archive(&good);
    let base = k.bed.base();
    std::fs::create_dir_all(base.join("outside")).unwrap();
    let absolute = format!("{}/outside/evil.txt", base.display());
    let before = dump(&k.bed.db).await;
    let files_before = tree(&base);

    let plain: Vec<String> = [
        "../evil.txt",
        "../../evil.txt",
        "../../../../../../../../tmp/evil.txt",
        absolute.as_str(),
        "/evil.txt",
        "./backup.json",
        "backup.json/",
        "backup.json/../evil.txt",
        "mediarr.db/../evil.txt",
        "config.toml/../../evil.txt",
        "..",
        ".",
        "tables/",
        "tables/..",
        "tables/../evil.jsonl",
        "tables/../../evil.jsonl",
        "tables/../../../outside/evil.jsonl",
        "tables//evil.jsonl",
        "tables/sub/evil.jsonl",
        "tables/.jsonl",
        "tables/evil.jsonl/..",
        "tables\\..\\..\\evil.jsonl",
        "..\\evil.txt",
        "C:\\evil.txt",
        "tables/evil\0.jsonl",
        "evil\0backup.json",
        "tables/tag.jsonl ",
        " backup.json",
        "BACKUP.JSON",
        "tables/e vil.jsonl",
        "tables/évil.jsonl",
        "tables/evil;drop.jsonl",
        "tables/\"evil\".jsonl",
    ]
    .iter()
    .map(|s| String::from(*s))
    .collect();
    let mut archives: Vec<(String, Vec<u8>)> = Vec::new();
    for name in &plain {
        // The manifest goes along with it, so that only the name itself stands in the way.
        let table = name.strip_prefix("tables/").and_then(|n| n.strip_suffix(".jsonl")).map(str::to_string);
        let archive = altered(&bytes, |m, entries| {
            if let Some(table) = table {
                m.tables.insert(table, 1);
            }
            entries.insert(0, (name.clone(), b"{\"id\": 1}\n".to_vec()));
        })
        .await;
        archives.push((format!("an entry named {name:?}"), archive));
    }
    // A name a second time (or, for the data of the other engine, where it has no business).
    for name in ["backup.json", "config.toml", "mediarr.db", "tables/tag.jsonl"] {
        let archive =
            altered(&bytes, |_, entries| entries.push((name.to_string(), b"second".to_vec()))).await;
        archives.push((format!("one more entry named {name:?}"), archive));
    }
    let twice = altered(&bytes, |_, entries| {
        let manifest = entry(entries, "backup.json").clone();
        entries.insert(0, ("backup.json".into(), manifest));
    })
    .await;
    archives.push(("the manifest twice".into(), twice));

    for (number, (what, archive)) in archives.iter().enumerate() {
        let upload = k.backups.import("hostile.zip", Cursor::new(archive.clone())).await;
        refused_with(upload, "not a usable backup archive", what);
        let dropped = k.drop_in(BackupKind::Manual, &format!("hostile-{number}.zip"), archive).await;
        refused_with(k.backups.restore(dropped.id).await, "not a usable backup archive", what);
        refused_with(k.backups.manifest(dropped.id).await, "not a usable backup archive", what);
        std::fs::remove_file(k.dir(BackupKind::Manual).join(&dropped.name)).unwrap();
    }

    // A hostile name for the upload itself is not used either: the backup gets a name of its own.
    let mut stored = Vec::new();
    for name in [
        "../../evil.zip",
        "/evil.zip",
        absolute.replace(".txt", ".zip").as_str(),
        "..",
        "",
        ".zip",
        ".hidden.zip",
        "evil\0.zip",
        "sub/evil.zip",
        "..\\evil.zip",
        "evil.zip.partial",
        "e vil.zip",
        "evil.ZIP",
    ] {
        let backup = k.backups.import(name, Cursor::new(bytes.clone())).await.unwrap();
        assert!(is_backup_name(&backup.name), "{name:?} was stored as {:?}", backup.name);
        assert_eq!(backup.kind, BackupKind::Manual);
        stored.push(backup.name);
    }
    stored.push(good.name.clone());
    stored.sort();
    assert_eq!(names(&k.dir(BackupKind::Manual)), stored, "every upload is one archive in the backup folder");

    // Nothing anywhere else: not in the data directory, not beside it, not where the names pointed.
    let mut files_after = tree(&base);
    files_after.retain(|path, _| !path.starts_with("data/backups/manual/"));
    let mut expected = files_before.clone();
    expected.retain(|path, _| !path.starts_with("data/backups/manual/"));
    assert_eq!(files_after, expected);
    assert!(!tree(&base).keys().any(|path| path.contains("evil")), "{:?}", tree(&base).keys());
    for path in [
        "evil.txt",
        "../evil.txt",
        "../../evil.txt",
        "evil.jsonl",
        "../evil.jsonl",
        "/evil.txt",
        "/tmp/evil.txt",
    ] {
        assert!(std::fs::symlink_metadata(path).is_err(), "{path} exists");
    }
    assert_eq!(dump(&k.bed.db).await, before);
    assert_eq!(k.backups.pending_restore().await.unwrap(), None);
}

#[tokio::test]
async fn archives_of_absurd_shape_are_refused() {
    let k = kit().await;
    populate(&k).await;
    let good = k.backups.create(BackupKind::Manual).await.unwrap();
    let bytes = k.archive(&good);
    let before = dump(&k.bed.db).await;

    let mut crowd: Vec<(String, Vec<u8>)> = unpack(&bytes).await;
    for n in 0..5000 {
        crowd.push((format!("tables/t{n}.jsonl"), Vec::new()));
    }
    let long_name = "x".repeat(300);
    let cases: Vec<(&str, Vec<u8>, &str)> = vec![
        ("thousands of entries", pack(&crowd).await, "entries"),
        (
            "an entry with a name longer than any file name",
            altered(&bytes, |_, entries| entries.push((format!("tables/{long_name}.jsonl"), Vec::new())))
                .await,
            "name",
        ),
        (
            "a manifest of several megabytes",
            altered(&bytes, |m, _| m.version = "9".repeat(3_000_000)).await,
            "backup.json",
        ),
        (
            "a configuration file of several megabytes",
            altered(&bytes, |_, entries| {
                entries.retain(|(name, _)| name != "config.toml");
                entries.push(("config.toml".into(), vec![b'#'; 3_000_000]));
            })
            .await,
            "config.toml",
        ),
    ];
    for (number, (what, archive, part)) in cases.iter().enumerate() {
        assert!(archive.len() < 2_000_000, "{what}: the archive itself is small ({} bytes)", archive.len());
        refused_with(k.backups.import("absurd.zip", Cursor::new(archive.clone())).await, part, what);
        let dropped = k.drop_in(BackupKind::Manual, &format!("absurd-{number}.zip"), archive).await;
        refused_with(k.backups.restore(dropped.id).await, part, what);
        std::fs::remove_file(k.dir(BackupKind::Manual).join(&dropped.name)).unwrap();
    }
    assert_eq!(names(&k.dir(BackupKind::Manual)), std::slice::from_ref(&good.name));
    assert_eq!(dump(&k.bed.db).await, before);
    assert_eq!(k.backups.pending_restore().await.unwrap(), None);
}

#[tokio::test]
async fn a_backup_archive_holds_a_manifest_the_configuration_file_and_all_the_data() {
    let k = kit().await;
    populate(&k).await;
    let rows = dump(&k.bed.db).await;
    let made_at = mediarr_db::now();
    let backup = k.backups.create(BackupKind::Manual).await.unwrap();

    assert!(is_backup_name(&backup.name), "{}", backup.name);
    assert_eq!(names(&k.data().join("backups")), ["manual"]);
    assert_eq!(names(&k.dir(BackupKind::Manual)), std::slice::from_ref(&backup.name));
    assert_eq!(backup.size, std::fs::metadata(k.dir(BackupKind::Manual).join(&backup.name)).unwrap().len());
    assert!((backup.time - made_at).num_seconds().abs() <= 5, "{} was made at {made_at}", backup.time);

    let entries = unpack(&k.archive(&backup)).await;
    let entry_names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    let tables = k.bed.db.tables().await.unwrap();
    assert!(tables.contains(&"schema_migration".to_string()));
    let mut expected: Vec<String> = match backend_under_test() {
        Backend::Sqlite => vec!["mediarr.db".into()],
        Backend::Postgres => tables.iter().map(|t| format!("tables/{t}.jsonl")).collect(),
    };
    expected.push("backup.json".into());
    assert_eq!(entry_names, expected, "no configuration file, so none in the archive");

    let manifest = manifest_in(&entries);
    assert_eq!(manifest, k.backups.manifest(backup.id).await.unwrap());
    assert_eq!(manifest.format, 1);
    assert_eq!(manifest.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(manifest.engine, k.bed.db.backend().name());
    assert_eq!(manifest.migrations, core_migrations().names());
    assert_eq!(manifest.created_at.timestamp(), backup.time.timestamp());
    let counted: BTreeMap<String, u64> = rows.iter().map(|(t, r)| (t.clone(), r.len() as u64)).collect();
    assert_eq!(manifest.tables, counted);
    assert_eq!(manifest.tables["schema_migration"], core_migrations().names().len() as u64);

    match backend_under_test() {
        Backend::Postgres => {
            for (name, data) in &entries {
                let Some(table) = name.strip_prefix("tables/").and_then(|n| n.strip_suffix(".jsonl")) else {
                    continue;
                };
                let text = std::str::from_utf8(data).unwrap();
                assert!(text.is_empty() || text.ends_with('\n'), "{name}");
                let lines: Vec<&str> = text.lines().collect();
                assert_eq!(lines.len() as u64, manifest.tables[table], "{name}");
                for line in lines {
                    let row: serde_json::Value = serde_json::from_str(line).unwrap();
                    assert!(row.is_object(), "{name}: {line}");
                }
            }
            let tags = String::from_utf8(entry(&mut entries.clone(), "tables/tag.jsonl").clone()).unwrap();
            let labels: Vec<serde_json::Value> = tags
                .lines()
                .map(|l| serde_json::from_str::<serde_json::Value>(l).unwrap()["label"].clone())
                .collect();
            assert_eq!(labels, [json!("sharp"), json!("kids"), json!("spare")]);
        }
        Backend::Sqlite => {
            let database = entry(&mut entries.clone(), "mediarr.db").clone();
            assert!(database.starts_with(b"SQLite format 3\0"));
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path().join("unpacked.db");
            std::fs::write(&path, &database).unwrap();
            let contents = k.bed.db.sqlite_file_contents(&path, true).await.unwrap();
            assert_eq!(
                (contents.tables, contents.migrations),
                (manifest.tables.clone(), manifest.migrations.clone())
            );
            let unpacked = Db::connect(&DbConfig::Sqlite { path }, &mediarr_testkit::fs()).await.unwrap();
            assert_eq!(dump(&unpacked).await, rows);
            unpacked.close().await.unwrap();
        }
    }

    assert_eq!(manifest.config, ConfigCopy::Absent);

    // With a configuration file in the data directory, the archive carries a copy of it with
    // every secret taken out: the PostgreSQL password in the address, a password in its
    // query, a setting named like a secret, and the comments, which may hold an old one.
    let config = concat!(
        "# the old password was hunter1\n",
        "[server]\nport = 7000\n\n",
        "[database]\n",
        "postgres-url = \"postgres://mediarr:hunter2@db.example:5432/mediarr?sslmode=require&password=hunter3\"\n\n",
        "[auth]\nmethod = \"forms\"\napi-key = \"hunter4\"\n",
    );
    std::fs::write(k.data().join("config.toml"), config).unwrap();
    let second = k.backups.create(BackupKind::Manual).await.unwrap();
    let archive = k.archive(&second);
    let entries = unpack(&archive).await;
    let entry_names: Vec<&str> = entries.iter().map(|(name, _)| name.as_str()).collect();
    expected.insert(expected.len() - 1, "config.toml".into());
    assert_eq!(entry_names, expected);
    let copy = String::from_utf8(entry(&mut entries.clone(), "config.toml").clone()).unwrap();
    let read: toml::Table = copy.parse().unwrap();
    let wanted: toml::Table = concat!(
        "[server]\nport = 7000\n",
        "[database]\n",
        "postgres-url = \"postgres://mediarr:(removed)@db.example:5432/mediarr?sslmode=require&password=(removed)\"\n",
        "[auth]\nmethod = \"forms\"\napi-key = \"(removed)\"\n",
    )
    .parse()
    .unwrap();
    assert_eq!(read, wanted, "{copy}");
    // Nowhere in the archive, in no entry, compressed or not.
    for (name, data) in &entries {
        assert!(!String::from_utf8_lossy(data).contains("hunter"), "{name} holds a secret");
    }
    assert_eq!(manifest_in(&entries).config, ConfigCopy::SecretsRemoved);
    // The file itself is left as it is.
    assert_eq!(std::fs::read_to_string(k.data().join("config.toml")).unwrap(), config);

    // The file the application was started with is the one that is backed up, wherever it is.
    let elsewhere = k.bed.base().join("etc-mediarr.toml");
    std::fs::write(&elsewhere, "[server]\nport = 7100\n").unwrap();
    k.backups.use_config_file(Some(elsewhere.clone()));
    let third = unpack(&k.archive(&k.backups.create(BackupKind::Manual).await.unwrap())).await;
    let copy = String::from_utf8(entry(&mut third.clone(), "config.toml").clone()).unwrap();
    assert_eq!(
        copy.parse::<toml::Table>().unwrap(),
        "[server]\nport = 7100\n".parse::<toml::Table>().unwrap()
    );

    // A file that cannot be read as a configuration file cannot be made free of secrets for
    // sure: no copy of it is kept, and the manifest says so.
    std::fs::write(&elsewhere, "password = hunter5\nthis is not TOML [").unwrap();
    let fourth = unpack(&k.archive(&k.backups.create(BackupKind::Manual).await.unwrap())).await;
    assert!(
        fourth
            .iter()
            .all(|(name, data)| name != "config.toml" && !String::from_utf8_lossy(data).contains("hunter"))
    );
    assert_eq!(manifest_in(&fourth).config, ConfigCopy::LeftOut);
    // Started without any: none, whatever lies in the data directory.
    k.backups.use_config_file(None);
    let fifth = unpack(&k.archive(&k.backups.create(BackupKind::Manual).await.unwrap())).await;
    assert!(fifth.iter().all(|(name, _)| name != "config.toml"));
    assert_eq!(manifest_in(&fifth).config, ConfigCopy::Absent);
}

/// An upload whose connection breaks after the first bytes.
struct Broken {
    sent: bool,
}

impl tokio::io::AsyncRead for Broken {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        _cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        if self.sent {
            return std::task::Poll::Ready(Err(std::io::Error::new(
                std::io::ErrorKind::ConnectionReset,
                "the connection was reset",
            )));
        }
        self.sent = true;
        buf.put_slice(b"PK\x03\x04 the beginning of an upload");
        std::task::Poll::Ready(Ok(()))
    }
}

#[tokio::test]
async fn backups_are_listed_newest_first_and_can_be_opened_uploaded_and_deleted() {
    let k = kit().await;
    k.bed.tags.create("one").await.unwrap();
    assert!(k.backups.list().await.unwrap().is_empty(), "no folder yet, no backups");
    let mut events = k.bed.events.subscribe();

    let made = k.backups.create(BackupKind::Manual).await.unwrap();
    assert_eq!(
        backup_events(&mut events),
        [(Action::Created, Some(made.id), serde_json::to_value(&made).unwrap())]
    );
    let bytes = k.archive(&made);
    let older =
        k.drop_in(BackupKind::Scheduled, "mediarr_backup_v0.0.9_2020.02.29_23.59.58.zip", &bytes).await;
    let oldest = k.drop_in(BackupKind::Update, "mediarr_backup_v0.0.1_2019.01.01_00.00.00.zip", &bytes).await;
    let newest = k.drop_in(BackupKind::Manual, "mediarr_backup_v9.9.9_2099.12.31_23.59.59.zip", &bytes).await;
    // Things in the backup folder that are not backups.
    let manual = k.dir(BackupKind::Manual);
    std::fs::write(manual.join("notes.txt"), "not a backup").unwrap();
    std::fs::write(manual.join("unfinished.zip.partial"), &bytes).unwrap();
    std::fs::create_dir(manual.join("folder.zip")).unwrap();
    std::os::unix::fs::symlink(manual.join(&made.name), manual.join("link.zip")).unwrap();
    std::fs::write(k.data().join("backups/stray.zip"), &bytes).unwrap();
    std::fs::create_dir(k.data().join("backups/other")).unwrap();
    std::fs::write(k.data().join("backups/other/elsewhere.zip"), &bytes).unwrap();

    let listed = k.backups.list().await.unwrap();
    assert_eq!(listed, [newest.clone(), made.clone(), older.clone(), oldest.clone()]);
    assert_eq!(k.backups.list().await.unwrap(), listed, "the same files have the same ids every time");
    assert_eq!(
        listed.iter().map(|b| (b.kind, b.size)).collect::<Vec<_>>(),
        [BackupKind::Manual, BackupKind::Manual, BackupKind::Scheduled, BackupKind::Update]
            .map(|kind| (kind, bytes.len() as u64))
    );
    assert_eq!(older.time.to_rfc3339(), "2020-02-29T23:59:58+00:00");
    let mut ids: Vec<i64> = listed.iter().map(|b| b.id).collect();
    assert!(ids.iter().all(|id| (1..(1i64 << 53)).contains(id)), "{ids:?}");
    ids.sort_unstable();
    ids.dedup();
    assert_eq!(ids.len(), 4);
    for backup in &listed {
        assert_eq!(&k.backups.get(backup.id).await.unwrap(), backup);
    }
    // The same file name in another folder is another backup.
    let twin = k.drop_in(BackupKind::Update, &made.name, &bytes).await;
    assert_ne!(twin.id, made.id);

    let (info, mut file) = k.backups.open(older.id).await.unwrap();
    assert_eq!(info, older);
    let mut read = Vec::new();
    file.read_to_end(&mut read).await.unwrap();
    assert_eq!(read, bytes);
    drop(file);

    // An upload keeps a plain name; without a time in the name, the file's own time counts.
    backup_events(&mut events);
    let uploaded = k.backups.import("from-a-friend.zip", Cursor::new(bytes.clone())).await.unwrap();
    assert_eq!(
        (uploaded.name.as_str(), uploaded.kind, uploaded.size),
        ("from-a-friend.zip", BackupKind::Manual, bytes.len() as u64)
    );
    assert!((uploaded.time - mediarr_db::now()).num_seconds().abs() <= 60);
    assert_eq!(
        backup_events(&mut events),
        [(Action::Created, Some(uploaded.id), serde_json::to_value(&uploaded).unwrap())]
    );
    let again = k.backups.import("from-a-friend.zip", Cursor::new(bytes.clone())).await.unwrap();
    assert_eq!(again.name, "from-a-friend_2.zip", "an upload never replaces a backup");
    assert_eq!(k.archive(&uploaded), bytes);

    // Uploads that are not backups are refused and leave nothing.
    let files = names(&manual);
    backup_events(&mut events);
    let other_zip =
        pack(&[("holiday.jpg".to_string(), vec![7; 5000]), ("readme.txt".to_string(), b"hi".to_vec())]).await;
    refused_with(
        k.backups.import("a.zip", Cursor::new(other_zip)).await,
        "has no backup.json",
        "some other archive",
    );
    refused_with(
        k.backups.import("b.zip", Cursor::new(b"just some text".to_vec())).await,
        "not a usable backup archive",
        "a text file",
    );
    refused_with(
        k.backups.import("c.zip", Cursor::new(bytes[..bytes.len() - 20].to_vec())).await,
        "not a usable backup archive",
        "an upload that stopped early",
    );
    refused_with(
        k.backups.import("d.zip", Cursor::new(Vec::new())).await,
        "not a usable backup archive",
        "an empty upload",
    );
    refused_with(
        k.backups.import("e.zip", Broken { sent: false }).await,
        "the upload ended before it was complete",
        "an upload whose connection broke",
    );
    assert_eq!(names(&manual), files);
    assert!(backup_events(&mut events).is_empty());

    k.backups.delete(older.id).await.unwrap();
    assert_eq!(backup_events(&mut events), [(Action::Deleted, Some(older.id), serde_json::Value::Null)]);
    assert!(names(&k.dir(BackupKind::Scheduled)).is_empty());
    assert!(matches!(k.backups.get(older.id).await, Err(Error::NotFound(_))));
    assert!(matches!(k.backups.delete(older.id).await, Err(Error::NotFound(_))));
    assert!(matches!(k.backups.open(older.id).await, Err(Error::NotFound(_))));
    assert!(matches!(k.backups.manifest(424_242).await, Err(Error::NotFound(_))));
    let left: Vec<String> = k.backups.list().await.unwrap().into_iter().map(|b| b.name).collect();
    assert_eq!(
        left,
        [newest.name, again.name, uploaded.name.clone(), made.name.clone(), twin.name, oldest.name],
        "deleting one backup leaves the others"
    );
    // Deleting touched nothing but the one archive.
    assert_eq!(
        names(&manual),
        [
            "folder.zip",
            "from-a-friend.zip",
            "from-a-friend_2.zip",
            "link.zip",
            made.name.as_str(),
            "mediarr_backup_v9.9.9_2099.12.31_23.59.59.zip",
            "notes.txt",
            "unfinished.zip.partial",
        ]
        .map(String::from)
        .into_iter()
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect::<Vec<_>>()
    );
    assert!(
        k.data().join("backups/stray.zip").exists() && k.data().join("backups/other/elsewhere.zip").exists()
    );
}

#[tokio::test]
async fn trimming_removes_only_scheduled_and_update_backups_past_their_keeping_time() {
    let k = kit().await;
    let made = k.backups.create(BackupKind::Manual).await.unwrap();
    let bytes = k.archive(&made);
    let now = mediarr_db::now();
    let named = |days: i64| {
        format!(
            "mediarr_backup_v0.1.0_{}.zip",
            (now - chrono::Duration::days(days)).format("%Y.%m.%d_%H.%M.%S")
        )
    };
    let scheduled_old = k.drop_in(BackupKind::Scheduled, &named(29), &bytes).await;
    let scheduled_kept = k.drop_in(BackupKind::Scheduled, &named(27), &bytes).await;
    let update_old = k.drop_in(BackupKind::Update, &named(400), &bytes).await;
    let update_kept = k.drop_in(BackupKind::Update, &named(1), &bytes).await;
    let manual_old = k.drop_in(BackupKind::Manual, &named(1000), &bytes).await;
    // Without a time in its name a backup is as old as its file, which was written just now.
    let copied = k.drop_in(BackupKind::Scheduled, "copied-by-hand.zip", &bytes).await;
    std::fs::write(k.dir(BackupKind::Scheduled).join("old-notes.txt"), "not a backup").unwrap();
    std::fs::write(k.dir(BackupKind::Scheduled).join(named(900).replace(".zip", ".txt")), "not a backup")
        .unwrap();
    let ids = |backups: &[BackupInfo]| {
        let mut ids: Vec<i64> = backups.iter().map(|b| b.id).collect();
        ids.sort_unstable();
        ids
    };
    let mut events = k.bed.events.subscribe();

    // Kept for 28 days unless the settings say otherwise.
    let removed = k.backups.trim().await.unwrap();
    assert_eq!(ids(&removed), ids(&[scheduled_old.clone(), update_old.clone()]));
    let announced: Vec<(Action, Option<i64>)> =
        backup_events(&mut events).into_iter().map(|(action, id, _)| (action, id)).collect();
    assert_eq!(announced.len(), 2);
    assert!(
        announced
            .iter()
            .all(|(action, id)| *action == Action::Deleted && ids(&removed).contains(&id.unwrap()))
    );
    assert_eq!(
        ids(&k.backups.list().await.unwrap()),
        ids(&[made.clone(), manual_old.clone(), scheduled_kept.clone(), update_kept.clone(), copied.clone()])
    );
    assert_eq!(names(&k.dir(BackupKind::Scheduled)).len(), 4, "the two text files are not touched");
    assert!(k.backups.trim().await.unwrap().is_empty(), "nothing more to remove");
    assert!(backup_events(&mut events).is_empty());

    // A shorter keeping time.
    k.settings.set(&BackupSettings { retention_days: 2, ..Default::default() }).await.unwrap();
    assert_eq!(ids(&k.backups.trim().await.unwrap()), ids(&[scheduled_kept]));

    // However much time passes, manual backups stay.
    let removed = k.backups.trim_at(now + chrono::Duration::days(5000)).await.unwrap();
    assert_eq!(ids(&removed), ids(&[update_kept, copied]));
    assert_eq!(ids(&k.backups.list().await.unwrap()), ids(&[made, manual_old]));
    assert_eq!(names(&k.dir(BackupKind::Scheduled)).len(), 2);
    assert!(names(&k.dir(BackupKind::Update)).is_empty());
}

#[tokio::test]
async fn the_backup_folder_follows_the_settings() {
    let k = kit().await;
    assert_eq!(
        k.settings.get::<BackupSettings>(),
        BackupSettings { folder: "backups".into(), interval_days: 7, retention_days: 28 }
    );
    assert_eq!(k.backups.folder(), k.data().join("backups"));
    let first = k.backups.create(BackupKind::Manual).await.unwrap();

    // A relative folder is inside the data directory.
    k.settings.set(&BackupSettings { folder: "kept/here".into(), ..Default::default() }).await.unwrap();
    assert_eq!(k.backups.folder(), k.data().join("kept/here"));
    assert!(k.backups.list().await.unwrap().is_empty(), "the other folder's backups are not this folder's");
    let second = k.backups.create(BackupKind::Update).await.unwrap();
    assert_eq!(names(&k.data().join("kept/here/update")), std::slice::from_ref(&second.name));

    // An absolute folder is where it says, when the installation may write there.
    let elsewhere = k.bed.folder("elsewhere");
    k.settings.set(&BackupSettings { folder: text(&elsewhere), ..Default::default() }).await.unwrap();
    let third = k.backups.create(BackupKind::Scheduled).await.unwrap();
    assert_eq!(names(&elsewhere.join("scheduled")), std::slice::from_ref(&third.name));
    assert_eq!(k.backups.list().await.unwrap(), [third]);
    assert_eq!(
        names(&k.dir(BackupKind::Manual)),
        [first.name],
        "the first folder still has what was made in it"
    );

    // Folders that make no sense are not saved.
    for folder in ["", " ", "../outside", "a/../../b", "backups ", "with\0nul"] {
        let refused = k.settings.set(&BackupSettings { folder: folder.into(), ..Default::default() }).await;
        assert!(matches!(refused, Err(Error::Invalid(_))), "{folder:?}: {refused:?}");
    }
    for (interval_days, retention_days) in [(366, 28), (7, 0), (7, 3651)] {
        let refused =
            k.settings.set(&BackupSettings { interval_days, retention_days, ..Default::default() }).await;
        assert!(matches!(refused, Err(Error::Invalid(_))), "{interval_days} {retention_days}: {refused:?}");
    }
    assert_eq!(k.backups.folder(), elsewhere);
}

#[tokio::test]
async fn in_safe_mode_backups_stay_in_the_data_directory_and_a_folder_outside_is_refused_unwritten() {
    let k = kit_in(true).await;
    k.bed.tags.create("kept").await.unwrap();
    let before = dump(&k.bed.db).await;

    // Inside the data directory everything works.
    let backup = k.backups.create(BackupKind::Manual).await.unwrap();
    let bytes = k.archive(&backup);
    let uploaded = k.backups.import("upload.zip", Cursor::new(bytes.clone())).await.unwrap();
    assert_eq!(names(&k.dir(BackupKind::Manual)), [backup.name.clone(), uploaded.name.clone()]);
    k.settings.set(&BackupSettings { folder: "nested/backups".into(), ..Default::default() }).await.unwrap();
    let nested = k.backups.create(BackupKind::Scheduled).await.unwrap();
    assert_eq!(names(&k.data().join("nested/backups/scheduled")), std::slice::from_ref(&nested.name));
    k.backups.delete(nested.id).await.unwrap();

    // A folder outside it, named directly or reached through a link inside it, is refused,
    // and nothing is written there: no archive, no unfinished file, not even a subfolder.
    let outside = k.bed.folder("outside");
    std::fs::write(outside.join("already-here.zip"), &bytes).unwrap();
    std::os::unix::fs::symlink(&outside, k.data().join("way-out")).unwrap();
    let files_before = tree(&k.bed.base());
    for folder in [
        text(&outside),
        text(&outside.join("deeper/still")),
        "way-out".to_string(),
        "way-out/deeper".to_string(),
    ] {
        k.settings.set(&BackupSettings { folder: folder.clone(), ..Default::default() }).await.unwrap();
        for kind in BackupKind::ALL {
            let refused = k.backups.create(kind).await;
            assert!(matches!(&refused, Err(e) if e.is_refused()), "{folder} {kind:?}: {refused:?}");
        }
        let refused = k.backups.import("upload.zip", Cursor::new(bytes.clone())).await;
        assert!(matches!(&refused, Err(e) if e.is_refused()), "{folder}: {refused:?}");
        assert_eq!(names(&outside), ["already-here.zip"], "{folder}");
        assert_eq!(tree(&k.bed.base()), files_before, "{folder}");
    }
    // What is already there can be read, and cannot be removed.
    k.settings.set(&BackupSettings { folder: text(&outside), ..Default::default() }).await.unwrap();
    std::fs::create_dir(outside.join("manual")).unwrap();
    std::fs::write(outside.join("manual/put-there-by-hand.zip"), &bytes).unwrap();
    let listed = k.backups.list().await.unwrap();
    assert_eq!(listed.len(), 1);
    let refused = k.backups.delete(listed[0].id).await;
    assert!(matches!(&refused, Err(e) if e.is_refused()), "{refused:?}");
    assert!(k.backups.trim_at(mediarr_db::now() + chrono::Duration::days(9000)).await.unwrap().is_empty());
    assert!(outside.join("manual/put-there-by-hand.zip").exists());

    // Back inside, a restore works too: it stages nothing outside the data directory.
    k.settings.set(&BackupSettings::default()).await.unwrap();
    k.bed.tags.create("made-later").await.unwrap();
    let outcome = k.backups.restore(backup.id).await.unwrap();
    assert!(outcome.restart_required);
    match backend_under_test() {
        Backend::Postgres => assert_eq!(dump(&k.bed.db).await, before),
        Backend::Sqlite => {
            assert_eq!(names(&k.data().join("restore")), ["mediarr.db", "pending.json"]);
            // The database of this test is outside the data directory, where safe mode lets
            // nothing be replaced: the start says so and moves nothing.
            let refused = Backups::apply_pending_restore(&k.bed.fs, k.bed.db.config()).await;
            assert!(matches!(&refused, Err(e) if e.is_refused()), "{refused:?}");
            assert_eq!(names(&k.data().join("restore")), ["mediarr.db", "pending.json"]);
            // With the database where an installation has it, it goes in place.
            let database = k.data().join("mediarr.db");
            std::fs::write(&database, b"SQLite format 3\0 the database before").unwrap();
            let applied =
                Backups::apply_pending_restore(&k.bed.fs, &DbConfig::Sqlite { path: database.clone() })
                    .await
                    .unwrap();
            assert!(matches!(applied, StartupRestore::Applied { previous: Some(_), .. }), "{applied:?}");
            let restored =
                Db::connect(&DbConfig::Sqlite { path: database }, &mediarr_testkit::fs()).await.unwrap();
            assert_eq!(dump(&restored).await, before);
            restored.close().await.unwrap();
        }
    }
    assert_eq!(names(&outside), ["already-here.zip", "manual"]);
}

/// A queue that knows the backup command.
async fn queue_for(k: &Kit, workers: usize) -> CommandQueue {
    let queue = CommandQueue::new(k.bed.db.db().clone(), k.bed.events.clone(), workers);
    queue.register(k.backups.command()).unwrap();
    queue
}

#[tokio::test]
async fn the_backup_command_makes_a_backup_of_the_kind_asked_for_and_removes_expired_ones() {
    let k = kit().await;
    k.bed.tags.create("one").await.unwrap();
    let queue = queue_for(&k, 2).await;
    assert!(queue.names().contains(&BACKUP_COMMAND));
    assert_eq!(BACKUP_COMMAND, "Backup");
    queue.start().await.unwrap();
    let kinds = |backups: &[BackupInfo]| {
        let mut kinds: Vec<BackupKind> = backups.iter().map(|b| b.kind).collect();
        kinds.sort();
        kinds
    };

    let done = queue.run(BACKUP_COMMAND, json!({"kind": "manual"}), LONG).await.unwrap();
    assert_eq!(done.status, Status::Completed, "{:?}", done.message);
    let listed = k.backups.list().await.unwrap();
    assert_eq!(kinds(&listed), [BackupKind::Manual]);
    assert_eq!(done.message, Some(format!("Backup created: {}", listed[0].name)));
    let bytes = k.archive(&listed[0]);

    // Without a kind it is the scheduled backup, and what has expired goes with it.
    let stale = "mediarr_backup_v0.1.0_2001.01.01_00.00.00.zip";
    k.drop_in(BackupKind::Scheduled, stale, &bytes).await;
    k.drop_in(BackupKind::Update, stale, &bytes).await;
    k.drop_in(BackupKind::Manual, stale, &bytes).await;
    let done = queue.run(BACKUP_COMMAND, json!({}), LONG).await.unwrap();
    assert_eq!(done.status, Status::Completed, "{:?}", done.message);
    let message = done.message.unwrap();
    assert!(message.ends_with("; 2 expired backups removed"), "{message}");
    let listed = k.backups.list().await.unwrap();
    assert_eq!(kinds(&listed), [BackupKind::Manual, BackupKind::Manual, BackupKind::Scheduled]);
    assert!(listed.iter().all(|b| b.kind == BackupKind::Manual || b.name != stale));

    let done = queue.run(BACKUP_COMMAND, json!({"kind": "update"}), LONG).await.unwrap();
    assert_eq!(done.status, Status::Completed, "{:?}", done.message);
    let done = queue.run(BACKUP_COMMAND, json!({"kind": "scheduled"}), LONG).await.unwrap();
    assert_eq!(done.status, Status::Completed, "{:?}", done.message);
    let listed = k.backups.list().await.unwrap();
    assert_eq!(
        kinds(&listed),
        [
            BackupKind::Manual,
            BackupKind::Manual,
            BackupKind::Scheduled,
            BackupKind::Scheduled,
            BackupKind::Update
        ]
    );
    // Every one of them is a whole backup.
    for backup in &listed {
        assert_eq!(k.backups.manifest(backup.id).await.unwrap().tables["tag"], 1, "{}", backup.name);
    }

    // A body that asks for something else is refused when it is queued.
    for body in [
        json!({"kind": "weekly"}),
        json!({"kind": 3}),
        json!({"kind": null}),
        json!({"type": "manual"}),
        json!({"kind": "manual", "also": 1}),
        json!(["manual"]),
        json!("manual"),
    ] {
        let refused = queue.push(BACKUP_COMMAND, body.clone(), Priority::Normal, Trigger::Manual).await;
        assert!(matches!(&refused, Err(Error::Invalid(m)) if m.contains("kind")), "{body}: {refused:?}");
    }
    assert_eq!(queue.pending_count().await.unwrap(), 0);

    // A backup that cannot be made is a failed command that says why, and leaves no file.
    std::fs::create_dir(k.data().join("config.toml")).unwrap();
    let files = tree(&k.data().join("backups"));
    let failed = queue.run(BACKUP_COMMAND, json!({"kind": "manual"}), LONG).await.unwrap();
    assert_eq!(failed.status, Status::Failed);
    assert!(failed.message.as_deref().is_some_and(|m| m.contains("config.toml")), "{:?}", failed.message);
    assert_eq!(tree(&k.data().join("backups")), files);
    queue.shutdown(LONG).await;
}

#[tokio::test]
async fn the_scheduled_task_makes_a_backup_whenever_its_interval_has_passed() {
    let k = kit().await;
    let queue = queue_for(&k, 1).await;
    let scheduler = Scheduler::new(k.bed.db.db().clone(), k.bed.events.clone(), queue.clone());
    scheduler.register(k.backups.task()).unwrap();
    let start = mediarr_db::now() - chrono::Duration::days(8);
    scheduler.sync(start).await.unwrap();
    k.backups.sync_schedule(&scheduler).await.unwrap();
    let task = scheduler.get(BACKUP_COMMAND).await.unwrap();
    assert_eq!(
        (task.interval_secs, task.min_interval_secs),
        (7 * 86_400, 86_400),
        "weekly unless the settings say otherwise"
    );

    let minutes = chrono::Duration::minutes;
    assert!(scheduler.tick(start + chrono::Duration::days(7) - minutes(1)).await.unwrap().is_empty());
    assert!(k.backups.list().await.unwrap().is_empty());
    assert_eq!(
        scheduler.tick(start + chrono::Duration::days(7) + minutes(1)).await.unwrap(),
        [BACKUP_COMMAND]
    );
    let queued = queue.list(0).await.unwrap();
    assert_eq!(queued.len(), 1);
    assert_eq!((queued[0].trigger, &queued[0].body), (Trigger::Scheduled, &json!({})));
    queue.start().await.unwrap();
    let done = queue.wait(queued[0].id, LONG).await.unwrap();
    assert_eq!(done.status, Status::Completed, "{:?}", done.message);
    let listed = k.backups.list().await.unwrap();
    assert_eq!(listed.iter().map(|b| b.kind).collect::<Vec<_>>(), [BackupKind::Scheduled]);

    // The next one is a week after that one.
    assert!(scheduler.tick(mediarr_db::now()).await.unwrap().is_empty());
    let task = scheduler.get(BACKUP_COMMAND).await.unwrap();
    let ended = done.ended_at.unwrap();
    assert_eq!(task.next_execution, Some(ended + chrono::Duration::days(7)));

    // The interval in the settings becomes the task's.
    k.settings.set(&BackupSettings { interval_days: 2, ..Default::default() }).await.unwrap();
    k.backups.sync_schedule(&scheduler).await.unwrap();
    assert_eq!(scheduler.get(BACKUP_COMMAND).await.unwrap().interval_secs, 2 * 86_400);
    assert!(scheduler.tick(ended + chrono::Duration::days(2) - minutes(1)).await.unwrap().is_empty());
    assert_eq!(
        scheduler.tick(ended + chrono::Duration::days(2) + minutes(1)).await.unwrap(),
        [BACKUP_COMMAND]
    );
    let second = queue.list(0).await.unwrap()[0].clone();
    assert_eq!(queue.wait(second.id, LONG).await.unwrap().status, Status::Completed);
    assert_eq!(k.backups.list().await.unwrap().len(), 2);
    assert!(scheduler.tick(mediarr_db::now()).await.unwrap().is_empty());

    // An interval of nothing turns scheduled backups off.
    k.settings.set(&BackupSettings { interval_days: 0, ..Default::default() }).await.unwrap();
    k.backups.sync_schedule(&scheduler).await.unwrap();
    assert_eq!(scheduler.get(BACKUP_COMMAND).await.unwrap().interval_secs, 0);
    assert!(scheduler.tick(mediarr_db::now() + chrono::Duration::days(4000)).await.unwrap().is_empty());
    assert_eq!(k.backups.list().await.unwrap().len(), 2);
    // It can still be asked for by hand.
    let by_hand = scheduler.run_now(BACKUP_COMMAND).await.unwrap();
    assert_eq!(queue.wait(by_hand.id, LONG).await.unwrap().status, Status::Completed);
    assert_eq!(k.backups.list().await.unwrap().len(), 3);
    queue.shutdown(LONG).await;
}

/// Lets a test hold an operation at a point of the test's choosing.
#[derive(Default)]
struct Gate {
    open: Mutex<bool>,
    opened: Condvar,
    reached: tokio::sync::Notify,
    was_reached: AtomicBool,
}

impl Gate {
    /// Called from inside the operation: tells the test it got here and waits to be let on.
    fn hold(&self) {
        self.was_reached.store(true, Ordering::SeqCst);
        self.reached.notify_one();
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

    /// Completes when the operation is being held.
    async fn reached(&self) {
        tokio::time::timeout(LONG, self.reached.notified())
            .await
            .expect("the operation never got to the gate");
    }

    fn open(&self) {
        *self.open.lock().unwrap() = true;
        self.opened.notify_all();
    }
}

/// Opens a gate when the test ends, however it ends: a failed assertion is then a failure
/// and not an operation held for ever.
struct OpenAtEnd(Arc<Gate>);

impl Drop for OpenAtEnd {
    fn drop(&mut self) {
        self.0.open();
    }
}

fn gate() -> (Arc<Gate>, OpenAtEnd) {
    let gate = Arc::new(Gate::default());
    (gate.clone(), OpenAtEnd(gate))
}

fn unfinished(dir: &Path) -> Vec<String> {
    names(dir).into_iter().filter(|name| name.ends_with(".partial")).collect()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backups_asked_for_at_the_same_time_are_made_one_after_the_other() {
    let k = kit().await;
    populate(&k).await;
    let dir = k.dir(BackupKind::Manual);
    // Every look a backup takes at whether to stop is written down with the backup's number.
    let looks: Arc<Mutex<Vec<usize>>> = Arc::default();
    let crowded = Arc::new(AtomicBool::new(false));
    let mut running = Vec::new();
    for number in 0..8 {
        let (backups, looks, crowded, dir) = (k.backups.clone(), looks.clone(), crowded.clone(), dir.clone());
        running.push(tokio::spawn(async move {
            let look = move || {
                looks.lock().unwrap().push(number);
                // Whenever a backup looks, the only unfinished archive is its own.
                if names(&dir).iter().filter(|name| name.ends_with(".zip.partial")).count() > 1 {
                    crowded.store(true, Ordering::SeqCst);
                }
                false
            };
            backups.create_unless(BackupKind::Manual, &look).await
        }));
    }
    let mut made = Vec::new();
    for handle in running {
        made.push(handle.await.unwrap().unwrap());
    }

    let looks = looks.lock().unwrap().clone();
    let mut order: Vec<usize> = Vec::new();
    for number in &looks {
        if order.last() != Some(number) {
            assert!(
                !order.contains(number),
                "backup {number} went on while another was being made: {looks:?}"
            );
            order.push(*number);
        }
    }
    assert_eq!(order.len(), 8);
    assert!(looks.len() >= 8 * 3, "each backup looks several times: {looks:?}");
    assert!(!crowded.load(Ordering::SeqCst), "two unfinished archives existed at the same time");

    // Eight whole archives under eight names, and nothing else.
    let mut file_names: Vec<String> = made.iter().map(|b| b.name.clone()).collect();
    file_names.sort();
    file_names.dedup();
    assert_eq!(file_names.len(), 8);
    assert_eq!(names(&dir), file_names);
    assert!(file_names.iter().all(|name| is_backup_name(name)), "{file_names:?}");
    let tables = k.backups.manifest(made[0].id).await.unwrap().tables;
    for backup in &made {
        assert_eq!(k.backups.manifest(backup.id).await.unwrap().tables, tables, "{}", backup.name);
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_restore_and_an_upload_wait_for_a_backup_that_is_being_made() {
    let k = kit().await;
    populate(&k).await;
    let earlier = k.backups.create(BackupKind::Manual).await.unwrap();
    let bytes = k.archive(&earlier);
    let at_backup = dump(&k.bed.db).await;
    let commands_at_backup = command_rows(&k.bed.db).await;
    k.bed.tags.create("after-the-backup").await.unwrap();
    let staging = k.data().join("restore");

    // A backup that stops in the middle, its unfinished archive on disk, until it is let on.
    let (gate, _open_at_end) = gate();
    let staged_meanwhile = Arc::new(AtomicBool::new(false));
    let slow = tokio::spawn({
        let (backups, gate, staged, staging, dir) = (
            k.backups.clone(),
            gate.clone(),
            staged_meanwhile.clone(),
            staging.clone(),
            k.dir(BackupKind::Update),
        );
        async move {
            let look = move || {
                if !unfinished(&dir).is_empty() && !gate.was_reached.load(Ordering::SeqCst) {
                    gate.hold();
                }
                if !names(&staging).is_empty() {
                    staged.store(true, Ordering::SeqCst);
                }
                false
            };
            backups.create_unless(BackupKind::Update, &look).await
        }
    });
    gate.reached().await;

    // A restore and another backup asked for now do not get anywhere while it is held.
    let mut restore = tokio::spawn({
        let backups = k.backups.clone();
        async move { backups.restore(earlier.id).await }
    });
    let mut second = tokio::spawn({
        let backups = k.backups.clone();
        async move { backups.create(BackupKind::Scheduled).await }
    });
    let waited = tokio::time::timeout(Duration::from_millis(400), async {
        tokio::select! {
            done = &mut restore => format!("the restore ended: {done:?}"),
            done = &mut second => format!("the second backup ended: {done:?}"),
        }
    })
    .await;
    assert!(waited.is_err(), "while a backup was being made, {}", waited.unwrap_or_default());
    assert!(names(&staging).is_empty(), "the restore started staging while the backup was being made");
    assert!(names(&k.dir(BackupKind::Scheduled)).is_empty(), "the second backup started writing");
    // An upload is received meanwhile, and only its naming waits.
    let upload = tokio::spawn({
        let backups = k.backups.clone();
        async move { backups.import("meanwhile.zip", Cursor::new(bytes)).await }
    });

    gate.open();
    let slow = slow.await.unwrap().unwrap();
    let outcome = restore.await.unwrap().unwrap();
    let second = second.await.unwrap();
    let upload = upload.await.unwrap().unwrap();
    assert!(outcome.restart_required);
    assert!(!staged_meanwhile.load(Ordering::SeqCst), "a restore was staged while the backup looked");
    assert_eq!(upload.name, "meanwhile.zip");
    // The held backup is whole and has the data of the moment it was made, whatever came after.
    assert_eq!(k.backups.manifest(slow.id).await.unwrap().tables["tag"], 4);
    // The restore and the second backup waited for the same turn; whichever came second
    // waited for the other. A backup after a restore on PostgreSQL is refused, as everything
    // that changes something is until a restart; otherwise it is made and whole.
    match second {
        Ok(second) => assert!(k.backups.manifest(second.id).await.is_ok()),
        Err(refused) => assert!(
            backend_under_test() == Backend::Postgres
                && matches!(&refused, Error::Conflict(m) if m.contains("until Mediarr is restarted")),
            "{refused:?}"
        ),
    }
    for kind in BackupKind::ALL {
        assert!(unfinished(&k.dir(kind)).is_empty());
    }
    let (_, db) = restart(&k.bed).await;
    assert_eq!(assert_restored(&db, &at_backup, &commands_at_backup).await, 1);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn backup_commands_of_different_kinds_run_one_at_a_time() {
    let k = kit().await;
    populate(&k).await;
    let queue = queue_for(&k, 4).await;
    let mut queued = Vec::new();
    for kind in ["manual", "scheduled", "update"] {
        queued.push(
            queue
                .push(BACKUP_COMMAND, json!({"kind": kind}), Priority::Normal, Trigger::Manual)
                .await
                .unwrap(),
        );
    }
    // The same request twice is one command.
    let same = queue
        .push(BACKUP_COMMAND, json!({"kind": "update"}), Priority::Normal, Trigger::Manual)
        .await
        .unwrap();
    assert_eq!(same.id, queued[2].id);
    queue.start().await.unwrap();
    let mut spans = Vec::new();
    for command in &queued {
        let done = queue.wait(command.id, LONG).await.unwrap();
        assert_eq!(done.status, Status::Completed, "{:?}", done.message);
        spans.push((done.started_at.unwrap(), done.ended_at.unwrap()));
    }
    spans.sort();
    for pair in spans.windows(2) {
        assert!(pair[1].0 >= pair[0].1, "one backup command started before the other had ended: {spans:?}");
    }
    assert_eq!(k.backups.list().await.unwrap().len(), 3);
    queue.shutdown(LONG).await;
}

/// Enough data that a backup has many points at which it can be stopped.
async fn bulk(k: &Kit) {
    for chunk in 0..5 {
        let values: Vec<String> = (0..500).map(|n| format!("('bulk-{chunk}-{n}')")).collect();
        exec(&k.bed.db, &format!("INSERT INTO tag (label) VALUES {}", values.join(", "))).await;
    }
    let mut state = 7u64;
    let noise: String = (0..1_500_000)
        .map(|_| {
            state = state.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
            char::from(b'a' + ((state >> 59) as u8 % 26))
        })
        .collect();
    k.settings.set_raw("noise", json!(noise)).await.unwrap();
}

#[tokio::test]
async fn a_backup_stopped_at_any_point_leaves_no_file_behind() {
    let k = kit().await;
    populate(&k).await;
    bulk(&k).await;
    std::fs::write(k.data().join("config.toml"), "[server]\nport = 7000\n").unwrap();
    let dir = k.dir(BackupKind::Manual);
    let mut events = k.bed.events.subscribe();
    let looks = AtomicUsize::new(0);
    let saw_unfinished = AtomicBool::new(false);
    let mut stopped = 0;
    let mut made = None;
    // Stopped at its first look, then at its second, and so on until one gets through.
    for stop_at in 1..1000 {
        looks.store(0, Ordering::SeqCst);
        let look = || {
            if !unfinished(&dir).is_empty() {
                saw_unfinished.store(true, Ordering::SeqCst);
            }
            looks.fetch_add(1, Ordering::SeqCst) + 1 >= stop_at
        };
        match k.backups.create_unless(BackupKind::Manual, &look).await {
            Err(Error::Conflict(message)) => {
                assert!(message.contains("cancelled"), "{message}");
                stopped += 1;
                assert_eq!(names(&dir), Vec::<String>::new(), "stopped at look {stop_at}");
                assert!(k.backups.list().await.unwrap().is_empty());
                assert!(backup_events(&mut events).is_empty(), "a backup that was not made was announced");
            }
            Ok(backup) => {
                assert_eq!(
                    looks.load(Ordering::SeqCst),
                    stop_at - 1,
                    "it got through because it was not asked again"
                );
                made = Some(backup);
                break;
            }
            Err(other) => panic!("stopped at look {stop_at}: {other:?}"),
        }
    }
    let made = made.expect("a backup that is never stopped is made");
    assert!(stopped >= 6, "the backup looked only {stopped} times whether to stop");
    assert!(saw_unfinished.load(Ordering::SeqCst), "no look was taken while the archive was being written");
    assert_eq!(names(&dir), std::slice::from_ref(&made.name));
    assert_eq!(backup_events(&mut events).len(), 1);
    // The one that got through is whole.
    assert_eq!(k.backups.manifest(made.id).await.unwrap().tables["tag"], 2503);
    let other = names(&k.data().join("backups"));
    assert_eq!(other, ["manual"]);
}

#[tokio::test]
async fn a_backup_that_fails_leaves_no_file_behind() {
    let k = kit().await;
    populate(&k).await;
    let mut events = k.bed.events.subscribe();
    let dir = k.dir(BackupKind::Manual);

    // The configuration file cannot be read: the backup fails late, after the data was written.
    std::fs::create_dir(k.data().join("config.toml")).unwrap();
    let failed = k.backups.create(BackupKind::Manual).await;
    assert!(matches!(failed, Err(Error::Fs(_))), "{failed:?}");
    assert_eq!(names(&dir), Vec::<String>::new());
    std::fs::remove_dir(k.data().join("config.toml")).unwrap();

    // A configuration file no configuration file is.
    std::fs::write(k.data().join("config.toml"), vec![b'#'; 2_000_000]).unwrap();
    refused_with(
        k.backups.create(BackupKind::Manual).await,
        "cannot be backed up",
        "an enormous configuration file",
    );
    assert_eq!(names(&dir), Vec::<String>::new());
    std::fs::remove_file(k.data().join("config.toml")).unwrap();

    // The folder for this kind of backup cannot be made.
    std::fs::write(k.data().join("backups/scheduled"), "in the way").unwrap();
    let failed = k.backups.create(BackupKind::Scheduled).await;
    assert!(matches!(failed, Err(Error::Fs(_))), "{failed:?}");
    assert_eq!(std::fs::read_to_string(k.data().join("backups/scheduled")).unwrap(), "in the way");

    // The database is gone.
    k.bed.db.close().await.unwrap();
    let failed = k.backups.create(BackupKind::Manual).await;
    assert!(failed.is_err());
    assert_eq!(names(&dir), Vec::<String>::new());
    assert_eq!(names(&k.dir(BackupKind::Update)), Vec::<String>::new());
    assert!(backup_events(&mut events).is_empty());
    assert!(k.backups.list().await.unwrap().is_empty());
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backup_whose_caller_goes_away_leaves_no_file_behind() {
    let k = kit().await;
    populate(&k).await;
    bulk(&k).await;
    let dir = k.dir(BackupKind::Manual);
    for round in 0..3 {
        let (gate, _open_at_end) = gate();
        let task = tokio::spawn({
            let (backups, gate, dir) = (k.backups.clone(), gate.clone(), dir.clone());
            async move {
                let look = move || {
                    if !unfinished(&dir).is_empty() && !gate.was_reached.load(Ordering::SeqCst) {
                        gate.hold();
                    }
                    false
                };
                backups.create_unless(BackupKind::Manual, &look).await
            }
        });
        gate.reached().await;
        let archives = unfinished(&dir).into_iter().filter(|name| name.ends_with(".zip.partial")).count();
        assert_eq!(archives, 1, "round {round}: the archive is being written");
        // The caller is dropped the next time the backup has to wait for anything.
        task.abort();
        gate.open();
        let ended = task.await;
        assert!(ended.as_ref().is_err_and(|e| e.is_cancelled()), "round {round}: {ended:?}");
        let deadline = tokio::time::Instant::now() + LONG;
        while !names(&dir).is_empty() {
            assert!(tokio::time::Instant::now() < deadline, "round {round}: left behind: {:?}", names(&dir));
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
    // Nothing is held on to: the next backup is made as usual. (SQLite may still be busy with
    // a snapshot nobody waits for; that file goes when SQLite is done with it.)
    let made = k.backups.create(BackupKind::Manual).await.unwrap();
    let deadline = tokio::time::Instant::now() + LONG;
    while names(&dir) != [made.name.clone()] {
        assert!(tokio::time::Instant::now() < deadline, "left behind: {:?}", names(&dir));
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(k.backups.manifest(made.id).await.unwrap().tables["tag"], 2503);
}

#[tokio::test]
async fn unfinished_files_left_by_an_earlier_run_are_removed_by_the_next_backup() {
    let k = kit().await;
    k.bed.tags.create("one").await.unwrap();
    for kind in BackupKind::ALL {
        let dir = k.dir(kind);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("mediarr_backup_v0.1.0_2024.05.06_07.08.09.zip.partial"), "half an archive")
            .unwrap();
        std::fs::write(
            dir.join("mediarr_backup_v0.1.0_2024.05.06_07.08.09.zip.4242-7.db.partial"),
            "half a snapshot",
        )
        .unwrap();
        std::fs::write(dir.join("upload-1-0.zip.partial"), "half an upload").unwrap();
        // Not unfinished files of a backup, whatever they look like.
        std::fs::write(dir.join("partial"), "a file").unwrap();
        std::fs::write(dir.join("notes.partial.txt"), "a file").unwrap();
        std::fs::create_dir(dir.join("folder.partial")).unwrap();
        std::fs::write(dir.join("folder.partial/inside.partial"), "a file").unwrap();
    }
    assert!(k.backups.list().await.unwrap().is_empty(), "unfinished files are not backups");

    let made = k.backups.create(BackupKind::Scheduled).await.unwrap();
    for kind in BackupKind::ALL {
        let mut expected = vec!["folder.partial".to_string(), "notes.partial.txt".into(), "partial".into()];
        if kind == BackupKind::Scheduled {
            expected.push(made.name.clone());
        }
        expected.sort();
        assert_eq!(names(&k.dir(kind)), expected, "{kind:?}");
        assert_eq!(names(&k.dir(kind).join("folder.partial")), ["inside.partial"]);
    }

    // The same for a restore that died while it unpacked a database.
    if backend_under_test() == Backend::Sqlite {
        std::fs::create_dir_all(k.data().join("restore")).unwrap();
        std::fs::write(k.data().join("restore/mediarr.db.partial"), "half a database").unwrap();
        k.backups.restore(made.id).await.unwrap();
        assert_eq!(names(&k.data().join("restore")), ["mediarr.db", "pending.json"]);
        assert!(k.backups.cancel_pending_restore().await.unwrap());
        assert!(names(&k.data().join("restore")).is_empty());
        assert!(!k.backups.cancel_pending_restore().await.unwrap(), "nothing waits any more");
    } else {
        // PostgreSQL stages nothing: a restore there never writes a file. Nothing waits to be
        // given up, and nothing is changed until a restart, giving up included.
        assert!(!k.backups.cancel_pending_restore().await.unwrap());
        k.backups.restore(made.id).await.unwrap();
        assert!(names(&k.data().join("restore")).is_empty());
        assert!(matches!(k.backups.cancel_pending_restore().await, Err(Error::Conflict(_))));
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_cancelled_backup_command_makes_no_backup() {
    let k = kit().await;
    populate(&k).await;
    let queue = queue_for(&k, 2).await;
    queue.start().await.unwrap();

    // A backup made directly keeps the command waiting for its turn.
    let (gate, _open_at_end) = gate();
    let held = tokio::spawn({
        let (backups, gate, dir) = (k.backups.clone(), gate.clone(), k.dir(BackupKind::Manual));
        async move {
            let look = move || {
                if !unfinished(&dir).is_empty() && !gate.was_reached.load(Ordering::SeqCst) {
                    gate.hold();
                }
                false
            };
            backups.create_unless(BackupKind::Manual, &look).await
        }
    });
    gate.reached().await;
    let command = queue
        .push(BACKUP_COMMAND, json!({"kind": "update"}), Priority::Normal, Trigger::Manual)
        .await
        .unwrap();
    let deadline = tokio::time::Instant::now() + LONG;
    while queue.get(command.id).await.unwrap().status != Status::Started {
        assert!(tokio::time::Instant::now() < deadline, "the command never started");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    queue.cancel(command.id).await.unwrap();
    gate.open();
    let held = held.await.unwrap().unwrap();

    let ended = queue.wait(command.id, LONG).await.unwrap();
    assert_eq!(ended.status, Status::Cancelled, "{:?}", ended.message);
    assert_eq!(k.backups.list().await.unwrap(), [held], "only the backup made directly exists");
    assert!(names(&k.dir(BackupKind::Update)).is_empty());
    assert!(unfinished(&k.dir(BackupKind::Manual)).is_empty());

    // A command cancelled before its turn does nothing either, and the next one works.
    let done = queue.run(BACKUP_COMMAND, json!({"kind": "update"}), LONG).await.unwrap();
    assert_eq!(done.status, Status::Completed, "{:?}", done.message);
    assert_eq!(names(&k.dir(BackupKind::Update)).len(), 1);
    queue.shutdown(LONG).await;
}

/// A backup made through the queue holds its own command, marked as running. Restored, that
/// row neither stays running nor answers for the next backup asked for: on PostgreSQL, where
/// the data is replaced under the running application, nothing is changed any more until a
/// restart; after the restart (on both engines) the next backup is made anew.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backup_made_through_the_queue_restores_and_the_next_one_is_made_anew() {
    let k = kit().await;
    populate(&k).await;
    let queue = queue_for(&k, 2).await;
    queue.start().await.unwrap();
    let made = queue.run(BACKUP_COMMAND, json!({"kind": "manual"}), LONG).await.unwrap();
    assert_eq!(made.status, Status::Completed, "{:?}", made.message);
    let backup = k.backups.list().await.unwrap().pop().unwrap();
    assert_eq!(backup.kind, BackupKind::Manual);

    let mut events = k.bed.events.subscribe();
    let outcome = k.backups.restore(backup.id).await.unwrap();
    assert!(outcome.restart_required);
    match backend_under_test() {
        Backend::Postgres => {
            assert!(!outcome.pending);
            // The command that made the backup was running in it; it is ended as left behind.
            let row = queue.get(made.id).await.unwrap();
            assert_eq!((row.status, row.message.as_deref()), (Status::Orphaned, Some(FROM_BACKUP)));
            // The running application describes the data that was replaced: it says so, once,
            // and changes nothing any more.
            let required = k.bed.events.restart_required().expect("a restart is required");
            assert!(required.reason.contains(&backup.name), "{}", required.reason);
            let mut announced = 0;
            while let Some(received) = events.try_recv() {
                if let Received::Event(e) = received
                    && e.resource == "system"
                {
                    assert_eq!(e.body["reason"], json!(required.reason));
                    announced += 1;
                }
            }
            assert_eq!(announced, 1);
            let refused = queue
                .push(BACKUP_COMMAND, json!({"kind": "manual"}), Priority::Normal, Trigger::Manual)
                .await;
            assert!(
                matches!(&refused, Err(Error::Conflict(m)) if m.contains("until Mediarr is restarted")),
                "{refused:?}"
            );
            let refused = k.backups.create(BackupKind::Manual).await;
            assert!(matches!(&refused, Err(Error::Conflict(_))), "{refused:?}");
            let refused = k.bed.tags.create("after-the-restore").await;
            assert!(matches!(&refused, Err(Error::Conflict(_))), "{refused:?}");
            assert_eq!(k.backups.list().await.unwrap(), std::slice::from_ref(&backup), "no backup was made");
        }
        Backend::Sqlite => {
            // Nothing is replaced until the restart; until then the application goes on.
            assert!(outcome.pending);
            assert_eq!(k.bed.events.restart_required(), None);
            assert_eq!(queue.get(made.id).await.unwrap().status, Status::Completed);
        }
    }
    queue.shutdown(LONG).await;

    // The next start.
    let (_, db) = restart(&k.bed).await;
    let events = EventBus::default();
    let settings = SettingsStore::load(db.clone(), events.clone()).await.unwrap();
    let backups = Backups::new(db.clone(), k.bed.fs.clone(), settings, events.clone(), core_migrations);
    let queue = CommandQueue::new(db.clone(), events, 1);
    queue.register(backups.command()).unwrap();
    queue.start().await.unwrap();
    let row = queue.get(made.id).await.unwrap();
    assert_eq!((row.status, row.message.as_deref()), (Status::Orphaned, Some(FROM_BACKUP)));
    assert_eq!(queue.pending_count().await.unwrap(), 0, "nothing from the backup waits or runs");
    let again = queue.run(BACKUP_COMMAND, json!({"kind": "manual"}), LONG).await.unwrap();
    assert_ne!(again.id, made.id, "the new request is new work");
    assert_eq!(again.status, Status::Completed, "{:?}", again.message);
    assert_eq!(backups.list().await.unwrap().len(), 2);
    queue.shutdown(LONG).await;
}

/// An upload that cannot fit is refused before any of it is read when it says how long it is,
/// and given up when the room runs out while it is written; either way nothing of it is left.
#[tokio::test]
async fn an_upload_that_does_not_fit_is_refused_and_leaves_nothing_behind() {
    let k = kit().await;
    let good = k.backups.create(BackupKind::Manual).await.unwrap();
    let bytes = k.archive(&good);
    let dir = k.dir(BackupKind::Manual);
    let free = || async { k.bed.fs.disk_space(&k.dir(BackupKind::Manual)).await.unwrap().free };

    // It says it is as long as all the free space: that leaves nothing of the margin.
    let refused = k.backups.import_sized("big.zip", Some(free().await), Cursor::new(bytes.clone())).await;
    assert!(
        matches!(&refused, Err(Error::Conflict(m)) if m.contains("no room for the upload")),
        "{refused:?}"
    );
    assert_eq!(names(&dir), std::slice::from_ref(&good.name));
    // Longer than any backup is: refused as such.
    let refused = k.backups.import_sized("huge.zip", Some(64 << 30 | 1), Cursor::new(bytes.clone())).await;
    assert!(matches!(&refused, Err(Error::Invalid(m)) if m.contains("larger than")), "{refused:?}");
    // What fits is kept.
    let kept = k
        .backups
        .import_sized("fits.zip", Some(bytes.len() as u64), Cursor::new(bytes.clone()))
        .await
        .unwrap();
    assert_eq!(kept.name, "fits.zip");

    // An upload that does not say how long it is, while the room runs out: only a few MiB
    // more than the margin are free, and it is far longer than that.
    k.backups.keep_free(free().await.saturating_sub(4 << 20));
    let refused = k.backups.import("endless.zip", Cursor::new(vec![0u8; 64 << 20])).await;
    assert!(matches!(&refused, Err(Error::Conflict(m)) if m.contains("no room")), "{refused:?}");
    assert_eq!(names(&dir), ["fits.zip".to_string(), good.name.clone()]);
    assert!(unfinished(&dir).is_empty());
}

/// Bytes that start the way a SQLite database file does.
fn database_file(label: &str) -> Vec<u8> {
    let mut bytes = b"SQLite format 3\0".to_vec();
    bytes.extend_from_slice(label.as_bytes());
    bytes
}

/// A data directory and, in another folder, the place of a SQLite database.
struct Start {
    _dir: tempfile::TempDir,
    fs: mediarr_fs::Fs,
    config: DbConfig,
    /// The folder the database file is in.
    home: PathBuf,
    restore: PathBuf,
}

impl Start {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (home, restore) = (base.join("database"), base.join("data/restore"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&restore).unwrap();
        let fs = mediarr_fs::Fs::new(mediarr_fs::FsConfig { safe_mode: false, app_data: base.join("data") });
        let config = DbConfig::Sqlite { path: home.join("mediarr.db") };
        Self { _dir: dir, fs, config, home, restore }
    }

    fn put(&self, name: &str, label: &str) {
        std::fs::write(self.home.join(name), database_file(label)).unwrap();
    }

    fn wait_for(&self, staged: Option<&[u8]>) {
        if let Some(staged) = staged {
            std::fs::write(self.restore.join("mediarr.db"), staged).unwrap();
        }
        std::fs::write(
            self.restore.join("pending.json"),
            r#"{"backup": "the-backup.zip", "requestedAt": "2026-01-02T03:04:05Z"}"#,
        )
        .unwrap();
    }

    /// The files beside the database, each with what it holds.
    fn home_files(&self) -> BTreeMap<String, String> {
        names(&self.home)
            .into_iter()
            .map(|name| {
                let bytes = std::fs::read(self.home.join(&name)).unwrap();
                let label = bytes.strip_prefix(b"SQLite format 3\0").expect("a database file");
                (name, String::from_utf8(label.to_vec()).unwrap())
            })
            .collect()
    }

    async fn apply(&self) -> StartupRestore {
        Backups::apply_pending_restore(&self.fs, &self.config).await.unwrap()
    }
}

fn files(list: &[(&str, &str)]) -> BTreeMap<String, String> {
    list.iter().map(|(name, label)| (String::from(*name), String::from(*label))).collect()
}

fn applied(previous: Option<PathBuf>) -> StartupRestore {
    StartupRestore::Applied { backup: "the-backup.zip".into(), previous }
}

#[tokio::test]
async fn at_start_a_waiting_restore_replaces_the_database_and_keeps_the_old_one_with_its_log() {
    let s = Start::new();
    s.put("mediarr.db", "old");
    s.put("mediarr.db-wal", "old log");
    s.put("mediarr.db-shm", "old index");
    // Kept by a restore long ago.
    s.put("mediarr.db.before-restore", "older");
    s.put("mediarr.db.before-restore-wal", "older log");
    s.put("mediarr.db.before-restore-shm", "older index");
    s.put("unrelated.db", "someone else's");
    assert_eq!(s.apply().await, StartupRestore::Nothing, "nothing waits, nothing happens");
    s.wait_for(Some(&database_file("new")));
    let untouched = s.home_files();

    // An installation on PostgreSQL has no database file to replace: nothing is touched.
    let elsewhere = DbConfig::Postgres { url: "postgres://nobody@127.0.0.1:1/nothing".into(), schema: None };
    assert_eq!(Backups::apply_pending_restore(&s.fs, &elsewhere).await.unwrap(), StartupRestore::Nothing);
    assert_eq!(s.home_files(), untouched);
    assert_eq!(names(&s.restore), ["mediarr.db", "pending.json"]);

    assert_eq!(s.apply().await, applied(Some(s.home.join("mediarr.db.before-restore"))));
    let expected = files(&[
        ("mediarr.db", "new"),
        // The old database with the log that completes it; the log is nowhere near the new one.
        ("mediarr.db.before-restore", "old"),
        ("mediarr.db.before-restore-wal", "old log"),
        ("unrelated.db", "someone else's"),
    ]);
    assert_eq!(s.home_files(), expected);
    assert!(names(&s.restore).is_empty(), "nothing waits any more");

    // The start after that finds nothing to do.
    assert_eq!(s.apply().await, StartupRestore::Nothing);
    assert_eq!(s.home_files(), expected);
}

#[tokio::test]
async fn at_start_a_restore_into_an_installation_without_a_database_just_puts_it_there() {
    let s = Start::new();
    // A log and an index without a database belong to nothing.
    s.put("mediarr.db-wal", "stray log");
    s.put("mediarr.db-shm", "stray index");
    s.wait_for(Some(&database_file("new")));
    assert_eq!(s.apply().await, applied(None));
    assert_eq!(s.home_files(), files(&[("mediarr.db", "new")]));
    assert!(names(&s.restore).is_empty());
}

#[tokio::test]
async fn a_start_interrupted_while_replacing_the_database_is_finished_by_the_next_start() {
    let done = files(&[
        ("mediarr.db", "new"),
        ("mediarr.db.before-restore", "old"),
        ("mediarr.db.before-restore-wal", "old log"),
    ]);
    // Each list is what a start that died at some step left beside the database.
    let interrupted: [&[(&str, &str)]; 5] = [
        // After taking the waiting database out of the data directory.
        &[
            ("mediarr.db.restore-incoming", "new"),
            ("mediarr.db", "old"),
            ("mediarr.db-wal", "old log"),
            ("mediarr.db-shm", "old index"),
            ("mediarr.db.before-restore", "older"),
            ("mediarr.db.before-restore-wal", "older log"),
        ],
        // After removing what an earlier restore kept.
        &[
            ("mediarr.db.restore-incoming", "new"),
            ("mediarr.db", "old"),
            ("mediarr.db-wal", "old log"),
            ("mediarr.db-shm", "old index"),
        ],
        // After moving the old database aside.
        &[
            ("mediarr.db.restore-incoming", "new"),
            ("mediarr.db.before-restore", "old"),
            ("mediarr.db-wal", "old log"),
            ("mediarr.db-shm", "old index"),
        ],
        // After moving its log along.
        &[
            ("mediarr.db.restore-incoming", "new"),
            ("mediarr.db.before-restore", "old"),
            ("mediarr.db.before-restore-wal", "old log"),
            ("mediarr.db-shm", "old index"),
        ],
        // After removing the index.
        &[
            ("mediarr.db.restore-incoming", "new"),
            ("mediarr.db.before-restore", "old"),
            ("mediarr.db.before-restore-wal", "old log"),
        ],
    ];
    for (step, left) in interrupted.iter().enumerate() {
        let s = Start::new();
        for (name, label) in *left {
            s.put(name, label);
        }
        s.wait_for(None);
        assert_eq!(s.apply().await, applied(Some(s.home.join("mediarr.db.before-restore"))), "step {step}");
        assert_eq!(s.home_files(), done, "step {step}");
        assert!(names(&s.restore).is_empty(), "step {step}");
    }

    // After the very last step, only the record of the restore is left: it is dropped, and the
    // database, which is the restored one already, is not touched.
    let s = Start::new();
    for (name, label) in &done {
        s.put(name, label);
    }
    s.wait_for(None);
    assert_eq!(s.apply().await, StartupRestore::NothingStaged { backup: "the-backup.zip".into() });
    assert_eq!(s.home_files(), done);
    assert!(names(&s.restore).is_empty());
}

#[tokio::test]
async fn a_waiting_file_that_is_no_database_is_dropped_at_start_and_the_database_stays() {
    let kept = files(&[
        ("mediarr.db", "old"),
        ("mediarr.db-wal", "old log"),
        ("mediarr.db.before-restore", "older"),
    ]);
    let not_databases: [&[u8]; 4] =
        [b"", b"SQLite", b"SQLite format 4\0 and more", b"PK\x03\x04 an archive, not a database"];
    for staged in not_databases {
        let s = Start::new();
        for (name, label) in &kept {
            s.put(name, label);
        }
        s.wait_for(Some(staged));
        match s.apply().await {
            StartupRestore::Discarded { backup, reason } => {
                assert_eq!(backup, "the-backup.zip");
                assert!(reason.contains("not a SQLite database"), "{reason}");
            }
            other => panic!("{staged:?} was not dropped: {other:?}"),
        }
        assert_eq!(s.home_files(), kept);
        assert!(names(&s.restore).is_empty());
    }

    // A record that cannot be read stops the start with a message that names it; nothing moves.
    let s = Start::new();
    for (name, label) in &kept {
        s.put(name, label);
    }
    s.wait_for(Some(&database_file("new")));
    std::fs::write(s.restore.join("pending.json"), "{ this is not a record").unwrap();
    let stopped = Backups::apply_pending_restore(&s.fs, &s.config).await;
    refused_with(stopped, "pending.json", "a record that cannot be read");
    assert_eq!(s.home_files(), kept);
    assert_eq!(names(&s.restore), ["mediarr.db", "pending.json"]);

    // A database that waits without a record was never asked for: it is not put in place.
    std::fs::remove_file(s.restore.join("pending.json")).unwrap();
    assert_eq!(s.apply().await, StartupRestore::Nothing);
    assert_eq!(s.home_files(), kept);
}

#[tokio::test]
async fn after_a_crash_the_old_log_stays_with_the_old_database_and_away_from_the_restored_one() {
    let k = kit().await;
    populate(&k).await;
    let backup = k.backups.create(BackupKind::Manual).await.unwrap();
    let at_backup = dump(&k.bed.db).await;
    let commands_at_backup = command_rows(&k.bed.db).await;
    k.bed.tags.create("only-in-the-log").await.unwrap();
    exec(&k.bed.db, "DELETE FROM title WHERE name = 'Brazil'").await;
    let latest = dump(&k.bed.db).await;
    let outcome = k.backups.restore(backup.id).await.unwrap();

    if backend_under_test() != Backend::Sqlite {
        // PostgreSQL has no file and no log to shuffle: the restore is complete when it
        // returns, nothing waits for the start, and the start does nothing.
        assert!(!outcome.pending);
        assert_eq!(assert_restored(&k.bed.db, &at_backup, &commands_at_backup).await, 1);
        let restored = dump(&k.bed.db).await;
        assert!(names(&k.data().join("restore")).is_empty());
        assert_eq!(
            Backups::apply_pending_restore(&k.bed.fs, k.bed.db.config()).await.unwrap(),
            StartupRestore::Nothing
        );
        assert_eq!(dump(&k.bed.db).await, restored);
        return;
    }
    assert!(outcome.pending);

    // The power goes: the database file and its log stay as they are at this moment, with
    // the latest changes in the log only.
    let live = k.bed.db.sqlite_path().unwrap().to_path_buf();
    let wal = PathBuf::from(format!("{}-wal", live.display()));
    let shm = PathBuf::from(format!("{}-shm", live.display()));
    let home = k.bed.folder("crashed");
    std::fs::copy(&live, home.join("mediarr.db")).unwrap();
    std::fs::copy(&wal, home.join("mediarr.db-wal")).unwrap();
    std::fs::copy(&shm, home.join("mediarr.db-shm")).unwrap();
    assert!(std::fs::metadata(&wal).unwrap().len() > 0);
    let alone = k.bed.folder("without-its-log").join("mediarr.db");
    std::fs::copy(&live, &alone).unwrap();
    let in_file =
        k.bed.db.sqlite_file_contents(&alone, false).await.map(|c| c.tables.get("tag").copied().unwrap_or(0));
    assert_ne!(
        in_file.ok(),
        Some(4),
        "the test needs changes that are in the log and not in the database file"
    );

    let config = DbConfig::Sqlite { path: home.join("mediarr.db") };
    let applied = Backups::apply_pending_restore(&k.bed.fs, &config).await.unwrap();
    assert_eq!(
        applied,
        StartupRestore::Applied {
            backup: backup.name.clone(),
            previous: Some(home.join("mediarr.db.before-restore"))
        }
    );
    assert_eq!(
        names(&home),
        ["mediarr.db", "mediarr.db.before-restore", "mediarr.db.before-restore-wal"],
        "the log moved with the database it belongs to, and the index is gone"
    );

    // The restored database is the backup, with nothing of the old log applied to it.
    let restored = Db::connect(&config, &mediarr_testkit::fs()).await.unwrap();
    assert_eq!(dump(&restored).await, at_backup);
    restored.close().await.unwrap();
    // The kept database, opened with its log, is complete up to the crash.
    let kept = DbConfig::Sqlite { path: home.join("mediarr.db.before-restore") };
    let previous = Db::connect(&kept, &mediarr_testkit::fs()).await.unwrap();
    assert_eq!(dump(&previous).await, latest);
    assert_eq!(texts(&previous, "SELECT label FROM tag WHERE label = 'only-in-the-log'").await.len(), 1);
    previous.close().await.unwrap();
}

/// What a start that died left beside the live database: names and contents, and whether the
/// waiting database is still staged.
type Step<'a> = (&'a str, &'a [(&'a str, &'a [u8])], bool);

/// The states a start can leave behind when the waiting database is on another filesystem
/// than the live one and the start dies at some step of bringing it over: before the copy,
/// in the middle of it, after it was written and put on disk, after it got its name, and
/// after the waiting file was removed. From every one of them the next start finishes the
/// restore, and the restored database is the whole waiting file, never a part of it.
#[tokio::test]
async fn a_restore_brought_across_filesystems_is_finished_by_the_next_start_wherever_the_last_one_died() {
    // More than three of the blocks a copy is made in, and a part of one.
    let block = 256 * 1024;
    let mut waiting = b"SQLite format 3\0".to_vec();
    waiting.extend(std::iter::repeat_n(b'r', block * 3 + 17));
    let old = b"SQLite format 3\0the database before".to_vec();
    let steps: [Step; 5] = [
        ("before anything was copied", &[], true),
        ("in the middle of the copy", &[("mediarr.db.restore-incoming.partial", &waiting[..block])], true),
        ("after the copy was on disk", &[("mediarr.db.restore-incoming.partial", &waiting)], true),
        ("after the copy got its name", &[("mediarr.db.restore-incoming", &waiting)], true),
        ("after the waiting file was removed", &[("mediarr.db.restore-incoming", &waiting)], false),
    ];
    let mut checked = 0;
    for (when, left, staged) in steps {
        let dir = tempfile::tempdir().unwrap();
        let base = dir.path().canonicalize().unwrap();
        let (home, restore) = (base.join("database"), base.join("data").join("restore"));
        std::fs::create_dir_all(&home).unwrap();
        std::fs::create_dir_all(&restore).unwrap();
        let fs = mediarr_fs::Fs::new(mediarr_fs::FsConfig { safe_mode: false, app_data: base.join("data") });
        std::fs::write(home.join("mediarr.db"), &old).unwrap();
        for (name, bytes) in left {
            std::fs::write(home.join(name), bytes).unwrap();
        }
        if staged {
            std::fs::write(restore.join("mediarr.db"), &waiting).unwrap();
        }
        std::fs::write(
            restore.join("pending.json"),
            r#"{"backup": "the-backup.zip", "requestedAt": "2026-01-02T03:04:05Z"}"#,
        )
        .unwrap();
        let config = DbConfig::Sqlite { path: home.join("mediarr.db") };
        // Renaming is not tried: every start brings the file over as across filesystems.
        let applied = Backups::apply_pending_restore_by_copy(&fs, &config).await.unwrap();
        assert_eq!(
            applied,
            StartupRestore::Applied {
                backup: "the-backup.zip".into(),
                previous: Some(home.join("mediarr.db.before-restore"))
            },
            "{when}"
        );
        assert_eq!(std::fs::read(home.join("mediarr.db")).unwrap(), waiting, "{when}");
        assert_eq!(std::fs::read(home.join("mediarr.db.before-restore")).unwrap(), old, "{when}");
        let mut beside: Vec<String> = std::fs::read_dir(&home)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        beside.sort();
        assert_eq!(beside, ["mediarr.db", "mediarr.db.before-restore"], "{when}");
        assert_eq!(std::fs::read_dir(&restore).unwrap().count(), 0, "{when}");
        checked += 1;
    }
    assert_eq!(checked, 5);
}
