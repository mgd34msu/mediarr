//! SubDL: subtitles through its API with a key of the user's own; season packs are unpacked
//! by the server where it can, and missing languages can be AI-translated on paid plans.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{asked_as, fix_line_ending, jarr, jbool, jint, jstr, re, release_matches};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::error::{ProviderError, ProviderErrorKind};
use crate::language::{Language, SubLang};
use crate::video::{Guess, Video};
use mediarr_releases::ReleaseKind;

#[derive(Debug)]
pub struct SubDl;

const SERVER: &str = "https://api.subdl.com/api/v1/";
const SUBS_PER_PAGE: i64 = 30;
const PLANS_URL: &str = "https://subdl.com/pro?ref=bazarr";

const CODES: &[&str] = &[
    "ar", "da", "nl", "en", "fa", "fi", "fr", "id", "it", "no", "ro", "es", "sv", "vi", "sq", "az", "be",
    "bn", "bs", "bg", "my", "ca", "zh", "hr", "cs", "eo", "et", "ka", "de", "el", "kl", "he", "hi", "hu",
    "is", "ja", "ko", "ku", "lv", "lt", "mk", "ms", "ml", "pl", "pt", "ru", "sr", "si", "sk", "sl", "tl",
    "ta", "te", "th", "tr", "uk", "ur", "hy", "kk", "ky", "km", "kn", "mn", "eu", "gl", "ga", "jv", "su",
    "pb", "zt",
];

fn to_subdl(code2: &str) -> Option<String> {
    match code2 {
        "pb" => Some("BR_PT".into()),
        "zt" => Some("ZH_BG".into()),
        c if CODES.contains(&c) => Some(c.to_uppercase()),
        _ => None,
    }
}

fn from_subdl(code: &str) -> Option<Language> {
    match code.to_uppercase().as_str() {
        "BR_PT" => Language::from_code2("pb"),
        "ZH_BG" => Language::from_code2("zt"),
        other if CODES.contains(&other.to_lowercase().as_str()) => {
            Language::from_code2(&other.to_lowercase())
        }
        _ => None,
    }
}

/// Server-side switches SubDL sends back with a search.
#[derive(Debug, Clone)]
struct Policy {
    enabled: bool,
    ai_translation: bool,
    max_pages: i64,
    season_fallback: bool,
    title_fallback: bool,
    unpack: bool,
}

impl Default for Policy {
    fn default() -> Self {
        Self {
            enabled: true,
            ai_translation: true,
            max_pages: 2,
            season_fallback: true,
            title_fallback: true,
            unpack: true,
        }
    }
}

impl Policy {
    fn apply(&mut self, payload: &Value) {
        let Some(p) = payload.get("bazarr_policy").filter(|p| p.is_object()) else { return };
        let flag = |k: &str, v: &mut bool| {
            if let Some(b) = p.get(k).and_then(|b| b.as_bool()) {
                *v = b;
            }
        };
        flag("enabled", &mut self.enabled);
        flag("ai_translation_enabled", &mut self.ai_translation);
        flag("season_fallback_enabled", &mut self.season_fallback);
        flag("title_fallback_enabled", &mut self.title_fallback);
        flag("unpack_enabled", &mut self.unpack);
        if let Some(n) = p.get("max_pages").and_then(|n| n.as_i64()) {
            self.max_pages = n.clamp(1, 2);
        }
    }
}

fn texts(item: &Value) -> Vec<String> {
    let mut out = vec![jstr(item, "comment"), jstr(item, "name")];
    out.extend(jarr(item, "releases").iter().filter_map(|r| r.as_str().map(str::to_string)));
    out
}

fn explicit_non_hi(item: &Value) -> bool {
    let non_hi = fancy_regex::Regex::new(r"(?i)(?<![a-z0-9])(non[\s._-]?(hi|sdh)|(hi|sdh)[\s._-]?remove[d]?|remove[d]?[\s._-]?(hi|sdh))(?![a-z0-9])").ok();
    texts(item).iter().any(|t| non_hi.as_ref().is_some_and(|r| r.is_match(t).unwrap_or(false)))
}

