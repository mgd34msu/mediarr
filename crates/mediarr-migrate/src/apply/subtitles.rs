//! Bazarr: its settings, language profiles, providers and the subtitle history of each file.

use std::collections::HashMap;
use std::sync::Arc;

use mediarr_core::{Error, Result};
use mediarr_db::sea_orm::ActiveModelTrait;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_subtitles::Subtitles;
use mediarr_subtitles::entity::history as history_row;
use mediarr_subtitles::model::SubtitleProviderInput;
use mediarr_subtitles::profiles::{ANY_CUTOFF, HiMode, SubtitleProfileInput, SubtitleProfileItem};
use mediarr_subtitles::providers::FieldKind;
use mediarr_subtitles::settings::SubtitleSettings;
use serde_json::{Map, Value, json};

use crate::ctx::{Ctx, MapKey, upsert};
use crate::source::SourceData;
use crate::value as v;

fn subtitles(ctx: &Ctx) -> Result<Arc<Subtitles>> {
    ctx.core.service::<Subtitles>().ok_or_else(|| Error::Internal("subtitles are not running".into()))
}

fn ext(e: impl std::fmt::Display) -> Error {
    Error::Internal(e.to_string())
}

/// Bazarr's general settings that have a different name in Mediarr. Any other is tried under
/// its own name written in camel case.
const RENAMED: &[(&str, &str)] = &[
    ("minimum_score", "minimumScoreEpisode"),
    ("minimum_score_movie", "minimumScoreMovie"),
    ("use_scenename", "useSceneName"),
    ("subfolder", "folder"),
    ("subfolder_custom", "folderCustom"),
    ("subzero_mods", "mods"),
    ("embedded_subtitles_parser", "embeddedParser"),
    ("use_postprocessing", "postProcessing.enabled"),
    ("postprocessing_cmd", "postProcessing.command"),
    ("postprocessing_threshold", "postProcessing.threshold"),
    ("use_postprocessing_threshold", "postProcessing.useThreshold"),
    ("postprocessing_threshold_movie", "postProcessing.thresholdMovie"),
    ("use_postprocessing_threshold_movie", "postProcessing.useThresholdMovie"),
];

/// Settings of Bazarr that are about Bazarr itself, or that Mediarr does elsewhere.
const NOT_HERE: &[&str] = &[
    "ip",
    "port",
    "base_url",
    "path_mappings",
    "path_mappings_movie",
    "debug",
    "branch",
    "auto_update",
    "page_size",
    "theme",
    "use_sonarr",
    "use_radarr",
    "enabled_providers",
    "flask_secret_key",
    "serie_default_enabled",
    "serie_default_profile",
    "movie_default_enabled",
    "movie_default_profile",
    "serie_tag_enabled",
    "movie_tag_enabled",
    "instance_name",
    "hostname",
    "dont_notify_manual_actions_ignored",
];

fn camel(key: &str) -> String {
    let mut out = String::new();
    let mut upper = false;
    for c in key.chars() {
        if c == '_' {
            upper = true;
        } else if upper {
            out.extend(c.to_uppercase());
            upper = false;
        } else {
            out.push(c);
        }
    }
    out
}

/// Bazarr's text forms of true and false.
fn loose(value: &Value) -> Value {
    match value {
        Value::String(s) if s.eq_ignore_ascii_case("true") => json!(true),
        Value::String(s) if s.eq_ignore_ascii_case("false") => json!(false),
        other => other.clone(),
    }
}

fn set_path(doc: &mut Value, path: &str, value: Value) -> bool {
    let mut at = doc;
    let parts: Vec<&str> = path.split('.').collect();
    for (i, part) in parts.iter().enumerate() {
        let Some(obj) = at.as_object_mut() else { return false };
        if i + 1 == parts.len() {
            if !obj.contains_key(*part) {
                return false;
            }
            obj.insert((*part).to_string(), value);
            return true;
        }
        let Some(next) = obj.get_mut(*part) else { return false };
        at = next;
    }
    false
}

