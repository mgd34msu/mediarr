//! The API's description of itself, held against what the server actually does.
//!
//! Three things are proved here. The description lists exactly the addresses and methods the
//! server answers on. Every operation, driven for real, answers with the status, content type
//! and body shape its description gives, and takes the request the description says it takes.
//! And the copy of the description the web interface is built from is the current one.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs, start the program and open local sockets.

mod program;
mod validator;

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use axum::body::Body;
use axum::http::{Method, Request, StatusCode, header};
use axum::response::IntoResponse;
use futures_util::StreamExt;
use http_body_util::BodyExt;
use mediarr_apptest::{App, HOST, Reply, shown};
use mediarr_core::commands::{CommandContext, CommandHandler};
use serde_json::{Value, json};
use tokio_tungstenite::tungstenite::Message;
use tracing_subscriber::layer::SubscriberExt;
use validator::{accepts, fits, problems, resolve};

const REGENERATE: &str = "run scripts/gen-api and commit what it changes";

// ----- reading the description ---------------------------------------------------------------

/// The description as the server builds it.
fn description() -> Value {
    serde_json::to_value(mediarr_server::openapi()).unwrap()
}

struct Operation<'a> {
    id: &'a str,
    method: Method,
    template: &'a str,
    spec: &'a Value,
}

fn operations(document: &Value) -> Vec<Operation<'_>> {
    let mut all = Vec::new();
    for (template, item) in document["paths"].as_object().unwrap() {
        for (key, spec) in item.as_object().unwrap() {
            // Everything else in a path item would be something this test does not look at.
            let method = match key.as_str() {
                "get" => Method::GET,
                "post" => Method::POST,
                "put" => Method::PUT,
                "patch" => Method::PATCH,
                "delete" => Method::DELETE,
                other => panic!("{template} has {other}, which this test does not know how to check"),
            };
            let id =
                spec["operationId"].as_str().unwrap_or_else(|| panic!("{key} {template} has no operationId"));
            all.push(Operation { id, method, template, spec });
        }
    }
    all
}

/// The values an address gives to a template's parameters, when the address fits the template.
fn parameters_of<'a>(template: &'a str, path: &'a str) -> Option<Vec<(&'a str, &'a str)>> {
    let (wanted, given): (Vec<&str>, Vec<&str>) = (template.split('/').collect(), path.split('/').collect());
    if wanted.len() != given.len() {
        return None;
    }
    let mut values = Vec::new();
    for (wanted, given) in wanted.into_iter().zip(given) {
        match wanted.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
            Some(name) if !given.is_empty() => values.push((name, given)),
            Some(_) => return None,
            None if wanted == given => {}
            None => return None,
        }
    }
    Some(values)
}

/// The operation an address and method belong to. A fixed address wins over a parameter, as
/// it does in the router.
fn operation_at<'a>(
    document: &'a Value,
    method: &Method,
    path: &'a str,
) -> Option<(Operation<'a>, Vec<(&'a str, &'a str)>)> {
    operations(document)
        .into_iter()
        .filter(|operation| operation.method == *method)
        .filter_map(|operation| parameters_of(operation.template, path).map(|values| (operation, values)))
        .min_by_key(|(_, values)| values.len())
}

fn parameter<'a>(operation: &Operation<'a>, place: &str, name: &str) -> Option<&'a Value> {
    operation.spec["parameters"].as_array()?.iter().find(|p| p["in"] == place && p["name"] == name)
}

/// What a piece of an address means as JSON, going by the schema it should fit.
fn from_text(schema: &Value, text: &str) -> Value {
    match schema["type"].as_str() {
        Some("integer") => text.parse::<i64>().map(Value::from).unwrap_or_else(|_| json!(text)),
        Some("boolean") => text.parse::<bool>().map(Value::from).unwrap_or_else(|_| json!(text)),
        _ => json!(text),
    }
}

fn media_type(reply: &Reply) -> Option<String> {
    let value = reply.headers.get(header::CONTENT_TYPE)?.to_str().unwrap();
    Some(value.split(';').next().unwrap().trim().to_string())
}

// ----- exchanges checked against the description ----------------------------------------------

/// Sends requests to the application and holds each exchange against the description.
struct Exchanges<'a> {
    app: &'a App,
    document: &'a Value,
    /// Operation and status of every exchange that was checked.
    answered: RefCell<BTreeSet<(String, u16)>>,
    /// Operation and name of every query parameter used in an exchange that succeeded.
    queried: RefCell<BTreeSet<(String, String)>>,
}

impl<'a> Exchanges<'a> {
    fn new(app: &'a App, document: &'a Value) -> Self {
        Self { app, document, answered: RefCell::default(), queried: RefCell::default() }
    }

    /// One exchange with a JSON body or none. `target` is the address below `/api/v1`.
    ///
    /// When the answer is expected to be anything but "the body has the wrong shape", the
    /// request must be one the description allows: parameters and body fit their schemas. A
    /// body that is expected to be turned away for its shape must not fit: the description
    /// would have told the caller.
    #[track_caller]
    fn call<'s>(
        &'s self,
        operation: &'s str,
        method: Method,
        target: &'s str,
        body: Option<Value>,
        expect: StatusCode,
    ) -> impl Future<Output = Value> + 's {
        let caller = std::panic::Location::caller();
        async move {
            let (path, query) = target.split_once('?').unwrap_or((target, ""));
            let (described, values) = operation_at(self.document, &method, path)
                .unwrap_or_else(|| panic!("{method} {path} is not described (called at {caller})"));
            let what = format!("{operation}: {method} {target} (called at {caller})");
            if expect.is_success() {
                for (name, text) in values {
                    let schema = &parameter(&described, "path", name)
                        .unwrap_or_else(|| panic!("{what}: the path parameter {name} is not described"))["schema"];
                    let wrong = problems(self.document, schema, &from_text(schema, text));
                    assert!(wrong.is_empty(), "{what}: path parameter {name}={text}: {wrong:?}");
                }
                for (name, text) in
                    query.split('&').filter(|pair| !pair.is_empty()).map(|pair| pair.split_once('=').unwrap())
                {
                    let schema = &parameter(&described, "query", name)
                        .unwrap_or_else(|| panic!("{what}: the query parameter {name} is not described"))["schema"];
                    let wrong = problems(self.document, schema, &from_text(schema, text));
                    assert!(wrong.is_empty(), "{what}: query parameter {name}={text}: {wrong:?}");
                    self.queried.borrow_mut().insert((operation.to_string(), name.to_string()));
                }
            }
            let schema = &described.spec["requestBody"]["content"]["application/json"]["schema"];
            match &body {
                Some(body) => {
                    assert!(!schema.is_null(), "{what}: a body was sent, but the description has none");
                    if expect == StatusCode::UNPROCESSABLE_ENTITY {
                        assert!(
                            !accepts(self.document, schema, body),
                            "{what}: the description allows this body, yet it should be turned away for its shape"
                        );
                    } else {
                        // Strictly: a field the description does not have is a mistake here,
                        // even where the server would let it pass.
                        let wrong = problems(self.document, schema, body);
                        assert!(wrong.is_empty(), "{what}: the body does not fit the description: {wrong:?}");
                    }
                }
                None => assert!(
                    !(expect.is_success() && described.spec["requestBody"]["required"] == true),
                    "{what}: the description requires a body"
                ),
            }
            let request = App::request(method, &format!("/api/v1{target}"), body.as_ref());
            self.check(operation, request, expect, caller).await
        }
    }

    /// One exchange with a request built by hand; only the answer is held against the
    /// description.
    #[track_caller]
    fn answer<'s>(
        &'s self,
        operation: &'s str,
        request: Request<Body>,
        expect: StatusCode,
    ) -> impl Future<Output = Value> + 's {
        self.check(operation, request, expect, std::panic::Location::caller())
    }

    async fn check(
        &self,
        operation: &str,
        request: Request<Body>,
        expect: StatusCode,
        caller: &std::panic::Location<'_>,
    ) -> Value {
        let method = request.method().clone();
        let path = request.uri().path().strip_prefix("/api/v1").expect("an API address").to_string();
        let what = format!("{operation}: {method} {path} (called at {caller})");
        let (described, _) =
            operation_at(self.document, &method, &path).unwrap_or_else(|| panic!("{what}: not described"));
        assert_eq!(described.id, operation, "{what}: the description calls this operation something else");

        let reply = self.app.send(request).await;
        assert_eq!(reply.status, expect, "{what}: {}", String::from_utf8_lossy(&reply.body));
        let answer = self.held_against(&described, &reply, &what);
        self.answered.borrow_mut().insert((operation.to_string(), reply.status.as_u16()));
        answer
    }

    /// The reply's body, after checking status, content type and body against what the
    /// description gives for that status.
    fn held_against(&self, described: &Operation<'_>, reply: &Reply, what: &str) -> Value {
        let status = reply.status.as_u16();
        let response = &described.spec["responses"][status.to_string()];
        assert!(response.is_object(), "{what}: the description does not mention the answer {status}");
        let Some(content) = response["content"].as_object() else {
            assert!(
                reply.body.is_empty(),
                "{what}: {status} is described without a body, but one came: {}",
                reply.text()
            );
            return Value::Null;
        };
        assert_eq!(content.len(), 1, "{what}: this test expects one kind of content per answer");
        let (kind, media) = content.iter().next().unwrap();
        assert_eq!(
            media_type(reply).as_deref(),
            Some(kind.as_str()),
            "{what}: content type of the {status} answer"
        );
        let body = match kind.as_str() {
            "application/json" => reply.json(),
            "text/plain" => Value::String(reply.text()),
            // Bytes, described as such; what a zip archive is, the description leaves to its name.
            "application/zip" => {
                let schema = match media["schema"]["$ref"].as_str() {
                    Some(name) => &self.document["components"]["schemas"][name.rsplit('/').next().unwrap()],
                    None => &media["schema"],
                };
                assert_eq!(
                    (&schema["type"], &schema["format"]),
                    (&json!("string"), &json!("binary")),
                    "{what}"
                );
                assert!(reply.body.starts_with(b"PK"), "{what}: the answer is not a zip archive");
                return Value::Null;
            }
            other => panic!("{what}: this test does not know how to read {other}"),
        };
        let wrong = problems(self.document, &media["schema"], &body);
        assert!(
            wrong.is_empty(),
            "{what}: the {status} answer does not fit its description: {wrong:#?}\n{body:#}"
        );
        body
    }
}

/// A command that runs until it is cancelled, so that there is something to cancel.
struct WaitToBeCancelled;

#[async_trait::async_trait]
impl CommandHandler for WaitToBeCancelled {
    fn name(&self) -> &'static str {
        "WaitToBeCancelled"
    }

    async fn run(&self, ctx: &CommandContext, _body: Value) -> Result<Option<String>, String> {
        ctx.cancelled().await;
        Ok(None)
    }
}

