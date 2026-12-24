//! Translating subtitles with the service the settings name: Google Translate, Gemini, an
//! OpenAI-compatible chat model, or a Lingarr server.

use std::time::Duration;

use mediarr_http::{HttpClient, Request};
use serde_json::{Value, json};

use crate::format::SubDoc;
use crate::language::Language;
use crate::settings::{SubtitleSecrets, TranslationSettings, TranslatorKind};

/// What a translation is for, so that services that keep a record can name it.
#[derive(Debug, Clone)]
pub struct Context {
    pub title: String,
    pub movie: bool,
    pub media_file_id: i64,
    pub source_path: String,
    pub target_path: String,
}

/// The code a service knows a language by.
fn google_code(language: &Language) -> String {
    match language.code2 {
        "he" => "iw".into(),
        "zh" => "zh-CN".into(),
        "zt" => "zh-TW".into(),
        "pb" => "pt".into(),
        "ea" => "es".into(),
        other => other.into(),
    }
}

fn lingarr_code(language: &Language) -> String {
    match language.code2 {
        "zh" => "zh-CN".into(),
        "zt" => "zh-TW".into(),
        "pb" => "pt-BR".into(),
        "ea" => "es-MX".into(),
        other => other.into(),
    }
}

/// Translates every line of the document from `from` to `to`, in place. Returns the name of
/// the service, for the history.
pub async fn translate(
    http: &HttpClient,
    settings: &TranslationSettings,
    secrets: &SubtitleSecrets,
    doc: &mut SubDoc,
    from: &Language,
    to: &Language,
    context: &Context,
) -> Result<&'static str, String> {
    translate_with(http, settings, secrets, doc, from, to, context, true).await
}

/// [`translate`], which waits for a service that does not answer and tries again when
/// `patient`.
#[allow(clippy::too_many_arguments)]
async fn translate_with(
    http: &HttpClient,
    settings: &TranslationSettings,
    secrets: &SubtitleSecrets,
    doc: &mut SubDoc,
    from: &Language,
    to: &Language,
    context: &Context,
    patient: bool,
) -> Result<&'static str, String> {
    let lines: Vec<String> = doc.events.iter().map(|e| e.plain_text()).collect();
    if lines.iter().all(|l| l.trim().is_empty()) {
        return Err("the subtitle has no text to translate".into());
    }
    let (translated, name) = match settings.translator {
        TranslatorKind::GoogleTranslate => {
            let tries = if patient { 6 } else { 1 };
            (google(http, &lines, to, tries).await?, "Google Translate")
        }
        TranslatorKind::Gemini => (gemini(http, settings, secrets, &lines, to).await?, "Gemini"),
        TranslatorKind::OpenaiCompatible => {
            (openai(http, settings, secrets, &lines, from, to).await?, "an OpenAI-compatible model")
        }
        TranslatorKind::Lingarr => {
            let tries = if patient { 3 } else { 1 };
            (lingarr(http, settings, secrets, &lines, from, to, context, tries).await?, "Lingarr")
        }
    };
    // A file with lines left in the old language would count as translated and end the search
    // for that language.
    let spoken = lines.iter().zip(&translated).filter(|(line, _)| !line.trim().is_empty());
    let left = spoken.clone().filter(|(_, text)| text.as_ref().is_none_or(|t| t.trim().is_empty())).count();
    if left > 0 {
        return Err(format!("{name} left {left} of {} lines without a translation", spoken.count()));
    }
    for (event, text) in doc.events.iter_mut().zip(translated) {
        if let Some(text) = text.filter(|t| !t.trim().is_empty()) {
            event.text = text.replace("\r\n", "\n");
        }
    }
    if settings.translator_info
        && let Some(first) = doc.events.first().cloned()
    {
        let mut info = first;
        info.start = 0;
        info.end = first_start(doc).clamp(1, 3000);
        info.text = format!("# Subtitles translated with {name} #");
        doc.events.insert(0, info);
    }
    Ok(name)
}

fn first_start(doc: &SubDoc) -> i64 {
    doc.events.iter().map(|e| e.start).min().unwrap_or(0)
}

