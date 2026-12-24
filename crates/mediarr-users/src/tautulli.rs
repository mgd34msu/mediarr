//! Tautulli: the watch history of the users of a Plex server, for their profiles (upstream's
//! Tautulli settings and `GET /user/:id/watch_data`).

use std::collections::HashSet;
use std::time::Duration;

use chrono::{DateTime, TimeZone, Utc};
use mediarr_core::settings::Section;
use mediarr_db::sea_orm::{ColumnTrait, EntityTrait, QueryFilter};
use mediarr_mediaservers::entity::item;
use serde_json::Value;

use crate::error::{Error, Result};
use crate::service::Users;

/// What is shown in place of the API key.
pub const KEY_MASK: &str = "********";
const TIMEOUT: Duration = Duration::from_secs(20);

/// Where Tautulli is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct TautulliSettings {
    /// Empty when Tautulli is not set up.
    pub hostname: String,
    pub port: u16,
    pub use_ssl: bool,
    /// The path Tautulli is served under, such as `/tautulli`.
    pub url_base: String,
    /// Shown as a mask; sending the mask back keeps the stored key.
    pub api_key: String,
    /// The address users open Tautulli at, for links to it.
    pub external_url: String,
}

impl Default for TautulliSettings {
    fn default() -> Self {
        Self {
            hostname: String::new(),
            port: 8181,
            use_ssl: false,
            url_base: String::new(),
            api_key: String::new(),
            external_url: String::new(),
        }
    }
}

impl Section for TautulliSettings {
    const KEY: &'static str = "tautulli";

    fn validate(&self) -> std::result::Result<(), String> {
        let host = self.hostname.trim();
        if host.len() > 253 || host.contains(['/', ' ', '?', '#', '@']) {
            return Err("the host is a name or an address, without a scheme or a path".into());
        }
        if !self.url_base.is_empty()
            && (!self.url_base.starts_with('/') || self.url_base.contains(['?', '#', ' ']))
        {
            return Err("the URL base starts with a slash, such as /tautulli".into());
        }
        if self.api_key.len() > 200 {
            return Err("the API key is at most 200 characters".into());
        }
        let external = self.external_url.trim();
        if !external.is_empty() && !(external.starts_with("http://") || external.starts_with("https://")) {
            return Err("the external address is an http or https address".into());
        }
        if !host.is_empty() && self.port == 0 {
            return Err("give the port Tautulli listens on".into());
        }
        Ok(())
    }
}

impl TautulliSettings {
    pub fn configured(&self) -> bool {
        !self.hostname.trim().is_empty() && self.port != 0 && !self.api_key.is_empty()
    }

    fn base_url(&self) -> String {
        format!(
            "{}://{}:{}{}",
            if self.use_ssl { "https" } else { "http" },
            self.hostname.trim(),
            self.port,
            self.url_base.trim_end_matches('/')
        )
    }

    /// The settings as shown: the key masked.
    pub fn masked(mut self) -> Self {
        if !self.api_key.is_empty() {
            self.api_key = KEY_MASK.into();
        }
        self
    }
}

/// What Tautulli knows of a user's watching.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserWatchData {
    /// Everything played, all time.
    pub play_count: i64,
    /// The last titles watched, newest first, at most 20.
    pub recently_watched: Vec<UserWatchedTitle>,
}

/// A film or series a user watched.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UserWatchedTitle {
    /// `movie` or `series`.
    pub media_type: String,
    pub title: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    /// The ids of the title, when the media server's library knows it.
    #[schema(required = true)]
    pub tmdb_id: Option<String>,
    #[schema(required = true)]
    pub tvdb_id: Option<String>,
    #[schema(required = true)]
    pub watched_at: Option<DateTime<Utc>>,
}

/// What Tautulli said it is.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TautulliTest {
    pub version: String,
}

struct Client {
    http: mediarr_http::HttpClient,
    base: String,
    key: String,
}

impl Client {
    async fn call(&self, cmd: &str, params: &[(&str, String)]) -> Result<Value> {
        let mut query: Vec<(&str, String)> = vec![("apikey", self.key.clone()), ("cmd", cmd.to_string())];
        query.extend(params.iter().cloned());
        let request = mediarr_http::Request::get(&format!("{}/api/v2", self.base))
            .map_err(|e| Error::invalid(format!("Tautulli's address is not valid: {e}")))?
            .query(&query)
            .timeout(TIMEOUT);
        let response = self
            .http
            .execute(request)
            .await
            .map_err(|e| Error::Unavailable(format!("Tautulli could not be reached: {}", said(e))))?;
        let status = response.status();
        if !status.is_success() {
            return Err(Error::Unavailable(format!("Tautulli answered {status}")));
        }
        let found: Value = response.json().await.map_err(|e| {
            Error::Unavailable(format!(
                "Tautulli answered with something that could not be read: {}",
                said(e)
            ))
        })?;
        let answer = &found["response"];
        if answer["result"].as_str() != Some("success") {
            let message = answer["message"].as_str().unwrap_or("the call failed");
            return Err(Error::Unavailable(format!("Tautulli: {message}")));
        }
        Ok(answer["data"].clone())
    }
}

