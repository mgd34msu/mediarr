//! OpenSubtitles.com, through its REST API. It needs an account and an API consumer key of the
//! user's own (made at opensubtitles.com/consumers).

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{jarr, jbool, jint, jstr};
use super::{Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

pub struct OpenSubtitlesCom;

const HOST: &str = "api.opensubtitles.com";

fn to_os(language: &Language) -> &'static str {
    match language.code2 {
        "pt" => "pt-PT",
        "zh" => "zh-CN",
        "pb" => "pt-BR",
        "zt" => "zh-TW",
        "ea" => "ea",
        other => other,
    }
}

fn from_os(code: &str) -> Option<Language> {
    match code.to_lowercase().as_str() {
        "pt-pt" | "pt" => Language::from_code2("pt"),
        "pt-br" | "pb" => Language::from_code2("pb"),
        "zh-cn" | "zh" => Language::from_code2("zh"),
        "zh-tw" | "zt" => Language::from_code2("zt"),
        "ea" | "es-mx" => Language::from_code2("ea"),
        other => Language::parse(other),
    }
}

/// `tt0133093` or `133093` as a number.
fn external_id(id: &str) -> Option<u64> {
    id.trim().trim_start_matches("tt").trim_start_matches('0').parse().ok()
}

impl OpenSubtitlesCom {
    async fn base(&self, cx: &Cx) -> String {
        let host = cx.recall("server").await.unwrap_or_else(|| HOST.to_string());
        format!("https://{host}/api/v1/")
    }

    fn api_key(&self, cx: &Cx) -> PResult<String> {
        let key = cx.text("api_key");
        if key.is_empty() {
            return Err(
                cx.config_error("an API consumer key is needed; create one at opensubtitles.com/consumers")
            );
        }
        Ok(key)
    }

    async fn login(&self, cx: &Cx) -> PResult<String> {
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("a username and a password are needed"));
        }
        let req = cx
            .post(&format!("https://{HOST}/api/v1/login"))?
            .header("Api-Key", &self.api_key(cx)?)
            .header("Accept", "application/json")
            .json(&json!({"username": user, "password": pass}));
        let response = self.checked(cx, req).await?;
        let token = jstr(&response, "token");
        if token.is_empty() {
            return Err(cx.parse_error("the sign-in answer carries no token"));
        }
        let server = jstr(&response, "base_url");
        if !server.is_empty() {
            cx.remember("server", server).await;
        }
        cx.remember("token", token.clone()).await;
        Ok(token)
    }

    async fn token(&self, cx: &Cx) -> PResult<String> {
        if let Some(token) = cx.recall("token").await {
            return Ok(token);
        }
        // The API takes one sign-in a second. When several requests need one at once, the
        // first makes it and the others find its token after their wait.
        cx.pace(Duration::from_secs(1)).await;
        match cx.recall("token").await {
            Some(token) => Ok(token),
            None => self.login(cx).await,
        }
    }

    /// Sends a request that carries the sign-in, made by `build` from the API's address and
    /// the token. A sign-in runs out after some hours, and the API says so only by refusing the
    /// token: then a new one is made, and the request is sent once more.
    async fn signed_in(&self, cx: &Cx, build: impl Fn(&str, &str) -> PResult<Req>) -> PResult<Value> {
        let token = self.token(cx).await?;
        match self.checked(cx, build(&self.base(cx).await, &token)?).await {
            Err(e) if e.kind == ProviderErrorKind::Authentication => {}
            answer => return answer,
        }
        // Another request may have signed in again already; its token stays.
        if cx.recall("token").await.as_ref() == Some(&token) {
            cx.forget("token").await;
            cx.forget("server").await;
        }
        let token = self.token(cx).await?;
        self.checked(cx, build(&self.base(cx).await, &token)?).await
    }

    /// Sends a request and reads its JSON, turning the API's statuses into errors.
    async fn checked(&self, cx: &Cx, req: Req) -> PResult<Value> {
        let response = cx.send_any(req).await?;
        let status = response.status().as_u16();
        let body = response.text().await.map_err(|e| cx.transport_error(e))?;
        let parsed: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        match status {
            200..=299 => {
                if parsed.is_null() {
                    Err(cx.parse_error("the answer is not JSON"))
                } else {
                    Ok(parsed)
                }
            }
            400 => Err(cx.config_error(jstr(&parsed, "message"))),
            401 => Err(cx.err(ProviderErrorKind::Authentication, "the sign-in was refused")),
            403 => Err(cx.config_error("the API key was refused")),
            406 => Err(cx.err(
                ProviderErrorKind::DownloadLimitExceeded,
                format!(
                    "daily download limit reached: {} downloaded, {} remaining, reset in {}",
                    jstr(&parsed, "requests"),
                    jstr(&parsed, "remaining"),
                    jstr(&parsed, "reset_time")
                ),
            )),
            410 => Err(cx.err(ProviderErrorKind::Other, "the download link has expired")),
            429 => Err(cx.err(ProviderErrorKind::TooManyRequests, "too many requests")),
            502..=504 => Err(cx.err(ProviderErrorKind::ServiceUnavailable, format!("answered {status}"))),
            _ => Err(
                cx.err(ProviderErrorKind::Other, format!("answered {status}: {}", jstr(&parsed, "message")))
            ),
        }
    }

    async fn get(&self, cx: &Cx, path: &str, params: &[(String, String)]) -> PResult<Value> {
        let key = self.api_key(cx)?;
        let request = |base: &str| -> PResult<Req> {
            Ok(cx.get(&format!("{base}{path}"))?.header("Api-Key", &key).query(params))
        };
        let base = self.base(cx).await;
        if base.contains("vip") {
            let vip = |base: &str, token: &str| {
                Ok(request(base)?.header("Authorization", &format!("Bearer {token}")))
            };
            return self.signed_in(cx, vip).await;
        }
        self.checked(cx, request(&base)?).await
    }

    async fn search_title(&self, cx: &Cx, video: &Video) -> PResult<Option<u64>> {
        let title = video.title.to_lowercase();
        let title = if title == "superman & lois" { "superman and lois".to_string() } else { title };
        let found = self.get(cx, "features", &[("query".into(), title.clone())]).await?;
        for item in jarr(&found, "data") {
            let attributes = &item["attributes"];
            let year = jint(attributes, "year").map(|y| y as i32);
            if jstr(attributes, "title").to_lowercase() == title
                && (video.year.is_none() || video.year == year)
            {
                return Ok(external_id(&jstr(item, "id")));
            }
        }
        Ok(None)
    }

    fn is_real_forced(attributes: &Value) -> bool {
        jbool(attributes, "foreign_parts_only") && !jbool(attributes, "hearing_impaired")
    }
}

