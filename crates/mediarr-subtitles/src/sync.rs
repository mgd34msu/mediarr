//! Bringing subtitles in time with their video. The built-in aligner finds where speech is in
//! the audio (or where another subtitle's lines are), then the shift and frame-rate ratio that
//! lay the subtitle's lines best over it, as ffsubsync does. An installed ffsubsync, alass or
//! lapse (a program, or a lapse service) can do the work instead.

use std::path::{Path, PathBuf};
use std::sync::LazyLock;
use std::time::Duration;

use mediarr_fs::{Fs, Program};
use mediarr_http::{HttpClient, Request};
use serde_json::{Value, json};

use crate::embedded;
use crate::format::SubDoc;
use crate::settings::{SyncEngine, SyncSettings};

/// Frames per second of the activity signals.
const RATE: f64 = 100.0;

/// How far above the others the best shift has to stand to be a match, in standard deviations
/// of the scores of all shifts. The best of thousands of shifts always scores something, also
/// against music or other words than the subtitle's: such a chance best stays around 3, where
/// a real match is well above 4.
const MIN_PEAK: f64 = 4.0;
/// The least share of its lines' time a match has to lie over speech more than by chance; a
/// reference that is all sound or all silence leaves only rounding noise.
const MIN_SCORE: f64 = 0.02;
/// The shifts the best one is compared with, in seconds either way: a narrow search for the
/// shift still needs enough others to stand out from.
const PEAK_WINDOW: f64 = 60.0;

/// What a sync is aligned against.
#[derive(Debug, Clone, PartialEq)]
pub enum Reference {
    /// The n-th audio stream of the video (the first when none is given).
    Audio(Option<usize>),
    /// A text subtitle track inside the video, by stream index.
    Track { index: i32, codec: String },
    /// Another subtitle file.
    File(PathBuf),
}

impl Reference {
    /// Reads `a:1`, `s:3` or a path.
    pub fn parse(text: &str, tracks: &[embedded::Stream]) -> Option<Reference> {
        let text = text.trim();
        if let Some(n) = text.strip_prefix("a:") {
            return n.parse().ok().map(|n| Reference::Audio(Some(n)));
        }
        if let Some(n) = text.strip_prefix("s:") {
            let index: i32 = n.parse().ok()?;
            let codec = tracks.iter().find(|t| t.index == index)?.codec.clone();
            return Some(Reference::Track { index, codec });
        }
        (!text.is_empty()).then(|| Reference::File(PathBuf::from(text)))
    }
}

/// The result of a sync.
#[derive(Debug, Clone)]
pub struct Outcome {
    pub offset_ms: i64,
    pub ratio: f64,
    /// How well the subtitle lies over the reference, from -1 to 1.
    pub score: f64,
    /// Kept: good enough by the quality settings.
    pub accepted: bool,
    pub message: String,
    pub doc: Option<SubDoc>,
}

/// Whether a frame has speech, from 10 ms loudness: louder than the quiet parts by a margin
/// that follows the file's own range, smoothed so single frames do not count.
pub fn speech_activity(energy: &[f32]) -> Vec<f32> {
    if energy.is_empty() {
        return Vec::new();
    }
    let mut sorted: Vec<f32> = energy.iter().copied().filter(|e| e.is_finite()).collect();
    sorted.sort_by(|a, b| a.total_cmp(b));
    let at = |q: f64| sorted[((sorted.len() - 1) as f64 * q) as usize];
    let (floor, loud) = (at(0.15), at(0.95));
    let threshold = floor + (loud - floor) * 0.35;
    let raw: Vec<u8> = energy.iter().map(|e| u8::from(*e > threshold)).collect();
    // Hangover: speech goes on for 200 ms past loud frames, and gaps under 150 ms close.
    let mut out = vec![0.0f32; raw.len()];
    let mut hang = 0;
    for (i, v) in raw.iter().enumerate() {
        if *v == 1 {
            hang = 20;
        }
        if hang > 0 {
            out[i] = 1.0;
            hang -= 1;
        }
    }
    out
}

