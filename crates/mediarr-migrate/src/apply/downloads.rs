//! Download clients and remote path mappings.
//!
//! A client that Radarr, Sonarr and Lidarr each point at (the same kind, host and port, for
//! titles with the same tags) is one client in Mediarr, with a category for each media type:
//! the clients are merged, and each install fills in the settings of its own media type. The
//! other settings are those of the first install; what of the others was not taken is
//! reported. Two clients of one install stay two, also when both are the same program, and so
//! do those of two installs for titles with different tags: when they are one client here, the
//! first install keeps it.

use std::collections::HashSet;
use std::path::Path;
use std::sync::Arc;

use mediarr_core::events::Action;
use mediarr_core::{Error, Result};
use mediarr_downloads::Downloads;
use mediarr_downloads::fields::{Field, FieldKind};
use mediarr_downloads::mappings::RemotePathMappingInput;
use mediarr_downloads::paths::{self, RemotePathMapping};
use mediarr_downloads::store::{
    Checked, DownloadClientHealth, DownloadClientInput, DownloadClientKind, DownloadClientView, Store,
};
use serde_json::{Map, Value, json};

use super::basics::{tags_for, tags_of};
use super::fields::{Numbered, numbered};
use super::{free_name, rank};
use crate::ctx::{Ctx, Since};
use crate::model::SourceApp;
use crate::paths::CLIENT_FOLDERS;
use crate::print;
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

/// Gives settings that are called or written otherwise at the installs the name and form they
/// have here.
fn renamed(app: SourceApp, kind: &str, settings: &mut Map<String, Value>) {
    let mut take = |name: &str| {
        let key = settings.keys().find(|k| k.eq_ignore_ascii_case(name)).cloned()?;
        settings.remove(&key)
    };
    match kind {
        // That is how they spell it.
        "utorrent" => {
            if let Some(state) = take("intialState") {
                settings.insert("initialState".into(), state);
            }
        }
        // What a torrent is tagged with is a list of numbers there and a switch each here.
        "flood" => {
            let Some(Value::Array(tags)) = take("additionalTags") else { return };
            let names: &[&str] = match app {
                SourceApp::Lidarr => &["artist", "quality", "releaseGroup", "year", "indexer"],
                SourceApp::Sonarr => {
                    &["titleSlug", "quality", "languages", "releaseGroup", "year", "indexer", "network"]
                }
                _ => &["collection", "quality", "languages", "releaseGroup", "year", "indexer", "studio"],
            };
            let mut left = Vec::new();
            for tag in tags {
                let name = v::as_i64(&tag).and_then(|n| names.get(usize::try_from(n).ok()?));
                match name {
                    Some(&"quality") => settings.insert("tagQuality".into(), json!(true)),
                    Some(&"languages") => settings.insert("tagLanguages".into(), json!(true)),
                    Some(&"indexer") => settings.insert("tagIndexer".into(), json!(true)),
                    Some(name) => {
                        left.push(json!(name));
                        None
                    }
                    None => {
                        left.push(tag);
                        None
                    }
                };
            }
            if !left.is_empty() {
                settings.insert("additionalTags".into(), Value::Array(left));
            }
        }
        _ => {}
    }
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

fn same_tags(a: &[i64], b: &[i64]) -> bool {
    a.len() == b.len() && a.iter().all(|t| b.contains(t))
}

/// The names of a record's tags at its install.
fn labels_of(src: &SourceData, record: &Value) -> String {
    let ids = v::ids(record, "tags");
    let tags = src.list("tag").iter().filter(|t| v::i(t, "id").is_some_and(|id| ids.contains(&id)));
    tags.map(|t| v::text(t, "label")).collect::<Vec<_>>().join(", ")
}

/// The records of the install besides the one with this id that became the client `target`.
fn others_that_became<'a>(
    ctx: &'a Ctx,
    src: &'a SourceData,
    records: &'a [&'a Value],
    id: &'a str,
    target: i64,
) -> impl Iterator<Item = &'a Value> {
    records.iter().copied().filter(move |r| {
        v::source_id(r)
            .is_some_and(|other| other != id && ctx.mapped(src, "downloadClient", &other) == Some(target))
    })
}

/// A record of another install of the run that is the same client here.
struct Sharer {
    app: SourceApp,
    instance: String,
    tags: Vec<i64>,
    enable: bool,
    place: (String, i64),
}