#[async_trait::async_trait]
impl Provider for OpenSubtitlesCom {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("opensubtitlescom", "OpenSubtitles.com", "https://www.opensubtitles.com")
            .describe(
                "Requires an account and an API consumer key. Free accounts download 20 subtitles a day",
            )
            .fields(vec![
                F::text("username", "Username"),
                F::password("password", "Password"),
                F::password("api_key", "API consumer key").help("Create one at opensubtitles.com/consumers"),
                F::switch("use_hash", "Use hash", true),
                F::switch(
                    "include_ai_translated",
                    "Include AI translated subtitles in search results",
                    false,
                ),
                F::switch(
                    "include_machine_translated",
                    "Include machine translated subtitles in search results",
                    false,
                ),
            ])
            .hashes(&["opensubtitles"])
            .hash_verifiable()
            .hi_verifiable()
            .required(&["username", "password", "api_key"])
            .read_posts(&["/api/v1/login"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let hash = if cx.flag("use_hash") { video.hashes.get("opensubtitles").cloned() } else { None };
        let imdb = video.imdb_id.as_deref().and_then(external_id);
        let series_imdb = video.series_imdb_id.as_deref().and_then(external_id);
        let title_id =
            if (video.is_episode() && series_imdb.is_none()) || (video.is_movie() && imdb.is_none()) {
                self.search_title(cx, video).await?
            } else {
                None
            };
        let mut codes: Vec<String> = languages.iter().map(|l| to_os(&l.language).to_lowercase()).collect();
        codes.sort();
        codes.dedup();
        let mut params: Vec<(String, String)> = vec![("languages".into(), codes.join(","))];
        if let Some(hash) = hash {
            params.push(("moviehash".into(), hash));
        }
        if let Some(imdb) = imdb {
            params.push(("imdb_id".into(), imdb.to_string()));
        }
        if video.is_episode() {
            if imdb.is_none() && title_id.is_none() && series_imdb.is_none() {
                return Ok(Vec::new());
            }
            if let Some(e) = video.episode {
                params.push(("episode_number".into(), e.to_string()));
            }
            if let Some(s) = video.season {
                params.push(("season_number".into(), s.to_string()));
            }
            if let Some(series) = series_imdb {
                params.push(("parent_imdb_id".into(), series.to_string()));
            } else if let Some(id) = title_id {
                params.push(("parent_feature_id".into(), id.to_string()));
            }
        } else {
            if imdb.is_none() && title_id.is_none() {
                return Ok(Vec::new());
            }
            if let Some(id) = title_id {
                params.push(("id".into(), id.to_string()));
            }
        }
        let include_ai = cx.flag("include_ai_translated");
        let include_machine = cx.flag("include_machine_translated");
        if !include_ai {
            params.push(("ai_translated".into(), "exclude".into()));
        }
        if include_machine {
            params.push(("machine_translated".into(), "include".into()));
        }
        params.sort();
        let result = self.get(cx, "subtitles", &params).await?;
        let all_forced = languages.iter().all(|l| l.forced);
        let any_forced = languages.iter().any(|l| l.forced);
        let mut out = Vec::new();
        for item in jarr(&result, "data") {
            let a = &item["attributes"];
            let forced = Self::is_real_forced(a);
            if (all_forced && !forced) || (!any_forced && forced) {
                continue;
            }
            if (!include_ai && jbool(a, "ai_translated"))
                || (!include_machine && jbool(a, "machine_translated"))
            {
                continue;
            }
            let Some(file) = jarr(a, "files").first() else { continue };
            let Some(language) = from_os(&jstr(a, "language")) else { continue };
            let details = &a["feature_details"];
            let season = jint(details, "season_number").map(|v| v as i32);
            let episode = jint(details, "episode_number").map(|v| v as i32);
            let year = jint(details, "year").map(|v| v as i32);
            let imdb_match = jint(details, "parent_imdb_id").is_some_and(|p| Some(p as u64) == series_imdb)
                || jint(details, "imdb_id").is_some_and(|p| Some(p as u64) == imdb);
            let hi = jbool(a, "hearing_impaired");
            let mut found =
                Found::new(self.info().key, jstr(file, "file_id"), SubLang::new(language, forced, hi))
                    .release(jstr(a, "release"))
                    .link(jstr(a, "url"))
                    .uploader(jstr(&a["uploader"], "name"))
                    .data(json!({"file_id": jint(file, "file_id")}));
            found.hash_verifiable = true;
            found.hi_verifiable = true;
            found.machine = jbool(a, "ai_translated") || jbool(a, "machine_translated");
            if video.is_episode() {
                found = found.matched(&["series"]);
                if season.is_some() && season == video.season {
                    found = found.matched(&["season"]);
                }
                if episode.is_some() && episode == video.episode {
                    found = found.matched(&["episode"]);
                }
                if imdb_match {
                    found = found.matched(&["series_imdb_id"]);
                }
            } else {
                found = found.matched(&["title"]);
                if imdb_match {
                    found = found.matched(&["imdb_id"]);
                }
            }
            if imdb_match || (year.is_some() && year == video.year) {
                found = found.matched(&["year"]);
            }
            if jbool(a, "moviehash_match") {
                found = found.matched(&["hash"]);
            }
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let key = self.api_key(cx)?;
        let file_id = jint(&found.data, "file_id").or_else(|| found.id.parse().ok()).unwrap_or_default();
        let answer = self
            .signed_in(cx, |base, token| {
                Ok(cx
                    .post(&format!("{base}download"))?
                    .header("Api-Key", &key)
                    .header("Accept", "application/json")
                    .header("Authorization", &format!("Bearer {token}"))
                    .json(&json!({"file_id": file_id, "sub_format": "srt"})))
            })
            .await?;
        let link = jstr(&answer, "link");
        if link.is_empty() {
            return Err(cx.parse_error("the download answer carries no link"));
        }
        cx.bytes_of(cx.get(&link)?).await
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        cx.forget("token").await;
        cx.forget("server").await;
        let token = self.login(cx).await?;
        let base = self.base(cx).await;
        let req = cx
            .get(&format!("{base}infos/user"))?
            .header("Api-Key", &self.api_key(cx)?)
            .header("Authorization", &format!("Bearer {token}"));
        let info = self.checked(cx, req).await?;
        let data = &info["data"];
        Ok(format!(
            "Signed in; {} of {} downloads left today{}",
            jstr(data, "remaining_downloads"),
            jstr(data, "allowed_downloads"),
            if jbool(data, "vip") { " (VIP)" } else { "" }
        ))
    }
}
