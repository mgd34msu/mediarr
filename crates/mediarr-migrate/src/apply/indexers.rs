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
};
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
        let settings = flatten(&raw_settings);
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
        let input = IndexerInput {
            name: name.clone(),
            implementation: schema.implementation.clone(),
            definition: schema.definition.clone(),
            enable,
            redirect: v::flag(record, "redirect"),
            priority,
            app_profile_id: app_profile,
            fields: fields.values,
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
