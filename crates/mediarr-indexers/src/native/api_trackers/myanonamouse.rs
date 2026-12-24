//! MyAnonamouse: an ebook and audiobook tracker searched through its JSON search page, signed
//! in with the `mam_id` session cookie. The site renews that cookie with its answers; the newest
//! one is kept and sent from then on, and the configured one again when the site refuses it.

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, LazyLock, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use regex::Regex;
use serde_json::{Value, json};

use super::common::{
    ACCEPT_JSON, Modes, OrderedMap, Params, category_map, checkbox, expect_json, expect_ok, field, flag, int,
    int32, json_body, options, secret_textbox, text, torrent_info, utc_datetime, validate_torrent,
};
use crate::cardigann::filters::html_decode;
use crate::cardigann::is_torrent;
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{
    Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers, Session, SessionUpdate,
};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings, required};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

/// How long the class of the user is kept before it is asked for again.
const USER_CLASS_TTL: Duration = Duration::from_secs(3600);

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "MyAnonamouse", info, fields, validate, build }
}

const CATEGORIES: &[(&str, u32, &str)] = &[
    ("13", 3030, "AudioBooks"),
    ("14", 7020, "E-Books"),
    ("15", 3030, "Musicology"),
    ("16", 3030, "Radio"),
    ("39", 3030, "Audiobooks - Action/Adventure"),
    ("49", 3030, "Audiobooks - Art"),
    ("50", 3030, "Audiobooks - Biographical"),
    ("83", 3030, "Audiobooks - Business"),
    ("51", 3030, "Audiobooks - Computer/Internet"),
    ("97", 3030, "Audiobooks - Crafts"),
    ("40", 3030, "Audiobooks - Crime/Thriller"),
    ("41", 3030, "Audiobooks - Fantasy"),
    ("106", 3030, "Audiobooks - Food"),
    ("42", 3030, "Audiobooks - General Fiction"),
    ("52", 3030, "Audiobooks - General Non-Fic"),
    ("98", 3030, "Audiobooks - Historical Fiction"),
    ("54", 3030, "Audiobooks - History"),
    ("55", 3030, "Audiobooks - Home/Garden"),
    ("43", 3030, "Audiobooks - Horror"),
    ("99", 3030, "Audiobooks - Humor"),
    ("84", 3030, "Audiobooks - Instructional"),
    ("44", 3030, "Audiobooks - Juvenile"),
    ("56", 3030, "Audiobooks - Language"),
    ("45", 3030, "Audiobooks - Literary Classics"),
    ("57", 3030, "Audiobooks - Math/Science/Tech"),
    ("85", 3030, "Audiobooks - Medical"),
    ("87", 3030, "Audiobooks - Mystery"),
    ("119", 3030, "Audiobooks - Nature"),
    ("88", 3030, "Audiobooks - Philosophy"),
    ("58", 3030, "Audiobooks - Pol/Soc/Relig"),
    ("59", 3030, "Audiobooks - Recreation"),
    ("46", 3030, "Audiobooks - Romance"),
    ("47", 3030, "Audiobooks - Science Fiction"),
    ("53", 3030, "Audiobooks - Self-Help"),
    ("89", 3030, "Audiobooks - Travel/Adventure"),
    ("100", 3030, "Audiobooks - True Crime"),
    ("108", 3030, "Audiobooks - Urban Fantasy"),
    ("48", 3030, "Audiobooks - Western"),
    ("111", 3030, "Audiobooks - Young Adult"),
    ("60", 7020, "Ebooks - Action/Adventure"),
    ("71", 7020, "Ebooks - Art"),
    ("72", 7020, "Ebooks - Biographical"),
    ("90", 7020, "Ebooks - Business"),
    ("61", 7030, "Ebooks - Comics/Graphic novels"),
    ("73", 7020, "Ebooks - Computer/Internet"),
    ("101", 7020, "Ebooks - Crafts"),
    ("62", 7020, "Ebooks - Crime/Thriller"),
    ("63", 7020, "Ebooks - Fantasy"),
    ("107", 7020, "Ebooks - Food"),
    ("64", 7020, "Ebooks - General Fiction"),
    ("74", 7020, "Ebooks - General Non-Fiction"),
    ("102", 7020, "Ebooks - Historical Fiction"),
    ("76", 7020, "Ebooks - History"),
    ("77", 7020, "Ebooks - Home/Garden"),
    ("65", 7020, "Ebooks - Horror"),
    ("103", 7020, "Ebooks - Humor"),
    ("115", 7020, "Ebooks - Illusion/Magic"),
    ("91", 7020, "Ebooks - Instructional"),
    ("66", 7020, "Ebooks - Juvenile"),
    ("78", 7020, "Ebooks - Language"),
    ("67", 7020, "Ebooks - Literary Classics"),
    ("79", 7010, "Ebooks - Magazines/Newspapers"),
    ("80", 7040, "Ebooks - Math/Science/Tech"),
    ("92", 7020, "Ebooks - Medical"),
    ("118", 7020, "Ebooks - Mixed Collections"),
    ("94", 7020, "Ebooks - Mystery"),
    ("120", 7020, "Ebooks - Nature"),
    ("95", 7020, "Ebooks - Philosophy"),
    ("81", 7020, "Ebooks - Pol/Soc/Relig"),
    ("82", 7020, "Ebooks - Recreation"),
    ("68", 7020, "Ebooks - Romance"),
    ("69", 7020, "Ebooks - Science Fiction"),
    ("75", 7020, "Ebooks - Self-Help"),
    ("96", 7020, "Ebooks - Travel/Adventure"),
    ("104", 7020, "Ebooks - True Crime"),
    ("109", 7020, "Ebooks - Urban Fantasy"),
    ("70", 7020, "Ebooks - Western"),
    ("112", 7020, "Ebooks - Young Adult"),
    ("19", 3030, "Guitar/Bass Tabs"),
    ("20", 3030, "Individual Sheet"),
    ("24", 3030, "Individual Sheet MP3"),
    ("126", 3030, "Instructional Book with Video"),
    ("22", 3030, "Instructional Media - Music"),
    ("113", 3030, "Lick Library - LTP/Jam With"),
    ("114", 3030, "Lick Library - Techniques/QL"),
    ("17", 3030, "Music - Complete Editions"),
    ("26", 3030, "Music Book"),
    ("27", 3030, "Music Book MP3"),
    ("30", 3030, "Sheet Collection"),
    ("31", 3030, "Sheet Collection MP3"),
    ("127", 3030, "Radio -  Comedy"),
    ("130", 3030, "Radio - Drama"),
    ("128", 3030, "Radio - Factual/Documentary"),
    ("132", 3030, "Radio - Reading"),
];

