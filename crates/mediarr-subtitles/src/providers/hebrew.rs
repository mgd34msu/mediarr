//! The Hebrew sites: Ktuvit, Wizdom and SubsCenter.

use std::collections::BTreeMap;
use std::time::Duration;

use serde_json::{Value, json};

use super::util::{
    all, asked, attr, doc_all, first, fix_line_ending, jarr, jstr, parse_html, set_cookie, text,
};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::{Video, sanitize};

const TMDB_KEY: &str = "a51ee051bcd762543373903de296e0a3";
const SHOW_CACHE: Duration = Duration::from_secs(7 * 24 * 3600);

/// The IMDb id of a title, from the video or else looked up on TMDb as Bazarr does.
async fn imdb_of(cx: &Cx, video: &Video, title: &str) -> PResult<Option<String>> {
    let known = if video.is_episode() { video.series_imdb_id.clone() } else { video.imdb_id.clone() };
    if known.is_some() {
        return Ok(known);
    }
    let category = if video.is_movie() { "movie" } else { "tv" };
    let key = format!("imdb:{category}:{title}:{:?}", video.year);
    if let Some(id) = cx.recall_fresh(&key, SHOW_CACHE).await {
        return Ok(Some(id).filter(|i| !i.is_empty()));
    }
    let tmdb = if video.is_movie() { video.tmdb_id } else { video.series_tmdb_id };
    let tmdb = match tmdb {
        Some(id) => Some(id),
        None => {
            let mut params = vec![
                ("api_key", TMDB_KEY.to_string()),
                ("query", title.replace('\'', "")),
                ("language", "en".into()),
            ];
            if let Some(y) = video.year {
                params.push(("year", y.to_string()));
            }
            let found = cx
                .json_of(cx.get(&format!("http://api.tmdb.org/3/search/{category}"))?.query(&params))
                .await?;
            jarr(&found, "results").first().and_then(|r| r.get("id")).and_then(Value::as_i64)
        }
    };
    let Some(tmdb) = tmdb else { return Ok(None) };
    let suffix = if video.is_movie() { "" } else { "/external_ids" };
    let details = cx
        .json_of(
            cx.get(&format!("http://api.tmdb.org/3/{category}/{tmdb}{suffix}"))?
                .query(&[("api_key", TMDB_KEY), ("language", "en")]),
        )
        .await?;
    let imdb = jstr(&details, "imdb_id");
    cx.remember_fresh(&key, imdb.clone()).await;
    Ok(Some(imdb).filter(|i| !i.is_empty()))
}

/// Series, season, episode, IMDb id and title matches for a subtitle of the searched title.
fn hebrew_matches(video: &Video, title: &str, imdb: &str) -> Vec<&'static str> {
    let named = video.titles().iter().any(|t| sanitize(t) == sanitize(title));
    let mut matches = Vec::new();
    if video.is_episode() {
        if named {
            matches.push("series");
        }
        matches.extend(["season", "episode"]);
        if video.series_imdb_id.as_deref() == Some(imdb) {
            matches.push("series_imdb_id");
        }
    } else if named {
        matches.push("title");
    }
    matches
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Ktuvit;

const KTUVIT: &str = "https://www.ktuvit.me/";

/// The object a Ktuvit service answers with, inside its `d` string.
fn d_field(cx: &Cx, body: &str, what: &str) -> PResult<Value> {
    let outer: Value = serde_json::from_str(body)
        .map_err(|_| cx.parse_error(format!("Unable to parse JSON returned while getting {what}")))?;
    let Some(inner) = outer.get("d").and_then(Value::as_str) else {
        return Err(cx.parse_error(format!("Incomplete JSON returned while getting {what}")));
    };
    serde_json::from_str(inner)
        .map_err(|_| cx.parse_error(format!("Unable to parse JSON returned while getting {what}")))
}

impl Ktuvit {
    fn req(&self, cx: &Cx, method: mediarr_http::Method, path: &str) -> PResult<super::Req> {
        Ok(cx
            .request(method, &format!("{KTUVIT}{path}"))?
            .header("Accept-Language", "en-us,en;q=0.5")
            .header("Pragma", "no-cache")
            .header("Cache-Control", "no-cache")
            .header("User-Agent", "Sub-Zero/2")
            .timeout(Duration::from_secs(10)))
    }

