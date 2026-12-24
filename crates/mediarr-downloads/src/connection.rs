//! How a download client is talked to: through the outbound HTTP gate, and never with a
//! request that changes anything while safe mode is on.
//!
//! Every client gets an HTTP client of its own, made from the application's one
//! (`mediarr-http`): it guards and refuses everything that one does, and keeps its session
//! cookies to itself. In safe mode the download client is registered with it as a guarded
//! service under its kind's read allowlist ([`crate::clients::ClientKind::allowlist`]): only
//! the requests listed there leave the process, whatever the code asks for. On top of that,
//! every request that changes something in the client goes through [`Connection::change`],
//! which refuses it in safe mode before anything is sent. The two do not depend on each
//! other: either alone keeps the client unchanged.

use std::time::Duration;

use mediarr_fs::Fs;
use mediarr_http::{HttpClient, ReadAllowlist, Request, Response, StatusCode};

use crate::error::{Error, Result};

/// How long one request to a client may take.
pub const REQUEST_TIMEOUT: Duration = Duration::from_secs(60);

/// The address of a client's web interface or API.
pub fn base_url(use_ssl: bool, host: &str, port: u16, url_base: &str) -> String {
    let scheme = if use_ssl { "https" } else { "http" };
    let host = host.trim();
    let host =
        if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
    let base = url_base.trim().trim_matches('/');
    if base.is_empty() {
        format!("{scheme}://{host}:{port}")
    } else {
        format!("{scheme}://{host}:{port}/{base}")
    }
}

/// Whether a host names this machine.
pub fn is_localhost(host: &str) -> bool {
    let host = host.trim().trim_matches(['[', ']']);
    host.eq_ignore_ascii_case("localhost") || host == "127.0.0.1" || host == "::1"
}

fn with_timeout(request: Request) -> Request {
    if request.timeout.is_some() { request } else { request.timeout(REQUEST_TIMEOUT) }
}

/// The way to one download client.
#[derive(Debug, Clone)]
pub struct Connection {
    http: HttpClient,
    fs: Fs,
    /// The name the user gave the client, for messages.
    name: String,
}

impl Connection {
    /// The way to the download client called `name` at `service_url` (none for one that is
    /// not reached over the network). In safe mode only `allow` is let through to it.
    pub fn open(
        name: &str,
        kind: &'static str,
        service_url: Option<&str>,
        allow: ReadAllowlist,
        http: &HttpClient,
        fs: &Fs,
    ) -> Result<Self> {
        let http = match service_url {
            Some(url) => http
                .for_service(&format!("download client {kind}"), url, allow)
                .map_err(|error| Error::invalid(format!("the address of {name} cannot be used: {error}")))?,
            None => http.clone(),
        };
        Ok(Self { http, fs: fs.clone(), name: name.to_string() })
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn fs(&self) -> &Fs {
        &self.fs
    }

    /// Whether safe mode is on: for this process, or for the gate the client was opened with.
    pub fn safe_mode(&self) -> bool {
        self.fs.safe_mode() || self.http.policy().safe_mode()
    }

    /// Refuses, in safe mode, what would change something in the client.
    pub fn may_change(&self, what: &str) -> Result<()> {
        if self.safe_mode() {
            tracing::warn!(target: "mediarr::safe_mode", client = %self.name, %what, "download client change refused");
            return Err(Error::SafeMode(format!("{what} in {}", self.name)));
        }
        Ok(())
    }

    fn failed(&self, error: mediarr_http::Error) -> Error {
        match error {
            mediarr_http::Error::Refused { reason, .. } if self.safe_mode() => {
                Error::SafeMode(format!("a request to {} that is not a known read ({reason})", self.name))
            }
            mediarr_http::Error::Refused { guard, reason, .. } => Error::client(
                &self.name,
                format!("the request was refused by the outbound guard {guard}: {reason}"),
            ),
            mediarr_http::Error::InvalidUrl(url) => {
                Error::invalid(format!("{url} is not a usable address for {}", self.name))
            }
            other => Error::Unreachable { client: self.name.clone(), message: other.to_string() },
        }
    }

    /// Sends a request that only reads, and gives back the answer whatever its status.
    pub async fn read_raw(&self, request: Request) -> Result<Response> {
        self.http.execute(with_timeout(request)).await.map_err(|error| self.failed(error))
    }

    /// Sends a request that changes something in the client, after asking safe mode, and
    /// gives back the answer whatever its status. `what` says what it does, for the refusal.
    pub async fn change_raw(&self, what: &str, request: Request) -> Result<Response> {
        self.may_change(what)?;
        self.http.execute(with_timeout(request)).await.map_err(|error| self.failed(error))
    }

    /// Sends a request that only reads; an answer that is not a success is an error.
    pub async fn read(&self, request: Request) -> Result<Response> {
        let response = self.read_raw(request).await?;
        self.check(response).await
    }

    /// Sends a request that changes something; an answer that is not a success is an error.
    pub async fn change(&self, what: &str, request: Request) -> Result<Response> {
        let response = self.change_raw(what, request).await?;
        self.check(response).await
    }

    /// The answer when it is a success; otherwise the error it amounts to.
    pub async fn check(&self, response: Response) -> Result<Response> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let url = response.url().clone();
        let body = response.text().await.unwrap_or_default();
        let said: String =
            if repeats_query(&url, &body) { String::new() } else { body.trim().chars().take(300).collect() };
        let message =
            if said.is_empty() { format!("answered {status}") } else { format!("answered {status}: {said}") };
        if matches!(status, StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(Error::Authentication { client: self.name.clone(), message });
        }
        Err(Error::Client { client: self.name.clone(), message })
    }