fn info() -> IndexerInfo {
    let entries: Vec<(&str, u32, Option<&str>)> =
        CATEGORIES.iter().map(|(t, c, d)| (*t, *c, Some(*d))).collect();
    let mut info = torrent_info(
        "MyAnonamouse",
        "MyAnonaMouse (MAM) is a large ebook and audiobook tracker.",
        Privacy::Private,
        &["https://www.myanonamouse.net/"],
        &[],
        Modes { book: &[P::Q], ..Modes::default() },
        category_map(&entries),
    );
    info.supports_pagination = true;
    info
}

const SEARCH_TYPES: &[(i64, &str)] = &[
    (0, "All torrents"),
    (1, "Only active"),
    (2, "Freeleech"),
    (3, "Freeleech or VIP"),
    (4, "VIP"),
    (5, "Not VIP"),
];

const LANGUAGES: &[(i64, &str)] = &[
    (1, "English"),
    (17, "Afrikaans"),
    (32, "Arabic"),
    (35, "Bengali"),
    (51, "Bosnian"),
    (18, "Bulgarian"),
    (6, "Burmese"),
    (44, "Cantonese"),
    (19, "Catalan"),
    (2, "Chinese"),
    (49, "Croatian"),
    (20, "Czech"),
    (21, "Danish"),
    (22, "Dutch"),
    (61, "Estonian"),
    (39, "Farsi"),
    (23, "Finnish"),
    (36, "French"),
    (37, "German"),
    (26, "Greek"),
    (59, "Greek, Ancient"),
    (3, "Gujarati"),
    (27, "Hebrew"),
    (8, "Hindi"),
    (28, "Hungarian"),
    (63, "Icelandic"),
    (53, "Indonesian"),
    (56, "Irish"),
    (43, "Italian"),
    (38, "Japanese"),
    (12, "Javanese"),
    (5, "Kannada"),
    (41, "Korean"),
    (50, "Lithuanian"),
    (46, "Latin"),
    (62, "Latvian"),
    (33, "Malay"),
    (58, "Malayalam"),
    (57, "Manx"),
    (9, "Marathi"),
    (48, "Norwegian"),
    (45, "Polish"),
    (34, "Portuguese"),
    (52, "Brazilian Portuguese (BP)"),
    (14, "Punjabi"),
    (30, "Romanian"),
    (16, "Russian"),
    (24, "Scottish Gaelic"),
    (60, "Sanskrit"),
    (31, "Serbian"),
    (54, "Slovenian"),
    (4, "Spanish"),
    (55, "Castilian Spanish"),
    (40, "Swedish"),
    (29, "Tagalog"),
    (11, "Tamil"),
    (10, "Telugu"),
    (7, "Thai"),
    (42, "Turkish"),
    (25, "Ukrainian"),
    (15, "Urdu"),
    (13, "Vietnamese"),
    (47, "Other"),
];

