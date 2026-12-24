//! Reading an install over its HTTP API: GET requests with the API key, nothing else.
//!
//! The client is the one [`mediarr_http::HttpClient::for_import_sources`] builds: every
//! install of the plan is guarded with its read allowlist, so a request that is not a known
//! read never leaves the process.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::time::{Duration, Instant};

use mediarr_http::{HttpClient, Request};
use serde_json::{Value, json};

use super::{Source, SourceData};
use crate::model::SourceApp;
use crate::value as v;

/// How many records one page asks for.
const PAGE_SIZE: usize = 1000;
/// How many pages of one list are read at most: a stop for a source that never says it is done.
const MAX_PAGES: usize = 2000;

/// How long to wait before asking again for what an install could not answer: a busy one, with
/// a locked database, soon can.
const AGAIN_AFTER: [Duration; 2] = [Duration::from_secs(2), Duration::from_secs(10)];
/// A request that took longer than this to fail is not repeated.
const SOON: Duration = Duration::from_secs(60);
/// After so many failures in a row nothing is repeated any more, and an install that does not
/// even say what it is is not asked for its other titles: the import would wait for each.
const GIVE_UP_AFTER: usize = 5;

/// The largest answer that is read: the films of a very large library come in one.
const LARGEST_ANSWER: usize = 1 << 30;

/// How long one request for data may take.
const READ_LIMIT: Duration = Duration::from_secs(300);
/// How long an install has to say what it is while somebody waits for the answer: a machine
/// that drops the request would else be waited for.
pub const PROBE_LIMIT: Duration = Duration::from_secs(15);
/// The same during a run, when an install may be busy and a wait costs less than leaving it out.
const STATUS_LIMIT: Duration = Duration::from_secs(60);

/// Reports how far reading has come.
pub type Tell<'a> = &'a (dyn Fn(&str, &str, u64, u64) + Send + Sync);

/// Why a request brought nothing.
struct Failure {
    message: String,
    /// Whether asking again may help.
    passing: bool,
}

impl Failure {
    fn lasting(message: impl Into<String>) -> Self {
        Self { message: message.into(), passing: false }
    }

    fn passing(message: impl Into<String>) -> Self {
        Self { message: message.into(), passing: true }
    }
}

/// The way to one install's API.
#[derive(Debug, Clone)]
pub struct Api {
    client: HttpClient,
    base: String,
    api_key: String,
    app: SourceApp,
    /// How many reads in a row have failed.
    failed: Arc<AtomicUsize>,
}

impl Api {
    pub fn new(client: HttpClient, source: &Source) -> Result<Self, String> {
        let url = source.url.as_deref().ok_or("the install has no address")?;
        let parsed = url::Url::parse(url.trim()).map_err(|_| format!("{url:?} is not an address"))?;
        if !matches!(parsed.scheme(), "http" | "https") || parsed.host().is_none() {
            return Err("the address must be an http or https address with a host".into());
        }
        let base = parsed.as_str().trim_end_matches('/').to_string();
        let api_key =
            source.api_key.clone().filter(|k| !k.trim().is_empty()).ok_or("the install has no API key")?;
        Ok(Self {
            client,
            base,
            api_key: api_key.trim().to_string(),
            app: source.app,
            failed: Default::default(),
        })
    }

    fn url(&self, path: &str) -> String {
        format!("{}{}{}", self.base, self.app.api_base(), path)
    }

    /// GETs a path below the application's API and reads the answer as JSON. What fails for
    /// the moment is asked for again.
    pub async fn get(&self, path: &str, query: &[(&str, String)]) -> Result<Value, String> {
        let mut waits = AGAIN_AFTER.iter();
        loop {
            let started = Instant::now();
            let failure = match self.ask(path, query, READ_LIMIT).await {
                Ok(value) => {
                    self.failed.store(0, Relaxed);
                    return Ok(value);
                }
                Err(failure) => failure,
            };
            let again =
                failure.passing && started.elapsed() < SOON && self.failed.load(Relaxed) < GIVE_UP_AFTER;
            match waits.next().filter(|_| again) {
                Some(wait) => tokio::time::sleep(*wait).await,
                None => {
                    self.failed.fetch_add(1, Relaxed);
                    return Err(failure.message);
                }
            }
        }
    }

