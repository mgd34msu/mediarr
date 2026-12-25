//! Notifications, import lists and import list exclusions.

use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::Path;
use std::sync::Arc;

use mediarr_core::events::Action;
use mediarr_core::root_folders::RootFolder;
use mediarr_core::{Error, Result};
use mediarr_importlists::ImportLists;
use mediarr_importlists::exclusions::ExclusionInput;
use mediarr_importlists::kinds;
use mediarr_importlists::store::{
    Checked as CheckedList, ListInput, ListView, Store as ListStore, check_settings,
};
use mediarr_music::profiles::MetadataProfiles;
use mediarr_notifications::Notifications;
use mediarr_notifications::fields::complete;
use mediarr_notifications::store::{Checked, Stored};
use mediarr_notifications::targets;
use mediarr_notifications::types::{Input, KindView, Triggers, View};
use serde_json::{Map, Value, json};

use super::basics::{root_at, root_folders_here, tags_for, tags_of};
use super::fields::{Filled, described, fill};
use super::library::int_choice;
use super::{counterpart, free_name, late_profile, name_for, refusal};
use crate::ctx::{Ctx, Since, lacking};
use crate::model::SourceApp;
use crate::paths::SCRIPT_KIND;
use crate::print;
use crate::source::SourceData;
use crate::value as v;

fn notifications(ctx: &Ctx) -> Result<Arc<Notifications>> {
    ctx.core.service::<Notifications>().ok_or_else(|| Error::Internal("notifications are not running".into()))
}

fn lists(ctx: &Ctx) -> Result<Arc<ImportLists>> {
    ctx.core.service::<ImportLists>().ok_or_else(|| Error::Internal("import lists are not running".into()))
}

/// Whether one of the switches is on at the source; `here` when the source has none of them.
fn any(record: &Value, keys: &[&str], here: bool) -> bool {
    let mut known = keys.iter().filter_map(|k| v::b(record, k)).peekable();
    if known.peek().is_none() { here } else { known.any(|on| on) }
}

/// What a source announces. What it has no switch for is as `here` has it.
fn triggers_of(record: &Value, here: &Triggers) -> Triggers {
    Triggers {
        on_grab: any(record, &["onGrab"], here.on_grab),
        on_download: any(record, &["onDownload"], here.on_download),
        on_upgrade: any(record, &["onUpgrade"], here.on_upgrade),
        on_rename: any(record, &["onRename"], here.on_rename),
        on_title_added: any(
            record,
            &["onMovieAdded", "onSeriesAdd", "onSeriesAdded", "onArtistAdd", "onArtistAdded"],
            here.on_title_added,
        ),
        on_title_delete: any(
            record,
            &["onMovieDelete", "onSeriesDelete", "onArtistDelete"],
            here.on_title_delete,
        ),
        on_file_delete: any(
            record,
            &["onMovieFileDelete", "onEpisodeFileDelete", "onTrackFileDelete"],
            here.on_file_delete,
        ),
        on_file_delete_for_upgrade: any(
            record,
            &["onMovieFileDeleteForUpgrade", "onEpisodeFileDeleteForUpgrade", "onTrackFileDeleteForUpgrade"],
            here.on_file_delete_for_upgrade,
        ),
        on_health_issue: any(record, &["onHealthIssue"], here.on_health_issue),
        include_health_warnings: any(record, &["includeHealthWarnings"], here.include_health_warnings),
        on_health_restored: any(record, &["onHealthRestored"], here.on_health_restored),
        on_application_update: any(record, &["onApplicationUpdate"], here.on_application_update),
        on_manual_interaction_required: any(
            record,
            &["onManualInteractionRequired"],
            here.on_manual_interaction_required,
        ),
        // Lidarr's On Release Import is told once for a whole download, not for each of its
        // files.
        on_import_complete: any(record, &["onImportComplete", "onReleaseImport"], here.on_import_complete),
        on_item_delete: any(record, &["onAlbumDelete"], here.on_item_delete),
        on_retag: any(record, &["onTrackRetag"], here.on_retag),
        on_download_failure: any(record, &["onDownloadFailure"], here.on_download_failure),
        on_import_failure: any(record, &["onImportFailure"], here.on_import_failure),
        ..here.clone()
    }
}

/// One set of switches made of two: `on` says whether a switch is on in it. What is not a switch
/// stays as `a` has it.
fn combined(a: &Triggers, b: &Triggers, on: fn(bool, bool) -> bool) -> Triggers {
    let (Ok(mut both), Ok(b)) = (serde_json::to_value(a), serde_json::to_value(b)) else {
        return a.clone();
    };
    if let Some(switches) = both.as_object_mut() {
        for (key, value) in switches {
            if let Value::Bool(here) = value {
                *here = on(*here, v::flag(&b, key));
            }
        }
    }
    serde_json::from_value(both).unwrap_or_else(|_| a.clone())
}

/// Both sets of switches: what one install had on stays on.
fn either(a: &Triggers, b: &Triggers) -> Triggers {
    combined(a, b, |a, b| a || b)
}

/// The switches that are on in `a` and off in `b`.
fn only_on_in(a: &Triggers, b: &Triggers) -> Vec<String> {
    let (Ok(Value::Object(a)), Ok(b)) = (serde_json::to_value(a), serde_json::to_value(b)) else {
        return Vec::new();
    };
    a.into_iter().filter(|(key, on)| *on == json!(true) && !v::flag(&b, key)).map(|(key, _)| key).collect()
}

/// Whether any of the switches is about titles, rather than about the program itself.
fn of_titles(t: &Triggers) -> bool {
    t.on_grab
        || t.on_download
        || t.on_upgrade
        || t.on_rename
        || t.on_title_added
        || t.on_title_delete
        || t.on_file_delete
        || t.on_file_delete_for_upgrade
        || t.on_manual_interaction_required
        || t.on_import_complete
        || t.on_item_delete
        || t.on_retag
        || t.on_download_failure
        || t.on_import_failure
}

/// The media types a notification hears of that is made of two: those of both. One without any
/// hears of all, and one that is told of no title says nothing about them.
fn media_of_both(a: (&Triggers, &[String]), b: (&Triggers, &[String])) -> Vec<String> {
    match (of_titles(a.0), of_titles(b.0)) {
        (true, false) => a.1.to_vec(),
        (false, true) => b.1.to_vec(),
        _ if a.1.is_empty() || b.1.is_empty() => Vec::new(),
        _ => a.1.iter().chain(b.1).cloned().collect::<BTreeSet<_>>().into_iter().collect(),
    }
}

/// Whether an import is announced file by file and as a whole.
fn twice(triggers: &Triggers) -> bool {
    triggers.on_download && triggers.on_import_complete
}