/// Activity of a subtitle's lines, in frames.
pub fn subtitle_activity(doc: &SubDoc, length: usize) -> Vec<f32> {
    let end = doc.events.iter().map(|e| e.end).max().unwrap_or(0);
    let frames = length.max((end as f64 * RATE / 1000.0) as usize + 1);
    let mut out = vec![0.0f32; frames];
    for event in doc.events.iter().filter(|e| !e.is_empty()) {
        let start = ((event.start.max(0) as f64) * RATE / 1000.0) as usize;
        let stop = ((event.end.max(0) as f64) * RATE / 1000.0) as usize;
        for v in out.iter_mut().take(stop.min(frames)).skip(start) {
            *v = 1.0;
        }
    }
    out
}

/// The intervals (in frames) of a subtitle's lines.
fn intervals(doc: &SubDoc) -> Vec<(f64, f64)> {
    doc.events
        .iter()
        .filter(|e| !e.is_empty() && e.end > e.start)
        .map(|e| (e.start as f64 * RATE / 1000.0, e.end as f64 * RATE / 1000.0))
        .collect()
}

/// Each shift (in frames) up to `max_shift` either way for one ratio, with its score: the sum,
/// over the subtitle's lines, of the reference's centred activity under each line.
fn shift_scores<'a>(
    prefix: &'a [f64],
    lines: &[(f64, f64)],
    ratio: f64,
    max_shift: i64,
) -> impl Iterator<Item = (i64, f64)> + use<'a> {
    let n = prefix.len() as i64 - 1;
    let sum = move |a: i64, b: i64| -> f64 {
        let a = a.clamp(0, n) as usize;
        let b = b.clamp(0, n) as usize;
        if b > a { prefix[b] - prefix[a] } else { 0.0 }
    };
    let scaled: Vec<(i64, i64)> =
        lines.iter().map(|(s, e)| ((s * ratio).round() as i64, (e * ratio).round() as i64)).collect();
    (-max_shift..=max_shift)
        .map(move |shift| (shift, scaled.iter().map(|(s, e)| sum(s + shift, e + shift)).sum()))
}

/// The best shift (in frames) for one ratio, and its score.
fn best_shift(prefix: &[f64], lines: &[(f64, f64)], ratio: f64, max_shift: i64) -> (i64, f64) {
    let mut best: (i64, f64) = (0, f64::MIN);
    for (shift, score) in shift_scores(prefix, lines, ratio, max_shift) {
        if score > best.1 || (score == best.1 && shift.abs() < best.0.abs()) {
            best = (shift, score);
        }
    }
    best
}

/// How far a score stands above those of all shifts, in their standard deviations.
fn peak_height(prefix: &[f64], lines: &[(f64, f64)], ratio: f64, window: i64, score: f64) -> f64 {
    let (mut count, mut mean, mut squares) = (0.0f64, 0.0f64, 0.0f64);
    for (_, other) in shift_scores(prefix, lines, ratio, window) {
        count += 1.0;
        let delta = other - mean;
        mean += delta / count;
        squares += delta * (other - mean);
    }
    let deviation = (squares / count).sqrt();
    if deviation > 0.0 { (score - mean) / deviation } else { 0.0 }
}

/// The ratios tried for a frame-rate mismatch: none, and the common film, PAL and NTSC pairs.
fn ratios(fix_framerate: bool) -> Vec<f64> {
    if !fix_framerate {
        return vec![1.0];
    }
    let rates = [23.976, 24.0, 25.0, 29.97, 30.0];
    let mut out: Vec<f64> = vec![1.0];
    for a in rates {
        for b in rates {
            let r: f64 = a / b;
            if (r - 1.0).abs() > 1e-6
                && (r - 1.0).abs() < 0.11
                && !out.iter().any(|o: &f64| (o - r).abs() < 1e-6)
            {
                out.push(r);
            }
        }
    }
    out
}

/// What the quality settings have against an alignment. `score` is in the aligner's own scale;
/// one that tells none is not judged by it.
fn problems_of(settings: &SyncSettings, offset_ms: i64, ratio: f64, score: Option<f64>) -> Vec<String> {
    let mut problems = Vec::new();
    if let Some(score) = score.filter(|s| *s < settings.quality_min_score) {
        problems.push(format!("the alignment scored {score:.2}, under {:.2}", settings.quality_min_score));
    }
    if offset_ms.abs() > i64::from(settings.quality_max_offset_seconds) * 1000 {
        problems.push(format!(
            "the shift of {:.2} s is more than {} s",
            offset_ms as f64 / 1000.0,
            settings.quality_max_offset_seconds
        ));
    }
    if (ratio - 1.0).abs() > settings.quality_max_framerate_deviation {
        problems.push(format!(
            "the frame-rate ratio {ratio:.3} is off by more than {}",
            settings.quality_max_framerate_deviation
        ));
    }
    problems
}

