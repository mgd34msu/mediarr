//! The JSON API, end to end: HTTP request in, database and files behind it, JSON out.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs.

use axum::http::{Method, StatusCode, header};
use mediarr_apptest::{App, shown};
use mediarr_db::Backend;
use serde_json::{Value, json};

#[tokio::test]
async fn status_describes_the_running_application() {
    let app = App::start().await;
    assert_eq!(app.get("/api/v1/ping").await.expect(StatusCode::OK), json!({ "status": "OK" }));

    let reply = app.get("/api/v1/system/status").await;
    assert!(reply.headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("application/json"));
    let status = reply.expect(StatusCode::OK);
    assert_eq!(status["appName"], "Mediarr");
    assert_eq!(status["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(status["safeMode"], false);
    assert_eq!(status["urlBase"], "");
    assert!(status["startedAt"].as_str().unwrap().parse::<chrono::DateTime<chrono::Utc>>().is_ok());
    let engine = match mediarr_testkit::backend_under_test() {
        Backend::Sqlite => "sqlite",
        Backend::Postgres => "postgres",
    };
    assert_eq!(status["databaseEngine"], engine);
    assert!(status["databaseVersion"].as_str().unwrap().chars().next().unwrap().is_ascii_digit(), "{status}");
    assert_eq!(status["dataDir"], shown(&app.dir.path().join("data").canonicalize().unwrap()));

    // The three shipped media types, each with what the interface needs to give it an area.
    let types = app.get("/api/v1/mediatype").await.expect(StatusCode::OK);
    assert_eq!(types, status["mediaTypes"]);
    let summary: Vec<(String, String, Vec<String>)> = types
        .as_array()
        .unwrap()
        .iter()
        .map(|t| {
            let kinds =
                t["itemKinds"].as_array().unwrap().iter().map(|k| k["id"].as_str().unwrap().to_string());
            (t["id"].as_str().unwrap().to_string(), t["area"].as_str().unwrap().to_string(), kinds.collect())
        })
        .collect();
    assert_eq!(
        summary,
        vec![
            ("movie".to_string(), "movies".to_string(), vec![]),
            ("series".to_string(), "tv".to_string(), vec!["season".to_string(), "episode".to_string()]),
            (
                "artist".to_string(),
                "music".to_string(),
                vec!["album".to_string(), "release".to_string(), "track".to_string()]
            ),
        ]
    );
    app.stop().await;
}

#[tokio::test]
async fn every_refusal_has_the_same_shape() {
    let app = App::start().await;

    let unknown = app.get("/api/v1/does/not/exist").await;
    assert!(unknown.headers[header::CONTENT_TYPE].to_str().unwrap().starts_with("application/json"));
    assert_eq!(unknown.error(StatusCode::NOT_FOUND), "not_found");
    assert!(unknown.json()["message"].as_str().unwrap().contains("/does/not/exist"));

    assert_eq!(app.delete("/api/v1/ping").await.error(StatusCode::METHOD_NOT_ALLOWED), "invalid");
    assert_eq!(app.get("/api/v1/tag/999").await.error(StatusCode::NOT_FOUND), "not_found");
    // An id that is not a number names nothing.
    assert_eq!(app.get("/api/v1/tag/abc").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(app.delete("/api/v1/tag/1%20OR%201=1").await.error(StatusCode::NOT_FOUND), "not_found");

    // Bodies that are not what the endpoint takes.
    let not_json = App::request(Method::POST, "/api/v1/tag", None);
    assert_eq!(app.send(not_json).await.error(StatusCode::UNSUPPORTED_MEDIA_TYPE), "invalid");
    let mut broken = App::request(Method::POST, "/api/v1/tag", Some(&json!({})));
    *broken.body_mut() = axum::body::Body::from("{\"label\": ");
    assert_eq!(app.send(broken).await.error(StatusCode::BAD_REQUEST), "invalid");
    assert_eq!(
        app.post("/api/v1/tag", json!({ "label": 7 })).await.error(StatusCode::UNPROCESSABLE_ENTITY),
        "invalid"
    );
    assert_eq!(
        app.post("/api/v1/tag", json!({ "label": "a", "extra": true }))
            .await
            .error(StatusCode::UNPROCESSABLE_ENTITY),
        "invalid"
    );
    assert_eq!(app.get("/api/v1/command?finished=many").await.error(StatusCode::BAD_REQUEST), "invalid");
    // None of that created anything.
    assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK), json!([]));
    app.stop().await;
}

#[tokio::test]
async fn tags_are_created_renamed_listed_and_deleted() {
    let app = App::start().await;
    let created = app.post("/api/v1/tag", json!({ "label": " Kids " })).await.expect(StatusCode::CREATED);
    assert_eq!(created["label"], "kids");
    let id = created["id"].as_i64().unwrap();
    app.post("/api/v1/tag", json!({ "label": "4k" })).await.expect(StatusCode::CREATED);

    assert_eq!(
        app.post("/api/v1/tag", json!({ "label": "KIDS" })).await.error(StatusCode::CONFLICT),
        "conflict"
    );
    assert_eq!(
        app.post("/api/v1/tag", json!({ "label": "no spaces" })).await.error(StatusCode::BAD_REQUEST),
        "invalid"
    );

    let renamed =
        app.put(&format!("/api/v1/tag/{id}"), json!({ "label": "family" })).await.expect(StatusCode::OK);
    assert_eq!(renamed, json!({ "id": id, "label": "family" }));
    assert_eq!(
        app.put(&format!("/api/v1/tag/{id}"), json!({ "label": "4k" })).await.error(StatusCode::CONFLICT),
        "conflict"
    );

    let labels: Vec<Value> = app
        .get("/api/v1/tag")
        .await
        .expect(StatusCode::OK)
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["label"].clone())
        .collect();
    assert_eq!(labels, vec![json!("4k"), json!("family")]);
    let detail = app.get(&format!("/api/v1/tag/{id}")).await.expect(StatusCode::OK);
    assert_eq!(detail, json!({ "id": id, "label": "family", "usage": {}, "usageCount": 0 }));
    assert_eq!(app.get("/api/v1/tag/detail").await.expect(StatusCode::OK).as_array().unwrap().len(), 2);

    app.delete(&format!("/api/v1/tag/{id}")).await.expect(StatusCode::NO_CONTENT);
    assert_eq!(app.delete(&format!("/api/v1/tag/{id}")).await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK).as_array().unwrap().len(), 1);
    app.stop().await;
}

