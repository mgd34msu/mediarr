//! Indexers, their proxies and app profiles.
//!
//! Prowlarr's indexers take precedence: when a Prowlarr install is among the sources, the
//! indexers Prowlarr synced into Sonarr, Radarr and Lidarr are not imported from those (they
//! are Prowlarr's, imported from Prowlarr), and an indexer of theirs that Prowlarr also has
//! is matched with Prowlarr's. Indexers the applications have of their own are imported.

use std::collections::HashSet;
use std::sync::Arc;

use mediarr_core::{Error, Result};
use mediarr_indexers::service::{
    AppProfileInput, FieldValue, IndexerInput, IndexerResource, IndexerSchema, Indexers, ProxyInput,
    DOWNLOAD_CLIENT_FIELD, REQUIRED_FLAGS,
};
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::indexer_flags;
use serde_json::{Map, Value};

use super::basics::{real, tags_of};
use crate::ctx::Ctx;
use crate::model::SourceApp;
use crate::source::SourceData;
use crate::value as v;

fn indexers(ctx: &Ctx) -> Result<Arc<Indexers>> {
    ctx.core.service::<Indexers>().ok_or_else(|| Error::Internal("the indexers are not running".into()))
}

/// Settings with nested objects written as dotted names, as Prowlarr's API lists them.
fn flatten(settings: &Map<String, Value>) -> Map<String, Value> {
    fn walk(prefix: &str, value: &Value, out: &mut Map<String, Value>) {
        match value {
            Value::Object(obj) => {
                for (k, inner) in obj {
                    let name = if prefix.is_empty() { k.clone() } else { format!("{prefix}.{k}") };
                    walk(&name, inner, out);
                }
            }
            other => {
                out.insert(prefix.to_string(), other.clone());
            }
        }
    }
    let mut out = Map::new();
    for (k, value) in settings {
        // Cardigann's own fields are kept beside the common ones.
        if k.eq_ignore_ascii_case("extraFieldData") {
            if let Value::Object(extra) = value {
                for (name, inner) in extra {
                    out.insert(name.clone(), inner.clone());
                }
            }
            continue;
        }
        walk(k, value, &mut out);
    }
    out
}

/// The names Sonarr, Radarr, Lidarr and Prowlarr give settings that Mediarr calls otherwise.
const RENAMED: &[(&str, &str)] = &[
    ("seedCriteria.seedRatio", "seedRatio"),
    ("seedCriteria.seedTime", "seedTime"),
    ("seedCriteria.seasonPackSeedTime", "packSeedTime"),
    ("seedCriteria.discographySeedTime", "packSeedTime"),
    ("torrentBaseSettings.appMinimumSeeders", "minimumSeeders"),
    ("torrentBaseSettings.seedRatio", "seedRatio"),
    ("torrentBaseSettings.seedTime", "seedTime"),
    ("torrentBaseSettings.packSeedTime", "packSeedTime"),
    ("torrentBaseSettings.preferMagnetUrl", "preferMagnetUrl"),
    ("baseSettings.queryLimit", "queryLimit"),
    ("baseSettings.grabLimit", "grabLimit"),
    ("baseSettings.limitsUnit", "limitsUnit"),
];

const SINGLE_EPISODE_AGE: &str = "seasonSearchMaximumSingleEpisodeAge";

/// The setting holding the categories an application of this kind searches.
fn categories_of(app: SourceApp) -> Option<&'static str> {
    match app {
        SourceApp::Radarr => Some("movieCategories"),
        SourceApp::Sonarr => Some("tvCategories"),
        SourceApp::Lidarr => Some("musicCategories"),
        _ => None,
    }
}

/// Radarr and Sonarr number the flags an indexer is required to give, each its own way;
/// Mediarr's indexer serves every media type and names them.
fn flag_names(app: SourceApp, flags: &[Value]) -> Vec<Value> {
    let kind = match app {
        SourceApp::Radarr => ReleaseKind::Movie,
        SourceApp::Sonarr => ReleaseKind::Episode,
        _ => ReleaseKind::Music,
    };
    let known = indexer_flags(kind);
    flags
        .iter()
        .map(|flag| {
            let name = v::as_i64(flag)
                .and_then(|n| known.iter().find(|(bit, _)| i64::from(*bit) == n))
                .map(|(_, name)| name.strip_prefix("G_").unwrap_or(name));
            match name {
                Some(name) => Value::from(
                    REQUIRED_FLAGS
                        .iter()
                        .find(|(value, _)| value.eq_ignore_ascii_case(name))
                        .map_or(name, |(value, _)| *value),
                ),
                None => flag.clone(),
            }
        })
        .collect()
}