fn fields() -> Vec<SchemaField> {
    vec![
        secret_textbox("mamId", "Mam Id", "Mam Session Id (Created Under Preferences -> Security)"),
        SchemaField::new("searchType", "Search Type", "select", json!(0))
            .options(options(SEARCH_TYPES))
            .help("Specify the desired search type"),
        checkbox("searchInDescription", "Search in description", false, "Search text in the description"),
        checkbox("searchInSeries", "Search in series", false, "Search text in the series"),
        checkbox("searchInFilenames", "Search in filenames", false, "Search text in the filenames"),
        SchemaField::new("searchLanguages", "Search Languages", "multiselect", json!([]))
            .options(options(LANGUAGES))
            .help("Specify the desired languages. If unspecified, all options are used."),
        checkbox(
            "useFreeleechWedge",
            "Use Freeleech Wedges",
            false,
            "Use freeleech wedges to make grabbed torrents personal freeleech",
        ),
    ]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    required(settings, &[("mamId", "Mam Id")])
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(MyAnonamouse {
        info: info(),
        mam_id: settings.text("mamId"),
        search_type: settings.int("searchType").unwrap_or(0),
        search_in_description: settings.bool("searchInDescription"),
        search_in_series: settings.bool("searchInSeries"),
        search_in_filenames: settings.bool("searchInFilenames"),
        search_languages: settings.list("searchLanguages"),
        use_freeleech_wedge: settings.bool("useFreeleechWedge"),
        base_url: settings.base_url,
        session_cookies: Mutex::new(None),
        restored: AtomicBool::new(false),
        user_class: Mutex::new(None),
    }))
}

/// The MyAnonamouse indexer.
pub struct MyAnonamouse {
    info: IndexerInfo,
    base_url: String,
    mam_id: String,
    search_type: i64,
    search_in_description: bool,
    search_in_series: bool,
    search_in_filenames: bool,
    search_languages: Vec<String>,
    use_freeleech_wedge: bool,
    /// The cookies the site set last, with a renewed `mam_id`.
    session_cookies: Mutex<Option<String>>,
    /// Whether the session stored for the indexer was taken over.
    restored: AtomicBool,
    /// The class of the user and when it was asked for.
    user_class: Mutex<Option<(Instant, Option<String>)>>,
}