    async fn login(&self, cx: &Cx) -> PResult<bool> {
        let (email, password) = (cx.text("email"), cx.text("hashed_password"));
        if email.is_empty() && password.is_empty() {
            return Ok(false);
        }
        if email.is_empty() || password.is_empty() {
            return Err(cx.config_error("Email and Hashed Password must be specified"));
        }
        if cx.recall("signed_in").await.is_some() {
            return Ok(true);
        }
        let req = self
            .req(cx, mediarr_http::Method::POST, "Services/MembershipService.svc/Login")?
            .json(&json!({ "request": { "Email": email, "Password": password } }));
        let response = cx.send_any(req).await?;
        let cookie = set_cookie(&response, "Login");
        let body = response.text().await.map_err(|e| cx.transport_error(e))?;
        if body.is_empty() {
            return Ok(false);
        }
        let Ok(answer) = d_field(cx, &body, "Authentication to the provider") else {
            return Err(cx.err(
                ProviderErrorKind::Authentication,
                format!("Error Logging in to Ktuvit Provider: {body}"),
            ));
        };
        if answer.get("IsSuccess").and_then(Value::as_bool) != Some(true) {
            let message = answer.get("ErrorMessage").and_then(Value::as_str).unwrap_or("[None]");
            return Err(cx.err(
                ProviderErrorKind::Authentication,
                format!("Error Logging in to Ktuvit Provider: {message}"),
            ));
        }
        if cookie.is_none() {
            return Err(cx.err(
                ProviderErrorKind::Authentication,
                "Login Failed, didn't receive valid cookie in response",
            ));
        }
        cx.remember("signed_in", "1").await;
        Ok(true)
    }

    async fn films(&self, cx: &Cx, query: &Value) -> PResult<Vec<Value>> {
        let response = cx
            .send(
                self.req(cx, mediarr_http::Method::POST, "Services/ContentProvider.svc/SearchPage_search")?
                    .json(&json!({ "request": query })),
            )
            .await?;
        let body = response.text().await.map_err(|e| cx.transport_error(e))?;
        if body.is_empty() {
            return Ok(Vec::new());
        }
        Ok(d_field(cx, &body, "Films/Series Information")?
            .get("Films")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default())
    }

    /// The (release, subtitle id) rows of a page's subtitle table.
    fn rows(page: &str, table: &str, id_attr: &str) -> Vec<(String, String)> {
        let html = parse_html(page);
        let rows = doc_all(&html, table);
        if rows.first().and_then(|r| first(*r, "td")).is_some_and(|td| text(td) == "אין כתוביות") {
            return Vec::new();
        }
        rows.into_iter()
            .filter_map(|row| {
                let cells = all(row, "td");
                let release = cells.first().map(|c| {
                    c.text()
                        .collect::<String>()
                        .trim()
                        .split('\n')
                        .next()
                        .unwrap_or_default()
                        .trim()
                        .to_string()
                })?;
                let id = cells
                    .get(5)
                    .and_then(|c| first(*c, &format!("[{id_attr}]")))
                    .and_then(|e| attr(e, id_attr))?;
                Some((release, id))
            })
            .collect()
    }
}

