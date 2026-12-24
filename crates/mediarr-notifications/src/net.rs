//! Sending requests to the services targets talk to, and turning what goes wrong into words.

use std::time::Duration;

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

/// How often a request is sent again to a service that answers that it came too soon.
const AGAIN: u32 = 3;

/// The longest such a service is waited for. One that asks for more is left to the next event.
const LONGEST_WAIT: Duration = Duration::from_secs(30);

/// How long a service that answered "too many requests" asks to be left alone: by the
/// `Retry-After` header, or by the field Discord and Telegram put in the answer.
fn asked_to_wait(header: Option<&str>, body: &str) -> Option<Duration> {
    let seconds = header
        .and_then(|value| {
            value.trim().parse::<f64>().ok().or_else(|| {
                let at = chrono::DateTime::parse_from_rfc2822(value.trim()).ok()?;
                Some((at.to_utc() - mediarr_db::now()).num_seconds().max(0) as f64)
            })
        })
        .or_else(|| {
            let answer: Value = serde_json::from_str(body).ok()?;
            answer["retry_after"].as_f64().or_else(|| answer["parameters"]["retry_after"].as_f64())
        })?;
    Duration::try_from_secs_f64(seconds).ok()
}

/// Sends `request` and returns the answer, whatever its status is. A request refused for
/// coming too soon (429) was not acted on: it is sent again after the time the service names.
pub async fn exchange(ctx: &Ctx, service: &str, request: Request) -> Result<Answer> {
    let unreachable = |error: mediarr_http::Error| match error {
        mediarr_http::Error::Refused { .. } => Error::Refused(error.to_string()),
        mediarr_http::Error::Transport(e) => {
            Error::Unreachable { service: service.to_string(), message: e.without_url().to_string() }
        }
        other => Error::Invalid(other.to_string()),
    };
    let mut tries = 0;
    loop {
        let response = ctx.http.execute(request.clone()).await.map_err(unreachable)?;
        let status = response.status();
        let header = response.headers().get("retry-after").and_then(|v| v.to_str().ok()).map(str::to_string);
        let body = response.text().await.map_err(unreachable)?;
        if status == StatusCode::TOO_MANY_REQUESTS && tries < AGAIN {
            // Without a time to go by, a little longer each try.
            let wait = asked_to_wait(header.as_deref(), &body).unwrap_or(Duration::from_secs(2 << tries));
            if wait <= LONGEST_WAIT {
                tries += 1;
                tracing::debug!(service, seconds = wait.as_secs_f64(), "too many requests; waiting");
                tokio::time::sleep(wait).await;
                continue;
            }
        }
        return Ok(Answer { status, body });
    }
}

/// Sends `request` to `service`, and returns the answer when it is a success. Anything else
/// is an error that says what the service answered.
pub async fn send(ctx: &Ctx, service: &str, request: Request) -> Result<Answer> {
    let answer = exchange(ctx, service, request).await?;
    if answer.status.is_success() { Ok(answer) } else { Err(failure(service, answer.status, &answer.body)) }
}

/// The largest picture fetched to be put into a message: more Pushover does not take.
const PICTURE: usize = 5_242_880;

/// The picture at `url` with its type, for a service that takes the picture itself and not its
/// address. `None` when it cannot be had: the message then goes without it.
pub async fn picture(ctx: &Ctx, url: &str) -> Option<(String, Vec<u8>)> {
    let request = Request::get(url).ok()?.timeout(Duration::from_secs(20));
    let mut response = ctx.http.execute(request).await.ok()?;
    let kind = response.headers().get("content-type")?.to_str().ok()?.to_string();
    if !response.status().is_success() || !kind.starts_with("image/") {
        return None;
    }
    let mut bytes = Vec::new();
    while let Some(chunk) = response.chunk().await.ok()? {
        if bytes.len() + chunk.len() > PICTURE {
            return None;
        }
        bytes.extend_from_slice(&chunk);
    }
    Some((kind, bytes))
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
