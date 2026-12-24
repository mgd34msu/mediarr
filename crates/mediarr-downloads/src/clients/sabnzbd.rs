//! SABnzbd, through its API (`/api?mode=...`).
//!
//! Behaviour follows upstream `Download/Clients/Sabnzbd`: a category per media type, a
//! priority for recent and for older releases, the queue and the history read together,
//! sorting and history retention reported, removal from the queue or the history.

use std::sync::Arc;

use mediarr_http::{ReadAllowlist, Request};
use serde::Deserialize;
use serde_json::Value;

use super::{ClientKind, Context, DownloadClient, priority_for, usual_host, usual_service_url};
use crate::connection::{Multipart, base_url, is_localhost, request_error};
use crate::error::{Error, Result};
use crate::fields::{self, Field, PerMedia, Scope};
use crate::model::{AddRequest, ClientItem, ClientStatus, ItemStatus, Payload, Protocol, TestFailure};
use crate::paths;

const PRIORITIES: [(&str, &str); 6] = [
    ("default", "Default"),
    ("paused", "Paused"),
    ("low", "Low"),
    ("normal", "Normal"),
    ("high", "High"),
    ("force", "Force"),
];

/// How many downloads the history is asked about in one request: their ids are part of its
/// address, and the history gives no more than its limit.
const IDS_AT_ONCE: usize = 50;

pub fn kind() -> ClientKind {
    ClientKind {
        id: "sabnzbd",
        name: "SABnzbd",
        protocol: Protocol::Usenet,
        description: "A free usenet downloader with a web interface.",
        info_url: "https://sabnzbd.org/",
        fields: settings_fields,
        allowlist,
        service_url: usual_service_url,
        host: usual_host,
        build,
    }
}

fn allowlist() -> ReadAllowlist {
    mediarr_http::allowlist::services::sabnzbd()
}

fn settings_fields(scopes: &[Scope]) -> Vec<Field> {
    vec![
        fields::host(),
        fields::port(8080),
        fields::use_ssl(),
        fields::url_base(
            "Adds a prefix to the SABnzbd address, such as http://[host]:[port]/[urlBase]/api.",
            "",
        ),
        Field::password("apiKey", "API key", "SABnzbd's API key, from Config › General."),
        fields::username(),
        fields::password(),
        fields::category(
            scopes,
            "A category of its own keeps Mediarr's downloads apart. Create it in SABnzbd first; downloads without one go to SABnzbd's default category.",
        ),
        fields::recent_priority(scopes, &PRIORITIES, "default"),
        fields::older_priority(scopes, &PRIORITIES, "default"),
    ]
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Settings {
    host: String,
    port: u16,
    use_ssl: bool,
    url_base: String,
    api_key: String,
    username: String,
    password: String,
    category: PerMedia<String>,
    recent_priority: PerMedia<String>,
    older_priority: PerMedia<String>,
}

fn build(context: Context, settings: &Value) -> Result<Arc<dyn DownloadClient>> {
    let settings: Settings = fields::read(settings)?;
    if settings.api_key.is_empty() && settings.username.is_empty() {
        return Err(Error::invalid("SABnzbd needs either its API key or a user name and password"));
    }
    let base = base_url(settings.use_ssl, &settings.host, settings.port, &settings.url_base);
    Ok(Arc::new(Sabnzbd { context, settings, base }))
}

struct Sabnzbd {
    context: Context,
    settings: Settings,
    base: String,
}

fn priority_number(name: &str) -> &'static str {
    match name {
        "paused" => "-2",
        "low" => "-1",
        "normal" => "0",
        "high" => "1",
        "force" => "2",
        _ => "-100",
    }
}

/// SABnzbd's `timeleft`: `h:mm:ss`, or `d:hh:mm:ss`.
fn time_left(text: &str) -> Option<i64> {
    let parts: Vec<i64> = text.split(':').map(|p| p.trim().parse().ok()).collect::<Option<_>>()?;
    match parts.as_slice() {
        [h, m, s] => Some(h * 3600 + m * 60 + s),
        [d, h, m, s] => Some(d * 86400 + h * 3600 + m * 60 + s),
        _ => None,
    }
}

