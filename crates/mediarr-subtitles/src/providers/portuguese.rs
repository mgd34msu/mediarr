//! The Portuguese sites: LegendasDivx, Legendas.net and Pipocas.tv.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{
    all, asked, asked_languages, attr, doc_all, doc_first, first, fix_line_ending, framerate_equal, jarr,
    jstr, parse_html, re, set_cookies, text,
};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Video, sanitize, sanitize_release_group};

fn subtitle_or_archive(cx: &Cx, bytes: Vec<u8>, what: &str) -> PResult<Vec<u8>> {
    if archive::kind(&bytes).is_some()
        || crate::format::is_valid(&crate::format::encoding::decode(&bytes, None).0)
    {
        Ok(bytes)
    } else {
        Err(cx.err(ProviderErrorKind::Other, format!("{what} :: unidentified archive type")))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct LegendasDivx;

const DIVX: &str = "https://www.legendasdivx.pt";
const DIVX_LOGIN: &str = "https://www.legendasdivx.pt/forum/ucp.php?mode=login";
const SAFE_SEARCH_LIMIT: i64 = 145;

impl LegendasDivx {
    fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str, referer: &str) -> PResult<super::Req> {
        Ok(cx
            .request(method, url)?
            .header("User-Agent", "Sub-Zero/2")
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8")
            .header("Origin", DIVX)
            .header("Referer", referer))
    }

    fn blocked_or_throttled(&self, cx: &Cx, page: &str, status: mediarr_http::StatusCode) -> ProviderError {
        if page.to_lowercase().contains("bloqueado") {
            cx.err(
                ProviderErrorKind::IpAddressBlocked,
                "LegendasDivx.pt :: Your IP is blocked on this server.",
            )
        } else {
            cx.err(ProviderErrorKind::TooManyRequests, format!("Legendasdivx.pt :: HTTP Error {status}"))
        }
    }

    async fn login(&self, cx: &Cx, again: bool) -> PResult<()> {
        if !again && cx.recall("signed_in").await.is_some() {
            return Ok(());
        }
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("Legendasdivx.pt :: Username and password must be specified"));
        }
        tokio::time::sleep(Duration::from_secs(1)).await;
        let response = cx.send_any(self.req(cx, mediarr_http::Method::GET, DIVX_LOGIN, DIVX)?).await?;
        let status = response.status();
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        if !status.is_success() {
            return Err(self.blocked_or_throttled(cx, &page, status));
        }
        let mut form: Vec<(String, String)> = {
            let html = parse_html(&page);
            doc_all(&html, "input")
                .into_iter()
                .filter_map(|i| Some((attr(i, "name")?, attr(i, "value").unwrap_or_default())))
                .collect()
        };
        form.retain(|(k, _)| k != "username" && k != "password");
        form.push(("username".into(), user));
        form.push(("password".into(), pass));
        tokio::time::sleep(Duration::from_secs(1)).await;
        let response =
            cx.send_any(self.req(cx, mediarr_http::Method::POST, DIVX_LOGIN, DIVX)?.form(&form)).await?;
        let status = response.status();
        let user_cookie = set_cookies(&response)
            .into_iter()
            .find(|(k, v)| k.starts_with("phpbb") && k.ends_with("_u") && !v.is_empty() && v != "1");
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        if !status.is_success() {
            return Err(self.blocked_or_throttled(cx, &page, status));
        }
        if user_cookie.is_none() && !page.contains("mode=logout") {
            return Err(cx.err(
                ProviderErrorKind::Authentication,
                "Legendasdivx.pt :: Login rejected, check your credentials",
            ));
        }
        cx.remember("signed_in", "1").await;
        Ok(())
    }

    /// A search page; a page that sends back to the sign-in signs in again first.
    async fn page(&self, cx: &Cx, url: &str) -> PResult<(String, bool)> {
        for attempt in 0..2 {
            tokio::time::sleep(Duration::from_secs(1)).await;
            let response = cx
                .send_any(self.req(cx, mediarr_http::Method::GET, url, &format!("{DIVX}/index.php"))?)
                .await?;
            let status = response.status();
            let moved = response.url().path() != "/modules.php";
            let page = response.text().await.map_err(|e| cx.transport_error(e))?;
            if !status.is_success() {
                return Err(self.blocked_or_throttled(cx, &page, status));
            }
            if moved && attempt == 0 {
                cx.forget("signed_in").await;
                self.login(cx, true).await?;
                continue;
            }
            let limit = re(r"<!--pesquisas: (\d*)-->")
                .captures(&page)
                .and_then(|c| c[1].parse::<i64>().ok())
                .is_some_and(|n| n >= SAFE_SEARCH_LIMIT);
            return Ok((page, limit));
        }
        Err(cx
            .err(ProviderErrorKind::Authentication, "Legendasdivx.pt :: the search keeps asking to sign in"))
    }

    fn boxes(&self, cx: &Cx, video: &Video, page: &str, languages: &[SubLang]) -> Vec<Found> {
        let html = parse_html(page);
        let mut out = Vec::new();
        let stem = sanitize(&sanitize_release_group(&video.stem()));
        for sub_box in doc_all(&html, "div.sub_box") {
            let mut language = None;
            let mut frame_rate = String::new();
            let ths = all(sub_box, "th");
            let tds = all(sub_box, "td");
            for th in &ths {
                // The value cell is the one after the heading.
                let next = th
                    .next_siblings()
                    .filter_map(scraper::ElementRef::wrap)
                    .find(|e| e.value().name() == "td")
                    .or_else(|| tds.first().copied());
                match text(*th).as_str() {
                    "Idioma:" => {
                        let src = next
                            .and_then(|n| first(n, "img"))
                            .and_then(|i| attr(i, "src"))
                            .unwrap_or_default()
                            .to_lowercase();
                        language = if src.contains("brazil") {
                            Language::from_code2("pb")
                        } else if src.contains("portugal") {
                            Language::from_code2("pt")
                        } else {
                            None
                        };
                    }
                    "Frame Rate:" => frame_rate = next.map(text).unwrap_or_default().trim().to_string(),
                    _ => {}
                }
            }
            let Some(language) = language else { continue };
            let Some(lang) = super::util::asked_as(languages, &language, false, false) else { continue };
            let description =
                first(sub_box, "td.td_desc.brd_up").map(|d| d.text().collect::<String>()).unwrap_or_default();
            let Some(href) = first(sub_box, "div.sub_footer a.sub_download").and_then(|a| attr(a, "href"))
            else {
                continue;
            };
            let link = format!("{DIVX}/modules.php{href}");
            let uploader = first(sub_box, "div.sub_header a").map(text).unwrap_or_else(|| "anonymous".into());
            let fps = frame_rate.parse::<f64>().ok();
            if let (Some(v), Some(s)) = (video.fps, fps)
                && !framerate_equal(v, s)
                && cx.flag("skip_wrong_fps")
            {
                continue;
            }
            let desc = sanitize(&description);
            let mut matches: Vec<&str> = Vec::new();
            if !stem.is_empty() && desc.contains(&stem) {
                matches.push("title");
                if video.is_episode() {
                    matches.extend(["series", "season", "episode"]);
                }
            }
            if video.year.is_some_and(|y| description.contains(&format!("{y:04}"))) {
                matches.push("year");
            }
            if video.titles().iter().any(|t| desc.contains(&sanitize(t))) {
                matches.push(if video.is_movie() { "title" } else { "series" });
            }
            if video.is_episode() {
                if video.season.is_some_and(|s| desc.contains(&format!("s{s:02}"))) {
                    matches.push("season");
                }
                if video.episode.is_some_and(|e| desc.contains(&format!("e{e:02}"))) {
                    matches.push("episode");
                }
                if video.series_imdb_id.is_some() {
                    matches.extend(["series", "series_imdb_id", "season", "episode"]);
                }
            }
            if video
                .release_group
                .as_deref()
                .is_some_and(|g| sanitize_release_group(&description).contains(&sanitize_release_group(g)))
            {
                matches.push("release_group");
            }
            let id = url::Url::parse(&link)
                .ok()
                .and_then(|u| u.query_pairs().find(|(k, _)| k == "lid").map(|(_, v)| v.to_string()))
                .unwrap_or_else(|| {
                    format!(
                        "legendasdivx_{}_{}_{uploader}",
                        video.imdb_id.clone().unwrap_or_default(),
                        description.trim()
                    )
                });
            out.push(
                Found::new("legendasdivx", id, lang)
                    .release(description.trim().to_string())
                    .link(link.clone())
                    .uploader(uploader)
                    .matched(&matches)
                    .fps(fps)
                    .data(json!({ "url": link })),
            );
        }
        out
    }
}

