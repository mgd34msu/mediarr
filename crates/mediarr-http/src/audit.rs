//! Audit trail of every request made to a guarded host.
//!
//! A record that cannot be written is never dropped quietly: the client logs it at error
//! level, with what the record would have said, and counts it (see [`unrecorded`]).

use std::path::PathBuf;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{SystemTime, UNIX_EPOCH};

use url::Url;

/// Records that could not be written since the process started.
static UNRECORDED: AtomicU64 = AtomicU64::new(0);

/// How many audit records could not be written since the process started. Anything but zero
/// means the audit log is incomplete; each loss was also logged at error level.
pub fn unrecorded() -> u64 {
    UNRECORDED.load(Ordering::Relaxed)
}

/// Makes the loss of a record loud: an error in the log that carries the record's own
/// content, and one more on the counter.
pub(crate) fn lost(sink: &dyn AuditSink, record: &AuditRecord, problem: &str) {
    let lost = UNRECORDED.fetch_add(1, Ordering::Relaxed) + 1;
    tracing::error!(
        target: "mediarr::guard",
        sink = ?sink,
        %problem,
        guard = %record.guard,
        method = %record.method,
        url = %record.url,
        destination = %record.target,
        outcome = %record.outcome,
        detail = %record.detail,
        sent = record.sent,
        lost_so_far = lost,
        "a request could not be written to the audit log"
    );
}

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
    /// Whether the request was handed to the transport. False for a refused request: it was
    /// never handed over, and nothing of it left the process. True for a request the policy
    /// let pass. The record is written just before the hand-over, so that nothing leaves
    /// without one; `true` therefore does not say that a connection was made or that the
    /// request arrived, only that sending it was attempted.
    pub sent: bool,
}

pub trait AuditSink: Send + Sync + std::fmt::Debug {
    /// Keeps the record, or says why it could not be kept. The caller makes a failure loud.
    fn record(&self, record: &AuditRecord) -> Result<(), String>;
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
    fn record(&self, record: &AuditRecord) -> Result<(), String> {
        self.records.lock().unwrap_or_else(|e| e.into_inner()).push(record.clone());
        Ok(())
    }
}

/// Appends one JSON object per line to a file.
///
/// The file is written directly, not through the filesystem gate (`mediarr_fs::Fs`), and that
/// is deliberate. In safe mode the gate confines every write to the data directory, and this
/// record is kept beside the live environment file, in the project, which is not the data
/// directory; safe mode is exactly when the record matters most. Moving the record into the
/// data directory when safe mode starts would split one trail over two files. So the sink
/// does the little the gate would have done for it: it only ever appends, to a path fixed
/// when it was built, and it refuses to write through a link or onto anything that is not a
/// regular file, so that it cannot be pointed at a file of the user's. It creates the file
/// but not the directory: where the directory is missing every record is reported lost.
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
    fn record(&self, record: &AuditRecord) -> Result<(), String> {
        use std::io::Write;
        let _held = self.lock.lock().unwrap_or_else(|e| e.into_inner());
        let at = self.path.display();
        let mut line = serde_json::to_string(record).map_err(|e| format!("cannot encode the record: {e}"))?;
        line.push('\n');
        match self.path.symlink_metadata() {
            Ok(meta) if !meta.is_file() => {
                return Err(format!("{at} is not a regular file; nothing is written through it"));
            }
            Ok(_) => {}
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
            Err(e) => return Err(format!("cannot look at {at}: {e}")),
        }
        #[allow(clippy::disallowed_methods)]
        let file = std::fs::OpenOptions::new().create(true).append(true).open(&self.path);
        file.and_then(|mut f| f.write_all(line.as_bytes())).map_err(|e| format!("cannot write {at}: {e}"))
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
            "signature",
        ] {
            let u = Url::parse(&format!("http://host/x?{name}=S3cretValue&mode=queue")).unwrap();
            let r = redact(&u);
            assert!(!r.contains("S3cretValue"), "{name}: {r}");
            assert!(r.contains("mode=queue"), "{name}: {r}");
        }
    }

    #[test]
    fn a_parameter_name_that_holds_none_of_the_known_parts_is_not_redacted() {
        // The limit of telling credentials by the parts of their names: `sig` is too short to
        // tell from an ordinary word, so it is not on the list, and its value stays.
        let short = redact(&Url::parse("http://host/x?sig=S3cretValue&mode=queue").unwrap());
        assert_eq!(short, "http://host/x?sig=S3cretValue&mode=queue");
        // Matching by part still takes more than it must, which costs nothing.
        let wide = redact(&Url::parse("http://host/x?keyword=ubuntu&monkey=1").unwrap());
        assert_eq!(wide, "http://host/x?keyword=REDACTED&monkey=REDACTED");
    }
}
