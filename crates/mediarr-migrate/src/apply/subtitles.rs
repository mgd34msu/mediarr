//! Bazarr: its settings, language profiles, providers and the subtitle history of each file.

use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;

use chrono::{DateTime, NaiveDateTime, Utc};
use mediarr_core::settings::Section;
use mediarr_core::{Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, EntityTrait, QuerySelect};
use mediarr_subtitles::Subtitles;
use mediarr_subtitles::entity::history as history_row;
use mediarr_subtitles::model::SubtitleProviderInput;
use mediarr_subtitles::profiles::{
    ANY_CUTOFF, HiMode, SubtitleProfile, SubtitleProfileInput, SubtitleProfileItem,
};
use mediarr_subtitles::providers::FieldKind;
use mediarr_subtitles::settings::SubtitleSettings;
use serde_json::{Map, Value, json};

use super::library::inside;
use super::{Place, leave_shared, one_by_one, place};
use crate::ctx::{Ctx, MapKey, Since, upsert};
use crate::model::SourceApp;
use crate::print;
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
    ("postprocessing_threshold", "postProcessing.thresholdEpisode"),
    ("use_postprocessing_threshold", "postProcessing.useThresholdEpisode"),
    ("postprocessing_threshold_movie", "postProcessing.thresholdMovie"),
    ("use_postprocessing_threshold_movie", "postProcessing.useThresholdMovie"),
    ("use_external_webhook", "externalWebhook.enabled"),
    ("external_webhook_url", "externalWebhook.url"),
    ("external_webhook_username", "externalWebhook.username"),
    ("use_whisper_fallback", "whisperFallback.movies"),
    ("use_whisper_fallback_series", "whisperFallback.episodes"),
    ("use_whisper_fallback_on_import", "whisperFallback.onImport"),
    ("anti_captcha_provider", "captcha"),
    ("disable_all_providers_ssl_verify", "disableSslVerify"),
];

/// The settings of Bazarr's other sections that Mediarr has, as section, name and place.
const SECTIONS: &[(&str, &str, &str)] = &[
    ("subsync", "use_subsync", "sync.enabled"),
    ("subsync", "engine", "sync.engine"),
    ("subsync", "lapse_path", "sync.lapsePath"),
    ("subsync", "lapse_url", "sync.lapseUrl"),
    ("subsync", "use_subsync_threshold", "sync.useThresholdEpisode"),
    ("subsync", "subsync_threshold", "sync.thresholdEpisode"),
    ("subsync", "use_subsync_movie_threshold", "sync.useThresholdMovie"),
    ("subsync", "subsync_movie_threshold", "sync.thresholdMovie"),
    ("subsync", "debug", "sync.debug"),
    ("subsync", "force_audio", "sync.forceAudio"),
    ("subsync", "use_original_language", "sync.useOriginalLanguage"),
    ("subsync", "auto_use_original_language", "sync.autoUseOriginalLanguage"),
    ("subsync", "no_fix_framerate", "sync.noFixFramerate"),
    ("subsync", "gss", "sync.gss"),
    ("subsync", "max_offset_seconds", "sync.maxOffsetSeconds"),
    ("subsync", "quality_min_score", "sync.qualityMinScore"),
    ("subsync", "quality_max_offset_seconds", "sync.qualityMaxOffsetSeconds"),
    ("subsync", "quality_max_framerate_deviation", "sync.qualityMaxFramerateDeviation"),
    ("subsync", "concurrent_syncs", "sync.concurrentSyncs"),
    ("translator", "translator_type", "translation.translator"),
    ("translator", "default_score", "translation.defaultScore"),
    ("translator", "translator_info", "translation.translatorInfo"),
    ("translator", "gemini_model", "translation.geminiModel"),
    ("translator", "gemini_batch_size", "translation.geminiBatchSize"),
    ("translator", "lingarr_url", "translation.lingarrUrl"),
    ("translator", "lingarr_timeout", "translation.lingarrTimeout"),
    ("translator", "openai_base_url", "translation.openaiBaseUrl"),
    ("translator", "openai_model", "translation.openaiModel"),
    ("translator", "openai_batch_size", "translation.openaiBatchSize"),
    ("translator", "openai_timeout", "translation.openaiTimeout"),
    ("translator", "translate_fallback_enabled", "translation.fallbackEnabled"),
    ("translator", "translate_fallback_source_language", "translation.fallbackSourceLanguage"),
    ("anidb", "api_client", "anidb.client"),
    ("anidb", "api_client_ver", "anidb.clientVersion"),
    ("plex", "set_movie_added", "plexSetMovieAdded"),
    ("plex", "set_episode_added", "plexSetEpisodeAdded"),
];

