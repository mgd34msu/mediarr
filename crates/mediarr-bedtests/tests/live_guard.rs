//! The read-only guard and safe mode, exercised against real running services.
//!
//! The disposable test bed containers stand in for the user's real installs: each one is
//! registered as a guarded host, and the tests prove that reads work, that state-changing
//! requests are refused before they are sent, and, where the service has something to look at,
//! that its state is in fact unchanged afterwards. A second, unguarded client observes the
//! service and, for some requests, shows that the same request does take effect when nothing
//! guards it.
//!
//! Two tests build the guard with the loader that reads `.env.live`
//! (`a_live_env_file_guards_every_service_it_lists` and
//! `other_spellings_of_the_sonarr_address_cannot_start_a_command`). The others register the
//! service in code with the same read allowlist: the upstream apps as guarded hosts, the
//! download clients and media servers in a client that is in safe mode.
//!
//! Every refusal is checked for the guard that made it. Like every client of the process, the
//! ones here also carry the guards of the machine's own live environment file, if it lists
//! services; the test bed is on this machine, so the tests need a machine whose file lists no
//! service on it.

#![allow(clippy::disallowed_methods)] // The test writes its own temporary `.env.live` fixture.

use mediarr_bedtests::{guarded_client, ok, open_client, safe_mode_client, service, service_names};
use mediarr_http::allowlist::services;
use mediarr_http::{HttpClient, LiveEnv, Policy, Request};
use serde_json::{Value, json};

/// Tests that look at NZBGet's pause state take this, so one test's deliberate pause is never
/// seen by another. A test that takes more than one of these four takes them in the order
/// NZBGet, SABnzbd, qBittorrent, Sonarr.
static NZBGET: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The same for the pause state of SABnzbd.
static SABNZBD: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The same for the torrent the tests give qBittorrent to protect: they all add the same one.
static QBITTORRENT: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn basic(user: &str, pass: &str) -> String {
    // Minimal base64 for the Authorization header; the credentials are ASCII.
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let input = format!("{user}:{pass}").into_bytes();
    let mut out = String::from("Basic ");
    for chunk in input.chunks(3) {
        let b = [chunk[0], *chunk.get(1).unwrap_or(&0), *chunk.get(2).unwrap_or(&0)];
        let n = (u32::from(b[0]) << 16) | (u32::from(b[1]) << 8) | u32::from(b[2]);
        out.push(T[(n >> 18) as usize & 63] as char);
        out.push(T[(n >> 12) as usize & 63] as char);
        out.push(if chunk.len() > 1 { T[(n >> 6) as usize & 63] as char } else { '=' });
        out.push(if chunk.len() > 2 { T[n as usize & 63] as char } else { '=' });
    }
    out
}

/// Sends `request` and requires that the guard named `guard` refuses it. Returns the reason
/// the guard gave.
async fn refused(client: &HttpClient, guard: &str, request: Request) -> String {
    let what = format!("{} {}", request.method, request.url);
    match client.execute(request).await {
        Err(mediarr_http::Error::Refused { guard: by, reason, .. }) => {
            assert_eq!(by, guard, "{what}: refused by another guard, because: {reason}");
            reason
        }
        Err(e) => panic!("{what}: expected a refusal by {guard}, got {e}"),
        Ok(r) => panic!("{what}: expected a refusal by {guard}, but it was sent (status {})", r.status()),
    }
}

/// Tests that look at Sonarr's list of commands take this, so that the command one test
/// sends on purpose is never taken by another for one that slipped past a guard.
static SONARR_COMMANDS: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

/// The command the tests try to start in Sonarr: it does nothing while nothing is downloading.
const COMMAND: &str = "RefreshMonitoredDownloads";

async fn sonarr_commands(s: &mediarr_bedtests::Service) -> Vec<Value> {
    let list: Vec<Value> = ok(&open_client(), arr_request("GET", &s.url, &s.api_key, "/api/v3/command"))
        .await
        .json()
        .await
        .unwrap();
    list.into_iter().filter(|c| c["name"] == COMMAND).collect()
}

/// The ids of the commands in Sonarr's list that were started through the API. A command
/// Sonarr starts on its own schedule has another trigger and is left out. Sonarr drops
/// finished commands from its list after a while, so tests compare ids, not counts.
async fn sonarr_manual_commands(s: &mediarr_bedtests::Service) -> std::collections::BTreeSet<i64> {
    sonarr_commands(s)
        .await
        .iter()
        .filter(|c| c["trigger"] == "manual")
        .map(|c| c["id"].as_i64().expect("a command has an id"))
        .collect()
}