#[tokio::test]
async fn root_folders_are_added_checked_and_removed_without_touching_what_is_in_them() {
    let app = App::start().await;
    let movies = app.folder("movies");
    std::fs::create_dir(movies.join("Some Film (1999)")).unwrap();
    std::fs::write(movies.join("Some Film (1999)").join("film.mkv"), b"film").unwrap();

    let added = app
        .post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": shown(&movies) }))
        .await
        .expect(StatusCode::CREATED);
    let id = added["id"].as_i64().unwrap();
    assert_eq!(added["path"], shown(&movies));
    assert_eq!(added["name"], "movies");
    assert_eq!(added["accessible"], true);
    assert!(added["freeSpace"].as_u64().unwrap() > 0 && added["totalSpace"].as_u64().unwrap() > 0);
    assert_eq!(added["unmappedFolders"][0]["name"], "Some Film (1999)");
    // The check that the folder is writable left nothing behind.
    assert_eq!(std::fs::read_dir(&movies).unwrap().count(), 1);

    for (body, status, code) in [
        (json!({ "mediaType": "movie", "path": shown(&movies) }), StatusCode::CONFLICT, "conflict"),
        (
            json!({ "mediaType": "book", "path": shown(&app.folder("books")) }),
            StatusCode::BAD_REQUEST,
            "invalid",
        ),
        (json!({ "mediaType": "movie", "path": "relative/path" }), StatusCode::BAD_REQUEST, "invalid"),
        (
            json!({ "mediaType": "movie", "path": shown(&app.dir.path().join("missing")) }),
            StatusCode::BAD_REQUEST,
            "invalid",
        ),
        (
            json!({ "mediaType": "movie", "path": shown(&app.dir.path().join("data")) }),
            StatusCode::BAD_REQUEST,
            "invalid",
        ),
        (json!({ "mediaType": "movie", "path": "/" }), StatusCode::BAD_REQUEST, "invalid"),
    ] {
        assert_eq!(app.post("/api/v1/rootfolder", body.clone()).await.error(status), code, "{body}");
    }

    let tv = app.folder("tv");
    app.post("/api/v1/rootfolder", json!({ "mediaType": "series", "path": shown(&tv), "name": "Shows" }))
        .await
        .expect(StatusCode::CREATED);
    assert_eq!(app.get("/api/v1/rootfolder").await.expect(StatusCode::OK).as_array().unwrap().len(), 2);
    let only_tv = app.get("/api/v1/rootfolder?mediaType=series").await.expect(StatusCode::OK);
    assert_eq!(only_tv.as_array().unwrap().len(), 1);
    assert_eq!(only_tv[0]["name"], "Shows");
    assert_eq!(
        app.get(&format!("/api/v1/rootfolder/{id}")).await.expect(StatusCode::OK)["path"],
        shown(&movies)
    );

    let space = app.get("/api/v1/diskspace").await.expect(StatusCode::OK);
    assert!(!space.as_array().unwrap().is_empty());
    assert!(
        space
            .as_array()
            .unwrap()
            .iter()
            .all(|d| d["totalSpace"].as_u64().unwrap() >= d["freeSpace"].as_u64().unwrap())
    );

    app.delete(&format!("/api/v1/rootfolder/{id}")).await.expect(StatusCode::NO_CONTENT);
    assert_eq!(app.get(&format!("/api/v1/rootfolder/{id}")).await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(std::fs::read(movies.join("Some Film (1999)").join("film.mkv")).unwrap(), b"film");
    app.stop().await;
}

#[tokio::test]
async fn a_title_with_two_versions_lives_through_the_api() {
    let app = App::start().await;
    let folder = app.folder("tv");
    let root = app
        .post("/api/v1/rootfolder", json!({ "mediaType": "series", "path": shown(&folder) }))
        .await
        .expect(StatusCode::CREATED)["id"]
        .as_i64()
        .unwrap();
    let tag = app.post("/api/v1/tag", json!({ "label": "anime" })).await.expect(StatusCode::CREATED)["id"]
        .as_i64()
        .unwrap();

    let new = json!({
        "mediaType": "series",
        "foreignId": "tvdb:1",
        "name": "The Show",
        "year": 2020,
        "tags": [tag],
        "versions": [{ "name": "HD", "rootFolderId": root }],
        "items": [{
            "kind": "season", "number": 1, "name": "Season 1",
            "children": [
                { "kind": "episode", "number": 1, "name": "Pilot" },
                { "kind": "episode", "number": 2, "name": "Second" },
            ],
        }],
    });
    let title = app.post("/api/v1/title", new.clone()).await.expect(StatusCode::CREATED);
    let id = title["id"].as_i64().unwrap();
    assert_eq!(title["name"], "The Show");
    assert_eq!(title["tags"], json!([tag]));
    assert_eq!(title["versions"].as_array().unwrap().len(), 1);
    assert_eq!(title["items"].as_array().unwrap().len(), 3);
    // Adding it created no folder: nothing has been imported yet.
    assert_eq!(std::fs::read_dir(&folder).unwrap().count(), 0);

    assert_eq!(app.post("/api/v1/title", new).await.error(StatusCode::CONFLICT), "conflict");
    let mut wrong_kind = json!({ "mediaType": "movie", "foreignId": "tmdb:1", "name": "A Film", "versions": [{ "name": "HD", "rootFolderId": root }] });
    assert_eq!(app.post("/api/v1/title", wrong_kind.clone()).await.error(StatusCode::BAD_REQUEST), "invalid");
    wrong_kind["mediaType"] = json!("book");
    assert_eq!(app.post("/api/v1/title", wrong_kind).await.error(StatusCode::BAD_REQUEST), "invalid");

    // A second version of the same title, tracked on its own.
    let second = app
        .post(
            &format!("/api/v1/title/{id}/version"),
            json!({ "name": "4K", "rootFolderId": root, "folder": "The Show (2020) [4K]" }),
        )
        .await
        .expect(StatusCode::CREATED);
    assert_eq!(
        app.post(&format!("/api/v1/title/{id}/version"), json!({ "name": "4k", "rootFolderId": root }))
            .await
            .error(StatusCode::CONFLICT),
        "conflict"
    );
    let detail = app.get(&format!("/api/v1/title/{id}")).await.expect(StatusCode::OK);
    let paths: Vec<&str> =
        detail["versions"].as_array().unwrap().iter().map(|v| v["path"].as_str().unwrap()).collect();
    assert_eq!(paths.len(), 2);
    assert_ne!(paths[0], paths[1]);

    let listed = app.get("/api/v1/library/series?search=show").await.expect(StatusCode::OK);
    assert_eq!(listed["total"], 1);
    assert_eq!(listed["records"][0]["id"], id);
    // The whole name finds it, though it is sorted without its article.
    let by_name = app.get("/api/v1/library/series?search=The%20Show").await.expect(StatusCode::OK);
    assert_eq!((by_name["total"].as_i64(), by_name["records"][0]["id"].as_i64()), (Some(1), Some(id)));
    assert_eq!(app.get("/api/v1/library/series?search=100%25").await.expect(StatusCode::OK)["total"], 0);
    assert_eq!(app.get("/api/v1/library/movie").await.expect(StatusCode::OK)["total"], 0);
    assert_eq!(app.get("/api/v1/library/book").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(app.get("/api/v1/library/counts").await.expect(StatusCode::OK)["series"], 1);

    let untagged =
        app.put(&format!("/api/v1/title/{id}/tags"), json!({ "tags": [] })).await.expect(StatusCode::OK);
    assert_eq!(untagged["tags"], json!([]));
    assert_eq!(
        app.put(&format!("/api/v1/title/{id}/tags"), json!({ "tags": [tag + 100] }))
            .await
            .error(StatusCode::BAD_REQUEST),
        "invalid"
    );

    app.delete(&format!("/api/v1/version/{}", second["id"])).await.expect(StatusCode::NO_CONTENT);
    assert_eq!(
        app.get(&format!("/api/v1/title/{id}")).await.expect(StatusCode::OK)["versions"]
            .as_array()
            .unwrap()
            .len(),
        1
    );
    app.delete(&format!("/api/v1/title/{id}")).await.expect(StatusCode::NO_CONTENT);
    assert_eq!(app.get(&format!("/api/v1/title/{id}")).await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(app.get("/api/v1/library/counts").await.expect(StatusCode::OK)["series"], 0);
    app.stop().await;
}

#[tokio::test]
async fn commands_are_queued_run_and_remembered() {
    let app = App::start().await;
    let names = app.get("/api/v1/command/names").await.expect(StatusCode::OK);
    assert!(
        names.as_array().unwrap().contains(&json!("CheckHealth"))
            && names.as_array().unwrap().contains(&json!("Housekeeping"))
    );

    let queued =
        app.post("/api/v1/command", json!({ "name": "Housekeeping" })).await.expect(StatusCode::CREATED);
    let id = queued["id"].as_i64().unwrap();
    assert_eq!((queued["name"].as_str(), queued["trigger"].as_str()), (Some("Housekeeping"), Some("manual")));
    let done = app.until(&format!("/api/v1/command/{id}"), |c| c["status"] == "completed").await;
    assert!(done["message"].as_str().unwrap().contains("command history"), "{done}");
    assert!(done["durationMs"].as_i64().unwrap() >= 0);
    let listed = app.get("/api/v1/command").await.expect(StatusCode::OK);
    assert!(listed.as_array().unwrap().iter().any(|c| c["id"] == id));
    assert!(
        app.get("/api/v1/command?finished=0")
            .await
            .expect(StatusCode::OK)
            .as_array()
            .unwrap()
            .iter()
            .all(|c| c["id"] != id)
    );

    assert_eq!(
        app.post("/api/v1/command", json!({ "name": "Nonsense" })).await.error(StatusCode::BAD_REQUEST),
        "invalid"
    );
    assert_eq!(
        app.post("/api/v1/command", json!({ "name": "Housekeeping", "priority": "urgent" }))
            .await
            .error(StatusCode::UNPROCESSABLE_ENTITY),
        "invalid"
    );
    assert_eq!(app.get("/api/v1/command/99999").await.error(StatusCode::NOT_FOUND), "not_found");
    // A command that already ended cannot be cancelled.
    assert_eq!(app.delete(&format!("/api/v1/command/{id}")).await.error(StatusCode::CONFLICT), "conflict");
    app.stop().await;
}

#[tokio::test]
async fn scheduled_tasks_run_at_start_at_their_interval_and_on_request() {
    let app = App::start().await;
    // The health check is due at every start; nobody asked for it.
    let tasks = app
        .until("/api/v1/task", |t| {
            t.as_array().unwrap().iter().any(|t| t["name"] == "CheckHealth" && !t["lastStart"].is_null())
        })
        .await;
    let names: Vec<&str> = tasks.as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(names, vec!["Backup", "CheckHealth", "Housekeeping", "TrimLogs"]);
    let housekeeping = app.get("/api/v1/task/Housekeeping").await.expect(StatusCode::OK);
    assert_eq!(housekeeping["intervalSecs"], 24 * 3600);
    // A task that is new counts from now: a fresh install does not run everything at once.
    assert!(housekeeping["lastStart"].is_null());
    let next =
        housekeeping["nextExecution"].as_str().unwrap().parse::<chrono::DateTime<chrono::Utc>>().unwrap();
    assert!(next > chrono::Utc::now() + chrono::Duration::hours(23), "{housekeeping}");

    let changed =
        app.put("/api/v1/task/Housekeeping", json!({ "intervalSecs": 7200 })).await.expect(StatusCode::OK);
    assert_eq!(changed["intervalSecs"], 7200);
    assert_eq!(
        app.put("/api/v1/task/Housekeeping", json!({ "intervalSecs": 60 }))
            .await
            .error(StatusCode::BAD_REQUEST),
        "invalid"
    );
    assert_eq!(app.get("/api/v1/task/Housekeeping").await.expect(StatusCode::OK)["intervalSecs"], 7200);
    assert_eq!(app.get("/api/v1/task/Nonsense").await.error(StatusCode::NOT_FOUND), "not_found");

    let run = app.post("/api/v1/task/Housekeeping/run", json!({})).await.expect(StatusCode::CREATED);
    app.until(&format!("/api/v1/command/{}", run["id"]), |c| c["status"] == "completed").await;
    let ran = app.until("/api/v1/task/Housekeeping", |t| !t["lastStart"].is_null()).await;
    assert!(ran["lastDurationMs"].as_i64().unwrap() >= 0);

    // Its interval passes (the last run, in the task and in the command history it is read
    // back from, is moved back by more than the interval), and the scheduler queues it by
    // itself.
    {
        use mediarr_core::entity::{command, scheduled_task};
        use mediarr_db::sea_orm::ActiveValue::Set;
        use mediarr_db::sea_orm::sea_query::Expr;
        use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, IntoActiveModel, QueryFilter};
        let earlier = mediarr_db::now() - chrono::Duration::hours(3);
        command::Entity::update_many()
            .col_expr(command::Column::QueuedAt, Expr::value(earlier))
            .col_expr(command::Column::StartedAt, Expr::value(Some(earlier)))
            .col_expr(command::Column::EndedAt, Expr::value(Some(earlier)))
            .filter(command::Column::Name.eq("Housekeeping"))
            .exec(app.core.db().conn())
            .await
            .unwrap();
        let row = scheduled_task::Entity::find_by_id("Housekeeping".to_string())
            .one(app.core.db().conn())
            .await
            .unwrap()
            .unwrap();
        let mut row = row.into_active_model();
        row.last_execution = Set(Some(earlier));
        row.update(app.core.db().conn()).await.unwrap();
    }
    let on_its_own = app
        .until("/api/v1/command", |list| {
            list.as_array().unwrap().iter().any(|c| {
                c["name"] == "Housekeeping" && c["trigger"] == "scheduled" && c["status"] == "completed"
            })
        })
        .await;
    let scheduled = on_its_own
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "Housekeeping" && c["trigger"] == "scheduled" && c["status"] == "completed")
        .unwrap()
        .clone();
    let time = |v: &Value| v.as_str().unwrap().parse::<chrono::DateTime<chrono::Utc>>().unwrap();
    let ended = time(&scheduled["endedAt"]);
    let after = app
        .until("/api/v1/task/Housekeeping", |t| {
            t["lastExecution"].is_string()
                && (time(&t["lastExecution"]) - ended).abs() < chrono::Duration::milliseconds(1)
        })
        .await;
    let next = time(&after["nextExecution"]);
    assert_eq!(
        next - time(&after["lastExecution"]),
        chrono::Duration::seconds(7200),
        "the next run is an interval after this one"
    );
    app.stop().await;
}

#[tokio::test]
async fn settings_are_read_and_changed_by_section() {
    let app = App::start().await;
    assert_eq!(
        app.get("/api/v1/settings").await.expect(StatusCode::OK),
        json!(["backup", "history", "logs"])
    );
    assert_eq!(
        app.get("/api/v1/settings/history").await.expect(StatusCode::OK),
        json!({ "commandHistoryDays": 7 })
    );

    let saved =
        app.put("/api/v1/settings/history", json!({ "commandHistoryDays": 30 })).await.expect(StatusCode::OK);
    assert_eq!(saved, json!({ "commandHistoryDays": 30 }));
    for refused in
        [json!({ "commandHistoryDays": 0 }), json!({ "commandHistoryDays": "many" }), json!([30]), json!(30)]
    {
        assert_eq!(
            app.put("/api/v1/settings/history", refused.clone()).await.error(StatusCode::BAD_REQUEST),
            "invalid",
            "{refused}"
        );
    }
    assert_eq!(
        app.get("/api/v1/settings/history").await.expect(StatusCode::OK),
        json!({ "commandHistoryDays": 30 })
    );
    // A field left out gets its default rather than keeping an old value by accident.
    assert_eq!(
        app.put("/api/v1/settings/history", json!({})).await.expect(StatusCode::OK),
        json!({ "commandHistoryDays": 7 })
    );
    assert_eq!(app.get("/api/v1/settings/nonsense").await.error(StatusCode::NOT_FOUND), "not_found");
    assert_eq!(
        app.put("/api/v1/settings/nonsense", json!({})).await.error(StatusCode::NOT_FOUND),
        "not_found"
    );
    app.stop().await;
}

#[tokio::test]
async fn what_was_saved_is_there_after_a_restart() {
    let app = App::start().await;
    let folder = app.folder("music");
    let tag = app.post("/api/v1/tag", json!({ "label": "keep" })).await.expect(StatusCode::CREATED);
    let root = app
        .post("/api/v1/rootfolder", json!({ "mediaType": "artist", "path": shown(&folder) }))
        .await
        .expect(StatusCode::CREATED);
    app.put("/api/v1/settings/history", json!({ "commandHistoryDays": 12 })).await.expect(StatusCode::OK);
    app.put("/api/v1/task/Housekeeping", json!({ "intervalSecs": 7200 })).await.expect(StatusCode::OK);
    let command =
        app.post("/api/v1/command", json!({ "name": "Housekeeping" })).await.expect(StatusCode::CREATED);
    app.until(&format!("/api/v1/command/{}", command["id"]), |c| c["status"] == "completed").await;

    let app = app.restart(mediarr_server::media_modules()).await;
    assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK), json!([tag]));
    assert_eq!(app.get("/api/v1/rootfolder").await.expect(StatusCode::OK)[0]["id"], root["id"]);
    assert_eq!(
        app.get("/api/v1/settings/history").await.expect(StatusCode::OK),
        json!({ "commandHistoryDays": 12 })
    );
    assert_eq!(app.get("/api/v1/task/Housekeeping").await.expect(StatusCode::OK)["intervalSecs"], 7200);
    assert_eq!(
        app.get(&format!("/api/v1/command/{}", command["id"])).await.expect(StatusCode::OK)["status"],
        "completed"
    );
    app.stop().await;
}

