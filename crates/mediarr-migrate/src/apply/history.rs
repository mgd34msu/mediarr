//! History and the blocklist, kept with their dates, for the titles that were imported.
//! What happened once does not change, so a later run brings what is new alone.
//!
//! Records are written in batches, each batch with its records in the importer's memory in
//! the same transaction, so that a run that stops part way never writes one twice.

use std::collections::{BTreeMap, HashSet};

use mediarr_core::entity::history as history_row;
use mediarr_core::history::HistoryEventType;
use mediarr_core::{Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QuerySelect};
use mediarr_downloads::entity::blocklist as block_row;
use mediarr_releases::ReleaseKind;
use mediarr_releases::quality;
use serde_json::{Value, json};

use super::indexers::NamesHere;
use super::library::languages;
use super::quality::quality_id;
use crate::ctx::{Ctx, MapKey, upsert};
use crate::model::SourceApp;
use crate::source::SourceData;
use crate::value as v;

const BATCH: usize = 500;

fn kind_of(app: SourceApp) -> ReleaseKind {
    match app {
        SourceApp::Radarr => ReleaseKind::Movie,
        SourceApp::Sonarr => ReleaseKind::Episode,
        _ => ReleaseKind::Music,
    }
}

fn event_of(app: SourceApp, value: Option<&Value>) -> (HistoryEventType, Option<String>) {
    let name = match value {
        Some(Value::String(s)) => s.clone(),
        Some(other) => {
            let n = v::as_i64(other).unwrap_or(0);
            let names: &[&str] = match app {
                SourceApp::Radarr => &[
                    "unknown",
                    "grabbed",
                    "seriesFolderImported",
                    "downloadFolderImported",
                    "downloadFailed",
                    "episodeFileDeleted",
                    "movieFileDeleted",
                    "movieFolderImported",
                    "movieFileRenamed",
                    "downloadIgnored",
                ],
                SourceApp::Sonarr => &[
                    "unknown",
                    "grabbed",
                    "seriesFolderImported",
                    "downloadFolderImported",
                    "downloadFailed",
                    "episodeFileDeleted",
                    "episodeFileRenamed",
                    "downloadIgnored",
                ],
                _ => &[
                    "unknown",
                    "grabbed",
                    "artistFolderImported",
                    "trackFileImported",
                    "downloadFailed",
                    "trackFileDeleted",
                    "trackFileRenamed",
                    "albumImportIncomplete",
                    "downloadImported",
                    "trackFileRetagged",
                    "downloadIgnored",
                ],
            };
            usize::try_from(n).ok().and_then(|n| names.get(n)).unwrap_or(&"unknown").to_string()
        }
        None => "unknown".into(),
    };
    let event = match name.as_str() {
        "grabbed" => HistoryEventType::Grabbed,
        "downloadFolderImported" | "trackFileImported" | "downloadImported" => {
            HistoryEventType::DownloadFolderImported
        }
        "downloadFailed" => HistoryEventType::DownloadFailed,
        "movieFileDeleted" | "episodeFileDeleted" | "trackFileDeleted" => HistoryEventType::FileDeleted,
        "movieFolderImported" | "seriesFolderImported" | "artistFolderImported" => {
            HistoryEventType::FolderImported
        }
        "movieFileRenamed" | "episodeFileRenamed" | "trackFileRenamed" => HistoryEventType::FileRenamed,
        "downloadIgnored" => HistoryEventType::DownloadIgnored,
        _ => return (HistoryEventType::Unknown, Some(name)),
    };
    (event, None)
}

fn owner_key(app: SourceApp) -> &'static str {
    match app {
        SourceApp::Radarr => "movieId",
        SourceApp::Sonarr => "seriesId",
        _ => "artistId",
    }
}

