//! Titlovi.com: subtitles for the languages of former Yugoslavia, through its Kodi API.

use std::time::Duration;

use serde_json::{Value, json};

use super::util::{fix_line_ending, jarr, jint, jstr, re};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo, SubtitleProviderField as F};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::{Language, SubLang};
use crate::video::{Video, sanitize, sanitize_release_group};

#[derive(Debug)]
pub struct Titlovi;

const API: &str = "https://kodi.titlovi.com/api/subtitles";
const CACHE: Duration = Duration::from_secs(3 * 3600);

fn to_titlovi(code2: &str) -> Option<&'static str> {
    Some(match code2 {
        "bs" => "Bosanski",
        "en" => "English",
        "hr" => "Hrvatski",
        "mk" => "Makedonski",
        "sr" => "Srpski",
        "sl" => "Slovenski",
        _ => return None,
    })
}

fn from_titlovi(name: &str) -> Option<Language> {
    Language::from_code2(match name {
        "Bosanski" => "bs",
        "English" => "en",
        "Hrvatski" => "hr",
        "Makedonski" => "mk",
        "Srpski" | "Cirilica" => "sr",
        "Slovenski" => "sl",
        _ => return None,
    })
}

fn naming(title: &str) -> String {
    let fixed = match title {
        "DC's Legends of Tomorrow" => "Legends of Tomorrow",
        "Marvel's Jessica Jones" => "Jessica Jones",
        other => other,
    };
    sanitize(fixed)
}

impl Titlovi {
    /// The sign-in token and user id, kept until the expiry the API gives.
    async fn token(&self, cx: &Cx, fresh: bool) -> PResult<(String, String)> {
        if !fresh
            && let Some(saved) = cx.recall("token").await.and_then(|t| serde_json::from_str::<Value>(&t).ok())
        {
            let expires = chrono::DateTime::parse_from_rfc3339(&jstr(&saved, "expires")).ok();
            if expires.is_some_and(|e| e > chrono::Utc::now()) {
                return Ok((jstr(&saved, "token"), jstr(&saved, "user")));
            }
        }
        let (user, pass) = (cx.text("username"), cx.text("password"));
        if user.is_empty() || pass.is_empty() {
            return Err(cx.config_error("Username and password must be specified"));
        }
        let req = cx.post(&format!("{API}/gettoken"))?.browser().query(&[
            ("username", user.as_str()),
            ("password", pass.as_str()),
            ("json", "True"),
        ]);
        let response = cx.send_any(req).await?;
        match response.status().as_u16() {
            200 => {}
            401 => {
                return Err(cx.err(
                    ProviderErrorKind::Authentication,
                    "API login returned 403 Forbidden. Account not verified/API disabled.",
                ));
            }
            s => {
                return Err(cx.err(
                    ProviderErrorKind::ServiceUnavailable,
                    format!("Titlovi sign-in returned HTTP {s}"),
                ));
            }
        }
        let body: Value = serde_json::from_str(&response.text().await.map_err(|e| cx.transport_error(e))?)
            .map_err(|e| cx.parse_error(e))?;
        let token = jstr(&body, "Token");
        let user_id =
            body.get("UserId").map(|v| v.to_string().trim_matches('"').to_string()).unwrap_or_default();
        let expires = jstr(&body, "ExpirationDate");
        let expires = chrono::DateTime::parse_from_rfc3339(&expires)
            .map(|d| d.with_timezone(&chrono::Utc))
            .or_else(|_| {
                chrono::NaiveDateTime::parse_from_str(&expires, "%Y-%m-%dT%H:%M:%S%.f").map(|d| d.and_utc())
            })
            .unwrap_or_else(|_| chrono::Utc::now() + chrono::Duration::hours(1));
        cx.remember(
            "token",
            json!({ "token": token, "user": user_id, "expires": expires.to_rfc3339() }).to_string(),
        )
        .await;
        Ok((token, user_id))
    }

