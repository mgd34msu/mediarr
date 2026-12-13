//! A whole application for a test: real database on the engine under test, real files in a
//! temporary directory, the same router the binary serves. Test support only; never part of
//! the shipped program.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Tests build fixtures with std::fs and open local sockets.

use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::body::Body;
use axum::http::{HeaderMap, Method, Request, StatusCode, header};
use http_body_util::BodyExt;
use mediarr_core::config::Overrides;
use mediarr_core::media::MediaModule;
use mediarr_core::{Background, Core};
use mediarr_db::{Backend, DbConfig};
use mediarr_testkit::TestDb;
use serde_json::Value;
use tower::ServiceExt;

pub const HOST: &str = "localhost:7979";

pub struct App {
    pub core: Core,
    pub router: axum::Router,
    /// Holds the data directory (`data`) and room beside it for library folders.
    pub dir: tempfile::TempDir,
    overrides: Overrides,
    // On PostgreSQL the test's schema lives as long as this.
    database: Option<TestDb>,
}

impl std::fmt::Debug for App {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("App").field("core", &self.core).field("dir", &self.dir.path()).finish_non_exhaustive()
    }
}

#[derive(Debug)]
pub struct Reply {
    pub status: StatusCode,
    pub headers: HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("not JSON ({e}): {:?}", String::from_utf8_lossy(&self.body)))
    }

    pub fn text(&self) -> String {
        String::from_utf8(self.body.clone()).unwrap()
    }

    /// The body of a reply that must have this status.
    #[track_caller]
    pub fn expect(&self, status: StatusCode) -> Value {
        assert_eq!(self.status, status, "{}", String::from_utf8_lossy(&self.body));
        if self.body.is_empty() { Value::Null } else { self.json() }
    }

    /// The error code of a reply that must be an error with this status.
    #[track_caller]
    pub fn error(&self, status: StatusCode) -> String {
        let body = self.expect(status);
        assert!(body["message"].as_str().is_some_and(|m| !m.is_empty()), "{body}");
        body["code"].as_str().unwrap_or_else(|| panic!("no error code in {body}")).to_string()
    }
}

impl App {
    /// An application with the shipped media types, started.
    pub async fn start() -> Self {
        Self::with(|_| {}, mediarr_server::media_modules()).await
    }

    pub async fn safe_mode() -> Self {
        Self::with(|o| o.safe_mode = Some(true), mediarr_server::media_modules()).await
    }

    pub async fn with(configure: impl FnOnce(&mut Overrides), modules: Vec<Arc<dyn MediaModule>>) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let mut overrides = Overrides { data_dir: Some(dir.path().join("data")), ..Default::default() };
        let database = match mediarr_testkit::backend_under_test() {
            Backend::Sqlite => None,
            Backend::Postgres => {
                let database = TestDb::empty().await;
                let DbConfig::Postgres { url, schema } = database.config().clone() else {
                    panic!("the PostgreSQL test database has a PostgreSQL configuration")
                };
                overrides.postgres_url = Some(url);
                overrides.postgres_schema = schema;
                Some(database)
            }
        };
        configure(&mut overrides);
        let core = mediarr_server::open(&overrides, modules).await.unwrap();
        core.start(&Background { scheduler_tick: Duration::from_millis(50) }).await.unwrap();
        let router = mediarr_server::router(core.clone());
        Self { core, router, dir, overrides, database }
    }

    /// Stops the application and starts it again on the same data.
    pub async fn restart(self, modules: Vec<Arc<dyn MediaModule>>) -> Self {
        let Self { core, dir, overrides, database, .. } = self;
        core.shutdown(Duration::from_secs(5)).await;
        let core = mediarr_server::open(&overrides, modules).await.unwrap();
        core.start(&Background { scheduler_tick: Duration::from_millis(50) }).await.unwrap();
        let router = mediarr_server::router(core.clone());
        Self { core, router, dir, overrides, database }
    }

    pub async fn stop(self) {
        self.core.shutdown(Duration::from_secs(5)).await;
    }

    /// A directory beside the data directory, as a library folder would be.
    pub fn folder(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join(name);
        std::fs::create_dir_all(&path).unwrap();
        path
    }

    pub async fn send(&self, request: Request<Body>) -> Reply {
        let response = self.router.clone().oneshot(request).await.unwrap();
        let (parts, body) = response.into_parts();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body: body.collect().await.unwrap().to_bytes().to_vec(),
        }
    }

    pub fn request(method: Method, path: &str, body: Option<&Value>) -> Request<Body> {
        let builder = Request::builder().method(method).uri(path).header(header::HOST, HOST);
        match body {
            Some(body) => builder
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(serde_json::to_vec(body).unwrap()))
                .unwrap(),
            None => builder.body(Body::empty()).unwrap(),
        }
    }

    pub async fn get(&self, path: &str) -> Reply {
        self.send(Self::request(Method::GET, path, None)).await
    }

    pub async fn post(&self, path: &str, body: Value) -> Reply {
        self.send(Self::request(Method::POST, path, Some(&body))).await
    }

    pub async fn put(&self, path: &str, body: Value) -> Reply {
        self.send(Self::request(Method::PUT, path, Some(&body))).await
    }

    pub async fn delete(&self, path: &str) -> Reply {
        self.send(Self::request(Method::DELETE, path, None)).await
    }

    /// Serves the application on a real socket on this machine, for clients that need one.
    pub async fn listen(&self) -> SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let router = self.router.clone();
        tokio::spawn(async move {
            axum::serve(listener, router).await.unwrap();
        });
        address
    }

    /// Asks for `path` until `done` accepts the answer.
    #[track_caller]
    pub fn until<'a>(
        &'a self,
        path: &'a str,
        done: impl Fn(&Value) -> bool + 'a,
    ) -> impl Future<Output = Value> + 'a {
        let caller = std::panic::Location::caller();
        async move {
            let deadline = Instant::now() + Duration::from_secs(20);
            loop {
                let reply = self.get(path).await;
                let body = reply.expect(StatusCode::OK);
                if done(&body) {
                    return body;
                }
                assert!(
                    Instant::now() < deadline,
                    "{path} never got there (asked at {caller}); last answer: {body}"
                );
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        }
    }
}

pub fn shown(path: &Path) -> String {
    path.to_str().unwrap().to_string()
}
