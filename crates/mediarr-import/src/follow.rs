//! History and announcements of what the download service does: releases grabbed and
//! downloads that failed. The download service publishes them on the event bus; this turns
//! them into history records (upstream's `HistoryService` handlers) and announcements.

use std::sync::Arc;

use mediarr_core::announce::Body;
use mediarr_core::events::{Action, Received};
use mediarr_core::history::{HistoryEventType, NewHistory};
use mediarr_core::media::library::{Title, TitleDetail, Version};
use mediarr_releases::custom_formats::{FormatInput, flag_bits_by_name, matching, original_language_of};
use mediarr_releases::decision::settled_languages;
use mediarr_releases::language::Language;
use mediarr_releases::parser::model::ParsedRelease;
use serde_json::Value;

use crate::announce::{item_infos, release_info, title_info};
use crate::local::GrabInfo;
use crate::pipeline::Pipeline;

/// The events of the download service that go into the history.
const FOLLOWED: [&str; 4] = ["grab", "downloadFailed", "downloadIgnored", "importIncomplete"];

/// Follows the event bus until it closes.
pub fn spawn(pipeline: Arc<Pipeline>) {
    let mut events = pipeline.core().events().subscribe();
    // The bus forgets what a slow follower has not taken yet, and a library refresh publishes
    // much in a short time. So what matters here is taken off it at once and queued.
    let (queue, mut queued) = tokio::sync::mpsc::unbounded_channel();
    tokio::spawn(async move {
        loop {
            match events.recv().await {
                Received::Event(event) => {
                    if FOLLOWED.contains(&event.resource.as_str()) && queue.send(event).is_err() {
                        break;
                    }
                }
                Received::Skipped(count) => {
                    tracing::warn!(count, "the history follower fell behind; some grabs were not recorded");
                }
                Received::Closed => break,
            }
        }
    });
    tokio::spawn(async move {
        while let Some(event) = queued.recv().await {
            let outcome = match (event.resource.as_str(), event.action) {
                ("grab", Action::Created) => match event.id {
                    Some(id) => grabbed(&pipeline, id).await,
                    None => Ok(()),
                },
                ("downloadFailed", Action::Created) => match event.id {
                    Some(id) => failed(&pipeline, id, &event.body).await,
                    None => Ok(()),
                },
                ("downloadIgnored", Action::Created) => match event.id {
                    Some(id) => noted(&pipeline, id, &event.body, HistoryEventType::DownloadIgnored).await,
                    None => Ok(()),
                },
                ("importIncomplete", Action::Created) => match event.id {
                    Some(id) => noted(&pipeline, id, &event.body, HistoryEventType::ImportIncomplete).await,
                    None => Ok(()),
                },
                _ => Ok(()),
            };
            if let Err(error) = outcome {
                tracing::warn!(%error, resource = %event.resource, "the history of a download could not be recorded");
            }
        }
    });
}

/// What the history keeps of a download link. It carries the key to the indexer, in its query or
/// somewhere in its path, and a saved key is not shown again; so of a web address only the site is
/// kept, and of a magnet link what names the torrent.
fn kept_download_url(link: &str) -> String {
    if let Some(query) = link.strip_prefix("magnet:?") {
        let names: Vec<&str> = query.split('&').filter(|part| part.starts_with("xt=")).collect();
        return format!("magnet:?{}", names.join("&"));
    }
    match mediarr_http::Url::parse(link) {
        Ok(url) if url.has_host() => format!("{}/", url.origin().ascii_serialization()),
        _ => String::new(),
    }
}

/// A release's id as the history keeps it: usually the address of its page at the indexer, whose
/// secret parts are left out.
fn kept_guid(guid: &str) -> String {
    match mediarr_http::Url::parse(guid) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => mediarr_http::audit::redact(&url),
        Ok(url) if url.scheme() == "magnet" => kept_download_url(guid),
        _ => guid.to_string(),
    }
}

/// A grab with the languages its release was chosen by: one that names none is in the title's
/// original language. The stored grab has what the name says.
fn in_its_languages(grab: GrabInfo, title: &Title) -> GrabInfo {
    let original = original_language_of(title);
    let named: Vec<Language> = grab.languages.iter().filter_map(|name| Language::by_name(name)).collect();
    if named.len() < grab.languages.len() || (named.is_empty() && original.is_none()) {
        return grab;
    }
    let settled = settled_languages(named, original);
    GrabInfo { languages: settled.iter().map(|language| language.name().to_string()).collect(), ..grab }
}