    async fn page(&self, cx: &Cx, params: &[(&str, String)]) -> PResult<Value> {
        let key = format!(
            "search:{}",
            params
                .iter()
                .filter(|(k, _)| *k != "token" && *k != "userid")
                .map(|(k, v)| format!("{k}={v}"))
                .collect::<Vec<_>>()
                .join("&")
        );
        if let Some(saved) = cx.recall_fresh(&key, CACHE).await.and_then(|t| serde_json::from_str(&t).ok()) {
            return Ok(saved);
        }
        let response = cx.send_any(cx.get(&format!("{API}/search"))?.browser().query(params)).await?;
        match response.status().as_u16() {
            200 => {}
            429 => return Err(cx.err(ProviderErrorKind::TooManyRequests, "Too many requests")),
            401 => {
                cx.forget("token").await;
                return Err(cx.err(
                    ProviderErrorKind::Authentication,
                    "API search returned 403 Forbidden. Account not verified/API disabled.",
                ));
            }
            s => return Err(cx.err(ProviderErrorKind::Other, format!("Titlovi search returned HTTP {s}"))),
        }
        let text = response.text().await.map_err(|e| cx.transport_error(e))?;
        let value: Value = serde_json::from_str(&text).map_err(|e| cx.parse_error(e))?;
        cx.remember_fresh(&key, text).await;
        Ok(value)
    }
}