/// The secrets Mediarr keeps beside the subtitle settings, as section, name and field.
const SECRETS: &[(&str, &str, &str)] = &[
    ("translator", "gemini_keys", "geminiKeys"),
    ("translator", "openai_api_key", "openaiApiKey"),
    ("translator", "lingarr_token", "lingarrToken"),
    ("anticaptcha", "anti_captcha_key", "antiCaptchaKey"),
    ("deathbycaptcha", "username", "deathByCaptchaUsername"),
    ("deathbycaptcha", "password", "deathByCaptchaPassword"),
    ("captchaai", "captchaai_key", "captchaaiKey"),
    ("general", "external_webhook_password", "externalWebhookPassword"),
];

/// Sections that are about Bazarr itself, or about the programs it is connected to.
const OWN_SECTIONS: &[&str] =
    &["auth", "cors", "log", "backup", "analytics", "postgresql", "sonarr", "radarr"];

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
    "enabled_integrations",
    "external_webhook_password",
    "use_plex",
    "use_jellyfin",
    "allowed_hosts",
    "trusted_proxy",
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

/// One setting of Bazarr's that is to be put into Mediarr's.
struct Change {
    /// The name it has in Bazarr, as the report gives it.
    name: String,
    /// Where it goes in Mediarr's subtitle settings.
    target: String,
    value: Value,
    /// What Bazarr said, by which a later run tells whether it was changed there.
    said: Value,
    shown: Option<String>,
}

fn change(name: impl Into<String>, target: impl Into<String>, value: Value) -> Change {
    let (name, target) = (name.into(), target.into());
    let shown = v::shown(&name, &value);
    Change { name, target, said: value.clone(), value, shown }
}

/// What Bazarr's settings are remembered under, by where they go here.
const SETTINGS: &str = "subtitleSettings";

/// Reports a setting of Bazarr's that has no place here, once for each value it has.
fn not_here(ctx: &mut Ctx, src: &SourceData, name: String, said: &Value, shown: Option<String>, why: &str) {
    if !ctx.said(src, SETTINGS, &format!("elsewhere:{name}"), said) {
        ctx.tally.unmapped(&src.key, "subtitle settings", name, shown, why);
    }
}

fn on(doc: &Value, section: &str, key: &str) -> bool {
    truthy(v::at(doc, &[section, key]))
}

/// A setting's value as Mediarr writes it.
fn translated(doc: &Value, section: &str, key: &str, raw: &Value) -> Value {
    let text = raw.as_str().unwrap_or_default();
    match (section, key) {
        ("general", "anti_captcha_provider") => match text {
            "anti-captcha" => json!("antiCaptcha"),
            "death-by-captcha" => json!("deathByCaptcha"),
            "captchaai" => json!("captchaAi"),
            _ => raw.clone(),
        },
        // Whisper's other switches in Bazarr count only while the first is on.
        ("general", "use_whisper_fallback_series" | "use_whisper_fallback_on_import") => {
            json!(on(doc, "general", "use_whisper_fallback") && truthy(Some(raw)))
        }
        // What the ffsubsync Bazarr carries does, Mediarr's own aligner does; another program
        // has to be told of.
        ("subsync", "engine") => {
            let reachable = ["lapse_url", "lapse_path"]
                .iter()
                .any(|k| v::at(doc, &["subsync", k]).and_then(Value::as_str).is_some_and(|p| !p.is_empty()));
            match text {
                "ffsubsync" => json!("builtin"),
                "lapse" if !reachable => json!("builtin"),
                _ => raw.clone(),
            }
        }
        ("translator", "translator_type") => json!(camel(text)),
        ("anidb", "api_client_ver") => match raw {
            Value::Number(n) => json!(n.to_string()),
            _ => raw.clone(),
        },
        _ => loose(raw),
    }
}

