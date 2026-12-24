//! Updating Mediarr in place: from its source (a git repository it clones and pulls, or a
//! folder on this machine) or from an archive (a built program, or source to build).
//!
//! An update goes in two steps. Preparing gets the source, builds it when it is source (the
//! web interface with Bun, the program with Cargo) and puts the new program aside, in
//! `updates/staged` in the data directory, after starting it once to read its version.
//! Installing takes a backup, and then restarts: once the database is closed, the program the
//! service was started from is replaced by the new one, the old one is kept beside it with
//! `.previous` added to its name, and the new one is started in the same process.
//!
//! Before the new program is handed the process, it is run once with `--check-start`: it
//! opens the data directory and the database as a start would (bringing the database up to
//! its version) and exits. If that fails, the old program is put back at once, with the
//! database as it was just before (SQLite: a copy made while it was closed; PostgreSQL: the
//! backup taken before, to restore by hand), and started again. A new program that passes
//! the check and still fails later is put back by itself: when opening or starting fails, or
//! when it ends before it is serving three times in a row.
//!
//! Nothing is fetched from anywhere but the repository the user set. Nothing is reported to
//! anybody. In safe mode nothing of this runs: it runs programs and replaces a file outside
//! the data directory. In a container it does not either: the next image would undo it.

pub mod archive;

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use chrono::{DateTime, Utc};
use mediarr_core::Core;
use mediarr_core::backups::BackupKind;
use mediarr_core::commands::{CommandContext, CommandHandler, Exclusivity};
use mediarr_core::config::Config;
use mediarr_core::settings::Section;
use mediarr_db::DbConfig;
use mediarr_fs::{Fs, Program};
use serde::{Deserialize, Serialize};
use sha2::Digest;
use tokio::io::AsyncReadExt;

/// The command that prepares an update.
pub const PREPARE: &str = "PrepareUpdate";

const BINARY: &str = if cfg!(windows) { "mediarr.exe" } else { "mediarr" };
const RUNNING: &str = env!("CARGO_PKG_VERSION");
/// How many times the new program may end before it is serving, before the old one is put back.
const ATTEMPTS: u32 = 3;
/// Lines of the log of the last preparation that are kept.
const LOG_LINES: usize = 50_000;

static INSTALL_PATH: OnceLock<Option<PathBuf>> = OnceLock::new();

/// The program this process was started from, as it was named when it started. After an
/// update has swapped the files, the process's own file has another name; this one does not.
pub fn install_path() -> Option<PathBuf> {
    INSTALL_PATH
        .get_or_init(|| {
            let path = std::env::current_exe().ok()?;
            // A program replaced on disk while it runs is listed with this note on Linux.
            let text = path.to_string_lossy();
            Some(match text.strip_suffix(" (deleted)") {
                Some(stripped) => PathBuf::from(stripped),
                None => path,
            })
        })
        .clone()
}

/// Where the update source is and which programs build it.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", default)]
#[schema(as = UpdateSettings)]
pub struct UpdateSettings {
    /// A git repository to clone and pull: an `https://`, `ssh://` or `git@host:path` address.
    pub repository: String,
    /// The branch of the repository; its default branch when empty.
    pub branch: String,
    /// A folder on this machine with the source. When it is a git checkout with an upstream
    /// branch, it is pulled first.
    pub source_folder: String,
    /// The git program; looked for on this machine when empty.
    pub git: String,
    /// The cargo program; looked for on this machine when empty.
    pub cargo: String,
    /// The bun program; looked for on this machine when empty.
    pub bun: String,
}

impl Section for UpdateSettings {
    const KEY: &'static str = "updates";

    fn validate(&self) -> Result<(), String> {
        let repository = self.repository.trim();
        if !repository.is_empty() {
            let scp = repository
                .split_once(':')
                .is_some_and(|(host, path)| host.contains('@') && !host.contains('/') && !path.is_empty());
            let url = url::Url::parse(repository)
                .is_ok_and(|url| matches!(url.scheme(), "https" | "http" | "ssh" | "git" | "file"));
            if repository.starts_with('-') || repository.contains(char::is_whitespace) || !(scp || url) {
                return Err("the repository is an https://, ssh:// or git@host:path address".into());
            }
        }
        let branch = self.branch.trim();
        if branch.starts_with('-')
            || !branch.chars().all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-' | '/'))
        {
            return Err("the branch is a branch name: letters, digits, '.', '_', '-' and '/'".into());
        }
        for (what, path) in [
            ("source folder", &self.source_folder),
            ("git program", &self.git),
            ("cargo program", &self.cargo),
            ("bun program", &self.bun),
        ] {
            let path = path.trim();
            if !path.is_empty() && !Path::new(path).is_absolute() {
                return Err(format!("the {what} is a full path, or empty"));
            }
        }
        Ok(())
    }
}

/// A new program, ready to install.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Staged {
    pub version: String,
    /// SHA-256 of the program, in hex.
    pub sha256: String,
    pub size: u64,
    /// Where it came from: the repository and branch, the folder, or the archive.
    pub origin: String,
    /// The commit it was built from, when the source was a git checkout.
    pub commit: Option<String>,
    pub prepared_at: DateTime<Utc>,
}

/// How an update ended.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateOutcome {
    /// `installed`, `rolledBack` or `failed`.
    pub outcome: String,
    pub from_version: String,
    pub to_version: String,
    pub message: String,
    pub at: DateTime<Utc>,
}

/// What the updater installed last.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Installed {
    pub version: String,
    pub commit: Option<String>,
    pub origin: String,
    pub sha256: String,
    pub installed_at: DateTime<Utc>,
}

/// The update that is to be installed at the restart.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Plan {
    sha256: String,
    backup: Option<String>,
}

/// The SQLite database as it was just before the program was replaced.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct DatabaseCopy {
    live: PathBuf,
    copy: PathBuf,
    /// Whether its write-ahead log was copied too.
    wal: bool,
}

/// An update whose new program has not yet come up.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Pending {
    install_path: PathBuf,
    previous_path: PathBuf,
    from_version: String,
    to_version: String,
    sha256: String,
    origin: String,
    commit: Option<String>,
    database: Option<DatabaseCopy>,
    backup: Option<String>,
    attempts: u32,
    started_at: DateTime<Utc>,
}

/// How the staged program compares with the one that runs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Comparison {
    Newer,
    Same,
    Older,
}

#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StagedView {
    #[serde(flatten)]
    pub staged: Staged,
    pub comparison: Comparison,
}

/// The state of updating.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateStatus {
    /// The version that runs.
    pub version: String,
    /// The program that is replaced by an update.
    pub install_path: Option<String>,
    /// What the updater installed, when that is the version that runs.
    pub installed: Option<Installed>,
    /// A new program that is ready to install.
    pub staged: Option<StagedView>,
    /// How the last update ended.
    pub last: Option<UpdateOutcome>,
    /// Whether an update is being prepared.
    pub preparing: bool,
    /// Why updates cannot be prepared or installed here; null when they can.
    pub blocked: Option<String>,
}

