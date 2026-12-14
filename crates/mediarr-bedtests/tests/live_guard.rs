//! The read-only guard and safe mode, exercised against real running services.
//!
//! The disposable test bed containers stand in for the user's real installs: each one is
//! registered as a guarded host, exactly as `.env.live` hosts are, and the tests prove that reads
//! work, that state-changing requests are refused before they are sent, and that the service's
//! state is in fact unchanged afterwards. A second, unguarded client observes the service and
//! shows that the same request does take effect when nothing guards it.

#![allow(clippy::disallowed_methods)] // The test writes its own temporary `.env.live` fixture.

use mediarr_bedtests::{guarded_client, ok, open_client, service};
use mediarr_http::allowlist::services;
use mediarr_http::{HttpClient, LiveEnv, Policy, Request};
use serde_json::{Value, json};

/// Tests that look at NZBGet's pause state take this, so one test's deliberate pause is never
/// seen by another.
static NZBGET: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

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

async fn refused(client: &HttpClient, request: Request) {
    let what = format!("{} {}", request.method, request.url);
    match client.execute(request).await {
        Err(e) if e.is_refused() => {}
        Err(e) => panic!("{what}: expected a guard refusal, got {e}"),
        Ok(r) => panic!("{what}: expected a guard refusal, but it was sent (status {})", r.status()),
    }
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
    refused(&guarded, arr_request("DELETE", &s.url, &s.api_key, &format!("/api/v3/tag/{id}"))).await;
    refused(
        &guarded,
        arr_request("PUT", &s.url, &s.api_key, &format!("/api/v3/tag/{id}"))
            .json(&json!({ "id": id, "label": "changed" }))
            .unwrap(),
    )
    .await;
    refused(
        &guarded,
        arr_request("POST", &s.url, &s.api_key, "/api/v3/command")
            .json(&json!({ "name": "RssSync" }))
            .unwrap(),
    )
    .await;
    refused(&guarded, arr_request("GET", &s.url, &s.api_key, "/api/v3/release?episodeId=1")).await;
    let tag: Value = ok(&guarded, arr_request("GET", &s.url, &s.api_key, &format!("/api/v3/tag/{id}")))
        .await
        .json()
        .await
        .unwrap();
    assert_eq!(tag["label"], label.as_str());

    ok(&open, arr_request("DELETE", &s.url, &s.api_key, &format!("/api/v3/tag/{id}"))).await;

    let records = audit.records();
    assert!(records.iter().any(|r| r.outcome == "allowed"));
    assert_eq!(records.iter().filter(|r| r.outcome == "rejected").count(), 5);
    assert!(records.iter().all(|r| r.outcome != "rejected" || !r.sent), "a rejected request was sent");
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
            arr_request("POST", &s.url, &s.api_key, &format!("/api/{api}/tag"))
                .json(&json!({ "label": "x" }))
                .unwrap(),
        )
        .await;
        refused(
            &guarded,
            arr_request("POST", &s.url, &s.api_key, &format!("/api/{api}/command"))
                .json(&json!({ "name": "Backup" }))
                .unwrap(),
        )
        .await;
    }
    let p = service("prowlarr");
    let (guarded, _) = guarded_client("PROWLARR", &p.url, services::prowlarr());
    refused(&guarded, arr_request("GET", &p.url, &p.api_key, "/api/v1/search?query=ubuntu&type=search"))
        .await;
    refused(&guarded, arr_request("GET", &p.url, &p.api_key, "/1/api?t=search&q=ubuntu")).await;
    // Nothing was recorded in Prowlarr's history by the refused searches.
    let history: Value =
        ok(&open_client(), arr_request("GET", &p.url, &p.api_key, "/api/v1/history?page=1&pageSize=50"))
            .await
            .json()
            .await
            .unwrap();
    let queries =
        history["records"].as_array().unwrap().iter().filter(|r| r["data"]["query"] == "ubuntu").count();
    assert_eq!(queries, 0, "a refused search reached Prowlarr");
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
    let src = service("sources");
    let open = open_client();
    qbit_login(&open, &s).await;

    // Make sure there is a torrent to protect.
    let catalog: Vec<Value> =
        ok(&open, Request::get(&format!("{}/catalog", src.url)).unwrap()).await.json().await.unwrap();
    let entry = catalog.iter().find(|c| c["title"].as_str().unwrap().starts_with("Sintel.2010")).unwrap();
    let hash = entry["infoHash"].as_str().unwrap().to_string();
    let link =
        format!("http://mediarr-test-sources:8700/dl/torrent/{}.torrent", entry["title"].as_str().unwrap());
    let add = Request::post(&format!("{}/api/v2/torrents/add", s.url))
        .unwrap()
        .form(&[("urls", link.as_str()), ("category", "guard-test")])
        .unwrap();
    ok(&open, add).await;
    let info_url = format!("{}/api/v2/torrents/info?hashes={hash}", s.url);
    let mut present = false;
    for _ in 0..30 {
        let list: Vec<Value> = ok(&open, Request::get(&info_url).unwrap()).await.json().await.unwrap();
        if !list.is_empty() {
            present = true;
            break;
        }
        tokio::time::sleep(std::time::Duration::from_millis(500)).await;
    }
    assert!(present, "qBittorrent did not register the torrent");

    // In safe mode the download client is a guarded host: logging in and reading still work.
    let (guarded, audit) = guarded_client("safe-mode:qbittorrent", &s.url, services::qbittorrent());
    qbit_login(&guarded, &s).await;
    let list: Vec<Value> = ok(&guarded, Request::get(&info_url).unwrap()).await.json().await.unwrap();
    assert_eq!(list.len(), 1);

    // Every state change is refused.
    let form = |path: &str, pairs: &[(&str, &str)]| {
        Request::post(&format!("{}{path}", s.url)).unwrap().form(pairs).unwrap()
    };
    refused(&guarded, form("/api/v2/torrents/delete", &[("hashes", hash.as_str()), ("deleteFiles", "true")]))
        .await;
    refused(&guarded, form("/api/v2/torrents/pause", &[("hashes", "all")])).await;
    refused(&guarded, form("/api/v2/torrents/stop", &[("hashes", "all")])).await;
    refused(&guarded, form("/api/v2/torrents/add", &[("urls", link.as_str())])).await;
    refused(&guarded, form("/api/v2/torrents/setCategory", &[("hashes", hash.as_str()), ("category", "x")]))
        .await;
    refused(&guarded, form("/api/v2/app/setPreferences", &[("json", "{\"save_path\":\"/tmp\"}")])).await;
    refused(
        &guarded,
        Request::get(&format!("{}/api/v2/torrents/delete?hashes={hash}&deleteFiles=true", s.url)).unwrap(),
    )
    .await;

    // The torrent is still there, untouched.
    let after: Vec<Value> = ok(&open, Request::get(&info_url).unwrap()).await.json().await.unwrap();
    assert_eq!(after.len(), 1, "the torrent was removed despite the guard");
    assert_eq!(after[0]["category"], "guard-test");
    assert!(audit.records().iter().all(|r| r.outcome != "rejected" || !r.sent));

    ok(&open, form("/api/v2/torrents/delete", &[("hashes", hash.as_str()), ("deleteFiles", "true")])).await;
}