#[async_trait::async_trait]
impl Provider for Ktuvit {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("ktuvit", "Ktuvit", "https://www.ktuvit.me")
            .describe("Hebrew Subtitles Provider")
            .languages(&["he"])
            .kinds(BOTH)
            .fields(vec![F::text("email", "Email"), F::password("hashed_password", "Hashed Password")])
            .read_posts(&[
                "^/Services/MembershipService\\.svc/Login$",
                "^/Services/ContentProvider\\.svc/SearchPage_search$",
                "^/Services/ContentProvider\\.svc/RequestSubtitleDownload$",
            ])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "he") else { return Ok(Vec::new()) };
        if !self.login(cx).await? {
            return Ok(Vec::new());
        }
        for title in video.titles() {
            let Some(imdb) = imdb_of(cx, video, &title).await? else { continue };
            let mut query = json!({
                "FilmName": title, "Actors": [], "Studios": [], "Directors": [], "Genres": [], "Countries": [], "Languages": [],
                "Year": "", "Rating": [], "Page": 1, "SearchType": if video.is_episode() { "1" } else { "0" }, "WithSubsOnly": false,
            });
            if let Some(y) = video.year {
                query["Year"] = json!(y);
            }
            let mut films = self.films(cx, &query).await?;
            if films.is_empty() && video.year.is_some() {
                query["Year"] = json!("");
                films = self.films(cx, &query).await?;
            }
            let mut out: BTreeMap<String, Found> = BTreeMap::new();
            for film in films {
                let link = jstr(&film, "IMDB_Link");
                if link.trim_end_matches('/').rsplit('/').next() != Some(imdb.as_str()) {
                    continue;
                }
                let film_id = jstr(&film, "ID");
                let page_link = format!("{KTUVIT}MovieInfo.aspx?ID={film_id}");
                let rows = if video.is_movie() {
                    let page = cx
                        .text_of(self.req(
                            cx,
                            mediarr_http::Method::GET,
                            &format!("MovieInfo.aspx?ID={film_id}"),
                        )?)
                        .await?;
                    if page.len() < 10 {
                        Vec::new()
                    } else {
                        Self::rows(&page, "table#subtitlesList tbody > tr", "data-subtitle-id")
                    }
                } else {
                    let path = format!(
                        "Services/GetModuleAjax.ashx?moduleName=SubtitlesList&SeriesID={film_id}&Season={}&Episode={}",
                        video.season.unwrap_or(0),
                        video.episode.unwrap_or(0)
                    );
                    let page = cx.text_of(self.req(cx, mediarr_http::Method::GET, &path)?).await?;
                    if page.len() < 10 { Vec::new() } else { Self::rows(&page, "tr", "data-sub-id") }
                };
                for (release, id) in rows {
                    let matches = hebrew_matches(video, &title, &imdb);
                    out.insert(
                        id.clone(),
                        Found::new("ktuvit", id.clone(), lang)
                            .release(release)
                            .link(page_link.clone())
                            .matched(&matches)
                            .data(json!({ "film": film_id, "id": id })),
                    );
                }
            }
            if !out.is_empty() {
                return Ok(out.into_values().collect());
            }
        }
        Ok(Vec::new())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        self.login(cx).await?;
        let request = json!({ "request": { "FilmID": found.data_str("film"), "SubtitleID": found.data_str("id"), "FontSize": 0, "FontColor": "", "PredefinedLayout": -1 } });
        let response = cx
            .send(
                self.req(
                    cx,
                    mediarr_http::Method::POST,
                    "Services/ContentProvider.svc/RequestSubtitleDownload",
                )?
                .json(&request),
            )
            .await?;
        let body = response.text().await.map_err(|e| cx.transport_error(e))?;
        let identifier = jstr(&d_field(cx, &body, "DownloadIdentifier")?, "DownloadIdentifier");
        if identifier.is_empty() {
            return Err(cx.parse_error("Missing DownloadIdentifier"));
        }
        let bytes = cx
            .bytes_of(self.req(
                cx,
                mediarr_http::Method::GET,
                &format!("Services/DownloadFile.ashx?DownloadIdentifier={identifier}"),
            )?)
            .await?;
        if bytes.is_empty() {
            return Err(cx.err(
                ProviderErrorKind::Other,
                "Unable to download subtitle. No data returned from provider",
            ));
        }
        Ok(fix_line_ending(bytes))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct Wizdom;

