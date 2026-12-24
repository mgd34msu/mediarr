//! FunFile: a private general tracker, searched through its browse page after logging in with
//! a user name and password.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};

use super::common::{
    ACCEPT_HTML, Describe, Modes, Page, Q, Q_IMDB, QueryString, Secret, TV_Q_SEASON_EP_IMDB, category_map,
    imdb_of, page_request, peers, time_ago, torrent_info, tv_search_string, user_pass_fields,
};
use crate::cardigann::is_torrent;
use crate::categories::CategoryMap;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::Release;
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util::{bytes, coerce_double, coerce_int, query_argument};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

fn categories() -> CategoryMap {
    category_map(&[
        ("44", 5070, Some("Anime")),
        ("22", 4000, Some("Applications")),
        ("43", 3030, Some("Audio Books")),
        ("27", 7000, Some("Ebook")),
        ("4", 4050, Some("Games")),
        ("40", 8010, Some("Miscellaneous")),
        ("19", 2000, Some("Movies")),
        ("6", 3000, Some("Music")),
        ("31", 4040, Some("Portable")),
        ("49", 8000, Some("Tutorials")),
        ("7", 5000, Some("TV")),
    ])
}

fn info() -> IndexerInfo {
    torrent_info(Describe {
        name: "FunFile",
        description: "FunFile is a general tracker",
        language: "en-US",
        links: &["https://www.funfile.org/"],
        modes: Modes { tv: TV_Q_SEASON_EP_IMDB, movie: Q_IMDB, music: Q, book: Q },
        categories: categories(),
        pagination: false,
    })
}

fn fields() -> Vec<SchemaField> {
    user_pass_fields()
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("username", "Username"), ("password", "Password")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(FunFile {
        info: info(),
        username: settings.text("username"),
        password: Secret(settings.text("password")),
        base_url: settings.base_url,
    }))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "FunFile", info, fields, validate, build }
}

/// The site's pages and forms are in Latin-1.
const ENCODING: &encoding_rs::Encoding = encoding_rs::WINDOWS_1252;

/// The genres the site's descriptions name, as words of a lowered description.
const GENRES: [&str; 31] = [
    "action",
    "adventure",
    "animation",
    "biography",
    "comedy",
    "crime",
    "documentary",
    "drama",
    "family",
    "fantasy",
    "game-show",
    "history",
    "home_&_garden",
    "home_and_garden",
    "horror",
    "music",
    "musical",
    "mystery",
    "news",
    "reality",
    "reality-tv",
    "romance",
    "sci-fi",
    "science-fiction",
    "short",
    "sport",
    "talk-show",
    "thriller",
    "travel",
    "war",
    "western",
];

const DELIMITERS: [char; 12] = [',', ' ', '/', ')', '(', '.', ';', '[', ']', '"', '|', ':'];

/// The genres a description names.
fn genres(description: &str) -> Vec<String> {
    let lowered = description.to_lowercase().replace(" & ", "_&_").replace(" and ", "_and_");
    let words: Vec<&str> = lowered.split(DELIMITERS).map(str::trim).filter(|w| !w.is_empty()).collect();
    GENRES.iter().filter(|g| words.contains(g)).map(|g| g.replace('_', " ")).collect()
}

#[derive(Debug)]
struct FunFile {
    info: IndexerInfo,
    base_url: String,
    username: String,
    password: Secret,
}

impl FunFile {
    fn search_request(&self, term: &str, categories: &[u32], imdb: Option<&str>) -> IndexerRequest {
        let mut qc = QueryString::new();
        qc.add("cat", "0");
        qc.add("incldead", "1");
        qc.add("showspam", "1");
        qc.add("s_title", "1");
        if let Some(imdb) = imdb.filter(|i| !i.trim().is_empty()) {
            qc.set("search", imdb);
            qc.set("s_desc", "1");
        } else if !term.trim().is_empty() {
            qc.set("search", term);
        }
        for cat in self.info.categories.to_tracker(categories, false) {
            qc.set(&format!("c{cat}"), "1");
        }
        let url = format!("{}browse.php?{}", self.base_url, qc.encode());
        IndexerRequest::new(page_request(&url, ACCEPT_HTML))
    }