/// The outcome of an alignment with what speaks against it; `message` is what the aligner says
/// of a kept one.
fn outcome(
    offset_ms: i64,
    ratio: f64,
    score: f64,
    problems: &[String],
    message: Option<String>,
    synced: SubDoc,
) -> Outcome {
    let accepted = problems.is_empty();
    Outcome {
        offset_ms,
        ratio,
        score,
        accepted,
        message: if accepted {
            message.unwrap_or_else(|| {
                format!(
                    "synchronization ended with an offset of {} seconds and a framerate scale factor of {ratio:.2}",
                    offset_ms as f64 / 1000.0
                )
            })
        } else {
            format!(
                "synchronization was rejected, original subtitles left untouched: {}",
                problems.join("; ")
            )
        },
        doc: accepted.then_some(synced),
    }
}

/// Aligns a subtitle to a reference activity signal.
pub fn align(doc: &SubDoc, reference: &[f32], settings: &SyncSettings) -> Outcome {
    let lines = intervals(doc);
    let total: f64 = lines.iter().map(|(s, e)| e - s).sum();
    if lines.is_empty() || reference.is_empty() || total <= 0.0 {
        return Outcome {
            offset_ms: 0,
            ratio: 1.0,
            score: 0.0,
            accepted: false,
            message: "there is nothing to align: the subtitle or the reference is empty".into(),
            doc: None,
        };
    }
    let mean = reference.iter().map(|v| f64::from(*v)).sum::<f64>() / reference.len() as f64;
    let mut prefix = Vec::with_capacity(reference.len() + 1);
    prefix.push(0.0);
    for v in reference {
        let last = prefix.last().copied().unwrap_or(0.0);
        prefix.push(last + f64::from(*v) - mean);
    }
    let max_shift = (f64::from(settings.max_offset_seconds) * RATE) as i64;
    let mut best = (1.0, 0i64, f64::MIN);
    for ratio in ratios(!settings.no_fix_framerate) {
        let (shift, score) = best_shift(&prefix, &lines, ratio, max_shift);
        if score > best.2 {
            best = (ratio, shift, score);
        }
    }
    if settings.gss && !settings.no_fix_framerate {
        // Golden-section search for the ratio around the best one found.
        let phi = (5f64.sqrt() - 1.0) / 2.0;
        let (mut lo, mut hi) = (best.0 * 0.995, best.0 * 1.005);
        let eval = |r: f64| best_shift(&prefix, &lines, r, max_shift);
        let mut c = hi - phi * (hi - lo);
        let mut d = lo + phi * (hi - lo);
        let (mut fc, mut fd) = (eval(c), eval(d));
        for _ in 0..20 {
            if fc.1 > fd.1 {
                hi = d;
                d = c;
                fd = fc;
                c = hi - phi * (hi - lo);
                fc = eval(c);
            } else {
                lo = c;
                c = d;
                fc = fd;
                d = lo + phi * (hi - lo);
                fd = eval(d);
            }
        }
        for (r, (shift, score)) in [(c, fc), (d, fd)] {
            if score > best.2 {
                best = (r, shift, score);
            }
        }
    }
    let (ratio, shift, score) = best;
    let offset_ms = (shift as f64 * 1000.0 / RATE).round() as i64;
    let normalized = score / total;
    let window = max_shift.max((PEAK_WINDOW * RATE) as i64);
    let peak = peak_height(&prefix, &lines, ratio, window, score);
    let mut problems = Vec::new();
    if peak < MIN_PEAK || normalized < MIN_SCORE {
        problems.push("no shift fits clearly better than the others".to_string());
    }
    problems.extend(problems_of(settings, offset_ms, ratio, Some(normalized)));
    let mut synced = doc.clone();
    synced.transform(|t| (t as f64 * ratio).round() as i64 + offset_ms);
    outcome(offset_ms, ratio, normalized, &problems, None, synced)
}

/// Everything a sync needs.
#[derive(Debug)]
pub struct Job<'a> {
    pub fs: &'a Fs,
    pub http: &'a HttpClient,
    pub settings: &'a SyncSettings,
    pub ffmpeg: Option<&'a Path>,
    pub video: &'a Path,
    /// The subtitle file to align.
    pub subtitle: &'a Path,
    pub doc: &'a SubDoc,
    pub reference: Reference,
    /// Where temporary files may go.
    pub scratch: &'a Path,
}