#[async_trait::async_trait]
impl Provider for Titlovi {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("titlovi", "Titlovi", "https://titlovi.com")
            .describe("Bosnian, Croatian, English, Macedonian, Serbian and Slovenian Subtitles Provider")
            .languages(&["bs", "en", "hr", "mk", "sr", "sl"])
            .kinds(BOTH)
            .fields(vec![F::text("username", "Username"), F::password("password", "Password")])
            .read_posts(&["^/api/subtitles/gettoken$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let langs: Vec<&str> = languages
            .iter()
            .filter_map(|l| to_titlovi(l.language.code2))
            .collect::<std::collections::BTreeSet<_>>()
            .into_iter()
            .collect();
        if langs.is_empty() {
            return Ok(Vec::new());
        }
        let (token, user) = self.token(cx, false).await?;
        let title = naming(&video.title);
        let mut params: Vec<(&str, String)> = vec![("query", title.clone()), ("lang", langs.join("|"))];
        let (season, episode) = (video.season, video.episode);
        let is_episode = video.is_episode() && season.is_some() && episode.is_some();
        if is_episode {
            params.push(("season", season.unwrap_or(0).to_string()));
        }
        if let Some(imdb) = &video.imdb_id {
            params.push(("imdbID", imdb.clone()));
        }
        params.extend([("token", token), ("userid", user), ("json", "True".to_string())]);
        let first = match self.page(cx, &params).await {
            Err(e) if e.kind == ProviderErrorKind::Authentication => {
                let (token, user) = self.token(cx, true).await?;
                params.retain(|(k, _)| *k != "token" && *k != "userid");
                params.extend([("token", token), ("userid", user)]);
                self.page(cx, &params).await?
            }
            other => other?,
        };
        let mut results: Vec<Value> = jarr(&first, "SubtitleResults").to_vec();
        let pages = jint(&first, "PagesAvailable").unwrap_or(1);
        for page in 2..(pages + 1).min(4) {
            let mut p = params.clone();
            p.push(("pg", page.to_string()));
            let more = jarr(&self.page(cx, &p).await?, "SubtitleResults").to_vec();
            if more.is_empty() {
                break;
            }
            results.extend(more);
        }
        let title_re = re(r"^(?P<title>.+?)(?: [Aa][Kk][Aa] (?P<altitle>.+))?$");
        let mut out = Vec::new();
        for sub in results {
            let Some(language) = from_titlovi(&jstr(&sub, "Lang")) else { continue };
            let Some(lang) = super::util::asked_as(languages, &language, false, false) else { continue };
            let full_title = jstr(&sub, "Title");
            let Some(c) = title_re.captures(&full_title) else { continue };
            let name = c["title"].to_string();
            let alt = c.name("altitle").map(|m| m.as_str().to_string()).unwrap_or_default();
            let sub_season = jint(&sub, "Season").map(|s| s as i32);
            let sub_episode = jint(&sub, "Episode").map(|e| e as i32);
            let mut pack = false;
            if is_episode {
                if season.is_some() && season != sub_season {
                    continue;
                }
                if episode.is_some() && episode != sub_episode && sub_episode != Some(0) {
                    continue;
                }
                pack = sub_episode == Some(0);
            }
            let year = jint(&sub, "Year").map(|y| y as i32);
            let release = jstr(&sub, "Release");
            let named = sanitize(&name) == naming(&video.title) || sanitize(&alt) == naming(&video.title);
            let mut matches = Vec::new();
            if is_episode {
                if named {
                    matches.push("series");
                }
                if year.is_none() || (video.year.is_some() && video.year == year) {
                    matches.push("year");
                }
                matches.extend(["season", "episode"]);
            } else {
                if named {
                    matches.push("title");
                }
                if video.year.is_some() && video.year == year {
                    matches.push("year");
                }
            }
            if let Some(group) = &video.release_group
                && sanitize_release_group(&release).contains(&sanitize_release_group(group))
            {
                matches.push("release_group");
            }
            let id = sub.get("Id").map(|v| v.to_string().trim_matches('"').to_string()).unwrap_or_default();
            let link = jstr(&sub, "Link");
            out.push(
                Found::new("titlovi", id, lang)
                    .release(release)
                    .link(link.clone())
                    .matched(&matches)
                    .data(json!({ "url": link, "pack": pack, "season": sub_season, "episode": episode, "cyrillic": jstr(&sub, "Lang") == "Cirilica" })),
            );
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let response =
            cx.send_any(cx.get(&found.data_str("url"))?.browser().timeout(Duration::from_secs(10))).await?;
        match response.status().as_u16() {
            429 => return Err(cx.err(ProviderErrorKind::TooManyRequests, "Too many requests")),
            401 => {
                return Err(cx.err(
                    ProviderErrorKind::Authentication,
                    "API download returned 403 Forbidden. Account not verified/API disabled.",
                ));
            }
            s if !(200..300).contains(&s) => return Err(cx.status_error(response.status(), response).await),
            _ => {}
        }
        let bytes = response.bytes().await.map_err(|e| cx.transport_error(e))?.to_vec();
        if archive::kind(&bytes).is_none() {
            if crate::format::is_valid(&crate::format::encoding::decode(&bytes, None).0) {
                return Ok(bytes);
            }
            return Err(cx.err(ProviderErrorKind::Other, "Unidentified archive type"));
        }
        let members =
            archive::members(&bytes).map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?;
        if members.len() > 1 && found.data.get("pack").and_then(Value::as_bool) == Some(true) {
            let (s, e) = (
                found.data.get("season").and_then(Value::as_i64).unwrap_or(0),
                found.data.get("episode").and_then(Value::as_i64).unwrap_or(0),
            );
            let (a, b) = (format!("{s:02}x{e:02}"), format!("s{s:02}e{e:02}"));
            return members
                .into_iter()
                .find(|m| {
                    let n = m.name.to_lowercase();
                    n.contains(&a) || n.contains(&b)
                })
                .map(|m| fix_line_ending(m.data))
                .ok_or_else(|| cx.err(ProviderErrorKind::Other, "the episode is not in the season pack"));
        }
        if members.len() > 1 && found.lang().is_some_and(|l| l.language.code2 == "sr") {
            let cyrillic = found.data.get("cyrillic").and_then(Value::as_bool) == Some(true);
            let pick = members.iter().find(|m| {
                let n = m.name.to_lowercase();
                let is_cyr = n.contains(".cyr") || n.contains(".cir") || n.contains("cyr)");
                if cyrillic { is_cyr && !n.contains(".lat") } else { !is_cyr }
            });
            if let Some(m) = pick {
                return Ok(fix_line_ending(m.data.clone()));
            }
        }
        Ok(bytes)
    }
}
