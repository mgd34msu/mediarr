//! Synology Download Station, through the DiskStation Web API, for torrents and for NZBs.
//!
//! Behaviour follows upstream `Download/Clients/DownloadStation`: the APIs and the paths they
//! are served at are asked of `SYNO.API.Info`; a session is opened with `SYNO.API.Auth`;
//! tasks are created, listed and deleted with `SYNO.DownloadStation2.Task` where the
//! DiskStation has it and `SYNO.DownloadStation.Task` where it does not. Downloads go to the
//! directory set for the media type, or to a folder named after the category below
//! Download Station's default destination, or to that destination itself. The DiskStation
//! names folders by shared folder (`video/downloads`); `SYNO.FileStation.List` gives the real
//! path of a shared folder (`/volume1/video`), which is what remote path mappings apply to.
//! A download's id is the task's id with the hashed serial number of the DiskStation
//! (`SYNO.DSM.Info`) in front, so that tasks of two DiskStations never share an id.

use std::collections::HashMap;
use std::sync::Arc;
use std::time::Duration;

use mediarr_http::{Request, StatusCode};
use serde::Deserialize;
use serde_json::Value;
use sha1::{Digest, Sha1};
use tokio::sync::Mutex;

use super::{ClientKind, Context, DownloadClient, usual_host, usual_service_url};
use crate::connection::{Multipart, base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;
use mediarr_http::ReadAllowlist;

const API_INFO: &str = "SYNO.API.Info";
const API_AUTH: &str = "SYNO.API.Auth";
const API_TASK: &str = "SYNO.DownloadStation.Task";
const API_TASK2: &str = "SYNO.DownloadStation2.Task";
const API_LOCATION2: &str = "SYNO.DownloadStation2.Settings.Location";
const API_DS_INFO: &str = "SYNO.DownloadStation.Info";
const API_FILES: &str = "SYNO.FileStation.List";
const API_DSM_INFO: &str = "SYNO.DSM.Info";

pub fn torrent_kind() -> ClientKind {
    ClientKind {
        id: "torrent_download_station",
        name: "Download Station (torrents)",
        protocol: Protocol::Torrent,
        description: "Synology's Download Station on a DiskStation, for torrents. The user needs access to Download Station and to File Station.",
        info_url: "https://www.synology.com/dsm/packages/DownloadStation",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build: build_torrent,
    }
}

pub fn usenet_kind() -> ClientKind {
    ClientKind {
        id: "usenet_download_station",
        name: "Download Station (usenet)",
        protocol: Protocol::Usenet,
        description: "Synology's Download Station on a DiskStation, for NZBs. The user needs access to Download Station and to File Station.",
        info_url: "https://www.synology.com/dsm/packages/DownloadStation",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build: build_usenet,
    }
}

/// What safe mode lets through to a DiskStation: the Web API's reads (which APIs there are,
/// the configuration, the task list, folder information, the serial number) and the sign-in.
/// Creating and deleting tasks are other methods, and are refused.
fn allowlist() -> ReadAllowlist {
    ReadAllowlist::builder("download_station")
        .get_with_query(
            "webapi",
            r"/webapi/[A-Za-z0-9_/]+\.cgi",
            "method",
            &["query", "login", "getinfo", "getConfig", "list", "get"],
            &[
                "api",
                "version",
                "_sid",
                "query",
                "account",
                "passwd",
                "format",
                "session",
                "additional",
                "path",
            ],
        )
        .build()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        Field::text("host", "Host", "The name or address of the DiskStation.", "127.0.0.1").required(),
        fields::port(5000),
        fields::use_ssl(),
        fields::username(),
        fields::password(),
        Field::text(
            "category",
            "Category",
            "Puts downloads in a folder of this name below Download Station's default destination. Letters and - only. Leave empty to use the default destination itself; cannot be used together with a directory.",
            "",
        )
        .per_media(scopes, |_| Value::from("")),
        Field::text(
            "directory",
            "Directory",
            "A shared folder, and a folder in it, to put downloads in, such as video/downloads. Leave empty to use Download Station's default destination.",
            "",
        )
        .advanced()
        .per_media(scopes, |_| Value::from("")),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    use_ssl: bool,
    username: String,
    password: String,
    category: PerMedia<String>,
    directory: PerMedia<String>,
}

fn check_settings(settings: &Settings) -> Result<()> {
    for (scope, category) in settings.category.iter() {
        let name = category.strip_prefix('.').unwrap_or(category);
        if !name.chars().all(|c| c.is_ascii_alphabetic() || c == '-') {
            return Err(Error::invalid(format!(
                "the category {category} may only hold the letters a to z and -"
            )));
        }
        if !category.is_empty() && !settings.directory.text(Some(scope)).trim().is_empty() {
            return Err(Error::invalid(format!(
                "{scope} has both a category and a directory; use one of them"
            )));
        }
    }
    for directory in settings.directory.values() {
        if directory.trim().starts_with('/') {
            return Err(Error::invalid(format!(
                "the directory {directory} must start with a shared folder, not with /"
            )));
        }
    }
    Ok(())
}

fn build_torrent(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    build(context, settings, TaskType::Torrent)
}

fn build_usenet(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    build(context, settings, TaskType::Nzb)
}

fn build(context: Context, settings: &Value, task_type: TaskType) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    check_settings(&settings)?;
    let base = base_url(settings.use_ssl, &settings.host, settings.port, "");
    Ok(Arc::new(DownloadStation {
        context,
        settings,
        base,
        task_type,
        session: Mutex::new(Session::default()),
    }))
}