/// What went wrong, without the address that was asked: it carries the API key, and users see
/// this answer on their own profile.
fn said(error: mediarr_http::Error) -> String {
    match error {
        mediarr_http::Error::Transport(inner) => inner.without_url().to_string(),
        other => other.to_string(),
    }
}

fn number(value: &Value) -> Option<i64> {
    value.as_i64().or_else(|| value.as_str().and_then(|s| s.parse().ok()))
}

impl Users {
    pub fn tautulli_settings(&self) -> TautulliSettings {
        self.core().settings().get::<TautulliSettings>()
    }

    /// Saves where Tautulli is, after asking it for its version. The mask keeps the stored key.
    pub async fn save_tautulli(&self, mut input: TautulliSettings) -> Result<TautulliSettings> {
        if input.api_key == KEY_MASK {
            input.api_key = self.tautulli_settings().api_key;
        }
        input.validate().map_err(Error::invalid)?;
        if input.configured() {
            self.tautulli_info(&input).await?;
        }
        self.core().settings().set(&input).await?;
        Ok(input.masked())
    }

    /// Asks Tautulli for its version.
    pub async fn tautulli_info(&self, settings: &TautulliSettings) -> Result<TautulliTest> {
        let data = self.tautulli_client(settings)?.call("get_tautulli_info", &[]).await?;
        Ok(TautulliTest { version: data["tautulli_version"].as_str().unwrap_or_default().to_string() })
    }

    fn tautulli_client(&self, settings: &TautulliSettings) -> Result<Client> {
        if !settings.configured() {
            return Err(Error::invalid("Tautulli is not set up: give its address and API key"));
        }
        let base = settings.base_url();
        let http = self
            .core()
            .http()
            .for_service("Tautulli", &base, mediarr_http::allowlist::services::tautulli())
            .map_err(|e| Error::invalid(format!("Tautulli's address is not valid: {e}")))?;
        Ok(Client { http, base, key: settings.api_key.clone() })
    }

    /// What a user watched, from Tautulli, by their Plex account.
    pub async fn watch_data(&self, user_id: i64) -> Result<UserWatchData> {
        let settings = self.tautulli_settings();
        let client = self.tautulli_client(&settings)?;
        let row = self.user_row(user_id).await?;
        let Some(plex_id) = row.plex_id.clone() else {
            return Err(Error::invalid(format!("{} has no Plex account linked", row.username)));
        };
        let stats = client
            .call(
                "get_user_watch_time_stats",
                &[("user_id", plex_id.clone()), ("query_days", "0".into()), ("grouping", "1".into())],
            )
            .await?;
        let play_count =
            stats.as_array().and_then(|a| a.first()).and_then(|s| number(&s["total_plays"])).unwrap_or(0);

        // The newest twenty different titles: a series counts once however many episodes.
        let mut seen = HashSet::new();
        let mut records = Vec::new();
        let take = 100;
        let mut start = 0;
        while records.len() < 20 && start < 2000 {
            let page = client
                .call(
                    "get_history",
                    &[
                        ("grouping", "1".into()),
                        ("order_column", "date".into()),
                        ("order_dir", "desc".into()),
                        ("user_id", plex_id.clone()),
                        ("media_type", "movie,episode".into()),
                        ("length", take.to_string()),
                        ("start", start.to_string()),
                    ],
                )
                .await?;
            let rows = page["data"].as_array().cloned().unwrap_or_default();
            if rows.is_empty() {
                break;
            }
            for record in rows {
                let episode = record["media_type"].as_str() == Some("episode");
                let key = if episode {
                    number(&record["grandparent_rating_key"])
                } else {
                    number(&record["rating_key"])
                };
                let Some(key) = key else { continue };
                if seen.insert((episode, key)) && records.len() < 20 {
                    records.push((episode, key, record));
                }
            }
            start += take;
        }

        let keys: Vec<String> = records.iter().map(|(_, key, _)| key.to_string()).collect();
        let items =
            item::Entity::find().filter(item::Column::ExternalId.is_in(keys)).all(self.conn()).await?;
        let recently_watched = records
            .into_iter()
            .map(|(episode, key, record)| {
                let known = items.iter().find(|i| i.external_id == key.to_string());
                let title = known.map(|i| i.title.clone()).unwrap_or_else(|| {
                    let field = if episode { "grandparent_title" } else { "title" };
                    record[field].as_str().unwrap_or_default().to_string()
                });
                UserWatchedTitle {
                    media_type: if episode { "series" } else { "movie" }.into(),
                    title,
                    year: known
                        .and_then(|i| i.year)
                        .or_else(|| number(&record["year"]).and_then(|y| i32::try_from(y).ok())),
                    tmdb_id: known.and_then(|i| i.tmdb_id.clone()),
                    tvdb_id: known.and_then(|i| i.tvdb_id.clone()),
                    watched_at: number(&record["date"]).and_then(|t| Utc.timestamp_opt(t, 0).single()),
                }
            })
            .collect();
        Ok(UserWatchData { play_count, recently_watched })
    }
}
