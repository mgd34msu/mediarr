//! The Bulgarian sites: Subs.sab.bz, Subsunacs.net, Yavka.net (pages whose every release is an
//! archive, each subtitle file of which is offered on its own), and Bayflix and Vladoon Mooo
//! (JSON searches).

use std::collections::VecDeque;
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use super::util::{all, asked, attr, doc_all, first, jarr, jint, jstr, parse_html, re, text};
use super::{BOTH, Cx, Found, PResult, Provider, ProviderInfo};
use crate::archive;
use crate::error::ProviderErrorKind;
use crate::language::SubLang;
use crate::video::{Video, sanitize};

const ARCHIVE_CACHE: Duration = Duration::from_secs(24 * 3600);
/// The most memory the kept archives take together.
const ARCHIVE_CACHE_BYTES: usize = 32 * 1024 * 1024;

/// The archives downloaded while searching, for the download that follows. A search of a whole
/// library fetches thousands of them, so the oldest make way for new ones.
#[derive(Debug, Default)]
struct Archives {
    /// Oldest first.
    kept: VecDeque<(String, Instant, Arc<[u8]>)>,
    size: usize,
}

impl Archives {
    fn get(&self, link: &str) -> Option<Arc<[u8]>> {
        let (_, at, bytes) = self.kept.iter().find(|(kept, _, _)| kept == link)?;
        (at.elapsed() < ARCHIVE_CACHE).then(|| bytes.clone())
    }

    fn keep(&mut self, link: &str, bytes: &[u8]) {
        let size = &mut self.size;
        self.kept.retain(|(kept, at, old)| {
            let stays = kept != link && at.elapsed() < ARCHIVE_CACHE;
            if !stays {
                *size -= old.len();
            }
            stays
        });
        if bytes.len() > ARCHIVE_CACHE_BYTES {
            return;
        }
        while self.size + bytes.len() > ARCHIVE_CACHE_BYTES {
            let Some((_, _, old)) = self.kept.pop_front() else { break };
            self.size -= old.len();
        }
        self.size += bytes.len();
        self.kept.push_back((link.to_string(), Instant::now(), bytes.into()));
    }
}

static ARCHIVES: LazyLock<Mutex<Archives>> = LazyLock::new(Mutex::default);

/// A page as text: UTF-8, else Windows-1251 as the Bulgarian sites write.
fn decode(bytes: &[u8]) -> String {
    match std::str::from_utf8(bytes) {
        Ok(s) => s.to_string(),
        Err(_) => encoding_rs::WINDOWS_1251.decode(bytes).0.into_owned(),
    }
}

fn fix_naming(title: &str, episode: bool) -> String {
    let fixes: &[(&str, &str)] = if episode {
        &[
            ("Marvel's Daredevil", "Daredevil"),
            ("Marvel's Luke Cage", "Luke Cage"),
            ("Marvel's Iron Fist", "Iron Fist"),
            ("Marvel's Jessica Jones", "Jessica Jones"),
            ("DC's Legends of Tomorrow", "Legends of Tomorrow"),
            ("Doctor Who (2005)", "Doctor Who"),
            ("Star Trek: Deep Space Nine", "Star Trek DS9"),
            ("Star Trek: The Next Generation", "Star Trek TNG"),
            ("Superman & Lois", "Superman and Lois"),
        ]
    } else {
        &[
            ("Back to the Future Part III", "Back to the Future 3"),
            ("Back to the Future Part II", "Back to the Future 2"),
            ("Bill & Ted Face the Music", "Bill Ted Face the Music"),
        ]
    };
    fixes
        .iter()
        .find(|(from, _)| title.eq_ignore_ascii_case(from))
        .map(|(_, to)| to.to_string())
        .unwrap_or_else(|| title.to_string())
}

/// A title as Subs.sab.bz and Subsunacs are asked for it: cleaned up, but with its
/// apostrophes, which their titles have.
fn search_title(title: &str) -> String {
    // A character that cleaning leaves alone holds the apostrophe's place.
    sanitize(&title.replace(['\'', '’'], "\u{1}")).replace('\u{1}', "'")
}