/// The settings that say where a kind of notification goes. For a kind not listed all of them
/// do.
fn destination(kind: &str) -> Option<&'static [&'static str]> {
    Some(match kind {
        "Apprise" => &["serverUrl", "configurationKey", "statelessUrls"],
        "Bark" => &["server", "deviceKey"],
        "CustomScript" => &["path", "arguments"],
        "Discord" => &["webHookUrl", "threadId"],
        "Email" => &["server", "port", "from", "to", "cc", "bcc"],
        "GoogleChat" => &["webHookUrl", "threadKey"],
        "Gotify" => &["server", "appToken"],
        "HomeAssistant" => &["server", "service"],
        "Join" => &["apiKey", "deviceIds", "deviceNames"],
        "MailGun" => &["senderDomain", "from", "recipients", "apiKey"],
        "Mastodon" => &["server", "accessToken"],
        "Matrix" => &["homeserver", "roomId"],
        "Mattermost" | "RocketChat" | "Slack" => &["webHookUrl", "channel"],
        "MediaBrowser" | "PlexServer" | "Subsonic" | "Xbmc" => &["host", "port", "urlBase"],
        "MicrosoftTeams" => &["webHookUrl"],
        "Notifiarr" | "Prowl" => &["apiKey"],
        "Ntfy" => &["serverUrl", "topics"],
        "PushBullet" => &["apiKey", "deviceIds", "channelTags"],
        "Pushcut" => &["notificationName", "apiKey"],
        "Pushover" => &["apiKey", "userKey", "devices"],
        "Pushsafer" => &["apiKey", "deviceIds"],
        "SendGrid" => &["from", "recipients", "apiKey"],
        "Signal" => &["host", "port", "senderNumber", "receiverId"],
        "Simplepush" => &["key", "event"],
        "Telegram" => &["botToken", "chatId", "topicId"],
        "Trakt" => &["clientId", "authUser", "accessToken"],
        "Twitter" => &["consumerKey", "accessToken", "mention"],
        "Webhook" => &["url", "method"],
        _ => return None,
    })
}

/// A record's settings as they go into Mediarr's kind.
struct Record<'a> {
    kind: &'a str,
    source: &'a Map<String, Value>,
    filled: &'a Filled,
}

/// Whether the record goes where a notification with the settings `stored` goes; `None` when
/// the source kept back everything that would tell.
fn same_place(record: &Record<'_>, stored: &Value) -> Option<bool> {
    let keys: Vec<&str> = match destination(record.kind) {
        Some(keys) => keys.to_vec(),
        None => record.source.keys().map(String::as_str).collect(),
    };
    let (mut agreed, mut hidden) = (false, false);
    for key in keys {
        if record.filled.masked.iter().any(|m| m.eq_ignore_ascii_case(key)) {
            hidden = true;
            continue;
        }
        let empty = || record.source.iter().any(|(k, v)| k.eq_ignore_ascii_case(key) && v.is_null());
        let new = match record.filled.settings.get(key) {
            Some(value) => v::comparable(value),
            None if empty() => String::new(),
            None => continue,
        };
        if new != stored.get(key).map(v::comparable).unwrap_or_default() {
            return Some(false);
        }
        agreed |= !new.is_empty();
    }
    (agreed || !hidden).then_some(true)
}

/// Whether the source gave everything that says where the record goes.
fn place_is_known(record: &Record<'_>) -> bool {
    let says = |key: &String| {
        destination(record.kind).is_none_or(|keys| keys.iter().any(|k| k.eq_ignore_ascii_case(key)))
    };
    !record.filled.masked.iter().any(says)
}

/// A notification that is there, or that a dry run would have stored.
#[derive(Debug, Clone)]
struct Here {
    id: i64,
    name: String,
    implementation: String,
    settings: Value,
    triggers: Triggers,
    tags: Vec<i64>,
    /// The media types it hears of; none for every one.
    media_types: Vec<String>,
}

impl From<Stored> for Here {
    fn from(stored: Stored) -> Self {
        Here {
            triggers: stored.triggers(),
            tags: stored.tags(),
            media_types: stored.media_types(),
            id: stored.row.id,
            name: stored.row.name,
            implementation: stored.row.implementation,
            settings: stored.row.settings,
        }
    }
}

impl Here {
    /// Whether it has this name, or the one a second of this name gets here.
    fn is_called(&self, name: &str) -> bool {
        let (here, name) = (self.name.to_lowercase(), name.to_lowercase());
        here == name || here.starts_with(&format!("{name} ("))
    }

    /// Whether an install that tells of `media` with these switches tells of the same titles.
    fn tells_the_same(&self, triggers: &Triggers, media: &[String]) -> bool {
        !media.is_empty()
            && media.iter().all(|m| self.media_types.contains(m))
            && of_titles(&combined(&self.triggers, triggers, |a, b| a && b))
    }
}

/// What the record of another install that has a notification too says of it.
struct Theirs<'a> {
    record: &'a Value,
    settings: Map<String, Value>,
    tags: Vec<i64>,
}

/// The settings and tags of a notification that another install, or a person, set up too:
/// what it lacks is filled in, and what both have differently stays, unless `others`, which are
/// all that have it, say the same as the record. A notification without tags hears of every
/// title, so any of them having none leaves none.
fn join(
    ctx: &mut Ctx,
    src: &SourceData,
    current: &Here,
    record: Map<String, Value>,
    tags: &[i64],
    others: Option<&[Theirs<'_>]>,
) -> (Map<String, Value>, Vec<i64>) {
    let area = format!("notification: {}", current.name);
    let mut settings = current.settings.as_object().cloned().unwrap_or_default();
    for (key, value) in record {
        let old = settings.get(&key).map(v::comparable).unwrap_or_default();
        let is_said_by =
            |theirs: &Theirs<'_>| theirs.settings.get(&key).map(v::comparable) == Some(v::comparable(&value));
        if old.is_empty() || others.is_some_and(|others| others.iter().all(is_said_by)) {
            settings.insert(key, value);
        } else if old != v::comparable(&value) {
            ctx.tally.unmapped(
                &src.key,
                area.clone(),
                key.clone(),
                v::shown(&key, &value),
                "it was merged with the notification there already, which keeps its own",
            );
        }
    }
    let theirs: Vec<&[i64]> = match others {
        Some(others) => others.iter().map(|theirs| theirs.tags.as_slice()).collect(),
        None => vec![&current.tags],
    };
    let mut all = if tags.is_empty() || theirs.iter().any(|theirs| theirs.is_empty()) {
        Vec::new()
    } else {
        tags.iter().chain(theirs.iter().copied().flatten()).copied().collect()
    };
    all.sort_unstable();
    all.dedup();
    if all.len() != tags.len() || theirs.iter().any(|theirs| all.len() != theirs.len()) {
        let why = if all.is_empty() {
            "it was merged with a notification of which one has no tags, so tags do not limit it any more"
        } else {
            "it was merged with another notification and now has the tags of both"
        };
        ctx.tally.unmapped(&src.key, area, "tags", None, why);
    }
    (settings, all)
}

/// Stores a notification that does not pass its checks without a secret the source kept
/// back: checked with something in its place and stored without it.
async fn save_unfinished_notification(
    ctx: &Ctx,
    service: &Notifications,
    target: Option<i64>,
    mut input: Input,
    missing: &[String],
) -> mediarr_notifications::Result<View> {
    v::put(&mut input.settings, missing, v::STAND_IN);
    let id = match target {
        Some(t) => service.update(t, input).await?.id,
        None => service.create(input).await?.id,
    };
    let stored = service.store().get(id).await?;
    let mut settings = stored.row.settings.clone();
    v::put(&mut settings, missing, "");
    let checked = Checked {
        name: stored.row.name.clone(),
        implementation: stored.row.implementation.clone(),
        settings,
        triggers: stored.triggers(),
        tags: stored.tags(),
        media_types: stored.media_types(),
    };
    service.store().update(id, &checked).await?;
    let view = service.get(id).await?;
    ctx.core.events().publish("notification", Action::Updated, Some(id), &view);
    Ok(view)
}

/// What is remembered of a record that joined a notification that was set up here by hand.
const BY_HAND: &str = "notificationByHand";

/// What is remembered of the sign-in of a notification or a list that is renewed by itself.
const SIGN_IN: &str = "signIn";

/// The key a sign-in is remembered under.
fn sign_in_of(kind: &str, id: &str) -> String {
    format!("{kind}:{id}")
}

/// Remembers the sign-in of a record that was taken in.
async fn remember_sign_in(
    ctx: &mut Ctx,
    src: &SourceData,
    (kind, id): (&str, &str),
    target: i64,
    record: &Value,
) -> Result<()> {
    let sign_in = print::sign_in(record);
    if sign_in.is_empty() {
        return Ok(());
    }
    let print = print::of(&Value::Object(sign_in));
    ctx.remember_quietly(src, SIGN_IN, &sign_in_of(kind, id), target, &print).await
}

/// The sign-in of a record that is otherwise as it was imported, when the install has renewed it
/// since: the one that is here may not be good any more then.
fn renewed_sign_in(
    ctx: &Ctx,
    src: &SourceData,
    kind: &str,
    id: &str,
    record: &Value,
) -> Option<Map<String, Value>> {
    let sign_in = print::sign_in(record);
    let print = print::of(&Value::Object(sign_in.clone()));
    let renewed = !sign_in.is_empty() && ctx.changed(src, SIGN_IN, &sign_in_of(kind, id), &print);
    (renewed && !sign_in.values().any(v::is_masked)).then_some(sign_in)
}

/// What each other install that has the notification `target` says of it now. `all` are the
/// installs of the run: None when one that has it is not among them, or was not read.
fn theirs<'a>(
    ctx: &Ctx,
    src: &SourceData,
    all: &[&'a SourceData],
    kind: &KindView,
    target: i64,
) -> Option<Vec<Theirs<'a>>> {
    let mut out = Vec::new();
    for (app, instance, id) in ctx.others_behind(src, "notification", target) {
        let of: &'a SourceData = all.iter().find(|s| s.app == Some(app) && s.instance == instance)?;
        let mut records = of.list("notification").iter();
        match records.find(|n| v::source_id(n).as_deref() == Some(id.as_str())) {
            Some(record) => {
                let filled = fill(app, &kind.id, &described(&kind.fields), &v::settings_of(record));
                out.push(Theirs { record, settings: filled.settings, tags: tags_of(ctx, of, record) });
            }
            // It was removed there.
            None if of.problems.is_empty() => {}
            None => return None,
        }
    }
    Some(out)
}