impl Sharer {
    fn is_of(&self, app: SourceApp, instance: &str) -> bool {
        self.app == app && self.instance == instance
    }
}

/// The records of the other installs of the run that became the client `target`.
fn sharers(ctx: &Ctx, src: &SourceData, all: &[&SourceData], target: i64) -> Vec<Sharer> {
    let behind = ctx.others_behind(src, "downloadClient", target).into_iter();
    behind
        .filter_map(|(app, instance, id)| {
            let of = all.iter().find(|s| s.app == Some(app) && s.instance == instance)?;
            let mut records = of.list("downloadClient").iter();
            let record = records.find(|r| v::source_id(r).as_deref() == Some(id.as_str()))?;
            Some(Sharer {
                app,
                instance,
                tags: tags_of(ctx, of, record),
                enable: enabled_at(record),
                place: place(&Value::Object(v::settings_of(record))),
            })
        })
        .collect()
}

/// The media type an application's settings of a client are for.
fn scope_of(app: SourceApp) -> &'static str {
    app.media_type().unwrap_or("other")
}

/// Puts what a client says for the media types `scopes` back to what is usual for its kind.
fn as_usual(kind: &DownloadClientKind, settings: &mut Value, scopes: &[&str]) {
    for field in kind.fields.iter().filter(|f| f.per_media) {
        let Some(per) = settings.get_mut(&field.key).and_then(Value::as_object_mut) else { continue };
        for scope in scopes {
            match field.default.get(*scope) {
                Some(usual) => per.insert((*scope).to_string(), usual.clone()),
                None => per.remove(*scope),
            };
        }
    }
}

/// Tags as the report shows them.
fn shown_tags(labels: &str) -> &str {
    if labels.is_empty() { "no tags" } else { labels }
}

fn enabled_at(record: &Value) -> bool {
    v::b(record, "enable").unwrap_or(true)
}

fn priority_of(record: &Value) -> i32 {
    v::i32_of(record, "priority").unwrap_or(1).clamp(1, 50)
}

/// Which settings of a client that is there already a record may change; the others it only
/// fills in where they are empty.
#[derive(Debug, Clone, Copy)]
struct Say {
    everything: bool,
    /// Those of the install's own media type.
    own_media: bool,
    /// Only where the media type's setting is still the usual one of its kind.
    usual_media: bool,
}

/// A setting that was not taken: its key, the record's value and the one that stays.
type Left = (String, Value, Value);

/// What is remembered of a record whose client was found by its name alone: it keeps the
/// connection it has here, on every later run too.
const BY_NAME: &str = "downloadClientByName";

/// The settings of a client as it is with those of a record filled in. Mediarr keeps a secret
/// it is sent masked.
fn merged(
    kind: &DownloadClientKind,
    current: &Value,
    mine: Map<String, Value>,
    say: Say,
    left: &mut Vec<Left>,
) -> Map<String, Value> {
    let mut out = current.as_object().cloned().unwrap_or_default();
    let mut keep = |key: &str, value: Value, have: &Value| {
        if *have != value && !v::is_masked(have) {
            left.push((key.to_string(), value, have.clone()));
        }
    };
    for (key, value) in mine {
        match (out.get_mut(&key), value) {
            (Some(Value::Object(per)), Value::Object(mine)) => {
                let usual = kind.fields.iter().find(|f| f.key == key).map(|f| &f.default);
                for (scope, value) in mine {
                    let unset = say.usual_media && per.get(&scope) == usual.and_then(|u| u.get(&scope));
                    match per.get(&scope) {
                        Some(have) if !say.own_media && !unset => keep(&key, value, have),
                        _ => {
                            per.insert(scope, value);
                        }
                    }
                }
            }
            (Some(have), value) if !say.everything && !have.is_null() && *have != json!("") => {
                keep(&key, value, have);
            }
            (_, value) => {
                out.insert(key, value);
            }
        }
    }
    out
}

/// Gives a second client for the same program what the record says for its own media type for
/// every media type: with the usual categories for the others, both clients would list the
/// same downloads.
fn for_every_media(kind: &DownloadClientKind, scope: &str, settings: &mut Map<String, Value>) {
    for field in kind.fields.iter().filter(|f| f.per_media) {
        let Some(usual) = field.default.as_object() else { continue };
        let own = settings.get(&field.key).and_then(|per| per.get(scope)).or_else(|| usual.get(scope));
        if let Some(own) = own.cloned() {
            let per: Map<String, Value> = usual.keys().map(|s| (s.clone(), own.clone())).collect();
            settings.insert(field.key.clone(), Value::Object(per));
        }
    }
}