pub async fn settings(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(doc) = src.object("subtitleSettings") else { return Ok(()) };
    ctx.tally.found(&src.key, "subtitleSettings", 1);
    let service = subtitles(ctx)?;
    let current = service.settings();
    let mut out = serde_json::to_value(&current).map_err(ext)?;
    let general = v::get(doc, "general").cloned().unwrap_or(Value::Null);
    if let Value::Object(general) = &general {
        for (key, raw) in general {
            if NOT_HERE.contains(&key.as_str()) || raw.is_null() {
                continue;
            }
            let target = RENAMED
                .iter()
                .find(|(from, _)| from == key)
                .map(|(_, to)| (*to).to_string())
                .unwrap_or_else(|| camel(key));
            let value = loose(raw);
            let mut candidate = out.clone();
            let placed = set_path(&mut candidate, &target, value.clone())
                && serde_json::from_value::<SubtitleSettings>(candidate.clone()).is_ok();
            if placed {
                out = candidate;
            } else {
                ctx.tally.unmapped(
                    &src.key,
                    "subtitle settings",
                    key.clone(),
                    v::shown(key, raw),
                    "Mediarr has no such subtitle setting, or not with this value",
                );
            }
        }
    }
    let mut settings: SubtitleSettings = serde_json::from_value(out).map_err(ext)?;
    // The default profiles, by the ids the profiles get in Mediarr.
    for (media_type, enabled, profile) in [
        ("series", "serie_default_enabled", "serie_default_profile"),
        ("movie", "movie_default_enabled", "movie_default_profile"),
    ] {
        let on = v::get(&general, enabled).map(loose).and_then(|v| v.as_bool()).unwrap_or(false);
        let source = v::get(&general, profile).and_then(v::as_i64);
        let target =
            source.and_then(|p| ctx.mapped(src, "subtitleProfile", &p.to_string())).filter(|p| *p > 0);
        if on && source.is_some() && target.is_none() && !ctx.dry_run {
            ctx.tally.unmapped(
                &src.key,
                "subtitle settings",
                profile,
                source.map(|s| s.to_string()),
                "the profile was not imported",
            );
        }
        let entry = settings.default_profiles.entry(media_type.to_string()).or_default();
        entry.enabled = on && (target.is_some() || ctx.dry_run);
        entry.profile_id = target;
    }
    ctx.tally.unmapped(
        &src.key,
        "subtitle settings",
        "profiles of each series and movie",
        None,
        "Bazarr's choice of profile per title is not imported; titles get the default profiles, or set them per title",
    );
    if ctx.dry_run {
        ctx.tally.merged(&src.key, "subtitleSettings");
        return Ok(());
    }
    match service.save_settings(settings).await {
        Ok(_) => ctx.tally.merged(&src.key, "subtitleSettings"),
        Err(e) => ctx.tally.failed(&src.key, "subtitleSettings", "settings", e.to_string()),
    }
    Ok(())
}

fn truthy(value: Option<&Value>) -> bool {
    matches!(value.map(loose), Some(Value::Bool(true)))
}