/// What of Bazarr's sections goes into Mediarr's subtitle settings. What has no place there is
/// reported.
fn changes(ctx: &mut Ctx, src: &SourceData, doc: &Value, current: &SubtitleSettings) -> Vec<Change> {
    let providers: Vec<String> = ctx
        .core
        .service::<Subtitles>()
        .map(|s| s.providers().into_iter().map(|p| p.key).collect())
        .unwrap_or_default();
    let mut out = Vec::new();
    let empty = Map::new();
    for (section, content) in doc.as_object().unwrap_or(&empty) {
        let Some(content) = content.as_object() else { continue };
        let section = section.as_str();
        for (key, raw) in content {
            if raw.is_null() {
                continue;
            }
            let target = if section == "general" {
                if NOT_HERE.contains(&key.as_str()) {
                    continue;
                }
                Some(
                    RENAMED
                        .iter()
                        .find(|(from, _)| from == key)
                        .map(|(_, to)| (*to).to_string())
                        .unwrap_or_else(|| camel(key)),
                )
            } else {
                SECTIONS
                    .iter()
                    .find(|(s, k, _)| *s == section && k == key)
                    .map(|(_, _, to)| (*to).to_string())
            };
            let name = if section == "general" { key.clone() } else { format!("{section}.{key}") };
            if let Some(target) = target {
                let value = translated(doc, section, key, raw);
                // Bazarr's name for no captcha service is nothing at all.
                if target == "captcha" && value.as_str().is_some_and(|v| v.is_empty() || v == "None") {
                    continue;
                }
                if (section, key.as_str(), raw.as_str(), value.as_str())
                    == ("subsync", "engine", Some("lapse"), Some("builtin"))
                {
                    not_here(
                        ctx,
                        src,
                        name.clone(),
                        raw,
                        Some("lapse".into()),
                        "Bazarr's own copy of lapse cannot be used from here, so Mediarr's aligner is; \
                         give the path or address of a lapse in the subtitle settings",
                    );
                }
                out.push(change(name, target, value));
            } else if matches!(section, "subsync" | "translator" | "anidb")
                && !SECRETS.iter().any(|(s, k, _)| *s == section && k == key)
                && !(section == "subsync" && key == "checker")
            {
                not_here(ctx, src, name, raw, v::shown(key, raw), "Mediarr has no such subtitle setting");
            }
        }
        let used = |switch: &str| on(doc, "general", switch);
        let why = match section {
            "plex" if used("use_plex") => Some("Mediarr's media servers are set up in its own settings"),
            "jellyfin" if used("use_jellyfin") => {
                Some("Mediarr's media servers are set up in its own settings")
            }
            "proxy"
                if content
                    .get("type")
                    .and_then(Value::as_str)
                    .is_some_and(|t| !t.is_empty() && t != "None") =>
            {
                Some("set the proxy in Mediarr's general settings")
            }
            "notifications"
                if content
                    .get("providers")
                    .and_then(Value::as_array)
                    .is_some_and(|list| list.iter().any(|p| v::flag(p, "enabled"))) =>
            {
                Some("Bazarr's notifications are not imported; add them in Mediarr's notification settings")
            }
            "general" | "subsync" | "translator" | "anidb" | "plex" | "jellyfin" | "proxy"
            | "notifications" | "anticaptcha" | "deathbycaptcha" | "captchaai" | "series_scores"
            | "movie_scores" => None,
            _ if OWN_SECTIONS.contains(&section)
                || providers.iter().any(|p| p.eq_ignore_ascii_case(section)) =>
            {
                None
            }
            // A section nothing was ever entered in says nothing.
            _ => content
                .values()
                .any(|v| v.as_str().is_some_and(|s| !s.is_empty()) || v.as_bool() == Some(true))
                .then_some("Mediarr has nothing that these settings are for"),
        };
        if let Some(why) = why {
            not_here(ctx, src, format!("section {section}"), &json!(why), None, why);
        }
    }

    // Whose subtitles are never synced.
    for (key, target) in [
        ("blacklisted_providers", "sync.blacklistedProviders"),
        ("blacklisted_languages", "sync.blacklistedLanguages"),
    ] {
        if let Some(list) = v::at(doc, &["subsync", "checker", key]).filter(|l| l.is_array()) {
            out.push(change(format!("subsync.checker.{key}"), target, list.clone()));
        }
    }
    if let Some(integrations) = v::at(doc, &["general", "enabled_integrations"]).and_then(Value::as_array) {
        let anidb = integrations.iter().any(|i| i.as_str() == Some("anidb"));
        out.push(change("enabled_integrations", "anidb.enabled", json!(anidb)));
    }

    // What Bazarr leaves out of its searches it says for series and for movies apart.
    let sides: Vec<&str> = [("sonarr", "use_sonarr"), ("radarr", "use_radarr")]
        .into_iter()
        .filter(|(side, switch)| {
            v::get(doc, side).is_some() && v::at(doc, &["general", switch]).is_none_or(|v| truthy(Some(v)))
        })
        .map(|(side, _)| side)
        .collect();
    let mut tags: Vec<Value> = Vec::new();
    for side in &sides {
        for tag in v::at(doc, &[side, "excluded_tags"]).and_then(Value::as_array).into_iter().flatten() {
            if !tags.contains(tag) {
                tags.push(tag.clone());
            }
        }
    }
    if !sides.is_empty() {
        out.push(change("excluded_tags", "excludedTags", Value::Array(tags)));
        let monitored = sides.iter().filter(|side| on(doc, side, "only_monitored")).count();
        out.push(change("only_monitored", "onlyMonitored", json!(monitored == sides.len())));
        if monitored > 0 && monitored < sides.len() {
            not_here(
                ctx,
                src,
                "only_monitored".into(),
                &json!(monitored),
                None,
                "Bazarr had it on for series or for movies only; Mediarr has one switch, which was left off",
            );
        }
    }
    if let Some(types) = v::at(doc, &["sonarr", "excluded_series_types"]).filter(|t| t.is_array()) {
        out.push(change("sonarr.excluded_series_types", "excludedSeriesTypes", types.clone()));
    }
    if let Some(specials) = v::at(doc, &["sonarr", "exclude_season_zero"]) {
        out.push(change("sonarr.exclude_season_zero", "excludeSpecials", loose(specials)));
    }

    // Points a person gave in Bazarr's file for single matches.
    for (section, table, had) in [
        ("series_scores", "episode", &current.scores.episode),
        ("movie_scores", "movie", &current.scores.movie),
    ] {
        let Some(given) = v::get(doc, section).and_then(Value::as_object).filter(|g| !g.is_empty()) else {
            continue;
        };
        let mut points = had.clone();
        for (key, value) in given {
            if let Some(n) = v::as_i64(value).and_then(|n| i32::try_from(n).ok()) {
                points.insert(key.clone(), n);
            }
        }
        // The hash is worth one less than all the others together.
        if !given.contains_key("hash") {
            let rest: i32 = points.iter().filter(|(k, _)| *k != "hash").map(|(_, v)| *v).sum();
            points.insert("hash".into(), rest - 1);
        }
        // What is compared is what Bazarr gave, not the points here it was put among.
        let points = change(section, format!("scores.{table}"), json!(points));
        out.push(Change { said: json!(given), ..points });
    }
    out
}

