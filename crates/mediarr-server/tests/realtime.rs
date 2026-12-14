//! The realtime channel, over a real socket.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests open local sockets.

use std::time::Duration;

use axum::http::{Method, StatusCode};
use futures_util::StreamExt;
use mediarr_apptest::App;
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::{self, Message};

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

async fn connect(
    address: std::net::SocketAddr,
    path: &str,
    headers: &[(&'static str, &str)],
) -> Result<Socket, tungstenite::Error> {
    let mut request = format!("ws://{address}{path}").into_client_request().unwrap();
    for (name, value) in headers {
        request.headers_mut().insert(*name, value.parse().unwrap());
    }
    tokio_tungstenite::connect_async(request).await.map(|(socket, _)| socket)
}

/// The next message that carries data, as JSON.
async fn next(socket: &mut Socket) -> Value {
    loop {
        let message = tokio::time::timeout(Duration::from_secs(20), socket.next())
            .await
            .expect("a message within 20 seconds")
            .expect("the channel is open")
            .expect("a well-formed message");
        match message {
            Message::Text(text) => return serde_json::from_str(text.as_str()).unwrap(),
            Message::Ping(_) | Message::Pong(_) => continue,
            other => panic!("unexpected message {other:?}"),
        }
    }
}

#[tokio::test]
async fn changes_arrive_on_the_channel_as_they_happen() {
    let app = App::start().await;
    let address = app.listen().await;
    let mut socket = connect(address, "/api/v1/events", &[]).await.unwrap();
    assert_eq!(
        next(&mut socket).await,
        json!({ "type": "hello", "version": env!("CARGO_PKG_VERSION"), "safeMode": false })
    );

    let tag = app.post("/api/v1/tag", json!({ "label": "live" })).await.expect(StatusCode::CREATED);
    // Other things happen at start (the health check runs); the tag's event is among them, in order.
    let created = loop {
        let frame = next(&mut socket).await;
        assert_eq!(frame["type"], "event", "{frame}");
        if frame["resource"] == "tag" {
            break frame;
        }
    };
    assert_eq!((&created["action"], &created["id"], &created["body"]), (&json!("created"), &tag["id"], &tag));
    assert!(created["at"].as_str().unwrap().parse::<chrono::DateTime<chrono::Utc>>().is_ok());

    app.delete(&format!("/api/v1/tag/{}", tag["id"])).await.expect(StatusCode::NO_CONTENT);
    let deleted = loop {
        let frame = next(&mut socket).await;
        if frame["resource"] == "tag" {
            break frame;
        }
    };
    assert_eq!(
        (&deleted["action"], &deleted["id"], &deleted["body"]),
        (&json!("deleted"), &tag["id"], &Value::Null)
    );
    assert!(deleted["seq"].as_u64().unwrap() > created["seq"].as_u64().unwrap());

    // A command shows its whole life: queued, started, finished.
    let command =
        app.post("/api/v1/command", json!({ "name": "Housekeeping" })).await.expect(StatusCode::CREATED);
    let mut seen = Vec::new();
    while seen.last().map(String::as_str) != Some("completed") {
        let frame = next(&mut socket).await;
        if frame["resource"] == "command" && frame["id"] == command["id"] {
            seen.push(frame["body"]["status"].as_str().unwrap().to_string());
        }
    }
    seen.dedup();
    assert_eq!(seen, vec!["queued", "started", "completed"]);

    // Two listeners get the same events.
    let mut second = connect(address, "/api/v1/events", &[]).await.unwrap();
    assert_eq!(next(&mut second).await["type"], "hello");
    let other = app.post("/api/v1/tag", json!({ "label": "both" })).await.expect(StatusCode::CREATED);
    for socket in [&mut socket, &mut second] {
        let frame = loop {
            let frame = next(socket).await;
            if frame["resource"] == "tag" {
                break frame;
            }
        };
        assert_eq!(frame["body"], other);
    }
    app.stop().await;
}

/// Browsers let any page open a WebSocket to any server. This one only talks to its own pages.
#[tokio::test]
async fn pages_of_other_sites_cannot_listen() {
    let app = App::start().await;
    let address = app.listen().await;
    let own = format!("http://{address}");
    for headers in [
        &[("origin", "http://evil.example")][..],
        &[("origin", "null")][..],
        &[("origin", own.as_str()), ("sec-fetch-site", "cross-site")][..],
        &[("host", "evil.example")][..],
    ] {
        match connect(address, "/api/v1/events", headers).await {
            Err(tungstenite::Error::Http(response)) => {
                assert!(
                    matches!(response.status().as_u16(), 403 | 421),
                    "{headers:?}: {}",
                    response.status()
                );
            }
            other => panic!("{headers:?}: expected a refusal, got {:?}", other.map(|_| "a connection")),
        }
    }
    let mut socket = connect(address, "/api/v1/events", &[("origin", own.as_str())]).await.unwrap();
    assert_eq!(next(&mut socket).await["type"], "hello");
    // A plain request to the channel's address is turned away as its description says: 400,
    // in plain text that says what is missing, not in the shape of other errors.
    let plain = app.get("/api/v1/events").await;
    assert_eq!(plain.status, StatusCode::BAD_REQUEST);
    assert!(plain.headers["content-type"].to_str().unwrap().starts_with("text/plain"), "{:?}", plain.headers);
    assert!(serde_json::from_slice::<Value>(&plain.body).is_err(), "{}", plain.text());
    assert!(plain.text().to_lowercase().contains("upgrade"), "{}", plain.text());
    app.stop().await;
}

/// A client that reads too slowly is not allowed to hold events back for everyone: it is told
/// that it missed some, and carries on from there.
#[tokio::test]
async fn a_listener_that_falls_behind_is_told_to_catch_up() {
    let app = App::start().await;
    let address = app.listen().await;
    let mut socket = connect(address, "/api/v1/events", &[]).await.unwrap();
    assert_eq!(next(&mut socket).await["type"], "hello");

    // Read up to a marker, so that everything before the flood is known to have arrived.
    let first = app.core.events().publish("flood", mediarr_core::events::Action::Sync, None, &Value::Null);
    while next(&mut socket).await["seq"] != first.seq {}

    // Far more than the socket and the channel's buffer hold, while nobody reads.
    let filler = "x".repeat(64 * 1024);
    for n in 0..6000 {
        app.core.events().publish("flood", mediarr_core::events::Action::Updated, Some(n), &filler);
        if n % 256 == 0 {
            tokio::task::yield_now().await;
        }
    }
    let last = app.core.events().publish("flood", mediarr_core::events::Action::Sync, None, &Value::Null);
    // Whatever else happened in between is part of the stream too.
    let between = last.seq - first.seq - 1;
    assert!(between >= 6000);

    let (mut delivered, mut skipped, mut previous) = (0u64, 0u64, first.seq);
    loop {
        let frame = next(&mut socket).await;
        match frame["type"].as_str().unwrap() {
            "resync" => skipped += frame["skipped"].as_u64().unwrap(),
            "event" => {
                let seq = frame["seq"].as_u64().unwrap();
                assert!(seq > previous, "events arrive in order");
                previous = seq;
                if seq == last.seq {
                    break;
                }
                delivered += 1;
            }
            other => panic!("unexpected frame type {other}"),
        }
    }
    assert!(skipped > 0, "the listener was never told that it missed events");
    assert_eq!(delivered + skipped, between, "every event was either delivered or counted as missed");
    app.stop().await;
}

/// A command that runs until it is cancelled, so that there is something to cancel.
struct WaitToBeCancelled;

#[async_trait::async_trait]
impl mediarr_core::commands::CommandHandler for WaitToBeCancelled {
    fn name(&self) -> &'static str {
        "WaitToBeCancelled"
    }

    async fn run(
        &self,
        ctx: &mediarr_core::commands::CommandContext,
        _body: Value,
    ) -> Result<Option<String>, String> {
        ctx.cancelled().await;
        Ok(None)
    }
}

/// Listens on the channel and checks what each change sends.
struct Watch<'a> {
    app: &'a App,
    socket: Socket,
    marks: i64,
    /// The operations that were made, with what they were seen to announce.
    covered: std::collections::BTreeMap<String, String>,
}

