//! Download clients and remote path mappings.
//!
//! A client that Radarr, Sonarr and Lidarr each point at (the same kind, host and port) is one
//! client in Mediarr, with a category for each media type: the clients are merged, and each
//! install fills in the settings of its own media type.

use std::sync::Arc;

use mediarr_core::{Error, Result};
use mediarr_downloads::Downloads;
use mediarr_downloads::fields::{Field, FieldKind};
use mediarr_downloads::mappings::RemotePathMappingInput;
use mediarr_downloads::store::{DownloadClientInput, DownloadClientKind, DownloadClientView};
use serde_json::{Map, Value, json};

use super::basics::{real, tags_of};
use super::fields::{Numbered, numbered};
use crate::ctx::Ctx;
use crate::model::SourceApp;
use crate::source::SourceData;
use crate::value as v;

fn downloads(ctx: &Ctx) -> Result<Arc<Downloads>> {
    ctx.core
        .service::<Downloads>()
        .ok_or_else(|| Error::Internal("the download clients are not running".into()))
}

/// The kind of download client of an upstream implementation name.
fn kind_for<'a>(kinds: &'a [DownloadClientKind], implementation: &str) -> Option<&'a DownloadClientKind> {
    let wanted = match implementation {
        "TorrentDownloadStation" => "torrent_download_station".to_string(),
        "UsenetDownloadStation" => "usenet_download_station".to_string(),
        "TorrentFreeboxDownload" => "freebox".to_string(),
        "RQBit" | "RQbit" => "rqbit".to_string(),
        other => other.to_ascii_lowercase(),
    };
    kinds
        .iter()
        .find(|k| k.id.to_ascii_lowercase() == wanted || k.id.replace('_', "").to_ascii_lowercase() == wanted)
}

/// Whether `value` is one `field` takes.
fn fits(field: &Field, value: &Value) -> bool {
    match (&field.kind, value) {
        (FieldKind::Text | FieldKind::Password | FieldKind::Path, Value::String(text)) => {
            !text.contains(['\n', '\r']) && text.chars().count() <= 2000
        }
        (FieldKind::Number { min, max }, Value::Number(n)) => {
            n.as_i64().is_some_and(|n| (*min..=*max).contains(&n))
        }
        (FieldKind::Decimal { min, max }, Value::Number(n)) => {
            n.as_f64().is_some_and(|n| n >= *min && n <= *max)
        }
        (FieldKind::Checkbox, Value::Bool(_)) => true,
        (FieldKind::Select { options }, Value::String(text)) => options.iter().any(|o| o.value == *text),
        (FieldKind::TextList, Value::Array(items)) => items.iter().all(Value::is_string),
        _ => false,
    }
}

/// A value of a client of the kind `kind` at an install of `app` made into one `field` takes,
/// when it can be: upstream writes choices as numbers and lists as text separated by commas.
fn converted(app: SourceApp, kind: &str, field: &Field, value: &Value) -> Option<Value> {
    if fits(field, value) {
        return Some(value.clone());
    }
    let out = match (&field.kind, value) {
        (FieldKind::Select { options }, Value::Number(n)) => {
            let number = n.as_i64()?;
            match numbered(app, kind, &field.key, number) {
                Numbered::InOrder => json!(options.get(usize::try_from(number).ok()?)?.value),
                Numbered::Value(name) => json!(name),
                Numbered::Unknown => return None,
            }
        }
        (FieldKind::Select { options }, Value::String(text)) => {
            json!(
                options
                    .iter()
                    .find(|o| o.value.eq_ignore_ascii_case(text) || o.label.eq_ignore_ascii_case(text))?
                    .value
            )
        }
        (FieldKind::TextList, Value::String(text)) => {
            json!(text.split(',').map(str::trim).filter(|s| !s.is_empty()).collect::<Vec<_>>())
        }
        (FieldKind::Number { .. }, Value::String(text)) => json!(text.trim().parse::<i64>().ok()?),
        (FieldKind::Text | FieldKind::Path, Value::Number(n)) => json!(n.to_string()),
        (FieldKind::Text | FieldKind::Path, Value::Null) => json!(""),
        _ => return None,
    };
    fits(field, &out).then_some(out)
}

/// The words upstream puts into a setting's name for a media type.
fn scope_words(app: SourceApp) -> &'static [&'static str] {
    match app {
        SourceApp::Radarr => &["Movie"],
        SourceApp::Sonarr => &["Tv", "Series"],
        SourceApp::Lidarr => &["Music", "Artist"],
        _ => &[],
    }
}

