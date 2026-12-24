//! The application as a whole: how it presents itself, how it serves, how it looks in the
//! browser, and how it is stopped or restarted.
//!
//! Two settings sections live here. [`HostSettings`] holds what the server itself does with
//! them (the instance name, the address it is reached at, HTTPS, the strictness of certificate
//! checks for outbound requests, cross-origin requests and framing). [`UiSettings`] holds how
//! the web interface shows dates, times and lists; the interface reads it and applies it.
//!
//! [`Lifecycle`] carries a request to shut down or restart from a command or the API to the
//! program that runs the server, which ends serving and, for a restart, starts itself again.
//!
//! [`VersionInfo`] says which version runs, how it is updated (in place, from System, Updates,
//! or by its container image or package) and what changed in it, from what the build carries.
//! The first start of a new version is announced to the notifications as an application update.

use std::sync::{Arc, LazyLock};

use mediarr_http::CertificateValidation;

use crate::commands::{CommandContext, CommandHandler, Exclusivity};
use crate::settings::{Section, SettingsStore};

pub const RESTART: &str = "Restart";
pub const SHUTDOWN: &str = "Shutdown";

/// The port HTTPS is served on unless another is chosen.
pub const DEFAULT_SSL_PORT: u16 = 7980;

/// How the server presents itself and serves.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(default, rename_all = "camelCase")]
#[schema(default)]
pub struct HostSettings {
    /// What this installation is called: in the browser's tab, in notifications and on the
    /// pages of the feeds it serves.
    pub instance_name: String,
    /// The address people and other programs reach this installation at, such as
    /// `https://media.example.org`. Links in notifications and the addresses of webhooks
    /// given to other programs are made from it. Empty: links are left out.
    pub application_url: String,
    /// Whether the web interface is opened in the default browser when Mediarr starts from a
    /// desktop session.
    pub launch_browser: bool,
    /// How strictly the certificates of HTTPS servers Mediarr talks to are checked.
    pub certificate_validation: CertificateValidation,
    /// Whether the interface and the API are also served over HTTPS, on `ssl_port`. Takes
    /// effect at the next start.
    pub enable_ssl: bool,
    pub ssl_port: u16,
    /// The certificate (PEM, the full chain) HTTPS is served with.
    pub ssl_cert_path: String,
    /// The private key of the certificate (PEM). An encrypted key (`ENCRYPTED PRIVATE KEY`)
    /// is opened with the password kept in [`HostSecrets`].
    pub ssl_key_path: String,
    /// Whether other sites' pages may call the API with an API key (cross-origin requests).
    /// Requests that rely on the sign-in cookie are never accepted from them.
    pub cors_enabled: bool,
    /// Whether other sites may show the interface inside a frame.
    pub allow_iframe_embedding: bool,
}

impl Default for HostSettings {
    fn default() -> Self {
        Self {
            instance_name: "Mediarr".into(),
            application_url: String::new(),
            launch_browser: false,
            certificate_validation: CertificateValidation::Enabled,
            enable_ssl: false,
            ssl_port: DEFAULT_SSL_PORT,
            ssl_cert_path: String::new(),
            ssl_key_path: String::new(),
            cors_enabled: false,
            allow_iframe_embedding: false,
        }
    }
}

impl HostSettings {
    /// The application URL without a trailing slash, when one is set.
    pub fn application_url(&self) -> Option<&str> {
        let url = self.application_url.trim().trim_end_matches('/');
        (!url.is_empty()).then_some(url)
    }

    /// The instance name, never empty.
    pub fn instance_name(&self) -> &str {
        let name = self.instance_name.trim();
        if name.is_empty() { "Mediarr" } else { name }
    }
}

/// The address this installation is reached at and the name it goes by can each be given
/// under Host and under Interface. Whoever reads either section gets the same answer: what
/// Host says, and where Host says nothing, what Interface says. `None`: neither says.
fn address_and_name(settings: &SettingsStore) -> (Option<String>, Option<String>) {
    let host: HostSettings = settings.stored();
    let ui: UiSettings = settings.stored();
    let url = host.application_url().map(str::to_string).or_else(|| {
        let url = ui.application_url.trim().trim_end_matches('/');
        (!url.is_empty()).then(|| url.to_string())
    });
    // The name under Host is filled in from the start; only another one says something.
    let name = [host.instance_name.trim(), ui.application_title.trim()]
        .into_iter()
        .find(|name| !name.is_empty() && *name != HostSettings::default().instance_name)
        .map(str::to_string);
    (url, name)
}