/// Takes over the keys and passwords Bazarr gives out with its settings.
async fn secrets(ctx: &mut Ctx, src: &SourceData, service: &Subtitles, doc: &Value) -> Result<bool> {
    let mut given = Map::new();
    let mut taken = Vec::new();
    for (section, key, field) in SECRETS {
        let Some(value) = v::at(doc, &[section, key]) else { continue };
        let filled = match value {
            Value::String(s) => !s.trim().is_empty(),
            Value::Array(a) => a.iter().any(|k| k.as_str().is_some_and(|k| !k.is_empty())),
            _ => false,
        };
        if !filled {
            continue;
        }
        let (place, print) = (format!("secret:{field}"), print::of(value));
        if ctx.same(src, SETTINGS, &place, &print).is_some() {
            continue;
        }
        if v::is_masked(value) {
            ctx.said(src, SETTINGS, &place, value);
            ctx.tally.masked(&src.key, "subtitle settings", format!("{section}.{key}"));
            continue;
        }
        taken.push((place, format!("{section}.{key}"), print));
        given.insert((*field).to_string(), value.clone());
    }
    if given.is_empty() {
        return Ok(false);
    }
    if !ctx.dry_run {
        let change = serde_json::from_value(Value::Object(given)).map_err(ext)?;
        if let Err(e) = service.save_secrets(change).await {
            ctx.tally.failed(&src.key, "subtitleSettings", "keys and passwords", e.to_string());
            return Ok(true);
        }
    }
    for (place, name, print) in taken {
        ctx.remember_set(src, SETTINGS, &place, &name, &print).await?;
    }
    Ok(true)
}

pub async fn settings(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(doc) = src.object("subtitleSettings") else { return Ok(()) };
    ctx.tally.found(&src.key, "subtitleSettings", 1);
    let service = subtitles(ctx)?;
    let current = service.settings();
    let mut out = serde_json::to_value(&current).map_err(ext)?;
    let general = v::get(doc, "general").cloned().unwrap_or(Value::Null);
    // What Bazarr still says as it did stays as it is here.
    let mut wanted = changes(ctx, src, doc, &current);
    wanted.retain(|c| ctx.same(src, SETTINGS, &c.target, &print::of(&c.said)).is_none());
    let mut taken: Vec<(String, String, String)> =
        wanted.iter().map(|c| (c.target.clone(), c.name.clone(), print::of(&c.said))).collect();
    let refused = one_by_one(&mut out, wanted, |candidate, change| {
        if !set_path(candidate, &change.target, change.value.clone()) {
            return Err("Mediarr has no such subtitle setting".into());
        }
        serde_json::from_value::<SubtitleSettings>(candidate.clone())
            .map_err(|_| "Mediarr's setting does not take this value".to_string())?
            .validate()
    });
    for (change, why) in refused {
        taken.retain(|(target, _, _)| *target != change.target);
        ctx.tally.unmapped(&src.key, "subtitle settings", change.name, change.shown, why);
    }
    let any_secret = secrets(ctx, src, &service, doc).await?;
    let mut settings: SubtitleSettings = serde_json::from_value(out).map_err(ext)?;
    // The default profiles, by the ids the profiles get in Mediarr.
    for (media_type, enabled, profile) in [
        ("series", "serie_default_enabled", "serie_default_profile"),
        ("movie", "movie_default_enabled", "movie_default_profile"),
    ] {
        let on = v::get(&general, enabled).map(loose).and_then(|v| v.as_bool()).unwrap_or(false);
        let source = v::get(&general, profile).and_then(v::as_i64);
        let (place, print) = (format!("defaultProfile:{media_type}"), print::of(&json!([on, source])));
        if ctx.same(src, SETTINGS, &place, &print).is_some() {
            continue;
        }
        taken.push((place, profile.to_string(), print));
        let target =
            source.and_then(|p| ctx.mapped(src, "subtitleProfile", &p.to_string())).filter(|p| *p > 0);
        if on && source.is_some() && target.is_none() && !ctx.dry_run {
            ctx.tally.unmapped(
                &src.key,
                "subtitle settings",
                profile,
                source.map(|s| s.to_string()),
                "the profile is not in Mediarr",
            );
        }
        let entry = settings.default_profiles.entry(media_type.to_string()).or_default();
        entry.enabled = on && (target.is_some() || ctx.dry_run);
        entry.profile_id = target;
    }
    if taken.is_empty() && !any_secret {
        ctx.tally.unchanged(&src.key, "subtitleSettings");
        return Ok(());
    }
    if !ctx.dry_run
        && !taken.is_empty()
        && let Err(e) = service.save_settings(settings).await
    {
        ctx.tally.failed(&src.key, "subtitleSettings", "settings", e.to_string());
        return Ok(());
    }
    ctx.tally.merged(&src.key, "subtitleSettings");
    for (target, name, print) in taken {
        ctx.remember_set(src, SETTINGS, &target, &name, &print).await?;
    }
    Ok(())
}