impl std::fmt::Debug for MyAnonamouse {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("MyAnonamouse").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

/// Whether cookies hold a `mam_id`. A site takes a cookie back by setting it to `deleted`.
fn holds_session(cookies: &str) -> bool {
    cookies
        .split(';')
        .filter_map(|p| p.trim().split_once('='))
        .any(|(k, v)| k.trim() == "mam_id" && !matches!(v.trim(), "" | "deleted"))
}

/// Fails unless the site answered as it does to a member.
fn check_status(response: &HttpResponse) -> Result<(), IndexerError> {
    if response.is_cloudflare_challenge() {
        return Err(IndexerError::Cloudflare);
    }
    match response.status {
        401 => Err(IndexerError::Auth("[401 Unauthorized] - mam_id expired or invalid".into())),
        403 => Err(IndexerError::Auth("[403 Forbidden] - mam_id expired or invalid".into())),
        429 => {
            let wait = response.header("retry-after").and_then(|v| v.trim().parse().ok()).unwrap_or(3600);
            Err(IndexerError::TooManyRequests { retry_after: Duration::from_secs(wait) })
        }
        _ => expect_ok(response),
    }
}

/// The answer to a search.
fn search_answer(response: &HttpResponse) -> Result<Value, IndexerError> {
    check_status(response)?;
    expect_json(response)?;
    json_body(response)
}

/// Whether an error can mean that the site does not take the `mam_id`, for which it may as well
/// show a page to log in at. A site in trouble, a limit on requests and a missing page say
/// nothing about the session.
fn may_be_refusal(error: &IndexerError) -> bool {
    match error {
        IndexerError::Auth(_) | IndexerError::Parse(_) => true,
        IndexerError::Status { status, .. } => *status < 500 && !matches!(status, 404 | 408),
        _ => false,
    }
}

impl MyAnonamouse {
    /// The session from the settings.
    fn configured(&self) -> String {
        format!("mam_id={}", self.mam_id)
    }

    /// The renewed session, when there is one.
    fn renewed(&self) -> Option<String> {
        self.session_cookies.lock().ok().and_then(|c| c.clone())
    }

    /// Keeps a session that is newer than the configured one.
    fn renew(&self, cookies: String) {
        if holds_session(&cookies)
            && let Ok(mut slot) = self.session_cookies.lock()
        {
            *slot = Some(cookies);
        }
    }

    /// Keeps the session an answer renews; most answers do.
    fn renew_from(&self, response: &HttpResponse) {
        let cookies: Vec<String> =
            response.set_cookies().into_iter().map(|(k, v)| format!("{k}={v}")).collect();
        self.renew(cookies.join("; "));
    }

    /// Drops a session the site refused, unless another request renewed it in the meantime.
    fn forget(&self, refused: &str) {
        if let Ok(mut slot) = self.session_cookies.lock()
            && slot.as_deref() == Some(refused)
        {
            *slot = None;
        }
    }

    fn has_user_vip(&self) -> bool {
        let class = self.user_class.lock().ok().and_then(|c| c.as_ref().and_then(|(_, class)| class.clone()));
        class.is_some_and(|c| c.eq_ignore_ascii_case("VIP") || c.eq_ignore_ascii_case("Elite VIP"))
    }

    /// Asks for the class of the user with the given session.
    async fn ask_user_class(
        &self,
        session: &Session,
        cookies: &str,
    ) -> Result<(Option<String>, HttpResponse), IndexerError> {
        let mut req = HttpRequest::get(format!("{}/jsonLoad.php", self.base_url.trim_end_matches('/')))
            .header("Accept", ACCEPT_JSON);
        req.cookies = Some(cookies.to_string());
        req.timeout = Some(session.timeout);
        req.rate_limit = self.rate_limit();
        let response = session.http.send(&req).await?;
        check_status(&response)?;
        let class = text(&json_body(&response)?, "classname").map(|c| c.trim().to_string());
        Ok((class, response))
    }