fn timeout() -> Duration {
    Duration::from_secs(3600)
}

/// Runs a sync with the engine the settings name. The aligned document comes back in the
/// outcome; nothing is written here.
pub async fn run(job: Job<'_>) -> Result<Outcome, String> {
    match job.settings.engine {
        SyncEngine::Builtin => builtin(&job).await,
        SyncEngine::Ffsubsync => ffsubsync(&job).await,
        SyncEngine::Alass => alass(&job).await,
        SyncEngine::Lapse => lapse(&job).await,
    }
}

async fn builtin(job: &Job<'_>) -> Result<Outcome, String> {
    let reference = match &job.reference {
        Reference::Audio(ordinal) => {
            let ffmpeg = job.ffmpeg.ok_or("ffmpeg was not found; it is needed to hear the audio")?;
            let energy = embedded::speech_energy(job.fs, ffmpeg, job.video, *ordinal, timeout()).await?;
            speech_activity(&energy)
        }
        Reference::Track { index, codec } => {
            let ffmpeg = job.ffmpeg.ok_or("ffmpeg was not found; it is needed to read the track")?;
            let bytes = embedded::extract(job.fs, ffmpeg, job.video, *index, codec, timeout()).await?;
            let (text, _) = crate::format::encoding::decode(&bytes, None);
            let doc = SubDoc::parse(&text, None).ok_or("the reference track could not be read")?;
            subtitle_activity(&doc, 0)
        }
        Reference::File(path) => {
            let bytes = job.fs.read(path).await.map_err(|e| e.to_string())?;
            let (text, _) = crate::format::encoding::decode(&bytes, None);
            let doc = SubDoc::parse(&text, None).ok_or("the reference subtitle could not be read")?;
            subtitle_activity(&doc, 0)
        }
    };
    // The search for the shift can take a minute of computing, too long to hold up one of
    // the runtime's threads.
    let (doc, settings) = (job.doc.clone(), job.settings.clone());
    tokio::task::spawn_blocking(move || align(&doc, &reference, &settings))
        .await
        .map_err(|e| format!("the alignment stopped: {e}"))
}

async fn program(job: &Job<'_>, configured: &str, names: &[&str]) -> Result<PathBuf, String> {
    for name in names {
        if let Some(found) = embedded::find_program(job.fs, configured, name).await {
            return Ok(found);
        }
    }
    Err(format!("{} was not found; set where it is under Subtitles › Sync", names[0]))
}

/// When the first and the last shown line of a document start.
fn span(doc: &SubDoc) -> Option<(i64, i64)> {
    let starts = doc.events.iter().filter(|e| !e.comment && !e.is_empty()).map(|e| e.start);
    Some((starts.clone().min()?, starts.max()?))
}

/// Reads what an external program wrote, and works out the shift and ratio it applied from
/// the first and last lines.
async fn read_result(
    job: &Job<'_>,
    out: &Path,
    score: Option<f64>,
    message: Option<String>,
) -> Result<Outcome, String> {
    let bytes = job.fs.read(out).await.map_err(|e| format!("the synced subtitle was not written: {e}"))?;
    let _ = job.fs.remove_file(out).await;
    let (text, _) = crate::format::encoding::decode(&bytes, None);
    let synced = SubDoc::parse(&text, Some(job.doc.fps)).ok_or("the synced subtitle could not be read")?;
    // The program was given the file, which may hold less than the document it was written
    // from: a SubRip file has no comments and no drawings.
    let given = job.fs.read(job.subtitle).await.map_err(|e| e.to_string())?;
    let (given, _) = crate::format::encoding::decode(&given, None);
    let given = SubDoc::parse(&given, Some(job.doc.fps));
    let (ratio, offset_ms) = match (span(given.as_ref().unwrap_or(job.doc)), span(&synced)) {
        (Some((first_a, last_a)), Some((first_b, last_b))) if last_a > first_a => {
            let ratio = (last_b - first_b) as f64 / (last_a - first_a) as f64;
            (ratio, first_b - (first_a as f64 * ratio).round() as i64)
        }
        (Some((first_a, _)), Some((first_b, _))) => (1.0, first_b - first_a),
        _ => (1.0, 0),
    };
    let problems = problems_of(job.settings, offset_ms, ratio, score);
    Ok(outcome(offset_ms, ratio, score.unwrap_or(1.0), &problems, message, synced))
}

