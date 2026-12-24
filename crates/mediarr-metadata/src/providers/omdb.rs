//! OMDb: the IMDb rating, the Rotten Tomatoes critics' score and the Metascore of a film or a
//! series, by its IMDb id, with the user's own key.
//!
//! Read from `www.omdbapi.com`. OMDb's free keys allow 1000 requests a day; the answers are
//! cached as every provider's are. The key goes in the `apikey` parameter. The request
//! platform shows the ratings on the page of a title ([`crate::Gateway::external_ratings`]).

use std::time::Duration;

use mediarr_http::StatusCode;
use serde_json::Value;

use super::text;
use crate::cache::Class;
use crate::error::{Error, Result};
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::needs::Kind;
use crate::provider::{Credential, Host, Info, Provider, Refusal};

pub(crate) const API: &str = "https://www.omdbapi.com/";
pub(crate) const ID: &str = "omdb";

/// How long OMDb is left alone once the requests of the day are used up. It does not say when
/// it counts afresh, so it is tried now and then.
const USED_UP_REST: Duration = Duration::from_secs(3600);

static INFO: Info = Info {
    id: ID,
    name: "OMDb",
    website: "https://www.omdbapi.com",
    kinds: &[Kind::Movie, Kind::Series],
    hosts: &[Host::api("www.omdbapi.com", "")],
    credentials: &[Credential { name: "apiKey", label: "API key", required: true }],
    limit: Limit::new(1, Duration::from_secs(1), "kept low: free OMDb keys allow 1000 requests a day"),
    asks_for_contact: false,
};

#[derive(Debug, Clone, Copy, Default)]
pub struct Omdb;

/// One rating of an outside site, with where it is shown.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExternalRating {
    /// `imdb`, `rottenTomatoes` or `metacritic`.
    pub source: String,
    /// As the site writes it: `8.8/10`, `87%`, `74/100`.
    pub value: String,
    /// From 0 to 100, for comparing.
    #[schema(required = true)]
    pub score: Option<u32>,
    #[schema(required = true)]
    pub votes: Option<i64>,
    /// The page of the title on the site.
    #[schema(required = true)]
    pub url: Option<String>,
}

/// The ratings of a title on the sites OMDb reports.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ExternalRatings {
    pub imdb_id: String,
    pub ratings: Vec<ExternalRating>,
}

fn score_of(value: &str) -> Option<u32> {
    let value = value.trim();
    if let Some(percent) = value.strip_suffix('%') {
        return percent.trim().parse::<f64>().ok().map(|p| p.round() as u32);
    }
    let (got, out_of) = value.split_once('/')?;
    let got: f64 = got.trim().parse().ok()?;
    let out_of: f64 = out_of.trim().parse().ok()?;
    (out_of > 0.0).then(|| (got / out_of * 100.0).round() as u32)
}

/// The ratings in an answer of OMDb.
pub(crate) fn ratings(imdb_id: &str, found: &Value) -> Result<ExternalRatings> {
    if text(found, "Response").as_deref() != Some("True") {
        let message = text(found, "Error").unwrap_or_else(|| "OMDb does not know the title".into());
        return Err(Error::NotFound(message));
    }
    let mut out = ExternalRatings { imdb_id: imdb_id.to_string(), ratings: Vec::new() };
    let votes = text(found, "imdbVotes").and_then(|v| v.replace(',', "").parse::<i64>().ok());
    for rating in found["Ratings"].as_array().into_iter().flatten() {
        let (Some(source), Some(value)) = (text(rating, "Source"), text(rating, "Value")) else { continue };
        let (id, url, votes) = match source.as_str() {
            "Internet Movie Database" => {
                ("imdb", Some(format!("https://www.imdb.com/title/{imdb_id}/")), votes)
            }
            "Rotten Tomatoes" => ("rottenTomatoes", None, None),
            "Metacritic" => ("metacritic", None, None),
            _ => continue,
        };
        out.ratings.push(ExternalRating {
            source: id.to_string(),
            score: score_of(&value),
            value,
            votes,
            url,
        });
    }
    Ok(out)
}

#[async_trait::async_trait]
impl Provider for Omdb {
    fn info(&self) -> &Info {
        &INFO
    }

    async fn sign(&self, session: &Session, ask: Ask) -> Result<Ask> {
        Ok(ask.secret_query("apikey", &session.key("apiKey")?))
    }

    /// A key that has had its requests of the day is answered like one OMDb does not know, but
    /// for the message.
    fn refusal(&self, status: StatusCode, body: &str) -> Option<Refusal> {
        (status.is_client_error() && body.to_ascii_lowercase().contains("limit reached"))
            .then_some(Refusal::UsedUp(USED_UP_REST))
    }

    async fn test(&self, session: &Session) -> Result<String> {
        // The Shawshank Redemption, which OMDb has had from its start.
        let ask = Ask::at(API)?.query("i", "tt0111161");
        let found = session.json(Class::Search, ask).await?;
        match text(&found, "Response").as_deref() {
            Some("True") => Ok("OMDb accepted the key".to_string()),
            _ => Err(Error::invalid(text(&found, "Error").unwrap_or_else(|| "OMDb refused the key".into()))),
        }
    }
}