/// Reports through the application's stored log, as the running program's logging does.
fn reporting(app: &App, report: impl FnOnce()) {
    let subscriber = tracing_subscriber::registry().with(app.core.log_layer());
    tracing::subscriber::with_default(subscriber, report);
}

type Socket = tokio_tungstenite::WebSocketStream<tokio_tungstenite::MaybeTlsStream<tokio::net::TcpStream>>;

/// The next message that carries data, as JSON.
async fn next_frame(socket: &mut Socket) -> Value {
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

/// Every operation is driven for real, and each exchange must be what the description says:
/// the request fits the described parameters and body, the answer has a described status, the
/// described content type and a body that fits the schema given for that status.
#[tokio::test]
async fn every_operation_answers_as_described() {
    let app = App::start().await;
    app.core.commands().register(Arc::new(WaitToBeCancelled)).unwrap();
    let document = description();
    let api = Exchanges::new(&app, &document);
    let (ok, created, gone) = (StatusCode::OK, StatusCode::CREATED, StatusCode::NO_CONTENT);
    let (invalid, missing, conflict, misshapen) = (
        StatusCode::BAD_REQUEST,
        StatusCode::NOT_FOUND,
        StatusCode::CONFLICT,
        StatusCode::UNPROCESSABLE_ENTITY,
    );
    let (get, post, put, delete) = (Method::GET, Method::POST, Method::PUT, Method::DELETE);

    // System.
    assert_eq!(api.call("ping", get.clone(), "/ping", None, ok).await, json!({ "status": "OK" }));
    let status = api.call("getSystemStatus", get.clone(), "/system/status", None, ok).await;
    let types = api.call("listMediaTypes", get.clone(), "/mediatype", None, ok).await;
    assert_eq!(status["mediaTypes"], types);
    assert_eq!(types.as_array().unwrap().len(), 3);
    assert_eq!(api.call("getOpenApi", get.clone(), "/openapi.json", None, ok).await, document);

    // Tags, and every kind of refusal.
    let kids = api.call("createTag", post.clone(), "/tag", Some(json!({ "label": "Kids" })), created).await;
    let spare = api.call("createTag", post.clone(), "/tag", Some(json!({ "label": "spare" })), created).await;
    let (kids_at, spare_at) = (format!("/tag/{}", kids["id"]), format!("/tag/{}", spare["id"]));
    let refused =
        api.call("createTag", post.clone(), "/tag", Some(json!({ "label": "kids" })), conflict).await;
    assert_eq!(refused["code"], "conflict");
    let refused =
        api.call("createTag", post.clone(), "/tag", Some(json!({ "label": "no spaces" })), invalid).await;
    assert_eq!(refused["code"], "invalid");
    let refused = api.call("createTag", post.clone(), "/tag", Some(json!({ "label": 7 })), misshapen).await;
    assert_eq!(refused["code"], "invalid");
    api.call("createTag", post.clone(), "/tag", Some(json!({ "label": "a", "extra": true })), misshapen)
        .await;
    let refused = api.call("getTag", get.clone(), "/tag/999999", None, missing).await;
    assert_eq!(refused["code"], "not_found");
    api.call("getTag", get.clone(), "/tag/not-a-number", None, missing).await;

    let mut other_site = App::request(Method::POST, "/api/v1/tag", Some(&json!({ "label": "theirs" })));
    other_site.headers_mut().insert(header::ORIGIN, "http://evil.example".parse().unwrap());
    let refused = api.answer("createTag", other_site, StatusCode::FORBIDDEN).await;
    assert_eq!(refused["code"], "refused");
    let unannounced = Request::post("/api/v1/tag")
        .header(header::HOST, HOST)
        .body(Body::from("{\"label\":\"x\"}"))
        .unwrap();
    api.answer("createTag", unannounced, StatusCode::UNSUPPORTED_MEDIA_TYPE).await;
    let mut broken = App::request(Method::POST, "/api/v1/tag", Some(&json!({})));
    *broken.body_mut() = Body::from("{\"label\": ");
    api.answer("createTag", broken, invalid).await;
    let huge =
        App::request(Method::POST, "/api/v1/tag", Some(&json!({ "label": "x".repeat(3 * 1024 * 1024) })));
    api.answer("createTag", huge, StatusCode::PAYLOAD_TOO_LARGE).await;

    let renamed = api.call("renameTag", put.clone(), &kids_at, Some(json!({ "label": "family" })), ok).await;
    assert_eq!(renamed["label"], "family");
    assert_eq!(api.call("getTag", get.clone(), &kids_at, None, ok).await["label"], "family");
    api.call("renameTag", put.clone(), &kids_at, Some(json!({ "label": "spare" })), conflict).await;
    assert_eq!(api.call("listTags", get.clone(), "/tag", None, ok).await.as_array().unwrap().len(), 2);
    api.call("deleteTag", delete.clone(), &spare_at, None, gone).await;
    api.call("deleteTag", delete.clone(), &spare_at, None, missing).await;

    // Root folders and disk space.
    let tv = app.folder("tv");
    std::fs::create_dir(tv.join("Not Tracked")).unwrap();
    let root = api
        .call(
            "addRootFolder",
            post.clone(),
            "/rootfolder",
            Some(json!({ "mediaType": "series", "path": shown(&tv) })),
            created,
        )
        .await;
    assert_eq!(root["unmappedFolders"][0]["name"], "Not Tracked");
    let root_at = format!("/rootfolder/{}", root["id"]);
    api.call(
        "addRootFolder",
        post.clone(),
        "/rootfolder",
        Some(json!({ "mediaType": "series", "path": shown(&tv) })),
        conflict,
    )
    .await;
    let films = app.folder("films");
    let lost = api
        .call(
            "addRootFolder",
            post.clone(),
            "/rootfolder",
            Some(json!({ "mediaType": "movie", "path": shown(&films), "name": null })),
            created,
        )
        .await;
    let listed = api.call("listRootFolders", get.clone(), "/rootfolder?mediaType=series", None, ok).await;
    assert_eq!(listed.as_array().unwrap().len(), 1);
    let with_unmapped = api.call("listRootFolders", get.clone(), "/rootfolder?unmapped=true", None, ok).await;
    let tracked = with_unmapped.as_array().unwrap().iter().find(|r| r["id"] == root["id"]).unwrap();
    assert_eq!(tracked["unmappedFolders"][0]["name"], "Not Tracked");
    api.call("listRootFolders", get.clone(), "/rootfolder?mediaType=book", None, invalid).await;
    assert_eq!(api.call("getRootFolder", get.clone(), &root_at, None, ok).await["path"], shown(&tv));
    assert!(
        !api.call("listDiskSpace", get.clone(), "/diskspace", None, ok).await.as_array().unwrap().is_empty()
    );

    // A folder that disappears is a health issue once the check has run.
    std::fs::remove_dir(&films).unwrap();
    // A folder that cannot be read has no sizes: the description must allow that too.
    let unreadable =
        api.call("getRootFolder", get.clone(), &format!("/rootfolder/{}", lost["id"]), None, ok).await;
    assert!(unreadable["freeSpace"].is_null() && unreadable["accessible"] == false, "{unreadable}");
    let check = api.call("runTask", post.clone(), "/task/CheckHealth/run", None, created).await;
    app.until(&format!("/api/v1/command/{}", check["id"]), |c| c["status"] == "completed").await;
    let issues = api.call("listHealthIssues", get.clone(), "/health", None, ok).await;
    assert_eq!(issues.as_array().unwrap().len(), 1, "{issues}");
    api.call("deleteRootFolder", delete.clone(), &format!("/rootfolder/{}", lost["id"]), None, gone).await;

    // Settings: the address is described for any section; each known section has its own schema.
    let sections = api.call("listSettingsSections", get.clone(), "/settings", None, ok).await;
    assert_eq!(sections, json!(["backup", "history", "logs"]));
    for (section, schema, change) in [
        ("backup", "BackupSettings", json!({ "intervalDays": 3 })),
        ("history", "HistorySettings", json!({ "commandHistoryDays": 30 })),
        ("logs", "LogSettings", json!({ "databaseLevel": "debug", "filesKept": 3 })),
    ] {
        let schema = &document["components"]["schemas"][schema];
        assert!(schema.is_object(), "the settings section {section} has no schema among the components");
        let at = format!("/settings/{section}");
        let stored = api.call("getSettings", get.clone(), &at, None, ok).await;
        assert_eq!(problems(&document, schema, &stored), Vec::<String>::new(), "{section} as read");
        // A section is written whole or in part; both are what its schema describes.
        assert_eq!(problems(&document, schema, &change), Vec::<String>::new(), "{section} as written");
        let saved = api.call("putSettings", put.clone(), &at, Some(change.clone()), ok).await;
        assert_eq!(problems(&document, schema, &saved), Vec::<String>::new(), "{section} as saved");
        let defaults: BTreeMap<&String, &Value> =
            schema["properties"].as_object().unwrap().iter().map(|(name, p)| (name, &p["default"])).collect();
        let fresh = api.call("putSettings", put.clone(), &at, Some(json!({})), ok).await;
        assert_eq!(
            json!(defaults),
            fresh,
            "{section}: what a field left out becomes is the default its schema gives"
        );
    }
    api.call(
        "putSettings",
        put.clone(),
        "/settings/history",
        Some(json!({ "commandHistoryDays": 0 })),
        invalid,
    )
    .await;
    api.call("getSettings", get.clone(), "/settings/nonsense", None, missing).await;
    api.call("putSettings", put.clone(), "/settings/nonsense", Some(json!({})), missing).await;

    // Commands.
    let names = api.call("listCommandNames", get.clone(), "/command/names", None, ok).await;
    assert!(names.as_array().unwrap().contains(&json!("Housekeeping")));
    let queued = api
        .call(
            "pushCommand",
            post.clone(),
            "/command",
            Some(json!({ "name": "Housekeeping", "body": {}, "priority": "high" })),
            created,
        )
        .await;
    let command_at = format!("/command/{}", queued["id"]);
    app.until(&format!("/api/v1{command_at}"), |c| c["status"] == "completed").await;
    let done = api.call("getCommand", get.clone(), &command_at, None, ok).await;
    assert!(
        done["endedAt"].is_string() && done["durationMs"].is_number() && done["message"].is_string(),
        "{done}"
    );
    api.call("pushCommand", post.clone(), "/command", Some(json!({ "name": "Nonsense" })), invalid).await;
    api.call(
        "pushCommand",
        post.clone(),
        "/command",
        Some(json!({ "name": "Housekeeping", "priority": "urgent" })),
        misshapen,
    )
    .await;
    api.call("cancelCommand", delete.clone(), &command_at, None, conflict).await;
    let waiting = api
        .call("pushCommand", post.clone(), "/command", Some(json!({ "name": "WaitToBeCancelled" })), created)
        .await;
    let waiting_at = format!("/command/{}", waiting["id"]);
    let cancelling = api.call("cancelCommand", delete.clone(), &waiting_at, None, ok).await;
    assert_eq!(cancelling["id"], waiting["id"]);
    app.until(&format!("/api/v1{waiting_at}"), |c| c["status"] == "cancelled").await;
    api.call("getCommand", get.clone(), &waiting_at, None, ok).await;
    let listed = api.call("listCommands", get.clone(), "/command?finished=5", None, ok).await;
    assert!(listed.as_array().unwrap().iter().any(|c| c["id"] == queued["id"]));
    api.call("listCommands", get.clone(), "/command?finished=many", None, invalid).await;
    api.call("getCommand", get.clone(), "/command/999999", None, missing).await;

    // Tasks.
    let tasks = api.call("listTasks", get.clone(), "/task", None, ok).await;
    assert!(tasks.as_array().unwrap().iter().any(|t| t["name"] == "Housekeeping"));
    api.call("getTask", get.clone(), "/task/Housekeeping", None, ok).await;
    let changed = api
        .call("setTask", put.clone(), "/task/Housekeeping", Some(json!({ "intervalSecs": 7200 })), ok)
        .await;
    assert_eq!(changed["intervalSecs"], 7200);
    api.call("setTask", put.clone(), "/task/Housekeeping", Some(json!({ "intervalSecs": 60 })), invalid)
        .await;
    api.call("setTask", put.clone(), "/task/Housekeeping", Some(json!({})), misshapen).await;
    api.call("getTask", get.clone(), "/task/Nonsense", None, missing).await;
    api.call("runTask", post.clone(), "/task/Nonsense/run", None, missing).await;
    let ran = app
        .until("/api/v1/task/CheckHealth", |t| !t["lastStart"].is_null() && !t["lastDurationMs"].is_null())
        .await;
    assert!(ran["lastExecution"].is_string(), "{ran}");
    api.call("getTask", get.clone(), "/task/CheckHealth", None, ok).await;

    // Logs.
    reporting(
        &app,
        || tracing::warn!(target: "mediarr::import", title = "Heat", size = 7, "Imported a film"),
    );
    let records = api
        .call("listLogRecords", get.clone(), "/log?page=1&pageSize=10&minLevel=warn&search=film", None, ok)
        .await;
    assert_eq!(records["records"][0]["fields"], json!({ "title": "Heat", "size": 7 }), "{records}");
    api.call("listLogRecords", get.clone(), "/log?minLevel=loud", None, invalid).await;
    let files = api.call("listLogFiles", get.clone(), "/log/file", None, ok).await;
    assert_eq!(files[0]["name"], "mediarr.log");
    let text = api.call("getLogFile", get.clone(), "/log/file/mediarr.log", None, ok).await;
    assert!(text.as_str().unwrap().contains("Imported a film"), "{text}");
    api.call("getLogFile", get.clone(), "/log/file/nothing.log", None, missing).await;
    let cleared = api.call("clearLogRecords", delete.clone(), "/log", None, ok).await;
    assert!(cleared["removed"].as_u64().unwrap() >= 1);

    // The library.
    let new = json!({
        "mediaType": "series",
        "foreignId": "tvdb:1",
        "name": "The Show",
        "sortName": null,
        "year": 2020,
        "overview": "Things happen.",
        "data": { "network": "One" },
        "tags": [kids["id"]],
        "versions": [{ "name": "HD", "rootFolderId": root["id"], "folder": null, "profileId": null, "monitored": true }],
        "items": [{
            "kind": "season", "number": 1, "name": "Season 1", "foreignId": "tvdb:s1", "data": {},
            "children": [{ "kind": "episode", "number": 1, "name": "Pilot" }],
        }],
    });
    let title = api.call("addTitle", post.clone(), "/title", Some(new.clone()), created).await;
    let title_at = format!("/title/{}", title["id"]);
    assert_eq!((title["items"].as_array().unwrap().len(), title["tags"].clone()), (2, json!([kids["id"]])));
    api.call("addTitle", post.clone(), "/title", Some(new), conflict).await;
    let details = api.call("listTagDetails", get.clone(), "/tag/detail", None, ok).await;
    assert_eq!(details[0]["usage"], json!({ "title": [title["id"]] }), "{details}");
    let minimal = json!({ "mediaType": "series", "foreignId": "tvdb:2", "name": "Bare", "versions": [{ "name": "HD", "rootFolderId": root["id"] }] });
    let bare = api.call("addTitle", post.clone(), "/title", Some(minimal), created).await;
    assert!(bare["year"].is_null() && bare["overview"].is_null(), "{bare}");
    api.call(
        "addTitle",
        post.clone(),
        "/title",
        Some(json!({ "mediaType": "series", "name": "No id", "versions": [] })),
        misshapen,
    )
    .await;
    assert_eq!(api.call("countTitles", get.clone(), "/library/counts", None, ok).await["series"], 2);
    let page = api
        .call(
            "listTitles",
            get.clone(),
            "/library/series?page=1&pageSize=10&sortBy=added&descending=true&search=show",
            None,
            ok,
        )
        .await;
    assert_eq!((page["total"].clone(), page["records"][0]["id"].clone()), (json!(1), title["id"].clone()));
    api.call("listTitles", get.clone(), "/library/book", None, missing).await;
    api.call("listTitles", get.clone(), "/library/series?sortBy=size", None, invalid).await;
    api.call("getTitle", get.clone(), &title_at, None, ok).await;
    let untagged = api
        .call("setTitleTags", put.clone(), &format!("{title_at}/tags"), Some(json!({ "tags": [] })), ok)
        .await;
    assert_eq!(untagged["tags"], json!([]));
    api.call(
        "setTitleTags",
        put.clone(),
        &format!("{title_at}/tags"),
        Some(json!({ "tags": [999999] })),
        invalid,
    )
    .await;
    // Profiles do not exist yet: a number for one is refused, so none is stored that would
    // later point at nothing.
    let refused = api
        .call(
            "addVersion",
            post.clone(),
            &format!("{title_at}/version"),
            Some(json!({ "name": "4K", "rootFolderId": root["id"], "profileId": 4 })),
            misshapen,
        )
        .await;
    assert!(refused["message"].as_str().unwrap().contains("profiles do not exist yet"), "{refused}");
    let second = api
        .call(
            "addVersion",
            post.clone(),
            &format!("{title_at}/version"),
            Some(json!({ "name": "4K", "rootFolderId": root["id"], "profileId": null })),
            created,
        )
        .await;
    let version_at = format!("/version/{}", second["id"]);
    api.call(
        "addVersion",
        post.clone(),
        &format!("{title_at}/version"),
        Some(json!({ "name": "4k", "rootFolderId": root["id"] })),
        conflict,
    )
    .await;
    api.call(
        "addVersion",
        post.clone(),
        "/title/999999/version",
        Some(json!({ "name": "4K", "rootFolderId": root["id"] })),
        missing,
    )
    .await;
    let changed = api
        .call(
            "updateVersion",
            put.clone(),
            &version_at,
            Some(json!({ "name": "UHD", "profileId": null, "monitored": false })),
            ok,
        )
        .await;
    assert_eq!(
        (&changed["name"], &changed["profileId"], &changed["monitored"]),
        (&json!("UHD"), &Value::Null, &json!(false))
    );
    // Nothing given changes nothing; a profile cannot be given yet.
    api.call("updateVersion", put.clone(), &version_at, Some(json!({ "profileId": 9 })), misshapen).await;
    assert_eq!(api.call("updateVersion", put.clone(), &version_at, Some(json!({})), ok).await, changed);
    api.call("updateVersion", put.clone(), &version_at, Some(json!({ "name": "HD" })), conflict).await;
    let season =
        title["items"].as_array().unwrap().iter().find(|i| i["kind"] == "season").unwrap()["id"].clone();
    let grown = api
        .call(
            "addItems",
            post.clone(),
            &format!("{title_at}/items"),
            Some(json!({ "parentId": season, "items": [{ "kind": "episode", "number": 2, "name": "Second" }] })),
            created,
        )
        .await;
    assert_eq!(grown["items"].as_array().unwrap().len(), 3);
    api.call(
        "addItems",
        post.clone(),
        &format!("{title_at}/items"),
        Some(json!({ "items": [{ "kind": "episode", "name": "Lost" }] })),
        invalid,
    )
    .await;
    let monitored = json!({ "itemIds": [season], "monitored": false, "withDescendants": true });
    api.call("setItemsMonitored", put.clone(), &format!("{version_at}/monitored"), Some(monitored), gone)
        .await;
    api.call(
        "setItemsMonitored",
        put.clone(),
        &format!("{version_at}/monitored"),
        Some(json!({ "itemIds": [999999], "monitored": true })),
        invalid,
    )
    .await;
    api.call("deleteVersion", delete.clone(), &version_at, None, gone).await;
    let only = format!("/version/{}", title["versions"][0]["id"]);
    api.call("deleteVersion", delete.clone(), &only, None, conflict).await;
    api.call("deleteTitle", delete.clone(), &title_at, None, gone).await;
    api.call("getTitle", get.clone(), &title_at, None, missing).await;
    api.call("deleteTitle", delete.clone(), &title_at, None, missing).await;

    // The realtime channel: the upgrade, and each kind of message it carries.
    let frame = &document["components"]["schemas"]["EventFrame"];
    let upgrade = operation_at(&document, &Method::GET, "/events").unwrap().0;
    assert!(upgrade.spec["responses"]["101"].is_object(), "the upgrade is not described");
    assert!(upgrade.spec["description"].as_str().unwrap().contains("#/components/schemas/EventFrame"));
    let address = app.listen().await;
    let (mut socket, upgraded) =
        tokio_tungstenite::connect_async(format!("ws://{address}/api/v1/events")).await.unwrap();
    assert_eq!(upgraded.status(), StatusCode::SWITCHING_PROTOCOLS);
    api.answered.borrow_mut().insert(("connectEvents".to_string(), 101));
    let mut kinds = BTreeSet::new();
    let hello = next_frame(&mut socket).await;
    assert_eq!(problems(&document, frame, &hello), Vec::<String>::new(), "{hello}");
    kinds.insert(hello["type"].as_str().unwrap().to_string());
    api.call("deleteTag", delete.clone(), &kids_at, None, gone).await;
    let event = next_frame(&mut socket).await;
    assert_eq!(problems(&document, frame, &event), Vec::<String>::new(), "{event}");
    kinds.insert(event["type"].as_str().unwrap().to_string());
    // More at once than a listener may fall behind by, with no chance to read in between.
    for n in 0..3000 {
        app.core.events().publish(
            "flood",
            mediarr_core::events::Action::Updated,
            Some(n),
            &json!({ "n": n }),
        );
    }
    while kinds.len() < 3 {
        let next = next_frame(&mut socket).await;
        assert_eq!(problems(&document, frame, &next), Vec::<String>::new(), "{next}");
        kinds.insert(next["type"].as_str().unwrap().to_string());
    }
    assert_eq!(kinds.into_iter().collect::<Vec<_>>(), ["event", "hello", "resync"]);
    // Asking for the channel without upgrading is turned away in plain text, as described.
    let plain = api.call("connectEvents", get.clone(), "/events", None, invalid).await;
    assert!(plain.is_string(), "{plain}");
    let mut foreign = App::request(Method::GET, "/api/v1/events", None);
    foreign.headers_mut().insert(header::UPGRADE, "websocket".parse().unwrap());
    foreign.headers_mut().insert(header::ORIGIN, "http://evil.example".parse().unwrap());
    api.answer("connectEvents", foreign, StatusCode::FORBIDDEN).await;

    // Backups. Last, because a restore replaces the data everything above was about.
    let asked = api
        .call(
            "pushCommand",
            post.clone(),
            "/command",
            Some(json!({ "name": "Backup", "body": { "kind": "manual" } })),
            created,
        )
        .await;
    app.until(&format!("/api/v1/command/{}", asked["id"]), |c| c["status"] == "completed").await;
    let backups = api.call("listBackups", get.clone(), "/backup", None, ok).await;
    assert_eq!(backups.as_array().unwrap().len(), 1, "{backups}");
    let backup_at = format!("/backup/{}", backups[0]["id"]);
    let detail = api.call("getBackup", get.clone(), &backup_at, None, ok).await;
    assert_eq!(detail["manifest"]["version"], env!("CARGO_PKG_VERSION"));
    api.call("getBackup", get.clone(), "/backup/12345", None, missing).await;
    api.call("downloadBackup", get.clone(), &format!("{backup_at}/download"), None, ok).await;
    api.call("downloadBackup", get.clone(), "/backup/12345/download", None, missing).await;
    let archive = app.get(&format!("/api/v1{backup_at}/download")).await.body;
    let sending = |name: &str, bytes: Vec<u8>| {
        Request::builder()
            .method(Method::POST)
            .uri(format!("/api/v1/backup?name={name}"))
            .header(header::HOST, HOST)
            .header(header::CONTENT_TYPE, "application/zip")
            .body(Body::from(bytes))
            .unwrap()
    };
    let uploaded = api.answer("uploadBackup", sending("copy.zip", archive), created).await;
    assert_eq!(uploaded["name"], "copy.zip");
    // Sent by hand, so noted by hand: the one query parameter of the upload was used.
    api.queried.borrow_mut().insert(("uploadBackup".to_string(), "name".to_string()));
    api.answer("uploadBackup", sending("not-one.zip", b"not an archive".to_vec()), invalid).await;
    api.call("getPendingRestore", get.clone(), "/backup/restore", None, ok).await;
    let uploaded_at = format!("/backup/{}", uploaded["id"]);
    api.call("restoreBackup", post.clone(), "/backup/12345/restore", None, missing).await;
    // After a restore on PostgreSQL nothing is changed until a restart; what is to be seen of
    // deleting a backup is seen before.
    let original_at = format!("/backup/{}", backups[0]["id"]);
    api.call("deleteBackup", delete.clone(), &original_at, None, gone).await;
    api.call("deleteBackup", delete.clone(), &original_at, None, missing).await;
    let nothing = api.call("cancelPendingRestore", delete.clone(), "/backup/restore", None, ok).await;
    assert_eq!(nothing["cancelled"], false);
    let outcome = api.call("restoreBackup", post.clone(), &format!("{uploaded_at}/restore"), None, ok).await;
    assert_eq!(outcome["restartRequired"], true);
    let waiting = api.call("getPendingRestore", get.clone(), "/backup/restore", None, ok).await;
    assert_eq!(waiting.is_object(), outcome["pending"] == true, "{waiting} after {outcome}");
    if outcome["pending"] == true {
        let given_up = api.call("cancelPendingRestore", delete.clone(), "/backup/restore", None, ok).await;
        assert_eq!(given_up["cancelled"], true);
    } else {
        api.call("cancelPendingRestore", delete.clone(), "/backup/restore", None, conflict).await;
        let status = api.call("getSystemStatus", get.clone(), "/system/status", None, ok).await;
        assert!(status["restartRequired"].is_object(), "{status}");
    }

    // Nothing was left out: every operation answered with success at least once, every
    // described query parameter was used, and each kind of refusal was seen and described.
    let answered = api.answered.borrow().clone();
    let succeeded: BTreeSet<&str> =
        answered.iter().filter(|(_, status)| *status < 300).map(|(id, _)| id.as_str()).collect();
    let described: BTreeSet<&str> = operations(&document).iter().map(|o| o.id).collect();
    assert_eq!(
        succeeded, described,
        "operations with a checked successful exchange, against those described"
    );
    let statuses: BTreeSet<u16> = answered.iter().map(|(_, status)| *status).collect();
    assert_eq!(
        statuses.into_iter().collect::<Vec<_>>(),
        [101, 200, 201, 204, 400, 403, 404, 409, 413, 415, 422]
    );
    let mut parameters = BTreeSet::new();
    for operation in operations(&document) {
        for parameter in
            operation.spec["parameters"].as_array().into_iter().flatten().filter(|p| p["in"] == "query")
        {
            parameters.insert((operation.id.to_string(), parameter["name"].as_str().unwrap().to_string()));
        }
    }
    let queried = api.queried.borrow().clone();
    assert_eq!(queried, parameters, "query parameters used, against those described");
    app.stop().await;
}

/// No operation can be refused by safe mode today, but the answer exists for the ones that
/// will be: it has the shape every error has.
#[tokio::test]
async fn a_safe_mode_refusal_has_the_described_error_shape() {
    let app = App::safe_mode().await;
    let outside = app.folder("library").join("file.mkv");
    let refused = app.core.fs().write(&outside, b"x").await.unwrap_err();
    assert!(refused.is_safe_mode());
    let response = mediarr_server::api::ApiError::from(mediarr_core::Error::from(refused)).into_response();
    assert_eq!(response.status(), StatusCode::FORBIDDEN);
    let body: Value =
        serde_json::from_slice(&response.into_body().collect().await.unwrap().to_bytes()).unwrap();
    assert_eq!(body["code"], "safe_mode");
    let document = description();
    assert_eq!(
        problems(&document, &json!({ "$ref": "#/components/schemas/ErrorBody" }), &body),
        Vec::<String>::new()
    );
    app.stop().await;
}

// ----- what is served, against what is described ----------------------------------------------

/// How the API answers a request, as far as routing goes.
#[derive(Debug, PartialEq)]
enum Routed {
    /// Answered by the fallback for addresses that do not exist.
    NoSuchAddress,
    /// Answered by the fallback for methods an address does not take.
    MethodNotTaken,
    /// Reached a handler, whatever the handler then said.
    Handled,
}

async fn routed(app: &App, method: &Method, path: &str) -> Routed {
    let body = [Method::POST, Method::PUT, Method::PATCH].contains(method).then(|| json!({}));
    let reply = app.send(App::request(method.clone(), &format!("/api/v1{path}"), body.as_ref())).await;
    let said: Value = serde_json::from_slice(&reply.body).unwrap_or(Value::Null);
    let message = said["message"].as_str().unwrap_or_default();
    if reply.status == StatusCode::METHOD_NOT_ALLOWED {
        // An answer to HEAD has no body to look at; nothing but the fallback answers 405.
        let fallback =
            message.contains("does not accept") || (*method == Method::HEAD && reply.body.is_empty());
        assert!(fallback, "405 from something other than the fallback: {said}");
        Routed::MethodNotTaken
    } else if reply.status == StatusCode::NOT_FOUND && message.starts_with("no API endpoint at ") {
        Routed::NoSuchAddress
    } else {
        Routed::Handled
    }
}

/// An address that fits a template: numbers for parameters that are numbers, a name otherwise.
fn address_of(operation: &Operation<'_>) -> String {
    let mut address = operation.template.to_string();
    for parameter in
        operation.spec["parameters"].as_array().into_iter().flatten().filter(|p| p["in"] == "path")
    {
        let value = if parameter["schema"]["type"] == "integer" { "1" } else { "none" };
        address = address.replace(&format!("{{{}}}", parameter["name"].as_str().unwrap()), value);
    }
    assert!(!address.contains('{'), "{}: a parameter in the address is not described", operation.template);
    address
}

/// The router's own table: every address it has a route for, with the methods the route
/// takes. It is read from how the router prints itself, the only view axum gives of what it
/// will actually serve.
///
/// The print has the routes by number, then the address of each number, then the same again
/// for the entries axum keeps for fallbacks, which are not routes and are left out.
fn routing_table(router: &axum::Router) -> BTreeMap<String, BTreeSet<Method>> {
    let printed = format!("{router:?}");
    let (routes, _fallbacks) = printed.split_once("fallback_router:").unwrap_or_else(|| {
        panic!("the router no longer prints itself in a way this test can read: {printed}")
    });
    let mut methods: BTreeMap<&str, BTreeSet<Method>> = BTreeMap::new();
    let mut addresses: BTreeMap<&str, &str> = BTreeMap::new();
    for entry in routes.split("RouteId(").skip(1) {
        let (number, rest) = entry.split_once("): ").unwrap();
        if let Some(address) = rest.strip_prefix('"') {
            addresses.insert(number, address.split('"').next().unwrap());
        } else if let Some(by_method) = rest.strip_prefix("MethodRouter(MethodRouter {") {
            let taken = [
                Method::GET,
                Method::HEAD,
                Method::DELETE,
                Method::OPTIONS,
                Method::PATCH,
                Method::POST,
                Method::PUT,
                Method::TRACE,
                Method::CONNECT,
            ]
            .into_iter()
            .filter(|method| {
                let name = format!(" {}: ", method.as_str().to_lowercase());
                let (_, handler) =
                    by_method.split_once(&name).unwrap_or_else(|| panic!("no{name}in {by_method}"));
                !handler.starts_with("None")
            });
            methods.insert(number, taken.collect());
        } else {
            // A service mounted on an address answers every method itself; nothing could
            // say which, so nothing could be held against a description.
            panic!("route {number} is not a list of handlers by method: {}", &rest[..rest.len().min(200)]);
        }
    }
    assert_eq!(
        addresses.keys().collect::<Vec<_>>(),
        methods.keys().collect::<Vec<_>>(),
        "every route has an address"
    );
    addresses
        .into_iter()
        .map(|(number, address)| (address.to_string(), methods.remove(number).unwrap()))
        .collect()
}

fn rust_sources(dir: &Path, into: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).unwrap() {
        let path = entry.unwrap().path();
        if path.is_dir() {
            rust_sources(&path, into);
        } else if path.extension().is_some_and(|e| e == "rs") {
            into.push(path);
        }
    }
}