/// The log of the last preparation.
#[derive(Debug, Clone, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct UpdateLog {
    /// Which preparation this is the log of; it changes when another starts.
    pub run: u64,
    /// The lines after the one asked for.
    pub lines: Vec<String>,
    /// The number of lines so far: ask for the lines after this next time.
    pub next: usize,
    pub preparing: bool,
}

/// Where the update keeps its files, in the data directory.
#[derive(Debug, Clone)]
struct Paths(PathBuf);

impl Paths {
    fn new(data_dir: &Path) -> Self {
        Self(data_dir.join("updates"))
    }
    fn staged_dir(&self) -> PathBuf {
        self.0.join("staged")
    }
    fn staged_program(&self) -> PathBuf {
        self.staged_dir().join(BINARY)
    }
    fn staged_file(&self) -> PathBuf {
        self.0.join("staged.json")
    }
    fn plan(&self) -> PathBuf {
        self.0.join("install.json")
    }
    fn pending(&self) -> PathBuf {
        self.0.join("pending.json")
    }
    fn result(&self) -> PathBuf {
        self.0.join("result.json")
    }
    fn installed(&self) -> PathBuf {
        self.0.join("installed.json")
    }
    fn rollback(&self) -> PathBuf {
        self.0.join("rollback")
    }
    fn source(&self) -> PathBuf {
        self.0.join("source")
    }
    fn target(&self) -> PathBuf {
        self.0.join("target")
    }
    fn unpacked(&self) -> PathBuf {
        self.0.join("unpacked")
    }
    fn archives(&self) -> PathBuf {
        self.0.join("archives")
    }
    fn log(&self) -> PathBuf {
        self.0.join("prepare.log")
    }
}

async fn read_json<T: serde::de::DeserializeOwned>(fs: &Fs, path: &Path) -> Option<T> {
    let bytes = fs.read(path).await.ok()?;
    serde_json::from_slice(&bytes).ok()
}

async fn write_json<T: Serialize>(fs: &Fs, path: &Path, value: &T) -> Result<(), String> {
    if let Some(parent) = path.parent() {
        fs.create_dir_all(parent).await.map_err(|e| e.to_string())?;
    }
    let bytes = serde_json::to_vec_pretty(value).map_err(|e| e.to_string())?;
    fs.write_atomic(path, bytes).await.map_err(|e| e.to_string())
}

