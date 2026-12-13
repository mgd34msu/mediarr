//! Builds the guard policy for the user's real services from `.env.live`.
//!
//! Every `<SERVICE>[_<n>]_URL` entry with a value becomes a guarded, read-only host.

use std::collections::BTreeMap;
use std::path::Path;

use crate::allowlist::{ReadAllowlist, services};
use crate::policy::{GuardError, Policy};

/// Parsed contents of a `.env.live` file.
#[derive(Debug, Clone, Default)]
pub struct LiveEnv {
    values: BTreeMap<String, String>,
}

/// Builds the allowlist for one kind of service.
pub type AllowlistFn = fn() -> ReadAllowlist;

/// Service name prefixes recognized in `.env.live` and the allowlist each one gets.
pub const SERVICES: [(&str, AllowlistFn); 14] = [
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
    // A second spelling people use for the same thing.
    ("QBIT", services::qbittorrent),
];

#[derive(Debug, thiserror::Error)]
pub enum LiveEnvError {
    #[error("cannot read {path}: {source}")]
    Read { path: String, source: std::io::Error },
    #[error("{key}: {source}")]
    Guard { key: String, source: GuardError },
    #[error(
        "{key} names a service this build has no read allowlist for; refusing to continue without a guard"
    )]
    UnknownService { key: String },
    #[error(
        "{key} looks like the address of a service but is not written the way this file is read (SERVICE_URL or SERVICE_2_URL, upper case); refusing to continue without a guard for it"
    )]
    UnreadableKey { key: String },
}

impl LiveEnv {
    /// Parses `KEY=value` lines. Blank lines and `#` comments are ignored; surrounding quotes are removed.
    pub fn parse(text: &str) -> Self {
        let mut values = BTreeMap::new();
        for line in text.lines() {
            let line = line.trim();
            if line.is_empty() || line.starts_with('#') {
                continue;
            }
            let line = line.strip_prefix("export ").unwrap_or(line);
            let Some((key, value)) = line.split_once('=') else { continue };
            let value = value.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(value);
            values.insert(key.trim().to_string(), value.to_string());
        }
        Self { values }
    }

    pub fn load(path: &Path) -> Result<Self, LiveEnvError> {
        let text = std::fs::read_to_string(path)
            .map_err(|source| LiveEnvError::Read { path: path.display().to_string(), source })?;
        Ok(Self::parse(&text))
    }