    /// Learns the class of the user, and with it whether the site still takes the renewed session.
    /// When that is in doubt the configured one is tried, which may have been pasted in anew. The
    /// renewed one is dropped only when the site takes the other: it may be the only good one.
    async fn fetch_user_class(&self, session: &Session) -> Result<(), IndexerError> {
        let sent = self.renewed().unwrap_or_else(|| self.configured());
        let mut answer = self.ask_user_class(session, &sent).await;
        let in_doubt = match &answer {
            // An answer that names no class may be the one for guests.
            Ok((class, _)) => class.is_none(),
            Err(e) => may_be_refusal(e),
        };
        // Another request may have renewed the session in the meantime.
        let next = self.renewed().filter(|c| *c != sent).unwrap_or_else(|| self.configured());
        if in_doubt && next != sent {
            let second = self.ask_user_class(session, &next).await;
            let taken = matches!(&second, Ok((class, _)) if class.is_some() || answer.is_err());
            if taken {
                self.forget(&sent);
            }
            if taken || answer.is_err() {
                answer = second;
            }
        }
        let (class, response) = answer?;
        self.renew_from(&response);
        if let Ok(mut slot) = self.user_class.lock() {
            *slot = Some((Instant::now(), class));
        }
        Ok(())
    }

    fn download_url(&self, id: i64, can_use_token: bool) -> String {
        let mut url = format!("{}tor/download.php?tid={id}", self.base_url);
        if self.use_freeleech_wedge && can_use_token {
            url.push_str("&fl=1");
        }
        url
    }

    fn release(&self, item: &Value, has_user_vip: bool) -> Release {
        let id = int(item, "id").unwrap_or(0);
        let title = text(item, "title").unwrap_or_default();
        let mut release = Release {
            title: Some(title.clone()),
            description: text(item, "description"),
            book_title: Some(title),
            ..Release::default()
        };

        if let Some(info) = text(item, "author_info").filter(|a| !a.trim().is_empty())
            && let Ok(authors) = serde_json::from_str::<OrderedMap>(&info)
        {
            let author = authors
                .0
                .iter()
                .take(5)
                .map(|(_, v)| {
                    html_decode(&match v {
                        Value::String(s) => s.clone(),
                        Value::Null => String::new(),
                        other => other.to_string(),
                    })
                })
                .collect::<Vec<_>>()
                .join(", ");
            if !author.trim().is_empty() {
                if let Some(t) = release.title.as_mut() {
                    t.push_str(" by ");
                    t.push_str(&author);
                }
                release.author = Some(author);
            }
        }

        let mut marks: Vec<String> = Vec::new();
        if let Some(language) = text(item, "lang_code").filter(|l| !l.is_empty()) {
            marks.push(language);
        }
        if let Some(filetype) = text(item, "filetype").filter(|f| !f.is_empty()) {
            marks.push(filetype.to_uppercase());
        }
        if let Some(t) = release.title.as_mut() {
            if !marks.is_empty() {
                t.push_str(&format!(" [{}]", marks.join(" / ")));
            }
            if flag(item, "vip") {
                t.push_str(" [VIP]");
            }
        }

        let free =
            flag(item, "free") || flag(item, "personal_freeleech") || (has_user_vip && flag(item, "fl_vip"));
        let seeders = int32(item, "seeders").unwrap_or(0);
        release.download_url = Some(self.download_url(id, !free));
        release.info_url = Some(format!("{}t/{id}", self.base_url));
        release.guid = release.info_url.clone();
        release.categories =
            self.info.categories.from_tracker(&int(item, "category").unwrap_or(0).to_string());
        release.publish_date = text(item, "added").and_then(|a| utc_datetime(&a));
        release.grabs = int32(item, "times_completed");
        release.files = int32(item, "numfiles");
        release.seeders = Some(seeders);
        release.peers = Some(int32(item, "leechers").unwrap_or(0) + seeders);
        release.size = text(item, "size").and_then(|s| crate::parse_util::bytes(&s));
        release.download_volume_factor = Some(if free { 0.0 } else { 1.0 });
        release.upload_volume_factor = Some(1.0);
        release.minimum_ratio = Some(1.0);
        release.minimum_seed_time = Some(259_200);
        release
    }
}

#[async_trait]
impl Indexer for MyAnonamouse {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn page_size(&self) -> usize {
        100
    }

    fn cookies(&self) -> Option<String> {
        Some(self.renewed().unwrap_or_else(|| self.configured()))
    }

