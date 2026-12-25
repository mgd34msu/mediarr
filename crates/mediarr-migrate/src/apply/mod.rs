//! Writing what was read into Mediarr, in the order things refer to each other: tags and
//! root folders, then profiles, then what uses them, then the library, then what refers to
//! titles.
//!
//! Every step works the same in a dry run, but writes nothing: it decides what it would do
//! and counts it.

pub mod basics;
pub mod collections;
pub mod connect;
pub mod downloads;
pub mod fields;
pub mod history;
pub mod indexers;
pub mod library;
pub mod music;
pub mod quality;
pub mod seerr;
pub mod settings;
pub mod subtitles;

use std::collections::HashSet;

use serde_json::Value;

use crate::ctx::{Ctx, is_copy};
use crate::model::SourceApp;
use crate::source::{SourceData, key_of};
use crate::value as v;

/// Runs one step of one install; a step that cannot run is counted as failed, and the run
/// goes on.
macro_rules! step {
    ($ctx:expr, $src:expr, $kind:expr, $call:expr) => {{
        $ctx.progress("importing", &$src.key, $kind, 0, 0);
        if let Err(e) = $call.await {
            $ctx.tally.failed(&$src.key, $kind, crate::report::label_of($kind), e.to_string());
        }
    }};
}

/// The place of an install among all: by application, the default install of each first.
fn rank(app: SourceApp, instance: &str) -> (usize, bool, &str) {
    let place = SourceApp::ALL.iter().position(|a| *a == app).unwrap_or(SourceApp::ALL.len());
    (place, instance != crate::model::DEFAULT_INSTANCE, instance)
}

/// The installs in the order they are taken in.
fn ordered(sources: &[SourceData]) -> Vec<&SourceData> {
    let mut out: Vec<&SourceData> = sources.iter().filter(|s| s.app.is_some()).collect();
    out.sort_by(|a, b| a.app.map(|app| rank(app, &a.instance)).cmp(&b.app.map(|app| rank(app, &b.instance))));
    out
}

/// A name that is not taken: the record's own, else with the install's key added.
fn free_name(taken: impl Fn(&str) -> bool, name: &str, key: &str) -> String {
    if !taken(name) {
        return name.to_string();
    }
    let first = format!("{name} ({key})");
    if !taken(&first) {
        return first;
    }
    (2..).map(|n| format!("{name} ({key} {n})")).find(|name| !taken(name)).unwrap_or(first)
}

/// Puts each change into a settings document when the section still takes it, so that one
/// value it refuses does not take the others with it. What it refuses is tried again once the
/// rest is in, as some settings need another beside them. Returns the refused ones, with why.
fn one_by_one<T>(
    doc: &mut Value,
    mut changes: Vec<T>,
    put: impl Fn(&mut Value, &T) -> Result<(), String>,
) -> Vec<(T, String)> {
    loop {
        let count = changes.len();
        let mut refused = Vec::new();
        for change in changes {
            let mut candidate = doc.clone();
            match put(&mut candidate, &change) {
                Ok(()) => *doc = candidate,
                Err(why) => refused.push((change, why)),
            }
        }
        if refused.is_empty() || refused.len() == count {
            return refused;
        }
        changes = refused.into_iter().map(|(change, _)| change).collect();
    }
}

/// The record already here that one of `src` is written to: the one it became before, else
/// one of its name, else the copy made under its name with the install's key added. One that
/// another install became too is written to only when both say the same, so that neither
/// overwrites the other's; and one another record of `src` became is that one's.
fn counterpart<'a, T>(
    ctx: &Ctx,
    src: &SourceData,
    (kind, source_id): (&str, &str),
    name: &str,
    existing: &'a [T],
    of: impl Fn(&T) -> (i64, &str),
    same: impl Fn(&T) -> bool,
) -> Option<&'a T> {
    let alone = |t: &T| ctx.other_owners(src, kind, of(t).0).is_empty();
    let free = |t: &T| !ctx.is_of_another(src, kind, source_id, of(t).0);
    // Names need not be unique at the install where nothing was noted of the kind.
    let noted = ctx.says(src, kind, source_id).is_some();
    ctx.mapped(src, kind, source_id)
        .and_then(|b| existing.iter().find(|t| of(t).0 == b))
        .filter(|t| same(t) || ctx.agreed(src, kind, source_id, of(t).0))
        .or_else(|| {
            existing.iter().find(|t| of(t).1.eq_ignore_ascii_case(name) && free(t) && (same(t) || alone(t)))
        })
        .or_else(|| {
            existing
                .iter()
                .find(|t| is_copy(of(t).1, name, &src.key) && free(t) && (same(t) || noted && alone(t)))
        })
}

/// Where a record of an install goes that others refer to by its name, such as a profile.
struct Place {
    /// The record here it is written to; none when one is made for it.
    target: Option<i64>,
    /// The name it is written under.
    name: String,
    /// Another install set `target` up the same way, so there is nothing to write.
    settled: bool,
    /// What the record was until now, when other installs have that one too and do not say the
    /// same: it stays as it is.
    shared: Option<i64>,
}

