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
    pub audit: Arc<dyn AuditSink>,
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
/// The record of requests is kept beside the first file that lists any.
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
    let audit: Arc<dyn AuditSink> = Arc::new(FileAudit::new(dir.join("evidence").join("live-guard.jsonl")));
    Ok(Some(Ambient { policy, audit }))
}

/// Loads guards from live environment files. `Ok(None)` when together they list no services.
#[cfg(test)]
pub(crate) fn load(paths: &[PathBuf]) -> Result<Option<Ambient>, String> {
    combine(&read(paths)?)
}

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

#[cfg(test)]
mod tests {
    use super::*;

    fn real(dir: &tempfile::TempDir) -> PathBuf {
        std::fs::canonicalize(dir.path()).unwrap()
    }

    #[test]
    fn every_file_above_a_start_directory_is_found_nearest_first() {
        let dir = tempfile::tempdir().unwrap();
        let root = real(&dir);
        let deep = root.join("a/b/c");
        std::fs::create_dir_all(&deep).unwrap();
        let inside = |found: Vec<PathBuf>| -> Vec<PathBuf> {
            found.into_iter().filter(|p| p.starts_with(&root)).collect()
        };
        assert!(inside(discover(None, &[Start::Running(deep.clone())]).unwrap()).is_empty());
        std::fs::write(root.join("a").join(FILE_NAME), "").unwrap();
        assert_eq!(
            inside(discover(None, &[Start::Running(deep.clone())]).unwrap()),
            [root.join("a").join(FILE_NAME)]
        );
        std::fs::write(deep.join(FILE_NAME), "").unwrap();
        assert_eq!(
            inside(discover(None, &[Start::Running(deep.clone())]).unwrap()),
            [deep.join(FILE_NAME), root.join("a").join(FILE_NAME)]
        );
    }

    #[test]
    fn an_explicit_file_must_exist_and_adds_to_the_files_found() {
        let dir = tempfile::tempdir().unwrap();
        let root = real(&dir);
        let file = root.join("live.env");
        assert!(discover(Some(file.clone()), &[]).unwrap_err().contains("which is not a readable file"));
        std::fs::write(&file, "").unwrap();
        assert_eq!(discover(Some(file.clone()), &[]).unwrap(), std::slice::from_ref(&file));

        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join(FILE_NAME), "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        let found = discover(Some(file.clone()), &[Start::Running(project.clone())]).unwrap();
        assert!(found.contains(&file) && found.contains(&project.join(FILE_NAME)), "{found:?}");
        // An empty file named explicitly does not take the project's guards away.
        let ambient = load(&found).unwrap().unwrap();
        assert_eq!(ambient.policy.guard_labels(), ["SONARR"]);
    }

