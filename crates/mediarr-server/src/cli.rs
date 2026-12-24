//! The command line and the environment.
//!
//! Every option can also be given as an environment variable. Options that are not given are
//! left to the configuration file and the built-in defaults (see `mediarr_core::config`).

pub mod restore;

use std::net::IpAddr;
use std::path::PathBuf;

use clap::builder::{OsStringValueParser, TypedValueParser};
use mediarr_core::config::{LogLevel, Overrides};

/// Mediarr: movies, series, music, indexers, subtitles and requests in one application.
#[derive(Debug, Clone, Default, clap::Parser)]
#[command(name = "mediarr", version)]
pub struct Cli {
    /// Configuration file. Without this, config.toml in the data directory is used if present.
    #[arg(long, env = "MEDIARR_CONFIG", value_name = "FILE")]
    pub config: Option<PathBuf>,

    /// Address to listen on [default: 127.0.0.1].
    #[arg(long, env = "MEDIARR_BIND", value_name = "ADDRESS")]
    pub bind: Option<IpAddr>,

    /// Port to listen on [default: 7979].
    #[arg(long, env = "MEDIARR_PORT")]
    pub port: Option<u16>,

    /// Path the application is served under behind a reverse proxy, for example /mediarr.
    #[arg(long, env = "MEDIARR_URL_BASE", value_name = "PATH")]
    pub url_base: Option<String>,

    /// Host name the server answers to, besides IP addresses and localhost. Repeat the option
    /// or separate names with commas; * accepts any name.
    #[arg(long = "allowed-host", env = "MEDIARR_ALLOWED_HOSTS", value_name = "NAME", value_delimiter = ',')]
    pub allowed_hosts: Option<Vec<String>>,

    /// Directory for the database, logs, caches and backups [default: ./data].
    #[arg(long, env = "MEDIARR_DATA_DIR", value_name = "DIR")]
    pub data_dir: Option<PathBuf>,

    /// PostgreSQL connection URL. Prefer the environment variable or the configuration file:
    /// command lines are visible to other users of the machine.
    #[arg(long, env = "MEDIARR_POSTGRES_URL", value_name = "URL", hide_env_values = true)]
    pub postgres_url: Option<String>,

    /// PostgreSQL schema the tables live in.
    #[arg(long, env = "MEDIARR_POSTGRES_SCHEMA", value_name = "NAME")]
    pub postgres_schema: Option<String>,

    /// SQLite database file [default: mediarr.db in the data directory].
    #[arg(
        long,
        env = "MEDIARR_SQLITE_PATH",
        value_name = "FILE",
        value_parser = OsStringValueParser::new().map(PathBuf::from)
    )]
    pub sqlite_path: Option<PathBuf>,

    /// Lowest level shown on the console: trace, debug, info, warn or error [default: info].
    /// For single components, set the environment variable MEDIARR_LOG to levels separated
    /// by commas, for example warn,mediarr_db=debug. What is stored in the log files and the
    /// database has levels of its own in the settings.
    #[arg(long, env = "MEDIARR_LOG_LEVEL", value_name = "LEVEL")]
    pub log_level: Option<LogLevel>,

    /// Run read-only: no filesystem changes outside the data directory and no state-changing
    /// calls to download clients or media servers.
    #[arg(long, env = "MEDIARR_SAFE_MODE", num_args = 0..=1, default_missing_value = "true", value_name = "BOOL")]
    pub safe_mode: Option<bool>,

    /// How many background commands may run at once [default: 4].
    #[arg(long, env = "MEDIARR_WORKERS", value_name = "N")]
    pub workers: Option<usize>,

    /// Sign-in method, overriding the one chosen in Settings: none, basic, forms or external.
    /// Use external behind a proxy that signs people in (Authelia, Authentik), or forms to get
    /// back in when such a proxy no longer works.
    #[arg(long, env = "MEDIARR_AUTH_METHOD", value_name = "METHOD")]
    pub auth_method: Option<String>,

    /// Address or network (10.0.0.0/8) of a reverse proxy whose X-Forwarded-For,
    /// X-Forwarded-Proto and X-Forwarded-Host headers, and user header with the external
    /// method, are believed. Repeat the option or separate entries with commas; they are added
    /// to the proxies named in Settings.
    #[arg(
        long = "trusted-proxy",
        env = "MEDIARR_TRUSTED_PROXIES",
        value_name = "NETWORK",
        value_delimiter = ','
    )]
    pub trusted_proxies: Option<Vec<String>>,

    /// Header a trusted proxy names the signed-in user in, with the external method, overriding
    /// the one in Settings [default: Remote-User].
    #[arg(long, env = "MEDIARR_AUTH_USER_HEADER", value_name = "HEADER")]
    pub auth_user_header: Option<String>,

    /// Show an icon in the system tray of the desktop, with Open (the interface in the
    /// browser), the status, and Quit. Only in builds made with the cargo feature tray.
    #[arg(long, env = "MEDIARR_TRAY")]
    pub tray: bool,

    /// Print the description of the HTTP API (OpenAPI 3.1, as JSON) and exit, without starting
    /// anything.
    #[arg(long)]
    pub openapi: bool,

    /// Open the data directory and the database as a start would, bringing the database up to
    /// this version, then close them and exit without serving. The updater runs a new program
    /// this way before it hands over to it.
    #[arg(long, hide = true)]
    pub check_start: bool,

    /// Something to do instead of running the application.
    #[command(subcommand)]
    pub command: Option<Command>,
}

