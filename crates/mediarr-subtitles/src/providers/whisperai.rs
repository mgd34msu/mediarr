//! Whisper: subtitles made from the audio by a Whisper ASR web service of the user's own
//! (ahmetoner/whisper-asr-webservice). The audio is decoded with ffmpeg and sent to it; it
//! transcribes, or translates into English.

use std::time::Duration;

use mediarr_fs::Program;
use serde_json::{Value, json};

use super::util::jstr;
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct WhisperAi;

/// The languages Whisper knows: two-letter code, three-letter code, name.
const LANGUAGES: &[(&str, &str, &str)] = &[
    ("en", "eng", "English"),
    ("zh", "zho", "Chinese"),
    ("de", "deu", "German"),
    ("es", "spa", "Spanish"),
    ("ru", "rus", "Russian"),
    ("ko", "kor", "Korean"),
    ("fr", "fra", "French"),
    ("ja", "jpn", "Japanese"),
    ("pt", "por", "Portuguese"),
    ("tr", "tur", "Turkish"),
    ("pl", "pol", "Polish"),
    ("ca", "cat", "Catalan"),
    ("nl", "nld", "Dutch"),
    ("ar", "ara", "Arabic"),
    ("sv", "swe", "Swedish"),
    ("it", "ita", "Italian"),
    ("id", "ind", "Indonesian"),
    ("hi", "hin", "Hindi"),
    ("fi", "fin", "Finnish"),
    ("vi", "vie", "Vietnamese"),
    ("he", "heb", "Hebrew"),
    ("uk", "ukr", "Ukrainian"),
    ("el", "ell", "Greek"),
    ("ms", "msa", "Malay"),
    ("cs", "ces", "Czech"),
    ("ro", "ron", "Romanian"),
    ("da", "dan", "Danish"),
    ("hu", "hun", "Hungarian"),
    ("ta", "tam", "Tamil"),
    ("no", "nor", "Norwegian"),
    ("th", "tha", "Thai"),
    ("ur", "urd", "Urdu"),
    ("hr", "hrv", "Croatian"),
    ("bg", "bul", "Bulgarian"),
    ("lt", "lit", "Lithuanian"),
    ("la", "lat", "Latin"),
    ("mi", "mri", "Maori"),
    ("ml", "mal", "Malayalam"),
    ("cy", "cym", "Welsh"),
    ("sk", "slk", "Slovak"),
    ("te", "tel", "Telugu"),
    ("fa", "fas", "Persian"),
    ("lv", "lav", "Latvian"),
    ("bn", "ben", "Bengali"),
    ("sr", "srp", "Serbian"),
    ("az", "aze", "Azerbaijani"),
    ("sl", "slv", "Slovenian"),
    ("kn", "kan", "Kannada"),
    ("et", "est", "Estonian"),
    ("mk", "mkd", "Macedonian"),
    ("br", "bre", "Breton"),
    ("eu", "eus", "Basque"),
    ("is", "isl", "Icelandic"),
    ("hy", "hye", "Armenian"),
    ("ne", "nep", "Nepali"),
    ("mn", "mon", "Mongolian"),
    ("bs", "bos", "Bosnian"),
    ("kk", "kaz", "Kazakh"),
    ("sq", "sqi", "Albanian"),
    ("sw", "swa", "Swahili"),
    ("gl", "glg", "Galician"),
    ("mr", "mar", "Marathi"),
    ("pa", "pan", "Punjabi"),
    ("si", "sin", "Sinhala"),
    ("km", "khm", "Khmer"),
    ("sn", "sna", "Shona"),
    ("yo", "yor", "Yoruba"),
    ("so", "som", "Somali"),
    ("af", "afr", "Afrikaans"),
    ("oc", "oci", "Occitan"),
    ("ka", "kat", "Georgian"),
    ("be", "bel", "Belarusian"),
    ("tg", "tgk", "Tajik"),
    ("sd", "snd", "Sindhi"),
    ("gu", "guj", "Gujarati"),
    ("am", "amh", "Amharic"),
    ("yi", "yid", "Yiddish"),
    ("lo", "lao", "Lao"),
    ("uz", "uzb", "Uzbek"),
    ("fo", "fao", "Faroese"),
    ("ht", "hat", "Haitian Creole"),
    ("ps", "pus", "Pashto"),
    ("tk", "tuk", "Turkmen"),
    ("nn", "nno", "Nynorsk"),
    ("mt", "mlt", "Maltese"),
    ("sa", "san", "Sanskrit"),
    ("lb", "ltz", "Luxembourgish"),
    ("my", "mya", "Myanmar"),
    ("bo", "bod", "Tibetan"),
    ("tl", "tgl", "Tagalog"),
    ("mg", "mlg", "Malagasy"),
    ("as", "asm", "Assamese"),
    ("tt", "tat", "Tatar"),
    ("haw", "haw", "Hawaiian"),
    ("ln", "lin", "Lingala"),
    ("ha", "hau", "Hausa"),
    ("ba", "bak", "Bashkir"),
    ("jw", "jav", "Javanese"),
    ("su", "sun", "Sundanese"),
    ("gsw", "gsw", "Swiss German"),
];

