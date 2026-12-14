//! IPTorrents: a private general tracker, searched through its browse page with a browser
//! cookie and the user agent it was taken with.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use mediarr_http::Url;
use regex::Regex;
use serde_json::json;

use super::common::{
    ACCEPT_HTML, Describe, Modes, Page, Q, Q_IMDB, QueryString, Secret, TV_Q_SEASON_EP_IMDB, absolute,
    category_map, cookie_field, imdb_of, must, page_request, peers, time_ago, torrent_info, tv_search_string,
    user_agent_field,
};
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, cleanup, filter_by_query,
};
use crate::model::Release;
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util::{bytes, coerce_int};
use crate::search::{SearchQuery, SearchType};
use crate::service::{FieldOption, SchemaField};

const LINKS: &[&str] = &[
    "https://iptorrents.com/",
    "https://iptorrents.me/",
    "https://nemo.iptorrents.com/",
    "https://ipt.getcrazy.me/",
    "https://ipt.findnemo.net/",
    "https://ipt.beelyrics.net/",
    "https://ipt.venom.global/",
    "https://ipt.workisboring.net/",
    "https://ipt.lol/",
    "https://ipt.cool/",
    "https://ipt.world/",
    "https://ipt.octopus.town/",
];

fn categories() -> CategoryMap {
    category_map(&[
        ("72", 2000, Some("Movies")),
        ("87", 2060, Some("Movie/3D")),
        ("77", 2030, Some("Movie/480p")),
        ("101", 2045, Some("Movie/4K")),
        ("89", 2040, Some("Movie/BD-R")),
        ("90", 2030, Some("Movie/BD-Rip")),
        ("96", 2030, Some("Movie/Cam")),
        ("6", 2070, Some("Movie/DVD-R")),
        ("48", 2050, Some("Movie/HD/Bluray")),
        ("54", 2000, Some("Movie/Kids")),
        ("62", 2030, Some("Movie/MP4")),
        ("38", 2010, Some("Movie/Non-English")),
        ("68", 2000, Some("Movie/Packs")),
        ("20", 2080, Some("Movie/Web-DL")),
        ("7", 2030, Some("Movie/Xvid")),
        ("100", 2000, Some("Movie/x265")),
        ("73", 5000, Some("TV")),
        ("26", 5080, Some("TV/Documentaries")),
        ("55", 5060, Some("Sports")),
        ("78", 5030, Some("TV/480p")),
        ("23", 5040, Some("TV/BD")),
        ("24", 5030, Some("TV/DVD-R")),
        ("25", 5030, Some("TV/DVD-Rip")),
        ("66", 5030, Some("TV/Mobile")),
        ("82", 5020, Some("TV/Non-English")),
        ("65", 5000, Some("TV/Packs")),
        ("83", 5020, Some("TV/Packs/Non-English")),
        ("79", 5030, Some("TV/SD/x264")),
        ("22", 5010, Some("TV/Web-DL")),
        ("5", 5040, Some("TV/x264")),
        ("99", 5040, Some("TV/x265")),
        ("4", 5030, Some("TV/Xvid")),
        ("74", 1000, Some("Games")),
        ("2", 1090, Some("Games/Mixed")),
        ("47", 1010, Some("Games/Nintendo DS")),
        ("43", 4020, Some("Games/PC-ISO")),
        ("45", 4050, Some("Games/PC-Rip")),
        ("71", 1080, Some("Games/PS3")),
        ("50", 1030, Some("Games/Wii")),
        ("44", 1050, Some("Games/Xbox-360")),
        ("75", 3000, Some("Music")),
        ("3", 3010, Some("Music/Audio")),
        ("80", 3040, Some("Music/Flac")),
        ("93", 3000, Some("Music/Packs")),
        ("37", 3020, Some("Music/Video")),
        ("21", 3020, Some("Podcast")),
        ("76", 8000, Some("Other/Miscellaneous")),
        ("60", 5070, Some("Anime")),
        ("1", 4010, Some("Appz")),
        ("86", 4010, Some("Appz/Non-English")),
        ("64", 3030, Some("AudioBook")),
        ("35", 7000, Some("Books")),
        ("102", 7000, Some("Books/Non-English")),
        ("94", 7030, Some("Books/Comics")),
        ("95", 7050, Some("Books/Educational")),
        ("98", 8000, Some("Other/Fonts")),
        ("69", 4030, Some("Appz/Mac")),
        ("92", 7010, Some("Books/Magazines & Newspapers")),
        ("58", 4040, Some("Appz/Mobile")),
        ("36", 8000, Some("Other/Pics/Wallpapers")),
        ("88", 6000, Some("\u{58}XX")),
        ("85", 6070, Some("\u{58}XX/Magazines")),
        ("8", 6000, Some("\u{58}XX/Movie")),
        ("81", 6000, Some("\u{58}XX/Movie/0Day")),
        ("91", 6050, Some("\u{58}XX/Packs")),
        ("84", 6060, Some("\u{58}XX/Pics/Wallpapers")),
    ])
}

