//! Safe mode is a property of the process. Once the process is held to it, every HTTP client
//! in it applies the safe mode rules, however and whenever it was built. The hold cannot be
//! undone, so this is the only test in its program.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // The test builds clients and a gate of its own.

use std::sync::Arc;

use mediarr_fs::{Fs, FsConfig};
use mediarr_http::allowlist::services;
use mediarr_http::{DefaultAccess, Error, HttpClient, MemoryAudit, Method, Policy, Request};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

fn post(url: &str) -> Request {
    Request::post(url).unwrap().body("application/json", "{}".to_string()).unwrap()
}

fn refused_by_safe_mode(outcome: mediarr_http::Result<mediarr_http::Response>) -> bool {
    matches!(outcome, Err(Error::Refused { guard, .. }) if guard == "safe-mode")
}

#[tokio::test]
async fn once_the_process_is_held_to_safe_mode_every_client_in_it_applies_safe_mode() {
    let server = MockServer::start().await;
    Mock::given(any()).respond_with(ResponseTemplate::new(200)).mount(&server).await;
    let registered = MockServer::start().await;
    Mock::given(any()).respond_with(ResponseTemplate::new(200)).mount(&registered).await;
    let webhook = format!("{}/webhook", server.uri());
    let guarded = || {
        let mut policy = Policy::new();
        policy.guard_service("download client", &registered.uri(), services::qbittorrent()).unwrap();
        policy
    };
    let vouching = || {
        let mut policy = Policy::new().with_default(DefaultAccess::Open);
        policy.allow_service("vouched for", &server.uri()).unwrap();
        policy
    };

    // Clients built before the hold, none of them in safe mode.
    let audit = Arc::new(MemoryAudit::default());
    let before = [
        ("safe mode off", HttpClient::builder().safe_mode(false).audit(audit.clone()).build().unwrap()),
        ("nothing said", HttpClient::builder().build().unwrap()),
        ("a policy that vouches for the server", HttpClient::builder().policy(vouching()).build().unwrap()),
        ("a policy with a guard", HttpClient::builder().policy(guarded()).safe_mode(false).build().unwrap()),
    ];
    assert_eq!(mediarr_fs::process_safe_mode(), None);
    for (name, client) in &before {
        assert!(!client.policy().safe_mode(), "{name}");
        let response = client.execute(post(&webhook)).await;
        assert!(response.is_ok_and(|r| r.status() == 200), "{name}: a write is sent before the hold");
        client.get(&format!("{}/feed", server.uri())).await.unwrap();
    }
    assert_eq!(server.received_requests().await.unwrap().len(), 2 * before.len());

    // The process is held to safe mode.
    let data = tempfile::tempdir_in(std::fs::canonicalize(env!("CARGO_TARGET_TMPDIR")).unwrap()).unwrap();
    let fs = Fs::new(FsConfig { safe_mode: true, app_data: data.path().to_path_buf() });
    fs.hold_process_to_safe_mode().unwrap();
    assert!(mediarr_fs::process_safe_mode().is_some());

    // Clients built after it, asking for anything but safe mode.
    let after = [
        ("safe mode off", HttpClient::builder().safe_mode(false).build().unwrap()),
        ("nothing said", HttpClient::builder().build().unwrap()),
        ("a policy that vouches for the server", HttpClient::builder().policy(vouching()).build().unwrap()),
        ("a policy with a guard", HttpClient::builder().policy(guarded()).safe_mode(false).build().unwrap()),
    ];

    for (when, clients) in [("built before the hold", &before), ("built after the hold", &after)] {
        for (name, client) in clients {
            assert!(client.policy().safe_mode(), "{when}, {name}");
            // The write that went through a moment ago, and every other request to a host
            // nobody registered as a service with a read allowlist.
            assert!(refused_by_safe_mode(client.execute(post(&webhook)).await), "{when}, {name}: POST");
            for method in [Method::GET, Method::HEAD, Method::PUT, Method::DELETE] {
                let request =
                    Request::new(method.clone(), &format!("{}/api?mode=pause", server.uri())).unwrap();
                assert!(refused_by_safe_mode(client.execute(request).await), "{when}, {name}: {method}");
            }
            // A request that is checked without being sent gets the same answer.
            let decision = client.check(&post(&webhook)).await;
            assert!(
                matches!(&decision, mediarr_http::Decision::Rejected { guard, .. } if guard == "safe-mode"),
                "{when}, {name}: {decision:?}"
            );
        }
    }
    assert_eq!(
        server.received_requests().await.unwrap().len(),
        2 * before.len(),
        "a request was sent after the hold"
    );
    // The refusals are on record as refusals that sent nothing.
    let records = audit.records();
    assert!(records.iter().filter(|r| r.guard == "safe-mode").all(|r| r.outcome == "rejected" && !r.sent));
    assert_eq!(records.iter().filter(|r| r.guard == "safe-mode").count(), 5);

    // A registered service is still read through its allowlist, and only that.
    for clients in [&before, &after] {
        let client = &clients[3].1;
        client.get(&format!("{}/api/v2/torrents/info", registered.uri())).await.unwrap();
        let delete = Request::post(&format!("{}/api/v2/torrents/delete", registered.uri()))
            .unwrap()
            .form(&[("hashes", "all"), ("deleteFiles", "true")])
            .unwrap();
        let outcome = client.execute(delete).await;
        assert!(
            matches!(&outcome, Err(Error::Refused { guard, .. }) if guard == "download client"),
            "{outcome:?}"
        );
    }
    assert_eq!(registered.received_requests().await.unwrap().len(), 2);
}