/// The description and the router agree on what exists, in both directions.
///
/// Described but not served would show when asking: each described address and method must
/// reach a handler, and every other method on it must be turned away by the fallback. Served
/// but not described would show in the router's own table of addresses and methods, which
/// must hold exactly what is described. And in the source, where a route that is only added
/// in some configuration would have to be written, routes are only added with a description.
#[tokio::test]
async fn the_description_lists_exactly_what_is_served() {
    let app = App::start().await;
    let document = description();
    let described = operations(&document);
    assert!(described.len() >= 44, "only {} operations are described", described.len());

    // The probe can tell the three answers apart.
    assert_eq!(routed(&app, &Method::GET, "/no/such/address").await, Routed::NoSuchAddress);
    assert_eq!(routed(&app, &Method::DELETE, "/ping").await, Routed::MethodNotTaken);
    assert_eq!(routed(&app, &Method::GET, "/ping").await, Routed::Handled);

    let mut templates: BTreeMap<&str, (String, BTreeSet<Method>)> = BTreeMap::new();
    for operation in &described {
        let entry =
            templates.entry(operation.template).or_insert_with(|| (address_of(operation), BTreeSet::new()));
        assert_eq!(
            entry.0,
            address_of(operation),
            "{}: its methods disagree about its parameters",
            operation.template
        );
        entry.1.insert(operation.method.clone());
    }
    for (template, (address, methods)) in &templates {
        for method in [Method::GET, Method::POST, Method::PUT, Method::PATCH, Method::DELETE] {
            let expected = if methods.contains(&method) { Routed::Handled } else { Routed::MethodNotTaken };
            assert_eq!(
                routed(&app, &method, address).await,
                expected,
                "{method} {template} (asked as {address})"
            );
        }
        // HEAD is GET without the body, and nothing else is taken anywhere. The realtime
        // channel is the exception: its handler is reached, and the upgrade itself asks for GET.
        let upgrade =
            described.iter().any(|o| o.template == *template && o.spec["responses"]["101"].is_object());
        let head =
            if methods.contains(&Method::GET) && !upgrade { Routed::Handled } else { Routed::MethodNotTaken };
        assert_eq!(routed(&app, &Method::HEAD, address).await, head, "HEAD {template}");
        for method in [Method::OPTIONS, Method::TRACE] {
            assert_eq!(routed(&app, &method, address).await, Routed::MethodNotTaken, "{method} {template}");
        }
    }

    // The router's table holds the described addresses and methods under /api/v1, and
    // nothing else: the web interface's files are served by the fallback.
    let table = routing_table(&app.router);
    assert_eq!(
        table.get("/api/v1/ping"),
        Some(&BTreeSet::from([Method::GET])),
        "the router no longer prints its table in a way this test can read: {table:?}"
    );
    let served: BTreeMap<&str, &BTreeSet<Method>> = table
        .iter()
        .map(|(address, methods)| {
            let below =
                address.strip_prefix("/api/v1").unwrap_or_else(|| panic!("{address} is outside the API"));
            (below, methods)
        })
        .collect();
    let described_table: BTreeMap<&str, &BTreeSet<Method>> =
        templates.iter().map(|(template, (_, methods))| (*template, methods)).collect();
    assert_eq!(served, described_table, "what the router serves, against what is described");

    // In the source, routes are only ever added together with their description.
    let crates = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    let mut sources = Vec::new();
    for entry in std::fs::read_dir(crates).unwrap() {
        let src = entry.unwrap().path().join("src");
        if src.is_dir() {
            rust_sources(&src, &mut sources);
        }
    }
    assert!(sources.iter().any(|path| path.ends_with("mediarr-server/src/api/mod.rs")));
    for path in sources {
        let text: String = std::fs::read_to_string(&path).unwrap().split_whitespace().collect();
        for plain in [".route(", ".route_service(", ".nest_service("] {
            assert!(
                !text.contains(plain),
                "{}: `{plain}` adds a route without describing it; give the handler #[utoipa::path] and add it with routes!",
                path.display()
            );
        }
    }
    app.stop().await;
}

