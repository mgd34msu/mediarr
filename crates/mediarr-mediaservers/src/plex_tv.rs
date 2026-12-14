//! plex.tv: the Plex account services. Signing in with a PIN, the account behind a token, the
//! servers an account can reach, the owner's friends for importing users, and an account's
//! watchlist from Plex's discover service.
//!
//! Both hosts are reached through the outbound gate, each as a service under plex.tv's read
//! allowlist: in safe mode nothing but the sign-in and the reads listed there is sent.

use mediarr_http::HttpClient;
use serde_json::Value;

use crate::client::{Http, each, int, request_error, text};
use crate::error::{Error, Result};
use crate::model::{MediaServerAccount, PlexConnection, PlexDevice};

const PLEX_TV: &str = "https://plex.tv";
const DISCOVER: &str = "https://discover.provider.plex.tv";
const PRODUCT: &str = "Mediarr";
/// Watchlist entries asked for in one page.
const PAGE: usize = 100;

/// A PIN made for signing in: the code the account confirms, and the id to ask about it with.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlexPin {
    pub id: i64,
    pub code: String,
    /// Where the person confirms the PIN with their Plex account.
    pub auth_url: String,
}

/// An entry of a Plex watchlist, with the ids it carries.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PlexWatchlistEntry {
    pub rating_key: String,
    pub title: String,
    /// `movie` or `show`.
    pub kind: String,
    #[schema(required = true)]
    pub year: Option<i32>,
    #[schema(required = true)]
    pub tmdb_id: Option<String>,
    #[schema(required = true)]
    pub tvdb_id: Option<String>,
}

/// The plex.tv services, as this installation (with its client identifier) uses them.
#[derive(Debug, Clone)]
pub struct PlexTv {
    tv: Http,
    discover: Http,
    client_id: String,
}

impl PlexTv {
    pub fn new(http: &HttpClient, client_id: &str) -> Result<Self> {
        Ok(Self {
            tv: Http::open(
                "plex.tv",
                "plex.tv",
                PLEX_TV,
                mediarr_http::allowlist::services::plex_tv(),
                http,
            )?,
            discover: Http::open(
                "Plex discover",
                "plex.tv discover",
                DISCOVER,
                mediarr_http::allowlist::services::plex_tv(),
                http,
            )?,
            client_id: client_id.to_string(),
        })
    }

    fn request(
        &self,
        on: &Http,
        method: &str,
        path: &str,
        token: Option<&str>,
    ) -> Result<mediarr_http::Request> {
        let mut request = on
            .request(method, path)?
            .header("Accept", "application/json")
            .and_then(|r| r.header("X-Plex-Product", PRODUCT))
            .and_then(|r| r.header("X-Plex-Version", env!("CARGO_PKG_VERSION")))
            .and_then(|r| r.header("X-Plex-Client-Identifier", &self.client_id))
            .map_err(request_error)?;
        if let Some(token) = token {
            request = request.header("X-Plex-Token", token).map_err(request_error)?;
        }
        Ok(request)
    }

    async fn get(&self, on: &Http, path: &str, token: &str) -> Result<Value> {
        let response = on.read(self.request(on, "GET", path, Some(token))?).await?;
        on.json(response).await
    }

    /// Makes a PIN for signing in.
    pub async fn create_pin(&self) -> Result<PlexPin> {
        let request = self.request(&self.tv, "POST", "/api/v2/pins", None)?.query(&[("strong", "true")]);
        let response = self.tv.sign_in(request).await?;
        let found = self.tv.json(response).await?;
        let id = int(&found, "id").ok_or_else(|| Error::server("plex.tv", "the PIN has no id"))?;
        let code = text(&found, "code").ok_or_else(|| Error::server("plex.tv", "the PIN has no code"))?;
        let params = url::form_urlencoded::Serializer::new(String::new())
            .append_pair("clientID", &self.client_id)
            .append_pair("code", &code)
            .append_pair("context[device][product]", PRODUCT)
            .append_pair("context[device][version]", env!("CARGO_PKG_VERSION"))
            .append_pair("context[device][deviceName]", PRODUCT)
            .finish();
        Ok(PlexPin { id, code, auth_url: format!("https://app.plex.tv/auth/#!?{params}") })
    }

