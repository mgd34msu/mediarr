//! Backups through the API: made, listed, downloaded, uploaded, restored.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests inspect files with std::fs.

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use mediarr_apptest::{App, HOST, Reply, shown};
use mediarr_db::Backend;
use serde_json::{Value, json};

async fn make_backup(app: &App) -> Value {
    let queued = app
        .post("/api/v1/command", json!({ "name": "Backup", "body": { "kind": "manual" } }))
        .await
        .expect(StatusCode::CREATED);
    let done = app
        .until(&format!("/api/v1/command/{}", queued["id"]), |c| {
            c["status"] == "completed" || c["status"] == "failed"
        })
        .await;
    assert_eq!(done["status"], "completed", "{done}");
    let listed = app.get("/api/v1/backup").await.expect(StatusCode::OK);
    listed[0].clone()
}

async fn upload(app: &App, name: &str, bytes: Vec<u8>) -> Reply {
    let request = Request::builder()
        .method(Method::POST)
        .uri(format!("/api/v1/backup?name={name}"))
        .header(header::HOST, HOST)
        .header(header::CONTENT_TYPE, "application/zip")
        .body(Body::from(bytes))
        .unwrap();
    app.send(request).await
}

async fn tag_labels(app: &App) -> Vec<String> {
    let tags = app.get("/api/v1/tag").await.expect(StatusCode::OK);
    tags.as_array().unwrap().iter().map(|t| t["label"].as_str().unwrap().to_string()).collect()
}