/// The password of an encrypted private key (upstream's `SslCertPassword`). Kept apart from
/// [`HostSettings`] and never given out: the API only says whether one is set.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct HostSecrets {
    pub ssl_key_password: String,
}

impl Section for HostSecrets {
    const KEY: &'static str = "hostSecrets";

    fn validate(&self) -> std::result::Result<(), String> {
        if self.ssl_key_password.chars().count() > 1024 {
            return Err("the key password must be at most 1024 characters".into());
        }
        Ok(())
    }
}

impl Section for HostSettings {
    const KEY: &'static str = "host";

    fn complete(&mut self, settings: &SettingsStore) {
        let (url, name) = address_and_name(settings);
        if let Some(url) = url {
            self.application_url = url;
        }
        if let Some(name) = name {
            self.instance_name = name;
        }
    }

    fn validate(&self) -> std::result::Result<(), String> {
        let name = self.instance_name.trim();
        if name.is_empty() || name.chars().count() > 100 {
            return Err("the instance name must be 1 to 100 characters".into());
        }
        if name.chars().any(char::is_control) {
            return Err("the instance name must be a single line of text".into());
        }
        if let Some(url) = self.application_url() {
            let parsed =
                url::Url::parse(url).map_err(|_| format!("the application URL {url:?} is not a URL"))?;
            if !matches!(parsed.scheme(), "http" | "https") || parsed.host_str().is_none() {
                return Err("the application URL must start with http:// or https:// and name a host".into());
            }
        }
        if self.enable_ssl {
            if self.ssl_port == 0 {
                return Err("HTTPS needs a port".into());
            }
            if self.ssl_cert_path.trim().is_empty() || self.ssl_key_path.trim().is_empty() {
                return Err("HTTPS needs the path of a certificate and of its key".into());
            }
        }
        Ok(())
    }
}

/// Light, dark, or as the device is set.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum UiTheme {
    #[default]
    Auto,
    Dark,
    Light,
}

/// How running times of films are written.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum RuntimeFormat {
    /// `1h 47m`.
    #[default]
    HoursMinutes,
    /// `107 mins`.
    Minutes,
}

/// How the web interface shows dates, times and lists.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(default, rename_all = "camelCase")]
#[schema(default)]
pub struct UiSettings {
    /// The theme a browser uses until the person picks one in it.
    pub theme: UiTheme,
    /// The day weeks start on in the calendar: 0 Sunday, 1 Monday.
    pub first_day_of_week: u8,
    /// The heading of each day in the calendar's week view, as a date pattern (`ddd M/D`).
    pub calendar_week_column_header: String,
    /// Dates in lists, as a pattern (`MMM D YYYY`).
    pub short_date_format: String,
    /// Dates on their own, as a pattern (`dddd, MMMM D YYYY`).
    pub long_date_format: String,
    /// Times, as a pattern (`h(:mm)a` or `HH:mm`).
    pub time_format: String,
    /// Whether recent and coming dates are written as today, yesterday, in 3 days.
    pub show_relative_dates: bool,
    /// Colours that people with colour vision deficiency tell apart.
    pub enable_color_impaired_mode: bool,
    pub movie_runtime_format: RuntimeFormat,
    /// The language and region dates and numbers are written in (`en-GB`); empty: the
    /// browser's.
    pub ui_language: String,
    /// How many rows a page of a long table shows.
    pub page_size: u32,
    /// Whether the header shows that the realtime connection is live.
    pub show_live_badge: bool,
    /// Which groups of an artist's albums are open when the artist is shown.
    pub expand_album_by_default: bool,
    pub expand_single_by_default: bool,
    #[serde(rename = "expandEPByDefault")]
    #[schema(rename = "expandEPByDefault")]
    pub expand_ep_by_default: bool,
    pub expand_broadcast_by_default: bool,
    pub expand_other_by_default: bool,
    /// The application's name in the title bar, on the sign-in page and in notifications;
    /// empty for `Mediarr`.
    pub application_title: String,
    /// The address people reach the application at (`https://media.example.org`), for the
    /// links and pictures of notifications and email; empty for the address it listens on.
    pub application_url: String,
}