    /// The token of a PIN, once the account confirmed it; nothing while it waits.
    pub async fn check_pin(&self, id: i64) -> Result<Option<String>> {
        let request = self.request(&self.tv, "GET", &format!("/api/v2/pins/{id}"), None)?;
        let response = self.tv.read(request).await?;
        let found = self.tv.json(response).await?;
        Ok(text(&found, "authToken"))
    }

    /// Keeps a token alive: plex.tv answers a ping with a pong while the token is good, and a
    /// token that is used does not lapse (upstream's Plex Refresh Token job).
    pub async fn ping(&self, token: &str) -> Result<()> {
        let found = self.get(&self.tv, "/api/v2/ping", token).await?;
        if found.get("pong").and_then(Value::as_bool) == Some(true) {
            Ok(())
        } else {
            Err(Error::server("plex.tv", "the token was not answered with a pong"))
        }
    }

    /// The addresses the account's webhooks call (a Plex Pass feature).
    pub async fn webhooks(&self, token: &str) -> Result<Vec<String>> {
        let found = self.get(&self.tv, "/api/v2/user/webhooks", token).await?;
        Ok(found
            .as_array()
            .map(|list| {
                list.iter()
                    .filter_map(|hook| text(hook, "url").or_else(|| hook.as_str().map(str::to_string)))
                    .collect()
            })
            .unwrap_or_default())
    }

    /// Makes `urls` the account's webhooks, in place of those it had.
    pub async fn set_webhooks(&self, token: &str, urls: &[String]) -> Result<Vec<String>> {
        let pairs: Vec<(&str, &str)> = if urls.is_empty() {
            vec![("urls", "")]
        } else {
            urls.iter().map(|u| ("urls[]", u.as_str())).collect()
        };
        let request = self
            .request(&self.tv, "POST", "/api/v2/user/webhooks", Some(token))?
            .form(&pairs)
            .map_err(request_error)?;
        self.tv.change("changing the webhooks of the Plex account", request).await?;
        self.webhooks(token).await
    }

    /// The account a token belongs to.
    pub async fn account(&self, token: &str) -> Result<MediaServerAccount> {
        let found = self.get(&self.tv, "/api/v2/user", token).await.map_err(|error| match error {
            Error::Authentication { server, .. } => {
                Error::Authentication { server, message: "the Plex token is not valid".into() }
            }
            other => other,
        })?;
        Ok(MediaServerAccount {
            external_id: text(&found, "id")
                .ok_or_else(|| Error::server("plex.tv", "the account has no id"))?,
            name: text(&found, "username").or_else(|| text(&found, "title")).unwrap_or_default(),
            email: text(&found, "email"),
            avatar: text(&found, "thumb"),
            is_admin: false,
        })
    }

    /// The Plex Media Servers the account behind `token` can reach.
    pub async fn servers(&self, token: &str) -> Result<Vec<PlexDevice>> {
        let request = self
            .request(&self.tv, "GET", "/api/v2/resources", Some(token))?
            .query(&[("includeHttps", "1"), ("includeRelay", "1")]);
        let response = self.tv.read(request).await?;
        let found = self.tv.json(response).await?;
        Ok(found
            .as_array()
            .into_iter()
            .flatten()
            .filter(|resource| {
                text(resource, "provides").is_some_and(|p| p.split(',').any(|p| p == "server"))
            })
            .filter_map(|resource| {
                Some(PlexDevice {
                    name: text(resource, "name").unwrap_or_default(),
                    client_identifier: text(resource, "clientIdentifier")?,
                    owned: resource["owned"].as_bool().unwrap_or(false),
                    version: text(resource, "productVersion"),
                    connections: each(resource, "connections")
                        .filter_map(|c| {
                            Some(PlexConnection {
                                protocol: text(c, "protocol").unwrap_or_else(|| "http".into()),
                                address: text(c, "address")?,
                                port: int(c, "port").and_then(|p| u16::try_from(p).ok())?,
                                uri: text(c, "uri").unwrap_or_default(),
                                local: c["local"].as_bool().unwrap_or(false),
                                relay: c["relay"].as_bool().unwrap_or(false),
                            })
                        })
                        .collect(),
                })
            })
            .collect())
    }

