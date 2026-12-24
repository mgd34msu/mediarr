//! Karagarga.in: English subtitles for films, from the private tracker's subtitle requests
//! (pots) and the forum posts that fill them. It needs the tracker's and the forum's sign-in.

use std::time::Duration;

use serde_json::json;

use super::util::{all, asked, attr, doc_all, doc_first, first, parse_html, text};
use super::{Cx, Found, MOVIES, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct Karagarga;

const BASE: &str = "https://karagarga.in";
const CACHE: Duration = Duration::from_secs(7 * 24 * 3600);
/// How long a sign-in is relied on. A session the sites have ended does not always show in
/// what they answer.
const SIGN_IN: Duration = Duration::from_secs(3600);

impl Karagarga {
    fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str) -> PResult<super::Req> {
        Ok(cx.request(method, url)?.header("authority", "karagarga.in").header("User-Agent", "Bazarr"))
    }

    async fn login(&self, cx: &Cx) -> PResult<()> {
        if cx.recall_fresh("signed_in", SIGN_IN).await.is_some() {
            return Ok(());
        }
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("the username and the password are needed"));
        }
        let mut f_user = cx.text("f_username");
        let mut f_pass = cx.text("f_password");
        if f_user.is_empty() {
            f_user = user.clone();
        }
        if f_pass.is_empty() {
            f_pass = pass.clone();
        }
        let main = self
            .req(cx, mediarr_http::Method::POST, &format!("{BASE}/takelogin.php"))?
            .form(&[("username", user.as_str()), ("password", pass.as_str())]);
        let response = cx.send_any(main).await?;
        let page = response.text().await.unwrap_or_default();
        if page.contains("takelogin.php") || page.to_lowercase().contains("login failed") {
            return Err(cx.err(ProviderErrorKind::Authentication, "invalid username/password"));
        }
        let forum = self
            .req(cx, mediarr_http::Method::POST, "https://forum.karagarga.in/index.php")?
            .query(&[("app", "core"), ("module", "global"), ("section", "login"), ("do", "process")])
            .form(&[
                ("auth_key", "880ea6a14ea49e853634fbdc5015a024"),
                ("referer", "https://forum.karagarga.in/"),
                ("ips_username", f_user.as_str()),
                ("ips_password", f_pass.as_str()),
                ("rememberMe", "1"),
                ("anonymous", "1"),
            ]);
        let response = cx.send_any(forum).await?;
        let page = response.text().await.unwrap_or_default();
        if page.contains("ips_password") && page.to_lowercase().contains("sign in") {
            return Err(cx.err(ProviderErrorKind::Authentication, "invalid forum username/password"));
        }
        cx.remember_fresh("signed_in", "1").await;
        Ok(())
    }

    async fn cached_get(&self, cx: &Cx, url: &str, params: &[(&str, String)]) -> PResult<String> {
        let key = format!(
            "page:{url}?{}",
            params.iter().map(|(k, v)| format!("{k}={v}")).collect::<Vec<_>>().join("&")
        );
        if let Some(page) = cx.recall_fresh(&key, CACHE).await {
            return Ok(page);
        }
        let response = cx.send_any(self.req(cx, mediarr_http::Method::GET, url)?.query(params)).await?;
        if response.status().as_u16() == 302 || response.url().path().contains("login") {
            cx.forget("signed_in").await;
            return Err(cx.err(ProviderErrorKind::Authentication, "not signed in"));
        }
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        cx.remember_fresh(&key, page.clone()).await;
        Ok(page)
    }

    async fn forum_entries(&self, cx: &Cx, url: &str, lang: SubLang) -> PResult<Vec<(i64, Found)>> {
        let page = self.cached_get(cx, url, &[]).await?;
        let html = parse_html(&page);
        let mut seen = Vec::new();
        let mut out = Vec::new();
        for post in doc_all(&html, "div.post.entry-content") {
            for potential in all(post, "p, li.attachment, div") {
                let Some(downloads) = first(potential, "span.desc.lighter") else { continue };
                let Some(count) =
                    text(downloads).split_whitespace().next().and_then(|n| n.trim().parse::<i64>().ok())
                else {
                    continue;
                };
                let Some(item) = all(potential, "a").into_iter().find(|a| first(*a, "strong").is_some())
                else {
                    continue;
                };
                let release = first(item, "strong").map(text).unwrap_or_default();
                let Some(href) = attr(item, "href").filter(|h| !h.is_empty()) else { continue };
                if seen.contains(&href) {
                    continue;
                }
                seen.push(href.clone());
                out.push((
                    count,
                    Found::new("karagarga", href.clone(), lang)
                        .release(release)
                        .link(href.clone())
                        .matched(&["title", "year"])
                        .data(json!({ "url": href })),
                ));
            }
        }
        Ok(out)
    }
}

#[async_trait::async_trait]
impl Provider for Karagarga {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("karagarga", "Karagarga.in", BASE)
            .describe("Movie Subtitles Provider (Private Tracker)")
            .languages(&["en"])
            .kinds(MOVIES)
            .fields(vec![
                F::text("username", "Username"),
                F::password("password", "Password"),
                F::text("f_username", "Forum username"),
                F::password("f_password", "Forum password"),
            ])
            .required(&["username", "password"])
            .read_posts(&["^/takelogin\\.php$", "^/index\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "en") else { return Ok(Vec::new()) };
        self.login(cx).await?;
        let page = self
            .cached_get(
                cx,
                &format!("{BASE}/pots.php"),
                &[("search", video.title.clone()), ("status", "completed".into())],
            )
            .await?;
        let urls: Vec<String> = {
            let html = parse_html(&page);
            let Some(table) = doc_first(&html, "table[cellspacing=\"5\"]") else { return Ok(Vec::new()) };
            let mut urls = Vec::new();
            for tr in all(table, "tr") {
                if !tr.html().contains("forum.karagarga") {
                    continue;
                }
                let tds = all(tr, "td");
                if tds.len() != 11 {
                    continue;
                }
                if let Some(year) = video.year
                    && !text(tds[1]).contains(&format!("({year}"))
                {
                    continue;
                }
                if !text(tds[5]).contains("English") || !tds[9].html().contains("approved") {
                    continue;
                }
                let Some(url) = first(tds[9], "a").and_then(|a| attr(a, "href")) else { continue };
                urls.push(url);
                if urls.len() > 2 {
                    break;
                }
            }
            urls
        };
        let mut found = Vec::new();
        for url in urls {
            found.extend(self.forum_entries(cx, &url, lang).await?);
        }
        found.sort_by_key(|(count, _)| std::cmp::Reverse(*count));
        Ok(found.into_iter().take(1).map(|(_, f)| f).collect())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        self.login(cx).await?;
        cx.bytes_of(self.req(cx, mediarr_http::Method::GET, &found.data_str("url"))?).await
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        cx.forget("signed_in").await;
        self.login(cx).await?;
        Ok("Signed in to the tracker and the forum".into())
    }
}
