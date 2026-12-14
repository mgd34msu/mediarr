//! Connection and migration behavior, on the backend under test.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs and inspect the database with SQL written as text.

use mediarr_db::sea_orm::{ConnectionTrait, DbErr, Statement};
use mediarr_db::sea_orm_migration::prelude::*;
use mediarr_db::sea_orm_migration::schema::*;
use mediarr_db::{Backend, Db, DbConfig, Error, MigrationSet};
use mediarr_testkit::TestDb;

struct CreateWidget;
impl MigrationName for CreateWidget {
    fn name(&self) -> &str {
        "t_0001_create_widget"
    }
}
#[async_trait::async_trait]
impl MigrationTrait for CreateWidget {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(
            Table::create()
                .table("widget")
                .col(big_pk_auto("id"))
                .col(string_uniq("name"))
                .col(timestamp_with_time_zone("created_at"))
                .col(json_binary("data"))
                .col(boolean("enabled"))
                .to_owned(),
        )
        .await
    }
}

struct AddColumn;
impl MigrationName for AddColumn {
    fn name(&self) -> &str {
        "t_0002_widget_size"
    }
}
#[async_trait::async_trait]
impl MigrationTrait for AddColumn {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.alter_table(Table::alter().table("widget").add_column(big_integer("size").default(7)).to_owned())
            .await
    }
}

/// Creates a table, then fails: the table must not survive.
struct FailsHalfway;
impl MigrationName for FailsHalfway {
    fn name(&self) -> &str {
        "t_0003_fails"
    }
}
#[async_trait::async_trait]
impl MigrationTrait for FailsHalfway {
    async fn up(&self, m: &SchemaManager) -> Result<(), DbErr> {
        m.create_table(Table::create().table("leftover").col(big_pk_auto("id")).to_owned()).await?;
        Err(DbErr::Custom("deliberate failure".into()))
    }
}

fn set(list: Vec<Box<dyn MigrationTrait>>) -> MigrationSet {
    MigrationSet::new().extend(list).unwrap()
}

async fn count(db: &Db, table: &str) -> Result<i64, DbErr> {
    let row = db
        .conn()
        .query_one_raw(Statement::from_string(db.db_backend(), format!("SELECT COUNT(*) AS n FROM {table}")))
        .await?
        .expect("count row");
    row.try_get::<i64>("", "n")
}

#[tokio::test]
async fn migrations_apply_once_in_order_and_are_recorded() {
    let db = TestDb::empty().await;
    let ran = db.migrate(set(vec![Box::new(CreateWidget)])).await.unwrap();
    assert_eq!(ran, ["t_0001_create_widget"]);
    assert_eq!(count(&db, "widget").await.unwrap(), 0);

    // A second start with one more migration applies only the new one.
    let ran = db.migrate(set(vec![Box::new(CreateWidget), Box::new(AddColumn)])).await.unwrap();
    assert_eq!(ran, ["t_0002_widget_size"]);
    let ran = db.migrate(set(vec![Box::new(CreateWidget), Box::new(AddColumn)])).await.unwrap();
    assert!(ran.is_empty());
    assert_eq!(db.applied_migrations().await.unwrap(), ["t_0001_create_widget", "t_0002_widget_size"]);

    db.conn()
        .execute_unprepared(
            "INSERT INTO widget (name, created_at, data, enabled) VALUES ('a', '2026-01-02T03:04:05Z', '{}', true)",
        )
        .await
        .unwrap();
    let row = db
        .conn()
        .query_one_raw(Statement::from_string(db.db_backend(), "SELECT size FROM widget"))
        .await
        .unwrap()
        .unwrap();
    assert_eq!(row.try_get::<i64>("", "size").unwrap(), 7);
}

#[tokio::test]
async fn a_failed_migration_leaves_nothing_behind_and_is_not_recorded() {
    let db = TestDb::empty().await;
    let err = db
        .migrate(set(vec![Box::new(CreateWidget), Box::new(FailsHalfway), Box::new(AddColumn)]))
        .await
        .unwrap_err();
    assert!(matches!(&err, Error::Migration { name, .. } if name == "t_0003_fails"), "{err}");
    // The migration before it stays applied; the failed one and those after it do not.
    assert_eq!(db.applied_migrations().await.unwrap(), ["t_0001_create_widget"]);
    assert!(count(&db, "leftover").await.is_err(), "the table created by the failed migration survived");
    assert_eq!(count(&db, "widget").await.unwrap(), 0);
}