/// Which tasks one kind looks after.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskType {
    Torrent,
    Nzb,
}

impl TaskType {
    fn name(self) -> &'static str {
        match self {
            TaskType::Torrent => "bt",
            TaskType::Nzb => "nzb",
        }
    }
}

/// Where an API is served and which versions it has.
#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct ApiInfo {
    path: String,
    min_version: u32,
    max_version: u32,
}

/// Which of the two task APIs the DiskStation has.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskApi {
    V1,
    V2,
}

#[derive(Debug, Default)]
struct Session {
    apis: Option<HashMap<String, ApiInfo>>,
    sid: Option<String>,
    serial: Option<String>,
    /// Real paths of shared folders, by shared folder (`/video`).
    shares: HashMap<String, String>,
}

/// The state of a task.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum TaskStatus {
    Unknown,
    Waiting,
    Downloading,
    Paused,
    Finishing,
    Finished,
    HashChecking,
    Seeding,
    FilehostingWaiting,
    Extracting,
    Error,
    CaptchaNeeded,
    /// A state that is not known here: the station is doing something with the task.
    Working,
}

impl TaskStatus {
    /// Version 1 names the state.
    fn from_name(name: &str) -> Self {
        match name {
            "waiting" => TaskStatus::Waiting,
            "downloading" => TaskStatus::Downloading,
            "paused" => TaskStatus::Paused,
            "finishing" => TaskStatus::Finishing,
            "finished" => TaskStatus::Finished,
            "hash_checking" => TaskStatus::HashChecking,
            "seeding" => TaskStatus::Seeding,
            "filehosting_waiting" => TaskStatus::FilehostingWaiting,
            "extracting" => TaskStatus::Extracting,
            "error" => TaskStatus::Error,
            "captcha_needed" => TaskStatus::CaptchaNeeded,
            "" | "unknown" => TaskStatus::Unknown,
            _ => TaskStatus::Working,
        }
    }

    /// Version 2 numbers the states, as Download Station's own web page does. That is not the
    /// order of the names of version 1.
    fn from_number(number: i64) -> Self {
        match number {
            0 => TaskStatus::Unknown,
            1 => TaskStatus::Waiting,
            2 => TaskStatus::Downloading,
            3 => TaskStatus::Paused,
            // 13 and 14: downloaded, and being repaired or moved.
            4 | 13 | 14 => TaskStatus::Finishing,
            5 => TaskStatus::Finished,
            6 => TaskStatus::HashChecking,
            // 7: done, and about to be seeded.
            7 | 8 => TaskStatus::Seeding,
            9 => TaskStatus::FilehostingWaiting,
            10 => TaskStatus::Extracting,
            15 => TaskStatus::CaptchaNeeded,
            101.. => TaskStatus::Error,
            // 11 and 12, the preparation of a task, are among these.
            _ => TaskStatus::Working,
        }
    }
}

/// What an error state of version 2 says.
fn error_state(number: i64) -> Option<&'static str> {
    Some(match number {
        102 => "The link is broken",
        103 => "The destination does not exist",
        104 => "The destination may not be written to",
        105 | 122 => "The disk is full",
        106 | 121 => "The quota is reached",
        107 => "The connection timed out",
        108..=110 => "The files are larger than the file system allows",
        111 | 112 => "A file name is too long",
        113 => "The torrent is there already",
        114 => "The file does not exist",
        115 | 124 => "The site asks for an account",
        116 | 117 => "This kind of download is not supported",
        118 => "The files could not be extracted",
        119 => "The files could not be extracted: wrong password",
        120 => "The files could not be extracted: the archive is damaged",
        123 => "The torrent is not valid",
        125 => "The site asks to try again later",
        126 => "The files are encrypted",
        129 => "The files could not be extracted: the folder does not exist",
        130 => "Articles of the NZB are missing",
        132 => "The destination has a file of this name already",
        133 => "The files could not be repaired",
        134 => "The account or password is not valid",
        _ => return None,
    })
}

/// A task as both versions of the API describe it.
#[derive(Debug, Clone)]
struct Task {
    id: String,
    title: String,
    size: i64,
    kind: String,
    status: TaskStatus,
    status_extra: HashMap<String, String>,
    detail: HashMap<String, String>,
    transfer: HashMap<String, String>,
}

impl Task {
    fn number(&self, key: &str) -> Option<i64> {
        self.transfer.get(key).and_then(|v| v.trim().parse::<i64>().ok())
    }

    fn remaining_size(&self) -> i64 {
        self.size - self.number("size_downloaded").unwrap_or(0).max(0)
    }

    fn speed(&self) -> i64 {
        self.number("speed_download").unwrap_or(0)
    }

    fn destination(&self) -> String {
        format!(
            "/{}",
            self.detail.get("destination").map(String::as_str).unwrap_or("").trim_start_matches('/')
        )
    }

    fn uri(&self) -> &str {
        self.detail.get("uri").map(String::as_str).unwrap_or("")
    }
}

