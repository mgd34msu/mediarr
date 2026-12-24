//! Quality definitions, custom formats with their scores, quality profiles, delay profiles and
//! release profiles.
//!
//! A profile or format of a source is matched first with what it became in an earlier run,
//! then by name. A name that Mediarr already has is merged into when Mediarr's record is its
//! own (one of its defaults) or came from another install with the same content; when it came
//! from another install with other content, the source's record is imported beside it under
//! its name with the install's key added, so that each version keeps the profile it had.
//! Release profiles are kept apart the same way. Of the delay profiles a title has one, so
//! where two installs differ that of the first stays and the difference is reported.

use std::collections::{BTreeSet, HashSet};
use std::sync::Arc;

use mediarr_core::{Error, Result};
use mediarr_indexers::model::Protocol;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::import::import_json_for;
use mediarr_releases::custom_formats::{CustomFormat, validate};
use mediarr_releases::language::Language;
use mediarr_releases::profiles::{
    DelayProfile, FormatScore, PreferredTerm, ProfileItem, QualityProfile, ReleaseProfile,
};
use mediarr_releases::quality;
use mediarr_releases::service::{
    CustomFormatInput, DelayProfileInput, FormatScoreInput, QualityDefinitionInput, QualityProfileInput,
    ReleaseProfileInput, Releases, check_release_profile,
};
use serde_json::{Value, json};

use super::basics::{real, tags_for};
use super::{counterpart, name_for, rank};
use crate::ctx::{Ctx, Since, Turn};
use crate::print;
use crate::source::SourceData;
use crate::value as v;

fn releases(ctx: &Ctx) -> Result<Arc<Releases>> {
    ctx.core
        .service::<Releases>()
        .ok_or_else(|| Error::Internal("the release pipeline is not running".into()))
}

fn media_type(src: &SourceData) -> Option<&'static str> {
    src.app.and_then(|a| a.media_type())
}

/// The id of a quality, from `{ quality: { id } }`, `{ quality: 7 }` or `{ id }`.
pub fn quality_id(record: &Value) -> Option<i32> {
    let q = v::get(record, "quality")?;
    let id = match q {
        Value::Object(_) => v::i(q, "id")
            .or_else(|| v::at(q, &["quality", "id"]).and_then(v::as_i64))
            .or_else(|| v::i(q, "quality")),
        other => v::as_i64(other),
    }?;
    i32::try_from(id).ok()
}

/// The sizes of a quality as the report shows them.
fn sizes(definition: &QualityDefinitionInput) -> String {
    let limit = |size: Option<f64>| size.map_or_else(|| "no limit".to_string(), |size| size.to_string());
    let mut out = format!("{} to {}", definition.min_size.unwrap_or(0.0), limit(definition.max_size));
    if let Some(preferred) = definition.preferred_size {
        out.push_str(&format!(", preferred {preferred}"));
    }
    out
}

