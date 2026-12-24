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

pub(super) async fn answer(copies: &Copies, settings: &MusicBrainzCopy, key: &str) -> Answer {
    let server = settings.server.trim().trim_end_matches('/');
    let Some(rest) = key.strip_prefix(API) else { return Answer::Pass };
    if server.is_empty() {
        return Answer::Pass;
    }
    let only = settings.mode == CopyMode::LocalOnly;
    let fail = |error: Error| {
        if only {
            Answer::Failed(error)
        } else {
            tracing::debug!(%error, "the MusicBrainz server could not answer; musicbrainz.org is asked");
            Answer::Pass
        }
    };
    let client = match copies.server_client(server) {
        Ok(client) => client,
        Err(error) => return fail(error),
    };
    let address = format!("{server}/ws/2{rest}");
    let request = match Request::get(&address) {
        Ok(request) => request.timeout(TIMEOUT),
        Err(error) => return fail(Error::invalid(format!("{address} cannot be asked: {error}"))),
    };
    let request = match request.header("accept", "application/json") {
        Ok(request) => request,
        Err(error) => return fail(Error::Internal(error.to_string())),
    };
    let unreachable =
        |detail: String| Error::Unreachable { provider: "your MusicBrainz server".into(), detail };
    let mut response = match client.execute(request).await {
        Ok(response) => response,
        Err(error) => return fail(unreachable(error.to_string())),
    };
    let status = response.status();
    if status.as_u16() == 404 {
        return if only {
            Answer::Missing(format!("{rest} is not on your MusicBrainz server"))
        } else {
            Answer::Pass
        };
    }
    if !status.is_success() {
        return fail(unreachable(format!("it answered {status}")));
    }
    let mut body = Vec::new();
    loop {
        match response.chunk().await {
            Ok(Some(chunk)) => {
                if body.len() + chunk.len() > LARGEST_BODY {
                    return fail(unreachable("its answer is too large".into()));
                }
                body.extend_from_slice(&chunk);
            }
            Ok(None) => break,
            Err(error) => return fail(unreachable(error.to_string())),
        }
    }
    Answer::Body { body: String::from_utf8_lossy(&body).into_owned(), fetched_at: Utc::now(), current: true }
}