/// The names a per-media setting may have at the source: the word for the media type put in
/// front of it or before any of its inner words (`movieCategory`, `recentMoviePriority`), or
/// the name as it is.
fn source_names(key: &str, words: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    for word in words {
        let mut first = word.to_ascii_lowercase();
        let mut rest = key.to_string();
        if let Some(c) = rest.get(0..1) {
            rest.replace_range(0..1, &c.to_ascii_uppercase());
        }
        first.push_str(&rest);
        out.push(first);
        for (i, c) in key.char_indices().skip(1) {
            if c.is_ascii_uppercase() {
                out.push(format!("{}{}{}", &key[..i], word, &key[i..]));
            }
        }
    }
    out.push(key.to_string());
    out
}

/// The host, port and kind a client is told apart by.
fn place(settings: &Value) -> (String, i64) {
    (
        settings.get("host").and_then(Value::as_str).unwrap_or("").trim().to_ascii_lowercase(),
        settings.get("port").and_then(Value::as_i64).unwrap_or(0),
    )
}

pub async fn clients(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("downloadClient");
    ctx.tally.found(&src.key, "downloadClient", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let Some(app) = src.app else { return Ok(()) };
    let scope = app.media_type().unwrap_or("other");
    let service = downloads(ctx)?;
    let kinds = service.kinds();
    let mut existing: Vec<DownloadClientView> = service.clients().await?;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let implementation = v::text(record, "implementation");
        let Some(kind) = kind_for(&kinds, &implementation) else {
            ctx.tally.skipped(
                &src.key,
                "downloadClient",
                &name,
                format!("Mediarr has no download client of the kind {implementation}"),
            );
            continue;
        };
        let source = v::settings_of(record);
        let mut settings = Map::new();
        let mut used: Vec<String> = Vec::new();
        for field in &kind.fields {
            if field.per_media {
                let names = source_names(&field.key, scope_words(app));
                let found = names.iter().find_map(|n| source.iter().find(|(k, _)| k.eq_ignore_ascii_case(n)));
                let Some((source_key, value)) = found else { continue };
                used.push(source_key.clone());
                if v::is_masked(value) {
                    ctx.tally.masked(&src.key, format!("download client: {name}"), source_key.clone());
                    continue;
                }
                match converted(app, &kind.id, field, value) {
                    Some(value) => {
                        let mut per = Map::new();
                        per.insert(scope.to_string(), value);
                        settings.insert(field.key.clone(), Value::Object(per));
                    }
                    None => ctx.tally.unmapped(
                        &src.key,
                        format!("download client: {name}"),
                        source_key.clone(),
                        v::shown(source_key, value),
                        format!("not a value Mediarr's {} setting takes", field.label),
                    ),
                }
            } else {
                let Some((source_key, value)) =
                    source.iter().find(|(k, _)| k.eq_ignore_ascii_case(&field.key))
                else {
                    continue;
                };
                used.push(source_key.clone());
                if v::is_masked(value) {
                    ctx.tally.masked(&src.key, format!("download client: {name}"), source_key.clone());
                    continue;
                }
                match converted(app, &kind.id, field, value) {
                    Some(value) => {
                        settings.insert(field.key.clone(), value);
                    }
                    None if value.is_null() => {}
                    None => ctx.tally.unmapped(
                        &src.key,
                        format!("download client: {name}"),
                        source_key.clone(),
                        v::shown(source_key, value),
                        format!("not a value Mediarr's {} setting takes", field.label),
                    ),
                }
            }
        }
        for (key, value) in &source {
            if !used.contains(key) && !value.is_null() && value != &json!("") {
                ctx.tally.unmapped(
                    &src.key,
                    format!("download client: {name}"),
                    key.clone(),
                    v::shown(key, value),
                    "Mediarr's client of this kind has no such setting",
                );
            }
        }
        let wanted_place = place(&Value::Object(settings.clone()));
        let mut by_name_only = false;
        let target = ctx
            .mapped(src, "downloadClient", &id)
            .filter(|t| existing.iter().any(|c| c.id == *t))
            .or_else(|| {
                existing
                    .iter()
                    .find(|c| {
                        c.implementation == kind.id
                            && ((!wanted_place.0.is_empty() && place(&c.settings) == wanted_place)
                                || (wanted_place.0.is_empty() && c.name.eq_ignore_ascii_case(&name)))
                    })
                    .map(|c| c.id)
            })
            .or_else(|| {
                // A client of the same kind and name, reached at another address (one added
                // here by hand, or reached through another name): the same client.
                let found = existing
                    .iter()
                    .find(|c| c.implementation == kind.id && c.name.eq_ignore_ascii_case(&name))
                    .map(|c| c.id);
                by_name_only = found.is_some();
                found
            });
        // A client of another kind may already have the name.
        let free_name = if target.is_none() && existing.iter().any(|c| c.name.eq_ignore_ascii_case(&name)) {
            format!("{name} ({})", src.key)
        } else {
            name.clone()
        };
        let input_of = |settings: Map<String, Value>, tags: Vec<i64>| DownloadClientInput {
            name: free_name.clone(),
            implementation: kind.id.clone(),
            enable: v::b(record, "enable").unwrap_or(true),
            priority: v::i32_of(record, "priority").unwrap_or(1).max(1),
            remove_completed_downloads: v::b(record, "removeCompletedDownloads").unwrap_or(true),
            remove_failed_downloads: v::b(record, "removeFailedDownloads").unwrap_or(true),
            settings: Value::Object(settings),
            tags,
        };
        let tags = real(tags_of(ctx, src, record));
        if ctx.dry_run {
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "downloadClient");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "downloadClient");
                    ctx.placeholder()
                }
            };
            ctx.remember(src, "downloadClient", &id, stand_in).await?;
            continue;
        }
        let outcome = match target.and_then(|t| existing.iter().find(|c| c.id == t)) {
            Some(current) => {
                // The settings of the client as it is, with this install's media type and the
                // secrets it gave filled in; Mediarr keeps a secret it is sent masked.
                // One matched by its name alone keeps how it is reached and what it was given
                // here; it only gains what it does not have, such as this media type's category.
                let mut merged = current.settings.as_object().cloned().unwrap_or_default();
                for (key, value) in settings {
                    match (merged.get_mut(&key), value) {
                        (Some(Value::Object(per)), Value::Object(mine)) => {
                            for (scope, value) in mine {
                                if !by_name_only || !per.contains_key(&scope) {
                                    per.insert(scope, value);
                                }
                            }
                        }
                        (Some(have), _) if by_name_only && !have.is_null() && have != &json!("") => {}
                        (_, value) => {
                            merged.insert(key, value);
                        }
                    }
                }
                let mut all_tags = current.tags.clone();
                all_tags.extend(tags);
                all_tags.sort_unstable();
                all_tags.dedup();
                let mut input = input_of(merged, all_tags);
                input.name = current.name.clone();
                input.enable = current.enable || input.enable;
                service.update_client(current.id, input).await.map(|c| (c, false))
            }
            None => service.create_client(input_of(settings, tags)).await.map(|c| (c, true)),
        };
        match outcome {
            Ok((client, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "downloadClient");
                } else {
                    ctx.tally.merged(&src.key, "downloadClient");
                }
                existing.retain(|c| c.id != client.id);
                ctx.remember(src, "downloadClient", &id, client.id).await?;
                existing.push(client);
            }
            Err(e) => ctx.tally.failed(&src.key, "downloadClient", &name, e.to_string()),
        }
    }
    Ok(())
}