#[tokio::test]
async fn sabnzbd_get_requests_that_mutate_are_refused() {
    let s = service("sabnzbd");
    let api = |query: &str| {
        Request::get(&format!("{}/api?output=json&apikey={}&{query}", s.url, s.api_key)).unwrap()
    };
    let (guarded, audit) = guarded_client("safe-mode:sabnzbd", &s.url, services::sabnzbd());

    let queue: Value = ok(&guarded, api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], false);
    ok(&guarded, api("mode=history&limit=5")).await;

    refused(&guarded, api("mode=pause")).await;
    refused(&guarded, api("mode=queue&name=delete&value=all&del_files=1")).await;
    refused(&guarded, api("mode=history&name=delete&value=all")).await;
    refused(&guarded, api("mode=addurl&name=http%3A%2F%2Fmediarr-test-sources%3A8700%2Fdl%2Fnzb%2Fx.nzb"))
        .await;
    refused(&guarded, api("mode=config&name=speedlimit&value=1")).await;
    refused(&guarded, api("mode=shutdown")).await;

    let after: Value = ok(&open_client(), api("mode=queue")).await.json().await.unwrap();
    assert_eq!(after["queue"]["paused"], false, "SABnzbd was paused despite the guard");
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
    let (guarded, _) = guarded_client("safe-mode:nzbget", &n.url, services::nzbget());
    let version: Value = ok(&guarded, nzb("version")).await.json().await.unwrap();
    assert!(version["result"].is_string());
    let before: Value = ok(&guarded, nzb("status")).await.json().await.unwrap();
    assert_eq!(
        before["result"]["DownloadPaused"], false,
        "the test bed NZBGet should be running (scripts/testbed up)"
    );
    refused(&guarded, nzb("pausedownload")).await;
    refused(&guarded, nzb("shutdown")).await;
    refused(&guarded, nzb("append")).await;
    refused(&guarded, nzb("saveconfig")).await;
    let status: Value = ok(&open_client(), nzb("status")).await.json().await.unwrap();
    assert_eq!(status["result"]["DownloadPaused"], false, "NZBGet was paused despite the guard");
    // The same call without the guard does pause it, so the refusal above is the guard's doing.
    ok(&open_client(), nzb("pausedownload")).await;
    let paused: Value = ok(&open_client(), nzb("status")).await.json().await.unwrap();
    assert_eq!(paused["result"]["DownloadPaused"], true);
    refused(&guarded, nzb("resumedownload")).await;
    ok(&open_client(), nzb("resumedownload")).await;
    drop(nzbget_state);

    // Transmission: the first call returns 409 with the session id header, by design.
    let t = service("transmission");
    let (guarded, _) = guarded_client("safe-mode:transmission", &t.url, services::transmission());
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
        rpc(&sid, json!({ "method": "session-set", "arguments": { "download-dir": "/tmp/changed" } })),
    )
    .await;
    refused(
        &guarded,
        rpc(
            &sid,
            json!({ "method": "torrent-remove", "arguments": { "ids": [1], "delete-local-data": true } }),
        ),
    )
    .await;
    refused(
        &guarded,
        rpc(&sid, json!({ "method": "torrent-add", "arguments": { "filename": "magnet:?xt=urn:btih:0" } })),
    )
    .await;
    let after: Value =
        ok(&guarded, rpc(&sid, json!({ "method": "session-get" }))).await.json().await.unwrap();
    assert_eq!(after["arguments"]["download-dir"], before);

    // Deluge
    let d = service("deluge");
    let (guarded, _) = guarded_client("safe-mode:deluge", &d.url, services::deluge());
    let call = |method: &str, params: Value| {
        Request::post(&format!("{}/json", d.url))
            .unwrap()
            .json(&json!({ "method": method, "params": params, "id": 1 }))
            .unwrap()
    };
    let login: Value = ok(&guarded, call("auth.login", json!([d.password]))).await.json().await.unwrap();
    assert_eq!(login["result"], true);
    ok(&guarded, call("web.connected", json!([]))).await;
    refused(&guarded, call("core.pause_session", json!([]))).await;
    refused(&guarded, call("core.remove_torrent", json!(["0", true]))).await;
    refused(&guarded, call("core.set_config", json!([{ "download_location": "/tmp" }]))).await;
    refused(&guarded, call("web.connect", json!(["host"]))).await;
}