/// Stores a client that does not pass its checks without a secret the source kept back:
/// checked with something in its place, stored without it and, when new, switched off.
async fn save_unfinished(
    ctx: &Ctx,
    service: &Downloads,
    target: Option<&DownloadClientView>,
    mut input: DownloadClientInput,
    missing: &[String],
) -> mediarr_downloads::Result<DownloadClientView> {
    input.enable = target.is_some_and(|c| c.enable);
    let mut checked = input.clone();
    v::put(&mut checked.settings, missing, v::STAND_IN);
    let client = match target {
        Some(c) => service.update_client(c.id, checked).await?,
        None => service.create_client(checked).await?,
    };
    let store = Store::new(ctx.core.db().clone());
    let mut settings = store.get(client.id).await?.row.settings;
    v::put(&mut settings, missing, "");
    input.name = client.name.clone();
    store.update(client.id, &input, Checked { name: client.name, settings }).await?;
    let view = service.client(client.id).await?;
    ctx.core.events().publish("downloadClient", Action::Updated, Some(view.id), &view);
    Ok(view)
}

/// The client a dry run would have stored, as it would be given out: every setting at its
/// value or its default, passwords masked.
fn would_be(kind: &DownloadClientKind, id: i64, input: DownloadClientInput) -> DownloadClientView {
    let mut settings: Map<String, Value> =
        kind.fields.iter().map(|f| (f.key.clone(), f.default.clone())).collect();
    if let Value::Object(given) = input.settings {
        settings.extend(given);
    }
    for field in kind.fields.iter().filter(|f| matches!(f.kind, FieldKind::Password)) {
        if let Some(value) = settings.get_mut(&field.key)
            && value.as_str().is_some_and(|s| !s.is_empty())
        {
            *value = json!("********");
        }
    }
    let now = mediarr_db::now();
    DownloadClientView {
        id,
        name: input.name,
        implementation: input.implementation,
        implementation_name: kind.name.clone(),
        protocol: kind.protocol,
        enable: input.enable,
        priority: input.priority,
        remove_completed_downloads: input.remove_completed_downloads,
        remove_failed_downloads: input.remove_failed_downloads,
        settings: Value::Object(settings),
        tags: input.tags,
        health: DownloadClientHealth {
            failing_since: None,
            last_failure: None,
            disabled_till: None,
            last_error: None,
        },
        created_at: now,
        updated_at: now,
    }
}

/// Why the import would not store these settings: those of the client `target`, which has an id
/// below zero when only this dry run would have stored it, or those of a new one.
async fn refusal(
    service: &Downloads,
    mut input: DownloadClientInput,
    target: Option<i64>,
    missing: &[String],
) -> Option<String> {
    let stored = target.filter(|t| *t > 0);
    let why = service.check_client(&input, stored).await.err()?;
    // What the source kept back is stored empty, and what a dry run has of a secret is its mask:
    // neither is a reason, so both are tried with something in their place.
    let mut unknown = missing.to_vec();
    if let Some(settings) = input.settings.as_object() {
        unknown.extend(settings.iter().filter(|(_, value)| v::is_masked(value)).map(|(key, _)| key.clone()));
    }
    if unknown.is_empty() {
        return Some(why.to_string());
    }
    v::put(&mut input.settings, &unknown, v::STAND_IN);
    service.check_client(&input, stored).await.err().map(|e| e.to_string())
}

