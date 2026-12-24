//! ZonaQ: a Spanish private tracker for movies and TV, behind an SMF forum login of several
//! steps. Upstream marks it obsolete.

use std::sync::{Arc, LazyLock};
use std::time::Duration;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use encoding_rs::UTF_8;
use mediarr_http::Url;
use regex::Regex;
use serde_json::Value;
use sha1::Digest;

use super::common::{self, ACCEPT_HTML, Meta, Page, Params, cat::*, regex};
use crate::cardigann::dom::NodeId;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::parse_util;
use crate::search::SearchQuery;

const META: Meta = Meta {
    name: "ZonaQ",
    description: "ZonaQ is a SPANISH Private Torrent Tracker for MOVIES / TV",
    language: "es-ES",
    privacy: Privacy::Private,
    links: &["https://www.zonaq.pw/"],
};

const PARAMS: Params =
    Params { tv: &[P::Q, P::Season, P::Ep], movie: &[P::Q], music: &[], book: &[], raw_search: false };

/// Category and subcategory query arguments, standard category, name.
const CATEGORIES: &[(&str, u32, &str)] = &[
    ("cat[]=1&subcat[]=1", MOVIES_DVD, "Películas/DVD"),
    ("cat[]=1&subcat[]=2", MOVIES_DVD, "Películas/BDVD + Autorías"),
    ("cat[]=1&subcat[]=3", MOVIES_BLURAY, "Películas/BD"),
    ("cat[]=1&subcat[]=4", MOVIES_UHD, "Películas/BD 4K"),
    ("cat[]=1&subcat[]=5", MOVIES_3D, "Películas/BD 3D"),
    ("cat[]=1&subcat[]=6", MOVIES_BLURAY, "Películas/BD Remux"),
    ("cat[]=1&subcat[]=7", MOVIES_HD, "Películas/MKV"),
    ("cat[]=1&subcat[]=8", MOVIES_UHD, "Películas/MKV 4K"),
    ("cat[]=1&subcat[]=9", MOVIES_UHD, "Películas/BD Remux 4K"),
    ("cat[]=2&subcat[]=1", MOVIES_DVD, "Animación/DVD"),
    ("cat[]=2&subcat[]=2", MOVIES_DVD, "Animación/BDVD + Autorías"),
    ("cat[]=2&subcat[]=3", MOVIES_BLURAY, "Animación/BD"),
    ("cat[]=2&subcat[]=4", MOVIES_UHD, "Animación/BD 4K"),
    ("cat[]=2&subcat[]=5", MOVIES_3D, "Animación/BD 3D"),
    ("cat[]=2&subcat[]=6", MOVIES_BLURAY, "Animación/BD Remux"),
    ("cat[]=2&subcat[]=7", MOVIES_HD, "Animación/MKV"),
    ("cat[]=2&subcat[]=8", MOVIES_UHD, "Animación/MKV 4K"),
    ("cat[]=2&subcat[]=9", MOVIES_UHD, "Animación/BD Remux 4K"),
    ("cat[]=3&subcat[]=1", AUDIO_VIDEO, "Música/DVD"),
    ("cat[]=3&subcat[]=2", AUDIO_VIDEO, "Música/BDVD + Autorías"),
    ("cat[]=3&subcat[]=3", AUDIO_VIDEO, "Música/BD"),
    ("cat[]=3&subcat[]=4", AUDIO_VIDEO, "Música/BD 4K"),
    ("cat[]=3&subcat[]=5", AUDIO_VIDEO, "Música/BD 3D"),
    ("cat[]=3&subcat[]=6", AUDIO_VIDEO, "Música/BD Remux"),
    ("cat[]=3&subcat[]=7", AUDIO_VIDEO, "Música/MKV"),
    ("cat[]=3&subcat[]=8", AUDIO_VIDEO, "Música/MKV 4K"),
    ("cat[]=3&subcat[]=9", AUDIO_VIDEO, "Música/BD Remux 4K"),
    ("cat[]=4&subcat[]=1", TV_SD, "Series/DVD"),
    ("cat[]=4&subcat[]=2", TV_SD, "Series/BDVD + Autorías"),
    ("cat[]=4&subcat[]=3", TV_HD, "Series/BD"),
    ("cat[]=4&subcat[]=4", TV_UHD, "Series/BD 4K"),
    ("cat[]=4&subcat[]=5", TV_OTHER, "Series/BD 3D"),
    ("cat[]=4&subcat[]=6", TV_HD, "Series/BD Remux"),
    ("cat[]=4&subcat[]=7", TV_HD, "Series/MKV"),
    ("cat[]=4&subcat[]=8", TV_UHD, "Series/MKV 4K"),
    ("cat[]=4&subcat[]=9", TV_UHD, "Series/BD Remux 4K"),
    ("cat[]=5&subcat[]=1", TV_DOCUMENTARY, "Docus/DVD"),
    ("cat[]=5&subcat[]=2", TV_DOCUMENTARY, "Docus/BDVD + Autorías"),
    ("cat[]=5&subcat[]=3", TV_DOCUMENTARY, "Docus/BD"),
    ("cat[]=5&subcat[]=4", TV_DOCUMENTARY, "Docus/BD 4K"),
    ("cat[]=5&subcat[]=5", TV_DOCUMENTARY, "Docus/BD 3D"),
    ("cat[]=5&subcat[]=6", TV_DOCUMENTARY, "Docus/BD Remux"),
    ("cat[]=5&subcat[]=7", TV_DOCUMENTARY, "Docus/MKV"),
    ("cat[]=5&subcat[]=8", TV_DOCUMENTARY, "Docus/MKV 4K"),
    ("cat[]=5&subcat[]=9", TV_DOCUMENTARY, "Docus/BD Remux 4K"),
    ("cat[]=6&subcat[]=1", OTHER_MISC, "Deportes y Otros/DVD"),
    ("cat[]=6&subcat[]=2", OTHER_MISC, "Deportes y Otros/BDVD + Autorías"),
    ("cat[]=6&subcat[]=3", OTHER_MISC, "Deportes y Otros/BD"),
    ("cat[]=6&subcat[]=4", OTHER_MISC, "Deportes y Otros/BD 4K"),
    ("cat[]=6&subcat[]=5", OTHER_MISC, "Deportes y Otros/BD 3D"),
    ("cat[]=6&subcat[]=6", OTHER_MISC, "Deportes y Otros/BD Remux"),
    ("cat[]=6&subcat[]=7", OTHER_MISC, "Deportes y Otros/MKV"),
    ("cat[]=6&subcat[]=8", OTHER_MISC, "Deportes y Otros/MKV 4K"),
    ("cat[]=6&subcat[]=9", OTHER_MISC, "Deportes y Otros/BD Remux 4K"),
];

