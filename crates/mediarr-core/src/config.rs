//! Process configuration: where to listen, where to keep data, which database to use.
//!
//! Values come from three places. The command line wins over the environment, the environment
//! over the configuration file, and the file over the built-in defaults. The command line and
//! the environment arrive here already combined as [`Overrides`]; the file is `config.toml` in
//! the data directory unless another one is named.
//!
//! Everything that can be changed while the application runs is a setting stored in the
//! database (see [`crate::settings`]), not configuration.

use std::net::{IpAddr, Ipv4Addr};
use std::path::{Path, PathBuf};

use mediarr_db::DbConfig;
use mediarr_fs::Fs;

use crate::error::{Error, Result};

pub const DEFAULT_PORT: u16 = 7979;
pub const CONFIG_FILE: &str = "config.toml";
pub const DATABASE_FILE: &str = "mediarr.db";

#[derive(
    Debug,
    Clone,
    Copy,
    PartialEq,
    Eq,
    PartialOrd,
    Ord,
    Default,
    serde::Serialize,
    serde::Deserialize,
    utoipa::ToSchema,
)]
#[serde(rename_all = "lowercase")]
pub enum LogLevel {
    Trace,
    Debug,
    #[default]
    Info,
    Warn,
    Error,
}

impl LogLevel {
    pub fn as_str(self) -> &'static str {
        match self {
            LogLevel::Trace => "trace",
            LogLevel::Debug => "debug",
            LogLevel::Info => "info",
            LogLevel::Warn => "warn",
            LogLevel::Error => "error",
        }
    }
}

impl std::str::FromStr for LogLevel {
    type Err = String;

    fn from_str(s: &str) -> std::result::Result<Self, String> {
        match s.trim().to_ascii_lowercase().as_str() {
            "trace" => Ok(LogLevel::Trace),
            "debug" => Ok(LogLevel::Debug),
            "info" => Ok(LogLevel::Info),
            "warn" | "warning" => Ok(LogLevel::Warn),
            "error" => Ok(LogLevel::Error),
            other => Err(format!("{other:?} is not a log level; use trace, debug, info, warn or error")),
        }
    }
}

/// The configuration the application runs with.
#[derive(Debug, Clone, PartialEq)]
pub struct Config {
    pub bind: IpAddr,
    pub port: u16,
    /// Path prefix the application is served under behind a reverse proxy: empty, or a path
    /// that starts with `/` and does not end with one.
    pub url_base: String,
    /// Host names, besides IP addresses and `localhost`, that the server answers to. `*`
    /// accepts any name.
    pub allowed_hosts: Vec<String>,
    pub data_dir: PathBuf,
    pub database: DatabaseChoice,
    pub log_level: LogLevel,
    pub safe_mode: bool,
    /// How many commands may run at once.
    pub workers: usize,
    /// Sign-in values fixed by the operator, which win over the stored sign-in settings.
    pub auth: AuthConfig,
}

/// Sign-in values given on the command line, in the environment or in the configuration file.
///
/// The sign-in settings themselves are stored in the database and changed in the interface;
/// these take precedence over them, so that an installation behind a reverse proxy can be set
/// up before it is first opened, and so that an operator locked out by a broken proxy can get
/// back in by restarting with another method.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuthConfig {
    /// `none`, `basic`, `forms` or `external`; none keeps the stored method.
    pub method: Option<String>,
    /// Addresses or networks of reverse proxies whose forwarded headers are believed, added to
    /// the stored ones.
    pub trusted_proxies: Vec<String>,
    /// The header a trusted proxy names the signed-in user in; none keeps the stored one.
    pub user_header: Option<String>,
}

/// The sign-in methods [`AuthConfig::method`] can name.
pub const AUTH_METHODS: &[&str] = &["none", "basic", "forms", "external"];

/// Which database holds the application's data.
#[derive(Clone, PartialEq, Eq)]
pub enum DatabaseChoice {
    /// A SQLite file; relative paths are inside the data directory.
    Sqlite {
        path: PathBuf,
    },
    Postgres {
        url: String,
        schema: Option<String>,
    },
}