#[tokio::test]
async fn media_servers_are_readable_and_scans_are_refused() {
    let j = service("jellyfin");
    let (guarded, _) = guarded_client("safe-mode:jellyfin", &j.url, services::jellyfin());
    let info: Value = ok(&guarded, Request::get(&format!("{}/System/Info/Public", j.url)).unwrap())
        .await
        .json()
        .await
        .unwrap();
    assert!(info["Version"].is_string());
    refused(&guarded, Request::post(&format!("{}/Library/Refresh", j.url)).unwrap()).await;
    refused(&guarded, Request::post(&format!("{}/Startup/Complete", j.url)).unwrap()).await;
    refused(&guarded, Request::delete(&format!("{}/Items/0f8fad5bd9cb469fa16570867728950e", j.url)).unwrap())
        .await;

    let e = service("emby");
    let (guarded, _) = guarded_client("safe-mode:emby", &e.url, services::jellyfin());
    let info: Value = ok(&guarded, Request::get(&format!("{}/emby/System/Info/Public", e.url)).unwrap())
        .await
        .json()
        .await
        .unwrap();
    assert!(info["Version"].is_string());
    refused(&guarded, Request::post(&format!("{}/emby/Library/Refresh", e.url)).unwrap()).await;

    let p = service("plex");
    let (guarded, _) = guarded_client("safe-mode:plex", &p.url, services::plex());
    let identity =
        Request::get(&format!("{}/identity", p.url)).unwrap().header("accept", "application/json").unwrap();
    let id: Value = ok(&guarded, identity).await.json().await.unwrap();
    assert!(id["MediaContainer"]["machineIdentifier"].is_string());
    // Plex starts scans with GET.
    refused(&guarded, Request::get(&format!("{}/library/sections/all/refresh", p.url)).unwrap()).await;
    refused(&guarded, Request::get(&format!("{}/library/sections/1/refresh?force=1", p.url)).unwrap()).await;
    refused(&guarded, Request::get(&format!("{}/library/sections/1/emptyTrash", p.url)).unwrap()).await;
    refused(&guarded, Request::put(&format!("{}/library/sections/1/emptyTrash", p.url)).unwrap()).await;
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

    // A destructive request to every listed service is refused.
    for n in names {
        let s = service(n);
        for method in ["DELETE", "PUT", "PATCH", "POST"] {
            let req = Request::new(method.parse().unwrap(), &format!("{}/api/v3/series/1", s.url))
                .unwrap()
                .json(&json!({}))
                .unwrap();
            refused(&client, req).await;
        }
    }
    // Reads still work.
    let s = service("sonarr");
    ok(&client, arr_request("GET", &s.url, &s.api_key, "/api/v3/system/status")).await;
    let b = service("bazarr");
    let status = Request::get(&format!("{}/api/system/status", b.url))
        .unwrap()
        .header("x-api-key", &b.api_key)
        .unwrap();
    ok(&client, status).await;
    // Bazarr GET handlers that write configuration or query providers are refused.
    refused(&client, Request::get(&format!("{}/api/providers/movies?radarrid=1", b.url)).unwrap()).await;
    refused(&client, Request::get(&format!("{}/api/plex/oauth/servers", b.url)).unwrap()).await;

    let records = audit.records();
    assert_eq!(records.iter().filter(|r| r.outcome == "rejected").count(), names.len() * 4 + 2);
    assert!(records.iter().all(|r| r.outcome != "rejected" || !r.sent), "a rejected request was sent");
}