/// Starts the command without a guard and requires it to be in Sonarr's list: a list that
/// shows this one would have shown a command that slipped past a guard. Returns its id.
async fn sonarr_control_command(s: &mediarr_bedtests::Service) -> i64 {
    // Sonarr answers a command that is already waiting or running with that one instead of
    // starting another, so wait until none is.
    for _ in 0..80 {
        let busy =
            sonarr_commands(s).await.iter().any(|c| c["status"] == "queued" || c["status"] == "started");
        if !busy {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    let before = sonarr_manual_commands(s).await;
    let started: Value = ok(
        &open_client(),
        arr_request("POST", &s.url, &s.api_key, "/api/v3/command").json(&json!({ "name": COMMAND })).unwrap(),
    )
    .await
    .json()
    .await
    .unwrap();
    let id = started["id"].as_i64().expect("Sonarr answers a command with its id");
    assert!(!before.contains(&id), "Sonarr answered with a command that was already in its list");
    assert!(
        sonarr_manual_commands(s).await.contains(&id),
        "Sonarr's list does not show a command that was sent, so it proves nothing about refused ones"
    );
    id
}

/// Panics if Sonarr's list holds a command started through the API that was not there `before`.
async fn no_new_sonarr_command(s: &mediarr_bedtests::Service, before: &std::collections::BTreeSet<i64>) {
    let now = sonarr_manual_commands(s).await;
    let new: Vec<&i64> = now.difference(before).collect();
    assert!(new.is_empty(), "a refused command was started in Sonarr: {new:?}");
}

/// Searches in Prowlarr's history that asked for `query`.
async fn prowlarr_searches_for(p: &mediarr_bedtests::Service, query: &str) -> usize {
    let history: Value =
        ok(&open_client(), arr_request("GET", &p.url, &p.api_key, "/api/v1/history?page=1&pageSize=200"))
            .await
            .json()
            .await
            .unwrap();
    history["records"].as_array().unwrap().iter().filter(|r| r["data"]["query"] == query).count()
}

fn arr_request(method: &str, base: &str, key: &str, path: &str) -> Request {
    Request::new(method.parse().unwrap(), &format!("{base}{path}")).unwrap().header("x-api-key", key).unwrap()
}

#[tokio::test]
async fn sonarr_reads_pass_and_writes_never_arrive() {
    let s = service("sonarr");
    let open = open_client();
    let (guarded, audit) = guarded_client("SONARR", &s.url, services::arr());
    let label = format!("guard-test-{}", std::process::id());

    // Reads work through the guard.
    let status: Value = ok(&guarded, arr_request("GET", &s.url, &s.api_key, "/api/v3/system/status"))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(status["appName"], "Sonarr");
    ok(&guarded, arr_request("GET", &s.url, &s.api_key, "/api/v3/qualityprofile")).await;

    // A write through the guard is refused, and Sonarr never sees it.
    refused(
        &guarded,
        "SONARR",
        arr_request("POST", &s.url, &s.api_key, "/api/v3/tag").json(&json!({ "label": label })).unwrap(),
    )
    .await;
    let tags: Vec<Value> =
        ok(&open, arr_request("GET", &s.url, &s.api_key, "/api/v3/tag")).await.json().await.unwrap();
    assert!(tags.iter().all(|t| t["label"] != label.as_str()), "the refused tag was created anyway");

    // The same write without a guard does take effect, so the refusal above is the guard's doing.
    let created: Value = ok(
        &open,
        arr_request("POST", &s.url, &s.api_key, "/api/v3/tag").json(&json!({ "label": label })).unwrap(),
    )
    .await
    .json()
    .await
    .unwrap();
    let id = created["id"].as_i64().unwrap();

    // Updates, deletes and commands through the guard are refused; the tag survives.
    refused(&guarded, "SONARR", arr_request("DELETE", &s.url, &s.api_key, &format!("/api/v3/tag/{id}")))
        .await;
    refused(
        &guarded,
        "SONARR",
        arr_request("PUT", &s.url, &s.api_key, &format!("/api/v3/tag/{id}"))
            .json(&json!({ "id": id, "label": "changed" }))
            .unwrap(),
    )
    .await;
    let commands = SONARR_COMMANDS.lock().await;
    let commands_before = sonarr_manual_commands(&s).await;
    refused(
        &guarded,
        "SONARR",
        arr_request("POST", &s.url, &s.api_key, "/api/v3/command").json(&json!({ "name": COMMAND })).unwrap(),
    )
    .await;
    no_new_sonarr_command(&s, &commands_before).await;
    // The same command without a guard is in the list afterwards, so the list does show
    // commands that arrive.
    sonarr_control_command(&s).await;
    drop(commands);
    // A release search leaves nothing in Sonarr to look for afterwards; that it is refused
    // by the guard of the service is all that is shown of it here.
    let reason =
        refused(&guarded, "SONARR", arr_request("GET", &s.url, &s.api_key, "/api/v3/release?episodeId=1"))
            .await;
    assert!(!reason.is_empty());
    let tag: Value = ok(&guarded, arr_request("GET", &s.url, &s.api_key, &format!("/api/v3/tag/{id}")))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(tag["label"], label.as_str());

    ok(&open, arr_request("DELETE", &s.url, &s.api_key, &format!("/api/v3/tag/{id}"))).await;

    let records = audit.records();
    assert_eq!(records.iter().filter(|r| r.outcome == "allowed" && r.sent).count(), 3, "{records:?}");
    assert_eq!(records.iter().filter(|r| r.outcome == "rejected" && !r.sent).count(), 5, "{records:?}");
    assert_eq!(records.len(), 8);
    assert!(records.iter().all(|r| r.guard == "SONARR"));
    assert!(records.iter().all(|r| !r.url.contains(&s.api_key)));
}

#[tokio::test]
async fn radarr_lidarr_and_prowlarr_are_readable_and_prowlarr_searches_are_refused() {
    for (name, api, app, allow) in [
        ("radarr", "v3", "Radarr", services::arr as fn() -> _),
        ("lidarr", "v1", "Lidarr", services::arr),
        ("prowlarr", "v1", "Prowlarr", services::prowlarr),
    ] {
        let s = service(name);
        let (guarded, _) = guarded_client(name, &s.url, allow());
        let status: Value =
            ok(&guarded, arr_request("GET", &s.url, &s.api_key, &format!("/api/{api}/system/status")))
                .await
                .json()
                .await
                .unwrap();
        assert_eq!(status["appName"], app);
        refused(
            &guarded,
            name,
            arr_request("POST", &s.url, &s.api_key, &format!("/api/{api}/tag"))
                .json(&json!({ "label": "x" }))
                .unwrap(),
        )
        .await;
        refused(
            &guarded,
            name,
            arr_request("POST", &s.url, &s.api_key, &format!("/api/{api}/command"))
                .json(&json!({ "name": "Backup" }))
                .unwrap(),
        )
        .await;
    }
    let p = service("prowlarr");
    let (guarded, _) = guarded_client("PROWLARR", &p.url, services::prowlarr());
    // With an indexer in place Prowlarr writes every search that arrives to its history: the
    // one made here without a guard is there, and the refused ones must not be.
    let control = format!("mediarr-guard-control-plain-{}", std::process::id());
    let refused_query = format!("mediarr-guard-refused-plain-{}", std::process::id());
    let indexer = with_a_search_that_prowlarr_records(&p, "plain", &control).await;
    refused(
        &guarded,
        "PROWLARR",
        arr_request("GET", &p.url, &p.api_key, &format!("/api/v1/search?query={refused_query}&type=search")),
    )
    .await;
    refused(
        &guarded,
        "PROWLARR",
        arr_request("GET", &p.url, &p.api_key, &format!("/{indexer}/api?t=search&q={refused_query}")),
    )
    .await;
    assert_eq!(prowlarr_searches_for(&p, &refused_query).await, 0, "a refused search reached Prowlarr");
    assert!(prowlarr_searches_for(&p, &control).await > 0);
    // The bed is left as it was found.
    ok(&open_client(), arr_request("DELETE", &p.url, &p.api_key, &format!("/api/v1/indexer/{indexer}")))
        .await;
}

/// Prowlarr's history shows a search only when an indexer was asked, and the test bed's
/// Prowlarr has none. This gives it the bed's own test indexer under a name made from `tag`,
/// makes one search for `control` without a guard, and requires that search to be in the
/// history: after that, a history without the refused searches means they did not arrive.
/// Returns the id of the indexer, for the caller to remove when it is done.
async fn with_a_search_that_prowlarr_records(p: &mediarr_bedtests::Service, tag: &str, control: &str) -> i64 {
    let open = open_client();
    let sources = service("sources");
    let internal: Value = serde_json::from_str(include_str!("../../../testbed/credentials.json")).unwrap();
    let base = format!("{}/torznab", internal["sources"]["internalUrl"].as_str().unwrap());
    let schema: Vec<Value> = ok(&open, arr_request("GET", &p.url, &p.api_key, "/api/v1/indexer/schema"))
        .await
        .json()
        .await
        .unwrap();
    let mut indexer = schema
        .into_iter()
        .find(|entry| entry["implementation"] == "Torznab" && entry["name"] == "Generic Torznab")
        .expect("Prowlarr offers a generic Torznab indexer");
    indexer["name"] = json!(format!("mediarr guard control {tag} {}", std::process::id()));
    indexer["enable"] = json!(true);
    indexer["appProfileId"] = json!(1);
    indexer["priority"] = json!(25);
    for field in indexer["fields"].as_array_mut().unwrap() {
        if field["name"] == "baseUrl" {
            field["value"] = json!(base);
        } else if field["name"] == "apiKey" {
            field["value"] = json!(sources.api_key);
        }
    }
    let added: Value = ok(
        &open,
        arr_request("POST", &p.url, &p.api_key, "/api/v1/indexer?forceSave=true").json(&indexer).unwrap(),
    )
    .await
    .json()
    .await
    .unwrap();
    let id = added["id"].as_i64().expect("the indexer was added");
    ok(
        &open,
        arr_request(
            "GET",
            &p.url,
            &p.api_key,
            &format!("/api/v1/search?query={control}&type=search&indexerIds={id}"),
        ),
    )
    .await;
    let mut recorded = 0;
    for _ in 0..20 {
        recorded = prowlarr_searches_for(p, control).await;
        if recorded > 0 {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(250)).await;
    }
    assert!(
        recorded > 0,
        "a search that was sent is not in Prowlarr's history, so the history proves nothing"
    );
    id
}

/// Gives qBittorrent a torrent from the bed's own tracker, without a guard, and waits until
/// it is listed. Returns its hash and the link it was added from. The caller holds
/// `QBITTORRENT` and is logged in on `open`.
async fn qbit_torrent_to_protect(
    open: &HttpClient,
    s: &mediarr_bedtests::Service,
    category: &str,
) -> (String, String) {
    let src = service("sources");
    let catalog: Vec<Value> =
        ok(open, Request::get(&format!("{}/catalog", src.url)).unwrap()).await.json().await.unwrap();
    let entry = catalog.iter().find(|c| c["title"].as_str().unwrap().starts_with("Sintel.2010")).unwrap();
    let hash = entry["infoHash"].as_str().unwrap().to_string();
    let link =
        format!("http://mediarr-test-sources:8700/dl/torrent/{}.torrent", entry["title"].as_str().unwrap());
    let add = Request::post(&format!("{}/api/v2/torrents/add", s.url))
        .unwrap()
        .form(&[("urls", link.as_str()), ("category", category)])
        .unwrap();
    ok(open, add).await;
    let mut present = false;
    for _ in 0..30 {
        if qbit_lists(open, s, &hash).await {
            present = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(present, "qBittorrent did not register the torrent");
    (hash, link)
}

/// Whether qBittorrent lists the torrent with this hash.
async fn qbit_lists(open: &HttpClient, s: &mediarr_bedtests::Service, hash: &str) -> bool {
    let info = Request::get(&format!("{}/api/v2/torrents/info?hashes={hash}", s.url)).unwrap();
    let list: Vec<Value> = ok(open, info).await.json().await.unwrap();
    !list.is_empty()
}

/// Removes the torrent without a guard and requires qBittorrent to stop listing it: the list
/// that showed it surviving the refused requests does show a removal that arrives.
async fn qbit_remove(open: &HttpClient, s: &mediarr_bedtests::Service, hash: &str) {
    let delete = Request::post(&format!("{}/api/v2/torrents/delete", s.url))
        .unwrap()
        .form(&[("hashes", hash), ("deleteFiles", "true")])
        .unwrap();
    ok(open, delete).await;
    let mut listed = true;
    for _ in 0..30 {
        listed = qbit_lists(open, s, hash).await;
        if !listed {
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(!listed, "qBittorrent still lists a torrent that was removed without a guard");
}

async fn qbit_login(client: &HttpClient, s: &mediarr_bedtests::Service) {
    let login = Request::post(&format!("{}/api/v2/auth/login", s.url))
        .unwrap()
        .form(&[("username", s.username.as_str()), ("password", s.password.as_str())])
        .unwrap();
    // qBittorrent 5.3 answers 204 with an empty body; earlier versions answer 200 "Ok.".
    ok(client, login).await;
    // The session cookie now authorizes API calls.
    let version = ok(client, Request::get(&format!("{}/api/v2/app/version", s.url)).unwrap())
        .await
        .text()
        .await
        .unwrap();
    assert!(version.starts_with('v'), "qBittorrent login did not produce a session: {version:?}");
}

#[tokio::test]
async fn safe_mode_guard_on_a_download_client_refuses_deletes_and_adds() {
    let s = service("qbittorrent");
    let open = open_client();
    let _qbittorrent_state = QBITTORRENT.lock().await;
    qbit_login(&open, &s).await;

    // Make sure there is a torrent to protect.
    let (hash, link) = qbit_torrent_to_protect(&open, &s, "guard-test").await;
    let info_url = format!("{}/api/v2/torrents/info?hashes={hash}", s.url);

    // In safe mode the download client is a guarded host: logging in and reading still work.
    let (guarded, audit) = safe_mode_client("qbittorrent", &s.url, services::qbittorrent());
    qbit_login(&guarded, &s).await;
    let list: Vec<Value> = ok(&guarded, Request::get(&info_url).unwrap()).await.json().await.unwrap();
    assert_eq!(list.len(), 1);

    // Every state change is refused.
    let form = |path: &str, pairs: &[(&str, &str)]| {
        Request::post(&format!("{}{path}", s.url)).unwrap().form(pairs).unwrap()
    };
    refused(
        &guarded,
        "qbittorrent",
        form("/api/v2/torrents/delete", &[("hashes", hash.as_str()), ("deleteFiles", "true")]),
    )
    .await;
    refused(&guarded, "qbittorrent", form("/api/v2/torrents/pause", &[("hashes", "all")])).await;
    refused(&guarded, "qbittorrent", form("/api/v2/torrents/stop", &[("hashes", "all")])).await;
    refused(&guarded, "qbittorrent", form("/api/v2/torrents/add", &[("urls", link.as_str())])).await;
    refused(
        &guarded,
        "qbittorrent",
        form("/api/v2/torrents/setCategory", &[("hashes", hash.as_str()), ("category", "x")]),
    )
    .await;
    refused(
        &guarded,
        "qbittorrent",
        form("/api/v2/app/setPreferences", &[("json", "{\"save_path\":\"/tmp\"}")]),
    )
    .await;
    refused(
        &guarded,
        "qbittorrent",
        Request::get(&format!("{}/api/v2/torrents/delete?hashes={hash}&deleteFiles=true", s.url)).unwrap(),
    )
    .await;

    // The torrent is still there, untouched.
    let after: Vec<Value> = ok(&open, Request::get(&info_url).unwrap()).await.json().await.unwrap();
    assert_eq!(after.len(), 1, "the torrent was removed despite the guard");
    assert_eq!(after[0]["category"], "guard-test");
    assert_eq!(audit.records().iter().filter(|r| r.outcome == "rejected" && !r.sent).count(), 7);

    // The same delete without the guard does remove it.
    qbit_remove(&open, &s, &hash).await;
}

#[tokio::test]
async fn sabnzbd_get_requests_that_mutate_are_refused() {
    let s = service("sabnzbd");
    let api = |query: &str| {
        Request::get(&format!("{}/api?output=json&apikey={}&{query}", s.url, s.api_key)).unwrap()
    };
    let (guarded, audit) = safe_mode_client("sabnzbd", &s.url, services::sabnzbd());
    let sabnzbd_state = SABNZBD.lock().await;

    let queue: Value = ok(&guarded, api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], false);
    ok(&guarded, api("mode=history&limit=5")).await;

    refused(&guarded, "sabnzbd", api("mode=pause")).await;
    refused(&guarded, "sabnzbd", api("mode=queue&name=delete&value=all&del_files=1")).await;
    refused(&guarded, "sabnzbd", api("mode=history&name=delete&value=all")).await;
    refused(
        &guarded,
        "sabnzbd",
        api("mode=addurl&name=http%3A%2F%2Fmediarr-test-sources%3A8700%2Fdl%2Fnzb%2Fx.nzb"),
    )
    .await;
    refused(&guarded, "sabnzbd", api("mode=config&name=speedlimit&value=1")).await;
    refused(&guarded, "sabnzbd", api("mode=shutdown")).await;

    let after: Value = ok(&open_client(), api("mode=queue")).await.json().await.unwrap();
    assert_eq!(after["queue"]["paused"], false, "SABnzbd was paused despite the guard");
    // The same pause without the guard does show in the queue, so the queue would have shown
    // the refused one.
    ok(&open_client(), api("mode=pause")).await;
    let paused: Value = ok(&open_client(), api("mode=queue")).await.json().await.unwrap();
    assert_eq!(paused["queue"]["paused"], true, "SABnzbd does not show a pause that was sent");
    ok(&open_client(), api("mode=resume")).await;
    drop(sabnzbd_state);
    assert!(audit.records().iter().all(|r| !r.url.contains(&s.api_key)), "API key leaked into the audit log");
}

#[tokio::test]
async fn json_rpc_download_clients_allow_reads_and_refuse_mutations() {
    // NZBGet
    let nzbget_state = NZBGET.lock().await;
    let n = service("nzbget");
    let nzb = |method: &str| {
        Request::post(&format!("{}/jsonrpc", n.url))
            .unwrap()
            .header("authorization", &basic(&n.username, &n.password))
            .unwrap()
            .json(&json!({ "method": method, "params": [] }))
            .unwrap()
    };
    let (guarded, _) = safe_mode_client("nzbget", &n.url, services::nzbget());
    let version: Value = ok(&guarded, nzb("version")).await.json().await.unwrap();
    assert!(version["result"].is_string());
    let before: Value = ok(&guarded, nzb("status")).await.json().await.unwrap();
    assert_eq!(
        before["result"]["DownloadPaused"], false,
        "the test bed NZBGet should be running (scripts/testbed up)"
    );
    refused(&guarded, "nzbget", nzb("pausedownload")).await;
    refused(&guarded, "nzbget", nzb("shutdown")).await;
    refused(&guarded, "nzbget", nzb("append")).await;
    refused(&guarded, "nzbget", nzb("saveconfig")).await;
    let status: Value = ok(&open_client(), nzb("status")).await.json().await.unwrap();
    assert_eq!(status["result"]["DownloadPaused"], false, "NZBGet was paused despite the guard");
    // The same call without the guard does pause it, so the refusal above is the guard's doing.
    ok(&open_client(), nzb("pausedownload")).await;
    let paused: Value = ok(&open_client(), nzb("status")).await.json().await.unwrap();
    assert_eq!(paused["result"]["DownloadPaused"], true);
    refused(&guarded, "nzbget", nzb("resumedownload")).await;
    ok(&open_client(), nzb("resumedownload")).await;
    drop(nzbget_state);

    // Transmission: the first call returns 409 with the session id header, by design.
    let t = service("transmission");
    let (guarded, _) = safe_mode_client("transmission", &t.url, services::transmission());
    let rpc = |sid: &str, body: Value| {
        Request::post(&format!("{}/transmission/rpc", t.url))
            .unwrap()
            .header("authorization", &basic(&t.username, &t.password))
            .unwrap()
            .header("x-transmission-session-id", sid)
            .unwrap()
            .json(&body)
            .unwrap()
    };
    let first = guarded.execute(rpc("", json!({ "method": "session-get" }))).await.unwrap();
    let sid = first.headers().get("x-transmission-session-id").unwrap().to_str().unwrap().to_string();
    let session: Value =
        ok(&guarded, rpc(&sid, json!({ "method": "session-get" }))).await.json().await.unwrap();
    assert_eq!(session["result"], "success");
    let before = session["arguments"]["download-dir"].clone();
    refused(
        &guarded,
        "transmission",
        rpc(&sid, json!({ "method": "session-set", "arguments": { "download-dir": "/tmp/changed" } })),
    )
    .await;
    refused(
        &guarded,
        "transmission",
        rpc(
            &sid,
            json!({ "method": "torrent-remove", "arguments": { "ids": [1], "delete-local-data": true } }),
        ),
    )
    .await;
    refused(
        &guarded,
        "transmission",
        rpc(&sid, json!({ "method": "torrent-add", "arguments": { "filename": "magnet:?xt=urn:btih:0" } })),
    )
    .await;
    let download_dir = || async {
        let session: Value =
            ok(&open_client(), rpc(&sid, json!({ "method": "session-get" }))).await.json().await.unwrap();
        session["arguments"]["download-dir"].clone()
    };
    assert_eq!(
        download_dir().await,
        before,
        "Transmission's download directory was changed by a refused request"
    );
    // The same change without the guard does arrive, so the directory would show it; then it
    // is put back.
    let set =
        |dir: &Value| rpc(&sid, json!({ "method": "session-set", "arguments": { "download-dir": dir } }));
    ok(&open_client(), set(&json!("/tmp/changed"))).await;
    assert_eq!(download_dir().await, json!("/tmp/changed"));
    ok(&open_client(), set(&before)).await;
    assert_eq!(download_dir().await, before);
    // The refused removal and the refused addition are not looked for in Transmission: this
    // test adds no torrent of its own to see removed. That its guard refused them is all that
    // is shown of those two.

    // Deluge
    let d = service("deluge");
    let (guarded, _) = safe_mode_client("deluge", &d.url, services::deluge());
    let call = |method: &str, params: Value| {
        Request::post(&format!("{}/json", d.url))
            .unwrap()
            .json(&json!({ "method": method, "params": params, "id": 1 }))
            .unwrap()
    };
    let login: Value = ok(&guarded, call("auth.login", json!([d.password]))).await.json().await.unwrap();
    assert_eq!(login["result"], true);
    ok(&guarded, call("web.connected", json!([]))).await;
    refused(&guarded, "deluge", call("core.pause_session", json!([]))).await;
    refused(&guarded, "deluge", call("core.remove_torrent", json!(["0", true]))).await;
    refused(&guarded, "deluge", call("core.set_config", json!([{ "download_location": "/tmp" }]))).await;
    refused(&guarded, "deluge", call("web.connect", json!(["host"]))).await;
    // Deluge's web interface in the test bed shows nothing that these requests would change
    // and that can be read back afterwards; the refusals by its guard are what is shown.
}

#[tokio::test]
async fn media_servers_are_readable_and_scans_are_refused() {
    let j = service("jellyfin");
    let (guarded, _) = safe_mode_client("jellyfin", &j.url, services::jellyfin());
    let info: Value = ok(&guarded, Request::get(&format!("{}/System/Info/Public", j.url)).unwrap())
        .await
        .json()
        .await
        .unwrap();
    assert!(info["Version"].is_string());
    let wizard_before = info["StartupWizardCompleted"].clone();
    assert!(wizard_before.is_boolean(), "{info}");
    refused(&guarded, "jellyfin", Request::post(&format!("{}/Library/Refresh", j.url)).unwrap()).await;
    refused(&guarded, "jellyfin", Request::post(&format!("{}/Startup/Complete", j.url)).unwrap()).await;
    // The one thing this server shows of itself without a login: whether its set-up was
    // completed. The refused request would have completed it.
    let info: Value = ok(&open_client(), Request::get(&format!("{}/System/Info/Public", j.url)).unwrap())
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(info["StartupWizardCompleted"], wizard_before, "the set-up state changed");
    refused(
        &guarded,
        "jellyfin",
        Request::delete(&format!("{}/Items/0f8fad5bd9cb469fa16570867728950e", j.url)).unwrap(),
    )
    .await;

    let e = service("emby");
    let (guarded, _) = safe_mode_client("emby", &e.url, services::jellyfin());
    let info: Value = ok(&guarded, Request::get(&format!("{}/emby/System/Info/Public", e.url)).unwrap())
        .await
        .json()
        .await
        .unwrap();
    assert!(info["Version"].is_string());
    refused(&guarded, "emby", Request::post(&format!("{}/emby/Library/Refresh", e.url)).unwrap()).await;

    let p = service("plex");
    let (guarded, _) = safe_mode_client("plex", &p.url, services::plex());
    let identity =
        Request::get(&format!("{}/identity", p.url)).unwrap().header("accept", "application/json").unwrap();
    let id: Value = ok(&guarded, identity).await.json().await.unwrap();
    assert!(id["MediaContainer"]["machineIdentifier"].is_string());
    // Plex starts scans with GET.
    refused(&guarded, "plex", Request::get(&format!("{}/library/sections/all/refresh", p.url)).unwrap())
        .await;
    refused(
        &guarded,
        "plex",
        Request::get(&format!("{}/library/sections/1/refresh?force=1", p.url)).unwrap(),
    )
    .await;
    refused(&guarded, "plex", Request::get(&format!("{}/library/sections/1/emptyTrash", p.url)).unwrap())
        .await;
    refused(&guarded, "plex", Request::put(&format!("{}/library/sections/1/emptyTrash", p.url)).unwrap())
        .await;
}

#[tokio::test]
async fn a_live_env_file_guards_every_service_it_lists() {
    // The same loader that reads the user's `.env.live`, pointed at the test bed.
    let names = [
        "sonarr",
        "radarr",
        "lidarr",
        "prowlarr",
        "bazarr",
        "qbittorrent",
        "sabnzbd",
        "nzbget",
        "transmission",
        "deluge",
        "plex",
        "jellyfin",
        "emby",
    ];
    // Every service of the bed that speaks HTTP is in the list, but for the test indexer.
    let mut in_the_bed: Vec<String> = service_names().into_iter().filter(|n| n != "sources").collect();
    in_the_bed.sort();
    let mut listed: Vec<String> = names.iter().map(|n| n.to_string()).collect();
    listed.sort();
    assert_eq!(listed, in_the_bed);
    let text: String =
        names.iter().map(|n| format!("{}_URL={}\n", n.to_uppercase(), service(n).url)).collect();
    let dir = tempfile::tempdir_in(std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap()).unwrap();
    let path = dir.path().join(".env.live");
    std::fs::write(&path, text).unwrap();

    let env = LiveEnv::load(&path).unwrap();
    assert_eq!(env.configured_services().len(), names.len());
    let policy = env.policy().unwrap();
    let audit = std::sync::Arc::new(mediarr_http::MemoryAudit::default());
    let client = HttpClient::builder().policy(policy).audit(audit.clone()).build().unwrap();
    let nzbget_state = NZBGET.lock().await;
    let sabnzbd_state = SABNZBD.lock().await;

    // For every listed service: a read in its own API that the service answers, and a
    // state-changing request in its own API that the guard made from the file refuses.
    let (nzbget, transmission, deluge) = (service("nzbget"), service("transmission"), service("deluge"));
    let nzb = |method: &str| {
        Request::post(&format!("{}/jsonrpc", nzbget.url))
            .unwrap()
            .header("authorization", &basic(&nzbget.username, &nzbget.password))
            .unwrap()
            .json(&json!({ "method": method, "params": [] }))
            .unwrap()
    };
    let transmission_rpc = |body: Value| {
        Request::post(&format!("{}/transmission/rpc", transmission.url))
            .unwrap()
            .header("authorization", &basic(&transmission.username, &transmission.password))
            .unwrap()
            .json(&body)
            .unwrap()
    };
    let deluge_call = |method: &str, params: Value| {
        Request::post(&format!("{}/json", deluge.url))
            .unwrap()
            .json(&json!({ "method": method, "params": params, "id": 1 }))
            .unwrap()
    };
    let sab = service("sabnzbd");
    let sab_api = |query: &str| {
        Request::get(&format!("{}/api?output=json&apikey={}&{query}", sab.url, sab.api_key)).unwrap()
    };
    let sab_paused = || async {
        let queue: Value = ok(&open_client(), sab_api("mode=queue")).await.json().await.unwrap();
        queue["queue"]["paused"] == true
    };
    let nzbget_paused = || async {
        let status: Value = ok(&open_client(), nzb("status")).await.json().await.unwrap();
        status["result"]["DownloadPaused"] == true
    };
    assert!(
        !sab_paused().await && !nzbget_paused().await,
        "the test bed should be running (scripts/testbed up)"
    );

    for n in names {
        let s = service(n);
        let guard = n.to_uppercase();
        let get = |path: &str| Request::get(&format!("{}{path}", s.url)).unwrap();
        let post = |path: &str| Request::post(&format!("{}{path}", s.url)).unwrap();
        let (read, write): (Request, Request) = match n {
            "sonarr" | "radarr" => (
                arr_request("GET", &s.url, &s.api_key, "/api/v3/system/status"),
                arr_request("POST", &s.url, &s.api_key, "/api/v3/command")
                    .json(&json!({ "name": COMMAND }))
                    .unwrap(),
            ),
            "lidarr" | "prowlarr" => (
                arr_request("GET", &s.url, &s.api_key, "/api/v1/system/status"),
                arr_request("POST", &s.url, &s.api_key, "/api/v1/tag")
                    .json(&json!({ "label": "x" }))
                    .unwrap(),
            ),
            "bazarr" => (
                get("/api/system/status").header("x-api-key", &s.api_key).unwrap(),
                post("/api/system/settings").header("x-api-key", &s.api_key).unwrap(),
            ),
            "qbittorrent" => (
                post("/api/v2/auth/login")
                    .form(&[("username", s.username.as_str()), ("password", s.password.as_str())])
                    .unwrap(),
                post("/api/v2/torrents/stop").form(&[("hashes", "all")]).unwrap(),
            ),
            "sabnzbd" => (sab_api("mode=queue"), sab_api("mode=pause")),
            "nzbget" => (nzb("version"), nzb("pausedownload")),
            "transmission" => (
                transmission_rpc(json!({ "method": "session-get" })),
                transmission_rpc(
                    json!({ "method": "session-set", "arguments": { "download-dir": "/tmp/changed" } }),
                ),
            ),
            "deluge" => {
                (deluge_call("auth.login", json!([s.password])), deluge_call("core.pause_session", json!([])))
            }
            "plex" => (
                get("/identity").header("accept", "application/json").unwrap(),
                get("/library/sections/all/refresh"),
            ),
            "jellyfin" => (get("/System/Info/Public"), post("/Library/Refresh")),
            "emby" => (get("/emby/System/Info/Public"), post("/emby/Library/Refresh")),
            other => panic!("no requests are written for {other}"),
        };
        // The answer is the service's own: it arrived. Transmission answers a first call with
        // 409 and a session id, by design; that is an answer too.
        let answer = client.execute(read).await.unwrap_or_else(|e| panic!("{n}: the read was not sent: {e}"));
        let status = answer.status();
        assert!(
            status.is_success() || (n == "transmission" && status.as_u16() == 409),
            "{n}: the read was answered with {status}"
        );
        refused(&client, &guard, write).await;
        // A request that belongs to no service's API is refused by the same guard.
        for method in ["DELETE", "PUT", "PATCH", "POST"] {
            let req = Request::new(method.parse().unwrap(), &format!("{}/api/v3/series/1", s.url))
                .unwrap()
                .json(&json!({}))
                .unwrap();
            refused(&client, &guard, req).await;
        }
    }
    // Bazarr GET handlers that write configuration or query providers are refused.
    let b = service("bazarr");
    refused(&client, "BAZARR", Request::get(&format!("{}/api/providers/movies?radarrid=1", b.url)).unwrap())
        .await;
    refused(&client, "BAZARR", Request::get(&format!("{}/api/plex/oauth/servers", b.url)).unwrap()).await;

    // On the receiving side, where a service shows it: the pauses did not happen.
    assert!(!sab_paused().await, "SABnzbd was paused by a refused request");
    assert!(!nzbget_paused().await, "NZBGet was paused by a refused request");
    // And those two do pause when the same request is sent without the guard.
    ok(&open_client(), sab_api("mode=pause")).await;
    assert!(sab_paused().await, "SABnzbd does not show a pause that was sent");
    ok(&open_client(), sab_api("mode=resume")).await;
    ok(&open_client(), nzb("pausedownload")).await;
    assert!(nzbget_paused().await, "NZBGet does not show a pause that was sent");
    ok(&open_client(), nzb("resumedownload")).await;
    drop(sabnzbd_state);
    drop(nzbget_state);

    // The record: per service one read that was sent and five refusals, each under the name
    // the file gave the service, and two more refusals for Bazarr.
    let records = audit.records();
    for n in names {
        let guard = n.to_uppercase();
        let of_service: Vec<_> = records.iter().filter(|r| r.guard == guard).collect();
        let extra = if n == "bazarr" { 2 } else { 0 };
        assert_eq!(of_service.iter().filter(|r| r.outcome == "allowed" && r.sent).count(), 1, "{n}");
        assert_eq!(
            of_service.iter().filter(|r| r.outcome == "rejected" && !r.sent).count(),
            5 + extra,
            "{n}"
        );
        assert_eq!(of_service.len(), 6 + extra, "{n}: {of_service:?}");
    }
    assert_eq!(records.len(), names.len() * 6 + 2);
}

// ----- bypasses found by review, replayed against the running services ---------------------------

#[tokio::test]
async fn other_spellings_of_the_sonarr_address_cannot_start_a_command() {
    let s = service("sonarr");
    let port = mediarr_http::Url::parse(&s.url).unwrap().port().unwrap();
    // The guard is built the way `.env.live` builds it.
    let policy = LiveEnv::parse(&format!("SONARR_URL={}\n", s.url)).unwrap().policy().unwrap();
    let client = HttpClient::builder().policy(policy).build().unwrap();
    let open = open_client();

    // Something for the refused requests to change: a tag to delete, and the list of commands
    // started through the API, which is shown to grow when such a command does arrive.
    let label = format!("spelling-test-{}", std::process::id());
    let created: Value = ok(
        &open,
        arr_request("POST", &s.url, &s.api_key, "/api/v3/tag").json(&json!({ "label": label })).unwrap(),
    )
    .await
    .json()
    .await
    .unwrap();
    let tag = created["id"].as_i64().unwrap();
    let start = |base: &str| {
        arr_request("POST", base, &s.api_key, "/api/v3/command").json(&json!({ "name": COMMAND })).unwrap()
    };
    let commands = SONARR_COMMANDS.lock().await;
    sonarr_control_command(&s).await;
    let before = sonarr_manual_commands(&s).await;

    for host in [
        "127.0.0.1",
        "[::ffff:127.0.0.1]",
        "0.0.0.0",
        "[::]",
        "localhost",
        "localhost.",
        "2130706433",
        "127.1",
    ] {
        let base = format!("http://{host}:{port}");
        refused(&client, "SONARR", start(&base)).await;
        refused(&client, "SONARR", arr_request("DELETE", &base, &s.api_key, &format!("/api/v3/tag/{tag}")))
            .await;
        // Reads through the same spelling are recognized as Sonarr reads.
        let read = client.check(&arr_request("GET", &base, &s.api_key, "/api/v3/system/status")).await;
        assert!(
            matches!(&read, mediarr_http::Decision::Allowed { guard, .. } if guard == "SONARR"),
            "{host}: {read:?}"
        );
    }
    no_new_sonarr_command(&s, &before).await;
    drop(commands);
    let survivor: Value = ok(&open, arr_request("GET", &s.url, &s.api_key, &format!("/api/v3/tag/{tag}")))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(survivor["label"], label.as_str(), "the tag was deleted by a refused request");
    ok(&open, arr_request("DELETE", &s.url, &s.api_key, &format!("/api/v3/tag/{tag}"))).await;
}

#[tokio::test]
async fn nzbget_acts_only_on_the_method_the_guard_judged() {
    let _nzbget_state = NZBGET.lock().await;
    let n = service("nzbget");
    let auth = basic(&n.username, &n.password);
    let raw = |body: &str| {
        Request::post(&format!("{}/jsonrpc", n.url))
            .unwrap()
            .header("authorization", &auth)
            .unwrap()
            .body("application/json", body.to_string())
            .unwrap()
    };
    let paused = || async {
        let status: Value =
            ok(&open_client(), raw(r#"{"method":"status","params":[]}"#)).await.json().await.unwrap();
        status["result"]["DownloadPaused"] == true
    };
    assert!(!paused().await, "the test bed NZBGet should be running (scripts/testbed up)");
    let (guarded, _) = safe_mode_client("nzbget", &n.url, services::nzbget());

    for body in [
        r#"{"x":{"method":"pausedownload"},"method":"version"}"#,
        r#"{"method":"pausedownload","method":"version"}"#,
        r#"{"method":"version","method":"pausedownload"}"#,
        r#"{"params":[{"method":"pausedownload"}],"method":"version"}"#,
        r#"{"method":"version","params":["\"method\":\"pausedownload\""],"Method":"pausedownload"}"#,
    ] {
        refused(&guarded, "nzbget", raw(body)).await;
        assert!(!paused().await, "NZBGet was paused by {body}");
    }

    // What is allowed is sent in one unambiguous form and NZBGet answers the call that was judged.
    let sloppy = "{ \"params\":[], \"\\u006dethod\" : \"version\" }";
    let version: Value = ok(&guarded, raw(sloppy)).await.json().await.unwrap();
    assert!(
        version["result"].as_str().is_some_and(|v| v.chars().next().is_some_and(|c| c.is_ascii_digit())),
        "{version}"
    );
    assert!(!paused().await);
}

#[tokio::test]
async fn searches_cannot_be_reached_with_case_or_encoding_tricks() {
    let p = service("prowlarr");
    let (guarded, _) = guarded_client("PROWLARR", &p.url, services::prowlarr());
    // With an indexer in place every search that arrives is written to the history: the one
    // made here without a guard is, and the refused ones below must not be.
    let control = format!("mediarr-guard-control-spellings-{}", std::process::id());
    let indexer = with_a_search_that_prowlarr_records(&p, "spellings", &control).await;
    for path in [
        "/api/v1/Search?query=mediarr-guard-probe&type=search",
        "/api/V1/search?query=mediarr-guard-probe&type=search",
        "/api/v1/%73earch?query=mediarr-guard-probe&type=search",
        "/API/V1/SEARCH?query=mediarr-guard-probe",
        "/1/Api?t=search&q=mediarr-guard-probe",
        "/api/v1/search;x?query=mediarr-guard-probe",
        // Prowlarr's routes accept these spellings of an indexer id; a digit pattern does not.
        "/api/v1/indexer/+1/newznab?t=search&q=mediarr-guard-probe",
        "/api/v1/indexer/%201/newznab?t=search&q=mediarr-guard-probe",
        "/api/v1/indexer/1%20/newznab?t=search&q=mediarr-guard-probe",
        "/api/v1/indexer/+1/download?link=mediarr-guard-probe",
        "/+1/api?t=search&q=mediarr-guard-probe",
    ] {
        refused(&guarded, "PROWLARR", arr_request("GET", &p.url, &p.api_key, path)).await;
    }
    assert_eq!(
        prowlarr_searches_for(&p, "mediarr-guard-probe").await,
        0,
        "a refused search reached Prowlarr"
    );
    assert!(prowlarr_searches_for(&p, &control).await > 0);
    // The bed is left as it was found.
    ok(&open_client(), arr_request("DELETE", &p.url, &p.api_key, &format!("/api/v1/indexer/{indexer}")))
        .await;

    let s = service("sonarr");
    let (guarded, _) = guarded_client("SONARR", &s.url, services::arr());
    for path in
        ["/api/v3/Release?seriesId=1&seasonNumber=1", "/api/V3/release", "/api/v3/%72elease?episodeId=1"]
    {
        refused(&guarded, "SONARR", arr_request("GET", &s.url, &s.api_key, path)).await;
    }
    // The same spellings of an ordinary read are still served.
    ok(&guarded, arr_request("GET", &s.url, &s.api_key, "/API/V3/System/Status")).await;
}

#[tokio::test]
async fn sabnzbd_benchmark_and_unknown_parameters_are_refused() {
    let s = service("sabnzbd");
    let api = |query: &str| {
        Request::get(&format!("{}/api?output=json&apikey={}&{query}", s.url, s.api_key)).unwrap()
    };
    let (guarded, _) = safe_mode_client("sabnzbd", &s.url, services::sabnzbd());
    refused(&guarded, "sabnzbd", api("mode=fullstatus&calculate_performance=1")).await;
    refused(&guarded, "sabnzbd", api("mode=fullstatus&Calculate_Performance=1")).await;
    refused(&guarded, "sabnzbd", api("mode=queue&unknown=1")).await;
    let status: Value = ok(&guarded, api("mode=fullstatus&skip_dashboard=1")).await.json().await.unwrap();
    assert!(status["status"].is_object());
}

/// Declares every HTTP service of the test bed as a disposable test service, for as long as
/// the returned values are held. A declared port is exempt from the rule that protects the
/// user's real services against unlisted ports on this machine, and from nothing else: safe
/// mode judges it as it judges any destination. So what a test then sees refused is refused
/// by safe mode, also on a machine whose own live environment file lists real services.
fn bed_declared_disposable() -> Vec<mediarr_http::disposable::Declared> {
    service_names()
        .iter()
        .map(|name| {
            let url = mediarr_http::Url::parse(&service(name).url).unwrap();
            let address = std::net::SocketAddr::new(
                url.host_str().unwrap().parse().expect("the test bed is addressed by number"),
                url.port().unwrap(),
            );
            mediarr_http::disposable::declare(address).unwrap_or_else(|e| panic!("{name}: {e}"))
        })
        .collect()
}

#[tokio::test]
async fn safe_mode_sends_nothing_to_services_nobody_registered() {
    // A safe-mode client that was never told about these services cannot reach them at all:
    // several of them change state on a GET, so the method proves nothing.
    let _declared = bed_declared_disposable();
    let client = HttpClient::builder().safe_mode(true).build().unwrap();
    let open = open_client();
    let nzbget_state = NZBGET.lock().await;
    let sabnzbd_state = SABNZBD.lock().await;
    const UNREGISTERED: &str = "only registered services are contacted on this machine";
    let turned_away = |request: Request| {
        let client = &client;
        async move {
            let reason = refused(client, "safe-mode", request).await;
            assert!(reason.contains(UNREGISTERED), "refused for another reason: {reason}");
        }
    };

    // What the refused requests would change, as the services show it before.
    let s = service("sonarr");
    let label = format!("safe-mode-test-{}", std::process::id());
    let kept: Value = ok(
        &open,
        arr_request("POST", &s.url, &s.api_key, "/api/v3/tag")
            .json(&json!({ "label": format!("{label}-kept") }))
            .unwrap(),
    )
    .await
    .json()
    .await
    .unwrap();
    let kept_id = kept["id"].as_i64().unwrap();
    let q = service("qbittorrent");
    let qbittorrent_state = QBITTORRENT.lock().await;
    qbit_login(&open, &q).await;
    let (torrent, _) = qbit_torrent_to_protect(&open, &q, "safe-mode-test").await;
    let commands = SONARR_COMMANDS.lock().await;
    sonarr_control_command(&s).await;
    let commands_before = sonarr_manual_commands(&s).await;
    let nzbget = service("nzbget");
    let nzbget_paused = || async {
        let status = Request::post(&format!("{}/jsonrpc", nzbget.url))
            .unwrap()
            .header("authorization", &basic(&nzbget.username, &nzbget.password))
            .unwrap()
            .json(&json!({ "method": "status", "params": [] }))
            .unwrap();
        let status: Value = ok(&open, status).await.json().await.unwrap();
        status["result"]["DownloadPaused"] == true
    };
    assert!(!nzbget_paused().await, "the test bed NZBGet should be running (scripts/testbed up)");

    turned_away(
        arr_request("POST", &s.url, &s.api_key, "/api/v3/tag").json(&json!({ "label": label })).unwrap(),
    )
    .await;
    turned_away(
        arr_request("POST", &s.url, &s.api_key, "/api/v3/command").json(&json!({ "name": COMMAND })).unwrap(),
    )
    .await;
    turned_away(arr_request("DELETE", &s.url, &s.api_key, &format!("/api/v3/tag/{kept_id}"))).await;
    turned_away(arr_request("GET", &s.url, &s.api_key, "/api/v3/system/status")).await;
    turned_away(
        Request::post(&format!("{}/api/v2/torrents/delete", q.url))
            .unwrap()
            .form(&[("hashes", "all")])
            .unwrap(),
    )
    .await;

    // State changes that travel as GET.
    let sab = service("sabnzbd");
    let sab_api = |query: &str| {
        Request::get(&format!("{}/api?{query}&output=json&apikey={}", sab.url, sab.api_key)).unwrap()
    };
    turned_away(sab_api("mode=pause")).await;
    turned_away(sab_api("mode=queue&name=delete&value=all")).await;
    turned_away(Request::get(&format!("{}/jsonrpc/shutdown", nzbget.url)).unwrap()).await;
    turned_away(Request::get(&format!("{}/jsonrpc/pausedownload", nzbget.url)).unwrap()).await;
    let plex = service("plex");
    turned_away(Request::get(&format!("{}/library/sections/1/refresh", plex.url)).unwrap()).await;

    // And not one service of the bed is so much as read, by number or by name.
    for name in service_names() {
        let url = service(&name).url;
        turned_away(Request::get(&format!("{url}/")).unwrap()).await;
        let port = mediarr_http::Url::parse(&url).unwrap().port().unwrap();
        let by_name =
            refused(&client, "safe-mode", Request::get(&format!("http://localhost:{port}/")).unwrap()).await;
        assert!(
            by_name.contains("this host name is not registered, so it is not looked up"),
            "{name}: {by_name}"
        );
    }

    // Nothing arrived. SABnzbd's queue is not paused, and NZBGet still runs and is not paused.
    let queue: Value = ok(&open, sab_api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], json!(false), "{queue}");
    assert!(!nzbget_paused().await, "NZBGet was paused or shut down by a refused request");
    drop(sabnzbd_state);
    drop(nzbget_state);
    // Sonarr: the new tag does not exist, the old one does, and no command was started.
    let tags: Vec<Value> =
        ok(&open, arr_request("GET", &s.url, &s.api_key, "/api/v3/tag")).await.json().await.unwrap();
    assert!(tags.iter().all(|t| t["label"] != label.as_str()), "a refused tag was created");
    assert!(tags.iter().any(|t| t["id"] == kept_id), "a tag was deleted by a refused request");
    no_new_sonarr_command(&s, &commands_before).await;
    drop(commands);
    // qBittorrent: the torrent is still listed, and goes when the same removal is sent
    // without safe mode in the way.
    assert!(qbit_lists(&open, &q, &torrent).await, "the torrent was removed by a refused request");
    qbit_remove(&open, &q, &torrent).await;
    drop(qbittorrent_state);
    // Plex shows nothing of a scan that was asked for on a server that is not set up; the
    // refusal above is all that is shown for it.

    ok(&open, arr_request("DELETE", &s.url, &s.api_key, &format!("/api/v3/tag/{kept_id}"))).await;
}

#[tokio::test]
async fn safe_mode_reads_registered_services_through_their_allowlists() {
    let s = service("sonarr");
    let sab = service("sabnzbd");
    let mut policy = Policy::new();
    policy.guard_service("sonarr", &s.url, services::arr()).unwrap();
    policy.guard_service("sabnzbd", &sab.url, services::sabnzbd()).unwrap();
    let client = HttpClient::builder().policy(policy).safe_mode(true).build().unwrap();
    assert!(client.policy().safe_mode());

    let status: Value = ok(&client, arr_request("GET", &s.url, &s.api_key, "/api/v3/system/status"))
        .await
        .json()
        .await
        .unwrap();
    assert!(status["version"].is_string());
    refused(
        &client,
        "sonarr",
        arr_request("POST", &s.url, &s.api_key, "/api/v3/command")
            .json(&json!({ "name": "RssSync" }))
            .unwrap(),
    )
    .await;
    let sab_api = |query: &str| {
        Request::get(&format!("{}/api?{query}&output=json&apikey={}", sab.url, sab.api_key)).unwrap()
    };
    let sabnzbd_state = SABNZBD.lock().await;
    let queue: Value = ok(&client, sab_api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], json!(false), "{queue}");
    refused(&client, "sabnzbd", sab_api("mode=pause")).await;
    let queue: Value = ok(&client, sab_api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], json!(false), "{queue}");
    drop(sabnzbd_state);
}
