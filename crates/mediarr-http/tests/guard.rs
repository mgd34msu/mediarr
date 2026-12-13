//! The guard must refuse, before anything is sent, every request to a guarded host that is not on
//! its read allowlist. A real HTTP server stands in for the guarded service and records what
//! actually arrived on the wire.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // One test starts a copy of itself with a proxy in the environment.

use std::sync::Arc;

use http::HeaderMap;
use mediarr_http::allowlist::services;
use mediarr_http::{
    Decision, Error, HttpClient, MemoryAudit, Method, NameResolver, Policy, ReadAllowlist, Request,
};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any()).respond_with(ResponseTemplate::new(200).set_body_string("ok")).mount(&server).await;
    server
}

async fn guarded(server_url: &str, allow: ReadAllowlist) -> (HttpClient, Arc<MemoryAudit>) {
    let mut policy = Policy::new();
    policy.guard_service("LIVE", server_url, allow).unwrap();
    let audit = Arc::new(MemoryAudit::default());
    let client = HttpClient::builder().policy(policy).audit(audit.clone()).build().unwrap();
    (client, audit)
}

fn req(method: &str, url: &str, body: Option<&str>) -> Request {
    let r = Request::new(Method::from_bytes(method.as_bytes()).unwrap(), url).unwrap();
    match body {
        Some(b) => r.body("application/json", b.to_string()).unwrap(),
        None => r,
    }
}

/// Runs each case against a guarded mock of the service and checks both the client result and
/// what the server saw.
async fn run_cases(allow: fn() -> ReadAllowlist, cases: &[(&str, &str, Option<&str>, bool)]) {
    for (method, path, body, expect_allowed) in cases {
        let server = server().await;
        let (client, audit) = guarded(&server.uri(), allow()).await;
        let url = format!("{}{}", server.uri(), path);
        let result = client.execute(req(method, &url, *body)).await;
        let received = server.received_requests().await.unwrap();
        let records = audit.records();
        if *expect_allowed {
            assert!(result.is_ok(), "{method} {path} should be allowed: {:?}", result.err());
            assert_eq!(received.len(), 1, "{method} {path} should reach the server");
            assert_eq!((records[0].outcome.as_str(), records[0].sent), ("allowed", true));
        } else {
            let err = result.expect_err(&format!("{method} {path} must be refused"));
            assert!(matches!(err, Error::Refused { .. }), "{method} {path}: wrong error {err}");
            assert!(received.is_empty(), "{method} {path} was refused but still reached the server");
            assert_eq!((records[0].outcome.as_str(), records[0].sent), ("rejected", false));
        }
        assert_eq!(records.len(), 1);
    }
}

#[tokio::test]
async fn unguarded_hosts_are_unrestricted() {
    let server = server().await;
    let client = HttpClient::builder().build().unwrap();
    for method in ["GET", "POST", "PUT", "DELETE"] {
        client.execute(req(method, &format!("{}/anything", server.uri()), None)).await.unwrap();
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 4);
}

