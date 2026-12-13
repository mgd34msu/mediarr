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

#[cfg(test)]
mod tests {
    use super::*;

    fn problem(text: &str) -> (usize, String) {
        match LiveEnv::parse(text) {
            Err(LiveEnvError::Line { line, problem }) => (line, problem),
            other => panic!("expected a line error, got {other:?}"),
        }
    }

    #[test]
    fn parses_env_syntax() {
        let env = LiveEnv::parse(
            "# c\nSONARR_URL=http://10.0.0.5:8989\nSONARR_API_KEY=\"abc\"\nexport RADARR_2_URL='http://r:7878/radarr'\nPLEX_TOKEN=\n",
        )
        .unwrap();
        assert_eq!(env.get("SONARR_URL"), Some("http://10.0.0.5:8989"));
        assert_eq!(env.get("SONARR_API_KEY"), Some("abc"));
        assert_eq!(env.get("RADARR_2_URL"), Some("http://r:7878/radarr"));
        assert_eq!(env.get("PLEX_TOKEN"), None);
        assert_eq!(env.configured_services(), ["RADARR_2", "SONARR"]);
        assert_eq!(env.unfilled_keys(), ["PLEX_TOKEN"]);
    }

    #[test]
    fn every_url_entry_becomes_a_guard() {
        let env = LiveEnv::parse(
            "SONARR_URL=http://127.0.0.1:8989\nSONARR_2_URL=http://127.0.0.1:8990\nPLEX_URL=http://127.0.0.1:32400\nEMBY_URL=http://127.0.0.1:8096\n",
        )
        .unwrap();
        let policy = env.policy().unwrap();
        assert_eq!(policy.guard_labels(), ["EMBY", "PLEX", "SONARR_2", "SONARR", "PLEX_TV"]);
    }