/// The settings of an indexer at an install of `app`, under the names and with the values
/// Mediarr uses.
fn translated(app: SourceApp, mut settings: Map<String, Value>) -> Map<String, Value> {
    // A season pack's own seed goals count only where Sonarr is set to use them.
    if let Some(goal) = settings.remove("seedCriteria.seasonPackSeedGoal")
        && v::as_i64(&goal) == Some(0)
    {
        settings.remove("seedCriteria.seasonPackSeedTime");
        settings.remove("seedCriteria.seasonPackSeedRatio");
    }
    let mut out = Map::new();
    for (name, mut value) in settings {
        let renamed = match categories_of(app) {
            Some(field) if name == "categories" => Some(field),
            _ => RENAMED.iter().find(|(from, _)| name.eq_ignore_ascii_case(from)).map(|(_, to)| *to),
        };
        let name = renamed.map_or(name, str::to_string);
        if name == "limitsUnit"
            && let Some(n) = v::as_i64(&value)
        {
            value = Value::from(if n == 1 { "hour" } else { "day" });
        }
        if name == "requiredFlags"
            && let Value::Array(flags) = &value
        {
            value = Value::Array(flag_names(app, flags));
        }
        out.insert(name, value);
    }
    out
}

/// The address an indexer reaches, for telling two of them apart.
fn base_url(settings: &Map<String, Value>) -> String {
    settings
        .get("baseUrl")
        .and_then(Value::as_str)
        .unwrap_or("")
        .trim()
        .trim_end_matches('/')
        .to_ascii_lowercase()
}

/// The fields of a schema an indexer of the source fills, with what is left over and what
/// the source would not give out.
struct Fields {
    values: Vec<FieldValue>,
    unknown: Vec<(String, Value)>,
    masked: Vec<String>,
}

fn fields_for(schema: Option<&IndexerSchema>, settings: &Map<String, Value>) -> Fields {
    let mut out = Fields { values: Vec::new(), unknown: Vec::new(), masked: Vec::new() };
    for (name, value) in settings {
        if name.eq_ignore_ascii_case("definitionFile") || value.is_null() {
            continue;
        }
        if v::is_masked(value) {
            out.masked.push(name.clone());
            continue;
        }
        let known = match schema {
            Some(schema) => {
                schema.fields.iter().find(|f| f.name.eq_ignore_ascii_case(name)).map(|f| f.name.clone())
            }
            None => Some(name.clone()),
        };
        let value = match value {
            Value::Array(items) if items.iter().any(|i| i.is_object()) => {
                out.unknown.push((name.clone(), value.clone()));
                continue;
            }
            other => other.clone(),
        };
        match known {
            Some(field) => out.values.push(FieldValue { name: field, value }),
            None => out.unknown.push((name.clone(), value)),
        }
    }
    out
}

pub async fn app_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("appProfile");
    ctx.tally.found(&src.key, "appProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = indexers(ctx)?;
    let existing = service.profiles().await?;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let input = AppProfileInput {
            name: name.clone(),
            enable_rss: v::b(record, "enableRss").unwrap_or(true),
            enable_automatic_search: v::b(record, "enableAutomaticSearch").unwrap_or(true),
            enable_interactive_search: v::b(record, "enableInteractiveSearch").unwrap_or(true),
            minimum_seeders: v::i32_of(record, "minimumSeeders").unwrap_or(1),
        };
        let target = ctx
            .mapped(src, "appProfile", &id)
            .filter(|t| existing.iter().any(|p| p.id == *t))
            .or_else(|| existing.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.id));
        if ctx.dry_run {
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "appProfile");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "appProfile");
                    ctx.placeholder()
                }
            };
            ctx.remember(src, "appProfile", &id, stand_in).await?;
            continue;
        }
        let outcome = match target {
            Some(t) => service.update_profile(t, input).await.map(|p| (p, false)),
            None => service.create_profile(input).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((profile, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "appProfile");
                } else {
                    ctx.tally.merged(&src.key, "appProfile");
                }
                ctx.remember(src, "appProfile", &id, profile.id).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "appProfile", &name, e.to_string()),
        }
    }
    Ok(())
}