    async fn ask(&self, path: &str, query: &[(&str, String)], limit: Duration) -> Result<Value, Failure> {
        let header = match self.app {
            SourceApp::Bazarr => "X-API-KEY",
            _ => "X-Api-Key",
        };
        let request = Request::get(&self.url(path))
            .and_then(|r| r.header(header, &self.api_key))
            .and_then(|r| r.header("Accept", "application/json"))
            .map_err(|e| Failure::lasting(e.to_string()))?
            .query(query)
            .timeout(limit)
            .largest_answer(LARGEST_ANSWER);
        let response = self
            .client
            .execute(request)
            .await
            .map_err(|e| Failure { passing: !e.is_refused(), message: e.to_string() })?;
        let status = response.status();
        if status.as_u16() == 401 || status.as_u16() == 403 {
            return Err(Failure::lasting(format!("the install refused the API key ({status})")));
        }
        if status.as_u16() == 404 {
            return Err(Failure::lasting(format!("{path} does not exist at this install ({status})")));
        }
        if !status.is_success() {
            let passing = status.is_server_error() || matches!(status.as_u16(), 408 | 429);
            return Err(Failure { message: format!("{path} answered {status}"), passing });
        }
        let text = response.text().await.map_err(|e| Failure::passing(e.to_string()))?;
        serde_json::from_str(&text).map_err(|_| Failure::lasting(format!("{path} did not answer with JSON")))
    }

    async fn list(&self, path: &str, query: &[(&str, String)]) -> Result<Vec<Value>, String> {
        match self.get(path, query).await? {
            Value::Array(items) => Ok(items),
            Value::Object(obj) => {
                match obj.get("records").or_else(|| obj.get("data")).or_else(|| obj.get("results")) {
                    Some(Value::Array(items)) => Ok(items.clone()),
                    _ => Ok(vec![Value::Object(obj)]),
                }
            }
            _ => Err(format!("{path} did not answer with a list")),
        }
    }

    /// A list the Servarr applications page with `page` and `pageSize`.
    async fn servarr_pages(&self, path: &str) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        for page in 1..=MAX_PAGES {
            let answer = self
                .get(
                    path,
                    &[
                        ("page", page.to_string()),
                        ("pageSize", PAGE_SIZE.to_string()),
                        ("sortKey", "date".into()),
                        ("sortDirection", "ascending".into()),
                    ],
                )
                .await?;
            let records = v::arr(&answer, "records").to_vec();
            let total = v::i(&answer, "totalRecords").unwrap_or(0) as usize;
            let got = records.len();
            out.extend(records);
            if got < PAGE_SIZE || out.len() >= total {
                break;
            }
        }
        Ok(out)
    }

    /// A list Bazarr pages with `start` and `length`.
    async fn bazarr_pages(&self, path: &str) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        for page in 0..MAX_PAGES {
            let answer = self
                .get(path, &[("start", (page * PAGE_SIZE).to_string()), ("length", PAGE_SIZE.to_string())])
                .await?;
            let records = v::arr(&answer, "data").to_vec();
            let total = v::i(&answer, "total").unwrap_or(0) as usize;
            let got = records.len();
            out.extend(records);
            if got < PAGE_SIZE || out.len() >= total {
                break;
            }
        }
        Ok(out)
    }

    /// A list Jellyseerr and Overseerr page with `take` and `skip`.
    async fn seerr_pages(&self, path: &str, extra: &[(&str, String)]) -> Result<Vec<Value>, String> {
        let mut out = Vec::new();
        let take = 100usize;
        for page in 0..MAX_PAGES {
            let mut query: Vec<(&str, String)> =
                vec![("take", take.to_string()), ("skip", (page * take).to_string())];
            query.extend(extra.iter().cloned());
            let answer = self.get(path, &query).await?;
            let records = v::arr(&answer, "results").to_vec();
            let total = v::at(&answer, &["pageInfo", "results"]).and_then(v::as_i64).unwrap_or(0) as usize;
            let got = records.len();
            out.extend(records);
            if got < take || out.len() >= total {
                break;
            }
        }
        Ok(out)
    }

    /// What the install says about itself: its name and version. It is given `limit` to say so.
    pub async fn status(&self, limit: Duration) -> Result<(Option<String>, Option<String>), String> {
        let path = match self.app {
            SourceApp::Bazarr => "/system/status",
            SourceApp::Jellyseerr | SourceApp::Overseerr => "/status",
            _ => "/system/status",
        };
        let answer = self.ask(path, &[], limit).await.map_err(|failure| failure.message)?;
        let data = v::get(&answer, "data").cloned().unwrap_or(answer);
        let name =
            v::s(&data, "appName").or_else(|| v::s(&data, "instanceName")).or_else(|| match self.app {
                SourceApp::Bazarr => Some("Bazarr".into()),
                SourceApp::Jellyseerr | SourceApp::Overseerr => Some(self.app.label().into()),
                _ => None,
            });
        let version = v::s(&data, "version").or_else(|| v::s(&data, "bazarr_version"));
        Ok((name, version))
    }
}