/// The score ffsubsync prints of the alignment it chose: the frames that fit less those that do
/// not. It writes its result also when more is against it than for it, and does not say so in
/// its exit code.
fn ffsubsync_score(printed: &str) -> Option<f64> {
    static SCORE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r"\bscore: (-?\d+(?:\.\d+)?)").unwrap_or_else(|e| panic!("{e}"))
    });
    SCORE.captures(printed)?.get(1)?.as_str().parse().ok()
}

fn scratch_file(job: &Job<'_>, ext: &str) -> PathBuf {
    let mut bytes = [0u8; 8];
    let _ = getrandom::fill(&mut bytes);
    job.scratch.join(format!("sync-{}.{ext}", hex::encode(bytes)))
}

fn ext_of(path: &Path) -> String {
    path.extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .filter(|e| e == "ass" || e == "srt" || e == "vtt")
        .unwrap_or_else(|| "srt".into())
}

async fn ffsubsync(job: &Job<'_>) -> Result<Outcome, String> {
    let exe = program(job, &job.settings.ffsubsync_path, &["ffsubsync", "subsync"]).await?;
    job.fs.create_dir_all(job.scratch).await.map_err(|e| e.to_string())?;
    let out = scratch_file(job, &ext_of(job.subtitle));
    let mut args: Vec<String> = Vec::new();
    match &job.reference {
        Reference::File(path) => args.push(path.display().to_string()),
        _ => args.push(job.video.display().to_string()),
    }
    args.extend(["-i".into(), job.subtitle.display().to_string(), "-o".into(), out.display().to_string()]);
    args.extend(["--max-offset-seconds".into(), job.settings.max_offset_seconds.to_string()]);
    if let Some(dir) = job.ffmpeg.and_then(Path::parent) {
        args.extend(["--ffmpegpath".into(), dir.display().to_string()]);
    }
    if job.settings.no_fix_framerate {
        args.push("--no-fix-framerate".into());
    }
    if job.settings.gss {
        args.push("--gss".into());
    }
    match &job.reference {
        Reference::Audio(Some(n)) => args.extend(["--reference-stream".into(), format!("a:{n}")]),
        Reference::Track { index, .. } => args.extend(["--reference-stream".into(), format!("0:{index}")]),
        _ => {}
    }
    if job.settings.debug {
        args.push("--make-test-case".into());
    }
    let output = job
        .fs
        .run_program(&exe, Program::new().args(args).timeout(timeout()))
        .await
        .map_err(|e| e.to_string())?;
    log_output(job, "ffsubsync", &output);
    if !output.success() {
        return Err(format!("ffsubsync failed: {}", output.stderr_text().lines().last().unwrap_or_default()));
    }
    if job.settings.debug && !job.fs.exists(&out).await {
        return Err("ffsubsync put the synced subtitle into its test archive beside the video; turn off \
                    \"Keep the aligner's working files\" to have it used"
            .into());
    }
    read_result(job, &out, ffsubsync_score(&output.stderr_text()), None).await
}

async fn alass(job: &Job<'_>) -> Result<Outcome, String> {
    let exe = program(job, &job.settings.alass_path, &["alass", "alass-cli"]).await?;
    job.fs.create_dir_all(job.scratch).await.map_err(|e| e.to_string())?;
    let out = scratch_file(job, &ext_of(job.subtitle));
    let reference = match &job.reference {
        Reference::File(path) => path.clone(),
        Reference::Track { index, codec } => {
            let ffmpeg = job.ffmpeg.ok_or("ffmpeg was not found; it is needed to read the track")?;
            let bytes = embedded::extract(job.fs, ffmpeg, job.video, *index, codec, timeout()).await?;
            let file = scratch_file(job, embedded::output_format(codec).1);
            job.fs.write(&file, bytes).await.map_err(|e| e.to_string())?;
            file
        }
        Reference::Audio(_) => job.video.to_path_buf(),
    };
    let mut args =
        vec![reference.display().to_string(), job.subtitle.display().to_string(), out.display().to_string()];
    if job.settings.no_fix_framerate {
        args.push("--disable-fps-guessing".into());
    }
    let output = job
        .fs
        .run_program(&exe, Program::new().args(args).timeout(timeout()))
        .await
        .map_err(|e| e.to_string());
    if let Reference::Track { .. } = &job.reference {
        let _ = job.fs.remove_file(&reference).await;
    }
    let output = output?;
    log_output(job, "alass", &output);
    if !output.success() {
        return Err(format!("alass failed: {}", output.stderr_text().lines().last().unwrap_or_default()));
    }
    read_result(job, &out, None, None).await
}