pub async fn proxies(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("indexerProxy");
    ctx.tally.found(&src.key, "indexerProxy", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = indexers(ctx)?;
    let existing = service.proxies().await?;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let implementation = v::text(record, "implementation");
        let settings = flatten(&v::settings_of(record));
        let mut values = Vec::new();
        for (field, value) in &settings {
            if v::is_masked(value) {
                ctx.tally.masked(&src.key, format!("indexer proxy: {name}"), field.clone());
                continue;
            }
            if !value.is_null() {
                values.push(FieldValue { name: field.clone(), value: value.clone() });
            }
        }
        let input = ProxyInput {
            name: name.clone(),
            implementation,
            fields: values,
            tags: real(tags_of(ctx, src, record)),
        };
        let target = ctx
            .mapped(src, "indexerProxy", &id)
            .filter(|t| existing.iter().any(|p| p.id == *t))
            .or_else(|| existing.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.id));
        if ctx.dry_run {
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "indexerProxy");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "indexerProxy");
                    ctx.placeholder()
                }
            };
            ctx.remember(src, "indexerProxy", &id, stand_in).await?;
            continue;
        }
        let outcome = match target {
            Some(t) => service.update_proxy(t, input).await.map(|p| (p, false)),
            None => service.create_proxy(input).await.map(|p| (p, true)),
        };
        match outcome {
            Ok((proxy, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "indexerProxy");
                } else {
                    ctx.tally.merged(&src.key, "indexerProxy");
                }
                ctx.remember(src, "indexerProxy", &id, proxy.id).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "indexerProxy", &name, e.to_string()),
        }
    }
    Ok(())
}

/// What a run knows about Prowlarr while the other installs' indexers are imported: the
/// hosts of its installs, and the names and addresses of its indexers.
#[derive(Debug, Default, Clone)]
pub struct ProwlarrSeen {
    pub hosts: HashSet<String>,
    pub names: HashSet<String>,
}

impl ProwlarrSeen {
    pub fn present(&self) -> bool {
        !self.hosts.is_empty() || !self.names.is_empty()
    }
}

/// The app profile an indexer of Sonarr, Radarr or Lidarr gets from its own switches.
async fn profile_for(ctx: &mut Ctx, service: &Indexers, record: &Value) -> Result<Option<i64>> {
    let rss = v::b(record, "enableRss").unwrap_or(true);
    let automatic = v::b(record, "enableAutomaticSearch").unwrap_or(true);
    let interactive = v::b(record, "enableInteractiveSearch").unwrap_or(true);
    if rss && automatic && interactive {
        return Ok(None);
    }
    let mut parts = Vec::new();
    if rss {
        parts.push("RSS");
    }
    if automatic {
        parts.push("automatic");
    }
    if interactive {
        parts.push("interactive");
    }
    let name = if parts.is_empty() {
        "Imported: disabled".to_string()
    } else {
        format!("Imported: {}", parts.join(", "))
    };
    let existing = service.profiles().await?;
    if let Some(found) = existing.iter().find(|p| p.name == name) {
        return Ok(Some(found.id));
    }
    if ctx.dry_run {
        return Ok(Some(ctx.placeholder()));
    }
    let created = service
        .create_profile(AppProfileInput {
            name,
            enable_rss: rss,
            enable_automatic_search: automatic,
            enable_interactive_search: interactive,
            minimum_seeders: 1,
        })
        .await?;
    Ok(Some(created.id))
}

