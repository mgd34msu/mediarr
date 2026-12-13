//! Tests of the client that need what a test outside this crate cannot have: a client built
//! with a live environment file the test wrote itself, and a transport that can be watched for
//! destinations no test can reach (a public host, an address on a private network).
//!
//! A `StandIn` takes the place of the network for one client. It sits behind
//! `HttpClient::hand_over`, the one place a request leaves the process, so what it has seen
//! is what would have been sent.

#[cfg(test)]
pub(crate) mod tests {
    use std::collections::HashMap;
    use std::net::IpAddr;
    use std::sync::{Arc, Mutex};

    use http::HeaderMap;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use crate::allowlist::services;
    use crate::{
        Decision, DefaultAccess, Error, HttpClient, HttpClientBuilder, MemoryAudit, Method, NameResolver,
        Policy, ReadAllowlist, Request, Result, WebContent, ambient,
    };

    /// Takes the place of the network: notes every hop that is handed over and answers it itself.
    #[derive(Debug, Default)]
    pub(crate) struct StandIn {
        handed_over: Mutex<Vec<String>>,
    }

    impl StandIn {
        pub(crate) fn answer(&self, hop: reqwest::RequestBuilder) -> Result<reqwest::Response> {
            let request = hop.build()?;
            self.handed_over.lock().unwrap().push(format!("{} {}", request.method(), request.url()));
            let answer = http::Response::builder().status(200).body("answered by the stand-in").unwrap();
            Ok(reqwest::Response::from(answer))
        }

        /// Every hop handed over so far, as `METHOD url`.
        fn handed_over(&self) -> Vec<String> {
            self.handed_over.lock().unwrap().clone()
        }
    }

    /// A client apart from the live environment files of this machine, with a stand-in for the network.
    fn with_stand_in(builder: HttpClientBuilder) -> (HttpClient, Arc<StandIn>) {
        let mut client = builder.build_apart().unwrap();
        let stand_in = Arc::new(StandIn::default());
        client.stand_in = Some(stand_in.clone());
        (client, stand_in)
    }

    /// Answers for the names it was given and notes every name it is asked for, known or not.
    #[derive(Debug, Default)]
    struct Names {
        known: HashMap<String, Vec<IpAddr>>,
        asked: Mutex<Vec<String>>,
    }

    impl Names {
        fn with(mut self, name: &str, addresses: &[&str]) -> Self {
            self.known.insert(name.to_string(), addresses.iter().map(|a| a.parse().unwrap()).collect());
            self
        }

        /// Every name looked up so far, in order.
        fn asked(&self) -> Vec<String> {
            self.asked.lock().unwrap().clone()
        }
    }

