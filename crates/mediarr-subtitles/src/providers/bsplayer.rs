//! BSPlayer's subtitle service: a SOAP interface searched by the OpenSubtitles file hash and
//! size. Bazarr retired it from automatic use; here it still searches when it is enabled.

use std::time::Duration;

use serde_json::json;

use super::util::{asked, from_opensubtitles_code, opensubtitles_code};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo};
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::Video;

#[derive(Debug)]
pub struct BsPlayer;

const SUB_DOMAINS: &[&str] = &[
    "s1", "s2", "s3", "s4", "s5", "s6", "s7", "s8", "s101", "s102", "s103", "s104", "s105", "s106", "s107",
    "s108", "s109",
];
const SEARCH_THROTTLE: Duration = Duration::from_secs(8);

fn envelope(url: &str, func: &str, params: &str) -> String {
    format!(
        "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n<SOAP-ENV:Envelope xmlns:SOAP-ENV=\"http://schemas.xmlsoap.org/soap/envelope/\" \
         xmlns:SOAP-ENC=\"http://schemas.xmlsoap.org/soap/encoding/\" xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" \
         xmlns:xsd=\"http://www.w3.org/2001/XMLSchema\" xmlns:ns1=\"{url}\"><SOAP-ENV:Body SOAP-ENV:encodingStyle=\"http://schemas.xmlsoap.org/soap/encoding/\">\
         <ns1:{func}>{params}</ns1:{func}></SOAP-ENV:Body></SOAP-ENV:Envelope>"
    )
}

fn child_text(node: roxmltree::Node<'_, '_>, name: &str) -> String {
    node.descendants()
        .find(|n| n.tag_name().name() == name)
        .and_then(|n| n.text())
        .unwrap_or_default()
        .trim()
        .to_string()
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;")
}

impl BsPlayer {
    /// The API address of a sub-domain that answers, tried in a random order.
    async fn server(&self, cx: &Cx) -> PResult<String> {
        if let Some(url) = cx.recall("server").await {
            return Ok(url);
        }
        let mut domains = SUB_DOMAINS.to_vec();
        let mut seed = [0u8; 32];
        let _ = getrandom::fill(&mut seed);
        for i in (1..domains.len()).rev() {
            domains.swap(i, seed[i % 32] as usize % (i + 1));
        }
        for domain in domains.into_iter().take(8) {
            let req = cx
                .get(&format!("http://{domain}.api.bsplayer-subtitles.com"))?
                .timeout(Duration::from_secs(3));
            if let Ok(response) = cx.send_any(req).await
                && response.status().as_u16() == 200
            {
                let url = format!("http://{domain}.api.bsplayer-subtitles.com/v1.php");
                cx.remember("server", url.clone()).await;
                return Ok(url);
            }
        }
        Err(cx.err(ProviderErrorKind::ServiceUnavailable, "no BSPlayer server answered"))
    }

    async fn call(&self, cx: &Cx, func: &str, params: &str) -> PResult<String> {
        for attempt in 0..5 {
            let url = self.server(cx).await?;
            let req = cx
                .post(&url)?
                .header("User-Agent", "BSPlayer/2.x (1022.12360)")
                .header("SOAPAction", &format!("\"http://api.bsplayer-subtitles.com/v1.php#{func}\""))
                .body("text/xml; charset=utf-8", envelope(&url, func, params));
            match cx.text_of(req).await {
                Ok(text) if roxmltree::Document::parse(text.trim()).is_ok() => {
                    return Ok(text.trim().to_string());
                }
                _ => {
                    if func == "logIn" {
                        cx.forget("server").await;
                    }
                    if attempt < 4 {
                        tokio::time::sleep(Duration::from_secs(1)).await;
                    }
                }
            }
        }
        Err(cx.err(ProviderErrorKind::TooManyRequests, "too many retries: 5"))
    }

