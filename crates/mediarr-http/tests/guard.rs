//! The guard must refuse, before anything is sent, every request to a guarded host that is not on
//! its read allowlist. A real HTTP server stands in for the guarded service and records what
//! actually arrived on the wire.

use std::sync::Arc;

use mediarr_http::allowlist::services;
use mediarr_http::{Decision, Error, HttpClient, MemoryAudit, Method, Policy, ReadAllowlist, Request};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any()).respond_with(ResponseTemplate::new(200).set_body_string("ok")).mount(&server).await;
    server
}

async fn guarded(server_url: &str, allow: ReadAllowlist) -> (HttpClient, Arc<MemoryAudit>) {
    let mut policy = Policy::new();
    policy.guard_service("LIVE", server_url, allow).await.unwrap();
    let audit = Arc::new(MemoryAudit::default());
    let client = HttpClient::builder().policy(Arc::new(policy)).audit(audit.clone()).build().unwrap();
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
        async move { policy.check(&m, &u.parse().unwrap(), None).await }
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
    policy.guard_service("SONARR", &format!("{}/sonarr", server.uri()), services::arr()).await.unwrap();
    policy
        .guard_service("PROWLARR", &format!("{}/prowlarr", server.uri()), services::prowlarr())
        .await
        .unwrap();
    let client = HttpClient::builder().policy(Arc::new(policy)).build().unwrap();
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
    policy.guard_service("SABNZBD", &server.uri(), services::sabnzbd()).await.unwrap();
    let client = HttpClient::builder()
        .policy(Arc::new(policy))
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
