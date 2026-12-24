//! Builds the guard policy for the user's real services from `.env.live`.
//!
//! Every `<SERVICE>[_<n>]_URL` entry with a value becomes a guarded, read-only host.
//!
//! The file is read strictly. A line is blank, a `#` comment, or `KEY=value` with a key of a
//! known form: the address of a service this build has an allowlist for, or a credential
//! (see [`CREDENTIAL_SUFFIXES`]). Anything else is an error that names the line and what is
//! wrong with it, and never repeats a value: a line that is skipped is a service without a
//! guard, and nobody would know.

use std::collections::BTreeMap;
use std::path::Path;

use url::Url;

use crate::allowlist::{ReadAllowlist, services};
use crate::policy::Policy;

/// Parsed contents of a `.env.live` file.
#[derive(Debug, Clone, Default)]
pub struct LiveEnv {
    values: BTreeMap<String, String>,
    /// Keys in the order they appear in the file.
    order: Vec<String>,
}

/// Builds the allowlist for one kind of service.
pub type AllowlistFn = fn() -> ReadAllowlist;

/// Service name prefixes recognized in `.env.live` and the allowlist each one gets.
pub const SERVICES: [(&str, AllowlistFn); 17] = [
    ("SONARR", services::arr),
    ("RADARR", services::arr),
    ("LIDARR", services::arr),
    ("PROWLARR", services::prowlarr),
    ("BAZARR", services::bazarr),
    ("QBITTORRENT", services::qbittorrent),
    ("SABNZBD", services::sabnzbd),
    ("NZBGET", services::nzbget),
    ("TRANSMISSION", services::transmission),
    ("DELUGE", services::deluge),
    ("PLEX", services::plex),
    ("JELLYFIN", services::jellyfin),
    ("EMBY", services::jellyfin),
    ("JELLYSEERR", services::seerr),
    ("OVERSEERR", services::seerr),
    ("TAUTULLI", services::tautulli),
    // A second spelling people use for the same thing.
    ("QBIT", services::qbittorrent),
];

/// Endings of keys that hold a credential or a contact string, not an address.
pub const CREDENTIAL_SUFFIXES: [&str; 5] = ["_API_KEY", "_USERNAME", "_PASSWORD", "_TOKEN", "_CONTACT"];

#[derive(Debug, thiserror::Error)]
pub enum LiveEnvError {
    #[error("cannot read {path}: {source}")]
    Read { path: String, source: std::io::Error },
    /// A line that is not understood. The problem names the key when there is one, never the value.
    #[error("line {line}: {problem}; refusing to continue without knowing what this line was meant to guard")]
    Line { line: usize, problem: String },
    #[error("{key}: not an address a guard can be built for")]
    Guard { key: String },
}

/// The service a `<SERVICE>[_<n>]_URL` key names, and its allowlist if this build has one.
fn service_of(key: &str) -> Option<Option<AllowlistFn>> {
    let stem = key.strip_suffix("_URL")?;
    // SONARR_2 -> SONARR
    let prefix = match stem.rsplit_once('_') {
        Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => head,
        _ => stem,
    };
    Some(SERVICES.iter().find(|(name, _)| *name == prefix).map(|(_, f)| *f))
}

/// What is wrong with a key, if anything.
fn key_problem(key: &str) -> Option<String> {
    if key.is_empty() || !key.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_') {
        return Some(
            "the text before `=` is not a key (letters, digits and `_`, with no space before the `=`)".into(),
        );
    }
    if key.bytes().any(|b| b.is_ascii_lowercase()) || !key.as_bytes()[0].is_ascii_uppercase() {
        return Some(format!(
            "key {key} is not written the way this file is read (upper case, like SONARR_URL)"
        ));
    }
    match service_of(key) {
        Some(Some(_)) => None,
        Some(None) => Some(format!("{key} names a service this build has no read allowlist for")),
        None if CREDENTIAL_SUFFIXES.iter().any(|s| key.len() > s.len() && key.ends_with(s)) => None,
        None => Some(format!(
            "key {key} is not of a known form: the address of a service is SERVICE_URL or SERVICE_2_URL, and every other key ends in {}",
            CREDENTIAL_SUFFIXES.join(", ")
        )),
    }
}