fn is_hearing_impaired(item: &Value) -> bool {
    if explicit_non_hi(item) {
        return false;
    }
    if jbool(item, "hi") {
        return true;
    }
    let hi = fancy_regex::Regex::new(
        r"(?i)(?<![a-z0-9])(hi|sdh|cc)(?![a-z0-9])|_hi_|𝓢𝓓𝓗|hearing[\s._-]?impaired|closed[\s._-]?caption",
    )
    .ok();
    texts(item).iter().any(|t| hi.as_ref().is_some_and(|r| r.is_match(t).unwrap_or(false)))
}

fn is_forced(item: &Value) -> bool {
    let mut all = texts(item);
    all.push(jstr(item, "release_name"));
    let codes: Vec<&str> = Language::all().iter().flat_map(|l| [l.code3, l.code3b]).collect();
    let mut codes = codes;
    codes.sort_by_key(|c| std::cmp::Reverse(c.len()));
    codes.dedup();
    let pattern = format!(
        r"(?i)(?<![a-z0-9])forced(?![a-z0-9])|(?<![a-z])(?:{})[\s._-]?forced(?![a-z0-9])|(?<![a-z0-9])foreign[\s._-]?parts?(?![a-z0-9])",
        codes.join("|")
    );
    let forced = fancy_regex::Regex::new(&pattern).ok();
    all.iter().any(|t| forced.as_ref().is_some_and(|r| r.is_match(t).unwrap_or(false)))
}

fn episode_number(value: Option<&Value>) -> Option<i32> {
    let n = match value? {
        Value::Number(n) => n.as_i64()?,
        Value::String(s) => s.trim().parse().ok()?,
        _ => return None,
    };
    (n > 0).then_some(n as i32)
}

fn single_episode(name: &str) -> Option<i32> {
    let guess = Guess::parse(ReleaseKind::Episode, name);
    (guess.episodes.len() == 1).then(|| guess.episodes[0])
}

fn range_from_releases(releases: &[Value]) -> Option<(i32, i32)> {
    releases.iter().filter_map(|r| r.as_str()).find_map(|name| {
        let guess = Guess::parse(ReleaseKind::Episode, name);
        (guess.episodes.len() >= 2)
            .then(|| (guess.episodes[0], *guess.episodes.last().unwrap_or(&guess.episodes[0])))
    })
}

/// The unpacked file of a pack that is the wanted episode.
fn select_unpack(files: &[Value], wanted: &[i32], prefer_hi: bool) -> Option<Value> {
    let mut ranked = Vec::new();
    for (index, entry) in files.iter().enumerate() {
        let claimed = episode_number(entry.get("episode")).is_some_and(|e| wanted.contains(&e));
        let named = single_episode(&jstr(entry, "name"));
        let rank = match named {
            Some(e) if wanted.contains(&e) => {
                if claimed {
                    0
                } else {
                    1
                }
            }
            None if claimed => 2,
            _ => continue,
        };
        let mismatch = if jbool(entry, "hi") == prefer_hi { 0 } else { 1 };
        ranked.push((rank, mismatch, index, entry.clone()));
    }
    ranked.sort_by_key(|r| (r.0, r.1, r.2));
    ranked.into_iter().next().map(|r| r.3)
}

fn message_of(payload: &Value, default: &str) -> String {
    let m = jstr(payload, "message");
    if m.trim().is_empty() { default.to_string() } else { m.trim().to_string() }
}

fn limit_message(explanation: &str, payload: &Value) -> String {
    let message = message_of(payload, "");
    let explanation = if message.split_whitespace().count() > 2 { message } else { explanation.to_string() };
    let mut parts = vec![explanation.trim_end_matches('.').to_string()];
    let reset = jstr(payload, "resetAt");
    if !reset.is_empty() {
        parts.push(format!("resets at {reset}"));
    }
    let text = parts.join("; ");
    if text.contains("subdl.com/") { text } else { format!("{text}. Limits per plan: {PLANS_URL}") }
}

enum Checked {
    Ok(Vec<u8>),
    /// Turned down (not found, or another 4xx): the message.
    Rejected(String),
}

impl SubDl {
    fn key(&self, cx: &Cx) -> PResult<String> {
        let key = cx.text("api_key");
        if key.is_empty() {
            return Err(cx.config_error("an API key must be given"));
        }
        Ok(key)
    }