    /// Reads a JSON answer.
    pub async fn json<T: serde::de::DeserializeOwned>(&self, response: Response) -> Result<T> {
        let url = response.url().clone();
        let text = response.text().await.map_err(|error| self.failed(error))?;
        self.parse_json(&url, &text)
    }

    /// Reads the text the client answered to a request of `url` as JSON.
    pub fn parse_json<T: serde::de::DeserializeOwned>(&self, url: &url::Url, text: &str) -> Result<T> {
        serde_json::from_str(text).map_err(|error| {
            let said = if repeats_query(url, text) { String::new() } else { format!(": {}", snippet(text)) };
            self.error(format!("answered with something that could not be read ({error}){said}"))
        })
    }

    /// Reads a text answer.
    pub async fn text(&self, response: Response) -> Result<String> {
        response.text().await.map_err(|error| self.failed(error))
    }

    /// Reads an answer as bytes.
    pub async fn bytes(&self, response: Response) -> Result<bytes::Bytes> {
        response.bytes().await.map_err(|error| self.failed(error))
    }

    /// An error of this client with `message`.
    pub fn error(&self, message: impl std::fmt::Display) -> Error {
        Error::client(&self.name, message)
    }

    /// The error for credentials the client refused.
    pub fn refused(&self, message: impl std::fmt::Display) -> Error {
        Error::Authentication { client: self.name.clone(), message: message.to_string() }
    }
}

/// Whether an answer repeats something of the query it was asked with, as many "not found" pages
/// do: some clients take their key or password there. Values are compared by their runs of letters
/// and digits, which look the same however the page writes the address.
fn repeats_query(url: &url::Url, answer: &str) -> bool {
    let said = answer.to_ascii_lowercase();
    url.query_pairs().any(|(name, value)| {
        said.contains(&format!("{}=", name.to_ascii_lowercase()))
            || value
                .split(|c: char| !c.is_ascii_alphanumeric())
                .any(|run| run.len() >= 6 && said.contains(&run.to_ascii_lowercase()))
    })
}

/// The start of a text, for messages.
pub fn snippet(text: &str) -> String {
    let trimmed = text.trim();
    let short: String = trimmed.chars().take(200).collect();
    if short.len() < trimmed.len() { format!("{short}…") } else { short }
}

/// A request builder error as this crate's error.
pub fn request_error(error: mediarr_http::Error) -> Error {
    Error::Internal(format!("a request could not be made: {error}"))
}

/// The `Authorization` value for HTTP basic authentication.
pub fn basic_auth(username: &str, password: &str) -> String {
    use base64::Engine;
    format!("Basic {}", base64::engine::general_purpose::STANDARD.encode(format!("{username}:{password}")))
}

/// A `multipart/form-data` body, for clients that take files that way.
#[derive(Debug, Clone)]
pub struct Multipart {
    boundary: String,
    body: Vec<u8>,
}

impl Default for Multipart {
    fn default() -> Self {
        Self::new()
    }
}

impl Multipart {
    pub fn new() -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        Self { boundary: format!("----MediarrBoundary{nanos:x}"), body: Vec::new() }
    }

    /// Adds a plain field.
    pub fn text(mut self, name: &str, value: &str) -> Self {
        self.body.extend_from_slice(
            format!(
                "--{}\r\nContent-Disposition: form-data; name=\"{}\"\r\n\r\n{value}\r\n",
                self.boundary,
                quote(name)
            )
            .as_bytes(),
        );
        self
    }

    /// Adds a file.
    pub fn file(mut self, name: &str, file_name: &str, content_type: &str, bytes: &[u8]) -> Self {
        self.body.extend_from_slice(
            format!(
                "--{}\r\nContent-Disposition: form-data; name=\"{}\"; filename=\"{}\"\r\nContent-Type: {content_type}\r\n\r\n",
                self.boundary,
                quote(name),
                quote(file_name)
            )
            .as_bytes(),
        );
        self.body.extend_from_slice(bytes);
        self.body.extend_from_slice(b"\r\n");
        self
    }

    /// Puts the body on `request`.
    pub fn attach(mut self, request: Request) -> Result<Request> {
        self.body.extend_from_slice(format!("--{}--\r\n", self.boundary).as_bytes());
        request
            .body(&format!("multipart/form-data; boundary={}", self.boundary), self.body)
            .map_err(request_error)
    }
}

/// A name for a header parameter: no quotes, no line breaks.
fn quote(name: &str) -> String {
    name.chars().map(|c| if matches!(c, '"' | '\r' | '\n') { '_' } else { c }).collect()
}
