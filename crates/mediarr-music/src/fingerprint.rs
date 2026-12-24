//! Fingerprinting audio files to identify them (upstream Lidarr's `FingerprintingService`):
//! Chromaprint's `fpcalc` computes a fingerprint of each file, when it is installed, and
//! AcoustID says which MusicBrainz recordings it is, through the metadata gateway with the
//! user's own key.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mediarr_core::Core;
use mediarr_fs::Program;
use mediarr_metadata::Gateway;
use serde_json::Value;

use crate::settings::MusicSettings;

/// The least score of an AcoustID result that is believed (upstream passes 0.5).
pub const MIN_SCORE: f64 = 0.5;

/// Where `fpcalc` is, if anywhere.
pub fn locate(settings: &MusicSettings) -> Option<PathBuf> {
    mediarr_core::media_info::locate_program("fpcalc", &settings.fpcalc_path)
}

/// The fingerprint of a file and its length in seconds.
pub async fn fingerprint(core: &Core, fpcalc: &Path, file: &Path) -> Option<(String, u32)> {
    let spec =
        Program::new().arg("-json").arg(file.as_os_str().to_os_string()).timeout(Duration::from_secs(120));
    let output = match core.fs().run_reader(fpcalc, spec).await {
        Ok(output) => output,
        Err(error) => {
            tracing::debug!(file = %file.display(), %error, "fpcalc could not be run");
            return None;
        }
    };
    if !output.success() {
        tracing::debug!(file = %file.display(), error = %output.stderr_text().trim(), "fpcalc could not read a file");
        return None;
    }
    let found: Value = serde_json::from_str(output.stdout_text().trim()).ok()?;
    let print = found.get("fingerprint")?.as_str()?.to_string();
    let duration = found.get("duration")?.as_f64()?;
    (!print.is_empty() && duration > 0.0).then(|| (print, duration.round() as u32))
}

/// The recordings AcoustID believes each file is; `None` for a file that could not be
/// fingerprinted or looked up. Nothing is asked when fpcalc or the key is missing.
pub async fn lookup(core: &Core, files: &[PathBuf]) -> Vec<Option<Vec<String>>> {
    let settings = core.settings().get::<MusicSettings>();
    let Some(fpcalc) = locate(&settings) else { return vec![None; files.len()] };
    let Some(gateway) = core.service::<Gateway>() else { return vec![None; files.len()] };
    if !gateway.has_acoustid_key() {
        return vec![None; files.len()];
    }
    let mut out = Vec::with_capacity(files.len());
    let mut warned = false;
    for file in files {
        let Some((print, duration)) = fingerprint(core, &fpcalc, file).await else {
            out.push(None);
            continue;
        };
        match gateway.acoustid(&print, duration).await {
            Ok(found) => {
                let mut recordings: Vec<String> =
                    found.into_iter().filter(|m| m.score >= MIN_SCORE).map(|m| m.recording).collect();
                recordings.sort();
                recordings.dedup();
                out.push(Some(recordings));
            }
            Err(error) => {
                // Once for all of them: what refuses one file most likely refuses every one.
                if warned {
                    tracing::debug!(file = %file.display(), %error, "AcoustID could not be asked");
                } else {
                    tracing::warn!(file = %file.display(), %error, "AcoustID could not be asked");
                    warned = true;
                }
                out.push(None);
            }
        }
    }
    out
}
