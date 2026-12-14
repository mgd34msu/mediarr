//! Services on this machine that exist only to be written to: the test bed and test servers.
//!
//! While the live environment file lists real services, a port on this machine that is neither
//! one of them nor declared here is not contacted at all: a real service can be reachable on
//! this machine through an address the file does not mention (a reverse proxy, a second
//! listener), and nothing but a declaration tells a throwaway service apart from it.
//!
//! # Only tests can declare
//!
//! Declaring is a switch for tests. `declare` and the `MEDIARR_DISPOSABLE` environment
//! variable (a comma-separated list of `127.0.0.1:port`) exist only in a build with the
//! `disposable` feature, which only `[dev-dependencies]` turn on, and in this crate's own unit
//! tests. A build of the application has neither: there the variable is ignored and no port is
//! ever declared.
//!
//! # A declaration lasts as long as its holder
//!
//! `declare` returns a `Declared` value; the port is open for as long as that value is
//! held and closed again when it is dropped. A test declares the server it started and holds
//! the value beside it, declared after the server so that it is dropped first: the operating
//! system hands a freed port to the next server that asks, and a declaration that outlived its
//! server would then open that one. Declarations from the environment variable are held for
//! the life of the process.
//!
//! # What a declaration cannot do
//!
//! A declaration never overrides a guard. A port listed in the live environment file stays
//! read-only whatever is declared, and while one of the listed services runs on this machine
//! no port of this machine is opened by a declaration at all: `declare` refuses where that
//! is known when it is called, and the policy ignores the declaration where it only becomes
//! known by looking up a name.
//!
//! # Servers that stand in for public hosts
//!
//! A test of a metadata provider needs the application's own client, with its real
//! registrations and its real guard, to ask for `https://api.provider.example/...` and be
//! answered by a server the test started. [`stand_in`] gives a test that for one client:
//!
//! - every request is judged by the guard exactly as written, under its public name;
//! - a name the test routed is then answered as if it had a public address, and the request
//!   is sent over plain HTTP to the routed server on this machine, path and query unchanged
//!   (`Response::url` then names that server);
//! - every other name a request uses has no address for as long as the stand-ins are in
//!   place, and a request for it that the guard lets through is sent to a port of this
//!   machine that nothing can listen on, where it fails the way a request to an unreachable
//!   host does. Nothing a test does reaches a real host by name;
//! - every hop handed to the client and every name looked up for a request is recorded, sent
//!   or refused, for the test to count.
//!
//! A route is a declaration as above: it is taken only for a loopback address, never while a
//! real service runs on this machine, and it ends with the value that holds it. Like
//! `declare`, this exists only with the `disposable` feature and in this crate's own tests.

/// Whether this build can declare disposable services at all.
pub const fn available() -> bool {
    cfg!(any(test, feature = "disposable"))
}

#[cfg(any(test, feature = "disposable"))]
pub use switch::{Declared, declare};
#[cfg(any(test, feature = "disposable"))]
pub(crate) use switch::{VARIABLE, declare_list, is_declared};

/// Without the test switch nothing is ever declared.
#[cfg(not(any(test, feature = "disposable")))]
pub(crate) fn is_declared(_port: u16) -> bool {
    false
}

#[cfg(any(test, feature = "disposable"))]
pub use stand_ins::{Attempt, StandIns, stand_in};

/// What a policy holds of a test's stand-ins. Without the test switch it holds nothing and
/// answers nothing.
#[derive(Debug, Default)]
pub(crate) struct Slot {
    #[cfg(any(test, feature = "disposable"))]
    state: std::sync::Mutex<Option<std::sync::Arc<stand_ins::State>>>,
}

#[cfg(not(any(test, feature = "disposable")))]
impl Slot {
    /// The addresses to use for a request's host name in place of a lookup.
    pub(crate) fn lookup(&self, _name: &str) -> Option<Vec<std::net::IpAddr>> {
        None
    }

    /// Where to send a request in place of the address in its URL.
    pub(crate) fn transport(&self, _url: &url::Url) -> Option<url::Url> {
        None
    }