pub async fn indexers_of(ctx: &mut Ctx, src: &SourceData, prowlarr: &ProwlarrSeen) -> Result<()> {
    let records = src.list("indexer");
    ctx.tally.found(&src.key, "indexer", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let is_prowlarr = src.app == Some(SourceApp::Prowlarr);
    let service = indexers(ctx)?;
    let schemas = service.schema();
    let mut existing: Vec<IndexerResource> = service.list().await?;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let raw_settings = v::settings_of(record);
        let settings = match src.app {
            Some(app) => translated(app, flatten(&raw_settings)),
            None => flatten(&raw_settings),
        };
        let url = base_url(&settings);
        if !is_prowlarr && prowlarr.present() {
            let synced_from_prowlarr = name.ends_with("(Prowlarr)")
                || url::Url::parse(&url)
                    .ok()
                    .and_then(|u| {
                        u.host_str().map(|h| format!("{h}:{}", u.port_or_known_default().unwrap_or(0)))
                    })
                    .is_some_and(|host| prowlarr.hosts.contains(&host));
            if synced_from_prowlarr {
                ctx.tally.skipped(
                    &src.key,
                    "indexer",
                    &name,
                    "it is Prowlarr's, synced into this install; Prowlarr's indexers take precedence and were imported from Prowlarr",
                );
                continue;
            }
            if prowlarr.names.contains(&v::fold(name.trim_end_matches("(Prowlarr)"))) {
                ctx.tally.skipped(
                    &src.key,
                    "indexer",
                    &name,
                    "Prowlarr has an indexer of the same name, which takes precedence",
                );
                continue;
            }
        }
        let implementation = v::text(record, "implementation");
        let definition = v::s(record, "definitionName")
            .or_else(|| raw_settings.get("definitionFile").and_then(Value::as_str).map(str::to_string))
            .filter(|_| implementation == "Cardigann");
        let schema = schemas.iter().find(|s| {
            s.implementation.eq_ignore_ascii_case(&implementation)
                && (definition.is_none()
                    || s.definition.as_deref().is_some_and(|d| Some(d) == definition.as_deref()))
        });
        let Some(schema) = schema else {
            let what = match &definition {
                Some(d) => format!("the indexer definition {d}"),
                None => format!("the indexer kind {implementation}"),
            };
            ctx.tally.skipped(&src.key, "indexer", &name, format!("Mediarr has no {what}"));
            continue;
        };
        let fields = fields_for(Some(schema), &settings);
        for field in &fields.masked {
            ctx.tally.masked(&src.key, format!("indexer: {name}"), field.clone());
        }
        for (field, value) in &fields.unknown {
            ctx.tally.unmapped(
                &src.key,
                format!("indexer: {name}"),
                field.clone(),
                v::shown(field, value),
                "Mediarr's indexer of this kind has no such setting",
            );
        }
        let app_profile = match v::i(record, "appProfileId") {
            Some(p) if is_prowlarr => ctx.mapped(src, "appProfile", &p.to_string()).filter(|t| *t > 0),
            _ if !is_prowlarr => profile_for(ctx, &service, record).await?.filter(|t| *t > 0),
            _ => None,
        };
        let enable = if is_prowlarr {
            v::b(record, "enable").unwrap_or(true)
        } else {
            v::b(record, "enableRss").unwrap_or(true)
                || v::b(record, "enableAutomaticSearch").unwrap_or(true)
                || v::b(record, "enableInteractiveSearch").unwrap_or(true)
        };
        let priority = v::i32_of(record, "priority").unwrap_or(25).clamp(1, 50);
        let mut fields = fields.values;
        // Sonarr keeps this beside the indexer's settings.
        if let Some(days) = v::i(record, "seasonSearchMaximumSingleEpisodeAge").filter(|d| *d > 0) {
            fields.push(FieldValue { name: SINGLE_EPISODE_AGE.into(), value: Value::from(days) });
        }
        let input = IndexerInput {
            name: name.clone(),
            implementation: schema.implementation.clone(),
            definition: schema.definition.clone(),
            enable,
            redirect: v::flag(record, "redirect"),
            priority,
            app_profile_id: app_profile,
            fields,
            tags: real(tags_of(ctx, src, record)),
        };
        let same_place = |r: &IndexerResource| {
            r.implementation == input.implementation
                && r.definition == input.definition
                && (r.name.eq_ignore_ascii_case(&name)
                    || (!url.is_empty()
                        && r.fields.iter().any(|f| {
                            f.name == "baseUrl"
                                && f.value.as_str().is_some_and(|s| {
                                    s.trim().trim_end_matches('/').eq_ignore_ascii_case(&url)
                                })
                        })))
        };
        let target = ctx
            .mapped(src, "indexer", &id)
            .filter(|t| existing.iter().any(|r| r.id == *t))
            .or_else(|| existing.iter().find(|r| same_place(r)).map(|r| r.id));
        if ctx.dry_run {
            let stand_in = match target {
                Some(t) => {
                    ctx.tally.merged(&src.key, "indexer");
                    t
                }
                None => {
                    ctx.tally.imported(&src.key, "indexer");
                    ctx.placeholder()
                }
            };
            ctx.remember(src, "indexer", &id, stand_in).await?;
            continue;
        }
        let outcome = match target {
            Some(t) => service.update(t, input).await.map(|r| (r, false)),
            None => service.create(input).await.map(|r| (r, true)),
        };
        match outcome {
            Ok((resource, created)) => {
                if created {
                    ctx.tally.imported(&src.key, "indexer");
                    existing.push(resource.clone());
                } else {
                    ctx.tally.merged(&src.key, "indexer");
                }
                ctx.remember(src, "indexer", &id, resource.id).await?;
            }
            Err(e) => ctx.tally.failed(&src.key, "indexer", &name, e.to_string()),
        }
    }
    Ok(())
}

