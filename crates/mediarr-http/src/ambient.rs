//! The live environment file: hosts that every client in this process guards.
//!
//! The file is looked up once per process. It is named by `MEDIARR_LIVE_ENV`, or else it is the
//! first `.env.live` found in the working directory, the executable's directory, or a directory
//! above either. During development that is the project's own `.env.live`, which lists the
//! user's real services; an installed copy normally has none.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use crate::audit::{AuditSink, FileAudit};
use crate::live_env::LiveEnv;
use crate::policy::Policy;

pub(crate) const FILE_NAME: &str = ".env.live";
pub(crate) const VARIABLE: &str = "MEDIARR_LIVE_ENV";

#[derive(Debug)]
pub(crate) struct Ambient {
    pub policy: Policy,
    pub audit: Arc<dyn AuditSink>,
}

/// Finds the live environment file. `explicit` is the value of `MEDIARR_LIVE_ENV`, if set.
pub(crate) fn discover(explicit: Option<PathBuf>, starts: &[PathBuf]) -> Result<Option<PathBuf>, String> {
    if let Some(path) = explicit {
        return if path.is_file() {
            Ok(Some(path))
        } else {
            Err(format!("{VARIABLE} names {}, which is not a readable file", path.display()))
        };
    }
    for start in starts {
        for dir in start.ancestors() {
            let candidate = dir.join(FILE_NAME);
            if candidate.is_file() {
                return Ok(Some(candidate));
            }
        }
    }
    Ok(None)
}

/// Loads guards from a live environment file. `Ok(None)` when it lists no services.
pub(crate) fn load(path: &Path) -> Result<Option<Ambient>, String> {
    let env = LiveEnv::load(path).map_err(|e| e.to_string())?;
    let policy = env.policy().map_err(|e| format!("{}: {e}", path.display()))?;
    if policy.guard_labels().is_empty() {
        return Ok(None);
    }
    let dir = path.parent().unwrap_or(Path::new("."));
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
        match discover(explicit, &starts)? {
            Some(path) => {
                let loaded = load(&path)?;
                if let Some(ambient) = &loaded {
                    tracing::info!(
                        file = %path.display(),
                        services = ?ambient.policy.guard_labels(),
                        "live environment file found: these services are read-only for this process"
                    );
                }
                Ok(loaded)
            }
            None => Ok(None),
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_nearest_file_above_a_start_directory_is_used() {
        let dir = tempfile::tempdir().unwrap();
        let deep = dir.path().join("a/b/c");
        std::fs::create_dir_all(&deep).unwrap();
        assert_eq!(
            discover(None, std::slice::from_ref(&deep)).unwrap().filter(|p| p.starts_with(dir.path())),
            None
        );
        std::fs::write(dir.path().join("a").join(FILE_NAME), "").unwrap();
        assert_eq!(
            discover(None, std::slice::from_ref(&deep)).unwrap(),
            Some(dir.path().join("a").join(FILE_NAME))
        );
        std::fs::write(deep.join(FILE_NAME), "").unwrap();
        assert_eq!(discover(None, std::slice::from_ref(&deep)).unwrap(), Some(deep.join(FILE_NAME)));
    }

    #[test]
    fn an_explicit_file_must_exist() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("live.env");
        assert!(discover(Some(file.clone()), &[]).is_err());
        std::fs::write(&file, "").unwrap();
        assert_eq!(discover(Some(file.clone()), &[]).unwrap(), Some(file));
    }

    #[test]
    fn a_file_with_services_yields_guards_and_an_audit_log_beside_it() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        std::fs::write(&file, "SONARR_URL=\nRADARR_API_KEY=abc\n").unwrap();
        assert!(load(&file).unwrap().is_none(), "a blank template guards nothing");
        std::fs::write(&file, "SONARR_URL=http://10.1.2.3:8989\n").unwrap();
        let ambient = load(&file).unwrap().unwrap();
        assert_eq!(ambient.policy.guard_labels(), ["SONARR"]);
    }

    #[test]
    fn a_file_that_cannot_be_understood_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join(FILE_NAME);
        std::fs::write(&file, "WHISPARR_URL=http://10.1.2.3:6969\n").unwrap();
        assert!(load(&file).unwrap_err().contains("WHISPARR_URL"));
        std::fs::write(&file, "SONARR_URL=not a url\n").unwrap();
        assert!(load(&file).is_err());
    }
}