/// Yes, as Bazarr writes it: a boolean, its text, or a number in a database column.
fn truthy(value: Option<&Value>) -> bool {
    match value.map(loose) {
        Some(Value::Bool(b)) => b,
        Some(Value::Number(n)) => n.as_f64().is_some_and(|n| n != 0.0),
        _ => false,
    }
}

/// The id a language profile has at Bazarr.
fn profile_id(record: &Value) -> Option<String> {
    v::i(record, "profileId").or_else(|| v::i(record, "id")).map(|i| i.to_string())
}

/// The fingerprint of a language profile.
fn profile_print(record: &Value) -> String {
    let named = ["name", "items", "cutoff", "originalFormat", "mustContain", "mustNotContain", "tag"];
    print::of(&print::picked(record, &named))
}

/// Notes what the language profiles of an install say, for the installs that have the same ones.
pub fn note_profiles(ctx: &mut Ctx, src: &SourceData) {
    for record in src.list("subtitleProfile") {
        if let Some(id) = profile_id(record) {
            ctx.say(src, "subtitleProfile", &id, profile_print(record));
        }
    }
}

pub async fn profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("subtitleProfile");
    ctx.tally.found(&src.key, "subtitleProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = subtitles(ctx)?;
    let mut existing = match ctx.planned("subtitleProfile") {
        Some(here) => here,
        None => service.profiles().await.map_err(ext)?,
    };
    for record in records {
        let Some(id) = profile_id(record) else { continue };
        let name = v::name_of(record);
        let print = profile_print(record);
        let here: Vec<(i64, &str)> = existing.iter().map(|p| (p.id, p.name.as_str())).collect();
        if ctx.since_named(src, "subtitleProfile", &id, &name, &print, &here) != Since::Take {
            continue;
        }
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
        let mut input = SubtitleProfileInput {
            name: name.clone(),
            profile_type: Default::default(),
            items,
            groups: Vec::new(),
            cutoff,
            original_format: truthy(v::get(record, "originalFormat")),
            must_contain: words("mustContain"),
            must_not_contain: words("mustNotContain"),
            // As it is stored, for telling whether another install has the same.
            tag: v::s(record, "tag").map(|t| t.trim().to_lowercase()).filter(|t| !t.is_empty()),
        };
        input.must_contain.retain(|word| !word.trim().is_empty());
        input.must_not_contain.retain(|word| !word.trim().is_empty());
        if let Err(e) = input.check() {
            ctx.tally.failed(&src.key, "subtitleProfile", &name, e);
            continue;
        }
        let Place { target, name: wanted, settled, shared } = place(
            ctx,
            src,
            ("subtitleProfile", &id),
            &name,
            &existing,
            |p| (p.id, p.name.as_str()),
            |p| {
                p.profile_type == input.profile_type
                    && p.items == input.items
                    && p.cutoff == input.cutoff
                    && p.original_format == input.original_format
                    && p.must_contain == input.must_contain
                    && p.must_not_contain == input.must_not_contain
                    && p.tag == input.tag
            },
        );
        if let Some(shared) = shared {
            leave_shared(ctx, src, "subtitleProfile", &name, shared, "titles");
            continue;
        }
        if let Some(kept) = target.filter(|_| settled) {
            ctx.tally.merged(&src.key, "subtitleProfile");
            ctx.remember_as(src, "subtitleProfile", &id, kept, &name, &print).await?;
            continue;
        }
        input.name = wanted;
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
            ctx.remember_as(src, "subtitleProfile", &id, stand_in, &name, &print).await?;
            existing.retain(|p| p.id != stand_in);
            existing.push(SubtitleProfile {
                id: stand_in,
                name: input.name,
                profile_type: input.profile_type,
                items: input.items,
                groups: input.groups,
                cutoff: input.cutoff,
                original_format: input.original_format,
                must_contain: input.must_contain,
                must_not_contain: input.must_not_contain,
                tag: input.tag,
                titles: 0,
            });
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
                ctx.remember_as(src, "subtitleProfile", &id, profile.id, &name, &print).await?;
                existing.retain(|p| p.id != profile.id);
                existing.push(profile);
            }
            Err(e) => ctx.tally.failed(&src.key, "subtitleProfile", &name, e.to_string()),
        }
    }
    ctx.plan("subtitleProfile", existing);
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
        // Its place among the others is no change of its own.
        let named: Vec<&str> = provider.fields.iter().map(|f| f.key.as_str()).collect();
        let on = enabled.contains(&provider.key);
        let print = print::of(&json!([on, print::picked(&section, &named)]));
        if ctx.since(src, "subtitleProvider", key, &provider.name, &print, |_| true) != Since::Take {
            continue;
        }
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
            ctx.remember_set(src, "subtitleProvider", key, &provider.name, &print).await?;
            continue;
        }
        match service.save_provider(&provider.key, input.clone()).await {
            Ok(_) => {
                tallied(ctx);
                ctx.remember_set(src, "subtitleProvider", key, &provider.name, &print).await?;
            }
            Err(e) if on => {
                // Saved switched off, so that its settings are kept for when the rest is filled in.
                let mut off = input;
                off.enabled = false;
                match service.save_provider(&provider.key, off).await {
                    Ok(_) => {
                        let why = format!("saved switched off: {e}");
                        ctx.tally.skipped(&src.key, "subtitleProvider", &provider.name, why);
                        ctx.remember_set(src, "subtitleProvider", key, &provider.name, &print).await?;
                    }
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

/// What Bazarr's history counts a score out of when a line does not say.
const BAZARR_SCORES: (f64, f64) = (360.0, 120.0);

/// A line's score in percent: the API gives it so, the database as points out of a number.
fn percent_of(record: &Value, movie: bool) -> Option<f64> {
    let score = v::s(record, "score")?;
    match score.strip_suffix('%') {
        Some(percent) => percent.trim().parse().ok(),
        None => {
            let out_of = v::f(record, "score_out_of").filter(|o| *o > 0.0).unwrap_or(if movie {
                BAZARR_SCORES.1
            } else {
                BAZARR_SCORES.0
            });
            Some(score.trim().parse::<f64>().ok()? * 100.0 / out_of)
        }
    }
}

/// When a line happened. The database has the moment; the API says it as `%x %X` of Python's
/// plain locale, beside words such as "2 days ago".
fn when(record: &Value) -> Option<DateTime<Utc>> {
    v::date(record, "timestamp").or_else(|| {
        let written = v::s(record, "parsed_timestamp")?;
        v::parse_date(&written).or_else(|| {
            NaiveDateTime::parse_from_str(&written, "%m/%d/%y %H:%M:%S").ok().map(|t| t.and_utc())
        })
    })
}

/// A line's language as `en`, `en:hi` or `en:forced`.
fn language_key(record: &Value) -> Option<String> {
    match v::get(record, "language")? {
        language @ Value::Object(_) => {
            let code = v::s(language, "code2")?;
            Some(if v::flag(language, "forced") {
                format!("{code}:forced")
            } else if v::flag(language, "hi") {
                format!("{code}:hi")
            } else {
                code
            })
        }
        Value::String(s) if !s.is_empty() && s != "None" => Some(s.clone()),
        _ => None,
    }
}

/// What tells a line from the others. The API gives a line no number of its own.
fn line_id(record: &Value) -> String {
    if let Some(id) = v::source_id(record) {
        return id;
    }
    let of = v::i(record, "radarrId").or_else(|| v::i(record, "sonarrEpisodeId")).unwrap_or_default();
    format!(
        "{of}@{}:{}:{}",
        v::text(record, "parsed_timestamp"),
        v::text(record, "action"),
        language_key(record).unwrap_or_default()
    )
}

/// A list of words, as JSON, as Python writes one, or separated by commas.
fn word_list(value: Option<&Value>) -> Value {
    match value {
        Some(Value::Array(a)) => Value::Array(a.clone()),
        Some(Value::String(s)) => json!(
            s.trim_matches(['[', ']', '{', '}'])
                .split(',')
                .map(|w| w.trim().trim_matches(['\'', '"']))
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
        ),
        _ => json!([]),
    }
}

fn path_key(path: &str) -> String {
    path.trim().trim_end_matches(['/', '\\']).to_string()
}

/// The titles there are by media type and id elsewhere (`("movie", "tmdb", "348")`), with those a
/// dry run would have added. What the installs of the run say of their titles counts too: Bazarr
/// gives the IMDb id of a film alone, which a title may not have here.
async fn titles_by_id(
    ctx: &Ctx,
    all: &[&SourceData],
) -> Result<HashMap<(&'static str, String, String), i64>> {
    let mut out = HashMap::new();
    for (media_type, own, app) in
        [("movie", "tmdb", SourceApp::Radarr), ("series", "tvdb", SourceApp::Sonarr)]
    {
        if ctx.core.library().registry().get(media_type).is_none() {
            continue;
        }
        for title in ctx.core.library().all_titles(media_type).await? {
            for (scheme, id) in &title.links {
                out.insert((media_type, scheme.clone(), id.clone()), title.id);
            }
        }
        for ((of, id), title) in &ctx.planned_titles {
            if of == media_type {
                out.insert((media_type, own.to_string(), id.clone()), title.id);
            }
        }
        for record in all.iter().filter(|s| s.app == Some(app)).flat_map(|s| s.list("title")) {
            let (Some(id), Some(imdb)) = (v::s(record, &format!("{own}Id")), v::s(record, "imdbId")) else {
                continue;
            };
            if let Some(title) = out.get(&(media_type, own.to_string(), id)).copied() {
                out.entry((media_type, "imdb".to_string(), imdb)).or_insert(title);
            }
        }
    }
    Ok(out)
}

/// Gives each film and series the profile it has in Bazarr, or none when it has none there: the
/// default is only for titles that are added later.
pub async fn title_profiles(ctx: &mut Ctx, src: &SourceData, all: &[&SourceData]) -> Result<()> {
    // Versions of Bazarr from before there were profiles have no such column.
    let records: Vec<&Value> =
        src.list("subtitleTitle").iter().filter(|r| v::get(r, "profileId").is_some()).collect();
    ctx.tally.found(&src.key, "subtitleTitle", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = subtitles(ctx)?;
    let titles = titles_by_id(ctx, all).await?;
    let here = service.chosen_profiles().await.map_err(ext)?;
    let mut new: BTreeMap<i64, Option<i64>> = BTreeMap::new();
    let mut chosen: Vec<(String, i64, String, String)> = Vec::new();
    for record in records {
        let name = v::name_of(record);
        let (media_type, schemes) = match v::text(record, "_of").as_str() {
            "movie" => ("movie", ["tmdb", "imdb"]),
            _ => ("series", ["tvdb", "imdb"]),
        };
        let title = schemes.iter().find_map(|scheme| {
            let id = v::s(record, &format!("{scheme}Id"))?;
            titles.get(&(media_type, (*scheme).to_string(), id)).copied()
        });
        let wanted = v::i(record, "profileId").filter(|p| *p > 0);
        let known_as = schemes
            .iter()
            .find_map(|scheme| {
                Some(format!("{media_type}:{scheme}:{}", v::s(record, &format!("{scheme}Id"))?))
            })
            .unwrap_or_default();
        let print = print::of(&json!([wanted]));
        let settled = ctx.same(src, "subtitleTitle", &known_as, &print);
        let Some(title) = title else {
            // Its title was removed here.
            if settled.is_some() {
                ctx.tally.left_with_theirs(&src.key, "subtitleTitle", 1, 0);
                continue;
            }
            ctx.tally.skipped(
                &src.key,
                "subtitleTitle",
                &name,
                "it is not in the library, or no id tells which title it is; import its Radarr or Sonarr in the same run",
            );
            continue;
        };
        if settled == Some(title) {
            ctx.tally.unchanged(&src.key, "subtitleTitle");
            continue;
        }
        let profile = wanted.and_then(|p| ctx.mapped(src, "subtitleProfile", &p.to_string()));
        if wanted.is_some() && profile.is_none() {
            ctx.tally.skipped(&src.key, "subtitleTitle", &name, "its profile is not in Mediarr");
            continue;
        }
        // The film may have come from a Bazarr for another Radarr in this run too.
        let Some(own) = here.get(&title).or_else(|| new.get(&title)) else {
            new.insert(title, profile);
            ctx.tally.imported(&src.key, "subtitleTitle");
            chosen.push((known_as, title, name, print));
            continue;
        };
        ctx.tally.merged(&src.key, "subtitleTitle");
        if *own != profile && (ctx.overwrite || ctx.changed(src, "subtitleTitle", &known_as, &print)) {
            new.insert(title, profile);
            chosen.push((known_as, title, name, print));
            continue;
        }
        ctx.remember_quietly(src, "subtitleTitle", &known_as, title, &print).await?;
        if *own != profile {
            ctx.tally.unmapped(
                &src.key,
                format!("subtitles of {name}"),
                "profileId",
                Some(wanted.map_or("none".into(), |p| profile_name(src, p))),
                "it has another profile here, which was kept",
            );
        }
    }
    if !ctx.dry_run && !new.is_empty() {
        service.choose_profiles(&new).await.map_err(ext)?;
    }
    for (known_as, title, name, print) in chosen {
        ctx.remember_as(src, "subtitleTitle", &known_as, title, &name, &print).await?;
    }
    Ok(())
}

/// The name Bazarr has for a language profile.
fn profile_name(src: &SourceData, id: i64) -> String {
    let profile = src
        .list("subtitleProfile")
        .iter()
        .find(|p| v::i(p, "profileId").or_else(|| v::i(p, "id")) == Some(id));
    profile.map_or_else(|| format!("#{id}"), v::name_of)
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
    let here: HashSet<i64> = history_row::Entity::find()
        .select_only()
        .column(history_row::Column::Id)
        .into_tuple::<i64>()
        .all(ctx.core.db().conn())
        .await?
        .into_iter()
        .collect();
    let tables = ctx.core.service::<Subtitles>().map(|s| s.settings().scores).unwrap_or_default();
    let mut batch: Vec<(MapKey, history_row::ActiveModel)> = Vec::new();
    let mut written: Vec<i64> = Vec::new();
    for record in records {
        let of = v::text(record, "_of");
        let movie = of == "movie";
        let id = format!("{of}:{}", line_id(record));
        let video = v::s(record, "video_path").or_else(|| v::s(record, "path")).unwrap_or_default();
        let label = v::s(record, "seriesTitle")
            .or_else(|| v::s(record, "title"))
            .unwrap_or_else(|| video.rsplit(['/', '\\']).next().unwrap_or("").to_string());
        // What happened once does not change.
        if let Some(target) = ctx.mapped(src, "subtitleHistory", &id) {
            if here.contains(&target) {
                ctx.tally.unchanged(&src.key, "subtitleHistory");
            } else {
                ctx.tally.left_removed(&src.key, "subtitleHistory", &label);
            }
            continue;
        }
        let Some((file_id, title_id)) = by_path.get(&path_key(&video)).copied() else {
            if ctx.removed_titles.values().any(|folder| inside(folder, &video)) {
                ctx.tally.left_with_theirs(&src.key, "subtitleHistory", 1, 0);
                continue;
            }
            ctx.tally.skipped(
                &src.key,
                "subtitleHistory",
                if video.is_empty() { &label } else { &video },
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
            .unwrap_or_else(|| if movie { "movie".into() } else { "series".into() });
        // In the points Mediarr counts, so that what is found later compares with it.
        let out_of = tables.max_score(movie);
        let score =
            percent_of(record, movie).map(|percent| (percent * f64::from(out_of) / 100.0).round() as i32);
        let row = history_row::ActiveModel {
            action: Set(action_of(v::get(record, "action")).to_string()),
            media_file_id: Set(Some(file_id)),
            title_id: Set(title_id),
            media_type: Set(media_type),
            kind: Set(if movie { "movie".into() } else { "episode".into() }),
            language: Set(language_key(record)),
            provider: Set(v::s(record, "provider").filter(|p| !p.is_empty())),
            subtitle_id: Set(v::s(record, "subs_id")
                .or_else(|| v::s(record, "subsId"))
                .filter(|s| !s.is_empty())),
            score: Set(score),
            score_out_of: Set(score.map(|_| out_of)),
            description: Set(v::text(record, "description")),
            subtitles_path: Set(v::s(record, "subtitles_path").filter(|s| !s.is_empty())),
            video_path: Set(Some(video.clone())),
            matched: Set(word_list(v::get(record, "matches").or_else(|| v::get(record, "matched")))),
            not_matched: Set(word_list(
                v::get(record, "dont_matches").or_else(|| v::get(record, "not_matched")),
            )),
            upgraded_from: Set(None),
            label: Set(label),
            // A line whose moment cannot be read counts as old, not as of now: what is recent
            // is searched for something better.
            created_at: Set(when(record).unwrap_or_default()),
            ..Default::default()
        };
        batch.push((Ctx::key(src, "subtitleHistory", &id), row));
        if batch.len() >= 500 {
            written.extend(write(ctx, std::mem::take(&mut batch)).await?);
        }
    }
    if !batch.is_empty() {
        written.extend(write(ctx, batch).await?);
    }
    // Only a subtitle that is known as the one of its history is replaced by a better one.
    if !written.is_empty()
        && let Err(e) = subtitles(ctx)?.adopt_history(&written).await
    {
        ctx.tally.failed(
            &src.key,
            "subtitleHistory",
            "the subtitle files of the history",
            format!("not all were taken over as downloaded, and those are not replaced by better ones: {e}"),
        );
    }
    Ok(())
}

/// Stores history records, and returns their ids.
async fn write(ctx: &mut Ctx, batch: Vec<(MapKey, history_row::ActiveModel)>) -> Result<Vec<i64>> {
    let rows = &batch;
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
    let ids = written.iter().map(|(_, id)| *id).collect();
    for (key, id) in written {
        ctx.note_key(key, id, None);
    }
    Ok(ids)
}