#[tokio::test]
async fn a_database_from_a_newer_version_is_refused() {
    let db = TestDb::empty().await;
    db.migrate(set(vec![Box::new(CreateWidget), Box::new(AddColumn)])).await.unwrap();
    let err = db.migrate(set(vec![Box::new(CreateWidget)])).await.unwrap_err();
    assert!(matches!(&err, Error::NewerSchema(name) if name == "t_0002_widget_size"), "{err}");
}

#[tokio::test]
async fn duplicate_migration_names_are_rejected() {
    let err = MigrationSet::new().extend(vec![Box::new(CreateWidget), Box::new(CreateWidget)]).unwrap_err();
    assert!(err.to_string().contains("t_0001_create_widget"));
}

#[tokio::test]
async fn foreign_keys_are_enforced() {
    let db = TestDb::empty().await;
    db.conn().execute_unprepared("CREATE TABLE parent (id BIGINT PRIMARY KEY)").await.unwrap();
    db.conn()
        .execute_unprepared(
            "CREATE TABLE child (id BIGINT PRIMARY KEY, parent_id BIGINT NOT NULL REFERENCES parent(id))",
        )
        .await
        .unwrap();
    assert!(db.conn().execute_unprepared("INSERT INTO child (id, parent_id) VALUES (1, 99)").await.is_err());
}

#[tokio::test]
async fn data_survives_reopening_the_database() {
    let test = TestDb::empty().await;
    test.migrate(set(vec![Box::new(CreateWidget)])).await.unwrap();
    test.conn()
        .execute_unprepared(
            "INSERT INTO widget (name, created_at, data, enabled) VALUES ('kept', '2026-01-02T03:04:05Z', '{}', true)",
        )
        .await
        .unwrap();
    let again = Db::connect(test.config(), &mediarr_testkit::fs()).await.unwrap();
    assert_eq!(count(&again, "widget").await.unwrap(), 1);
    assert_eq!(again.backend(), mediarr_testkit::backend_under_test());
    assert!(!again.server_version().await.unwrap().is_empty());
    again.close().await.unwrap();
}

#[tokio::test]
async fn a_transaction_is_over_whichever_way_the_work_went() {
    const INSERT: &str = "INSERT INTO widget (name, created_at, data, enabled) VALUES ('w', '2026-01-02T03:04:05Z', '{}', true)";
    let test = TestDb::empty().await;
    test.migrate(set(vec![Box::new(CreateWidget)])).await.unwrap();

    // Failed work: nothing of it is kept, and the error is the work's own.
    let err = test
        .write(|txn| async move {
            txn.execute_unprepared(INSERT).await?;
            Err::<(), DbErr>(DbErr::Custom("the work failed".into()))
        })
        .await
        .unwrap_err();
    assert_eq!(err, DbErr::Custom("the work failed".into()));
    assert_eq!(count(test.db(), "widget").await.unwrap(), 0);

    // The transaction is over and holds nothing: the table it used can be changed at once.
    // A transaction left open would keep this waiting on PostgreSQL.
    test.write(|txn| async move {
        let rows = txn
            .query_all_raw(Statement::from_string(txn.get_database_backend(), "SELECT id FROM widget"))
            .await?;
        assert_eq!(rows.len(), 0);
        Err::<(), DbErr>(DbErr::Custom("read, then failed".into()))
    })
    .await
    .unwrap_err();
    tokio::time::timeout(
        std::time::Duration::from_secs(10),
        test.conn().execute_unprepared("ALTER TABLE widget ADD COLUMN note TEXT"),
    )
    .await
    .expect("a transaction that was settled still holds the table")
    .unwrap();

    // Successful work is kept.
    let kept = test
        .write(|txn| async move {
            txn.execute_unprepared(INSERT).await?;
            Ok::<u8, DbErr>(7)
        })
        .await
        .unwrap();
    assert_eq!(kept, 7);
    assert_eq!(count(test.db(), "widget").await.unwrap(), 1);
}

/// Work that keeps the transaction it was given cannot have it ended for it: nothing is
/// saved, and the caller is told.
#[tokio::test]
async fn work_that_keeps_its_transaction_saves_nothing() {
    const INSERT: &str = "INSERT INTO widget (name, created_at, data, enabled) VALUES ('kept', '2026-01-02T03:04:05Z', '{}', true)";
    let test = TestDb::empty().await;
    test.migrate(set(vec![Box::new(CreateWidget)])).await.unwrap();
    let kept = std::sync::Mutex::new(Vec::new());
    let err = test
        .write(|txn| {
            let kept = &kept;
            async move {
                txn.execute_unprepared(INSERT).await?;
                kept.lock().unwrap().push(txn);
                Ok::<(), DbErr>(())
            }
        })
        .await
        .unwrap_err();
    assert!(err.to_string().contains("kept the transaction"), "{err}");
    // Letting go of it rolls it back.
    kept.lock().unwrap().clear();
    assert_eq!(count(test.db(), "widget").await.unwrap(), 0);
}