    #[test]
    fn guards_from_every_file_are_combined() {
        let dir = tempfile::tempdir().unwrap();
        let root = real(&dir);
        let one = root.join("one.env");
        let two = root.join("two.env");
        std::fs::write(&one, "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        std::fs::write(&two, "RADARR_URL=http://10.1.2.3:7878\n").unwrap();
        let ambient = load(&[one, two]).unwrap().unwrap();
        assert_eq!(ambient.policy.guard_labels(), ["SONARR", "RADARR"]);
        assert!(ambient.policy.protects_live());
    }

    #[test]
    fn a_file_with_services_yields_guards_and_an_audit_log_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        std::fs::write(&file, "SONARR_URL=\nRADARR_API_KEY=abc\n").unwrap();
        assert!(load(std::slice::from_ref(&file)).unwrap().is_none(), "a blank template guards nothing");
        std::fs::write(&file, "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        let ambient = load(std::slice::from_ref(&file)).unwrap().unwrap();
        assert_eq!(ambient.policy.guard_labels(), ["SONARR"]);

        // The record of requests is kept in `evidence/live-guard.jsonl` beside the file. The
        // directory is not made for it: until it is there a record is reported as lost.
        let record = crate::AuditRecord {
            at: crate::audit::now(),
            guard: "SONARR".into(),
            method: "DELETE".into(),
            url: "http://10.1.2.3:8989/api/v3/series/1".into(),
            target: "10.1.2.3:8989".into(),
            outcome: "rejected".into(),
            detail: "DELETE is not on the allowlist".into(),
            sent: false,
        };
        let log = dir.path().join("evidence").join("live-guard.jsonl");
        let lost = ambient.audit.record(&record).unwrap_err();
        assert!(lost.contains("live-guard.jsonl"), "{lost}");
        assert!(!dir.path().join("evidence").exists());
        std::fs::create_dir(dir.path().join("evidence")).unwrap();
        ambient.audit.record(&record).unwrap();
        ambient.audit.record(&record).unwrap();
        let written: Vec<crate::AuditRecord> = std::fs::read_to_string(&log)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(written, [record.clone(), record]);
        // Nothing else was written beside the file.
        let mut beside: Vec<_> =
            std::fs::read_dir(dir.path()).unwrap().map(|e| e.unwrap().file_name()).collect();
        beside.sort();
        assert_eq!(beside, [std::ffi::OsString::from(FILE_NAME), std::ffi::OsString::from("evidence")]);
    }

    #[test]
    fn a_file_that_cannot_be_understood_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        std::fs::write(&file, "WHISPARR_URL=http://10.1.2.3:6969\n").unwrap();
        assert!(load(std::slice::from_ref(&file)).unwrap_err().contains("WHISPARR_URL"));
        std::fs::write(&file, "SONARR_URL=not a url\n").unwrap();
        let problem = load(std::slice::from_ref(&file)).unwrap_err();
        assert!(problem.contains("SONARR_URL") && problem.contains(FILE_NAME), "{problem}");
        assert!(!problem.contains("not a url"), "the value is not repeated: {problem}");
        std::fs::write(&file, "sonarr_url=http://10.1.2.3:8989\n").unwrap();
        assert!(load(std::slice::from_ref(&file)).unwrap_err().contains("sonarr_url"));
    }

