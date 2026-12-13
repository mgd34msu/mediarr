//! A fourth media type, plugged into the application as shipped, without the core knowing.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests read the source tree and build fixtures with std::fs.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::StatusCode;
use mediarr_apptest::{App, shown};
use mediarr_core::media::MediaModule;
use mediarr_testtype::{Audiobooks, Check};
use serde_json::{Value, json};

fn with_audiobooks() -> Vec<Arc<dyn MediaModule>> {
    let mut modules = mediarr_server::media_modules();
    modules.push(Arc::new(Audiobooks));
    modules
}

fn names(list: &Value, key: &str) -> Vec<String> {
    list.as_array().unwrap().iter().map(|e| e[key].as_str().unwrap().to_string()).collect()
}

/// The folder audiobooks are kept in, registered once per application.
async fn shelf(app: &App) -> i64 {
    let folder = app.folder("audiobooks");
    let listed = app.get("/api/v1/rootfolder").await.expect(StatusCode::OK);
    if let Some(found) = listed.as_array().unwrap().iter().find(|f| f["mediaType"] == "audiobook") {
        return found["id"].as_i64().unwrap();
    }
    app.post("/api/v1/rootfolder", json!({ "mediaType": "audiobook", "path": shown(&folder) }))
        .await
        .expect(StatusCode::CREATED)["id"]
        .as_i64()
        .unwrap()
}

async fn add_book(app: &App, name: &str, chapters: usize) -> i64 {
    let root = shelf(app).await;
    let items: Vec<Value> = (1..=chapters)
        .map(|n| json!({ "kind": "chapter", "number": n, "name": format!("Chapter {n}") }))
        .collect();
    let new = json!({
        "mediaType": "audiobook",
        "foreignId": format!("isbn:{name}"),
        "name": name,
        "versions": [{ "name": "Unabridged", "rootFolderId": root }],
        "items": items,
    });
    app.post("/api/v1/title", new).await.expect(StatusCode::CREATED)["id"].as_i64().unwrap()
}

async fn run(app: &App, command: &str) -> Value {
    let queued = app.post("/api/v1/command", json!({ "name": command })).await.expect(StatusCode::CREATED);
    let done = app
        .until(&format!("/api/v1/command/{}", queued["id"]), |c| {
            c["status"] == "completed" || c["status"] == "failed"
        })
        .await;
    assert_eq!(done["status"], "completed", "{done}");
    done
}

#[tokio::test]
async fn the_fourth_media_type_is_served_like_the_three_that_ship() {
    let app = App::with(|_| {}, with_audiobooks()).await;

    let types = app.get("/api/v1/mediatype").await.expect(StatusCode::OK);
    assert_eq!(names(&types, "id"), ["movie", "series", "artist", "audiobook"]);
    let described = &types[3];
    assert_eq!(described["area"], "audiobooks");
    assert_eq!(described["plural"], "Audiobooks");
    assert_eq!(described["icon"], "headphones");
    assert_eq!(
        described["itemKinds"],
        json!([{
            "id": "chapter",
            "label": "Chapter",
            "plural": "Chapters",
            "numbered": true,
            "exclusive": false,
            "fields": [{
                "key": "minutes",
                "label": "Minutes",
                "kind": "integer",
                "inList": true,
                "inDetail": true,
                "sortable": true
            }]
        }])
    );

    // Titles, items, versions, tags, root folders and counts: the core's own, unchanged.
    let root = shelf(&app).await;
    assert_eq!(
        app.get(&format!("/api/v1/rootfolder/{root}")).await.expect(StatusCode::OK)["mediaType"],
        "audiobook"
    );
    let tag = app.post("/api/v1/tag", json!({ "label": "narrated" })).await.expect(StatusCode::CREATED)["id"]
        .as_i64()
        .unwrap();
    let id = add_book(&app, "The Long Walk", 3).await;
    add_book(&app, "A Short One", 1).await;

    let book = app.get(&format!("/api/v1/title/{id}")).await.expect(StatusCode::OK);
    assert_eq!(book["mediaType"], "audiobook");
    assert_eq!(names(&book["items"], "kind"), ["chapter", "chapter", "chapter"]);
    assert_eq!(book["versions"][0]["name"], "Unabridged");
    app.put(&format!("/api/v1/title/{id}/tags"), json!({ "tags": [tag] })).await.expect(StatusCode::OK);
    let second = app
        .post(
            &format!("/api/v1/title/{id}/version"),
            json!({ "name": "Abridged", "rootFolderId": root, "folder": "The Long Walk (abridged)" }),
        )
        .await
        .expect(StatusCode::CREATED);
    assert_eq!(second["name"], "Abridged");

    let listed = app.get("/api/v1/library/audiobook").await.expect(StatusCode::OK);
    // Sorted as a person would: the article does not count.
    assert_eq!(names(&listed["records"], "name"), ["The Long Walk", "A Short One"]);
    assert_eq!(app.get("/api/v1/library/counts").await.expect(StatusCode::OK)["audiobook"], 2);
    assert_eq!(app.get("/api/v1/library/movie").await.expect(StatusCode::OK)["total"], 0);

    // The type's own rules about what is below a title are the core's to enforce.
    let wrong = json!({
        "mediaType": "audiobook", "foreignId": "isbn:wrong", "name": "Wrong",
        "versions": [{ "name": "Unabridged", "rootFolderId": root }],
        "items": [{ "kind": "episode", "number": 1, "name": "Not a chapter" }],
    });
    assert_eq!(app.post("/api/v1/title", wrong).await.error(StatusCode::BAD_REQUEST), "invalid");

    // And it is all still there after a restart with the same modules.
    let app = app.restart(with_audiobooks()).await;
    assert_eq!(app.get("/api/v1/library/audiobook").await.expect(StatusCode::OK)["total"], 2);
    app.stop().await;
}