/// What an aligner printed, kept in the log when the sync settings ask for it.
fn log_output(job: &Job<'_>, engine: &str, output: &mediarr_fs::ProgramOutput) {
    if job.settings.debug {
        tracing::info!(engine, subtitle = %job.subtitle.display(), stdout = %output.stdout_text(), stderr = %output.stderr_text(), "subtitle sync output");
    }
}

fn lapse_message(result: &Value) -> Option<String> {
    let offset = result["offset_ms"].as_f64()?;
    let ratio = result["ratio"].as_f64().unwrap_or(1.0);
    let parts = result["parts"].as_i64().unwrap_or(1);
    let mut message = format!(
        "synchronization ended with an offset of {} seconds and a framerate scale factor of {ratio:.2}",
        offset / 1000.0
    );
    if parts > 1 {
        message.push_str(&format!("; the subtitles were split in {parts} parts"));
    }
    Some(message)
}

/// The version of the lapse the settings name: the service's, or the program's.
pub async fn lapse_version(fs: &Fs, http: &HttpClient, settings: &SyncSettings) -> Result<String, String> {
    let url = settings.lapse_url.trim().trim_end_matches('/');
    if !url.is_empty() {
        let request = Request::get(&format!("{url}/api/version"))
            .map_err(|e| e.to_string())?
            .timeout(Duration::from_secs(10));
        let response =
            http.execute(request).await.map_err(|e| format!("Could not get the version from {url}: {e}"))?;
        if !response.status().is_success() {
            return Err(format!("Could not get the version from {url}: it answered {}", response.status()));
        }
        let body: Value =
            response.json().await.map_err(|e| format!("Could not get the version from {url}: {e}"))?;
        return body["version"]
            .as_str()
            .map(str::to_string)
            .ok_or_else(|| format!("Could not get the version from {url}: no version in the answer"));
    }
    let configured = settings.lapse_path.trim();
    let exe = embedded::find_program(fs, configured, "lapse").await.ok_or_else(|| {
        format!(
            "lapse executable not found ({})",
            if configured.is_empty() { "lapse is not in PATH" } else { configured }
        )
    })?;
    let output = fs
        .run_program(
            &exe,
            Program::new().args(vec!["--version".to_string()]).timeout(Duration::from_secs(10)),
        )
        .await
        .map_err(|e| format!("Could not run {} --version: {e}", exe.display()))?;
    if output.status != Some(0) {
        return Err(format!("Could not run {} --version: {}", exe.display(), output.stderr_text().trim()));
    }
    Ok(output.stdout_text().trim().to_string())
}

