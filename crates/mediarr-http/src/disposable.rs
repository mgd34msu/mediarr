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
