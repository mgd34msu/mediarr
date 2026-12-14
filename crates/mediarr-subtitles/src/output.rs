//! Where subtitle files go and how they are named (Bazarr's `get_subtitle_path` and its
//! subfolder settings), and what runs after one is written: the post-processing command and
//! the external webhook.

use std::path::{Path, PathBuf};
use std::time::Duration;

use mediarr_fs::{Fs, Program};
use mediarr_http::{HttpClient, Request};

use crate::format::SubFormat;
use crate::language::{Language, SubLang};
use crate::settings::{SubtitleFolder, SubtitleSecrets, SubtitleSettings};

/// The folder subtitles of a video are written to.
pub fn folder_for(video: &Path, settings: &SubtitleSettings) -> PathBuf {
    let dir = video.parent().map(Path::to_path_buf).unwrap_or_default();
    let custom = settings.folder_custom.trim();
    match settings.folder {
        SubtitleFolder::Current => dir,
        SubtitleFolder::Relative if !custom.is_empty() => dir.join(custom),
        SubtitleFolder::Absolute if !custom.is_empty() => PathBuf::from(custom),
        _ => dir,
    }
}

/// The file a subtitle of a video is written as: `<video name>.<language>[.forced|.hi].<ext>`.
/// With `single_language` the language is left out.
pub fn subtitle_path(
    video: &Path,
    lang: &SubLang,
    format: SubFormat,
    settings: &SubtitleSettings,
) -> PathBuf {
    let stem = video.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
    let mut name = stem;
    if !settings.single_language {
        name.push('.');
        name.push_str(lang.language.file_code(settings.use_m49_language_tag));
    }
    if lang.forced {
        name.push_str(".forced");
    } else if lang.hi {
        name.push('.');
        name.push_str(settings.hi_extension.as_str());
    }
    name.push('.');
    name.push_str(format.extension());
    folder_for(video, settings).join(name)
}

/// The values the post-processing command can use.
#[derive(Debug, Clone, Default)]
pub struct PostVars {
    pub video: PathBuf,
    pub subtitle: PathBuf,
    pub language: Option<SubLang>,
    pub audio_language: Option<Language>,
    pub score: f64,
    pub subtitle_id: String,
    pub provider: String,
    pub uploader: String,
    pub release_info: String,
    pub title_id: i64,
    pub media_file_id: i64,
}

/// Splits a command line as a POSIX shell would: quotes group, backslashes escape.
pub fn split_command(line: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut has = false;
    let mut chars = line.chars().peekable();
    let mut quote: Option<char> = None;
    while let Some(c) = chars.next() {
        match (quote, c) {
            (Some(q), c) if c == q => quote = None,
            (Some('"'), '\\') => {
                if let Some(next) = chars.next() {
                    if !matches!(next, '"' | '\\' | '$' | '`') {
                        current.push('\\');
                    }
                    current.push(next);
                }
            }
            (Some(_), c) => current.push(c),
            (None, '\'' | '"') => {
                quote = Some(c);
                has = true;
            }
            (None, '\\') => {
                if let Some(next) = chars.next() {
                    current.push(next);
                    has = true;
                }
            }
            (None, c) if c.is_whitespace() => {
                if has || !current.is_empty() {
                    args.push(std::mem::take(&mut current));
                    has = false;
                }
            }
            (None, c) => current.push(c),
        }
    }
    if has || !current.is_empty() {
        args.push(current);
    }
    args
}