fn number(value: &Value) -> f64 {
    match value {
        Value::Number(n) => n.as_f64().unwrap_or(0.0),
        Value::String(s) => s.trim().parse().unwrap_or(0.0),
        _ => 0.0,
    }
}

fn text(value: &Value) -> String {
    match value {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    }
}

fn flag(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        Value::Number(n) => n.as_i64().unwrap_or(0) != 0,
        Value::String(s) => matches!(s.as_str(), "1" | "true" | "True"),
        _ => false,
    }
}

/// A list SABnzbd gives as a list or as one comma-separated text.
fn list(value: &Value) -> Vec<String> {
    match value {
        Value::Array(items) => items.iter().map(text).filter(|s| !s.is_empty()).collect(),
        Value::String(s) => s.split(',').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()).collect(),
        _ => Vec::new(),
    }
}

#[derive(Debug)]
struct Category {
    name: String,
    dir: String,
    full_path: String,
}

#[derive(Debug, Deserialize)]
struct Version {
    #[serde(default)]
    version: String,
}

impl Sabnzbd {
    fn request(&self, mode: &str) -> Result<Request> {
        let mut request =
            Request::get(&format!("{}/api", self.base)).map_err(request_error)?.query(&[("mode", mode)]);
        request = if self.settings.api_key.is_empty() {
            request
                .query(&[("ma_username", &self.settings.username), ("ma_password", &self.settings.password)])
        } else {
            request.query(&[("apikey", &self.settings.api_key)])
        };
        request.header("Accept", "application/json").map_err(request_error)
    }

    /// Sends a request and reads the answer, refusing an error SABnzbd reports in the body.
    async fn call(&self, request: Request, change: Option<&str>) -> Result<String> {
        let request = request.query(&[("output", "json")]);
        let connection = &self.context.connection;
        let response = match change {
            Some(what) => connection.change(what, request).await?,
            None => connection.read(request).await?,
        };
        let body = connection.text(response).await?;
        if let Ok(Value::Object(map)) = serde_json::from_str::<Value>(&body) {
            let failed = map
                .get("status")
                .is_some_and(|s| matches!(s, Value::Bool(false)) || s.as_str() == Some("false"));
            if failed {
                let error = map.get("error").map(text).unwrap_or_default();
                return Err(self.error(&error));
            }
        } else if body.trim_start().to_ascii_lowercase().starts_with("error") {
            return Err(self.error(body.trim().trim_start_matches("error:").trim()));
        }
        Ok(body)
    }

    fn error(&self, message: &str) -> Error {
        if message.to_ascii_lowercase().contains("api key") {
            self.context.connection.refused(message)
        } else {
            self.context.connection.error(format!("reported an error: {message}"))
        }
    }

    async fn json(&self, request: Request) -> Result<Value> {
        let body = self.call(request, None).await?;
        serde_json::from_str(&body).map_err(|e| {
            self.context.connection.error(format!("answered with something that could not be read: {e}"))
        })
    }

    async fn version(&self) -> Result<String> {
        let body = self.call(self.request("version")?, None).await?;
        Ok(serde_json::from_str::<Version>(&body).map(|v| v.version).unwrap_or_default())
    }

    /// Major, minor and patch of a version text; `develop` counts as 3.0.0.
    fn parse_version(raw: &str) -> Option<(u32, u32, u32)> {
        if raw.eq_ignore_ascii_case("develop") {
            return Some((3, 0, 0));
        }
        let re = regex::Regex::new(r"^(\d+)\.(\d+)\.(\d+|x)").ok()?;
        let caps = re.captures(raw.trim())?;
        let n = |i: usize| caps.get(i).and_then(|m| m.as_str().replace('x', "0").parse().ok());
        Some((n(1)?, n(2)?, n(3)?))
    }

    async fn config(&self) -> Result<Value> {
        let value = self.json(self.request("get_config")?).await?;
        Ok(value.get("config").cloned().unwrap_or(Value::Null))
    }

