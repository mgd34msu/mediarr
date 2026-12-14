//! NorBits: a Norwegian private tracker for movies, TV and general content, searched through
//! its browse.php page.

use std::sync::{Arc, LazyLock};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::UTF_8;
use serde_json::json;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, cat::*};
use crate::cardigann::template::url_encode;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::parse_util;
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

const META: Meta = Meta {
    name: "NorBits",
    description: "NorBits is a Norwegian Private site for MOVIES / TV / GENERAL",
    language: "nb-NO",
    privacy: Privacy::Private,
    links: &["https://norbits.net/"],
};

const PARAMS: Params = Params {
    tv: &[P::Q, P::Season, P::Ep],
    movie: &[P::Q, P::ImdbId],
    music: &[P::Q],
    book: &[P::Q],
    raw_search: false,
};

/// Category query argument, standard category, category name.
const CATEGORIES: &[(&str, u32, &str)] = &[
    ("main_cat[]=1", MOVIES, "Filmer"),
    ("main_cat[]=2", TV, "TV"),
    ("main_cat[]=3", PC, "Programmer"),
    ("main_cat[]=4", CONSOLE, "Spill"),
    ("main_cat[]=5", AUDIO, "Musikk"),
    ("main_cat[]=6", BOOKS, "Tidsskrift"),
    ("main_cat[]=7", AUDIO_AUDIOBOOK, "Lydbøker"),
    ("main_cat[]=8", AUDIO_VIDEO, "Musikkvideoer"),
    ("main_cat[]=40", AUDIO_OTHER, "Podcasts"),
];

/// The mark of a page seen while logged in.
const LOGGED_IN: &str = "logout.php";

/// Members keep seeding for 48 hours.
const MINIMUM_SEED_TIME: i64 = 172_800;

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "NorBits",
        info: || INFO.clone(),
        fields,
        validate: common::validate_credentials,
        build,
    }
}

fn fields() -> Vec<SchemaField> {
    let mut fields = common::credential_fields();
    fields.extend([
        SchemaField::new("twoFactorAuthCode", "2FA code", "textbox", json!("")).help(
            "Only fill in the <b>2FA code</b> box if you have enabled <b>2FA</b> on the NorBits Web Site. Otherwise just leave it empty.",
        ),
        common::checkbox("useFullSearch", "Use Full Search", false, Some("Use Full Search from Site")),
        common::checkbox("freeLeechOnly", "FreeLeech Only", false, Some("Search FreeLeech torrents only")),
    ]);
    fields
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(NorBits {
        base_url: settings.base_url.clone(),
        username: settings.text("username"),
        password: settings.text("password"),
        two_factor_code: settings.text("twoFactorAuthCode"),
        use_full_search: settings.bool("useFullSearch"),
        freeleech_only: settings.bool("freeLeechOnly"),
    }))
}

struct NorBits {
    base_url: String,
    username: String,
    password: String,
    two_factor_code: String,
    use_full_search: bool,
    freeleech_only: bool,
}

impl std::fmt::Debug for NorBits {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NorBits")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .field("use_full_search", &self.use_full_search)
            .field("freeleech_only", &self.freeleech_only)
            .finish_non_exhaustive()
    }
}