/// Reports the clients of other installs of the run that Mediarr uses for the media type of
/// `src` as well, although no install of that media type has them.
pub async fn report_wider_clients(ctx: &mut Ctx, src: &SourceData, all: &[&SourceData]) -> Result<()> {
    let Some(app) = src.app else { return Ok(()) };
    // Said once for each media type.
    let same_media = |s: &&&SourceData| s.app.is_some_and(|a| scope_of(a) == scope_of(app));
    if all.iter().find(same_media).is_none_or(|first| first.key != src.key) {
        return Ok(());
    }
    // Whether it is on there: here it can be off only because its key was not given out.
    let became = |s: &SourceData| -> Vec<i64> {
        let used = s.list("downloadClient").iter().filter(|c| v::flag(c, "enable"));
        used.filter_map(|c| ctx.mapped(s, "downloadClient", &v::source_id(c)?)).collect()
    };
    let used: HashSet<i64> = all.iter().filter(same_media).flat_map(|s| became(s)).collect();
    let others: HashSet<i64> = all.iter().filter(|s| !same_media(s)).flat_map(|s| became(s)).collect();
    let service = downloads(ctx)?;
    let kinds = service.kinds();
    let mut clients: Vec<DownloadClientView> = match ctx.planned("downloadClient") {
        Some(clients) => clients,
        None => service.clients().await?,
    };
    clients.sort_by_key(|c| c.name.to_lowercase());
    for client in clients.iter().filter(|c| others.contains(&c.id) && !used.contains(&c.id)) {
        // One with tags takes the downloads of titles with these tags alone.
        if !client.tags.is_empty() {
            continue;
        }
        // What a dry run would have stored lacks what is usual for the kind.
        let field = kinds
            .iter()
            .find(|k| k.id == client.implementation)
            .and_then(|k| k.fields.iter().find(|f| f.key == "category"));
        let category = client
            .settings
            .get("category")
            .and_then(|c| c.get(scope_of(app)))
            .or_else(|| field?.default.get(scope_of(app)));
        let category = category.and_then(Value::as_str).filter(|c| !c.is_empty()).map(str::to_string);
        // SABnzbd files a download under its usual category when it does not know the given one.
        let missing = if client.implementation == "sabnzbd" && category.is_some() {
            "; make this category in SABnzbd, or these downloads are not found once they are finished"
        } else {
            ""
        };
        ctx.tally.unmapped(
            &src.key,
            format!("download client: {}", client.name),
            "category",
            category,
            format!(
                "{} did not use this client, and Mediarr uses it for every sort of media{missing}",
                app.label()
            ),
        );
    }
    Ok(())
}

/// The fingerprint of a download client.
fn client_print(src: &SourceData, record: &Value) -> String {
    let named =
        ["name", "implementation", "enable", "priority", "removeCompletedDownloads", "removeFailedDownloads"];
    print::provider(src, record, &named)
}

/// The installs of the run whose record of the client `target` is the same client, the first of
/// all first, and whether the record of `src` with these tags stays with it. One client cannot
/// do for two installs whose titles have different tags: the install that comes first keeps it,
/// and the others leave it for one of their own.
fn sharing(
    ctx: &Ctx,
    src: &SourceData,
    all: &[&SourceData],
    target: i64,
    tags: &[i64],
) -> (Vec<Sharer>, bool) {
    let mut sharing = sharers(ctx, src, all, target);
    sharing.sort_by(|a, b| rank(a.app, &a.instance).cmp(&rank(b.app, &b.instance)));
    let first = sharing
        .first()
        .filter(|s| src.app.is_some_and(|app| rank(s.app, &s.instance) < rank(app, &src.instance)));
    let stays = first.is_none_or(|first| {
        sharing.iter().any(|s| s.is_of(first.app, &first.instance) && same_tags(&s.tags, tags))
    });
    (sharing, stays)
}