async fn grabbed(pipeline: &Pipeline, grab_id: i64) -> mediarr_core::Result<()> {
    let Some(grab) = pipeline.grab_by_id(grab_id).await else { return Ok(()) };
    let Some(title_id) = grab.title_id else {
        // A release grabbed from a search of the indexers, for no title of the library.
        let release = release_info(pipeline.core(), None, &grab, None, &[], 0).await;
        pipeline.core().events().announce(Body::ReleaseGrab { release });
        return Ok(());
    };
    let Ok(detail) = pipeline.core().library().get_title(title_id).await else { return Ok(()) };
    let grab = in_its_languages(grab, &detail.title);
    let row = grab_row(pipeline, grab_id).await?;
    let version_id = row.as_ref().and_then(|r| r.version_id);
    let release: Option<mediarr_downloads::model::Release> =
        row.as_ref().and_then(|r| serde_json::from_value(r.release.clone()).ok());
    let mut data = std::collections::BTreeMap::new();
    if let Some(indexer) = &grab.indexer {
        data.insert("indexer".to_string(), indexer.clone());
    }
    if let Some(client) = &grab.client {
        data.insert("downloadClient".to_string(), client.clone());
        data.insert("downloadClientName".to_string(), client.clone());
    }
    if let Some(release) = &release {
        data.insert("downloadUrl".to_string(), kept_download_url(&release.download_url));
        if let Some(guid) = &release.guid {
            // Feeds often use the download link as the id of a release.
            let kept = if *guid == release.download_url { kept_download_url(guid) } else { kept_guid(guid) };
            data.insert("guid".to_string(), kept);
        }
        if let Some(size) = release.size {
            data.insert("size".to_string(), size.to_string());
        }
        if let Some(published) = release.published_at {
            data.insert("publishedDate".to_string(), published.to_rfc3339());
        }
        if !release.indexer_flags.is_empty() {
            data.insert("indexerFlags".to_string(), release.indexer_flags.join(", "));
        }
        data.insert("protocol".to_string(), release.protocol.as_str().to_string());
    }
    let kind = pipeline.releases().kind_of(&detail.title.media_type).ok();
    let parsed = kind.map(|k| mediarr_releases::parser::parse(k, &grab.title));
    let quality = parsed.as_ref().map(|p| p.quality);
    pipeline
        .core()
        .history()
        .record(NewHistory {
            media_type: detail.title.media_type.clone(),
            title_id: Some(title_id),
            version_id,
            item_ids: grab.item_ids.clone(),
            event_type: Some(HistoryEventType::Grabbed),
            source_title: grab.title.clone(),
            quality: quality.map(|q| serde_json::to_value(q.stored()).unwrap_or_default()),
            quality_name: grab.quality.clone().or_else(|| quality.map(|q| q.quality.name.to_string())),
            languages: grab.languages.clone(),
            custom_formats: Vec::new(),
            custom_format_score: 0,
            download_id: grab.download_id.clone(),
            data,
        })
        .await?;
    let version = detail.title.versions.iter().find(|v| Some(v.id) == version_id);
    let title = title_info(pipeline.core(), &detail.title, version).await;
    let (formats, score) = match &parsed {
        Some(parsed) => formats_of(pipeline, &detail, version, &grab, parsed).await,
        None => Default::default(),
    };
    let mut announced = release_info(pipeline.core(), kind, &grab, None, &formats, score).await;
    announced.published_at = release.as_ref().and_then(|r| r.published_at);
    pipeline.core().events().announce(Body::Grab {
        title,
        items: item_infos(&detail.items, &grab.item_ids),
        release: announced,
    });
    Ok(())
}

/// The names of the custom formats a grabbed release matches, and its score for the version it
/// is for.
async fn formats_of(
    pipeline: &Pipeline,
    detail: &TitleDetail,
    version: Option<&Version>,
    grab: &GrabInfo,
    parsed: &ParsedRelease,
) -> (Vec<String>, i32) {
    let media_type = &detail.title.media_type;
    let formats = pipeline.releases().custom_formats(media_type).await.unwrap_or_default();
    let languages: Vec<Language> = grab.languages.iter().filter_map(|name| Language::by_name(name)).collect();
    let input = FormatInput::from_release(
        parsed,
        grab.size.unwrap_or(0),
        flag_bits_by_name(parsed.kind, &grab.indexer_flags),
        &languages,
        original_language_of(&detail.title),
        detail.title.year,
    );
    let found = matching(&formats, &input, parsed.kind);
    let ids: Vec<i64> = found.iter().map(|format| format.id).collect();
    let profile = match version {
        Some(version) => pipeline.profile_of(media_type, version).await,
        None => None,
    };
    let score = profile.map_or(0, |profile| profile.format_score(&ids));
    (found.into_iter().map(|format| format.name.clone()).collect(), score)
}