/// The value of a line without its quotes, or what is wrong with it.
fn value_of<'a>(key: &str, raw: &'a str) -> Result<&'a str, String> {
    let raw = raw.trim();
    let value = match raw.chars().next() {
        Some(quote @ ('"' | '\'')) => raw[1..]
            .strip_suffix(quote)
            .filter(|_| raw.len() >= 2)
            .ok_or_else(|| format!("the value of {key} opens a quote and does not close it"))?,
        _ => raw,
    };
    if value.is_empty() {
        return Ok(value);
    }
    if service_of(key).is_some() {
        if value.contains(char::is_whitespace) || value.contains('#') {
            return Err(format!(
                "the value of {key} has a space or `#` in it; a comment goes on a line of its own"
            ));
        }
        let usable = Url::parse(value)
            .is_ok_and(|url| matches!(url.scheme(), "http" | "https") && url.host().is_some());
        if !usable {
            return Err(format!("the value of {key} is not an http or https address with a host"));
        }
    } else if !key.ends_with("_CONTACT") && value.contains("://") {
        return Err(format!(
            "the value of {key} looks like an address, but only a key ending in _URL is guarded"
        ));
    }
    Ok(value)
}

/// Every live environment file this process finds, read: the same files, found the same way,
/// as the guards every client carries are built from. Only names and values the caller asks
/// for by key leave this; an error names the file and the line, never a value.
pub fn discovered() -> Result<Vec<(std::path::PathBuf, LiveEnv)>, String> {
    crate::ambient::files()
}

impl LiveEnv {
    /// Parses `KEY=value` lines. Blank lines and `#` comments are skipped; surrounding quotes
    /// are removed. Every other line must be understood (see the module documentation).
    pub fn parse(text: &str) -> Result<Self, LiveEnvError> {
        let mut values: BTreeMap<String, String> = BTreeMap::new();
        let mut seen: BTreeMap<String, usize> = BTreeMap::new();
        let mut order = Vec::new();
        for (index, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
            let number = index + 1;
            let problem = |problem: String| LiveEnvError::Line { line: number, problem };
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").map(str::trim_start).unwrap_or(line);
            let Some((key, raw)) = line.split_once('=') else {
                return Err(problem("not a comment and not KEY=value (there is no `=`)".into()));
            };
            if let Some(wrong) = key_problem(key) {
                return Err(problem(wrong));
            }
            let value = value_of(key, raw).map_err(problem)?;
            match seen.get(key) {
                Some(first) if values.get(key).map(String::as_str) != Some(value) => {
                    return Err(problem(format!(
                        "{key} is given again with another value than on line {first}"
                    )));
                }
                Some(_) => {}
                None => {
                    seen.insert(key.to_string(), number);
                    order.push(key.to_string());
                    values.insert(key.to_string(), value.to_string());
                }
            }
        }
        Ok(Self { values, order })
    }

    pub fn load(path: &Path) -> Result<Self, LiveEnvError> {
        let text = std::fs::read_to_string(path)
            .map_err(|source| LiveEnvError::Read { path: path.display().to_string(), source })?;
        Self::parse(&text)
    }

    /// Value for `key`, if present and not empty.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str).filter(|v| !v.is_empty())
    }

    /// Keys that are in the file without a value, in the order they appear: not filled in yet.
    pub fn unfilled_keys(&self) -> Vec<&str> {
        self.order.iter().map(String::as_str).filter(|key| self.get(key).is_none()).collect()
    }

    /// Service address keys that have a value, with the address and the allowlist.
    fn service_urls(&self) -> Vec<(&str, &str, AllowlistFn)> {
        self.values
            .iter()
            .filter(|(_, value)| !value.is_empty())
            .filter_map(|(key, value)| Some((key.as_str(), value.as_str(), service_of(key)??)))
            .collect()
    }

    /// Labels of the services configured in this file, e.g. `SONARR`, `RADARR_2`.
    pub fn configured_services(&self) -> Vec<String> {
        self.service_urls().into_iter().map(|(key, _, _)| key.trim_end_matches("_URL").to_string()).collect()
    }

    /// Builds the read-only guard policy covering every service in this file.
    pub fn policy(&self) -> Result<Policy, LiveEnvError> {
        let mut policy = Policy::new();
        let mut plex = self.get("PLEX_TOKEN").is_some();
        for (key, url, allow) in self.service_urls() {
            let label = key.trim_end_matches("_URL").to_string();
            plex |= label.starts_with("PLEX");
            policy
                .guard_live_service(label, url, allow())
                .map_err(|_| LiveEnvError::Guard { key: key.to_string() })?;
        }
        if plex {
            policy.guard_live_domain("PLEX_TV", "plex.tv", services::plex_tv());
        }
        Ok(policy)
    }
}