impl Default for UiSettings {
    fn default() -> Self {
        Self {
            theme: UiTheme::Auto,
            first_day_of_week: 0,
            calendar_week_column_header: "ddd M/D".into(),
            short_date_format: "MMM D YYYY".into(),
            long_date_format: "dddd, MMMM D YYYY".into(),
            time_format: "h(:mm)a".into(),
            show_relative_dates: true,
            enable_color_impaired_mode: false,
            movie_runtime_format: RuntimeFormat::HoursMinutes,
            ui_language: String::new(),
            page_size: 50,
            show_live_badge: true,
            expand_album_by_default: true,
            expand_single_by_default: false,
            expand_ep_by_default: false,
            expand_broadcast_by_default: false,
            expand_other_by_default: false,
            application_title: String::new(),
            application_url: String::new(),
        }
    }
}

/// The date patterns the interface knows, as upstream offers them.
pub const SHORT_DATE_FORMATS: [&str; 6] =
    ["MMM D YYYY", "DD MMM YYYY", "MM/D/YYYY", "MM/DD/YYYY", "DD/MM/YYYY", "YYYY-MM-DD"];
pub const LONG_DATE_FORMATS: [&str; 2] = ["dddd, MMMM D YYYY", "dddd, D MMMM YYYY"];
pub const TIME_FORMATS: [&str; 2] = ["h(:mm)a", "HH:mm"];
pub const WEEK_COLUMN_HEADERS: [&str; 4] = ["ddd M/D", "ddd MM/DD", "ddd D/M", "ddd DD/MM"];

impl Section for UiSettings {
    const KEY: &'static str = "ui";

    fn complete(&mut self, settings: &SettingsStore) {
        let (url, name) = address_and_name(settings);
        if let Some(url) = url {
            self.application_url = url;
        }
        if let Some(name) = name {
            self.application_title = name;
        }
    }

    fn validate(&self) -> std::result::Result<(), String> {
        let one_of = |what: &str, value: &str, known: &[&str]| {
            if known.contains(&value) {
                Ok(())
            } else {
                Err(format!("{what} must be one of {}", known.join(", ")))
            }
        };
        one_of("the short date format", &self.short_date_format, &SHORT_DATE_FORMATS)?;
        one_of("the long date format", &self.long_date_format, &LONG_DATE_FORMATS)?;
        one_of("the time format", &self.time_format, &TIME_FORMATS)?;
        one_of("the calendar's day heading", &self.calendar_week_column_header, &WEEK_COLUMN_HEADERS)?;
        if self.first_day_of_week > 1 {
            return Err("weeks start on Sunday (0) or Monday (1)".into());
        }
        if !(10..=250).contains(&self.page_size) {
            return Err("a page shows 10 to 250 rows".into());
        }
        let language = self.ui_language.trim();
        let tag = language
            .split('-')
            .all(|part| (1..=8).contains(&part.len()) && part.chars().all(|c| c.is_ascii_alphanumeric()));
        if !language.is_empty() && !tag {
            return Err(format!("{language:?} is not a language tag such as en or en-GB"));
        }
        if self.application_title.chars().count() > 100 {
            return Err("the application title is at most 100 characters".into());
        }
        let url = self.application_url.trim();
        if !url.is_empty() && !(url.starts_with("http://") || url.starts_with("https://")) {
            return Err("the application URL starts with http:// or https://".into());
        }
        if url.len() > 500 || url.contains(char::is_whitespace) {
            return Err("the application URL is an address without spaces, at most 500 characters".into());
        }
        Ok(())
    }
}

/// Puts the settings that act inside this process into effect, now and whenever they change.
pub fn apply_host_settings(settings: &HostSettings) {
    mediarr_http::set_certificate_validation(settings.certificate_validation);
}