use crate::error::ProviderError;

#[async_trait::async_trait]
impl Provider for LegendasDivx {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("legendasdivx", "LegendasDivx", DIVX)
            .describe("Legendas para filmes")
            .languages(&["pt", "pb"])
            .kinds(BOTH)
            .fields(vec![
                F::text("username", "Username"),
                F::password("password", "Password"),
                F::switch("skip_wrong_fps", "Skip Wrong FPS", false),
            ])
            .read_posts(&["^/forum/ucp\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        cx.pace(Duration::from_secs(8)).await;
        self.login(cx, false).await?;
        let (mut d_op, mut op, mut filter_key) = ("search", "_jz00", "form_cat");
        let query = if video.is_movie() {
            video.imdb_id.clone().unwrap_or_else(|| video.title.clone())
        } else if video.series_imdb_id.is_some() {
            d_op = "jz_00";
            op = "";
            filter_key = "idioma";
            "&faz=pesquisa_episodio".to_string()
        } else {
            super::util::encode(
                &format!(
                    "\"{}\" S{:02}E{:02}",
                    video.title,
                    video.season.unwrap_or(0),
                    video.episode.unwrap_or(0)
                )
                .to_lowercase(),
            )
            .replace('+', "%20")
        };
        let mut out = Vec::new();
        for lang in languages.iter().filter(|l| matches!(l.language.code2, "pt" | "pb")) {
            let code = if lang.language.code2 == "pb" { 29 } else { 28 };
            let q = format!("{query}&{filter_key}={code}");
            let (season, episode) = if video.is_movie() {
                (String::new(), String::new())
            } else {
                (video.season.unwrap_or(0).to_string(), video.episode.unwrap_or(0).to_string())
            };
            let imdb = if video.is_movie() {
                String::new()
            } else {
                video.series_imdb_id.clone().unwrap_or_default().replace("tt", "")
            };
            let url = format!(
                "{DIVX}/modules.php?name=Downloads&file=jz&d_op={d_op}&op={op}&query={q}&temporada={season}&episodio={episode}&imdb={imdb}"
            );
            let (mut page, mut limit) = self.page(cx, &url).await?;
            if page.contains("A legenda não foi encontrada") {
                if video.is_movie() {
                    continue;
                }
                (page, limit) = self.page(cx, &url).await?;
                if page.contains("A legenda não foi encontrada") {
                    continue;
                }
            }
            if limit {
                return Err(cx.err(
                    ProviderErrorKind::SearchLimitReached,
                    "LegendasDivx.pt :: You've reached maximum number of search for the day.",
                ));
            }
            let found_count = {
                let html = parse_html(&page);
                doc_first(&html, "div.pager_bar")
                    .and_then(|p| {
                        re(r"\((.*?) encontradas\)")
                            .captures(&text(p))
                            .and_then(|c| c[1].parse::<usize>().ok())
                    })
                    .unwrap_or(0)
            };
            let pages = (found_count / 10 + 1).min(6);
            out.extend(self.boxes(cx, video, &page, languages));
            for n in 2..=pages {
                tokio::time::sleep(Duration::from_secs(2)).await;
                let (next, _) = self.page(cx, &format!("{url}&page={n}")).await?;
                out.extend(self.boxes(cx, video, &next, languages));
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        self.login(cx, false).await?;
        tokio::time::sleep(Duration::from_secs(1)).await;
        let response = cx
            .send_any(self.req(
                cx,
                mediarr_http::Method::GET,
                &found.data_str("url"),
                &format!("{DIVX}/index.php"),
            )?)
            .await?;
        let status = response.status();
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if !status.is_success() {
            return Err(self.blocked_or_throttled(cx, &String::from_utf8_lossy(&bytes), status));
        }
        if archive::kind(&bytes).is_none() {
            if String::from_utf8_lossy(&bytes).to_lowercase().contains("limite de downloads diário atingido")
            {
                return Err(cx.err(
                    ProviderErrorKind::DownloadLimitExceeded,
                    "Legendasdivx.pt :: Daily download limit reached!",
                ));
            }
            return Err(cx.err(
                ProviderErrorKind::SubtitleUnavailable,
                "Legendasdivx.pt :: the download is not an archive",
            ));
        }
        Ok(bytes)
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct LegendasNet;

const LEGENDAS_NET: &str = "https://legendas.net/api/v1/";

impl LegendasNet {
    async fn token(&self, cx: &Cx, fresh: bool) -> PResult<String> {
        if !fresh && let Some(t) = cx.recall("token").await {
            return Ok(t);
        }
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("the username and the password are needed"));
        }
        let req = cx
            .post(&format!("{LEGENDAS_NET}login"))?
            .header("User-Agent", "Sub-Zero/2")
            .header("Accept", "*/*")
            .json(&json!({ "email": user, "password": pass }));
        let response = self.checked(cx, req, Call::Login).await?;
        let body: Value = serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .map_err(|e| cx.parse_error(e))?;
        let token = jstr(&body, "access_token");
        if token.is_empty() {
            return Err(cx.config_error("Access token not found in login response"));
        }
        cx.remember("token", token.clone()).await;
        Ok(token)
    }

    async fn checked(&self, cx: &Cx, req: super::Req, call: Call) -> PResult<mediarr_http::Response> {
        let mut last = None;
        for _ in 0..3 {
            match cx.send_any(req.clone()).await {
                Ok(response) => {
                    return match response.status().as_u16() {
                        200 => Ok(response),
                        404 => Err(cx.err(ProviderErrorKind::Other, "Endpoint not found")),
                        429 if call == Call::Download => Err(
                            cx.err(ProviderErrorKind::DownloadLimitExceeded, "Daily download limit exceeded")
                        ),
                        429 => Err(cx.err(ProviderErrorKind::ApiThrottled, "Too many requests")),
                        401 | 403 if call == Call::Login => {
                            Err(cx.config_error("Invalid username or password"))
                        }
                        401 | 403 => {
                            cx.forget("token").await;
                            Err(cx.err(ProviderErrorKind::Authentication, "Invalid access token"))
                        }
                        _ => Err(cx.status_error(response.status(), response).await),
                    };
                }
                Err(e) => last = Some(e),
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        Err(last.unwrap_or_else(|| cx.err(ProviderErrorKind::Connection, "no answer")))
    }

    /// A call with the bearer token; an expired token is renewed once.
    async fn authorized(
        &self,
        cx: &Cx,
        url: &str,
        params: &[(&str, String)],
        call: Call,
    ) -> PResult<mediarr_http::Response> {
        let mut fresh = false;
        loop {
            let token = self.token(cx, fresh).await?;
            let req = cx
                .get(url)?
                .header("User-Agent", "Sub-Zero/2")
                .header("Authorization", &format!("Bearer {token}"))
                .query(params);
            match self.checked(cx, req, call).await {
                Err(e) if e.kind == ProviderErrorKind::Authentication && !fresh => {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    fresh = true;
                }
                Err(e) if e.kind == ProviderErrorKind::Authentication => {
                    return Err(cx.config_error("Invalid access token"));
                }
                other => return other,
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Call {
    Login,
    Search,
    Download,
}

#[async_trait::async_trait]
impl Provider for LegendasNet {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("legendasnet", "Legendas.net", "https://legendas.net")
            .describe("Brazilian Subtitles Provider")
            .languages(&["pb"])
            .kinds(BOTH)
            .fields(vec![F::text("username", "Username"), F::password("password", "Password")])
            .read_posts(&["^/api/v1/login$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        if !languages.iter().any(|l| l.language.code2 == "pb") {
            return Ok(Vec::new());
        }
        let mut params: Vec<(&str, String)> = vec![("page", "1".into()), ("per_page", "25".into())];
        let url = if video.is_episode() {
            params.push(("tv_episode", video.episode.unwrap_or(0).to_string()));
            params.push(("tv_season", video.season.unwrap_or(0).to_string()));
            match video.series_tmdb_id {
                Some(id) => params.push(("tmdb_id", id.to_string())),
                None => params.push(("name", video.title.clone())),
            }
            format!("{LEGENDAS_NET}search/tv")
        } else {
            match video.tmdb_id {
                Some(id) => params.push(("tmdb_id", id.to_string())),
                None => params.push(("name", video.title.clone())),
            }
            format!("{LEGENDAS_NET}search/movie")
        };
        let response = self.authorized(cx, &url, &params, Call::Search).await?;
        let result: Value = serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .map_err(|e| cx.parse_error(e))?;
        if result.get("success").is_some_and(|v| v == &json!(false))
            || result.get("status").is_some_and(|v| v == &json!(false))
        {
            return Ok(Vec::new());
        }
        let pb = Language::from_code2("pb");
        let items = jarr(&result, if video.is_episode() { "tv_shows" } else { "movies" });
        let mut out = Vec::new();
        for item in items {
            let comment = jstr(item, "comment").to_lowercase();
            let forced = comment.contains("forced") || comment.contains("foreign");
            let Some(language) = &pb else { continue };
            let Some(lang) = super::util::asked_as(languages, language, forced, false) else { continue };
            let id = match item.get("id") {
                Some(Value::Number(n)) => n.to_string(),
                Some(Value::String(s)) => s.clone(),
                _ => continue,
            };
            let tmdb =
                item.get("tmdb_id").map(|v| v.to_string().trim_matches('"').to_string()).unwrap_or_default();
            let (page, matches) = if video.is_episode() {
                let mut m = vec!["series", "series_imdb_id"];
                if item.get("season").and_then(Value::as_i64).map(|s| s as i32) == video.season {
                    m.push("season");
                }
                if item.get("episode").and_then(Value::as_i64).map(|e| e as i32) == video.episode {
                    m.push("episode");
                }
                (format!("https://legendas.net/tv_legenda?movie_id={tmdb}&legenda_id={id}"), m)
            } else {
                (
                    format!("https://legendas.net/legenda?movie_id={tmdb}&legenda_id={id}"),
                    vec!["title", "imdb_id"],
                )
            };
            out.push(
                Found::new("legendasnet", id, lang)
                    .release(jstr(item, "release_name"))
                    .link(page)
                    .uploader(jstr(item, "uploader"))
                    .matched(&matches)
                    .data(json!({ "path": jstr(item, "path") })),
            );
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = url::Url::parse("https://legendas.net")
            .and_then(|b| b.join(&found.data_str("path")))
            .map_err(|e| cx.parse_error(e))?;
        let response = self.authorized(cx, url.as_str(), &[], Call::Download).await?;
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if archive::kind(&bytes).is_some() {
            let first = archive::members(&bytes)
                .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
                .into_iter()
                .next();
            return first
                .map(|m| fix_line_ending(m.data))
                .ok_or_else(|| cx.parse_error("the archive is empty"));
        }
        Ok(fix_line_ending(bytes))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Pipocas;

const PIPOCAS: &str = "https://pipocas.tv";

impl Pipocas {
    fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str) -> PResult<super::Req> {
        Ok(cx
            .request(method, url)?
            .header("User-Agent", "Sub-Zero/2")
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,image/webp,*/*;q=0.8")
            .header("Origin", PIPOCAS)
            .header("Referer", PIPOCAS))
    }

    async fn login(&self, cx: &Cx, again: bool) -> PResult<()> {
        if !again && cx.recall("signed_in").await.is_some() {
            return Ok(());
        }
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("Pipocas.tv :: username/password not configured"));
        }
        let page = cx.text_of(self.req(cx, mediarr_http::Method::GET, &format!("{PIPOCAS}/login"))?).await?;
        let Some(token) =
            super::util::captured(&re(r#"(?i)<meta name="csrf-token" content="(.+?)">"#), &page)
        else {
            return Err(cx.err(
                ProviderErrorKind::ServiceUnavailable,
                "Pipocas.tv :: unable to find CSRF token on login page",
            ));
        };
        let page = cx
            .text_of(self.req(cx, mediarr_http::Method::POST, &format!("{PIPOCAS}/login"))?.form(&[
                ("username", user.as_str()),
                ("password", pass.as_str()),
                ("_token", token.as_str()),
            ]))
            .await?;
        if page.contains("Cria uma conta") {
            return Err(
                cx.err(ProviderErrorKind::Authentication, "Pipocas.tv :: login failed, check credentials")
            );
        }
        cx.remember("signed_in", "1").await;
        Ok(())
    }

    /// What a request answers, signing in first. The site drops a session after a while and
    /// says so only by answering with its sign-up page: it is then signed in to once more.
    async fn signed_in(
        &self,
        cx: &Cx,
        build: impl Fn() -> PResult<super::Req>,
        during: &str,
    ) -> PResult<Vec<u8>> {
        self.login(cx, false).await?;
        let bytes = cx.bytes_of(build()?).await?;
        if !is_sign_up_page(&bytes) {
            return Ok(bytes);
        }
        cx.forget("signed_in").await;
        self.login(cx, true).await?;
        let bytes = cx.bytes_of(build()?).await?;
        if !is_sign_up_page(&bytes) {
            return Ok(bytes);
        }
        cx.forget("signed_in").await;
        Err(cx.err(
            ProviderErrorKind::Authentication,
            format!("Pipocas.tv :: not authenticated during {during}"),
        ))
    }
}

/// Whether an answer is the page offering to create an account, and not an archive or a
/// subtitle that happens to hold the same words.
fn is_sign_up_page(bytes: &[u8]) -> bool {
    if archive::kind(bytes).is_some() {
        return false;
    }
    let text = String::from_utf8_lossy(bytes);
    text.contains("Cria uma conta") && !crate::format::is_valid(&text)
}

#[async_trait::async_trait]
impl Provider for Pipocas {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("pipocas", "Pipocas.tv", PIPOCAS)
            .describe("Portuguese Subtitles Provider")
            .languages(&["pt", "pb", "en", "es"])
            .kinds(BOTH)
            .fields(vec![F::text("username", "Username"), F::password("password", "Password")])
            .read_posts(&["^/login$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let query = if video.is_episode() {
            match (video.season, video.episode) {
                (Some(s), Some(e)) => format!("{} S{s:02}E{e:02}", video.title),
                _ => video.title.clone(),
            }
        } else {
            video.title.clone()
        };
        let query = if query.trim().is_empty() { video.stem() } else { query };
        let mut scored: Vec<((i64, i64), Found)> = Vec::new();
        for language in asked_languages(languages) {
            let Some(lang) = asked(languages, language.code2) else { continue };
            let site = match lang.language.code2 {
                "pt" => "portugues",
                "pb" => "brasileiro",
                "en" => "ingles",
                "es" => "espanhol",
                _ => continue,
            };
            tokio::time::sleep(Duration::from_secs(5)).await;
            let search = || {
                Ok(self.req(cx, mediarr_http::Method::GET, &format!("{PIPOCAS}/legendas"))?.query(&[
                    ("t", "rel"),
                    ("l", site),
                    ("page", "1"),
                    ("s", query.as_str()),
                ]))
            };
            let page = self.signed_in(cx, search, "search").await?;
            let page = String::from_utf8_lossy(&page).into_owned();
            let details: Vec<String> = {
                let html = parse_html(&page);
                doc_all(&html, "a.text-dark.no-decoration[href]")
                    .into_iter()
                    .filter_map(|a| attr(a, "href"))
                    .filter(|h| h.contains("/legendas/info/"))
                    .map(|h| if h.starts_with("http") { h } else { format!("{PIPOCAS}{h}") })
                    .collect()
            };
            for url in details {
                let detail = || self.req(cx, mediarr_http::Method::GET, &url);
                let page = self.signed_in(cx, detail, "search").await?;
                let page = String::from_utf8_lossy(&page).into_owned();
                let parsed = {
                    let html = parse_html(&page);
                    let release = doc_first(&html, "h3.title span.font-normal").map(text).unwrap_or_default();
                    let sub_id = doc_all(&html, "a[href]").into_iter().find_map(|a| {
                        super::util::captured(
                            &re(r#"/legendas/download/([^"']+)"#),
                            &attr(a, "href").unwrap_or_default(),
                        )
                    });
                    let hits = doc_first(&html, "span.hits.hits-pd div")
                        .and_then(|d| text(d).parse::<i64>().ok())
                        .unwrap_or(0);
                    let uploader = doc_all(&html, "span[style]")
                        .into_iter()
                        .find(|s| {
                            re(r"color:\s*#[0-9A-Fa-f]{3,6}").is_match(&attr(*s, "style").unwrap_or_default())
                        })
                        .map(text);
                    let rating = doc_first(&html, "h2.mt-3.text-center")
                        .and_then(|h| super::util::captured(&re(r"(\d+)\s*/\s*\d+"), &text(h)))
                        .and_then(|r| r.parse::<i64>().ok())
                        .unwrap_or(0);
                    sub_id.map(|id| (release, id, hits, uploader, rating))
                };
                let Some((release, id, hits, uploader, rating)) = parsed else { continue };
                let factor = if rating == 0 { 0.0 } else { (hits as f64 / 100.0).min(5.0) };
                let stars = ((rating as f64 + factor) / 2.0).round() as i64;
                let lower = release.to_lowercase();
                let mut matches = Vec::new();
                if video.is_episode() {
                    if !video.title.is_empty() && lower.contains(&video.title.to_lowercase()) {
                        matches.push("series");
                    }
                    if video.season.is_some_and(|s| lower.contains(&format!("s{s:02}"))) {
                        matches.push("season");
                    }
                    if video.episode.is_some_and(|e| lower.contains(&format!("e{e:02}"))) {
                        matches.push("episode");
                    }
                } else if !video.title.is_empty() && lower.contains(&video.title.to_lowercase()) {
                    matches.push("title");
                }
                if video.year.is_some_and(|y| release.contains(&y.to_string())) {
                    matches.push("year");
                }
                let link = format!("{PIPOCAS}/legendas/download/{id}");
                scored.push((
                    (stars, hits),
                    Found::new("pipocas", format!("pipocas_{id}"), lang)
                        .release(release)
                        .link(link.clone())
                        .uploader(uploader.unwrap_or_else(|| "pipocas-bot".into()))
                        .matched(&matches)
                        .data(json!({ "url": link })),
                ));
            }
        }
        scored.sort_by_key(|s| std::cmp::Reverse(s.0));
        Ok(scored.into_iter().map(|(_, f)| f).collect())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = found.data_str("url");
        let download = || Ok(self.req(cx, mediarr_http::Method::GET, &url)?.timeout(Duration::from_secs(10)));
        let bytes = self.signed_in(cx, download, "download").await?;
        if bytes.is_empty() {
            return Err(
                cx.err(ProviderErrorKind::ServiceUnavailable, "Pipocas.tv :: empty download response")
            );
        }
        subtitle_or_archive(cx, bytes, "Pipocas.tv")
    }
}
