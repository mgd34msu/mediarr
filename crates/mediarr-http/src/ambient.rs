//! The live environment files: hosts that every client in this process guards.
//!
//! The files are looked up once per process: every `.env.live` in the working directory, the
//! executable's directory, the source tree this crate was built from, or a directory above any
//! of those, and the file named by `MEDIARR_LIVE_ENV`. All of them count. During development
//! that includes the project's own `.env.live`, which lists the user's real services; an
//! installed copy normally finds none.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::audit::{AuditSink, FileAudit};
use crate::live_env::LiveEnv;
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

/// Finds every live environment file. `explicit` is the value of `MEDIARR_LIVE_ENV`, if set;
/// it adds a file and never replaces the ones found by looking.
pub(crate) fn discover(explicit: Option<PathBuf>, starts: &[PathBuf]) -> Result<Vec<PathBuf>, String> {
    let mut found: Vec<PathBuf> = Vec::new();
    let mut add = |path: PathBuf| {
        let path = std::fs::canonicalize(&path).unwrap_or(path);
        if !found.contains(&path) {
            found.push(path);
        }
    };
    if let Some(path) = explicit {
        if !path.is_file() {
            return Err(format!("{VARIABLE} names {}, which is not a readable file", path.display()));
        }
        add(path);
    }
    for start in starts {
        for dir in start.ancestors() {
            let candidate = dir.join(FILE_NAME);
            if candidate.is_file() {
                add(candidate);
            }
        }
    }
    Ok(found)
}

/// Loads guards from live environment files. `Ok(None)` when together they list no services.
/// The record of requests is kept beside the first file that lists any.
pub(crate) fn load(paths: &[PathBuf]) -> Result<Option<Ambient>, String> {
    let mut policy = Policy::new();
    let mut audit_dir: Option<PathBuf> = None;
    for path in paths {
        let env = LiveEnv::load(path).map_err(|e| e.to_string())?;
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

/// The process-wide live environment guards.
pub(crate) fn get() -> &'static Result<Option<Ambient>, String> {
    static AMBIENT: OnceLock<Result<Option<Ambient>, String>> = OnceLock::new();
    AMBIENT.get_or_init(|| {
        let explicit = std::env::var_os(VARIABLE).filter(|v| !v.is_empty()).map(PathBuf::from);
        let mut starts = Vec::new();
        if let Ok(cwd) = std::env::current_dir() {
            starts.push(cwd);
        }
        if let Ok(exe) = std::env::current_exe()
            && let Some(dir) = exe.parent()
        {
            starts.push(dir.to_path_buf());
        }
        starts.push(PathBuf::from(BUILT_IN));
        let paths = discover(explicit, &starts)?;
        let loaded = load(&paths)?;
        if let Some(ambient) = &loaded {
            tracing::info!(
                files = ?paths,
                services = ?ambient.policy.guard_labels(),
                "live environment file found: these services are read-only for this process"
            );
        }
        if let Some(list) = std::env::var_os(crate::disposable::VARIABLE) {
            let list = list.to_string_lossy();
            let declared = crate::disposable::declare_list(&list)?;
            if !declared.is_empty() {
                tracing::info!(addresses = ?declared, "declared as disposable test services");
            }
        }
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
        assert!(inside(discover(None, std::slice::from_ref(&deep)).unwrap()).is_empty());
        std::fs::write(root.join("a").join(FILE_NAME), "").unwrap();
        assert_eq!(
            inside(discover(None, std::slice::from_ref(&deep)).unwrap()),
            [root.join("a").join(FILE_NAME)]
        );
        std::fs::write(deep.join(FILE_NAME), "").unwrap();
        assert_eq!(
            inside(discover(None, std::slice::from_ref(&deep)).unwrap()),
            [deep.join(FILE_NAME), root.join("a").join(FILE_NAME)]
        );
    }

    #[test]
    fn an_explicit_file_must_exist_and_adds_to_the_files_found() {
        let dir = tempfile::tempdir().unwrap();
        let root = real(&dir);
        let file = root.join("live.env");
        assert!(discover(Some(file.clone()), &[]).is_err());
        std::fs::write(&file, "").unwrap();
        assert_eq!(discover(Some(file.clone()), &[]).unwrap(), std::slice::from_ref(&file));

        let project = root.join("project");
        std::fs::create_dir_all(&project).unwrap();
        std::fs::write(project.join(FILE_NAME), "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        let found = discover(Some(file.clone()), std::slice::from_ref(&project)).unwrap();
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
    }

    #[test]
    fn a_file_that_cannot_be_understood_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        std::fs::write(&file, "WHISPARR_URL=http://10.1.2.3:6969\n").unwrap();
        assert!(load(std::slice::from_ref(&file)).unwrap_err().contains("WHISPARR_URL"));
        std::fs::write(&file, "SONARR_URL=not a url\n").unwrap();
        assert!(load(std::slice::from_ref(&file)).is_err());
        std::fs::write(&file, "sonarr_url=http://10.1.2.3:8989\n").unwrap();
        assert!(load(std::slice::from_ref(&file)).unwrap_err().contains("sonarr_url"));
    }

    #[test]
    fn the_source_tree_this_was_built_from_is_always_searched() {
        // The project's own file, if it exists, is found from the crate directory.
        let found = discover(None, &[PathBuf::from(BUILT_IN)]).unwrap();
        let project_file = Path::new(BUILT_IN).ancestors().map(|d| d.join(FILE_NAME)).find(|f| f.is_file());
        match project_file {
            Some(file) => assert!(found.contains(&std::fs::canonicalize(file).unwrap())),
            None => assert!(found.iter().all(|f| !f.starts_with(BUILT_IN))),
        }
    }
}