#[async_trait::async_trait]
impl Provider for Wizdom {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("wizdom", "Wizdom", "https://wizdom.xyz")
            .describe("Wizdom.xyz Subtitles Provider")
            .languages(&["he"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "he") else { return Ok(Vec::new()) };
        for title in video.titles() {
            let Some(imdb) = imdb_of(cx, video, &title).await? else { continue };
            let response =
                cx.send_any(cx.get(&format!("https://wizdom.xyz/api/releases/{imdb}"))?.browser()).await?;
            if response.status().as_u16() == 500 {
                continue;
            }
            if !response.status().is_success() {
                return Err(cx.status_error(response.status(), response).await);
            }
            let Ok(results) =
                serde_json::from_str::<Value>(&response.text().await.map_err(|e| cx.transport_error(e))?)
            else {
                continue;
            };
            let subs = results.get("subs").cloned().unwrap_or(Value::Null);
            let list = if video.is_episode() {
                let (season, episode) = (video.season.unwrap_or(0), video.episode.unwrap_or(0));
                let by_season = match &subs {
                    Value::Array(a) => a.get(season.max(0) as usize).cloned(),
                    Value::Object(o) => o.get(&season.to_string()).cloned(),
                    _ => None,
                };
                by_season.and_then(|s| s.get(episode.to_string()).cloned()).unwrap_or(Value::Null)
            } else {
                subs
            };
            let page =
                format!("http://wizdom.xyz/{}/{imdb}", if video.is_movie() { "movies" } else { "series" });
            let mut out: BTreeMap<String, Found> = BTreeMap::new();
            for item in list.as_array().map(Vec::as_slice).unwrap_or_default() {
                let id = match item.get("id") {
                    Some(Value::Number(n)) => n.to_string(),
                    Some(Value::String(s)) => s.clone(),
                    _ => continue,
                };
                let matches = hebrew_matches(video, &title, &imdb);
                out.insert(
                    id.clone(),
                    Found::new("wizdom", id.clone(), lang)
                        .release(jstr(item, "version"))
                        .link(page.clone())
                        .matched(&matches)
                        .data(json!({ "id": id, "page": page })),
                );
            }
            if !out.is_empty() {
                return Ok(out.into_values().collect());
            }
        }
        Ok(Vec::new())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = format!("http://wizdom.xyz/api/files/sub/{}", found.data_str("id"));
        let bytes = cx
            .bytes_of(
                cx.get(&url)?
                    .browser()
                    .header("Referer", &found.data_str("page"))
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "the download is empty"));
        }
        let members: Vec<archive::Member> = archive::members(&bytes)
            .map_err(|e| cx.parse_error(e))?
            .into_iter()
            .filter(|m| m.name.ends_with(".srt") || m.name.ends_with(".sub"))
            .collect();
        let valid =
            |m: &archive::Member| crate::format::is_valid(&crate::format::encoding::decode(&m.data, None).0);
        let chosen = match members.as_slice() {
            [] => None,
            [only] => Some(only),
            [first, second, ..] => Some(if valid(first) { first } else { second }),
        };
        chosen
            .map(|m| fix_line_ending(m.data.clone()))
            .ok_or_else(|| cx.err(ProviderErrorKind::SubtitleUnavailable, "the archive holds no subtitle"))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SubsCenter;

const SUBSCENTER: &str = "http://www.subscenter.info/he/";

