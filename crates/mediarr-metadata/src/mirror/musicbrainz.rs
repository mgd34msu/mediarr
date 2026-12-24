//! MusicBrainz from a MusicBrainz server of the user's own.
//!
//! MusicBrainz publishes its whole database, and a server of its own (the official
//! `musicbrainz-docker`) loads it and keeps it current from MusicBrainz's replication. The
//! server answers the same web service as musicbrainz.org, so each question is put to it
//! with only the address changed, and without musicbrainz.org's limit of one a second.

use chrono::Utc;
use mediarr_http::Request;

use super::{Answer, Copies, CopyMode, MusicBrainzCopy};
use crate::error::Error;
use crate::providers::musicbrainz::API;

/// How long the user's server may take to answer.
const TIMEOUT: std::time::Duration = std::time::Duration::from_secs(30);
const LARGEST_BODY: usize = 32 * 1024 * 1024;
/// The artist "Various Artists", which every copy of the database has.
const ALWAYS_THERE: &str = "/artist/89ad4ac3-39f7-470e-963a-56509c546377?fmt=json";

/// What the server says to the question for `rest`, an address below its web service. None
/// when it does not have what was asked for. Whether it answered is noted for the status.
async fn ask(copies: &Copies, server: &str, rest: &str) -> Result<Option<String>, Error> {
    let answered = read(copies, server, rest).await;
    match &answered {
        Ok(Some(_)) => copies.server_answered(server, None),
        // Any web server says so of an address it does not know: it is no sign that this one
        // is a MusicBrainz server.
        Ok(None) => {}
        Err(error) => copies.server_answered(server, Some(error.to_string())),
    }
    answered
}

async fn read(copies: &Copies, server: &str, rest: &str) -> Result<Option<String>, Error> {
    let client = copies.server_client(server)?;
    let address = format!("{server}/ws/2{rest}");
    let request = Request::get(&address)
        .map_err(|error| Error::invalid(format!("{address} cannot be asked: {error}")))?
        .timeout(TIMEOUT)
        .header("accept", "application/json")
        .map_err(|error| Error::Internal(error.to_string()))?;
    let unreachable =
        |detail: String| Error::Unreachable { provider: "your MusicBrainz server".into(), detail };
    let mut response = client.execute(request).await.map_err(|error| unreachable(error.to_string()))?;
    let status = response.status();
    if status.as_u16() == 404 {
        return Ok(None);
    }
    if !status.is_success() {
        return Err(unreachable(format!("it answered {status}")));
    }
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await.map_err(|error| unreachable(error.to_string()))? {
        if body.len() + chunk.len() > LARGEST_BODY {
            return Err(unreachable("its answer is too large".into()));
        }
        body.extend_from_slice(&chunk);
    }
    // Another program at the address can answer anything with status 200.
    if serde_json::from_slice::<serde::de::IgnoredAny>(&body).is_err() {
        return Err(unreachable("its answer is not JSON; is this the address of the server?".into()));
    }
    Ok(Some(String::from_utf8_lossy(&body).into_owned()))
}

fn address(settings: &MusicBrainzCopy) -> &str {
    settings.server.trim().trim_end_matches('/')
}

pub(super) async fn answer(copies: &Copies, settings: &MusicBrainzCopy, key: &str) -> Answer {
    let server = address(settings);
    let Some(rest) = key.strip_prefix(API) else { return Answer::Pass };
    if server.is_empty() {
        return Answer::Pass;
    }
    let only = settings.mode == CopyMode::LocalOnly;
    match ask(copies, server, rest).await {
        Ok(Some(body)) => Answer::Body { body, fetched_at: Utc::now(), current: true },
        Ok(None) if only => Answer::Missing(format!("{rest} is not on your MusicBrainz server")),
        Ok(None) => Answer::Pass,
        Err(error) if only => Answer::Failed(error),
        Err(error) => {
            tracing::debug!(%error, "the MusicBrainz server could not answer; musicbrainz.org is asked");
            Answer::Pass
        }
    }
}

/// Sees whether the server answers, and says what is wrong with it when it does not.
pub(super) async fn check(copies: &Copies, settings: &MusicBrainzCopy) -> Option<String> {
    let server = address(settings);
    if server.is_empty() {
        return None;
    }
    match ask(copies, server, ALWAYS_THERE).await {
        Ok(Some(_)) => None,
        Ok(None) => {
            let failure = "nothing at this address answers like a MusicBrainz server".to_string();
            copies.server_answered(server, Some(failure.clone()));
            Some(failure)
        }
        Err(error) => Some(error.to_string()),
    }
}