/// The command's arguments with the `{{...}}` placeholders replaced (Bazarr's `pp_replace`):
/// a placeholder argument without a value is left out.
pub fn command_args(command: &str, vars: &PostVars) -> Vec<String> {
    let lang = vars.language;
    let code2 = lang.map(|l| match (l.forced, l.hi) {
        (true, _) => format!("{}:forced", l.language.code2),
        (false, true) => format!("{}:hi", l.language.code2),
        _ => l.language.code2.to_string(),
    });
    let code3 = lang.map(|l| match (l.forced, l.hi) {
        (true, _) => format!("{}:forced", l.language.code3),
        (false, true) => format!("{}:hi", l.language.code3),
        _ => l.language.code3.to_string(),
    });
    let value = |name: &str| -> Option<String> {
        Some(match name {
            "directory" => vars.video.parent()?.display().to_string(),
            "episode" => vars.video.display().to_string(),
            "episode_name" => vars.video.file_stem()?.to_string_lossy().into_owned(),
            "subtitles" => vars.subtitle.display().to_string(),
            "subtitles_language" => lang?.language.name.to_string(),
            "subtitles_language_code2" => code2.clone()?,
            "subtitles_language_code3" => code3.clone()?,
            "subtitles_language_code2_dot" => code2.clone()?.replace(':', "."),
            "subtitles_language_code3_dot" => code3.clone()?.replace(':', "."),
            "episode_language" => vars.audio_language?.name.to_string(),
            "episode_language_code2" => vars.audio_language?.code2.to_string(),
            "episode_language_code3" => vars.audio_language?.code3.to_string(),
            "score" => format!("{}", vars.score),
            "subtitle_id" => vars.subtitle_id.clone(),
            "provider" => vars.provider.clone(),
            "uploader" => vars.uploader.clone(),
            "release_info" => vars.release_info.clone(),
            "series_id" => vars.title_id.to_string(),
            "episode_id" => vars.media_file_id.to_string(),
            _ => return None,
        })
    };
    split_command(command)
        .into_iter()
        .filter_map(|arg| {
            let arg = arg.trim_matches('"').to_string();
            if let Some(name) = arg.strip_prefix("{{").and_then(|a| a.strip_suffix("}}"))
                && !name.contains("{{")
            {
                return value(name).filter(|v| !v.is_empty());
            }
            // Placeholders inside an argument (`--file={{subtitles}}`) are replaced in place.
            let mut out = String::with_capacity(arg.len());
            let mut rest = arg.as_str();
            while let Some(start) = rest.find("{{") {
                out.push_str(&rest[..start]);
                let after = &rest[start + 2..];
                match after.find("}}") {
                    Some(end) => {
                        let name = &after[..end];
                        match value(name) {
                            Some(v) => out.push_str(&v),
                            None => {
                                out.push_str("{{");
                                out.push_str(name);
                                out.push_str("}}");
                            }
                        }
                        rest = &after[end + 2..];
                    }
                    None => {
                        out.push_str(&rest[start..]);
                        rest = "";
                    }
                }
            }
            out.push_str(rest);
            Some(out)
        })
        .collect()
}

/// Runs the post-processing command. Returns what it printed.
pub async fn post_process(fs: &Fs, settings: &SubtitleSettings, vars: &PostVars) -> Result<String, String> {
    let args = command_args(&settings.post_processing.command, vars);
    let Some((program, rest)) = args.split_first() else {
        return Err("the post-processing command is empty".into());
    };
    let path = if program.contains('/') {
        PathBuf::from(program)
    } else {
        crate::embedded::find_program(fs, "", program)
            .await
            .ok_or_else(|| format!("{program} was not found"))?
    };
    let spec = Program::new()
        .args(rest.iter().cloned())
        .timeout(Duration::from_secs(settings.post_processing.timeout.max(1)));
    let output = fs.run_program(&path, spec).await.map_err(|e| e.to_string())?;
    let text = format!("{}{}", output.stdout_text(), output.stderr_text()).trim().to_string();
    if output.success() { Ok(text) } else { Err(format!("the post-processing command failed: {text}")) }
}

/// What the external webhook is told about.
#[derive(Debug, Clone, Copy)]
pub enum WebhookAction {
    Downloaded,
    Upgraded,
    Manual,
    Uploaded,
    Synced,
    Translated,
    Deleted,
    Modified,
}