/// Brings over the download clients of an install. `all` are the installs of the run.
pub async fn clients(ctx: &mut Ctx, src: &SourceData, all: &[&SourceData]) -> Result<()> {
    let mut records: Vec<&Value> = src.list("downloadClient").iter().collect();
    ctx.tally.found(&src.key, "downloadClient", records.len());
    if records.is_empty() {
        return Ok(());
    }
    // Those without tags first: of several for one program, the one for every title is the one
    // other installs join.
    records.sort_by_key(|r| !v::ids(r, "tags").is_empty());
    let records = &records;
    let Some(app) = src.app else { return Ok(()) };
    let scope = scope_of(app);
    let service = downloads(ctx)?;
    let kinds = service.kinds();
    let mut existing: Vec<DownloadClientView> = match ctx.planned("downloadClient") {
        Some(clients) => clients,
        None => service.clients().await?,
    };
    let tag_labels = ctx.core.tags().list().await?;
    // The clients that are taken by records of this install, those it has not changed first.
    let mut given: HashSet<i64> = records
        .iter()
        .filter_map(|r| {
            let target = ctx.same(src, "downloadClient", &v::source_id(r)?, &client_print(src, r))?;
            sharing(ctx, src, all, target, &tags_of(ctx, src, r)).1.then_some(target)
        })
        .collect();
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
        let print = client_print(src, record);
        // One that another install has too may have to be taken out of that one again, because
        // the tags of the other changed.
        let shared = ctx.mapped(src, "downloadClient", &id);
        let kept = shared.is_none_or(|t| sharing(ctx, src, all, t, &tags_of(ctx, src, record)).1);
        let here = |t| existing.iter().any(|c| c.id == t);
        if kept && ctx.since(src, "downloadClient", &id, &name, &print, here) != Since::Take {
            continue;
        }
        let mut source = v::settings_of(record);
        renamed(app, &kind.id, &mut source);
        let mut settings = Map::new();
        let mut used: Vec<String> = Vec::new();
        let mut hidden: Vec<String> = Vec::new();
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
                    hidden.push(source_key.clone());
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
        let tags = tags_for(ctx, src, record).await?;
        // What this record became before, unless an earlier record of the install has it.
        let before = ctx
            .mapped(src, "downloadClient", &id)
            .filter(|t| !given.contains(t) && existing.iter().any(|c| c.id == *t));
        let (mut sharing, stays) =
            before.map_or_else(|| (Vec::new(), true), |t| sharing(ctx, src, all, t, &tags));
        let goes_first = sharing.first().is_none_or(|s| rank(app, &src.instance) < rank(s.app, &s.instance));
        if !stays {
            sharing.clear();
        }
        let before = before.filter(|_| stays);
        let leaving: Vec<&Sharer> =
            sharing.iter().filter(|s| goes_first && !same_tags(&s.tags, &tags)).collect();
        // A client with other tags is offered to other titles, and a client another record of
        // this install became is the other one's: neither can stand for this record.
        let fits_here = |c: &DownloadClientView| {
            c.implementation == kind.id
                && same_tags(&c.tags, &tags)
                && !given.contains(&c.id)
                && others_that_became(ctx, src, records, &id, c.id).next().is_none()
        };
        let mut found_by_name = false;
        let target = before
            .or_else(|| {
                // Of several for one program the one of the same name, else the oldest.
                existing
                    .iter()
                    .filter(|c| {
                        fits_here(c)
                            && ((!wanted_place.0.is_empty() && place(&c.settings) == wanted_place)
                                || (wanted_place.0.is_empty() && c.name.eq_ignore_ascii_case(&name)))
                    })
                    .min_by_key(|c| (!c.name.eq_ignore_ascii_case(&name), c.id))
                    .map(|c| c.id)
            })
            .or_else(|| {
                // A client of the same kind and name, reached at another address (one added
                // here by hand, or reached through another name): the same client.
                let found = existing
                    .iter()
                    .find(|c| fits_here(c) && c.name.eq_ignore_ascii_case(&name))
                    .map(|c| c.id);
                found_by_name = found.is_some();
                found
            });
        let by_name =
            found_by_name || target.is_some() && ctx.mapped(src, BY_NAME, &id) == target && before == target;
        let mark = ctx.tally.mark();
        let area = format!("download client: {name}");
        let current = target.and_then(|t| existing.iter().find(|c| c.id == t));
        let mut switched_off = false;
        let input = match current {
            Some(current) => {
                let mut owners = ctx.other_owners(src, "downloadClient", current.id);
                owners.retain(|(a, i)| {
                    !leaving.iter().any(|s| s.is_of(*a, i))
                        || sharing.iter().any(|s| s.is_of(*a, i) && same_tags(&s.tags, &tags))
                });
                // Of the installs with this client, the first one's settings count.
                let comes_first =
                    |(a, instance): &&(SourceApp, String)| rank(app, &src.instance) < rank(*a, instance);
                let mut rivals = owners.iter().filter(|(a, _)| a.media_type() == app.media_type());
                // Another install of the same media type has a say in its settings too.
                let unrivalled = rivals.all(|o| before.is_some() && comes_first(&o));
                let say = Say {
                    everything: before.is_some() && !by_name && owners.iter().all(|o| comes_first(&o)),
                    own_media: !by_name && unrivalled,
                    usual_media: by_name && unrivalled,
                };
                let mut left = Vec::new();
                // What the installs that leave the client said for their media types goes with them:
                // else it would list the downloads of their own clients too.
                let mut freed: Vec<&str> = leaving.iter().map(|s| scope_of(s.app)).collect();
                freed.retain(|s| *s != scope && owners.iter().all(|(a, _)| scope_of(*a) != *s));
                let mut here = current.settings.clone();
                as_usual(kind, &mut here, &freed);
                let settings = merged(kind, &here, settings, say, &mut left);
                let priority = priority_of(record);
                if !say.everything && priority != current.priority {
                    left.push(("priority".into(), json!(priority), json!(current.priority)));
                }
                let there = place(&current.settings);
                if say.everything && !wanted_place.0.is_empty() && there != wanted_place {
                    let stay: Vec<String> = sharing
                        .iter()
                        .filter(|s| s.place == there)
                        .map(|s| crate::source::key_of(s.app, &s.instance))
                        .collect();
                    if !stay.is_empty() {
                        ctx.tally.unmapped(
                            &src.key,
                            area.clone(),
                            "host",
                            Some(there.0),
                            format!(
                                "{} is the client of {} too, and goes to the new address for all; if they go \
                                 on with the old one, add a client of their own for it",
                                current.name,
                                stay.join(" and ")
                            ),
                        );
                    }
                }
                let shared = !owners.is_empty() || before.is_none();
                // A client this install alone has follows it: it is on, and has the tags, as the
                // install says. One others have too stays on while any of them uses it, and one
                // added here by hand stays on anyway.
                let own = !shared && !by_name;
                // Taking downloads out of the client also deletes their files, so an install
                // that leaves them there decides for all.
                let mut both = |key: &str, have: bool| {
                    let Some(mine) = v::b(record, key) else { return have };
                    if own {
                        return mine;
                    }
                    if mine && !have {
                        left.push((key.into(), json!(true), json!(false)));
                    } else if have && !mine && shared {
                        ctx.tally.unmapped(
                            &src.key,
                            area.clone(),
                            key,
                            Some("false".into()),
                            format!(
                                "it was merged into {}, which now leaves all its downloads in the client",
                                current.name
                            ),
                        );
                    }
                    have && mine
                };
                let remove_completed_downloads =
                    both("removeCompletedDownloads", current.remove_completed_downloads);
                let remove_failed_downloads = both("removeFailedDownloads", current.remove_failed_downloads);
                let enabled = enabled_at(record);
                let at_all = |is_so: fn(&Sharer, &[i64]) -> bool| {
                    before.is_some()
                        && !by_name
                        && owners.iter().all(|(a, i)| {
                            let mut theirs = sharing.iter().filter(|s| s.is_of(*a, i)).peekable();
                            theirs.peek().is_some() && theirs.all(|s| is_so(s, &tags))
                        })
                };
                let enable = enabled || current.enable && !at_all(|s, _| !s.enable);
                switched_off = current.enable && !enable;
                if enable && !enabled {
                    left.push(("enable".into(), json!(false), json!(true)));
                }
                // Tags of a record that shared the client and gets one of its own, here or at
                // another install.
                let others: Vec<i64> = others_that_became(ctx, src, records, &id, current.id)
                    .flat_map(|r| tags_of(ctx, src, r))
                    .chain(leaving.iter().flat_map(|s| s.tags.iter().copied()))
                    .collect();
                let same_at_all = at_all(|s, tags| same_tags(&s.tags, tags));
                let mut all_tags = if same_at_all { Vec::new() } else { current.tags.clone() };
                all_tags.retain(|t| !others.contains(t) || tags.contains(t));
                if owners.is_empty() || !leaving.is_empty() || same_at_all {
                    all_tags.extend(ctx.kept_tags(tags.clone()));
                    all_tags.sort_unstable();
                    all_tags.dedup();
                }
                if !owners.is_empty() && !same_tags(&all_tags, &tags) {
                    // An install that is not in this run may be why.
                    let away: Vec<String> = owners
                        .iter()
                        .filter(|(a, i)| !sharing.iter().any(|s| s.is_of(*a, i)))
                        .map(|(a, i)| crate::source::key_of(*a, i))
                        .collect();
                    let labels: Vec<&str> = tag_labels
                        .iter()
                        .filter(|t| all_tags.contains(&t.id))
                        .map(|t| t.label.as_str())
                        .collect();
                    let mut why = format!(
                        "it was merged into {}, which keeps {}",
                        current.name,
                        shown_tags(&labels.join(", "))
                    );
                    if !away.is_empty() {
                        let away = away.join(" and ");
                        why.push_str(&format!(
                            ", the tags of {away} or those given to it here; import {away} in the same run for \
                             each to get a client of its own, or change the tags"
                        ));
                    }
                    let mine = shown_tags(&labels_of(src, record)).to_string();
                    ctx.tally.unmapped(&src.key, area.clone(), "tags", Some(mine), why);
                }
                for (key, value, kept) in left {
                    ctx.tally.unmapped(
                        &src.key,
                        area.clone(),
                        key.clone(),
                        v::shown(&key, &value),
                        format!(
                            "it was merged into {}, which keeps {}",
                            current.name,
                            v::shown(&key, &kept).filter(|k| !k.is_empty()).unwrap_or("its own".into())
                        ),
                    );
                }
                DownloadClientInput {
                    name: current.name.clone(),
                    implementation: kind.id.clone(),
                    enable,
                    priority: if say.everything { priority } else { current.priority },
                    remove_completed_downloads,
                    remove_failed_downloads,
                    settings: Value::Object(settings),
                    tags: all_tags,
                }
            }
            None => {
                if !wanted_place.0.is_empty()
                    && existing
                        .iter()
                        .any(|c| c.implementation == kind.id && place(&c.settings) == wanted_place)
                {
                    for_every_media(kind, scope, &mut settings);
                }
                DownloadClientInput {
                    name: free_name(
                        |name| existing.iter().any(|c| c.name.eq_ignore_ascii_case(name)),
                        &name,
                        &src.key,
                    ),
                    implementation: kind.id.clone(),
                    enable: enabled_at(record),
                    priority: priority_of(record),
                    remove_completed_downloads: v::b(record, "removeCompletedDownloads").unwrap_or(true),
                    remove_failed_downloads: v::b(record, "removeFailedDownloads").unwrap_or(true),
                    settings: Value::Object(settings),
                    tags: ctx.kept_tags(tags.clone()),
                }
            }
        };
        let told = if switched_off { format!("{name} (switched off)") } else { name.clone() };
        let missing = match input.settings.as_object() {
            Some(settings) => v::unfilled(kind.fields.iter().map(|f| f.key.as_str()), &hidden, settings),
            None => Vec::new(),
        };
        for key in CLIENT_FOLDERS {
            let Some(folder) = v::s(&input.settings, key).filter(|folder| !folder.is_empty()) else {
                continue;
            };
            if !ctx.core.fs().exists(Path::new(&folder)).await {
                ctx.tally.unmapped(
                    &src.key,
                    area.clone(),
                    *key,
                    Some(folder),
                    "this folder is not on this machine, so nothing reaches the client through it; give a \
                     folder mapping or change it in the settings of the client",
                );
            }
        }
        if ctx.dry_run {
            if let Some(why) = refusal(&service, input.clone(), target, &missing).await {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "downloadClient", &name, why);
                continue;
            }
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
            given.insert(stand_in);
            ctx.remember_as(src, "downloadClient", &id, stand_in, &told, &print).await?;
            if by_name {
                ctx.remember(src, BY_NAME, &id, stand_in).await?;
            }
            existing.retain(|c| c.id != stand_in);
            existing.push(would_be(kind, stand_in, input));
            continue;
        }
        let mut unfinished = false;
        let mut outcome = match target {
            Some(t) => service.update_client(t, input.clone()).await,
            None => service.create_client(input.clone()).await,
        };
        if outcome.is_err() && !missing.is_empty() {
            let current = target.and_then(|t| existing.iter().find(|c| c.id == t));
            outcome = save_unfinished(ctx, &service, current, input, &missing).await;
            unfinished = true;
        }
        match outcome {
            Ok(client) => {
                if target.is_none() {
                    ctx.tally.imported(&src.key, "downloadClient");
                } else {
                    ctx.tally.merged(&src.key, "downloadClient");
                }
                if unfinished && !client.enable {
                    for key in &missing {
                        ctx.tally.unmapped(
                            &src.key,
                            format!("download client: {name}"),
                            key.clone(),
                            None,
                            "the source kept it back, so the client was saved switched off; enter it and \
                             switch the client on",
                        );
                    }
                }
                existing.retain(|c| c.id != client.id);
                given.insert(client.id);
                ctx.remember_as(src, "downloadClient", &id, client.id, &told, &print).await?;
                if by_name {
                    ctx.remember(src, BY_NAME, &id, client.id).await?;
                }
                existing.push(client);
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "downloadClient", &name, e.to_string());
            }
        }
    }
    ctx.plan("downloadClient", existing);
    Ok(())
}