pub async fn definitions(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(media_type) = media_type(src) else { return Ok(()) };
    let records = src.list("qualityDefinition");
    ctx.tally.found(&src.key, "qualityDefinition", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let releases = releases(ctx)?;
    let mark = format!("qualityDefinition:{media_type}");
    let mut current = match ctx.planned(&mark) {
        Some(definitions) => definitions,
        None => releases.definitions(media_type).await?,
    };
    let first = ctx.marks.insert(mark.clone());
    let others = ctx.set_by_others(src, "qualityDefinition");
    let mut changes = Vec::new();
    let mut set = Vec::new();
    for record in records {
        let Some(quality) = quality_id(record) else {
            ctx.tally.skipped(&src.key, "qualityDefinition", v::name_of(record), "it names no quality");
            continue;
        };
        let Some(here) = current.iter().find(|d| d.quality == quality) else {
            ctx.tally.skipped(
                &src.key,
                "qualityDefinition",
                v::name_of(record),
                format!("Mediarr has no quality {quality} for this media type"),
            );
            continue;
        };
        let input = QualityDefinitionInput {
            quality,
            title: v::s(record, "title").unwrap_or_else(|| here.title.clone()),
            min_size: v::f(record, "minSize"),
            max_size: v::f(record, "maxSize"),
            preferred_size: v::f(record, "preferredSize"),
        };
        let key = format!("{media_type}:{quality}");
        let print = print::of(&print::picked(record, &["title", "minSize", "maxSize", "preferredSize"]));
        let turn = ctx.turn(src, "qualityDefinition", &key, &print, first, &others);
        if turn == Turn::Unchanged {
            ctx.tally.unchanged(&src.key, "qualityDefinition");
            continue;
        }
        let same = here.title == input.title
            && here.min_size == input.min_size
            && here.max_size == input.max_size
            && here.preferred_size == input.preferred_size;
        if turn == Turn::Others {
            ctx.remember_left(src, "qualityDefinition", &key, &print).await?;
            if same {
                ctx.tally.merged(&src.key, "qualityDefinition");
                continue;
            }
            ctx.tally.skipped(
                &src.key,
                "qualityDefinition",
                &input.title,
                "another install of the same media type was imported first; its sizes were kept",
            );
            ctx.tally.unmapped(
                &src.key,
                "quality definitions",
                input.title.clone(),
                Some(sizes(&input)),
                "the quality sizes are kept once per media type; those of the install imported first were kept",
            );
            continue;
        }
        ctx.tally.merged(&src.key, "qualityDefinition");
        set.push((key, input.title.clone(), print));
        changes.push(input);
    }
    if ctx.dry_run {
        for change in &changes {
            if let Some(here) = current.iter_mut().find(|d| d.quality == change.quality) {
                here.title.clone_from(&change.title);
                here.min_size = change.min_size;
                here.max_size = change.max_size;
                here.preferred_size = change.preferred_size;
            }
        }
        ctx.plan(mark, current);
    } else if !changes.is_empty() {
        let count = changes.len();
        if let Err(e) = releases.update_definitions(media_type, changes).await {
            ctx.tally.failed(&src.key, "qualityDefinition", format!("{count} definitions"), e.to_string());
            return Ok(());
        }
    }
    for (key, title, print) in set {
        ctx.remember_set(src, "qualityDefinition", &key, &title, &print).await?;
    }
    Ok(())
}

pub async fn custom_formats(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(media_type) = media_type(src) else { return Ok(()) };
    let records = src.list("customFormat");
    ctx.tally.found(&src.key, "customFormat", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let releases = releases(ctx)?;
    let kind = releases.kind_of(media_type)?;
    let sort = format!("customFormat:{media_type}");
    let mut existing = match ctx.planned(&sort) {
        Some(formats) => formats,
        None => releases.custom_formats(media_type).await?,
    };
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let draft = match import_json_for(record, kind) {
            Ok(mut drafts) if !drafts.is_empty() => drafts.remove(0),
            Ok(_) => {
                ctx.tally.skipped(&src.key, "customFormat", &name, "it has no conditions");
                continue;
            }
            Err(e) => {
                ctx.tally.failed(&src.key, "customFormat", &name, e);
                continue;
            }
        };
        let print =
            print::of(&json!([draft.name, draft.include_custom_format_when_renaming, draft.specifications]));
        let here: Vec<(i64, &str)> = existing.iter().map(|f| (f.id, f.name.as_str())).collect();
        if ctx.since_named(src, "customFormat", &id, &name, &print, &here) != Since::Take {
            continue;
        }
        let mut input = CustomFormatInput {
            name: draft.name,
            include_custom_format_when_renaming: draft.include_custom_format_when_renaming,
            specifications: draft.specifications,
        };
        let target =
            match ctx.mapped(src, "customFormat", &id).filter(|t| existing.iter().any(|f| f.id == *t)) {
                Some(target) => Some(target),
                None => match existing.iter().find(|f| f.name.eq_ignore_ascii_case(&input.name)) {
                    Some(found) => {
                        let same = found.specifications == input.specifications;
                        if same || ctx.owner_other_than(src, "customFormat", found.id).is_none() {
                            Some(found.id)
                        } else {
                            input.name = format!("{} ({})", input.name, src.key);
                            existing.iter().find(|f| f.name.eq_ignore_ascii_case(&input.name)).map(|f| f.id)
                        }
                    }
                    None => None,
                },
            };
        if ctx.dry_run {
            let mut planned = CustomFormat {
                id: 0,
                media_type: media_type.to_string(),
                name: input.name,
                include_custom_format_when_renaming: input.include_custom_format_when_renaming,
                specifications: input.specifications,
            };
            if let Err(why) = validate(&planned, kind) {
                ctx.tally.failed(&src.key, "customFormat", &name, why);
                continue;
            }
            planned.id = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "customFormat");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "customFormat");
                    ctx.placeholder()
                }
            };
            ctx.remember_as(src, "customFormat", &id, planned.id, &name, &print).await?;
            existing.retain(|f| f.id != planned.id);
            existing.push(planned);
            continue;
        }
        let outcome = match target {
            Some(t) => releases.update_custom_format(t, input.clone()).await.map(|f| (f, false)),
            None => releases.create_custom_format(media_type, input.clone()).await.map(|f| (f, true)),
        };
        match outcome {
            Ok((format, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "customFormat");
                    existing.push(format.clone());
                } else {
                    ctx.tally.merged(&src.key, "customFormat");
                }
                ctx.remember_as(src, "customFormat", &id, format.id, &name, &print).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "customFormat", &name, e.to_string()),
        }
    }
    ctx.plan(sort, existing);
    Ok(())
}

/// An install of an older version knows fewer qualities, and a profile has to list every one.
/// Those it does not name are put in as not wanted, below the first that ranks higher.
fn add_missing(kind: ReleaseKind, items: &mut Vec<ProfileItem>) {
    if items.is_empty() {
        return;
    }
    let catalog = quality::catalog(kind);
    for (rank, missing) in catalog.iter().enumerate() {
        if items.iter().any(|i| i.qualities().contains(&missing.id)) {
            continue;
        }
        let higher = &catalog[rank + 1..];
        let at = items
            .iter()
            .position(|i| i.qualities().iter().any(|id| higher.iter().any(|q| q.id == *id)))
            .unwrap_or(items.len());
        items.insert(at, ProfileItem::quality(missing.id, false));
    }
}