/// Text of a JSON value that may be a string or a number.
fn text_of(value: &Value) -> Option<String> {
    match value {
        Value::String(s) => Some(s.clone()),
        Value::Number(n) => Some(n.to_string()),
        Value::Bool(b) => Some(b.to_string()),
        _ => None,
    }
}

fn map_of(value: Option<&Value>) -> HashMap<String, String> {
    value
        .and_then(Value::as_object)
        .map(|m| m.iter().filter_map(|(k, v)| text_of(v).map(|t| (k.clone(), t))).collect())
        .unwrap_or_default()
}

fn parse_task(value: &Value) -> Option<Task> {
    let status = match value.get("status") {
        Some(Value::Number(n)) => TaskStatus::from_number(n.as_i64().unwrap_or(0)),
        Some(Value::String(s)) => TaskStatus::from_name(s),
        _ => TaskStatus::Unknown,
    };
    let mut status_extra = map_of(value.get("status_extra"));
    if let Some(reason) = value.get("status").and_then(Value::as_i64).and_then(error_state) {
        status_extra.entry("error_detail".into()).or_insert_with(|| reason.into());
    }
    let additional = value.get("additional");
    Some(Task {
        id: text_of(value.get("id")?)?,
        title: value.get("title").and_then(text_of).unwrap_or_default(),
        size: value.get("size").and_then(|v| v.as_i64().or_else(|| v.as_str()?.parse().ok())).unwrap_or(0),
        kind: value.get("type").and_then(text_of).unwrap_or_default(),
        status,
        status_extra,
        detail: map_of(additional.and_then(|a| a.get("detail"))),
        transfer: map_of(additional.and_then(|a| a.get("transfer"))),
    })
}

/// What the DiskStation says an error code means.
fn error_message(api: &str, code: i64) -> String {
    let specific = match api {
        API_AUTH => match code {
            400 => Some("No such account or incorrect password"),
            401 => Some("Disabled account"),
            402 => Some("Denied permission"),
            403 => Some("2-step authentication code required"),
            404 => Some("Failed to authenticate 2-step authentication code"),
            406 => Some("Enforce to authenticate with 2-factor authentication code"),
            407 => Some("Blocked IP source"),
            408 => Some("Expired password cannot change"),
            409 => Some("Expired password"),
            410 => Some("Password must be changed"),
            _ => None,
        },
        API_TASK | API_TASK2 => match code {
            400 => Some("File upload failed"),
            401 => Some("Max number of tasks reached"),
            402 => Some("Destination denied"),
            403 => Some("Destination does not exist"),
            404 => Some("Invalid task id"),
            405 => Some("Invalid task action"),
            406 => Some("No default destination"),
            407 => Some("Set destination failed"),
            408 => Some("File does not exist"),
            _ => None,
        },
        API_FILES => match code {
            160 => Some("Permission denied. Give the user access to File Station."),
            400 => Some("Invalid parameter of file operation"),
            401 => Some("Unknown error of file operation"),
            402 => Some("System is too busy"),
            403 => Some("Invalid user does this file operation"),
            404 => Some("Invalid group does this file operation"),
            405 => Some("Invalid user and group does this file operation"),
            406 => Some("Can't get user/group information from the account server"),
            407 => Some("Operation not permitted"),
            408 => Some("No such file or directory"),
            409 => Some("Non-supported file system"),
            410 => Some("Failed to connect internet-based file system (ex: CIFS)"),
            411 => Some("Read-only file system"),
            412 | 413 => Some("Filename too long"),
            414 => Some("File already exists"),
            415 => Some("Disk quota exceeded"),
            416 => Some("No space left on device"),
            417 => Some("Input/output error"),
            418 => Some("Illegal name or path"),
            419 | 420 => Some("Illegal file name"),
            421 => Some("Device or resource busy"),
            599 => Some("No such task of the file operation"),
            _ => None,
        },
        _ => None,
    };
    let common = match code {
        100 => Some("Unknown error"),
        101 => Some("Invalid parameter"),
        102 => Some("The requested API does not exist"),
        103 => Some("The requested method does not exist"),
        104 => Some("The requested version does not support the functionality"),
        105 => Some("The logged in session does not have permission"),
        106 => Some("Session timeout"),
        107 => Some("Session interrupted by duplicate login"),
        119 => Some("SID not found"),
        _ => None,
    };
    specific.or(common).map(str::to_string).unwrap_or_else(|| format!("{code} - Unknown error"))
}

fn is_session_error(code: i64) -> bool {
    matches!(code, 105 | 106 | 107 | 119)
}

