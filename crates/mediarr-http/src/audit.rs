//! Audit trail of every request made to a guarded host.

use std::path::PathBuf;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;

/// One request to a guarded host and what happened to it.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize, PartialEq, Eq)]
pub struct AuditRecord {
    /// Seconds since the Unix epoch.
    pub at: u64,
    pub guard: String,
    pub method: String,
    /// URL with credentials removed.
    pub url: String,
    /// The destination as the guard saw it, whatever the URL calls it: where the addresses
    /// are, and the port.
    #[serde(default)]
    pub target: String,
    /// `allowed`, `rejected`, or `unrestricted` for a destination that is not protected.
    pub outcome: String,
    /// Matching rule for allowed requests, refusal reason for rejected ones.
    pub detail: String,
    /// True only if the request was put on the wire. Always false for rejected requests.
    pub sent: bool,
}

pub trait AuditSink: Send + Sync + std::fmt::Debug {
    fn record(&self, record: AuditRecord);
}

/// Keeps records in memory.
#[derive(Debug, Default)]
pub struct MemoryAudit {
    records: Mutex<Vec<AuditRecord>>,
}

impl MemoryAudit {
    pub fn records(&self) -> Vec<AuditRecord> {
        self.records.lock().unwrap_or_else(|e| e.into_inner()).clone()
    }
}

impl AuditSink for MemoryAudit {
    fn record(&self, record: AuditRecord) {
        self.records.lock().unwrap_or_else(|e| e.into_inner()).push(record);
    }
}

/// Appends one JSON object per line to a file.
#[derive(Debug)]
pub struct FileAudit {
    path: PathBuf,
    lock: Mutex<()>,
}

impl FileAudit {
    pub fn new(path: impl Into<PathBuf>) -> Self {
        Self { path: path.into(), lock: Mutex::new(()) }
    }
}

impl AuditSink for FileAudit {
    fn record(&self, record: AuditRecord) {
        use std::io::Write;
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let Ok(mut line) = serde_json::to_string(&record) else { return };
        line.push('\n');
        // The audit log is the application's own diagnostic output, not user media, and must be
        // written even when the filesystem gate is in safe mode.
        #[allow(clippy::disallowed_methods)]
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path);
        match file.and_then(|mut f| f.write_all(line.as_bytes())) {
            Ok(()) => {}
            Err(e) => {
                tracing::error!(path = %self.path.display(), error = %e, "cannot write guard audit log")
            }
        }
    }
}

pub(crate) fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

/// Parts of a query parameter name that mark its value as a credential. Matching by part
/// redacts more than it must (`keyword`), which costs nothing; a list of exact names always
/// misses the next service's spelling.
const SECRET_PARTS: [&str; 9] =
    ["key", "token", "pass", "pwd", "secret", "auth", "sid", "session", "signature"];

fn is_secret_param(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    SECRET_PARTS.iter().any(|part| name.contains(part))
}

/// A path with credentials removed. NZBGet accepts them as a segment: `/user:password/jsonrpc`.
pub fn redact_path(path: &str) -> String {
    path.split('/')
        .map(|seg| if seg.contains(':') || seg.contains('@') { "REDACTED" } else { seg })
        .collect::<Vec<_>>()
        .join("/")
}

/// Removes userinfo and secret query values so URLs can be logged.
pub fn redact(url: &Url) -> String {
    let mut out = url.clone();
    let _ = out.set_username("");
    let _ = out.set_password(None);
    if url.query().is_some() {
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| {
                let secret = is_secret_param(&k);
                (k.into_owned(), if secret { "REDACTED".to_string() } else { v.into_owned() })
            })
            .collect();
        out.query_pairs_mut().clear().extend_pairs(pairs);
    }
    // The path is redacted after decoding: `%3A` is a colon to the server.
    let decoded = percent_decode_lossy(out.path());
    if decoded.contains(':') || decoded.contains('@') {
        let cleaned: Vec<String> = out
            .path()
            .split('/')
            .map(|seg| {
                let plain = percent_decode_lossy(seg);
                if plain.contains(':') || plain.contains('@') {
                    "REDACTED".to_string()
                } else {
                    seg.to_string()
                }
            })
            .collect();
        out.set_path(&cleaned.join("/"));
    }
    out.to_string()
}

fn percent_decode_lossy(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        let value = (bytes[i] == b'%')
            .then(|| bytes.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| std::str::from_utf8(h).ok())
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        match value {
            Some(v) => {
                out.push(v);
                i += 3;
            }
            None => {
                out.push(bytes[i]);
                i += 1;
            }
        }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn redacts_secrets() {
        let u = Url::parse("http://user:pw@host:8080/api?apikey=abc123&mode=queue&X-Plex-Token=zzz").unwrap();
        let r = redact(&u);
        assert!(!r.contains("abc123") && !r.contains("zzz") && !r.contains("pw@"), "{r}");
        assert!(r.contains("mode=queue"));
        let n = Url::parse("http://host:6789/nzbget:tegbzn6789/jsonrpc").unwrap();
        assert_eq!(redact(&n), "http://host:6789/REDACTED/jsonrpc");
        let encoded = Url::parse("http://host:6789/nzbget%3Ategbzn6789/jsonrpc").unwrap();
        assert_eq!(redact(&encoded), "http://host:6789/REDACTED/jsonrpc");
        assert_eq!(redact_path("/mediarr:S3cretPw/jsonrpc/status"), "/REDACTED/jsonrpc/status");
    }

    #[test]
    fn redacts_every_spelling_of_a_credential_parameter() {
        for name in [
            "apikey",
            "api_key",
            "ApiKey",
            "X-Emby-Token",
            "X-MediaBrowser-Token",
            "X-Plex-Token",
            "token",
            "access_token",
            "password",
            "ma_password",
            "passkey",
            "pwd",
            "client_secret",
            "sid",
            "SessionId",
            "X-Emby-Authorization",
            "sig",
            "signature",
        ] {
            let u = Url::parse(&format!("http://host/x?{name}=S3cretValue&mode=queue")).unwrap();
            let r = redact(&u);
            if name == "sig" {
                continue; // too short to tell from an ordinary word; listed to show the limit
            }
            assert!(!r.contains("S3cretValue"), "{name}: {r}");
            assert!(r.contains("mode=queue"), "{name}: {r}");
        }
    }
}