/// A profile item of the source in Mediarr's form.
fn profile_item(item: &Value) -> Option<ProfileItem> {
    let allowed = v::flag(item, "allowed");
    let inner = v::arr(item, "items");
    let quality = quality_id(item);
    match quality {
        Some(id) if inner.is_empty() => Some(ProfileItem::quality(id, allowed)),
        _ => {
            let items: Vec<ProfileItem> = inner.iter().filter_map(profile_item).collect();
            if items.is_empty() {
                return None;
            }
            Some(ProfileItem {
                id: v::i32_of(item, "id"),
                name: v::s(item, "name"),
                quality: None,
                items,
                allowed,
            })
        }
    }
}

fn language_of(record: &Value) -> Option<Language> {
    let raw = v::get(record, "language")?;
    let id = match raw {
        Value::Object(_) => v::i(raw, "id"),
        other => v::as_i64(other),
    }?;
    Language::find(i32::try_from(id).ok()?)
}

/// The fingerprint of a quality profile. An install lists every custom format in it, so one
/// that has no score there says nothing.
fn profile_print(record: &Value, items: &[ProfileItem]) -> String {
    let mut scores: Vec<(i64, i32)> = v::arr(record, "formatItems")
        .iter()
        .filter_map(|f| {
            let format = v::i(f, "format").or_else(|| v::at(f, &["format", "id"]).and_then(v::as_i64))?;
            Some((format, v::i32_of(f, "score").filter(|score| *score != 0)?))
        })
        .collect();
    scores.sort_unstable();
    let named =
        ["name", "upgradeAllowed", "cutoff", "minFormatScore", "cutoffFormatScore", "minUpgradeFormatScore"];
    print::of(&json!([print::picked(record, &named), items, scores, language_of(record)]))
}

pub async fn quality_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(media_type) = media_type(src) else { return Ok(()) };
    let records = src.list("qualityProfile");
    ctx.tally.found(&src.key, "qualityProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let releases = releases(ctx)?;
    let kind = releases.kind_of(media_type)?;
    let sort = format!("qualityProfile:{media_type}");
    let mut existing: Vec<QualityProfile> = match ctx.planned(&sort) {
        Some(profiles) => profiles,
        None => releases.quality_profiles(media_type).await?,
    };
    // A stored profile is read with a score for every custom format, so also for those a dry
    // run would have added.
    if let Some(formats) = ctx.planned::<CustomFormat>(&format!("customFormat:{media_type}")) {
        for profile in &mut existing {
            profile.format_items = formats
                .iter()
                .map(|f| FormatScore {
                    format: f.id,
                    name: f.name.clone(),
                    score: profile.format_items.iter().find(|s| s.format == f.id).map_or(0, |s| s.score),
                })
                .collect();
        }
    }
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let mut items: Vec<ProfileItem> = v::arr(record, "items").iter().filter_map(profile_item).collect();
        let print = profile_print(record, &items);
        let here: Vec<(i64, &str)> = existing.iter().map(|p| (p.id, p.name.as_str())).collect();
        if ctx.since_named(src, "qualityProfile", &id, &name, &print, &here) != Since::Take {
            continue;
        }
        add_missing(kind, &mut items);
        let mut dropped_formats = 0;
        let format_items: Vec<FormatScoreInput> = v::arr(record, "formatItems")
            .iter()
            .filter_map(|f| {
                let score = v::i32_of(f, "score").unwrap_or(0);
                let format = v::i(f, "format").or_else(|| v::at(f, &["format", "id"]).and_then(v::as_i64))?;
                match ctx.mapped(src, "customFormat", &format.to_string()) {
                    Some(target) => Some(FormatScoreInput { format: target, score }),
                    None => {
                        if score != 0 {
                            dropped_formats += 1;
                        }
                        None
                    }
                }
            })
            .collect();
        let mut input = QualityProfileInput {
            name: name.clone(),
            upgrade_allowed: v::b(record, "upgradeAllowed").unwrap_or(true),
            cutoff: v::i32_of(record, "cutoff").unwrap_or(0),
            items,
            min_format_score: v::i32_of(record, "minFormatScore").unwrap_or(0),
            cutoff_format_score: v::i32_of(record, "cutoffFormatScore").unwrap_or(0),
            min_upgrade_format_score: v::i32_of(record, "minUpgradeFormatScore").unwrap_or(1),
            format_items,
            language: if kind == ReleaseKind::Movie { language_of(record) } else { None },
        };
        if dropped_formats > 0 {
            ctx.tally.unmapped(
                &src.key,
                format!("quality profile: {name}"),
                "formatItems",
                Some(format!("{dropped_formats} scored formats")),
                "scores of custom formats that are not in Mediarr were left out",
            );
        }
        let candidate = QualityProfile {
            id: 0,
            media_type: media_type.to_string(),
            name: input.name.clone(),
            upgrade_allowed: input.upgrade_allowed,
            cutoff: input.cutoff,
            items: input.items.clone(),
            min_format_score: input.min_format_score,
            cutoff_format_score: input.cutoff_format_score,
            min_upgrade_format_score: input.min_upgrade_format_score,
            format_items: Vec::new(),
            language: input.language,
        };
        if let Err(e) = candidate.validate(kind) {
            ctx.tally.failed(&src.key, "qualityProfile", &name, e);
            continue;
        }
        let same_as = |p: &QualityProfile, input: &QualityProfileInput| {
            p.cutoff == input.cutoff
                && p.items == input.items
                && p.upgrade_allowed == input.upgrade_allowed
                && p.format_items.len() == input.format_items.len()
                && p.format_items
                    .iter()
                    .all(|f| input.format_items.iter().any(|g| g.format == f.format && g.score == f.score))
        };
        let target =
            match ctx.mapped(src, "qualityProfile", &id).filter(|t| existing.iter().any(|p| p.id == *t)) {
                Some(target) => Some(target),
                None => match existing.iter().find(|p| p.name.eq_ignore_ascii_case(&input.name)) {
                    Some(found)
                        if same_as(found, &input)
                            || ctx.owner_other_than(src, "qualityProfile", found.id).is_none() =>
                    {
                        Some(found.id)
                    }
                    Some(_) => {
                        input.name = format!("{} ({})", input.name, src.key);
                        existing.iter().find(|p| p.name.eq_ignore_ascii_case(&input.name)).map(|p| p.id)
                    }
                    None => None,
                },
            };
        if ctx.dry_run {
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "qualityProfile");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "qualityProfile");
                    ctx.placeholder()
                }
            };
            ctx.remember_as(src, "qualityProfile", &id, stand_in, &name, &print).await?;
            let format_items = input
                .format_items
                .iter()
                .map(|f| FormatScore { format: f.format, name: String::new(), score: f.score })
                .collect();
            existing.retain(|p| p.id != stand_in);
            existing.push(QualityProfile { id: stand_in, name: input.name, format_items, ..candidate });
            continue;
        }
        let outcome = match target {
            Some(t) => releases.update_quality_profile(t, input.clone()).await.map(|p| (p, false)),
            None => releases.create_quality_profile(media_type, input.clone()).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((profile, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "qualityProfile");
                    existing.push(profile.clone());
                } else {
                    ctx.tally.merged(&src.key, "qualityProfile");
                }
                ctx.remember_as(src, "qualityProfile", &id, profile.id, &name, &print).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "qualityProfile", &name, e.to_string()),
        }
    }
    ctx.plan(sort, existing);
    Ok(())
}