// ----- the description itself ------------------------------------------------------------------

/// Calls `visit` for a schema and every schema inside it, with a name for where each one is.
fn each_schema<'a>(schema: &'a Value, at: String, visit: &mut dyn FnMut(&str, &'a Value)) {
    visit(&at, schema);
    for (name, property) in schema["properties"].as_object().into_iter().flatten() {
        each_schema(property, format!("{at}.{name}"), visit);
    }
    for (keyword, mark) in [("items", "[]"), ("additionalProperties", ".*"), ("propertyNames", " (names)")] {
        if schema[keyword].is_object() {
            each_schema(&schema[keyword], format!("{at}{mark}"), visit);
        }
    }
    for keyword in ["allOf", "oneOf", "anyOf"] {
        for (index, branch) in schema[keyword].as_array().into_iter().flatten().enumerate() {
            each_schema(branch, format!("{at} ({keyword} {index})"), visit);
        }
    }
}

/// Every schema in the description, wherever it is written.
fn all_schemas<'a>(document: &'a Value, visit: &mut dyn FnMut(&str, &'a Value)) {
    for (name, schema) in document["components"]["schemas"].as_object().unwrap() {
        each_schema(schema, name.clone(), visit);
    }
    for operation in operations(document) {
        for parameter in operation.spec["parameters"].as_array().into_iter().flatten() {
            each_schema(
                &parameter["schema"],
                format!("{} parameter {}", operation.id, parameter["name"]),
                visit,
            );
        }
        for (kind, media) in operation.spec["requestBody"]["content"].as_object().into_iter().flatten() {
            each_schema(&media["schema"], format!("{} body {kind}", operation.id), visit);
        }
        for (status, response) in operation.spec["responses"].as_object().unwrap() {
            for (kind, media) in response["content"].as_object().into_iter().flatten() {
                each_schema(&media["schema"], format!("{} {status} {kind}", operation.id), visit);
            }
        }
    }
}

