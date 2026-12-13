//! Shared helpers for tests that talk to the disposable test bed.
//!
//! The test bed is started with `scripts/testbed up`. Its addresses and fixed credentials come
//! from `testbed/credentials.json`.

#![allow(clippy::disallowed_methods)] // Test support: builds its own HTTP clients for the test bed.

use std::sync::Arc;

use mediarr_http::{HttpClient, MemoryAudit, Policy, ReadAllowlist, Request, Response};

/// One service of the test bed.
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Service {
    pub url: String,
    #[serde(default)]
    pub api_key: String,
    #[serde(default)]
    pub username: String,
    #[serde(default)]
    pub password: String,
}

/// Looks up a service in `testbed/credentials.json`.
pub fn service(name: &str) -> Service {
    let all: serde_json::Value = serde_json::from_str(include_str!("../../../testbed/credentials.json"))
        .expect("testbed/credentials.json is valid JSON");
    serde_json::from_value(all[name].clone()).unwrap_or_else(|e| panic!("test bed service {name}: {e}"))
}

/// Names of every service in `testbed/credentials.json` that has a URL.
pub fn service_names() -> Vec<String> {
    let all: serde_json::Value = serde_json::from_str(include_str!("../../../testbed/credentials.json"))
        .expect("testbed/credentials.json is valid JSON");
    let map = all.as_object().expect("credentials are an object");
    map.iter()
        .filter(|(_, v)| v["url"].as_str().is_some_and(|u| u.starts_with("http")))
        .map(|(k, _)| k.clone())
        .collect()
}

/// A client that treats the test bed as ordinary, writable services: it stands for "anything
/// else on the machine" and is used to observe, and to set up state the guarded client must not
/// be able to change.
pub fn open_client() -> HttpClient {
    let mut policy = Policy::new();
    for name in service_names() {
        policy.allow_service(name.clone(), &service(&name).url).expect("test bed url");
    }
    HttpClient::builder().policy(policy).build().expect("http client")
}

/// A client for which the given test bed service is a guarded, read-only host.
pub fn guarded_client(label: &str, url: &str, allow: ReadAllowlist) -> (HttpClient, Arc<MemoryAudit>) {
    let mut policy = Policy::new();
    policy.guard_service(label, url, allow).expect("guard");
    let audit = Arc::new(MemoryAudit::default());
    let client = HttpClient::builder().policy(policy).audit(audit.clone()).build().expect("http client");
    (client, audit)
}

/// A client in safe mode for which the given test bed service is registered with its read
/// allowlist: what the application is for a download client or media server while safe mode
/// is on. Nothing else is registered, so nothing else is contacted.
pub fn safe_mode_client(label: &str, url: &str, allow: ReadAllowlist) -> (HttpClient, Arc<MemoryAudit>) {
    let mut policy = Policy::new();
    policy.guard_service(label, url, allow).expect("guard");
    let audit = Arc::new(MemoryAudit::default());
    let client = HttpClient::builder()
        .policy(policy)
        .safe_mode(true)
        .audit(audit.clone())
        .build()
        .expect("http client");
    assert!(client.policy().safe_mode(), "the client is not in safe mode");
    (client, audit)
}

/// Sends a request and requires a success status, with a readable panic otherwise.
pub async fn ok(client: &HttpClient, request: Request) -> Response {
    let what = format!("{} {}", request.method, request.url.path());
    let response = client.execute(request).await.unwrap_or_else(|e| panic!("{what}: {e}"));
    assert!(response.status().is_success(), "{what}: status {}", response.status());
    response
}