    impl NameResolver for Names {
        fn resolve<'a>(
            &'a self,
            name: &'a str,
        ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Vec<IpAddr>> + Send + 'a>> {
            Box::pin(async move {
                self.asked.lock().unwrap().push(name.to_string());
                self.known.get(name).cloned().unwrap_or_default()
            })
        }
    }

    fn req(method: &str, url: &str) -> Request {
        Request::new(Method::from_bytes(method.as_bytes()).unwrap(), url).unwrap()
    }

    async fn server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(&server)
            .await;
        server
    }

    /// Panics unless `outcome` is a refusal by `guard` whose reason contains `reason`.
    #[track_caller]
    fn refused<T: std::fmt::Debug>(outcome: Result<T>, guard: &str, reason: &str) {
        match outcome {
            Err(Error::Refused { guard: by, reason: why, .. }) => {
                assert_eq!(by, guard, "refused by another guard, because: {why}");
                assert!(why.contains(reason), "refused by {by} for another reason: {why}");
            }
            other => panic!("must be refused by {guard}: {other:?}"),
        }
    }

    /// As [`refused`], for a decision.
    #[track_caller]
    fn rejected(decision: &Decision, guard: &str, reason: &str) {
        match decision {
            Decision::Rejected { guard: by, reason: why } => {
                assert_eq!(by, guard, "refused by another guard, because: {why}");
                assert!(why.contains(reason), "refused by {by} for another reason: {why}");
            }
            other => panic!("must be refused by {guard}: {other:?}"),
        }
    }

    const UNREGISTERED_NAME: &str = "this host name is not registered, so it is not looked up";

    // ----- a refused request is never sent ------------------------------------------------------------

    #[tokio::test]
    async fn a_refused_request_is_never_handed_to_the_transport() {
        let names = Arc::new(Names::default().with("elsewhere.example", &["198.51.100.9"]));
        let mut policy = Policy::new().with_resolver(names, std::time::Duration::from_secs(60));
        policy.guard_service("SONARR", "http://10.0.0.5:8989", services::arr()).unwrap();
        policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
        let audit = Arc::new(MemoryAudit::default());
        let (client, transport) = with_stand_in(HttpClient::builder().policy(policy).audit(audit.clone()));

        // Refused, each by the guard and for the reason that applies.
        let command =
            req("POST", "http://10.0.0.5:8989/api/v3/command").json(&serde_json::json!({})).unwrap();
        refused(client.execute(command).await, "SONARR", "POST");
        refused(
            client.execute(req("DELETE", "http://10.0.0.5:8989/api/v3/series/1")).await,
            "SONARR",
            "DELETE",
        );
        refused(
            client.execute(req("GET", "http://10.0.0.5:9999/")).await,
            "SONARR",
            "port 9999 is not a registered service on this guarded host",
        );
        refused(client.execute(req("DELETE", "https://plex.tv/api/v2/friends/1")).await, "PLEX_TV", "DELETE");
        assert_eq!(
            transport.handed_over(),
            Vec::<String>::new(),
            "a refused request was handed to the transport"
        );
        let records = audit.records();
        assert_eq!(records.len(), 4);
        for record in &records {
            assert_eq!((record.outcome.as_str(), record.sent), ("rejected", false), "{record:?}");
        }

        // Let pass: handed over, once each, as they were written.
        let answer = client.get("http://10.0.0.5:8989/api/v3/series").await.unwrap();
        assert_eq!(answer.text().await.unwrap(), "answered by the stand-in");
        client.execute(req("POST", "http://elsewhere.example/hook")).await.unwrap();
        assert_eq!(
            transport.handed_over(),
            ["GET http://10.0.0.5:8989/api/v3/series", "POST http://elsewhere.example/hook"]
        );
        let records = audit.records();
        assert_eq!(records.len(), 5, "a destination that is not guarded is not recorded: {records:?}");
        assert_eq!((records[4].outcome.as_str(), records[4].sent), ("allowed", true));

        // And refused again afterwards: the stand-in still has only the two.
        refused(client.execute(req("PUT", "http://10.0.0.5:8989/api/v3/series/1")).await, "SONARR", "PUT");
        assert_eq!(transport.handed_over().len(), 2);
    }

    #[tokio::test]
    async fn the_record_says_sent_for_what_was_handed_over_and_never_for_what_was_refused() {
        let service = server().await;
        // A port of this machine where nothing listens.
        let silent = {
            let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            listener.local_addr().unwrap().port()
        };
        let mut policy = Policy::new();
        policy.guard_service("SERVICE", &service.uri(), services::arr()).unwrap();
        policy.guard_service("SILENT", &format!("http://127.0.0.1:{silent}"), services::arr()).unwrap();
        let audit = Arc::new(MemoryAudit::default());
        let client = HttpClient::builder().policy(policy).audit(audit.clone()).build_apart().unwrap();

        // Refused: not sent, and the server is the witness.
        refused(
            client.execute(req("DELETE", &format!("{}/api/v3/series/1", service.uri()))).await,
            "SERVICE",
            "",
        );
        assert_eq!(service.received_requests().await.unwrap().len(), 0);
        // Let pass: sent, and it arrived.
        client.get(&format!("{}/api/v3/series", service.uri())).await.unwrap();
        assert_eq!(service.received_requests().await.unwrap().len(), 1);
        // Let pass, and nothing answers: the record still says sent. It is written before the
        // request is handed over, so it says that sending was attempted, not that it arrived.
        let unanswered = client.get(&format!("http://127.0.0.1:{silent}/api/v3/series")).await.unwrap_err();
        assert!(matches!(unanswered, Error::Transport(_)), "{unanswered:?}");

        let said: Vec<(String, String, bool)> =
            audit.records().into_iter().map(|r| (r.guard, r.outcome, r.sent)).collect();
        assert_eq!(
            said,
            [
                ("SERVICE".to_string(), "rejected".to_string(), false),
                ("SERVICE".to_string(), "allowed".to_string(), true),
                ("SILENT".to_string(), "allowed".to_string(), true),
            ]
        );
    }

    // ----- every client is guarded ------------------------------------------------------------------

    fn wide_open() -> ReadAllowlist {
        ReadAllowlist::builder("wide open").get("anything", ".*").post_auth("anything", ".*").build()
    }

    #[tokio::test]
    async fn every_client_guards_the_services_of_the_live_environment_file_whatever_it_was_built_with() {
        let sonarr = server().await;
        let beside = server().await;
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(ambient::FILE_NAME);
        std::fs::write(&file, format!("# my services\nSONARR_URL={}\nSONARR_API_KEY=k\n", sonarr.uri()))
            .unwrap();
        std::fs::create_dir(dir.path().join("evidence")).unwrap();
        let found = ambient::load(std::slice::from_ref(&file));
        assert!(matches!(&found, Ok(Some(_))), "{found:?}");

        // Every way of building a client, including ones that try to open the service.
        let mut vouching = Policy::new();
        vouching.allow_service("mine, really", &sonarr.uri()).unwrap();
        let mut widened = Policy::new();
        widened.guard_service("WIDE", &sonarr.uri(), wide_open()).unwrap();
        let builders: Vec<(&str, HttpClientBuilder)> = vec![
            ("no policy", HttpClient::builder()),
            ("an empty policy", HttpClient::builder().policy(Policy::new())),
            ("safe mode", HttpClient::builder().safe_mode(true)),
            ("a policy that vouches for the service", HttpClient::builder().policy(vouching)),
            ("a policy with a wider allowlist for it", HttpClient::builder().policy(widened)),
        ];
        let count = builders.len();
        for (what, builder) in builders {
            let client = builder.build_with(&found).unwrap();
            assert!(client.policy().protects_live(), "{what}");
            let before = sonarr.received_requests().await.unwrap().len();

            // A write to the listed service: refused by the guard the file made, and not sent.
            let delete = client.execute(req("DELETE", &format!("{}/api/v3/series/1", sonarr.uri()))).await;
            refused(delete, "SONARR", "DELETE");
            let command = req("POST", &format!("{}/api/v3/command", sonarr.uri()))
                .json(&serde_json::json!({}))
                .unwrap();
            refused(client.execute(command).await, "SONARR", "POST");
            assert_eq!(sonarr.received_requests().await.unwrap().len(), before, "{what}: a write arrived");

            // A read of it arrives.
            client.get(&format!("{}/api/v3/series", sonarr.uri())).await.unwrap();
            assert_eq!(sonarr.received_requests().await.unwrap().len(), before + 1, "{what}");

            // Another port of the machine the service is on, and a private address the file does
            // not list: not contacted.
            refused(
                client.execute(req("GET", &format!("{}/", beside.uri()))).await,
                "SONARR",
                "is not a registered service on this guarded host",
            );
            rejected(
                &client.check(&req("GET", "http://10.250.250.250:8989/api/v3/series")).await,
                "live-guard",
                "a private address that the live environment file does not list",
            );
        }
        assert_eq!(beside.received_requests().await.unwrap().len(), 0);

        // All of it is in the record kept beside the file: per client two refusals of a write, one
        // read that was sent, one refusal on the other port.
        let log = std::fs::read_to_string(dir.path().join("evidence/live-guard.jsonl")).unwrap();
        let records: Vec<crate::AuditRecord> =
            log.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(records.len(), 4 * count, "{log}");
        assert_eq!(records.iter().filter(|r| r.outcome == "rejected" && !r.sent).count(), 3 * count);
        assert_eq!(records.iter().filter(|r| r.outcome == "allowed" && r.sent).count(), count);
        assert!(!log.contains("apikey=k"));

        // The guard comes from the file and from nothing else: the same client built apart from
        // it sends the write.
        let apart = HttpClient::builder().build_with(&Ok(None)).unwrap();
        assert!(!apart.policy().protects_live());
        apart.execute(req("DELETE", &format!("{}/api/v3/series/1", sonarr.uri()))).await.unwrap();
        let arrived = sonarr.received_requests().await.unwrap();
        assert_eq!(arrived.len(), count + 1);
        assert_eq!(arrived[count].method.as_str(), "DELETE");

        // And a file that cannot be turned into guards builds no client at all.
        std::fs::write(&file, "SONARR_IP=10.0.0.5:8989\n").unwrap();
        let broken = ambient::load(std::slice::from_ref(&file));
        for builder in [HttpClient::builder(), HttpClient::builder().safe_mode(true)] {
            assert!(matches!(builder.build_with(&broken), Err(Error::LiveEnv(_))));
        }
    }

    // ----- safe mode ---------------------------------------------------------------------------------

    fn safe(names: &Arc<Names>) -> Policy {
        Policy::new()
            .with_default(DefaultAccess::RegisteredOnly)
            .with_resolver(names.clone(), std::time::Duration::from_secs(60))
    }

    fn world() -> Arc<Names> {
        Arc::new(
            Names::default()
                .with("provider.example", &["93.184.216.34"])
                .with("img.provider.example", &["93.184.216.35"])
                .with("other.example", &["93.184.216.36"])
                .with("nas.lan", &["192.168.1.20"])
                .with("alias-of-the-nas.example", &["192.168.1.20"])
                .with("alias-of-this-machine.example", &["127.0.0.1"])
                .with("localhost", &["127.0.0.1"])
                .with("plex.tv", &["93.184.216.50"])
                .with("clients.plex.tv", &["93.184.216.51"]),
        )
    }

    #[tokio::test]
    async fn in_safe_mode_a_host_name_nobody_registered_is_refused_without_being_looked_up() {
        let here = server().await;
        let names = world();
        let mut policy = safe(&names);
        policy.guard_service("LOCAL", &here.uri(), services::qbittorrent()).unwrap();
        policy.guard_service("NAS", "http://nas.lan:8080", services::qbittorrent()).unwrap();
        policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
        policy.allow_web_content("provider", WebContent::host("provider.example").and_subdomains()).unwrap();
        let port = here.address().port();
        let (client, transport) = with_stand_in(HttpClient::builder().policy(policy));

        // Names nobody registered: some lead nowhere, some to the internet, some to a machine
        // that has a registered service. None of that is found out, because none is looked up.
        let unregistered = [
            "http://other.example/feed".to_string(),
            "https://other.example/".to_string(),
            "http://does-not-exist.example/".to_string(),
            "http://notprovider.example/".to_string(),
            "https://notplex.tv/api/v2/user".to_string(),
            "http://alias-of-the-nas.example:8080/api/v2/torrents/info".to_string(),
            format!("http://alias-of-this-machine.example:{port}/api/v2/torrents/info"),
            format!("http://localhost:{port}/api/v2/torrents/info"),
            "http://nas/".to_string(),
            "http://nas.lan.evil.example/".to_string(),
        ];
        for url in &unregistered {
            for method in ["GET", "HEAD", "POST", "DELETE"] {
                rejected(&client.check(&req(method, url)).await, "safe-mode", UNREGISTERED_NAME);
                refused(client.execute(req(method, url)).await, "safe-mode", UNREGISTERED_NAME);
            }
            let name = url::Url::parse(url).unwrap().host_str().unwrap().to_string();
            let connect = client.policy().connect_addresses(&name).await;
            assert!(connect.is_err_and(|why| why.contains(UNREGISTERED_NAME)), "{name} was given addresses");
        }
        assert_eq!(names.asked(), Vec::<String>::new(), "a name nobody registered was looked up");
        assert_eq!(transport.handed_over(), Vec::<String>::new());
        assert_eq!(here.received_requests().await.unwrap().len(), 0);

        // Registered names are looked up and judged by their registration; address literals need
        // no lookup. Spelling a registered name in capitals or with a final dot is the same name.
        for url in [
            "http://nas.lan:8080/api/v2/torrents/info".to_string(),
            "http://NAS.LAN.:8080/api/v2/torrents/info".to_string(),
            "http://192.168.1.20:8080/api/v2/torrents/info".to_string(),
            "https://plex.tv/api/v2/user".to_string(),
            "https://clients.plex.tv/api/v2/user".to_string(),
            "https://provider.example/3/movie/603".to_string(),
            "https://img.provider.example/poster.jpg".to_string(),
            format!("http://127.0.0.1:{port}/api/v2/torrents/info"),
        ] {
            let decision = client.check(&req("GET", &url)).await;
            assert!(matches!(decision, Decision::Allowed { .. }), "{url}: {decision:?}");
        }
        let mut asked = names.asked();
        asked.sort();
        asked.dedup();
        assert_eq!(
            asked,
            ["clients.plex.tv", "img.provider.example", "nas.lan", "plex.tv", "provider.example"]
        );

        // Out of safe mode the same unregistered name is looked up and judged by where it leads:
        // the resolver stand-in does record what it is asked.
        let free_names = world();
        let mut free = Policy::new().with_resolver(free_names.clone(), std::time::Duration::from_secs(60));
        free.guard_service("NAS", "http://nas.lan:8080", services::qbittorrent()).unwrap();
        let decision = free
            .check(&Method::GET, &"http://other.example/feed".parse().unwrap(), &HeaderMap::new(), None)
            .await;
        assert_eq!(decision, Decision::Unrestricted);
        assert!(free_names.asked().contains(&"other.example".to_string()));
    }

    #[tokio::test]
    async fn in_safe_mode_a_client_that_was_given_no_registrations_sends_nothing() {
        let names = world();
        let (client, transport) = with_stand_in(HttpClient::builder().policy(safe(&names)));
        let here = server().await;
        for url in [
            "https://provider.example/3/movie/603".to_string(),
            "http://other.example/".to_string(),
            "http://93.184.216.34/".to_string(),
            "http://192.168.1.20:8080/api/v2/torrents/info".to_string(),
            "http://nas.lan:8080/api/v2/torrents/info".to_string(),
            format!("{}/", here.uri()),
            format!("http://localhost:{}/", here.address().port()),
        ] {
            for method in ["GET", "HEAD", "POST"] {
                refused(client.execute(req(method, &url)).await, "safe-mode", "");
            }
        }
        assert_eq!(transport.handed_over(), Vec::<String>::new());
        assert_eq!(names.asked(), Vec::<String>::new());
        assert_eq!(here.received_requests().await.unwrap().len(), 0);

        // The same for a client built the way the server builds its own: nothing but the switch.
        let plain = HttpClient::builder().safe_mode(true).build_apart().unwrap();
        refused(plain.execute(req("GET", &format!("{}/", here.uri()))).await, "safe-mode", "");
        refused(plain.execute(req("POST", &format!("{}/command", here.uri()))).await, "safe-mode", "");
        assert_eq!(here.received_requests().await.unwrap().len(), 0);
    }

    #[tokio::test]
    async fn in_safe_mode_registered_web_content_is_read_and_nothing_else_is_handed_over() {
        let names = world();
        let mut policy = safe(&names);
        policy.allow_web_content("provider", WebContent::host("provider.example").and_subdomains()).unwrap();
        let (client, transport) = with_stand_in(HttpClient::builder().policy(policy));

        // Reads are handed over as they were written.
        let answer = client.get("https://provider.example/3/movie/603?language=en").await.unwrap();
        assert_eq!(answer.text().await.unwrap(), "answered by the stand-in");
        client.execute(req("HEAD", "https://img.provider.example/poster.jpg")).await.unwrap();
        let read = [
            "GET https://provider.example/3/movie/603?language=en",
            "HEAD https://img.provider.example/poster.jpg",
        ];
        assert_eq!(transport.handed_over(), read);

        // Nothing else is: no other method, no body, no other port, no command of a download client.
        for method in ["POST", "PUT", "PATCH", "DELETE"] {
            refused(
                client.execute(req(method, "https://provider.example/3/movie/603")).await,
                "provider",
                "is not sent to web content, only GET and HEAD",
            );
        }
        let with_body = req("GET", "https://provider.example/3/movie/603").body("text/plain", "x").unwrap();
        refused(client.execute(with_body).await, "provider", "carries no body");
        refused(
            client.execute(req("GET", "https://provider.example:8443/")).await,
            "provider",
            "default port of http or https only",
        );
        refused(
            client.execute(req("GET", "https://provider.example/api?mode=pause")).await,
            "provider",
            "has the shape of",
        );
        // A host that was not registered is not read either, and not looked up.
        refused(client.execute(req("GET", "https://other.example/")).await, "safe-mode", UNREGISTERED_NAME);
        assert_eq!(transport.handed_over(), read, "something other than the two reads was handed over");
        assert!(!names.asked().contains(&"other.example".to_string()));
    }

    #[tokio::test]
    async fn in_safe_mode_a_registered_service_on_a_private_network_is_judged_by_its_read_allowlist() {
        let names = world();
        let mut policy = safe(&names);
        policy.guard_service("NAS", "http://192.168.1.20:8080", services::qbittorrent()).unwrap();
        policy.guard_service("NAS by name", "http://nas.lan:9091", services::transmission()).unwrap();
        let (client, transport) = with_stand_in(HttpClient::builder().policy(policy));

        // Reads on the allowlist of the service are handed over.
        client.get("http://192.168.1.20:8080/api/v2/torrents/info").await.unwrap();
        let session = req("POST", "http://nas.lan:9091/transmission/rpc")
            .json(&serde_json::json!({"method": "session-get"}))
            .unwrap();
        client.execute(session).await.unwrap();
        let read = [
            "GET http://192.168.1.20:8080/api/v2/torrents/info",
            "POST http://nas.lan:9091/transmission/rpc",
        ];
        assert_eq!(transport.handed_over(), read);

        // What is not on it is refused by that service's guard.
        let delete = Request::post("http://192.168.1.20:8080/api/v2/torrents/delete")
            .unwrap()
            .form(&[("hashes", "all"), ("deleteFiles", "true")])
            .unwrap();
        refused(client.execute(delete).await, "NAS", "");
        refused(
            client.execute(req("GET", "http://192.168.1.20:8080/api/v2/torrents/delete?hashes=all")).await,
            "NAS",
            "",
        );
        let remove = req("POST", "http://nas.lan:9091/transmission/rpc")
            .json(&serde_json::json!({"method": "torrent-remove", "arguments": {"ids": [1]}}))
            .unwrap();
        refused(client.execute(remove).await, "NAS by name", "");
        // Another port of that machine, and its neighbour on the same network, are not contacted.
        refused(
            client.execute(req("GET", "http://192.168.1.20:8081/")).await,
            "NAS,NAS by name",
            "is not a registered service on this guarded host",
        );
        refused(
            client.execute(req("GET", "http://192.168.1.21:8080/api/v2/torrents/info")).await,
            "safe-mode",
            "only registered services are contacted on this machine and private networks",
        );
        assert_eq!(transport.handed_over(), read);
    }
}