async fn sha256_of(fs: &Fs, path: &Path) -> Result<String, String> {
    let mut file = fs.open(path).await.map_err(|e| e.to_string())?;
    let mut hasher = sha2::Sha256::new();
    let mut buffer = vec![0u8; 1024 * 1024];
    loop {
        let n = file.read(&mut buffer).await.map_err(|e| e.to_string())?;
        if n == 0 {
            break;
        }
        hasher.update(&buffer[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

fn compare(staged: &str, running: &str) -> Comparison {
    match (semver::Version::parse(staged), semver::Version::parse(running)) {
        (Ok(a), Ok(b)) if a > b => Comparison::Newer,
        (Ok(a), Ok(b)) if a < b => Comparison::Older,
        _ => Comparison::Same,
    }
}

fn with_suffix(path: &Path, suffix: &str) -> PathBuf {
    let mut name = path.file_name().map(|n| n.to_os_string()).unwrap_or_default();
    name.push(suffix);
    path.with_file_name(name)
}

/// Percent-encodes proxy credentials for a URL's userinfo, so a name or password that holds
/// `@`, `:`, `/` or other characters cannot break the proxy URL apart.
fn encode_userinfo(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
            out.push(byte as char);
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

#[cfg(unix)]
async fn make_runnable(fs: &Fs, path: &Path) -> Result<(), String> {
    use std::os::unix::fs::PermissionsExt;
    fs.set_permissions(path, std::fs::Permissions::from_mode(0o755)).await.map_err(|e| e.to_string())
}

#[cfg(not(unix))]
async fn make_runnable(_fs: &Fs, _path: &Path) -> Result<(), String> {
    Ok(())
}

/// Why updates cannot run on this installation, or `None` when they can.
fn blocked(fs: &Fs) -> Option<String> {
    if fs.safe_mode() {
        return Some(
            "Safe mode is on. Updating runs programs and replaces a file outside the data directory, which safe mode does not allow."
                .into(),
        );
    }
    match mediarr_core::host::update_mechanism() {
        "external" => {}
        "docker" => {
            return Some(
                "Mediarr runs in a container: update it by pulling the new image and recreating the container. A program replaced inside the container would be undone by the next image."
                    .into(),
            );
        }
        other => return Some(format!("Mediarr was installed with {other}: update it with {other}.")),
    }
    if install_path().is_none() {
        return Some("The program this runs from could not be found.".into());
    }
    None
}

/// What an archive turned out to hold.
enum Found {
    Program(PathBuf),
    Source(PathBuf),
}

/// What to prepare an update from.
#[derive(Debug, Clone, Deserialize, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PrepareRequest {
    /// `repository`, `folder` or `archive`.
    pub source: String,
    /// The archive: a full path on this machine.
    #[serde(default)]
    pub path: Option<String>,
    /// The name the archive is shown with; its file name when absent.
    #[serde(default)]
    pub name: Option<String>,
    /// The SHA-256 the archive must have, in hex.
    #[serde(default)]
    pub sha256: Option<String>,
}

/// Prepares and installs updates.
#[derive(Debug)]
pub struct Updater {
    core: Core,
    paths: Paths,
    log: Mutex<Vec<String>>,
    run: AtomicU64,
    preparing: AtomicBool,
}

/// Holds the "an update is being prepared" flag up for as long as it is held, and puts it down
/// on drop. Because the drop runs whether preparing returns, is cancelled (its future dropped)
/// or unwinds on a panic, the flag can never be left stuck, which would otherwise refuse every
/// later prepare, install and discard until the process restarted.
struct PreparingGuard<'a>(&'a AtomicBool);

impl Drop for PreparingGuard<'_> {
    fn drop(&mut self) {
        self.0.store(false, Ordering::SeqCst);
    }
}

impl Updater {
    fn fs(&self) -> &Fs {
        self.core.fs()
    }

    fn say(&self, line: impl Into<String>) {
        let line = line.into();
        let mut log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        if log.len() >= LOG_LINES {
            log.drain(..LOG_LINES / 10);
        }
        log.push(line);
    }

    pub fn blocked(&self) -> Option<String> {
        blocked(self.fs())
    }

    pub fn log(&self, after: usize) -> UpdateLog {
        let log = self.log.lock().unwrap_or_else(|e| e.into_inner());
        let start = after.min(log.len());
        UpdateLog {
            run: self.run.load(Ordering::Relaxed),
            lines: log[start..].to_vec(),
            next: log.len(),
            preparing: self.preparing.load(Ordering::Relaxed),
        }
    }

    pub async fn status(&self) -> UpdateStatus {
        let fs = self.fs();
        let installed: Option<Installed> =
            read_json(fs, &self.paths.installed()).await.filter(|i: &Installed| i.version == RUNNING);
        let staged: Option<Staged> = if fs.exists(&self.paths.staged_program()).await {
            read_json(fs, &self.paths.staged_file()).await
        } else {
            None
        };
        UpdateStatus {
            version: RUNNING.to_string(),
            install_path: install_path().map(|p| p.display().to_string()),
            installed,
            staged: staged.map(|staged| {
                let comparison = compare(&staged.version, RUNNING);
                StagedView { staged, comparison }
            }),
            last: read_json(fs, &self.paths.result()).await,
            preparing: self.preparing.load(Ordering::Relaxed),
            blocked: self.blocked(),
        }
    }

    /// Where an uploaded archive is kept: the one before it is removed.
    pub async fn archive_slot(&self) -> Result<PathBuf, String> {
        if let Some(reason) = self.blocked() {
            return Err(reason);
        }
        let dir = self.paths.archives();
        if self.fs().exists(&dir).await {
            self.fs().remove_dir_all(&dir).await.map_err(|e| e.to_string())?;
        }
        self.fs().create_dir_all(&dir).await.map_err(|e| e.to_string())?;
        Ok(dir.join("upload"))
    }

    /// Throws the staged program away, with anything that points at it.
    pub async fn discard(&self) -> Result<(), String> {
        if self.preparing.load(Ordering::Relaxed) {
            return Err("an update is being prepared".into());
        }
        let fs = self.fs();
        if fs.exists(&self.paths.staged_dir()).await {
            fs.remove_dir_all(&self.paths.staged_dir()).await.map_err(|e| e.to_string())?;
        }
        if fs.exists(&self.paths.staged_file()).await {
            fs.remove_file(&self.paths.staged_file()).await.map_err(|e| e.to_string())?;
        }
        // A plan or a start record left behind would act on the program that is now gone: a plan
        // would make the next restart try to install an update that is no longer there and record
        // a failure, and a start record would make the next start count attempts against, and roll
        // back, a version that is already running. Clear both so discarding leaves nothing behind.
        if fs.exists(&self.paths.plan()).await {
            fs.remove_file(&self.paths.plan()).await.map_err(|e| e.to_string())?;
        }
        if fs.exists(&self.paths.pending()).await {
            fs.remove_file(&self.paths.pending()).await.map_err(|e| e.to_string())?;
        }
        Ok(())
    }

    /// Takes a backup, leaves the plan for the restart, and restarts.
    pub async fn install(&self, allow_older: bool) -> Result<String, String> {
        if let Some(reason) = self.blocked() {
            return Err(reason);
        }
        if self.preparing.load(Ordering::Relaxed) {
            return Err("an update is being prepared; install it when it is ready".into());
        }
        let fs = self.fs();
        let program = self.paths.staged_program();
        let Some(staged) = read_json::<Staged>(fs, &self.paths.staged_file()).await else {
            return Err("no update is ready to install".into());
        };
        if !fs.exists(&program).await || sha256_of(fs, &program).await? != staged.sha256 {
            return Err(
                "the program that was prepared has changed or is gone; prepare the update again".into()
            );
        }
        if compare(&staged.version, RUNNING) == Comparison::Older && !allow_older {
            return Err(format!(
                "version {} is older than version {RUNNING}, which runs; confirm that the older version is to be installed",
                staged.version
            ));
        }
        let target = install_path().ok_or("the program this runs from could not be found")?;
        let dir = target.parent().ok_or("the program this runs from is not in a folder")?;
        // The folder of the program must take a new file and a rename, or nothing is begun.
        let probe = dir.join(format!(".{BINARY}-update-{}", std::process::id()));
        if let Err(error) = fs.write(&probe, b"").await {
            return Err(format!(
                "Mediarr cannot write in {}, the folder of its program ({error}). Give the user Mediarr runs as write access to that folder; for the systemd service, see docs/install.md, \"Updating in place\".",
                dir.display()
            ));
        }
        let _ = fs.remove_file(&probe).await;
        let backup = self.core.backups().create(BackupKind::Update).await.map_err(|e| e.to_string())?;
        write_json(
            fs,
            &self.paths.plan(),
            &Plan { sha256: staged.sha256.clone(), backup: Some(backup.name.clone()) },
        )
        .await?;
        tracing::warn!(from = RUNNING, to = %staged.version, backup = %backup.name, "installing an update; restarting");
        self.core.lifecycle().request(mediarr_core::host::StopRequest::Restart);
        Ok(format!(
            "The backup {} was made. Mediarr restarts with version {} now.",
            backup.name, staged.version
        ))
    }

    /// Prepares an update: gets the source, builds it, and stages the program.
    async fn prepare(&self, ctx: &CommandContext, request: PrepareRequest) -> Result<String, String> {
        if let Some(reason) = self.blocked() {
            return Err(reason);
        }
        if self.preparing.swap(true, Ordering::SeqCst) {
            return Err("an update is being prepared already".into());
        }
        // From here the flag is lowered on every way out, including a panic or a cancel.
        let _preparing = PreparingGuard(&self.preparing);
        self.log.lock().unwrap_or_else(|e| e.into_inner()).clear();
        self.run.fetch_add(1, Ordering::Relaxed);
        let result = self.prepare_from(ctx, &request).await;
        match &result {
            Ok(message) => self.say(message.clone()),
            Err(message) => self.say(format!("Stopped: {message}")),
        }
        let text = self.log.lock().unwrap_or_else(|e| e.into_inner()).join("\n");
        let _ = self.fs().write_atomic(&self.paths.log(), text).await;
        result
    }

    async fn prepare_from(&self, ctx: &CommandContext, request: &PrepareRequest) -> Result<String, String> {
        let settings: UpdateSettings = self.core.settings().get();
        let fs = self.fs();
        fs.create_dir_all(&self.paths.0).await.map_err(|e| e.to_string())?;
        let (found, origin, commit) = match request.source.as_str() {
            "repository" => {
                let url = settings.repository.trim();
                if url.is_empty() {
                    return Err("no repository is set".into());
                }
                let dir = self.paths.source();
                self.fetch_repository(ctx, &settings, url, &dir).await?;
                let commit = self.commit_of(&settings, &dir).await;
                let branch = settings.branch.trim();
                let origin = if branch.is_empty() { url.to_string() } else { format!("{url} ({branch})") };
                (Found::Source(dir), origin, commit)
            }
            "folder" => {
                let folder = settings.source_folder.trim();
                if folder.is_empty() {
                    return Err("no source folder is set".into());
                }
                let dir = PathBuf::from(folder);
                if !self.is_source(&dir).await {
                    return Err(format!("{} does not hold the Mediarr source", dir.display()));
                }
                self.pull_folder(ctx, &settings, &dir).await?;
                let commit = self.commit_of(&settings, &dir).await;
                (Found::Source(dir), folder.to_string(), commit)
            }
            "archive" => {
                let path = PathBuf::from(request.path.as_deref().unwrap_or_default().trim());
                if !path.is_absolute() {
                    return Err("the archive is a full path on this machine".into());
                }
                let name = request.name.clone().unwrap_or_else(|| {
                    path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default()
                });
                let found = self.open_archive(ctx, &path, request.sha256.as_deref()).await?;
                (found, format!("archive {name}"), None)
            }
            other => return Err(format!("{other} is not a source: repository, folder or archive")),
        };
        if ctx.is_cancelled() {
            return Err("stopped".into());
        }
        let program = match found {
            Found::Program(program) => program,
            Found::Source(root) => self.build(ctx, &settings, &root).await?,
        };
        let staged = self.stage(&program, origin, commit).await?;
        if fs.exists(&self.paths.unpacked()).await {
            let _ = fs.remove_dir_all(&self.paths.unpacked()).await;
        }
        if fs.exists(&self.paths.archives()).await {
            let _ = fs.remove_dir_all(&self.paths.archives()).await;
        }
        let comparison = match compare(&staged.version, RUNNING) {
            Comparison::Newer => "newer than",
            Comparison::Same => "the same version as",
            Comparison::Older => "older than",
        };
        Ok(format!("Version {} is ready to install ({comparison} {RUNNING}, which runs).", staged.version))
    }

    async fn is_source(&self, dir: &Path) -> bool {
        let fs = self.fs();
        fs.exists(&dir.join("Cargo.toml")).await
            && fs.exists(&dir.join("crates").join("mediarr-server").join("Cargo.toml")).await
            && fs.exists(&dir.join("web").join("package.json")).await
    }

    /// Finds a program: the one set, else on the search path and in the usual places.
    async fn program(&self, name: &str, configured: &str) -> Result<PathBuf, String> {
        let fs = self.fs();
        let configured = configured.trim();
        if !configured.is_empty() {
            let path = PathBuf::from(configured);
            return if fs.exists(&path).await {
                Ok(path)
            } else {
                Err(format!("the {name} program is set to {}, which does not exist", path.display()))
            };
        }
        let file = format!("{name}{}", std::env::consts::EXE_SUFFIX);
        let mut dirs: Vec<PathBuf> =
            std::env::var_os("PATH").map(|p| std::env::split_paths(&p).collect()).unwrap_or_default();
        if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE")) {
            let home = PathBuf::from(home);
            dirs.push(home.join(".cargo").join("bin"));
            dirs.push(home.join(".bun").join("bin"));
            dirs.push(home.join(".local").join("bin"));
        }
        for fixed in ["/usr/local/bin", "/usr/bin", "/opt/homebrew/bin"] {
            dirs.push(PathBuf::from(fixed));
        }
        for dir in dirs {
            let candidate = dir.join(&file);
            if fs.exists(&candidate).await {
                return Ok(candidate);
            }
        }
        Err(format!(
            "{name} was not found on this machine: install it, or set where it is under Updates, Source"
        ))
    }

    /// The proxy variables the update programs (git, bun, cargo) are given when the general
    /// proxy is on, so a machine that reaches the internet only through it can still fetch and
    /// build. The credentials go in the URL, SOCKS as `socks5h://`/`socks4a://` so that name
    /// lookup goes through the proxy too, and `NO_PROXY` carries the bypass list. When the proxy
    /// bypasses local addresses, it also carries what Mediarr's own requests reach directly
    /// then: localhost, the private networks and the names of a local network. `repository` is
    /// the address git is sent to, or empty: `NO_PROXY` cannot say "every name without a dot",
    /// so a repository at such a name is listed itself. Empty when no proxy is set.
    fn proxy_env(&self, repository: &str) -> Vec<(&'static str, String)> {
        use mediarr_http::ProxyKind;
        let proxy: mediarr_core::proxy::ProxySettings = self.core.settings().get();
        let host = proxy.hostname.trim();
        if !proxy.enabled || host.is_empty() || proxy.port == 0 {
            return Vec::new();
        }
        let scheme = match proxy.kind {
            ProxyKind::Http if proxy.use_ssl => "https",
            ProxyKind::Http => "http",
            ProxyKind::Socks4 => "socks4a",
            ProxyKind::Socks5 => "socks5h",
        };
        let host =
            if host.contains(':') && !host.starts_with('[') { format!("[{host}]") } else { host.to_string() };
        let user = proxy.username.trim();
        let auth = if user.is_empty() {
            String::new()
        } else if proxy.password.is_empty() {
            format!("{}@", encode_userinfo(user))
        } else {
            format!("{}:{}@", encode_userinfo(user), encode_userinfo(&proxy.password))
        };
        let url = format!("{scheme}://{auth}{host}:{}", proxy.port);
        let mut no_proxy: Vec<String> = proxy
            .bypass_filter
            .split([',', ';'])
            .map(|s| s.trim().trim_start_matches('*').to_string())
            .filter(|s| !s.is_empty())
            .collect();
        if proxy.bypass_local_addresses {
            no_proxy.extend(
                [
                    "localhost",
                    "127.0.0.0/8",
                    "::1",
                    "10.0.0.0/8",
                    "172.16.0.0/12",
                    "192.168.0.0/16",
                    "169.254.0.0/16",
                    "fc00::/7",
                    "fe80::/10",
                    ".localhost",
                    ".local",
                    ".lan",
                    ".home.arpa",
                    ".internal",
                ]
                .map(str::to_string),
            );
            if let Ok(url) = url::Url::parse(repository)
                && let Some(name) = url.domain().map(|name| name.trim_end_matches('.'))
                && !name.contains('.')
            {
                no_proxy.push(name.to_string());
            }
        }
        let no_proxy = no_proxy.join(",");
        vec![
            ("HTTPS_PROXY", url.clone()),
            ("HTTP_PROXY", url.clone()),
            ("https_proxy", url.clone()),
            ("http_proxy", url.clone()),
            ("ALL_PROXY", url.clone()),
            ("all_proxy", url),
            ("NO_PROXY", no_proxy.clone()),
            ("no_proxy", no_proxy),
        ]
    }

    /// Adds [`Updater::proxy_env`] to a program's environment.
    fn with_proxy(&self, mut spec: Program, repository: &str) -> Program {
        for (name, value) in self.proxy_env(repository) {
            spec = spec.env(name, value);
        }
        spec
    }

    /// Runs one step, showing what it prints as it goes.
    async fn step(
        &self,
        ctx: &CommandContext,
        title: &str,
        program: &Path,
        spec: Program,
    ) -> Result<(), String> {
        self.step_to("", ctx, title, program, spec).await
    }

    /// [`Updater::step`] for a step of git that reaches the repository at the address given.
    async fn step_to(
        &self,
        repository: &str,
        ctx: &CommandContext,
        title: &str,
        program: &Path,
        spec: Program,
    ) -> Result<(), String> {
        self.say(format!("» {title}"));
        ctx.progress(title.to_string()).await;
        let (sender, mut lines) = tokio::sync::mpsc::unbounded_channel();
        // The build steps (git, bun, cargo) reach the network, so they go through the general
        // proxy when one is set; on a machine that only the proxy can leave, a direct clone or
        // fetch would otherwise fail.
        let run = self.fs().run_program_lines(program, self.with_proxy(spec, repository), sender);
        tokio::pin!(run);
        loop {
            tokio::select! {
                Some(line) = lines.recv() => self.say(line),
                result = &mut run => {
                    while let Ok(line) = lines.try_recv() {
                        self.say(line);
                    }
                    return match result {
                        Ok(Some(0)) => Ok(()),
                        Ok(Some(code)) => Err(format!("{title} failed (exit code {code})")),
                        Ok(None) => Err(format!("{title} was ended by a signal")),
                        Err(error) => Err(format!("{title}: {error}")),
                    };
                }
                () = ctx.cancelled() => return Err("stopped".into()),
            }
        }
    }

    fn git_spec(args: &[&str]) -> Program {
        Program::new()
            .args(args.iter().copied())
            .env("GIT_TERMINAL_PROMPT", "0")
            .env("GIT_ASKPASS", "")
            .timeout(Duration::from_secs(30 * 60))
    }

    async fn fetch_repository(
        &self,
        ctx: &CommandContext,
        settings: &UpdateSettings,
        url: &str,
        dir: &Path,
    ) -> Result<(), String> {
        let fs = self.fs();
        let git = self.program("git", &settings.git).await?;
        let branch = settings.branch.trim();
        let here = dir.to_string_lossy().into_owned();
        if fs.exists(&dir.join(".git")).await {
            let wanted = if branch.is_empty() { "HEAD" } else { branch };
            self.step(
                ctx,
                "git remote set-url",
                &git,
                Self::git_spec(&["-C", &here, "remote", "set-url", "origin", url]),
            )
            .await?;
            self.step_to(
                url,
                ctx,
                "git fetch",
                &git,
                Self::git_spec(&["-C", &here, "fetch", "--depth", "1", "origin", wanted]),
            )
            .await?;
            self.step(
                ctx,
                "git reset",
                &git,
                Self::git_spec(&["-C", &here, "reset", "--hard", "FETCH_HEAD"]),
            )
            .await?;
            self.step(
                ctx,
                "git clean",
                &git,
                Self::git_spec(&["-C", &here, "clean", "-ffdx", "-e", "node_modules"]),
            )
            .await
        } else {
            if fs.exists(dir).await {
                fs.remove_dir_all(dir).await.map_err(|e| e.to_string())?;
            }
            let mut args = vec!["clone", "--depth", "1", "--single-branch"];
            if !branch.is_empty() {
                args.extend(["--branch", branch]);
            }
            args.extend(["--", url, &here]);
            self.step_to(url, ctx, "git clone", &git, Self::git_spec(&args)).await
        }
    }

    async fn pull_folder(
        &self,
        ctx: &CommandContext,
        settings: &UpdateSettings,
        dir: &Path,
    ) -> Result<(), String> {
        if !self.fs().exists(&dir.join(".git")).await {
            self.say("The folder is not a git checkout; it is built as it is.");
            return Ok(());
        }
        let git = self.program("git", &settings.git).await?;
        let here = dir.to_string_lossy().into_owned();
        let upstream = self
            .fs()
            .run_program(
                &git,
                Self::git_spec(&["-C", &here, "rev-parse", "--abbrev-ref", "--symbolic-full-name", "@{u}"])
                    .timeout(Duration::from_secs(60)),
            )
            .await
            .map_err(|e| e.to_string())?;
        if !upstream.success() {
            self.say("The folder's branch has no upstream to pull from; it is built as it is.");
            return Ok(());
        }
        // The address the branch is pulled from; without one, git says itself what is wrong.
        let url = self
            .fs()
            .run_program(
                &git,
                Self::git_spec(&["-C", &here, "ls-remote", "--get-url"]).timeout(Duration::from_secs(60)),
            )
            .await
            .map_err(|e| e.to_string())?;
        let url = url.stdout_text();
        self.step_to(url.trim(), ctx, "git pull", &git, Self::git_spec(&["-C", &here, "pull", "--ff-only"]))
            .await
    }

    async fn commit_of(&self, settings: &UpdateSettings, dir: &Path) -> Option<String> {
        if !self.fs().exists(&dir.join(".git")).await {
            return None;
        }
        let git = self.program("git", &settings.git).await.ok()?;
        let here = dir.to_string_lossy().into_owned();
        let out = self
            .fs()
            .run_program(
                &git,
                Self::git_spec(&["-C", &here, "rev-parse", "--short=12", "HEAD"])
                    .timeout(Duration::from_secs(60)),
            )
            .await
            .ok()?;
        let commit = out.stdout_text().trim().to_string();
        (out.success() && !commit.is_empty()).then_some(commit)
    }

    async fn open_archive(
        &self,
        ctx: &CommandContext,
        path: &Path,
        expected: Option<&str>,
    ) -> Result<Found, String> {
        let fs = self.fs();
        if !fs.exists(path).await {
            return Err(format!("{} does not exist", path.display()));
        }
        ctx.progress("Checking the archive").await;
        let sha = sha256_of(fs, path).await?;
        self.say(format!("SHA-256 of the archive: {sha}"));
        if let Some(expected) = expected.map(str::trim).filter(|e| !e.is_empty())
            && !expected.eq_ignore_ascii_case(&sha)
        {
            return Err(format!("the archive's SHA-256 is {sha}, not {expected}"));
        }
        let into = self.paths.unpacked();
        if fs.exists(&into).await {
            fs.remove_dir_all(&into).await.map_err(|e| e.to_string())?;
        }
        ctx.progress("Unpacking the archive").await;
        let unpacked = archive::unpack(fs, path, &into).await?;
        self.say(format!(
            "Unpacked {} files ({} bytes){}.",
            unpacked.files,
            unpacked.bytes,
            if unpacked.skipped > 0 {
                format!("; {} links were left out", unpacked.skipped)
            } else {
                String::new()
            }
        ));
        // A program anywhere near the top wins over source; source is built.
        let mut level = vec![into.clone()];
        let mut source = None;
        for _ in 0..4 {
            let mut next = Vec::new();
            for dir in &level {
                if source.is_none() && self.is_source(dir).await {
                    source = Some(dir.clone());
                }
                for entry in fs.read_dir(dir).await.map_err(|e| e.to_string())? {
                    if entry.is_file && entry.file_name == BINARY {
                        self.say(format!("The archive holds a program: {}", entry.path.display()));
                        return Ok(Found::Program(entry.path));
                    }
                    if entry.is_dir && entry.file_name != "node_modules" && entry.file_name != "target" {
                        next.push(entry.path);
                    }
                }
            }
            level = next;
        }
        match source {
            Some(dir) => {
                self.say(format!("The archive holds source: {}", dir.display()));
                Ok(Found::Source(dir))
            }
            None => Err(format!("the archive holds neither a {BINARY} program nor the Mediarr source")),
        }
    }

    /// Whether the general proxy is a SOCKS proxy the build steps would be sent through. `bun`
    /// speaks only to an HTTP proxy, so `bun install` cannot fetch its packages through this one.
    fn build_blocked_by_socks_proxy(&self) -> bool {
        use mediarr_http::ProxyKind;
        let proxy: mediarr_core::proxy::ProxySettings = self.core.settings().get();
        proxy.enabled
            && !proxy.hostname.trim().is_empty()
            && proxy.port != 0
            && matches!(proxy.kind, ProxyKind::Socks4 | ProxyKind::Socks5)
    }

    async fn build(
        &self,
        ctx: &CommandContext,
        settings: &UpdateSettings,
        root: &Path,
    ) -> Result<PathBuf, String> {
        // The web interface is built with bun, which cannot reach its package registry through a
        // SOCKS proxy, only an HTTP one. Stop here, before any step runs, rather than leave a
        // half-finished build behind once bun fails. A release archive carries a built program,
        // so it needs no bun and installs through a SOCKS proxy without trouble.
        if self.build_blocked_by_socks_proxy() {
            return Err("the web interface is built with bun, which cannot fetch its packages \
                        through a SOCKS proxy; set an HTTP proxy for the update, update from a \
                        release archive instead (it is built already and needs no bun), or turn \
                        the proxy off while updating"
                .into());
        }
        let bun = self.program("bun", &settings.bun).await?;
        let cargo = self.program("cargo", &settings.cargo).await?;
        let web = root.join("web");
        self.step(
            ctx,
            "bun install",
            &bun,
            Program::new()
                .args(["install", "--frozen-lockfile"])
                .working_dir(&web)
                .timeout(Duration::from_secs(3600)),
        )
        .await?;
        self.step(
            ctx,
            "Building the web interface",
            &bun,
            Program::new().args(["run", "build"]).working_dir(&web).timeout(Duration::from_secs(3600)),
        )
        .await?;
        // Half the processors, at a low priority: the machine goes on serving while it builds.
        let jobs = std::thread::available_parallelism().map(|n| (n.get() / 2).max(1)).unwrap_or(1);
        let target = self.paths.target();
        let cargo_args: Vec<String> = ["build", "--release", "--locked", "-p", "mediarr-server"]
            .iter()
            .map(|s| s.to_string())
            .collect();
        let (program, args) = match (cfg!(unix), self.program("nice", "").await) {
            (true, Ok(nice)) => {
                let mut args = vec!["-n".to_string(), "10".to_string(), cargo.to_string_lossy().into_owned()];
                args.extend(cargo_args);
                (nice, args)
            }
            _ => (cargo.clone(), cargo_args),
        };
        let mut spec = Program::new()
            .args(args)
            .working_dir(root)
            .env("CARGO_TARGET_DIR", target.to_string_lossy().into_owned())
            .env("CARGO_BUILD_JOBS", jobs.to_string())
            .env("CARGO_INCREMENTAL", "0")
            .env("CARGO_TERM_COLOR", "never")
            .timeout(Duration::from_secs(8 * 3600));
        // Cargo finds rustc beside itself when the service's search path does not have it.
        if let Some(bin) = cargo.parent() {
            let mut path = vec![bin.to_path_buf()];
            if let Some(current) = std::env::var_os("PATH") {
                path.extend(std::env::split_paths(&current));
            }
            if let Ok(joined) = std::env::join_paths(path) {
                spec = spec.env("PATH", joined.to_string_lossy().into_owned());
            }
        }
        self.step(ctx, &format!("Building the program ({jobs} jobs)"), &program, spec).await?;
        let built = target.join("release").join(BINARY);
        if !self.fs().exists(&built).await {
            return Err(format!("the build ended without {}", built.display()));
        }
        Ok(built)
    }

    async fn stage(&self, program: &Path, origin: String, commit: Option<String>) -> Result<Staged, String> {
        let fs = self.fs();
        let dir = self.paths.staged_dir();
        if fs.exists(&dir).await {
            fs.remove_dir_all(&dir).await.map_err(|e| e.to_string())?;
        }
        if fs.exists(&self.paths.staged_file()).await {
            fs.remove_file(&self.paths.staged_file()).await.map_err(|e| e.to_string())?;
        }
        fs.create_dir_all(&dir).await.map_err(|e| e.to_string())?;
        let staged = self.paths.staged_program();
        fs.copy(program, &staged).await.map_err(|e| e.to_string())?;
        make_runnable(fs, &staged).await?;
        self.say("» Starting the new program once to read its version");
        let out = fs
            .run_program(&staged, Program::new().arg("--version").timeout(Duration::from_secs(60)))
            .await
            .map_err(|e| format!("the new program could not be started: {e}"))?;
        if !out.success() {
            return Err(format!(
                "the new program did not start on this machine: {}",
                out.stderr_text().trim()
            ));
        }
        let printed = out.stdout_text();
        let version = printed.split_whitespace().last().unwrap_or_default().to_string();
        if semver::Version::parse(&version).is_err() {
            return Err(format!(
                "the new program does not say which version it is (it printed {:?})",
                printed.trim()
            ));
        }
        let sha256 = sha256_of(fs, &staged).await?;
        let size = fs.metadata(&staged).await.map(|m| m.len()).unwrap_or(0);
        self.say(format!("Version {version}, SHA-256 {sha256}, {size} bytes"));
        let staged = Staged { version, sha256, size, origin, commit, prepared_at: Utc::now() };
        write_json(fs, &self.paths.staged_file(), &staged).await?;
        Ok(staged)
    }
}

#[derive(Debug)]
pub struct PrepareCommand(pub Arc<Updater>);

#[async_trait::async_trait]
impl CommandHandler for PrepareCommand {
    fn name(&self) -> &'static str {
        PREPARE
    }

    fn label(&self) -> String {
        "Prepare an update".into()
    }

    fn exclusivity(&self) -> Exclusivity {
        Exclusivity::Type
    }

    fn long_running(&self) -> bool {
        true
    }

    fn validate(&self, body: &serde_json::Value) -> Result<(), String> {
        let request: PrepareRequest = serde_json::from_value(body.clone()).map_err(|e| e.to_string())?;
        match request.source.as_str() {
            "repository" | "folder" => Ok(()),
            "archive" if request.path.as_deref().is_some_and(|p| Path::new(p.trim()).is_absolute()) => Ok(()),
            "archive" => Err("an archive is given by its full path on this machine".into()),
            other => Err(format!("{other} is not a source: repository, folder or archive")),
        }
    }

    async fn run(&self, ctx: &CommandContext, body: serde_json::Value) -> Result<Option<String>, String> {
        let request: PrepareRequest = serde_json::from_value(body).map_err(|e| e.to_string())?;
        self.0.prepare(ctx, request).await.map(Some)
    }
}