    /// Notes one hop handed to the client.
    pub(crate) fn record(&self, _method: &http::Method, _url: &url::Url, _sent: bool) {}
}

#[cfg(any(test, feature = "disposable"))]
mod stand_ins {
    use std::collections::BTreeMap;
    use std::net::{IpAddr, Ipv4Addr, SocketAddr};
    use std::sync::{Arc, Mutex};

    use super::{Declared, Slot, declare};

    /// The address every routed name is given: a public one, so that the guard judges the
    /// name as the public host it stands for. Nothing is ever sent to it.
    const PUBLIC: IpAddr = IpAddr::V4(Ipv4Addr::new(93, 184, 216, 34));

    /// Where a request for a name without a stand-in is sent: port 0 of this machine, which
    /// nothing can listen on, so the connection is refused at once.
    const NOWHERE: SocketAddr = SocketAddr::new(IpAddr::V4(Ipv4Addr::LOCALHOST), 0);

    /// One hop handed to the client while stand-ins were in place.
    #[derive(Debug, Clone, PartialEq, Eq)]
    pub struct Attempt {
        pub method: String,
        /// The URL as the caller or the redirect wrote it.
        pub url: String,
        /// The host of that URL, in lower case and without a trailing dot.
        pub host: String,
        /// False when the guard refused the hop.
        pub sent: bool,
    }

    #[derive(Debug, Default)]
    pub(crate) struct State {
        routes: Mutex<BTreeMap<String, (SocketAddr, Declared)>>,
        attempts: Mutex<Vec<Attempt>>,
        lookups: Mutex<Vec<String>>,
    }

    fn clean(host: &str) -> String {
        host.trim_end_matches('.').to_ascii_lowercase()
    }

    fn held<T>(lock: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
        lock.lock().unwrap_or_else(|e| e.into_inner())
    }

    impl Slot {
        fn state(&self) -> Option<Arc<State>> {
            held(&self.state).clone()
        }

        pub(crate) fn lookup(&self, name: &str) -> Option<Vec<IpAddr>> {
            let state = self.state()?;
            held(&state.lookups).push(name.to_string());
            Some(if held(&state.routes).contains_key(name) { vec![PUBLIC] } else { Vec::new() })
        }

        pub(crate) fn transport(&self, url: &url::Url) -> Option<url::Url> {
            let state = self.state()?;
            // A request to an address goes where it says: only names have stand-ins.
            let Some(url::Host::Domain(name)) = url.host() else { return None };
            let address = held(&state.routes).get(&clean(name)).map(|(address, _)| *address);
            let mut to = url::Url::parse(&format!("http://{}/", address.unwrap_or(NOWHERE))).ok()?;
            to.set_path(url.path());
            to.set_query(url.query());
            Some(to)
        }

        pub(crate) fn record(&self, method: &http::Method, url: &url::Url, sent: bool) {
            let Some(state) = self.state() else { return };
            held(&state.attempts).push(Attempt {
                method: method.to_string(),
                url: url.to_string(),
                host: clean(url.host_str().unwrap_or_default()),
                sent,
            });
        }
    }

    /// The stand-ins of one client. Cloning gives another handle to the same ones.
    #[derive(Debug, Clone)]
    pub struct StandIns {
        state: Arc<State>,
    }

    /// Puts stand-ins in place for `client` and every clone of it, for the rest of its life,
    /// and returns the handle to them. Asking again returns the same ones.
    pub fn stand_in(client: &crate::HttpClient) -> StandIns {
        let mut slot = held(&client.policy().stand_ins.state);
        StandIns { state: slot.get_or_insert_with(Arc::default).clone() }
    }

    impl StandIns {
        /// Has the server at `to`, on this machine, answer for `host`.
        pub fn route(&self, host: &str, to: SocketAddr) -> Result<(), String> {
            let declared = declare(to)?;
            held(&self.state.routes).insert(clean(host), (to, declared));
            Ok(())
        }

        /// Takes the stand-in for `host` away: the name has no address from now on.
        pub fn remove(&self, host: &str) {
            held(&self.state.routes).remove(&clean(host));
        }