/// What the program can do besides running the application.
#[derive(Debug, Clone, clap::Subcommand)]
pub enum Command {
    /// Take the safe-mode mark off the data directory and the database the options above
    /// name, while the application is stopped. Data that was imported from real installs is
    /// marked so that Mediarr only ever runs on it in safe mode; after this it runs with full
    /// rights and can change files and other programs for real.
    LiftSafeMode(LiftSafeMode),
    /// Import the library, settings and history of existing Radarr, Sonarr, Lidarr, Prowlarr,
    /// Bazarr and Jellyseerr or Overseerr installs into the data the options above name, while
    /// the application is stopped. Installs are only read: over their API with GET requests,
    /// or from a copy of their database. A real import puts the data into safe mode for good.
    Migrate(Migrate),
    /// Restore a backup while the application is stopped. This also works on a database that a
    /// newer version has upgraded, which this version does not start on.
    Restore(Restore),
}

/// The flags of `restore`.
#[derive(Debug, Clone, clap::Args)]
pub struct Restore {
    /// Name of a backup in the backup folder, or the path of a backup file. Without it, the
    /// backups are listed and nothing is changed.
    #[arg(value_name = "BACKUP")]
    pub backup: Option<String>,
}

/// The flags of `migrate`.
#[derive(Debug, Clone, clap::Args)]
pub struct Migrate {
    /// An install to read over its API, as NAME=URL,KEY where NAME is the application and an
    /// optional instance (radarr, radarr-4k, sonarr-anime), or the name of an entry of
    /// .env.live (RADARR, RADARR_2), whose address and key are read from there. Repeat for
    /// more installs.
    #[arg(long = "from", value_name = "SOURCE")]
    pub from: Vec<String>,

    /// A copy of an install's database to read instead of its API, as PATH (the application
    /// is told from its tables) or NAME=PATH. Repeat for more copies.
    #[arg(long = "sqlite", value_name = "[NAME=]PATH")]
    pub sqlite: Vec<String>,

    /// Where a folder the installs name is on this machine, as THEIRS=HERE, such as
    /// /smbshares/movies=/mnt/movies. Repeat for more folders.
    #[arg(long = "map-folder", value_name = "THEIRS=HERE")]
    pub map_folder: Vec<String>,

    /// Read everything and report what would be imported, without importing anything.
    #[arg(long)]
    pub dry_run: bool,

    /// Import everything again, over what was changed or removed in Mediarr since. Without
    /// this, a later import takes over what is new or was changed at the installs, and leaves
    /// everything else as it is in Mediarr: what was changed here stays changed, and what was
    /// removed here stays removed.
    #[arg(long)]
    pub overwrite: bool,

    /// Write the report as Markdown instead of a summary.
    #[arg(long)]
    pub markdown: bool,
}

/// The flags of `lift-safe-mode`.
#[derive(Debug, Clone, clap::Args)]
pub struct LiftSafeMode {
    /// Required: says that you know that Mediarr will then change real files and real
    /// programs when it is started on this data.
    #[arg(long = "real-data-may-change", required = true)]
    pub real_data_may_change: bool,
}

impl Cli {
    pub fn overrides(&self) -> Overrides {
        Overrides {
            config_file: self.config.clone(),
            bind: self.bind,
            port: self.port,
            url_base: self.url_base.clone(),
            allowed_hosts: self.allowed_hosts.clone(),
            data_dir: self.data_dir.clone(),
            postgres_url: self.postgres_url.clone(),
            postgres_schema: self.postgres_schema.clone(),
            // Empty is what a compose file gives that passes on every variable it knows.
            sqlite_path: self.sqlite_path.clone().filter(|path| !path.as_os_str().is_empty()),
            log_level: self.log_level,
            safe_mode: self.safe_mode,
            workers: self.workers,
            auth_method: self.auth_method.clone(),
            trusted_proxies: self.trusted_proxies.clone(),
            auth_user_header: self.auth_user_header.clone(),
        }
    }
}