#[tokio::test]
async fn health_reports_what_needs_attention() {
    let app = App::start().await;
    let folder = app.folder("movies");
    app.post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": shown(&folder) }))
        .await
        .expect(StatusCode::CREATED);
    // The check that every start begins with has run and found nothing.
    app.until("/api/v1/task/CheckHealth", |t| !t["lastStart"].is_null()).await;
    app.until("/api/v1/command?finished=0", |c| c.as_array().unwrap().is_empty()).await;
    assert_eq!(app.get("/api/v1/health").await.expect(StatusCode::OK), json!([]));

    // The folder disappears; the next check says so.
    std::fs::remove_dir(&folder).unwrap();
    let run = app.post("/api/v1/task/CheckHealth/run", json!({})).await.expect(StatusCode::CREATED);
    app.until(&format!("/api/v1/command/{}", run["id"]), |c| c["status"] == "completed").await;
    let issues = app.get("/api/v1/health").await.expect(StatusCode::OK);
    assert_eq!(issues.as_array().unwrap().len(), 1, "{issues}");
    assert_eq!(issues[0]["level"], "error");
    assert!(issues[0]["message"].as_str().unwrap().contains(&shown(&folder)), "{issues}");
    app.stop().await;
}

/// Older history is removed by the configured number of days, and nothing younger is: shown on
/// the rows of the command table themselves.
#[tokio::test]
async fn command_history_is_kept_for_the_configured_number_of_days() {
    use mediarr_core::entity::command;
    use mediarr_db::sea_orm::ActiveModelTrait;
    use mediarr_db::sea_orm::ActiveValue::Set;

    let app = App::start().await;
    app.until("/api/v1/command?finished=0", |c| c.as_array().unwrap().is_empty()).await;
    app.put("/api/v1/settings/history", json!({ "commandHistoryDays": 5 })).await.expect(StatusCode::OK);
    let now = mediarr_db::now();
    let mut ended = Vec::new();
    for days in [2, 4, 6, 30] {
        let at = now - chrono::Duration::days(days);
        let row = command::ActiveModel {
            name: Set("CheckHealth".into()),
            body: Set(json!({ "ended": days })),
            body_key: Set(format!("{{\"ended\":{days}}}")),
            priority: Set(1),
            status: Set("completed".into()),
            trigger: Set("manual".into()),
            queued_at: Set(at),
            started_at: Set(Some(at)),
            ended_at: Set(Some(at)),
            message: Set(Some(format!("ended {days} days ago"))),
            run_id: Set(None),
            ..Default::default()
        }
        .insert(app.core.db().conn())
        .await
        .unwrap();
        ended.push((days, row.id));
    }

    let run =
        app.post("/api/v1/command", json!({ "name": "Housekeeping" })).await.expect(StatusCode::CREATED);
    let done = app.until(&format!("/api/v1/command/{}", run["id"]), |c| c["status"] == "completed").await;
    assert!(done["message"].as_str().unwrap().contains("removed 2 older than 5 days"), "{done}");
    let mut kept = Vec::new();
    for (days, id) in ended {
        let reply = app.get(&format!("/api/v1/command/{id}")).await;
        match reply.status {
            StatusCode::OK => kept.push(days),
            StatusCode::NOT_FOUND => {}
            other => panic!("{other}"),
        }
    }
    assert_eq!(kept, [2, 4], "what ended within the last five days is kept, and only that");
    app.stop().await;
}