/// Reads one list into `data`; a failure is noted and the rest goes on.
async fn take_list(
    api: &Api,
    data: &mut SourceData,
    kind: &'static str,
    path: &str,
    query: &[(&str, String)],
) {
    match api.list(path, query).await {
        Ok(items) => data.put(kind, items),
        Err(e) => data.problem(kind, e),
    }
}

async fn take_object(api: &Api, data: &mut SourceData, kind: &'static str, path: &str) {
    match api.get(path, &[]).await {
        Ok(value) => data.set(kind, value),
        Err(e) => data.problem(kind, e),
    }
}

/// Reads the lists of every title, each by its own requests with the title's id as `param`. Of
/// a title one of them fails for, nothing is kept: with half of it, its files would seem to
/// belong to nothing.
async fn take_of_titles(
    api: &Api,
    data: &mut SourceData,
    param: &str,
    lists: &[(&'static str, &str)],
    tell: Tell<'_>,
) {
    let key = data.key.clone();
    let ids: Vec<i64> = data.list("title").iter().filter_map(|t| v::i(t, "id")).collect();
    let total = ids.len() as u64;
    let mut in_a_row = 0;
    let mut gone = false;
    for (n, id) in ids.into_iter().enumerate() {
        tell(&key, "item", n as u64, total);
        if in_a_row == GIVE_UP_AFTER {
            in_a_row = 0;
            gone = api.status(STATUS_LIMIT).await.is_err();
        }
        if gone {
            data.incomplete.insert(id, "the install did not answer any more".into());
            continue;
        }
        let mut read = Vec::new();
        let mut failure = None;
        for (kind, path) in lists {
            match api.list(path, &[(param, id.to_string())]).await {
                Ok(items) => read.push((*kind, items)),
                Err(e) => {
                    failure = Some(e);
                    break;
                }
            }
        }
        match failure {
            None => {
                in_a_row = 0;
                read.into_iter().for_each(|(kind, items)| data.put(kind, items));
            }
            Some(e) => {
                in_a_row += 1;
                data.incomplete.insert(id, e);
            }
        }
    }
}

/// Reads everything the importer uses from an install.
pub async fn read(api: &Api, source: &Source, tell: Tell<'_>) -> SourceData {
    let mut data = SourceData {
        key: source.key.clone(),
        app: Some(source.app),
        instance: source.instance.clone(),
        ..Default::default()
    };
    match api.status(STATUS_LIMIT).await {
        Ok((_, version)) => data.version = version,
        Err(e) => {
            data.problem("connection", e);
            return data;
        }
    }
    match source.app {
        SourceApp::Radarr | SourceApp::Sonarr | SourceApp::Lidarr => {
            read_servarr(api, source.app, &mut data, tell).await
        }
        SourceApp::Prowlarr => read_prowlarr(api, &mut data, tell).await,
        SourceApp::Bazarr => read_bazarr(api, &mut data, tell).await,
        SourceApp::Jellyseerr | SourceApp::Overseerr => read_seerr(api, &mut data, tell).await,
    }
    data
}

async fn read_servarr(api: &Api, app: SourceApp, data: &mut SourceData, tell: Tell<'_>) {
    let key = data.key.clone();
    tell(&key, "settings", 0, 0);
    take_list(api, data, "tag", "/tag", &[]).await;
    take_list(api, data, "rootFolder", "/rootfolder", &[]).await;
    take_list(api, data, "qualityDefinition", "/qualitydefinition", &[]).await;
    take_list(api, data, "customFormat", "/customformat", &[]).await;
    take_list(api, data, "qualityProfile", "/qualityprofile", &[]).await;
    take_list(api, data, "delayProfile", "/delayprofile", &[]).await;
    take_list(api, data, "releaseProfile", "/releaseprofile", &[]).await;
    take_list(api, data, "indexer", "/indexer", &[]).await;
    take_list(api, data, "downloadClient", "/downloadclient", &[]).await;
    take_list(api, data, "remotePathMapping", "/remotepathmapping", &[]).await;
    take_list(api, data, "notification", "/notification", &[]).await;
    take_list(api, data, "importList", "/importlist", &[]).await;
    take_object(api, data, "naming", "/config/naming").await;
    take_object(api, data, "mediaManagement", "/config/mediamanagement").await;
    take_object(api, data, "downloadClientConfig", "/config/downloadclient").await;
    take_object(api, data, "indexerConfig", "/config/indexer").await;
    match app {
        SourceApp::Radarr => {
            take_object(api, data, "metadataConfig", "/config/metadata").await;
            take_object(api, data, "uiConfig", "/config/ui").await;
        }
        SourceApp::Lidarr => take_object(api, data, "metadataConfig", "/config/metadataprovider").await,
        _ => {}
    }
    match app {
        SourceApp::Radarr => {
            take_list(api, data, "importListExclusion", "/exclusions", &[]).await;
            tell(&key, "title", 0, 0);
            take_list(api, data, "title", "/movie", &[]).await;
            let files: Vec<Value> = data
                .list("title")
                .iter()
                .filter_map(|movie| {
                    let file = v::get(movie, "movieFile")?;
                    let mut file = file.clone();
                    if v::i(&file, "movieId").is_none()
                        && let (Some(obj), Some(id)) = (file.as_object_mut(), v::i(movie, "id"))
                    {
                        obj.insert("movieId".into(), json!(id));
                    }
                    Some(file)
                })
                .collect();
            data.put("mediaFile", files);
            match api.list("/collection", &[]).await {
                Ok(items) => data.put("collection", items),
                // Older versions have none.
                Err(e) if e.contains("does not exist") => {}
                Err(e) => data.problem("collection", e),
            }
        }
        SourceApp::Sonarr => {
            take_list(api, data, "importListExclusion", "/importlistexclusion", &[]).await;
            if let Ok(profiles) = api.list("/languageprofile", &[]).await {
                data.put("languageProfile", profiles);
            }
            tell(&key, "title", 0, 0);
            take_list(api, data, "title", "/series", &[]).await;
            let lists = [("episode", "/episode"), ("mediaFile", "/episodefile")];
            take_of_titles(api, data, "seriesId", &lists, tell).await;
        }
        SourceApp::Lidarr => {
            take_list(api, data, "importListExclusion", "/importlistexclusion", &[]).await;
            take_list(api, data, "metadataProfile", "/metadataprofile", &[]).await;
            tell(&key, "title", 0, 0);
            take_list(api, data, "title", "/artist", &[]).await;
            let lists = [("album", "/album"), ("track", "/track"), ("mediaFile", "/trackfile")];
            take_of_titles(api, data, "artistId", &lists, tell).await;
        }
        _ => {}
    }
    tell(&key, "history", 0, 0);
    match api.servarr_pages("/history").await {
        Ok(items) => data.put("history", items),
        Err(e) => data.problem("history", e),
    }
    match api.servarr_pages("/blocklist").await {
        Ok(items) => data.put("blocklist", items),
        Err(e) => data.problem("blocklist", e),
    }
}

async fn read_prowlarr(api: &Api, data: &mut SourceData, tell: Tell<'_>) {
    tell(&data.key.clone(), "indexer", 0, 0);
    take_list(api, data, "tag", "/tag", &[]).await;
    take_list(api, data, "appProfile", "/appprofile", &[]).await;
    take_list(api, data, "indexerProxy", "/indexerproxy", &[]).await;
    take_list(api, data, "indexer", "/indexer", &[]).await;
    take_list(api, data, "downloadClient", "/downloadclient", &[]).await;
    take_list(api, data, "notification", "/notification", &[]).await;
}

async fn read_bazarr(api: &Api, data: &mut SourceData, tell: Tell<'_>) {
    let key = data.key.clone();
    tell(&key, "subtitleSettings", 0, 0);
    take_object(api, data, "subtitleSettings", "/system/settings").await;
    match api.get("/system/languages/profiles", &[]).await {
        Ok(Value::Array(items)) => data.put("subtitleProfile", items),
        Ok(other) => data.put("subtitleProfile", v::arr(&other, "data").to_vec()),
        Err(e) => data.problem("subtitleProfile", e),
    }
    match api.get("/system/languages", &[]).await {
        Ok(Value::Array(items)) => data.put("language", items),
        Ok(_) => {}
        Err(e) => data.problem("language", e),
    }
    tell(&key, "subtitleTitle", 0, 0);
    for (path, of) in [("/series", "series"), ("/movies", "movie")] {
        match api.bazarr_pages(path).await {
            Ok(items) => data.put("subtitleTitle", items.into_iter().map(|t| tag_kind(t, of)).collect()),
            Err(e) => data.problem("subtitleTitle", e),
        }
    }
    tell(&key, "subtitleHistory", 0, 0);
    match api.bazarr_pages("/episodes/history").await {
        Ok(items) => data.put("subtitleHistory", items.into_iter().map(|h| tag_kind(h, "episode")).collect()),
        Err(e) => data.problem("subtitleHistory", e),
    }
    match api.bazarr_pages("/movies/history").await {
        Ok(items) => data.put("subtitleHistory", items.into_iter().map(|h| tag_kind(h, "movie")).collect()),
        Err(e) => data.problem("subtitleHistory", e),
    }
    bazarr_history_paths(api, data).await;
}

/// How many films or episodes one request asks Bazarr about.
const BAZARR_IDS: usize = 100;

/// Bazarr's history does not say which file a line is about; its lists of films and episodes
/// do, by the ids the history has.
async fn bazarr_history_paths(api: &Api, data: &mut SourceData) {
    for (of, id_field, path, param) in [
        ("movie", "radarrId", "/movies", "radarrid[]"),
        ("episode", "sonarrEpisodeId", "/episodes", "episodeid[]"),
    ] {
        let wanted: BTreeSet<i64> = data
            .list("subtitleHistory")
            .iter()
            .filter(|h| v::text(h, "_of") == of)
            .filter_map(|h| v::i(h, id_field))
            .collect();
        let wanted: Vec<i64> = wanted.into_iter().collect();
        let mut paths: HashMap<i64, String> = HashMap::new();
        for ids in wanted.chunks(BAZARR_IDS) {
            let query: Vec<(&str, String)> = ids.iter().map(|id| (param, id.to_string())).collect();
            match api.list(path, &query).await {
                Ok(items) => paths.extend(
                    items.iter().filter_map(|item| Some((v::i(item, id_field)?, v::s(item, "path")?))),
                ),
                Err(e) => {
                    data.problem("subtitleHistory", e);
                    break;
                }
            }
        }
        let Some(history) = data.lists.get_mut("subtitleHistory") else { return };
        for record in history.iter_mut().filter(|h| v::text(h, "_of") == of) {
            if let Some(found) = v::i(record, id_field).and_then(|id| paths.get(&id))
                && let Some(obj) = record.as_object_mut()
            {
                obj.insert("video_path".into(), json!(found));
            }
        }
    }
}

/// Marks a Bazarr history record with what it is of.
pub fn tag_kind(mut record: Value, kind: &str) -> Value {
    if let Some(obj) = record.as_object_mut() {
        obj.insert("_of".into(), json!(kind));
    }
    record
}

/// The ways Seerr sends notifications.
const SEERR_AGENTS: &[&str] = &[
    "email",
    "discord",
    "slack",
    "telegram",
    "pushover",
    "pushbullet",
    "gotify",
    "ntfy",
    "lunasea",
    "webhook",
    "webpush",
];

async fn read_seerr(api: &Api, data: &mut SourceData, tell: Tell<'_>) {
    let key = data.key.clone();
    tell(&key, "requestSettings", 0, 0);
    take_object(api, data, "settingsMain", "/settings/main").await;
    take_object(api, data, "settingsPlex", "/settings/plex").await;
    match api.get("/settings/jellyfin", &[]).await {
        Ok(value) => data.set("settingsJellyfin", value),
        // Overseerr has no Jellyfin settings.
        Err(e) if e.contains("does not exist") => {}
        Err(e) => data.problem("settingsJellyfin", e),
    }
    match api.list("/settings/radarr", &[]).await {
        Ok(items) => data.put("seerrRadarr", items),
        Err(e) => data.problem("seerrRadarr", e),
    }
    match api.list("/settings/sonarr", &[]).await {
        Ok(items) => data.put("seerrSonarr", items),
        Err(e) => data.problem("seerrSonarr", e),
    }
    for agent in SEERR_AGENTS {
        match api.get(&format!("/settings/notifications/{agent}"), &[]).await {
            Ok(settings) if v::flag(&settings, "enabled") => {
                data.put("seerrAgent", vec![json!({ "name": agent })]);
            }
            Ok(_) => {}
            // Not every version has every kind.
            Err(e) if e.contains("does not exist") => {}
            Err(e) => data.problem("seerrAgent", e),
        }
    }
    tell(&key, "user", 0, 0);
    match api.seerr_pages("/user", &[]).await {
        Ok(users) => {
            let mut full = Vec::with_capacity(users.len());
            for user in users {
                let mut user = user;
                if let Some(id) = v::i(&user, "id")
                    && let Ok(settings) = api.get(&format!("/user/{id}/settings/main"), &[]).await
                    && let Some(obj) = user.as_object_mut()
                {
                    obj.insert("settings".into(), settings);
                }
                full.push(user);
            }
            data.put("user", full);
        }
        Err(e) => data.problem("user", e),
    }
    tell(&key, "request", 0, 0);
    match api.seerr_pages("/request", &[("filter", "all".into())]).await {
        Ok(mut items) => {
            // The seasons of a series that is all there, which only the request itself comes with.
            for request in &mut items {
                let status = if v::flag(request, "is4k") { "status4k" } else { "status" };
                if v::arr(request, "seasons").is_empty()
                    || v::at(request, &["media", status]).and_then(v::as_i64) != Some(5)
                {
                    continue;
                }
                if let Some(id) = v::i(request, "id")
                    && let Ok(whole) = api.get(&format!("/request/{id}"), &[]).await
                    && let Some(seasons) = v::at(&whole, &["media", "seasons"])
                    && let Some(Value::Object(media)) = request.get_mut("media")
                {
                    media.insert("seasons".into(), seasons.clone());
                }
            }
            data.put("request", items);
        }
        Err(e) => data.problem("request", e),
    }
    tell(&key, "issue", 0, 0);
    match api.seerr_pages("/issue", &[("filter", "all".into())]).await {
        Ok(issues) => {
            let mut full = Vec::with_capacity(issues.len());
            for issue in issues {
                let detailed = match v::i(&issue, "id") {
                    Some(id) => api.get(&format!("/issue/{id}"), &[]).await.unwrap_or(issue),
                    None => issue,
                };
                full.push(detailed);
            }
            data.put("issue", full);
        }
        Err(e) => data.problem("issue", e),
    }
}
