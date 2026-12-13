//! Process settings from the command line and environment.

use std::net::IpAddr;
use std::path::PathBuf;

/// Mediarr: movies, series, music, indexers, subtitles and requests in one application.
#[derive(Debug, Clone, clap::Parser)]
#[command(name = "mediarr", version)]
pub struct Settings {
    /// Address to listen on. Only this machine by default: there are no accounts yet, so
    /// listening on the network is a decision for whoever starts the server.
    #[arg(long, env = "MEDIARR_BIND", default_value = "127.0.0.1")]
    pub bind: IpAddr,

    /// Port to listen on.
    #[arg(long, env = "MEDIARR_PORT", default_value_t = 7979)]
    pub port: u16,

    /// Directory for the database, logs, caches and backups.
    #[arg(long, env = "MEDIARR_DATA_DIR", default_value = "./data")]
    pub data_dir: PathBuf,

    /// Run read-only: no filesystem changes outside the data directory and no state-changing
    /// calls to download clients or media servers.
    #[arg(long, env = "MEDIARR_SAFE_MODE", default_value_t = false, num_args = 0..=1, default_missing_value = "true", action = clap::ArgAction::Set)]
    pub safe_mode: bool,
}