    async fn checked(&self, cx: &Cx, build: impl Fn() -> PResult<Req>) -> PResult<Checked> {
        let (mut attempts, mut busy) = (0, 0);
        loop {
            let response = cx
                .send_any(build()?.header("User-Agent", "Sub-Zero/2").timeout(Duration::from_secs(30)))
                .await?;
            let status = response.status().as_u16();
            let retry_after = response
                .headers()
                .get("Retry-After")
                .and_then(|v| v.to_str().ok())
                .and_then(|v| v.parse::<u64>().ok());
            let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
            if status == 200 {
                return Ok(Checked::Ok(bytes));
            }
            let payload: Value =
                serde_json::from_slice(&bytes).ok().filter(|v: &Value| v.is_object()).unwrap_or(json!({}));
            let error = jstr(&payload, "error");
            match status {
                402 => {
                    return Err(cx.err(
                        ProviderErrorKind::Other,
                        message_of(&payload, "an active paid SubDL subscription is required"),
                    ));
                }
                403 => {
                    if error == "download_token_required" {
                        return Err(cx.err(ProviderErrorKind::Authentication, "SubDL did not accept the API key for this download; check the SubDL API key in the provider settings"));
                    }
                    let lower = if error.is_empty() {
                        jstr(&payload, "message").to_lowercase()
                    } else {
                        error.to_lowercase()
                    };
                    if lower.contains("key") || lower.contains("auth") || lower.contains("forbidden") {
                        return Err(cx.err(
                            ProviderErrorKind::Authentication,
                            message_of(&payload, "invalid API key"),
                        ));
                    }
                    return Err(cx.err(
                        ProviderErrorKind::ApiThrottled,
                        format!(
                            "request rejected with 403: {}",
                            message_of(&payload, if lower.is_empty() { "no reason given" } else { &lower })
                        ),
                    ));
                }
                404 => return Ok(Checked::Rejected("Resource not found".into())),
                429 => match error.as_str() {
                    "daily_limit" => {
                        return Err(cx.err(
                            ProviderErrorKind::DownloadLimitExceeded,
                            limit_message("SubDL daily request limit reached for this API key", &payload),
                        ));
                    }
                    "api_download_limit_exceeded" => {
                        return Err(cx.err(
                            ProviderErrorKind::DownloadLimitExceeded,
                            limit_message("SubDL daily download limit reached for this API key", &payload),
                        ));
                    }
                    "download_limit_exceeded" => {
                        return Err(cx.err(
                            ProviderErrorKind::DownloadLimitExceeded,
                            "SubDL daily limit for downloads without a usable API key reached",
                        ));
                    }
                    "rate_limit" if attempts < 6 => {
                        attempts += 1;
                        tokio::time::sleep(Duration::from_secs(retry_after.unwrap_or(15).min(60))).await;
                    }
                    "rate_limit" => {
                        return Err(cx.err(
                            ProviderErrorKind::ApiThrottled,
                            message_of(&payload, "API request limit hit"),
                        ));
                    }
                    "service_busy" if busy < 5 && attempts < 6 => {
                        attempts += 1;
                        busy += 1;
                        tokio::time::sleep(Duration::from_secs(retry_after.unwrap_or(5).min(60))).await;
                    }
                    "service_busy" => {
                        return Err(
                            cx.err(ProviderErrorKind::Other, message_of(&payload, "API service is busy"))
                        );
                    }
                    _ => {
                        return Err(cx.err(
                            ProviderErrorKind::ApiThrottled,
                            format!("rate limited without a usable error field: {payload}"),
                        ));
                    }
                },
                400..=499 => {
                    let mut m = jstr(&payload, "message");
                    if m.is_empty() {
                        m = if error.is_empty() { format!("HTTP {status}") } else { error };
                    }
                    return Ok(Checked::Rejected(format!("request rejected ({status}): {m}")));
                }
                _ => {
                    return Err(cx.err(
                        ProviderErrorKind::ServiceUnavailable,
                        format!("subdl returned HTTP {status}"),
                    ));
                }
            }
        }
    }