        /// Every hop handed to the client so far, in order.
        pub fn attempts(&self) -> Vec<Attempt> {
            held(&self.state.attempts).clone()
        }

        /// Every host name looked up for a request so far, in order.
        pub fn lookups(&self) -> Vec<String> {
            held(&self.state.lookups).clone()
        }

        /// Forgets the hops and lookups recorded so far.
        pub fn forget(&self) {
            held(&self.state.attempts).clear();
            held(&self.state.lookups).clear();
        }
    }
}

/// The name of the variable, to say that it is ignored.
#[cfg(not(any(test, feature = "disposable")))]
pub(crate) const VARIABLE: &str = "MEDIARR_DISPOSABLE";

#[cfg(any(test, feature = "disposable"))]
mod switch {
    use std::collections::BTreeMap;
    use std::net::SocketAddr;
    use std::sync::Mutex;

    use crate::policy::Policy;

    pub(crate) const VARIABLE: &str = "MEDIARR_DISPOSABLE";

    /// Ports declared right now, with the number of holders of each.
    static DECLARED: Mutex<BTreeMap<u16, usize>> = Mutex::new(BTreeMap::new());
    /// Declarations from the environment: held until the process ends.
    static FROM_ENVIRONMENT: Mutex<Vec<Declared>> = Mutex::new(Vec::new());

    /// A declaration in force. Dropping it withdraws the declaration.
    #[derive(Debug)]
    #[must_use = "the port is only open while this value is held"]
    pub struct Declared {
        port: u16,
    }

    impl Declared {
        pub fn port(&self) -> u16 {
            self.port
        }
    }

    impl Drop for Declared {
        fn drop(&mut self) {
            let mut declared = DECLARED.lock().unwrap_or_else(|e| e.into_inner());
            if let Some(holders) = declared.get_mut(&self.port) {
                *holders -= 1;
                if *holders == 0 {
                    declared.remove(&self.port);
                }
            }
        }
    }

    /// Declares the service listening at `address` on this machine as disposable, for as long
    /// as the returned value is held. Only loopback addresses can be declared, and none while
    /// one of the user's real services is known to run on this machine.
    pub fn declare(address: SocketAddr) -> Result<Declared, String> {
        match crate::ambient::get() {
            Ok(live) => declare_beside(address, live.as_ref().map(|l| &l.policy)),
            Err(e) => Err(format!("the live environment file cannot be used, so nothing is declared: {e}")),
        }
    }

    /// As [`declare`], with the real services given instead of taken from the process.
    pub(crate) fn declare_beside(address: SocketAddr, live: Option<&Policy>) -> Result<Declared, String> {
        if !address.ip().is_loopback() {
            return Err(format!(
                "{address} is not a loopback address; only services on this machine can be disposable"
            ));
        }
        if address.port() == 0 {
            return Err("port 0 cannot be declared".to_string());
        }
        if let Some(service) = live.and_then(Policy::live_service_known_here) {
            return Err(format!(
                "{service}, a real service from the live environment file, runs on this machine: no port of it can be declared disposable"
            ));
        }
        *DECLARED.lock().unwrap_or_else(|e| e.into_inner()).entry(address.port()).or_insert(0) += 1;
        Ok(Declared { port: address.port() })
    }

    pub(crate) fn is_declared(port: u16) -> bool {
        DECLARED.lock().unwrap_or_else(|e| e.into_inner()).contains_key(&port)
    }

    /// Declares every address in a `MEDIARR_DISPOSABLE` value, for the life of the process.
    /// The whole value is refused if any part of it cannot be declared.
    pub(crate) fn declare_list(value: &str, live: Option<&Policy>) -> Result<Vec<SocketAddr>, String> {
        let mut addresses = Vec::new();
        for part in value.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let address: SocketAddr = part
                .parse()
                .map_err(|_| format!("{VARIABLE}: {part:?} is not an address like 127.0.0.1:8989"))?;
            if !address.ip().is_loopback() || address.port() == 0 {
                return Err(format!("{VARIABLE}: {part} is not a loopback address with a port"));
            }
            addresses.push(address);
        }
        let mut held = Vec::new();
        for address in &addresses {
            held.push(declare_beside(*address, live).map_err(|e| format!("{VARIABLE}: {e}"))?);
        }
        FROM_ENVIRONMENT.lock().unwrap_or_else(|e| e.into_inner()).extend(held);
        Ok(addresses)
    }
}

