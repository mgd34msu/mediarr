//! The captcha solving services the user picks in the settings (anti-captcha.com,
//! deathbycaptcha.com, captchaai.com), for the providers that put a captcha in front of
//! their sign in or their downloads.

use std::time::{Duration, Instant};

use base64::Engine as _;
use serde_json::{Value, json};

use super::util::{jint, jstr};
use super::{Cx, PResult};
use crate::error::ProviderErrorKind;
use crate::settings::CaptchaService;

/// The POSTs a solver takes; a provider that solves captchas lists these as reads, because
/// they change nothing on the subtitle site.
pub const SOLVER_POSTS: &[&str] = &["^/createTask$", "^/getTaskResult$", "^/api/captcha$", "^/in\\.php$"];

/// How long a service is left alone after it failed to solve one.
const COOLDOWN: Duration = Duration::from_secs(15 * 60);
const TOKEN_TIMEOUT: Duration = Duration::from_secs(180);
const TRIES: usize = 3;

/// What there is to solve.
#[derive(Debug)]
pub enum Puzzle<'a> {
    /// A Google reCAPTCHA on a page.
    Recaptcha { page_url: &'a str, site_key: &'a str, invisible: bool },
    /// A picture of text.
    Image(&'a [u8]),
}

/// Whether the user set up a service that can be asked.
pub fn configured(cx: &Cx) -> bool {
    match cx.settings.captcha {
        CaptchaService::None => false,
        CaptchaService::AntiCaptcha => !cx.secrets.anti_captcha_key.is_empty(),
        CaptchaService::DeathByCaptcha => {
            !cx.secrets.death_by_captcha_username.is_empty()
                && !cx.secrets.death_by_captcha_password.is_empty()
        }
        CaptchaService::CaptchaAi => !cx.secrets.captchaai_key.is_empty(),
    }
}

/// Has the chosen service solve a puzzle. `None` when it could not, or when it failed a
/// short while ago and is cooling down.
pub async fn solve(cx: &Cx, puzzle: Puzzle<'_>) -> PResult<Option<String>> {
    if !configured(cx) {
        return Err(cx.err(ProviderErrorKind::Configuration, "this provider shows a captcha; choose a captcha service and give its key in the subtitle settings"));
    }
    if let Some(until) = cx.recall("captcha_cooldown").await.and_then(|v| v.parse::<u64>().ok())
        && now() < until
    {
        return Ok(None);
    }
    let answer = match cx.settings.captcha {
        CaptchaService::AntiCaptcha => anti_captcha(cx, &puzzle).await,
        CaptchaService::DeathByCaptcha => death_by_captcha(cx, &puzzle).await,
        CaptchaService::CaptchaAi => captchaai(cx, &puzzle).await,
        CaptchaService::None => Ok(None),
    };
    match &answer {
        Ok(Some(_)) => cx.forget("captcha_cooldown").await,
        _ => cx.remember("captcha_cooldown", (now() + COOLDOWN.as_secs()).to_string()).await,
    }
    answer
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn b64(bytes: &[u8]) -> String {
    base64::engine::general_purpose::STANDARD.encode(bytes)
}

async fn anti_captcha(cx: &Cx, puzzle: &Puzzle<'_>) -> PResult<Option<String>> {
    const HOST: &str = "https://api.anti-captcha.com";
    let key = cx.secrets.anti_captcha_key.clone();
    let task = match puzzle {
        Puzzle::Recaptcha { page_url, site_key, invisible } => {
            json!({ "type": "RecaptchaV2TaskProxyless", "websiteURL": page_url, "websiteKey": site_key, "isInvisible": invisible })
        }
        Puzzle::Image(bytes) => json!({ "type": "ImageToTextTask", "body": b64(bytes) }),
    };
    for attempt in 0..TRIES {
        let created = cx
            .json_of(
                cx.post(&format!("{HOST}/createTask"))?
                    .json(&json!({ "clientKey": key, "task": task, "languagePool": "en" })),
            )
            .await?;
        if jint(&created, "errorId").unwrap_or(0) != 0 {
            match jstr(&created, "errorCode").as_str() {
                "ERROR_ZERO_BALANCE" | "ERROR_KEY_DOES_NOT_EXIST" => return Ok(None),
                "ERROR_NO_SLOT_AVAILABLE" if attempt + 1 < TRIES => {
                    tokio::time::sleep(Duration::from_secs(5)).await;
                    continue;
                }
                code => {
                    return Err(cx.err(
                        ProviderErrorKind::Other,
                        format!("anti-captcha.com: {code} {}", jstr(&created, "errorDescription")),
                    ));
                }
            }
        }
        let Some(task_id) = jint(&created, "taskId") else { return Ok(None) };
        let deadline = Instant::now() + TOKEN_TIMEOUT;
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let result = cx
                .json_of(
                    cx.post(&format!("{HOST}/getTaskResult"))?
                        .json(&json!({ "clientKey": key, "taskId": task_id })),
                )
                .await?;
            if jint(&result, "errorId").unwrap_or(0) != 0 {
                break;
            }
            if jstr(&result, "status") == "ready" {
                let solution = result.get("solution").cloned().unwrap_or(Value::Null);
                let answer = match puzzle {
                    Puzzle::Recaptcha { .. } => jstr(&solution, "gRecaptchaResponse"),
                    Puzzle::Image(_) => jstr(&solution, "text"),
                };
                return Ok(Some(answer).filter(|a| !a.is_empty()));
            }
        }
    }
    Ok(None)
}