/// What the program running the server is asked to do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum StopRequest {
    Shutdown,
    Restart,
}

/// Carries a request to shut down or restart to whoever serves the application.
#[derive(Debug, Clone)]
pub struct Lifecycle {
    sender: Arc<tokio::sync::watch::Sender<Option<StopRequest>>>,
}

impl Default for Lifecycle {
    fn default() -> Self {
        Self { sender: Arc::new(tokio::sync::watch::channel(None).0) }
    }
}

impl Lifecycle {
    /// Asks for the application to stop, or to stop and start again. The first request
    /// stands; a later one does not change it.
    pub fn request(&self, what: StopRequest) {
        self.sender.send_if_modified(|current| {
            if current.is_some() {
                return false;
            }
            *current = Some(what);
            true
        });
    }

    /// What was asked for, if anything.
    pub fn requested(&self) -> Option<StopRequest> {
        *self.sender.borrow()
    }

    /// Resolves once a stop or restart is asked for.
    pub async fn wait(&self) -> StopRequest {
        let mut receiver = self.sender.subscribe();
        loop {
            if let Some(what) = *receiver.borrow_and_update() {
                return what;
            }
            if receiver.changed().await.is_err() {
                // The sender lives as long as this value; without it nothing can be asked.
                std::future::pending::<()>().await;
            }
        }
    }
}

/// The `Restart` and `Shutdown` commands.
#[derive(Debug)]
pub struct LifecycleCommand {
    pub lifecycle: Lifecycle,
    pub what: StopRequest,
}

#[async_trait::async_trait]
impl CommandHandler for LifecycleCommand {
    fn name(&self) -> &'static str {
        match self.what {
            StopRequest::Restart => RESTART,
            StopRequest::Shutdown => SHUTDOWN,
        }
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    async fn run(&self, _ctx: &CommandContext, _body: serde_json::Value) -> Result<Option<String>, String> {
        self.lifecycle.request(self.what);
        Ok(Some(match self.what {
            StopRequest::Restart => "Mediarr is restarting".to_string(),
            StopRequest::Shutdown => "Mediarr is shutting down".to_string(),
        }))
    }
}

/// The changelog the build carries, newest version first.
pub const CHANGELOG: &str = include_str!("../../../CHANGELOG.md");

/// One version in the changelog.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ChangelogEntry {
    pub version: String,
    /// The day it was released, as written in the changelog.
    pub date: Option<String>,
    /// What was added or changed, one line each.
    pub changes: Vec<String>,
    /// Whether this is the version that runs.
    pub installed: bool,
}

/// The version that runs and how it is updated.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct VersionInfo {
    pub version: String,
    /// How this installation is updated: `external` (in place, from System, Updates),
    /// `docker` (a new image) or the package manager it came from.
    pub update_mechanism: String,
    pub changelog: Vec<ChangelogEntry>,
}

/// Reads `CHANGELOG.md`: a `## <version> (<date>)` heading per version and `- ` lines below.
pub fn changelog() -> Vec<ChangelogEntry> {
    let running = env!("CARGO_PKG_VERSION");
    let mut entries: Vec<ChangelogEntry> = Vec::new();
    for line in CHANGELOG.lines() {
        let line = line.trim_end();
        if let Some(heading) = line.strip_prefix("## ") {
            let heading = heading.trim();
            let (version, date) = match heading.split_once(' ') {
                Some((version, rest)) => {
                    (version, Some(rest.trim().trim_matches(|c| c == '(' || c == ')').to_string()))
                }
                None => (heading, None),
            };
            let version = version.trim_start_matches('v').to_string();
            entries.push(ChangelogEntry {
                installed: version == running,
                version,
                date,
                changes: Vec::new(),
            });
        } else if let Some(change) = line.trim_start().strip_prefix("- ")
            && let Some(entry) = entries.last_mut()
        {
            entry.changes.push(change.trim().to_string());
        }
    }
    entries
}