// ----- bypasses found by review, replayed against the running services ---------------------------

async fn sonarr_commands(s: &mediarr_bedtests::Service) -> usize {
    let list: Vec<Value> = ok(&open_client(), arr_request("GET", &s.url, &s.api_key, "/api/v3/command"))
        .await
        .json()
        .await
        .unwrap();
    list.len()
}

#[tokio::test]
async fn other_spellings_of_the_sonarr_address_cannot_start_a_command() {
    let s = service("sonarr");
    let port = mediarr_http::Url::parse(&s.url).unwrap().port().unwrap();
    // The guard is built the way `.env.live` builds it.
    let policy = LiveEnv::parse(&format!("SONARR_URL={}\n", s.url)).unwrap().policy().unwrap();
    let client = HttpClient::builder().policy(policy).build().unwrap();
    let before = sonarr_commands(&s).await;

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
        let command = arr_request("POST", &base, &s.api_key, "/api/v3/command")
            .json(&json!({ "name": "RefreshMonitoredDownloads" }))
            .unwrap();
        refused(&client, command).await;
        refused(&client, arr_request("DELETE", &base, &s.api_key, "/api/v3/tag/1")).await;
        // Reads through the same spelling are recognized as Sonarr reads.
        assert!(
            matches!(
                client.check(&arr_request("GET", &base, &s.api_key, "/api/v3/system/status")).await,
                mediarr_http::Decision::Allowed { .. }
            ),
            "{host}"
        );
    }
    assert_eq!(sonarr_commands(&s).await, before, "a refused command was queued in Sonarr");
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
    let (guarded, _) = guarded_client("safe-mode:nzbget", &n.url, services::nzbget());

    for body in [
        r#"{"x":{"method":"pausedownload"},"method":"version"}"#,
        r#"{"method":"pausedownload","method":"version"}"#,
        r#"{"method":"version","method":"pausedownload"}"#,
        r#"{"params":[{"method":"pausedownload"}],"method":"version"}"#,
        r#"{"method":"version","params":["\"method\":\"pausedownload\""],"Method":"pausedownload"}"#,
    ] {
        refused(&guarded, raw(body)).await;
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
        refused(&guarded, arr_request("GET", &p.url, &p.api_key, path)).await;
    }
    let history: Value =
        ok(&open_client(), arr_request("GET", &p.url, &p.api_key, "/api/v1/history?page=1&pageSize=100"))
            .await
            .json()
            .await
            .unwrap();
    let hits = history["records"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|r| r["data"]["query"] == "mediarr-guard-probe")
        .count();
    assert_eq!(hits, 0, "a refused search reached Prowlarr");

    let s = service("sonarr");
    let (guarded, _) = guarded_client("SONARR", &s.url, services::arr());
    for path in
        ["/api/v3/Release?seriesId=1&seasonNumber=1", "/api/V3/release", "/api/v3/%72elease?episodeId=1"]
    {
        refused(&guarded, arr_request("GET", &s.url, &s.api_key, path)).await;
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
    let (guarded, _) = guarded_client("safe-mode:sabnzbd", &s.url, services::sabnzbd());
    refused(&guarded, api("mode=fullstatus&calculate_performance=1")).await;
    refused(&guarded, api("mode=fullstatus&Calculate_Performance=1")).await;
    refused(&guarded, api("mode=queue&unknown=1")).await;
    let status: Value = ok(&guarded, api("mode=fullstatus&skip_dashboard=1")).await.json().await.unwrap();
    assert!(status["status"].is_object());
}

