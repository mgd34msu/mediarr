//! SceneHD: an HD scene tracker searched through the JSON answer of its browse page.

use std::sync::Arc;

use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde_json::Value;

use super::common::{
    ACCEPT_JSON, Modes, Params, category_map, int, int32, secret_textbox, text, torrent_info,
    tv_search_string, utc_datetime, validate_torrent,
};
use crate::http::{HttpRequest, HttpResponse};
use crate::indexer::{Indexer, IndexerError, IndexerInfo, IndexerRequest, RequestTiers};
use crate::model::{Privacy, Release, SearchParam as P};
use crate::native::{NativeDefinition, NativeSettings};
use crate::search::{SearchQuery, SearchType};
use crate::service::SchemaField;

pub(super) fn definition() -> NativeDefinition {
    NativeDefinition { implementation: "SceneHD", info, fields, validate, build }
}

fn info() -> IndexerInfo {
    let categories = category_map(&[
        ("2", 2045, Some("Movie/2160")),
        ("1", 2040, Some("Movie/1080")),
        ("4", 2040, Some("Movie/720")),
        ("8", 2050, Some("Movie/BD5/9")),
        ("6", 5045, Some("TV/2160")),
        ("5", 5040, Some("TV/1080")),
        ("7", 5040, Some("TV/720")),
        ("22", 2050, Some("Bluray/Complete")),
        ("10", 6000, Some("XXX")),
        ("16", 2020, Some("Subpacks")),
        ("13", 3020, Some("MVID")),
        ("9", 8000, Some("Other")),
    ]);
    torrent_info(
        "SceneHD",
        "SceneHD is Private site for HD TV / MOVIES",
        Privacy::Private,
        &["https://scenehd.org/"],
        &[],
        Modes {
            tv: &[P::Q, P::Season, P::Ep],
            movie: &[P::Q, P::ImdbId],
            music: &[P::Q],
            ..Modes::default()
        },
        categories,
    )
}

fn fields() -> Vec<SchemaField> {
    vec![secret_textbox("passkey", "Passkey", "Site Passkey")]
}

fn validate(settings: &NativeSettings) -> Vec<(String, String)> {
    match settings.opt_text("passkey") {
        None => vec![("passkey".into(), "Passkey is required".into())],
        Some(p) if p.chars().count() != 32 => {
            vec![("passkey".into(), "Passkey must be 32 characters long".into())]
        }
        Some(_) => Vec::new(),
    }
}

fn build(settings: NativeSettings) -> Result<Arc<dyn Indexer>, IndexerError> {
    Ok(Arc::new(SceneHD { info: info(), passkey: settings.text("passkey"), base_url: settings.base_url }))
}

/// The SceneHD indexer.
pub struct SceneHD {
    info: IndexerInfo,
    base_url: String,
    passkey: String,
}

impl std::fmt::Debug for SceneHD {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SceneHD").field("base_url", &self.base_url).finish_non_exhaustive()
    }
}

impl SceneHD {
    fn request(&self, term: &str, query: &SearchQuery, imdb: Option<String>) -> RequestTiers {
        let search: Vec<String> =
            [imdb, Some(term.to_string())].into_iter().flatten().filter(|s| !s.trim().is_empty()).collect();
        let mut params = Params::new();
        params.add("api", "");
        params.add("passkey", &self.passkey);
        params.add("search", search.join(" "));
        if !query.categories.is_empty() {
            params.add("cat", self.info.categories.to_tracker(&query.categories, false).join(","));
        }
        let url = format!("{}/browse.php?{}", self.base_url.trim_end_matches('/'), params.query());
        vec![vec![vec![IndexerRequest::new(HttpRequest::get(url).header("Accept", ACCEPT_JSON))]]]
    }
}

#[async_trait]
impl Indexer for SceneHD {
    fn info(&self) -> &IndexerInfo {
        &self.info
    }

    fn as_any(&self) -> &dyn std::any::Any {
        self
    }

    fn login_needed(&self, _response: &HttpResponse) -> bool {
        false
    }

    fn requests(&self, query: &SearchQuery) -> Result<RequestTiers, IndexerError> {
        Ok(match query.kind {
            SearchType::Movie => self.request(&query.sanitized_term(), query, query.full_imdb_id()),
            SearchType::Tv => self.request(&tv_search_string(query), query, query.full_imdb_id()),
            SearchType::Music | SearchType::Book | SearchType::Search => {
                self.request(&query.sanitized_term(), query, None)
            }
        })
    }

    fn parse(
        &self,
        _request: &IndexerRequest,
        response: &HttpResponse,
        _now: DateTime<Utc>,
    ) -> Result<Vec<Release>, IndexerError> {
        let content = response.text(encoding_rs::UTF_8);
        if content.contains("User not found or passkey not set") {
            return Err(IndexerError::Auth(
                "The passkey is invalid. Check the indexer configuration.".into(),
            ));
        }
        let items: Vec<Value> = serde_json::from_str(&content)
            .map_err(|e| IndexerError::Parse(format!("the answer is not a list of torrents: {e}")))?;
        let mut releases = Vec::new();
        for item in &items {
            let id = int(item, "id").unwrap_or(0);
            let details = format!("{}details.php?id={id}", self.base_url);
            let added = text(item, "added").unwrap_or_default();
            let publish_date = utc_datetime(&added).ok_or_else(|| {
                IndexerError::Parse(format!("{added:?} is not a date of the form yyyy-MM-dd HH:mm:ss"))
            })?;
            let seeders = int32(item, "seeders").unwrap_or(0);
            releases.push(Release {
                title: text(item, "name"),
                download_url: Some(format!("{}download.php?id={id}&passkey={}", self.base_url, self.passkey)),
                info_url: Some(details.clone()),
                guid: Some(details),
                categories: self.info.categories.from_tracker(&text(item, "category").unwrap_or_default()),
                publish_date: Some(publish_date),
                size: Some(int(item, "size").unwrap_or(0)),
                grabs: Some(int32(item, "times_completed").unwrap_or(0)),
                files: Some(int32(item, "numfiles").unwrap_or(0)),
                seeders: Some(seeders),
                peers: Some(int32(item, "leechers").unwrap_or(0) + seeders),
                imdb_id: crate::parse_util::imdb_id(text(item, "imdbid").as_deref()).map_or(0, i64::from),
                minimum_ratio: Some(1.0),
                minimum_seed_time: Some(0),
                download_volume_factor: Some(if int(item, "is_freeleech") == Some(1) { 0.0 } else { 1.0 }),
                upload_volume_factor: Some(1.0),
                ..Release::default()
            });
        }
        Ok(releases)
    }

    fn validate_download(&self, data: &[u8]) -> Result<(), IndexerError> {
        validate_torrent(data)
    }
}