/// Attaches the updater to a core that was just opened.
pub fn attach(core: &Core) -> Result<(), mediarr_core::Error> {
    core.settings().register::<UpdateSettings>();
    let updater = Arc::new(Updater {
        core: core.clone(),
        paths: Paths::new(&core.config().data_dir),
        log: Mutex::new(Vec::new()),
        run: AtomicU64::new(0),
        preparing: AtomicBool::new(false),
    });
    core.commands().register(Arc::new(PrepareCommand(updater.clone())))?;
    core.provide(updater);
    Ok(())
}

/// At start, before the database is opened: counts the starts of a new program that has not
/// come up yet, and puts the old one back when it has failed too often.
pub async fn on_start(fs: &Fs, config: &Config) {
    let _ = install_path();
    let paths = Paths::new(&config.data_dir);
    // A plan is written just before a restart and taken up by `on_restart` as that restart
    // happens. One still here at a normal start means the restart never came: the process was
    // stopped between writing the plan and restarting, for instance a power loss in the shutdown
    // grace. Left in place it would be applied at some later, unrelated restart, exchanging the
    // program with nobody having just asked for it. The prepared update stays staged, so the plan
    // is dropped and the update can be installed again from the update page.
    if fs.exists(&paths.plan()).await {
        tracing::warn!(
            "an update that was about to be installed was interrupted; its plan is dropped and the prepared update can be installed again"
        );
        let _ = fs.remove_file(&paths.plan()).await;
    }
    let Some(mut pending) = read_json::<Pending>(fs, &paths.pending()).await else { return };
    if !is_new_program(fs, &pending).await {
        // Another program runs than the one that was installed: somebody put one in place
        // by hand. The update is over.
        let _ = fs.remove_file(&paths.pending()).await;
        return;
    }
    pending.attempts += 1;
    if pending.attempts > ATTEMPTS {
        rollback(
            fs,
            config,
            pending,
            format!("version {RUNNING} ended before it was serving, {ATTEMPTS} times"),
        )
        .await;
        return;
    }
    if let Err(error) = write_json(fs, &paths.pending(), &pending).await {
        tracing::error!(%error, "the start of the new version could not be counted");
    }
}