/// An indexer pinned to one download client, pinned to what that client became. This comes
/// after the download clients, which the indexers are imported before.
pub async fn download_clients(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let pinned: Vec<(&Value, i64)> = src
        .list("indexer")
        .iter()
        .filter_map(|r| Some((r, v::i(r, "downloadClientId").filter(|c| *c > 0)?)))
        .collect();
    if pinned.is_empty() {
        return Ok(());
    }
    let service = indexers(ctx)?;
    let existing = service.list().await?;
    for (record, wanted) in pinned {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let area = format!("indexer: {name}");
        let own = ctx.mapped(src, "indexer", &id);
        // One Prowlarr synced into this install is here under Prowlarr's name for it.
        let synced = || {
            let plain = v::fold(name.trim_end_matches("(Prowlarr)"));
            existing.iter().find(|r| v::fold(&r.name) == plain).map(|r| r.id)
        };
        let Some(indexer) = own.or_else(synced) else {
            ctx.tally.unmapped(
                &src.key,
                area,
                DOWNLOAD_CLIENT_FIELD,
                Some(wanted.to_string()),
                "the indexer was not imported, so neither was its download client",
            );
            continue;
        };
        let Some(client) = ctx.mapped(src, "downloadClient", &wanted.to_string()) else {
            ctx.tally.unmapped(
                &src.key,
                area,
                DOWNLOAD_CLIENT_FIELD,
                Some(wanted.to_string()),
                "its download client was not imported, so its releases go to a client picked as usual",
            );
            continue;
        };
        if ctx.dry_run {
            continue;
        }
        let Some(current) = existing.iter().find(|r| r.id == indexer) else { continue };
        let now = current
            .fields
            .iter()
            .find(|f| f.name == DOWNLOAD_CLIENT_FIELD)
            .and_then(|f| v::as_i64(&f.value))
            .filter(|c| *c > 0);
        if now == Some(client) {
            continue;
        }
        // Where another install shares the indexer, the pin it got first stays.
        if now.is_some() && (own.is_none() || !ctx.other_owners(src, "indexer", indexer).is_empty()) {
            ctx.tally.unmapped(
                &src.key,
                area,
                DOWNLOAD_CLIENT_FIELD,
                Some(wanted.to_string()),
                "another install pins this indexer to another download client, which was kept",
            );
            continue;
        }
        let input = IndexerInput {
            name: current.name.clone(),
            implementation: current.implementation.clone(),
            definition: current.definition.clone(),
            enable: current.enable,
            redirect: current.redirect,
            priority: current.priority,
            app_profile_id: Some(current.app_profile_id),
            fields: vec![FieldValue {
                name: DOWNLOAD_CLIENT_FIELD.into(),
                value: Value::from(client.to_string()),
            }],
            tags: current.tags.clone(),
        };
        if let Err(e) = service.update(indexer, input).await {
            ctx.tally.unmapped(&src.key, area, DOWNLOAD_CLIENT_FIELD, Some(wanted.to_string()), e.to_string());
        }
    }
    Ok(())
}