/// The items of a record: Sonarr's episodes, Lidarr's album and track.
fn items_of(ctx: &Ctx, src: &SourceData, app: SourceApp, record: &Value) -> Vec<i64> {
    let mut sources = Vec::new();
    match app {
        SourceApp::Sonarr => {
            let mut ids = v::ids(record, "episodeIds");
            if let Some(id) = v::i(record, "episodeId").filter(|i| *i > 0) {
                ids.push(id);
            }
            sources.extend(ids.into_iter().map(|id| format!("episode:{id}")));
        }
        SourceApp::Lidarr => {
            let mut albums = v::ids(record, "albumIds");
            if let Some(id) = v::i(record, "albumId").filter(|i| *i > 0) {
                albums.push(id);
            }
            sources.extend(albums.into_iter().map(|id| format!("album:{id}")));
            if let Some(id) = v::i(record, "trackId").filter(|i| *i > 0) {
                sources.push(format!("track:{id}"));
            }
        }
        _ => {}
    }
    let mut out: Vec<i64> =
        sources.iter().filter_map(|s| ctx.mapped(src, "item", s)).filter(|i| *i > 0).collect();
    out.sort_unstable();
    out.dedup();
    out
}

fn quality_name(kind: ReleaseKind, record: &Value) -> Option<String> {
    let id = quality_id(record)?;
    quality::find(kind, id).map(|q| q.name.to_string())
}

/// A download or information address often holds the key of the indexer in it.
fn without_keys(text: &str) -> String {
    match url::Url::parse(text) {
        Ok(url) if matches!(url.scheme(), "http" | "https") => mediarr_http::audit::redact(&url),
        _ => text.to_string(),
    }
}

/// The data of a record as text by name.
fn data_of(record: &Value) -> BTreeMap<String, String> {
    match v::get(record, "data") {
        Some(Value::Object(map)) => map
            .iter()
            .filter(|(k, _)| !crate::value::is_secret_key(k))
            .filter_map(|(k, val)| {
                let text = match val {
                    Value::Null => return None,
                    Value::String(s) => without_keys(s),
                    other => other.to_string(),
                };
                Some((k.clone(), text))
            })
            .collect(),
        _ => BTreeMap::new(),
    }
}