async fn is_new_program(fs: &Fs, pending: &Pending) -> bool {
    let Some(me) = install_path() else { return false };
    me == pending.install_path && sha256_of(fs, &me).await.is_ok_and(|sha| sha == pending.sha256)
}

/// When opening or starting the application failed: if it is a new program that has not
/// come up yet, the old one is put back and started.
pub async fn on_failed_start(fs: &Fs, config: &Config, error: &str) {
    let paths = Paths::new(&config.data_dir);
    let Some(pending) = read_json::<Pending>(fs, &paths.pending()).await else { return };
    if !is_new_program(fs, &pending).await {
        return;
    }
    // A failure to start can mean the port is in use because another Mediarr already took over
    // on the new version and is coming up or serving. Putting the old program and database back
    // then would copy the stale database over the one that process is using. So the rollback is
    // done only while this process can take the data directory for itself: if another process
    // holds it, the update is left in place for that process to finish or roll back.
    let lock = fs.app_data().join(mediarr_fs::INSTANCE_LOCK);
    let _held = match fs.lock_exclusive(&lock).await {
        Ok(held) => Some(held),
        Err(e) if e.io_kind() == Some(std::io::ErrorKind::WouldBlock) => {
            tracing::warn!(
                "the start failed but another process holds the data directory; leaving the update in place for it"
            );
            return;
        }
        // The lock could not be judged (not because someone holds it); fall back to the old
        // behaviour and put the previous version back, so a genuine failure still recovers.
        Err(error) => {
            tracing::warn!(%error, "could not take the data directory lock before rolling back; rolling back anyway");
            None
        }
    };
    rollback(fs, config, pending, format!("version {RUNNING} did not start: {error}")).await;
}