/// Whether every other install that has the notification `target` was changed to go where the
/// record goes.
fn all_go_there(
    ctx: &Ctx,
    src: &SourceData,
    all: &[&SourceData],
    kind: &KindView,
    record: &Record<'_>,
    target: i64,
) -> bool {
    theirs(ctx, src, all, kind, target).is_some_and(|others| {
        others.into_iter().all(|theirs| same_place(record, &Value::Object(theirs.settings)) == Some(true))
    })
}

/// Whether the notification `target` was brought by the record `id` alone. `records` are the
/// records of its install.
fn is_only_of(
    ctx: &Ctx,
    src: &SourceData,
    all: &[&SourceData],
    kind: &KindView,
    (id, records): (&str, &[String]),
    target: i64,
) -> bool {
    let has = |other: &String| other != id && ctx.mapped(src, "notification", other) == Some(target);
    let by_hand = !ctx.other_owners(src, BY_HAND, target).is_empty()
        || ctx.mapped_all(src, BY_HAND).values().any(|n| *n == target);
    !by_hand
        && !records.iter().any(has)
        && theirs(ctx, src, all, kind, target).is_some_and(|others| others.is_empty())
}

/// What a notification hears of once an install that tells of `media` has another one: nothing of
/// what no other install that has it tells of, or it would be told here and there. None when it
/// stays as it is.
fn without(ctx: &Ctx, src: &SourceData, old: &Here, media: &[String]) -> Option<Vec<String>> {
    let owners = ctx.other_owners(src, "notification", old.id);
    let by_hand = !ctx.other_owners(src, BY_HAND, old.id).is_empty()
        || ctx.mapped_all(src, BY_HAND).values().any(|n| *n == old.id);
    let still_mine = ctx.mapped_all(src, "notification").values().any(|n| *n == old.id);
    if owners.is_empty() || by_hand || still_mine {
        return None;
    }
    let theirs: Option<HashSet<&str>> = owners.iter().map(|(app, _)| app.media_type()).collect();
    let theirs = theirs?;
    let rest: Vec<String> = old
        .media_types
        .iter()
        .filter(|m| !media.contains(m) || theirs.contains(m.as_str()))
        .cloned()
        .collect();
    // One without any would hear of all.
    (!rest.is_empty() && rest.len() < old.media_types.len()).then_some(rest)
}

/// Takes from the notification `old` what an install told there that has another one now. One that
/// is `unused` since goes: it would tell a place that nobody chose any more.
async fn leave(
    ctx: &mut Ctx,
    src: &SourceData,
    service: &Notifications,
    existing: &mut Vec<Here>,
    old: i64,
    media: &[String],
    unused: bool,
) {
    if unused {
        match if ctx.dry_run { Ok(()) } else { service.delete(old).await } {
            Ok(()) => existing.retain(|n| n.id != old),
            Err(e) => {
                let name = existing.iter().find(|n| n.id == old).map(|n| n.name.as_str());
                ctx.tally.failed(&src.key, "notification", name.unwrap_or_default(), e.to_string());
            }
        }
        return;
    }
    let Some(old) = existing.iter_mut().find(|n| n.id == old) else { return };
    let Some(rest) = without(ctx, src, old, media) else { return };
    let input = Input {
        name: old.name.clone(),
        implementation: old.implementation.clone(),
        settings: old.settings.clone(),
        triggers: old.triggers.clone(),
        tags: old.tags.clone(),
        media_types: Some(rest.clone()),
    };
    if !ctx.dry_run
        && let Err(e) = service.update(old.id, input).await
    {
        ctx.tally.failed(&src.key, "notification", &old.name, e.to_string());
        return;
    }
    let less: Vec<&str> = old.media_types.iter().filter(|m| !rest.contains(m)).map(String::as_str).collect();
    let less = format!("{} (without {} from now on)", old.name, less.join(", "));
    ctx.tally.updated(&src.key, "notification", less);
    old.media_types = rest;
}