pub async fn mappings(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("remotePathMapping");
    ctx.tally.found(&src.key, "remotePathMapping", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = downloads(ctx)?;
    let mut existing: Vec<RemotePathMapping> = match ctx.planned("remotePathMapping") {
        Some(here) => here,
        None => service.mappings().await?,
    };
    let same_folder = |a: &str, b: &str| {
        paths::same(a, b) || a.trim_end_matches(['/', '\\']) == b.trim_end_matches(['/', '\\'])
    };
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let host = v::text(record, "host");
        let remote = v::text(record, "remotePath");
        let local = v::text(record, "localPath");
        let label = format!("{host}: {remote} → {local}");
        let print = print::of(&json!([host, remote, local]));
        let here = |id| {
            existing.iter().any(|m| {
                m.id == id || m.host.eq_ignore_ascii_case(&host) && same_folder(&m.remote_path, &remote)
            })
        };
        if ctx.since(src, "remotePathMapping", &id, &label, &print, here) != Since::Take {
            continue;
        }
        let same = existing
            .iter()
            .find(|m| m.host.eq_ignore_ascii_case(&host) && same_folder(&m.remote_path, &remote));
        // One the install changed the local folder of follows it, unless another install has it too.
        let moved = same
            .filter(|m| !same_folder(&m.local_path, &local))
            .filter(|m| ctx.mapped(src, "remotePathMapping", &id) == Some(m.id))
            .filter(|_| ctx.changed(src, "remotePathMapping", &id, &print))
            .filter(|m| ctx.other_owners(src, "remotePathMapping", m.id).is_empty())
            .map(|m| m.id);
        if let Some(found) = same.filter(|_| moved.is_none()) {
            // A client's folder is in one place here, so the second place cannot be kept.
            if !same_folder(&found.local_path, &local) {
                ctx.tally.unmapped(
                    &src.key,
                    format!("remote path mapping: {host}: {remote}"),
                    "localPath",
                    Some(local),
                    format!(
                        "another mapping of this folder says it is {} here, which was kept; downloads of this \
                         install are looked for there",
                        found.local_path
                    ),
                );
            }
            ctx.tally.merged(&src.key, "remotePathMapping");
            ctx.remember_as(src, "remotePathMapping", &id, found.id, &label, &print).await?;
            continue;
        }
        if ctx.dry_run {
            match ctx.core.fs().metadata(std::path::Path::new(&local)).await {
                Ok(meta) if meta.is_dir() => {
                    let stand_in = match moved {
                        Some(id) => {
                            ctx.tally.merged(&src.key, "remotePathMapping");
                            id
                        }
                        None => {
                            ctx.tally.imported(&src.key, "remotePathMapping");
                            ctx.placeholder()
                        }
                    };
                    ctx.remember_as(src, "remotePathMapping", &id, stand_in, &label, &print).await?;
                    existing.retain(|m| m.id != stand_in);
                    existing.push(RemotePathMapping {
                        id: stand_in,
                        host,
                        remote_path: remote,
                        local_path: local,
                    });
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
        let input = RemotePathMappingInput { host, remote_path: remote, local_path: local };
        let outcome = match moved {
            Some(id) => service.update_mapping(id, input).await,
            None => service.add_mapping(input).await,
        };
        match outcome {
            Ok(mapping) => {
                match moved {
                    Some(_) => ctx.tally.merged(&src.key, "remotePathMapping"),
                    None => ctx.tally.imported(&src.key, "remotePathMapping"),
                }
                ctx.remember_as(src, "remotePathMapping", &id, mapping.id, &label, &print).await?;
                existing.retain(|m| m.id != mapping.id);
                existing.push(mapping);
            }
            Err(e) => ctx.tally.skipped(&src.key, "remotePathMapping", &label, e.to_string()),
        }
    }
    ctx.plan("remotePathMapping", existing);
    Ok(())
}