/// The mark of a page seen while logged in.
const LOGGED_IN: &str = "/index.php?action=logout;";

/// The pause the site's security expects between the steps of the login.
const LOGIN_STEP_PAUSE: Duration = Duration::from_secs(3);

/// Members keep seeding for 72 hours.
const MINIMUM_SEED_TIME: i64 = 259_200;

static INFO: LazyLock<IndexerInfo> =
    LazyLock::new(|| common::torrent_info(META, PARAMS, common::category_map(CATEGORIES)));

static FOUR_K: LazyLock<Regex> = LazyLock::new(|| regex("(?i)4k"));

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition {
        implementation: "ZonaQ",
        info: || INFO.clone(),
        fields: common::credential_fields,
        validate: common::validate_credentials,
        build,
    }
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(ZonaQ {
        base_url: settings.base_url.clone(),
        username: settings.text("username"),
        password: settings.text("password"),
    }))
}

struct ZonaQ {
    base_url: String,
    username: String,
    password: String,
}

impl std::fmt::Debug for ZonaQ {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ZonaQ")
            .field("base_url", &self.base_url)
            .field("username", &self.username)
            .finish_non_exhaustive()
    }
}

/// SHA-1 as lowercase hex.
fn sha1_hex(input: &str) -> String {
    sha1::Sha1::digest(input.as_bytes()).iter().map(|b| format!("{b:02x}")).collect()
}

/// The `msg` of one of the login's JSON answers.
fn login_message(response: &HttpResponse) -> Result<String, IndexerError> {
    let json: Value = serde_json::from_slice(&response.body).map_err(IndexerError::parse)?;
    Ok(match json.get("msg") {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Null) | None => String::new(),
        Some(other) => other.to_string(),
    })
}

impl ZonaQ {
    fn parse_row(&self, page: &Page, row: NodeId, base: &Url, now: DateTime<Utc>) -> Option<Release> {
        let link = page.find(row, "a[href*=\"?page=torrent-details\"]")?;
        let title = format!("{} SPANiSH", page.text(link).trim());
        let title = FOUR_K.replace_all(&title, "2160p").into_owned();
        let details_href = page.attr(link, "href")?;
        let details = base.join(&details_href).ok()?;
        let download =
            base.join(&details_href.replace("/index.php?page=torrent-details&", "/download.php?")).ok()?;
        let poster = page.attr(link, "title").and_then(|p| base.join(&p).ok());
        let cells = page.children(row);
        let cell_text = |i: usize| cells.get(i).map(|c| page.text(*c)).unwrap_or_default();
        let added = cells.get(4).map(|c| page.inner_html(*c)).unwrap_or_default();
        let added = added.rsplit('>').next().unwrap_or_default();
        let seeders = common::int(Some(&cell_text(6)));
        let leechers = common::int(Some(&cell_text(7)));
        let category_part = |i: usize| {
            cells
                .get(i)
                .and_then(|c| page.children(*c).first().copied())
                .and_then(|a| page.attr(a, "href"))
                .and_then(|h| h.rsplit('=').next().map(str::to_string))
                .unwrap_or_default()
        };
        let category = format!("cat[]={}&subcat[]={}", category_part(0), category_part(1));
        let download_volume_factor = if page.find(row, "img[src*=\"/gold.png\"]").is_some() {
            0.0
        } else if page.find(row, "img[src*=\"/silver.png\"]").is_some() {
            0.5
        } else {
            1.0
        };
        let upload_volume_factor = if page.find(row, "img[src*=\"/por3.gif\"]").is_some() {
            3.0
        } else if page.find(row, "img[src*=\"/por2.gif\"]").is_some() {
            2.0
        } else {
            1.0
        };
        Some(Release {
            title: Some(title),
            info_url: Some(details.to_string()),
            guid: Some(details.to_string()),
            download_url: Some(download.to_string()),
            poster_url: poster.map(|p| p.to_string()),
            publish_date: crate::dates::parse_dotnet_exact(added, "dd/MM/yyyy", now),
            categories: INFO.categories.from_tracker(&category),
            size: parse_util::bytes(&cell_text(5).replace('.', "").replace(',', ".")),
            grabs: Some(common::int(Some(&cell_text(8)))),
            seeders: Some(seeders),
            peers: Some(seeders + leechers),
            download_volume_factor: Some(download_volume_factor),
            upload_volume_factor: Some(upload_volume_factor),
            minimum_ratio: Some(1.0),
            minimum_seed_time: Some(MINIMUM_SEED_TIME),
            ..Release::default()
        })
    }