fn info() -> IndexerInfo {
    torrent_info(Describe {
        name: "IPTorrents",
        description: "IPTorrents (IPT) is a Private Torrent Tracker for 0DAY / GENERAL.",
        language: "en-US",
        links: LINKS,
        modes: Modes { tv: TV_Q_SEASON_EP_IMDB, movie: Q_IMDB, music: Q, book: Q },
        categories: categories(),
        pagination: true,
    })
}

const SORTS: [(&str, &str); 6] =
    [("0", "Default"), ("1", "Seeders"), ("2", "Leechers"), ("3", "Snatches"), ("4", "Size"), ("5", "Name")];

fn fields() -> Vec<SchemaField> {
    vec![
        cookie_field(),
        user_agent_field(),
        SchemaField::new("freeLeechOnly", "Freeleech Only", "checkbox", json!(false))
            .help("Search freeleech releases only"),
        SchemaField::new("searchSortBy", "Search Sort By", "select", json!(0))
            .help("Select the order in which to sort search results")
            .options(
                SORTS
                    .iter()
                    .map(|(value, name)| FieldOption {
                        value: (*value).to_string(),
                        name: (*name).to_string(),
                    })
                    .collect(),
            ),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("cookie", "Cookie"), ("userAgent", "Cookie User-Agent")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(IpTorrents {
        info: info(),
        cookie: Secret(settings.text("cookie")),
        user_agent: settings.opt_text("userAgent"),
        free_leech_only: settings.bool("freeLeechOnly"),
        sort_by: settings.int("searchSortBy").unwrap_or(0),
        base_url: settings.base_url,
    }))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "IPTorrents", info, fields, validate, build }
}

#[derive(Debug)]
struct IpTorrents {
    info: IndexerInfo,
    base_url: String,
    cookie: Secret,
    user_agent: Option<String>,
    free_leech_only: bool,
    sort_by: i64,
}

impl IpTorrents {
    fn search_request(&self, term: &str, query: &SearchQuery, imdb_id: Option<&str>) -> IndexerRequest {
        let mut qc = QueryString::new();
        for cat in self.info.categories.to_tracker(&query.categories, false) {
            qc.add(&cat, "");
        }
        if self.free_leech_only {
            qc.add("free", "on");
        }
        if !query.is_rss() {
            let order = match self.sort_by {
                1 => Some("seeders"),
                2 => Some("leechers"),
                3 => Some("completed"),
                4 => Some("size"),
                5 => Some("name"),
                _ => None,
            };
            if let Some(order) = order {
                qc.add("o", order);
            }
        }
        if let Some(imdb) = imdb_id.filter(|i| !i.trim().is_empty()) {
            // The site searches with Sphinx, which knows boolean operators and grouping.
            qc.add("q", &format!("+({imdb})"));
            qc.add("qf", "all");
        }
        if !term.trim().is_empty() {
            qc.add("q", &format!("+({term})"));
        }
        if let (Some(limit), Some(offset)) = (query.limit.filter(|l| *l > 0), query.offset.filter(|o| *o > 0))
        {
            qc.add("p", &(offset / limit + 1).to_string());
        }
        let mut url = format!("{}t", self.base_url);
        if !qc.is_empty() {
            url = format!("{url}?{}", qc.encode());
        }
        let mut req = page_request(&url, ACCEPT_HTML);
        if let Some(ua) = &self.user_agent {
            req.set_header("User-Agent", ua);
        }
        IndexerRequest::new(req)
    }