    async fn login(&self, cx: &Cx) -> PResult<String> {
        if let Some(token) = cx.recall("token").await {
            return Ok(token);
        }
        let text = self
            .call(cx, "logIn", "<username></username><password></password><AppID>BSPlayer v2.67</AppID>")
            .await?;
        let doc = roxmltree::Document::parse(&text).map_err(|e| cx.parse_error(e))?;
        let ret = doc
            .descendants()
            .find(|n| n.tag_name().name() == "return")
            .ok_or_else(|| cx.parse_error("no sign-in answer"))?;
        if child_text(ret, "status") != "OK" {
            return Err(cx.err(ProviderErrorKind::Authentication, "BSPlayer refused the sign-in"));
        }
        let token = child_text(ret, "data");
        cx.remember("token", token.clone()).await;
        Ok(token)
    }
}

#[async_trait::async_trait]
impl Provider for BsPlayer {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("bsplayer", "BSplayer", "http://api.bsplayer-subtitles.com")
            .describe("BSPlayer's subtitle service, searched by the file's hash. Bazarr retired it because it was unreliable.")
            .languages(&[
                "pb", "ar", "bg", "cs", "da", "de", "el", "en", "fi", "fr", "hu", "it", "ja", "ko", "nl", "pl", "pt", "ro", "ru", "es", "sv", "tr", "uk", "zh",
            ])
            .kinds(BOTH)
            .hashes(&["opensubtitles"])
            .hash_verifiable()
            .read_posts(&["^/v1\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(hash) = video.hashes.get("opensubtitles") else { return Ok(Vec::new()) };
        let token = self.login(cx).await?;
        let mut codes: Vec<&str> = languages.iter().map(|l| opensubtitles_code(&l.language)).collect();
        codes.sort();
        codes.dedup();
        let imdb = video.imdb_id.clone().unwrap_or_else(|| "*".into());
        cx.pace(SEARCH_THROTTLE).await;
        let params = format!(
            "<handle>{}</handle><movieHash>{hash}</movieHash><movieSize>{}</movieSize><languageId>{}</languageId><imdbId>{}</imdbId>",
            xml_escape(&token),
            video.size,
            codes.join(","),
            xml_escape(&imdb)
        );
        let text = self.call(cx, "searchSubtitles", &params).await?;
        let doc = roxmltree::Document::parse(&text).map_err(|e| cx.parse_error(e))?;
        let Some(result) = doc.descendants().find(|n| n.tag_name().name() == "result") else {
            return Ok(Vec::new());
        };
        if child_text(result, "status") != "OK" {
            // Also what a sign-in the service no longer knows gets: the next search signs in
            // afresh.
            cx.forget("token").await;
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for item in doc.descendants().filter(|n| n.tag_name().name() == "item") {
            let Some(language) = from_opensubtitles_code(&child_text(item, "subLang")) else { continue };
            let Some(lang) = asked(languages, language.code2) else { continue };
            let name = child_text(item, "subName");
            let link = child_text(item, "subDownloadLink");
            let mut matches = vec!["hash"];
            matches.extend(if video.is_episode() {
                &["title", "series", "season", "episode", "year"][..]
            } else {
                &["title", "year"][..]
            });
            let mut found = Found::new("bsplayer", child_text(item, "subID"), lang)
                .release(name)
                .link(link.clone())
                .matched(&matches)
                .data(json!({ "url": link, "format": child_text(item, "subFormat") }));
            found.hash_verifiable = true;
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let req = cx.get(&found.data_str("url"))?.header("User-Agent", "Mozilla/4.0 (compatible; Synapse)");
        let bytes = cx.bytes_of(req).await?;
        if bytes == b"500" {
            return Err(cx.err(ProviderErrorKind::ServiceUnavailable, "error 500 on the server"));
        }
        // The file comes gzipped.
        crate::archive::unpack_whole(flate2::read::GzDecoder::new(bytes.as_slice())).map_err(|e| {
            cx.err(ProviderErrorKind::SubtitleUnavailable, format!("the download could not be unpacked: {e}"))
        })
    }

    async fn test(&self, cx: &Cx) -> PResult<String> {
        cx.forget("token").await;
        self.login(cx).await?;
        Ok("BSPlayer's server answered and signed in".into())
    }
}