    #[test]
    fn something_named_like_the_file_that_cannot_be_read_as_one_is_an_error_not_an_absent_file() {
        use std::os::unix::fs::PermissionsExt;
        let dir = tempfile::tempdir().unwrap();
        let root = real(&dir);
        let project = root.join("project");
        std::fs::create_dir_all(project.join("deep")).unwrap();
        let file = project.join(FILE_NAME);
        let search = || discover(None, &[Start::Running(project.join("deep"))]);
        let inside = |found: Vec<PathBuf>| found.into_iter().filter(|p| p.starts_with(&root)).count();

        // Nothing there: no file, no error.
        assert_eq!(inside(search().unwrap()), 0);

        // A link that leads nowhere.
        std::os::unix::fs::symlink(root.join("gone"), &file).unwrap();
        let problem = search().unwrap_err();
        assert!(problem.contains(FILE_NAME) && problem.contains("link"), "{problem}");
        let named = discover(Some(file.clone()), &[]).unwrap_err();
        assert!(named.contains(VARIABLE), "named explicitly: {named}");
        std::fs::remove_file(&file).unwrap();

        // A link to itself.
        std::os::unix::fs::symlink(&file, &file).unwrap();
        let problem = search().unwrap_err();
        assert!(problem.contains(FILE_NAME), "{problem}");
        std::fs::remove_file(&file).unwrap();

        // A directory, and a link to one.
        std::fs::create_dir(&file).unwrap();
        assert!(search().unwrap_err().contains("directory"));
        let named = discover(Some(file.clone()), &[]).unwrap_err();
        assert!(named.contains(VARIABLE), "named explicitly: {named}");
        std::fs::remove_dir(&file).unwrap();
        std::os::unix::fs::symlink(&root, &file).unwrap();
        assert!(search().unwrap_err().contains("directory"));
        std::fs::remove_file(&file).unwrap();

        // A link to a real file is that file.
        let target = root.join("elsewhere.env");
        std::fs::write(&target, "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        std::os::unix::fs::symlink(&target, &file).unwrap();
        let found: Vec<PathBuf> = search().unwrap().into_iter().filter(|p| p.starts_with(&root)).collect();
        assert_eq!(found, std::slice::from_ref(&target));
        assert_eq!(load(&found).unwrap().unwrap().policy.guard_labels(), ["SONARR"]);
        std::fs::remove_file(&file).unwrap();

        // A file that is there and may not be read. This, and the closed directory below, can
        // only be shown by a user whom permission bits bind: the superuser reads the file all
        // the same, and then nothing here would be tested.
        std::fs::write(&file, "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert_eq!(
            std::fs::read(&file).map(|_| ()).map_err(|e| e.kind()),
            Err(std::io::ErrorKind::PermissionDenied),
            "this test must be run by a user who is bound by permission bits, not by the superuser"
        );
        let found = search().unwrap();
        assert_eq!(inside(found.clone()), 1, "the file is found");
        let problem = load(&found).unwrap_err();
        assert!(problem.contains(FILE_NAME) && !problem.contains("10.1.2.3"), "{problem}");
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();

        // A file that is not text.
        std::fs::write(&file, [0xff, 0xfe, b'S', 0x00]).unwrap();
        let problem = load(&search().unwrap()).unwrap_err();
        assert!(problem.contains(FILE_NAME), "{problem}");

        // A directory that may not be searched: whether the file is in it cannot be told.
        std::fs::write(&file, "").unwrap();
        std::fs::set_permissions(&project, std::fs::Permissions::from_mode(0o000)).unwrap();
        assert!(file.symlink_metadata().is_err(), "the closed directory can still be searched");
        let blind = discover(None, &[Start::Running(project.clone())]);
        // Where the program was only built, a closed directory is passed over and said so;
        // the directories above it are still searched.
        std::fs::write(dir.path().join(FILE_NAME), "").unwrap();
        let capture = crate::testlog::Capture::default();
        let built = tracing::subscriber::with_default(capture.clone(), || {
            discover(None, &[Start::BuiltFrom(project.clone())])
        });
        std::fs::set_permissions(&project, std::fs::Permissions::from_mode(0o700)).unwrap();
        assert!(blind.unwrap_err().contains("cannot tell"));
        assert_eq!(inside(built.unwrap()), 1, "the file above the closed directory is found");
        assert!(
            capture.lines().iter().any(|(_, text)| text.contains("closed to this user")),
            "{:?}",
            capture.lines()
        );
        // Anything else wrong where it was built is as much an error as anywhere.
        std::fs::remove_file(&file).unwrap();
        std::fs::create_dir(&file).unwrap();
        assert!(discover(None, &[Start::BuiltFrom(project.clone())]).unwrap_err().contains("is a directory"));
    }

    #[test]
    fn a_line_that_is_not_understood_stops_the_load_and_is_named_without_its_value() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        for line in ["SONARR_URL: http://10.0.0.5:8989", "SONARR_IP=10.0.0.5:8989", "SONARR=10.0.0.5:8989"] {
            std::fs::write(&file, format!("# my services\nRADARR_URL=http://10.0.0.6:7878\n{line}\n"))
                .unwrap();
            let problem = load(std::slice::from_ref(&file)).unwrap_err();
            assert!(problem.contains(FILE_NAME) && problem.contains("line 3"), "{line}: {problem}");
            assert!(!problem.contains("10.0.0.5"), "{line}: the value is repeated in {problem}");
        }
    }