const SAYS_SOMETHING: [&str; 9] =
    ["type", "$ref", "enum", "properties", "items", "additionalProperties", "allOf", "oneOf", "anyOf"];

#[test]
fn the_description_is_complete_and_consistent() {
    let document = description();
    assert_eq!(document["openapi"], "3.1.0");
    assert_eq!(document["info"]["title"], "Mediarr API");
    assert_eq!(document["info"]["version"], env!("CARGO_PKG_VERSION"));
    assert_eq!(document["info"]["license"]["identifier"], "GPL-3.0-or-later");
    // Relative, so that it is right under any URL base.
    assert_eq!(
        document["servers"],
        json!([{ "url": ".", "description": "The server this description was fetched from" }])
    );

    let groups: Vec<&str> =
        document["tags"].as_array().unwrap().iter().map(|t| t["name"].as_str().unwrap()).collect();
    assert_eq!(
        groups,
        [
            "System",
            "Tags",
            "Root folders",
            "Settings",
            "Commands",
            "Tasks",
            "Library",
            "Logs",
            "Backups",
            "Events"
        ]
    );
    let mut ids = BTreeSet::new();
    let mut used = BTreeSet::new();
    for operation in operations(&document) {
        let Operation { id, method, template, spec } = &operation;
        assert!(ids.insert(*id), "the operation id {id} is used twice");
        let camel = id.chars().next().is_some_and(|c| c.is_ascii_lowercase())
            && id.chars().all(|c| c.is_ascii_alphanumeric());
        assert!(camel, "{id} is not camelCase");
        let tags: Vec<&str> =
            spec["tags"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
        assert!(tags.len() == 1 && groups.contains(&tags[0]), "{id}: one of the known groups, not {tags:?}");
        used.insert(tags[0]);
        let summary = spec["summary"].as_str().unwrap_or_default();
        assert!(
            !summary.trim().is_empty() && !summary.contains('\n'),
            "{id}: a one-line summary, not {summary:?}"
        );

        // Every parameter of the address is described, and nothing is described that is not there.
        let in_template: BTreeSet<&str> = template
            .split('/')
            .filter_map(|s| s.strip_prefix('{').and_then(|s| s.strip_suffix('}')))
            .collect();
        let in_spec: BTreeSet<&str> = spec["parameters"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|p| p["in"] == "path")
            .map(|p| {
                assert_eq!(p["required"], true, "{id}: path parameter {}", p["name"]);
                p["name"].as_str().unwrap()
            })
            .collect();
        assert_eq!(in_template, in_spec, "{id}: path parameters of {template}");

        let responses = spec["responses"].as_object().unwrap();
        let successes: Vec<&String> = responses.keys().filter(|status| status.as_str() < "300").collect();
        assert_eq!(successes.len(), 1, "{id}: exactly one way to succeed, not {successes:?}");
        for (status, response) in responses {
            assert!(
                !response["description"].as_str().unwrap_or_default().is_empty(),
                "{id} {status}: no description"
            );
            let json = &response["content"]["application/json"]["schema"];
            if status.as_str() >= "400" && !json.is_null() {
                assert_eq!(
                    json,
                    &json!({ "$ref": "#/components/schemas/ErrorBody" }),
                    "{id} {status}: errors have one shape"
                );
            }
        }
        // What changes something can be refused for where it comes from; what only reads cannot.
        let guarded = *method != Method::GET || *id == "connectEvents";
        assert_eq!(responses.contains_key("403"), guarded, "{id}: 403 is for requests that change something");
        // A JSON body is read whole, up to a size, and only as JSON. A file sent as the body
        // is read as it comes and judged by what it holds.
        let takes_json = !spec["requestBody"]["content"]["application/json"].is_null();
        for status in ["413", "415"] {
            assert_eq!(
                responses.contains_key(status),
                takes_json,
                "{id}: {status} is for operations that take a JSON body"
            );
        }
    }
    assert_eq!(used.len(), groups.len(), "a group without operations: {groups:?} against {used:?}");

    // Every reference leads somewhere, and every schema among the components is used.
    let mut referenced = BTreeSet::new();
    let mut says_nothing = Vec::new();
    all_schemas(&document, &mut |at, schema| {
        let schema = schema.as_object().unwrap_or_else(|| panic!("{at}: not a schema: {schema}"));
        if let Some(reference) = schema.get("$ref").and_then(Value::as_str) {
            assert!(resolve(&document, reference).is_some(), "{at}: {reference} leads nowhere");
            referenced.insert(reference.rsplit('/').next().unwrap().to_string());
        }
        let nothing = !SAYS_SOMETHING.iter().any(|keyword| schema.contains_key(*keyword));
        let any_object = schema.get("type") == Some(&json!("object"))
            && !["properties", "additionalProperties", "allOf"]
                .iter()
                .any(|keyword| schema.contains_key(*keyword));
        if nothing || any_object {
            says_nothing.push(at.to_string());
        }
    });
    // These hold whatever JSON their owner puts there, and say so in their descriptions.
    // Anything else that describes nothing is a description somebody forgot to write.
    let free_form = [
        "Command.body",
        "Event.body",
        "Item.data",
        "LogRecord.fields.*",
        "NewCommand.body",
        "NewItem.data",
        "NewTitle.data",
        "NewVersion.data",
        "SettingField.default",
        "SettingsDocument.*",
        "Title.data",
        "Version.data",
        "VersionChange.data",
        "getOpenApi 200 application/json.*",
    ];
    says_nothing.sort();
    assert_eq!(says_nothing, free_form, "schemas that say nothing about the value");
    // Named for readers rather than used by an operation: the known settings sections and the
    // messages of the realtime channel.
    for standalone in ["EventFrame", "BackupSettings", "HistorySettings", "LogSettings"] {
        assert!(document["components"]["schemas"][standalone].is_object(), "{standalone} is not described");
        referenced.insert(standalone.to_string());
    }
    let named: BTreeSet<String> =
        document["components"]["schemas"].as_object().unwrap().keys().cloned().collect();
    assert_eq!(referenced, named, "schemas referred to, against schemas described");

    // What the server writes, it writes whole: a field that may be empty is null, not left
    // out. So in everything an answer or a realtime message can contain, every property is
    // required. Settings sections are read back whole too, but may be written in part.
    let mut written: Vec<(String, &Value)> =
        vec![("EventFrame".to_string(), &document["components"]["schemas"]["EventFrame"])];
    for operation in operations(&document) {
        for (status, response) in operation.spec["responses"].as_object().unwrap() {
            if let Some(schema) = response["content"]["application/json"].get("schema") {
                written.push((format!("{} {status}", operation.id), schema));
            }
        }
    }
    let mut seen = BTreeSet::new();
    while let Some((at, schema)) = written.pop() {
        each_schema(schema, at, &mut |at, schema| {
            if let Some(reference) = schema["$ref"].as_str() {
                if seen.insert(reference.to_string()) {
                    written.push((
                        reference.rsplit('/').next().unwrap().to_string(),
                        resolve(&document, reference).unwrap(),
                    ));
                }
                return;
            }
            let described: BTreeSet<&str> =
                schema["properties"].as_object().into_iter().flatten().map(|(k, _)| k.as_str()).collect();
            let required: BTreeSet<&str> =
                schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str).collect();
            assert_eq!(described, required, "{at}: an answer always carries every field");
        });
    }
    assert!(seen.len() > 20, "only {} schemas were found in answers", seen.len());
}