    async fn search_once(
        &self,
        cx: &Cx,
        params: &[(String, String)],
        paginate: bool,
        policy: &mut Policy,
    ) -> PResult<(Vec<Value>, Value)> {
        let key = self.key(cx)?;
        let mut items = Vec::new();
        let mut first = json!({});
        let mut page = 1;
        while page <= if paginate { policy.max_pages } else { 1 } {
            let mut query: Vec<(String, String)> =
                params.iter().filter(|(k, _)| policy.unpack || k != "unpack").cloned().collect();
            query.push(("api_key".into(), key.clone()));
            query.push(("subs_per_page".into(), SUBS_PER_PAGE.to_string()));
            if page > 1 {
                query.push(("page".into(), page.to_string()));
            }
            let answer = match self
                .checked(cx, || Ok(cx.get(&format!("{SERVER}subtitles"))?.query(&query)))
                .await
            {
                Ok(a) => a,
                Err(e) if matches!(e.kind, ProviderErrorKind::Connection | ProviderErrorKind::Timeout) => {
                    break;
                }
                Err(e) => return Err(e),
            };
            let payload = match answer {
                Checked::Ok(bytes) => serde_json::from_slice::<Value>(&bytes)
                    .ok()
                    .filter(|v| v.is_object())
                    .unwrap_or(json!({})),
                Checked::Rejected(m) if m == "Resource not found" => {
                    return Err(
                        cx.err(ProviderErrorKind::ServiceUnavailable, "SubDL search endpoint unavailable")
                    );
                }
                Checked::Rejected(_) => break,
            };
            if page == 1 {
                first = payload.clone();
                policy.apply(&payload);
            }
            if payload.get("success") == Some(&Value::Bool(false))
                || payload.get("status") == Some(&Value::Bool(false))
            {
                break;
            }
            let batch = jarr(&payload, "subtitles").to_vec();
            let count = batch.len() as i64;
            items.extend(batch);
            let total = jint(&payload, "totalPages").unwrap_or(1);
            if !paginate || page >= total || count < SUBS_PER_PAGE {
                break;
            }
            page += 1;
        }
        Ok((items, first))
    }

    fn ai_candidates(
        &self,
        cx: &Cx,
        translation: &Value,
        video: &Video,
        languages: &[SubLang],
        out: &mut Vec<Found>,
        matched: &[&str],
    ) {
        if !cx.flag("ai_translate") || !translation.is_object() {
            return;
        }
        let missing: Vec<String> = jarr(translation, "missing_languages")
            .iter()
            .filter_map(|v| v.as_str().map(str::to_string))
            .collect();
        if missing.is_empty() || !jbool(translation, "entitled") {
            return;
        }
        let sources = jarr(translation, "sources");
        if sources.is_empty() {
            return;
        }
        let best = |hi: bool| -> Option<&Value> {
            sources
                .iter()
                .enumerate()
                .filter(|(_, s)| jbool(s, "hi") == hi && !jstr(s, "n_id").is_empty())
                .min_by_key(|(i, s)| {
                    let releases: Vec<String> =
                        jarr(s, "releases").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
                    let english = jstr(s, "language").eq_ignore_ascii_case("EN");
                    (if english { 0 } else { 1 }, -(release_matches(video, &releases).len() as i64), *i)
                })
                .map(|(_, s)| s)
        };
        for lang in languages.iter().filter(|l| !l.forced) {
            let Some(source) = best(lang.hi) else { continue };
            if out.iter().any(|f| {
                f.language == lang.language.code2
                    && f.hearing_impaired == lang.hi
                    && (video.is_movie() || f.matches.contains("episode"))
            }) {
                continue;
            }
            let Some(target) = to_subdl(lang.language.code2) else { continue };
            if !missing.contains(&target) {
                continue;
            }
            let n_id = jstr(source, "n_id");
            let releases: Vec<String> =
                jarr(source, "releases").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
            let source_language = jstr(source, "language");
            let mut found = Found::new("subdl", format!("ai:{n_id}:{target}"), SubLang::new(lang.language, false, jbool(source, "hi")))
                .releases(releases.iter().map(|r| format!("AI translation (SubDL) from {source_language}: {r}")))
                .link(PLANS_URL)
                .uploader("SubDL AI")
                .matched(matched)
                .data(json!({ "ai": true, "n_id": n_id, "target": target, "season": video.season, "episode": video.episode }));
            found.matches.extend(release_matches(video, &releases));
            if video.is_episode() {
                found.matches.extend(["season".to_string(), "episode".to_string()]);
            }
            found.machine = true;
            out.push(found);
        }
    }