fn name_of(code3: &str) -> &'static str {
    LANGUAGES.iter().find(|l| l.1 == code3).map(|l| l.2).unwrap_or("Unknown")
}

/// Whisper's code of a language, with Swiss German taken as German.
fn mapped(language: &Language) -> &'static str {
    if language.code3 == "gsw" { "deu" } else { language.code3 }
}

fn language_of(code: &str, name: &str) -> Option<Language> {
    if code == "und" {
        return None;
    }
    let code = match code {
        "jw" => "jv",
        "gsw" => "de",
        other => other,
    };
    Language::from_code2(code).or_else(|| Language::from_name(name))
}

/// A multipart form with the audio as its one file.
fn multipart(audio: &[u8]) -> (String, Vec<u8>) {
    let mut seed = [0u8; 12];
    let _ = getrandom::fill(&mut seed);
    let boundary = format!("----mediarr{}", hex::encode(seed));
    let mut body = Vec::with_capacity(audio.len() + 256);
    body.extend_from_slice(format!("--{boundary}\r\nContent-Disposition: form-data; name=\"audio_file\"; filename=\"audio_file\"\r\nContent-Type: application/octet-stream\r\n\r\n").as_bytes());
    body.extend_from_slice(audio);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    (format!("multipart/form-data; boundary={boundary}"), body)
}

impl WhisperAi {
    fn endpoint(&self, cx: &Cx) -> PResult<String> {
        let endpoint = cx.text("endpoint");
        if endpoint.is_empty() {
            return Err(cx.config_error("the Whisper web service endpoint must be given"));
        }
        Ok(endpoint.trim_end_matches('/').to_string())
    }

    fn timeouts(&self, cx: &Cx) -> Duration {
        Duration::from_secs(
            cx.number("timeout", 3600.0).max(1.0) as u64 + cx.number("response", 5.0).max(1.0) as u64,
        )
    }

    /// How late the audio track starts (milliseconds), from its first packet.
    async fn audio_delay(&self, cx: &Cx, video: &Video, language: Option<&str>) -> i64 {
        let Some(ffprobe) = &cx.tools.ffprobe else { return 0 };
        let program = Program::new()
            .args([
                "-v",
                "error",
                "-select_streams",
                "a",
                "-read_intervals",
                "%+30",
                "-show_entries",
                "format=start_time:stream=index:stream_tags=language:packet=stream_index,pts_time",
                "-of",
                "json",
            ])
            .arg(video.path.as_os_str())
            .timeout(Duration::from_secs(120));
        let Ok(output) = cx.fs.run_reader(ffprobe, program).await else { return 0 };
        if !output.success() {
            return 0;
        }
        let Ok(data) = serde_json::from_slice::<Value>(&output.stdout) else { return 0 };
        let start: f64 = data["format"]["start_time"].as_str().and_then(|s| s.parse().ok()).unwrap_or(0.0);
        let streams = data["streams"].as_array().cloned().unwrap_or_default();
        let Some(first) = streams.first() else { return 0 };
        let mut target = first["index"].as_i64();
        if let Some(lang) = language {
            let short: String = lang.chars().take(2).collect::<String>().to_lowercase();
            if let Some(s) = streams
                .iter()
                .find(|s| s["tags"]["language"].as_str().unwrap_or("und").to_lowercase().contains(&short))
            {
                target = s["index"].as_i64();
            }
        }
        for packet in data["packets"].as_array().map(Vec::as_slice).unwrap_or_default() {
            if packet["stream_index"].as_i64() == target {
                let Some(pts) = packet["pts_time"].as_str().and_then(|p| p.parse::<f64>().ok()) else {
                    return 0;
                };
                let delay = ((pts - start) * 1000.0) as i64;
                return if delay.abs() > 30_000 { 0 } else { delay };
            }
        }
        0
    }

