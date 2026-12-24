//! NZBVortex, through its API (`/api/...`, always over HTTPS).
//!
//! Behaviour follows upstream `Download/Clients/NzbVortex`: a group per media type, a
//! priority for recent and for older releases, sign-in by a nonce answered with a hash of the
//! API key, the list of downloads with finished ones, and cancelling with or without the
//! files.

use std::sync::Arc;

use base64::Engine;
use mediarr_http::ReadAllowlist;
use mediarr_http::Request;
use serde::Deserialize;
use serde_json::Value;
use sha2::{Digest, Sha256};
use tokio::sync::Mutex;

use super::folder;
use super::nzbget::{int, member, text};
use super::{ClientKind, Context, DownloadClient, priority_for, usual_host};
use crate::connection::{Multipart, base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

const PRIORITIES: [(&str, &str); 3] = [("low", "Low"), ("normal", "Normal"), ("high", "High")];

/// How many finished downloads are listed with the unfinished ones.
const DONE_LIMIT: &str = "30";

// The states NZBVortex reports, by number.
const WAITING: i64 = 0;
const PASSWORD_REQUEST: i64 = 5;
const DONE: i64 = 20;
const UNCOMPRESS_FAILED: i64 = 21;
const CHECK_FAILED_DATA_CORRUPT: i64 = 22;
const BADLY_ENCODED: i64 = 24;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "nzbvortex",
        name: "NZBVortex",
        protocol: Protocol::Usenet,
        description: "A usenet downloader for macOS.",
        info_url: "https://www.nzbvortex.com/",
        fields: settings_fields,
        allowlist,
        service_url,
        host: usual_host,
        build,
    }
}

/// The reads Mediarr sends: the sign-in, the version, the list of downloads, the groups and
/// a download's files. Adding (a POST) and cancelling (`nzb/{id}/cancel...`) are not on it.
fn allowlist() -> ReadAllowlist {
    ReadAllowlist::builder("nzbvortex")
        .get("auth", r"/api/auth/(nonce|login)")
        .get("app", r"/api/app/(appversion|apilevel)")
        .get("nzb", r"/api/nzb")
        .get("group", r"/api/group")
        .get("file", r"/api/file/[0-9]+")
        .build()
}

/// NZBVortex is reached over HTTPS only.
fn service_url(settings: &Value) -> Option<String> {
    let host = settings.get("host")?.as_str()?;
    let port = u16::try_from(settings.get("port")?.as_i64()?).ok()?;
    let base = settings.get("urlBase").and_then(Value::as_str).unwrap_or("");
    Some(base_url(true, host, port, base))
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    let mut group = fields::category(
        scopes,
        "A group of its own keeps Mediarr's downloads apart. Create it in NZBVortex first.",
    );
    group.label = "Group".into();
    vec![
        fields::host(),
        fields::port(4321),
        fields::url_base(
            "Adds a prefix to the NZBVortex address, such as https://[host]:[port]/[urlBase]/api.",
            "",
        ),
        fields::api_key("NZBVortex's API key, from its settings."),
        group,
        fields::recent_priority(scopes, &PRIORITIES, "normal"),
        fields::older_priority(scopes, &PRIORITIES, "normal"),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    url_base: String,
    api_key: String,
    category: PerMedia<String>,
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    if settings.api_key.trim().is_empty() {
        return Err(Error::invalid("NZBVortex needs its API key"));
    }
    let base = format!("{}/api", base_url(true, &settings.host, settings.port, &settings.url_base));
    Ok(Arc::new(NzbVortex { context, settings, base, session: Mutex::new(None) }))
}

struct NzbVortex {
    context: Context,
    settings: Settings,
    base: String,
    /// The session id of the last sign-in.
    session: Mutex<Option<String>>,
}

fn priority_number(name: &str) -> &'static str {
    match name {
        "low" => "-1",
        "high" => "1",
        _ => "0",
    }
}

/// NZBVortex's `result`, without case or underscores: `ok`, `notloggedin`, `unknowncommand`.
fn result_of(answer: &Value) -> String {
    text(member(answer, "result")).replace('_', "").to_ascii_lowercase()
}