#[cfg(test)]
mod tests {
    use std::net::IpAddr;
    use std::sync::Arc;
    use std::time::Duration;

    use http::HeaderMap;
    use wiremock::matchers::any;
    use wiremock::{Mock, MockServer, ResponseTemplate};

    use super::*;
    use crate::allowlist::services;
    use crate::policy::{Decision, NameResolver, Policy};
    use crate::{Error, HttpClient, LiveEnv, MemoryAudit, Method, Request};

    // The fixed ports below are under 1024: no server a test starts is ever given one of them,
    // so a declaration made here cannot open another test's server.

    #[test]
    fn only_loopback_addresses_can_be_declared() {
        for elsewhere in ["192.168.1.5:8989", "0.0.0.0:8989"] {
            let problem = declare(elsewhere.parse().unwrap()).unwrap_err();
            assert!(problem.contains("is not a loopback address"), "{elsewhere}: {problem}");
        }
        assert_eq!(declare("127.0.0.1:0".parse().unwrap()).unwrap_err(), "port 0 cannot be declared");
        assert!(!is_declared(8989));
        let first = declare("127.0.0.1:601".parse().unwrap()).unwrap();
        let second = declare("[::1]:602".parse().unwrap()).unwrap();
        assert!(is_declared(601) && is_declared(602));
        assert_eq!((first.port(), second.port()), (601, 602));
    }

    #[test]
    fn a_declaration_ends_when_its_holder_is_dropped() {
        let address = "127.0.0.1:610".parse().unwrap();
        let first = declare(address).unwrap();
        assert!(is_declared(610));
        // Two holders of one port: the port stays declared until both are gone.
        let second = declare(address).unwrap();
        drop(first);
        assert!(is_declared(610));
        drop(second);
        assert!(!is_declared(610));
    }

    #[test]
    fn a_list_from_the_environment_is_taken_whole_or_not_at_all_and_held_for_the_process() {
        let problem = declare_list("127.0.0.1:603, 10.0.0.5:604", None).unwrap_err();
        assert!(problem.contains("10.0.0.5:604 is not a loopback address with a port"), "{problem}");
        assert!(!is_declared(603), "nothing is declared from a list with a bad entry");
        let problem = declare_list("127.0.0.1:603,localhost:605", None).unwrap_err();
        assert!(problem.contains("\"localhost:605\" is not an address like"), "{problem}");
        let problem = declare_list("127.0.0.1:603,127.0.0.1:0", None).unwrap_err();
        assert!(problem.contains("127.0.0.1:0 is not a loopback address with a port"), "{problem}");
        assert!(!is_declared(603));
        assert_eq!(declare_list(" 127.0.0.1:603 ,, [::1]:606 ", None).unwrap().len(), 2);
        assert!(is_declared(603) && is_declared(606));
        assert!(declare_list("", None).unwrap().is_empty());
    }

    #[test]
    fn nothing_on_this_machine_can_be_declared_while_a_real_service_runs_on_it() {
        for url in
            ["http://127.0.0.1:8989", "http://[::1]:8989", "http://localhost:8989", "http://0.0.0.0:8989"]
        {
            let mut live = Policy::new();
            live.guard_live_service("SONARR", url, services::arr()).unwrap();
            // Its own port and every other port.
            for port in [8989, 620] {
                let refused =
                    switch::declare_beside(format!("127.0.0.1:{port}").parse().unwrap(), Some(&live));
                assert!(refused.is_err_and(|e| e.contains("SONARR")), "{url} {port}");
                assert!(!is_declared(port), "{url} {port}");
            }
            let problem = declare_list("127.0.0.1:621", Some(&live)).unwrap_err();
            assert!(
                problem.contains("SONARR, a real service from the live environment file"),
                "{url}: {problem}"
            );
            assert!(!is_declared(621), "{url}");
        }
        // A real service somewhere else does not stand in the way.
        let mut elsewhere = Policy::new();
        elsewhere.guard_live_service("SONARR", "http://192.168.0.50:8989", services::arr()).unwrap();
        let held = switch::declare_beside("127.0.0.1:622".parse().unwrap(), Some(&elsewhere)).unwrap();
        assert!(is_declared(622));
        drop(held);
        assert!(!is_declared(622));
    }