    #[test]
    fn keys_without_a_value_are_named_in_a_single_warning() {
        let dir = tempfile::tempdir().unwrap();
        let root = real(&dir);
        let template = root.join(FILE_NAME);
        std::fs::write(&template, include_str!("../../../.env.live.example")).unwrap();
        let second = root.join("second.env");
        std::fs::write(&second, "SONARR_URL=\nPLEX_TOKEN=\nRADARR_URL=http://10.1.2.3:7878\n").unwrap();

        // The template as it ships: everything empty, nothing guarded, no error.
        let envs = read(std::slice::from_ref(&template)).unwrap();
        assert!(combine(&envs).unwrap().is_none());
        let keys = unfilled(&envs);
        assert!(keys.len() > 30 && keys.contains(&"SONARR_URL".to_string()), "{keys:?}");

        let capture = crate::testlog::Capture::default();
        tracing::subscriber::with_default(capture.clone(), || warn_unfilled(&keys));
        let warnings = capture.at(tracing::Level::WARN);
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        for key in ["SONARR_URL", "QBITTORRENT_PASSWORD", "PLEX_TOKEN", "MUSICBRAINZ_CONTACT"] {
            assert!(warnings[0].contains(key), "{key} is not named in {}", warnings[0]);
        }
        assert_eq!(capture.lines().len(), 1, "one line in all");

        // Several files: still one warning, each key once, and a filled key is not in it.
        let both = read(&[template, second]).unwrap();
        let keys = unfilled(&both);
        assert_eq!(keys.iter().filter(|k| *k == "SONARR_URL").count(), 1);
        assert!(
            !keys.contains(&"RADARR_URL".to_string()),
            "a key with a value in one of the files is filled in"
        );
        let capture = crate::testlog::Capture::default();
        tracing::subscriber::with_default(capture.clone(), || warn_unfilled(&keys));
        assert_eq!(capture.at(tracing::Level::WARN).len(), 1);

        // Nothing empty, nothing said.
        let capture = crate::testlog::Capture::default();
        tracing::subscriber::with_default(capture.clone(), || warn_unfilled(&[]));
        assert!(capture.lines().is_empty());
    }

    #[test]
    fn the_source_tree_this_was_built_from_is_always_searched() {
        // The search that every client is built with starts in three places, and the source
        // tree is one of them wherever the process runs.
        let starts = starts();
        let built_in = PathBuf::from(BUILT_IN);
        assert!(built_in.join("Cargo.toml").is_file(), "{BUILT_IN} is not where this crate was built");
        assert_eq!(starts.last(), Some(&Start::BuiltFrom(built_in)));
        assert!(starts.contains(&Start::Running(std::env::current_dir().unwrap())), "{starts:?}");
        let program = std::env::current_exe().unwrap().parent().unwrap().to_path_buf();
        assert!(starts.contains(&Start::Running(program)), "{starts:?}");
        assert_eq!(starts.len(), 3, "{starts:?}");

        // From such a start a file in the tree, or anywhere above it, is found. The tree is
        // made here, so that this says the same on a machine with a project file and without.
        let dir = tempfile::tempdir().unwrap();
        let root = real(&dir);
        let crate_dir = root.join("project/crates/gate");
        std::fs::create_dir_all(&crate_dir).unwrap();
        let search = || -> Vec<PathBuf> {
            let found = discover(None, &[Start::BuiltFrom(crate_dir.clone())]).unwrap();
            found.into_iter().filter(|p| p.starts_with(&root)).collect()
        };
        assert_eq!(search(), Vec::<PathBuf>::new());
        let project_file = root.join("project").join(FILE_NAME);
        std::fs::write(&project_file, "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        assert_eq!(search(), std::slice::from_ref(&project_file));
        std::fs::write(root.join(FILE_NAME), "RADARR_URL=http://10.1.2.3:7878\n").unwrap();
        let both = search();
        assert_eq!(both, [project_file, root.join(FILE_NAME)]);
        assert_eq!(load(&both).unwrap().unwrap().policy.guard_labels(), ["SONARR", "RADARR"]);
    }
}
