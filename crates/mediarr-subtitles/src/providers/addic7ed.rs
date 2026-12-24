//! Addic7ed: TV and movie subtitles, behind a sign in that sometimes shows a reCAPTCHA, with
//! a daily download allowance (40, 80 for VIP accounts).

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::Duration;

use serde_json::json;

use super::captcha::{self, Puzzle};
use super::util::{all, attr, doc_all, first, fix_line_ending, parse_html, re, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, Req, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct Addic7ed;

const SERVER: &str = "https://www.addic7ed.com/";
const SHOWS_CACHE: Duration = Duration::from_secs(7 * 24 * 3600);
const MOVIE_CACHE: Duration = Duration::from_secs(7 * 24 * 3600);
const DAY: u64 = 24 * 3600;
/// Set once the saved cookies no longer reach the user panel.
const COOKIES_EXPIRED: &str = "cookies_expired";

/// When each account downloaded. Held apart from the provider's context, which is dropped
/// when the provider is paused or its settings change, while the site's count goes on.
static DOWNLOADS: Mutex<BTreeMap<String, Vec<u64>>> = Mutex::new(BTreeMap::new());

const POSTS: &[&str] =
    &["^/dologin\\.php$", "^/createTask$", "^/getTaskResult$", "^/api/captcha$", "^/in\\.php$"];

/// Addic7ed's own spelling of a language, as its tables show it.
fn language(name: &str) -> Option<Language> {
    let name = name.trim();
    let code = match name {
        "Català" => "ca",
        "Chinese (Simplified)" | "Chinese (Traditional)" => "zh",
        "Euskera" => "eu",
        "Galego" => "gl",
        "Greek" => "el",
        "Malay" => "ms",
        "Portuguese (Brazilian)" => "pb",
        "Serbian (Cyrillic)" | "Serbian (Latin)" => "sr",
        "Spanish (Latin America)" | "Spanish (Spain)" => "es",
        "French (Canadian)" => "fr",
        _ => return Language::from_name(name),
    };
    Language::from_code2(code)
}

/// subliminal's `sanitize` with the characters Addic7ed's provider strips.
fn clean(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for c in text.chars() {
        match c {
            '\'' => {}
            '-' | ':' | '(' | ')' | '.' | '/' => out.push(' '),
            _ => out.extend(c.to_lowercase()),
        }
    }
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn now() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

impl Addic7ed {
    async fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str, referer: &str) -> PResult<Req> {
        let mut req =
            cx.request(method, url)?.browser().header("Referer", referer).timeout(Duration::from_secs(10));
        let agent = cx.text("user_agent");
        if !agent.is_empty() {
            req = req.header("User-Agent", &agent);
        }
        let cookies = cx.text("cookies");
        // Sent along, expired cookies would stand in the way of those of a new sign-in.
        if !cookies.is_empty() && cx.recall(COOKIES_EXPIRED).await.is_none() {
            req = req.cookies(&cookies);
        }
        Ok(req)
    }

    async fn get(&self, cx: &Cx, url: &str, referer: &str) -> PResult<Req> {
        self.req(cx, mediarr_http::Method::GET, url, referer).await
    }

    /// Whether the session in hand reaches the user panel instead of the sign in page.
    async fn panel_reached(&self, cx: &Cx) -> PResult<bool> {
        // A site that is down says nothing about the session.
        let response = cx.send(self.get(cx, &format!("{SERVER}panel.php"), SERVER).await?).await?;
        Ok(response.status().is_success() && response.url().path().ends_with("panel.php"))
    }

    async fn login(&self, cx: &Cx) -> PResult<()> {
        if cx.recall("signed_in").await.is_some() {
            return Ok(());
        }
        let (user, pass, cookies) = (cx.text("username"), cx.text("password"), cx.text("cookies"));
        if !cookies.is_empty() && cx.recall(COOKIES_EXPIRED).await.is_none() {
            if self.panel_reached(cx).await? {
                cx.remember("signed_in", "1").await;
                return Ok(());
            }
            if user.is_empty() || pass.is_empty() {
                return Err(cx.err(ProviderErrorKind::Authentication, "cookies not valid anymore"));
            }
            // Cookies once saved stay saved until others replace them, so the account has to
            // take over when they end.
            cx.remember(COOKIES_EXPIRED, "1").await;
        }
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("Username and password or cookies must be specified"));
        }
        if self.panel_reached(cx).await? {
            cx.remember("signed_in", "1").await;
            return Ok(());
        }
        let login_page = format!("{SERVER}login.php");
        let mut tries = 0;
        loop {
            tries += 1;
            let page = cx.text_of(self.get(cx, &login_page, SERVER).await?).await?;
            let mut form: Vec<(String, String)> = vec![
                ("username".into(), user.clone()),
                ("password".into(), pass.clone()),
                ("Submit".into(), "Log in".into()),
                ("url".into(), String::new()),
                ("remember".into(), "true".into()),
            ];
            if page.contains("g-recaptcha") || page.contains("grecaptcha") {
                let key = [
                    ("g-recaptcha-response", r#"g-recaptcha.+?data-sitekey="(.+?)""#),
                    ("recaptcha_response", r"grecaptcha.execute\('(.+?)',"),
                ]
                .into_iter()
                .find_map(|(field, pattern)| super::util::captured(&re(pattern), &page).map(|k| (field, k)));
                let Some((field, site_key)) = key else {
                    return Err(cx.err(
                        ProviderErrorKind::Authentication,
                        "the sign in page shows a captcha without a site key",
                    ));
                };
                match captcha::solve(
                    cx,
                    Puzzle::Recaptcha { page_url: &login_page, site_key: &site_key, invisible: true },
                )
                .await?
                {
                    Some(answer) => form.push((field.to_string(), answer)),
                    None if tries >= 3 => {
                        return Err(
                            cx.err(ProviderErrorKind::Authentication, "Addic7ed: Couldn't solve captcha!")
                        );
                    }
                    None => {
                        tokio::time::sleep(Duration::from_secs(4)).await;
                        continue;
                    }
                }
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
            let response = cx
                .send_any(
                    self.req(cx, mediarr_http::Method::POST, &format!("{SERVER}dologin.php"), &login_page)
                        .await?
                        .form(&form),
                )
                .await?;
            let landed = response.url().path().to_string();
            let body = response.text().await.unwrap_or_default();
            if body.contains("relax, slow down") {
                return Err(
                    cx.err(ProviderErrorKind::TooManyRequests, format!("Addic7ed asks {user} to slow down"))
                );
            }
            if body.contains("Wrong password") || body.contains("doesn't exist") {
                return Err(cx.err(
                    ProviderErrorKind::Authentication,
                    format!("Addic7ed refused the sign in of {user}"),
                ));
            }
            if landed.ends_with("dologin.php") || landed.ends_with("login.php") {
                if tries > 3 {
                    return Err(cx.err(
                        ProviderErrorKind::Authentication,
                        format!("Addic7ed refused the sign in of {user}"),
                    ));
                }
                tokio::time::sleep(Duration::from_secs(4)).await;
                continue;
            }
            break;
        }
        cx.remember("signed_in", "1").await;
        tokio::time::sleep(Duration::from_secs(2)).await;
        Ok(())
    }

    /// Every show's id, by its cleaned name (and by the name without a trailing year).
    async fn show_ids(&self, cx: &Cx, refresh: bool) -> PResult<Vec<(String, i64)>> {
        let cached = if refresh { None } else { cx.recall_fresh("shows", SHOWS_CACHE).await };
        let (page, downloaded) = match cached {
            Some(p) => (p, false),
            None => {
                let page = cx.text_of(self.get(cx, &format!("{SERVER}shows.php"), SERVER).await?).await?;
                cx.remember("shows_fetched", now().to_string()).await;
                (page, true)
            }
        };
        let ids: Vec<(String, i64)> = {
            let html = parse_html(&page);
            let mut ids: Vec<(String, i64)> = Vec::new();
            for a in doc_all(&html, "td > h3 > a[href^=\"/show/\"]") {
                let Some(id) = attr(a, "href").and_then(|h| h.get(6..).and_then(|i| i.parse().ok())) else {
                    continue;
                };
                let name = clean(&text(a));
                if let Some(c) = re(r"^(.+?) (\d{4})$").captures(&name) {
                    let base = c[1].to_string();
                    if !ids.iter().any(|(n, _)| *n == base) {
                        ids.push((base, id));
                    }
                }
                ids.push((name, id));
            }
            ids
        };
        if ids.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "Addic7ed: No show IDs found!"));
        }
        // Only a list just downloaded is stored, so that its age counts from the download.
        if downloaded {
            cx.remember_fresh("shows", page).await;
        }
        Ok(ids)
    }

    async fn show_id(&self, cx: &Cx, series: &str, year: Option<i32>) -> PResult<Option<i64>> {
        let looks: Vec<String> = [
            series.to_string(),
            series.replace('.', ""),
            series.replace('&', "and"),
            series.replace("and", "&"),
        ]
        .iter()
        .map(|s| clean(s))
        .collect();
        let find = |ids: &[(String, i64)]| {
            for look in &looks {
                if let Some(y) = year
                    && let Some((_, id)) = ids.iter().find(|(n, _)| *n == format!("{look} {y}"))
                {
                    return Some(*id);
                }
                if let Some((_, id)) = ids.iter().find(|(n, _)| n == look) {
                    return Some(*id);
                }
            }
            None
        };
        let ids = self.show_ids(cx, false).await?;
        if let Some(id) = find(&ids) {
            return Ok(Some(id));
        }
        let fetched = cx.recall("shows_fetched").await.and_then(|t| t.parse::<u64>().ok()).unwrap_or(0);
        if now().saturating_sub(fetched) > DAY {
            return Ok(find(&self.show_ids(cx, true).await?));
        }
        Ok(None)
    }

    async fn movie_id(&self, cx: &Cx, movie: &str, year: Option<i32>) -> PResult<Option<String>> {
        let key = format!("movie:{}:{}", clean(movie), year.unwrap_or(0));
        if let Some(id) = cx.recall_fresh(&key, MOVIE_CACHE).await {
            return Ok(Some(id).filter(|i| !i.is_empty()));
        }
        let url = format!("{SERVER}search.php?search={}", super::util::encode(movie).replace("%20", "+"));
        let bytes = cx.bytes_of(self.get(cx, &url, SERVER).await?).await?;
        let page = String::from_utf8_lossy(&bytes).into_owned();
        let id = {
            let html = parse_html(&page);
            let mut found = None;
            for row in doc_all(&html, "table.tabel tr") {
                let Some(link) = first(row, "a[href]") else { continue };
                let href = attr(link, "href").unwrap_or_default();
                if !href.starts_with("movie/") {
                    continue;
                }
                let parts: Vec<&str> = href.split('/').collect();
                let [_, id] = parts.as_slice() else { continue };
                if let Some(c) = re(r"(.+)\s\((\d{4})\)$").captures(&text(link))
                    && clean(&c[1]) == clean(movie)
                    && year.map(|y| y.to_string()).as_deref() == Some(&c[2])
                {
                    found = Some((*id).to_string());
                }
            }
            found
        };
        cx.remember_fresh(&key, id.clone().unwrap_or_default()).await;
        Ok(id)
    }

    fn found(
        video: &Video,
        lang: SubLang,
        page_link: String,
        download: String,
        version: &str,
        uploader: Option<String>,
        title: Option<&str>,
    ) -> Found {
        let mut matches = Vec::new();
        if video.is_episode() {
            matches.extend(["series", "season", "episode", "year"]);
            if let (Some(t), Some(ours)) = (title, &video.episode_title)
                && crate::video::sanitize(t) == crate::video::sanitize(ours)
            {
                matches.push("title");
            }
        } else {
            matches.extend(["title", "year"]);
        }
        let release = version.replace('+', ",");
        let mut found = Found::new("addic7ed", download.clone(), lang)
            .release(release.clone())
            .releases(release.split(',').map(|r| r.trim().to_string()).filter(|r| !r.is_empty()))
            .link(page_link.clone())
            .matched(&matches)
            .data(json!({ "download": download, "page": page_link }));
        if let Some(u) = uploader {
            found = found.uploader(u);
        }
        found
    }

    async fn episodes(
        &self,
        cx: &Cx,
        video: &Video,
        show: i64,
        languages: &[SubLang],
    ) -> PResult<Vec<Found>> {
        let season = video.season.unwrap_or(0);
        let req = self
            .get(cx, &format!("{SERVER}ajax_loadShow.php"), &format!("{SERVER}show/{show}"))
            .await?
            .header("X-Requested-With", "XMLHttpRequest")
            .query(&[("show", show.to_string()), ("season", season.to_string()), ("langs", "|".to_string())]);
        let response = cx.send(req).await?;
        if response.status().as_u16() == 304 {
            return Err(cx.err(ProviderErrorKind::TooManyRequests, "Addic7ed answered 304"));
        }
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        if page.is_empty() {
            return Ok(Vec::new());
        }
        let html = parse_html(&page);
        let mut out = Vec::new();
        for row in doc_all(&html, "tr.epeven") {
            let cells = all(row, "td");
            if cells.len() < 10 || text(cells[5]).contains('%') {
                continue;
            }
            let Some(language) = language(&text(cells[3])) else { continue };
            let hi = !text(cells[6]).is_empty();
            let Some(lang) = super::util::asked_as(languages, &language, false, hi) else { continue };
            let (Ok(s), Ok(e)) = (text(cells[0]).parse::<i32>(), text(cells[1]).parse::<i32>()) else {
                continue;
            };
            if Some(s) != video.season || Some(e) != video.episode {
                continue;
            }
            let Some(page_link) = first(cells[2], "a")
                .and_then(|a| attr(a, "href"))
                .map(|h| format!("{SERVER}{}", h.trim_start_matches('/')))
            else {
                continue;
            };
            let Some(download) = first(cells[9], "a")
                .and_then(|a| attr(a, "href"))
                .map(|h| h.trim_start_matches('/').to_string())
            else {
                continue;
            };
            let title = text(cells[2]);
            out.push(Self::found(video, lang, page_link, download, &text(cells[4]), None, Some(&title)));
        }
        Ok(out)
    }

    async fn movie(&self, cx: &Cx, video: &Video, movie: &str, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let page_link = format!("{SERVER}movie/{movie}");
        let response = cx
            .send(self.get(cx, &page_link, SERVER).await?.header("X-Requested-With", "XMLHttpRequest"))
            .await?;
        if response.status().as_u16() == 304 {
            return Err(cx.err(ProviderErrorKind::TooManyRequests, "Addic7ed answered 304"));
        }
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        let html = parse_html(&page);
        let mut out = Vec::new();
        for table in doc_all(&html, "table.tabel95") {
            if first(table, "td.NewsTitle").is_none() {
                continue;
            }
            let Some(language) = first(table, "td.language").map(text).and_then(|l| language(&l)) else {
                continue;
            };
            let status = first(table, "td.language")
                .and_then(|l| {
                    l.next_siblings().filter_map(scraper::ElementRef::wrap).find(|e| e.value().name() == "td")
                })
                .map(text)
                .unwrap_or_default();
            if status.contains('%') {
                continue;
            }
            let hi =
                all(table, "img").into_iter().any(|i| attr(i, "src").is_some_and(|s| s.ends_with("hi.jpg")));
            let Some(lang) = super::util::asked_as(languages, &language, false, hi) else { continue };
            let version = first(table, "td.NewsTitle").map(text).and_then(|t| {
                let rest = t.split_whitespace().skip(1).collect::<Vec<_>>().join(" ");
                super::util::captured(&re(r"(.+),.+"), &rest)
            });
            let Some(download) = all(table, "a[href]")
                .into_iter()
                .filter_map(|a| attr(a, "href"))
                .find(|h| h.starts_with("/original/") || h.starts_with("/updated/"))
                .map(|h| h.trim_start_matches('/').to_string())
            else {
                continue;
            };
            let uploader = first(table, "a[href^=\"/user/\"]").map(text).filter(|u| !u.is_empty());
            out.push(Self::found(
                video,
                lang,
                page_link.clone(),
                download,
                version.as_deref().unwrap_or_default(),
                uploader,
                None,
            ));
        }
        Ok(out)
    }

    /// The account's downloads of the last day.
    fn downloads(&self, cx: &Cx) -> usize {
        let cutoff = now().saturating_sub(DAY);
        let mut all = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
        let done = all.entry(cx.text("username")).or_default();
        done.retain(|t| *t > cutoff);
        done.len()
    }

    fn count_download(&self, cx: &Cx) {
        let mut all = DOWNLOADS.lock().unwrap_or_else(|e| e.into_inner());
        all.entry(cx.text("username")).or_default().push(now());
    }
}