/// Brings over the notifications of an install. `all` are the installs of the run.
pub async fn notifications_of(ctx: &mut Ctx, src: &SourceData, all: &[&SourceData]) -> Result<()> {
    let Some(app) = src.app else { return Ok(()) };
    let records = src.list("notification");
    ctx.tally.found(&src.key, "notification", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = notifications(ctx)?;
    let kinds = service.kinds();
    // An install tells of its own titles alone; Prowlarr of what is grabbed for any of them.
    let media: Vec<String> = app
        .media_type()
        .filter(|media_type| ctx.core.library().registry().get(media_type).is_some())
        .map(str::to_string)
        .into_iter()
        .collect();
    let mut existing: Vec<Here> = match ctx.planned("notification") {
        Some(here) => here,
        None => service.store().all().await?.into_iter().map(Here::from).collect(),
    };
    // The notifications that are taken by records of this install, those it has not changed first.
    let print_of = |record: &Value| {
        let what = [v::name_of(record), v::text(record, "implementation")];
        let triggers = triggers_of(record, &Triggers::default());
        print::of(&json!([what, triggers, print::provider(src, record, &[])]))
    };
    let mut given: HashSet<i64> = records
        .iter()
        .filter_map(|r| ctx.same(src, "notification", &v::source_id(r)?, &print_of(r)))
        .collect();
    let ids: Vec<String> = records.iter().filter_map(v::source_id).collect();
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let implementation = v::text(record, "implementation");
        let Some(kind) = kinds.iter().find(|k| k.id.eq_ignore_ascii_case(&implementation)) else {
            ctx.tally.skipped(
                &src.key,
                "notification",
                &name,
                format!("Mediarr has no notification of the kind {implementation}"),
            );
            continue;
        };
        let print = print_of(record);
        let here = |t| existing.iter().any(|n| n.id == t);
        match ctx.since(src, "notification", &id, &name, &print, here) {
            Since::Take => {}
            Since::Same(target) => {
                let renewed = renewed_sign_in(ctx, src, "notification", &id, record);
                if let Some((sign_in, current)) = renewed.zip(existing.iter().find(|n| n.id == target)) {
                    let filled = fill(app, &kind.id, &described(&kind.fields), &sign_in);
                    let mut settings = current.settings.as_object().cloned().unwrap_or_default();
                    settings.extend(filled.settings);
                    let input = Input {
                        name: current.name.clone(),
                        implementation: kind.id.clone(),
                        settings: Value::Object(settings),
                        triggers: current.triggers.clone(),
                        tags: current.tags.clone(),
                        media_types: None,
                    };
                    if !ctx.dry_run
                        && let Err(e) = service.update(target, input).await
                    {
                        ctx.tally.failed(&src.key, "notification", &name, e.to_string());
                        continue;
                    }
                    ctx.tally.updated(&src.key, "notification", format!("{name} (its sign-in)"));
                    remember_sign_in(ctx, src, ("notification", &id), target, record).await?;
                }
                continue;
            }
            Since::Removed => continue,
        }
        let source = v::settings_of(record);
        let mut filled = fill(app, &kind.id, &described(&kind.fields), &source);
        for field in &filled.masked {
            ctx.tally.masked(&src.key, format!("notification: {name}"), field.clone());
        }
        for (field, value, why) in &filled.unmapped {
            ctx.tally.unmapped(
                &src.key,
                format!("notification: {name}"),
                field.clone(),
                v::shown(field, value),
                why.clone(),
            );
        }
        let triggers = triggers_of(record, &Triggers::default());
        let tags = tags_for(ctx, src, record).await?;
        let tags = ctx.kept_tags(tags);
        let settings = Record { kind: &kind.id, source: &source, filled: &filled };
        let before = ctx.mapped(src, "notification", &id);
        let is_free = |n: &Here| {
            let has = |other: &String| *other != id && ctx.mapped(src, "notification", other) == Some(n.id);
            n.implementation.eq_ignore_ascii_case(&kind.id)
                && !given.contains(&n.id)
                && (before == Some(n.id) || !ids.iter().any(has))
        };
        let place = |n: &Here| same_place(&settings, &n.settings);
        // The same kind going elsewhere is another notification, whatever it is called.
        let fits = |n: &Here| {
            is_free(n) && place(n).unwrap_or_else(|| ctx.other_owners(src, "notification", n.id).is_empty())
        };
        // Two at one place that tell of the same titles would tell everything twice.
        let known = place_is_known(&settings);
        let repeats =
            |n: &Here| known && place(n) == Some(true) && n.tells_the_same(&triggers, &media) && is_free(n);
        // One follows its record when no other install has it, or all that do go to the new place.
        let follows = |n: &Here| {
            is_free(n) && place(n) == Some(false) && all_go_there(ctx, src, all, kind, &settings, n.id)
        };
        let numbered = format!("{} (", name.to_lowercase());
        let mut current = before
            .and_then(|t| existing.iter().find(|n| n.id == t && fits(n)))
            .or_else(|| existing.iter().find(|n| n.name.eq_ignore_ascii_case(&name) && fits(n)))
            .or_else(|| existing.iter().find(|n| n.name.to_lowercase().starts_with(&numbered) && fits(n)))
            .or_else(|| existing.iter().find(|n| repeats(n)))
            .or_else(|| before.and_then(|t| existing.iter().find(|n| n.id == t && follows(n))))
            .cloned();
        // The one it was before, when nobody has it any more once this record is one with another.
        let joined_another = current.as_ref().filter(|n| before != Some(n.id));
        let unused = before
            .filter(|_| joined_another.is_some())
            .filter(|old| is_only_of(ctx, src, all, kind, (&id, &ids), *old));
        // What was switched on here in that one, and no install knows, goes along.
        let triggers = match unused.and_then(|old| existing.iter().find(|n| n.id == old)) {
            Some(old) => triggers_of(record, &old.triggers),
            None => triggers,
        };
        // One that goes elsewhere now does so for every install that has it.
        if let Some(current) = current.as_mut().filter(|n| same_place(&settings, &n.settings) == Some(false))
            && let Some(stored) = current.settings.as_object_mut()
        {
            let place = destination(&kind.id);
            let moved =
                filled.settings.iter().filter(|(key, _)| place.is_none_or(|p| p.contains(&key.as_str())));
            stored.extend(moved.map(|(key, value)| (key.clone(), value.clone())));
        }
        let new_name =
            free_name(|wanted| existing.iter().any(|n| n.name.eq_ignore_ascii_case(wanted)), &name, &src.key);
        let mark = ctx.tally.mark();
        if let Some(other) = current.as_ref().filter(|n| before != Some(n.id) && !n.is_called(&name)) {
            ctx.tally.unmapped(
                &src.key,
                format!("notification: {name}"),
                "name",
                Some(name.clone()),
                format!(
                    "it goes where the notification {} goes, so they are one here and nothing is told twice",
                    other.name
                ),
            );
        }
        if current.is_none() && new_name != name {
            ctx.tally.unmapped(
                &src.key,
                format!("notification: {name}"),
                "name",
                Some(new_name.clone()),
                "there is a notification of that name that goes elsewhere, so this one was added under this name",
            );
        }
        // One that was set up here by hand before a record joined it keeps what is on here.
        let mut by_hand = false;
        let mut silenced = false;
        let input = match &current {
            Some(current) => {
                let alone = ctx.other_owners(src, "notification", current.id).is_empty();
                let own = alone && before == Some(current.id);
                let joined = ctx.mapped(src, BY_HAND, &id) == Some(current.id);
                by_hand = alone && (!own || joined);
                // What the others say counts when each of them can say it, and nobody else has a say.
                let others = theirs(ctx, src, all, kind, current.id).filter(|_| {
                    before == Some(current.id)
                        && !joined
                        && ctx.other_owners(src, BY_HAND, current.id).is_empty()
                });
                let (settings, all_tags) = if own {
                    let mut settings = current.settings.as_object().cloned().unwrap_or_default();
                    settings.extend(filled.settings);
                    let mut all_tags = tags;
                    if by_hand {
                        all_tags.extend(&current.tags);
                    }
                    all_tags.sort_unstable();
                    all_tags.dedup();
                    (settings, all_tags)
                } else {
                    join(ctx, src, current, filled.settings, &tags, others.as_deref())
                };
                let was = current.triggers.clone();
                // One this install alone has announces what the install says, and no more.
                let follows = own && !by_hand;
                let (both, media_types) = if follows {
                    (triggers_of(record, &was), media.clone())
                } else {
                    let media = media_of_both((&was, &current.media_types), (&triggers, &media));
                    let both = match &others {
                        // On is what one of them has on, and what none knows is as it was.
                        Some(others) => {
                            let says = || std::iter::once(record).chain(others.iter().map(|o| o.record));
                            let known = says().fold(was.clone(), |here, r| triggers_of(r, &here));
                            says().fold(known, |all, r| either(&all, &triggers_of(r, &Triggers::default())))
                        }
                        None => either(&was, &triggers),
                    };
                    (both, media)
                };
                silenced = was.any() && !both.any();
                let still_on = only_on_in(&both, &triggers_of(record, &was));
                if before == Some(current.id) && !still_on.is_empty() {
                    ctx.tally.unmapped(
                        &src.key,
                        format!("notification: {name}"),
                        still_on.join(", "),
                        Some("false".into()),
                        "another install has this notification too, or it was set up here first, so this stays on",
                    );
                }
                if !follows && twice(&both) && !twice(&was) && !twice(&triggers) {
                    ctx.tally.unmapped(
                        &src.key,
                        format!("notification: {name}"),
                        "onDownload",
                        None,
                        "it now has both On Import and On Import Complete on, so an import is told once for each \
                         file and once more for the whole download; turn one of the two off",
                    );
                }
                Input {
                    name: current.name.clone(),
                    implementation: kind.id.clone(),
                    settings: Value::Object(settings),
                    media_types: Some(media_types),
                    triggers: both,
                    tags: all_tags,
                }
            }
            None => {
                // Which of Notifiarr's integrations hears of what is about no title.
                if kind.id == "Notifiarr" && app.media_type().is_some() {
                    filled.settings.insert("application".into(), json!(app.as_str()));
                }
                Input {
                    name: new_name,
                    implementation: kind.id.clone(),
                    settings: Value::Object(filled.settings),
                    triggers,
                    tags,
                    media_types: Some(media.clone()),
                }
            }
        };
        let told = match current.as_ref().filter(|_| unused.is_some()) {
            Some(other) => format!("{name} (one with {} from now on)", other.name),
            None if silenced => format!("{name} (switched off)"),
            None => name.clone(),
        };
        let target = current.as_ref().map(|n| n.id);
        let missing = match input.settings.as_object() {
            Some(settings) => {
                v::unfilled(kind.fields.iter().map(|f| f.key.as_str()), &filled.masked, settings)
            }
            None => Vec::new(),
        };
        if kind.id == SCRIPT_KIND
            && let Some(script) = v::s(&input.settings, "path").filter(|script| !script.is_empty())
            && !ctx.core.fs().exists(Path::new(&script)).await
        {
            ctx.tally.unmapped(
                &src.key,
                format!("notification: {name}"),
                "path",
                Some(script),
                "this script is not on this machine, so it is not run; give a folder mapping or change it in \
                 the settings of the notification",
            );
        }
        if ctx.dry_run {
            let stored = current.as_ref().map(|n| &n.settings);
            let check = |settings: &Value| {
                let settings = complete(&kind.fields, settings, stored).map_err(|p| p.to_string())?;
                let rules = targets::find(&kind.id).map(|k| (k.validate)(&settings)).unwrap_or_default();
                let broken: Vec<String> = rules.iter().map(|(key, why)| format!("{key} {why}")).collect();
                if broken.is_empty() { Ok(()) } else { Err(broken.join("; ")) }
            };
            if let Some(why) = refusal(&input.settings, &missing, check) {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "notification", &name, why);
                continue;
            }
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "notification");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "notification");
                    ctx.placeholder()
                }
            };
            given.insert(stand_in);
            ctx.remember_as(src, "notification", &id, stand_in, &told, &print).await?;
            if by_hand {
                ctx.remember(src, BY_HAND, &id, stand_in).await?;
            }
            existing.retain(|n| n.id != stand_in);
            existing.push(Here {
                id: stand_in,
                name: input.name,
                implementation: input.implementation,
                settings: input.settings,
                triggers: input.triggers,
                tags: input.tags,
                media_types: input.media_types.unwrap_or_default(),
            });
            if let Some(old) = before.filter(|old| *old != stand_in) {
                leave(ctx, src, &service, &mut existing, old, &media, unused.is_some()).await;
            }
            continue;
        }
        let mut unfinished = false;
        let mut outcome = match target {
            Some(t) => service.update(t, input.clone()).await,
            None => service.create(input.clone()).await,
        };
        if outcome.is_err() && !missing.is_empty() {
            outcome = save_unfinished_notification(ctx, &service, target, input, &missing).await;
            unfinished = true;
        }
        match outcome {
            Ok(view) => {
                if target.is_none() {
                    ctx.tally.imported(&src.key, "notification");
                } else {
                    ctx.tally.merged(&src.key, "notification");
                }
                if unfinished {
                    for key in &missing {
                        ctx.tally.unmapped(
                            &src.key,
                            format!("notification: {name}"),
                            key.clone(),
                            None,
                            "the source kept it back, so nothing can be sent until it is entered",
                        );
                    }
                }
                given.insert(view.id);
                ctx.remember_as(src, "notification", &id, view.id, &told, &print).await?;
                if by_hand {
                    ctx.remember(src, BY_HAND, &id, view.id).await?;
                }
                remember_sign_in(ctx, src, ("notification", &id), view.id, record).await?;
                existing.retain(|n| n.id != view.id);
                existing.push(service.store().get(view.id).await?.into());
                if let Some(old) = before.filter(|old| *old != view.id) {
                    leave(ctx, src, &service, &mut existing, old, &media, unused.is_some()).await;
                }
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "notification", &name, e.to_string());
            }
        }
    }
    ctx.plan("notification", existing);
    Ok(())
}