/// Google Translate's mobile page, one line at a time (deep-translator's way), ten at once.
async fn google(
    http: &HttpClient,
    lines: &[String],
    to: &Language,
    tries: u32,
) -> Result<Vec<Option<String>>, String> {
    let target = google_code(to);
    let mut out: Vec<Option<String>> = vec![None; lines.len()];
    let selector = scraper::Selector::parse("div.result-container").map_err(|e| e.to_string())?;
    for chunk in (0..lines.len()).collect::<Vec<_>>().chunks(10) {
        let requests = chunk.iter().map(|&i| {
            let text = lines[i].clone();
            let target = target.clone();
            let selector = selector.clone();
            async move {
                if text.trim().is_empty() {
                    return Ok((i, None));
                }
                // Music notes, dots and numbers stay as they are; for some of them the page
                // gives no result.
                if !text.chars().any(char::is_alphabetic) {
                    return Ok((i, Some(text)));
                }
                let mut failure = "Google Translate kept refusing; try again later";
                for attempt in 0..tries {
                    if attempt > 0 {
                        tokio::time::sleep(Duration::from_secs(1 << (attempt - 1))).await;
                    }
                    let request = Request::get("https://translate.google.com/m")
                        .map_err(|e| e.to_string())?
                        .query(&[("tl", target.as_str()), ("sl", "auto"), ("q", text.as_str())])
                        .timeout(Duration::from_secs(30));
                    match http.execute(request).await {
                        Ok(response) if response.status().as_u16() == 429 => {}
                        Ok(response) if response.status().is_success() => {
                            let page = response.text().await.map_err(|e| e.to_string())?;
                            let doc = scraper::Html::parse_document(&page);
                            let found = doc.select(&selector).next().map(|e| e.text().collect::<String>());
                            if let Some(t) = found.filter(|t| !t.trim().is_empty()) {
                                return Ok((i, Some(t)));
                            }
                            failure = "Google Translate returned no translation";
                        }
                        Ok(response) => {
                            return Err(format!("Google Translate answered {}", response.status()));
                        }
                        Err(error) if error.is_refused() => return Err(error.to_string()),
                        Err(_) => failure = "Google Translate could not be reached",
                    }
                }
                Err(failure.to_string())
            }
        });
        for result in futures_util::future::join_all(requests).await {
            let (i, text) = result?;
            out[i] = text;
        }
    }
    Ok(out)
}

/// The batches a model is still to translate. Models merge, drop and renumber lines of long
/// batches: an answer that does not hold its whole batch is asked for once more, then the
/// batch is halved.
struct Batches<'a> {
    /// The next one last.
    todo: Vec<&'a [usize]>,
    asked_again: bool,
}

impl<'a> Batches<'a> {
    fn new(lines: &'a [usize], size: u32) -> Self {
        Self { todo: lines.chunks(size.max(1) as usize).rev().collect(), asked_again: false }
    }

    fn next(&self) -> Option<&'a [usize]> {
        self.todo.last().copied()
    }

    fn done(&mut self) {
        self.todo.pop();
        self.asked_again = false;
    }

    /// The answer for the next batch could not be used; `why` is the failure when a single
    /// line still has none.
    fn refused(&mut self, why: String) -> Result<(), String> {
        if !self.asked_again {
            self.asked_again = true;
            return Ok(());
        }
        self.asked_again = false;
        let Some(batch) = self.todo.pop() else { return Ok(()) };
        if batch.len() < 2 {
            return Err(why);
        }
        let (first, second) = batch.split_at(batch.len() / 2);
        self.todo.extend([second, first]);
        Ok(())
    }
}