// ----- what request bodies are taken -----------------------------------------------------------

/// The smallest value that fits a schema: only what is required, in the plainest form.
fn smallest(document: &Value, schema: &Value) -> Value {
    if let Some(target) = schema["$ref"].as_str() {
        return smallest(document, resolve(document, target).unwrap());
    }
    if let Some(options) = schema["enum"].as_array() {
        return options[0].clone();
    }
    let kind = match &schema["type"] {
        Value::String(one) => one.as_str(),
        Value::Array(many) => many.iter().filter_map(Value::as_str).find(|t| *t != "null").unwrap(),
        _ => "string",
    };
    match kind {
        "object" => {
            let required = schema["required"].as_array().into_iter().flatten().filter_map(Value::as_str);
            Value::Object(
                required
                    .map(|name| (name.to_string(), smallest(document, &schema["properties"][name])))
                    .collect(),
            )
        }
        "array" => json!([]),
        "integer" | "number" => json!(1),
        "boolean" => json!(true),
        _ => json!("x"),
    }
}

/// A schema with its `$ref` followed.
fn target<'a>(document: &'a Value, schema: &'a Value) -> &'a Value {
    schema["$ref"].as_str().map_or(schema, |reference| resolve(document, reference).unwrap())
}

struct Attempt {
    what: String,
    body: Value,
    /// Whether the description says the body has the right shape.
    described: bool,
    /// Whether the body has something other than text where one of a fixed set of words belongs.
    not_a_word: bool,
}

/// Bodies that differ from a fitting one in a single way, each with what the description says
/// about it. `place` puts a value of `schema` where it belongs in a whole body.
fn attempts(
    document: &Value,
    schema: &Value,
    name: &str,
    place: &dyn Fn(Value) -> Value,
    within: &mut Vec<String>,
    out: &mut Vec<Attempt>,
) {
    let schema = target(document, schema);
    let base = smallest(document, schema);
    let mut own = vec![("only what is required".to_string(), base.clone(), false)];
    let mut extra = base.clone();
    extra["notDescribed"] = json!(true);
    own.push(("with a property that is not described".into(), extra, false));
    let mut lists = Vec::new();
    for (property, inner) in schema["properties"].as_object().unwrap() {
        let mut without = base.clone();
        without.as_object_mut().unwrap().remove(property);
        own.push((format!("without {property}"), without, false));
        let mut filled = base.clone();
        filled[property] = smallest(document, inner);
        own.push((format!("with {property}"), filled, false));
        let words = target(document, inner)["enum"].is_array();
        for unusual in [Value::Null, json!(true), json!(7), json!("x"), json!([]), json!({})] {
            let mut changed = base.clone();
            changed[property] = unusual.clone();
            own.push((format!("with {property} = {unusual}"), changed, words && !unusual.is_string()));
        }
        if let Some(reference) = inner["items"]["$ref"].as_str() {
            lists.push((property, &inner["items"], reference.to_string()));
        }
    }
    for (what, value, not_a_word) in own {
        let described = accepts(document, schema, &value);
        out.push(Attempt { what: format!("{name}: {what}"), body: place(value), described, not_a_word });
    }
    // One level into lists of described things, once per kind of thing.
    for (property, item, reference) in lists {
        if within.contains(&reference) {
            continue;
        }
        within.push(reference);
        let inside = |element: Value| {
            let mut whole = base.clone();
            whole[property] = json!([element]);
            place(whole)
        };
        attempts(document, item, &format!("{name}.{property}[]"), &inside, within, out);
        within.pop();
    }
}

/// What the description says about a body's shape is what the server does: a body the
/// description allows is never turned away for its shape, and one it does not allow always
/// is. This is what holds required, optional, nullable and "no other properties" in the
/// description to what the server's types really accept. Whatever the server answers, the
/// answer is one the operation describes.
#[tokio::test]
async fn request_bodies_are_taken_exactly_as_described() {
    let app = App::start().await;
    let document = description();
    let api = Exchanges::new(&app, &document);
    let mut free_form = Vec::new();
    let (mut count, mut answered_as_unreadable, mut undescribed) = (0, 0, 0);
    for operation in operations(&document) {
        let schema = &operation.spec["requestBody"]["content"]["application/json"]["schema"];
        if schema.is_null() {
            continue;
        }
        // A body of free form has no shape to hold anything to.
        if target(&document, schema)["properties"].is_null() {
            free_form.push(operation.id);
            continue;
        }
        let mut all = Vec::new();
        attempts(&document, schema, operation.id, &|whole| whole, &mut Vec::new(), &mut all);
        let address = format!("/api/v1{}", address_of(&operation));
        for Attempt { what, body, described, not_a_word } in all {
            // No body takes a property it does not describe: a misspelled name is turned away
            // instead of being dropped without a word.
            if what.ends_with("with a property that is not described") {
                assert!(!described, "{what}: the description lets a property it does not name through");
                undescribed += 1;
            }
            let reply = app.send(App::request(operation.method.clone(), &address, Some(&body))).await;
            let said = api.held_against(&operation, &reply, &what);
            // The server reads a number, a list or null where a word belongs as JSON it cannot
            // read at all, and answers 400 where every other wrong shape gets 422. The
            // description says so; nothing else may be answered that way.
            let unreadable = reply.status == StatusCode::BAD_REQUEST
                && said["message"]
                    .as_str()
                    .is_some_and(|m| m.starts_with("Failed to parse the request body"));
            assert!(
                !unreadable || not_a_word,
                "{what}: {body} was answered as JSON that cannot be read: {said}"
            );
            answered_as_unreadable += usize::from(unreadable);
            let turned_away = unreadable || reply.status == StatusCode::UNPROCESSABLE_ENTITY;
            assert_eq!(
                !turned_away,
                described,
                "{what}: {body} is {} by the description, and the server said {}: {said}",
                if described { "allowed" } else { "not allowed" },
                reply.status,
            );
            count += 1;
        }
    }
    assert_eq!(free_form, ["putSettings"], "operations whose body has no shape of its own");
    assert!(count > 300, "only {count} bodies were tried");
    assert!(undescribed >= 12, "only {undescribed} bodies were tried with a property they do not describe");
    assert!(
        answered_as_unreadable > 0,
        "the 400 for a value that is not a word no longer happens: say so in the description"
    );
    app.stop().await;
}

// ----- numbers and text at their edges -----------------------------------------------------------

/// A request whose body is JSON text as given, so that numbers no JSON value here can hold
/// are sent as they are.
fn raw_request(method: Method, path: &str, body: Option<&str>) -> Request<Body> {
    let builder = Request::builder().method(method).uri(path).header(header::HOST, HOST);
    match body {
        Some(text) => builder
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from(text.to_string()))
            .unwrap(),
        None => builder.body(Body::empty()).unwrap(),
    }
}

/// Text as it goes into an address: everything but letters, digits and `-._~` as `%XX`.
fn escaped(text: &str) -> String {
    text.bytes()
        .map(|b| match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'.' | b'_' | b'~' => (b as char).to_string(),
            other => format!("%{other:02X}"),
        })
        .collect()
}

/// The whole numbers worth sending for an integer schema, as JSON text: 0, 1 and -1, one past
/// each limit the schema gives (by `minimum` and `maximum`, or else by its format), the
/// largest signed and unsigned 64-bit numbers, and one beyond those.
fn edges(schema: &Value) -> Vec<String> {
    let (low, high) = match schema["format"].as_str() {
        Some("int32") => (i128::from(i32::MIN), i128::from(i32::MAX)),
        _ => (i128::from(i64::MIN), i128::from(i64::MAX)),
    };
    let limit = |key: &str, otherwise: i128| {
        schema[key]
            .as_i64()
            .map(i128::from)
            .or_else(|| schema[key].as_u64().map(i128::from))
            .unwrap_or(otherwise)
    };
    let mut values: Vec<i128> = vec![
        0,
        1,
        -1,
        limit("minimum", low) - 1,
        limit("maximum", high) + 1,
        i128::from(i64::MAX),
        i128::from(u64::MAX),
        i128::from(u64::MAX) + 1,
    ];
    values.dedup();
    values.into_iter().map(|v| v.to_string()).collect()
}

/// The texts worth sending for a string: long, with NUL, with other control characters, and
/// one name in its composed and its decomposed Unicode form (in that order, last).
const TEXTS: [(&str, &str); 7] = [
    ("NUL", "a\u{0}b"),
    ("a control character", "a\u{1}b"),
    ("an escape sequence", "a\u{1b}[31mb"),
    ("a line break", "a\nb"),
    ("DEL", "a\u{7f}b"),
    ("the composed form", "Am\u{e9}lie Poulain"),
    ("the decomposed form", "Ame\u{301}lie Poulain"),
];