impl std::fmt::Debug for DatabaseChoice {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        // Never the connection URL: it carries the password.
        write!(f, "{}", self.to_db_config().describe())
    }
}

impl DatabaseChoice {
    pub fn to_db_config(&self) -> DbConfig {
        match self {
            DatabaseChoice::Sqlite { path } => DbConfig::Sqlite { path: path.clone() },
            DatabaseChoice::Postgres { url, schema } => {
                DbConfig::Postgres { url: url.clone(), schema: schema.clone() }
            }
        }
    }
}

/// Values given on the command line or in the environment. `None` means not given.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Overrides {
    pub config_file: Option<PathBuf>,
    pub bind: Option<IpAddr>,
    pub port: Option<u16>,
    pub url_base: Option<String>,
    pub allowed_hosts: Option<Vec<String>>,
    pub data_dir: Option<PathBuf>,
    pub postgres_url: Option<String>,
    pub postgres_schema: Option<String>,
    pub sqlite_path: Option<PathBuf>,
    pub log_level: Option<LogLevel>,
    pub safe_mode: Option<bool>,
    pub workers: Option<usize>,
    pub auth_method: Option<String>,
    pub trusted_proxies: Option<Vec<String>>,
    pub auth_user_header: Option<String>,
}

/// The configuration file. Every key is optional; a key that is not known is an error, so a
/// misspelled setting is noticed instead of silently ignored.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct FileConfig {
    pub data_dir: Option<PathBuf>,
    pub safe_mode: Option<bool>,
    pub workers: Option<usize>,
    #[serde(default)]
    pub server: ServerSection,
    #[serde(default)]
    pub database: DatabaseSection,
    #[serde(default)]
    pub log: LogSection,
    #[serde(default)]
    pub auth: AuthSection,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct AuthSection {
    /// `none`, `basic`, `forms` or `external`.
    pub method: Option<String>,
    /// Addresses or networks of trusted reverse proxies.
    pub trusted_proxies: Option<Vec<String>>,
    /// The header a trusted proxy names the signed-in user in.
    pub user_header: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct ServerSection {
    pub bind: Option<IpAddr>,
    pub port: Option<u16>,
    pub url_base: Option<String>,
    /// Host names the server answers to, besides IP addresses and `localhost`.
    pub allowed_hosts: Option<Vec<String>>,
}

#[derive(Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct DatabaseSection {
    pub postgres_url: Option<String>,
    pub postgres_schema: Option<String>,
    pub sqlite_path: Option<PathBuf>,
}

impl DatabaseSection {
    /// The database values the environment holds, under the names the command line knows.
    fn from_environment() -> Self {
        let text = |name: &str| std::env::var(name).ok();
        DatabaseSection {
            postgres_url: text("MEDIARR_POSTGRES_URL"),
            postgres_schema: text("MEDIARR_POSTGRES_SCHEMA"),
            sqlite_path: std::env::var_os("MEDIARR_SQLITE_PATH").map(PathBuf::from),
        }
    }

    fn without_empty_values(self) -> Self {
        let text = |value: Option<String>| value.map(|v| v.trim().to_string()).filter(|v| !v.is_empty());
        DatabaseSection {
            postgres_url: text(self.postgres_url),
            postgres_schema: text(self.postgres_schema),
            sqlite_path: self.sqlite_path.filter(|p| !p.as_os_str().is_empty()),
        }
    }
}

impl std::fmt::Debug for DatabaseSection {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("DatabaseSection")
            .field("postgres_url", &self.postgres_url.as_ref().map(|_| "(set)"))
            .field("postgres_schema", &self.postgres_schema)
            .field("sqlite_path", &self.sqlite_path)
            .finish()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(deny_unknown_fields, rename_all = "kebab-case")]
pub struct LogSection {
    pub level: Option<LogLevel>,
}