/// The translations in a model's answer for the lines numbered `ids`, in their order: every
/// line once, none empty. Numbers written as text count.
fn answered(items: &[Value], ids: &[usize], id_key: &str, text_key: &str) -> Result<Vec<String>, String> {
    let mut out: Vec<Option<String>> = vec![None; ids.len()];
    for item in items {
        let id = item[id_key].as_u64().or_else(|| item[id_key].as_str()?.trim().parse().ok());
        let Some(slot) = id.and_then(|id| ids.iter().position(|i| *i as u64 == id)) else {
            return Err("the answer holds a line that was not asked for".into());
        };
        let Some(text) = item[text_key].as_str().filter(|t| !t.trim().is_empty()) else {
            return Err("the answer holds a line without text".into());
        };
        if out[slot].replace(text.to_string()).is_some() {
            return Err("the answer holds a line twice".into());
        }
    }
    out.into_iter().collect::<Option<Vec<_>>>().ok_or_else(|| "the answer leaves lines out".into())
}

fn gemini_instruction(language: &str) -> String {
    format!(
        "You are an assistant that translates subtitles to {language}.\nYou will receive the following JSON type:\n\n\
         class SubtitleObject(typing.TypedDict):\n    index: str\n    content: str\n\nRequest: list[SubtitleObject]\n\n\
         The 'index' key is the index of the subtitle dialog.\nThe 'content' key is the dialog to be translated.\n\n\
         The indices must remain the same in the response as in the request.\nDialogs must be translated as they are without any changes.\n\
         If a line has a comma or multiple sentences, try to keep one line to about 40-50 characters.\n"
    )
}

/// The JSON array in a model's answer, without code fences around it.
fn json_array(text: &str) -> Result<Vec<Value>, String> {
    let start = text.find('[').ok_or("the answer has no JSON array")?;
    let end = text.rfind(']').ok_or("the answer has no JSON array")?;
    // The last bracket can stand before the first one.
    let array = text.get(start..=end).ok_or("the answer has no JSON array")?;
    serde_json::from_str(array).map_err(|e| format!("the answer is not valid JSON: {e}"))
}

async fn gemini(
    http: &HttpClient,
    settings: &TranslationSettings,
    secrets: &SubtitleSecrets,
    lines: &[String],
    to: &Language,
) -> Result<Vec<Option<String>>, String> {
    let keys: Vec<&String> = secrets.gemini_keys.iter().filter(|k| !k.trim().is_empty()).collect();
    if keys.is_empty() {
        return Err("no Gemini API key is set".into());
    }
    let mut out: Vec<Option<String>> = vec![None; lines.len()];
    let mut key = 0usize;
    let mut limited = 0;
    let indices: Vec<usize> = (0..lines.len()).filter(|i| !lines[*i].trim().is_empty()).collect();
    let mut batches = Batches::new(&indices, settings.gemini_batch_size);
    while let Some(chunk) = batches.next() {
        let items: Vec<Value> =
            chunk.iter().map(|&i| json!({"index": i.to_string(), "content": lines[i]})).collect();
        let payload = json!({
            "system_instruction": {"parts": [{"text": gemini_instruction(to.name)}]},
            "contents": [{"role": "user", "parts": [{"text": serde_json::to_string(&items).unwrap_or_default()}]}],
        });
        // The key goes in a header: a failed request is reported with its whole address.
        let url = format!(
            "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
            settings.gemini_model.trim()
        );
        let request = Request::post(&url)
            .and_then(|r| r.header("x-goog-api-key", keys[key % keys.len()].trim()))
            .and_then(|r| r.json(&payload))
            .map_err(|e| e.to_string())?
            .timeout(Duration::from_secs(300));
        let response = http.execute(request).await.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let body: Value = response.json().await.unwrap_or(Value::Null);
        if status == 429 && limited < keys.len() * 2 {
            limited += 1;
            key += 1;
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        }
        if status != 200 {
            return Err(format!(
                "Gemini answered {status}: {}",
                body["error"]["message"].as_str().unwrap_or_default()
            ));
        }
        limited = 0;
        let text: String = body["candidates"][0]["content"]["parts"]
            .as_array()
            .map(|parts| parts.iter().filter_map(|p| p["text"].as_str()).collect())
            .unwrap_or_default();
        match json_array(&text).and_then(|items| answered(&items, chunk, "index", "content")) {
            Ok(texts) => {
                for (&i, text) in chunk.iter().zip(texts) {
                    out[i] = Some(text);
                }
                batches.done();
            }
            Err(why) => batches.refused(why)?,
        }
    }
    Ok(out)
}