fn texts() -> Vec<(String, String)> {
    let mut all = vec![("10 000 characters".to_string(), "x".repeat(10_000))];
    all.extend(TEXTS.iter().map(|(what, text)| (what.to_string(), text.to_string())));
    all
}

/// Places in a body where a value of one kind goes: the body with a marker in that place,
/// and the schema of the value. Top-level properties, the elements of lists of them, and one
/// level into lists of described things, as [`attempts`] goes.
fn places(document: &Value, schema: &Value, kind: &str, at: &str, out: &mut Vec<(String, Value, Value)>) {
    const MARK: &str = "\u{1}MARK\u{1}";
    let schema = target(document, schema);
    let base = smallest(document, schema);
    let Some(properties) = schema["properties"].as_object() else { return };
    let is = |s: &Value| {
        let s = target(document, s);
        s["type"] == kind || s["type"].as_array().is_some_and(|t| t.contains(&json!(kind)))
    };
    for (name, inner) in properties {
        if is(inner) && target(document, inner)["enum"].is_null() {
            let mut body = base.clone();
            body[name] = json!(MARK);
            out.push((format!("{at}.{name}"), body, target(document, inner).clone()));
        }
        let items = &target(document, inner)["items"];
        if items.is_object() && is(items) {
            let mut body = base.clone();
            body[name] = json!([MARK]);
            out.push((format!("{at}.{name}[]"), body, target(document, items).clone()));
        } else if items["$ref"].is_string() && !at.contains("[]") {
            let mut inside = Vec::new();
            places(document, items, kind, &format!("{at}.{name}[]"), &mut inside);
            for (what, element, value_schema) in inside {
                let mut body = base.clone();
                body[name] = json!([element]);
                out.push((what, body, value_schema));
            }
        }
    }
}

/// The body text with `value` (JSON text) where the marker is.
fn with_value(body: &Value, value: &str) -> String {
    serde_json::to_string(body).unwrap().replace("\"\\u0001MARK\\u0001\"", value)
}

/// What every operation of the API needs to reach something real: a library folder, a tag,
/// a title with a version, and the names the description's path parameters take.
async fn furnished(app: &App) -> BTreeMap<&'static str, String> {
    let films = app.folder("films");
    let root = app.post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": shown(&films) })).await;
    let root = root.expect(StatusCode::CREATED);
    app.post("/api/v1/tag", json!({ "label": "kept" })).await.expect(StatusCode::CREATED);
    let title = json!({
        "mediaType": "movie", "foreignId": "tmdb:1", "name": "Heat",
        "versions": [{ "name": "HD", "rootFolderId": root["id"] }],
    });
    app.post("/api/v1/title", title).await.expect(StatusCode::CREATED);
    let first = |list: Value, key: &str| list[0][key].as_str().unwrap().to_string();
    let sections = app.get("/api/v1/settings").await.expect(StatusCode::OK);
    BTreeMap::from([
        ("mediaType", "movie".to_string()),
        ("section", sections[0].as_str().unwrap().to_string()),
        ("name", first(app.get("/api/v1/task").await.expect(StatusCode::OK), "name")),
    ])
}

/// An address that fits a template, with the values that reach something real: 1 for a
/// number, a name from `names`, and `given` for the one parameter it names.
fn furnished_address(
    operation: &Operation<'_>,
    names: &BTreeMap<&'static str, String>,
    given: Option<(&str, &str)>,
) -> String {
    let mut address = operation.template.to_string();
    for parameter in
        operation.spec["parameters"].as_array().into_iter().flatten().filter(|p| p["in"] == "path")
    {
        let name = parameter["name"].as_str().unwrap();
        let value = match given {
            Some((which, value)) if which == name => value.to_string(),
            _ if parameter["schema"]["type"] == "integer" => "1".to_string(),
            _ => names.get(name).cloned().unwrap_or_else(|| "none".to_string()),
        };
        address = address.replace(&format!("{{{name}}}"), &value);
    }
    assert!(!address.contains('{'), "{}: a parameter in the address is not described", operation.template);
    address
}

/// Asserts what the server must do with one value: answer with a status and body the
/// operation describes, never with a server error, and turn it away when the description
/// does not allow it.
#[track_caller]
fn judged(
    api: &Exchanges<'_>,
    operation: &Operation<'_>,
    reply: &Reply,
    what: &str,
    refused_with: &[u16],
    described: bool,
) {
    let said = api.held_against(operation, reply, what);
    let status = reply.status.as_u16();
    assert!(status < 500, "{what}: {status} {said}");
    if !described {
        assert!(
            refused_with.contains(&status),
            "{what}: the description does not allow this, yet the answer was {status} {said}"
        );
    }
}

/// Every whole number of every operation, in the address and in the body, at its edges: the
/// answer is always one the operation describes, never a server error; a number the
/// description does not allow is turned away; and the server goes on answering.
#[tokio::test]
async fn every_whole_number_is_answered_as_described_at_its_edges() {
    let app = App::start().await;
    let document = description();
    let api = Exchanges::new(&app, &document);
    let names = furnished(&app).await;
    let (mut sent, mut refused, mut parameters, mut properties) = (0, 0, BTreeSet::new(), BTreeSet::new());
    for operation in operations(&document) {
        let address = format!("/api/v1{}", furnished_address(&operation, &names, None));
        let schema = &operation.spec["requestBody"]["content"]["application/json"]["schema"];
        let fitting =
            (!schema.is_null()).then(|| serde_json::to_string(&smallest(&document, schema)).unwrap());
        for parameter in operation.spec["parameters"].as_array().into_iter().flatten() {
            if parameter["schema"]["type"] != "integer" {
                continue;
            }
            let name = parameter["name"].as_str().unwrap();
            parameters.insert(format!("{} {name}", operation.id));
            for value in edges(&parameter["schema"]) {
                let described =
                    problems(&document, &parameter["schema"], &serde_json::from_str(&value).unwrap())
                        .is_empty();
                let (target, refused_with): (String, &[u16]) = match parameter["in"].as_str() {
                    Some("path") => (
                        format!("/api/v1{}", furnished_address(&operation, &names, Some((name, &value)))),
                        &[400, 404],
                    ),
                    _ => (format!("{address}?{name}={value}"), &[400]),
                };
                let reply =
                    app.send(raw_request(operation.method.clone(), &target, fitting.as_deref())).await;
                let what = format!("{} {name}={value}", operation.id);
                judged(&api, &operation, &reply, &what, refused_with, described);
                // A number that is allowed in a query is taken: these are counts and pages.
                if described && parameter["in"] == "query" {
                    assert!(reply.status.is_success(), "{what}: {} {}", reply.status, reply.text());
                }
                refused += usize::from(!described);
                sent += 1;
            }
        }
        if schema.is_null() {
            continue;
        }
        let mut found = Vec::new();
        places(&document, schema, "integer", operation.id, &mut found);
        for (what, body, value_schema) in found {
            properties.insert(what.clone());
            for value in edges(&value_schema) {
                let text = with_value(&body, &value);
                let parsed: Value = serde_json::from_str(&text).unwrap();
                let described = accepts(&document, schema, &parsed);
                let reply = app.send(raw_request(operation.method.clone(), &address, Some(&text))).await;
                let what = format!("{what} = {value}");
                // Refused when it is read (422), by the rule that checks it (400), or, when what
                // the address names is gone (a deletion earlier in this test took it), not found.
                judged(&api, &operation, &reply, &what, &[400, 404, 422], described);
                refused += usize::from(!described);
                sent += 1;
            }
        }
    }
    app.get("/api/v1/ping").await.expect(StatusCode::OK);
    // Counted, so that a description that lost its numbers cannot pass by sending nothing.
    assert!(parameters.len() >= 20, "{parameters:?}");
    assert!(properties.len() >= 8, "{properties:?}");
    assert!(sent > 200 && refused > 100, "{sent} sent, {refused} turned away");
    app.stop().await;
}

/// Every text of every operation, in the query and in the body: very long, with control
/// characters, and one name in two Unicode forms. The answer is always one the operation
/// describes and never a server error, a text the description does not allow is turned away,
/// and the two forms of one name are treated as one.
#[tokio::test]
async fn every_text_is_answered_as_described_whatever_it_holds() {
    let app = App::start().await;
    let document = description();
    let api = Exchanges::new(&app, &document);
    let names = furnished(&app).await;
    let (mut sent, mut parameters, mut properties) = (0, BTreeSet::new(), BTreeSet::new());
    let same_name = |what: &str, statuses: &[StatusCode]| {
        let (composed, decomposed) = (statuses[statuses.len() - 2], statuses[statuses.len() - 1]);
        // The second may find the first already there: that, too, says they are one name.
        assert!(
            composed == decomposed || (composed.is_success() && decomposed == StatusCode::CONFLICT),
            "{what}: the composed form was answered {composed}, the decomposed form {decomposed}"
        );
    };
    for operation in operations(&document) {
        let address = format!("/api/v1{}", furnished_address(&operation, &names, None));
        let schema = &operation.spec["requestBody"]["content"]["application/json"]["schema"];
        let fitting =
            (!schema.is_null()).then(|| serde_json::to_string(&smallest(&document, schema)).unwrap());
        for parameter in operation.spec["parameters"].as_array().into_iter().flatten() {
            if parameter["in"] != "query"
                || parameter["schema"]["type"] == "integer"
                || parameter["schema"]["type"] == "boolean"
            {
                continue;
            }
            let name = parameter["name"].as_str().unwrap();
            parameters.insert(format!("{} {name}", operation.id));
            let mut statuses = Vec::new();
            for (what, value) in texts() {
                let described = problems(&document, &parameter["schema"], &json!(value)).is_empty();
                let target = format!("{address}?{name}={}", escaped(&value));
                let reply =
                    app.send(raw_request(operation.method.clone(), &target, fitting.as_deref())).await;
                judged(
                    &api,
                    &operation,
                    &reply,
                    &format!("{} {name} with {what}", operation.id),
                    &[400],
                    described,
                );
                statuses.push(reply.status);
                sent += 1;
            }
            same_name(&format!("{} {name}", operation.id), &statuses);
        }
        if schema.is_null() {
            continue;
        }
        let mut found = Vec::new();
        places(&document, schema, "string", operation.id, &mut found);
        for (place, body, _) in found {
            properties.insert(place.clone());
            let mut statuses = Vec::new();
            for (what, value) in texts() {
                let text = with_value(&body, &serde_json::to_string(&value).unwrap());
                let described = accepts(&document, schema, &serde_json::from_str(&text).unwrap());
                let reply = app.send(raw_request(operation.method.clone(), &address, Some(&text))).await;
                judged(&api, &operation, &reply, &format!("{place} with {what}"), &[400, 422], described);
                statuses.push(reply.status);
                sent += 1;
            }
            same_name(&place, &statuses);
        }
    }
    app.get("/api/v1/ping").await.expect(StatusCode::OK);
    assert!(parameters.len() >= 5, "{parameters:?}");
    assert!(properties.len() >= 15, "{properties:?}");
    assert!(sent > 150, "only {sent} texts were sent");
    app.stop().await;
}

