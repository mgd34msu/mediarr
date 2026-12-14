//! Whole-database copies on the backend under test: SQLite file snapshots, and PostgreSQL row
//! export and import. Each test says what it expects of the other engine too.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs and read the database with statements of their own.

use std::collections::BTreeMap;
use std::path::Path;
use std::time::Duration;

use mediarr_db::sea_orm::{ConnectionTrait, DbErr, Statement};
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;
use mediarr_db::{Backend, Contents, Db, DbConfig, Error, Exported, Incoming, MigrationSet};
use mediarr_fs::{Fs, FsConfig};
use mediarr_testkit::{TestDb, backend_under_test};
use tokio::sync::mpsc;

struct Shop;
impl MigrationName for Shop {
    fn name(&self) -> &str {
        "t_0001_shop"
    }
}
#[async_trait::async_trait]
impl MigrationTrait for Shop {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create().table("author").col(big_pk_auto("id")).col(string_uniq("name")).to_owned(),
        )
        .await?;
        m.create_table(
            Table::create()
                .table("book")
                .col(big_pk_auto("id"))
                .col(big_integer("author_id"))
                .col(big_integer_null("sequel_of"))
                .col(string("title"))
                .col(timestamp_with_time_zone_null("published"))
                .col(json_binary("data"))
                .col(boolean("available"))
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_book_author")
                        .from("book", "author_id")
                        .to("author", "id")
                        .on_delete(ForeignKeyAction::Cascade),
                )
                .foreign_key(
                    ForeignKey::create()
                        .name("fk_book_sequel")
                        .from("book", "sequel_of")
                        .to("book", "id")
                        .on_delete(ForeignKeyAction::SetNull),
                )
                .to_owned(),
        )
        .await
    }
}

struct Shelves;
impl MigrationName for Shelves {
    fn name(&self) -> &str {
        "t_0002_shelves"
    }
}
#[async_trait::async_trait]
impl MigrationTrait for Shelves {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(Table::create().table("shelf").col(big_pk_auto("id")).col(string("label")).to_owned())
            .await?;
        m.alter_table(Table::alter().table("book").add_column(big_integer_null("shelf_id")).to_owned()).await
    }
}

/// Tables with the column types PostgreSQL has and SQLite does not, and names that need quoting.
struct Exotic;
impl MigrationName for Exotic {
    fn name(&self) -> &str {
        "t_0003_exotic"
    }
}
#[async_trait::async_trait]
impl MigrationTrait for Exotic {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.get_connection()
            .execute_unprepared(
                r#"CREATE TABLE exotic (
                    id BIGINT GENERATED ALWAYS AS IDENTITY PRIMARY KEY,
                    amount NUMERIC(40, 15),
                    ratio DOUBLE PRECISION,
                    raw BYTEA,
                    day DATE,
                    at TIMESTAMPTZ,
                    wall TIMESTAMP,
                    ident UUID,
                    doc JSONB,
                    loose JSON,
                    words TEXT[],
                    numbers INTEGER[],
                    note TEXT,
                    flag BOOLEAN,
                    doubled NUMERIC GENERATED ALWAYS AS (amount * 2) STORED,
                    span INTERVAL,
                    tiny SMALLINT,
                    addr INET
                );
                CREATE TABLE "odd ""name; --" ("select" INTEGER PRIMARY KEY, "a b" TEXT)"#,
            )
            .await
            .map(drop)
    }
}

fn set(list: Vec<Box<dyn MigrationTrait>>) -> MigrationSet {
    MigrationSet::new().extend(list).unwrap()
}

fn shop() -> MigrationSet {
    set(vec![Box::new(Shop)])
}

async fn exec(db: &Db, sql: &str) {
    db.conn().execute_unprepared(sql).await.unwrap_or_else(|e| panic!("{sql}: {e}"));
}

/// The first column of every row, as text.
async fn texts(db: &Db, sql: &str) -> Vec<String> {
    let rows = db.conn().query_all_raw(Statement::from_string(db.db_backend(), sql)).await.unwrap();
    rows.iter().map(|r| r.try_get_by_index::<String>(0).unwrap()).collect()
}

/// Every row of every table as the database itself renders it, sorted: two databases with the
/// same dump hold the same data, types included.
async fn dump(db: &Db) -> BTreeMap<String, Vec<String>> {
    let mut out = BTreeMap::new();
    for table in db.tables().await.unwrap() {
        let quoted = format!("\"{}\"", table.replace('"', "\"\""));
        let rows = match db.backend() {
            Backend::Postgres => {
                texts(db, &format!("SELECT row_to_json(t)::text FROM {quoted} AS t ORDER BY 1")).await
            }
            Backend::Sqlite => {
                let columns = texts(db, &format!("SELECT name FROM pragma_table_info('{table}')")).await;
                let cells: Vec<String> = columns.iter().map(|c| format!("quote(\"{c}\")")).collect();
                texts(db, &format!("SELECT {} FROM {quoted} ORDER BY 1", cells.join(" || ',' || "))).await
            }
        };
        out.insert(table, rows);
    }
    out
}

/// Foreign keys and sequence positions, which an import takes apart and puts back.
async fn structure(db: &Db) -> Vec<String> {
    let mut out = texts(
        db,
        "SELECT r.relname || ' ' || c.conname || ' ' || pg_get_constraintdef(c.oid) FROM pg_constraint c \
         JOIN pg_class r ON r.oid = c.conrelid JOIN pg_namespace n ON n.oid = r.relnamespace \
         WHERE n.nspname = current_schema() ORDER BY 1",
    )
    .await;
    out.extend(
        texts(
            db,
            "SELECT sequencename || ' at ' || COALESCE(last_value::text, 'unused') FROM pg_sequences \
             WHERE schemaname = current_schema() ORDER BY 1",
        )
        .await,
    );
    out
}