    fn parse_page(&self, text: &str, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        let page = Page::parse(text);
        let root = page.root();
        let headers: Vec<String> = page
            .all(root, "table[id=\"torrents\"] > thead > tr > th")?
            .into_iter()
            .map(|th| page.text(th).trim().to_string())
            .collect();
        let column = |name: &str, default: Option<usize>| headers.iter().position(|h| h == name).or(default);
        let size_index = column("Sort by size", Some(5));
        let files_index = column("Sort by files", None);

        let mut releases = Vec::new();
        for row in page.all(root, "table[id=\"torrents\"] > tbody > tr")? {
            // A row without a title link is the "no results" row.
            let Some(title_link) = page.first(row, "a.hv")? else { continue };
            let title = clean_title(&page.text(title_link));
            let details = absolute(&format!(
                "{}{}",
                self.base_url,
                page.attr(title_link, "href").unwrap_or("").trim_start_matches('/')
            ));
            let href =
                must(page.first_attr(row, "a[href^=\"/download.php/\"]", "href")?, "The download link")?;
            let link = absolute(&format!("{}{}", self.base_url, href.trim_start_matches('/')));

            let sub = must(page.first_text(row, "div.sub")?, "The description line")?;
            let parts: Vec<&str> = sub.split('|').collect();
            let when = parts.last().copied().unwrap_or("").split(" by ").next().unwrap_or("");
            let publish_date = time_ago(when, now)?;
            let description =
                if parts.len() > 1 { format!("Tags: {}", parts[0].trim()) } else { String::new() };

            let Some(icon) = page.first(row, "td:nth-of-type(1) a[href^=\"?\"]")? else {
                return Err(IndexerError::Config(
                    "Please, change the 'Torrents - Category column' option to 'Icons' in the website Settings. Wait a minute (cache) and then try again."
                        .into(),
                ));
            };
            let cat = page.attr(icon, "href").map(|h| h.strip_prefix('?').unwrap_or(h)).unwrap_or("");

            let cells = page.children(row);
            let cell_text = |index: Option<usize>| -> Result<String, IndexerError> {
                let index = must(index, "A column")?;
                Ok(page.text(must(cells.get(index).copied(), &format!("Column {index}"))?))
            };
            let size = bytes(&cell_text(size_index)?);
            let files = match files_index {
                Some(i) => coerce_int(&cell_text(Some(i))?.replace("Go to files", "")),
                None => None,
            };
            let base_index = if cells.len() == 10 { 7 } else { 6 };
            let grabs = coerce_int(&cell_text(column("Sort by snatches", Some(base_index)))?);
            let seeders = coerce_int(&cell_text(column("Sort by seeders", Some(base_index + 1)))?);
            let leechers = coerce_int(&cell_text(column("Sort by leechers", Some(base_index + 2)))?);

            releases.push(Release {
                guid: Some(details.clone()),
                download_url: Some(link),
                info_url: Some(details),
                title: Some(title),
                description: Some(description).filter(|d| !d.is_empty()),
                categories: self.info.categories.from_tracker(cat),
                size,
                files,
                grabs,
                seeders,
                peers: peers(seeders, leechers),
                publish_date: Some(publish_date),
                download_volume_factor: Some(if page.first(row, "span.free")?.is_some() { 0.0 } else { 1.0 }),
                upload_volume_factor: Some(1.0),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(1_209_600),
                ..Release::default()
            });
        }
        Ok(releases)
    }
}

/// Drops characters that crop up in some titles, request markers, and a language tag in
/// brackets in front of an anime release name.
fn clean_title(title: &str) -> String {
    static INVALID: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"[\x00-\x08\x0A-\x1F\x{0100}-\x{10FFFF}]").unwrap_or_else(|e| panic!("{e}"))
    });
    static REQUEST: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)[\(\[\{]REQ(UEST(ED)?)?[\)\]\}]").unwrap_or_else(|e| panic!("{e}"))
    });
    static LANGUAGE: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(?i)^\[[a-z0-9 ._-]+\][-._ ](?P<title>.*-[a-z0-9]+)$").unwrap_or_else(|e| panic!("{e}"))
    });
    let title = INVALID.replace_all(title, "");
    let title = REQUEST.replace_all(&title, "");
    let title = LANGUAGE.replace(&title, "${title}");
    title.trim_matches(|c| c == ' ' || c == '-' || c == ':').to_string()
}

#[async_trait]
impl Indexer for IpTorrents {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let request = match query.kind {
            SearchType::Movie => self.search_request(query.term(), query, imdb_of(query).as_deref()),
            SearchType::Tv => {
                let mut term = tv_search_string(query);
                if query.season.is_some_and(|s| s > 0)
                    && query.episode.as_deref().is_none_or(|e| e.trim().is_empty())
                {
                    term.push('*');
                }
                self.search_request(term.trim(), query, imdb_of(query).as_deref())
            }
            SearchType::Search | SearchType::Music | SearchType::Book => {
                self.search_request(&query.sanitized_term(), query, None)
            }
        };
        Ok(vec![vec![vec![request]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let text = response.text(encoding_rs::UTF_8);
        if !text.contains("lout.php") {
            return Err(IndexerError::Auth("IPTorrents authentication with cookies failed.".into()));
        }
        self.parse_page(&text, now)
    }

    fn cookies(&self) -> Option<String> {
        Some(self.cookie.0.clone()).filter(|c| !c.trim().is_empty())
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    async fn download_request(&self, session: &Session, link: &Url) -> Result<HttpRequest, IndexerError> {
        let mut req = HttpRequest::get(link.as_str());
        req.cookies = self.cookies().or_else(|| session.cookies.clone());
        if let Some(ua) = &self.user_agent {
            req.set_header("User-Agent", ua);
        }
        Ok(req)
    }

    fn cleanup(&self, releases: Vec<Release>, query: &SearchQuery) -> Vec<Release> {
        filter_by_query(cleanup(self.info.protocol, releases), query)
    }
}