#[async_trait::async_trait]
impl Provider for SubsCenter {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subscenter", "SubsCenter", "http://www.subscenter.info")
            .describe("Hebrew Subtitles Provider")
            .languages(&["he"])
            .kinds(BOTH)
            .hi_verifiable()
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        // Hearing-impaired subtitles are marked here; forced ones are not told apart.
        if !languages.iter().any(|l| l.language.code2 == "he" && !l.forced) {
            return Ok(Vec::new());
        }
        let title = video.title.clone();
        let key = format!("titles:{title}");
        let links: Vec<String> =
            match cx.recall_fresh(&key, SHOW_CACHE).await.and_then(|t| serde_json::from_str(&t).ok()) {
                Some(l) => l,
                None => {
                    let url = format!("{SUBSCENTER}subtitle/search/");
                    let response = cx
                        .send(
                            cx.get(&url)?
                                .header("User-Agent", "Subliminal/2.1")
                                .query(&[("q", title.as_str())])
                                .timeout(Duration::from_secs(10)),
                        )
                        .await?;
                    let landed = response.url().to_string();
                    let links = if response.url().path() != "/he/subtitle/search/" {
                        vec![landed]
                    } else {
                        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
                        let html = parse_html(&page);
                        doc_all(&html, "#processes div.generalWindowTop a")
                            .into_iter()
                            .filter_map(|a| attr(a, "href"))
                            .collect()
                    };
                    if !links.is_empty() {
                        cx.remember_fresh(&key, serde_json::to_string(&links).unwrap_or_default()).await;
                    }
                    links
                }
            };
        let mut url_titles: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for link in &links {
            let parts: Vec<&str> = link.split('/').collect();
            if parts.len() >= 3 {
                url_titles
                    .entry(parts[parts.len() - 3].to_string())
                    .or_default()
                    .push(parts[parts.len() - 2].to_string());
            }
        }
        let (url, page_link) = if video.is_episode() {
            let Some(name) = url_titles.get("series").and_then(|v| v.first()) else { return Ok(Vec::new()) };
            let (s, e) = (video.season.unwrap_or(0), video.episode.unwrap_or(0));
            (
                format!("{SUBSCENTER}cst/data/series/sb/{name}/{s}/{e}/"),
                format!("{SUBSCENTER}subtitle/series/{name}/{s}/{e}/"),
            )
        } else {
            let Some(name) = url_titles.get("movie").and_then(|v| v.first()) else { return Ok(Vec::new()) };
            (format!("{SUBSCENTER}cst/data/movie/sb/{name}/"), format!("{SUBSCENTER}subtitle/movie/{name}/"))
        };
        let results = cx.json_of(cx.get(&url)?.header("User-Agent", "Subliminal/2.1")).await?;
        let mut subs: BTreeMap<String, (SubLang, Vec<String>, Value)> = BTreeMap::new();
        for (code, by_quality) in results.as_object().into_iter().flatten() {
            for quality in by_quality.as_object().into_iter().flat_map(|o| o.values()) {
                for items in quality.as_object().into_iter().flat_map(|o| o.values()) {
                    for item in items.as_object().into_iter().flat_map(|o| o.values()) {
                        let Some(language) = crate::language::Language::from_code2(code) else { continue };
                        let hi = item
                            .get("hearing_impaired")
                            .is_some_and(|v| v.as_bool().unwrap_or(v.as_i64().unwrap_or(0) != 0));
                        let Some(lang) = super::util::asked_as(languages, &language, false, hi) else {
                            continue;
                        };
                        let id = match item.get("id") {
                            Some(Value::Number(n)) => n.to_string(),
                            Some(Value::String(s)) => s.clone(),
                            _ => continue,
                        };
                        let release = jstr(item, "subtitle_version");
                        let entry = subs.entry(id).or_insert_with(|| (lang, Vec::new(), json!({ "key": jstr(item, "key"), "version": jstr(item, "h_version"), "code": code })));
                        entry.1.push(release);
                        entry.1.sort();
                    }
                }
            }
        }
        let mut matches = vec![];
        if video.is_episode() {
            matches.extend(["season", "episode"]);
            if sanitize(&title) == sanitize(&video.title) {
                matches.push("series");
            }
        } else {
            matches.push("title");
        }
        Ok(subs
            .into_iter()
            .map(|(id, (lang, releases, mut data))| {
                data["id"] = json!(id);
                data["page"] = json!(page_link);
                Found::new("subscenter", id, lang)
                    .releases(releases)
                    .link(page_link.clone())
                    .matched(&matches)
                    .data(data)
            })
            .collect())
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url =
            format!("{SUBSCENTER}subtitle/download/{}/{}/", found.data_str("code"), found.data_str("id"));
        let req = cx
            .get(&url)?
            .header("User-Agent", "Subliminal/2.1")
            .query(&[("v", found.data_str("version")), ("key", found.data_str("key"))])
            .header("Referer", &found.data_str("page"))
            .timeout(Duration::from_secs(10));
        let bytes = cx.bytes_of(req).await?;
        if !matches!(archive::kind(&bytes), Some(archive::Kind::Zip)) {
            return Err(cx.err(ProviderErrorKind::DownloadLimitExceeded, "Daily limit exceeded"));
        }
        let members: Vec<archive::Member> = archive::members(&bytes)
            .map_err(|e| cx.parse_error(e))?
            .into_iter()
            .filter(|m| !m.name.ends_with(".txt"))
            .collect();
        if members.len() > 1 {
            return Err(cx.err(ProviderErrorKind::Other, "More than one file to unzip"));
        }
        members
            .into_iter()
            .next()
            .map(|m| fix_line_ending(m.data))
            .ok_or_else(|| cx.parse_error("the archive is empty"))
    }
}