pub async fn profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("subtitleProfile");
    ctx.tally.found(&src.key, "subtitleProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = subtitles(ctx)?;
    let existing = service.profiles().await.map_err(ext)?;
    for record in records {
        let Some(id) = v::i(record, "profileId").or_else(|| v::i(record, "id")).map(|i| i.to_string()) else {
            continue;
        };
        let name = v::name_of(record);
        let items: Vec<SubtitleProfileItem> = v::arr(record, "items")
            .iter()
            .enumerate()
            .filter_map(|(n, item)| {
                let language = v::s(item, "language").or_else(|| v::s(item, "code2"))?;
                let hi = match v::get(item, "hi").map(loose) {
                    Some(Value::Bool(true)) => HiMode::Required,
                    Some(Value::String(s)) if s.eq_ignore_ascii_case("never") => HiMode::Excluded,
                    _ => HiMode::Normal,
                };
                Some(SubtitleProfileItem {
                    id: v::i32_of(item, "id").unwrap_or(i32::try_from(n + 1).unwrap_or(1)),
                    language,
                    forced: truthy(v::get(item, "forced")),
                    hi,
                    audio_exclude: truthy(v::get(item, "audio_exclude")),
                    audio_only_include: truthy(v::get(item, "audio_only_include")),
                })
            })
            .collect();
        let words = |key: &str| -> Vec<String> {
            match v::get(record, key) {
                Some(Value::Array(a)) => a.iter().filter_map(|w| w.as_str().map(str::to_string)).collect(),
                Some(Value::String(s)) => serde_json::from_str::<Vec<String>>(s).unwrap_or_else(|_| {
                    s.split(',').map(|w| w.trim().to_string()).filter(|w| !w.is_empty()).collect()
                }),
                _ => Vec::new(),
            }
        };
        let asked = v::i32_of(record, "cutoff").filter(|c| *c > 0);
        let cutoff = asked.filter(|c| *c == ANY_CUTOFF || items.iter().any(|i| i.id == *c));
        if let Some(asked) = asked.filter(|_| cutoff.is_none()) {
            ctx.tally.unmapped(
                &src.key,
                format!("subtitle profile: {name}"),
                "cutoff",
                Some(asked.to_string()),
                "none of its languages has this number, so it was imported without a cutoff",
            );
        }
        let input = SubtitleProfileInput {
            name: name.clone(),
            profile_type: Default::default(),
            items,
            groups: Vec::new(),
            cutoff,
            original_format: truthy(v::get(record, "originalFormat")),
            must_contain: words("mustContain"),
            must_not_contain: words("mustNotContain"),
            tag: v::s(record, "tag").filter(|t| !t.is_empty()),
        };
        if let Err(e) = input.check() {
            ctx.tally.failed(&src.key, "subtitleProfile", &name, e);
            continue;
        }
        let target = ctx
            .mapped(src, "subtitleProfile", &id)
            .filter(|t| existing.iter().any(|p| p.id == *t))
            .or_else(|| existing.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.id))
            .or_else(|| ctx.planned_named("subtitleProfile", &name));
        if ctx.dry_run {
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "subtitleProfile");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "subtitleProfile");
                    ctx.placeholder()
                }
            };
            ctx.remember(src, "subtitleProfile", &id, stand_in).await?;
            ctx.plan_name("subtitleProfile", &name, stand_in);
            continue;
        }
        let outcome = match target {
            Some(t) => service.update_profile(t, input).await.map(|p| (p, false)),
            None => service.create_profile(input).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((profile, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "subtitleProfile");
                } else {
                    ctx.tally.merged(&src.key, "subtitleProfile");
                }
                ctx.remember(src, "subtitleProfile", &id, profile.id).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "subtitleProfile", &name, e.to_string()),
        }
    }
    Ok(())
}