    #[test]
    fn unknown_service_is_an_error_not_an_unguarded_host() {
        let (line, problem) = problem("# header\nWHISPARR_URL=http://127.0.0.1:6969\n");
        assert_eq!(line, 2);
        assert!(problem.contains("WHISPARR_URL") && !problem.contains("6969"), "{problem}");
        // Also before it has a value: the line will not become a guard when it gets one.
        assert_eq!(self::problem("WHISPARR_URL=\n").0, 1);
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
            // The three ways of writing a line that used to be skipped without a word.
            "SONARR_URL: http://10.0.0.5:8989",
            "SONARR_IP=10.0.0.5:8989",
            "SONARR=10.0.0.5:8989",
            // An address under a key that is read as a credential.
            "SONARR_TOKEN=http://10.0.0.5:8989",
            // A key of no known form is refused before it has a value, too.
            "SONARR_HOST=",
            "SONARR_URL http://10.0.0.5:8989",
            "SONARR_URL = http://10.0.0.5:8989",
            "http://10.0.0.5:8989",
            "=http://10.0.0.5:8989",
        ] {
            let (number, problem) = problem(&format!("RADARR_URL=http://10.0.0.6:7878\n\n{line}\n"));
            assert_eq!(number, 3, "{line}");
            assert!(!problem.contains("10.0.0") && !problem.contains("seedbox"), "{line}: {problem}");
        }
        // Credentials are not addresses, and a contact string may mention one.
        let env = LiveEnv::parse(
            "SONARR_URL=http://10.0.0.5:8989\nSONARR_API_KEY=abc\nTMDB_API_KEY=x\nMUSICBRAINZ_CONTACT=Mediarr/0.1 (https://example.org/me)\n",
        )
        .unwrap();
        assert_eq!(env.policy().unwrap().guard_labels(), ["SONARR"]);
    }

    #[test]
    fn a_service_address_that_is_not_an_address_is_an_error_that_does_not_repeat_it() {
        for value in [
            "10.0.0.5:8989",
            "sonarr.lan:8989",
            "ftp://S3cret@10.0.0.5/",
            "http://",
            "http://10.0.0.5:8989 # the 4K one",
            "http://user:S3cret@10.0.0.5:89899",
            "\"http://10.0.0.5:8989",
            "'http://10.0.0.5:8989\"",
            "not a url S3cret",
        ] {
            let (line, problem) = problem(&format!("SONARR_URL={value}\n"));
            assert_eq!(line, 1, "{value}");
            assert!(problem.contains("SONARR_URL"), "{value}: {problem}");
            assert!(!problem.contains("S3cret") && !problem.contains("10.0.0.5"), "{value}: {problem}");
        }
    }

    #[test]
    fn a_key_given_twice_with_different_values_is_an_error() {
        // Whichever one won, the other address would be left without a guard.
        let (line, problem) =
            problem("SONARR_URL=https://sonarr.example.org\nSONARR_URL=http://10.0.0.5:8989\n");
        assert_eq!(line, 2);
        assert!(problem.contains("SONARR_URL") && problem.contains("line 1"), "{problem}");
        assert_eq!(self::problem("SONARR_URL=\nSONARR_URL=http://10.0.0.5:8989\n").0, 2);
        // Saying the same thing twice loses nothing.
        let env =
            LiveEnv::parse("SONARR_URL=http://10.0.0.5:8989\nSONARR_URL='http://10.0.0.5:8989'\n").unwrap();
        assert_eq!(env.configured_services(), ["SONARR"]);
    }

    #[tokio::test]
    async fn services_from_the_file_turn_on_the_protection_of_unknown_private_destinations() {
        use crate::{Decision, Method};
        let ask = |policy: crate::Policy, method: Method, url: &'static str| async move {
            policy.check(&method, &url.parse().unwrap(), &http::HeaderMap::new(), None).await
        };
        let unlisted = "http://10.0.0.99:8080/anything";

        // A file that lists nothing protects nothing: the address is like any other.
        let empty = || LiveEnv::parse("SONARR_URL=\n").unwrap().policy().unwrap();
        assert!(!empty().protects_live());
        assert_eq!(ask(empty(), Method::GET, unlisted).await, Decision::Unrestricted);
        assert_eq!(ask(empty(), Method::POST, unlisted).await, Decision::Unrestricted);

        // A file that lists a service: a private address it does not list is not contacted,
        // not even to read, and the listed service is judged by its read allowlist.
        let listed = || LiveEnv::parse("SONARR_URL=http://10.0.0.5:8989\n").unwrap().policy().unwrap();
        assert!(listed().protects_live());
        for method in [Method::GET, Method::POST] {
            match ask(listed(), method, unlisted).await {
                Decision::Rejected { guard, reason } => {
                    assert_eq!(guard, "live-guard");
                    assert!(
                        reason.contains("a private address that the live environment file does not list")
                    );
                }
                other => panic!("an unlisted private address must not be contacted: {other:?}"),
            }
        }
        let read = ask(listed(), Method::GET, "http://10.0.0.5:8989/api/v3/series").await;
        assert!(matches!(&read, Decision::Allowed { guard, .. } if guard == "SONARR"), "{read:?}");
        let write = ask(listed(), Method::DELETE, "http://10.0.0.5:8989/api/v3/series/1").await;
        assert!(matches!(&write, Decision::Rejected { guard, .. } if guard == "SONARR"), "{write:?}");
        // A public address is not the file's business.
        assert_eq!(ask(listed(), Method::POST, "http://93.184.216.34/hook").await, Decision::Unrestricted);
    }

    #[test]
    fn the_template_with_every_value_empty_loads_and_guards_nothing() {
        let template = include_str!("../../../.env.live.example");
        let env = LiveEnv::parse(template).unwrap();
        let policy = env.policy().unwrap();
        assert!(policy.is_empty() && policy.guard_labels().is_empty());
        let unfilled = env.unfilled_keys();
        let keys = template.lines().filter(|l| l.contains('=') && !l.starts_with('#')).count();
        assert_eq!(unfilled.len(), keys, "every key of the template is reported as not filled in");
        assert_eq!(&unfilled[..2], ["SONARR_URL", "SONARR_API_KEY"]);
        // A byte order mark and Windows line ends do not change that.
        let windows = format!("\u{feff}{}", template.replace('\n', "\r\n"));
        assert_eq!(LiveEnv::parse(&windows).unwrap().unfilled_keys().len(), keys);
    }

    #[test]
    fn template_file_services_all_have_allowlists() {
        // Every *_URL key in the shipped template must map to an allowlist.
        let template = include_str!("../../../.env.live.example");
        let filled: String = template
            .lines()
            .map(|l| if l.ends_with("_URL=") { format!("{l}http://127.0.0.1:1\n") } else { format!("{l}\n") })
            .collect();
        let env = LiveEnv::parse(&filled).unwrap();
        assert!(env.configured_services().len() >= 14);
        env.policy().unwrap();
    }
}