#[tokio::test]
async fn guard_on_one_host_does_not_restrict_another() {
    let live = server().await;
    let disposable = server().await;
    let (client, audit) = guarded(&live.uri(), services::arr()).await;
    client.execute(req("DELETE", &format!("{}/api/v3/series/1", disposable.uri()), None)).await.unwrap();
    assert_eq!(disposable.received_requests().await.unwrap().len(), 1);
    assert!(audit.records().is_empty(), "requests to unguarded hosts are not audited");
    assert!(client.execute(req("DELETE", &format!("{}/api/v3/series/1", live.uri()), None)).await.is_err());
    assert!(live.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn every_mutating_method_is_refused_on_every_service() {
    let lists: [fn() -> ReadAllowlist; 12] = [
        services::arr,
        services::prowlarr,
        services::bazarr,
        services::qbittorrent,
        services::sabnzbd,
        services::nzbget,
        services::transmission,
        services::deluge,
        services::plex,
        services::plex_tv,
        services::jellyfin,
        services::jellyfin,
    ];
    let paths = [
        "/",
        "/api/v3/series",
        "/api/v3/command",
        "/api/v2/torrents/delete",
        "/api",
        "/library/sections/1/refresh",
        "/Library/Refresh",
        "/Items/abc",
    ];
    for allow in lists {
        let server = server().await;
        let (client, _) = guarded(&server.uri(), allow()).await;
        for method in ["PUT", "DELETE", "PATCH"] {
            for path in paths {
                let r = client.execute(req(method, &format!("{}{}", server.uri(), path), Some("{}"))).await;
                assert!(r.is_err_and(|e| e.is_refused()), "{} allowed {method} {path}", allow().name());
            }
        }
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "{} leaked a mutating request",
            allow().name()
        );
    }
}

#[tokio::test]
async fn arr_reads_allowed_writes_and_searches_refused() {
    run_cases(
        services::arr,
        &[
            ("GET", "/api/v3/series", None, true),
            ("GET", "/api/v3/series/12?includeSeasonImages=true", None, true),
            ("GET", "/api/v3/qualityprofile", None, true),
            ("GET", "/api/v3/history?page=1&pageSize=50", None, true),
            ("GET", "/api/v1/artist", None, true),
            ("GET", "/api", None, true),
            ("HEAD", "/ping", None, true),
            ("GET", "/feed/v3/calendar/sonarr.ics", None, true),
            ("POST", "/api/v3/command", Some(r#"{"name":"RssSync"}"#), false),
            ("POST", "/api/v3/series", Some("{}"), false),
            ("POST", "/api/v3/release", Some(r#"{"guid":"x","indexerId":1}"#), false),
            ("GET", "/api/v3/release?episodeId=5", None, false),
            ("GET", "/api/v3/indexer/3/newznab?t=search", None, false),
            ("GET", "/logout", None, false),
            ("GET", "/api/v3/../../logout", None, false),
        ],
    )
    .await;
}

#[tokio::test]
async fn prowlarr_searches_are_refused() {
    run_cases(
        services::prowlarr,
        &[
            ("GET", "/api/v1/indexer", None, true),
            ("GET", "/api/v1/indexerstats", None, true),
            ("GET", "/api/v1/history", None, true),
            ("GET", "/api/v1/search?query=ubuntu", None, false),
            ("GET", "/3/api?t=search&q=ubuntu", None, false),
            ("GET", "/3/download?link=abc", None, false),
            ("POST", "/api/v1/indexer/test", Some("{}"), false),
        ],
    )
    .await;
}

#[tokio::test]
async fn bazarr_only_listed_reads_are_allowed() {
    run_cases(
        services::bazarr,
        &[
            ("GET", "/api/series", None, true),
            ("GET", "/api/movies/history", None, true),
            ("GET", "/api/system/settings", None, true),
            ("GET", "/api/system/languages/profiles", None, true),
            ("GET", "/api/providers", None, true),
            ("GET", "/api/providers/movies?radarrid=1", None, false),
            ("GET", "/api/providers/episodes?episodeid=1", None, false),
            ("GET", "/api/plex/oauth/servers", None, false),
            ("GET", "/api/plex/oauth/pin/1/check", None, false),
            ("POST", "/api/system/settings", Some("{}"), false),
            ("PATCH", "/api/movies/subtitles", Some("{}"), false),
        ],
    )
    .await;
}

#[tokio::test]
async fn qbittorrent_login_and_reads_allowed_actions_refused() {
    run_cases(
        services::qbittorrent,
        &[
            ("POST", "/api/v2/auth/login", Some("username=a&password=b"), true),
            ("GET", "/api/v2/app/version", None, true),
            ("GET", "/api/v2/torrents/info?category=tv", None, true),
            ("GET", "/api/v2/sync/maindata", None, true),
            ("GET", "/api/v2/torrents/delete?hashes=all&deleteFiles=true", None, false),
            ("POST", "/api/v2/torrents/delete", Some("hashes=all"), false),
            ("POST", "/api/v2/torrents/add", Some("urls=x"), false),
            ("GET", "/api/v2/torrents/pause?hashes=all", None, false),
            ("POST", "/api/v2/app/setPreferences", Some("json={}"), false),
            ("GET", "/api/v2/app/shutdown", None, false),
        ],
    )
    .await;
}

#[tokio::test]
async fn sabnzbd_get_mutations_are_refused() {
    run_cases(
        services::sabnzbd,
        &[
            ("GET", "/api?mode=queue&output=json&apikey=k", None, true),
            ("GET", "/sabnzbd/api?mode=history&output=json&apikey=k&limit=10", None, true),
            ("GET", "/api?mode=version", None, true),
            ("GET", "/api?mode=get_config&apikey=k", None, true),
            ("GET", "/api?mode=queue&name=delete&value=all&del_files=1&apikey=k", None, false),
            ("GET", "/api?mode=history&name=delete&value=all&apikey=k", None, false),
            ("GET", "/api?mode=pause&apikey=k", None, false),
            ("GET", "/api?mode=addurl&name=http://x/y.nzb&apikey=k", None, false),
            ("GET", "/api?mode=shutdown&apikey=k", None, false),
            ("GET", "/api?mode=config&name=speedlimit&value=10", None, false),
            ("GET", "/api?mode=queue&mode=pause", None, false),
            ("GET", "/api?apikey=k", None, false),
            ("POST", "/api?mode=queue", Some(""), false),
        ],
    )
    .await;
}

#[tokio::test]
async fn json_rpc_services_allow_reads_and_refuse_mutations() {
    run_cases(
        services::nzbget,
        &[
            ("POST", "/jsonrpc", Some(r#"{"method":"listgroups","params":[]}"#), true),
            ("POST", "/user:pass/jsonrpc", Some(r#"{"method":"history","params":[false]}"#), true),
            ("POST", "/jsonrpc", Some(r#"{"method":"append","params":[]}"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":"editqueue","params":["GroupDelete",0,"",[1]]}"#), false),
            ("POST", "/jsonrpc", Some(r#"[{"method":"status"},{"method":"shutdown"}]"#), false),
            ("POST", "/jsonrpc", Some("not json"), false),
            ("POST", "/jsonrpc", None, false),
        ],
    )
    .await;
    run_cases(
        services::transmission,
        &[
            (
                "POST",
                "/transmission/rpc",
                Some(r#"{"method":"torrent-get","arguments":{"fields":["id"]}}"#),
                true,
            ),
            ("POST", "/transmission/rpc", Some(r#"{"method":"session-get"}"#), true),
            (
                "POST",
                "/transmission/rpc",
                Some(r#"{"method":"torrent-remove","arguments":{"ids":[1],"delete-local-data":true}}"#),
                false,
            ),
            (
                "POST",
                "/transmission/rpc",
                Some(r#"{"method":"torrent-add","arguments":{"filename":"x"}}"#),
                false,
            ),
            ("POST", "/transmission/rpc", Some(r#"{"method":"session-set","arguments":{}}"#), false),
        ],
    )
    .await;
    run_cases(
        services::deluge,
        &[
            ("POST", "/json", Some(r#"{"method":"auth.login","params":["pw"],"id":1}"#), true),
            (
                "POST",
                "/json",
                Some(r#"{"method":"core.get_torrents_status","params":[{},["name"]],"id":2}"#),
                true,
            ),
            ("POST", "/json", Some(r#"{"method":"core.remove_torrent","params":["h",true],"id":3}"#), false),
            (
                "POST",
                "/json",
                Some(r#"{"method":"core.add_torrent_magnet","params":["m",{}],"id":4}"#),
                false,
            ),
            ("POST", "/json", Some(r#"{"method":"web.connect","params":["host"],"id":5}"#), false),
        ],
    )
    .await;
}

#[tokio::test]
async fn plex_scans_over_get_are_refused() {
    run_cases(
        services::plex,
        &[
            ("GET", "/identity", None, true),
            ("GET", "/library/sections", None, true),
            ("GET", "/library/sections/2/all?type=1", None, true),
            ("GET", "/library/metadata/1234/children", None, true),
            ("GET", "/status/sessions", None, true),
            ("GET", "/library/sections/2/refresh", None, false),
            ("GET", "/library/sections/all/refresh", None, false),
            ("GET", "/library/sections/2/analyze", None, false),
            ("GET", "/library/sections/2/emptyTrash", None, false),
            ("GET", "/:/scrobble?key=1&identifier=com.plexapp.plugins.library", None, false),
            ("GET", "/:/timeline?ratingKey=1&state=playing", None, false),
            ("PUT", "/library/sections/2/emptyTrash", None, false),
            ("DELETE", "/library/metadata/1234", None, false),
        ],
    )
    .await;
}

#[tokio::test]
async fn jellyfin_and_emby_login_and_reads_allowed() {
    run_cases(
        services::jellyfin,
        &[
            ("POST", "/Users/AuthenticateByName", Some(r#"{"Username":"u","Pw":"p"}"#), true),
            ("POST", "/emby/Users/AuthenticateByName", Some(r#"{"Username":"u","Pw":"p"}"#), true),
            ("GET", "/System/Info/Public", None, true),
            ("GET", "/Users", None, true),
            (
                "GET",
                "/Users/0f8fad5bd9cb469fa16570867728950e/Items?Recursive=true&IncludeItemTypes=Movie",
                None,
                true,
            ),
            ("GET", "/emby/Library/VirtualFolders", None, true),
            ("GET", "/Items/0f8fad5bd9cb469fa16570867728950e", None, true),
            ("POST", "/Library/Refresh", None, false),
            ("POST", "/Items/0f8fad5bd9cb469fa16570867728950e/Refresh", None, false),
            ("DELETE", "/Items/0f8fad5bd9cb469fa16570867728950e", None, false),
            (
                "POST",
                "/Users/0f8fad5bd9cb469fa16570867728950e/PlayedItems/0f8fad5bd9cb469fa16570867728950e",
                None,
                false,
            ),
            ("POST", "/Users/New", Some("{}"), false),
            ("GET", "/Videos/0f8fad5bd9cb469fa16570867728950e/stream", None, false),
        ],
    )
    .await;
}

#[tokio::test]
async fn plex_tv_domain_guard_covers_subdomains() {
    let mut policy = Policy::new();
    policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
    let check = |m: Method, u: &'static str| {
        let policy = &policy;
        async move { policy.check(&m, &u.parse().unwrap(), &HeaderMap::new(), None).await }
    };
    assert!(matches!(check(Method::GET, "https://plex.tv/api/v2/user").await, Decision::Allowed { .. }));
    assert!(matches!(check(Method::POST, "https://plex.tv/api/v2/pins").await, Decision::Allowed { .. }));
    assert!(matches!(
        check(Method::GET, "https://discover.provider.plex.tv/library/sections/watchlist/all").await,
        Decision::Allowed { .. }
    ));
    assert!(matches!(
        check(Method::PUT, "https://discover.provider.plex.tv/actions/addToWatchlist?ratingKey=1").await,
        Decision::Rejected { .. }
    ));
    assert!(matches!(
        check(Method::DELETE, "https://plex.tv/api/v2/friends/1").await,
        Decision::Rejected { .. }
    ));
    assert!(matches!(check(Method::POST, "https://notplex.tv/api/v2/pins").await, Decision::Unrestricted));
}

#[tokio::test]
async fn a_guarded_host_reached_under_another_name_is_still_guarded() {
    let server = server().await; // listens on 127.0.0.1
    let port = server.address().port();
    let (client, _) = guarded(&format!("http://127.0.0.1:{port}"), services::arr()).await;
    let via_name = format!("http://localhost:{port}/api/v3/series/1");
    let err = client.execute(req("DELETE", &via_name, None)).await.unwrap_err();
    assert!(err.is_refused(), "alias bypassed the guard: {err}");
    assert!(server.received_requests().await.unwrap().is_empty());

    // And the other way round: guard registered by name, request by address.
    let (client, _) = guarded(&format!("http://localhost:{port}"), services::arr()).await;
    let err = client
        .execute(req("DELETE", &format!("http://127.0.0.1:{port}/api/v3/series/1"), None))
        .await
        .unwrap_err();
    assert!(err.is_refused());
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn url_base_is_honoured_and_paths_outside_it_are_refused() {
    let server = server().await;
    let (client, _) = guarded(&format!("{}/sonarr", server.uri()), services::arr()).await;
    client.execute(req("GET", &format!("{}/sonarr/api/v3/series", server.uri()), None)).await.unwrap();
    // Same host and port, but not under the registered base: nothing is known about it, so refuse.
    assert!(
        client
            .execute(req("GET", &format!("{}/api/v3/series", server.uri()), None))
            .await
            .unwrap_err()
            .is_refused()
    );
    assert!(
        client
            .execute(req("GET", &format!("{}/sonarrx/api/v3/series", server.uri()), None))
            .await
            .unwrap_err()
            .is_refused()
    );
    assert!(
        client
            .execute(req("POST", &format!("{}/sonarr/api/v3/command", server.uri()), Some("{}")))
            .await
            .unwrap_err()
            .is_refused()
    );
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn two_services_behind_one_address_get_their_own_rules() {
    let server = server().await;
    let mut policy = Policy::new();
    policy.guard_service("SONARR", &format!("{}/sonarr", server.uri()), services::arr()).unwrap();
    policy.guard_service("PROWLARR", &format!("{}/prowlarr", server.uri()), services::prowlarr()).unwrap();
    let client = HttpClient::builder().policy(policy).build().unwrap();
    let check = |path: &str| {
        let client = client.clone();
        let url = format!("{}{}", server.uri(), path);
        async move { client.check(&Request::get(&url).unwrap()).await }
    };
    assert!(
        matches!(check("/sonarr/api/v3/series").await, Decision::Allowed { guard, .. } if guard == "SONARR")
    );
    assert!(
        matches!(check("/prowlarr/api/v1/indexer").await, Decision::Allowed { guard, .. } if guard == "PROWLARR")
    );
    assert!(
        matches!(check("/prowlarr/api/v1/search?query=x").await, Decision::Rejected { guard, .. } if guard == "PROWLARR")
    );
}

#[tokio::test]
async fn a_redirect_cannot_turn_an_allowed_read_into_a_refused_request() {
    let live = MockServer::start().await;
    Mock::given(wiremock::matchers::path("/api/v3/series"))
        .respond_with(ResponseTemplate::new(302).insert_header("location", "/api/v3/release?episodeId=1"))
        .mount(&live)
        .await;
    Mock::given(any()).respond_with(ResponseTemplate::new(200)).mount(&live).await;
    let (client, audit) = guarded(&live.uri(), services::arr()).await;

    let err = client.execute(req("GET", &format!("{}/api/v3/series", live.uri()), None)).await.unwrap_err();
    assert!(err.is_refused(), "{err}");
    let seen: Vec<String> =
        live.received_requests().await.unwrap().iter().map(|r| r.url.path().to_string()).collect();
    assert_eq!(seen, ["/api/v3/series"], "the redirect target must not be requested");
    let outcomes: Vec<_> = audit.records().into_iter().map(|r| (r.outcome, r.sent)).collect();
    assert_eq!(outcomes, [("allowed".to_string(), true), ("rejected".to_string(), false)]);
}

#[tokio::test]
async fn a_redirect_from_an_unguarded_host_into_a_guarded_one_is_checked() {
    let live = server().await;
    let other = MockServer::start().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(307)
                .insert_header("location", format!("{}/api/v3/command", live.uri()).as_str()),
        )
        .mount(&other)
        .await;
    let (client, _) = guarded(&live.uri(), services::arr()).await;
    let err = client
        .execute(req("POST", &format!("{}/hop", other.uri()), Some(r#"{"name":"RssSync"}"#)))
        .await
        .unwrap_err();
    assert!(err.is_refused(), "{err}");
    assert!(live.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn redirects_are_followed_for_unguarded_hosts() {
    let server = MockServer::start().await;
    Mock::given(wiremock::matchers::path("/a"))
        .respond_with(ResponseTemplate::new(301).insert_header("location", "/b"))
        .mount(&server)
        .await;
    Mock::given(wiremock::matchers::path("/b"))
        .respond_with(ResponseTemplate::new(200).set_body_string("done"))
        .mount(&server)
        .await;
    let client = HttpClient::builder().build().unwrap();
    let resp = client.get(&format!("{}/a", server.uri())).await.unwrap();
    assert_eq!(resp.url().path(), "/b");
    assert_eq!(resp.text().await.unwrap(), "done");
}

#[tokio::test]
async fn audit_log_redacts_credentials_and_file_sink_persists() {
    let server = server().await;
    let dir = tempfile::tempdir().unwrap();
    let log = dir.path().join("guard.jsonl");
    let mut policy = Policy::new();
    policy.guard_service("SABNZBD", &server.uri(), services::sabnzbd()).unwrap();
    let client = HttpClient::builder()
        .policy(policy)
        .audit(Arc::new(mediarr_http::FileAudit::new(&log)))
        .build()
        .unwrap();
    client.get(&format!("{}/api?mode=queue&apikey=SECRETKEY", server.uri())).await.unwrap();
    let _ = client.get(&format!("{}/api?mode=shutdown&apikey=SECRETKEY", server.uri())).await.unwrap_err();

    let text = std::fs::read_to_string(&log).unwrap();
    assert!(!text.contains("SECRETKEY"), "credentials leaked into the audit log");
    let records: Vec<mediarr_http::AuditRecord> =
        text.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(records.len(), 2);
    assert_eq!((records[0].outcome.as_str(), records[0].sent), ("allowed", true));
    assert_eq!((records[1].outcome.as_str(), records[1].sent), ("rejected", false));
    assert_eq!(records[1].guard, "SABNZBD");
}

// ----- every way of writing the address of a guarded machine ------------------------------------

#[tokio::test]
async fn other_spellings_of_a_guarded_address_are_still_guarded() {
    let server = server().await; // listens on 127.0.0.1
    let port = server.address().port();
    let (client, _) = guarded(&format!("http://127.0.0.1:{port}"), services::arr()).await;
    let mut hosts: Vec<String> = [
        "127.0.0.1",
        "[::ffff:127.0.0.1]",
        "[::ffff:7f00:1]",
        "0.0.0.0",
        "[::]",
        "[::1]",
        "127.0.0.2",
        "2130706433",
        "0x7f.0.0.1",
        "0177.0.0.1",
        "127.1",
        "localhost",
        "LOCALHOST",
        "localhost.",
        "127.0.0.1.",
    ]
    .iter()
    .map(|h| h.to_string())
    .collect();
    // Every address of this machine's network interfaces names the same machine.
    for interface in if_addrs::get_if_addrs().unwrap() {
        hosts.push(match interface.ip() {
            std::net::IpAddr::V4(ip) => ip.to_string(),
            std::net::IpAddr::V6(ip) => format!("[{ip}]"),
        });
    }
    for host in &hosts {
        for (method, path, body) in [
            ("POST", "/api/v3/command", Some(r#"{"name":"RssSync"}"#)),
            ("DELETE", "/api/v3/series/1", None),
            ("GET", "/api/v3/release?episodeId=1", None),
        ] {
            let url = format!("http://{host}:{port}{path}");
            let request = req(method, &url, body);
            let decision = client.check(&request).await;
            assert!(matches!(decision, Decision::Rejected { .. }), "{method} {url}: {decision:?}");
            assert!(
                client.execute(request).await.unwrap_err().is_refused(),
                "{method} {url} was not refused"
            );
        }
        // Reads are still recognized as reads of the guarded service.
        let read = req("GET", &format!("http://{host}:{port}/api/v3/series"), None);
        assert!(matches!(client.check(&read).await, Decision::Allowed { .. }), "read via {host}");
    }
    assert!(server.received_requests().await.unwrap().is_empty(), "a refused request reached the server");
}

#[tokio::test]
async fn a_remote_guarded_machine_is_recognized_by_address_and_closed_on_other_ports() {
    // 203.0.113.0/24 is reserved for documentation; nothing is sent, decisions only.
    let mut policy = Policy::new();
    policy.guard_service("SONARR", "http://203.0.113.7:8989", services::arr()).unwrap();
    policy.guard_service("SAB", "http://203.0.113.7:8080/sabnzbd", services::sabnzbd()).unwrap();
    let check = |method: &'static str, url: &'static str| {
        let policy = &policy;
        async move {
            let m = Method::from_bytes(method.as_bytes()).unwrap();
            policy.check(&m, &url.parse().unwrap(), &HeaderMap::new(), None).await
        }
    };
    assert!(matches!(check("GET", "http://203.0.113.7:8989/api/v3/series").await, Decision::Allowed { .. }));
    for url in [
        "http://203.0.113.7:8989/api/v3/command",
        "http://[::ffff:203.0.113.7]:8989/api/v3/command",
        "http://[::ffff:cb00:7107]:8989/api/v3/command",
        "http://[64:ff9b::203.0.113.7]:8989/api/v3/command",
        "http://[::203.0.113.7]:8989/api/v3/command",
        "http://3405803783:8989/api/v3/command",
        "http://203.0.113.7.:8989/api/v3/command",
    ] {
        let decision = check("POST", url).await;
        assert!(
            matches!(&decision, Decision::Rejected { guard, .. } if guard == "SONARR"),
            "{url}: {decision:?}"
        );
    }
    // The same machine on a port nobody registered: nothing is known about what answers there.
    for (method, url) in [
        ("GET", "http://203.0.113.7:9999/"),
        ("GET", "https://203.0.113.7/sonarr/api/v3/release"),
        ("POST", "http://[::ffff:203.0.113.7]:443/api/v3/command"),
        ("GET", "http://203.0.113.7/sabnzbd/api?mode=pause"),
    ] {
        let decision = check(method, url).await;
        assert!(
            matches!(&decision, Decision::Rejected { reason, .. } if reason.contains("not a registered service")),
            "{method} {url}: {decision:?}"
        );
    }
    // A different machine is not affected.
    assert_eq!(check("POST", "http://203.0.113.8:8989/api/v3/command").await, Decision::Unrestricted);
}

/// Answers from a script: the nth lookup of a name gets the nth entry, the last one repeating.
#[derive(Debug, Default)]
struct ScriptedResolver {
    answers: std::sync::Mutex<std::collections::HashMap<String, Script>>,
}

/// Lookups made so far, and the answers to give.
type Script = (usize, Vec<Vec<std::net::IpAddr>>);

impl ScriptedResolver {
    fn script(self, name: &str, answers: &[&[&str]]) -> Self {
        let parsed = answers.iter().map(|a| a.iter().map(|ip| ip.parse().unwrap()).collect()).collect();
        self.answers.lock().unwrap().insert(name.to_string(), (0, parsed));
        self
    }

    fn lookups(&self, name: &str) -> usize {
        self.answers.lock().unwrap().get(name).map(|(n, _)| *n).unwrap_or(0)
    }
}

impl NameResolver for ScriptedResolver {
    fn resolve<'a>(
        &'a self,
        name: &'a str,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<std::net::IpAddr>> + Send + 'a>> {
        Box::pin(async move {
            let mut answers = self.answers.lock().unwrap();
            let Some((count, list)) = answers.get_mut(name) else { return Vec::new() };
            let answer = list[(*count).min(list.len() - 1)].clone();
            *count += 1;
            answer
        })
    }
}

#[tokio::test]
async fn a_name_that_points_at_a_guarded_machine_is_guarded() {
    let server = server().await;
    let port = server.address().port();
    let resolver = Arc::new(
        ScriptedResolver::default()
            .script("sonarr.lan", &[&["127.0.0.1"]])
            .script("alias.example", &[&["::ffff:127.0.0.1"]])
            .script("elsewhere.example", &[&["198.51.100.9"]]),
    );
    let mut policy = Policy::new().with_resolver(resolver.clone(), std::time::Duration::from_secs(60));
    policy.guard_service("SONARR", &format!("http://sonarr.lan:{port}"), services::arr()).unwrap();
    let client = HttpClient::builder().policy(policy).build().unwrap();

    for host in ["sonarr.lan", "SONARR.LAN.", "alias.example", "127.0.0.1", "[::1]"] {
        let request = req("POST", &format!("http://{host}:{port}/api/v3/command"), Some("{}"));
        assert!(client.execute(request).await.unwrap_err().is_refused(), "{host} bypassed the guard");
    }
    assert_eq!(
        client
            .check(&req("POST", &format!("http://elsewhere.example:{port}/api/v3/command"), Some("{}")))
            .await,
        Decision::Unrestricted
    );
    assert!(server.received_requests().await.unwrap().is_empty());

    // A read through the alias is sent, to the address that was checked, with one lookup.
    client.get(&format!("http://alias.example:{port}/api/v3/series")).await.unwrap();
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
    assert_eq!(resolver.lookups("alias.example"), 1, "check and connect must use the same answer");
}

#[tokio::test]
async fn a_guard_whose_name_does_not_resolve_still_guards_that_name() {
    let resolver = Arc::new(ScriptedResolver::default());
    let mut policy = Policy::new().with_resolver(resolver, std::time::Duration::from_secs(60));
    policy.guard_service("SONARR", "http://sonarr.internal:8989", services::arr()).unwrap();
    let post = Method::POST;
    let decision = policy
        .check(&post, &"http://sonarr.internal:8989/api/v3/command".parse().unwrap(), &HeaderMap::new(), None)
        .await;
    assert!(matches!(decision, Decision::Rejected { .. }), "{decision:?}");
    let decision =
        policy.check(&post, &"http://sonarr.internal:9000/x".parse().unwrap(), &HeaderMap::new(), None).await;
    assert!(matches!(decision, Decision::Rejected { .. }), "another port of a guarded name: {decision:?}");
}

#[tokio::test]
async fn a_name_that_changes_to_a_guarded_address_after_the_check_cannot_connect() {
    let server = server().await;
    let port = server.address().port();
    // First answer: an unrelated address. Every later answer: the guarded machine.
    let resolver =
        Arc::new(ScriptedResolver::default().script("rebind.example", &[&["198.51.100.9"], &["127.0.0.1"]]));
    let mut policy = Policy::new().with_resolver(resolver.clone(), std::time::Duration::ZERO);
    policy.guard_service("SONARR", &format!("http://127.0.0.1:{port}"), services::arr()).unwrap();
    let client = HttpClient::builder().policy(policy).build().unwrap();

    let url = format!("http://rebind.example:{port}/api/v3/command");
    // The check sees the unrelated address and lets the request go; the connection then asks
    // again, gets the guarded address, and must not be made.
    let err = client.execute(req("POST", &url, Some(r#"{"name":"RssSync"}"#))).await.unwrap_err();
    assert!(!err.is_refused(), "expected the connection, not the check, to fail: {err}");
    assert!(server.received_requests().await.unwrap().is_empty(), "the request reached the guarded service");
    assert!(resolver.lookups("rebind.example") >= 2);

    // From now on the name is known to be guarded and requests are judged by the allowlist.
    assert!(client.execute(req("POST", &url, Some("{}"))).await.unwrap_err().is_refused());
    assert!(server.received_requests().await.unwrap().is_empty());
}

// ----- paths, queries, headers and bodies a server could read differently than the guard ---------

#[tokio::test]
async fn deny_rules_cannot_be_dodged_with_case_or_encoding() {
    run_cases(
        services::arr,
        &[
            ("GET", "/api/v3/series", None, true),
            ("GET", "/API/V3/Series", None, true),
            ("GET", "/api/v3/%73eries", None, true),
            ("GET", "/api/v3/Release?episodeId=1", None, false),
            ("GET", "/API/V3/RELEASE", None, false),
            ("GET", "/api/V3/release/push", None, false),
            ("GET", "/api/v3/%72elease?seriesId=1&seasonNumber=1", None, false),
            ("GET", "/api/v3/%52elease", None, false),
            ("GET", "/api/v3/Indexer/1/Newznab?t=search", None, false),
            ("GET", "/api/v3/release%2f", None, false),
            ("GET", "/api/v3/release;x=1", None, false),
            ("GET", "/api//v3/release", None, false),
            ("GET", "/api/v3/series%3bx", None, false),
            ("GET", "/api/v3/%2572elease", None, false),
            ("GET", "/api/v3/series%5c..%5crelease", None, false),
            ("GET", "/api/v3/series/%00", None, false),
            // Spellings of a number that the server's routes accept and a digit pattern does not.
            ("GET", "/api/v3/indexer/+1/newznab?t=search", None, false),
            ("GET", "/api/v3/indexer/%201/newznab?t=search", None, false),
            ("GET", "/api/v3/indexer/1%20/download", None, false),
            ("GET", "/api/v3/indexer/%EF%BC%91/newznab", None, false),
            ("GET", "/api/v3/series/+1", None, false),
            ("GET", "/api/v3/series/-1", None, false),
            ("GET", "/api/v3/series/1", None, true),
            ("GET", "/api/v3/system/status", None, true),
            ("GET", "/api/v3/config/host", None, true),
            ("GET", "/api/v3/log/file/sonarr.debug.0.txt", None, true),
            ("GET", "/api/v3/qualityprofile/schema", None, true),
            ("GET", "/MediaCover/12/poster-500.jpg", None, true),
            ("GET", "/feed/v3/calendar/sonarr.ics", None, true),
            ("GET", "/api", None, true),
        ],
    )
    .await;
    run_cases(
        services::prowlarr,
        &[
            ("GET", "/api/v1/indexer", None, true),
            ("GET", "/api/v1/Search?query=x", None, false),
            ("GET", "/api/V1/search?query=x", None, false),
            ("GET", "/api/v1/%73earch?query=x", None, false),
            ("GET", "/API/v1/SEARCH", None, false),
            ("GET", "/1/Api?t=search&q=x", None, false),
            ("GET", "/1/%61pi?t=search&q=x", None, false),
            ("GET", "/api/v1/Indexer/3/Download?link=x", None, false),
            ("GET", "/api/v1/indexer/+1/newznab?t=caps", None, false),
            ("GET", "/api/v1/indexer/+1/download?link=x", None, false),
            ("GET", "/api/v1/indexer/%201/newznab?t=search&q=x", None, false),
            ("GET", "/api/v1/indexer/1%20/newznab?t=search&q=x", None, false),
            ("GET", "/api/v1/indexer/%2B1/newznab?t=search&q=x", None, false),
            ("GET", "/api/v1/indexer/%EF%BC%91/newznab?t=search", None, false),
            ("GET", "/+1/api?t=search&q=x", None, false),
            ("GET", "/%201/download?link=x", None, false),
            ("GET", "/api/v1/indexer/1", None, true),
            ("GET", "/api/v1/indexer/schema", None, true),
            ("GET", "/api/v1/indexerstats", None, true),
            ("GET", "/api/v1/history/indexer", None, true),
        ],
    )
    .await;
}

#[tokio::test]
async fn method_overrides_and_query_separators_are_refused() {
    let server = server().await;
    let (client, _) = guarded(&server.uri(), services::arr()).await;
    let base = format!("{}/api/v3/series/1", server.uri());
    for header in ["X-HTTP-Method-Override", "x-http-method", "X-Method-Override", "X-Original-Method"] {
        let request = Request::get(&base).unwrap().header(header, "DELETE").unwrap();
        assert!(client.execute(request).await.unwrap_err().is_refused(), "{header}");
    }
    for query in ["_method=DELETE", "_METHOD=delete", "X-HTTP-Method-Override=DELETE", "a=1;b=2", "a=1%3Bb"] {
        let outcome = client.get(&format!("{base}?{query}")).await;
        // An encoded `;` inside a value is data, not a separator.
        if query == "a=1%3Bb" {
            outcome.unwrap();
        } else {
            assert!(outcome.unwrap_err().is_refused(), "{query}");
        }
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 1);
}

#[tokio::test]
async fn json_rpc_bodies_are_read_one_way_only() {
    run_cases(
        services::nzbget,
        &[
            ("POST", "/jsonrpc", Some(r#"{"method":"version","params":[],"id":1,"jsonrpc":"2.0"}"#), true),
            // The selector as a nested key: a parser that searches the text would act on it.
            ("POST", "/jsonrpc", Some(r#"{"x":{"method":"pausedownload"},"method":"version"}"#), false),
            (
                "POST",
                "/jsonrpc",
                Some(r#"{"params":[{"method":"pausedownload"}],"method":"version"}"#),
                false,
            ),
            // The selector twice: parsers disagree on which one counts.
            ("POST", "/jsonrpc", Some(r#"{"method":"pausedownload","method":"version"}"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":"version","method":"pausedownload"}"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":"version","\u006dethod":"pausedownload"}"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":"version","params":[{"a":1,"a":2}]}"#), false),
            // Keys outside the envelope.
            ("POST", "/jsonrpc", Some(r#"{"method":"version","Method":"pausedownload"}"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":"version","extra":1}"#), false),
            // The selector text inside a value.
            ("POST", "/jsonrpc", Some(r#"{"method":"version","params":["method"]}"#), false),
            // Not one JSON document.
            ("POST", "/jsonrpc", Some(r#"{"method":"version"}{"method":"pausedownload"}"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":"version"} trailing"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":["version"]}"#), false),
            ("POST", "/jsonrpc", Some(r#"{"method":"VERSION"}"#), false),
        ],
    )
    .await;
    run_cases(
        services::transmission,
        &[
            (
                "POST",
                "/transmission/rpc",
                Some(r#"{"arguments":{"fields":["id","name"]},"method":"torrent-get","tag":4}"#),
                true,
            ),
            (
                "POST",
                "/transmission/rpc",
                Some(r#"{"method":"torrent-get","arguments":{"method":"torrent-remove"}}"#),
                false,
            ),
            ("POST", "/transmission/rpc", Some(r#"{"method":"session-get","method":"session-set"}"#), false),
        ],
    )
    .await;
}

#[tokio::test]
async fn the_bytes_sent_are_the_bytes_the_guard_judged() {
    let server = server().await;
    let (client, _) = guarded(&server.uri(), services::nzbget()).await;
    let sloppy = "  { \"params\" : [ false ] ,\n \"\\u006dethod\" : \"history\", \"id\": 7 }  ";
    client.execute(req("POST", &format!("{}/jsonrpc", server.uri()), Some(sloppy))).await.unwrap();
    let received = server.received_requests().await.unwrap();
    assert_eq!(String::from_utf8_lossy(&received[0].body), r#"{"method":"history","id":7,"params":[false]}"#);

    // A password containing the selector text survives, escaped, and cannot be mistaken for it.
    let (client, _) = guarded(&server.uri(), services::deluge()).await;
    let login =
        serde_json::json!({ "method": "auth.login", "params": ["pa\"method\":\"x"], "id": 1 }).to_string();
    client.execute(req("POST", &format!("{}/json", server.uri()), Some(&login))).await.unwrap();
    let received = server.received_requests().await.unwrap();
    let sent: serde_json::Value = serde_json::from_slice(&received[1].body).unwrap();
    assert_eq!(sent["params"][0], "pa\"method\":\"x");
    assert!(String::from_utf8_lossy(&received[1].body).starts_with(r#"{"method":"auth.login","#));
}

#[tokio::test]
async fn sabnzbd_only_accepts_parameters_known_to_be_harmless() {
    run_cases(
        services::sabnzbd,
        &[
            ("GET", "/api?mode=fullstatus&skip_dashboard=1&output=json&apikey=k", None, true),
            ("GET", "/api?mode=fullstatus&calculate_performance=1&apikey=k", None, false),
            ("GET", "/api?mode=fullstatus&CALCULATE_PERFORMANCE=1", None, false),
            ("GET", "/api?mode=queue&anything_else=1", None, false),
            ("GET", "/api?mode=queue&search=x&start=0&limit=5&cat=tv&nzo_ids=a,b", None, true),
            ("GET", "/api?mode=queue&Name=delete&value=all", None, false),
            ("GET", "/API?MODE=queue", None, true),
            ("GET", "/api?mode=Queue", None, false),
        ],
    )
    .await;
}

#[tokio::test]
async fn plex_reads_that_start_background_work_are_refused() {
    run_cases(
        services::plex,
        &[
            ("GET", "/library/metadata/42?includeChildren=1&includeExtras=1", None, true),
            ("GET", "/library/metadata/42?asyncRefreshAnalysis=1", None, false),
            ("GET", "/library/metadata/42?asyncAugmentMetadata=1", None, false),
            ("GET", "/library/metadata/42?asyncRefreshLocalMediaAgent=1", None, false),
            ("GET", "/library/metadata/42?checkFiles=1", None, false),
            ("GET", "/library/metadata/42?asyncCheckFiles=1", None, false),
            ("GET", "/library/sections/1/all?force=1", None, false),
            ("GET", "/Library/Sections/1/Refresh", None, false),
            ("GET", "/library/sections/1/analyze", None, false),
        ],
    )
    .await;
}

#[tokio::test]
async fn a_trailing_dot_does_not_leave_a_guarded_domain() {
    let mut policy = Policy::new();
    policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
    for url in [
        "https://plex.tv./api/v2/user/privacy",
        "https://PLEX.TV/api/v2/user/privacy",
        "https://clients.plex.tv./api/v2/user/privacy",
        "https://plex.tv../api/v2/user/privacy",
    ] {
        let decision = policy.check(&Method::POST, &url.parse().unwrap(), &HeaderMap::new(), None).await;
        assert!(matches!(decision, Decision::Rejected { .. }), "{url}: {decision:?}");
    }
}

// ----- safe mode -------------------------------------------------------------------------------

#[tokio::test]
async fn safe_mode_contacts_only_registered_services_on_this_machine() {
    let unknown = server().await;
    let provider = server().await;
    let download_client = server().await;

    let mut policy = Policy::new();
    policy.allow_service("metadata provider", &provider.uri()).unwrap();
    policy.guard_service("download client", &download_client.uri(), services::qbittorrent()).unwrap();
    // Registering a guarded service as open as well must not open it.
    policy.allow_service("mistake", &download_client.uri()).unwrap();
    let audit = Arc::new(MemoryAudit::default());
    let client = HttpClient::builder().policy(policy).safe_mode(true).audit(audit.clone()).build().unwrap();

    // Not registered, on this machine: nothing at all. A download client changes state on GET.
    for (method, path) in
        [("GET", "/feed"), ("GET", "/api?mode=pause&apikey=k"), ("HEAD", "/"), ("POST", "/webhook")]
    {
        let err = client.execute(req(method, &format!("{}{path}", unknown.uri()), None)).await.unwrap_err();
        assert!(
            matches!(&err, Error::Refused { guard, .. } if guard == "safe-mode"),
            "{method} {path}: {err}"
        );
    }
    assert!(unknown.received_requests().await.unwrap().is_empty());

    // Registered as open: everything.
    client.execute(req("POST", &format!("{}/login", provider.uri()), Some("{}"))).await.unwrap();
    assert_eq!(provider.received_requests().await.unwrap().len(), 1);

    // Registered as guarded: its read allowlist, whatever else was registered for the address.
    client.get(&format!("{}/api/v2/torrents/info", download_client.uri())).await.unwrap();
    let delete = Request::post(&format!("{}/api/v2/torrents/delete", download_client.uri()))
        .unwrap()
        .form(&[("hashes", "all"), ("deleteFiles", "true")])
        .unwrap();
    assert!(client.execute(delete).await.unwrap_err().is_refused());
    assert!(
        client.get(&format!("{}/api/v2/torrents/delete?hashes=all", download_client.uri())).await.is_err()
    );
    assert_eq!(download_client.received_requests().await.unwrap().len(), 1);
    assert_eq!(audit.records().iter().filter(|r| r.outcome == "rejected" && r.sent).count(), 0);

    // Without safe mode the same unregistered host takes any request.
    let open = HttpClient::builder().build().unwrap();
    open.execute(req("POST", &format!("{}/webhook", unknown.uri()), Some("{}"))).await.unwrap();
}

#[tokio::test]
async fn a_safe_mode_redirect_cannot_become_a_write_elsewhere() {
    let first = MockServer::start().await;
    let second = server().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(307).insert_header("location", format!("{}/hook", second.uri()).as_str()),
        )
        .mount(&first)
        .await;
    let mut policy = Policy::new();
    policy.allow_service("provider", &first.uri()).unwrap();
    let client = HttpClient::builder().policy(policy).safe_mode(true).build().unwrap();
    let err = client.execute(req("POST", &format!("{}/start", first.uri()), Some("{}"))).await.unwrap_err();
    assert!(err.is_refused(), "{err}");
    assert!(second.received_requests().await.unwrap().is_empty());
}

fn public_and_private() -> Arc<ScriptedResolver> {
    Arc::new(
        ScriptedResolver::default()
            .script("provider.example", &[&["93.184.216.34"]])
            .script("nas.lan", &[&["192.168.1.20"]])
            .script("both.example", &[&["93.184.216.34", "10.0.0.7"]])
            .script("self.example", &[&["127.0.0.1"]]),
    )
}

async fn decide(policy: &Policy, method: &str, url: &str) -> Decision {
    let method = Method::from_bytes(method.as_bytes()).unwrap();
    policy.check(&method, &url.parse().unwrap(), &HeaderMap::new(), None).await
}

fn refused_by(decision: &Decision, expected: &str) -> bool {
    matches!(decision, Decision::Rejected { guard, .. } if guard == expected)
}

#[tokio::test]
async fn safe_mode_reads_public_hosts_and_refuses_everything_private_that_is_not_registered() {
    let policy = Policy::new()
        .with_default(mediarr_http::DefaultAccess::ReadOnly)
        .with_resolver(public_and_private(), std::time::Duration::from_secs(60));

    for url in [
        "http://93.184.216.34/feed",
        "https://provider.example/3/movie/603?api_key=k",
        "http://[2606:4700::1111]/",
    ] {
        assert_eq!(decide(&policy, "GET", url).await, Decision::Unrestricted, "{url}");
        assert_eq!(decide(&policy, "HEAD", url).await, Decision::Unrestricted, "{url}");
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            assert!(refused_by(&decide(&policy, method, url).await, "safe-mode"), "{method} {url}");
        }
    }
    for url in [
        "http://192.168.50.9:8080/api?mode=pause",
        "http://10.1.2.3/",
        "http://172.18.0.5:8989/api/v3/series",
        "http://100.64.3.4:32400/library/sections/1/refresh",
        "http://169.254.10.10/",
        "http://[fd00::50]:7878/",
        "http://[fe80::1]/",
        "http://[::ffff:192.168.50.9]/",
        "http://127.0.0.1:6789/jsonrpc/shutdown",
        "http://localhost.:6789/",
        "http://nas.lan/",
        "http://both.example/",
        "http://self.example:9091/",
        "http://does-not-resolve.example/",
    ] {
        for method in ["GET", "HEAD", "POST"] {
            assert!(refused_by(&decide(&policy, method, url).await, "safe-mode"), "{method} {url}");
        }
    }
}

fn live(text: &str, resolver: Arc<ScriptedResolver>) -> Policy {
    mediarr_http::LiveEnv::parse(text)
        .policy()
        .unwrap()
        .with_resolver(resolver, std::time::Duration::from_secs(60))
}

/// A real service can be reached by addresses the live environment file does not list: its
/// address on a container network, a reverse proxy on another port, its other address family.
/// None of them can be recognized, so none of them is contacted.
#[tokio::test]
async fn while_real_services_are_listed_unlisted_private_destinations_are_not_contacted() {
    let disposable = server().await;
    let undeclared = server().await;
    mediarr_http::disposable::declare(*disposable.address()).unwrap();
    let policy = live(
        "SONARR_URL=http://192.168.0.50:8989\nRADARR_URL=http://192.168.0.50:7878\n",
        public_and_private(),
    );

    for url in [
        "http://172.18.0.5:8989/api/v3/command",
        "http://127.0.0.1:443/api/v3/command",
        "http://[fd00::50]:7878/api/v3/command",
        "http://10.0.0.1/",
        "http://nas.lan:8989/api/v3/command",
        "http://self.example:8989/api/v3/command",
        "http://does-not-resolve.example/",
        &format!("{}/x", undeclared.uri()),
    ] {
        for method in ["POST", "GET", "DELETE"] {
            assert!(refused_by(&decide(&policy, method, url).await, "live-guard"), "{method} {url}");
        }
    }
    // The listed services themselves are judged by their allowlists.
    assert!(matches!(
        decide(&policy, "GET", "http://192.168.0.50:8989/api/v3/series").await,
        Decision::Allowed { .. }
    ));
    assert!(refused_by(&decide(&policy, "POST", "http://192.168.0.50:8989/api/v3/command").await, "SONARR"));
    // The public internet and declared test services are open.
    assert_eq!(decide(&policy, "POST", "https://provider.example/login").await, Decision::Unrestricted);
    assert_eq!(decide(&policy, "POST", &format!("{}/x", disposable.uri())).await, Decision::Unrestricted);

    // Everything sent is on record, with the destination as the guard saw it.
    let audit = Arc::new(MemoryAudit::default());
    let client = HttpClient::builder().policy(policy).audit(audit.clone()).build().unwrap();
    client.execute(req("POST", &format!("{}/x?apikey=S3cret", disposable.uri()), Some("{}"))).await.unwrap();
    assert!(
        client
            .execute(req("POST", &format!("{}/x", undeclared.uri()), Some("{}")))
            .await
            .unwrap_err()
            .is_refused()
    );
    assert_eq!(disposable.received_requests().await.unwrap().len(), 1);
    assert!(undeclared.received_requests().await.unwrap().is_empty());
    let records = audit.records();
    assert_eq!(records.len(), 2);
    assert_eq!((records[0].outcome.as_str(), records[0].sent), ("unrestricted", true));
    assert_eq!(records[0].target, format!("this-machine:{}", disposable.address().port()));
    assert!(!records[0].url.contains("S3cret"));
    assert_eq!((records[1].outcome.as_str(), records[1].sent), ("rejected", false));
    assert_eq!(records[1].target, format!("this-machine:{}", undeclared.address().port()));
}

#[tokio::test]
async fn a_declared_test_service_does_not_open_a_listed_port() {
    let real = server().await;
    mediarr_http::disposable::declare(*real.address()).unwrap();
    let policy = live(&format!("SONARR_URL={}\n", real.uri()), public_and_private());
    let client = HttpClient::builder().policy(policy).build().unwrap();
    let err =
        client.execute(req("POST", &format!("{}/api/v3/command", real.uri()), Some("{}"))).await.unwrap_err();
    assert!(matches!(&err, Error::Refused { guard, .. } if guard == "SONARR"), "{err}");
    assert!(real.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn while_a_listed_service_cannot_be_looked_up_only_declared_test_services_are_contacted() {
    let disposable = server().await;
    mediarr_http::disposable::declare(*disposable.address()).unwrap();
    // sonarr.internal has no answer; its real address could be anything.
    let policy = live("SONARR_URL=http://sonarr.internal:8989\n", public_and_private());
    for url in [
        "http://93.184.216.34:8989/api/v3/command",
        "http://192.0.2.50:8989/api/v3/command",
        "https://provider.example/x",
    ] {
        for method in ["POST", "GET"] {
            assert!(refused_by(&decide(&policy, method, url).await, "SONARR"), "{method} {url}");
        }
    }
    assert!(refused_by(
        &decide(&policy, "POST", "http://sonarr.internal:8989/api/v3/command").await,
        "SONARR"
    ));
    assert_eq!(decide(&policy, "POST", &format!("{}/x", disposable.uri())).await, Decision::Unrestricted);
}

/// A connection that is kept open still leads to the old address after the name has moved.
#[tokio::test]
async fn a_name_that_moves_away_from_a_guarded_service_cannot_reuse_its_open_connection() {
    let guarded = server().await;
    let port = guarded.address().port();
    // Two lookups per request (check, connect) see the guarded machine; then the name moves.
    let resolver = Arc::new(
        ScriptedResolver::default()
            .script("rebind.test", &[&["127.0.0.1"], &["127.0.0.1"], &["93.184.216.34"]]),
    );
    let mut policy = Policy::new().with_resolver(resolver, std::time::Duration::ZERO);
    policy.guard_service("SONARR", &format!("http://127.0.0.1:{port}"), services::arr()).unwrap();
    let client = HttpClient::builder().policy(policy).build().unwrap();

    client.get(&format!("http://rebind.test:{port}/api/v3/series")).await.unwrap().bytes().await.unwrap();
    assert_eq!(guarded.received_requests().await.unwrap().len(), 1);

    for _ in 0..3 {
        let err = client
            .execute(req(
                "POST",
                &format!("http://rebind.test:{port}/api/v3/command"),
                Some(r#"{"name":"RssSync"}"#),
            ))
            .await
            .unwrap_err();
        assert!(err.is_refused(), "{err}");
    }
    assert!(client.get(&format!("http://rebind.test:{port}/api/v3/series")).await.is_err());
    assert_eq!(guarded.received_requests().await.unwrap().len(), 1, "a request rode the open connection");
}

#[tokio::test]
async fn a_request_cannot_name_its_own_host() {
    let server = server().await;
    assert!(Request::get(&server.uri()).unwrap().header("Host", "plex.tv").is_err());
    assert!(Request::get(&server.uri()).unwrap().header("host", "sonarr.example").is_err());
    let mut request = Request::get(&server.uri()).unwrap();
    request.headers.insert(http::header::HOST, "plex.tv".parse().unwrap());
    let client = HttpClient::builder().build().unwrap();
    assert!(matches!(client.execute(request).await, Err(Error::InvalidHeader(_))));
    assert!(server.received_requests().await.unwrap().is_empty());
}

#[tokio::test]
async fn a_redirect_to_another_origin_carries_no_credentials() {
    let first = MockServer::start().await;
    let second = server().await;
    Mock::given(any())
        .respond_with(
            ResponseTemplate::new(302).insert_header("location", format!("{}/landed", second.uri()).as_str()),
        )
        .mount(&first)
        .await;
    let client = HttpClient::builder().build().unwrap();
    let mut request = Request::get(&format!("{}/start", first.uri())).unwrap();
    for (name, value) in [
        ("Authorization", "Bearer S3cret"),
        ("Cookie", "sid=S3cret"),
        ("X-Api-Key", "S3cret"),
        ("X-Plex-Token", "S3cret"),
        ("X-Emby-Token", "S3cret"),
        ("X-Emby-Authorization", "MediaBrowser Token=S3cret"),
        ("X-MediaBrowser-Token", "S3cret"),
        ("X-Transmission-Session-Id", "S3cret"),
        ("X-Something-Nobody-Listed", "S3cret"),
        ("Accept", "application/json"),
    ] {
        request = request.header(name, value).unwrap();
    }
    client.execute(request).await.unwrap();
    let landed = &second.received_requests().await.unwrap()[0];
    for (name, value) in landed.headers.iter() {
        assert!(!value.to_str().unwrap_or("").contains("S3cret"), "{name} was forwarded to another origin");
    }
    assert_eq!(landed.headers.get("accept").unwrap(), "application/json");
    // The first hop, the origin the caller addressed, did get them.
    assert_eq!(first.received_requests().await.unwrap()[0].headers.get("x-api-key").unwrap(), "S3cret");
}

#[tokio::test]
async fn refusal_reasons_and_the_audit_log_carry_no_credentials() {
    let server = server().await;
    let (client, audit) = guarded(&server.uri(), services::nzbget()).await;
    let err = client.get(&format!("{}/mediarr:S3cretPw/jsonrpc/status", server.uri())).await.unwrap_err();
    assert!(!err.to_string().contains("S3cretPw"), "{err}");
    let (client2, audit2) = guarded(&server.uri(), services::jellyfin()).await;
    let _ = client2
        .get(&format!(
            "{}/Nope?X-Emby-Token=S3cretPw&X-MediaBrowser-Token=S3cretPw&api_key=S3cretPw",
            server.uri()
        ))
        .await
        .unwrap_err();
    for record in audit.records().into_iter().chain(audit2.records()) {
        let line = serde_json::to_string(&record).unwrap();
        assert!(!line.contains("S3cretPw"), "{line}");
    }
}

/// Not a test of its own: the request made by the copy of this test binary that
/// `proxies_from_the_environment_are_not_used` starts with a proxy in its environment.
#[tokio::test]
async fn proxy_probe_request() {
    let Ok(target) = std::env::var("MEDIARR_TEST_PROXY_PROBE") else { return };
    HttpClient::builder().build().unwrap().get(&target).await.unwrap();
}

#[tokio::test]
async fn proxies_from_the_environment_are_not_used() {
    let proxy = server().await;
    let target = server().await;
    let (proxy_url, target_url) = (proxy.uri(), format!("{}/direct", target.uri()));
    let status = tokio::task::spawn_blocking(move || {
        std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "proxy_probe_request", "--test-threads=1"])
            .env("MEDIARR_TEST_PROXY_PROBE", target_url)
            .env("HTTP_PROXY", &proxy_url)
            .env("http_proxy", &proxy_url)
            .env("ALL_PROXY", &proxy_url)
            .env("all_proxy", &proxy_url)
            .env_remove("NO_PROXY")
            .env_remove("no_proxy")
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status()
            .unwrap()
    })
    .await
    .unwrap();
    assert!(status.success(), "the probe request failed");
    assert!(proxy.received_requests().await.unwrap().is_empty(), "the request went through the proxy");
    assert_eq!(target.received_requests().await.unwrap().len(), 1);
}