pub async fn providers(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(doc) = src.object("subtitleSettings") else { return Ok(()) };
    let enabled: Vec<String> = match v::at(doc, &["general", "enabled_providers"]) {
        Some(Value::Array(list)) => list.iter().filter_map(|p| p.as_str().map(str::to_lowercase)).collect(),
        _ => Vec::new(),
    };
    let service = subtitles(ctx)?;
    let known = service.providers();
    // Every provider Bazarr has settings for or has on.
    let mut keys: Vec<String> = enabled.clone();
    for provider in &known {
        if v::get(doc, &provider.key).is_some_and(Value::is_object) && !keys.contains(&provider.key) {
            keys.push(provider.key.clone());
        }
    }
    ctx.tally.found(&src.key, "subtitleProvider", keys.len());
    for (n, key) in keys.iter().enumerate() {
        let Some(provider) = known.iter().find(|p| p.key.eq_ignore_ascii_case(key)) else {
            ctx.tally.skipped(
                &src.key,
                "subtitleProvider",
                key,
                "Mediarr has no subtitle provider of this name",
            );
            continue;
        };
        let section = v::get(doc, &provider.key).cloned().unwrap_or(Value::Null);
        let mut values = Map::new();
        for field in &provider.fields {
            let Some(raw) = v::get(&section, &field.key).filter(|r| !r.is_null()) else { continue };
            if v::is_masked(raw) {
                ctx.tally.masked(
                    &src.key,
                    format!("subtitle provider: {}", provider.name),
                    field.key.clone(),
                );
                continue;
            }
            let value = match (field.kind, loose(raw)) {
                (FieldKind::Switch, b @ Value::Bool(_)) => Some(b),
                (FieldKind::Number, n @ Value::Number(_)) => Some(n),
                (FieldKind::Number, Value::String(s)) => s.trim().parse::<f64>().ok().map(|n| json!(n)),
                (FieldKind::Chips, a @ Value::Array(_)) => Some(a),
                (FieldKind::Select, Value::String(s)) if field.options.iter().any(|(o, _)| *o == s) => {
                    Some(json!(s))
                }
                (FieldKind::Text | FieldKind::Password, Value::String(s)) => Some(json!(s)),
                (FieldKind::Text | FieldKind::Password, Value::Number(n)) => Some(json!(n.to_string())),
                _ => None,
            };
            match value {
                Some(value) => {
                    values.insert(field.key.clone(), value);
                }
                None => ctx.tally.unmapped(
                    &src.key,
                    format!("subtitle provider: {}", provider.name),
                    field.key.clone(),
                    v::shown(&field.key, raw),
                    "not a value Mediarr's provider setting takes",
                ),
            }
        }
        let on = enabled.contains(&provider.key);
        let input = SubtitleProviderInput { enabled: on, priority: i32::try_from(n).unwrap_or(0), values };
        // One that was set up here already is written over, not added.
        let set_up = provider.enabled || !provider.values.is_empty();
        let tallied = |ctx: &mut Ctx| {
            if set_up {
                ctx.tally.merged(&src.key, "subtitleProvider");
            } else {
                ctx.tally.imported(&src.key, "subtitleProvider");
            }
        };
        if ctx.dry_run {
            tallied(ctx);
            continue;
        }
        match service.save_provider(&provider.key, input.clone()).await {
            Ok(_) => tallied(ctx),
            Err(e) if on => {
                // Saved switched off, so that its settings are kept for when the rest is filled in.
                let mut off = input;
                off.enabled = false;
                match service.save_provider(&provider.key, off).await {
                    Ok(_) => ctx.tally.skipped(
                        &src.key,
                        "subtitleProvider",
                        &provider.name,
                        format!("saved switched off: {e}"),
                    ),
                    Err(e) => ctx.tally.failed(&src.key, "subtitleProvider", &provider.name, e.to_string()),
                }
            }
            Err(e) => ctx.tally.failed(&src.key, "subtitleProvider", &provider.name, e.to_string()),
        }
    }
    Ok(())
}

fn action_of(value: Option<&Value>) -> &'static str {
    match value.and_then(v::as_i64) {
        Some(0) => "deleted",
        Some(1) => "downloaded",
        Some(2) => "manual",
        Some(3) => "upgraded",
        Some(4) => "uploaded",
        Some(5) => "synced",
        Some(6) => "translated",
        _ => "modified",
    }
}

fn path_key(path: &str) -> String {
    path.trim().trim_end_matches(['/', '\\']).to_string()
}