    /// Whether the account behind `token` can reach the server with `machine_id`.
    pub async fn has_server(&self, token: &str, machine_id: &str) -> Result<bool> {
        Ok(self.servers(token).await?.iter().any(|server| server.client_identifier == machine_id))
    }

    /// The accounts the owner behind `token` shares with: their friends and home users.
    pub async fn friends(&self, token: &str) -> Result<Vec<MediaServerAccount>> {
        let account = |entry: &Value| -> Option<MediaServerAccount> {
            Some(MediaServerAccount {
                external_id: text(entry, "id")?,
                name: text(entry, "username").or_else(|| text(entry, "title")).unwrap_or_default(),
                email: text(entry, "email"),
                avatar: text(entry, "thumb"),
                is_admin: false,
            })
        };
        let friends = self.get(&self.tv, "/api/v2/friends", token).await?;
        let mut out: Vec<MediaServerAccount> =
            friends.as_array().into_iter().flatten().filter_map(account).collect();
        match self.get(&self.tv, "/api/v2/home/users", token).await {
            Ok(home) => {
                let users = home.get("users").cloned().unwrap_or(home);
                for user in users.as_array().into_iter().flatten().filter_map(account) {
                    if out.iter().all(|known| known.external_id != user.external_id) {
                        out.push(user);
                    }
                }
            }
            // An account without a Plex Home has no home users.
            Err(Error::NotFound(_)) => {}
            Err(other) => return Err(other),
        }
        Ok(out)
    }

    /// Everything on the watchlist of the account behind `token`, with the ids of each entry.
    pub async fn watchlist(&self, token: &str) -> Result<Vec<PlexWatchlistEntry>> {
        let mut keys: Vec<String> = Vec::new();
        let mut start = 0usize;
        loop {
            let query =
                [("X-Plex-Container-Start", start.to_string()), ("X-Plex-Container-Size", PAGE.to_string())];
            let request = self
                .request(&self.discover, "GET", "/library/sections/watchlist/all", Some(token))?
                .query(&query);
            let response = self.discover.read(request).await?;
            let found = self.discover.json(response).await?;
            let (page, total) = watchlist_page(&found);
            let got = page.len();
            keys.extend(page);
            start += got;
            if got < PAGE || total.is_some_and(|total| start >= total) {
                break;
            }
        }
        let mut out = Vec::new();
        for rating_key in keys {
            let path = format!("/library/metadata/{rating_key}");
            let detail = match self.get(&self.discover, &path, token).await {
                Ok(detail) => detail,
                // Taken off Plex's catalogue since it was put on the list.
                Err(Error::NotFound(_)) => continue,
                Err(other) => return Err(other),
            };
            if let Some(entry) = watchlist_entry(rating_key, &detail) {
                out.push(entry);
            }
        }
        Ok(out)
    }
}

/// The rating keys of one page of a watchlist, and how many entries it has in all.
fn watchlist_page(found: &Value) -> (Vec<String>, Option<usize>) {
    let container = &found["MediaContainer"];
    let keys = each(container, "Metadata").filter_map(|entry| text(entry, "ratingKey")).collect();
    let total = int(container, "totalSize").and_then(|t| usize::try_from(t).ok());
    (keys, total)
}

/// A watchlist entry from the details of its title.
fn watchlist_entry(rating_key: String, detail: &Value) -> Option<PlexWatchlistEntry> {
    let metadata = each(&detail["MediaContainer"], "Metadata").next()?;
    let mut found = PlexWatchlistEntry {
        rating_key,
        title: text(metadata, "title").unwrap_or_default(),
        kind: text(metadata, "type").unwrap_or_default(),
        year: int(metadata, "year").and_then(|y| i32::try_from(y).ok()),
        tmdb_id: None,
        tvdb_id: None,
    };
    for guid in each(metadata, "Guid").filter_map(|g| text(g, "id")) {
        match crate::client::guid_id(&guid) {
            Some(("tmdb", id)) => found.tmdb_id = Some(id),
            Some(("tvdb", id)) => found.tvdb_id = Some(id),
            _ => {}
        }
    }
    Some(found)
}