async fn lapse(job: &Job<'_>) -> Result<Outcome, String> {
    let url = job.settings.lapse_url.trim().trim_end_matches('/').to_string();
    let (no_embedded, audio, sub) = match &job.reference {
        // An audio track named (forced, or the original language's) keeps lapse off the
        // embedded subtitles; otherwise lapse may take one as the reference.
        Reference::Audio(n) => (n.is_some(), *n, None),
        Reference::Track { index, .. } => (false, None, Some(*index)),
        Reference::File(_) => (false, None, None),
    };
    if !url.is_empty() {
        use base64::Engine;
        let b64 = base64::engine::general_purpose::STANDARD;
        let subtitle = job.fs.read(job.subtitle).await.map_err(|e| e.to_string())?;
        let mut payload = json!({
            "video": job.video.display().to_string(),
            "subtitle": b64.encode(&subtitle),
            "filename": job.subtitle.file_name().map(|n| n.to_string_lossy().into_owned()),
            "reference": null,
            "reference_filename": null,
            "no_embedded": no_embedded,
            "audio_track": audio,
            "sub_track": sub,
        });
        if let Reference::File(path) = &job.reference {
            let reference = job.fs.read(path).await.map_err(|e| e.to_string())?;
            payload["video"] = Value::Null;
            payload["reference"] = json!(b64.encode(&reference));
            payload["reference_filename"] = json!(path.file_name().map(|n| n.to_string_lossy().into_owned()));
        }
        let request = Request::post(&format!("{url}/api/sync"))
            .and_then(|r| r.json(&payload))
            .map_err(|e| e.to_string())?
            .timeout(timeout());
        let response =
            job.http.execute(request).await.map_err(|e| format!("lapse could not be reached: {e}"))?;
        let status = response.status();
        let text = response.text().await.map_err(|e| e.to_string())?;
        if status.as_u16() == 404 {
            return Err(
                "lapse could not find the video; mount the media in the lapse container at the same path"
                    .into(),
            );
        }
        if !status.is_success() {
            return Err(format!("lapse answered {status}: {}", text.chars().take(300).collect::<String>()));
        }
        for line in text.lines().filter(|l| !l.trim().is_empty()) {
            let message: Value =
                serde_json::from_str(line).map_err(|e| format!("lapse said something unreadable: {e}"))?;
            if let Some(error) = message.get("error") {
                return Err(format!("lapse: {error}"));
            }
            if message.get("progress").is_some() {
                continue;
            }
            let done = &message["done"];
            if done["verdict"].as_str() != Some("solid") {
                return Ok(rejected(done));
            }
            let content = message["subtitle"].as_str().ok_or("lapse sent no subtitle")?;
            let bytes = b64.decode(content).map_err(|e| e.to_string())?;
            let (text, _) = crate::format::encoding::decode(&bytes, None);
            let doc =
                SubDoc::parse(&text, Some(job.doc.fps)).ok_or("the synced subtitle could not be read")?;
            let offset_ms = done["offset_ms"].as_f64().unwrap_or(0.0) as i64;
            let ratio = done["ratio"].as_f64().unwrap_or(1.0);
            let problems = problems_of(job.settings, offset_ms, ratio, None);
            return Ok(outcome(offset_ms, ratio, 1.0, &problems, lapse_message(done), doc));
        }
        return Err("the connection to lapse closed before it sent a result".into());
    }
    let exe = program(job, &job.settings.lapse_path, &["lapse"]).await?;
    job.fs.create_dir_all(job.scratch).await.map_err(|e| e.to_string())?;
    let out = scratch_file(job, &ext_of(job.subtitle));
    let source = match &job.reference {
        Reference::File(path) => path.display().to_string(),
        _ => job.video.display().to_string(),
    };
    let mut args = vec![
        source,
        job.subtitle.display().to_string(),
        "--output".into(),
        out.display().to_string(),
        "--no-backup".into(),
        "--no-sidecar".into(),
        "--json".into(),
    ];
    if no_embedded {
        args.push("--no-embedded".into());
    }
    if let Some(a) = audio {
        args.extend(["--audio-track".into(), a.to_string()]);
    }
    if let Some(s) = sub {
        args.extend(["--sub-track".into(), s.to_string()]);
    }
    let cache = job.scratch.join("lapse");
    let spec = Program::new().args(args).env("LAPSE_CACHE", cache.display().to_string()).timeout(timeout());
    let output = job.fs.run_program(&exe, spec).await.map_err(|e| e.to_string())?;
    log_output(job, "lapse", &output);
    let code = output.status.unwrap_or(-1);
    let result: Option<Value> =
        output.stdout_text().lines().last().and_then(|l| serde_json::from_str(l).ok());
    let Some(result) = result.filter(|_| matches!(code, 0 | 2 | 3)) else {
        return Err(format!(
            "lapse exited with code {code}: {}",
            output.stderr_text().lines().last().unwrap_or_default()
        ));
    };
    if result["verdict"].as_str() != Some("solid") || !job.fs.exists(&out).await {
        let _ = job.fs.remove_file(&out).await;
        return Ok(rejected(&result));
    }
    read_result(job, &out, None, lapse_message(&result)).await
}

fn rejected(result: &Value) -> Outcome {
    Outcome {
        offset_ms: 0,
        ratio: 1.0,
        score: 0.0,
        accepted: false,
        message: format!(
            "subtitles left untouched ({}: {})",
            result["verdict"].as_str().unwrap_or("unknown"),
            result["why"].as_str().unwrap_or("nothing to change")
        ),
        doc: None,
    }
}
