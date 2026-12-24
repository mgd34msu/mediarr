//! HD-Torrents: a private HD tracker with strict rules on its content, searched through its
//! torrents page after logging in with a user name and password.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;

use super::common::{
    ACCEPT_HTML, Describe, Modes, Page, Q, Q_IMDB, QueryString, Secret, TV_Q_SEASON_EP_IMDB, absolute,
    category_map, imdb_of, must, page_request, torrent_info, tv_search_string, user_pass_fields,
};
use crate::cardigann::dom::{Kind, NodeId};
use crate::categories::CategoryMap;
use crate::dates::parse_dotnet_exact;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{IndexerFlag, Release};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::parse_util::{bytes, coerce_int, imdb_id, query_argument};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const LINKS: &[&str] =
    &["https://hdts.ru/", "https://hd-torrents.org/", "https://hd-torrents.net/", "https://hd-torrents.me/"];

fn categories() -> CategoryMap {
    category_map(&[
        ("70", 2050, Some("Movie/UHD/Blu-Ray")),
        ("1", 2050, Some("Movie/Blu-Ray")),
        ("71", 2045, Some("Movie/UHD/Remux")),
        ("2", 2040, Some("Movie/Remux")),
        ("5", 2040, Some("Movie/1080p/i")),
        ("3", 2040, Some("Movie/720p")),
        ("64", 2045, Some("Movie/2160p")),
        ("63", 3000, Some("Movie/Audio Track")),
        ("72", 5045, Some("TV Show/UHD/Blu-ray")),
        ("59", 5040, Some("TV Show/Blu-ray")),
        ("73", 5045, Some("TV Show/UHD/Remux")),
        ("60", 5040, Some("TV Show/Remux")),
        ("30", 5040, Some("TV Show/1080p/i")),
        ("38", 5040, Some("TV Show/720p")),
        ("65", 5045, Some("TV Show/2160p")),
        ("44", 3000, Some("Music/Album")),
        ("61", 3020, Some("Music/Blu-Ray")),
        ("62", 3020, Some("Music/Remux")),
        ("57", 3020, Some("Music/1080p/i")),
        ("45", 3020, Some("Music/720p")),
        ("66", 3020, Some("Music/2160p")),
        ("58", 6000, Some("\u{58}XX/Blu-ray")),
        ("74", 6000, Some("\u{58}XX/UHD/Blu-ray")),
        ("48", 6000, Some("\u{58}XX/1080p/i")),
        ("47", 6000, Some("\u{58}XX/720p")),
        ("67", 6000, Some("\u{58}XX/2160p")),
    ])
}

fn info() -> IndexerInfo {
    torrent_info(Describe {
        name: "HD-Torrents",
        description: "HD-Torrents is a private torrent website with HD torrents and strict rules on their content.",
        language: "en-US",
        links: LINKS,
        modes: Modes { tv: TV_Q_SEASON_EP_IMDB, movie: Q_IMDB, music: Q, ..Modes::default() },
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
    Ok(Arc::new(HdTorrents {
        info: info(),
        username: settings.text("username"),
        password: Secret(settings.text("password")),
        base_url: settings.base_url,
    }))
}

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "HDTorrents", info, fields, validate, build }
}

/// Ranks whose members download everything free.
const FREELEECH_RANKS: [&str; 6] = ["VIP", "Uploader", "HD Internal", "Moderator", "Administrator", "Owner"];

#[derive(Debug)]
struct HdTorrents {
    info: IndexerInfo,
    base_url: String,
    username: String,
    password: Secret,
}

impl HdTorrents {
    fn search_request(&self, term: &str, categories: &[u32], imdb: Option<&str>) -> IndexerRequest {
        let cats: String = self
            .info
            .categories
            .to_tracker(categories, false)
            .iter()
            .map(|c| format!("category[]={c}&"))
            .collect();
        let search: Vec<&str> = [imdb.unwrap_or(""), term].into_iter().filter(|s| !s.is_empty()).collect();
        let mut qc = QueryString::new();
        qc.add("search", &search.join(" "));
        qc.add("active", "0");
        qc.add("options", "0");
        // Parentheses are encoded by hand, which keeps the site's "hacking" detection quiet.
        let query = qc.encode().replace('(', "%28").replace(')', "%29").replace('.', " ");
        IndexerRequest::new(page_request(
            &format!("{}torrents.php?{cats}{query}", self.base_url),
            ACCEPT_HTML,
        ))
    }