#[async_trait::async_trait]
impl Provider for Addic7ed {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("addic7ed", "Addic7ed", "https://www.addic7ed.com")
            .describe("Requires Anti-Captcha Provider or cookies")
            .languages(&[
                "pb", "ar", "az", "bn", "bs", "bg", "ca", "cs", "da", "de", "el", "en", "eu", "fa", "fi", "fr", "gl", "he", "hr", "hu", "hy", "id", "it", "ja", "ko", "mk", "ms", "nl",
                "no", "pl", "pt", "ro", "ru", "sk", "sl", "es", "sq", "sr", "sv", "th", "tr", "uk", "vi", "zh",
            ])
            .kinds(BOTH)
            .hi_verifiable()
            .fields(vec![
                F::text("username", "Username"),
                F::password("password", "Password"),
                F::password("cookies", "Cookies, e.g., PHPSESSID=abc; wikisubtitlesuser=xyz; wikisubtitlespass=efg"),
                F::text("user_agent", "User-Agent, e.g., Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko)"),
                F::switch("vip", "VIP", false),
            ])
            .read_posts(POSTS)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        self.login(cx).await?;
        let titles: Vec<String> = video.titles().into_iter().take(6).collect();
        if video.is_episode() {
            for title in &titles {
                if let Some(show) = self.show_id(cx, title, video.year).await? {
                    return self.episodes(cx, video, show, languages).await;
                }
            }
        } else {
            for title in &titles {
                if let Some(movie) = self.movie_id(cx, title, video.year).await? {
                    return self.movie(cx, video, &movie, languages).await;
                }
            }
        }
        Ok(Vec::new())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        self.login(cx).await?;
        let cap = if cx.flag("vip") { 80 } else { 40 };
        if self.downloads(cx) >= cap {
            return Err(cx.err(
                ProviderErrorKind::DownloadLimitExceeded,
                format!("Addic7ed: Downloads per day exceeded ({cap})"),
            ));
        }
        let response = cx
            .send(
                self.get(cx, &format!("{SERVER}{}", found.data_str("download")), &found.data_str("page"))
                    .await?,
            )
            .await?;
        if response.status().as_u16() == 304 {
            return Err(cx.err(ProviderErrorKind::TooManyRequests, "Addic7ed answered 304"));
        }
        let html = response
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .is_some_and(|t| t.starts_with("text/html"));
        if html {
            return Err(cx.err(
                ProviderErrorKind::DownloadLimitExceeded,
                "Addic7ed answered a page instead of the subtitle",
            ));
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "Addic7ed sent an empty subtitle"));
        }
        self.count_download(cx);
        Ok(fix_line_ending(bytes))
    }
}