/// A command that holds the whole queue until it is cancelled: registered by the test, so that
/// there is a running command to cancel and waiting ones to order.
struct HoldsTheQueue;

#[async_trait::async_trait]
impl mediarr_core::commands::CommandHandler for HoldsTheQueue {
    fn name(&self) -> &'static str {
        "HoldsTheQueue"
    }

    fn exclusivity(&self) -> mediarr_core::commands::Exclusivity {
        mediarr_core::commands::Exclusivity::Global
    }

    async fn run(
        &self,
        ctx: &mediarr_core::commands::CommandContext,
        _body: Value,
    ) -> Result<Option<String>, String> {
        ctx.cancelled().await;
        Ok(Some("stopped as asked".into()))
    }
}

#[tokio::test]
async fn commands_wait_in_the_order_of_their_priority_and_cancel_while_waiting_or_running() {
    let app = App::start().await;
    app.core.commands().register(std::sync::Arc::new(HoldsTheQueue)).unwrap();
    app.until("/api/v1/command?finished=0", |c| c.as_array().unwrap().is_empty()).await;
    let holding =
        app.post("/api/v1/command", json!({ "name": "HoldsTheQueue" })).await.expect(StatusCode::CREATED);
    let holding_at = format!("/api/v1/command/{}", holding["id"]);
    app.until(&holding_at, |c| c["status"] == "started").await;

    // Queued in the opposite order of their priority; while the queue is held they wait.
    let mut queued = Vec::new();
    for (name, priority) in [("Housekeeping", "low"), ("TrimLogs", "normal"), ("CheckHealth", "high")] {
        let command = app
            .post("/api/v1/command", json!({ "name": name, "priority": priority }))
            .await
            .expect(StatusCode::CREATED);
        assert_eq!(
            (command["priority"].as_str(), command["status"].as_str()),
            (Some(priority), Some("queued"))
        );
        queued.push(command);
    }
    let waiting = app.get("/api/v1/command?finished=0").await.expect(StatusCode::OK);
    let order: Vec<(&str, &str)> = waiting
        .as_array()
        .unwrap()
        .iter()
        .map(|c| (c["name"].as_str().unwrap(), c["status"].as_str().unwrap()))
        .collect();
    assert_eq!(
        order,
        [
            ("HoldsTheQueue", "started"),
            ("CheckHealth", "queued"),
            ("TrimLogs", "queued"),
            ("Housekeeping", "queued")
        ]
    );

    // A waiting command is cancelled at once.
    let cancelled = app.delete(&format!("/api/v1/command/{}", queued[1]["id"])).await.expect(StatusCode::OK);
    assert_eq!(
        (cancelled["name"].as_str(), cancelled["status"].as_str()),
        (Some("TrimLogs"), Some("cancelled"))
    );
    // A running one is asked to stop, and ends as cancelled when it stops because of that.
    let asked = app.delete(&holding_at).await.expect(StatusCode::OK);
    assert_eq!(asked["status"], "started");
    let stopped = app.until(&holding_at, |c| c["status"] != "started").await;
    assert_eq!(
        (stopped["status"].as_str(), stopped["message"].as_str()),
        (Some("cancelled"), Some("stopped as asked"))
    );

    // The rest run, the higher priority first.
    let high =
        app.until(&format!("/api/v1/command/{}", queued[2]["id"]), |c| c["status"] == "completed").await;
    let low =
        app.until(&format!("/api/v1/command/{}", queued[0]["id"]), |c| c["status"] == "completed").await;
    let start =
        |c: &Value| c["startedAt"].as_str().unwrap().parse::<chrono::DateTime<chrono::Utc>>().unwrap();
    assert!(start(&high) <= start(&low), "{high} started after {low}");
    let trimmed = app.get(&format!("/api/v1/command/{}", queued[1]["id"])).await.expect(StatusCode::OK);
    assert_eq!((trimmed["status"].as_str(), trimmed["startedAt"].is_null()), (Some("cancelled"), true));
    app.stop().await;
}