/// The place of a record of `src` among those that are here, in every run: see [`counterpart`]
/// and [`name_for`].
fn place<T>(
    ctx: &Ctx,
    src: &SourceData,
    (kind, source_id): (&str, &str),
    name: &str,
    existing: &[T],
    of: impl Fn(&T) -> (i64, &str),
    same: impl Fn(&T) -> bool,
) -> Place {
    let current = counterpart(ctx, src, (kind, source_id), name, existing, &of, &same);
    let target = current.map(|t| of(t).0);
    Place {
        target,
        name: name_for(current.map(|t| of(t).1), name, &src.key, |wanted| {
            existing.iter().any(|t| of(t).1.eq_ignore_ascii_case(wanted))
        }),
        settled: current.is_some_and(|t| same(t) && !ctx.other_owners(src, kind, of(t).0).is_empty()),
        shared: ctx
            .mapped(src, kind, source_id)
            .filter(|before| Some(*before) != target && existing.iter().any(|t| of(t).0 == *before)),
    }
}

/// The installs other than `src` that have a record which became `target`, as the report names
/// them.
fn sharers(ctx: &Ctx, src: &SourceData, kind: &str, target: i64) -> String {
    let owners = ctx.other_owners(src, kind, target);
    owners.iter().map(|(app, instance)| key_of(*app, instance)).collect::<Vec<_>>().join(" and ")
}

/// Reports a record that was changed at `src` and stays as it is here, because it became one
/// record (`shared`) with those of installs that do not have the change. `whose` are the records
/// that go by it.
fn leave_shared(ctx: &mut Ctx, src: &SourceData, kind: &str, name: &str, shared: i64, whose: &str) {
    let others = sharers(ctx, src, kind, shared);
    let key = &src.key;
    ctx.tally.skipped(
        key,
        kind,
        name,
        format!(
            "it is shared with {others}, and this import shows no such change there, so it stays as it was \
             here, for the {whose} of {key} too; an import of all of them with the same change takes it over, \
             and to have it for {key} alone, add it here under another name"
        ),
    );
}

/// The name a record is written under: the one its counterpart has when that is this name or a
/// copy of it, else the record's own, made free when another has it.
fn name_for(current: Option<&str>, name: &str, key: &str, taken: impl Fn(&str) -> bool) -> String {
    match current {
        Some(current)
            if current.eq_ignore_ascii_case(name)
                || current.to_lowercase().starts_with(&format!("{name} (").to_lowercase()) =>
        {
            current.to_string()
        }
        _ => free_name(taken, name, key),
    }
}

/// The quality profile that a record which adds titles, such as an import list, should have in
/// place of the one it has (`current`): that of its install, when it was not here before (the
/// record came `without`), or when it is parted now from the one it shared.
fn late_profile(
    ctx: &Ctx,
    src: &SourceData,
    profile: Option<i64>,
    current: Option<i64>,
    without: bool,
) -> Option<i64> {
    let id = profile?.to_string();
    let now = ctx.mapped(src, "qualityProfile", &id)?;
    let parted = ctx.parted.get(&Ctx::key(src, "qualityProfile", &id));
    let late = current.map_or(without, |current| parted == Some(&current));
    late.then_some(now)
}

/// Why the settings of a record would not be stored, for a dry run. `check` holds them against
/// the rules of their kind; those that need one of the secrets in `missing`, which the source
/// kept back, are stored without it, so they are tried with something in its place.
fn refusal(
    settings: &Value,
    missing: &[String],
    check: impl Fn(&Value) -> Result<(), String>,
) -> Option<String> {
    let why = check(settings).err()?;
    if missing.is_empty() {
        return Some(why);
    }
    let mut filled = settings.clone();
    v::put(&mut filled, missing, v::STAND_IN);
    check(&filled).err()
}

fn is(src: &SourceData, apps: &[SourceApp]) -> bool {
    src.app.is_some_and(|a| apps.contains(&a))
}

const ARR: &[SourceApp] = &[SourceApp::Radarr, SourceApp::Sonarr, SourceApp::Lidarr];
const SEERR: &[SourceApp] = &[SourceApp::Jellyseerr, SourceApp::Overseerr];