impl FileConfig {
    /// Parses the text of a configuration file. `name` is used in error messages.
    pub fn parse(text: &str, name: &str) -> Result<Self> {
        // The parser's message names the line and the key; it never includes other lines, so a
        // password elsewhere in the file is not repeated.
        toml::from_str(text).map_err(|e| Error::invalid(format!("{name}: {}", e.message())))
    }
}

/// `sonarr/`, `/sonarr` and `/sonarr/` all mean `/sonarr`; nothing or `/` means no prefix.
/// Host names as they are compared: lower case, without a port, no empty entries.
pub fn normalize_hosts(raw: &[String]) -> Result<Vec<String>> {
    let mut hosts = Vec::new();
    for entry in raw {
        let host = entry.trim().trim_end_matches('.').to_ascii_lowercase();
        if host.is_empty() {
            continue;
        }
        let fits =
            host == "*" || host.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '.' | '_'));
        if !fits {
            return Err(Error::invalid(format!(
                "allowed-hosts takes host names without scheme, port or path, not {entry:?}"
            )));
        }
        if !hosts.contains(&host) {
            hosts.push(host);
        }
    }
    Ok(hosts)
}

/// Whether `text` is an address, or a network written as an address and a prefix length.
fn is_network(text: &str) -> bool {
    let (address, bits) = match text.split_once('/') {
        Some((address, bits)) => (address, Some(bits)),
        None => (text, None),
    };
    let Ok(address) = address.parse::<IpAddr>() else { return false };
    let max = if address.is_ipv4() { 32 } else { 128 };
    bits.is_none_or(|bits| bits.parse::<u8>().is_ok_and(|bits| bits <= max))
}

/// Checks and tidies the sign-in values given to the process.
pub fn normalize_auth(
    method: Option<&str>,
    trusted_proxies: &[String],
    user_header: Option<&str>,
) -> Result<AuthConfig> {
    let method = match method.map(str::trim).filter(|m| !m.is_empty()) {
        Some(raw) => {
            let lower = raw.to_ascii_lowercase();
            if !AUTH_METHODS.contains(&lower.as_str()) {
                return Err(Error::invalid(format!(
                    "auth method {raw:?} is not one of none, basic, forms or external"
                )));
            }
            Some(lower)
        }
        None => None,
    };
    let mut proxies = Vec::new();
    for entry in trusted_proxies {
        let entry = entry.trim();
        if entry.is_empty() {
            continue;
        }
        if !is_network(entry) {
            return Err(Error::invalid(format!(
                "trusted proxy {entry:?} is not an address or a network like 192.168.1.0/24"
            )));
        }
        if !proxies.iter().any(|p| p == entry) {
            proxies.push(entry.to_string());
        }
    }
    let user_header = match user_header.map(str::trim).filter(|h| !h.is_empty()) {
        Some(header) => {
            if header.len() > 100
                || !header.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            {
                return Err(Error::invalid(format!(
                    "auth user header {header:?} is not a header name, like Remote-User"
                )));
            }
            Some(header.to_string())
        }
        None => None,
    };
    Ok(AuthConfig { method, trusted_proxies: proxies, user_header })
}

pub fn normalize_url_base(raw: &str) -> Result<String> {
    let trimmed = raw.trim().trim_matches('/');
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    let ok = trimmed.split('/').all(|segment| {
        !segment.is_empty()
            && segment.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '~'))
            && segment != "."
            && segment != ".."
    });
    if !ok {
        return Err(Error::invalid(format!(
            "url base {raw:?} must be a path of letters, digits, dashes, underscores and dots, such as /mediarr"
        )));
    }
    Ok(format!("/{trimmed}"))
}

impl Config {
    /// Combines overrides, file and defaults. Relative paths in the file are taken from the
    /// directory the file is in; a relative SQLite path is inside the data directory.
    pub fn resolve(overrides: &Overrides, file: Option<(&FileConfig, &Path)>) -> Result<Self> {
        Self::resolve_beside(overrides, &DatabaseSection::default(), file)
    }