#[tokio::test]
async fn its_settings_command_task_health_check_and_housekeeping_run_inside_the_core() {
    let app = App::with(|_| {}, with_audiobooks()).await;

    // Settings.
    assert_eq!(
        app.get("/api/v1/settings").await.expect(StatusCode::OK),
        json!(["audiobooks", "backup", "history", "logs"])
    );
    assert_eq!(
        app.get("/api/v1/settings/audiobooks").await.expect(StatusCode::OK),
        json!({ "checkHistoryDays": 30 })
    );
    assert_eq!(
        app.put("/api/v1/settings/audiobooks", json!({ "checkHistoryDays": 0 }))
            .await
            .error(StatusCode::BAD_REQUEST),
        "invalid"
    );
    app.put("/api/v1/settings/audiobooks", json!({ "checkHistoryDays": 10 })).await.expect(StatusCode::OK);

    // Health: an audiobook without chapters is noticed without anyone asking, and forgotten
    // once it has some.
    app.until("/api/v1/task/CheckHealth", |t| !t["lastStart"].is_null()).await;
    app.until("/api/v1/command?finished=0", |c| c.as_array().unwrap().is_empty()).await;
    assert_eq!(app.get("/api/v1/health").await.expect(StatusCode::OK), json!([]));
    let long = add_book(&app, "The Long Walk", 3).await;
    let short = add_book(&app, "A Short One", 0).await;
    let issues = app.until("/api/v1/health", |h| !h.as_array().unwrap().is_empty()).await;
    assert_eq!(issues[0]["source"], "AudiobookChapters");
    assert_eq!(issues[0]["level"], "warning");
    assert_eq!(issues[0]["message"], "1 audiobook has no chapters");
    app.post(
        &format!("/api/v1/title/{short}/items"),
        json!({ "items": [{ "kind": "chapter", "number": 1, "name": "The only chapter" }] }),
    )
    .await
    .expect(StatusCode::CREATED);
    app.until("/api/v1/health", |h| h.as_array().unwrap().is_empty()).await;

    // The command, by name and as a scheduled task; it writes to the module's own table.
    let command_names = app.get("/api/v1/command/names").await.expect(StatusCode::OK);
    assert!(command_names.as_array().unwrap().contains(&json!("CheckAudiobooks")), "{command_names}");
    let task = app.get("/api/v1/task/CheckAudiobooks").await.expect(StatusCode::OK);
    assert_eq!(
        (task["label"].as_str(), task["intervalSecs"].as_i64()),
        (Some("Check Audiobooks"), Some(12 * 3600))
    );
    let done = run(&app, "CheckAudiobooks").await;
    assert_eq!(done["message"], "Checked 2 audiobooks with 4 chapters");
    let via_task = app.post("/api/v1/task/CheckAudiobooks/run", json!({})).await.expect(StatusCode::CREATED);
    app.until(&format!("/api/v1/command/{}", via_task["id"]), |c| c["status"] == "completed").await;
    let recorded = mediarr_testtype::recorded_checks(app.core.db()).await.unwrap();
    let mut found: Vec<(i64, i32)> = recorded.iter().map(|c| (c.title_id, c.chapters)).collect();
    found.sort_unstable();
    let mut expected = vec![(long, 3), (long, 3), (short, 1), (short, 1)];
    expected.sort_unstable();
    assert_eq!(found, expected);

    // Housekeeping trims the module's history by the module's setting, with the core's own.
    let long_ago = mediarr_db::now() - chrono::Duration::days(11);
    mediarr_testtype::record_check(
        app.core.db(),
        &Check { title_id: long, chapters: 2, checked_at: long_ago },
    )
    .await
    .unwrap();
    let tidied = run(&app, "Housekeeping").await;
    let message = tidied["message"].as_str().unwrap();
    assert!(message.contains("audiobook checks: removed 1 older than 10 days"), "{message}");
    assert!(message.contains("command history"), "{message}");
    assert_eq!(mediarr_testtype::recorded_checks(app.core.db()).await.unwrap().len(), 4);

    // What the module recorded about a title goes when the title goes.
    app.delete(&format!("/api/v1/title/{long}")).await.expect(StatusCode::NO_CONTENT);
    let left = mediarr_testtype::recorded_checks(app.core.db()).await.unwrap();
    assert_eq!(left.iter().map(|c| c.title_id).collect::<Vec<_>>(), [short, short]);
    app.stop().await;
}

