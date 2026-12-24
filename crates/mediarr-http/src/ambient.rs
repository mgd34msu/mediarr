//! The live environment files: hosts that every client in this process guards.
//!
//! The files are looked up once per process: every `.env.live` in the working directory, the
//! executable's directory, the source tree this crate was built from, or a directory above any
//! of those, and the file named by `MEDIARR_LIVE_ENV`. All of them count. During development
//! that includes the project's own `.env.live`, which lists the user's real services; an
//! installed copy normally finds none.
//!
//! Finding nothing is the only way to have no guards. Something named `.env.live` that is not
//! a readable file, and a file with a line that is not understood, stop every client from
//! being built: the guard does not guess which services such a file was meant to protect.
//! One case is passed over instead, with a warning: a directory of the build's source tree
//! that this user may not search (see [`Start::BuiltFrom`]).

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::audit::{AuditSink, FileAudit};
use crate::live_env::{LiveEnv, LiveEnvError};
use crate::policy::Policy;

pub(crate) const FILE_NAME: &str = ".env.live";
pub(crate) const VARIABLE: &str = "MEDIARR_LIVE_ENV";
/// Where this crate was built. A binary run on the machine it was built on finds the project's
/// file whatever its working directory is; anywhere else the directory does not exist.
const BUILT_IN: &str = env!("CARGO_MANIFEST_DIR");

#[derive(Debug)]
pub(crate) struct Ambient {
    pub policy: Policy,
    /// Where requests are recorded; `None` when no folder for the record was made.
    pub audit: Option<Arc<dyn AuditSink>>,
}

/// Whether a live environment file is at `path`. Anything there that is not a file that can
/// be read as one (a directory, a link that leads nowhere, something whose kind cannot even
/// be asked) is an error: it may be the list of real services, and going on without it would
/// leave them unguarded.
fn present(path: &Path) -> Result<bool, Unknown> {
    use std::io::ErrorKind;
    let unknown = |problem: String, closed_to_us: bool| Unknown { problem, closed_to_us };
    match path.symlink_metadata() {
        // Nothing by that name, or a parent that is not a directory: no file.
        Err(e) if matches!(e.kind(), ErrorKind::NotFound | ErrorKind::NotADirectory) => return Ok(false),
        Err(e) => {
            return Err(unknown(
                format!(
                    "cannot tell whether {} exists ({e}); it would list services that must stay read-only",
                    path.display()
                ),
                e.kind() == ErrorKind::PermissionDenied,
            ));
        }
        Ok(_) => {}
    }
    // Something is there. Follow links to see what it is.
    match path.metadata() {
        Ok(meta) if meta.is_file() => Ok(true),
        Ok(meta) if meta.is_dir() => {
            Err(unknown(format!("{} is a directory, not a file", path.display()), false))
        }
        Ok(_) => Err(unknown(format!("{} is not a regular file", path.display()), false)),
        Err(e) => Err(unknown(
            format!("{} is a link that cannot be followed to a file ({e})", path.display()),
            false,
        )),
    }
}

/// Why it cannot be said whether a live environment file is at a path.
#[derive(Debug)]
struct Unknown {
    problem: String,
    /// The directory may not be searched by this user, so the file, if there is one, is not
    /// this user's to read either.
    closed_to_us: bool,
}

/// Where the search for live environment files starts.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Start {
    /// A place this process runs from: its working directory or the directory of its program.
    /// Not being able to tell whether a file is above it is an error.
    Running(PathBuf),
    /// The source tree the program was built from. An installed copy runs as a user, and on
    /// machines, the build never knew: there the directories of the build may exist and be
    /// closed to this user (a program built under `/root` and run as a service account). A
    /// directory this user may not search is then passed over, and said so, rather than
    /// keeping the program from starting. Anything else that is wrong there is still an error.
    BuiltFrom(PathBuf),
}

/// Finds every live environment file. `explicit` is the value of `MEDIARR_LIVE_ENV`, if set;
/// it adds a file and never replaces the ones found by looking.
pub(crate) fn discover(explicit: Option<PathBuf>, starts: &[Start]) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut add = |path: PathBuf| {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if !found.contains(&path) {
            found.push(path);
        }
    };
    if let Some(path) = explicit {
        match present(&path) {
            Ok(true) => add(path),
            Ok(false) => {
                return Err(format!("{VARIABLE} names {}, which is not a readable file", path.display()));
            }
            Err(unknown) => return Err(format!("{VARIABLE}: {}", unknown.problem)),
        }
    }
    for start in starts {
        let (from, built_from) = match start {
            Start::Running(path) => (path, false),
            Start::BuiltFrom(path) => (path, true),
        };
        for dir in from.ancestors() {
            let candidate = dir.join(FILE_NAME);
            match present(&candidate) {
                Ok(true) => add(candidate),
                Ok(false) => {}
                Err(unknown) if built_from && unknown.closed_to_us => {
                    tracing::warn!(
                        target: "mediarr::guard",
                        directory = %dir.display(),
                        "the directory this program was built in is closed to this user: no live environment file is read from it"
                    );
                }
                Err(unknown) => return Err(unknown.problem),
            }
        }
    }
    Ok(found)
}

/// Reads every file. One that cannot be read or understood is an error naming the file and
/// the line, never a value from it.
fn read(paths: &[PathBuf]) -> Result<Vec<(PathBuf, LiveEnv)>, String> {
    paths
        .iter()
        .map(|path| match LiveEnv::load(path) {
            Ok(env) => Ok((path.clone(), env)),
            Err(e @ LiveEnvError::Read { .. }) => Err(e.to_string()),
            Err(e) => Err(format!("{}: {e}", path.display())),
        })
        .collect()
}