pub async fn history(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(app) = src.app.filter(|a| a.media_type().is_some()) else { return Ok(()) };
    let media_type = app.media_type().unwrap_or_default();
    let records = src.list("history");
    ctx.tally.found(&src.key, "history", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let kind = kind_of(app);
    let here: HashSet<i64> = history_row::Entity::find()
        .select_only()
        .column(history_row::Column::Id)
        .into_tuple::<i64>()
        .all(ctx.core.db().conn())
        .await?
        .into_iter()
        .collect();
    let indexers = NamesHere::of(ctx, src).await?;
    let total = records.len() as u64;
    let mut batch: Vec<(MapKey, history_row::ActiveModel)> = Vec::new();
    for (n, record) in records.iter().enumerate() {
        if n % 1000 == 0 {
            ctx.progress("importing", &src.key, "history", n as u64, total);
        }
        let Some(id) = v::source_id(record) else { continue };
        let label = v::text(record, "sourceTitle");
        if let Some(target) = ctx.mapped(src, "history", &id) {
            count_known(ctx, src, "history", &label, here.contains(&target));
            continue;
        }
        let Some(owner) = v::i(record, owner_key(app)).filter(|i| *i > 0) else {
            ctx.tally.skipped(&src.key, "history", &label, "it belongs to no title");
            continue;
        };
        let owner = owner.to_string();
        if ctx.removed_titles.contains_key(&Ctx::key(src, "title", &owner)) {
            ctx.tally.left_with_theirs(&src.key, "history", 1, 0);
            continue;
        }
        let Some(title_id) = ctx.mapped(src, "title", &owner) else {
            ctx.tally.skipped(&src.key, "history", &label, "its title was not imported");
            continue;
        };
        let version_id = ctx.mapped(src, "version", &owner);
        if ctx.dry_run {
            ctx.tally.imported(&src.key, "history");
            continue;
        }
        let (event, other) = event_of(app, v::get(record, "eventType"));
        let mut data = data_of(record);
        if let Some(indexer) = data.get_mut("indexer").filter(|name| !name.is_empty()) {
            *indexer = indexers.name(indexer);
        }
        if let Some(other) = other {
            data.insert("importedEvent".into(), other);
        }
        let date = v::date(record, "date").unwrap_or_else(mediarr_db::now);
        let quality = v::get(record, "quality").and_then(|_| {
            let id = quality_id(record)?;
            Some(json!({ "quality": id, "revision": v::at(record, &["quality", "revision"]).cloned().unwrap_or(json!({ "version": 1, "real": 0, "isRepack": false })) }))
        });
        let custom_formats: Vec<String> = v::arr(record, "customFormats")
            .iter()
            .filter_map(|c| c.as_str().map(str::to_string).or_else(|| v::s(c, "name")))
            .collect();
        let row = history_row::ActiveModel {
            media_type: Set(media_type.to_string()),
            title_id: Set(Some(title_id)),
            version_id: Set(version_id),
            item_ids: Set(json!(items_of(ctx, src, app, record))),
            event_type: Set(event.as_str().to_string()),
            source_title: Set(label.chars().take(2000).collect()),
            quality: Set(quality),
            quality_name: Set(quality_name(kind, record)),
            languages: Set(json!(languages(kind, record))),
            custom_formats: Set(json!(custom_formats)),
            custom_format_score: Set(v::i32_of(record, "customFormatScore").unwrap_or(0)),
            download_id: Set(v::s(record, "downloadId").filter(|d| !d.is_empty())),
            data: Set(serde_json::to_value(&data).unwrap_or_else(|_| json!({}))),
            date: Set(date),
            ..Default::default()
        };
        batch.push((Ctx::key(src, "history", &id), row));
        if batch.len() >= BATCH {
            write_history(ctx, src, std::mem::take(&mut batch)).await;
        }
    }
    if !batch.is_empty() {
        write_history(ctx, src, batch).await;
    }
    ctx.progress("importing", &src.key, "history", total, total);
    Ok(())
}

/// Counts a record an earlier run brought: it is still here, or it was deleted here and stays so.
fn count_known(ctx: &mut Ctx, src: &SourceData, kind: &str, label: &str, here: bool) {
    if here {
        ctx.tally.unchanged(&src.key, kind);
    } else {
        ctx.tally.left_removed(&src.key, kind, label);
    }
}

/// Writes a batch of history records. When the database refuses the batch they are written
/// one by one, so that one it cannot hold does not keep the others out.
async fn write_history(ctx: &mut Ctx, src: &SourceData, batch: Vec<(MapKey, history_row::ActiveModel)>) {
    if insert_history(ctx, &batch).await.is_ok() {
        return batch.iter().for_each(|_| ctx.tally.imported(&src.key, "history"));
    }
    for one in &batch {
        match insert_history(ctx, std::slice::from_ref(one)).await {
            Ok(()) => ctx.tally.imported(&src.key, "history"),
            Err(e) => ctx.tally.failed(&src.key, "history", one.1.source_title.as_ref(), e.to_string()),
        }
    }
}

async fn insert_history(ctx: &mut Ctx, rows: &[(MapKey, history_row::ActiveModel)]) -> Result<()> {
    let written: Vec<(MapKey, i64)> = ctx
        .core
        .db()
        .write(|txn| async move {
            let mut out = Vec::new();
            for (key, row) in rows {
                let stored = row.clone().insert(&*txn).await?;
                upsert(&txn, key, stored.id, None).await?;
                out.push((key.clone(), stored.id));
            }
            Ok::<_, Error>(out)
        })
        .await?;
    for (key, id) in written {
        ctx.note_key(key, id, None);
    }
    Ok(())
}

fn protocol_of(record: &Value) -> &'static str {
    match v::get(record, "protocol") {
        Some(Value::String(s)) if s.eq_ignore_ascii_case("torrent") => "torrent",
        Some(other) if v::as_i64(other) == Some(2) => "torrent",
        _ => "usenet",
    }
}