/// What a request is, so that it can be built again with a new session.
struct Call<'a> {
    path: String,
    query: Vec<(&'a str, String)>,
    upload: Option<(&'a str, &'a [u8])>,
    change: Option<&'a str>,
}

impl NzbVortex {
    fn request(&self, call: &Call<'_>, session: Option<&str>) -> Result<Request> {
        let url = format!("{}/{}", self.base, call.path);
        let mut request = match call.upload {
            Some(_) => Request::post(&url),
            None => Request::get(&url),
        }
        .map_err(request_error)?;
        let mut query: Vec<(&str, &str)> = call.query.iter().map(|(k, v)| (*k, v.as_str())).collect();
        if let Some(session) = session {
            query.push(("sessionid", session));
        }
        if !query.is_empty() {
            request = request.query(&query);
        }
        if let Some((file_name, bytes)) = call.upload {
            request = Multipart::new().file("name", file_name, "application/x-nzb", bytes).attach(request)?;
        }
        Ok(request)
    }

    async fn send(&self, call: &Call<'_>, session: Option<&str>) -> Result<Value> {
        let request = self.request(call, session)?;
        let connection = &self.context.connection;
        let response = match call.change {
            Some(what) => connection.change(what, request).await?,
            None => connection.read(request).await?,
        };
        connection.json(response).await
    }

    /// Signs in: asks for a nonce and answers it with a hash of the API key.
    async fn login(&self) -> Result<String> {
        let connection = &self.context.connection;
        let nonce_request = Request::get(&format!("{}/auth/nonce", self.base)).map_err(request_error)?;
        let nonce: Value = connection.json(connection.read(nonce_request).await?).await?;
        let nonce = text(member(&nonce, "authNonce"));
        let cnonce = folder::fresh_id(&nonce);
        let digest = Sha256::digest(format!("{nonce}:{cnonce}:{}", self.settings.api_key.trim()).as_bytes());
        let hash = base64::engine::general_purpose::STANDARD.encode(digest);
        let login = Request::get(&format!("{}/auth/login", self.base)).map_err(request_error)?.query(&[
            ("nonce", nonce.as_str()),
            ("cnonce", cnonce.as_str()),
            ("hash", hash.as_str()),
        ]);
        let answer: Value = connection.json(connection.read(login).await?).await?;
        if text(member(&answer, "loginResult")).replace('_', "").eq_ignore_ascii_case("failed") {
            return Err(connection.refused("NZBVortex refused the API key"));
        }
        let session = text(member(&answer, "sessionID"));
        if session.is_empty() {
            return Err(connection.refused("NZBVortex gave no session"));
        }
        Ok(session)
    }

    /// Sends a call that needs a session, signing in when there is none and once more when
    /// the session ran out.
    async fn authed(&self, call: Call<'_>) -> Result<Value> {
        let mut session = self.session.lock().await;
        if session.is_none() {
            *session = Some(self.login().await?);
        }
        let answer = self.send(&call, session.as_deref()).await?;
        if result_of(&answer) != "notloggedin" {
            return self.checked(answer);
        }
        *session = Some(self.login().await?);
        let answer = self.send(&call, session.as_deref()).await?;
        if result_of(&answer) == "notloggedin" {
            *session = None;
            return Err(self.context.connection.refused("NZBVortex does not keep Mediarr signed in"));
        }
        self.checked(answer)
    }

    fn checked(&self, answer: Value) -> Result<Value> {
        match result_of(&answer).as_str() {
            "" | "ok" => Ok(answer),
            other => Err(self.context.connection.error(format!("answered {other}"))),
        }
    }

    /// The downloads of Mediarr's groups. They are asked for one group at a time, or the limit
    /// of finished ones would be used up by what others finish in NZBVortex.
    async fn downloads(&self) -> Result<Vec<Value>> {
        let mut groups = self.settings.category.set_values();
        if groups.is_empty() || self.settings.category.any_blank() {
            groups.push("");
        }
        let mut out: Vec<Value> = Vec::new();
        for group in groups {
            for entry in self.queue(DONE_LIMIT, group).await? {
                if !out.iter().any(|known| member(known, "id") == member(&entry, "id")) {
                    out.push(entry);
                }
            }
        }
        Ok(out)
    }