#[tokio::test]
async fn configuration_errors_are_reported_without_leaking_the_password() {
    let config =
        DbConfig::Postgres { url: "postgres://user:hunter2@db.example:6543/media".into(), schema: None };
    assert_eq!(config.describe(), "postgres:db.example:6543/media");
    assert!(!format!("{config:?}").contains("hunter2"));
    let err =
        Db::connect(&DbConfig::Postgres { url: "mysql://x/y".into(), schema: None }, &mediarr_testkit::fs())
            .await
            .unwrap_err();
    assert!(matches!(err, Error::Config(_)));
    let err = Db::connect(
        &DbConfig::Postgres {
            url: "postgres://u:p@127.0.0.1:1/x".into(),
            schema: Some("bad name; drop".into()),
        },
        &mediarr_testkit::fs(),
    )
    .await
    .unwrap_err();
    assert!(matches!(err, Error::Config(_)));
    assert_eq!(DbConfig::Sqlite { path: "/tmp/x.db".into() }.backend(), Backend::Sqlite);
}

/// Opening a SQLite database creates a file, so it is subject to safe mode like any other write.
/// This holds whichever database the rest of the suite runs on; it opens no database.
#[tokio::test]
async fn safe_mode_keeps_a_sqlite_database_inside_the_data_directory() {
    let dir = mediarr_testkit::scratch();
    let root = std::fs::canonicalize(dir.path()).unwrap();
    let data = root.join("data");
    std::fs::create_dir(&data).unwrap();
    let safe = mediarr_fs::Fs::new(mediarr_fs::FsConfig { safe_mode: true, app_data: data.clone() });

    let outside = root.join("elsewhere.db");
    let err = Db::connect(&DbConfig::Sqlite { path: outside.clone() }, &safe).await.unwrap_err();
    assert!(matches!(&err, Error::Fs(e) if e.is_safe_mode()), "{err}");
    assert!(!outside.exists(), "the refused database file was created");

    std::os::unix::fs::symlink(&root, data.join("out")).unwrap();
    let through_link = data.join("out/linked.db");
    let err = Db::connect(&DbConfig::Sqlite { path: through_link }, &safe).await.unwrap_err();
    assert!(matches!(&err, Error::Fs(e) if e.is_safe_mode()), "{err}");
    assert!(!root.join("linked.db").exists());
}

#[tokio::test]
async fn the_server_reports_the_engine_under_test() {
    let test = TestDb::empty().await;
    let (engine, version) = test.server().await.unwrap();
    assert_eq!(engine, mediarr_testkit::backend_under_test());
    assert!(version.chars().any(|c| c.is_ascii_digit()), "{version}");
}

/// Work that reads and then writes inside a transaction, done by many at once, as happens when
/// a request arrives while background commands run. On SQLite a transaction that starts by
/// reading cannot always be turned into a writing one later: the engine refuses at once, with
/// no waiting, when someone else wrote in between.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn transactions_that_read_then_write_do_not_fail_when_run_together() {
    let test = TestDb::empty().await;
    test.migrate(set(vec![Box::new(CreateWidget)])).await.unwrap();

    let mut workers = Vec::new();
    for worker in 0..8 {
        let db = test.db().clone();
        workers.push(tokio::spawn(async move {
            for round in 0..25 {
                let insert = format!(
                    "INSERT INTO widget (name, created_at, data, enabled) VALUES ('w{worker}-{round}', '2026-01-02T03:04:05Z', '{{}}', true)"
                );
                let insert = &insert;
                db.write(|txn| async move {
                    txn.query_all_raw(Statement::from_string(txn.get_database_backend(), "SELECT id FROM widget")).await?;
                    tokio::task::yield_now().await;
                    txn.execute_unprepared(insert).await?;
                    Ok::<(), DbErr>(())
                })
                .await?;
            }
            Ok::<(), DbErr>(())
        }));
    }
    for worker in workers {
        worker.await.unwrap().unwrap();
    }
    assert_eq!(count(test.db(), "widget").await.unwrap(), 200);
}