fn monitor_of(app: SourceApp, record: &Value) -> Option<String> {
    let raw = v::get(record, "monitor").or_else(|| v::get(record, "shouldMonitor"))?;
    let text = match (app, raw) {
        (_, Value::String(s)) => s.clone(),
        (SourceApp::Radarr, other) => ["movieOnly", "movieAndCollection", "none"]
            .get(usize::try_from(v::as_i64(other)?).ok()?)?
            .to_string(),
        (SourceApp::Sonarr, other) => [
            "unknown",
            "all",
            "future",
            "missing",
            "existing",
            "firstSeason",
            "lastSeason",
            "latestSeason",
            "pilot",
            "recent",
            "monitorSpecials",
            "unmonitorSpecials",
            "none",
            "skip",
        ]
        .get(usize::try_from(v::as_i64(other)?).ok()?)?
        .to_string(),
        (SourceApp::Lidarr, other) => ["none", "specificAlbum", "entireArtist"]
            .get(usize::try_from(v::as_i64(other)?).ok()?)?
            .to_string(),
        (_, Value::Bool(true)) => "all".into(),
        (_, Value::Bool(false)) => "none".into(),
        _ => return None,
    };
    Some(match (app, text.as_str()) {
        (SourceApp::Lidarr, "entireArtist") => "all".into(),
        (SourceApp::Sonarr, "latestSeason") => "lastSeason".into(),
        _ => text,
    })
}

pub fn availability(value: &Value) -> Option<&'static str> {
    match value {
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "announced" | "tba" => Some("announced"),
            "incinemas" => Some("inCinemas"),
            "released" | "predb" => Some("released"),
            _ => None,
        },
        other => match v::as_i64(other)? {
            0 | 1 => Some("announced"),
            2 => Some("inCinemas"),
            _ => Some("released"),
        },
    }
}