    /// [`Config::resolve`], told which database values the environment holds: the overrides
    /// carry them together with those of the command line, and the two are different places
    /// when it comes to choosing a database.
    fn resolve_beside(
        overrides: &Overrides,
        environment: &DatabaseSection,
        file: Option<(&FileConfig, &Path)>,
    ) -> Result<Self> {
        let empty = FileConfig::default();
        let (from_file, file_dir) = match file {
            Some((config, path)) => (config, path.parent().map(Path::to_path_buf)),
            None => (&empty, None),
        };
        let beside_file = |path: &Path| match (&file_dir, path.is_absolute()) {
            (Some(dir), false) => dir.join(path),
            _ => path.to_path_buf(),
        };

        let data_dir = match (&overrides.data_dir, &from_file.data_dir) {
            (Some(dir), _) => dir.clone(),
            (None, Some(dir)) => beside_file(dir),
            (None, None) => PathBuf::from("./data"),
        };
        if data_dir.as_os_str().is_empty() {
            return Err(Error::invalid("the data directory must not be empty"));
        }

        let port = overrides.port.or(from_file.server.port).unwrap_or(DEFAULT_PORT);
        if port == 0 {
            return Err(Error::invalid("port 0 is not a port to listen on"));
        }
        let workers = overrides.workers.or(from_file.workers).unwrap_or(4);
        if !(1..=64).contains(&workers) {
            return Err(Error::invalid(format!("workers must be between 1 and 64, not {workers}")));
        }
        let allowed_hosts = normalize_hosts(
            overrides.allowed_hosts.as_deref().or(from_file.server.allowed_hosts.as_deref()).unwrap_or(&[]),
        )?;
        let url_base = normalize_url_base(
            overrides.url_base.as_deref().or(from_file.server.url_base.as_deref()).unwrap_or(""),
        )?;
        let auth = normalize_auth(
            overrides.auth_method.as_deref().or(from_file.auth.method.as_deref()),
            overrides.trusted_proxies.as_deref().or(from_file.auth.trusted_proxies.as_deref()).unwrap_or(&[]),
            overrides.auth_user_header.as_deref().or(from_file.auth.user_header.as_deref()),
        )?;

        let database = choose_database(overrides, environment, &from_file.database)?;
        let database = match database {
            DatabaseChoice::Sqlite { path } if path.is_relative() => {
                DatabaseChoice::Sqlite { path: data_dir.join(path) }
            }
            other => other,
        };

        Ok(Config {
            // Until accounts exist the API has no login, so by default only this machine can
            // reach it; listening on the network is a decision the operator makes.
            bind: overrides.bind.or(from_file.server.bind).unwrap_or(IpAddr::V4(Ipv4Addr::LOCALHOST)),
            port,
            url_base,
            allowed_hosts,
            data_dir,
            database,
            log_level: overrides.log_level.or(from_file.log.level).unwrap_or_default(),
            safe_mode: overrides.safe_mode.or(from_file.safe_mode).unwrap_or(false),
            workers,
            auth,
        })
    }

    /// Reads the configuration file, if there is one, and resolves the configuration.
    ///
    /// A file named explicitly must exist. Otherwise `config.toml` in the data directory is
    /// used when present; it cannot move the data directory it was found in.
    pub async fn load(overrides: &Overrides, fs: &Fs) -> Result<Self> {
        let (path, required) = match &overrides.config_file {
            Some(path) => (path.clone(), true),
            None => (
                overrides.data_dir.clone().unwrap_or_else(|| PathBuf::from("./data")).join(CONFIG_FILE),
                false,
            ),
        };
        let shown = path.display().to_string();
        let text = match fs.read_to_string(&path).await {
            Ok(text) => Some(text),
            Err(e) if !required && e.io_kind() == Some(std::io::ErrorKind::NotFound) => None,
            Err(e) => {
                return Err(Error::invalid(format!("the configuration file {shown} cannot be read: {e}")));
            }
        };
        let environment = DatabaseSection::from_environment();
        let Some(text) = text else {
            return Self::resolve_beside(overrides, &environment, None);
        };
        let parsed = FileConfig::parse(&text, &shown)?;
        if !required && parsed.data_dir.is_some() {
            return Err(Error::invalid(format!(
                "{shown} sets data-dir, but it was itself found in the data directory; name the file with --config to keep it elsewhere"
            )));
        }
        Self::resolve_beside(overrides, &environment, Some((&parsed, &path)))
    }
}