fn ascii(text: &str) -> String {
    use unicode_normalization::UnicodeNormalization;
    text.nfkd().filter(|c| c.is_ascii()).collect::<String>().trim().to_string()
}

/// What a listing row says about a release.
#[derive(Debug, Clone, Default)]
struct Listing {
    link: String,
    title: String,
    notes: String,
    year: Option<i32>,
    uploader: Option<String>,
    fps: Option<f64>,
    num_cds: Option<i64>,
    imdb: Option<String>,
    form: Vec<(String, String)>,
}

fn stem_upper(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    let stem = base.rsplit_once('.').map(|(s, _)| s).unwrap_or(base);
    re(r"\[\w+\]$").replace(stem, "").trim().to_uppercase()
}

/// Archive bytes kept between search and download.
async fn archive_bytes(
    cx: &Cx,
    link: &str,
    fetch: impl std::future::Future<Output = PResult<Vec<u8>>>,
) -> PResult<Vec<u8>> {
    let key = format!("{}:{link}", cx.key);
    let kept = ARCHIVES.lock().unwrap_or_else(|e| e.into_inner()).get(&key);
    if let Some(bytes) = kept {
        return Ok(bytes.to_vec());
    }
    let bytes = fetch.await?;
    if archive::kind(&bytes).is_some() {
        ARCHIVES.lock().unwrap_or_else(|e| e.into_inner()).keep(&key, &bytes);
    }
    Ok(bytes)
}

fn subtitle_members(bytes: &[u8], allow_txt: bool) -> Vec<archive::Member> {
    let readme = re(r"(?i)subsunacs\.net|танете част|прочети|^read ?me|procheti");
    let mut members: Vec<archive::Member> = archive::members(bytes)
        .unwrap_or_default()
        .into_iter()
        .filter(|m| {
            let lower = m.name.to_lowercase();
            lower.ends_with(".srt")
                || lower.ends_with(".sub")
                || (allow_txt
                    && lower.ends_with(".txt")
                    && !readme.is_match(m.name.rsplit('/').next().unwrap_or_default()))
        })
        .collect();
    members.sort_by(|a, b| a.name.cmp(&b.name));
    members
}

/// One find per subtitle file of a release's archive.
fn finds(
    key: &str,
    listing: &Listing,
    members: &[archive::Member],
    lang: SubLang,
    video: &Video,
    single_needs_one_cd: bool,
) -> Vec<Found> {
    let single = members.len() == 1 && (!single_needs_one_cd || listing.num_cds == Some(1));
    let video_stem = stem_upper(&video.file_name());
    members
        .iter()
        .map(|m| {
            let mut matches: Vec<&str> = Vec::new();
            if stem_upper(&m.name) == video_stem
                || (single && listing.notes.to_uppercase().contains(&video_stem))
            {
                matches.push("hash");
            }
            if listing.year.is_some() && listing.year == video.year {
                matches.push("year");
            }
            if let (Some(imdb), true) = (&listing.imdb, video.is_movie()) {
                if video.imdb_id.as_ref() == Some(imdb) {
                    matches.extend(["imdb_id", "title"]);
                }
            } else if let Some(imdb) = &listing.imdb
                && (video.series_imdb_id.as_ref() == Some(imdb) || video.imdb_id.as_ref() == Some(imdb))
            {
                matches.extend(["series_imdb_id", "series"]);
            }
            let mut release = m.name.clone();
            if let Some(fps) = listing.fps {
                release = format!("{release} [{fps:.3}]");
            }
            let mut found = Found::new(key, format!("{}{}", listing.link, m.name), lang)
                .release(listing.title.clone())
                .release(release)
                .link(listing.link.clone())
                .uploader(listing.uploader.clone().unwrap_or_default())
                .matched(&matches)
                .fps(listing.fps)
                .data(json!({ "link": listing.link, "filename": m.name, "form": listing.form }));
            let multi_cd = listing.num_cds.is_some_and(|n| n > 1) || re(r"(?i)\bcd\s*\d").is_match(&m.name);
            if video.is_movie() && multi_cd {
                found.matches.clear();
                found.own_matches = true;
            }
            found
        })
        .collect()
}