impl Watch<'_> {
    /// Makes one call of `operation` and requires a frame for `resource` (with `id`, when it is
    /// given) to follow it. Everything before the call is read first, up to a mark of its own,
    /// so that nothing sent before counts.
    async fn call(
        &mut self,
        operation: &str,
        method: Method,
        path: &str,
        body: Option<Value>,
        status: StatusCode,
        resource: &str,
        id: Option<&Value>,
    ) -> Value {
        self.marks += 1;
        let mark = self.app.core.events().publish(
            "mark",
            mediarr_core::events::Action::Sync,
            Some(self.marks),
            &Value::Null,
        );
        while next(&mut self.socket).await["seq"] != mark.seq {}
        let reply =
            self.app.send(App::request(method.clone(), &format!("/api/v1{path}"), body.as_ref())).await;
        let answer = reply.expect(status);
        let id = id.cloned().or_else(|| answer.get("id").cloned());
        loop {
            let frame = next(&mut self.socket).await;
            if frame["type"] == "event"
                && frame["resource"] == resource
                && (id.is_none() || frame["id"].is_null() || Some(&frame["id"]) == id.as_ref())
            {
                break;
            }
        }
        self.covered.insert(operation.to_string(), resource.to_string());
        answer
    }
}

/// Every operation that changes something is followed on the channel by an event for what it
/// changed: the class of "a page shows something that changed without being told". The list
/// of operations is the served description, so an operation added later without an entry here
/// fails this test.
#[tokio::test]
async fn every_operation_that_changes_something_announces_it() {
    let app = App::start().await;
    app.core.commands().register(std::sync::Arc::new(WaitToBeCancelled)).unwrap();
    app.until("/api/v1/command?finished=0", |c| c.as_array().unwrap().is_empty()).await;
    let address = app.listen().await;
    let socket = connect(address, "/api/v1/events", &[]).await.unwrap();
    let mut w = Watch { app: &app, socket, marks: 0, covered: Default::default() };
    assert_eq!(next(&mut w.socket).await["type"], "hello");
    let (ok, created, gone) = (StatusCode::OK, StatusCode::CREATED, StatusCode::NO_CONTENT);
    let (post, put, delete) = (Method::POST, Method::PUT, Method::DELETE);

    // Tags.
    let tag = w
        .call("createTag", post.clone(), "/tag", Some(json!({ "label": "kids" })), created, "tag", None)
        .await;
    let tag_at = format!("/tag/{}", tag["id"]);
    w.call("renameTag", put.clone(), &tag_at, Some(json!({ "label": "family" })), ok, "tag", None).await;
    let spare = app.post("/api/v1/tag", json!({ "label": "spare" })).await.expect(created);
    w.call(
        "deleteTag",
        delete.clone(),
        &format!("/tag/{}", spare["id"]),
        None,
        gone,
        "tag",
        Some(&spare["id"]),
    )
    .await;

    // Root folders.
    let tv = app.folder("tv");
    let root = w
        .call(
            "addRootFolder",
            post.clone(),
            "/rootfolder",
            Some(json!({ "mediaType": "series", "path": mediarr_apptest::shown(&tv) })),
            created,
            "rootFolder",
            None,
        )
        .await;
    let films = app.folder("films");
    let lost = app
        .post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": mediarr_apptest::shown(&films) }))
        .await
        .expect(created);
    w.call(
        "deleteRootFolder",
        delete.clone(),
        &format!("/rootfolder/{}", lost["id"]),
        None,
        gone,
        "rootFolder",
        Some(&lost["id"]),
    )
    .await;

    // The library.
    let title = w
        .call(
            "addTitle",
            post.clone(),
            "/title",
            Some(json!({
                "mediaType": "series", "foreignId": "tvdb:1", "name": "The Show",
                "versions": [{ "name": "HD", "rootFolderId": root["id"] }],
                "items": [{ "kind": "season", "number": 1, "name": "Season 1" }],
            })),
            created,
            "title",
            None,
        )
        .await;
    let title_at = format!("/title/{}", title["id"]);
    w.call(
        "setTitleTags",
        put.clone(),
        &format!("{title_at}/tags"),
        Some(json!({ "tags": [tag["id"]] })),
        ok,
        "title",
        Some(&title["id"]),
    )
    .await;
    let version = w
        .call(
            "addVersion",
            post.clone(),
            &format!("{title_at}/version"),
            Some(json!({ "name": "4K", "rootFolderId": root["id"] })),
            created,
            "title",
            Some(&title["id"]),
        )
        .await;
    let version_at = format!("/version/{}", version["id"]);
    w.call(
        "updateVersion",
        put.clone(),
        &version_at,
        Some(json!({ "name": "UHD" })),
        ok,
        "title",
        Some(&title["id"]),
    )
    .await;
    let season = title["items"][0]["id"].clone();
    w.call(
        "addItems",
        post.clone(),
        &format!("{title_at}/items"),
        Some(json!({ "parentId": season, "items": [{ "kind": "episode", "number": 1, "name": "Pilot" }] })),
        created,
        "title",
        Some(&title["id"]),
    )
    .await;
    w.call(
        "setItemsMonitored",
        put.clone(),
        &format!("{version_at}/monitored"),
        Some(json!({ "itemIds": [season], "monitored": false, "withDescendants": true })),
        gone,
        "title",
        Some(&title["id"]),
    )
    .await;
    w.call("deleteVersion", delete.clone(), &version_at, None, gone, "title", Some(&title["id"])).await;
    w.call("deleteTitle", delete.clone(), &title_at, None, gone, "title", Some(&title["id"])).await;

    // Settings, commands and tasks.
    w.call(
        "putSettings",
        put.clone(),
        "/settings/history",
        Some(json!({ "commandHistoryDays": 9 })),
        ok,
        "settings/history",
        None,
    )
    .await;
    let command = w
        .call(
            "pushCommand",
            post.clone(),
            "/command",
            Some(json!({ "name": "WaitToBeCancelled" })),
            created,
            "command",
            None,
        )
        .await;
    app.until(&format!("/api/v1/command/{}", command["id"]), |c| c["status"] == "started").await;
    w.call(
        "cancelCommand",
        delete.clone(),
        &format!("/command/{}", command["id"]),
        None,
        ok,
        "command",
        Some(&command["id"]),
    )
    .await;
    w.call(
        "setTask",
        put.clone(),
        "/task/Housekeeping",
        Some(json!({ "intervalSecs": 7200 })),
        ok,
        "task",
        None,
    )
    .await;
    w.call("runTask", post.clone(), "/task/Housekeeping/run", None, created, "command", None).await;

    // Logs.
    w.call("clearLogRecords", delete.clone(), "/log", None, ok, "log", None).await;

    // Backups; the restore last, as after it nothing changes on PostgreSQL.
    let made = app.core.backups().create(mediarr_core::backups::BackupKind::Manual).await.unwrap();
    let archive = app.get(&format!("/api/v1/backup/{}/download", made.id)).await.body;
    w.marks += 1;
    let mark =
        app.core.events().publish("mark", mediarr_core::events::Action::Sync, Some(w.marks), &Value::Null);
    while next(&mut w.socket).await["seq"] != mark.seq {}
    let mut upload = App::request(Method::POST, "/api/v1/backup?name=copy.zip", None);
    upload.headers_mut().insert("content-type", "application/zip".parse().unwrap());
    *upload.body_mut() = axum::body::Body::from(archive);
    let uploaded = app.send(upload).await.expect(created);
    loop {
        let frame = next(&mut w.socket).await;
        if frame["resource"] == "backup" && frame["id"] == uploaded["id"] {
            break;
        }
    }
    w.covered.insert("uploadBackup".into(), "backup".into());
    w.call(
        "deleteBackup",
        delete.clone(),
        &format!("/backup/{}", made.id),
        None,
        gone,
        "backup",
        Some(&json!(made.id)),
    )
    .await;
    let postgres = mediarr_testkit::backend_under_test() == mediarr_db::Backend::Postgres;
    if postgres {
        // Nothing waits to be given up, and nothing changes: there is nothing to announce.
        let nothing = app.delete("/api/v1/backup/restore").await.expect(ok);
        assert_eq!(nothing["cancelled"], false);
        w.covered.insert("cancelPendingRestore".into(), "nothing changed".into());
        // The data is replaced under the running application: it says that it must be
        // restarted.
        w.call(
            "restoreBackup",
            post.clone(),
            &format!("/backup/{}/restore", uploaded["id"]),
            None,
            ok,
            "system",
            None,
        )
        .await;
    } else {
        // The restore waiting for the next start is what the backup page shows.
        w.call(
            "restoreBackup",
            post.clone(),
            &format!("/backup/{}/restore", uploaded["id"]),
            None,
            ok,
            "backup",
            None,
        )
        .await;
        let given_up =
            w.call("cancelPendingRestore", delete.clone(), "/backup/restore", None, ok, "backup", None).await;
        assert_eq!(given_up["cancelled"], true);
    }

    // Every operation of the description that is not a read was made above.
    let document = app.get("/api/v1/openapi.json").await.expect(ok);
    let mut changing = std::collections::BTreeSet::new();
    for (_, methods) in document["paths"].as_object().unwrap() {
        for (method, operation) in methods.as_object().unwrap() {
            if matches!(method.as_str(), "post" | "put" | "patch" | "delete") {
                changing.insert(operation["operationId"].as_str().unwrap().to_string());
            }
        }
    }
    let covered: std::collections::BTreeSet<String> = w.covered.keys().cloned().collect();
    assert_eq!(
        covered, changing,
        "operations checked for their announcement, against those that change something"
    );
    drop(w);
    app.stop().await;
}