/// Once the application is serving: a new program has come up, and the update is complete.
pub async fn on_serving(core: &Core) {
    let fs = core.fs();
    let paths = Paths::new(&core.config().data_dir);
    let Some(pending) = read_json::<Pending>(fs, &paths.pending()).await else { return };
    let _ = fs.remove_file(&paths.pending()).await;
    if fs.exists(&paths.rollback()).await {
        let _ = fs.remove_dir_all(&paths.rollback()).await;
    }
    let installed = Installed {
        version: pending.to_version.clone(),
        commit: pending.commit.clone(),
        origin: pending.origin.clone(),
        sha256: pending.sha256.clone(),
        installed_at: Utc::now(),
    };
    let _ = write_json(fs, &paths.installed(), &installed).await;
    let outcome = UpdateOutcome {
        outcome: "installed".into(),
        from_version: pending.from_version.clone(),
        to_version: pending.to_version.clone(),
        message: format!(
            "Version {} was installed in place of {}. The previous program is kept as {}.",
            pending.to_version,
            pending.from_version,
            pending.previous_path.display()
        ),
        at: Utc::now(),
    };
    let _ = write_json(fs, &paths.result(), &outcome).await;
    tracing::info!(from = %pending.from_version, to = %pending.to_version, "the update is installed");
}