/// A rule that work checks before it writes ("never remove the last one") holds when two do it
/// at the same moment. Without a transaction that the engine keeps serial, each sees the
/// other's row still there, both remove their own, and none is left.
#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_rule_checked_before_writing_holds_when_two_write_at_once() {
    let test = TestDb::empty().await;
    test.migrate(set(vec![Box::new(CreateWidget)])).await.unwrap();
    let remove_unless_last = |db: Db, name: String| async move {
        let name = &name;
        db.write(|txn| async move {
            let backend = txn.get_database_backend();
            let rows = txn
                .query_all_raw(Statement::from_string(
                    backend,
                    format!("SELECT id FROM widget WHERE name LIKE '{}-%'", name.split_once('-').unwrap().0),
                ))
                .await?;
            tokio::task::yield_now().await;
            if rows.len() <= 1 {
                return Ok::<bool, DbErr>(false);
            }
            txn.execute_unprepared(&format!("DELETE FROM widget WHERE name = '{name}'")).await?;
            Ok(true)
        })
        .await
    };
    let mut emptied = Vec::new();
    for round in 0..40 {
        for side in ["a", "b"] {
            test.conn()
                .execute_unprepared(&format!(
                    "INSERT INTO widget (name, created_at, data, enabled) VALUES ('r{round}-{side}', '2026-01-02T03:04:05Z', '{{}}', true)"
                ))
                .await
                .unwrap();
        }
        let (a, b) = tokio::join!(
            tokio::spawn(remove_unless_last(test.db().clone(), format!("r{round}-a"))),
            tokio::spawn(remove_unless_last(test.db().clone(), format!("r{round}-b")))
        );
        let (a, b) = (a.unwrap().unwrap(), b.unwrap().unwrap());
        // Exactly one of the two removed its row; the other found it was the last.
        if a == b {
            emptied.push((round, a, b));
        }
    }
    assert!(emptied.is_empty(), "rounds in which the rule did not hold: {emptied:?}");
    assert_eq!(count(test.db(), "widget").await.unwrap(), 40);
}

/// A PostgreSQL server that takes the connection and never answers is given up on within a
/// short time, with a message that says which server and what to check, instead of the pool
/// waiting half a minute and reporting a timeout of its own.
#[tokio::test]
async fn a_postgres_server_that_does_not_answer_is_named_within_seconds() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    // Takes connections and keeps them open without a word.
    let held = std::thread::spawn(move || {
        let mut open = Vec::new();
        for stream in listener.incoming().take(4) {
            open.push(stream);
        }
        std::thread::sleep(std::time::Duration::from_secs(30));
    });
    let config =
        DbConfig::Postgres { url: format!("postgres://mediarr:pw@127.0.0.1:{port}/mediarr"), schema: None };
    let started = std::time::Instant::now();
    let outcome = Db::connect(&config, &mediarr_testkit::fs()).await;
    let waited = started.elapsed();
    match outcome {
        Err(Error::Unreachable(message)) => {
            assert!(
                message.contains(&format!("127.0.0.1:{port}")) && message.contains("did not answer"),
                "{message}"
            );
            assert!(!message.contains("pw@"), "{message}");
        }
        other => panic!("expected the server to be reported as not answering, got {other:?}"),
    }
    assert!(waited < std::time::Duration::from_secs(20), "it took {waited:?}");
    drop(held);
}

/// A schema that does not exist is named as such, with what to do about it, before anything
/// is created; and so is a schema name that is not one.
#[tokio::test]
async fn a_postgres_schema_that_does_not_exist_is_named_as_missing() {
    if mediarr_testkit::backend_under_test() != Backend::Postgres {
        // Without a server there is no schema to look for; the name is still checked first.
        let config = DbConfig::Postgres {
            url: "postgres://mediarr@127.0.0.1:1/mediarr".into(),
            schema: Some("not a name; DROP".into()),
        };
        let outcome = Db::connect(&config, &mediarr_testkit::fs()).await;
        assert!(matches!(&outcome, Err(Error::Config(m)) if m.contains("not a name; DROP")), "{outcome:?}");
        return;
    }
    let db = TestDb::empty().await;
    let DbConfig::Postgres { url, .. } = db.config().clone() else {
        unreachable!("the backend is PostgreSQL")
    };
    let missing = format!("absent_{}", std::process::id());
    let config = DbConfig::Postgres { url, schema: Some(missing.clone()) };
    match Db::connect(&config, &mediarr_testkit::fs()).await {
        Err(Error::Config(message)) => {
            assert!(message.contains(&format!("the schema {missing} does not exist")), "{message}");
            assert!(message.contains("CREATE SCHEMA"), "{message}");
        }
        other => panic!("expected the schema to be reported missing, got {other:?}"),
    }
}