impl NorBits {
    fn parse_row(&self, page: &Page, row: usize, now: DateTime<Utc>) -> Release {
        let download = page
            .attr_of(row, "td:nth-of-type(2) > a[href*=\"download.php?id=\"]", "href")
            .unwrap_or_default();
        let details = page.find(row, "td:nth-of-type(2) > a[href*=\"details.php?id=\"]");
        let title = details.and_then(|d| page.attr(d, "title")).map(|t| t.trim().to_string());
        let details_href = details.and_then(|d| page.attr(d, "href")).unwrap_or_default();
        let info_url = format!("{}{}", self.base_url, details_href.trim_start_matches('/'));
        let category =
            page.attr_of(row, "td:nth-of-type(1) a[href*=\"main_cat[]\"]", "href").and_then(|href| {
                let query = href.rsplit('?').next().unwrap_or_default().to_string();
                query
                    .split('&')
                    .map(str::trim)
                    .find(|p| p.to_ascii_lowercase().starts_with("main_cat[]="))
                    .map(str::to_string)
            });
        let seeders = common::int(page.text_of(row, "td:nth-of-type(9)").as_deref());
        let leechers = common::int(page.text_of(row, "td:nth-of-type(10)").as_deref());
        let grabs = page
            .find(row, "td:nth-of-type(8)")
            .and_then(|cell| page.first_child_text(cell))
            .map(|t| t.trim().to_string());
        let added = page.text_of(row, "td:nth-of-type(5)").map(|t| t.trim().to_string()).unwrap_or_default();
        let download_volume_factor = if page.find(row, "img[title=\"100% freeleech\"]").is_some() {
            0.0
        } else if page.find(row, "img[title=\"Halfleech\"]").is_some() {
            0.5
        } else if page.find(row, "img[title=\"90% Freeleech\"]").is_some() {
            0.1
        } else {
            1.0
        };
        let mut release = Release {
            guid: Some(info_url.clone()),
            info_url: Some(info_url),
            download_url: Some(format!("{}{}", self.base_url, download.trim_start_matches('/'))),
            title,
            categories: common::categories_of(&INFO.categories, category.as_deref()),
            size: page.text_of(row, "td:nth-of-type(7)").and_then(|s| parse_util::bytes(&s)),
            files: Some(common::int(
                page.text_of(row, "td:nth-of-type(3) > a").map(|t| t.trim().to_string()).as_deref(),
            )),
            grabs: Some(common::int(grabs.as_deref())),
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            publish_date: crate::dates::parse_dotnet_exact(&added, "yyyy-MM-ddHH:mm:ss", now),
            download_volume_factor: Some(download_volume_factor),
            upload_volume_factor: Some(1.0),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(MINIMUM_SEED_TIME),
            ..Release::default()
        };
        if let Some(genres) = page.text_of(row, "span.genres").filter(|g| !g.is_empty()) {
            let genres = genres.trim().replace('\u{A0}', " ").replace(['(', ')'], "").replace(" | ", ",");
            release.genres =
                genres.split(',').map(str::trim).filter(|g| !g.is_empty()).map(str::to_string).collect();
            release.description = Some(genres);
        }
        let imdb = page
            .attr_of(row, "a[href*=\"imdb.com/title/tt\"]", "href")
            .and_then(|href| href.trim_end_matches('/').rsplit('/').next().map(str::to_string));
        release.imdb_id = parse_util::imdb_id(imdb.as_deref()).map(i64::from).unwrap_or(0);
        release
    }

    async fn get(&self, session: &Session, url: &str) -> Result<HttpResponse, IndexerError> {
        let mut req = HttpRequest::get(url);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        Ok(session.http.send(&req).await?)
    }
}

#[async_trait]
impl Indexer for NorBits {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let term = common::search_string(query);
        let imdb = match query.kind {
            SearchType::Movie | SearchType::Tv => query.full_imdb_id(),
            _ => None,
        };
        let search = match imdb.filter(|i| !i.trim().is_empty()) {
            Some(imdb) => format!("imdbsearch={imdb}"),
            None if !term.trim().is_empty() => format!("search={}", url_encode(&term)),
            None => "search=".to_string(),
        };
        let mut params = vec![
            ("incldead", "1".to_string()),
            ("fullsearch", if self.use_full_search { "1" } else { "0" }.to_string()),
            ("scenerelease", "0".to_string()),
        ];
        if self.freeleech_only {
            params.push(("FL", "1".to_string()));
        }
        let mut url = format!("{}browse.php?{search}&{}", self.base_url, common::query_string(&params));
        let categories = INFO.categories.to_tracker(&query.categories, false);
        if !categories.is_empty() {
            url.push('&');
            url.push_str(&categories.join("&"));
        }
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_HTML))]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let page = Page::parse(&response.text(UTF_8));
        Ok(page
            .find_all(page.root(), "#torrentTable > tbody > tr")
            .into_iter()
            .skip(1)
            .map(|row| self.parse_row(&page, row, now))
            .collect())
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        common::is_page(response) && !response.text(UTF_8).contains(LOGGED_IN)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        let mut jar = Vec::new();
        let index = self.get(session, &self.base_url).await?;
        common::merge_cookies(&mut jar, index.set_cookies());
        // The login page is not used, but the site's security checks expect it to be fetched.
        let login_url = format!("{}login.php", self.base_url);
        self.get(session, &login_url).await?;
        let form = [
            ("username".to_string(), self.username.clone()),
            ("password".to_string(), self.password.clone()),
            ("code".to_string(), self.two_factor_code.clone()),
            ("logout".to_string(), "no".to_string()),
            ("returnto".to_string(), "/".to_string()),
        ];
        let mut req = HttpRequest::post(format!("{}takelogin.php", self.base_url))
            .form(&form, UTF_8)
            .header("Referer", &login_url);
        req.follow_redirects = true;
        req.timeout = Some(session.timeout);
        let response = session.http.send(&req).await?;
        let set = response.set_cookies();
        // The uid cookie is set by takelogin.php itself; when a redirect hides it, the page it
        // leads to shows the member's logout link instead.
        let logged_in = set.iter().any(|(name, _)| name == "uid") || response.text(UTF_8).contains(LOGGED_IN);
        if !logged_in {
            return Err(IndexerError::Auth("Login failed".into()));
        }
        common::merge_cookies(&mut jar, set);
        if jar.iter().any(|(name, _)| name == "uid") {
            Ok(SessionUpdate { cookies: Some(common::cookie_header(&jar)) })
        } else {
            Ok(SessionUpdate { cookies: Some(None) })
        }
    }
}