fn member_named(cx: &Cx, bytes: &[u8], name: &str) -> PResult<Vec<u8>> {
    archive::members(bytes)
        .map_err(|e| cx.err(ProviderErrorKind::SubtitleUnavailable, e))?
        .into_iter()
        .find(|m| m.name == name)
        .map(|m| super::util::fix_line_ending(m.data))
        .ok_or_else(|| cx.err(ProviderErrorKind::Other, format!("{name} is no longer in the archive")))
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SubsSabBz;

impl SubsSabBz {
    async fn fetch(&self, cx: &Cx, link: &str) -> PResult<Vec<u8>> {
        archive_bytes(cx, link, async {
            cx.bytes_of(cx.get(link)?.browser().header("Referer", "http://subs.sab.bz/index.php?")).await
        })
        .await
    }

    fn listings(page: &str, video: &Video) -> Vec<Listing> {
        let html = parse_html(page);
        let mut out = Vec::new();
        for row in doc_all(&html, "tr.subs-row").into_iter().take(25) {
            let Some(element) = first(row, "td.c2field a") else { continue };
            let Some(link) = attr(element, "href") else { continue };
            let notes = re(r"ddrivetip\('<div.*/></div>(.*)','#[0-9]+'\)")
                .replace(&attr(element, "onmouseover").unwrap_or_default(), "$1")
                .to_string();
            let year = element
                .next_sibling()
                .and_then(|n| {
                    n.value()
                        .as_text()
                        .map(|t| t.trim().trim_matches(|c| c == '(' || c == ')' || c == ' ').to_string())
                })
                .and_then(|y| y.parse().ok());
            let tds = all(row, "td");
            let cell = |i: usize| tds.get(i).map(|t| text(*t));
            let imdb = tds
                .get(9)
                .and_then(|t| first(*t, "a"))
                .and_then(|a| attr(a, "href"))
                .and_then(|h| re(r"imdb.com/title/(tt\d+)/?$").captures(&h).map(|c| c[1].to_string()));
            let video_imdb = video
                .imdb_id
                .clone()
                .or_else(|| if video.is_episode() { video.series_imdb_id.clone() } else { None });
            if let (Some(v), Some(i)) = (&video_imdb, &imdb)
                && v != i
            {
                continue;
            }
            out.push(Listing {
                link,
                title: text(element),
                notes,
                year,
                uploader: cell(8),
                fps: cell(7).and_then(|f| f.parse().ok()),
                num_cds: cell(6).and_then(|n| n.parse().ok()),
                imdb,
                form: Vec::new(),
            });
        }
        out
    }
}

#[async_trait::async_trait]
impl Provider for SubsSabBz {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subssabbz", "Subs.sab.bz", "http://subs.sab.bz")
            .describe("Bulgarian Subtitles Provider")
            .languages(&["bg", "en"])
            .kinds(BOTH)
            .read_posts(&["^/index\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut title = ascii(&search_title(&fix_naming(&video.title, video.is_episode())));
        if title.is_empty() {
            title =
                video.alternative_titles.iter().map(|t| ascii(t)).find(|t| !t.is_empty()).unwrap_or_default();
        }
        if title.is_empty() {
            return Ok(Vec::new());
        }
        let mut out = Vec::new();
        for code in ["bg", "en"] {
            let Some(lang) = asked(languages, code) else { continue };
            let year = if video.is_movie() {
                video.year.map(|y| y.to_string()).unwrap_or_default()
            } else {
                String::new()
            };
            let params = [
                ("act", "search".to_string()),
                ("movie", title.clone()),
                ("select-language", if code == "en" { "1" } else { "2" }.to_string()),
                ("upldr", String::new()),
                ("yr", year),
                ("release", String::new()),
            ];
            let mut page = None;
            for attempt in 0..3 {
                let req = cx
                    .post("http://subs.sab.bz/index.php?")?
                    .browser()
                    .header("Referer", "http://subs.sab.bz/")
                    .query(&params)
                    .timeout(Duration::from_secs(30));
                let response = cx.send_any(req).await?;
                if response.status().as_u16() == 403 && attempt < 2 {
                    tokio::time::sleep(Duration::from_secs(10)).await;
                    continue;
                }
                if response.status().as_u16() == 200 {
                    page = Some(decode(&response.bytes().await.map_err(|e| cx.transport_error(e))?));
                }
                break;
            }
            let Some(page) = page else { continue };
            for listing in Self::listings(&page, video) {
                let Ok(bytes) = self.fetch(cx, &listing.link).await else { continue };
                let members = subtitle_members(&bytes, false);
                out.extend(finds("subssabbz", &listing, &members, lang, video, true));
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = self.fetch(cx, &found.data_str("link")).await?;
        member_named(cx, &bytes, &found.data_str("filename"))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct SubsUnacs;

impl SubsUnacs {
    async fn fetch(&self, cx: &Cx, link: &str) -> PResult<Vec<u8>> {
        archive_bytes(cx, link, async {
            cx.bytes_of(cx.get(link)?.browser().header("Referer", "https://subsunacs.net/search.php")).await
        })
        .await
    }
}

#[async_trait::async_trait]
impl Provider for SubsUnacs {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("subsunacs", "Subsunacs.net", "https://subsunacs.net")
            .describe("Bulgarian Subtitles Provider")
            .languages(&["bg", "en"])
            .kinds(BOTH)
            .read_posts(&["^/search\\.php$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let mut out = Vec::new();
        for code in ["bg", "en"] {
            let Some(lang) = asked(languages, code) else { continue };
            let title = search_title(&fix_naming(&video.title, video.is_episode()));
            let m = if video.is_episode() {
                format!("{title} {:02} {:02}", video.season.unwrap_or(0), video.episode.unwrap_or(0))
            } else {
                title
            };
            let y = if video.is_movie() {
                video.year.map(|y| y.to_string()).unwrap_or_default()
            } else {
                String::new()
            };
            let params = [
                ("m", m),
                ("l", if code == "en" { "1" } else { "0" }.to_string()),
                ("c", String::new()),
                ("y", y),
                ("action", "   Търси   ".to_string()),
                ("a", String::new()),
                ("d", String::new()),
                ("u", String::new()),
                ("g", String::new()),
                ("t", String::new()),
                ("imdbcheck", "1".to_string()),
            ];
            let req = cx
                .post("https://subsunacs.net/search.php")?
                .browser()
                .header("Referer", "https://subsunacs.net/index.php")
                .query(&params)
                .timeout(Duration::from_secs(10));
            let response = cx.send(req).await?;
            if response.status().as_u16() != 200 {
                continue;
            }
            let page = decode(&response.bytes().await.map_err(|e| cx.transport_error(e))?);
            let listings: Vec<Listing> = {
                let html = parse_html(&page);
                doc_all(&html, "tr[onmouseover]")
                    .into_iter()
                    .take(20)
                    .filter_map(|row| {
                        let element = first(row, "td.tdMovie a.tooltip")?;
                        let link = attr(element, "href")?;
                        let notes = re(r#"(<img.*)(src=")(/)(.*.jpg">)"#)
                            .replace(&attr(element, "title").unwrap_or_default(), "")
                            .to_string();
                        let year = first(row, "td.tdMovie span.smGray").map(text).and_then(|y| {
                            y.trim_matches(|c: char| c == '(' || c == ')' || c == '\u{a0}' || c == ' ')
                                .parse()
                                .ok()
                        });
                        let tds = all(row, "td");
                        let cell = |i: usize| tds.get(i).map(|t| text(*t));
                        Some(Listing {
                            link: format!("https://subsunacs.net{link}"),
                            title: text(element),
                            notes,
                            year,
                            uploader: cell(5),
                            fps: cell(2).and_then(|f| f.parse().ok()),
                            num_cds: cell(1).and_then(|n| n.parse().ok()),
                            ..Listing::default()
                        })
                    })
                    .collect()
            };
            for listing in listings {
                let Ok(bytes) = self.fetch(cx, &listing.link).await else { continue };
                let members = subtitle_members(&bytes, true);
                out.extend(finds("subsunacs", &listing, &members, lang, video, true));
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let bytes = self.fetch(cx, &found.data_str("link")).await?;
        member_named(cx, &bytes, &found.data_str("filename"))
    }
}

// ---------------------------------------------------------------------------------------------

#[derive(Debug)]
pub struct YavkaNet;

impl YavkaNet {
    /// The archive behind a subtitle page: its download form, sent back.
    async fn fetch(&self, cx: &Cx, link: &str, form: &[(String, String)]) -> PResult<Vec<u8>> {
        archive_bytes(cx, link, async {
            for _ in 0..5 {
                tokio::time::sleep(Duration::from_secs(1)).await;
                let req = cx.post(link)?.browser().header("referer", link).form(form);
                let bytes = cx.bytes_of(req).await?;
                if !bytes.is_empty() {
                    return Ok(bytes);
                }
                tokio::time::sleep(Duration::from_secs(5)).await;
            }
            Err(cx.err(ProviderErrorKind::Other, "the archive came back empty"))
        })
        .await
    }

    async fn page(&self, cx: &Cx, url: &str, referer: Option<&str>) -> PResult<Option<String>> {
        for _ in 0..5 {
            let mut req = cx.get(url)?.browser().timeout(Duration::from_secs(10));
            if let Some(r) = referer {
                req = req.header("Referer", r);
            }
            let bytes = cx.bytes_of(req).await?;
            if !bytes.is_empty() {
                return Ok(Some(decode(&bytes)));
            }
            tokio::time::sleep(Duration::from_secs(5)).await;
        }
        Ok(None)
    }
}

#[async_trait::async_trait]
impl Provider for YavkaNet {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("yavkanet", "Yavka.net", "https://yavka.net")
            .describe("Bulgarian Subtitles Provider")
            .languages(&["bg", "en", "ru", "es", "it"])
            .kinds(BOTH)
            .read_posts(&["^/subs/.*$", "^/.*/$"])
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let imdb = if video.is_episode() { video.series_imdb_id.clone() } else { video.imdb_id.clone() };
        let Some(imdb) = imdb else { return Ok(Vec::new()) };
        let Some(page) =
            self.page(cx, &format!("https://yavka.net/imdb/{imdb}"), Some("https://yavka.net/")).await?
        else {
            return Ok(Vec::new());
        };
        let listings: Vec<Listing> = {
            let html = parse_html(&page);
            let rows = doc_all(&html, "tr");
            let start = rows.len().saturating_sub(50);
            rows[start..]
                .iter()
                .filter_map(|row| {
                    let element = first(*row, "a.balon, a.selector")?;
                    let link = attr(element, "href")?;
                    let notes = re(r"(?s)<p.*><img [A-z0-9='/\. :;#]*>(.*)</p>")
                        .replace(&attr(element, "content").unwrap_or_default(), "$1")
                        .to_string();
                    let year = element
                        .next_siblings()
                        .filter_map(scraper::ElementRef::wrap)
                        .find(|e| e.value().name() == "span")
                        .map(text)
                        .and_then(|y| y.trim_matches(|c| c == '(' || c == ')').parse().ok());
                    let fps = first(*row, "span[title=\"Кадри в секунда\"]")
                        .map(text)
                        .and_then(|f| f.trim().parse().ok());
                    let uploader = first(*row, "a.click").map(text);
                    Some(Listing {
                        link,
                        title: text(element),
                        notes,
                        year,
                        uploader,
                        fps,
                        ..Listing::default()
                    })
                })
                .collect()
        };
        let mut out = Vec::new();
        for code in ["bg", "en", "ru", "es", "it"] {
            let Some(lang) = asked(languages, code) else { continue };
            for listing in &listings {
                let page_url = format!("https://yavka.net{}", listing.link);
                let Some(sub_page) = self.page(cx, &page_url, None).await? else { continue };
                let form: Option<Vec<(String, String)>> = {
                    let html = parse_html(&sub_page);
                    super::util::doc_first(&html, "form[method=\"POST\"]").map(|f| {
                        all(f, "input")
                            .into_iter()
                            .filter_map(|i| Some((attr(i, "name")?, attr(i, "value").unwrap_or_default())))
                            .collect()
                    })
                };
                let Some(form) = form else { continue };
                let link = format!("{page_url}/");
                let Ok(bytes) = self.fetch(cx, &link, &form).await else { continue };
                let members = subtitle_members(&bytes, false);
                let mut l = listing.clone();
                l.link = link;
                l.form = form;
                out.extend(finds("yavkanet", &l, &members, lang, video, false));
            }
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let form: Vec<(String, String)> = found
            .data
            .get("form")
            .and_then(|f| f.as_array())
            .map(|f| {
                f.iter()
                    .filter_map(|p| Some((p.get(0)?.as_str()?.to_string(), p.get(1)?.as_str()?.to_string())))
                    .collect()
            })
            .unwrap_or_default();
        let bytes = self.fetch(cx, &found.data_str("link"), &form).await?;
        member_named(cx, &bytes, &found.data_str("filename"))
    }
}

// ---------------------------------------------------------------------------------------------

fn episode_tuple(text: &str) -> Option<(i32, i32)> {
    if let Some(c) = re(r"\b[Ss](\d{1,2})[Ee](\d{1,2})\b").captures(text) {
        return Some((c[1].parse().ok()?, c[2].parse().ok()?));
    }
    let c = re(r"\b(\d{1,2})x(\d{1,2})\b").captures(text)?;
    Some((c[1].parse().ok()?, c[2].parse().ok()?))
}

fn strings(value: &Value, key: &str) -> Vec<String> {
    match value.get(key) {
        Some(Value::String(s)) => vec![s.clone()],
        Some(Value::Array(a)) => a.iter().filter_map(|v| v.as_str().map(str::to_string)).collect(),
        _ => Vec::new(),
    }
}

#[derive(Debug)]
pub struct Bayflix;

const BAYFLIX: &str = "https://bayflix.sb";

#[async_trait::async_trait]
impl Provider for Bayflix {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("bayflix", "Bayflix", BAYFLIX)
            .describe("Bulgarian Subtitles Provider")
            .languages(&["bg"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "bg") else { return Ok(Vec::new()) };
        let req = cx
            .get(&format!("{BAYFLIX}/api/subtitles/search"))?
            .browser()
            .header("Accept", "application/json, text/plain, */*")
            .header("Referer", &format!("{BAYFLIX}/"))
            .query(&[("title", video.title.trim())])
            .timeout(Duration::from_secs(20));
        let items = cx.json_of(req).await?;
        let mut out = Vec::new();
        for item in items.as_array().map(Vec::as_slice).unwrap_or_default() {
            let date = jstr(item, "release_date");
            let year: Option<i32> = date.get(..4).and_then(|y| y.parse().ok());
            if video.is_movie()
                && let (Some(v), Some(y)) = (video.year, year)
                && (v - y).abs() > 1
            {
                continue;
            }
            let releases = strings(item, "release_name");
            let description = jstr(item, "description");
            if video.is_episode() {
                let wanted = (video.season.unwrap_or(-1), video.episode.unwrap_or(-1));
                let hit = releases.iter().any(|r| episode_tuple(r) == Some(wanted))
                    || description.lines().any(|l| episode_tuple(l) == Some(wanted));
                if !hit {
                    continue;
                }
            }
            let id = jstr(item, "_id");
            if id.is_empty() {
                continue;
            }
            let mut link = jstr(item, "subtitle_link");
            if link.is_empty() {
                link = format!("{BAYFLIX}/api/subtitles/download/{id}");
            }
            let fps = re(r"(?i)FPS:\s*([\d.]+)").captures(&description).and_then(|c| c[1].parse().ok());
            let mut matches = Vec::new();
            if video.is_movie() && year.is_some() && year == video.year {
                matches.push("year");
            }
            let shown = if releases.is_empty() { vec![jstr(item, "title")] } else { releases };
            let mut found = Found::new("bayflix", id, lang)
                .releases(shown)
                .link(link.clone())
                .matched(&matches)
                .fps(fps)
                .data(json!({ "url": link }));
            found.releases.insert(0, jstr(item, "title"));
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = found.data_str("url");
        let bytes = archive_bytes(cx, &url, async {
            cx.bytes_of(
                cx.get(&url)?
                    .browser()
                    .header("Referer", &format!("{BAYFLIX}/"))
                    .timeout(Duration::from_secs(30)),
            )
            .await
        })
        .await?;
        if archive::kind(&bytes).is_none() {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download is not an archive"));
        }
        Ok(bytes)
    }
}

#[derive(Debug)]
pub struct VladoonMooo;

const VLADOON: &str = "https://vladoon.mooo.com/subs";

#[async_trait::async_trait]
impl Provider for VladoonMooo {
    fn info(&self) -> ProviderInfo {
        ProviderInfo::new("vladoonmooo", "Vladoon Mooo", VLADOON)
            .describe("Bulgarian Subtitles Provider")
            .languages(&["bg"])
            .kinds(BOTH)
    }

    async fn search(&self, cx: &Cx, video: &Video, languages: &[SubLang]) -> PResult<Vec<Found>> {
        let Some(lang) = asked(languages, "bg") else { return Ok(Vec::new()) };
        let query = if video.is_episode() {
            format!(
                "{} S{:02}E{:02}",
                video.title.trim(),
                video.season.unwrap_or(0),
                video.episode.unwrap_or(0)
            )
        } else {
            video.title.trim().to_string()
        };
        let req = cx
            .get(&format!("{VLADOON}/search-subtitles"))?
            .browser()
            .header("Accept", "application/json")
            .header("Referer", &format!("{VLADOON}/"))
            .query(&[("q", query)])
            .timeout(Duration::from_secs(20));
        let data = cx.json_of(req).await?;
        let mut out = Vec::new();
        for item in jarr(&data, "results") {
            let kind = jstr(item, "type");
            let imdb = jstr(item, "imdb_id");
            let releases = strings(item, "release_names");
            let mut numbered = false;
            if video.is_movie() {
                if !kind.is_empty() && kind != "movie" {
                    continue;
                }
                if let Some(v) = &video.imdb_id
                    && !imdb.is_empty()
                    && *v != imdb
                {
                    continue;
                }
            } else {
                if !kind.is_empty() && kind != "tv" {
                    continue;
                }
                if let Some(v) = &video.series_imdb_id
                    && !imdb.is_empty()
                    && *v != imdb
                {
                    continue;
                }
                let season = jint(item, "season").map(|s| s as i32);
                let episode = jint(item, "episode").map(|e| e as i32);
                let wanted = (video.season.unwrap_or(-1), video.episode.unwrap_or(-1));
                // An item for the episode, or for the whole season of it.
                numbered = season.is_some()
                    && season == video.season
                    && ((episode.is_some() && episode == video.episode)
                        || jstr(item, "episode_type") == "season");
                if !numbered && !releases.iter().any(|r| episode_tuple(r) == Some(wanted)) {
                    continue;
                }
            }
            let id = jstr(item, "id");
            if id.is_empty() {
                continue;
            }
            let mut title = jstr(item, "original_title");
            if title.is_empty() {
                title = jstr(item, "title");
            }
            let mut matches = Vec::new();
            if !imdb.is_empty()
                && (video.imdb_id.as_deref() == Some(imdb.as_str())
                    || video.series_imdb_id.as_deref() == Some(imdb.as_str()))
            {
                matches.push("imdb_id");
            }
            if numbered {
                matches.extend(["season", "episode"]);
            }
            let link = format!("{VLADOON}/download/{id}");
            let shown = if releases.is_empty() { vec![title.clone()] } else { releases };
            let mut found = Found::new("vladoonmooo", id, lang)
                .releases(shown)
                .link(link.clone())
                .uploader(jstr(item, "uploaded_by"))
                .matched(&matches)
                .data(json!({ "url": link }));
            found.releases.insert(0, title);
            out.push(found);
        }
        Ok(out)
    }

    async fn download(&self, cx: &Cx, found: &Found) -> PResult<Vec<u8>> {
        let url = found.data_str("url");
        let bytes = archive_bytes(cx, &url, async {
            cx.bytes_of(
                cx.get(&url)?
                    .browser()
                    .header("Referer", &format!("{VLADOON}/"))
                    .timeout(Duration::from_secs(30)),
            )
            .await
        })
        .await?;
        if archive::kind(&bytes).is_none() {
            return Err(cx.err(ProviderErrorKind::SubtitleUnavailable, "the download is not an archive"));
        }
        Ok(bytes)
    }
}