/// A media type whose check of a title's data panics, as a defect in a module would.
struct Breaks;

impl mediarr_core::media::MediaModule for Breaks {
    fn descriptor(&self) -> mediarr_core::media::MediaTypeDescriptor {
        mediarr_core::media::MediaModule::descriptor(&mediarr_movies::Movies)
    }

    fn check_title_data(&self, _data: &Value) -> Result<(), String> {
        panic!("a module defect, as a test of what a panic is answered with")
    }
}

/// A handler that panics is answered with the described `internal` error, the panic does not
/// end the connection without an answer, and the server goes on answering.
#[tokio::test]
async fn a_handler_that_panics_is_answered_and_the_server_goes_on() {
    let app = App::with(|_| {}, vec![Arc::new(Breaks)]).await;
    let document = description();
    let api = Exchanges::new(&app, &document);
    let films = app.folder("films");
    let root = app.post("/api/v1/rootfolder", json!({ "mediaType": "movie", "path": shown(&films) })).await;
    let root = root.expect(StatusCode::CREATED);
    let title = json!({
        "mediaType": "movie", "foreignId": "tmdb:1", "name": "Heat",
        "versions": [{ "name": "HD", "rootFolderId": root["id"] }],
    });
    for round in 0..3 {
        let said = api
            .answer(
                "addTitle",
                App::request(Method::POST, "/api/v1/title", Some(&title)),
                StatusCode::INTERNAL_SERVER_ERROR,
            )
            .await;
        assert_eq!(said["code"], "internal", "round {round}: {said}");
        assert!(
            !said["message"].as_str().unwrap().contains("module defect"),
            "the panic's text is for the log: {said}"
        );
        app.get("/api/v1/ping").await.expect(StatusCode::OK);
    }
    let listed = app.get("/api/v1/library/movie").await.expect(StatusCode::OK);
    assert_eq!(listed["total"], 0, "nothing of the request that panicked was stored");
    app.stop().await;
}

// ----- the validator must be able to say no ----------------------------------------------------

#[test]
fn the_validator_refuses_what_does_not_fit() {
    let document = description();
    let schema = |name: &str| json!({ "$ref": format!("#/components/schemas/{name}") });
    let command = json!({
        "id": 1, "name": "Housekeeping", "label": "Housekeeping", "body": {}, "priority": "normal",
        "status": "queued", "trigger": "manual", "queuedAt": "2026-12-13T10:00:00Z",
        "startedAt": null, "endedAt": null, "durationMs": null, "message": null,
    });
    assert_eq!(problems(&document, &schema("Command"), &command), Vec::<String>::new());
    let changed = |change: &dyn Fn(&mut Value)| {
        let mut other = command.clone();
        change(&mut other);
        problems(&document, &schema("Command"), &other).join("; ")
    };
    let refused = [
        ("a property that is not described", changed(&|c| c["extra"] = json!(1)), "extra is not described"),
        (
            "a required property left out",
            changed(&|c| drop(c.as_object_mut().unwrap().remove("label"))),
            "label is missing",
        ),
        (
            "a required property left out though it may be null",
            changed(&|c| drop(c.as_object_mut().unwrap().remove("message"))),
            "message is missing",
        ),
        ("a number where text belongs", changed(&|c| c["name"] = json!(7)), "$.name: expected"),
        ("text where a number belongs", changed(&|c| c["id"] = json!("1")), "$.id: expected"),
        ("null where nothing allows it", changed(&|c| c["queuedAt"] = Value::Null), "$.queuedAt: expected"),
        ("an enum value spelled differently", changed(&|c| c["status"] = json!("Queued")), "is not one of"),
        (
            "a time that is not RFC 3339",
            changed(&|c| c["queuedAt"] = json!("13 December 2026")),
            "is not a \"date-time\"",
        ),
        ("a fraction where a whole number belongs", changed(&|c| c["id"] = json!(1.5)), "$.id"),
    ];
    for (what, said, expected) in &refused {
        assert!(said.contains(expected), "{what}: expected a complaint with {expected:?}, got {said:?}");
    }

    let wrong = |name: &str, value: Value| !fits(&document, &schema(name), &value);
    // Through a flattened type, a list, a map, a choice of shapes and a nested reference.
    let version = json!({ "id": 1, "titleId": 1, "name": "HD", "position": 0, "profileId": null, "rootFolderId": 1, "path": "/tv/x", "monitored": true, "data": {}, "tags": [], "addedAt": "2026-12-13T10:00:00Z" });
    let title = json!({
        "id": 1, "mediaType": "series", "foreignId": "x", "name": "X", "sortName": "x", "year": null, "overview": null,
        "data": {}, "addedAt": "2026-12-13T10:00:00Z", "updatedAt": "2026-12-13T10:00:00Z", "tags": [1], "versions": [version], "items": [],
    });
    assert!(!wrong("TitleDetail", title.clone()));
    let with = |change: &dyn Fn(&mut Value)| {
        let mut other = title.clone();
        change(&mut other);
        other
    };
    assert!(
        wrong("TitleDetail", with(&|t| drop(t.as_object_mut().unwrap().remove("items")))),
        "the flattened part's own field"
    );
    assert!(
        wrong("TitleDetail", with(&|t| drop(t.as_object_mut().unwrap().remove("name")))),
        "a field of the flattened type"
    );
    assert!(
        wrong("TitleDetail", with(&|t| t["extra"] = json!(1))),
        "an undescribed field beside flattened ones"
    );
    assert!(wrong("TitleDetail", with(&|t| t["tags"] = json!(["a"]))), "an item of the wrong type");
    assert!(
        wrong("TitleDetail", with(&|t| t["versions"][0]["extra"] = json!(1))),
        "an undescribed field in a nested type"
    );
    assert!(
        wrong("TitleDetail", with(&|t| t["year"] = json!(5_000_000_000_i64))),
        "a number too large for its format"
    );
    assert!(
        wrong("TagDetail", json!({ "id": 1, "label": "x", "usage": { "title": ["1"] }, "usageCount": 1 })),
        "a map value of the wrong type"
    );
    assert!(
        wrong("TagDetail", json!({ "id": 1, "label": "x", "usage": {}, "usageCount": -1 })),
        "a count below zero"
    );
    assert!(!wrong("EventFrame", json!({ "type": "resync", "skipped": 3 })));
    assert!(
        wrong("EventFrame", json!({ "type": "goodbye", "skipped": 3 })),
        "a kind of message that does not exist"
    );
    assert!(
        wrong("EventFrame", json!({ "type": "hello", "skipped": 3 })),
        "one message's fields under another's name"
    );
    assert!(
        wrong("TagInput", json!({ "label": "x", "more": 1 })),
        "a body with a field the operation does not know"
    );

    // Read as a caller reads it, a schema lets other properties pass unless it rules them out:
    // an answer's schema does not, a request body's does.
    assert!(accepts(
        &document,
        &schema("ErrorBody"),
        &json!({ "code": "invalid", "message": "m", "more": 1 })
    ));
    assert!(!accepts(
        &document,
        &schema("NewRootFolder"),
        &json!({ "mediaType": "movie", "path": "/films", "more": 1 })
    ));
    assert!(!accepts(&document, &schema("NewRootFolder"), &json!({ "mediaType": "movie", "more": 1 })));
    assert!(!accepts(&document, &schema("NewRootFolder"), &json!({ "mediaType": "movie", "path": 7 })));
    assert!(!accepts(&document, &schema("TagInput"), &json!({ "label": "x", "more": 1 })));

    // What the checker cannot judge, it refuses rather than lets through.
    assert!(
        !fits(&document, &json!({ "type": "string", "pattern": "^a" }), &json!("a")),
        "an unknown keyword"
    );
    assert!(
        !fits(&document, &json!({ "type": "string", "format": "uuid" }), &json!("a")),
        "an unknown format"
    );
    assert!(
        !fits(&document, &json!({ "$ref": "#/components/schemas/Nothing" }), &json!("a")),
        "a reference to nothing"
    );
}

// ----- the description as a file and on the command line ---------------------------------------

fn printed() -> String {
    let mut out = Vec::new();
    mediarr_server::write_openapi(&mut out).unwrap();
    String::from_utf8(out).unwrap()
}

/// The web interface's types are generated from a copy of the description that is checked in.
#[test]
fn the_checked_in_description_is_current() {
    let file = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../web/src/lib/openapi.json");
    let checked_in =
        std::fs::read_to_string(&file).unwrap_or_else(|e| panic!("{}: {e}; {REGENERATE}", file.display()));
    assert!(
        checked_in == printed(),
        "web/src/lib/openapi.json is not the description the server gives now, so the web interface's types are out of date: {REGENERATE}"
    );
    assert!(
        checked_in.ends_with("}\n") && checked_in.contains("\n  \"openapi\": \"3.1.0\""),
        "indented, ending with a line break"
    );
}

/// `mediarr --openapi` prints the description and does nothing else: with a data directory
/// and a database that could not be used, it still succeeds, and it leaves no trace.
#[tokio::test]
async fn the_program_prints_the_description_without_starting() {
    let dir = mediarr_testkit::scratch();
    let mut command = tokio::process::Command::from(program::program());
    for (name, _) in std::env::vars_os() {
        if name.to_string_lossy().starts_with("MEDIARR_") {
            command.env_remove(name);
        }
    }
    let output = command
        .current_dir(dir.path())
        .args([
            "--openapi",
            "--data-dir",
            "data",
            "--port",
            "1",
            "--postgres-url",
            "postgres://nobody@127.0.0.1:1/none",
        ])
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    assert!(output.status.success(), "{:?}: {}", output.status, String::from_utf8_lossy(&output.stderr));
    assert_eq!(String::from_utf8(output.stdout).unwrap(), printed());
    assert_eq!(String::from_utf8_lossy(&output.stderr), "");
    let left: Vec<_> = std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
    assert!(left.is_empty(), "printing the description created {left:?}");

    // Alone, in a directory where the defaults would create ./data.
    let plain = tokio::process::Command::from(program::program())
        .env_clear()
        .current_dir(dir.path())
        .arg("--openapi")
        .stdin(std::process::Stdio::null())
        .kill_on_drop(true)
        .output()
        .await
        .unwrap();
    assert!(plain.status.success());
    assert_eq!(String::from_utf8(plain.stdout).unwrap(), printed());
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}