/// The live environment files of this process, read.
pub(crate) fn files() -> Result<Vec<(PathBuf, LiveEnv)>, String> {
    let explicit = std::env::var_os(VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from);
    read(&discover(explicit, &starts())?)
}

/// Keys that are written in the files and have a value in none of them, in the order they appear.
fn unfilled(envs: &[(PathBuf, LiveEnv)]) -> Vec<String> {
    let mut keys: Vec<String> = Vec::new();
    for (_, env) in envs {
        for key in env.unfilled_keys() {
            let filled_elsewhere = envs.iter().any(|(_, other)| other.get(key).is_some());
            if !filled_elsewhere && !keys.iter().any(|k| k == key) {
                keys.push(key.to_string());
            }
        }
    }
    keys
}

/// Says once which keys have no value. A file whose keys are all empty guards nothing, and
/// that must not go unnoticed by someone who believes the file is filled in.
fn warn_unfilled(keys: &[String]) {
    if !keys.is_empty() {
        tracing::warn!(
            target: "mediarr::guard",
            keys = %keys.join(", "),
            "the live environment file has keys without a value: nothing is guarded for a service until its address is filled in"
        );
    }
}

/// Builds the guards of the files read. `Ok(None)` when together they list no services.
/// The record of requests is kept beside the first file that lists any, in a folder `evidence`
/// that whoever wants the record makes: the program makes no folder there, and a record that
/// nobody asked for would grow without end.
fn combine(envs: &[(PathBuf, LiveEnv)]) -> Result<Option<Ambient>, String> {
    let mut policy = Policy::new();
    let mut audit_dir: Option<PathBuf> = None;
    for (path, env) in envs {
        let one = env.policy().map_err(|e| format!("{}: {e}", path.display()))?;
        if one.guard_labels().is_empty() {
            continue;
        }
        policy.merge(&one);
        audit_dir.get_or_insert_with(|| path.parent().unwrap_or(Path::new(".")).to_path_buf());
    }
    let Some(dir) = audit_dir else { return Ok(None) };
    let folder = dir.join("evidence");
    let audit: Option<Arc<dyn AuditSink>> = if folder.is_dir() {
        Some(Arc::new(FileAudit::new(folder.join("live-guard.jsonl"))))
    } else {
        tracing::info!(
            target: "mediarr::guard",
            folder = %folder.display(),
            "no record of requests is kept: make this folder to have one"
        );
        None
    };
    Ok(Some(Ambient { policy, audit }))
}

/// Loads guards from live environment files. `Ok(None)` when together they list no services.
/// Declarations of disposable test services from the environment. Only a build with the test
/// switch reads them; any other build says that it does not.
#[cfg(any(test, feature = "disposable"))]
fn declare_from_environment(live: Option<&Policy>) -> Result<(), String> {
    // Said in every process that has the switch, so that an application built with it by
    // mistake shows it in its log.
    tracing::warn!(
        target: "mediarr::guard",
        "this build has the switch that lets tests declare disposable services: it is a test build, not the application"
    );
    if let Some(list) = std::env::var_os(crate::disposable::VARIABLE) {
        let declared = crate::disposable::declare_list(&list.to_string_lossy(), live)?;
        if !declared.is_empty() {
            tracing::info!(addresses = ?declared, "declared as disposable test services");
        }
    }
    Ok(())
}

#[cfg(not(any(test, feature = "disposable")))]
fn declare_from_environment(_live: Option<&Policy>) -> Result<(), String> {
    if std::env::var_os(crate::disposable::VARIABLE).is_some_and(|v| !v.is_empty()) {
        tracing::warn!(
            target: "mediarr::guard",
            variable = crate::disposable::VARIABLE,
            "this build cannot declare disposable test services: the variable is ignored"
        );
    }
    Ok(())
}

/// Where every process starts its search: its working directory, the directory of its program,
/// and the source tree the program was built from.
fn starts() -> Vec<Start> {
    let mut starts = Vec::new();
    if let Ok(cwd) = std::env::current_dir() {
        starts.push(Start::Running(cwd));
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
    {
        starts.push(Start::Running(dir.to_path_buf()));
    }
    starts.push(Start::BuiltFrom(PathBuf::from(BUILT_IN)));
    starts
}

/// The process-wide live environment guards.
///
/// In this crate's own unit tests there are none: a test that needs a live environment file
/// writes its own and loads it ([`load`]), so that each test says the same on every machine,
/// whether or not a filled-in file lies above the build tree. That holds for the registrations
/// that consult the real services ([`Policy::allow_service`], [`Policy::allow_web_content`])
/// and for declaring a disposable service as well as for building a client. Every other
/// program, the tests in `tests/` and every program that uses this crate included, finds its
/// files as described above.
pub(crate) fn get() -> &'static Result<Option<Ambient>, String> {
    if cfg!(test) {
        static APART: Result<Option<Ambient>, String> = Ok(None);
        return &APART;
    }
    static AMBIENT: OnceLock<Result<Option<Ambient>, String>> = OnceLock::new();
    AMBIENT.get_or_init(|| {
        let explicit = std::env::var_os(VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from);
        let paths = discover(explicit, &starts())?;
        let envs = read(&paths)?;
        let loaded = combine(&envs)?;
        warn_unfilled(&unfilled(&envs));
        if let Some(ambient) = &loaded {
            tracing::info!(
                files = ?paths,
                services = ?ambient.policy.guard_labels(),
                "live environment file found: these services are read-only for this process"
            );
        }
        declare_from_environment(loaded.as_ref().map(|ambient| &ambient.policy))?;
        Ok(loaded)
    })
}