/// What a delay profile says about usenet and torrents.
struct Protocols {
    enable_usenet: bool,
    enable_torrent: bool,
    preferred: Protocol,
    usenet_delay: i32,
    torrent_delay: i32,
}

/// The protocol a name (`torrent`, `UsenetDownloadProtocol`) or Radarr's number stands for.
fn protocol_of(value: &Value) -> Option<Protocol> {
    match value {
        Value::String(s) if s.to_ascii_lowercase().contains("torrent") => Some(Protocol::Torrent),
        Value::String(s) if s.to_ascii_lowercase().contains("usenet") => Some(Protocol::Usenet),
        other => match v::as_i64(other)? {
            1 => Some(Protocol::Usenet),
            2 => Some(Protocol::Torrent),
            _ => None,
        },
    }
}

fn protocols_of(record: &Value) -> Protocols {
    // Lidarr lists the protocols in the order it prefers them, each with whether it is allowed
    // and its delay.
    let items = v::arr(record, "items");
    if !items.is_empty() {
        let item = |wanted: Protocol| {
            items.iter().find(|i| v::get(i, "protocol").and_then(protocol_of) == Some(wanted))
        };
        let (usenet, torrent) = (item(Protocol::Usenet), item(Protocol::Torrent));
        let allowed = |i: Option<&Value>| i.is_some_and(|i| v::flag(i, "allowed"));
        let delay = |i: Option<&Value>| i.and_then(|i| v::i32_of(i, "delay")).unwrap_or(0);
        return Protocols {
            enable_usenet: allowed(usenet),
            enable_torrent: allowed(torrent),
            preferred: items
                .iter()
                .filter(|i| v::flag(i, "allowed"))
                .find_map(|i| v::get(i, "protocol").and_then(protocol_of))
                .unwrap_or(Protocol::Usenet),
            usenet_delay: delay(usenet),
            torrent_delay: delay(torrent),
        };
    }
    Protocols {
        enable_usenet: v::b(record, "enableUsenet").unwrap_or(true),
        enable_torrent: v::b(record, "enableTorrent").unwrap_or(true),
        preferred: v::get(record, "preferredProtocol").and_then(protocol_of).unwrap_or(Protocol::Usenet),
        usenet_delay: v::i32_of(record, "usenetDelay").unwrap_or(0),
        torrent_delay: v::i32_of(record, "torrentDelay").unwrap_or(0),
    }
}

