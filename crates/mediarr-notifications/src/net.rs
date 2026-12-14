//! Sending requests to the services targets talk to, and turning what goes wrong into words.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD as BASE64;
use mediarr_http::{Request, StatusCode};
use serde_json::Value;

use crate::error::{Error, Result};
use crate::model::Ctx;

/// The value of an `Authorization` header for basic authentication.
pub fn basic(user: &str, password: &str) -> String {
    format!("Basic {}", BASE64.encode(format!("{user}:{password}")))
}

/// What a service answered.
#[derive(Debug, Clone)]
pub struct Answer {
    pub status: StatusCode,
    pub body: String,
}

impl Answer {
    pub fn json(&self, service: &str) -> Result<Value> {
        serde_json::from_str(&self.body)
            .map_err(|_| Error::service(service, "the answer is not JSON, as it should be"))
    }
}

/// Sends `request` and returns the answer, whatever its status is.
pub async fn exchange(ctx: &Ctx, service: &str, request: Request) -> Result<Answer> {
    let unreachable = |error: mediarr_http::Error| match error {
        mediarr_http::Error::Refused { .. } => Error::Refused(error.to_string()),
        mediarr_http::Error::Transport(e) => {
            Error::Unreachable { service: service.to_string(), message: e.without_url().to_string() }
        }
        other => Error::Invalid(other.to_string()),
    };
    let response = ctx.http.execute(request).await.map_err(unreachable)?;
    let status = response.status();
    let body = response.text().await.map_err(unreachable)?;
    Ok(Answer { status, body })
}

/// Sends `request` to `service`, and returns the answer when it is a success. Anything else
/// is an error that says what the service answered.
pub async fn send(ctx: &Ctx, service: &str, request: Request) -> Result<Answer> {
    let answer = exchange(ctx, service, request).await?;
    if answer.status.is_success() { Ok(answer) } else { Err(failure(service, answer.status, &answer.body)) }
}

/// What a status that is not a success means for `service`.
pub fn failure(service: &str, status: StatusCode, body: &str) -> Error {
    let said: String = body.chars().filter(|c| !c.is_control() || *c == ' ').take(300).collect();
    let said = said.trim();
    let message = if said.is_empty() { status.to_string() } else { format!("{status}: {said}") };
    match status.as_u16() {
        401 | 403 => Error::Authentication { service: service.to_string(), message },
        _ => Error::Service { service: service.to_string(), message },
    }
}

/// Sends `request` and reads the answer as JSON.
pub async fn json(ctx: &Ctx, service: &str, request: Request) -> Result<Value> {
    send(ctx, service, request).await?.json(service)
}

/// A request that cannot be made is a mistake in the settings: the address is wrong.
pub fn built<T>(made: mediarr_http::Result<T>) -> Result<T> {
    made.map_err(Error::invalid)
}

/// `http://host:port/base`, made from the parts a form asks for.
pub fn base_url(ssl: bool, host: &str, port: i64, base: &str) -> String {
    let host = host.trim();
    let host =
        if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
    let base = base.trim();
    let base = if base.is_empty() || base.starts_with('/') { base.to_string() } else { format!("/{base}") };
    format!("{}://{host}:{port}{}", if ssl { "https" } else { "http" }, base.trim_end_matches('/'))
}