    /// The upload time, which the site writes as the attribute names of an element
    /// (`<x 07 nov 2023 12:34:56>`); the parts are told apart by their form.
    fn date_added(page: &Page, el: NodeId, now: DateTime<Utc>) -> Result<DateTime<Utc>, IndexerError> {
        let names: Vec<&str> = match page.dom.kind(el) {
            Kind::Element { attrs, .. } => attrs.iter().map(|(k, _)| k.as_str()).collect(),
            _ => Vec::new(),
        };
        let find = |test: &dyn Fn(&str) -> bool| names.iter().copied().find(|n| test(n)).unwrap_or("");
        let day = find(&|n| (1..=2).contains(&n.len()) && n.chars().all(|c| c.is_ascii_digit()));
        let month = find(&|n| n.len() == 3 && n.chars().all(|c| c.is_ascii_alphabetic()));
        let year = find(&|n| n.len() == 4 && n.chars().all(|c| c.is_ascii_digit()));
        let time = find(&|n| n.contains(':'));
        let text = format!("{day} {month} {year} {time}");
        parse_dotnet_exact(&text, "dd MMM yyyy HH:mm:ss", now).ok_or_else(|| {
            IndexerError::Parse(format!("{text:?} is not a date of the form dd MMM yyyy HH:mm:ss"))
        })
    }