/// Stores a list that does not pass its checks without a secret the source kept back:
/// checked with something in its place, stored without it and, when new, switched off.
async fn save_unfinished_list(
    ctx: &Ctx,
    service: &ImportLists,
    target: Option<&ListView>,
    mut input: ListInput,
    missing: &[String],
) -> mediarr_importlists::Result<ListView> {
    input.enabled = target.is_some_and(|l| l.enabled);
    input.enable_auto = target.is_some_and(|l| l.enable_auto);
    let mut checked = input.clone();
    v::put(&mut checked.settings, missing, v::STAND_IN);
    let id = match target {
        Some(l) => service.update(l.id, checked).await?.id,
        None => service.create(checked).await?.id,
    };
    let store = ListStore::new(ctx.core.db().clone());
    let row = store.get(id).await?.row;
    let before = row.settings;
    let mut settings = before.clone();
    v::put(&mut settings, missing, "");
    let stored =
        CheckedList { name: row.name, settings, monitor: row.monitor, version_data: row.version_data };
    store.update(id, &input, stored, &before).await?;
    let view = service.list(id).await?;
    ctx.core.events().publish("importList", Action::Updated, Some(id), &view);
    Ok(view)
}

/// Reports what a list of Lidarr says about the artists it adds that Mediarr's lists have no
/// setting for.
async fn report_list_options(ctx: &mut Ctx, src: &SourceData, record: &Value, name: &str) -> Result<()> {
    let area = format!("import list: {name}");
    if v::flag(record, "shouldMonitorExisting") {
        ctx.tally.unmapped(
            &src.key,
            area.clone(),
            "shouldMonitorExisting",
            Some("true".into()),
            "Mediarr's lists leave artists that are in the library as they are",
        );
    }
    let Some(wanted) = v::i(record, "metadataProfileId").filter(|p| *p > 0) else { return Ok(()) };
    let default = MetadataProfiles::new(ctx.core.clone()).default_profile().await?;
    if ctx.mapped(src, "metadataProfile", &wanted.to_string()) != Some(default.id) {
        let named = src.list("metadataProfile").iter().find(|p| v::i(p, "id") == Some(wanted));
        ctx.tally.unmapped(
            &src.key,
            area,
            "metadataProfileId",
            Some(named.map_or_else(|| wanted.to_string(), v::name_of)),
            format!("artists a list adds get the default metadata profile, {}", default.name),
        );
    }
    Ok(())
}

/// An import list that is there, or that a dry run would have stored.
#[derive(Debug, Clone)]
struct HereList {
    id: i64,
    name: String,
    media_type: String,
    implementation: String,
    monitor: String,
    search_on_add: bool,
    root_folder_id: Option<i64>,
    profile_id: Option<i64>,
    version_data: Value,
    settings: Value,
    tags: Vec<i64>,
    /// The list as it is stored; none for one only planned.
    stored: Option<ListView>,
}

impl From<ListView> for HereList {
    fn from(view: ListView) -> Self {
        HereList {
            id: view.id,
            name: view.name.clone(),
            media_type: view.media_type.clone(),
            implementation: view.implementation.clone(),
            monitor: view.monitor.clone(),
            search_on_add: view.search_on_add,
            root_folder_id: view.root_folder_id,
            profile_id: view.profile_id,
            version_data: view.version_data.clone(),
            settings: view.settings.clone(),
            tags: view.tags.clone(),
            stored: Some(view),
        }
    }
}

/// Whether a list here lists the same and adds it the same way. Whether it is switched on is
/// not looked at, and neither is a secret, which is only shown masked.
fn says_the_same(here: &HereList, input: &ListInput) -> bool {
    let holds = |stored: &Value, given: &Value| {
        given.as_object().is_none_or(|given| {
            given.iter().all(|(key, value)| {
                let old = stored.get(key).cloned().unwrap_or(Value::Null);
                v::is_masked(&old) || v::comparable(&old) == v::comparable(value)
            })
        })
    };
    let tags = |list: &[i64]| -> BTreeSet<i64> { list.iter().copied().collect() };
    input.monitor.as_ref().is_none_or(|m| *m == here.monitor)
        && here.search_on_add == input.search_on_add
        && input.root_folder_id.is_none_or(|root| here.root_folder_id == Some(root))
        && input.profile_id.is_none_or(|profile| here.profile_id == Some(profile))
        && holds(&here.version_data, &input.version_data)
        && holds(&here.settings, &input.settings)
        && tags(&here.tags) == tags(&input.tags)
}

/// The root folder an import list of an install adds to, when it is here.
async fn list_root(ctx: &Ctx, roots: &[RootFolder], media_type: &str, record: &Value) -> Option<i64> {
    let path = v::s(record, "rootFolderPath").unwrap_or_default();
    root_at(ctx, roots, media_type, &path).await.filter(|r| r.media_type == media_type).map(|r| r.id)
}

/// Whether an import list of an install adds by itself.
fn adds_alone(record: &Value) -> bool {
    v::b(record, "enableAutomaticAdd").or_else(|| v::b(record, "enableAuto")).unwrap_or(true)
}

/// The quality profile an import list of an install adds with, by its id there.
fn list_profile(record: &Value) -> Option<i64> {
    v::i(record, "qualityProfileId").or_else(|| v::i(record, "profileId"))
}

/// What a list came over without, as it is remembered: the root folder it was given in place of
/// its own (0 for none, when it was also kept from adding by itself), and whether it was
/// without its quality profile.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Without {
    root: Option<i64>,
    profile: bool,
}

impl Without {
    fn read(text: Option<&str>) -> Self {
        let parts = || text.unwrap_or_default().split(',');
        Self {
            root: parts().find_map(|part| part.strip_prefix("root=")?.parse().ok()),
            profile: parts().any(|part| part == "profile"),
        }
    }

    /// The fingerprint `print` with this noted in it.
    fn noted_in(self, print: &str) -> String {
        let root = self.root.map(|root| format!("root={root}"));
        let parts: Vec<String> = root.into_iter().chain(self.profile.then(|| "profile".into())).collect();
        if parts.is_empty() { print.to_string() } else { lacking(print, parts.join(",")) }
    }
}

/// The fingerprint of an import list.
fn list_print(src: &SourceData, record: &Value) -> String {
    let named = [
        "name",
        "implementation",
        "enabled",
        "enable",
        "enableAutomaticAdd",
        "enableAuto",
        "monitor",
        "shouldMonitor",
        "shouldMonitorExisting",
        "monitorNewItems",
        "searchOnAdd",
        "searchForMissingEpisodes",
        "shouldSearch",
        "rootFolderPath",
        "qualityProfileId",
        "profileId",
        "metadataProfileId",
        "minimumAvailability",
        "seasonFolder",
        "seriesType",
    ];
    print::provider(src, record, &named)
}