/// A connection on which nothing happens is still sent a `ping` text frame at every heartbeat,
/// so that a page, which cannot see the protocol's own pings, can tell it is alive.
#[tokio::test]
async fn an_idle_connection_hears_a_ping_at_every_heartbeat() {
    let app = App::start().await;
    let every = Duration::from_millis(200);
    app.core.events().set_heartbeat(every);
    assert_eq!(app.core.events().heartbeat(), every);
    let address = app.listen().await;
    let mut socket = connect(address, "/api/v1/events", &[]).await.unwrap();
    assert_eq!(next(&mut socket).await["type"], "hello");
    let started = tokio::time::Instant::now();
    for _ in 0..3 {
        // Whatever else comes in between (the start's own commands), the next ping comes
        // within the heartbeat, with room for a slow machine.
        let deadline = tokio::time::Instant::now() + every * 5;
        loop {
            let frame = tokio::time::timeout_at(deadline, next(&mut socket))
                .await
                .expect("a ping within the heartbeat");
            if frame == json!({ "type": "ping" }) {
                break;
            }
        }
    }
    assert!(started.elapsed() >= every * 2, "three pings came in {:?}", started.elapsed());

    // The default is well inside the 75 seconds after which the interface reconnects, and a
    // ping is one of the frames the description gives.
    assert_eq!(mediarr_core::events::HEARTBEAT, Duration::from_secs(25));
    let document = app.get("/api/v1/openapi.json").await.expect(StatusCode::OK);
    let kinds: Vec<&str> = document["components"]["schemas"]["EventFrame"]["oneOf"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(|v| v["properties"]["type"]["enum"][0].as_str())
        .collect();
    assert!(kinds.contains(&"ping"), "{kinds:?}");
    drop(socket);
    app.stop().await;
}