/// The database to use. The most specific place that names one, a PostgreSQL URL or a SQLite
/// path, decides it as a whole: the command line, then the environment, then the file. So a
/// PostgreSQL URL in the environment gives way to a SQLite path on the command line, and is
/// never combined with a SQLite path from the file. A value left empty is a value not set, as
/// in a compose file that passes every variable it knows.
fn choose_database(
    overrides: &Overrides,
    environment: &DatabaseSection,
    file: &DatabaseSection,
) -> Result<DatabaseChoice> {
    let given = DatabaseSection {
        postgres_url: overrides.postgres_url.clone(),
        postgres_schema: overrides.postgres_schema.clone(),
        sqlite_path: overrides.sqlite_path.clone(),
    }
    .without_empty_values();
    let environment = environment.clone().without_empty_values();
    let file = file.clone().without_empty_values();

    // What the overrides hold besides the environment's own values came from the command line.
    fn apart<T: Clone + PartialEq>(given: &Option<T>, environment: &Option<T>) -> [Option<T>; 2] {
        match given {
            Some(value) if environment.as_ref() == Some(value) => [None, given.clone()],
            _ => [given.clone(), None],
        }
    }
    let [url_line, url_environment] = apart(&given.postgres_url, &environment.postgres_url);
    let [sqlite_line, sqlite_environment] = apart(&given.sqlite_path, &environment.sqlite_path);
    let [schema_line, schema_environment] = apart(&given.postgres_schema, &environment.postgres_schema);

    let places = [
        (url_line, sqlite_line, false),
        (url_environment, sqlite_environment, false),
        (file.postgres_url, file.sqlite_path, true),
    ];
    // The schema says where in the PostgreSQL database, so one given outside the file also
    // goes with a URL the file names. The file's goes with the file's URL only.
    let schema = schema_line.or(schema_environment);
    for (url, sqlite, from_file) in places {
        match (url, sqlite) {
            (Some(_), Some(_)) => {
                return Err(Error::invalid(
                    "both a PostgreSQL URL and a SQLite path are set; choose one database",
                ));
            }
            (Some(url), None) => {
                check_postgres_url(&url)?;
                let schema = schema.or_else(|| file.postgres_schema.filter(|_| from_file));
                return Ok(DatabaseChoice::Postgres { url, schema });
            }
            (None, Some(path)) => return Ok(DatabaseChoice::Sqlite { path }),
            (None, None) => {}
        }
    }
    if schema.is_some() || file.postgres_schema.is_some() {
        return Err(Error::invalid("a PostgreSQL schema is set without a PostgreSQL URL"));
    }
    Ok(DatabaseChoice::Sqlite { path: PathBuf::from(DATABASE_FILE) })
}

fn check_postgres_url(raw: &str) -> Result<()> {
    // The URL is never echoed: it carries the password.
    let parsed = url::Url::parse(raw).map_err(|_| Error::invalid("the PostgreSQL URL is not a valid URL"))?;
    if !matches!(parsed.scheme(), "postgres" | "postgresql") {
        return Err(Error::invalid("the PostgreSQL URL must start with postgres://"));
    }
    if parsed.host_str().is_none_or(str::is_empty) {
        return Err(Error::invalid("the PostgreSQL URL names no host"));
    }
    if parsed.path().trim_matches('/').is_empty() {
        return Err(Error::invalid("the PostgreSQL URL names no database"));
    }
    Ok(())
}