pub async fn import_lists(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let (Some(app), Some(media_type)) = (src.app, src.app.and_then(|a| a.media_type())) else {
        return Ok(());
    };
    let records = src.list("importList");
    ctx.tally.found(&src.key, "importList", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = lists(ctx)?;
    let schema = service.schema();
    let monitor_options: Vec<String> = schema
        .media_types
        .iter()
        .find(|m| m.id == media_type)
        .map(|m| m.monitor_options.iter().map(|o| o.value.clone()).collect())
        .unwrap_or_default();
    let roots = root_folders_here(ctx).await?;
    let mut existing: Vec<HereList> = match ctx.planned("importList") {
        Some(here) => here,
        None => service.lists().await?.into_iter().map(HereList::from).collect(),
    };
    // The lists that are taken by records of this install, those it has not changed first.
    let mut given: HashSet<i64> = records
        .iter()
        .filter_map(|r| ctx.same(src, "importList", &v::source_id(r)?, &list_print(src, r)))
        .collect();
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let implementation = v::text(record, "implementation");
        let Some(kind) = schema.kinds.iter().find(|k| k.id.eq_ignore_ascii_case(&implementation)) else {
            ctx.tally.skipped(
                &src.key,
                "importList",
                &name,
                format!("Mediarr has no import list of the kind {implementation}"),
            );
            continue;
        };
        if !kind.media_types.iter().any(|m| m == media_type) {
            ctx.tally.skipped(
                &src.key,
                "importList",
                &name,
                format!("Mediarr's {} lists do not add {media_type} titles", kind.name),
            );
            continue;
        }
        let print = list_print(src, record);
        let here = |t| existing.iter().any(|l| l.id == t);
        match ctx.since(src, "importList", &id, &name, &print, here) {
            Since::Take => {}
            Since::Same(target) => {
                let current = existing.iter().find(|l| l.id == target).and_then(|l| l.stored.clone());
                let Some(current) = current else { continue };
                let mut input = ListInput {
                    name: current.name.clone(),
                    implementation: current.implementation.clone(),
                    media_type: current.media_type.clone(),
                    enabled: current.enabled,
                    enable_auto: current.enable_auto,
                    monitor: Some(current.monitor.clone()),
                    search_on_add: current.search_on_add,
                    root_folder_id: current.root_folder_id,
                    profile_id: current.profile_id,
                    version_data: current.version_data.clone(),
                    settings: current.settings.clone(),
                    tags: current.tags.clone(),
                };
                let mut news = Vec::new();
                let renewed = renewed_sign_in(ctx, src, "importList", &id, record);
                if let Some(sign_in) = &renewed {
                    let filled = fill(app, &kind.id, &described(&kind.fields), sign_in);
                    let mut settings = current.settings.as_object().cloned().unwrap_or_default();
                    settings.extend(filled.settings);
                    input.settings = Value::Object(settings);
                    news.push("its sign-in");
                }
                // What was not here when the list came over, unless something else was chosen for
                // it here since.
                let before = Without::read(ctx.lacks(src, "importList", &id));
                let mut without = before;
                if let Some(given) = before.root {
                    let own = list_root(ctx, &roots, media_type, record).await;
                    if current.root_folder_id.unwrap_or_default() != given {
                        without.root = None;
                    } else if own.is_some() {
                        without.root = None;
                        input.root_folder_id = own;
                        input.enable_auto |= given == 0 && adds_alone(record);
                        news.push("its root folder");
                    }
                }
                let profile =
                    late_profile(ctx, src, list_profile(record), current.profile_id, before.profile);
                if let Some(profile) = profile {
                    input.profile_id = Some(profile);
                    news.push("its quality profile");
                }
                without.profile &= input.profile_id.is_none();
                if !news.is_empty() {
                    if !ctx.dry_run
                        && let Err(e) = service.update(target, input).await
                    {
                        ctx.tally.failed(&src.key, "importList", &name, e.to_string());
                        continue;
                    }
                    ctx.tally.updated(&src.key, "importList", format!("{name} ({})", news.join(", ")));
                }
                if without != before {
                    let print = without.noted_in(&print);
                    ctx.remember_quietly(src, "importList", &id, target, &print).await?;
                }
                if renewed.is_some() {
                    remember_sign_in(ctx, src, ("importList", &id), target, record).await?;
                }
                continue;
            }
            Since::Removed => continue,
        }
        let filled = fill(app, &kind.id, &described(&kind.fields), &v::settings_of(record));
        for field in &filled.masked {
            ctx.tally.masked(&src.key, format!("import list: {name}"), field.clone());
        }
        for (field, value, why) in &filled.unmapped {
            ctx.tally.unmapped(
                &src.key,
                format!("import list: {name}"),
                field.clone(),
                v::shown(field, value),
                why.clone(),
            );
        }
        let mark = ctx.tally.mark();
        let monitor = monitor_of(app, record);
        let monitor = match monitor {
            Some(m) if monitor_options.contains(&m) => Some(m),
            Some(m) => {
                ctx.tally.unmapped(
                    &src.key,
                    format!("import list: {name}"),
                    "monitor",
                    Some(m),
                    "Mediarr has no such way to monitor what a list adds; the default was used",
                );
                None
            }
            None => None,
        };
        let root_path = v::s(record, "rootFolderPath").unwrap_or_default();
        let root = list_root(ctx, &roots, media_type, record).await;
        let wanted = list_profile(record).filter(|p| *p > 0);
        let profile = wanted.and_then(|p| ctx.mapped(src, "qualityProfile", &p.to_string()));
        let mut without = Without { root: None, profile: wanted.is_some() && profile.is_none() };
        let mut version_data = Map::new();
        if let Some(a) = v::get(record, "minimumAvailability").and_then(availability) {
            version_data.insert("minimumAvailability".into(), json!(a));
        }
        if let Some(season_folder) = v::b(record, "seasonFolder") {
            version_data.insert("seasonFolder".into(), json!(season_folder));
        }
        let new_items: &[&str] = match app {
            SourceApp::Sonarr => &["all", "none"],
            SourceApp::Lidarr => &["all", "none", "new"],
            _ => &[],
        };
        if let Some(new) = int_choice(v::get(record, "monitorNewItems"), new_items) {
            version_data.insert("monitorNewItems".into(), json!(new));
        }
        if app == SourceApp::Lidarr {
            report_list_options(ctx, src, record, &name).await?;
        }
        if app == SourceApp::Sonarr
            && let Some(kind) = int_choice(v::get(record, "seriesType"), &["standard", "daily", "anime"])
        {
            version_data.insert("seriesType".into(), json!(kind));
        }
        let tags = tags_for(ctx, src, record).await?;
        let mut input = ListInput {
            name: name.clone(),
            implementation: kind.id.clone(),
            media_type: media_type.to_string(),
            enabled: v::b(record, "enabled").or_else(|| v::b(record, "enable")).unwrap_or(true),
            enable_auto: adds_alone(record),
            monitor,
            search_on_add: v::flag(record, "searchOnAdd")
                || v::flag(record, "searchForMissingEpisodes")
                || v::flag(record, "shouldSearch"),
            root_folder_id: root,
            profile_id: profile,
            version_data: Value::Object(version_data),
            settings: Value::Object(filled.settings.clone()),
            tags: ctx.kept_tags(tags),
        };
        let alike: Vec<HereList> = existing
            .iter()
            .filter(|l| l.media_type == media_type && l.implementation == kind.id && !given.contains(&l.id))
            .cloned()
            .collect();
        let current = counterpart(
            ctx,
            src,
            ("importList", &id),
            &name,
            &alike,
            |l| (l.id, l.name.as_str()),
            |l| says_the_same(l, &input),
        );
        let target = current.map(|l| l.id);
        // Lists of one name are told apart by it, whatever their media type.
        input.name = name_for(current.map(|l| l.name.as_str()), &name, &src.key, |wanted| {
            existing.iter().any(|l| l.name.eq_ignore_ascii_case(wanted))
        });
        if current.is_none() && input.name != name {
            ctx.tally.unmapped(
                &src.key,
                format!("import list: {name}"),
                "name",
                Some(input.name.clone()),
                "there is another import list of that name, so this one was added under this name",
            );
        }
        // One another install set up the same way stays as that one has it.
        if let Some(shared) = target.filter(|t| !ctx.other_owners(src, "importList", *t).is_empty()) {
            ctx.tally.merged(&src.key, "importList");
            given.insert(shared);
            ctx.remember_as(src, "importList", &id, shared, &name, &print).await?;
            continue;
        }
        // A list cannot add without a folder to add to. One whose folder is not here keeps
        // the folder it has, else takes the media type's first; with none it adds nothing.
        if input.root_folder_id.is_none() {
            let kept = current.and_then(|l| l.root_folder_id);
            let first = roots.iter().find(|r| r.media_type == media_type);
            input.root_folder_id = kept.or_else(|| first.map(|r| r.id));
            if !root_path.is_empty() && kept.is_none() {
                without.root = Some(input.root_folder_id.unwrap_or_default());
                let why = match first {
                    Some(first) => {
                        format!(
                            "no root folder of Mediarr is at this path, so the list adds to {}",
                            first.path
                        )
                    }
                    None => {
                        "no root folder of Mediarr is at this path, and there is no other for the list to use"
                            .to_string()
                    }
                };
                ctx.tally.unmapped(
                    &src.key,
                    format!("import list: {name}"),
                    "rootFolderPath",
                    Some(root_path.clone()),
                    why,
                );
            }
            if input.root_folder_id.is_none() && input.enable_auto {
                input.enable_auto = false;
                ctx.tally.unmapped(
                    &src.key,
                    format!("import list: {name}"),
                    "enableAutomaticAdd",
                    Some("true".into()),
                    "it has no root folder here, so it was saved without adding by itself; choose a folder and \
                     switch automatic add on",
                );
            }
        }
        // What the list has already counts: a change keeps the settings it is not sent.
        let mut settings = current.and_then(|l| l.settings.as_object().cloned()).unwrap_or_default();
        if let Value::Object(given) = &input.settings {
            settings.extend(given.clone());
        }
        let missing = v::unfilled(kind.fields.iter().map(|f| f.key.as_str()), &filled.masked, &settings);
        if ctx.dry_run {
            let stored = current.map(|l| &l.settings);
            let check = |settings: &Value| match kinds::find(&kind.id) {
                Some(rules) => check_settings(&rules, &kind.fields, settings, stored)
                    .map(|_| ())
                    .map_err(|e| e.to_string()),
                None => Ok(()),
            };
            if let Some(why) = refusal(&input.settings, &missing, check) {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "importList", &name, why);
                continue;
            }
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "importList");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "importList");
                    ctx.placeholder()
                }
            };
            given.insert(stand_in);
            let print = without.noted_in(&print);
            ctx.remember_as(src, "importList", &id, stand_in, &name, &print).await?;
            existing.retain(|l| l.id != stand_in);
            existing.push(HereList {
                id: stand_in,
                name: input.name,
                media_type: input.media_type,
                implementation: input.implementation,
                monitor: input.monitor.unwrap_or_default(),
                search_on_add: input.search_on_add,
                root_folder_id: input.root_folder_id,
                profile_id: input.profile_id,
                version_data: input.version_data,
                settings: input.settings,
                tags: input.tags,
                stored: None,
            });
            continue;
        }
        let current = current.and_then(|l| l.stored.clone());
        let mut unfinished = false;
        let mut outcome = match target {
            Some(t) => service.update(t, input.clone()).await,
            None => service.create(input.clone()).await,
        };
        if outcome.is_err() && !missing.is_empty() {
            outcome = save_unfinished_list(ctx, &service, current.as_ref(), input, &missing).await;
            unfinished = true;
        }
        match outcome {
            Ok(view) => {
                if target.is_none() {
                    ctx.tally.imported(&src.key, "importList");
                } else {
                    ctx.tally.merged(&src.key, "importList");
                }
                if unfinished && !view.enabled {
                    for key in &missing {
                        ctx.tally.unmapped(
                            &src.key,
                            format!("import list: {name}"),
                            key.clone(),
                            None,
                            "the source kept it back, so the list was saved switched off; enter it and \
                             switch the list on",
                        );
                    }
                }
                given.insert(view.id);
                let print = without.noted_in(&print);
                ctx.remember_as(src, "importList", &id, view.id, &name, &print).await?;
                remember_sign_in(ctx, src, ("importList", &id), view.id, record).await?;
                existing.retain(|l| l.id != view.id);
                existing.push(view.into());
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "importList", &name, e.to_string());
            }
        }
    }
    ctx.plan("importList", existing);
    Ok(())
}