async fn death_by_captcha(cx: &Cx, puzzle: &Puzzle<'_>) -> PResult<Option<String>> {
    const API: &str = "http://api.dbcapi.me/api/captcha";
    const POLLS: [u64; 9] = [1, 1, 2, 3, 2, 2, 3, 2, 2];
    let (user, pass) =
        (cx.secrets.death_by_captcha_username.clone(), cx.secrets.death_by_captcha_password.clone());
    let mut form: Vec<(&str, String)> = vec![("username", user), ("password", pass)];
    match puzzle {
        Puzzle::Recaptcha { page_url, site_key, .. } => {
            form.push(("type", "4".into()));
            form.push(("token_params", json!({ "googlekey": site_key, "pageurl": page_url }).to_string()));
        }
        Puzzle::Image(bytes) => form.push(("captchafile", format!("base64:{}", b64(bytes)))),
    }
    for _ in 0..TRIES {
        let mut job = cx
            .json_of(
                cx.post(API)?
                    .header("Accept", "application/json")
                    .form(&form)
                    .timeout(Duration::from_secs(60)),
            )
            .await?;
        let Some(id) = jint(&job, "captcha").filter(|id| *id > 0) else {
            if jint(&job, "status").unwrap_or(0) == 255 {
                return Err(cx.err(
                    ProviderErrorKind::Authentication,
                    "deathbycaptcha.com refused the user name or password",
                ));
            }
            return Ok(None);
        };
        let deadline = Instant::now() + TOKEN_TIMEOUT;
        let mut poll = 0;
        while jstr(&job, "text").is_empty() && Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(*POLLS.get(poll).unwrap_or(&3))).await;
            poll += 1;
            let pulled =
                cx.json_of(cx.get(&format!("{API}/{id}"))?.header("Accept", "application/json")).await?;
            if jint(&pulled, "captcha") == Some(id) {
                job = pulled;
            }
        }
        let text = jstr(&job, "text");
        if !text.is_empty() && job.get("is_correct").and_then(Value::as_bool).unwrap_or(false) {
            return Ok(Some(text));
        }
    }
    Ok(None)
}

async fn captchaai(cx: &Cx, puzzle: &Puzzle<'_>) -> PResult<Option<String>> {
    const HOST: &str = "https://ocr.captchaai.com";
    let key = cx.secrets.captchaai_key.clone();
    let mut form: Vec<(&str, String)> = vec![("key", key.clone()), ("json", "1".into())];
    match puzzle {
        Puzzle::Recaptcha { page_url, site_key, invisible } => {
            form.push(("method", "userrecaptcha".into()));
            form.push(("googlekey", (*site_key).to_string()));
            form.push(("pageurl", (*page_url).to_string()));
            if *invisible {
                form.push(("invisible", "1".into()));
            }
        }
        Puzzle::Image(bytes) => {
            form.push(("method", "base64".into()));
            form.push(("body", b64(bytes)));
        }
    }
    for attempt in 0..TRIES {
        let Ok(created) = cx.json_of(cx.post(&format!("{HOST}/in.php"))?.form(&form)).await else {
            tokio::time::sleep(Duration::from_secs(5)).await;
            continue;
        };
        if jint(&created, "status") != Some(1) {
            match jstr(&created, "request").as_str() {
                "ERROR_ZERO_BALANCE" | "ERROR_KEY_DOES_NOT_EXIST" | "ERROR_WRONG_USER_KEY" => {
                    return Ok(None);
                }
                "ERROR_NO_SLOT_AVAILABLE" => tokio::time::sleep(Duration::from_secs(5)).await,
                _ if attempt + 1 >= TRIES => return Ok(None),
                _ => {}
            }
            continue;
        }
        let job = jstr(&created, "request");
        let deadline = Instant::now() + TOKEN_TIMEOUT;
        while Instant::now() < deadline {
            tokio::time::sleep(Duration::from_secs(5)).await;
            let result = cx
                .json_of(cx.get(&format!("{HOST}/res.php"))?.query(&[
                    ("key", key.as_str()),
                    ("action", "get"),
                    ("id", job.as_str()),
                    ("json", "1"),
                ]))
                .await?;
            if jint(&result, "status") == Some(1) {
                return Ok(Some(jstr(&result, "request")).filter(|a| !a.is_empty()));
            }
            if jstr(&result, "request") != "CAPCHA_NOT_READY" {
                break;
            }
        }
    }
    Ok(None)
}