/// What is remembered of a delay profile in whose place that of another install was kept.
const DELAY_LEFT: &str = "delayProfileLeft";

/// The fingerprint of a delay profile.
fn delay_print(src: &SourceData, record: &Value) -> String {
    let protocols = protocols_of(record);
    print::of(&json!([
        protocols.enable_usenet,
        protocols.enable_torrent,
        protocols.preferred,
        protocols.usenet_delay,
        protocols.torrent_delay,
        print::picked(
            record,
            &["bypassIfHighestQuality", "bypassIfAboveCustomFormatScore", "minimumCustomFormatScore"]
        ),
        print::tags(src, record),
    ]))
}

pub async fn delay_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(media_type) = media_type(src) else { return Ok(()) };
    let records = src.list("delayProfile");
    ctx.tally.found(&src.key, "delayProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let releases = releases(ctx)?;
    let sort = format!("delayProfile:{media_type}");
    let mut existing: Vec<DelayProfile> = match ctx.planned(&sort) {
        Some(profiles) => profiles,
        None => releases.delay_profiles(media_type).await?,
    };
    // The profiles that are taken by records of this install, those it has not changed first.
    let mut given: HashSet<i64> = records
        .iter()
        .filter_map(|r| ctx.same(src, "delayProfile", &v::source_id(r)?, &delay_print(src, r)))
        .collect();
    let mut ordered: Vec<&Value> = records.iter().collect();
    ordered.sort_by_key(|r| v::i(r, "order").unwrap_or(i64::MAX));
    for record in ordered {
        let Some(id) = v::source_id(record) else { continue };
        let source_tags = v::ids(record, "tags");
        let name =
            if source_tags.is_empty() { "Default".to_string() } else { format!("Delay profile #{id}") };
        let print = delay_print(src, record);
        let here = |t: i64| existing.iter().any(|p| p.id == t);
        if ctx.since(src, "delayProfile", &id, &name, &print, here) != Since::Take {
            continue;
        }
        if let Some(kept) = ctx.same(src, DELAY_LEFT, &id, &print) {
            if here(kept) {
                ctx.tally.unchanged(&src.key, "delayProfile");
                given.insert(kept);
            } else {
                ctx.tally.left_removed(&src.key, "delayProfile", &name);
            }
            continue;
        }
        let tags = tags_for(ctx, src, record).await?;
        if !source_tags.is_empty() && tags.is_empty() {
            ctx.tally.skipped(&src.key, "delayProfile", &name, "none of its tags was imported");
            continue;
        }
        let protocols = protocols_of(record);
        let input = DelayProfileInput {
            enable_usenet: protocols.enable_usenet,
            enable_torrent: protocols.enable_torrent,
            preferred_protocol: protocols.preferred,
            usenet_delay: protocols.usenet_delay,
            torrent_delay: protocols.torrent_delay,
            bypass_if_highest_quality: v::flag(record, "bypassIfHighestQuality"),
            bypass_if_above_custom_format_score: v::flag(record, "bypassIfAboveCustomFormatScore"),
            minimum_custom_format_score: v::i32_of(record, "minimumCustomFormatScore").unwrap_or(0),
            tags: real(tags.clone()),
        };
        let mut wanted = ctx.kept_tags(tags.clone());
        wanted.sort_unstable();
        let target = ctx
            .mapped(src, "delayProfile", &id)
            .filter(|t| existing.iter().any(|p| p.id == *t))
            .or_else(|| {
                existing
                    .iter()
                    .find(|p| {
                        let mut have = p.tags.clone();
                        have.sort_unstable();
                        !given.contains(&p.id)
                            && p.is_default() == source_tags.is_empty()
                            && (source_tags.is_empty() || have == wanted)
                    })
                    .map(|p| p.id)
            });
        let planned = DelayProfile {
            id: 0,
            media_type: media_type.to_string(),
            enable_usenet: input.enable_usenet,
            enable_torrent: input.enable_torrent,
            preferred_protocol: input.preferred_protocol,
            usenet_delay: input.usenet_delay,
            torrent_delay: input.torrent_delay,
            order: if source_tags.is_empty() { DelayProfile::DEFAULT_ORDER } else { 0 },
            bypass_if_highest_quality: input.bypass_if_highest_quality,
            bypass_if_above_custom_format_score: input.bypass_if_above_custom_format_score,
            minimum_custom_format_score: input.minimum_custom_format_score,
            tags: wanted,
        };
        // One delay profile applies to a title, so there is no keeping two side by side: the
        // one of the install that comes first stays.
        if let Some(current) = existing.iter().find(|p| Some(p.id) == target) {
            let mine = ctx.mapped(src, "delayProfile", &id) == Some(current.id);
            let earlier = src.app.map(|app| rank(app, &src.instance));
            let theirs = ctx
                .other_owners(src, "delayProfile", current.id)
                .iter()
                .any(|(app, instance)| !mine || Some(rank(*app, instance)) < earlier);
            if theirs {
                let kept = current.id;
                given.insert(kept);
                let differences = differences(current, &planned);
                ctx.remember_quietly(src, DELAY_LEFT, &id, kept, &print).await?;
                if differences.is_empty() {
                    ctx.tally.merged(&src.key, "delayProfile");
                } else {
                    ctx.tally.skipped(
                        &src.key,
                        "delayProfile",
                        &name,
                        "another install of the same media type set this delay profile; its values were kept",
                    );
                    ctx.tally.unmapped(
                        &src.key,
                        "delay profiles",
                        name.clone(),
                        Some(differences.join(", ")),
                        "a title has one delay profile; that of the install imported first was kept",
                    );
                }
                continue;
            }
        }
        if ctx.dry_run {
            if let Err(why) = planned.validate() {
                ctx.tally.failed(&src.key, "delayProfile", &name, why);
                continue;
            }
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "delayProfile");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "delayProfile");
                    ctx.placeholder()
                }
            };
            given.insert(stand_in);
            ctx.remember_as(src, "delayProfile", &id, stand_in, &name, &print).await?;
            existing.retain(|p| p.id != stand_in);
            existing.push(DelayProfile { id: stand_in, ..planned });
            continue;
        }
        let outcome = match target {
            Some(t) => releases.update_delay_profile(t, input).await.map(|p| (p, false)),
            None => releases.create_delay_profile(media_type, input).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((profile, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "delayProfile");
                } else {
                    ctx.tally.merged(&src.key, "delayProfile");
                }
                given.insert(profile.id);
                ctx.remember_as(src, "delayProfile", &id, profile.id, &name, &print).await?;
                existing.retain(|p| p.id != profile.id);
                existing.push(profile);
            }
            Err(e) => ctx.tally.failed(&src.key, "delayProfile", &name, e.to_string()),
        }
    }
    ctx.plan(sort, existing);
    Ok(())
}