    async fn translate(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let key = self.key(cx)?;
        let mut body = json!({ "n_id": found.data_str("n_id"), "target_language": found.data_str("target") });
        if let Some(s) = found.data.get("season").filter(|v| !v.is_null()) {
            body["season"] = s.clone();
        }
        if let Some(e) = found.data.get("episode").filter(|v| !v.is_null()) {
            body["episode"] = e.clone();
        }
        let req = cx
            .post(&format!("{SERVER}pro/translate/subtitles"))?
            .query(&[("api_key", key.as_str())])
            .json(&body)
            .timeout(Duration::from_secs(30));
        let response = cx.send_any(req).await?;
        let status = response.status().as_u16();
        let payload: Value = serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .unwrap_or(json!({}));
        if status != 200 && status != 202 {
            let error = jstr(&payload, "error");
            let message = match error.as_str() {
                "translation_quota_exhausted" => {
                    "AI translation quota exhausted; more translations available next month".to_string()
                }
                "translation_not_entitled" => {
                    format!("AI translation requires a SubDL Plus/Pro subscription: {PLANS_URL}")
                }
                _ => message_of(&payload, &format!("HTTP {status}")),
            };
            return Err(cx.err(ProviderErrorKind::Other, message));
        }
        let request_id = jstr(&payload, "request_id");
        if request_id.is_empty() {
            return Err(cx.parse_error("the translation answer has no request id"));
        }
        let job = payload.get("job").cloned().unwrap_or(json!({}));
        let estimated = payload
            .get("estimated_duration_ms")
            .and_then(|v| v.as_f64())
            .or_else(|| job.get("eta_ms").and_then(|v| v.as_f64()))
            .unwrap_or(60000.0);
        let deadline = std::time::Instant::now()
            + Duration::from_secs_f64((estimated / 1000.0 * 2.0).clamp(90.0, 180.0));
        let mut ready = jbool(&job, "download_ready");
        let mut failures = 0;
        while !ready && std::time::Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(4)).await;
            let poll = cx
                .get(&format!("{SERVER}pro/translate/jobs/{request_id}"))?
                .query(&[("api_key", key.as_str())]);
            let job = match cx.send_any(poll).await {
                Ok(r) if r.status().as_u16() == 200 => {
                    failures = 0;
                    serde_json::from_str::<Value>(&r.text().await.unwrap_or_default())
                        .ok()
                        .and_then(|v| v.get("job").cloned())
                        .unwrap_or(json!({}))
                }
                _ => {
                    failures += 1;
                    if failures >= 5 {
                        return Err(
                            cx.err(ProviderErrorKind::Other, "AI translation polling failed repeatedly")
                        );
                    }
                    continue;
                }
            };
            if jstr(&job, "status") == "failed" {
                return Err(cx.err(ProviderErrorKind::Other, "the AI translation failed"));
            }
            ready = jbool(&job, "download_ready");
        }
        if !ready {
            return Err(cx.err(ProviderErrorKind::Other, format!("AI translation job {request_id} still running; the finished translation will be available as a regular subtitle on the next search")));
        }
        let req = cx
            .get(&format!("{SERVER}pro/translate/jobs/{request_id}/download"))?
            .query(&[("api_key", key.as_str())]);
        Ok(fix_line_ending(cx.bytes_of(req).await?))
    }
}