fn chat_url(base: &str) -> String {
    let base = base.trim().trim_end_matches('/');
    if base.ends_with("/chat/completions") {
        return base.to_string();
    }
    // An address with a path names its own version (`/v1beta/openai`, `/api/v3`).
    if mediarr_http::Url::parse(base).is_ok_and(|url| url.path() == "/") {
        format!("{base}/v1/chat/completions")
    } else {
        format!("{base}/chat/completions")
    }
}

async fn openai(
    http: &HttpClient,
    settings: &TranslationSettings,
    secrets: &SubtitleSecrets,
    lines: &[String],
    from: &Language,
    to: &Language,
) -> Result<Vec<Option<String>>, String> {
    if settings.openai_base_url.trim().is_empty() || settings.openai_model.trim().is_empty() {
        return Err("the OpenAI-compatible translator needs a base address and a model".into());
    }
    let url = chat_url(&settings.openai_base_url);
    let mut out: Vec<Option<String>> = vec![None; lines.len()];
    let indices: Vec<usize> = (0..lines.len()).filter(|i| !lines[*i].trim().is_empty()).collect();
    let mut template_kwargs = true;
    let mut batches = Batches::new(&indices, settings.openai_batch_size);
    while let Some(chunk) = batches.next() {
        let count = chunk.len();
        let label = if count == 1 { "cue" } else { "cues" };
        let system = format!(
            "Translate each subtitle cue from {} to {} independently. The input contains exactly {count} {label}, each with a numeric ID. \
             Return only a JSON array of objects with exactly these fields: \"id\" (the unchanged input ID) and \"text\" (the translation). \
             Return every input ID exactly once; do not combine, split, omit, duplicate, or reorder cues. \
             Preserve meaning, names, and line breaks within each cue. Return no commentary.",
            from.name, to.name
        );
        let cues: Vec<Value> =
            chunk.iter().enumerate().map(|(n, &i)| json!({"id": n + 1, "text": lines[i]})).collect();
        let mut payload = json!({
            "model": settings.openai_model.trim(),
            "messages": [
                {"role": "system", "content": system},
                {"role": "user", "content": serde_json::to_string(&cues).unwrap_or_default()},
            ],
            "temperature": 0.1,
            "max_tokens": (count * 128).max(512),
        });
        if template_kwargs {
            payload["chat_template_kwargs"] = json!({"enable_thinking": false});
        }
        let mut request = Request::post(&url)
            .and_then(|r| r.json(&payload))
            .map_err(|e| e.to_string())?
            .timeout(Duration::from_secs(settings.openai_timeout.max(10)));
        let key = secrets.openai_api_key.trim();
        if !key.is_empty() {
            request = request.header("Authorization", &format!("Bearer {key}")).map_err(|e| e.to_string())?;
        }
        let response = http.execute(request).await.map_err(|e| e.to_string())?;
        let status = response.status().as_u16();
        let text = response.text().await.map_err(|e| e.to_string())?;
        if status == 400 && template_kwargs && text.contains("chat_template_kwargs") {
            template_kwargs = false;
            continue;
        }
        if !(200..300).contains(&status) {
            return Err(format!(
                "the translator answered {status}: {}",
                text.chars().take(200).collect::<String>()
            ));
        }
        let body: Value = serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let choice = &body["choices"][0];
        let content = choice["message"]["content"].as_str().unwrap_or_default();
        let complete = choice["finish_reason"].as_str() == Some("stop") && !content.is_empty();
        let parsed = if complete {
            json_array(content)
        } else {
            Err("the translator returned an incomplete answer".into())
        };
        let ids: Vec<usize> = (1..=count).collect();
        match parsed.and_then(|items| answered(&items, &ids, "id", "text")) {
            Ok(texts) => {
                for (&i, text) in chunk.iter().zip(texts) {
                    out[i] = Some(text);
                }
                batches.done();
            }
            Err(why) => batches.refused(why)?,
        }
    }
    Ok(out)
}