pub async fn history(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("subtitleHistory");
    ctx.tally.found(&src.key, "subtitleHistory", records.len());
    if records.is_empty() {
        return Ok(());
    }
    // The media files of the library by where they are, with their title and media type.
    let files = ctx.core.files().all().await?;
    let mut titles: HashMap<i64, String> = HashMap::new();
    for media_type in ["movie", "series"] {
        if let Ok(ids) = ctx.core.library().title_ids(media_type).await {
            for id in ids {
                titles.insert(id, media_type.to_string());
            }
        }
    }
    let mut by_path: HashMap<String, (i64, i64)> =
        files.iter().map(|f| (path_key(&f.path), (f.id, f.title_id))).collect();
    // The files a dry run would have recorded.
    for path in &ctx.planned_files {
        by_path.entry(path_key(path)).or_insert((0, 0));
    }
    let mut batch: Vec<(MapKey, history_row::ActiveModel)> = Vec::new();
    for (n, record) in records.iter().enumerate() {
        let of = v::text(record, "_of");
        let id = v::source_id(record).unwrap_or_else(|| format!("n{n}"));
        let id = format!("{of}:{id}");
        let video = v::s(record, "video_path").or_else(|| v::s(record, "path")).unwrap_or_default();
        if ctx.mapped(src, "subtitleHistory", &id).is_some() {
            ctx.tally.merged(&src.key, "subtitleHistory");
            continue;
        }
        let Some((file_id, title_id)) = by_path.get(&path_key(&video)).copied() else {
            ctx.tally.skipped(
                &src.key,
                "subtitleHistory",
                &video,
                "no media file of the library is at this path; import the Radarr or Sonarr install first",
            );
            continue;
        };
        ctx.tally.imported(&src.key, "subtitleHistory");
        if ctx.dry_run {
            continue;
        }
        let media_type = titles
            .get(&title_id)
            .cloned()
            .unwrap_or_else(|| if of == "movie" { "movie".into() } else { "series".into() });
        let list = |key: &str| -> Value {
            match v::get(record, key) {
                Some(Value::Array(a)) => Value::Array(a.clone()),
                Some(Value::String(s)) => {
                    serde_json::from_str::<Value>(s).ok().filter(Value::is_array).unwrap_or_else(|| {
                        json!(s.split(',').map(str::trim).filter(|w| !w.is_empty()).collect::<Vec<_>>())
                    })
                }
                _ => json!([]),
            }
        };
        let score_text = v::s(record, "score");
        let (score, out_of) = match score_text.as_deref().and_then(|s| s.split_once('/')) {
            Some((a, b)) => (a.trim().parse().ok(), b.trim().parse().ok()),
            None => (v::i32_of(record, "score"), None),
        };
        let language = match v::get(record, "language") {
            Some(Value::Object(_)) => {
                v::at(record, &["language", "code2"]).and_then(|c| c.as_str().map(str::to_string))
            }
            Some(Value::String(s)) => Some(s.clone()),
            _ => None,
        };
        let row = history_row::ActiveModel {
            action: Set(action_of(v::get(record, "action")).to_string()),
            media_file_id: Set(Some(file_id)),
            title_id: Set(title_id),
            media_type: Set(media_type),
            kind: Set(if of == "movie" { "movie".into() } else { "episode".into() }),
            language: Set(language),
            provider: Set(v::s(record, "provider").filter(|p| !p.is_empty())),
            subtitle_id: Set(v::s(record, "subs_id")
                .or_else(|| v::s(record, "subsId"))
                .filter(|s| !s.is_empty())),
            score: Set(score),
            score_out_of: Set(out_of),
            description: Set(v::text(record, "description")),
            subtitles_path: Set(v::s(record, "subtitles_path").filter(|s| !s.is_empty())),
            video_path: Set(Some(video.clone())),
            matched: Set(list("matches")),
            not_matched: Set(list("dont_matches")),
            upgraded_from: Set(None),
            label: Set(v::s(record, "seriesTitle")
                .or_else(|| v::s(record, "title"))
                .unwrap_or_else(|| video.rsplit(['/', '\\']).next().unwrap_or("").to_string())),
            created_at: Set(v::date(record, "timestamp")
                .or_else(|| v::date(record, "parsed_timestamp"))
                .unwrap_or_else(mediarr_db::now)),
            ..Default::default()
        };
        batch.push((Ctx::key(src, "subtitleHistory", &id), row));
        if batch.len() >= 500 {
            write(ctx, std::mem::take(&mut batch)).await?;
        }
    }
    if !batch.is_empty() {
        write(ctx, batch).await?;
    }
    Ok(())
}

async fn write(ctx: &mut Ctx, batch: Vec<(MapKey, history_row::ActiveModel)>) -> Result<()> {
    let rows = &batch;
    let written: Vec<(MapKey, i64)> = ctx
        .core
        .db()
        .write(|txn| async move {
            let mut out = Vec::new();
            for (key, row) in rows {
                let stored = row.clone().insert(&*txn).await?;
                upsert(&txn, key, stored.id).await?;
                out.push((key.clone(), stored.id));
            }
            Ok::<_, Error>(out)
        })
        .await?;
    for (key, id) in written {
        ctx.note_key(key, id);
    }
    Ok(())
}
