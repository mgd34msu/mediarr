//! The guard must refuse, before anything is sent, every request to a guarded host that is not on
//! its read allowlist. A real HTTP server stands in for the guarded service and records what
//! actually arrived on the wire.
//!
//! Every client here is built apart from the live environment files of the machine that runs
//! the tests ([`crate::HttpClientBuilder::build_apart`]), and registrations and declarations
//! in this crate's tests do not consult those files either, so that a test says the same thing
//! whether or not such a file is filled in above the build tree. What a process does with the
//! files it finds is tested in `tests/guard.rs`, by starting processes.

#[cfg(test)]
pub(crate) mod tests {
    use std::sync::Arc;

    use crate::allowlist::services;
    use crate::{
        Decision, Error, GuardError, HttpClient, LiveEnv, MemoryAudit, Method, NameResolver, Policy,
        ReadAllowlist, Request, WebContent,
    };
    use http::HeaderMap;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    async fn server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(&server)
            .await;
        server
    }

    async fn guarded(server_url: &str, allow: ReadAllowlist) -> (HttpClient, Arc<MemoryAudit>) {
        let mut policy = Policy::new();
        policy.guard_service("LIVE", server_url, allow).unwrap();
        let audit = Arc::new(MemoryAudit::default());
        let client = HttpClient::builder().policy(policy).audit(audit.clone()).build_apart().unwrap();
        (client, audit)
    }

    fn req(method: &str, url: &str, body: Option<&str>) -> Request {
        let r = Request::new(Method::from_bytes(method.as_bytes()).unwrap(), url).unwrap();
        match body {
            Some(b) => r.body("application/json", b.to_string()).unwrap(),
            None => r,
        }
    }

    /// Panics unless `outcome` is a refusal by the guard named `guard`. Returns the reason given.
    #[track_caller]
    fn turned_away<T: std::fmt::Debug>(outcome: crate::Result<T>, guard: &str) -> String {
        match outcome {
            Err(Error::Refused { guard: by, reason, .. }) => {
                assert_eq!(by, guard, "refused by another guard, because: {reason}");
                reason
            }
            other => panic!("must be refused by {guard}: {other:?}"),
        }
    }

    /// As [`turned_away`], for a decision.
    #[track_caller]
    fn rejected_by(decision: Decision, guard: &str) -> String {
        match decision {
            Decision::Rejected { guard: by, reason } => {
                assert_eq!(by, guard, "refused by another guard, because: {reason}");
                reason
            }
            other => panic!("must be refused by {guard}: {other:?}"),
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
                assert!(
                    matches!(&err, Error::Refused { guard, .. } if guard == "LIVE"),
                    "{method} {path}: wrong error {err}"
                );
                assert!(received.is_empty(), "{method} {path} was refused but still reached the server");
                assert_eq!((records[0].outcome.as_str(), records[0].sent), ("rejected", false));
            }
            assert_eq!(records.len(), 1);
            assert_eq!(records[0].guard, "LIVE");
        }
    }

    #[tokio::test]
    async fn unguarded_hosts_are_unrestricted() {
        let server = server().await;
        let client = HttpClient::builder().build_apart().unwrap();
        assert!(
            client.policy().is_empty() && !client.policy().protects_live() && !client.policy().safe_mode()
        );
        for method in ["GET", "POST", "PUT", "DELETE"] {
            let request = req(method, &format!("{}/anything", server.uri()), None);
            assert_eq!(client.check(&request).await, Decision::Unrestricted);
            client.execute(request).await.unwrap();
        }
        let arrived: Vec<String> =
            server.received_requests().await.unwrap().iter().map(|r| r.method.to_string()).collect();
        assert_eq!(arrived, ["GET", "POST", "PUT", "DELETE"]);
    }

    #[tokio::test]
    async fn guard_on_one_host_does_not_restrict_another() {
        let live = server().await;
        let disposable = server().await;
        let (client, audit) = guarded(&live.uri(), services::arr()).await;
        client.execute(req("DELETE", &format!("{}/api/v3/series/1", disposable.uri()), None)).await.unwrap();
        assert_eq!(disposable.received_requests().await.unwrap().len(), 1);
        assert!(audit.records().is_empty(), "requests to unguarded hosts are not audited");
        turned_away(
            client.execute(req("DELETE", &format!("{}/api/v3/series/1", live.uri()), None)).await,
            "LIVE",
        );
        assert!(live.received_requests().await.unwrap().is_empty());
        assert_eq!(audit.records().len(), 1);
    }

    #[tokio::test]
    async fn every_mutating_method_is_refused_on_every_service() {
        // Every allowlist a live environment file can put in force, and the one for the account
        // domain that a Plex entry brings with it.
        let mut lists: Vec<(&str, crate::live_env::AllowlistFn)> = crate::live_env::SERVICES.to_vec();
        lists.push(("PLEX_TV", services::plex_tv));
        assert!(lists.len() >= 15, "{}", lists.len());
        let mut names: Vec<&str> = lists.iter().map(|(_, allow)| allow().name()).collect();
        names.sort_unstable();
        names.dedup();
        for name in [
            "arr",
            "prowlarr",
            "bazarr",
            "qbittorrent",
            "sabnzbd",
            "nzbget",
            "transmission",
            "deluge",
            "plex",
            "plex.tv",
            "jellyfin",
        ] {
            assert!(
                names.contains(&name),
                "no service of the live environment file uses the {name} list: {names:?}"
            );
        }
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
        for (service, allow) in lists {
            let server = server().await;
            let (client, audit) = guarded(&server.uri(), allow()).await;
            let mut refused = 0;
            for method in ["POST", "PUT", "DELETE", "PATCH"] {
                for path in paths {
                    let r =
                        client.execute(req(method, &format!("{}{}", server.uri(), path), Some("{}"))).await;
                    assert!(
                        matches!(&r, Err(Error::Refused { guard, .. }) if guard == "LIVE"),
                        "{service} ({}) allowed {method} {path}: {r:?}",
                        allow().name()
                    );
                    refused += 1;
                }
            }
            assert_eq!(refused, 32);
            assert!(
                server.received_requests().await.unwrap().is_empty(),
                "{service} leaked a mutating request"
            );
            let records = audit.records();
            assert_eq!(records.len(), 32, "{service}");
            assert!(records.iter().all(|r| r.outcome == "rejected" && !r.sent), "{service}");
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
                // Reads by name that write when asked: the throttle file, the backup folder.
                ("GET", "/api/providers", None, false),
                ("GET", "/api/providers?history=true", None, false),
                ("GET", "/api/system/backups", None, false),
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
                ("POST", "/jsonrpc", Some(r#"{"method":"history","params":[false]}"#), true),
                // Nothing may stand in front of the address: NZBGet chooses the protocol by it, and
                // as XML-RPC it would take the method from text inside the body.
                ("POST", "/user:pass/jsonrpc", Some(r#"{"method":"history","params":[false]}"#), false),
                (
                    "POST",
                    "/xmlrpc/jsonrpc",
                    Some(r#"{"method":"status","params":["<methodName>shutdown</methodName>"]}"#),
                    false,
                ),
                ("POST", "/jsonprpc/jsonrpc", Some(r#"{"method":"version","params":[]}"#), false),
                ("POST", "/xmlrpc", Some(r#"{"method":"version","params":[]}"#), false),
                ("POST", "/jsonrpc/", Some(r#"{"method":"version","params":[]}"#), false),
                ("POST", "/jsonrpc/shutdown", Some(r#"{"method":"version","params":[]}"#), false),
                ("GET", "/jsonrpc/status", None, false),
                ("POST", "/jsonrpc", Some(r#"{"method":"append","params":[]}"#), false),
                (
                    "POST",
                    "/jsonrpc",
                    Some(r#"{"method":"editqueue","params":["GroupDelete",0,"",[1]]}"#),
                    false,
                ),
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
                (
                    "POST",
                    "/json",
                    Some(r#"{"method":"core.remove_torrent","params":["h",true],"id":3}"#),
                    false,
                ),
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

    /// Answers for the names of the Plex account service and one that only looks like it, so
    /// that no test asks a real name server.
    fn plex_names() -> Arc<ScriptedResolver> {
        Arc::new(
            ScriptedResolver::default()
                .script("plex.tv", &[&["93.184.216.50"]])
                .script("clients.plex.tv", &[&["93.184.216.51"]])
                .script("discover.provider.plex.tv", &[&["93.184.216.52"]])
                .script("notplex.tv", &[&["93.184.216.53"]]),
        )
    }

    #[tokio::test]
    async fn plex_tv_domain_guard_covers_subdomains() {
        let names = plex_names();
        let mut policy = Policy::new().with_resolver(names.clone(), std::time::Duration::from_secs(60));
        policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
        let check = |m: Method, u: &'static str| {
            let policy = &policy;
            async move { policy.check(&m, &u.parse().unwrap(), &HeaderMap::new(), None).await }
        };
        let allowed =
            |decision: Decision| matches!(decision, Decision::Allowed { guard, .. } if guard == "PLEX_TV");
        assert!(allowed(check(Method::GET, "https://plex.tv/api/v2/user").await));
        assert!(allowed(check(Method::POST, "https://plex.tv/api/v2/pins").await));
        assert!(allowed(
            check(Method::GET, "https://discover.provider.plex.tv/library/sections/watchlist/all").await
        ));
        rejected_by(
            check(Method::PUT, "https://discover.provider.plex.tv/actions/addToWatchlist?ratingKey=1").await,
            "PLEX_TV",
        );
        rejected_by(check(Method::DELETE, "https://plex.tv/api/v2/friends/1").await, "PLEX_TV");
        assert_eq!(check(Method::POST, "https://notplex.tv/api/v2/pins").await, Decision::Unrestricted);
        // Every name was answered by the stand-in above.
        let mut asked = names.asked();
        asked.sort();
        asked.dedup();
        assert_eq!(asked, ["discover.provider.plex.tv", "notplex.tv", "plex.tv"]);
    }

    #[tokio::test]
    async fn a_guarded_host_reached_under_another_name_is_still_guarded() {
        let server = server().await; // listens on 127.0.0.1
        let port = server.address().port();
        let names = || Arc::new(ScriptedResolver::default().script("localhost", &[&["127.0.0.1", "::1"]]));
        let guarded_at = |service: String| {
            let mut policy = Policy::new().with_resolver(names(), std::time::Duration::from_secs(60));
            policy.guard_service("LIVE", &service, services::arr()).unwrap();
            HttpClient::builder().policy(policy).build_apart().unwrap()
        };
        let client = guarded_at(format!("http://127.0.0.1:{port}"));
        let via_name = format!("http://localhost:{port}/api/v3/series/1");
        turned_away(client.execute(req("DELETE", &via_name, None)).await, "LIVE");
        assert!(server.received_requests().await.unwrap().is_empty());

        // And the other way round: guard registered by name, request by address.
        let client = guarded_at(format!("http://localhost:{port}"));
        let by_address = req("DELETE", &format!("http://127.0.0.1:{port}/api/v3/series/1"), None);
        turned_away(client.execute(by_address).await, "LIVE");
        assert!(server.received_requests().await.unwrap().is_empty());
        // A read under the other name is recognized as a read of the service, and arrives.
        client.get(&format!("http://127.0.0.1:{port}/api/v3/series")).await.unwrap();
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn url_base_is_honoured_and_paths_outside_it_are_refused() {
        let server = server().await;
        let (client, _) = guarded(&format!("{}/sonarr", server.uri()), services::arr()).await;
        client.execute(req("GET", &format!("{}/sonarr/api/v3/series", server.uri()), None)).await.unwrap();
        // Same host and port, but not under the registered base: nothing is known about it, so refuse.
        for outside in ["/api/v3/series", "/sonarrx/api/v3/series"] {
            let reason = turned_away(
                client.execute(req("GET", &format!("{}{outside}", server.uri()), None)).await,
                "LIVE",
            );
            assert!(reason.contains("outside the base path of every guarded service"), "{outside}: {reason}");
        }
        let command = req("POST", &format!("{}/sonarr/api/v3/command", server.uri()), Some("{}"));
        let reason = turned_away(client.execute(command).await, "LIVE");
        assert!(!reason.contains("outside the base path"), "{reason}");
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn two_services_behind_one_address_get_their_own_rules() {
        let server = server().await;
        let mut policy = Policy::new();
        policy.guard_service("SONARR", &format!("{}/sonarr", server.uri()), services::arr()).unwrap();
        policy
            .guard_service("PROWLARR", &format!("{}/prowlarr", server.uri()), services::prowlarr())
            .unwrap();
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();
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

        turned_away(client.execute(req("GET", &format!("{}/api/v3/series", live.uri()), None)).await, "LIVE");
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
        let (client, audit) = guarded(&live.uri(), services::arr()).await;
        let outcome =
            client.execute(req("POST", &format!("{}/hop", other.uri()), Some(r#"{"name":"RssSync"}"#))).await;
        // The first hop went out, to a host that is not guarded, and it answered with the redirect.
        let hops = other.received_requests().await.unwrap();
        assert_eq!(hops.len(), 1, "the first hop was not sent, so no redirect was followed");
        assert_eq!((hops[0].method.as_str(), hops[0].url.path()), ("POST", "/hop"));
        // The second hop is what the guard of the service refused, and it was not sent.
        turned_away(outcome, "LIVE");
        assert!(live.received_requests().await.unwrap().is_empty());
        let records = audit.records();
        assert_eq!(records.len(), 1, "{records:?}");
        assert!(
            records[0].url.ends_with("/api/v3/command") && records[0].method == "POST" && !records[0].sent
        );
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
        let client = HttpClient::builder().build_apart().unwrap();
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
            .audit(Arc::new(crate::FileAudit::new(&log)))
            .build_apart()
            .unwrap();
        client.get(&format!("{}/api?mode=queue&apikey=SECRETKEY", server.uri())).await.unwrap();
        turned_away(
            client.get(&format!("{}/api?mode=shutdown&apikey=SECRETKEY", server.uri())).await,
            "SABNZBD",
        );
        assert_eq!(server.received_requests().await.unwrap().len(), 1);

        let text = std::fs::read_to_string(&log).unwrap();
        assert!(!text.contains("SECRETKEY"), "credentials leaked into the audit log");
        let records: Vec<crate::AuditRecord> =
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
        // The name `localhost` is answered as this machine's own name service answers it, by a
        // stand-in: no test asks the name service of the machine that runs it.
        let names = Arc::new(ScriptedResolver::default().script("localhost", &[&["127.0.0.1", "::1"]]));
        let mut policy = Policy::new().with_resolver(names.clone(), std::time::Duration::from_secs(60));
        policy.guard_service("LIVE", &format!("http://127.0.0.1:{port}"), services::arr()).unwrap();
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();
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
                assert!(refused_by(&decision, "LIVE"), "{method} {url}: {decision:?}");
                let outcome = client.execute(request).await;
                assert!(
                    matches!(&outcome, Err(Error::Refused { guard, .. }) if guard == "LIVE"),
                    "{method} {url} was not refused: {outcome:?}"
                );
            }
            // Reads are still recognized as reads of the guarded service.
            let read = req("GET", &format!("http://{host}:{port}/api/v3/series"), None);
            assert!(matches!(client.check(&read).await, Decision::Allowed { .. }), "read via {host}");
        }
        assert!(server.received_requests().await.unwrap().is_empty(), "a refused request reached the server");
        // The three spellings of the name are one name, and it was the only one looked up.
        assert!(names.lookups("localhost") > 0);
        assert!(names.asked().iter().all(|name| name == "localhost"), "{:?}", names.asked());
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
        assert!(matches!(
            check("GET", "http://203.0.113.7:8989/api/v3/series").await,
            Decision::Allowed { .. }
        ));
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
        /// Every name asked for, scripted or not, in order.
        asked: std::sync::Mutex<Vec<String>>,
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

        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl NameResolver for ScriptedResolver {
        fn resolve<'a>(
            &'a self,
            name: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<std::net::IpAddr>> + Send + 'a>> {
            Box::pin(async move {
                self.asked.lock().unwrap().push(name.to_string());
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
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();

        for host in ["sonarr.lan", "SONARR.LAN.", "alias.example", "127.0.0.1", "[::1]"] {
            let request = req("POST", &format!("http://{host}:{port}/api/v3/command"), Some("{}"));
            let outcome = client.execute(request).await;
            assert!(
                matches!(&outcome, Err(Error::Refused { guard, .. }) if guard == "SONARR"),
                "{host} bypassed the guard: {outcome:?}"
            );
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
            .check(
                &post,
                &"http://sonarr.internal:8989/api/v3/command".parse().unwrap(),
                &HeaderMap::new(),
                None,
            )
            .await;
        let reason = rejected_by(decision, "SONARR");
        assert!(reason.contains("POST"), "judged by the allowlist of the service: {reason}");
        let decision = policy
            .check(&post, &"http://sonarr.internal:9000/x".parse().unwrap(), &HeaderMap::new(), None)
            .await;
        let reason = rejected_by(decision, "SONARR");
        assert!(reason.contains("port 9000 is not a registered service on this guarded host"), "{reason}");
        // A read of the service under its name is still judged as one, though the name has no address.
        let decision = policy
            .check(
                &Method::GET,
                &"http://sonarr.internal:8989/api/v3/series".parse().unwrap(),
                &HeaderMap::new(),
                None,
            )
            .await;
        assert!(matches!(&decision, Decision::Allowed { guard, .. } if guard == "SONARR"), "{decision:?}");
    }

    #[tokio::test]
    async fn a_name_that_changes_to_a_guarded_address_after_the_check_cannot_connect() {
        let server = server().await;
        let port = server.address().port();
        // First answer: an unrelated address. Every later answer: the guarded machine.
        let resolver = Arc::new(
            ScriptedResolver::default().script("rebind.example", &[&["198.51.100.9"], &["127.0.0.1"]]),
        );
        let mut policy = Policy::new().with_resolver(resolver.clone(), std::time::Duration::ZERO);
        policy.guard_service("SONARR", &format!("http://127.0.0.1:{port}"), services::arr()).unwrap();
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();

        let url = format!("http://rebind.example:{port}/api/v3/command");
        // The check sees the unrelated address and lets the request go; the connection then asks
        // again, gets the guarded address, and must not be made.
        let err = client.execute(req("POST", &url, Some(r#"{"name":"RssSync"}"#))).await.unwrap_err();
        assert!(!err.is_refused(), "expected the connection, not the check, to fail: {err}");
        assert!(
            server.received_requests().await.unwrap().is_empty(),
            "the request reached the guarded service"
        );
        assert!(resolver.lookups("rebind.example") >= 2);

        // From now on the name is known to have moved, and it is refused whatever is asked of it.
        let reason = turned_away(client.execute(req("POST", &url, Some("{}"))).await, "policy");
        assert!(reason.contains("has pointed at different kinds of destination"), "{reason}");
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
            let reason = turned_away(client.execute(request).await, "LIVE");
            assert!(reason.contains("asks the server to use a different method"), "{header}: {reason}");
        }
        for query in
            ["_method=DELETE", "_METHOD=delete", "X-HTTP-Method-Override=DELETE", "a=1;b=2", "a=1%3Bb"]
        {
            let outcome = client.get(&format!("{base}?{query}")).await;
            // An encoded `;` inside a value is data, not a separator.
            if query == "a=1%3Bb" {
                outcome.unwrap();
            } else {
                let reason = turned_away(outcome, "LIVE");
                assert!(
                    reason.contains("different method") || reason.contains("separator"),
                    "{query}: {reason}"
                );
            }
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
    }

    #[tokio::test]
    async fn json_rpc_bodies_are_read_one_way_only() {
        run_cases(
            services::nzbget,
            &[
                (
                    "POST",
                    "/jsonrpc",
                    Some(r#"{"method":"version","params":[],"id":1,"jsonrpc":"2.0"}"#),
                    true,
                ),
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
                (
                    "POST",
                    "/transmission/rpc",
                    Some(r#"{"method":"session-get","method":"session-set"}"#),
                    false,
                ),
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
        assert_eq!(
            String::from_utf8_lossy(&received[0].body),
            r#"{"method":"history","id":7,"params":[false]}"#
        );

        // A password containing the selector text survives, escaped, and cannot be mistaken for it.
        let (client, _) = guarded(&server.uri(), services::deluge()).await;
        let login = serde_json::json!({ "method": "auth.login", "params": ["pa\"method\":\"x"], "id": 1 })
            .to_string();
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
        let names = plex_names();
        let mut policy = Policy::new().with_resolver(names.clone(), std::time::Duration::from_secs(60));
        policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
        for url in [
            "https://plex.tv./api/v2/user/privacy",
            "https://PLEX.TV/api/v2/user/privacy",
            "https://clients.plex.tv./api/v2/user/privacy",
            "https://plex.tv../api/v2/user/privacy",
        ] {
            let decision = policy.check(&Method::POST, &url.parse().unwrap(), &HeaderMap::new(), None).await;
            let reason = rejected_by(decision, "PLEX_TV");
            assert!(reason.contains("POST"), "{url} was not judged by the allowlist of the domain: {reason}");
            // And a read of the same host, spelled the same way, is judged by that allowlist too.
            let read = url.replace("/user/privacy", "/user");
            let read = policy.check(&Method::GET, &read.parse().unwrap(), &HeaderMap::new(), None).await;
            assert!(
                matches!(&read, Decision::Allowed { guard, .. } if guard == "PLEX_TV"),
                "{url}: {read:?}"
            );
        }
        // No name was asked of anything but the stand-in, and none outside the domain.
        assert!(
            names.asked().iter().all(|name| name == "plex.tv" || name.ends_with(".plex.tv")),
            "{:?}",
            names.asked()
        );
    }

    // ----- safe mode -------------------------------------------------------------------------------

    #[tokio::test]
    async fn safe_mode_contacts_only_registered_services_on_this_machine() {
        let unknown = server().await;
        let vouched = server().await;
        let download_client = server().await;

        let mut policy = Policy::new();
        policy.allow_service("vouched for", &vouched.uri()).unwrap();
        policy.guard_service("download client", &download_client.uri(), services::qbittorrent()).unwrap();
        // Registering a guarded service as open as well must not open it.
        policy.allow_service("mistake", &download_client.uri()).unwrap();
        let audit = Arc::new(MemoryAudit::default());
        let client =
            HttpClient::builder().policy(policy).safe_mode(true).audit(audit.clone()).build_apart().unwrap();

        // Not registered, on this machine: nothing at all. A download client changes state on GET.
        for (method, path) in
            [("GET", "/feed"), ("GET", "/api?mode=pause&apikey=k"), ("HEAD", "/"), ("POST", "/webhook")]
        {
            let err =
                client.execute(req(method, &format!("{}{path}", unknown.uri()), None)).await.unwrap_err();
            assert!(
                matches!(&err, Error::Refused { guard, .. } if guard == "safe-mode"),
                "{method} {path}: {err}"
            );
        }
        assert!(unknown.received_requests().await.unwrap().is_empty());

        // Vouched for with `allow_service`: that opens nothing in safe mode. Whoever vouches may
        // be vouching for a download client.
        for (method, path) in
            [("POST", "/login"), ("GET", "/feed"), ("GET", "/api?mode=pause&apikey=k"), ("HEAD", "/")]
        {
            let err =
                client.execute(req(method, &format!("{}{path}", vouched.uri()), None)).await.unwrap_err();
            assert!(
                matches!(&err, Error::Refused { guard, .. } if guard == "safe-mode"),
                "{method} {path}: {err}"
            );
        }
        assert!(vouched.received_requests().await.unwrap().is_empty());

        // Registered as guarded: its read allowlist, whatever else was registered for the address.
        client.get(&format!("{}/api/v2/torrents/info", download_client.uri())).await.unwrap();
        let delete = Request::post(&format!("{}/api/v2/torrents/delete", download_client.uri()))
            .unwrap()
            .form(&[("hashes", "all"), ("deleteFiles", "true")])
            .unwrap();
        turned_away(client.execute(delete).await, "download client");
        turned_away(
            client.get(&format!("{}/api/v2/torrents/delete?hashes=all", download_client.uri())).await,
            "download client",
        );
        let arrived = download_client.received_requests().await.unwrap();
        assert_eq!(arrived.len(), 1);
        assert_eq!((arrived[0].method.as_str(), arrived[0].url.path()), ("GET", "/api/v2/torrents/info"));
        let records = audit.records();
        assert_eq!(records.len(), 11, "four and four refusals, one read, two refusals: {records:?}");
        assert_eq!(records.iter().filter(|r| r.outcome == "rejected" && !r.sent).count(), 10);
        assert_eq!(records.iter().filter(|r| r.outcome == "allowed" && r.sent).count(), 1);

        // Without safe mode the same unregistered host takes any request.
        let open = HttpClient::builder().build_apart().unwrap();
        open.execute(req("POST", &format!("{}/webhook", unknown.uri()), Some("{}"))).await.unwrap();
    }

    #[tokio::test]
    async fn a_safe_mode_redirect_cannot_become_a_write_elsewhere() {
        let first = MockServer::start().await;
        let second = server().await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(307)
                    .insert_header("location", format!("{}/hook", second.uri()).as_str()),
            )
            .mount(&first)
            .await;
        // The first hop is a registered service and the request is on its allowlist (a login);
        // the redirect keeps the method and the body and points at a host nobody registered.
        let mut policy = Policy::new();
        policy.guard_service("download client", &first.uri(), services::qbittorrent()).unwrap();
        let client = HttpClient::builder().policy(policy).safe_mode(true).build_apart().unwrap();
        let login = Request::post(&format!("{}/api/v2/auth/login", first.uri()))
            .unwrap()
            .form(&[("username", "u"), ("password", "p")])
            .unwrap();
        let err = client.execute(login).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "safe-mode"), "{err}");
        assert_eq!(first.received_requests().await.unwrap().len(), 1);
        assert!(second.received_requests().await.unwrap().is_empty());

        // The same for a read that is redirected: the next hop is not read either.
        let err = client.get(&format!("{}/api/v2/app/version", first.uri())).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "safe-mode"), "{err}");
        assert!(second.received_requests().await.unwrap().is_empty());
    }

    fn public_and_private() -> Arc<ScriptedResolver> {
        Arc::new(
            ScriptedResolver::default()
                .script("provider.example", &[&["93.184.216.34"]])
                .script("img.provider.example", &[&["93.184.216.35"]])
                .script("cdn.example", &[&["93.184.216.36"]])
                .script("a.b.cdn.example", &[&["93.184.216.37", "2606:4700::1111"]])
                .script("seedbox.example", &[&["93.184.216.40"]])
                .script("sab.example.org", &[&["93.184.216.41"]])
                .script("inside.example", &[&["192.168.1.20"]])
                .script("tunnel.example", &[&["2002:c0a8:114::1"]])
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

    fn safe_policy() -> Policy {
        Policy::new()
            .with_default(crate::DefaultAccess::RegisteredOnly)
            .with_resolver(public_and_private(), std::time::Duration::from_secs(60))
    }

    #[tokio::test]
    async fn safe_mode_sends_nothing_to_a_host_nobody_registered_whether_public_or_private() {
        let policy = safe_policy();

        // Public hosts nobody registered: not even read. The first two are a download client's
        // pause and delete, which travel as GET; nothing tells the others apart from them.
        for url in [
            "http://93.184.216.34:8080/api?mode=pause",
            "http://93.184.216.34:8080/api?mode=queue&name=delete&value=all&del_files=1",
            "http://93.184.216.34/feed",
            "https://provider.example/3/movie/603?api_key=k",
            "http://[2606:4700::1111]/",
            "http://[2002:5db8:d822::1]/",
        ] {
            for method in ["GET", "HEAD", "POST", "PUT", "PATCH", "DELETE"] {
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
            "http://[2002:c0a8:3209::1]:8080/api?mode=pause",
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

        // The same through a client, against a server that would answer: nothing arrives.
        let server = server().await;
        let client = HttpClient::builder().safe_mode(true).build_apart().unwrap();
        for (method, path) in
            [("GET", "/api?mode=pause"), ("GET", "/api?mode=queue&name=delete&value=all&del_files=1")]
        {
            let err =
                client.execute(req(method, &format!("{}{path}", server.uri()), None)).await.unwrap_err();
            assert!(matches!(&err, Error::Refused { guard, .. } if guard == "safe-mode"), "{path}: {err}");
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    /// The decisions alone: nothing is sent here, and a host on the public internet is not one a
    /// test can reach. What the client then hands to its transport is shown, with a stand-in for
    /// the network, by `client_tests::tests::in_safe_mode_registered_web_content_is_read_and_nothing_else_is_handed_over`.
    #[tokio::test]
    async fn safe_mode_judges_only_reads_of_registered_web_content_as_allowed() {
        let mut policy = safe_policy();
        policy.allow_web_content("tmdb", WebContent::host("provider.example").under("/3")).unwrap();
        policy.allow_web_content("artwork", WebContent::host("cdn.example").and_subdomains()).unwrap();
        let allowed = |decision: &Decision, label: &str| {
            matches!(decision, Decision::Allowed { guard, rule, access, body: None }
            if guard == label && *rule == "web content" && *access == crate::Access::Read)
        };

        for url in [
            "https://provider.example/3/movie/603?api_key=k&language=en",
            "http://provider.example/3",
            "https://PROVIDER.example./3/search/movie?query=a%20b",
            "https://provider.example:443/3/configuration",
        ] {
            for method in ["GET", "HEAD"] {
                assert!(allowed(&decide(&policy, method, url).await, "tmdb"), "{method} {url}");
            }
            // Nothing that could change anything.
            for method in ["POST", "PUT", "PATCH", "DELETE", "OPTIONS"] {
                assert!(refused_by(&decide(&policy, method, url).await, "tmdb"), "{method} {url}");
            }
        }
        for url in ["https://cdn.example/t/p/w500/poster.jpg", "https://a.b.cdn.example/x.jpg"] {
            assert!(allowed(&decide(&policy, "GET", url).await, "artwork"), "{url}");
        }

        // Outside what was registered: another path, another port, another host.
        for url in [
            "https://provider.example/4/movie/603",
            "https://provider.example/3x",
            "https://provider.example/",
            "https://provider.example/3/../admin",
            "https://provider.example/3/%2e%2e/admin",
            "https://provider.example:8443/3/movie/603",
            "http://provider.example:8080/3/movie/603",
            "http://provider.example:443/3/movie/603",
        ] {
            assert!(refused_by(&decide(&policy, "GET", url).await, "tmdb"), "{url}");
        }
        for url in
            ["https://img.provider.example/3/x.jpg", "https://notcdn.example/x.jpg", "https://example/x"]
        {
            assert!(refused_by(&decide(&policy, "GET", url).await, "safe-mode"), "{url}");
        }

        // A GET that is not what it says, or that could be read two ways.
        for url in [
            "https://provider.example/3/movie/603?_method=DELETE",
            "https://provider.example/3/movie/603?a=1;b=2",
            "https://provider.example/3/movie%2f603",
            "https://provider.example/3//movie",
            "https://provider.example/3/movie;x=1",
        ] {
            assert!(refused_by(&decide(&policy, "GET", url).await, "tmdb"), "{url}");
        }
        let get = Method::GET;
        let url: crate::Url = "https://provider.example/3/movie/603".parse().unwrap();
        let mut headers = HeaderMap::new();
        headers.insert("x-http-method-override", "DELETE".parse().unwrap());
        assert!(refused_by(&policy.check(&get, &url, &headers, None).await, "tmdb"));
        assert!(refused_by(&policy.check(&get, &url, &HeaderMap::new(), Some(b"{}")).await, "tmdb"));

        // Outside safe mode a registration as web content restricts nothing and opens nothing.
        let mut normal =
            Policy::new().with_resolver(public_and_private(), std::time::Duration::from_secs(60));
        normal.allow_web_content("tmdb", WebContent::host("provider.example")).unwrap();
        normal.guard_service("SONARR", "http://203.0.113.7:8989", services::arr()).unwrap();
        assert_eq!(decide(&normal, "POST", "https://provider.example/3/x").await, Decision::Unrestricted);
    }

    #[tokio::test]
    async fn a_download_client_or_media_server_does_not_pass_as_web_content() {
        // Not by its address: only a public DNS name can be registered at all.
        for host in [
            "93.184.216.34",
            "93.184.216.34:8080",
            "127.0.0.1",
            "192.168.1.20",
            "[::1]",
            "2130706433",
            "localhost",
            "nas",
            "nas.lan",
            "qbittorrent.local",
            "seedbox.example:8080",
            "seedbox.example/sabnzbd",
        ] {
            let outcome = Policy::new().allow_web_content("mistake", WebContent::host(host));
            assert!(matches!(outcome, Err(GuardError::NotWebContent { .. })), "{host} was accepted");
        }

        // Not by a public-looking name that leads to this machine or a private network.
        let mut policy = safe_policy();
        for host in
            ["inside.example", "both.example", "self.example", "tunnel.example", "does-not-resolve.example"]
        {
            policy.allow_web_content(host, WebContent::host(host)).unwrap();
            for method in ["GET", "HEAD"] {
                for url in [format!("https://{host}/"), format!("http://{host}/api?t=caps")] {
                    assert!(refused_by(&decide(&policy, method, &url).await, host), "{method} {url}");
                }
            }
        }

        // Not on the port a download client listens on, and not with the requests that change
        // its state, even where somebody did register its public name as web content.
        policy.allow_web_content("mistake", WebContent::host("seedbox.example")).unwrap();
        for url in [
            "http://seedbox.example:8080/api?mode=pause",
            "http://seedbox.example:8080/api?mode=queue&name=delete&value=all&del_files=1",
            "https://seedbox.example/api?mode=pause",
            "https://seedbox.example/api?mode=queue&name=delete&value=all&del_files=1",
            "https://seedbox.example/sabnzbd/api?apikey=k&MODE=shutdown",
            "https://seedbox.example/jsonrpc/pausedownload",
            "https://seedbox.example/user:pw/jsonrpc/shutdown",
            "https://seedbox.example/transmission/rpc",
            "https://seedbox.example/api/v2/torrents/delete?hashes=all&deleteFiles=true",
            "https://seedbox.example/API/V2/Torrents/pause?hashes=all",
            "https://seedbox.example/gui/?action=remove&hash=x",
            "https://seedbox.example/library/sections/1/refresh",
            "https://seedbox.example/:/scrobble?key=1&identifier=com.plexapp.plugins.library",
        ] {
            assert!(refused_by(&decide(&policy, "GET", url).await, "mistake"), "{url}");
        }
        // What an indexer on such a host is asked is still read.
        assert!(matches!(
            decide(&policy, "GET", "https://seedbox.example/api?t=search&q=ubuntu&apikey=k").await,
            Decision::Allowed { .. }
        ));
    }

    #[tokio::test]
    async fn a_host_that_is_a_registered_service_is_judged_as_that_service_not_as_web_content() {
        // The name itself is registered as a service: registering it as web content is an error.
        let mut policy = safe_policy();
        policy.guard_service("SAB", "https://sab.example.org/sabnzbd", services::sabnzbd()).unwrap();
        policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
        policy.allow_service("vouched", "http://seedbox.example:9091").unwrap();
        for content in [
            WebContent::host("sab.example.org"),
            WebContent::host("example.org").and_subdomains(),
            WebContent::host("plex.tv"),
            WebContent::host("clients.plex.tv"),
            WebContent::host("seedbox.example"),
        ] {
            let outcome = policy.allow_web_content("mistake", content.clone());
            assert!(matches!(outcome, Err(GuardError::NotWebContent { .. })), "{content:?}");
        }

        // The other way round, where the registration cannot know yet: the service decides.
        let mut policy = safe_policy();
        policy.allow_web_content("mistake", WebContent::host("sab.example.org")).unwrap();
        policy.allow_web_content("mistake", WebContent::host("seedbox.example")).unwrap();
        policy.allow_web_content("mistake", WebContent::host("cdn.example")).unwrap();
        policy.guard_service("SAB", "https://sab.example.org/sabnzbd", services::sabnzbd()).unwrap();
        // seedbox.example is 93.184.216.40 and cdn.example is 93.184.216.36: services registered
        // by address, on other ports of the machines those names lead to.
        policy.guard_service("QBIT", "http://93.184.216.40:8080", services::qbittorrent()).unwrap();
        policy.allow_service("vouched", "http://93.184.216.36:9091").unwrap();

        assert!(matches!(
            decide(&policy, "GET", "https://sab.example.org/sabnzbd/api?mode=queue&output=json").await,
            Decision::Allowed { guard, .. } if guard == "SAB"
        ));
        for url in [
            "https://sab.example.org/sabnzbd/api?mode=pause",
            "https://sab.example.org/",
            "https://sab.example.org/feed.xml",
        ] {
            assert!(refused_by(&decide(&policy, "GET", url).await, "SAB"), "{url}");
        }
        // Another port of a machine that hosts a guarded service: closed, web content or not.
        assert!(refused_by(&decide(&policy, "GET", "https://seedbox.example/feed.xml").await, "QBIT"));
        // A machine somebody vouched for is a service too, and safe mode does not take the word.
        assert!(refused_by(&decide(&policy, "GET", "https://cdn.example/x.jpg").await, "mistake"));
        assert!(refused_by(&decide(&policy, "GET", "http://93.184.216.36:9091/x").await, "safe-mode"));
    }

    fn live(text: &str, resolver: Arc<ScriptedResolver>) -> Policy {
        LiveEnv::parse(text)
            .unwrap()
            .policy()
            .unwrap()
            .with_resolver(resolver, std::time::Duration::from_secs(60))
    }

    /// A real service can be reached by addresses the live environment file does not list: its
    /// address on a container network, a reverse proxy on another port, its other address family.
    /// None of them can be recognized, so none of them is contacted.
    ///
    /// What a declared disposable test service changes about this is tested inside the crate
    /// (src/disposable.rs): declaring is a switch that only a build for tests has, and this
    /// program is built against the crate as the application gets it.
    #[tokio::test]
    async fn while_real_services_are_listed_unlisted_private_destinations_are_not_contacted() {
        let vouched = server().await;
        let unlisted = server().await;
        let mut policy = live(
            "SONARR_URL=http://192.168.0.50:8989\nRADARR_URL=http://192.168.0.50:7878\n",
            public_and_private(),
        );
        policy.allow_service("test bed", &vouched.uri()).unwrap();

        for url in [
            "http://172.18.0.5:8989/api/v3/command",
            "http://127.0.0.1:443/api/v3/command",
            "http://[fd00::50]:7878/api/v3/command",
            "http://10.0.0.1/",
            "http://nas.lan:8989/api/v3/command",
            "http://self.example:8989/api/v3/command",
            "http://does-not-resolve.example/",
            &format!("{}/x", unlisted.uri()),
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
        assert!(refused_by(
            &decide(&policy, "POST", "http://192.168.0.50:8989/api/v3/command").await,
            "SONARR"
        ));
        // The public internet and a port of this machine that was vouched for are open.
        assert_eq!(decide(&policy, "POST", "https://provider.example/login").await, Decision::Unrestricted);
        assert_eq!(decide(&policy, "POST", &format!("{}/x", vouched.uri())).await, Decision::Unrestricted);

        // Everything sent is on record, with the destination as the guard saw it.
        let audit = Arc::new(MemoryAudit::default());
        let client = HttpClient::builder().policy(policy).audit(audit.clone()).build_apart().unwrap();
        client.execute(req("POST", &format!("{}/x?apikey=S3cret", vouched.uri()), Some("{}"))).await.unwrap();
        let reason = turned_away(
            client.execute(req("POST", &format!("{}/x", unlisted.uri()), Some("{}"))).await,
            "live-guard",
        );
        assert!(reason.contains("is neither a listed service nor a declared test service"), "{reason}");
        assert_eq!(vouched.received_requests().await.unwrap().len(), 1);
        assert!(unlisted.received_requests().await.unwrap().is_empty());
        let records = audit.records();
        assert_eq!(records.len(), 2);
        assert_eq!((records[0].outcome.as_str(), records[0].sent), ("unrestricted", true));
        assert_eq!(records[0].target, format!("this-machine:{}", vouched.address().port()));
        assert!(!records[0].url.contains("S3cret"));
        assert_eq!((records[1].outcome.as_str(), records[1].sent), ("rejected", false));
        assert_eq!(records[1].target, format!("this-machine:{}", unlisted.address().port()));
    }

    #[tokio::test]
    async fn the_domain_of_a_real_account_cannot_be_opened_or_given_another_allowlist() {
        let resolver = Arc::new(
            ScriptedResolver::default()
                .script("plex.tv", &[&["93.184.216.60"]])
                .script("clients.plex.tv", &[&["93.184.216.61"]]),
        );
        let mut policy = live("PLEX_TOKEN=abc\n", resolver);
        for url in ["https://plex.tv", "https://clients.plex.tv/api/v2", "http://PLEX.tv.:8443"] {
            let outcome = policy.allow_service("mistake", url);
            assert!(matches!(outcome, Err(GuardError::LiveGuarded { .. })), "{url}: {outcome:?}");
        }
        for content in [WebContent::host("plex.tv").and_subdomains(), WebContent::host("clients.plex.tv")] {
            let outcome = policy.allow_web_content("mistake", content.clone());
            assert!(matches!(outcome, Err(GuardError::LiveGuarded { .. })), "{content:?}: {outcome:?}");
        }
        // A guard of somebody's own, with a longer base path that would otherwise be preferred.
        policy.guard_service("WIDE", "https://plex.tv/api/v2", wide_open()).unwrap();
        policy.guard_service("WIDE", "https://93.184.216.61/api", wide_open()).unwrap();
        policy.guard_domain("WIDE", "plex.tv", wide_open());
        for url in ["https://plex.tv/api/v2/devices/1", "https://clients.plex.tv/api/v2/devices/1"] {
            let decision = decide(&policy, "DELETE", url).await;
            assert!(refused_by(&decision, "PLEX_TV"), "{url}: {decision:?}");
        }
        assert!(matches!(
            decide(&policy, "GET", "https://plex.tv/api/v2/user").await,
            Decision::Allowed { guard, .. } if guard == "PLEX_TV"
        ));
    }

    /// An allowlist that lets everything through: what a careless or hostile registration would use.
    fn wide_open() -> ReadAllowlist {
        ReadAllowlist::builder("wide open").get("anything", ".*").post_auth("anything", ".*").build()
    }

    #[tokio::test]
    async fn a_machine_that_hosts_a_real_service_cannot_be_opened_on_any_port() {
        let file = "SONARR_URL=http://10.0.0.5:8989\nSONARR_2_URL=https://sonarr.example.org/sonarr\n";
        let resolver = || {
            Arc::new(
                ScriptedResolver::default()
                    .script("sonarr.example.org", &[&["93.184.216.50"]])
                    .script("alias.example", &[&["10.0.0.5"]])
                    .script("mapped.example", &[&["::ffff:10.0.0.5"]])
                    .script("tunnel.example", &[&["2002:a00:5::1"]])
                    .script("other-name.example", &[&["93.184.216.50"]]),
            )
        };
        let closed = |decision: &Decision| {
            matches!(decision, Decision::Rejected { guard, reason }
            if guard.contains("SONARR") && reason.contains("not a registered service on this guarded host"))
        };
        let other_ports = [
            "http://10.0.0.5:9091/transmission/rpc",
            "http://[::ffff:10.0.0.5]:9091/transmission/rpc",
            "http://[2002:a00:5::1]:9091/transmission/rpc",
            "http://167772165:9091/transmission/rpc",
            "http://alias.example:9091/transmission/rpc",
            "http://mapped.example:9091/transmission/rpc",
            "http://tunnel.example:9091/transmission/rpc",
            "http://sonarr.example.org:9091/transmission/rpc",
            "https://other-name.example:9091/transmission/rpc",
            "http://93.184.216.50:9091/transmission/rpc",
            "http://10.0.0.5/",
            "https://sonarr.example.org:8443/sonarr/api/v3/command",
        ];

        // The services are listed first, the attempts to open their machines come after.
        let mut policy = live(file, resolver());
        for url in other_ports {
            assert!(closed(&decide(&policy, "POST", url).await), "before: {url}");
        }
        for url in [
            "http://10.0.0.5:9091",
            "http://10.0.0.5:8989",
            "http://10.0.0.5:8989/sonarr2",
            "http://[::ffff:10.0.0.5]:9091",
            "http://[2002:a00:5::1]:9091",
            "http://[64:ff9b::10.0.0.5]:9091",
            "http://167772165:9091",
            "http://sonarr.example.org:9091",
            "https://SONARR.example.org./other",
        ] {
            let outcome = policy.allow_service("transmission", url);
            assert!(
                matches!(outcome, Err(GuardError::LiveGuarded { .. })),
                "{url} was accepted: {outcome:?}"
            );
        }
        for content in
            [WebContent::host("sonarr.example.org"), WebContent::host("example.org").and_subdomains()]
        {
            let outcome = policy.allow_web_content("mistake", content.clone());
            assert!(matches!(outcome, Err(GuardError::LiveGuarded { .. })), "{content:?}: {outcome:?}");
        }
        // Names that only a lookup shows to be the same machine are accepted and count for nothing.
        for url in
            ["http://alias.example:9091", "http://tunnel.example:9091", "https://other-name.example:9091"]
        {
            policy.allow_service("transmission", url).unwrap();
        }
        // A name that was vouched for as a service is not web content as well.
        assert!(matches!(
            policy.allow_web_content("mistake", WebContent::host("other-name.example")),
            Err(GuardError::NotWebContent { .. })
        ));
        policy.allow_web_content("mistake", WebContent::host("mapped.example")).unwrap();
        // A guard of somebody's own with an allowlist that allows everything, on another port, on
        // the same port, and under a longer base path that would otherwise be preferred.
        policy.guard_service("WIDE", "http://10.0.0.5:9091", wide_open()).unwrap();
        policy.guard_service("WIDE", "http://10.0.0.5:8989", wide_open()).unwrap();
        policy.guard_service("WIDE", "http://10.0.0.5:8989/api/v3/command", wide_open()).unwrap();
        policy
            .guard_service("WIDE", "https://other-name.example/sonarr/api/v3/command", wide_open())
            .unwrap();
        policy.guard_domain("WIDE", "example.org", wide_open());

        // The same registrations made first, with the listed services added afterwards, as they
        // are when a client is built.
        let mut reversed = Policy::new().with_resolver(resolver(), std::time::Duration::from_secs(60));
        reversed.allow_web_content("mistake", WebContent::host("sonarr.example.org")).unwrap();
        reversed.allow_web_content("mistake", WebContent::host("other-name.example")).unwrap();
        for url in ["http://10.0.0.5:9091", "http://alias.example:9091", "https://sonarr.example.org:9091"] {
            reversed.allow_service("transmission", url).unwrap();
        }
        reversed.guard_service("WIDE", "http://10.0.0.5:9091", wide_open()).unwrap();
        reversed.guard_service("WIDE", "http://10.0.0.5:8989/api/v3/command", wide_open()).unwrap();
        reversed.guard_domain("WIDE", "example.org", wide_open());
        reversed.merge(&LiveEnv::parse(file).unwrap().policy().unwrap());

        for (order, policy) in [("listed first", &policy), ("listed last", &reversed)] {
            for url in other_ports {
                for method in ["POST", "GET", "DELETE"] {
                    assert!(closed(&decide(policy, method, url).await), "{order}: {method} {url}");
                }
            }
            // On the listed ports the file's own allowlist decides, nobody else's.
            for url in [
                "http://10.0.0.5:8989/api/v3/command",
                "http://alias.example:8989/api/v3/command",
                "http://[2002:a00:5::1]:8989/api/v3/command",
                "https://sonarr.example.org/sonarr/api/v3/command",
                "https://other-name.example/sonarr/api/v3/command",
            ] {
                let decision = decide(policy, "POST", url).await;
                assert!(
                    matches!(&decision, Decision::Rejected { guard, .. } if guard.starts_with("SONARR")),
                    "{order}: {url}: {decision:?}"
                );
            }
            assert!(matches!(
                decide(policy, "GET", "http://10.0.0.5:8989/api/v3/series").await,
                Decision::Allowed { guard, .. } if guard == "SONARR"
            ));
            assert!(matches!(
                decide(policy, "GET", "https://sonarr.example.org/sonarr/api/v3/series").await,
                Decision::Allowed { guard, .. } if guard == "SONARR_2"
            ));
            // Outside the listed base path nothing is known, whatever else claims the host.
            let decision = decide(policy, "GET", "https://sonarr.example.org/feed.xml").await;
            assert!(
                matches!(&decision, Decision::Rejected { guard, .. } if guard == "SONARR_2"),
                "{order}: {decision:?}"
            );
        }

        // Safe mode on top changes nothing about it for an address, and for a name that a
        // registration names. A name nobody registered is refused earlier still: safe mode does
        // not look it up, so it never learns that the name leads to this machine.
        reversed.set_default(crate::DefaultAccess::RegisteredOnly);
        let mut not_looked_up = Vec::new();
        for url in other_ports {
            let decision = decide(&reversed, "GET", url).await;
            let unregistered = matches!(&decision, Decision::Rejected { guard, reason }
            if guard == "safe-mode" && reason.contains("is not looked up"));
            if unregistered {
                not_looked_up.push(crate::Url::parse(url).unwrap().host_str().unwrap().to_string());
            } else {
                assert!(closed(&decision), "safe mode: {url}: {decision:?}");
            }
        }
        // The two names of the list that no registration of this policy names. (That nothing is
        // asked of a name server for such a name is shown in `client_tests`.)
        assert_eq!(not_looked_up, ["mapped.example", "tunnel.example"]);
    }

    #[tokio::test]
    async fn no_port_of_this_machine_can_be_opened_while_a_real_service_runs_on_it() {
        let real = server().await;
        let other = server().await;
        let other_port = other.address().port();
        let resolver = Arc::new(
            ScriptedResolver::default()
                .script("here.example", &[&["127.0.0.1"]])
                .script("localhost", &[&["127.0.0.1", "::1"]]),
        );
        let mut policy = live(&format!("SONARR_URL={}\n", real.uri()), resolver);

        for url in [
            other.uri(),
            format!("http://[::1]:{other_port}"),
            format!("http://0.0.0.0:{other_port}"),
            format!("http://[::ffff:127.0.0.1]:{other_port}"),
            format!("http://localhost:{other_port}"),
            format!("http://app.localhost.:{other_port}"),
        ] {
            let outcome = policy.allow_service("test bed", &url);
            assert!(matches!(outcome, Err(GuardError::LiveGuarded { .. })), "{url}: {outcome:?}");
        }
        // Another name is only known to be this machine once it is looked up: the registration
        // is taken and counts for nothing.
        policy.allow_service("test bed", &format!("http://here.example:{other_port}")).unwrap();

        let audit = Arc::new(MemoryAudit::default());
        let client = HttpClient::builder().policy(policy).audit(audit.clone()).build_apart().unwrap();
        for host in ["127.0.0.1", "localhost", "here.example", "[::1]", "0.0.0.0"] {
            for method in ["POST", "GET"] {
                let url = format!("http://{host}:{other_port}/x");
                let err = client.execute(req(method, &url, None)).await.unwrap_err();
                assert!(
                    matches!(&err, Error::Refused { guard, .. } if guard == "SONARR"),
                    "{method} {url}: {err}"
                );
            }
        }
        assert!(other.received_requests().await.unwrap().is_empty(), "a request reached the other port");
        // The listed port is read through its allowlist and not written.
        client.get(&format!("{}/api/v3/series", real.uri())).await.unwrap();
        turned_away(
            client.execute(req("POST", &format!("{}/api/v3/command", real.uri()), Some("{}"))).await,
            "SONARR",
        );
        assert_eq!(real.received_requests().await.unwrap().len(), 1);
        assert!(audit.records().iter().all(|r| r.sent == (r.outcome == "allowed")));
    }

    #[tokio::test]
    async fn a_vouched_address_is_believed_only_on_this_machine_while_real_services_are_listed() {
        let local = server().await;
        let resolver = Arc::new(
            ScriptedResolver::default()
                // sonarr.internal has no answer.
                .script("nas-tailnet.example", &[&["100.101.102.103"]]),
        );
        let mut policy = live("SONARR_URL=http://192.168.0.50:8989\n", resolver.clone());
        // A private address of another machine may be a second address of the listed one (another
        // address family, an overlay network, a container network): nobody's word opens it.
        for url in [
            "http://192.168.0.77:8989",
            "http://172.18.0.5:8989",
            "http://[fd00::50]:8989",
            "http://100.101.102.103:8989",
            "http://nas-tailnet.example:8989",
            "http://does-not-resolve.example:8989",
        ] {
            policy.allow_service("vouched", url).unwrap();
            let decision = decide(&policy, "POST", &format!("{url}/api/v3/command")).await;
            assert!(refused_by(&decision, "live-guard"), "{url}: {decision:?}");
        }
        // A port on this machine, where no listed service runs, is opened by vouching for it.
        assert!(refused_by(&decide(&policy, "POST", &format!("{}/x", local.uri())).await, "live-guard"));
        policy.allow_service("test bed", &local.uri()).unwrap();
        assert_eq!(decide(&policy, "POST", &format!("{}/x", local.uri())).await, Decision::Unrestricted);

        // While a listed service cannot be looked up, nothing can be told apart from it and
        // vouching opens nothing at all.
        let mut blind = live("SONARR_URL=http://sonarr.internal:8989\n", resolver);
        blind.allow_service("test bed", &local.uri()).unwrap();
        blind.allow_service("vouched", "http://93.184.216.34:8989").unwrap();
        blind.guard_service("WIDE", "http://93.184.216.34:9000", wide_open()).unwrap();
        for url in [
            format!("{}/x", local.uri()),
            "http://93.184.216.34:8989/x".into(),
            "http://93.184.216.34:9000/x".into(),
        ] {
            assert!(refused_by(&decide(&blind, "POST", &url).await, "SONARR"), "{url}");
        }
    }

    #[tokio::test]
    async fn ipv6_forms_that_carry_a_guarded_ipv4_address_are_guarded() {
        let resolver = Arc::new(
            ScriptedResolver::default()
                .script("sixtofour.example", &[&["2002:a00:5::1"]])
                .script("teredo.example", &[&["2001:0:4136:e378:8000:63bf:f5ff:fffa"]]),
        );
        let forms = [
            "[2002:a00:5::1]",                        // 6to4
            "[2002:0a00:0005:1234::99]",              // 6to4, another host of the same site
            "[2001:0:4136:e378:8000:63bf:f5ff:fffa]", // Teredo
            "[::10.0.0.5]",                           // IPv4-compatible
            "[::a00:5]",
            "[::ffff:0:10.0.0.5]",   // IPv4-translated
            "[::ffff:10.0.0.5]",     // IPv4-mapped
            "[64:ff9b::10.0.0.5]",   // address translation, well-known prefix
            "[64:ff9b:1::10.0.0.5]", // address translation, local-use prefix
            "[64:ff9b:1:a00:0:500::]",
            "[fe80::5efe:10.0.0.5]", // ISATAP
            "[2001:db8:1:2:0:5efe:a00:5]",
            "[2001:db8:1:2:200:5efe:a00:5]",
            "[2002:c633:6401::5efe:10.0.0.5]", // ISATAP inside 6to4
            "[fe80::a00:5]",                   // 6over4
            "sixtofour.example",
            "teredo.example",
        ];

        // Guarded by registration only: neither real services nor safe mode to fall back on.
        let mut policy = Policy::new().with_resolver(resolver.clone(), std::time::Duration::from_secs(60));
        policy.guard_service("SONARR", "http://10.0.0.5:8989", services::arr()).unwrap();
        for host in forms {
            for (method, path) in [("POST", "/api/v3/command"), ("DELETE", "/api/v3/series/1")] {
                let url = format!("http://{host}:8989{path}");
                let decision = decide(&policy, method, &url).await;
                assert!(refused_by(&decision, "SONARR"), "{method} {url}: {decision:?}");
            }
            let read = format!("http://{host}:8989/api/v3/series");
            assert!(matches!(decide(&policy, "GET", &read).await, Decision::Allowed { .. }), "{read}");
            let decision = decide(&policy, "GET", &format!("http://{host}:9999/")).await;
            assert!(
                matches!(&decision, Decision::Rejected { reason, .. } if reason.contains("not a registered service")),
                "{host}: {decision:?}"
            );
        }
        // An address that carries a different one is a different machine.
        assert_eq!(decide(&policy, "POST", "http://[2002:a00:6::1]:8989/x").await, Decision::Unrestricted);

        // As a real service from the live environment file.
        let policy = live("SONARR_URL=http://10.0.0.5:8989\n", resolver);
        for host in forms {
            let decision = decide(&policy, "DELETE", &format!("http://{host}:8989/api/v3/series/1")).await;
            assert!(refused_by(&decision, "SONARR"), "{host}: {decision:?}");
        }
        // The same forms of a private address the file does not list are not contacted either.
        for host in
            ["[2002:c0a8:132::1]", "[64:ff9b::192.168.1.50]", "[::192.168.1.50]", "[fd00::5efe:8.8.8.8]"]
        {
            let decision = decide(&policy, "GET", &format!("http://{host}:8989/")).await;
            assert!(refused_by(&decision, "live-guard"), "{host}: {decision:?}");
        }
    }

    #[tokio::test]
    async fn mis_written_live_environment_lines_are_errors_that_name_the_line_and_not_the_value() {
        for line in ["SONARR_URL: http://10.0.0.5:8989", "SONARR_IP=10.0.0.5:8989", "SONARR=10.0.0.5:8989"] {
            let error = LiveEnv::parse(&format!("# real services\n\n{line}\n")).unwrap_err().to_string();
            assert!(error.contains("line 3"), "{line}: {error}");
            assert!(
                !error.contains("10.0.0.5") && !error.contains("8989"),
                "{line}: the value is in {error}"
            );
        }
        // Written correctly, the same service is guarded.
        let policy = LiveEnv::parse("SONARR_URL=http://10.0.0.5:8989\n").unwrap().policy().unwrap();
        assert!(!policy.is_empty());
        assert!(refused_by(
            &decide(&policy, "DELETE", "http://10.0.0.5:8989/api/v3/series/1").await,
            "SONARR"
        ));

        // A file with every value still empty loads, guards nothing and says which keys are empty.
        let template = LiveEnv::parse(include_str!("../../../.env.live.example")).unwrap();
        assert!(template.policy().unwrap().is_empty());
        assert!(template.unfilled_keys().contains(&"SONARR_URL"));
        assert!(template.configured_services().is_empty());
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
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();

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
            assert!(
                matches!(&err, Error::Refused { guard, reason, .. }
                if guard == "policy" && reason.contains("has pointed at different kinds of destination")),
                "{err}"
            );
        }
        let reason =
            turned_away(client.get(&format!("http://rebind.test:{port}/api/v3/series")).await, "policy");
        assert!(reason.contains("has pointed at different kinds of destination"), "{reason}");
        assert_eq!(guarded.received_requests().await.unwrap().len(), 1, "a request rode the open connection");
    }

    #[tokio::test]
    async fn a_request_cannot_name_its_own_host() {
        let server = server().await;
        assert!(Request::get(&server.uri()).unwrap().header("Host", "plex.tv").is_err());
        assert!(Request::get(&server.uri()).unwrap().header("host", "sonarr.example").is_err());
        let mut request = Request::get(&server.uri()).unwrap();
        request.headers.insert(http::header::HOST, "plex.tv".parse().unwrap());
        let client = HttpClient::builder().build_apart().unwrap();
        assert!(matches!(client.execute(request).await, Err(Error::InvalidHeader(_))));
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn a_redirect_to_another_origin_carries_no_credentials() {
        let first = MockServer::start().await;
        let second = server().await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(302)
                    .insert_header("location", format!("{}/landed", second.uri()).as_str()),
            )
            .mount(&first)
            .await;
        let client = HttpClient::builder().build_apart().unwrap();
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
            assert!(
                !value.to_str().unwrap_or("").contains("S3cret"),
                "{name} was forwarded to another origin"
            );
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
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "LIVE"), "{err}");
        assert!(!err.to_string().contains("S3cretPw") && !format!("{err:?}").contains("S3cretPw"), "{err:?}");
        let (client2, audit2) = guarded(&server.uri(), services::jellyfin()).await;
        let err2 = client2
            .get(&format!(
                "{}/Nope?X-Emby-Token=S3cretPw&X-MediaBrowser-Token=S3cretPw&api_key=S3cretPw",
                server.uri()
            ))
            .await
            .unwrap_err();
        assert!(matches!(&err2, Error::Refused { guard, .. } if guard == "LIVE"), "{err2}");
        assert!(
            !err2.to_string().contains("S3cretPw") && !format!("{err2:?}").contains("S3cretPw"),
            "{err2:?}"
        );
        let records: Vec<_> = audit.records().into_iter().chain(audit2.records()).collect();
        assert_eq!(records.len(), 2, "one record for each refused request: {records:?}");
        for record in records {
            assert_eq!((record.outcome.as_str(), record.sent), ("rejected", false));
            let line = serde_json::to_string(&record).unwrap();
            assert!(!line.contains("S3cretPw"), "{line}");
        }
        assert!(server.received_requests().await.unwrap().is_empty());
    }

    // ----- the audit log ----------------------------------------------------------------------------

    /// Collects what this thread logs, for tests of what must be said loudly.
    #[derive(Debug, Clone, Default)]
    struct Logged {
        lines: Arc<std::sync::Mutex<Vec<(tracing::Level, String)>>>,
    }

    impl Logged {
        fn at(&self, level: tracing::Level) -> Vec<String> {
            self.lines
                .lock()
                .unwrap()
                .iter()
                .filter(|(l, _)| *l == level)
                .map(|(_, text)| text.clone())
                .collect()
        }
    }

    struct Fields(String);

    impl tracing::field::Visit for Fields {
        fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
            use std::fmt::Write as _;
            let _ = write!(self.0, "{}={value:?} ", field.name());
        }
    }

    impl tracing::Subscriber for Logged {
        fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
            true
        }

        fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
            tracing::span::Id::from_u64(1)
        }

        fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

        fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

        fn event(&self, event: &tracing::Event<'_>) {
            let mut fields = Fields(String::new());
            event.record(&mut fields);
            self.lines.lock().unwrap().push((*event.metadata().level(), fields.0));
        }

        fn enter(&self, _: &tracing::span::Id) {}

        fn exit(&self, _: &tracing::span::Id) {}
    }

    #[tokio::test]
    async fn a_request_that_cannot_be_written_to_the_audit_log_is_reported_loudly_and_counted() {
        let server = server().await;
        let dir = tempfile::tempdir().unwrap();
        // Three places a record cannot go: a directory that is not there, a link to somebody
        // else's file, and a directory.
        let missing = dir.path().join("evidence").join("live-guard.jsonl");
        let theirs = dir.path().join("theirs.txt");
        std::fs::write(&theirs, "keep\n").unwrap();
        let link = dir.path().join("link.jsonl");
        std::os::unix::fs::symlink(&theirs, &link).unwrap();
        let folder = dir.path().join("folder.jsonl");
        std::fs::create_dir(&folder).unwrap();

        let mut policy = Policy::new();
        policy.guard_service("SABNZBD", &server.uri(), services::sabnzbd()).unwrap();
        let memory = Arc::new(MemoryAudit::default());
        let client = HttpClient::builder()
            .policy(policy)
            .audit(Arc::new(crate::FileAudit::new(&missing)))
            .audit(Arc::new(crate::FileAudit::new(&link)))
            .audit(Arc::new(crate::FileAudit::new(&folder)))
            .audit(memory.clone())
            .build_apart()
            .unwrap();

        let logged = Logged::default();
        let _listening = tracing::subscriber::set_default(logged.clone());
        let before = crate::audit::unrecorded();

        // A refused request: still refused, and nothing is sent.
        let err =
            client.get(&format!("{}/api?mode=shutdown&apikey=SECRETKEY", server.uri())).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "SABNZBD"), "{err}");
        assert!(server.received_requests().await.unwrap().is_empty());

        // Each record that was lost is an error in the log that says what the record would have
        // said, and is counted.
        assert!(crate::audit::unrecorded() >= before + 3, "the losses were not counted");
        let errors: Vec<String> =
            logged.at(tracing::Level::ERROR).into_iter().filter(|line| line.contains("audit log")).collect();
        assert_eq!(errors.len(), 3, "{errors:?}");
        for line in &errors {
            for part in [
                "guard=SABNZBD",
                "method=GET",
                "outcome=rejected",
                "sent=false",
                "mode=shutdown",
                "lost_so_far=",
            ] {
                assert!(line.contains(part), "{part} is missing from {line}");
            }
            assert!(!line.contains("SECRETKEY"), "a credential is in {line}");
        }
        assert!(errors.iter().any(|line| line.contains("not a regular file")), "{errors:?}");

        // The sinks that work are not affected, nothing was written through the link, and no
        // directory was made.
        assert_eq!(memory.records().len(), 1);
        assert_eq!(std::fs::read_to_string(&theirs).unwrap(), "keep\n");
        assert!(!missing.parent().unwrap().exists());

        // A request that is sent and cannot be recorded is reported the same way.
        client.get(&format!("{}/api?mode=queue&apikey=SECRETKEY", server.uri())).await.unwrap();
        assert!(crate::audit::unrecorded() >= before + 6);
        let errors = logged.at(tracing::Level::ERROR);
        assert_eq!(
            errors
                .iter()
                .filter(|line| line.contains("outcome=allowed") && line.contains("sent=true"))
                .count(),
            3
        );
        assert!(errors.iter().all(|line| !line.contains("SECRETKEY")));
    }

    /// Not a test of its own: the request made by the copy of this test binary that
    /// `proxies_from_the_environment_are_not_used` starts with a proxy in its environment.
    #[tokio::test]
    async fn proxy_probe_request() {
        let Ok(target) = std::env::var("MEDIARR_TEST_PROXY_PROBE") else { return };
        HttpClient::builder().build_apart().unwrap().get(&target).await.unwrap();
    }

    #[tokio::test]
    async fn proxies_from_the_environment_are_not_used() {
        let proxy = server().await;
        let target = server().await;
        let (proxy_url, target_url) = (proxy.uri(), format!("{}/direct", target.uri()));
        let status = tokio::task::spawn_blocking(move || {
            std::process::Command::new(std::env::current_exe().unwrap())
                .args(["--exact", "guard_tests::tests::proxy_probe_request", "--test-threads=1"])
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

    /// Hosts the Servarr projects operate, as their applications name them, and other spellings
    /// of names under the same domains.
    const SERVARR_HOSTS: [&str; 16] = [
        "skyhook.sonarr.tv",
        "services.sonarr.tv",
        "sentry.sonarr.tv",
        "sonarr.tv",
        "api.radarr.video",
        "api-staging.radarr.video",
        "radarr.servarr.com",
        "api.lidarr.audio",
        "lidarr.servarr.com",
        "spotify.lidarr.audio",
        "prowlarr.servarr.com",
        "releases.servarr.com",
        "auth.servarr.com",
        "indexers.prowlarr.com",
        "SkyHook.Sonarr.TV.",
        "a.b.c.servarr.com",
    ];

    #[tokio::test]
    async fn servarr_operated_hosts_are_refused_in_every_mode_before_any_name_lookup() {
        let mut resolver = ScriptedResolver::default();
        for host in SERVARR_HOSTS {
            resolver =
                resolver.script(&host.trim_end_matches('.').to_ascii_lowercase(), &[&["93.184.216.50"]]);
        }
        let resolver = Arc::new(resolver.script("notsonarr.tv", &[&["93.184.216.51"]]));
        let ttl = std::time::Duration::from_secs(60);

        let open = Policy::new().with_resolver(resolver.clone(), ttl);
        let mut registered = Policy::new().with_resolver(resolver.clone(), ttl);
        registered.allow_service("mine", "https://skyhook.sonarr.tv").unwrap();
        registered.guard_domain("TRACKER", "sonarr.tv", services::arr());
        let safe = Policy::new()
            .with_default(crate::DefaultAccess::RegisteredOnly)
            .with_resolver(resolver.clone(), ttl);
        let mut live = Policy::new().with_resolver(resolver.clone(), ttl);
        live.guard_live_service("SONARR", "http://192.168.0.50:8989", services::arr()).unwrap();

        let mut checked = 0;
        for (mode, policy) in [("open", &open), ("registered", &registered), ("safe", &safe), ("live", &live)]
        {
            for host in SERVARR_HOSTS {
                for method in ["GET", "HEAD", "POST"] {
                    for scheme in ["https", "http"] {
                        let decision =
                            decide(policy, method, &format!("{scheme}://{host}/v1/tvdb/shows/en/1")).await;
                        assert!(
                            refused_by(&decision, crate::SERVARR_GUARD),
                            "{mode} {method} {scheme} {host}: {decision:?}"
                        );
                        checked += 1;
                    }
                }
                // The addresses a connection would use are not handed out either.
                assert!(policy.connect_addresses(host).await.is_err(), "{mode} {host}");
            }
        }
        assert_eq!(checked, 4 * 16 * 3 * 2);
        for host in SERVARR_HOSTS {
            assert_eq!(
                resolver.lookups(&host.trim_end_matches('.').to_ascii_lowercase()),
                0,
                "{host} was looked up"
            );
        }

        // A name that only resembles one of them is an ordinary host.
        for host in ["notsonarr.tv", "sonarr.tv.example", "servarr.com.example", "radarr.video.cdn.example"] {
            assert_eq!(crate::servarr_domain(host), None, "{host}");
        }
        assert_eq!(decide(&open, "GET", "https://notsonarr.tv/x").await, Decision::Unrestricted);
        assert_eq!(crate::servarr_domain("Indexers.Prowlarr.com."), Some("prowlarr.com"));
        assert_eq!(crate::SERVARR_DOMAINS.len(), 5);

        // No registration as web content opens one.
        let mut policy = Policy::new();
        for content in [
            WebContent::host("skyhook.sonarr.tv"),
            WebContent::host("servarr.com").and_subdomains(),
            WebContent::host("api.radarr.video").under("/v1"),
        ] {
            let refused = policy.allow_web_content("metadata", content.clone());
            assert!(
                matches!(&refused, Err(crate::GuardError::NotWebContent { reason, .. }) if reason.contains("Servarr")),
                "{content:?}: {refused:?}"
            );
        }
    }

    #[tokio::test]
    async fn a_request_for_a_servarr_host_is_never_sent_and_is_put_on_record() {
        let elsewhere = MockServer::start().await;
        Mock::given(any())
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://api.radarr.video/v1/movie/603"),
            )
            .mount(&elsewhere)
            .await;
        let audit = Arc::new(MemoryAudit::default());
        // A client that restricts nothing: the refusal does not depend on a mode or a registration.
        let client = HttpClient::builder().audit(audit.clone()).build_apart().unwrap();

        for (method, url) in [
            ("GET", "https://skyhook.sonarr.tv/v1/tvdb/shows/en/267440?apikey=S3cret"),
            ("POST", "https://services.sonarr.tv/v1/update/main"),
            ("GET", "http://api.lidarr.audio/api/v0.4/artist/8f6bd1e4"),
            ("GET", "https://indexers.prowlarr.com/master/11/package.zip"),
        ] {
            let err = client.execute(req(method, url, None)).await.unwrap_err();
            assert!(
                matches!(&err, Error::Refused { guard, reason, .. } if guard == crate::SERVARR_GUARD && reason.contains("Servarr")),
                "{method} {url}: {err}"
            );
        }
        // Also when another host answers with a redirect to one.
        let err = client.get(&format!("{}/poster", elsewhere.uri())).await.unwrap_err();
        assert!(
            matches!(&err, Error::Refused { guard, url, .. } if guard == crate::SERVARR_GUARD && url.contains("api.radarr.video")),
            "{err}"
        );
        assert_eq!(elsewhere.received_requests().await.unwrap().len(), 1);

        let records = audit.records();
        assert_eq!(records.len(), 5);
        for record in &records {
            assert_eq!(
                (record.guard.as_str(), record.outcome.as_str(), record.sent),
                (crate::SERVARR_GUARD, "rejected", false),
                "{record:?}"
            );
        }
        assert!(records[0].url.contains("skyhook.sonarr.tv") && !records[0].url.contains("S3cret"));
        assert_eq!(records[1].method, "POST");
        assert!(records[4].url.contains("api.radarr.video"));
    }

    #[tokio::test]
    async fn a_registered_sign_in_is_the_only_post_safe_mode_sends_to_web_content() {
        let mut policy = safe_policy();
        policy
            .allow_web_content("tvdb", WebContent::host("provider.example").under("/v4").login("/v4/login"))
            .unwrap();
        policy.allow_web_content("artwork", WebContent::host("cdn.example").and_subdomains()).unwrap();
        policy.allow_web_content("inside", WebContent::host("inside.example").login("/login")).unwrap();
        let post = |url: &'static str, headers: HeaderMap, body: Vec<u8>| {
            let policy = &policy;
            async move { policy.check(&Method::POST, &url.parse().unwrap(), &headers, Some(&body)).await }
        };
        let key = br#"{"apikey":"0123"}"#.to_vec();

        let signed_in = post("https://provider.example/v4/login", HeaderMap::new(), key.clone()).await;
        assert_eq!(
            signed_in,
            Decision::Allowed {
                guard: "tvdb".into(),
                rule: "web content login",
                access: crate::Access::Auth,
                body: None
            }
        );
        // The body is counted, not read: anything up to the limit, nothing above it.
        let limit = crate::WEB_LOGIN_BODY_LIMIT;
        assert!(matches!(
            post("https://provider.example/v4/login", HeaderMap::new(), vec![b'x'; limit]).await,
            Decision::Allowed { .. }
        ));
        assert!(refused_by(
            &post("https://provider.example/v4/login", HeaderMap::new(), vec![b'x'; limit + 1]).await,
            "tvdb"
        ));

        // Any other path, spelling of the path, query, port or host.
        let mut refused = 0;
        for url in [
            "https://provider.example/v4/login?next=1",
            "https://provider.example/v4/login/",
            "https://provider.example/v4/login/refresh",
            "https://provider.example/v4/Login",
            "https://provider.example/v4/%6cogin",
            "https://provider.example/v4/login;x=1",
            "https://provider.example/v4/series/1",
            "https://provider.example/v4",
            "https://provider.example/login",
            "https://provider.example:8443/v4/login",
            "https://cdn.example/v4/login",
            "https://img.cdn.example/v4/login",
        ] {
            let decision = post(url, HeaderMap::new(), key.clone()).await;
            assert!(matches!(decision, Decision::Rejected { .. }), "{url}: {decision:?}");
            refused += 1;
        }
        assert_eq!(refused, 12);
        // No other method, and no request that asks the server for another one.
        for method in ["PUT", "PATCH", "DELETE", "OPTIONS"] {
            assert!(
                refused_by(&decide(&policy, method, "https://provider.example/v4/login").await, "tvdb"),
                "{method}"
            );
        }
        let mut headers = HeaderMap::new();
        headers.insert("x-http-method-override", "DELETE".parse().unwrap());
        assert!(refused_by(&post("https://provider.example/v4/login", headers, key.clone()).await, "tvdb"));
        // A sign-in is web content like the rest: a name that leads to a private network is refused.
        assert!(refused_by(
            &post("https://inside.example/login", HeaderMap::new(), key.clone()).await,
            "inside"
        ));
        // Reading is unchanged.
        assert!(matches!(
            decide(&policy, "GET", "https://provider.example/v4/series/1").await,
            Decision::Allowed { rule: "web content", .. }
        ));

        // What cannot be registered as a sign-in.
        let mut other = Policy::new();
        for content in [
            WebContent::host("provider.example").and_subdomains().login("/login"),
            WebContent::host("provider.example").under("/v4").login("/login"),
            WebContent::host("provider.example").under("/v4").login("/v4"),
            WebContent::host("provider.example").login("login"),
            WebContent::host("provider.example").login("/login/"),
            WebContent::host("provider.example").login("/login?x=1"),
            WebContent::host("provider.example").login("/a/../login"),
            WebContent::host("provider.example").login("/log%69n"),
        ] {
            let result = other.allow_web_content("tvdb", content.clone());
            assert!(
                matches!(result, Err(crate::GuardError::NotWebContent { .. })),
                "{content:?}: {result:?}"
            );
        }
    }
}