    async fn categories(&self, config: &Value) -> Result<Vec<Category>> {
        let misc = &config["misc"];
        let mut complete = text(&misc["complete_dir"]);
        if paths::kind(&complete) == paths::PathKind::Unknown {
            let version = self.version().await.ok().and_then(|v| Self::parse_version(&v));
            if version.is_some_and(|v| v >= (2, 0, 0)) {
                let status = self.json(self.request("fullstatus")?.query(&[("skip_dashboard", "1")])).await?;
                complete = text(&status["status"]["completedir"]);
            } else {
                let queue =
                    self.json(self.request("queue")?.query(&[("start", "0"), ("limit", "1")])).await?;
                complete = paths::join(&text(&queue["queue"]["my_home"]), &complete);
            }
        }
        let mut out = Vec::new();
        if let Value::Array(categories) = &config["categories"] {
            for category in categories {
                let dir = text(&category["dir"]);
                let relative = dir.trim_end_matches('*');
                let full_path = if paths::kind(relative) == paths::PathKind::Unknown {
                    paths::join(&complete, relative)
                } else {
                    paths::clean(relative)
                };
                out.push(Category { name: text(&category["name"]), dir, full_path });
            }
        }
        Ok(out)
    }

    /// Whether a download is filed where one of Mediarr's can be. What is sent without a
    /// category gets SABnzbd's default one, which the queue and the history name differently.
    fn takes(&self, category: &str) -> bool {
        let categories = &self.settings.category;
        let wanted = categories.set_values();
        wanted.is_empty()
            || wanted.iter().any(|c| c.eq_ignore_ascii_case(category))
            || (categories.any_blank()
                && ["", "*", "None", "Default"].iter().any(|name| name.eq_ignore_ascii_case(category)))
    }

    async fn queue(&self) -> Result<Vec<ClientItem>> {
        let value = self.json(self.request("queue")?.query(&[("start", "0"), ("limit", "0")])).await?;
        let queue = &value["queue"];
        let paused = flag(&queue["paused"]);
        let mut out = Vec::new();
        if let Value::Array(slots) = &queue["slots"] {
            for slot in slots {
                let status = text(&slot["status"]);
                if status == "Deleted" {
                    continue;
                }
                let mut title = text(&slot["filename"]);
                let mut item = ClientItem::new(text(&slot["nzo_id"]), String::new(), ItemStatus::Downloading);
                item.category = Some(text(&slot["cat"]));
                item.total_size = (number(&slot["mb"]) * 1024.0 * 1024.0) as i64;
                item.remaining_size = (number(&slot["mbleft"]) * 1024.0 * 1024.0) as i64;
                item.remaining_time = time_left(&text(&slot["timeleft"]));
                item.can_be_removed = true;
                item.can_move_files = true;
                let forced =
                    text(&slot["priority"]).eq_ignore_ascii_case("force") || text(&slot["priority"]) == "2";
                if (paused && !forced) || status == "Paused" {
                    item.status = ItemStatus::Paused;
                    item.remaining_time = None;
                } else if matches!(status.as_str(), "Queued" | "Grabbing" | "Propagating") {
                    item.status = ItemStatus::Queued;
                }
                if let Some(rest) = title.strip_prefix("ENCRYPTED /") {
                    title = rest.to_string();
                    item.is_encrypted = true;
                }
                item.title = title;
                out.push(item);
            }
        }
        Ok(out)
    }

    /// The newest finished downloads of each category. They are asked for one category at a
    /// time, or the limit would be used up by what others finish in SABnzbd.
    async fn history(&self) -> Result<Vec<ClientItem>> {
        let categories = &self.settings.category;
        let mut asked: Vec<Option<String>> = Vec::new();
        for category in categories.set_values() {
            // SABnzbd compares letter by letter, and keeps its categories in small letters.
            asked.push(Some(category.to_lowercase()));
        }
        if asked.is_empty() {
            asked.push(None);
        } else if categories.any_blank() {
            asked.push(Some("*".into()));
        }
        let limit = self.history_limit();
        let mut out: Vec<ClientItem> = Vec::new();
        for category in asked {
            let filter = category.as_deref().map(|name| ("category", name));
            for item in self.history_of(filter, limit).await? {
                if !out.iter().any(|known| known.download_id == item.download_id) {
                    out.push(item);
                }
            }
        }
        Ok(out)
    }