/// Whether this process runs in a container. Docker and Podman leave a file in the
/// container's root; Kubernetes, with whatever runtime, tells a pod where its API is.
pub fn in_container() -> bool {
    ["/.dockerenv", "/run/.containerenv"].iter().any(|mark| std::path::Path::new(mark).exists())
        || std::env::var_os("KUBERNETES_SERVICE_HOST").is_some()
}

/// How this build is updated, from how it was packaged: `MEDIARR_PACKAGE`, set in the
/// environment Mediarr runs in, as the container image does, or when the package is built.
pub fn update_mechanism() -> &'static str {
    static PACKAGE: LazyLock<String> = LazyLock::new(|| {
        let set = std::env::var("MEDIARR_PACKAGE").ok().filter(|name| !name.trim().is_empty());
        set.or_else(|| option_env!("MEDIARR_PACKAGE").map(str::to_string))
            .map(|name| name.trim().to_string())
            .unwrap_or_else(|| "external".to_string())
    });
    if in_container() { "docker" } else { &PACKAGE }
}

pub fn version_info() -> VersionInfo {
    VersionInfo {
        version: env!("CARGO_PKG_VERSION").to_string(),
        update_mechanism: update_mechanism().to_string(),
        changelog: changelog(),
    }
}

/// Where the version that ran last is remembered.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct LastRun {
    pub version: String,
}

impl Section for LastRun {
    const KEY: &'static str = "lastRun";
}

/// What the announcements remember: the version this installation was updated from, and the
/// announcements dismissed (upstream Bazarr's announcements).
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AnnouncementState {
    /// The version that ran before the last update; empty when there was none.
    pub updated_from: String,
    /// The announcements dismissed, by their hash.
    pub dismissed: Vec<String>,
}

impl Section for AnnouncementState {
    const KEY: &'static str = "announcements";
}

/// Something the installation has to say once (upstream Bazarr's announcements): what changed
/// in each version since the one it was updated from, from the changelog the build carries.
#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Announcement {
    /// What it is known by, for dismissing it.
    pub hash: String,
    pub text: String,
    /// The lines below the text.
    pub details: Vec<String>,
    /// The day it is of, as written in the changelog.
    pub date: Option<String>,
    pub dismissed: bool,
}

/// The announcements, dismissed ones included.
pub fn announcements(settings: &SettingsStore) -> Vec<Announcement> {
    let state: AnnouncementState = settings.get();
    if state.updated_from.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for entry in changelog() {
        if entry.version == state.updated_from {
            break;
        }
        let hash = format!("update-{}", entry.version);
        out.push(Announcement {
            dismissed: state.dismissed.contains(&hash),
            hash,
            text: format!("What changed in Mediarr {}", entry.version),
            details: entry.changes,
            date: entry.date,
        });
    }
    out
}

/// Dismisses an announcement, so it is no longer shown as new.
pub async fn dismiss_announcement(settings: &SettingsStore, hash: &str) -> crate::Result<()> {
    if !announcements(settings).iter().any(|a| a.hash == hash) {
        return Err(crate::Error::not_found(format!("announcement {hash}")));
    }
    let mut state: AnnouncementState = settings.get();
    if !state.dismissed.iter().any(|d| d == hash) {
        state.dismissed.push(hash.to_string());
        settings.set(&state).await?;
    }
    Ok(())
}

/// Remembers the version that runs and, when it is not the one that ran before, announces
/// the update. A first start is not an update.
pub async fn note_version(settings: &SettingsStore, events: &crate::EventBus) -> crate::Result<()> {
    let running = env!("CARGO_PKG_VERSION");
    let last: LastRun = settings.get();
    if last.version == running {
        return Ok(());
    }
    settings.set(&LastRun { version: running.to_string() }).await?;
    if !last.version.is_empty() {
        settings
            .set(&AnnouncementState { updated_from: last.version.clone(), dismissed: Vec::new() })
            .await?;
        tracing::info!(previous = %last.version, version = running, "Mediarr was updated");
        events.announce(crate::announce::Body::ApplicationUpdate {
            message: format!("Mediarr was updated from {} to {running}", last.version),
            previous_version: last.version,
            new_version: running.to_string(),
        });
    }
    Ok(())
}
