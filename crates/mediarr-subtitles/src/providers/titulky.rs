//! Titulky.com (premium): Czech and Slovak subtitles, by IMDb id, for VIP accounts.

use std::time::Duration;

use serde_json::json;

use super::util::{all, attr, doc_all, doc_first, first, fix_line_ending, framerate_equal, parse_html, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::format::{SubDoc, encoding};
use crate::language::{Language, SubLang};
use crate::video::Video;

#[derive(Debug)]
pub struct Titulky;

const SERVER: &str = "https://premium.titulky.com";
const FPS_CACHE: Duration = Duration::from_secs(30 * 24 * 3600);

/// The message the site redirected with: its type and text.
fn message(url: &url::Url) -> Option<(String, String)> {
    let kind = url.query_pairs().find(|(k, _)| k == "msg_type").map(|(_, v)| v.to_lowercase())?;
    let text = url.query_pairs().find(|(k, _)| k == "msg").map(|(_, v)| v.to_string()).unwrap_or_default();
    Some((kind, text))
}

impl Titulky {
    fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str, referer: &str) -> PResult<super::Req> {
        Ok(cx
            .request(method, url)?
            .browser()
            .header("Accept", "text/html,application/xhtml+xml,application/xml;q=0.9,*/*;q=0.8")
            .header("Accept-Language", "sk,cz,en;q=0.5")
            .header("DNT", "1")
            .header("Upgrade-Insecure-Requests", "1")
            .header("Cache-Control", "max-age=0")
            .header("Referer", referer)
            .timeout(Duration::from_secs(30)))
    }

    async fn login(&self, cx: &Cx, again: bool) -> PResult<()> {
        if !again && cx.recall("signed_in").await.is_some() {
            return Ok(());
        }
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("Username and password must be specified!"));
        }
        let response = cx
            .send_any(
                self.req(cx, mediarr_http::Method::POST, SERVER, SERVER)?
                    .form(&[("LoginName", user.as_str()), ("LoginPassword", pass.as_str())]),
            )
            .await?;
        match message(response.url()) {
            Some((kind, text)) if kind == "i" => {
                if text.to_lowercase().contains("omezené") {
                    return Err(cx.err(
                        ProviderErrorKind::Authentication,
                        "V.I.P. account is required for this provider to work!",
                    ));
                }
                cx.remember("signed_in", "1").await;
                Ok(())
            }
            _ => Err(cx.err(ProviderErrorKind::Authentication, "Login failed")),
        }
    }

    /// A response, signing in again when the site sends back to the sign-in.
    async fn get(&self, cx: &Cx, url: &str, referer: &str) -> PResult<mediarr_http::Response> {
        for attempt in 0..2 {
            let response = cx.send_any(self.req(cx, mediarr_http::Method::GET, url, referer)?).await?;
            if let Some((kind, text)) = message(response.url())
                && kind == "e"
            {
                let lower = text.to_lowercase();
                if lower.contains("přihlašte") && attempt == 0 {
                    cx.forget("signed_in").await;
                    self.login(cx, true).await?;
                    continue;
                }
                if lower.contains("omezené") {
                    return Err(cx.err(ProviderErrorKind::Authentication, "V.I.P. status expired."));
                }
                return Err(cx.err(
                    ProviderErrorKind::Other,
                    format!("Got redirected from {url} to an error page with message: \"{text}\""),
                ));
            }
            if response.status().as_u16() == 429 {
                return Err(cx.err(
                    ProviderErrorKind::TooManyRequests,
                    "Titulky.com: Too many requests, sleeping for 60 seconds.",
                ));
            }
            return Ok(response);
        }
        Err(cx.err(ProviderErrorKind::Authentication, "Got into a redirect loop! Oops."))
    }

    async fn page(&self, cx: &Cx, url: &str) -> PResult<String> {
        let response = self.get(cx, url, SERVER).await?;
        if response.status().as_u16() != 200 {
            return Err(cx.err(
                ProviderErrorKind::Other,
                format!("Fetch failed with status code {}", response.status()),
            ));
        }
        let page = response.text().await.map_err(|e| cx.transport_error(e))?;
        if page.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "No response returned from the provider"));
        }
        Ok(page)
    }

    async fn fps_of(&self, cx: &Cx, id: &str) -> PResult<Option<f64>> {
        let key = format!("fps:{id}");
        if let Some(v) = cx.recall_fresh(&key, FPS_CACHE).await {
            return Ok(v.parse().ok());
        }
        let page = self.page(cx, &format!("{SERVER}/?action=detail&id={id}")).await?;
        let fps = {
            let html = parse_html(&page);
            doc_all(&html, "div.ulozil")
                .into_iter()
                .find(|d| {
                    d.children().filter_map(scraper::ElementRef::wrap).any(|c| {
                        c.value().name() == "img"
                            && attr(c, "src").as_deref() == Some("img/ico/Movieroll.png")
                    })
                })
                .and_then(|d| {
                    let words: Vec<String> = text(d).split_whitespace().map(str::to_string).collect();
                    (words.len() >= 2 && words[1].eq_ignore_ascii_case("fps"))
                        .then(|| words[0].replace(',', "."))
                        .and_then(|f| f.parse::<f64>().ok())
                })
        };
        cx.remember_fresh(&key, fps.map(|f| f.to_string()).unwrap_or_default()).await;
        Ok(fps)
    }
}