    /// What NZBVortex has in `group`, or in all with an empty one.
    async fn queue(&self, limit_done: &str, group: &str) -> Result<Vec<Value>> {
        let mut query = vec![("limitDone", limit_done.into())];
        if !group.is_empty() {
            query.push(("groupName", group.into()));
        }
        let call = Call { path: "nzb".into(), query, upload: None, change: None };
        Ok(match member(&self.authed(call).await?, "nzbs") {
            Value::Array(items) => items.clone(),
            _ => Vec::new(),
        })
    }

    async fn groups(&self) -> Result<Vec<String>> {
        let call = Call { path: "group".into(), query: Vec::new(), upload: None, change: None };
        Ok(match member(&self.authed(call).await?, "groups") {
            Value::Array(items) => items.iter().map(|g| text(member(g, "groupName"))).collect(),
            _ => Vec::new(),
        })
    }

    async fn output_path(&self, entry: &Value, item: &mut ClientItem) -> Result<Option<String>> {
        let destination = text(member(entry, "destinationPath"));
        let Some(local) = self.context.local_path(&self.settings.host, &destination) else {
            return Ok(None);
        };
        if paths::file_name(&local) == text(member(entry, "uiTitle")) {
            return Ok(Some(local));
        }
        if int(member(entry, "state")) != DONE {
            return Ok(None);
        }
        let id = int(member(entry, "id"));
        let call = Call { path: format!("file/{id}"), query: Vec::new(), upload: None, change: None };
        let files = match member(&self.authed(call).await?, "files") {
            Value::Array(files) => files.clone(),
            _ => Vec::new(),
        };
        if files.len() > 1 {
            item.status = ItemStatus::Warning;
            item.message = Some(format!(
                "The download holds more than one file and is not in a job folder of its own; it is imported from {local}. Turn on job folders in NZBVortex."
            ));
        }
        Ok(match files.first() {
            Some(file) => Some(paths::join(&local, &text(member(file, "fileName")))),
            None => Some(local),
        })
    }
}

#[async_trait::async_trait]
impl DownloadClient for NzbVortex {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let Payload::Nzb { file_name, bytes } = &request.payload else {
            return Err(Error::Unsupported("NZBVortex downloads from usenet only".into()));
        };
        let priority = priority_number(priority_for(
            &self.settings.recent_priority,
            &self.settings.older_priority,
            request,
        ));
        let mut query = vec![("priority", priority.to_string())];
        let group = self.settings.category.text(request.media_type);
        if !group.trim().is_empty() {
            query.push(("groupname", group.to_string()));
        }
        let call = Call {
            path: "nzb/add".into(),
            query,
            upload: Some((file_name, bytes)),
            change: Some("adding an NZB"),
        };
        let answer = self.authed(call).await?;
        let id = text(member(&answer, "add_uuid"));
        if id.is_empty() {
            return Err(Error::ReleaseRejected("NZBVortex refused the NZB without saying why".into()));
        }
        Ok(id)
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let mut out = Vec::new();
        for entry in self.downloads().await? {
            let group = text(member(&entry, "groupName"));
            if !self.settings.category.takes(&group) {
                continue;
            }
            let uuid = text(member(&entry, "addUUID"));
            let id = if uuid.is_empty() { text(member(&entry, "id")) } else { uuid };
            let mut item = ClientItem::new(id, text(member(&entry, "uiTitle")), ItemStatus::Downloading);
            item.category = Some(group);
            let total = int(member(&entry, "totalDownloadSize"));
            item.total_size = total;
            item.remaining_size = (total - int(member(&entry, "downloadedSize"))).max(0);
            item.can_be_removed = true;
            item.can_move_files = true;
            let state = int(member(&entry, "state"));
            item.status = if matches!(member(&entry, "isPaused"), Value::Bool(true)) {
                ItemStatus::Paused
            } else {
                match state {
                    WAITING => ItemStatus::Queued,
                    DONE => ItemStatus::Completed,
                    UNCOMPRESS_FAILED | CHECK_FAILED_DATA_CORRUPT | BADLY_ENCODED => ItemStatus::Failed,
                    _ => ItemStatus::Downloading,
                }
            };
            item.output_path = self.output_path(&entry, &mut item).await?;
            item.is_encrypted = state == PASSWORD_REQUEST;
            if item.status == ItemStatus::Completed {
                item.remaining_time = Some(0);
            }
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let id = match item.download_id.parse::<i64>() {
            Ok(id) => Some(id),
            Err(_) => self
                .downloads()
                .await?
                .iter()
                .find(|e| text(member(e, "addUUID")) == item.download_id)
                .map(|e| int(member(e, "id"))),
        };
        let Some(id) = id else {
            tracing::warn!(client = %self.context.name(), download = %item.title, "the download is not in NZBVortex to remove");
            return Ok(());
        };
        let action = if delete_data { "cancelDelete" } else { "cancel" };
        let call = Call {
            path: format!("nzb/{id}/{action}"),
            query: Vec::new(),
            upload: None,
            change: Some("removing a download"),
        };
        self.authed(call).await?;
        Ok(())
    }