#[async_trait::async_trait]
impl Provider for SubDl {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subdl", "SubDL", "https://subdl.com")
            .message(
                "Everything works on a free API key except AI translation. That one fills in languages nobody has uploaded yet, in about a minute, \
                 using the monthly translation quota that comes with SubDL Plus or Pro. Leave it off on a free key.",
            )
            .languages(CODES)
            .kinds(BOTH)
            .fields(vec![
                F::password("api_key", "API key"),
                F::switch("ai_translate", "AI-translate missing languages (requires SubDL Plus or Pro; also includes AI-translated subtitles in results)", false),
                F::switch("include_ai_translated", "Include AI-translated subtitles in search results", false),
            ])
            .required(&["api_key"])
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let title = {
            let cleaned = re(r#"[<>{}\[\]'"`´’;\\/]"#).replace_all(&video.title, " ").to_string();
            cleaned.split_whitespace().collect::<Vec<_>>().join(" ")
        };
        let (imdb, tmdb, series_tmdb) = if video.is_episode() {
            (
                video.series_imdb_id.clone(),
                None,
                if video.series_imdb_id.is_none() { video.series_tmdb_id } else { None },
            )
        } else {
            (video.imdb_id.clone(), video.tmdb_id, None)
        };
        let mut codes: Vec<String> = languages.iter().filter_map(|l| to_subdl(l.language.code2)).collect();
        codes.sort();
        codes.dedup();
        if codes.is_empty() {
            return Ok(Vec::new());
        }
        let mut base: Vec<(String, String)> = vec![
            ("bazarr".into(), "1".into()),
            ("comment".into(), "1".into()),
            ("languages".into(), codes.join(",")),
            ("releases".into(), "1".into()),
            ("unpack".into(), "1".into()),
        ];
        if let Some(imdb) = &imdb {
            base.push(("imdb_id".into(), imdb.clone()));
        } else if let Some(t) = series_tmdb {
            base.push(("tmdb_id".into(), t.to_string()));
        } else {
            base.push(("film_name".into(), title.clone()));
        }
        let mut matched_id = imdb.is_some() || series_tmdb.is_some();
        let mut policy = Policy::default();
        let mut all: Vec<Value> = Vec::new();
        let mut seen: Vec<String> = Vec::new();
        let mut merge = |items: Vec<Value>, all: &mut Vec<Value>| -> usize {
            let mut added = 0;
            for item in items {
                let mut key = jstr(&item, "subtitlePage");
                if key.is_empty() {
                    key = jstr(&item, "name");
                }
                if seen.contains(&key) {
                    continue;
                }
                seen.push(key);
                all.push(item);
                added += 1;
            }
            added
        };
        let with = |extra: &[(&str, String)]| -> Vec<(String, String)> {
            let mut p = base.clone();
            p.extend(extra.iter().map(|(k, v)| (k.to_string(), v.clone())));
            p
        };
        let first;
        let absolute = video.absolute_episode;
        if video.is_episode() {
            let (s, e) = (video.season.unwrap_or(0).to_string(), video.episode.unwrap_or(0).to_string());
            let (items, payload) = self
                .search_once(
                    cx,
                    &with(&[
                        ("type", "tv".into()),
                        ("episode_number", e.clone()),
                        ("season_number", s.clone()),
                    ]),
                    true,
                    &mut policy,
                )
                .await?;
            first = payload;
            merge(items, &mut all);
            if !policy.enabled {
                return Ok(Vec::new());
            }
            if let Some(abs) = absolute.filter(|a| Some(*a) != video.episode) {
                let (items, _) = self
                    .search_once(
                        cx,
                        &with(&[("type", "tv".into()), ("episode_number", abs.to_string())]),
                        false,
                        &mut policy,
                    )
                    .await?;
                merge(items, &mut all);
            }
            if policy.season_fallback {
                let (items, _) = self
                    .search_once(
                        cx,
                        &with(&[("type", "tv".into()), ("season_number", s.clone())]),
                        false,
                        &mut policy,
                    )
                    .await?;
                merge(items, &mut all);
            }
            if all.is_empty() && policy.title_fallback {
                let (items, _) =
                    self.search_once(cx, &with(&[("type", "tv".into())]), false, &mut policy).await?;
                merge(items, &mut all);
            }
            if all.is_empty() && series_tmdb.is_some() && !title.is_empty() {
                let mut p: Vec<(String, String)> = with(&[
                    ("type", "tv".into()),
                    ("film_name", title.clone()),
                    ("episode_number", e),
                    ("season_number", s),
                ]);
                p.retain(|(k, _)| k != "tmdb_id");
                let (items, _) = self.search_once(cx, &p, true, &mut policy).await?;
                if merge(items, &mut all) > 0 {
                    matched_id = false;
                }
            }
        } else {
            let (items, payload) =
                self.search_once(cx, &with(&[("type", "movie".into())]), true, &mut policy).await?;
            let mut first_payload = payload;
            merge(items, &mut all);
            if !policy.enabled {
                return Ok(Vec::new());
            }
            if all.is_empty()
                && let Some(tmdb) = tmdb
            {
                let mut p = with(&[("type", "movie".into()), ("tmdb_id", tmdb.to_string())]);
                p.retain(|(k, _)| k != "film_name" && k != "imdb_id");
                let (items, payload) = self.search_once(cx, &p, true, &mut policy).await?;
                if merge(items, &mut all) > 0 {
                    matched_id = true;
                }
                if first_payload.as_object().is_none_or(|o| o.is_empty()) {
                    first_payload = payload;
                }
            }
            first = first_payload;
        }
        let mut matched: Vec<&str> = Vec::new();
        if video.is_episode() {
            matched.push("series");
            if matched_id {
                if video.series_imdb_id.is_some() {
                    matched.push("series_imdb_id");
                }
                if video.year.is_some() {
                    matched.push("year");
                }
            }
        } else if matched_id {
            if video.imdb_id.is_some() {
                matched.push("imdb_id");
            }
            if video.tmdb_id.is_some() {
                matched.push("tmdb_id");
            }
            matched.push("title");
            if video.year.is_some() {
                matched.push("year");
            }
        } else {
            matched.push("title");
        }
        let include_ai = cx.flag("include_ai_translated") || cx.flag("ai_translate");
        let mut out = Vec::new();
        for item in &all {
            if jbool(item, "ai_translated") && !include_ai {
                continue;
            }
            let Some(language) = from_subdl(&jstr(item, "language")) else { continue };
            let hi = is_hearing_impaired(item);
            let forced = is_forced(item);
            let Some(lang) = asked_as(languages, &language, forced, hi) else { continue };
            if forced && !languages.iter().any(|l| l.language.code2 == language.code2 && l.forced) {
                continue;
            }
            let mut link = jstr(item, "url");
            let mut id = jstr(item, "name");
            let mut season = jint(item, "season").map(|s| s as i32);
            let mut episode = jint(item, "episode").map(|e| e as i32);
            let mut is_pack = false;
            let mut direct = false;
            if video.is_episode() {
                let mut from = episode_number(item.get("episode_from"));
                let mut end = episode_number(item.get("episode_end"));
                let full = jbool(item, "full_season");
                if from.is_none()
                    && end.is_none()
                    && !full
                    && let Some((a, b)) = range_from_releases(jarr(item, "releases"))
                    && a != b
                {
                    from = Some(a);
                    end = Some(b);
                }
                let has_range = matches!((from, end), (Some(a), Some(b)) if a != b);
                if let (true, Some(a), Some(b)) = (has_range, from, end) {
                    let target = video.episode.unwrap_or(0);
                    let inside =
                        (a..=b).contains(&target) || absolute.is_some_and(|abs| (a..=b).contains(&abs));
                    if !inside {
                        continue;
                    }
                }
                if has_range || full {
                    is_pack = true;
                    let mut wanted = vec![video.episode.unwrap_or(0)];
                    wanted.extend(absolute);
                    if let Some(entry) = select_unpack(jarr(item, "unpack_files"), &wanted, hi) {
                        link = jstr(&entry, "url");
                        id = format!("{}/{}", jstr(item, "name"), jstr(&entry, "file_n_id"));
                        season = jint(&entry, "season").map(|s| s as i32).or(season);
                        let named = single_episode(&jstr(&entry, "name"));
                        let server = episode_number(entry.get("episode"));
                        if named.is_some_and(|n| wanted.contains(&n)) {
                            episode = named;
                        } else if server.is_some_and(|n| wanted.contains(&n)) {
                            episode = server;
                        }
                        is_pack = false;
                        direct = true;
                    }
                }
            }
            let mut matches: Vec<&str> = matched.clone();
            if video.is_episode() {
                let by_absolute = episode != video.episode && absolute.is_some() && episode == absolute;
                if episode == video.episode || by_absolute || is_pack {
                    matches.push("episode");
                }
                if season == video.season || (is_pack && absolute.is_some()) || by_absolute {
                    matches.push("season");
                }
            }
            let mut uploader = jstr(item, "author");
            if jbool(item, "ai_translated") {
                uploader = if uploader.is_empty() {
                    "AI translated".into()
                } else {
                    format!("{uploader} (AI translated)")
                };
            }
            let releases: Vec<String> =
                jarr(item, "releases").iter().filter_map(|r| r.as_str().map(str::to_string)).collect();
            let mut found = Found::new("subdl", id, lang)
                .releases(releases)
                .link(super::util::absolute("https://subdl.com", &jstr(item, "subtitlePage")))
                .uploader(uploader)
                .matched(&matches)
                .data(json!({ "url": link, "direct": direct }));
            found.machine = jbool(item, "ai_translated");
            out.push(found);
        }
        if policy.ai_translation
            && let Some(translation) = first.get("translation")
        {
            self.ai_candidates(cx, translation, video, languages, &mut out, &matched);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        if found.data.get("ai").and_then(|v| v.as_bool()).unwrap_or(false) {
            // A translation that did not come about says nothing about the downloads.
            return self
                .translate(cx, found)
                .await
                .map_err(|e| ProviderError { kind: ProviderErrorKind::SubtitleUnavailable, ..e });
        }
        let key = self.key(cx)?;
        let url = super::util::absolute("https://dl.subdl.com", &found.data_str("url"));
        let parsed = url::Url::parse(&url).map_err(|e| cx.parse_error(e))?;
        let ours = parsed.scheme() == "https"
            && parsed.host_str().is_some_and(|h| h == "subdl.com" || h.ends_with(".subdl.com"));
        let answer = self
            .checked(cx, || {
                let req = cx.get(&url)?;
                Ok(if ours { req.header("x-api-key", &key) } else { req })
            })
            .await?;
        let bytes = match answer {
            Checked::Ok(bytes) if !bytes.is_empty() => bytes,
            Checked::Ok(_) => {
                return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download was empty"));
            }
            Checked::Rejected(m) => return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, m)),
        };
        // Line endings are only for text: an archive with bytes changed cannot be opened.
        if crate::archive::kind(&bytes).is_some() {
            return Ok(bytes);
        }
        if !found.data.get("direct").and_then(|v| v.as_bool()).unwrap_or(false) {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download is not an archive"));
        }
        Ok(fix_line_ending(bytes))
    }

    /// One request of its own: a search takes a site it cannot reach, or one that turns the
    /// request down, as an empty result.
    async fn test(&self, cx: &Cx) -> PResult<String> {
        let key = self.key(cx)?;
        let query =
            [("api_key", key.as_str()), ("imdb_id", "tt0133093"), ("type", "movie"), ("languages", "EN")];
        let answer = self
            .checked(cx, || Ok(cx.get(&format!("{SERVER}subtitles"))?.query(&query)))
            .await
            .map_err(|mut e| {
                // A failed connection is reported with the whole address, the key in it.
                e.message = mediarr_core::logs::cleanse(&e.message);
                e
            })?;
        let bytes = match answer {
            Checked::Ok(bytes) => bytes,
            Checked::Rejected(m) => return Err(cx.err(ProviderErrorKind::Other, m)),
        };
        let payload: Value = serde_json::from_slice(&bytes)
            .ok()
            .filter(|v: &Value| v.is_object())
            .ok_or_else(|| cx.parse_error("SubDL's answer could not be read"))?;
        if ["success", "status"].iter().any(|k| payload.get(k) == Some(&Value::Bool(false))) {
            let why = jstr(&payload, "error");
            let why =
                if why.is_empty() { message_of(&payload, "SubDL turned the request down") } else { why };
            return Err(cx.err(ProviderErrorKind::Other, why));
        }
        let found = jarr(&payload, "subtitles").len();
        Ok(format!("The API key was accepted; a test search found {found} subtitles"))
    }
}