#[tokio::test]
async fn safe_mode_sends_nothing_to_services_nobody_registered() {
    // A safe-mode client that was never told about these services cannot reach them at all:
    // several of them change state on a GET, so the method proves nothing.
    let client = HttpClient::builder().safe_mode(true).build().unwrap();
    let s = service("sonarr");
    let label = format!("safe-mode-test-{}", std::process::id());
    refused(
        &client,
        arr_request("POST", &s.url, &s.api_key, "/api/v3/tag").json(&json!({ "label": label })).unwrap(),
    )
    .await;
    refused(
        &client,
        arr_request("POST", &s.url, &s.api_key, "/api/v3/command")
            .json(&json!({ "name": "RssSync" }))
            .unwrap(),
    )
    .await;
    refused(&client, arr_request("DELETE", &s.url, &s.api_key, "/api/v3/tag/1")).await;
    refused(&client, arr_request("GET", &s.url, &s.api_key, "/api/v3/system/status")).await;
    let q = service("qbittorrent");
    refused(
        &client,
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
    refused(&client, sab_api("mode=pause")).await;
    refused(&client, sab_api("mode=queue&name=delete&value=all")).await;
    let nzbget = service("nzbget");
    refused(&client, Request::get(&format!("{}/jsonrpc/shutdown", nzbget.url)).unwrap()).await;
    refused(&client, Request::get(&format!("{}/jsonrpc/pausedownload", nzbget.url)).unwrap()).await;
    let plex = service("plex");
    refused(&client, Request::get(&format!("{}/library/sections/1/refresh", plex.url)).unwrap()).await;

    // Nothing arrived: the queue is not paused and the tag does not exist.
    let open = open_client();
    let queue: Value = ok(&open, sab_api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], json!(false), "{queue}");
    let tags: Vec<Value> =
        ok(&open, arr_request("GET", &s.url, &s.api_key, "/api/v3/tag")).await.json().await.unwrap();
    assert!(tags.iter().all(|t| t["label"] != label.as_str()));
}

#[tokio::test]
async fn safe_mode_reads_registered_services_through_their_allowlists() {
    let s = service("sonarr");
    let sab = service("sabnzbd");
    let mut policy = Policy::new();
    policy.guard_service("sonarr", &s.url, services::arr()).unwrap();
    policy.guard_service("sabnzbd", &sab.url, services::sabnzbd()).unwrap();
    let client = HttpClient::builder().policy(policy).safe_mode(true).build().unwrap();

    let status: Value = ok(&client, arr_request("GET", &s.url, &s.api_key, "/api/v3/system/status"))
        .await
        .json()
        .await
        .unwrap();
    assert!(status["version"].is_string());
    refused(
        &client,
        arr_request("POST", &s.url, &s.api_key, "/api/v3/command")
            .json(&json!({ "name": "RssSync" }))
            .unwrap(),
    )
    .await;
    let sab_api = |query: &str| {
        Request::get(&format!("{}/api?{query}&output=json&apikey={}", sab.url, sab.api_key)).unwrap()
    };
    let queue: Value = ok(&client, sab_api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], json!(false), "{queue}");
    refused(&client, sab_api("mode=pause")).await;
    let queue: Value = ok(&client, sab_api("mode=queue")).await.json().await.unwrap();
    assert_eq!(queue["queue"]["paused"], json!(false), "{queue}");
}