    async fn status(&self) -> Result<ClientStatus> {
        Ok(ClientStatus { is_localhost: is_localhost(&self.settings.host), ..Default::default() })
    }

    async fn test(&self) -> Vec<TestFailure> {
        let connection = &self.context.connection;
        let mut failures = Vec::new();
        let version = async {
            let request = Request::get(&format!("{}/app/appversion", self.base)).map_err(request_error)?;
            connection.json::<Value>(connection.read(request).await?).await
        };
        if let Err(error) = version.await {
            return vec![
                TestFailure::error(Some("host"), "NZBVortex could not be reached").detail(error.to_string()),
            ];
        }
        let api_level = async {
            let request = Request::get(&format!("{}/app/apilevel", self.base)).map_err(request_error)?;
            connection.json::<Value>(connection.read(request).await?).await
        };
        match api_level.await {
            Ok(answer) => {
                let level = text(member(&answer, "apiLevel"));
                let mut parts = level.split('.').map(|p| p.trim().parse::<u32>().unwrap_or(0));
                let (major, minor) = (parts.next().unwrap_or(0), parts.next().unwrap_or(0));
                if major < 2 || (major == 2 && minor < 3) {
                    failures.push(TestFailure::error(
                        Some("host"),
                        format!("NZBVortex with API level 2.3 or later is needed; this has {level}"),
                    ));
                    return failures;
                }
            }
            Err(error) => {
                failures.push(
                    TestFailure::error(Some("host"), "NZBVortex could not be reached")
                        .detail(error.to_string()),
                );
                return failures;
            }
        }
        if let Err(error) = self.queue("1", "").await {
            let field = if matches!(error, Error::Authentication { .. }) { "apiKey" } else { "host" };
            failures.push(TestFailure::error(Some(field), error.to_string()));
            return failures;
        }
        match self.groups().await {
            Ok(groups) => {
                for name in self.settings.category.set_values() {
                    if !groups.iter().any(|g| g == name) {
                        failures.push(
                            TestFailure::error(
                                Some("category"),
                                format!("The group {name} does not exist in NZBVortex"),
                            )
                            .detail("Create it in NZBVortex first."),
                        );
                    }
                }
            }
            Err(error) => failures.push(TestFailure::from_error(&error)),
        }
        failures
    }

    async fn categories(&self) -> Result<Option<Vec<String>>> {
        Ok(Some(self.groups().await?))
    }

    fn configured_categories(&self) -> Vec<(String, String)> {
        self.settings
            .category
            .iter()
            .filter(|(_, c)| !c.is_empty())
            .map(|(s, c)| (s.clone(), c.clone()))
            .collect()
    }
}