#[allow(clippy::too_many_arguments)]
async fn lingarr(
    http: &HttpClient,
    settings: &TranslationSettings,
    secrets: &SubtitleSecrets,
    lines: &[String],
    from: &Language,
    to: &Language,
    context: &Context,
    tries: u32,
) -> Result<Vec<Option<String>>, String> {
    let base = settings.lingarr_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("no Lingarr address is set".into());
    }
    let payload_lines: Vec<Value> = lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.trim().is_empty())
        .map(|(i, l)| json!({"position": i, "line": l}))
        .collect();
    let file = context.source_path.rsplit('/').next().unwrap_or("subtitle.srt");
    let payload = json!({
        "arrMediaId": context.media_file_id,
        "title": if context.title.trim().is_empty() { file.to_string() } else { format!("{} · {file}", context.title) },
        "sourceLanguage": lingarr_code(from),
        "targetLanguage": lingarr_code(to),
        "mediaType": if context.movie { "Movie" } else { "Episode" },
        "lines": payload_lines,
        "sourceSubtitlePath": context.source_path,
        "translatedSubtitlePath": context.target_path,
    });
    let mut last = String::new();
    for attempt in 0..tries {
        if attempt > 0 {
            tokio::time::sleep(Duration::from_secs(1 << (attempt - 1))).await;
        }
        let mut request = Request::post(&format!("{base}/api/translate/content"))
            .and_then(|r| r.json(&payload))
            .map_err(|e| e.to_string())?
            .timeout(Duration::from_secs(settings.lingarr_timeout.max(10)));
        if !secrets.lingarr_token.trim().is_empty() {
            request = request.header("X-Api-Key", secrets.lingarr_token.trim()).map_err(|e| e.to_string())?;
        }
        match http.execute(request).await {
            Ok(response) => match response.status().as_u16() {
                200 => {
                    let body: Value = response.json().await.map_err(|e| e.to_string())?;
                    let items = body.as_array().ok_or("Lingarr answered something that is not a list")?;
                    let mut out: Vec<Option<String>> = vec![None; lines.len()];
                    for item in items {
                        let (Some(position), Some(line)) = (item["position"].as_u64(), item["line"].as_str())
                        else {
                            return Err("Lingarr answered lines without positions".into());
                        };
                        if let Some(slot) = out.get_mut(position as usize) {
                            *slot = Some(line.to_string());
                        }
                    }
                    return Ok(out);
                }
                401 => return Err("Lingarr refused the API key".into()),
                429 => last = "Lingarr has had too many requests".into(),
                code if code >= 500 => return Err(format!("Lingarr failed: {code}")),
                code => return Err(format!("Lingarr answered {code}")),
            },
            Err(error) if error.is_refused() => return Err(error.to_string()),
            Err(error) => last = error.to_string(),
        }
    }
    Err(format!("Lingarr could not translate: {last}"))
}

/// Checks the translation service with one short line.
pub async fn test(
    http: &HttpClient,
    settings: &TranslationSettings,
    secrets: &SubtitleSecrets,
) -> Result<String, String> {
    let mut doc = SubDoc::parse("1\n00:00:01,000 --> 00:00:02,000\nGood morning.\n", None)
        .ok_or("cannot build the test line")?;
    let (Some(en), Some(fr)) = (Language::from_code2("en"), Language::from_code2("fr")) else {
        return Err("languages are missing".into());
    };
    let quiet = TranslationSettings { translator_info: false, ..settings.clone() };
    let context = Context {
        title: "Mediarr test".into(),
        movie: true,
        media_file_id: 0,
        source_path: String::new(),
        target_path: String::new(),
    };
    // Someone is waiting for the answer: one try.
    let name = translate_with(http, &quiet, secrets, &mut doc, &en, &fr, &context, false).await?;
    let line = doc.events.first().map(|e| e.plain_text()).unwrap_or_default();
    Ok(format!("{name} translated \"Good morning.\" to French as \"{}\"", line.trim()))
}