/// What `new` says otherwise than the delay profile `kept`, as its settings and values.
fn differences(kept: &DelayProfile, new: &DelayProfile) -> Vec<String> {
    let mut out = Vec::new();
    let mut say = |differs: bool, what: String| {
        if differs {
            out.push(what);
        }
    };
    say(kept.enable_usenet != new.enable_usenet, format!("usenet allowed: {}", new.enable_usenet));
    say(kept.enable_torrent != new.enable_torrent, format!("torrents allowed: {}", new.enable_torrent));
    say(
        kept.preferred_protocol != new.preferred_protocol,
        format!("preferred protocol: {:?}", new.preferred_protocol),
    );
    say(kept.usenet_delay != new.usenet_delay, format!("usenet delay: {}", new.usenet_delay));
    say(kept.torrent_delay != new.torrent_delay, format!("torrent delay: {}", new.torrent_delay));
    say(
        kept.bypass_if_highest_quality != new.bypass_if_highest_quality,
        format!("bypass if highest quality: {}", new.bypass_if_highest_quality),
    );
    say(
        kept.bypass_if_above_custom_format_score != new.bypass_if_above_custom_format_score
            || kept.minimum_custom_format_score != new.minimum_custom_format_score,
        format!(
            "bypass above a custom format score: {} ({})",
            new.bypass_if_above_custom_format_score, new.minimum_custom_format_score
        ),
    );
    out
}

/// Terms of a release profile: a list, or text separated by commas.
fn terms(record: &Value, key: &str) -> Vec<String> {
    match v::get(record, key) {
        Some(Value::Array(items)) => items
            .iter()
            .filter_map(|t| {
                t.as_str().map(str::to_string).or_else(|| v::s(t, "term")).or_else(|| v::s(t, "key"))
            })
            .map(|t| t.trim().to_string())
            .filter(|t| !t.is_empty())
            .collect(),
        _ => v::strings(record, key),
    }
}

/// The fingerprint of a release profile.
fn release_print(src: &SourceData, record: &Value) -> String {
    let named = [
        "name",
        "enabled",
        "preferred",
        "includePreferredWhenRenaming",
        "indexerId",
        "indexerIds",
        "excludedTags",
        "airDateRestriction",
        "airDateGracePeriod",
        "allowSeasonPackWithoutAllEpisodesAired",
    ];
    print::of(&json!([
        print::picked(record, &named),
        terms(record, "required"),
        terms(record, "ignored"),
        print::tags(src, record),
    ]))
}