    /// The finished ones among these downloads, whatever category they are filed under.
    async fn history_of_ids(&self, ids: &[&String]) -> Result<Vec<ClientItem>> {
        let limit = self.history_limit().max(IDS_AT_ONCE);
        let mut out = Vec::new();
        for some in ids.chunks(IDS_AT_ONCE) {
            let named = some.iter().map(|id| id.as_str()).collect::<Vec<_>>().join(",");
            let mut found = self.history_of(Some(("nzo_ids", &named)), limit).await?;
            // An old SABnzbd does not know the filter and answers with the newest of all
            // categories: what it has under its default one is asked for by itself.
            if found.iter().any(|item| !some.contains(&&item.download_id)) {
                found.extend(self.history_of(Some(("category", "*")), limit).await?);
            }
            for item in found.into_iter().filter(|item| some.contains(&&item.download_id)) {
                if !out.iter().any(|known: &ClientItem| known.download_id == item.download_id) {
                    out.push(item);
                }
            }
        }
        Ok(out)
    }

    fn history_limit(&self) -> usize {
        self.context.handling.download_client_history_limit as usize
    }

    async fn history_of(&self, filter: Option<(&str, &str)>, limit: usize) -> Result<Vec<ClientItem>> {
        let limit = limit.to_string();
        let mut request = self.request("history")?.query(&[("start", "0"), ("limit", limit.as_str())]);
        if let Some(filter) = filter {
            request = request.query(&[filter]);
        }
        let value = self.json(request).await?;
        let mut out = Vec::new();
        if let Value::Array(slots) = &value["history"]["slots"] {
            for slot in slots {
                let status = text(&slot["status"]);
                if status == "Deleted" {
                    continue;
                }
                let title = text(&slot["name"]);
                let mut item = ClientItem::new(text(&slot["nzo_id"]), title.clone(), ItemStatus::Downloading);
                item.category = Some(text(&slot["category"]));
                item.total_size = number(&slot["bytes"]) as i64;
                item.remaining_size = 0;
                item.remaining_time = Some(0);
                let fail = text(&slot["fail_message"]);
                item.message = (!fail.is_empty()).then(|| fail.clone());
                item.can_be_removed = true;
                item.can_move_files = true;
                item.status = match status.as_str() {
                    "Failed"
                        if fail.eq_ignore_ascii_case("Unpacking failed, write error or disk is full?") =>
                    {
                        ItemStatus::Warning
                    }
                    "Failed" => ItemStatus::Failed,
                    "Completed" => ItemStatus::Completed,
                    _ => ItemStatus::Downloading,
                };
                let storage = text(&slot["storage"]);
                if let Some(local) = self.context.local_path(&self.settings.host, &storage) {
                    // The job folder, when the storage path is a file inside it.
                    let mut output = local.clone();
                    let mut parent = paths::parent(&local);
                    while let Some(folder) = parent {
                        if paths::file_name(&folder) == title {
                            output = folder.clone();
                        }
                        parent = paths::parent(&folder);
                    }
                    item.output_path = Some(output);
                }
                out.push(item);
            }
        }
        Ok(out)
    }

    fn removes_completed(config: &Value) -> bool {
        let misc = &config["misc"];
        let number = number(&misc["history_retention_number"]);
        match text(&misc["history_retention_option"]).as_str() {
            "all" => return false,
            "number-archive" | "number-delete" | "all-archive" | "all-delete" => return true,
            "days-archive" | "days-delete" => return number < 14.0,
            _ => {}
        }
        let retention = text(&misc["history_retention"]);
        if retention.is_empty() {
            return false;
        }
        if let Some(days) = retention.strip_suffix('d') {
            return days.parse::<i64>().map(|d| d < 14).unwrap_or(true);
        }
        retention != "0"
    }