    async fn send(&self, session: &Session, mut req: HttpRequest) -> Result<HttpResponse, IndexerError> {
        req.timeout = Some(session.timeout);
        Ok(session.http.send(&req).await?)
    }
}

#[async_trait]
impl Indexer for ZonaQ {
    fn info(&self) -> &IndexerInfo {
        &INFO
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        let params = [
            ("page", "torrents".to_string()),
            ("search", common::search_string(query)),
            ("active", "0".to_string()),
        ];
        let mut url = format!("{}retorno/2/index.php?{}", self.base_url, common::query_string(&params));
        // The category arguments are already encoded.
        for category in INFO.categories.to_tracker(&query.categories, false) {
            url.push('&');
            url.push_str(&category);
        }
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_HTML))]]])
    }

    fn parse(
        &self,
        request: &IndexerRequest,
        response: &HttpResponse,
        now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        // A blocked account or address is answered with a page that has no rows.
        common::check_status(response, &request.http.url)?;
        let page = Page::parse(&response.text(UTF_8));
        let base = Url::parse(&self.base_url).map_err(IndexerError::parse)?;
        Ok(page
            .find_all(page.root(), "table.torrent_list > tbody > tr")
            .into_iter()
            .skip(1)
            .filter_map(|row| self.parse_row(&page, row, &base, now))
            .collect())
    }

    fn login_needed(&self, response: &HttpResponse) -> bool {
        common::is_page(response) && !response.text(UTF_8).contains(LOGGED_IN)
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        // The first page sets the cookies and gives the session id.
        let login_page = self.send(session, HttpRequest::get(format!("{}index.php", self.base_url))).await?;
        let page = Page::parse(&login_page.text(UTF_8));
        let session_id = page
            .attr_of(page.root(), "input#session_id", "value")
            .filter(|s| !s.trim().is_empty())
            .ok_or_else(|| IndexerError::Auth("Error getting the ZonaQ Session ID".into()))?;

        // The second step sends the login with the hash the site's script computes:
        // sha1(sha1(lowercase user + password) + session id).
        tokio::time::sleep(LOGIN_STEP_PAUSE).await;
        let hash = sha1_hex(&format!(
            "{}{}",
            sha1_hex(&format!("{}{}", self.username.to_lowercase(), self.password)),
            session_id
        ));
        let form = [
            ("user".to_string(), self.username.clone()),
            ("passwrd".to_string(), self.password.clone()),
            ("hash_passwrd".to_string(), hash),
        ];
        let req = HttpRequest::post(format!("{}paDentro.php", self.base_url))
            .form(&form, UTF_8)
            .header("X-Requested-With", "XMLHttpRequest");
        let response = self.send(session, req).await?;
        let mut message = login_message(&response)?;

        if message == "puerta_2" {
            // The third step sets how long the cookies last.
            tokio::time::sleep(LOGIN_STEP_PAUSE).await;
            let form = [
                ("passwd".to_string(), String::new()),
                ("cookielength".to_string(), "43200".to_string()),
                ("respuesta".to_string(), String::new()),
            ];
            let req = HttpRequest::post(format!("{}retorno/include/puerta_8_ajax.php", self.base_url))
                .form(&form, UTF_8)
                .header("X-Requested-With", "XMLHttpRequest");
            message = login_message(&self.send(session, req).await?)?;
        }
        if message != "last_door" {
            return Err(IndexerError::Auth(format!("Login error: {message}")));
        }

        // The fourth step sets the last cookie. The cookies of all steps are in the client's
        // jar, which the session then uses.
        tokio::time::sleep(LOGIN_STEP_PAUSE).await;
        self.send(session, HttpRequest::get(format!("{}retorno/index.php", self.base_url))).await?;
        Ok(SessionUpdate { cookies: Some(None) })
    }
}