    // ----- what a declaration does to requests ---------------------------------------------------

    async fn server() -> MockServer {
        let server = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string("ok"))
            .mount(&server)
            .await;
        server
    }

    /// Names with fixed answers; every other name has none.
    #[derive(Debug)]
    struct Names(Vec<(&'static str, Vec<IpAddr>)>);

    impl NameResolver for Names {
        fn resolve<'a>(
            &'a self,
            name: &'a str,
        ) -> std::pin::Pin<Box<dyn Future<Output = Vec<IpAddr>> + Send + 'a>> {
            let answer =
                self.0.iter().find(|(n, _)| *n == name).map(|(_, ips)| ips.clone()).unwrap_or_default();
            Box::pin(async move { answer })
        }
    }

    fn names() -> Arc<Names> {
        let ip = |text: &str| text.parse::<IpAddr>().unwrap();
        Arc::new(Names(vec![
            ("provider.example", vec![ip("93.184.216.34")]),
            ("nas.lan", vec![ip("192.168.1.20")]),
            ("self.example", vec![ip("127.0.0.1")]),
            ("localhost", vec![ip("127.0.0.1"), ip("::1")]),
        ]))
    }

    /// The guards of a live environment file with this text.
    fn live(text: &str) -> Policy {
        LiveEnv::parse(text).unwrap().policy().unwrap().with_resolver(names(), Duration::from_secs(60))
    }

    async fn decide(policy: &Policy, method: &str, url: &str) -> Decision {
        let method = Method::from_bytes(method.as_bytes()).unwrap();
        policy.check(&method, &url.parse().unwrap(), &HeaderMap::new(), None).await
    }

    fn refused_by(decision: &Decision, expected: &str) -> bool {
        matches!(decision, Decision::Rejected { guard, .. } if guard == expected)
    }

    fn post(url: &str) -> Request {
        Request::post(url).unwrap().body("application/json", "{}".to_string()).unwrap()
    }

    /// A real service can be reached by addresses the live environment file does not list.
    /// None of them is contacted; a server a test started and declared is.
    #[tokio::test]
    async fn while_real_services_are_listed_only_a_declared_port_of_this_machine_is_contacted() {
        // Each holder is created after its server, so it is dropped before the server's port
        // is free to be given to anyone else.
        let disposable = server().await;
        let held = declare(*disposable.address()).unwrap();
        let undeclared = server().await;
        let policy = live("SONARR_URL=http://192.168.0.50:8989\nRADARR_URL=http://192.168.0.50:7878\n");

        for method in ["POST", "GET", "DELETE"] {
            let decision = decide(&policy, method, &format!("{}/x", undeclared.uri())).await;
            assert!(refused_by(&decision, "live-guard"), "{method}: {decision:?}");
            let decision = decide(&policy, method, &format!("{}/x", disposable.uri())).await;
            assert_eq!(decision, Decision::Unrestricted, "{method}");
        }
        // The declaration is of a port of this machine, whichever of its names is used, and of
        // nothing else: the same port number elsewhere stays closed.
        let port = held.port();
        for host in ["localhost", "self.example", "[::1]"] {
            assert_eq!(
                decide(&policy, "POST", &format!("http://{host}:{port}/x")).await,
                Decision::Unrestricted
            );
        }
        for host in ["nas.lan", "192.168.0.51", "192.168.0.50", "[2002:7f00:1::1]", "[64:ff9b::127.0.0.1]"] {
            let decision = decide(&policy, "POST", &format!("http://{host}:{port}/x")).await;
            // Refused by the rule for unlisted private destinations, or as a port of the
            // machine that hosts the listed services; not by anything else.
            assert!(
                matches!(&decision, Decision::Rejected { guard, .. }
                    if guard == "live-guard" || guard.contains("SONARR") || guard.contains("RADARR")),
                "{host}: {decision:?}"
            );
        }

        // In safe mode a declaration opens nothing: only registered services are contacted.
        let mut safe = live("SONARR_URL=http://192.168.0.50:8989\n");
        safe.set_default(crate::DefaultAccess::RegisteredOnly);
        for method in ["POST", "GET"] {
            let decision = decide(&safe, method, &format!("{}/x", disposable.uri())).await;
            assert!(refused_by(&decision, "safe-mode"), "{method}: {decision:?}");
        }

        // Everything sent is on record, with the destination as the guard saw it.
        let audit = Arc::new(MemoryAudit::default());
        let client = HttpClient::builder().policy(policy).audit(audit.clone()).build_apart().unwrap();
        client.execute(post(&format!("{}/x?apikey=S3cret", disposable.uri()))).await.unwrap();
        let err = client.execute(post(&format!("{}/x", undeclared.uri()))).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "live-guard"), "{err}");
        assert_eq!(disposable.received_requests().await.unwrap().len(), 1);
        assert!(undeclared.received_requests().await.unwrap().is_empty());
        let records = audit.records();
        assert_eq!(records.len(), 2);
        assert_eq!((records[0].outcome.as_str(), records[0].sent), ("unrestricted", true));
        assert_eq!(records[0].target, format!("this-machine:{port}"));
        assert!(!records[0].url.contains("S3cret"));
        assert_eq!((records[1].outcome.as_str(), records[1].sent), ("rejected", false));
        assert_eq!(records[1].target, format!("this-machine:{}", undeclared.address().port()));
    }

    fn web(resolver: Arc<Names>) -> Policy {
        let mut policy = Policy::new()
            .with_default(crate::DefaultAccess::RegisteredOnly)
            .with_resolver(resolver, Duration::from_secs(60));
        policy
            .allow_web_content("data", crate::WebContent::host("api.provider.example").under("/3"))
            .unwrap();
        policy.allow_web_content("images", crate::WebContent::host("img.provider.example")).unwrap();
        policy
    }

    /// The guard judges the public name, the test's server answers, and what was asked is
    /// on record. Without a stand-in the same request goes nowhere.
    #[tokio::test]
    async fn a_stand_in_answers_for_a_public_name_the_guard_still_judges() {
        let data = MockServer::start().await;
        Mock::given(wiremock::matchers::path("/3/moved"))
            .respond_with(
                ResponseTemplate::new(302).insert_header("location", "https://img.provider.example/a.jpg"),
            )
            .mount(&data)
            .await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string("data"))
            .mount(&data)
            .await;
        let images = MockServer::start().await;
        Mock::given(any())
            .respond_with(ResponseTemplate::new(200).set_body_string("image"))
            .mount(&images)
            .await;

        let audit = Arc::new(MemoryAudit::default());
        let client = HttpClient::builder().policy(web(names())).audit(audit.clone()).build_apart().unwrap();
        let wanted = "https://api.provider.example/3/movie/603?api_key=k&language=en";

        // No stand-in: the name has no address, and nothing is sent.
        assert!(client.get(wanted).await.unwrap_err().is_refused());

        let stand = stand_in(&client);
        stand.route("API.provider.example.", *data.address()).unwrap();
        stand.route("img.provider.example", *images.address()).unwrap();
        let response = client.get(wanted).await.unwrap();
        assert_eq!(response.text().await.unwrap(), "data");
        let received = data.received_requests().await.unwrap();
        assert_eq!(received.len(), 1);
        assert_eq!(received[0].url.path(), "/3/movie/603");
        assert_eq!(received[0].url.query(), Some("api_key=k&language=en"));

        // A redirect to another public name is judged and routed as a request of its own.
        let followed = client.get("https://api.provider.example/3/moved").await.unwrap();
        assert_eq!(followed.text().await.unwrap(), "image");
        assert_eq!(images.received_requests().await.unwrap().len(), 1);

        // The guard has not changed: what it refuses is not sent to the stand-in either.
        let post = Request::post("https://api.provider.example/3/movie/603").unwrap();
        assert!(matches!(client.execute(post).await, Err(Error::Refused { guard, .. }) if guard == "data"));
        for refused in ["https://api.provider.example/4/x", "https://other.example/x"] {
            assert!(client.get(refused).await.unwrap_err().is_refused(), "{refused}");
        }
        assert_eq!(data.received_requests().await.unwrap().len(), 2);

        let attempts = stand.attempts();
        let told: Vec<(&str, &str, bool)> =
            attempts.iter().map(|a| (a.method.as_str(), a.url.as_str(), a.sent)).collect();
        assert_eq!(
            told,
            vec![
                ("GET", wanted, true),
                ("GET", "https://api.provider.example/3/moved", true),
                ("GET", "https://img.provider.example/a.jpg", true),
                ("POST", "https://api.provider.example/3/movie/603", false),
                ("GET", "https://api.provider.example/4/x", false),
                ("GET", "https://other.example/x", false),
            ]
        );
        assert_eq!(attempts[0].host, "api.provider.example");
        // A name nobody registered is refused in safe mode before it is looked up.
        assert_eq!(stand.lookups(), vec!["api.provider.example", "img.provider.example"]);
        // The audit record names the public host, as the guard saw it.
        let allowed: Vec<_> = audit.records().into_iter().filter(|r| r.outcome == "allowed").collect();
        assert_eq!(allowed.len(), 3);
        assert!(allowed.iter().all(|r| r.url.contains("provider.example") && r.detail == "web content"));

        stand.forget();
        assert!(stand.attempts().is_empty() && stand.lookups().is_empty());
    }

    /// A name whose stand-in was taken away, or that never had one, is unreachable: the
    /// request fails in transport and reaches neither a server of the test nor the internet.
    #[tokio::test]
    async fn without_a_stand_in_a_name_is_unreachable_and_an_address_is_untouched() {
        let server = server().await;
        // Not in safe mode, so the guard lets requests for unknown public names through.
        let mut policy = Policy::new().with_resolver(names(), Duration::from_secs(60));
        policy.allow_web_content("data", crate::WebContent::host("api.provider.example")).unwrap();
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();
        let stand = stand_in(&client);
        stand.route("api.provider.example", *server.address()).unwrap();
        client.get("https://api.provider.example/x").await.unwrap();

        stand.remove("api.provider.example");
        for gone in ["https://api.provider.example/x", "https://provider.example/x", "http://never.example/x"]
        {
            let err = client.get(gone).await.unwrap_err();
            assert!(matches!(err, Error::Transport(_)), "{gone}: {err}");
        }
        assert_eq!(server.received_requests().await.unwrap().len(), 1);
        // `provider.example` has an address in the resolver. The stand-ins answered in its
        // place, so the request was not sent there.
        assert!(stand.lookups().contains(&"provider.example".to_string()));
        assert_eq!(stand.attempts().iter().filter(|a| a.sent).count(), 4);

        // A request written with an address goes to that address.
        let direct = client.get(&format!("{}/y", server.uri())).await.unwrap();
        assert_eq!(direct.text().await.unwrap(), "ok");
        assert_eq!(server.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_stand_in_is_a_server_on_this_machine_and_never_opens_a_servarr_host() {
        let server = server().await;
        let client = HttpClient::builder().policy(web(names())).build_apart().unwrap();
        let stand = stand_in(&client);
        assert!(stand.route("api.provider.example", "192.168.1.5:80".parse().unwrap()).is_err());
        assert!(stand.route("api.provider.example", "127.0.0.1:0".parse().unwrap()).is_err());
        // Nothing was routed, so the name is as unreachable as before.
        assert!(client.get("https://api.provider.example/3/x").await.unwrap_err().is_refused());

        // A second handle is the same set of stand-ins.
        stand_in(&client).route("skyhook.sonarr.tv", *server.address()).unwrap();
        let err = client.get("https://skyhook.sonarr.tv/v1/tvdb/shows/en/1").await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == crate::SERVARR_GUARD), "{err}");
        assert!(server.received_requests().await.unwrap().is_empty());
        let attempts = stand.attempts();
        assert_eq!(attempts.len(), 2);
        assert_eq!((attempts[1].host.as_str(), attempts[1].sent), ("skyhook.sonarr.tv", false));
        assert_eq!(stand.lookups(), vec!["api.provider.example"]);
    }

    #[tokio::test]
    async fn a_withdrawn_declaration_no_longer_opens_the_port() {
        let disposable = server().await;
        let url = format!("{}/x", disposable.uri());
        let policy = live("SONARR_URL=http://192.168.0.50:8989\n");
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();

        // Not declared yet: closed.
        let err = client.execute(post(&url)).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "live-guard"), "{err}");

        let held = declare(*disposable.address()).unwrap();
        client.execute(post(&url)).await.unwrap();
        assert_eq!(disposable.received_requests().await.unwrap().len(), 1);

        // Withdrawn: the same client, the same server still listening, and nothing is sent.
        drop(held);
        for method in ["POST", "GET", "DELETE"] {
            let request = Request::new(Method::from_bytes(method.as_bytes()).unwrap(), &url).unwrap();
            let err = client.execute(request).await.unwrap_err();
            assert!(matches!(&err, Error::Refused { guard, .. } if guard == "live-guard"), "{method}: {err}");
        }
        assert_eq!(
            disposable.received_requests().await.unwrap().len(),
            1,
            "a request was sent after the withdrawal"
        );

        // A server that is later given the port of a withdrawn declaration is not opened by it:
        // the declaration is gone, whoever listens there now.
        let port = disposable.address().port();
        assert!(!is_declared(port));
        // Declared again by a new holder, it opens again, and closes with that holder.
        {
            let _again = declare(*disposable.address()).unwrap();
            client.execute(post(&url)).await.unwrap();
        }
        let err = client.execute(post(&url)).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "live-guard"), "{err}");
        assert_eq!(disposable.received_requests().await.unwrap().len(), 2);
    }

    #[tokio::test]
    async fn a_declared_test_service_does_not_open_a_listed_port() {
        let real = server().await;
        let other = server().await;
        let _held = declare(*real.address()).unwrap();
        let _other_held = declare(*other.address()).unwrap();
        let policy = live(&format!("SONARR_URL={}\n", real.uri()));
        let client = HttpClient::builder().policy(policy).build_apart().unwrap();
        let err = client.execute(post(&format!("{}/api/v3/command", real.uri()))).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "SONARR"), "{err}");
        assert!(real.received_requests().await.unwrap().is_empty());
        // Nor any other port of a machine a listed service runs on, declared or not.
        let err = client.execute(post(&format!("{}/x", other.uri()))).await.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "SONARR"), "{err}");
        assert!(other.received_requests().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn while_a_listed_service_cannot_be_looked_up_only_declared_test_services_are_contacted() {
        let disposable = server().await;
        let _held = declare(*disposable.address()).unwrap();
        let undeclared = server().await;
        // sonarr.internal has no answer; its real address could be anything.
        let policy = live("SONARR_URL=http://sonarr.internal:8989\n");
        for url in [
            "http://93.184.216.34:8989/api/v3/command".to_string(),
            "http://192.0.2.50:8989/api/v3/command".to_string(),
            "https://provider.example/x".to_string(),
            format!("{}/x", undeclared.uri()),
        ] {
            for method in ["POST", "GET"] {
                assert!(refused_by(&decide(&policy, method, &url).await, "SONARR"), "{method} {url}");
            }
        }
        assert!(refused_by(
            &decide(&policy, "POST", "http://sonarr.internal:8989/api/v3/command").await,
            "SONARR"
        ));
        assert_eq!(decide(&policy, "POST", &format!("{}/x", disposable.uri())).await, Decision::Unrestricted);
    }
}