/// Imports everything read. `prowlarr_hosts` are the `host:port` of the Prowlarr installs
/// of the run, by which the indexers Prowlarr synced into the others are known.
pub async fn apply(
    ctx: &mut Ctx,
    sources: &[SourceData],
    prowlarr_hosts: HashSet<String>,
) -> mediarr_core::Result<()> {
    let all = ordered(sources);

    for src in &all {
        quality::note(ctx, src);
        indexers::note_app_profiles(ctx, src);
        subtitles::note_profiles(ctx, src);
    }
    for src in &all {
        step!(ctx, src, "tag", basics::tags(ctx, src));
    }
    for src in all.iter().filter(|s| is(s, ARR)) {
        step!(ctx, src, "rootFolder", basics::root_folders(ctx, src));
    }
    for src in all.iter().filter(|s| is(s, ARR)) {
        step!(ctx, src, "qualityDefinition", quality::definitions(ctx, src));
        step!(ctx, src, "customFormat", quality::custom_formats(ctx, src));
        step!(ctx, src, "qualityProfile", quality::quality_profiles(ctx, src));
        step!(ctx, src, "delayProfile", quality::delay_profiles(ctx, src));
        step!(ctx, src, "languageProfile", quality::language_profiles(ctx, src));
        if is(src, &[SourceApp::Lidarr]) {
            step!(ctx, src, "metadataProfile", music::metadata_profiles(ctx, src));
        }
    }

    // Prowlarr's indexers first: they take precedence over those of the other installs.
    let mut seen = indexers::ProwlarrSeen { hosts: prowlarr_hosts, names: HashSet::new() };
    for src in all.iter().filter(|s| is(s, &[SourceApp::Prowlarr])) {
        step!(ctx, src, "appProfile", indexers::app_profiles(ctx, src));
        step!(ctx, src, "indexerProxy", indexers::proxies(ctx, src));
        step!(ctx, src, "indexer", indexers::indexers_of(ctx, src, &seen.clone()));
        seen.names.extend(src.list("indexer").iter().map(|i| v::fold(&v::name_of(i))));
    }
    for src in all.iter().filter(|s| is(s, ARR)) {
        step!(ctx, src, "indexer", indexers::indexers_of(ctx, src, &seen.clone()));
        // Release profiles may name an indexer, so they come after the indexers.
        step!(ctx, src, "releaseProfile", quality::release_profiles(ctx, src));
    }

    for src in all.iter().filter(|s| is(s, ARR) || is(s, &[SourceApp::Prowlarr])) {
        step!(ctx, src, "downloadClient", downloads::clients(ctx, src, &all));
    }
    for src in all.iter().filter(|s| is(s, ARR)) {
        step!(ctx, src, "downloadClient", downloads::report_wider_clients(ctx, src, &all));
    }
    for src in all.iter().filter(|s| is(s, ARR) || is(s, &[SourceApp::Prowlarr])) {
        step!(ctx, src, "indexer", indexers::download_clients(ctx, src));
    }
    for src in all.iter().filter(|s| is(s, ARR)) {
        step!(ctx, src, "remotePathMapping", downloads::mappings(ctx, src));
        step!(ctx, src, "naming", settings::naming(ctx, src));
        step!(ctx, src, "mediaManagement", settings::configuration(ctx, src));
    }
    for src in all.iter().filter(|s| is(s, ARR) || is(s, &[SourceApp::Prowlarr])) {
        step!(ctx, src, "notification", connect::notifications_of(ctx, src, &all));
    }
    for src in all.iter().filter(|s| is(s, ARR)) {
        step!(ctx, src, "importList", connect::import_lists(ctx, src));
        step!(ctx, src, "importListExclusion", connect::exclusions(ctx, src));
    }
    ctx.flush().await?;

    let arr = || all.iter().filter(|s| is(s, ARR));
    let known: Vec<_> = arr().map(|src| ctx.mapped_all(src, "version")).collect();
    for src in arr() {
        step!(ctx, src, "title", library::library(ctx, src, &all));
    }
    for (src, known) in arr().zip(known) {
        step!(ctx, src, "title", library::titles_gone_there(ctx, src, &all, known));
    }
    ctx.flush().await?;
    for src in all.iter().filter(|s| is(s, &[SourceApp::Radarr])) {
        step!(ctx, src, "collection", collections::collections(ctx, src));
    }
    for src in all.iter().filter(|s| is(s, ARR)) {
        step!(ctx, src, "history", history::history(ctx, src));
        step!(ctx, src, "blocklist", history::blocklist(ctx, src));
    }

    for src in all.iter().filter(|s| is(s, &[SourceApp::Bazarr])) {
        step!(ctx, src, "subtitleProfile", subtitles::profiles(ctx, src));
        step!(ctx, src, "subtitleSettings", subtitles::settings(ctx, src));
        step!(ctx, src, "subtitleProvider", subtitles::providers(ctx, src));
        step!(ctx, src, "subtitleTitle", subtitles::title_profiles(ctx, src, &all));
        step!(ctx, src, "subtitleHistory", subtitles::history(ctx, src));
    }

    for src in all.iter().filter(|s| is(s, SEERR)) {
        step!(ctx, src, "requestSettings", seerr::request_settings(ctx, src, &all));
        step!(ctx, src, "user", seerr::users(ctx, src));
        step!(ctx, src, "request", seerr::requests(ctx, src));
        step!(ctx, src, "issue", seerr::issues(ctx, src));
        step!(ctx, src, "request", seerr::name_soon(ctx, src));
    }
    // Seerr's come first: it knows which kind of server it signs in to.
    for src in all.iter().filter(|s| is(s, SEERR)).chain(all.iter().filter(|s| is(s, ARR))) {
        step!(ctx, src, "mediaServer", seerr::media_servers(ctx, src, &all));
    }
    ctx.flush().await
}