pub async fn exclusions(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let (Some(app), Some(media_type)) = (src.app, src.app.and_then(|a| a.media_type())) else {
        return Ok(());
    };
    let records = src.list("importListExclusion");
    ctx.tally.found(&src.key, "importListExclusion", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = lists(ctx)?;
    let here: HashSet<i64> =
        service.exclusions().all(Some(media_type)).await?.into_iter().map(|e| e.id).collect();
    for (n, record) in records.iter().enumerate() {
        let id = v::source_id(record).unwrap_or_else(|| format!("n{n}"));
        let mut links = BTreeMap::new();
        let title = match app {
            SourceApp::Radarr => {
                if let Some(tmdb) = v::i(record, "tmdbId").filter(|i| *i > 0) {
                    links.insert("tmdb".to_string(), tmdb.to_string());
                }
                v::s(record, "movieTitle").or_else(|| v::s(record, "title"))
            }
            SourceApp::Sonarr => {
                if let Some(tvdb) = v::i(record, "tvdbId").filter(|i| *i > 0) {
                    links.insert("tvdb".to_string(), tvdb.to_string());
                }
                v::s(record, "title")
            }
            _ => {
                if let Some(mbid) = v::s(record, "foreignId").filter(|s| !s.is_empty()) {
                    links.insert("musicbrainz".to_string(), mbid);
                }
                v::s(record, "artistName").or_else(|| v::s(record, "name"))
            }
        }
        .unwrap_or_default();
        if links.is_empty() {
            ctx.tally.skipped(
                &src.key,
                "importListExclusion",
                &title,
                "it has no identifier Mediarr knows titles by",
            );
            continue;
        }
        let print = print::of(&json!(links));
        if ctx.since(src, "importListExclusion", &id, &title, &print, |t| here.contains(&t)) != Since::Take {
            continue;
        }
        let before = ctx
            .mapped(src, "importListExclusion", &id)
            .filter(|_| !ctx.changed(src, "importListExclusion", &id, &print))
            .filter(|t| !ctx.overwrite || here.contains(t));
        if let Some(target) = before {
            ctx.tally.merged(&src.key, "importListExclusion");
            ctx.remember_as(src, "importListExclusion", &id, target, &title, &print).await?;
            continue;
        }
        // One that is there already, such as another install's, is not added a second time.
        let sort = format!("exclusion:{media_type}");
        let known: Vec<String> = links.iter().map(|(from, link)| format!("{from}={link}")).collect();
        let excluded = service.is_excluded(media_type, &links).await.unwrap_or(false)
            || known.iter().any(|link| ctx.planned_named(&sort, link).is_some());
        if ctx.dry_run {
            if excluded {
                ctx.tally.merged(&src.key, "importListExclusion");
            } else {
                ctx.tally.imported(&src.key, "importListExclusion");
            }
            let stand_in = ctx.placeholder();
            ctx.remember_as(src, "importListExclusion", &id, stand_in, &title, &print).await?;
            for link in &known {
                ctx.plan_name(&sort, link, stand_in);
            }
            continue;
        }
        let year = v::i32_of(record, "movieYear").or_else(|| v::i32_of(record, "year")).filter(|y| *y > 0);
        let input = ExclusionInput { media_type: media_type.to_string(), links, title: title.clone(), year };
        match service.exclusions().add(input).await {
            Ok(view) => {
                if excluded {
                    ctx.tally.merged(&src.key, "importListExclusion");
                } else {
                    ctx.tally.imported(&src.key, "importListExclusion");
                }
                ctx.remember_as(src, "importListExclusion", &id, view.id, &title, &print).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "importListExclusion", &title, e.to_string()),
        }
    }
    Ok(())
}