async fn fill_shop(db: &Db) {
    exec(db, "INSERT INTO author (name) VALUES ('Ann'), ('Bo'), ('Cy')").await;
    exec(
        db,
        "INSERT INTO book (author_id, sequel_of, title, published, data, available) VALUES \
         (1, NULL, 'First', '2020-01-02T03:04:05.123456Z', '{\"pages\": 310, \"tags\": [\"a\", \"b\"]}', TRUE), \
         (1, 1, 'Second; it''s \"quoted\"', NULL, '{}', FALSE), \
         (3, NULL, 'Ünïcode\nwith a line break', '1999-12-31T23:59:59Z', 'null', TRUE)",
    )
    .await;
}

async fn export(db: &Db) -> (Result<Contents, Error>, Vec<Exported>) {
    let (tx, mut rx) = mpsc::channel(8);
    tokio::join!(db.postgres_export(tx), async {
        let mut items = Vec::new();
        while let Some(item) = rx.recv().await {
            items.push(item);
        }
        items
    })
}

/// What an export sent, as the steps of an import: the rows of each table, then `Done`.
fn as_incoming(items: &[Exported]) -> Vec<Incoming> {
    let mut out = Vec::new();
    let mut table = String::new();
    for item in items {
        match item {
            Exported::Table(name) => table = name.clone(),
            Exported::Row(json) => match out.last_mut() {
                Some(Incoming::Rows { table: t, rows }) if *t == table && rows.len() < 400 => {
                    rows.push(json.clone())
                }
                _ => out.push(Incoming::Rows { table: table.clone(), rows: vec![json.clone()] }),
            },
        }
    }
    out.push(Incoming::Done);
    out
}

async fn import(
    db: &Db,
    rebuild: Option<MigrationSet>,
    expected: &Contents,
    steps: Vec<Incoming>,
) -> Result<(), Error> {
    let (tx, rx) = mpsc::channel(2);
    let (outcome, ()) = tokio::join!(db.postgres_import(rebuild, expected, rx), async move {
        for step in steps {
            if tx.send(step).await.is_err() {
                break;
            }
        }
    });
    outcome
}

