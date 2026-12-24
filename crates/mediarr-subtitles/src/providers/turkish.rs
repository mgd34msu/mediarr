//! TurkceAltyazi.org: Turkish and English subtitles by IMDb id. The site sits behind
//! Cloudflare, so it needs the browser's cookies and user agent.

use std::time::Duration;

use serde_json::json;

use super::util::{all, attr, doc_all, doc_first, first, parse_html, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Video, sanitize_release_group};

#[derive(Debug)]
pub struct TurkceAltyaziOrg;

const SERVER: &str = "https://turkcealtyazi.org";

fn identifier(class: &str) -> Option<&'static str> {
    Some(match class {
        "cps c1" => "DVDRip",
        "cps c2" => "HDRip",
        "cps c3" => "TVRip",
        "rps r1" => "HD",
        "rps r2" => "DVDRip",
        "rps r3" => "DVDScr",
        "rps r4" => "R5",
        "rps r5" => "CAM",
        "rps r6" => "WEBRip",
        "rps r7" => "BDRip",
        "rps r8" => "WEB-DL",
        "rps r9" => "HDRip",
        "rps r10" => "HDTS",
        "rps r12" => "BluRay",
        "rip1" => "DVDRip",
        "rip2" => "DVDScr",
        "rip3" => "WEBRip",
        "rip4" => "BDRip",
        "rip5" => "BRRip",
        "rip6" => "CAM",
        "rip7" => "HD",
        "rip8" => "R5",
        "rip9" => "WEB-DL",
        "rip10" => "HDRip",
        "rip11" => "HDTS",
        _ => return None,
    })
}

fn flag_language(class: &str) -> Option<Language> {
    Language::from_code2(match class {
        "flagtr" => "tr",
        "flagen" => "en",
        "flages" => "es",
        "flagfr" => "fr",
        "flagger" => "de",
        "flagita" => "it",
        _ => return None,
    })
}

impl TurkceAltyaziOrg {
    fn req(&self, cx: &Cx, method: mediarr_http::Method, url: &str, referer: &str) -> PResult<super::Req> {
        let agent = cx.text("user_agent");
        let mut req = cx.request(method, url)?.browser().header("Referer", referer);
        if !agent.is_empty() {
            req = req.header("User-Agent", &agent);
        }
        let cookies = cx.text("cookies");
        if !cookies.is_empty() {
            req = req.cookies(&cookies);
        }
        Ok(req)
    }

    async fn check(&self, cx: &Cx) -> PResult<()> {
        if cx.recall("checked").await.is_some() {
            return Ok(());
        }
        let response = cx
            .send_any(
                self.req(cx, mediarr_http::Method::GET, SERVER, SERVER)?.timeout(Duration::from_secs(10)),
            )
            .await?;
        if response.status().as_u16() == 403 {
            return Err(
                cx.err(ProviderErrorKind::Authentication, "Cookies with User Agent are not valid anymore")
            );
        }
        cx.remember("checked", "1").await;
        Ok(())
    }
}