pub async fn blocklist(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(app) = src.app.filter(|a| a.media_type().is_some()) else { return Ok(()) };
    let media_type = app.media_type().unwrap_or_default();
    let records = src.list("blocklist");
    ctx.tally.found(&src.key, "blocklist", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let kind = kind_of(app);
    let here: HashSet<i64> = block_row::Entity::find()
        .select_only()
        .column(block_row::Column::Id)
        .into_tuple::<i64>()
        .all(ctx.core.db().conn())
        .await?
        .into_iter()
        .collect();
    let indexers = NamesHere::of(ctx, src).await?;
    // The entries of an import that kept a name of the install, by that name and the one here.
    let mut misnamed: BTreeMap<(String, String), Vec<i64>> = BTreeMap::new();
    let mut batch: Vec<(MapKey, block_row::ActiveModel)> = Vec::new();
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let label = v::text(record, "sourceTitle");
        let there = v::s(record, "indexer").filter(|s| !s.is_empty());
        let indexer = there.as_deref().map(|name| indexers.name(name));
        if let Some(target) = ctx.mapped(src, "blocklist", &id) {
            count_known(ctx, src, "blocklist", &label, here.contains(&target));
            if let (Some(there), Some(here)) = (there, indexer)
                && there != here
            {
                misnamed.entry((there, here)).or_default().push(target);
            }
            continue;
        }
        let owner = v::i(record, owner_key(app)).filter(|i| *i > 0).map(|i| i.to_string());
        if owner.as_ref().is_some_and(|o| ctx.removed_titles.contains_key(&Ctx::key(src, "title", o))) {
            ctx.tally.left_with_theirs(&src.key, "blocklist", 1, 0);
            continue;
        }
        let title_id = owner.as_deref().and_then(|o| ctx.mapped(src, "title", o));
        if owner.is_some() && title_id.is_none() {
            ctx.tally.skipped(&src.key, "blocklist", &label, "its title was not imported");
            continue;
        }
        let version_id = owner.as_deref().and_then(|o| ctx.mapped(src, "version", o));
        if ctx.dry_run {
            ctx.tally.imported(&src.key, "blocklist");
            continue;
        }
        let row = block_row::ActiveModel {
            media_type: Set(Some(media_type.to_string())),
            title_id: Set(title_id),
            version_id: Set(version_id),
            item_ids: Set(json!(items_of(ctx, src, app, record))),
            source_title: Set(label),
            quality: Set(quality_name(kind, record)),
            languages: Set(json!(languages(kind, record))),
            size: Set(v::i(record, "size").filter(|s| *s > 0)),
            protocol: Set(protocol_of(record).to_string()),
            indexer: Set(indexer),
            indexer_flags: Set(json!([])),
            published_at: Set(v::date(record, "publishedDate")),
            blocked_at: Set(v::date(record, "date").unwrap_or_else(mediarr_db::now)),
            message: Set(v::s(record, "message").filter(|s| !s.is_empty())),
            torrent_info_hash: Set(v::s(record, "torrentInfoHash")
                .filter(|s| !s.is_empty())
                .map(|h| h.to_uppercase())),
            download_client: Set(
                v::s(record, "downloadClient").or_else(|| v::s(record, "downloadClientName"))
            ),
            ..Default::default()
        };
        batch.push((Ctx::key(src, "blocklist", &id), row));
        if batch.len() >= BATCH {
            write_blocks(ctx, src, std::mem::take(&mut batch)).await;
        }
    }
    if !batch.is_empty() {
        write_blocks(ctx, src, batch).await;
    }
    if ctx.dry_run {
        return Ok(());
    }
    for ((there, here), targets) in misnamed {
        for ids in targets.chunks(BATCH) {
            block_row::Entity::update_many()
                .col_expr(block_row::Column::Indexer, Expr::value(here.as_str()))
                .filter(block_row::Column::Id.is_in(ids.iter().copied()))
                .filter(block_row::Column::Indexer.eq(there.as_str()))
                .exec(ctx.core.db().conn())
                .await?;
        }
    }
    Ok(())
}

/// As [`write_history`], for blocklist entries.
async fn write_blocks(ctx: &mut Ctx, src: &SourceData, batch: Vec<(MapKey, block_row::ActiveModel)>) {
    if insert_blocks(ctx, &batch).await.is_ok() {
        return batch.iter().for_each(|_| ctx.tally.imported(&src.key, "blocklist"));
    }
    for one in &batch {
        match insert_blocks(ctx, std::slice::from_ref(one)).await {
            Ok(()) => ctx.tally.imported(&src.key, "blocklist"),
            Err(e) => ctx.tally.failed(&src.key, "blocklist", one.1.source_title.as_ref(), e.to_string()),
        }
    }
}

async fn insert_blocks(ctx: &mut Ctx, rows: &[(MapKey, block_row::ActiveModel)]) -> Result<()> {
    let written: Vec<(MapKey, i64)> = ctx
        .core
        .db()
        .write(|txn| async move {
            let mut out = Vec::new();
            for (key, row) in rows {
                let stored = row.clone().insert(&*txn).await?;
                upsert(&txn, key, stored.id, None).await?;
                out.push((key.clone(), stored.id));
            }
            Ok::<_, Error>(out)
        })
        .await?;
    for (key, id) in written {
        ctx.note_key(key, id, None);
    }
    Ok(())
}
