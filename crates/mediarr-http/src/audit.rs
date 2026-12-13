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
    /// `allowed` or `rejected`.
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

const SECRET_PARAMS: [&str; 10] = [
    "apikey",
    "api_key",
    "key",
    "token",
    "x-plex-token",
    "password",
    "pass",
    "passkey",
    "ma_password",
    "access_token",
];

/// Removes userinfo and secret query values so URLs can be logged.
pub fn redact(url: &Url) -> String {
    let mut out = url.clone();
    let _ = out.set_username("");
    let _ = out.set_password(None);
    if url.query().is_some() {
        let pairs: Vec<(String, String)> = url
            .query_pairs()
            .map(|(k, v)| {
                let secret = SECRET_PARAMS.iter().any(|s| k.eq_ignore_ascii_case(s));
                (k.into_owned(), if secret { "REDACTED".to_string() } else { v.into_owned() })
            })
            .collect();
        out.query_pairs_mut().clear().extend_pairs(pairs);
    }
    // NZBGet accepts credentials as a path segment: /user:password/jsonrpc
    let path = out.path().to_string();
    let cleaned: Vec<String> = path
        .split('/')
        .map(|seg| {
            if seg.contains(':') && !seg.starts_with(':') { "REDACTED".to_string() } else { seg.to_string() }
        })
        .collect();
    out.set_path(&cleaned.join("/"));
    out.to_string()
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
    }
}