#[tokio::test]
async fn a_backup_is_made_listed_inspected_downloaded_and_deleted() {
    let app = App::start().await;
    app.post("/api/v1/tag", json!({ "label": "kept" })).await.expect(StatusCode::CREATED);
    assert_eq!(app.get("/api/v1/backup").await.expect(StatusCode::OK), json!([]));

    let backup = make_backup(&app).await;
    let id = backup["id"].as_i64().unwrap();
    let name = backup["name"].as_str().unwrap();
    assert_eq!(backup["kind"], "manual");
    assert!(name.starts_with("mediarr_backup_v") && name.ends_with(".zip"), "{name}");
    let size = backup["size"].as_u64().unwrap();
    assert!(size > 0);
    assert!(app.dir.path().join("data/backups/manual").join(name).is_file());

    let detail = app.get(&format!("/api/v1/backup/{id}")).await.expect(StatusCode::OK);
    assert_eq!(detail["name"], name);
    assert_eq!(detail["manifest"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(detail["manifest"]["tables"]["tag"], 1);
    let engine = match mediarr_testkit::backend_under_test() {
        Backend::Sqlite => "sqlite",
        Backend::Postgres => "postgres",
    };
    assert_eq!(detail["manifest"]["engine"], engine);

    let file = app.get(&format!("/api/v1/backup/{id}/download")).await;
    assert_eq!(file.status, StatusCode::OK);
    assert_eq!(file.headers["content-type"], "application/zip");
    assert_eq!(file.headers["content-length"], size.to_string().as_str());
    assert_eq!(file.headers["content-disposition"], format!("attachment; filename=\"{name}\"").as_str());
    assert_eq!(file.body.len() as u64, size);
    assert_eq!(file.body, std::fs::read(app.dir.path().join("data/backups/manual").join(name)).unwrap());
    assert_eq!(&file.body[..2], b"PK");

    assert_eq!(app.get("/api/v1/backup/12345").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(app.get("/api/v1/backup/12345/download").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(
        app.post("/api/v1/backup/12345/restore", json!({})).await.error(StatusCode::NOT_FOUND),
        "not_found"
    );
    assert_eq!(app.delete("/api/v1/backup/12345").await.error(StatusCode::NOT_FOUND), "not_found");

    app.delete(&format!("/api/v1/backup/{id}")).await.expect(StatusCode::NO_CONTENT);
    assert_eq!(app.get("/api/v1/backup").await.expect(StatusCode::OK), json!([]));
    assert!(!app.dir.path().join("data/backups/manual").join(name).exists());
    app.stop().await;
}

#[tokio::test]
async fn a_backup_downloaded_from_one_installation_restores_into_another() {
    let first = App::start().await;
    for label in ["anime", "kids"] {
        first.post("/api/v1/tag", json!({ "label": label })).await.expect(StatusCode::CREATED);
    }
    let backup = make_backup(&first).await;
    let archive = first.get(&format!("/api/v1/backup/{}/download", backup["id"])).await.body;
    first.stop().await;

    let second = App::start().await;
    second
        .post("/api/v1/tag", json!({ "label": "replaced-by-the-restore" }))
        .await
        .expect(StatusCode::CREATED);
    let uploaded = upload(&second, "from-the-other-one.zip", archive).await.expect(StatusCode::CREATED);
    assert_eq!(uploaded["name"], "from-the-other-one.zip");
    assert_eq!(uploaded["kind"], "manual");
    // Uploading restores nothing.
    assert_eq!(tag_labels(&second).await, ["replaced-by-the-restore"]);
    assert_eq!(second.get("/api/v1/backup/restore").await.expect(StatusCode::OK), Value::Null);

    let outcome = second
        .post(&format!("/api/v1/backup/{}/restore", uploaded["id"]), json!({}))
        .await
        .expect(StatusCode::OK);
    assert_eq!(outcome["restartRequired"], true);
    assert_eq!(outcome["backup"]["name"], "from-the-other-one.zip");
    match mediarr_testkit::backend_under_test() {
        // The file is swapped at the next start; until then the running data is untouched.
        Backend::Sqlite => {
            assert_eq!(outcome["pending"], true);
            assert_eq!(tag_labels(&second).await, ["replaced-by-the-restore"]);
            let waiting = second.get("/api/v1/backup/restore").await.expect(StatusCode::OK);
            assert_eq!(waiting["backup"], "from-the-other-one.zip");
        }
        Backend::Postgres => assert_eq!(outcome["pending"], false),
    }

    let second = second.restart(mediarr_server::media_modules()).await;
    assert_eq!(tag_labels(&second).await, ["anime", "kids"]);
    assert_eq!(second.get("/api/v1/backup/restore").await.expect(StatusCode::OK), Value::Null);
    // The archive it was restored from is still there.
    assert_eq!(
        second.get("/api/v1/backup").await.expect(StatusCode::OK)[0]["name"],
        "from-the-other-one.zip"
    );
    second.stop().await;
}

#[tokio::test]
async fn a_waiting_restore_can_be_given_up() {
    let app = App::start().await;
    app.post("/api/v1/tag", json!({ "label": "before" })).await.expect(StatusCode::CREATED);
    let backup = make_backup(&app).await;
    app.post("/api/v1/tag", json!({ "label": "after" })).await.expect(StatusCode::CREATED);
    assert_eq!(
        app.delete("/api/v1/backup/restore").await.expect(StatusCode::OK),
        json!({ "cancelled": false })
    );

    if mediarr_testkit::backend_under_test() == Backend::Sqlite {
        app.post(&format!("/api/v1/backup/{}/restore", backup["id"]), json!({})).await.expect(StatusCode::OK);
        assert_eq!(
            app.delete("/api/v1/backup/restore").await.expect(StatusCode::OK),
            json!({ "cancelled": true })
        );
        assert_eq!(app.get("/api/v1/backup/restore").await.expect(StatusCode::OK), Value::Null);
        let app = app.restart(mediarr_server::media_modules()).await;
        assert_eq!(tag_labels(&app).await, ["after", "before"]);
        app.stop().await;
    } else {
        // With PostgreSQL a restore is complete when it returns: there is never one waiting,
        // and until the restart nothing is changed, giving up included.
        app.post(&format!("/api/v1/backup/{}/restore", backup["id"]), json!({})).await.expect(StatusCode::OK);
        assert_eq!(app.get("/api/v1/backup/restore").await.expect(StatusCode::OK), Value::Null);
        assert_eq!(app.delete("/api/v1/backup/restore").await.error(StatusCode::CONFLICT), "conflict");
        let app = app.restart(mediarr_server::media_modules()).await;
        assert_eq!(tag_labels(&app).await, ["before"]);
        app.stop().await;
    }
}

#[tokio::test]
async fn an_upload_that_is_not_a_backup_is_refused_and_kept_nowhere() {
    let app = App::start().await;
    let real = make_backup(&app).await;
    let archive = app.get(&format!("/api/v1/backup/{}/download", real["id"])).await.body;

    let mut cut_short = archive.clone();
    cut_short.truncate(archive.len() / 2);
    for (what, bytes) in [
        ("nothing", Vec::new()),
        ("text", b"this is not a zip archive".to_vec()),
        ("half an archive", cut_short),
    ] {
        assert_eq!(
            upload(&app, "upload.zip", bytes).await.error(StatusCode::BAD_REQUEST),
            "invalid",
            "{what}"
        );
    }

    // A changed byte either gets the archive refused, or sits where it changes nothing that
    // is read: an archive that is accepted says exactly what the original says.
    let original =
        app.get(&format!("/api/v1/backup/{}", real["id"])).await.expect(StatusCode::OK)["manifest"].clone();
    let (mut refused, mut harmless) = (0, 0);
    for position in (0..archive.len()).step_by((archive.len() / 97).max(1)) {
        let mut damaged = archive.clone();
        damaged[position] ^= 0xff;
        let reply = upload(&app, "damaged.zip", damaged).await;
        if reply.status == StatusCode::CREATED {
            let id = reply.json()["id"].as_i64().unwrap();
            let kept = app.get(&format!("/api/v1/backup/{id}")).await.expect(StatusCode::OK);
            assert_eq!(kept["manifest"], original, "byte {position}");
            app.delete(&format!("/api/v1/backup/{id}")).await.expect(StatusCode::NO_CONTENT);
            harmless += 1;
        } else {
            assert_eq!(reply.error(StatusCode::BAD_REQUEST), "invalid", "byte {position}");
            refused += 1;
        }
    }
    assert!(refused > harmless, "{refused} refused, {harmless} accepted unchanged");
    assert_eq!(upload(&app, "upload.zip", archive.clone()).await.status, StatusCode::CREATED);
    // A name that is not a plain file name is not used as one.
    let renamed = upload(&app, "..%2F..%2Foutside.zip", archive).await.expect(StatusCode::CREATED);
    assert!(!renamed["name"].as_str().unwrap().contains(".."), "{renamed}");
    assert!(
        !app.dir.path().join("outside.zip").exists() && !app.dir.path().join("data/outside.zip").exists()
    );

    let listed = app.get("/api/v1/backup").await.expect(StatusCode::OK);
    assert_eq!(listed.as_array().unwrap().len(), 3, "{listed}");
    let kept: Vec<_> = std::fs::read_dir(app.dir.path().join("data/backups/manual"))
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    assert_eq!(kept.len(), 3, "nothing unfinished is left behind: {kept:?}");
    assert!(kept.iter().all(|name| name.ends_with(".zip")), "{kept:?}");
    app.stop().await;
}

#[tokio::test]
async fn the_backup_task_follows_the_backup_settings() {
    let app = App::start().await;
    assert_eq!(
        app.get("/api/v1/settings/backup").await.expect(StatusCode::OK),
        json!({ "folder": "backups", "intervalDays": 7, "retentionDays": 28 })
    );
    assert_eq!(app.get("/api/v1/task/Backup").await.expect(StatusCode::OK)["intervalSecs"], 7 * 86_400);

    app.put(
        "/api/v1/settings/backup",
        json!({ "folder": "backups", "intervalDays": 2, "retentionDays": 28 }),
    )
    .await
    .expect(StatusCode::OK);
    app.until("/api/v1/task/Backup", |t| t["intervalSecs"] == 2 * 86_400).await;
    assert_eq!(
        app.put("/api/v1/settings/backup", json!({ "folder": "", "intervalDays": 2, "retentionDays": 28 }))
            .await
            .error(StatusCode::BAD_REQUEST),
        "invalid"
    );

    // Still in step after a restart.
    let app = app.restart(mediarr_server::media_modules()).await;
    assert_eq!(app.get("/api/v1/task/Backup").await.expect(StatusCode::OK)["intervalSecs"], 2 * 86_400);
    app.stop().await;
}

#[tokio::test]
async fn in_safe_mode_backups_are_made_inside_the_data_directory_and_nowhere_else() {
    let app = App::safe_mode().await;
    let backup = make_backup(&app).await;
    assert!(app.dir.path().join("data/backups/manual").join(backup["name"].as_str().unwrap()).is_file());

    let outside = app.folder("backups-outside");
    app.put(
        "/api/v1/settings/backup",
        json!({ "folder": shown(&outside), "intervalDays": 7, "retentionDays": 28 }),
    )
    .await
    .expect(StatusCode::OK);
    let queued = app
        .post("/api/v1/command", json!({ "name": "Backup", "body": { "kind": "manual" } }))
        .await
        .expect(StatusCode::CREATED);
    let done = app
        .until(&format!("/api/v1/command/{}", queued["id"]), |c| {
            c["status"] == "completed" || c["status"] == "failed"
        })
        .await;
    assert_eq!(done["status"], "failed", "{done}");
    assert!(done["message"].as_str().unwrap().to_lowercase().contains("safe mode"), "{done}");
    assert_eq!(std::fs::read_dir(&outside).unwrap().count(), 0);
    app.stop().await;
}

/// Something that does not pack small: text that looks random, the same every run.
fn noise(seed: u64, length: usize) -> String {
    let mut state = seed | 1;
    let mut text = String::with_capacity(length);
    while text.len() < length {
        state ^= state << 13;
        state ^= state >> 7;
        state ^= state << 17;
        text.push_str(&format!("{state:016x}"));
    }
    text
}

#[tokio::test]
async fn an_archive_far_larger_than_any_json_body_is_uploaded_and_downloaded_whole() {
    let app = App::start().await;
    let shelf = app.folder("films");
    let root = app
        .post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": shown(&shelf) }))
        .await
        .expect(StatusCode::CREATED);
    // About 9.6 MB of text that does not pack small, in overviews of the longest length
    // there is.
    for number in 0..480u64 {
        app.post(
            "/api/v1/title",
            json!({
                "mediaType": "movie",
                "foreignId": format!("tmdb:{number}"),
                "name": format!("Film {number}"),
                // Odd seeds: the generator would make the same text of two seeds that differ
                // only in the lowest bit.
                "overview": noise(2 * number + 1, 20_000),
                "versions": [{ "name": "Standard", "rootFolderId": root["id"] }],
            }),
        )
        .await
        .expect(StatusCode::CREATED);
    }
    let backup = make_backup(&app).await;
    let size = backup["size"].as_u64().unwrap();
    // JSON bodies are read up to 2 MiB; this is several times that.
    assert!(size > 4 * 1024 * 1024, "the archive is only {size} bytes");

    let archive = app.get(&format!("/api/v1/backup/{}/download", backup["id"])).await;
    assert_eq!(archive.status, StatusCode::OK);
    assert_eq!(archive.body.len() as u64, size);
    let again = upload(&app, "large.zip", archive.body.clone()).await.expect(StatusCode::CREATED);
    assert_eq!(again["size"], size);
    let kept = app.get(&format!("/api/v1/backup/{}", again["id"])).await.expect(StatusCode::OK);
    assert_eq!(kept["manifest"]["tables"]["title"], 480);
    assert_eq!(app.get(&format!("/api/v1/backup/{}/download", again["id"])).await.body, archive.body);
    app.stop().await;
}

/// After a restore, a new row gets the id the next one would have had when the backup was
/// made, on both engines: an id handed out before, also one whose row was deleted before
/// the backup, is never handed out a second time.
#[tokio::test]
async fn after_a_restore_ids_continue_where_they_stood_when_the_backup_was_made() {
    let app = App::start().await;
    let mut ids = Vec::new();
    for label in ["one", "two", "three"] {
        ids.push(
            app.post("/api/v1/tag", json!({ "label": label })).await.expect(StatusCode::CREATED)["id"]
                .clone(),
        );
    }
    // The highest goes before the backup is made.
    app.delete(&format!("/api/v1/tag/{}", ids[2])).await.expect(StatusCode::NO_CONTENT);
    let backup = make_backup(&app).await;
    let after =
        app.post("/api/v1/tag", json!({ "label": "after" })).await.expect(StatusCode::CREATED)["id"].clone();
    app.post(&format!("/api/v1/backup/{}/restore", backup["id"]), json!({})).await.expect(StatusCode::OK);
    let app = app.restart(mediarr_server::media_modules()).await;
    assert_eq!(tag_labels(&app).await, ["one", "two"]);
    let next =
        app.post("/api/v1/tag", json!({ "label": "next" })).await.expect(StatusCode::CREATED)["id"].clone();
    assert_eq!(next, after, "the id after the restore is the one that was next when the backup was made");
    assert_ne!(next, ids[2], "the id of the row deleted before the backup came again");
    app.stop().await;
}