/// Text that one database engine stores and the other cannot is refused before it is stored,
/// with the same answer on both: never an internal error, never a row.
#[tokio::test]
async fn text_no_database_takes_is_refused_alike_on_every_engine() {
    let app = App::start().await;
    app.until("/api/v1/command?finished=0", |c| c.as_array().unwrap().is_empty()).await;
    let films = app.folder("films");
    let tag = app.post("/api/v1/tag", json!({ "label": "kept" })).await.expect(StatusCode::CREATED);
    let commands_before = app.get("/api/v1/command").await.expect(StatusCode::OK);
    let long = |n: usize| "x".repeat(n);
    let table: Vec<(Method, String, Value, StatusCode)> = vec![
        (Method::POST, "/api/v1/tag".into(), json!({ "label": "a\u{0}b" }), StatusCode::BAD_REQUEST),
        (Method::POST, "/api/v1/tag".into(), json!({ "label": long(101) }), StatusCode::BAD_REQUEST),
        (
            Method::PUT,
            format!("/api/v1/tag/{}", tag["id"]),
            json!({ "label": "\u{0}" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::POST,
            "/api/v1/rootfolder".into(),
            json!({ "mediaType": "movie", "path": shown(&films), "name": long(191) }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::POST,
            "/api/v1/rootfolder".into(),
            json!({ "mediaType": "movie", "path": shown(&films), "name": "Fi\u{0}lms" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::POST,
            "/api/v1/rootfolder".into(),
            json!({ "mediaType": "movie", "path": format!("{}/a\u{0}b", shown(&films)) }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::POST,
            "/api/v1/rootfolder".into(),
            json!({ "mediaType": "movie", "path": format!("{}/{}", shown(&films), long(1001)) }),
            StatusCode::BAD_REQUEST,
        ),
        (Method::POST, "/api/v1/command".into(), json!({ "name": long(191) }), StatusCode::BAD_REQUEST),
        (
            Method::POST,
            "/api/v1/command".into(),
            json!({ "name": "Housekeeping\u{0}" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::POST,
            "/api/v1/command".into(),
            json!({ "name": "Housekeeping", "body": { "note": "a\u{0}b" } }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::POST,
            "/api/v1/command".into(),
            json!({ "name": "Housekeeping", "body": { "deep": [{ "k\u{0}ey": 1 }] } }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::PUT,
            "/api/v1/settings/backup".into(),
            json!({ "folder": "back\u{0}ups" }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::PUT,
            "/api/v1/settings/backup".into(),
            json!({ "folder": long(1001) }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::PUT,
            "/api/v1/task/TrimLogs".into(),
            json!({ "intervalSecs": 8_639_999_999_913_600i64 }),
            StatusCode::BAD_REQUEST,
        ),
        (
            Method::PUT,
            "/api/v1/task/TrimLogs".into(),
            json!({ "intervalSecs": i64::MAX }),
            StatusCode::BAD_REQUEST,
        ),
        (Method::PUT, "/api/v1/task/TrimLogs".into(), json!({ "intervalSecs": -1 }), StatusCode::BAD_REQUEST),
    ];
    let mut checked = 0;
    for (method, path, body, status) in &table {
        let reply = app.send(App::request(method.clone(), path, Some(body))).await;
        assert_eq!(reply.error(*status), "invalid", "{method} {path} {body}");
        checked += 1;
    }
    assert_eq!(checked, table.len());
    // A backup uploaded under a name that cannot be kept is kept under a name of its own.
    let made = app.core.backups().create(mediarr_core::backups::BackupKind::Manual).await.unwrap();
    let archive = app.get(&format!("/api/v1/backup/{}/download", made.id)).await.body;
    let mut upload = App::request(Method::POST, "/api/v1/backup?name=b%00ad.zip", None);
    upload.headers_mut().insert(header::CONTENT_TYPE, "application/zip".parse().unwrap());
    *upload.body_mut() = axum::body::Body::from(archive);
    let kept = app.send(upload).await.expect(StatusCode::CREATED);
    assert!(kept["name"].as_str().unwrap().starts_with("mediarr_backup_"), "{kept}");

    // Nothing of it was stored, and the application is none the worse.
    assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK), json!([tag]));
    assert_eq!(app.get("/api/v1/rootfolder").await.expect(StatusCode::OK), json!([]));
    assert_eq!(app.get("/api/v1/command").await.expect(StatusCode::OK), commands_before);
    assert_eq!(app.get("/api/v1/settings/backup").await.expect(StatusCode::OK)["folder"], "backups");
    let task = app.get("/api/v1/task/TrimLogs").await.expect(StatusCode::OK);
    assert_eq!(task["intervalSecs"], 24 * 3600);
    assert_eq!(task["maxIntervalSecs"], 30 * 24 * 3600);
    app.stop().await;
}

/// On PostgreSQL a restore replaces the data under the running application: from then until
/// the restart it changes nothing and says so. On SQLite the data is replaced at the restart,
/// and the application goes on until then.
#[tokio::test]
async fn after_a_restore_the_application_says_whether_it_must_be_restarted_first() {
    let app = App::start().await;
    app.until("/api/v1/command?finished=0", |c| c.as_array().unwrap().is_empty()).await;
    let status = app.get("/api/v1/system/status").await.expect(StatusCode::OK);
    assert_eq!(status["restartRequired"], Value::Null);
    let asked = app
        .post("/api/v1/command", json!({ "name": "Backup", "body": { "kind": "manual" } }))
        .await
        .expect(StatusCode::CREATED);
    app.until(&format!("/api/v1/command/{}", asked["id"]), |c| c["status"] == "completed").await;
    let backup = app.get("/api/v1/backup").await.expect(StatusCode::OK)[0].clone();
    let outcome =
        app.post(&format!("/api/v1/backup/{}/restore", backup["id"]), json!({})).await.expect(StatusCode::OK);
    assert!(outcome["message"].as_str().unwrap().contains("Restart Mediarr"), "{outcome}");

    let required = app.get("/api/v1/system/status").await.expect(StatusCode::OK)["restartRequired"].clone();
    match mediarr_testkit::backend_under_test() {
        Backend::Postgres => {
            assert!(
                required["reason"].as_str().unwrap().contains(backup["name"].as_str().unwrap()),
                "{required}"
            );
            for (method, path, body) in [
                (Method::POST, "/api/v1/tag", json!({ "label": "after" })),
                (Method::POST, "/api/v1/command", json!({ "name": "Backup", "body": { "kind": "manual" } })),
                (Method::PUT, "/api/v1/task/Housekeeping", json!({ "intervalSecs": 7200 })),
                (Method::PUT, "/api/v1/settings/history", json!({ "commandHistoryDays": 9 })),
            ] {
                let refused = app.send(App::request(method.clone(), path, Some(&body))).await;
                assert_eq!(refused.error(StatusCode::CONFLICT), "conflict", "{method} {path}");
                assert!(refused.json()["message"].as_str().unwrap().contains("until Mediarr is restarted"));
            }
            // Reading goes on.
            assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK), json!([]));
        }
        Backend::Sqlite => {
            assert_eq!(required, Value::Null);
            app.post("/api/v1/tag", json!({ "label": "until-the-restart" }))
                .await
                .expect(StatusCode::CREATED);
        }
    }

    // After the restart everything is open again, and a new backup is made.
    let app = app.restart(mediarr_server::media_modules()).await;
    assert_eq!(app.get("/api/v1/system/status").await.expect(StatusCode::OK)["restartRequired"], Value::Null);
    assert_eq!(app.get("/api/v1/tag").await.expect(StatusCode::OK), json!([]), "the restored data");
    let made = app.get(&format!("/api/v1/command/{}", asked["id"])).await.expect(StatusCode::OK);
    assert_eq!(made["status"], "orphaned", "{made}");
    let again = app
        .post("/api/v1/command", json!({ "name": "Backup", "body": { "kind": "manual" } }))
        .await
        .expect(StatusCode::CREATED);
    assert_ne!(again["id"], asked["id"]);
    app.until(&format!("/api/v1/command/{}", again["id"]), |c| c["status"] == "completed").await;
    assert_eq!(app.get("/api/v1/backup").await.expect(StatusCode::OK).as_array().unwrap().len(), 2);
    app.stop().await;
}