    fn parse_page(&self, text: &str, now: DateTime<Utc>) -> Result<Vec<Release>, IndexerError> {
        static POSTER: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)src=\\'./([^']+)\\'").unwrap_or_else(|e| panic!("{e}")));
        let page = Page::parse(text);
        let root = page.root();
        let rank = page.first(root, "table.navus tr")?.and_then(|info| {
            page.children(info).get(1).map(|c| page.text(*c).replace("Rank:", "").trim().to_string())
        });
        let rank_freeleech = rank.is_some_and(|r| FREELEECH_RANKS.iter().any(|f| f.eq_ignore_ascii_case(&r)));

        let mut releases = Vec::new();
        for row in page.all(root, "table.mainblockcontenttt tr:has(td.mainblockcontent)")?.into_iter().skip(1)
        {
            let cells = page.children(row);
            let cell = |index: usize| must(cells.get(index).copied(), &format!("Column {index}"));
            let main_link = must(page.first(cell(2)?, "a")?, "The details link")?;
            let title = page.text(main_link);
            let details =
                absolute(&format!("{}{}", self.base_url, page.attr(main_link, "href").unwrap_or("")));
            let poster = page
                .attr(main_link, "onmouseover")
                .and_then(|hover| POSTER.captures(hover))
                .map(|c| format!("{}{}", self.base_url, c[1].replace('\\', "/")));
            let link_href =
                page.first_element_child(cell(4)?).and_then(|a| page.attr(a, "href")).unwrap_or("");
            let link = absolute(&format!("{}{link_href}", self.base_url));
            let description = page.first_text(cell(2)?, "span")?.map(|d| d.trim().to_string());
            let size = bytes(&page.text(cell(7)?));
            let publish_date =
                Self::date_added(&page, must(page.first_element_child(cell(6)?), "The upload time")?, now)?;
            let category_href = cells
                .first()
                .and_then(|c| page.first_element_child(*c))
                .and_then(|a| page.attr(a, "href"))
                .unwrap_or("");
            let cat = query_argument(category_href, "category").unwrap_or_default();

            // The uploader column is sometimes missing, and moderators get edit, delete,
            // recommend and like links, so the counts are found from the end of the row.
            let text_at = |index: usize| cells.get(index).map(|c| page.text(*c));
            let mut end = cells.len();
            if end >= 1 && text_at(end - 1).as_deref() == Some("Edit") {
                end -= 1;
            } else if end >= 4 && text_at(end - 4).as_deref() == Some("Edit") {
                end -= 4;
            }
            let count = |back: usize| end.checked_sub(back).and_then(text_at).and_then(|t| coerce_int(&t));
            let seeders = count(3);
            let peers = seeders.and_then(|s| count(2).map(|l| l.saturating_add(s)));
            let grabs = count(1);

            let (mut download_factor, mut upload_factor) = (1.0, 1.0);
            if page.first(row, "img[src$=\"no_ratio.png\"]")?.is_some() {
                download_factor = 0.0;
                upload_factor = 0.0;
            } else if rank_freeleech || page.first(row, "img[src$=\"free.png\"]")?.is_some() {
                download_factor = 0.0;
            } else if page.first(row, "img[src$=\"50.png\"]")?.is_some() {
                download_factor = 0.5;
            } else if page.first(row, "img[src$=\"25.png\"]")?.is_some() {
                download_factor = 0.75;
            } else if page.first(row, "img[src$=\"75.png\"]")?.is_some() {
                download_factor = 0.25;
            }

            let imdb = page
                .first_attr(row, "a[href*=\"www.imdb.com/title/\"]", "href")?
                .and_then(|href| href.trim_end_matches('/').rsplit('/').next().map(str::to_string))
                .and_then(|id| imdb_id(Some(&id)))
                .map_or(0, i64::from);
            let mut flags = Vec::new();
            if page.first(row, "img[src$=\"internal.png\"]")?.is_some() {
                flags.push(IndexerFlag::Internal);
            }

            releases.push(Release {
                title: Some(title),
                description,
                guid: Some(details.clone()),
                download_url: Some(link),
                info_url: Some(details),
                poster_url: poster,
                publish_date: Some(publish_date),
                categories: self.info.categories.from_tracker(&cat),
                imdb_id: imdb,
                size,
                grabs,
                seeders,
                peers,
                indexer_flags: flags,
                download_volume_factor: Some(download_factor),
                upload_volume_factor: Some(upload_factor),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(172_800),
                ..Release::default()
            });
        }
        Ok(releases)
    }
}

#[async_trait]
impl Indexer for HdTorrents {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let request = match query.kind {
            SearchType::Movie => {
                self.search_request(query.term(), &query.categories, imdb_of(query).as_deref())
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
        // A blocked account or address is answered with a page that has no rows.
        if response.is_error() {
            return Err(IndexerError::Status {
                status: response.status,
                message: "the site refused the search".into(),
            });
        }
        self.parse_page(&response.text(encoding_rs::UTF_8), now)
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        response.text(encoding_rs::UTF_8).contains("Error:You're not authorized")
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let login_url = format!("{}login.php", self.base_url);
        let pairs =
            [("uid".to_string(), self.username.clone()), ("pwd".to_string(), self.password.0.clone())];
        let mut req = HttpRequest::post(login_url.clone())
            .form(&pairs, encoding_rs::UTF_8)
            .header("Referer", &login_url);
        req.timeout = Some(session.timeout);
        req.rate_limit = self.rate_limit();
        let response = session.http.send(&req).await?;
        let text = response.text(encoding_rs::UTF_8);
        if !text.to_lowercase().contains("if your browser doesn't have javascript enabled") {
            let page = Page::parse(&text);
            let message =
                page.first_text(page.root(), "div > font[color=\"#FF0000\"]")?.map(|m| m.trim().to_string());
            return Err(IndexerError::Auth(message.unwrap_or_else(|| "Couldn't login".into())));
        }
        let cookies: Vec<String> =
            response.set_cookies().into_iter().map(|(k, v)| format!("{k}={v}")).collect();
        Ok(SessionUpdate { cookies: Some(Some(cookies.join("; ")).filter(|c| !c.is_empty())) })
    }
}