    /// Whether the site may have refused a renewed session, which the configured one can take the
    /// place of.
    fn login_needed(&self, response: &HttpResponse) -> bool {
        !is_torrent(response)
            && self.renewed().is_some()
            && search_answer(response).is_err_and(|e| may_be_refusal(&e))
    }

    async fn login(&self, session: &Session) -> Result<SessionUpdate, IndexerError> {
        self.fetch_user_class(session).await?;
        Ok(SessionUpdate { cookies: Some(self.renewed()) })
    }

    /// Searches and downloads renew the session alike. A page for guests can set a `mam_id` of
    /// its own, which must not take the place of the member's.
    fn renewed_session(&self, response: &HttpResponse) -> Option<String> {
        if is_torrent(response) || search_answer(response).is_ok() {
            self.renew_from(response);
        }
        self.renewed()
    }

    async fn prepare(&self, session: &Session) -> Result<(), IndexerError> {
        if !self.restored.swap(true, Ordering::Relaxed)
            && let Some(stored) = &session.cookies
        {
            self.renew(stored.clone());
        }
        let fresh = self
            .user_class
            .lock()
            .ok()
            .is_some_and(|c| c.as_ref().is_some_and(|(at, _)| at.elapsed() < USER_CLASS_TTL));
        if fresh {
            return Ok(());
        }
        self.fetch_user_class(session).await
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        static NON_WORD: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"(?i)[^\w]+").unwrap_or_else(|e| panic!("{e}")));
        if !matches!(query.kind, SearchType::Book | SearchType::Search) {
            return Ok(Vec::new());
        }
        let term = NON_WORD.replace_all(&query.sanitized_term(), " ").trim().to_string();
        if super::common::has_term(query) && term.is_empty() {
            tracing::debug!(term = query.term(), "the search term is empty once sanitized; not searching");
            return Ok(Vec::new());
        }
        let search_type = match self.search_type {
            1 => "active",
            2 => "fl",
            3 => "fl-VIP",
            4 => "VIP",
            5 => "nVIP",
            _ => "all",
        };
        let mut params = Params::new();
        params.set("tor[text]", term);
        params.set("tor[searchType]", search_type);
        params.set("tor[srchIn][title]", "true");
        params.set("tor[srchIn][author]", "true");
        params.set("tor[srchIn][narrator]", "true");
        params.set("tor[searchIn]", "torrents");
        params.set("tor[sortType]", "default");
        params.set("tor[startNumber]", query.offset.unwrap_or(0).to_string());
        params.set("perpage", query.limit.map_or_else(|| "100".to_string(), |l| l.to_string()));
        params.set("thumbnails", "1");
        params.set("description", "1");
        if self.search_in_description {
            params.set("tor[srchIn][description]", "true");
        }
        if self.search_in_series {
            params.set("tor[srchIn][series]", "true");
        }
        if self.search_in_filenames {
            params.set("tor[srchIn][filenames]", "true");
        }
        for (index, language) in self.search_languages.iter().enumerate() {
            params.set(&format!("tor[browse_lang][{index}]"), language);
        }
        let categories = self.info.categories.to_tracker(&query.categories, false);
        if categories.is_empty() {
            params.set("tor[cat][]", "0");
        } else {
            for (index, category) in categories.iter().enumerate() {
                params.set(&format!("tor[cat][{index}]"), category);
            }
        }
        let url = format!("{}tor/js/loadSearchJSONbasic.php?{}", self.base_url, params.query());
        Ok(vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_JSON))]]])
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let json = search_answer(response)?;
        if text(&json, "error").is_some_and(|e| e.to_lowercase().starts_with("nothing returned, out of")) {
            return Ok(Vec::new());
        }
        let Some(items) = field(&json, "data").and_then(Value::as_array) else {
            let message =
                text(&json, "message").unwrap_or_else(|| "Check the logs for more information.".into());
            return Err(IndexerError::Parse(format!(
                "Unexpected response content from indexer request: {message}"
            )));
        };
        let has_user_vip = self.has_user_vip();
        Ok(items.iter().map(|item| self.release(item, has_user_vip)).collect())
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