/// How a request is sent.
enum Method {
    /// A read, as a GET with its parameters in the address.
    Read,
    /// A change, as a GET with its parameters in the address.
    Change(&'static str),
    /// A change, as a POST with a multipart body holding the parameters and `file`; the
    /// session goes into the address when `sid_in_query`, else into the body.
    Upload { what: &'static str, file: Upload, sid_in_query: bool },
}

/// A file sent with a request.
struct Upload {
    field: &'static str,
    file_name: String,
    bytes: bytes::Bytes,
}

struct DownloadStation {
    context: Context,
    settings: Settings,
    base: String,
    task_type: TaskType,
    session: Mutex<Session>,
}

impl DownloadStation {
    fn host(&self) -> &str {
        &self.settings.host
    }

    /// Reads an answer of the Web API: the data when it succeeded, the error otherwise.
    async fn answer(
        &self,
        api: &str,
        response: mediarr_http::Response,
    ) -> Result<std::result::Result<Value, i64>> {
        let connection = &self.context.connection;
        let response = connection.check(response).await?;
        let body: Value = connection.json(response).await?;
        if body.get("success").and_then(Value::as_bool) == Some(true) {
            return Ok(Ok(body.get("data").cloned().unwrap_or(Value::Null)));
        }
        let code = body.get("error").and_then(|e| e.get("code")).and_then(Value::as_i64).unwrap_or(100);
        tracing::debug!(client = %self.context.name(), api, code, "Download Station answered with an error");
        Ok(Err(code))
    }

    /// The APIs the DiskStation has, asked once.
    async fn apis(&self, session: &mut Session) -> Result<HashMap<String, ApiInfo>> {
        if let Some(apis) = &session.apis {
            return Ok(apis.clone());
        }
        let wanted =
            [API_AUTH, API_TASK, API_TASK2, API_LOCATION2, API_DS_INFO, API_FILES, API_DSM_INFO].join(",");
        let request = Request::get(&format!("{}/webapi/query.cgi", self.base))
            .map_err(request_error)?
            .query(&[("api", API_INFO), ("version", "1"), ("method", "query"), ("query", wanted.as_str())]);
        let response = self.context.connection.read_raw(request).await?;
        let data = self.answer(API_INFO, response).await?.map_err(|code| {
            self.context
                .connection
                .error(format!("could not say which APIs it has: {}", error_message(API_INFO, code)))
        })?;
        let apis: HashMap<String, ApiInfo> = serde_json::from_value(data).map_err(|e| {
            self.context.connection.error(format!("described its APIs in a form that could not be read: {e}"))
        })?;
        let apis: HashMap<String, ApiInfo> = apis
            .into_iter()
            .map(|(name, mut info)| {
                info.path = info.path.trim_start_matches(['/', '\\']).to_string();
                (name, info)
            })
            .collect();
        session.apis = Some(apis.clone());
        Ok(apis)
    }

    async fn api(&self, session: &mut Session, name: &str) -> Result<ApiInfo> {
        self.apis(session).await?.get(name).cloned().ok_or_else(|| {
            self.context
                .connection
                .error(format!("does not have the {name} API; is Download Station installed and up to date?"))
        })
    }

    /// Signs in: a session for Download Station.
    async fn login(&self, session: &mut Session) -> Result<String> {
        let auth = self.api(session, API_AUTH).await?;
        let version = if auth.max_version >= 7 { 6 } else { 2 };
        let version = version.clamp(auth.min_version, auth.max_version).to_string();
        let request =
            Request::get(&format!("{}/webapi/{}", self.base, auth.path)).map_err(request_error)?.query(&[
                ("api", API_AUTH),
                ("version", version.as_str()),
                ("method", "login"),
                ("account", self.settings.username.as_str()),
                ("passwd", self.settings.password.as_str()),
                ("format", "sid"),
                ("session", "DownloadStation"),
            ]);
        let response = self.context.connection.read_raw(request).await?;
        if matches!(response.status(), StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN) {
            return Err(self.context.connection.refused("the DiskStation refused the sign-in"));
        }
        match self.answer(API_AUTH, response).await? {
            Ok(data) => {
                let sid = data.get("sid").and_then(Value::as_str).unwrap_or("").to_string();
                if sid.is_empty() {
                    return Err(self.context.connection.refused("the DiskStation gave no session"));
                }
                session.sid = Some(sid.clone());
                Ok(sid)
            }
            Err(code) => Err(self.context.connection.refused(error_message(API_AUTH, code))),
        }
    }

    /// Calls `method` of `api` with `params`, signed in, and once more with a new session when
    /// the session ran out.
    async fn call(
        &self,
        api_name: &'static str,
        method_name: &str,
        version: u32,
        params: &[(&str, &str)],
        method: Method,
    ) -> Result<Value> {
        let mut session = self.session.lock().await;
        let api = self.api(&mut session, api_name).await?;
        if version < api.min_version || version > api.max_version {
            return Err(self.context.connection.error(format!(
                "has version {} to {} of {api_name}, not version {version}",
                api.min_version, api.max_version
            )));
        }
        let version = version.to_string();
        let url = format!("{}/webapi/{}", self.base, api.path);
        let mut tried_again = false;
        loop {
            let sid = match session.sid.clone() {
                Some(sid) => sid,
                None => self.login(&mut session).await?,
            };
            let response = match &method {
                Method::Read | Method::Change(_) => {
                    let mut query: Vec<(&str, &str)> =
                        vec![("api", api_name), ("version", version.as_str()), ("method", method_name)];
                    query.extend_from_slice(params);
                    query.push(("_sid", sid.as_str()));
                    let request = Request::get(&url).map_err(request_error)?.query(&query);
                    match &method {
                        Method::Change(what) => self.context.connection.change_raw(what, request).await?,
                        _ => self.context.connection.read_raw(request).await?,
                    }
                }
                Method::Upload { what, file, sid_in_query } => {
                    let mut form = Multipart::new()
                        .text("api", api_name)
                        .text("version", &version)
                        .text("method", method_name);
                    let mut request = Request::post(&url).map_err(request_error)?;
                    if *sid_in_query {
                        request = request.query(&[("_sid", sid.as_str())]);
                    } else {
                        form = form.text("_sid", &sid);
                    }
                    for (key, value) in params {
                        form = form.text(key, value);
                    }
                    let request = form
                        .file(file.field, &file.file_name, "application/octet-stream", &file.bytes)
                        .attach(request)?;
                    self.context.connection.change_raw(what, request).await?
                }
            };
            match self.answer(api_name, response).await? {
                Ok(data) => return Ok(data),
                Err(code) if is_session_error(code) => {
                    session.sid = None;
                    if code == 105 || tried_again {
                        return Err(self.context.connection.refused(error_message(api_name, code)));
                    }
                    tried_again = true;
                }
                Err(code) => {
                    return Err(self.context.connection.error(format!(
                        "could not {method_name} with {api_name}: {}",
                        error_message(api_name, code)
                    )));
                }
            }
        }
    }

    /// The version of `api` nearest to `wanted` that the DiskStation has.
    async fn version_of(&self, api: &str, wanted: u32) -> Result<u32> {
        let mut session = self.session.lock().await;
        let info = self.api(&mut session, api).await?;
        Ok(wanted.clamp(info.min_version, info.max_version))
    }

    async fn task_api(&self) -> Result<TaskApi> {
        let mut session = self.session.lock().await;
        let apis = self.apis(&mut session).await?;
        if apis.contains_key(API_TASK2) {
            Ok(TaskApi::V2)
        } else if apis.contains_key(API_TASK) {
            Ok(TaskApi::V1)
        } else {
            Err(self.context.connection.error(
                "has neither version of the Download Station task API; is Download Station installed?",
            ))
        }
    }

    /// The DiskStation's serial number, hashed: the first part of every download id.
    async fn serial(&self) -> Result<String> {
        if let Some(serial) = self.session.lock().await.serial.clone() {
            return Ok(serial);
        }
        let version = self.version_of(API_DSM_INFO, 1).await?;
        let data = self.call(API_DSM_INFO, "getinfo", version, &[], Method::Read).await?;
        let serial = data.get("serial").and_then(text_of).unwrap_or_default();
        if serial.is_empty() {
            return Err(self.context.connection.error("did not give its serial number"));
        }
        let hashed = hex::encode_upper(Sha1::digest(serial.as_bytes()));
        self.session.lock().await.serial = Some(hashed.clone());
        Ok(hashed)
    }

    /// Every task of this kind's type.
    async fn tasks(&self) -> Result<Vec<Task>> {
        let all = match self.task_api().await? {
            TaskApi::V1 => {
                let data = self
                    .call(API_TASK, "list", 1, &[("additional", "detail,transfer")], Method::Read)
                    .await?;
                data.get("tasks")
                    .and_then(Value::as_array)
                    .map(|t| t.iter().filter_map(parse_task).collect())
                    .unwrap_or_default()
            }
            TaskApi::V2 => {
                let data = self.call(API_TASK2, "list", 1, &[("additional", "detail")], Method::Read).await?;
                let mut tasks: Vec<Task> = data
                    .get("task")
                    .and_then(Value::as_array)
                    .map(|t| t.iter().filter_map(parse_task).collect())
                    .unwrap_or_default();
                if !tasks.is_empty() {
                    let transfers =
                        self.call(API_TASK2, "list", 1, &[("additional", "transfer")], Method::Read).await?;
                    let transfers: Vec<Task> = transfers
                        .get("task")
                        .and_then(Value::as_array)
                        .map(|t| t.iter().filter_map(parse_task).collect())
                        .unwrap_or_default();
                    for task in &mut tasks {
                        if let Some(transfer) = transfers.iter().find(|t| t.id == task.id) {
                            task.transfer = transfer.transfer.clone();
                        }
                    }
                }
                tasks
            }
        };
        Ok(all.into_iter().filter(|t| t.kind.eq_ignore_ascii_case(self.task_type.name())).collect())
    }

    /// Download Station's own default destination, as a shared folder path without the
    /// leading slash.
    async fn default_destination(&self) -> Result<String> {
        let data = self.call(API_DS_INFO, "getConfig", 1, &[], Method::Read).await?;
        Ok(data.get("default_destination").and_then(text_of).unwrap_or_default())
    }

    /// Where downloads of `media_type` go, as a shared folder path without the leading slash;
    /// none when nothing is set and Download Station has no default destination either.
    async fn download_directory(&self, media_type: Option<&str>) -> Result<Option<String>> {
        let directory = self.settings.directory.text(media_type).trim();
        if !directory.is_empty() {
            return Ok(Some(directory.trim_start_matches('/').to_string()));
        }
        let default = self.default_destination().await?;
        let default = default.trim().trim_end_matches('/');
        if default.is_empty() {
            return Ok(None);
        }
        let category = self.settings.category.text(media_type).trim();
        if category.is_empty() {
            Ok(Some(default.to_string()))
        } else {
            Ok(Some(format!("{default}/{category}")))
        }
    }

    /// What File Station says about a path such as `/video/downloads`.
    async fn file_info(&self, path: &str) -> Result<Value> {
        let paths = serde_json::to_string(&[path]).map_err(|e| Error::Internal(e.to_string()))?;
        let data = self
            .call(
                API_FILES,
                "getinfo",
                2,
                &[("path", paths.as_str()), ("additional", "[\"real_path\"]")],
                Method::Read,
            )
            .await?;
        data.get("files")
            .and_then(Value::as_array)
            .and_then(|files| files.first())
            .cloned()
            .ok_or_else(|| self.context.connection.error(format!("said nothing about {path}")))
    }

    /// The real path on the DiskStation of a shared folder path such as `/video/downloads`.
    async fn full_path(&self, shared: &str) -> Result<String> {
        let shared = format!("/{}", shared.trim_start_matches('/'));
        let share = match shared[1..].find('/') {
            Some(index) => shared[..index + 1].to_string(),
            None => shared.clone(),
        };
        let cached = self.session.lock().await.shares.get(&share).cloned();
        let real = match cached {
            Some(real) => real,
            None => {
                let info = self.file_info(&share).await?;
                let real = info
                    .get("additional")
                    .and_then(|a| a.get("real_path"))
                    .and_then(text_of)
                    .filter(|r| !r.is_empty())
                    .ok_or_else(|| {
                        self.context.connection.error(format!(
                            "gave no real path for the shared folder {share}; does the user have access to File Station?"
                        ))
                    })?;
                self.session.lock().await.shares.insert(share.clone(), real.clone());
                real
            }
        };
        let rest = &shared[share.len()..];
        Ok(paths::join(&real, rest))
    }

    /// The scope category of a task that is Mediarr's, or none for one that is not.
    fn ours(&self, task: &Task) -> Option<Option<String>> {
        let destination = task.destination();
        for (scope, category) in self.settings.category.iter() {
            let directory = self.settings.directory.text(Some(scope)).trim();
            if !directory.is_empty() {
                let folder = format!("/{}", directory.trim_start_matches('/'));
                if paths::contains(&folder, &destination) {
                    return Some(Some(directory.to_string()));
                }
            } else if !category.is_empty() {
                if destination.split(['/', '\\']).any(|part| part == category) {
                    return Some(Some(category.clone()));
                }
            } else {
                return Some(None);
            }
        }
        None
    }

    fn message(task: &Task) -> Option<String> {
        match task.status {
            // Version 1 and version 2 have a name each for how far it is.
            TaskStatus::Extracting => task
                .status_extra
                .get("unzip_progress")
                .or_else(|| task.status_extra.get("extract_progress"))
                .map(|p| format!("Extracting: {}%", p.trim())),
            TaskStatus::Error => task.status_extra.get("error_detail").cloned(),
            _ => None,
        }
    }

    fn item_status(task: &Task) -> ItemStatus {
        match task.status {
            TaskStatus::Unknown | TaskStatus::Waiting | TaskStatus::FilehostingWaiting => {
                if task.size == 0 || task.remaining_size() > 0 {
                    ItemStatus::Queued
                } else {
                    ItemStatus::Completed
                }
            }
            TaskStatus::Paused => ItemStatus::Paused,
            TaskStatus::Finished | TaskStatus::Seeding => ItemStatus::Completed,
            TaskStatus::Error => ItemStatus::Failed,
            TaskStatus::Downloading
            | TaskStatus::Finishing
            | TaskStatus::HashChecking
            | TaskStatus::Extracting
            | TaskStatus::CaptchaNeeded
            | TaskStatus::Working => ItemStatus::Downloading,
        }
    }

    /// Where a finished task's files are, as a path on this machine.
    async fn output_path(&self, task: &Task) -> Result<Option<String>> {
        if !paths::is_name(&task.title) {
            return Ok(None);
        }
        let full = self.full_path(&task.destination()).await?;
        let folder = self.context.remap.to_local(self.host(), &full);
        Ok(Some(paths::join(&folder, &task.title)))
    }

    /// Finds the task that was just created, by what it was created from.
    async fn find_created(&self, uri: &str) -> Result<String> {
        for attempt in 0..5 {
            if attempt > 0 {
                tokio::time::sleep(Duration::from_millis(500)).await;
            }
            let tasks = self.tasks().await?;
            if let Some(task) = tasks.iter().rev().find(|t| t.uri() == uri) {
                let serial = self.serial().await?;
                return Ok(format!("{serial}:{}", task.id));
            }
        }
        Err(self
            .context
            .connection
            .error(format!("does not list the task it was asked to create from {uri}")))
    }

    async fn create_from_url(&self, url: &str, destination: Option<&str>) -> Result<()> {
        match self.task_api().await? {
            TaskApi::V1 => {
                let version = self.version_of(API_TASK, 3).await?;
                let mut params = vec![("uri", url)];
                if let Some(destination) = destination {
                    params.push(("destination", destination));
                }
                self.call(API_TASK, "create", version, &params, Method::Change("adding a task")).await?;
            }
            TaskApi::V2 => {
                let fallback;
                let destination = match destination {
                    Some(d) => Some(d.to_string()),
                    None => {
                        fallback = self.default_destination_v2().await?;
                        fallback.map(|d| format!("\"{d}\""))
                    }
                };
                let mut params = vec![("type", "url"), ("url", url), ("create_list", "false")];
                if let Some(destination) = &destination {
                    params.push(("destination", destination));
                }
                self.call(API_TASK2, "create", 2, &params, Method::Change("adding a task")).await?;
            }
        }
        Ok(())
    }

    async fn create_from_file(
        &self,
        file_name: &str,
        bytes: &bytes::Bytes,
        destination: Option<&str>,
    ) -> Result<()> {
        match self.task_api().await? {
            TaskApi::V1 => {
                let mut params = Vec::new();
                if let Some(destination) = destination {
                    params.push(("destination", destination));
                }
                let file = Upload { field: "file", file_name: file_name.to_string(), bytes: bytes.clone() };
                self.call(
                    API_TASK,
                    "create",
                    2,
                    &params,
                    Method::Upload { what: "adding a task", file, sid_in_query: false },
                )
                .await?;
            }
            TaskApi::V2 => {
                let destination = match destination {
                    Some(d) => Some(d.to_string()),
                    None => self.default_destination_v2().await?,
                };
                let quoted = destination.map(|d| format!("\"{d}\""));
                let mut params =
                    vec![("type", "\"file\""), ("file", "[\"fileData\"]"), ("create_list", "false")];
                if let Some(quoted) = &quoted {
                    params.push(("destination", quoted));
                }
                let file =
                    Upload { field: "fileData", file_name: file_name.to_string(), bytes: bytes.clone() };
                self.call(
                    API_TASK2,
                    "create",
                    2,
                    &params,
                    Method::Upload { what: "adding a task", file, sid_in_query: true },
                )
                .await?;
            }
        }
        Ok(())
    }

    /// The default destination as version 2 of the API gives it.
    async fn default_destination_v2(&self) -> Result<Option<String>> {
        let version = self.version_of(API_LOCATION2, 1).await?;
        let data = self.call(API_LOCATION2, "get", version, &[], Method::Read).await?;
        Ok(data.get("default_destination").and_then(text_of).filter(|d| !d.trim().is_empty()))
    }

    async fn delete_task(&self, id: &str) -> Result<()> {
        match self.task_api().await? {
            TaskApi::V1 => {
                self.call(
                    API_TASK,
                    "delete",
                    1,
                    &[("id", id), ("force_complete", "false")],
                    Method::Change("removing a task"),
                )
                .await?;
            }
            TaskApi::V2 => {
                self.call(
                    API_TASK2,
                    "delete",
                    2,
                    &[("id", id), ("force_complete", "false")],
                    Method::Change("removing a task"),
                )
                .await?;
            }
        }
        Ok(())
    }

    /// The scopes that send downloads somewhere of their own, each with the setting that
    /// says where, for messages.
    fn scopes(&self) -> Vec<String> {
        self.settings.category.iter().map(|(scope, _)| scope.clone()).collect()
    }
}

#[async_trait::async_trait]
impl DownloadClient for DownloadStation {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let destination = self.download_directory(request.media_type).await?;
        let destination = destination.as_deref();
        match (&request.payload, self.task_type) {
            (Payload::Magnet { uri, .. }, TaskType::Torrent) => {
                self.create_from_url(uri, destination).await?;
                self.find_created(uri).await
            }
            (Payload::TorrentFile { file_name, bytes, .. }, TaskType::Torrent) => {
                self.create_from_file(file_name, bytes, destination).await?;
                let stem = file_name.strip_suffix(".torrent").unwrap_or(file_name);
                self.find_created(stem).await
            }
            (Payload::Nzb { file_name, bytes }, TaskType::Nzb) => {
                self.create_from_file(file_name, bytes, destination).await?;
                self.find_created(file_name).await
            }
            (Payload::Nzb { .. }, TaskType::Torrent) => {
                Err(Error::Unsupported("this Download Station client takes torrents, not NZBs".into()))
            }
            (_, TaskType::Nzb) => {
                Err(Error::Unsupported("this Download Station client takes NZBs, not torrents".into()))
            }
        }
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        let tasks = self.tasks().await?;
        let serial = self.serial().await?;
        let global_speed: i64 =
            tasks.iter().filter(|t| t.status == TaskStatus::Downloading).map(Task::speed).sum();
        let mut queued_ahead = 0i64;
        let mut out = Vec::new();
        for task in &tasks {
            let remaining = task.remaining_size();
            if task.status != TaskStatus::Paused {
                queued_ahead += remaining;
            }
            let Some(category) = self.ours(task) else { continue };
            let status = Self::item_status(task);
            let mut item = ClientItem::new(format!("{serial}:{}", task.id), task.title.clone(), status);
            item.category = category;
            item.total_size = task.size;
            item.remaining_size = remaining;
            item.message = Self::message(task);
            match self.task_type {
                TaskType::Torrent => {
                    let speed = task.speed();
                    item.remaining_time = (speed > 0).then(|| remaining / speed);
                    let downloaded = task.number("size_downloaded");
                    let uploaded = task.number("size_uploaded");
                    item.seed_ratio = match (downloaded, uploaded) {
                        (Some(d), Some(u)) => Some(if d <= 0 { 0.0 } else { u as f64 / d as f64 }),
                        _ => None,
                    };
                    item.can_be_removed =
                        self.context.definition.remove_completed && task.status == TaskStatus::Finished;
                    item.can_move_files = item.can_be_removed;
                }
                TaskType::Nzb => {
                    if status != ItemStatus::Paused && global_speed > 0 {
                        item.remaining_time = Some(queued_ahead / global_speed);
                    }
                    item.can_be_removed = true;
                    item.can_move_files = true;
                }
            }
            if matches!(status, ItemStatus::Completed | ItemStatus::Failed) {
                item.output_path = self.output_path(task).await?;
            }
            out.push(item);
        }
        Ok(out)
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let id = item.download_id.split_once(':').map(|(_, id)| id).ok_or_else(|| {
            Error::invalid(format!("{} is not a Download Station download id", item.download_id))
        })?;
        if delete_data && let Some(path) = &item.output_path {
            self.context.connection.may_change("deleting downloaded files")?;
            let fs = &self.context.fs;
            let target = std::path::Path::new(path);
            match fs.metadata(target).await {
                Ok(meta) if meta.is_dir() => fs.remove_dir_all(target).await?,
                Ok(_) => fs.remove_file(target).await?,
                Err(_) => tracing::debug!(%path, "the downloaded files are not there to delete"),
            }
        }
        self.delete_task(id).await
    }

    async fn status(&self) -> Result<ClientStatus> {
        let mut folders = Vec::new();
        for scope in self.scopes() {
            if let Some(directory) = self.download_directory(Some(&scope)).await? {
                let full = self.full_path(&directory).await?;
                let local = self.context.remap.to_local(self.host(), &full);
                if !folders.contains(&local) {
                    folders.push(local);
                }
            }
        }
        Ok(ClientStatus {
            is_localhost: is_localhost(self.host()),
            sorting_mode: None,
            removes_completed_downloads: false,
            output_root_folders: folders,
        })
    }

    async fn test(&self) -> Vec<TestFailure> {
        // The task API must be there, in a version Mediarr speaks.
        let (api_name, api) = match self.task_api().await {
            Ok(TaskApi::V2) => {
                (API_TASK2, self.session.lock().await.apis.as_ref().and_then(|a| a.get(API_TASK2).cloned()))
            }
            Ok(TaskApi::V1) => {
                (API_TASK, self.session.lock().await.apis.as_ref().and_then(|a| a.get(API_TASK).cloned()))
            }
            Err(error) => {
                let failure = TestFailure::error(Some("host"), format!("Unable to connect to Download Station: {error}"))
                    .detail("Check the host, port and SSL settings, and that Download Station is installed and running.");
                return vec![failure];
            }
        };
        if let Some(api) = api
            && (api.min_version > 2 || api.max_version < 2)
        {
            return vec![TestFailure::error(
                None,
                format!(
                    "Download Station's {api_name} API has versions {} to {}; Mediarr needs version 2",
                    api.min_version, api.max_version
                ),
            )];
        }
        {
            let mut session = self.session.lock().await;
            session.sid = None;
            if let Err(error) = self.login(&mut session).await {
                let failure = match error {
                    Error::Authentication { .. } => TestFailure::error(Some("username"), "Authentication failure")
                        .detail(format!("Check the user name and password, and that the user may use Download Station. {error}")),
                    other => TestFailure::from_error(&other),
                };
                return vec![failure];
            }
        }
        let mut failures = Vec::new();
        let mut checked = Vec::new();
        for scope in self.scopes() {
            let field = if self.settings.directory.text(Some(&scope)).trim().is_empty() {
                "category"
            } else {
                "directory"
            };
            let directory = match self.download_directory(Some(&scope)).await {
                Ok(Some(directory)) => directory,
                Ok(None) => {
                    failures.push(
                        TestFailure::error(Some("directory"), "No default destination")
                            .detail(format!(
                                "Log in to the DiskStation as {} and set up a default destination in Download Station's settings, or set a directory.",
                                self.settings.username
                            )),
                    );
                    continue;
                }
                Err(error) => {
                    failures.push(TestFailure::from_error(&error));
                    continue;
                }
            };
            if checked.contains(&directory) {
                continue;
            }
            checked.push(directory.clone());
            let shared_folder = directory.split(['/', '\\']).next().unwrap_or("").to_string();
            match self.file_info(&format!("/{directory}")).await {
                Ok(info) => {
                    if info.get("additional").is_none_or(Value::is_null) {
                        failures.push(
                            TestFailure::error(Some(field), "Shared folder does not exist")
                                .detail(format!(
                                    "The DiskStation has no shared folder named {shared_folder}; is the directory right?"
                                )),
                        );
                    } else if info.get("isdir").and_then(Value::as_bool) != Some(true) {
                        failures.push(
                            TestFailure::error(Some(field), "Folder does not exist")
                                .detail(format!(
                                    "The folder {directory} does not exist; create it in the shared folder {shared_folder}."
                                )),
                        );
                    }
                }
                Err(error) => failures.push(TestFailure::from_error(&error)),
            }
        }
        if !failures.is_empty() {
            return failures;
        }
        if let Err(error) = self.items().await {
            failures.push(TestFailure::error(None, format!("The list of tasks could not be read: {error}")));
        }
        failures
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