    fn sorting(config: &Value, category: &str) -> Option<String> {
        let misc = &config["misc"];
        let contains = |list_value: &Value| {
            let categories = list(list_value);
            let category = if category.is_empty() { "Default" } else { category };
            categories.is_empty() || categories.iter().any(|c| c == category)
        };
        if let Value::Array(sorters) = &config["sorters"]
            && sorters.iter().any(|s| flag(&s["is_active"]) && contains(&s["sort_cats"]))
        {
            return Some("Sorting".into());
        }
        if flag(&misc["enable_tv_sorting"]) && contains(&misc["tv_categories"]) {
            return Some("TV".into());
        }
        if flag(&misc["enable_movie_sorting"]) && contains(&misc["movie_categories"]) {
            return Some("Movie".into());
        }
        if flag(&misc["enable_date_sorting"]) && contains(&misc["date_categories"]) {
            return Some("Date".into());
        }
        None
    }
}

#[async_trait::async_trait]
impl DownloadClient for Sabnzbd {
    async fn add(&self, request: &AddRequest<'_>) -> Result<String> {
        let Payload::Nzb { file_name, bytes } = &request.payload else {
            return Err(Error::Unsupported("SABnzbd downloads from usenet only".into()));
        };
        let category = self.settings.category.text(request.media_type);
        let priority = priority_number(priority_for(
            &self.settings.recent_priority,
            &self.settings.older_priority,
            request,
        ));
        let http = Request::post(&format!("{}/api", self.base)).map_err(request_error)?.query(&[
            ("mode", "addfile"),
            ("cat", category),
            ("priority", priority),
        ]);
        let http = if self.settings.api_key.is_empty() {
            http.query(&[("ma_username", &self.settings.username), ("ma_password", &self.settings.password)])
        } else {
            http.query(&[("apikey", &self.settings.api_key)])
        };
        let http = Multipart::new().file("name", file_name, "application/x-nzb", bytes).attach(http)?;
        let body = match self.call(http, Some("adding an NZB")).await {
            Ok(body) => body,
            // SABnzbd can take the NZB and answer too late: then its queue has the job.
            Err(error @ Error::Unreachable { .. }) => {
                let name = file_name.strip_suffix(".nzb").unwrap_or(file_name);
                let queue = self.queue().await.unwrap_or_default();
                return queue
                    .into_iter()
                    .find(|job| job.title == name)
                    .map(|job| job.download_id)
                    .ok_or(error);
            }
            Err(error) => return Err(error),
        };
        let ids = serde_json::from_str::<Value>(&body).ok().map(|v| list(&v["nzo_ids"])).unwrap_or_default();
        ids.into_iter()
            .next()
            .ok_or_else(|| Error::ReleaseRejected("SABnzbd refused the NZB without saying why".into()))
    }

    async fn items(&self) -> Result<Vec<ClientItem>> {
        self.items_and(&[]).await
    }

    /// SABnzbd files what is sent with a category it does not have under its default one, and a
    /// script of its own or a person can file a download anew.
    async fn items_and(&self, sent: &[String]) -> Result<Vec<ClientItem>> {
        let mut all = self.queue().await?;
        all.extend(self.history().await?);
        let missing: Vec<&String> =
            sent.iter().filter(|id| !all.iter().any(|item| item.download_id == **id)).collect();
        let elsewhere = self.history_of_ids(&missing).await?;
        all.extend(elsewhere);
        let ours = |item: &ClientItem| {
            self.takes(item.category.as_deref().unwrap_or("")) || sent.contains(&item.download_id)
        };
        Ok(all.into_iter().filter(ours).collect())
    }

    async fn remove(&self, item: &ClientItem, delete_data: bool) -> Result<()> {
        let in_queue = self.queue().await?.iter().any(|q| q.download_id == item.download_id);
        let delete_files = if delete_data { "1" } else { "0" };
        if in_queue {
            let request = self.request("queue")?.query(&[
                ("name", "delete"),
                ("del_files", delete_files),
                ("value", &item.download_id),
            ]);
            self.call(request, Some("removing a download from the queue")).await?;
            return Ok(());
        }
        if delete_data
            && item.status == ItemStatus::Completed
            && let Some(path) = &item.output_path
        {
            self.context.connection.may_change("deleting downloaded files")?;
            let shared = self.status().await?.output_root_folders;
            super::folder::delete_path(&self.context, std::path::Path::new(path), &shared).await?;
        }
        let archive = if item.status == ItemStatus::Failed { "0" } else { "1" };
        let request = self.request("history")?.query(&[
            ("name", "delete"),
            ("del_files", delete_files),
            ("value", &item.download_id),
            ("archive", archive),
        ]);
        self.call(request, Some("removing a download from the history")).await?;
        Ok(())
    }