    /// Value for `key`, if present and not empty.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.values.get(key).map(String::as_str).filter(|v| !v.is_empty())
    }

    /// Keys that end in `_URL` and have a value, with the service prefix they belong to.
    fn service_urls(&self) -> Vec<(&str, &str, Option<AllowlistFn>)> {
        let mut out = Vec::new();
        for (key, value) in &self.values {
            if value.is_empty() {
                continue;
            }
            let Some(stem) = key.strip_suffix("_URL") else { continue };
            // SONARR_2 -> SONARR
            let prefix = match stem.rsplit_once('_') {
                Some((head, tail)) if !tail.is_empty() && tail.bytes().all(|b| b.is_ascii_digit()) => head,
                _ => stem,
            };
            let allow = SERVICES.iter().find(|(name, _)| *name == prefix).map(|(_, f)| *f);
            out.push((key.as_str(), value.as_str(), allow));
        }
        out
    }

    /// A key with a value that names a place (by its name or by its value) without being a
    /// `<SERVICE>_URL` entry: `sonarr_url`, `SONARR_HOST`, `SONARR_URL_2`. Such an entry would
    /// otherwise be skipped, and the service it names left without a guard.
    fn unreadable_key(&self) -> Option<&str> {
        self.values.iter().find_map(|(key, value)| {
            if value.is_empty() || key.ends_with("_URL") {
                return None;
            }
            let name = key.to_ascii_uppercase();
            let value = value.to_ascii_lowercase();
            let names_a_place =
                ["URL", "URI", "HOST", "ADDR", "ENDPOINT", "SERVER", "PORT"].iter().any(|w| name.contains(w));
            let is_a_place = value.contains("://");
            (names_a_place || is_a_place).then_some(key.as_str())
        })
    }

    /// Labels of the services configured in this file, e.g. `SONARR`, `RADARR_2`.
    pub fn configured_services(&self) -> Vec<String> {
        self.service_urls().into_iter().map(|(key, _, _)| key.trim_end_matches("_URL").to_string()).collect()
    }

    /// Builds the read-only guard policy covering every service in this file.
    ///
    /// A URL entry for a service without an allowlist is an error rather than an unguarded host.
    pub fn policy(&self) -> Result<Policy, LiveEnvError> {
        if let Some(key) = self.unreadable_key() {
            return Err(LiveEnvError::UnreadableKey { key: key.to_string() });
        }
        let mut policy = Policy::new();
        let mut plex = self.get("PLEX_TOKEN").is_some();
        for (key, url, allow) in self.service_urls() {
            let Some(allow) = allow else {
                return Err(LiveEnvError::UnknownService { key: key.to_string() });
            };
            let label = key.trim_end_matches("_URL").to_string();
            plex |= label.starts_with("PLEX");
            policy
                .guard_live_service(label, url, allow())
                .map_err(|source| LiveEnvError::Guard { key: key.to_string(), source })?;
        }
        if plex {
            policy.guard_domain("PLEX_TV", "plex.tv", services::plex_tv());
        }
        Ok(policy)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_env_syntax() {
        let env = LiveEnv::parse(
            "# c\nSONARR_URL=http://10.0.0.5:8989\nSONARR_API_KEY=\"abc\"\nexport RADARR_2_URL='http://r:7878/radarr'\nEMPTY=\n",
        );
        assert_eq!(env.get("SONARR_URL"), Some("http://10.0.0.5:8989"));
        assert_eq!(env.get("SONARR_API_KEY"), Some("abc"));
        assert_eq!(env.get("RADARR_2_URL"), Some("http://r:7878/radarr"));
        assert_eq!(env.get("EMPTY"), None);
        assert_eq!(env.configured_services(), ["RADARR_2", "SONARR"]);
    }

    #[test]
    fn every_url_entry_becomes_a_guard() {
        let env = LiveEnv::parse(
            "SONARR_URL=http://127.0.0.1:8989\nSONARR_2_URL=http://127.0.0.1:8990\nPLEX_URL=http://127.0.0.1:32400\nEMBY_URL=http://127.0.0.1:8096\n",
        );
        let policy = env.policy().unwrap();
        assert_eq!(policy.guard_labels(), ["EMBY", "PLEX", "SONARR_2", "SONARR", "PLEX_TV"]);
    }

    #[test]
    fn unknown_service_is_an_error_not_an_unguarded_host() {
        let env = LiveEnv::parse("WHISPARR_URL=http://127.0.0.1:6969\n");
        assert!(matches!(env.policy(), Err(LiveEnvError::UnknownService { .. })));
    }

    #[test]
    fn an_address_under_a_key_that_is_not_read_is_an_error_not_a_missing_guard() {
        for line in [
            "SONARR_URL_2=http://10.0.0.5:8989",
            "sonarr_url=http://10.0.0.5:8989",
            "Sonarr_Url=http://10.0.0.5:8989",
            "SONARR_HOST=10.0.0.5",
            "SONARR_ADDRESS=10.0.0.5:8989",
            "SONARR=http://10.0.0.5:8989",
            "MY_BOX=https://seedbox.example/sonarr",
            "PLEX_SERVER=10.0.0.9",
        ] {
            let env = LiveEnv::parse(&format!("RADARR_URL=http://10.0.0.6:7878\n{line}\n"));
            assert!(matches!(env.policy(), Err(LiveEnvError::UnreadableKey { .. })), "{line}");
        }
        // Credentials and empty entries are not addresses.
        let env = LiveEnv::parse(
            "SONARR_URL=http://10.0.0.5:8989\nSONARR_API_KEY=abc\nSONARR_HOST=\nTMDB_API_KEY=x\n",
        );
        assert_eq!(env.policy().unwrap().guard_labels(), ["SONARR"]);
    }

    #[test]
    fn services_from_the_file_turn_on_the_protection_of_unknown_private_destinations() {
        assert!(!LiveEnv::parse("SONARR_URL=\n").policy().unwrap().protects_live());
        assert!(LiveEnv::parse("SONARR_URL=http://10.0.0.5:8989\n").policy().unwrap().protects_live());
    }

    #[test]
    fn template_file_services_all_have_allowlists() {
        // Every *_URL key in the shipped template must map to an allowlist.
        let template = include_str!("../../../.env.live.example");
        let filled: String = template
            .lines()
            .map(|l| if l.ends_with("_URL=") { format!("{l}http://127.0.0.1:1\n") } else { format!("{l}\n") })
            .collect();
        let env = LiveEnv::parse(&filled);
        assert!(env.configured_services().len() >= 14);
        env.policy().unwrap();
    }
}