/// Whether a download is the answer to a used-up daily limit: an archive of one file, a
/// notice instead of a subtitle.
fn is_limit_notice(names: &[String], members: &[archive::Member]) -> bool {
    let [only] = names else { return false };
    let ext = only.rsplit('.').next().unwrap_or_default().to_ascii_lowercase();
    if matches!(ext.as_str(), "srt" | "sub" | "ssa" | "ass" | "zip" | "rar" | "7z" | "gz") {
        return false;
    }
    // A notice may be a .txt file, which some subtitles are as well: those can be read as one.
    !members.iter().any(|m| {
        let (text, _) = encoding::decode(&m.data, None);
        SubDoc::parse(&text, Some(23.976)).is_some_and(|doc| !doc.events.is_empty())
    })
}

#[derive(Debug)]
struct Row {
    id: String,
    release: String,
    language: Language,
    uploader: String,
    details: String,
}

#[async_trait::async_trait]
impl Provider for Titulky {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("titulky", "Titulky.com", "https://premium.titulky.com")
            .describe("CZ/SK Subtitles Provider. Available only with VIP")
            .languages(&["cs", "sk"])
            .kinds(BOTH)
            .fields(vec![
                F::text("username", "Username"),
                F::password("password", "Password"),
                F::switch("approved_only", "Skip unapproved subtitles", false),
                F::switch("skip_wrong_fps", "Skip subtitles with mismatched fps to video's", false),
            ])
            .read_posts(&["^/$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let imdb = if video.is_episode() { video.series_imdb_id.clone() } else { video.imdb_id.clone() };
        let Some(imdb) = imdb else { return Ok(Vec::new()) };
        self.login(cx, false).await?;
        let (season, episode) =
            if video.is_episode() { (video.season.unwrap_or(0), video.episode.unwrap_or(0)) } else { (0, 0) };
        let page = self
            .page(cx, &format!("{SERVER}/?action=serial&step={season}&id={}", imdb.trim_start_matches("tt")))
            .await?;
        let approved_only = cx.flag("approved_only");
        let rows: Vec<Row> = {
            let html = parse_html(&page);
            let Some(form) = doc_first(&html, "form.cloudForm") else { return Ok(Vec::new()) };
            let mut last: Option<i32> = None;
            let mut rows = Vec::new();
            for row in all(form, "div.row") {
                let classes = attr(row, "class").unwrap_or_default();
                let classes: Vec<&str> = classes.split_whitespace().collect();
                if let Some(h5) = first(row, "h5") {
                    let n = text(h5).trim().trim_end_matches('.').to_string();
                    last = Some(if n.is_empty() {
                        0
                    } else {
                        n.parse().map_err(|_| cx.parse_error("Could not parse episode number!"))?
                    });
                    continue;
                }
                if !(classes.contains(&"pbl1") || classes.contains(&"pbl0")) {
                    continue;
                }
                let Some(anchor) = first(row, "a") else { continue };
                let Some(number) = last else {
                    return Err(cx.parse_error("Previous episode number missing, can't parse."));
                };
                if number != episode {
                    continue;
                }
                let mut release = text(anchor);
                if release == "???" {
                    release.clear();
                }
                let href = attr(anchor, "href").unwrap_or_default();
                let details = format!("{SERVER}{}", href.get(1..).unwrap_or_default());
                let Some(id) = super::util::captured(&super::util::re(r"id=(\d+)"), &details) else {
                    continue;
                };
                let approved = classes.contains(&"pbl1");
                let uploader =
                    row.children().filter_map(scraper::ElementRef::wrap).nth(2).map(text).unwrap_or_default();
                let cz = !all(row, "img[src*='flag-CZ']").is_empty();
                let sk = !all(row, "img[src*='flag-SK']").is_empty();
                let language = match (cz, sk) {
                    (true, false) => Language::from_code2("cs"),
                    (false, true) => Language::from_code2("sk"),
                    _ => None,
                };
                let Some(language) = language else { continue };
                if approved_only && !approved {
                    continue;
                }
                rows.push(Row { id, release, language, uploader, details });
            }
            rows
        };
        let skip_wrong_fps = cx.flag("skip_wrong_fps");
        let mut out = Vec::new();
        for row in rows {
            let Some(lang) = super::util::asked_as(languages, &row.language, false, false) else { continue };
            let fps = if skip_wrong_fps { self.fps_of(cx, &row.id).await? } else { None };
            if let (Some(v), Some(s)) = (video.fps, fps)
                && !framerate_equal(v, s)
            {
                continue;
            }
            let mut matches: Vec<&str> = Vec::new();
            if video.is_episode() {
                if video.series_imdb_id.as_deref() == Some(imdb.as_str()) {
                    matches.extend(["series_imdb_id", "series", "year"]);
                }
                if season > 0 && Some(season) == video.season {
                    matches.push("season");
                }
                if episode > 0 && Some(episode) == video.episode {
                    matches.push("episode");
                }
            } else if video.imdb_id.as_deref() == Some(imdb.as_str()) {
                matches.extend(["imdb_id", "title", "year"]);
            }
            let download = format!("{SERVER}/download.php?id={}", row.id);
            out.push(
                Found::new("titulky", row.id.clone(), lang)
                    .release(row.release)
                    .link(row.details.clone())
                    .uploader(row.uploader)
                    .matched(&matches)
                    .fps(fps)
                    .data(json!({ "url": download, "page": row.details })),
            );
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        self.login(cx, false).await?;
        let response = self.get(cx, &found.data_str("url"), &found.data_str("page")).await?;
        if !response.status().is_success() {
            return Err(cx.err(
                ProviderErrorKind::Other,
                format!("An error occured during the download request to {}", found.data_str("url")),
            ));
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if archive::kind(&bytes).is_some() {
            let members =
                archive::members(&bytes).map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
            let names =
                archive::file_names(&bytes).map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
            if is_limit_notice(&names, &members) {
                return Err(cx.err(
                    ProviderErrorKind::DownloadLimitExceeded,
                    "Subtitles download limit has been exceeded",
                ));
            }
            if members.is_empty() {
                return Err(cx.err(ProviderErrorKind::Other, "No subtitles provided from titulky"));
            }
            return Ok(bytes);
        }
        if bytes.is_empty() {
            return Err(cx.err(ProviderErrorKind::Other, "No subtitles provided from titulky"));
        }
        Ok(fix_line_ending(bytes))
    }
}