#[tokio::test]
async fn the_application_as_shipped_knows_nothing_of_it() {
    let app = App::start().await;
    assert_eq!(
        names(&app.get("/api/v1/mediatype").await.expect(StatusCode::OK), "id"),
        ["movie", "series", "artist"]
    );
    assert_eq!(app.get("/api/v1/library/audiobook").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(app.get("/api/v1/settings/audiobooks").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(app.get("/api/v1/task/CheckAudiobooks").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(
        app.post("/api/v1/command", json!({ "name": "CheckAudiobooks" }))
            .await
            .error(StatusCode::BAD_REQUEST),
        "invalid"
    );
    app.stop().await;
}

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        let name = path.file_name().unwrap().to_str().unwrap().to_string();
        if path.is_dir() {
            if !["node_modules", "dist", "target", "test-results", "playwright-report"]
                .contains(&name.as_str())
            {
                sources(&path, out);
            }
        } else if [".rs", ".toml", ".ts", ".tsx", ".css", ".html", ".json"].iter().any(|e| name.ends_with(e))
        {
            out.push(path);
        }
    }
}

/// The point of the exercise: nothing outside this crate was written with audiobooks in mind.
/// Not the core, not the server, not the three shipped media types, and not the interface.
#[test]
fn nothing_outside_this_crate_mentions_the_fourth_media_type() {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap().parent().unwrap().to_path_buf();
    let mut files = Vec::new();
    for entry in std::fs::read_dir(root.join("crates")).unwrap() {
        let path = entry.unwrap().path();
        if path.file_name().unwrap() != "mediarr-testtype" {
            sources(&path, &mut files);
        }
    }
    sources(&root.join("web/src"), &mut files);
    assert!(files.len() > 40, "the source tree was not found: {} files", files.len());
    assert!(files.iter().any(|f| f.ends_with("mediarr-core/src/media/mod.rs")));
    assert!(files.iter().any(|f| f.starts_with(root.join("web/src"))));

    let mentions: Vec<String> = files
        .iter()
        .filter(|f| {
            let text = std::fs::read_to_string(f).unwrap().to_lowercase();
            text.contains("audiobook") || text.contains("testtype") || text.contains("headphones")
        })
        .map(|f| f.strip_prefix(&root).unwrap().display().to_string())
        .collect();
    assert_eq!(mentions, Vec::<String>::new());

    // The shipped program is built without this crate.
    let server = std::fs::read_to_string(root.join("crates/mediarr-server/Cargo.toml")).unwrap();
    assert!(server.contains("mediarr-movies") && !server.contains("mediarr-testtype"));
}