    fn parse_page(&self, text: &str, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        let page = Page::parse(text);
        let mut releases = Vec::new();
        for row in
            page.all(page.root(), "table.mainframe table[cellpadding=\"2\"] > tbody > tr:has(td.row3)")?
        {
            let Some(download) = page.first_attr(row, "a[href^=\"download.php\"]", "href")? else {
                return Err(IndexerError::Config(
                    "Download links not found. Make sure you can download from the website.".into(),
                ));
            };
            let details_link = page.first(row, "a[href^=\"details.php?id=\"]")?;
            let title = details_link.and_then(|a| page.attr(a, "title")).map(|t| t.trim().to_string());
            let info_url = format!(
                "{}{}",
                self.base_url,
                details_link.and_then(|a| page.attr(a, "href")).unwrap_or("").replace("&hit=1", "")
            );
            let cat = page
                .first_attr(row, "a[href^=\"browse.php?cat=\"]", "href")?
                .and_then(|href| query_argument(&href, "cat"))
                .unwrap_or_default();
            let seeders = coerce_int(&page.text(page.child(row, 9)?));
            let leechers = coerce_int(&page.text(page.child(row, 10)?));

            let mut release = Release {
                guid: Some(info_url.clone()),
                info_url: Some(info_url),
                download_url: Some(format!("{}{download}", self.base_url)),
                title,
                categories: self.info.categories.from_tracker(&cat),
                size: bytes(&page.text(page.child(row, 7)?)),
                files: coerce_int(&page.text(page.child(row, 3)?)),
                grabs: coerce_int(&page.text(page.child(row, 8)?)),
                seeders,
                peers: peers(seeders, leechers),
                publish_date: Some(time_ago(&page.text(page.child(row, 5)?), now)?),
                download_volume_factor: Some(1.0),
                upload_volume_factor: Some(1.0),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(172_800),
                ..Release::default()
            };

            if let Some(next) = page.next_element_sibling(row) {
                if let Some(stats) = page.first(next, "table > tbody > tr:nth-child(3)")? {
                    let factor = |index: usize| {
                        page.children(stats)
                            .get(index)
                            .and_then(|c| coerce_double(&page.text(*c).replace('X', "")))
                    };
                    release.upload_volume_factor = factor(0).or(release.upload_volume_factor);
                    release.download_volume_factor = factor(1).or(release.download_volume_factor);
                }
                let description =
                    page.first_text(next, "span[style=\"float:left\"]")?.map(|d| d.trim().to_string());
                if let Some(description) = &description {
                    release.genres = genres(description);
                }
                release.description = description;
            }
            releases.push(release);
        }
        Ok(releases)
    }

    fn logged_out(text: &str) -> bool {
        !text.contains("logout.php")
    }
}

#[async_trait]
impl Indexer for FunFile {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let request = match query.kind {
            SearchType::Movie => {
                self.search_request(&query.sanitized_term(), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Tv => {
                self.search_request(&tv_search_string(query), &query.categories, imdb_of(query).as_deref())
            }
            SearchType::Search | SearchType::Music | SearchType::Book => {
                self.search_request(&query.sanitized_term(), &query.categories, None)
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
        self.parse_page(&response.text(ENCODING), now)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response) && Self::logged_out(&response.text(ENCODING))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let pairs = [
            ("username".to_string(), self.username.clone()),
            ("password".to_string(), self.password.0.clone()),
            ("returnto".to_string(), String::new()),
            ("login".to_string(), "Login".to_string()),
        ];
        let mut req = HttpRequest::post(format!("{}takelogin.php", self.base_url)).form(&pairs, ENCODING);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        req.rate_limit = self.rate_limit();
        let response = session.http.send(&req).await?;
        let text = response.text(ENCODING);
        if Self::logged_out(&text) {
            let page = Page::parse(&text);
            let message = page.first_text(page.root(), "td.mf_content")?.map(|m| m.trim().to_string());
            return Err(IndexerError::Auth(
                message.unwrap_or_else(|| "Unknown error message, please report.".into()),
            ));
        }
        // The client keeps the session cookies the login and its redirects set; stored cookies
        // would be sent in their place.
        Ok(SessionUpdate { cookies: Some(None) })
    }
}