fn wrong_engine(result: Result<impl std::fmt::Debug, Error>, needs: Backend) {
    match result {
        Err(Error::WrongEngine { needs: n, actual, .. }) => {
            assert_eq!((n, actual), (needs, backend_under_test()));
        }
        other => panic!("expected a refusal for the wrong engine, got {other:?}"),
    }
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(dir)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn the_tables_and_contents_of_a_database_are_listed_with_the_migration_record() {
    let db = TestDb::empty().await;
    assert!(db.tables().await.unwrap().is_empty());
    assert_eq!(db.contents().await.unwrap(), Contents::default());
    db.migrate(set(vec![Box::new(Shop), Box::new(Shelves)])).await.unwrap();
    fill_shop(&db).await;
    assert_eq!(db.tables().await.unwrap(), ["author", "book", "schema_migration", "shelf"]);
    let contents = db.contents().await.unwrap();
    assert_eq!(contents.migrations, ["t_0001_shop", "t_0002_shelves"]);
    let counts: Vec<(&str, u64)> = contents.tables.iter().map(|(t, n)| (t.as_str(), *n)).collect();
    assert_eq!(counts, [("author", 3), ("book", 3), ("schema_migration", 2), ("shelf", 0)]);
}

#[tokio::test]
async fn a_sqlite_snapshot_is_a_complete_copy_taken_while_the_database_is_in_use() {
    let db = TestDb::empty().await;
    let dir = mediarr_testkit::scratch();
    let dest = dir.path().join("copy.db");
    let fs = mediarr_testkit::fs();
    if db.backend() != Backend::Sqlite {
        // PostgreSQL has no database file to copy; nothing is written.
        wrong_engine(db.sqlite_snapshot(&dest, &fs).await, Backend::Sqlite);
        assert!(names(dir.path()).is_empty());
        return;
    }
    db.migrate(shop()).await.unwrap();
    fill_shop(&db).await;
    // The rows are still in the write-ahead log, not in the database file itself.
    let source = db.sqlite_path().unwrap().to_path_buf();
    let log = std::fs::metadata(format!("{}-wal", source.display())).unwrap().len();
    assert!(log > 0, "the test needs changes that have not reached the database file yet");
    let before = dump(&db).await;

    db.sqlite_snapshot(&dest, &fs).await.unwrap();
    assert_eq!(names(dir.path()), ["copy.db"], "one file and nothing beside it");

    // Changes after the snapshot are not in it.
    exec(&db, "DELETE FROM book").await;
    exec(&db, "INSERT INTO author (name) VALUES ('Di')").await;
    let contents = db.sqlite_file_contents(&dest, true).await.unwrap();
    assert_eq!(contents.migrations, ["t_0001_shop"]);
    assert_eq!(contents.tables["author"], 3);
    assert_eq!(contents.tables["book"], 3);
    assert_eq!(contents.tables["schema_migration"], 1);
    assert_eq!(names(dir.path()), ["copy.db"], "looking at the file leaves nothing behind");

    let copy = Db::connect(&DbConfig::Sqlite { path: dest.clone() }, &fs).await.unwrap();
    assert_eq!(dump(&copy).await, before);
    // Ids continue after the copied rows, as in the original.
    exec(&copy, "INSERT INTO author (name) VALUES ('Ed')").await;
    assert_eq!(texts(&copy, "SELECT CAST(id AS TEXT) FROM author WHERE name = 'Ed'").await, ["4"]);
    copy.close().await.unwrap();
}

#[tokio::test]
async fn a_sqlite_snapshot_refuses_a_destination_that_exists_or_is_not_absolute() {
    let db = TestDb::empty().await;
    let dir = mediarr_testkit::scratch();
    let fs = mediarr_testkit::fs();
    let taken = dir.path().join("taken.db");
    let empty = dir.path().join("empty.db");
    let link = dir.path().join("link.db");
    std::fs::write(&taken, b"something else").unwrap();
    std::fs::write(&empty, b"").unwrap();
    std::os::unix::fs::symlink(dir.path().join("elsewhere.db"), &link).unwrap();
    if db.backend() != Backend::Sqlite {
        wrong_engine(db.sqlite_snapshot(&taken, &fs).await, Backend::Sqlite);
        assert_eq!(std::fs::read(&taken).unwrap(), b"something else");
        return;
    }
    db.migrate(shop()).await.unwrap();
    for dest in [&taken, &empty, &link] {
        match db.sqlite_snapshot(dest, &fs).await {
            Err(Error::Exists(path)) => assert_eq!(&path, dest),
            other => panic!("{} should have been refused as existing, got {other:?}", dest.display()),
        }
    }
    assert_eq!(std::fs::read(&taken).unwrap(), b"something else");
    assert_eq!(std::fs::read(&empty).unwrap(), b"");
    assert!(!dir.path().join("elsewhere.db").exists(), "nothing was written through the link");
    assert!(matches!(db.sqlite_snapshot(Path::new("relative.db"), &fs).await, Err(Error::Config(_))));
    assert!(matches!(
        db.sqlite_snapshot(Path::new("file:odd.db?mode=memory"), &fs).await,
        Err(Error::Config(_))
    ));
    assert!(!Path::new("relative.db").exists());
    // A destination that cannot be written is an error that leaves nothing behind.
    assert!(db.sqlite_snapshot(&dir.path().join("no-such-folder/x.db"), &fs).await.is_err());
    assert_eq!(names(dir.path()), ["empty.db", "link.db", "taken.db"]);
}

#[tokio::test]
async fn a_sqlite_snapshot_takes_its_destination_literally_whatever_characters_it_contains() {
    let db = TestDb::empty().await;
    let dir = mediarr_testkit::scratch();
    let fs = mediarr_testkit::fs();
    let odd = [
        "it's.db",
        "say \"hi\".db",
        "a'); ATTACH DATABASE 'x' AS y; --.db",
        "100%41 ?mode=ro#frag.db",
        "ünï cödé.db",
    ];
    if db.backend() != Backend::Sqlite {
        for name in odd {
            wrong_engine(db.sqlite_snapshot(&dir.path().join(name), &fs).await, Backend::Sqlite);
        }
        assert!(names(dir.path()).is_empty());
        return;
    }
    db.migrate(shop()).await.unwrap();
    fill_shop(&db).await;
    for name in odd {
        let dest = dir.path().join(name);
        db.sqlite_snapshot(&dest, &fs).await.unwrap();
        assert!(dest.is_file(), "{name} was not created under exactly that name");
        assert_eq!(db.sqlite_file_contents(&dest, true).await.unwrap().tables["book"], 3, "{name}");
    }
    let mut expected: Vec<&str> = odd.to_vec();
    expected.sort_unstable();
    assert_eq!(names(dir.path()), expected, "nothing but the files asked for");
}

#[tokio::test]
async fn a_sqlite_snapshot_nobody_waits_for_any_more_is_removed() {
    let db = TestDb::empty().await;
    let dir = mediarr_testkit::scratch();
    let fs = mediarr_testkit::fs();
    let dest = dir.path().join("copy.db");
    if db.backend() != Backend::Sqlite {
        wrong_engine(db.sqlite_snapshot(&dest, &fs).await, Backend::Sqlite);
        assert!(names(dir.path()).is_empty());
        return;
    }
    db.migrate(shop()).await.unwrap();
    exec(&db, "INSERT INTO author (name) VALUES ('Ann')").await;
    for i in 0..40 {
        let filler = "x".repeat(20_000);
        exec(
            &db,
            &format!(
                "INSERT INTO book (author_id, title, data, available) VALUES (1, '{i} {filler}', '{{}}', 1)"
            ),
        )
        .await;
    }
    for round in 0..5 {
        // The caller goes away as soon as SQLite has started writing the file.
        let mut snapshot = Box::pin(db.sqlite_snapshot(&dest, &fs));
        let appeared = async {
            while !dest.exists() {
                tokio::task::yield_now().await;
            }
        };
        tokio::select! {
            biased;
            () = appeared => {}
            done = &mut snapshot => panic!("round {round}: the snapshot ended before its file was seen: {done:?}"),
        }
        drop(snapshot);
        let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
        while dest.exists() {
            assert!(tokio::time::Instant::now() < deadline, "round {round}: the unwanted snapshot stayed");
            tokio::time::sleep(Duration::from_millis(2)).await;
        }
        assert!(names(dir.path()).is_empty(), "round {round}");
    }
    // The database is none the worse for it, and the same destination can be used again.
    db.sqlite_snapshot(&dest, &fs).await.unwrap();
    assert_eq!(db.sqlite_file_contents(&dest, true).await.unwrap().tables["book"], 40);
    assert_eq!(names(dir.path()), ["copy.db"]);
}

#[tokio::test]
async fn in_safe_mode_a_sqlite_snapshot_outside_the_data_directory_is_refused_unwritten() {
    let db = TestDb::empty().await;
    let dir = mediarr_testkit::scratch();
    let base = dir.path().canonicalize().unwrap();
    std::fs::create_dir_all(base.join("data")).unwrap();
    std::fs::create_dir_all(base.join("outside")).unwrap();
    std::os::unix::fs::symlink(base.join("outside"), base.join("data/way-out")).unwrap();
    let fs = Fs::new(FsConfig { safe_mode: true, app_data: base.join("data") });
    if db.backend() != Backend::Sqlite {
        wrong_engine(db.sqlite_snapshot(&base.join("data/copy.db"), &fs).await, Backend::Sqlite);
        assert_eq!(names(&base.join("data")), ["way-out"]);
        return;
    }
    db.migrate(shop()).await.unwrap();
    for dest in [
        base.join("outside/copy.db"),
        base.join("data/../outside/copy.db"),
        base.join("data/way-out/copy.db"),
    ] {
        match db.sqlite_snapshot(&dest, &fs).await {
            Err(Error::Fs(e)) => assert!(e.is_safe_mode(), "{e}"),
            other => panic!("{} should have been refused by safe mode, got {other:?}", dest.display()),
        }
    }
    assert!(names(&base.join("outside")).is_empty());
    db.sqlite_snapshot(&base.join("data/copy.db"), &fs).await.unwrap();
    assert_eq!(names(&base.join("data")), ["copy.db", "way-out"]);
}

#[tokio::test]
async fn a_file_that_is_not_a_sound_sqlite_database_is_reported_as_damaged() {
    let db = TestDb::empty().await;
    let dir = mediarr_testkit::scratch();
    let fs = mediarr_testkit::fs();
    let good = dir.path().join("good.db");
    if db.backend() != Backend::Sqlite {
        // Database files are a SQLite matter: on PostgreSQL none is made and none is opened,
        // whatever it holds.
        wrong_engine(db.sqlite_snapshot(&good, &fs).await, Backend::Sqlite);
        std::fs::write(&good, b"SQLite format 3\0 and then nothing that makes sense").unwrap();
        wrong_engine(db.sqlite_file_contents(&good, true).await, Backend::Sqlite);
        wrong_engine(db.sqlite_file_contents(&dir.path().join("missing.db"), false).await, Backend::Sqlite);
        assert_eq!(names(dir.path()), ["good.db"]);
        return;
    }
    db.migrate(shop()).await.unwrap();
    exec(&db, "INSERT INTO author (name) VALUES ('Ann')").await;
    for i in 0..300 {
        exec(
            &db,
            &format!(
                "INSERT INTO book (author_id, title, data, available) VALUES (1, 'Book {i} {}', '{{}}', 1)",
                "x".repeat(400)
            ),
        )
        .await;
    }
    db.sqlite_snapshot(&good, &fs).await.unwrap();
    assert_eq!(db.sqlite_file_contents(&good, true).await.unwrap().tables["book"], 300);

    let bytes = std::fs::read(&good).unwrap();
    assert!(bytes.len() > 100_000);
    let cases: Vec<(&str, Vec<u8>)> = vec![
        ("text.db", b"this is not a database at all, just some text".to_vec()),
        ("empty.db", Vec::new()),
        ("half.db", bytes[..bytes.len() / 2].to_vec()),
        ("header-only.db", bytes[..100].to_vec()),
        ("scrambled.db", {
            let mut scrambled = bytes.clone();
            for byte in &mut scrambled[8192..bytes.len() - 8192] {
                *byte = byte.wrapping_mul(31).wrapping_add(7);
            }
            scrambled
        }),
    ];
    for (name, content) in cases {
        let path = dir.path().join(name);
        std::fs::write(&path, &content).unwrap();
        match db.sqlite_file_contents(&path, true).await {
            Err(Error::Damaged { path: reported, reason }) => {
                assert_eq!(reported, path);
                assert!(!reason.is_empty());
            }
            // An empty file is an empty database to SQLite: sound, and holding nothing.
            Ok(contents) if content.is_empty() => assert_eq!(contents, Contents::default()),
            other => panic!("{name} should have been reported as damaged, got {other:?}"),
        }
        assert_eq!(std::fs::read(&path).unwrap(), content, "{name} was changed by looking at it");
    }
    match db.sqlite_file_contents(&dir.path().join("missing.db"), true).await {
        Err(Error::Damaged { .. }) => {}
        other => panic!("a missing file should be reported as unusable, got {other:?}"),
    }
    assert!(!dir.path().join("missing.db").exists(), "looking for a file must not create it");
    let mut expected = vec!["empty.db", "good.db", "half.db", "header-only.db", "scrambled.db", "text.db"];
    expected.sort_unstable();
    assert_eq!(names(dir.path()), expected, "no side files were created");
}

#[tokio::test]
async fn exported_rows_load_back_to_exactly_the_same_data_and_new_ids_follow_the_old() {
    let db = TestDb::empty().await;
    if db.backend() != Backend::Postgres {
        // SQLite is copied as a file; the row transfer is refused there.
        wrong_engine(export(&db).await.0, Backend::Postgres);
        let (_tx, rx) = mpsc::channel(1);
        wrong_engine(db.postgres_import(None, &Contents::default(), rx).await, Backend::Postgres);
        return;
    }
    db.migrate(set(vec![Box::new(Shop), Box::new(Exotic)])).await.unwrap();
    fill_shop(&db).await;
    exec(
        &db,
        r#"INSERT INTO exotic (amount, ratio, raw, day, at, wall, ident, doc, loose, words, numbers, note, flag, span, tiny, addr) VALUES
           (1234567890123456789012345.123456789012345, 0.1, '\x00ff10', '2024-02-29', '2026-12-13T10:20:30.123456+02:00',
            '2026-12-13 10:20:30.5', 'a0eebc99-9c0b-4ef8-bb6d-6bb9bd380a11', '{"b": [1, 2.50, null, {"c": "d"}], "a": "x\ny"}',
            E'{\n  "kept":   "as written",\n  "n": [1,\n 2]\n}', ARRAY['one', 'two "quoted"', NULL, 'with,comma'], ARRAY[1, -2, 3],
            E'line one\nline two\ttab \\ backslash ''quote'' "double" ünïcode 🎬', TRUE, '1 day 02:03:04', -3, '192.168.1.10/24'),
           (NULL, 'NaN', NULL, NULL, 'infinity', NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL, NULL),
           (0, '-Infinity', NULL, NULL, NULL, NULL, NULL, 'null', 'null', NULL, NULL, NULL, NULL, NULL, NULL, NULL),
           (-0.000000000000001, 1.7976931348623157e308, '\x', '0001-01-01', '1970-01-01T00:00:00Z', '-infinity', NULL,
            '[]', '"just text"', '{}', '{}', '', FALSE, '-1 mon', 32767, '::1')"#,
    )
    .await;
    exec(&db, r#"INSERT INTO "odd ""name; --" ("select", "a b") VALUES (1, 'x'), (2, NULL)"#).await;
    // More rows than are fetched at a time.
    exec(&db, "INSERT INTO author (name) SELECT 'Writer ' || n FROM generate_series(1, 1300) AS n").await;
    let before = dump(&db).await;
    let structure_before = structure(&db).await;

    let (contents, items) = export(&db).await;
    let contents = contents.unwrap();
    assert_eq!(contents.migrations, ["t_0001_shop", "t_0003_exotic"]);
    let counts: Vec<(&str, u64)> = contents.tables.iter().map(|(t, n)| (t.as_str(), *n)).collect();
    assert_eq!(
        counts,
        [("author", 1303), ("book", 3), ("exotic", 4), ("odd \"name; --", 2), ("schema_migration", 2)]
    );
    let tables: Vec<&str> = items
        .iter()
        .filter_map(|i| if let Exported::Table(t) = i { Some(t.as_str()) } else { None })
        .collect();
    assert_eq!(tables, ["author", "book", "exotic", "odd \"name; --", "schema_migration"]);
    for item in &items {
        if let Exported::Row(json) = item {
            assert!(!json.contains('\n') && !json.contains('\r'), "a row spans lines: {json}");
            assert!(json.starts_with('{') && json.ends_with('}'));
        }
    }

    // Everything is changed and deleted; ids move on.
    exec(&db, "DELETE FROM author WHERE id > 2").await;
    exec(&db, "UPDATE book SET title = 'changed', available = NOT available, data = '[1]'").await;
    exec(&db, "DELETE FROM exotic").await;
    exec(&db, "INSERT INTO exotic (note) VALUES ('new'), ('newer')").await;
    exec(&db, r#"DELETE FROM "odd ""name; --""#).await;
    exec(&db, "INSERT INTO author (name) VALUES ('Later')").await;
    assert_ne!(dump(&db).await, before);

    import(&db, None, &contents, as_incoming(&items)).await.unwrap();
    // Everything is as it was, except that the text of the `json` column lost its line breaks.
    let mut expected = before.clone();
    for row in expected.get_mut("exotic").unwrap() {
        *row = row.replace('\n', "");
    }
    assert_ne!(expected, before, "the test needs a json value that spans lines");
    assert_eq!(dump(&db).await, expected);
    // Spot checks in PostgreSQL's own words, so that the comparison above is not all there is.
    assert_eq!(
        texts(&db, "SELECT amount::text || ' ' || doubled::text || ' ' || encode(raw, 'hex') || ' ' || (at AT TIME ZONE 'UTC')::text || ' ' || words[2] || ' ' || (doc->'b'->>1) FROM exotic WHERE id = 1").await,
        ["1234567890123456789012345.123456789012345 2469135780246913578024690.246913578024690 00ff10 2026-12-13 08:20:30.123456 two \"quoted\" 2.50"]
    );
    assert_eq!(
        texts(
            &db,
            "SELECT ratio::text || ' ' || at::text || ' ' || (amount IS NULL)::text FROM exotic WHERE id = 2"
        )
        .await,
        ["NaN infinity true"]
    );
    // A JSON value that is `null` and a column that holds nothing stay two different things.
    assert_eq!(
        texts(&db, "SELECT id::text || ' ' || COALESCE(doc::text, 'nothing') || ' ' || COALESCE(loose::text, 'nothing') FROM exotic WHERE id IN (2, 3) ORDER BY id").await,
        ["2 nothing nothing", "3 null null"]
    );
    assert_eq!(texts(&db, "SELECT data::text FROM book WHERE id = 3").await, ["null"]);
    assert_eq!(
        texts(&db, "SELECT loose::text FROM exotic WHERE id = 1").await,
        ["{  \"kept\":   \"as written\",  \"n\": [1, 2]}"],
        "a json column keeps its text, without the line breaks"
    );

    // Foreign keys are back, and they work.
    assert_eq!(
        structure(&db).await.iter().filter(|l| l.contains("FOREIGN KEY")).collect::<Vec<_>>(),
        structure_before.iter().filter(|l| l.contains("FOREIGN KEY")).collect::<Vec<_>>()
    );
    // New rows get the id after the largest restored one, for serial and identity columns.
    exec(&db, "INSERT INTO author (name) VALUES ('Newest')").await;
    exec(&db, "INSERT INTO book (author_id, title, data, available) VALUES (1, 'Third', '{}', TRUE)").await;
    exec(&db, "INSERT INTO exotic (note) VALUES ('fresh')").await;
    assert_eq!(texts(&db, "SELECT id::text FROM author WHERE name = 'Newest'").await, ["1304"]);
    assert_eq!(texts(&db, "SELECT id::text FROM book WHERE title = 'Third'").await, ["4"]);
    assert_eq!(texts(&db, "SELECT id::text FROM exotic WHERE note = 'fresh'").await, ["5"]);
    let orphan = db
        .conn()
        .execute_unprepared(
            "INSERT INTO book (author_id, title, data, available) VALUES (999999, 'x', '{}', TRUE)",
        )
        .await;
    assert!(orphan.is_err(), "the foreign key from book to author is enforced again");
}

#[tokio::test]
async fn a_column_whose_values_cannot_be_copied_exactly_is_refused_by_name() {
    let db = TestDb::empty().await;
    if db.backend() != Backend::Postgres {
        wrong_engine(export(&db).await.0, Backend::Postgres);
        return;
    }
    db.migrate(shop()).await.unwrap();
    fill_shop(&db).await;
    let (contents, items) = export(&db).await;
    let contents = contents.unwrap();
    let before = dump(&db).await;

    for (column, definition) in [("pieces", "JSONB[]"), ("strict", "settings_doc")] {
        exec(&db, "CREATE DOMAIN settings_doc AS JSONB CHECK (jsonb_typeof(VALUE) = 'object')").await;
        exec(&db, &format!("ALTER TABLE author ADD COLUMN {column} {definition}")).await;
        let (outcome, _) = export(&db).await;
        match outcome {
            Err(Error::Unsupported(what)) => {
                assert!(what.contains(column) && what.contains("author"), "{what}")
            }
            other => panic!("the column {column} should have been refused, got {other:?}"),
        }
        let refused = import(&db, None, &contents, as_incoming(&items)).await;
        assert!(matches!(refused, Err(Error::Unsupported(_))), "{refused:?}");
        exec(&db, &format!("ALTER TABLE author DROP COLUMN {column}")).await;
        exec(&db, "DROP DOMAIN settings_doc").await;
        assert_eq!(dump(&db).await, before);
    }
    // A dropped column no longer counts.
    assert!(export(&db).await.0.is_ok());
}

#[tokio::test]
async fn rows_load_into_a_fresh_database_whose_sequences_have_never_run() {
    let source = TestDb::empty().await;
    let target = TestDb::empty().await;
    if source.backend() != Backend::Postgres {
        wrong_engine(export(&source).await.0, Backend::Postgres);
        return;
    }
    for db in [&source, &target] {
        db.migrate(set(vec![Box::new(Shop), Box::new(Shelves)])).await.unwrap();
    }
    fill_shop(&source).await;
    exec(&source, "DELETE FROM author WHERE name = 'Bo'").await;
    let (contents, items) = export(&source).await;
    let contents = contents.unwrap();

    import(&target, None, &contents, as_incoming(&items)).await.unwrap();
    assert_eq!(dump(&target).await, dump(&source).await);
    // Without the sequences being moved, these would collide with the loaded ids 1 to 3.
    exec(&target, "INSERT INTO author (name) VALUES ('New')").await;
    exec(&target, "INSERT INTO book (author_id, title, data, available) VALUES (1, 'New', '{}', TRUE)").await;
    exec(&target, "INSERT INTO shelf (label) VALUES ('first shelf')").await;
    assert_eq!(texts(&target, "SELECT id::text FROM author WHERE name = 'New'").await, ["4"]);
    assert_eq!(texts(&target, "SELECT id::text FROM book WHERE title = 'New'").await, ["4"]);
    assert_eq!(
        texts(&target, "SELECT id::text FROM shelf").await,
        ["1"],
        "an empty table starts at the start"
    );
}

/// An id handed out before the copy was made is not handed out again after it is loaded, also
/// when its row had been deleted before the copy: the copy carries where each sequence stood.
#[tokio::test]
async fn ids_of_rows_deleted_before_the_copy_are_not_handed_out_again() {
    let source = TestDb::empty().await;
    let target = TestDb::empty().await;
    if source.backend() != Backend::Postgres {
        wrong_engine(export(&source).await.0, Backend::Postgres);
        return;
    }
    for db in [&source, &target] {
        db.migrate(set(vec![Box::new(Shop), Box::new(Shelves)])).await.unwrap();
    }
    fill_shop(&source).await;
    // The last author and the last two shelves go: the largest ids left are below the ones
    // the sequences handed out.
    exec(&source, "DELETE FROM author WHERE name = 'Cy'").await;
    exec(&source, "INSERT INTO shelf (label) VALUES ('a'), ('b'), ('c')").await;
    exec(&source, "DELETE FROM shelf WHERE label <> 'a'").await;
    let (contents, items) = export(&source).await;
    let contents = contents.unwrap();
    // The copy is loaded into a database whose sequences never ran, and back into the source,
    // whose sequences moved on after the copy.
    exec(&source, "INSERT INTO author (name) VALUES ('After the copy')").await;
    for db in [&target, &source] {
        import(db, None, &contents, as_incoming(&items)).await.unwrap();
        exec(db, "INSERT INTO author (name) VALUES ('Next')").await;
        exec(db, "INSERT INTO shelf (label) VALUES ('next')").await;
        assert_eq!(texts(db, "SELECT id::text FROM author WHERE name = 'Next'").await, ["4"]);
        assert_eq!(texts(db, "SELECT id::text FROM shelf WHERE label = 'next'").await, ["4"]);
    }
}

/// A table in the schema that Mediarr did not make is not Mediarr's to copy or replace: an
/// export leaves it out, and neither kind of restore drops it, changes it or refuses
/// because of it, even when it points at one of Mediarr's tables.
#[tokio::test]
async fn a_restore_leaves_tables_it_did_not_make_alone() {
    let db = TestDb::empty().await;
    if db.backend() != Backend::Postgres {
        wrong_engine(export(&db).await.0, Backend::Postgres);
        return;
    }
    db.migrate(shop()).await.unwrap();
    fill_shop(&db).await;
    exec(
        &db,
        "CREATE TABLE stranger (id INTEGER PRIMARY KEY, author_id BIGINT REFERENCES author (id), note TEXT)",
    )
    .await;
    exec(&db, "INSERT INTO stranger VALUES (1, 1, 'kept'), (2, NULL, 'also kept')").await;
    let stranger = || async { texts(&db, "SELECT id::text || ' ' || note FROM stranger ORDER BY id").await };
    let before = stranger().await;

    let (contents, items) = export(&db).await;
    let contents = contents.unwrap();
    assert!(!contents.tables.contains_key("stranger"), "{:?}", contents.tables);
    assert!(
        !items.iter().any(|i| matches!(i, Exported::Table(t) if t == "stranger")),
        "the export holds a table that is not Mediarr's"
    );

    // Restoring the same version, and restoring by making the schema again.
    exec(&db, "INSERT INTO author (name) VALUES ('Later')").await;
    import(&db, None, &contents, as_incoming(&items)).await.unwrap();
    assert_eq!(stranger().await, before);
    import(&db, Some(shop()), &contents, as_incoming(&items)).await.unwrap();
    assert_eq!(stranger().await, before);
    assert_eq!(texts(&db, "SELECT name FROM author ORDER BY id").await, ["Ann", "Bo", "Cy"]);
    // Its reference to Mediarr's table is there and enforced.
    let dangling = db.conn().execute_unprepared("INSERT INTO stranger VALUES (3, 999999, 'x')").await;
    assert!(dangling.is_err(), "the stranger's foreign key is enforced again");
}

#[tokio::test]
async fn an_export_shows_one_moment_whatever_is_written_meanwhile() {
    let db = TestDb::empty().await;
    if db.backend() != Backend::Postgres {
        wrong_engine(export(&db).await.0, Backend::Postgres);
        return;
    }
    db.migrate(shop()).await.unwrap();
    fill_shop(&db).await;
    // The export can send one step and then has to wait for the test to take it.
    let (tx, mut rx) = mpsc::channel(1);
    let writer = db.db().clone();
    let (contents, items) = tokio::join!(db.postgres_export(tx), async move {
        let mut items = Vec::new();
        while let Some(item) = rx.recv().await {
            if item == Exported::Table("author".into()) {
                // The export has started and is at its first table; `book` comes later.
                exec(&writer, "INSERT INTO author (name) VALUES ('Late')").await;
                exec(
                    &writer,
                    "INSERT INTO book (author_id, title, data, available) VALUES (1, 'Late', '{}', TRUE)",
                )
                .await;
                exec(&writer, "DELETE FROM book WHERE title = 'First'").await;
            }
            items.push(item);
        }
        items
    });
    let contents = contents.unwrap();
    assert_eq!((contents.tables["author"], contents.tables["book"]), (3, 3));
    let rows: Vec<&String> =
        items.iter().filter_map(|i| if let Exported::Row(r) = i { Some(r) } else { None }).collect();
    assert!(rows.iter().any(|r| r.contains("\"First\"")), "the row deleted meanwhile is still exported");
    assert!(!rows.iter().any(|r| r.contains("Late")), "rows added meanwhile are not exported");
    // The writes themselves happened.
    assert_eq!(texts(&db, "SELECT count(*)::text FROM book WHERE title = 'Late'").await, ["1"]);
}

#[tokio::test]
async fn an_export_stops_when_nobody_takes_the_rows() {
    let db = TestDb::empty().await;
    if db.backend() != Backend::Postgres {
        wrong_engine(export(&db).await.0, Backend::Postgres);
        return;
    }
    db.migrate(shop()).await.unwrap();
    fill_shop(&db).await;
    let (tx, mut rx) = mpsc::channel(1);
    let (outcome, ()) = tokio::join!(db.postgres_export(tx), async move {
        rx.recv().await.unwrap();
        drop(rx);
    });
    assert!(matches!(outcome, Err(Error::Abandoned)), "{outcome:?}");
    // The connection it used is free again: the schema can be changed, which an open
    // transaction would block.
    exec(&db, "ALTER TABLE author ADD COLUMN born INTEGER").await;
}

#[tokio::test]
async fn a_failed_import_leaves_the_database_exactly_as_it_was() {
    let db = TestDb::empty().await;
    if db.backend() != Backend::Postgres {
        let (_tx, rx) = mpsc::channel(1);
        wrong_engine(db.postgres_import(None, &Contents::default(), rx).await, Backend::Postgres);
        return;
    }
    db.migrate(shop()).await.unwrap();
    fill_shop(&db).await;
    let (contents, items) = export(&db).await;
    let contents = contents.unwrap();
    // The database moves on after the export: this is the state every failure must keep.
    exec(&db, "INSERT INTO author (name) VALUES ('Di'), ('Ed')").await;
    exec(&db, "DELETE FROM author WHERE name = 'Di'").await;
    exec(&db, "UPDATE book SET title = 'current' WHERE id = 1").await;
    let before = dump(&db).await;
    let structure_before = structure(&db).await;
    let good = as_incoming(&items);
    let rows = |table: &str, json: &str| Incoming::Rows { table: table.into(), rows: vec![json.into()] };
    let with = |extra: Incoming| {
        let mut steps = good.clone();
        steps.insert(steps.len() - 1, extra);
        steps
    };
    let counted = |table: &str, n: u64| {
        let mut expected = contents.clone();
        expected.tables.insert(table.into(), n);
        expected
    };

    type Check = fn(&Error) -> bool;
    let cases: Vec<(&str, Contents, Vec<Incoming>, Check)> = vec![
        (
            "a table the database does not have",
            contents.clone(),
            with(rows("customer", r#"{"id": 1}"#)),
            |e| matches!(e, Error::UnknownTable(t) if t == "customer"),
        ),
        (
            "a table name that tries to be more than a name",
            contents.clone(),
            with(rows("author; DROP TABLE book; --", r#"{"id": 9, "name": "x"}"#)),
            |e| matches!(e, Error::UnknownTable(_)),
        ),
        (
            "a table announced that the database does not have",
            counted("customer", 0),
            good.clone(),
            |e| matches!(e, Error::UnknownTable(t) if t == "customer"),
        ),
        (
            "a row that points at a row that is not there",
            counted("book", 4),
            with(rows(
                "book",
                r#"{"id": 50, "author_id": 77, "sequel_of": null, "title": "orphan", "published": null, "data": {}, "available": true}"#,
            )),
            |e| matches!(e, Error::Db(_)),
        ),
        (
            "a row with a missing value",
            counted("author", 4),
            with(rows("author", r#"{"id": 60, "name": null}"#)),
            |e| matches!(e, Error::Db(_)),
        ),
        (
            "a row that repeats a key",
            counted("author", 4),
            with(rows("author", r#"{"id": 1, "name": "again"}"#)),
            |e| matches!(e, Error::Db(_)),
        ),
        ("a row that is not a row", counted("author", 4), with(rows("author", r#"{"id": "#)), |e| {
            matches!(e, Error::Db(_))
        }),
        (
            "fewer rows than announced",
            counted("author", 4),
            good.clone(),
            |e| matches!(e, Error::Mismatch(m) if m.contains("author")),
        ),
        (
            "more rows than announced",
            contents.clone(),
            with(rows("author", r#"{"id": 70, "name": "extra"}"#)),
            |e| matches!(e, Error::Mismatch(m) if m.contains("author")),
        ),
        (
            "no rows for a table that exists",
            Contents {
                tables: contents
                    .tables
                    .iter()
                    .filter(|(t, _)| *t != "book")
                    .map(|(t, n)| (t.clone(), *n))
                    .collect(),
                ..contents.clone()
            },
            good.clone(),
            |e| matches!(e, Error::Mismatch(m) if m.contains("book")),
        ),
        (
            "other migrations than announced",
            Contents {
                migrations: vec!["t_0001_shop".into(), "t_0009_from_the_future".into()],
                ..contents.clone()
            },
            good.clone(),
            |e| matches!(e, Error::Mismatch(m) if m.contains("migrations")),
        ),
        ("a sender that stops halfway", contents.clone(), good[..good.len() - 1].to_vec(), |e| {
            matches!(e, Error::Abandoned)
        }),
    ];
    for (what, expected, steps, is_expected) in cases {
        let error = import(&db, None, &expected, steps).await.expect_err(what);
        assert!(is_expected(&error), "{what}: unexpected error {error:?}");
        assert_eq!(dump(&db).await, before, "{what}: the data changed");
        assert_eq!(structure(&db).await, structure_before, "{what}: constraints or sequences changed");
    }
    // The connection is usable and ids go on where they were: Ed was 5.
    exec(&db, "INSERT INTO author (name) VALUES ('Fay')").await;
    assert_eq!(texts(&db, "SELECT id::text FROM author WHERE name = 'Fay'").await, ["6"]);
    // And after all those refusals the same rows still load when nothing is wrong with them.
    exec(&db, "DELETE FROM author WHERE name = 'Fay'").await;
    import(&db, None, &contents, good).await.unwrap();
    assert_eq!(texts(&db, "SELECT name FROM author ORDER BY id").await, ["Ann", "Bo", "Cy"]);
}

#[tokio::test]
async fn rows_of_an_older_schema_load_after_the_schema_is_made_again_as_it_was() {
    let old = TestDb::empty().await;
    let current = TestDb::empty().await;
    if old.backend() != Backend::Postgres {
        let (_tx, rx) = mpsc::channel(1);
        wrong_engine(old.postgres_import(Some(shop()), &Contents::default(), rx).await, Backend::Postgres);
        return;
    }
    old.migrate(shop()).await.unwrap();
    fill_shop(&old).await;
    let (contents, items) = export(&old).await;
    let contents = contents.unwrap();
    let old_dump = dump(&old).await;

    let all = || set(vec![Box::new(Shop), Box::new(Shelves)]);
    current.migrate(all()).await.unwrap();
    exec(&current, "INSERT INTO shelf (label) VALUES ('A')").await;
    exec(&current, "INSERT INTO author (name) VALUES ('Someone else')").await;

    // Without making the schema again the old rows do not fit: nothing changes.
    let before = dump(&current).await;
    let refused = import(&current, None, &contents, as_incoming(&items)).await.unwrap_err();
    assert!(matches!(&refused, Error::Mismatch(m) if m.contains("shelf")), "{refused:?}");
    assert_eq!(dump(&current).await, before);

    // A rebuild that then fails changes nothing either, although it had dropped every table.
    let mut broken = as_incoming(&items);
    broken.insert(
        0,
        Incoming::Rows { table: "author".into(), rows: vec![r#"{"id": 1, "name": null}"#.into()] },
    );
    assert!(import(&current, Some(all().only(&contents.migrations)), &contents, broken).await.is_err());
    assert_eq!(dump(&current).await, before);
    assert_eq!(current.applied_migrations().await.unwrap(), ["t_0001_shop", "t_0002_shelves"]);

    import(&current, Some(all().only(&contents.migrations)), &contents, as_incoming(&items)).await.unwrap();
    assert_eq!(current.tables().await.unwrap(), ["author", "book", "schema_migration"]);
    assert_eq!(dump(&current).await, old_dump, "the old data, record of migrations included");
    // The next start brings the schema forward again, over the restored rows.
    assert_eq!(current.migrate(all()).await.unwrap(), ["t_0002_shelves"]);
    assert_eq!(texts(&current, "SELECT title FROM book WHERE shelf_id IS NULL ORDER BY id").await.len(), 3);
    exec(&current, "INSERT INTO author (name) VALUES ('After')").await;
    assert_eq!(texts(&current, "SELECT id::text FROM author WHERE name = 'After'").await, ["4"]);
}

#[tokio::test]
async fn a_set_of_migrations_can_be_narrowed_to_the_named_ones_in_its_own_order() {
    let all = || set(vec![Box::new(Shop), Box::new(Shelves), Box::new(Exotic)]);
    let only =
        |names: &[&str]| all().only(&names.iter().map(|n| String::from(*n)).collect::<Vec<_>>()).names();
    assert_eq!(only(&["t_0003_exotic", "t_0001_shop"]), ["t_0001_shop", "t_0003_exotic"]);
    assert_eq!(only(&["t_0002_shelves", "unknown"]), ["t_0002_shelves"]);
    assert!(only(&[]).is_empty());
    assert_eq!(all().names().len(), 3);
}