async fn record_failure(fs: &Fs, paths: &Paths, to: &str, message: String) {
    tracing::error!(%message, "the update was not installed");
    let outcome = UpdateOutcome {
        outcome: "failed".into(),
        from_version: RUNNING.into(),
        to_version: to.into(),
        message,
        at: Utc::now(),
    };
    let _ = write_json(fs, &paths.result(), &outcome).await;
}

/// At a restart, once the database is closed: when an update is to be installed, replaces the
/// program and starts the new one in this process. Returns when there was nothing to install
/// or installing failed; the caller then restarts as it would have.
pub async fn on_restart(fs: &Fs, config: &Config) {
    let paths = Paths::new(&config.data_dir);
    let Some(plan) = read_json::<Plan>(fs, &paths.plan()).await else { return };
    // Whatever happens, this plan is not tried a second time.
    let _ = fs.remove_file(&paths.plan()).await;
    let pending = match swap(fs, config, &paths, &plan).await {
        Ok(pending) => pending,
        Err(message) => {
            let to =
                read_json::<Staged>(fs, &paths.staged_file()).await.map(|s| s.version).unwrap_or_default();
            record_failure(fs, &paths, &to, message).await;
            return;
        }
    };
    // The new program opens the data directory and the database once, bringing the database
    // up to its version, before it is handed the process. A program that cannot is never
    // started for real: the old one is put back at once, whatever starts this one again.
    tracing::warn!(to = %pending.to_version, "the program was replaced; checking that the new version starts");
    let args: Vec<std::ffi::OsString> =
        std::env::args_os().skip(1).chain([std::ffi::OsString::from("--check-start")]).collect();
    let check = fs
        .run_program(&pending.install_path, Program::new().args(args).timeout(Duration::from_secs(60 * 60)))
        .await;
    let failed = match check {
        Ok(out) if out.success() => None,
        Ok(out) => {
            let said = out.stderr_text();
            let said =
                said.lines().rev().find(|line| !line.trim().is_empty()).unwrap_or("").trim().to_string();
            Some(match out.status {
                Some(code) if said.is_empty() => format!("the new version did not start (exit code {code})"),
                Some(_) => format!("the new version did not start: {said}"),
                None => "the new version ended abruptly while it started".to_string(),
            })
        }
        Err(error) => Some(format!("the new version could not be started: {error}")),
    };
    if let Some(reason) = failed {
        rollback(fs, config, pending, reason).await;
        return;
    }
    tracing::warn!(to = %pending.to_version, "starting the new version");
    let error = mediarr_fs::restart_as(&pending.install_path);
    rollback(fs, config, pending, format!("the new version could not be started: {error}")).await;
}