    /// The audio as 16 kHz mono PCM, its start lined up with the video.
    async fn encode_audio(&self, cx: &Cx, video: &Video, language: Option<&str>) -> PResult<Vec<u8>> {
        let ffmpeg =
            cx.tools.ffmpeg.clone().ok_or_else(|| cx.config_error("ffmpeg is needed and was not found"))?;
        let delay = self.audio_delay(cx, video, language).await;
        let mut filter = "aresample=async=1".to_string();
        if delay > 20 {
            filter = format!("adelay={delay}|{delay},{filter}");
        } else if delay < -20 {
            filter = format!("atrim=start={},asetpts=PTS-STARTPTS,{filter}", delay.abs() as f64 / 1000.0);
        }
        let mut map = "0:a:0".to_string();
        if let (Some(lang), Some(ffprobe)) = (language, &cx.tools.ffprobe) {
            let code = Language::from_code3(lang).map(|l| l.code3b).unwrap_or(lang);
            let program = Program::new()
                .args(["-v", "error", "-print_format", "json", "-show_streams"])
                .arg(video.path.as_os_str())
                .timeout(Duration::from_secs(120));
            if let Ok(output) = cx.fs.run_reader(ffprobe, program).await
                && let Ok(data) = serde_json::from_slice::<Value>(&output.stdout)
                && let Some(stream) = data["streams"].as_array().and_then(|s| {
                    s.iter()
                        .find(|s| s["codec_type"] == "audio" && s["tags"]["language"].as_str() == Some(code))
                })
                && let Some(index) = stream["index"].as_i64()
            {
                map = format!("0:{index}");
            }
        }
        let program = Program::new()
            .args(["-nostdin", "-threads", "0", "-i"])
            .arg(video.path.as_os_str())
            .args([
                "-f",
                "s16le",
                "-acodec",
                "pcm_s16le",
                "-ac",
                "1",
                "-ar",
                "16000",
                "-af",
                &filter,
                "-map",
                &map,
                "-",
            ])
            .timeout(Duration::from_secs(3600));
        // What fails here concerns this one file, so the provider is not paused for the others.
        let output = cx.fs.run_program(&ffmpeg, program).await.map_err(|e| {
            cx.err(ProviderErrorKind::SubtitleUnavailable, format!("ffmpeg did not run: {e}"))
        })?;
        if !output.success() || output.stdout.is_empty() {
            return Err(cx.err(
                ProviderErrorKind::SubtitleUnavailable,
                format!("ffmpeg could not decode the audio: {}", output.stderr_text().trim()),
            ));
        }
        Ok(output.stdout)
    }

    async fn post_audio(
        &self,
        cx: &Cx,
        path: &str,
        params: &[(&str, String)],
        audio: &[u8],
        video: &Video,
    ) -> PResult<mediarr_http::Response> {
        let mut query = params.to_vec();
        query.push(("encode", "false".into()));
        if cx.flag("pass_video_name") {
            query.push(("video_file", video.path.to_string_lossy().into_owned()));
        }
        let (content_type, body) = multipart(audio);
        let req = cx
            .post(&format!("{}{path}", self.endpoint(cx)?))?
            .query(&query)
            .body(&content_type, body)
            .timeout(self.timeouts(cx));
        cx.send(req).await
    }

    async fn detect(&self, cx: &Cx, video: &Video) -> PResult<Option<Language>> {
        let key = format!("detected:{}", video.path.display());
        if let Some(code) = cx.recall(&key).await {
            return Ok(Language::from_code2(&code));
        }
        let audio = self.encode_audio(cx, video, None).await?;
        let response = self.post_audio(cx, "/detect-language", &[], &audio, video).await?;
        let results: Value = serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .unwrap_or(Value::Null);
        let code = jstr(&results, "language_code");
        if code.is_empty() || code == "und" {
            return Ok(None);
        }
        let language = language_of(&code, &jstr(&results, "detected_language"));
        if let Some(l) = language {
            cx.remember(&key, l.code2).await;
        }
        Ok(language)
    }
}

