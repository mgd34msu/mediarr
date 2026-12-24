//! What announcements say about titles, files and releases, built from the library.

use std::collections::BTreeMap;

use mediarr_core::Core;
use mediarr_core::announce::{FileInfo, Image, ItemInfo, ReleaseInfo, TitleInfo};
use mediarr_core::files::MediaFile;
use mediarr_core::media::library::{Item, Title, Version};
use mediarr_downloads::Downloads;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::original_language_of;
use mediarr_releases::parser;
use serde_json::Value;

use crate::local::{GrabInfo, three_letter_code};

fn strings(value: Option<&Value>) -> Vec<String> {
    match value {
        Some(Value::Array(list)) => list
            .iter()
            .filter_map(|v| {
                v.as_str()
                    .map(str::to_string)
                    .or_else(|| v.get("name").and_then(Value::as_str).map(str::to_string))
            })
            .collect(),
        Some(Value::String(s)) => vec![s.clone()],
        _ => Vec::new(),
    }
}

/// The pictures of a title: `data.images`, as `[{kind, url}]` or upstream's
/// `[{coverType, remoteUrl}]`.
pub fn images_of(data: &Value) -> Vec<Image> {
    data.get("images")
        .and_then(Value::as_array)
        .map(|list| {
            list.iter()
                .filter_map(|i| {
                    let kind = i.get("kind").or_else(|| i.get("coverType")).and_then(Value::as_str)?;
                    let url = i.get("url").or_else(|| i.get("remoteUrl")).and_then(Value::as_str)?;
                    Some(Image { kind: kind.to_string(), url: url.to_string() })
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Ratings by source: `data.ratings` as `{source: number}` or `{source: {value}}`.
pub fn ratings_of(data: &Value) -> BTreeMap<String, f64> {
    data.get("ratings")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(source, v)| {
                    let value = v.as_f64().or_else(|| v.get("value").and_then(Value::as_f64))?;
                    Some((source.clone(), value))
                })
                .collect()
        })
        .unwrap_or_default()
}

/// The title as announcements describe it, about one of its versions when given.
pub async fn title_info(core: &Core, title: &Title, version: Option<&Version>) -> TitleInfo {
    let descriptor = core.library().registry().get(&title.media_type).cloned();
    let mut tag_ids = title.tags.clone();
    if let Some(version) = version {
        tag_ids.extend(version.tags.iter().copied());
    }
    tag_ids.sort_unstable();
    tag_ids.dedup();
    let labels = match core.tags().list().await {
        Ok(tags) => tags.into_iter().filter(|t| tag_ids.contains(&t.id)).map(|t| t.label).collect(),
        Err(_) => Vec::new(),
    };
    let release_date = descriptor.as_ref().and_then(|d| {
        d.calendar
            .iter()
            .filter(|c| c.item_kind.is_none())
            .find_map(|c| title.data.get(&c.key).and_then(Value::as_str).map(str::to_string))
    });
    TitleInfo {
        id: title.id,
        media_type: title.media_type.clone(),
        media_label: descriptor
            .as_ref()
            .map(|d| d.title_label.clone())
            .unwrap_or_else(|| title.media_type.clone()),
        name: title.name.clone(),
        year: title.year,
        foreign_id: title.foreign_id.clone(),
        links: title.links.clone(),
        overview: title.overview.clone(),
        genres: strings(title.data.get("genres")),
        original_language: title.data.get("originalLanguage").and_then(Value::as_str).map(str::to_string),
        original_language_code: original_language_of(title)
            .map(three_letter_code)
            .filter(|code| !code.is_empty())
            .map(str::to_string),
        tags: labels,
        tag_ids,
        images: images_of(&title.data),
        version_id: version.map(|v| v.id),
        version_name: version.map(|v| v.name.clone()),
        path: version.map(|v| v.path.clone()),
        ratings: ratings_of(&title.data),
        release_date,
        data: title.data.clone(),
    }
}

/// Items as announcements describe them.
pub fn item_infos(items: &[Item], ids: &[i64]) -> Vec<ItemInfo> {
    items
        .iter()
        .filter(|i| ids.contains(&i.id))
        .map(|item| ItemInfo {
            id: item.id,
            kind: item.kind.clone(),
            parent_number: item
                .parent_id
                .and_then(|p| items.iter().find(|i| i.id == p))
                .and_then(|p| p.number),
            number: item.number,
            name: item.name.clone(),
            date: ["airDate", "releaseDate"]
                .iter()
                .find_map(|k| item.data.get(*k).and_then(Value::as_str).map(str::to_string)),
            foreign_id: item.foreign_id.clone(),
            data: item.data.clone(),
        })
        .collect()
}

/// A file of the library as announcements describe it.
pub fn file_info(file: &MediaFile, format_names: &[String], source_path: Option<String>) -> FileInfo {
    let version =
        file.quality.get("revision").and_then(|r| r.get("version")).and_then(Value::as_i64).unwrap_or(1);
    FileInfo {
        id: file.id,
        relative_path: file.relative_path.clone(),
        path: file.path.clone(),
        quality: Some(file.quality_name.clone()),
        quality_version: i32::try_from(version).unwrap_or(1),
        release_group: file.release_group.clone(),
        scene_name: file.scene_name.clone(),
        edition: file.edition.clone(),
        size: file.size,
        languages: file.languages.clone(),
        custom_formats: format_names.to_vec(),
        custom_format_score: file.custom_format_score,
        media_info: file.media_info.as_ref().map(|m| m.summary()),
        added_at: file.added_at,
        source_path,
        recycle_bin_path: None,
    }
}

/// The release a download was grabbed as, as announcements describe it. `kind` is what it is a
/// release of, when it is for a title of the library.
pub async fn release_info(
    core: &Core,
    kind: Option<ReleaseKind>,
    grab: &GrabInfo,
    quality: Option<String>,
    formats: &[String],
    score: i32,
) -> ReleaseInfo {
    let parsed = kind.map(|kind| parser::parse(kind, &grab.title));
    let episodes = parsed.as_ref().and_then(|p| p.episode.as_ref());
    let release_type = episodes
        .and_then(|e| serde_json::to_value(e.release_type()).ok())
        .and_then(|name| name.as_str().map(str::to_string));
    ReleaseInfo {
        title: grab.title.clone(),
        indexer: grab.indexer.clone(),
        size: grab.size,
        quality: quality.or_else(|| grab.quality.clone()),
        quality_version: parsed.as_ref().map_or(1, |p| p.quality.revision.version),
        custom_formats: formats.to_vec(),
        custom_format_score: score,
        languages: grab.languages.clone(),
        release_group: parsed.and_then(|p| p.release_group),
        release_type,
        indexer_flags: grab.indexer_flags.clone(),
        protocol: grab.protocol.clone(),
        download_client: grab.client.clone(),
        download_client_type: client_type(core, grab.client.as_deref()).await,
        download_id: grab.download_id.clone(),
        published_at: None,
    }
}

/// What kind of client the one of this name is: `SABnzbd`.
pub(crate) async fn client_type(core: &Core, name: Option<&str>) -> Option<String> {
    let name = name.filter(|name| !name.is_empty())?;
    let clients = core.service::<Downloads>()?.clients().await.ok()?;
    clients.into_iter().find(|client| client.name == name).map(|client| client.implementation_name)
}