async fn swap(fs: &Fs, config: &Config, paths: &Paths, plan: &Plan) -> Result<Pending, String> {
    let staged: Staged =
        read_json(fs, &paths.staged_file()).await.ok_or("the prepared update is gone; prepare it again")?;
    let program = paths.staged_program();
    if sha256_of(fs, &program).await? != plan.sha256 || staged.sha256 != plan.sha256 {
        return Err("the prepared program changed after it was chosen; prepare the update again".into());
    }
    let target = install_path().ok_or("the program this runs from could not be found")?;
    let previous = with_suffix(&target, ".previous");
    let fresh = with_suffix(&target, ".new");

    // The database as it is now, closed, to put back if the new version does not come up.
    let database = match &config.database.to_db_config() {
        DbConfig::Sqlite { path } => {
            let dir = paths.rollback();
            if fs.exists(&dir).await {
                fs.remove_dir_all(&dir).await.map_err(|e| e.to_string())?;
            }
            fs.create_dir_all(&dir).await.map_err(|e| e.to_string())?;
            let name = path.file_name().ok_or("the database has no file name")?;
            let copy = dir.join(name);
            fs.copy(path, &copy).await.map_err(|e| format!("the database could not be copied: {e}"))?;
            let wal = with_suffix(path, "-wal");
            let has_wal = fs.exists(&wal).await;
            if has_wal {
                fs.copy(&wal, &with_suffix(&copy, "-wal"))
                    .await
                    .map_err(|e| format!("the database log could not be copied: {e}"))?;
            }
            Some(DatabaseCopy { live: path.clone(), copy, wal: has_wal })
        }
        DbConfig::Postgres { .. } => None,
    };

    fs.copy(&program, &fresh)
        .await
        .map_err(|e| format!("the new program could not be put beside the old one: {e}"))?;
    make_runnable(fs, &fresh).await?;
    if fs.exists(&previous).await {
        fs.remove_file(&previous).await.map_err(|e| e.to_string())?;
    }
    // The record the old version is put back from is written before the programs are
    // exchanged, not after: otherwise a stop or crash in the moment after the new program is
    // in place but before the record was written would leave the new version running with no
    // way back. If the exchange itself fails, the record is removed again.
    let pending = Pending {
        install_path: target,
        previous_path: previous,
        from_version: RUNNING.into(),
        to_version: staged.version,
        sha256: staged.sha256,
        origin: staged.origin,
        commit: staged.commit,
        database,
        backup: plan.backup.clone(),
        attempts: 0,
        started_at: Utc::now(),
    };
    write_json(fs, &paths.pending(), &pending).await?;
    if let Err(error) = fs.rename(&pending.install_path, &pending.previous_path).await {
        let _ = fs.remove_file(&fresh).await;
        let _ = fs.remove_file(&paths.pending()).await;
        return Err(format!("the old program could not be set aside: {error}"));
    }
    if let Err(error) = fs.rename(&fresh, &pending.install_path).await {
        let _ = fs.rename(&pending.previous_path, &pending.install_path).await;
        let _ = fs.remove_file(&paths.pending()).await;
        return Err(format!("the new program could not be put in place: {error}"));
    }
    let _ = fs.remove_dir_all(&paths.staged_dir()).await;
    let _ = fs.remove_file(&paths.staged_file()).await;
    Ok(pending)
}

/// Puts the old program back, with the database as it was before, and starts it. Returns only
/// when the old program could not be started.
async fn rollback(fs: &Fs, config: &Config, pending: Pending, reason: String) {
    let paths = Paths::new(&config.data_dir);
    tracing::error!(%reason, "the new version did not come up; putting the previous one back");
    let mut message = format!("{reason}. ");
    let target = &pending.install_path;
    let mut restored = false;
    if fs.exists(&pending.previous_path).await {
        let failed = with_suffix(target, ".failed");
        if fs.exists(&failed).await {
            let _ = fs.remove_file(&failed).await;
        }
        let set_aside = fs.rename(target, &failed).await;
        match (set_aside, fs.rename(&pending.previous_path, target).await) {
            (_, Ok(())) => {
                restored = true;
                message.push_str(&format!("Version {} was put back.", pending.from_version));
            }
            (_, Err(error)) => {
                let _ = fs.rename(&failed, target).await;
                message.push_str(&format!("The previous program could not be put back: {error}."));
            }
        }
    } else {
        message.push_str(&format!(
            "The previous program, {}, is gone, so it was not put back.",
            pending.previous_path.display()
        ));
    }
    if restored {
        // How to put the backup back when there is no running Mediarr with a Backups page: the
        // stopped-mode `restore` command. Named, it restores that backup; with no name it lists
        // them. It works on a database a newer version has already upgraded.
        let restore_hint = match pending.backup.as_deref() {
            Some(name) => format!("put the backup back with the command: mediarr restore {name}"),
            None => {
                "put the backup back with the command: mediarr restore (run it with no name to list the backups)"
                    .to_string()
            }
        };
        match &pending.database {
            Some(copy) => {
                let put_back = async {
                    // The saved database is restored by copying it to a temporary name beside
                    // the live file and then renaming it into place. A rename within one
                    // directory is atomic, so a copy that fails partway (a full disk, which is
                    // just what a failed new version can cause) leaves the live database whole
                    // rather than cut short. The saved copy stays until this succeeds, so the
                    // data is never without a home.
                    let main_tmp = with_suffix(&copy.live, ".restoring");
                    let wal_tmp = with_suffix(&copy.live, "-wal.restoring");
                    for stale in [&main_tmp, &wal_tmp] {
                        if fs.exists(stale).await {
                            fs.remove_file(stale).await?;
                        }
                    }
                    fs.copy(&copy.copy, &main_tmp).await?;
                    if copy.wal {
                        fs.copy(&with_suffix(&copy.copy, "-wal"), &wal_tmp).await?;
                    }
                    // The write-ahead log and shared-memory file go with the main file: the
                    // live ones are removed first, then the saved main file is put in place,
                    // and only then its log. The main file is renamed before its log so that
                    // an interruption between the two renames leaves a whole main file with no
                    // log, which opens as a consistent, slightly older database; the other
                    // order would leave the main file paired with a log from the saved database
                    // and replay those pages onto it, mixing two databases into corruption.
                    for suffix in ["-wal", "-shm"] {
                        let file = with_suffix(&copy.live, suffix);
                        if fs.exists(&file).await {
                            fs.remove_file(&file).await?;
                        }
                    }
                    fs.rename(&main_tmp, &copy.live).await?;
                    if copy.wal {
                        fs.rename(&wal_tmp, &with_suffix(&copy.live, "-wal")).await?;
                    }
                    Ok::<(), mediarr_fs::FsError>(())
                };
                match put_back.await {
                    Ok(()) => {
                        message.push_str(" The database is as it was before the update.");
                        let _ = fs.remove_dir_all(&paths.rollback()).await;
                    }
                    Err(error) => message.push_str(&format!(
                        " The database could not be put back ({error}). When the previous version does not start on it, {restore_hint}. See 'Going back to an older version' in docs/install.md."
                    )),
                }
            }
            None => message.push_str(&format!(
                " The PostgreSQL database was not put back. When the previous version does not start on it, {restore_hint}. See 'Going back to an older version' in docs/install.md."
            )),
        }
    }
    let outcome = UpdateOutcome {
        outcome: "rolledBack".into(),
        from_version: pending.from_version.clone(),
        to_version: pending.to_version.clone(),
        message,
        at: Utc::now(),
    };
    let _ = write_json(fs, &paths.result(), &outcome).await;
    let _ = fs.remove_file(&paths.pending()).await;
    if restored {
        let error = mediarr_fs::restart_as(target);
        tracing::error!(%error, "the previous version could not be started");
    }
}