#[async_trait::async_trait]
impl Provider for WhisperAi {
    fn info(&self) -> ProviderInfo {
        let codes: Vec<&'static str> =
            LANGUAGES.iter().filter_map(|(c, _, n)| language_of(c, n)).map(|l| l.code2).collect();
        ProviderInfo::new("whisperai", "Whisper", "")
            .describe("AI Generated Subtitles powered by Whisper")
            .languages(&codes)
            .kinds(BOTH)
            .fields(vec![
                F::text("endpoint", "Whisper ASR Docker Endpoint")
                    .with_default(json!("http://127.0.0.1:9000")),
                F::number("response", "Connection/response timeout in seconds", 5),
                F::number("timeout", "Transcription/translation timeout in seconds", 3600),
                F::select(
                    "loglevel",
                    "Logging level",
                    &[
                        ("DEBUG", "DEBUG"),
                        ("INFO", "INFO"),
                        ("WARNING", "WARNING"),
                        ("ERROR", "ERROR"),
                        ("CRITICAL", "CRITICAL"),
                    ],
                    "INFO",
                ),
                F::switch("pass_video_name", "Pass video filename to Whisper (for logging)", false),
            ])
            .required(&["endpoint"])
            .read_posts(&["/detect-language$", "/asr$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        self.endpoint(cx)?;
        let mut out = Vec::new();
        // A transcription holds all the speech: it is neither the forced nor the
        // hearing-impaired subtitle of a language.
        for lang in languages.iter().filter(|l| !l.forced && !l.hi) {
            let wanted = mapped(&lang.language);
            if !LANGUAGES.iter().any(|l| l.1 == wanted || l.1 == lang.language.code3) {
                continue;
            }
            let mut task = "transcribe";
            let mut force_stream: Option<String> = None;
            let audio: Option<String>;
            if video.audio_languages.is_empty() {
                let Some(detected) = self.detect(cx, video).await? else { continue };
                let code = mapped(&detected).to_string();
                if code != wanted {
                    task = "translate";
                }
                audio = Some(code);
            } else {
                let codes: Vec<&str> = video.audio_languages.iter().map(mapped).collect();
                if let Some(code) = codes.iter().find(|c| **c == wanted) {
                    audio = Some(code.to_string());
                    if codes.len() > 1 {
                        force_stream = Some(code.to_string());
                    }
                } else {
                    task = "translate";
                    audio = codes.first().map(|c| c.to_string());
                }
            }
            let Some(audio) = audio else { continue };
            if task == "translate" && wanted != "eng" {
                continue;
            }
            let release = format!("{task} {} audio -> {} SRT", name_of(&audio), name_of(wanted));
            let matches: &[&str] =
                if video.is_episode() { &["series", "season", "episode"] } else { &["title", "year"] };
            let mut found = Found::new("whisperai", format!("{}_{task}_{}", video.file_name(), lang.language.code2), SubLang::plain(lang.language))
                .release(release)
                .matched(matches)
                .data(json!({ "task": task, "audio": audio, "stream": force_stream, "path": video.path, "kind": if video.is_episode() { "episode" } else { "movie" } }));
            found.own_matches = true;
            found.machine = true;
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let path = std::path::PathBuf::from(found.data_str("path"));
        let video = Video { path, ..Video::default() };
        let stream = found.data.get("stream").and_then(|s| s.as_str()).map(str::to_string);
        let audio = self.encode_audio(cx, &video, stream.as_deref()).await?;
        let mut task = found.data_str("task");
        let audio_language = found.data_str("audio");
        let input = LANGUAGES.iter().find(|l| l.1 == audio_language).map(|l| l.0.to_string());
        let input = match input {
            Some(i) => i,
            None if task == "translate" => {
                task = "transcribe".into();
                "en".into()
            }
            None => {
                return Err(cx.err(
                    ProviderErrorKind::Other,
                    format!("Whisper does not know the audio language {audio_language}"),
                ));
            }
        };
        let response = self
            .post_audio(
                cx,
                "/asr",
                &[("task", task), ("language", input), ("output", "srt".into())],
                &audio,
                &video,
            )
            .await?;
        Ok(response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec())
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        let response = cx
            .send_any(
                cx.get(&self.endpoint(cx)?)?
                    .timeout(Duration::from_secs(cx.number("response", 5.0).max(1.0) as u64)),
            )
            .await?;
        Ok(format!("The Whisper web service answered {}", response.status()))
    }
}