#[async_trait::async_trait]
impl Provider for TurkceAltyaziOrg {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("turkcealtyaziorg", "Turkcealtyazi.org", SERVER)
            .describe("Turkish Subtitles Provider")
            .languages(&["tr", "en"])
            .kinds(BOTH)
            .hi_verifiable()
            .fields(vec![
                F::password("cookies", "Cookies, e.g., PHPSESSID=abc; wikisubtitlesuser=xyz; wikisubtitlespass=efg"),
                F::text("user_agent", "User-Agent, e.g., Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko)"),
            ])
            .read_posts(&["^/ind$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let imdb = if video.is_episode() { video.series_imdb_id.clone() } else { video.imdb_id.clone() };
        let Some(imdb) = imdb else { return Ok(Vec::new()) };
        self.check(cx).await?;
        let url = format!("{SERVER}/find.php?cat=sub&find={imdb}");
        let response = cx
            .send_any(self.req(cx, mediarr_http::Method::GET, &url, SERVER)?.timeout(Duration::from_secs(30)))
            .await?;
        if response.status().as_u16() == 404 {
            return Ok(Vec::new());
        }
        if !response.status().is_success() {
            return Err(cx.status_error(response.status(), response).await);
        }
        let page =
            String::from_utf8_lossy(&response.bytes().await.map_err(|e| cx.transport_error(e))?).into_owned();
        let html = parse_html(&page);
        let meta = doc_first(&html, "meta[name=\"description\"]").and_then(|m| attr(m, "content"));
        if meta.is_none_or(|m| m.contains("404 Error")) {
            return Ok(Vec::new());
        }
        let selector = if video.is_movie() {
            "div.altyazi-list-wrapper > div > div.altsonsez2".to_string()
        } else {
            format!("div.altyazi-list-wrapper > div > div.altsonsez1.sezon_{}", video.season.unwrap_or(0))
        };
        let mut out = Vec::new();
        for item in doc_all(&html, &selector) {
            let Some(href) = first(item, "div.alisim > div.fl > a").and_then(|a| attr(a, "href")) else {
                continue;
            };
            let page_link = format!("{SERVER}{href}");
            let Some(language) = first(item, "div.aldil > span")
                .and_then(|s| attr(s, "class"))
                .and_then(|c| c.split_whitespace().next().and_then(flag_language))
            else {
                continue;
            };
            let (mut season, mut episode, mut pack) = (None, None, false);
            if video.is_episode() {
                let numbers: Vec<String> = first(item, "div.alcd")
                    .map(|d| all(d, "b").into_iter().map(text).collect())
                    .unwrap_or_default();
                let [s, e] = numbers.as_slice() else { continue };
                season = s.trim().parse::<i32>().ok();
                match e.trim().parse::<i32>() {
                    Ok(n) => episode = Some(n),
                    Err(_) => pack = true,
                }
                if season != video.season || !(pack || episode == video.episode) {
                    continue;
                }
                if pack {
                    episode = video.episode;
                }
            }
            let uploader = first(item, "div.alcevirmen")
                .map(|c| {
                    let t = text(c);
                    if t.is_empty() {
                        first(c, "span")
                            .and_then(|s| attr(s, "class"))
                            .and_then(|cl| identifier(&cl))
                            .unwrap_or_default()
                            .to_string()
                    } else {
                        t.trim().to_string()
                    }
                })
                .unwrap_or_default();
            let Some(rips) = first(item, "div.ta-container > div.ripdiv") else { continue };
            let mut release: Vec<String> = all(rips, "span")
                .into_iter()
                .filter_map(|s| attr(s, "class"))
                .filter_map(|c| identifier(&c))
                .map(str::to_string)
                .collect();
            release
                .extend(text(rips).trim().split('/').map(|p| p.trim().to_string()).filter(|p| !p.is_empty()));
            let release = release.join(",");
            let hi =
                all(rips, "img").into_iter().any(|i| attr(i, "src").as_deref() == Some("/images/isitme.png"));
            let Some(lang) = super::util::asked_as(languages, &language, false, hi) else { continue };
            let mut matches = Vec::new();
            if video.is_episode() {
                matches.extend(["series", "series_imdb_id"]);
                if season == video.season {
                    matches.push("season");
                }
                if episode == video.episode {
                    matches.push("episode");
                }
            } else {
                matches.push("imdb_id");
            }
            if let Some(group) = &video.release_group
                && sanitize_release_group(&release).contains(&sanitize_release_group(group))
            {
                matches.push("release_group");
            }
            let id = match (season, episode) {
                (Some(s), Some(e)) => format!("{page_link}S{s:02}E{e:02}"),
                _ => page_link.clone(),
            };
            out.push(
                Found::new("turkcealtyaziorg", id, lang)
                    .release(release)
                    .link(page_link.clone())
                    .uploader(uploader)
                    .matched(&matches)
                    .data(json!({ "url": page_link })),
            );
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let page_link = found.data_str("url");
        let page = cx
            .bytes_of(
                self.req(cx, mediarr_http::Method::GET, &page_link, SERVER)?.timeout(Duration::from_secs(30)),
            )
            .await?;
        let form = {
            let html = parse_html(&String::from_utf8_lossy(&page));
            let value = |name: &str| {
                doc_first(&html, &format!("input[name=\"{name}\"]")).and_then(|i| attr(i, "value"))
            };
            match (value("idid"), value("altid"), value("sidid")) {
                (Some(a), Some(b), Some(c)) => Some([("idid", a), ("altid", b), ("sidid", c)]),
                _ => None,
            }
        };
        let Some(form) = form else { return Err(cx.parse_error("the subtitle page has no download form")) };
        let bytes = cx
            .bytes_of(
                self.req(cx, mediarr_http::Method::POST, &format!("{SERVER}/ind"), &page_link)?
                    .form(&form)
                    .timeout(Duration::from_secs(10)),
            )
            .await?;
        if bytes.is_empty() || archive::kind(&bytes).is_none() {
            return Err(cx.err(ProviderErrorKind::Other, "the download is not an archive"));
        }
        Ok(bytes)
    }
}
