//! AcoustID: which MusicBrainz recordings an audio fingerprint is, with the user's own
//! application key.
//!
//! Read from `api.acoustid.org/v2`. AcoustID publishes a limit of three requests a second.
//! The application's key goes in the `client` parameter. From 2027 a lookup also needs the key
//! of an AcoustID account, the user key, which goes in the `Acoustid-User-Key` header. Music
//! uses AcoustID through [`crate::Gateway::acoustid`] when files cannot be told apart by their
//! tags. A fingerprint is some thousand characters long, so a lookup is posted, packed, as
//! AcoustID asks for.

use std::time::Duration;

use mediarr_http::StatusCode;
use serde_json::Value;

use super::{each, float, int, text};
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::needs::Kind;
use crate::provider::{Credential, Host, Info, Provider, Refusal};

pub(crate) const API: &str = "https://api.acoustid.org/v2";
pub(crate) const ID: &str = "acoustid";

static INFO: Info = Info {
    id: ID,
    name: "AcoustID",
    website: "https://acoustid.org",
    kinds: &[Kind::Music],
    hosts: &[Host::api("api.acoustid.org", "/v2").with_login("/v2/lookup")],
    credentials: &[
        Credential { name: "apiKey", label: "Application API key", required: true },
        // Lookups without it are answered until the end of 2026, so AcoustID stays usable.
        Credential {
            name: "userKey",
            label: "Your user API key from acoustid.org/api-key, needed from 2027",
            required: false,
        },
    ],
    limit: Limit::new(3, Duration::from_secs(1), "published by AcoustID: three requests a second"),
    asks_for_contact: false,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct AcoustId;

/// One recording a fingerprint matched, with how sure AcoustID is.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AcoustIdMatch {
    /// MusicBrainz id of the recording.
    pub recording: String,
    /// From 0 to 1.
    pub score: f64,
}

/// The question which recordings a fingerprint is.
pub(crate) fn lookup_ask(fingerprint: &str, duration: u32) -> Result<Ask> {
    Ok(Ask::get(API, &["lookup"])?
        .form("format", "json")
        .form("meta", "recordingids")
        .form("duration", &duration.to_string())
        .form("fingerprint", fingerprint))
}

/// The recordings in an answer of `lookup`.
pub(crate) fn matches(found: &Value) -> Result<Vec<AcoustIdMatch>> {
    if text(found, "status").as_deref() != Some("ok") {
        let message = found["error"]["message"].as_str().unwrap_or("AcoustID refused the lookup");
        return Err(Error::invalid(message.to_string()));
    }
    let mut out = Vec::new();
    for result in each(found, "results") {
        let score = float(result, "score").unwrap_or(0.0);
        for recording in each(result, "recordings") {
            if let Some(id) = text(recording, "id") {
                out.push(AcoustIdMatch { recording: id.to_ascii_lowercase(), score });
            }
        }
    }
    Ok(out)
}

#[async_trait::async_trait]
impl Provider for AcoustId {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn sign(&self, session: &Session, ask: Ask) -> Result<Ask> {
        let ask = ask.secret_query("client", &session.key("apiKey")?);
        Ok(match session.credential("userKey") {
            Some(user) => ask.secret_header("acoustid-user-key", &user),
            None => ask,
        })
    }

    /// AcoustID answers 400 for whatever is wrong with a request and says what in the body.
    fn refusal(&self, status: StatusCode, body: &str) -> Option<Refusal> {
        if status != StatusCode::BAD_REQUEST {
            return None;
        }
        let answer: Value = serde_json::from_str(body).ok()?;
        let error = &answer["error"];
        Some(match int(error, "code")? {
            // Invalid API key, invalid user API key.
            4 | 6 => Refusal::Key,
            21 => Refusal::Incomplete(
                "a user key is needed: enter the one shown at https://acoustid.org/api-key in the metadata \
                 settings"
                    .into(),
            ),
            code => Refusal::Question(
                text(error, "message").unwrap_or_else(|| format!("it refused with its code {code}")),
            ),
        })
    }

    async fn test(&self, session: &Session) -> Result<String> {
        // A lookup by a track id of AcoustID's own examples. Unlike its other calls, a lookup
        // needs the application's key.
        let ask = Ask::get(API, &["lookup"])?
            .query("trackid", "9ff43b6a-4f16-427c-93c2-92307ca505e0")
            .query("format", "json");
        let found = session.json(Class::Search, ask).await?;
        match text(&found, "status").as_deref() {
            Some("ok") => Ok("AcoustID accepted the key".to_string()),
            _ => Err(Error::invalid(
                found["error"]["message"].as_str().unwrap_or("AcoustID refused the key").to_string(),
            )),
        }
    }
}