pub async fn release_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let Some(media_type) = media_type(src) else { return Ok(()) };
    let records = src.list("releaseProfile");
    ctx.tally.found(&src.key, "releaseProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let releases = releases(ctx)?;
    let sort = format!("releaseProfile:{media_type}");
    let mut existing: Vec<ReleaseProfile> = match ctx.planned(&sort) {
        Some(profiles) => profiles,
        None => releases.release_profiles(media_type).await?,
    };
    let id_of = |n: usize, record: &Value| v::source_id(record).unwrap_or_else(|| format!("n{n}"));
    // The profiles that are taken by records of this install, those it has not changed first.
    let mut given: HashSet<i64> = records
        .iter()
        .enumerate()
        .filter_map(|(n, r)| ctx.same(src, "releaseProfile", &id_of(n, r), &release_print(src, r)))
        .collect();
    for (n, record) in records.iter().enumerate() {
        let id = id_of(n, record);
        let name = v::s(record, "name").unwrap_or_else(|| format!("Release profile {}", n + 1));
        let print = release_print(src, record);
        let here = |t| existing.iter().any(|p| p.id == t);
        if ctx.since(src, "releaseProfile", &id, &name, &print, here) != Since::Take {
            continue;
        }
        let preferred: Vec<PreferredTerm> = v::arr(record, "preferred")
            .iter()
            .filter_map(|p| {
                let term = v::s(p, "key").or_else(|| v::s(p, "term"))?;
                Some(PreferredTerm {
                    term,
                    score: v::i32_of(p, "value").or_else(|| v::i32_of(p, "score")).unwrap_or(0),
                })
            })
            .collect();
        // The database has a list of indexers, the API the first of them.
        let mut limited_to = v::ids(record, "indexerIds");
        limited_to.extend(v::i(record, "indexerId"));
        limited_to.retain(|i| *i > 0);
        limited_to.dedup();
        let mut indexer = limited_to.iter().find_map(|i| ctx.mapped(src, "indexer", &i.to_string()));
        let mut enabled = v::b(record, "enabled").unwrap_or(true);
        // For an indexer that is not here, it was not meant for any that is: it starts switched
        // off, and what was chosen for it here since then stays.
        let unresolved = indexer.is_none() && !limited_to.is_empty();
        if unresolved {
            let before = ctx.mapped(src, "releaseProfile", &id);
            let chosen = existing.iter().find(|p| Some(p.id) == before);
            indexer = chosen.and_then(|p| p.indexer_id);
            enabled = chosen.is_some_and(|p| p.enabled);
        }
        let mark = ctx.tally.mark();
        if unresolved && indexer.is_none() && !enabled {
            ctx.tally.unmapped(
                &src.key,
                format!("release profile: {name}"),
                "indexerId",
                Some(listed(&limited_to)),
                "the indexer it is limited to is not in Mediarr, so it was saved switched off; choose its \
                 indexer and switch it on",
            );
        } else if limited_to.len() > 1 && !unresolved {
            ctx.tally.unmapped(
                &src.key,
                format!("release profile: {name}"),
                "indexerIds",
                Some(listed(&limited_to)),
                "a release profile is limited to one indexer here; it was limited to the first of these, \
                 so add a copy for each of the others",
            );
        }
        unsupported_restrictions(ctx, src, record, &name);
        let tags = tags_for(ctx, src, record).await?;
        let tags = ctx.kept_tags(tags);
        let mut input = ReleaseProfileInput {
            name: name.clone(),
            enabled,
            required: terms(record, "required"),
            ignored: terms(record, "ignored"),
            preferred,
            include_preferred_when_renaming: v::flag(record, "includePreferredWhenRenaming"),
            indexer_id: indexer,
            tags,
        };
        if input.required.is_empty() && input.ignored.is_empty() && input.preferred.is_empty() {
            ctx.tally.take_back(mark);
            let why = if unsupported_rules(ctx, src, record, &name) {
                "it has no terms, and Mediarr's release profiles do not have the rules it is there for"
            } else {
                "it has no terms"
            };
            ctx.tally.skipped(&src.key, "releaseProfile", &name, why);
            continue;
        }
        let current = counterpart(
            ctx,
            src,
            ("releaseProfile", &id),
            &name,
            &existing,
            |p| (p.id, p.name.as_str()),
            |p| says_the_same(p, &input),
        )
        .filter(|p| !given.contains(&p.id));
        let target = current.map(|p| p.id);
        // One without a name at the source keeps the one it was given here.
        input.name = match current {
            Some(current) if v::s(record, "name").is_none() => current.name.clone(),
            _ => name_for(current.map(|p| p.name.as_str()), &name, &src.key, |wanted| {
                existing.iter().any(|p| p.name.eq_ignore_ascii_case(wanted))
            }),
        };
        if current.is_none() && input.name != name {
            ctx.tally.unmapped(
                &src.key,
                format!("release profile: {name}"),
                "name",
                Some(input.name.clone()),
                "there is another release profile of that name, so this one was added under this name",
            );
        }
        let planned = ReleaseProfile {
            id: 0,
            media_type: media_type.to_string(),
            name: input.name.clone(),
            enabled: input.enabled,
            required: input.required.clone(),
            ignored: input.ignored.clone(),
            preferred: input.preferred.clone(),
            include_preferred_when_renaming: input.include_preferred_when_renaming,
            indexer_id: input.indexer_id,
            tags: input.tags.clone(),
        };
        if ctx.dry_run {
            if let Err(why) = check_release_profile(&input) {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "releaseProfile", &name, why.to_string());
                continue;
            }
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "releaseProfile");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "releaseProfile");
                    ctx.placeholder()
                }
            };
            given.insert(stand_in);
            ctx.remember_as(src, "releaseProfile", &id, stand_in, &name, &print).await?;
            existing.retain(|p| p.id != stand_in);
            existing.push(ReleaseProfile { id: stand_in, ..planned });
            continue;
        }
        let outcome = match target {
            Some(t) => releases.update_release_profile(t, input).await.map(|p| (p, false)),
            None => releases.create_release_profile(media_type, input).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((profile, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "releaseProfile");
                } else {
                    ctx.tally.merged(&src.key, "releaseProfile");
                }
                given.insert(profile.id);
                ctx.remember_as(src, "releaseProfile", &id, profile.id, &name, &print).await?;
                existing.retain(|p| p.id != profile.id);
                existing.push(profile);
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "releaseProfile", &name, e.to_string());
            }
        }
    }
    ctx.plan(sort, existing);
    Ok(())
}