pub async fn mappings(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("remotePathMapping");
    ctx.tally.found(&src.key, "remotePathMapping", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = downloads(ctx)?;
    let existing = service.mappings().await?;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let host = v::text(record, "host");
        let remote = v::text(record, "remotePath");
        let local = v::text(record, "localPath");
        let label = format!("{host}: {remote} → {local}");
        let same = existing.iter().find(|m| {
            m.host.eq_ignore_ascii_case(&host)
                && m.remote_path.trim_end_matches(['/', '\\']) == remote.trim_end_matches(['/', '\\'])
        });
        if let Some(found) = same {
            ctx.tally.merged(&src.key, "remotePathMapping");
            ctx.remember(src, "remotePathMapping", &id, found.id).await?;
            continue;
        }
        if ctx.dry_run {
            match ctx.core.fs().metadata(std::path::Path::new(&local)).await {
                Ok(meta) if meta.is_dir() => {
                    ctx.tally.imported(&src.key, "remotePathMapping");
                    let stand_in = ctx.placeholder();
                    ctx.remember(src, "remotePathMapping", &id, stand_in).await?;
                }
                _ => ctx.tally.skipped(
                    &src.key,
                    "remotePathMapping",
                    &label,
                    "its local path cannot be reached from this machine",
                ),
            }
            continue;
        }
        match service
            .add_mapping(RemotePathMappingInput { host, remote_path: remote, local_path: local })
            .await
        {
            Ok(mapping) => {
                ctx.tally.imported(&src.key, "remotePathMapping");
                ctx.remember(src, "remotePathMapping", &id, mapping.id).await?;
            }
            Err(e) => ctx.tally.skipped(&src.key, "remotePathMapping", &label, e.to_string()),
        }
    }
    Ok(())
}