/// The stored grab, for what [`Pipeline::grab_by_id`] does not tell.
async fn grab_row(
    pipeline: &Pipeline,
    grab_id: i64,
) -> mediarr_core::Result<Option<mediarr_downloads::entity::grab::Model>> {
    use mediarr_db::sea_orm::EntityTrait;
    Ok(mediarr_downloads::entity::grab::Entity::find_by_id(grab_id).one(pipeline.core().db().conn()).await?)
}

/// A download put in the history as ignored, or as only partly imported.
async fn noted(
    pipeline: &Pipeline,
    grab_id: i64,
    body: &Value,
    kind: HistoryEventType,
) -> mediarr_core::Result<()> {
    let Some(grab) = pipeline.grab_by_id(grab_id).await else { return Ok(()) };
    let Some(title_id) = grab.title_id else { return Ok(()) };
    let Ok(detail) = pipeline.core().library().get_title(title_id).await else { return Ok(()) };
    let grab = in_its_languages(grab, &detail.title);
    let version_id = grab_row(pipeline, grab_id).await?.and_then(|row| row.version_id);
    let mut data = std::collections::BTreeMap::new();
    if let Some(message) = body.get("message").and_then(Value::as_str) {
        data.insert("message".to_string(), message.to_string());
    }
    if let Some(client) = &grab.client {
        data.insert("downloadClient".to_string(), client.clone());
        data.insert("downloadClientName".to_string(), client.clone());
    }
    if let Some(indexer) = &grab.indexer {
        data.insert("indexer".to_string(), indexer.clone());
    }
    pipeline
        .core()
        .history()
        .record(NewHistory {
            media_type: detail.title.media_type.clone(),
            title_id: Some(title_id),
            version_id,
            item_ids: grab.item_ids.clone(),
            event_type: Some(kind),
            source_title: grab.title.clone(),
            quality: None,
            quality_name: grab.quality.clone(),
            languages: grab.languages.clone(),
            custom_formats: Vec::new(),
            custom_format_score: 0,
            download_id: grab.download_id.clone(),
            data,
        })
        .await?;
    Ok(())
}

async fn failed(pipeline: &Pipeline, grab_id: i64, body: &Value) -> mediarr_core::Result<()> {
    let Some(grab) = pipeline.grab_by_id(grab_id).await else { return Ok(()) };
    let Some(title_id) = grab.title_id else { return Ok(()) };
    let Ok(detail) = pipeline.core().library().get_title(title_id).await else { return Ok(()) };
    let grab = in_its_languages(grab, &detail.title);
    let version_id = grab_row(pipeline, grab_id).await?.and_then(|row| row.version_id);
    let message = body.get("message").and_then(Value::as_str).unwrap_or("The download failed").to_string();
    let mut data = std::collections::BTreeMap::new();
    data.insert("message".to_string(), message.clone());
    if let Some(client) = &grab.client {
        data.insert("downloadClient".to_string(), client.clone());
        data.insert("downloadClientName".to_string(), client.clone());
    }
    if let Some(indexer) = &grab.indexer {
        data.insert("indexer".to_string(), indexer.clone());
    }
    pipeline
        .core()
        .history()
        .record(NewHistory {
            media_type: detail.title.media_type.clone(),
            title_id: Some(title_id),
            version_id,
            item_ids: grab.item_ids.clone(),
            event_type: Some(HistoryEventType::DownloadFailed),
            source_title: grab.title.clone(),
            quality: None,
            quality_name: grab.quality.clone(),
            languages: grab.languages.clone(),
            custom_formats: Vec::new(),
            custom_format_score: 0,
            download_id: grab.download_id.clone(),
            data,
        })
        .await?;
    // Upstream Lidarr's `DownloadFailedEvent` reaching the notifications.
    let version = detail.title.versions.iter().find(|v| Some(v.id) == version_id);
    let title = title_info(pipeline.core(), &detail.title, version.or(detail.title.versions.first())).await;
    let kind = pipeline.releases().kind_of(&detail.title.media_type).ok();
    let release = release_info(pipeline.core(), kind, &grab, grab.quality.clone(), &[], 0).await;
    pipeline.core().events().announce(Body::DownloadFailure {
        title: Some(title),
        items: item_infos(&detail.items, &grab.item_ids),
        release,
        message,
    });
    Ok(())
}