/// Source ids as the report shows them.
fn listed(ids: &[i64]) -> String {
    ids.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
}

/// Reports what a release profile of Sonarr is restricted by that one here cannot be.
fn unsupported_restrictions(ctx: &mut Ctx, src: &SourceData, record: &Value, name: &str) {
    let area = format!("release profile: {name}");
    let excluded = v::ids(record, "excludedTags");
    if !excluded.is_empty() {
        let labels: Vec<String> = excluded
            .iter()
            .map(|id| {
                src.list("tag")
                    .iter()
                    .find(|t| v::i(t, "id") == Some(*id))
                    .and_then(|t| v::s(t, "label"))
                    .unwrap_or_else(|| format!("#{id}"))
            })
            .collect();
        ctx.tally.unmapped(
            &src.key,
            area,
            "excludedTags",
            Some(labels.join(", ")),
            "a release profile cannot leave tagged titles out here, so it applies to these as well",
        );
    }
    unsupported_rules(ctx, src, record, name);
}

/// Reports the rules of a release profile of Sonarr that are not about its terms, of which
/// Mediarr has none. Says whether it had any.
fn unsupported_rules(ctx: &mut Ctx, src: &SourceData, record: &Value, name: &str) -> bool {
    let area = format!("release profile: {name}");
    let held = v::flag(record, "airDateRestriction");
    let unaired = v::flag(record, "allowSeasonPackWithoutAllEpisodesAired");
    if held {
        ctx.tally.unmapped(
            &src.key,
            area.clone(),
            "airDateRestriction",
            v::i(record, "airDateGracePeriod").map(|days| format!("grace period {days}")),
            "Mediarr does not hold releases to the air date of an episode",
        );
    }
    if unaired {
        ctx.tally.unmapped(
            &src.key,
            area,
            "allowSeasonPackWithoutAllEpisodesAired",
            Some("true".into()),
            "Mediarr has no such setting in a release profile",
        );
    }
    held || unaired
}

/// Whether a release profile here and one to be written do the same.
fn says_the_same(here: &ReleaseProfile, input: &ReleaseProfileInput) -> bool {
    let terms = |list: &[String]| -> BTreeSet<String> { list.iter().map(|t| t.trim().to_string()).collect() };
    let preferred = |list: &[PreferredTerm]| -> BTreeSet<(String, i32)> {
        list.iter().map(|p| (p.term.trim().to_string(), p.score)).collect()
    };
    let tags = |list: &[i64]| -> BTreeSet<i64> { list.iter().copied().collect() };
    here.enabled == input.enabled
        && terms(&here.required) == terms(&input.required)
        && terms(&here.ignored) == terms(&input.ignored)
        && preferred(&here.preferred) == preferred(&input.preferred)
        && here.include_preferred_when_renaming == input.include_preferred_when_renaming
        && here.indexer_id == input.indexer_id
        && tags(&here.tags) == tags(&input.tags)
}

/// Sonarr 3's language profiles: Mediarr has none; languages are custom formats and the
/// profile's language here. Each is reported with what it held.
pub async fn language_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("languageProfile");
    ctx.tally.found(&src.key, "languageProfile", records.len());
    for record in records {
        let name = v::name_of(record);
        let allowed: Vec<String> = v::arr(record, "languages")
            .iter()
            .filter(|l| v::flag(l, "allowed"))
            .filter_map(|l| v::at(l, &["language", "name"]).and_then(|n| n.as_str().map(str::to_string)))
            .collect();
        ctx.tally.skipped(
            &src.key,
            "languageProfile",
            &name,
            "Mediarr has no language profiles for series; use a custom format with a language condition",
        );
        ctx.tally.unmapped(
            &src.key,
            format!("language profile: {name}"),
            "languages",
            Some(allowed.join(", ")),
            "language profiles were replaced upstream by custom formats; make a Language custom format and score it in the quality profile",
        );
    }
    Ok(())
}