    async fn status(&self) -> Result<ClientStatus> {
        let config = self.config().await?;
        let categories = self.categories(&config).await?;
        let mut status = ClientStatus {
            is_localhost: is_localhost(&self.settings.host),
            removes_completed_downloads: Self::removes_completed(&config),
            ..Default::default()
        };
        let mut wanted: Vec<&str> = self.settings.category.set_values();
        if wanted.is_empty() || self.settings.category.any_blank() {
            wanted.push("*");
        }
        for name in wanted {
            let category = categories
                .iter()
                .find(|c| c.name == name)
                .or_else(|| categories.iter().find(|c| c.name == "*"));
            if let Some(category) = category {
                if status.sorting_mode.is_none() {
                    status.sorting_mode = Self::sorting(&config, name);
                }
                let local = self.context.remap.to_local(&self.settings.host, &category.full_path);
                if !status.output_root_folders.contains(&local) {
                    status.output_root_folders.push(local);
                }
            }
        }
        Ok(status)
    }

    async fn test(&self) -> Vec<TestFailure> {
        let mut failures = Vec::new();
        let raw = match self.version().await {
            Ok(raw) => raw,
            Err(error) => return vec![TestFailure::from_error(&error)],
        };
        match Self::parse_version(&raw) {
            None => failures.push(TestFailure::error(
                None,
                format!("SABnzbd gave a version that could not be read: {raw}"),
            )),
            Some(_) if raw.eq_ignore_ascii_case("develop") => failures.push(
                TestFailure::warning(None, "SABnzbd is a development version; version 3.0.0 is assumed")
                    .detail("Features newer than 3.0.0 may not be used."),
            ),
            Some((major, minor, _)) if major == 0 && minor < 7 => {
                failures.push(TestFailure::error(
                    Some("host"),
                    format!("SABnzbd 0.7.0 or later is needed; this is {raw}"),
                ));
            }
            Some(_) => {}
        }
        let config = match self.config().await {
            Ok(config) => config,
            Err(error) => {
                let field = if matches!(error, Error::Authentication { .. }) { "apiKey" } else { "host" };
                failures.push(TestFailure::error(Some(field), error.to_string()));
                return failures;
            }
        };
        let version = Self::parse_version(&raw);
        if flag(&config["misc"]["pre_check"]) && version.is_some_and(|v| v < (1, 1, 0)) {
            failures.push(TestFailure::error(None, "Disable 'Check before download' in SABnzbd").detail(
                "With it on, SABnzbd 1.0 and earlier do not report the download until it is checked.",
            ));
        }
        let categories = match self.categories(&config).await {
            Ok(categories) => categories,
            Err(error) => {
                failures.push(TestFailure::from_error(&error));
                return failures;
            }
        };
        for name in self.settings.category.set_values() {
            match categories.iter().find(|c| c.name == name) {
                Some(category) if category.dir.ends_with('*') => failures.push(
                    TestFailure::error(Some("category"), format!("Enable job folders for the category {name}"))
                        .detail("Mediarr needs every download in a folder of its own; a folder ending in '*' turns that off in SABnzbd."),
                ),
                Some(_) => {}
                None => failures.push(
                    TestFailure::error(Some("category"), format!("The category {name} does not exist in SABnzbd"))
                        .detail("Create it in SABnzbd's Config › Categories."),
                ),
            }
            if let Some(mode) = Self::sorting(&config, name) {
                failures.push(
                    TestFailure::error(Some("category"), format!("{mode} sorting is on for the category {name}"))
                        .detail("Turn sorting off for Mediarr's categories in SABnzbd; sorted downloads cannot be found to import."),
                );
            }
        }
        failures
    }

    async fn categories(&self) -> Result<Option<Vec<String>>> {
        let config = self.config().await?;
        Ok(Some(match &config["categories"] {
            Value::Array(categories) => categories.iter().map(|c| text(&c["name"])).collect(),
            _ => Vec::new(),
        }))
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