impl WebhookAction {
    pub fn as_str(self) -> &'static str {
        match self {
            WebhookAction::Downloaded => "downloaded",
            WebhookAction::Upgraded => "upgraded",
            WebhookAction::Manual => "manually_downloaded",
            WebhookAction::Uploaded => "uploaded",
            WebhookAction::Synced => "synced",
            WebhookAction::Translated => "translated",
            WebhookAction::Deleted => "deleted",
            WebhookAction::Modified => "modified",
        }
    }
}

fn basic_auth(username: &str, password: &str) -> Option<String> {
    use base64::Engine;
    (!username.trim().is_empty() && !password.trim().is_empty()).then(|| {
        format!(
            "Basic {}",
            base64::engine::general_purpose::STANDARD.encode(format!(
                "{}:{}",
                username.trim(),
                password.trim()
            ))
        )
    })
}

/// Tells the external webhook (autopulse, for one) that a subtitle changed, so that a media
/// server looks at the folder.
#[allow(clippy::too_many_arguments)]
pub async fn call_webhook(
    http: &HttpClient,
    settings: &SubtitleSettings,
    secrets: &SubtitleSecrets,
    subtitle: Option<&Path>,
    video: &Path,
    language: &str,
    media_type: &str,
    action: WebhookAction,
) -> Result<(), String> {
    let hook = &settings.external_webhook;
    if !hook.enabled || hook.url.trim().is_empty() {
        return Ok(());
    }
    let parent = video.parent().map(|p| p.display().to_string()).unwrap_or_default();
    let subtitle = subtitle.map(|p| p.display().to_string()).unwrap_or_default();
    let video = video.display().to_string();
    let mut request = Request::get(hook.url.trim()).map_err(|e| e.to_string())?.query(&[
        ("path", parent.as_str()),
        ("action_type", action.as_str()),
        ("language", language),
        ("media_type", media_type),
        ("subtitle_path", subtitle.as_str()),
        ("media_path", video.as_str()),
    ]);
    if let Some(auth) = basic_auth(&hook.username, &secrets.external_webhook_password) {
        request = request.header("Authorization", &auth).map_err(|e| e.to_string())?;
    }
    let mut last = String::new();
    for attempt in 0..3u64 {
        match http.execute(request.clone().timeout(Duration::from_secs(30))).await {
            Ok(response) if response.status().is_success() => return Ok(()),
            Ok(response) => return Err(format!("the webhook answered {}", response.status())),
            Err(error) if error.is_refused() => return Err(error.to_string()),
            Err(error) => last = error.to_string(),
        }
        tokio::time::sleep(Duration::from_secs(1 << attempt)).await;
    }
    Err(format!("the webhook could not be reached: {last}"))
}

/// Checks the webhook: its `/stats` page for an autopulse trigger address, else the address.
pub async fn test_webhook(
    http: &HttpClient,
    settings: &SubtitleSettings,
    secrets: &SubtitleSecrets,
) -> Result<String, String> {
    let url = settings.external_webhook.url.trim();
    if url.is_empty() {
        return Err("no webhook address is set".into());
    }
    let test = match url.split_once("/triggers/") {
        Some((base, _)) => format!("{base}/stats"),
        None => url.to_string(),
    };
    let mut request = Request::get(&test).map_err(|e| e.to_string())?.timeout(Duration::from_secs(10));
    if let Some(auth) = basic_auth(&settings.external_webhook.username, &secrets.external_webhook_password) {
        request = request.header("Authorization", &auth).map_err(|e| e.to_string())?;
    }
    let response = http.execute(request).await.map_err(|e| e.to_string())?;
    match response.status().as_u16() {
        200 => Ok("The webhook answered".into()),
        401 => Err("the webhook refused the user name and password".into()),
        400 => Err("the webhook did not understand the request; check the address and credentials".into()),
        other => Err(format!("the webhook answered {other}")),
    }
}
