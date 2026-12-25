//! Indexers, their proxies and app profiles.
//!
//! Prowlarr's indexers take precedence: when a Prowlarr install is among the sources, the
//! indexers Prowlarr synced into Sonarr, Radarr and Lidarr are not imported from those (they
//! are Prowlarr's, imported from Prowlarr), and an indexer of theirs that Prowlarr also has
//! is matched with Prowlarr's. Indexers the applications have of their own are imported.

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use mediarr_core::events::Action;
use mediarr_core::{Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, EntityTrait};
use mediarr_indexers::cardigann;
use mediarr_indexers::service::{
    AppProfile, AppProfileInput, DOWNLOAD_CLIENT_FIELD, FieldValue, IndexerInput, IndexerResource,
    IndexerSchema, Indexers, ProxyInput, REQUIRED_FLAGS, unbundled_schema,
};
use mediarr_indexers::store::indexer;
use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::indexer_flags;
use mediarr_releases::language::Language;
use serde_json::{Map, Value};

use super::basics::{real, tags_for};
use super::{Place, free_name, leave_shared, place, rank};
use crate::ctx::{Ctx, Since};
use crate::model::SourceApp;
use crate::print;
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

fn release_kind(app: SourceApp) -> ReleaseKind {
    match app {
        SourceApp::Radarr => ReleaseKind::Movie,
        SourceApp::Sonarr => ReleaseKind::Episode,
        _ => ReleaseKind::Music,
    }
}

/// The languages a release marked as in several has, which the applications number, each its
/// own way, and Mediarr's indexer names. A number that stands for no language is left out.
fn language_names(app: SourceApp, languages: &[Value]) -> Vec<Value> {
    languages
        .iter()
        .filter_map(|language| {
            if let Value::String(name) = language {
                return Some(Value::from(name.as_str()));
            }
            let id = i32::try_from(v::as_i64(language)?).ok()?;
            Language::from_upstream_id(release_kind(app), id).map(|l| Value::from(l.name()))
        })
        .collect()
}

/// Radarr and Sonarr number the flags an indexer is required to give, each its own way;
/// Mediarr's indexer serves every media type and names them.
fn flag_names(app: SourceApp, flags: &[Value]) -> Vec<Value> {
    let known = indexer_flags(release_kind(app));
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
        if name == "multiLanguages"
            && let Value::Array(languages) = &value
        {
            value = Value::Array(language_names(app, languages));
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

/// Prowlarr keeps a choice of a Cardigann setting as its place among the options in the order
/// of their keys; here the key itself is kept. Returns the choices no option is at the place
/// of, which are left out.
fn chosen_options(schema: &IndexerSchema, values: &mut Vec<FieldValue>) -> Vec<(String, Value)> {
    let mut none = Vec::new();
    if schema.implementation != "Cardigann" {
        return none;
    }
    values.retain_mut(|field| {
        let Some(known) = schema.fields.iter().find(|f| f.name == field.name && f.kind == "select") else {
            return true;
        };
        let Some(place) = field.value.as_i64() else { return true };
        let mut keys: Vec<&str> = known.options.iter().map(|o| o.value.as_str()).collect();
        keys.sort_by_key(|k| (k.to_lowercase(), k.to_string()));
        match usize::try_from(place).ok().and_then(|p| keys.get(p)) {
            Some(key) => {
                field.value = Value::from(*key);
                true
            }
            None => {
                none.push((field.name.clone(), field.value.clone()));
                false
            }
        }
    });
    none
}

/// The settings a definition asks for itself, of an indexer whose definition is not here to say
/// so: they are kept for the day it is. A number is the place of a choice among options that only
/// the definition lists, so it is left over.
fn own_settings(fields: &mut Fields) {
    for (name, value) in std::mem::take(&mut fields.unknown) {
        if value.is_string() || value.is_boolean() {
            fields.values.push(FieldValue { name, value });
        } else {
            fields.unknown.push((name, value));
        }
    }
}

/// The fingerprint of an app profile.
fn app_profile_print(record: &Value) -> String {
    let named = ["name", "enableRss", "enableAutomaticSearch", "enableInteractiveSearch", "minimumSeeders"];
    print::of(&print::picked(record, &named))
}

/// Notes what the app profiles of an install say, for the installs that have the same ones.
pub fn note_app_profiles(ctx: &mut Ctx, src: &SourceData) {
    for record in src.list("appProfile") {
        if let Some(id) = v::source_id(record) {
            ctx.say(src, "appProfile", &id, app_profile_print(record));
        }
    }
}

pub async fn app_profiles(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("appProfile");
    ctx.tally.found(&src.key, "appProfile", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let service = indexers(ctx)?;
    let mut existing = match ctx.planned("appProfile") {
        Some(here) => here,
        None => service.profiles().await?,
    };
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let print = app_profile_print(record);
        let here: Vec<(i64, &str)> = existing.iter().map(|p| (p.id, p.name.as_str())).collect();
        if ctx.since_named(src, "appProfile", &id, &name, &print, &here) != Since::Take {
            continue;
        }
        let mut input = AppProfileInput {
            name: name.clone(),
            enable_rss: v::b(record, "enableRss").unwrap_or(true),
            enable_automatic_search: v::b(record, "enableAutomaticSearch").unwrap_or(true),
            enable_interactive_search: v::b(record, "enableInteractiveSearch").unwrap_or(true),
            minimum_seeders: v::i32_of(record, "minimumSeeders").unwrap_or(1),
        };
        let Place { target, name: wanted, settled, shared } = place(
            ctx,
            src,
            ("appProfile", &id),
            &name,
            &existing,
            |p| (p.id, p.name.as_str()),
            |p| {
                p.enable_rss == input.enable_rss
                    && p.enable_automatic_search == input.enable_automatic_search
                    && p.enable_interactive_search == input.enable_interactive_search
                    && p.minimum_seeders == input.minimum_seeders
            },
        );
        if let Some(shared) = shared {
            leave_shared(ctx, src, "appProfile", &name, shared, "indexers");
            continue;
        }
        if let Some(kept) = target.filter(|_| settled) {
            ctx.tally.merged(&src.key, "appProfile");
            ctx.remember_as(src, "appProfile", &id, kept, &name, &print).await?;
            continue;
        }
        input.name = wanted;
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
            ctx.remember_as(src, "appProfile", &id, stand_in, &name, &print).await?;
            existing.retain(|p| p.id != stand_in);
            existing.push(AppProfile {
                id: stand_in,
                name: input.name,
                enable_rss: input.enable_rss,
                enable_automatic_search: input.enable_automatic_search,
                enable_interactive_search: input.enable_interactive_search,
                minimum_seeders: input.minimum_seeders,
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
                    ctx.tally.imported(&src.key, "appProfile");
                } else {
                    ctx.tally.merged(&src.key, "appProfile");
                }
                ctx.remember_as(src, "appProfile", &id, profile.id, &name, &print).await?;
                existing.retain(|p| p.id != profile.id);
                existing.push(profile);
            }
            Err(e) => ctx.tally.failed(&src.key, "appProfile", &name, e.to_string()),
        }
    }
    ctx.plan("appProfile", existing);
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
        let print = print::provider(src, record, &["name", "implementation"]);
        let here: Vec<(i64, &str)> = existing.iter().map(|p| (p.id, p.name.as_str())).collect();
        if ctx.since_named(src, "indexerProxy", &id, &name, &print, &here) != Since::Take {
            continue;
        }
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
        let tags = real(tags_for(ctx, src, record).await?);
        let input = ProxyInput { name: name.clone(), implementation, fields: values, tags };
        let target = ctx
            .mapped(src, "indexerProxy", &id)
            .filter(|t| existing.iter().any(|p| p.id == *t))
            .or_else(|| existing.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.id))
            .or_else(|| ctx.planned_named("indexerProxy", &name));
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
            ctx.remember_as(src, "indexerProxy", &id, stand_in, &name, &print).await?;
            ctx.plan_name("indexerProxy", &name, stand_in);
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
                ctx.remember_as(src, "indexerProxy", &id, proxy.id, &name, &print).await?;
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

/// What an indexer is used for: what an app profile switches on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
struct Uses {
    rss: bool,
    automatic: bool,
    interactive: bool,
}

impl Uses {
    const ALL: Uses = Uses { rss: true, automatic: true, interactive: true };

    /// The switches of an indexer of Sonarr, Radarr or Lidarr.
    fn of(record: &Value) -> Uses {
        Uses {
            rss: v::b(record, "enableRss").unwrap_or(true),
            automatic: v::b(record, "enableAutomaticSearch").unwrap_or(true),
            interactive: v::b(record, "enableInteractiveSearch").unwrap_or(true),
        }
    }

    fn any(self) -> bool {
        self.rss || self.automatic || self.interactive
    }

    fn or(self, other: Uses) -> Uses {
        Uses {
            rss: self.rss || other.rss,
            automatic: self.automatic || other.automatic,
            interactive: self.interactive || other.interactive,
        }
    }
}

/// The app profile that switches on what `uses` does; none for the usual one, which switches
/// on everything.
async fn profile_for(ctx: &mut Ctx, service: &Indexers, uses: Uses) -> Result<Option<i64>> {
    let Uses { rss, automatic, interactive } = uses;
    if uses == Uses::ALL {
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

/// What of an indexer that is here matters for matching and merging another with it.
#[derive(Debug, Clone)]
struct Present {
    id: i64,
    name: String,
    implementation: String,
    definition: Option<String>,
    enable: bool,
    redirect: bool,
    priority: i32,
    app_profile_id: Option<i64>,
    uses: Uses,
    fields: Map<String, Value>,
    tags: Vec<i64>,
}

impl Present {
    fn new(resource: IndexerResource, profiles: &[AppProfile]) -> Self {
        let uses = profiles
            .iter()
            .find(|p| p.id == resource.app_profile_id)
            .map(|p| Uses {
                rss: p.enable_rss,
                automatic: p.enable_automatic_search,
                interactive: p.enable_interactive_search,
            })
            .unwrap_or(Uses::ALL);
        Present {
            id: resource.id,
            name: resource.name,
            implementation: resource.implementation,
            definition: resource.definition,
            enable: resource.enable,
            redirect: resource.redirect,
            priority: resource.priority,
            app_profile_id: Some(resource.app_profile_id),
            uses,
            fields: resource.fields.into_iter().map(|f| (f.name, f.value)).collect(),
            tags: resource.tags,
        }
    }

    /// What a dry run would have stored: the settings at their values or defaults, secrets
    /// masked as they are when an indexer is read.
    fn would_be(
        schema: &IndexerSchema,
        current: Option<&Present>,
        id: i64,
        input: IndexerInput,
        uses: Uses,
    ) -> Self {
        let mut fields: Map<String, Value> = match current {
            Some(current) => current.fields.clone(),
            None => schema.fields.iter().map(|f| (f.name.clone(), f.value.clone())).collect(),
        };
        fields.extend(input.fields.into_iter().map(|f| (f.name, f.value)));
        for field in schema.fields.iter().filter(|f| f.secret) {
            if let Some(value) = fields.get_mut(&field.name)
                && value.as_str().is_some_and(|s| !s.is_empty())
            {
                *value = Value::from("********");
            }
        }
        Present {
            id,
            name: input.name,
            implementation: input.implementation,
            definition: input.definition,
            enable: input.enable,
            redirect: input.redirect,
            priority: input.priority,
            app_profile_id: input.app_profile_id,
            uses,
            fields,
            tags: input.tags,
        }
    }

    /// Whether it is the site at `url`; the addresses of a Cardigann definition are all one.
    fn reaches(&self, url: &str) -> bool {
        let own = base_url(&self.fields);
        url.is_empty() || own.is_empty() || own == url || self.definition.is_some()
    }
}

/// The category lists; an empty one searches every category.
const CATEGORY_LISTS: &[&str] = &["movieCategories", "tvCategories", "animeCategories", "musicCategories"];

/// What joining one install's settings into an indexer goes by.
struct Joining<'a> {
    /// The indexer's settings as they are, those nobody set at their default.
    have: &'a Map<String, Value>,
    schema: &'a IndexerSchema,
    /// The record's install goes before every other that has the indexer.
    leads: bool,
    /// An install of the same application has it already, so its categories were set.
    same_application: bool,
}

/// The settings of a record to write over an indexer that another install, or a person, set
/// up too. Lists of categories are joined, what nobody had set is filled in, and a setting
/// both have differently stays, unless the record's install goes first. Those that stay are
/// returned as their name, the record's value and the one kept.
fn join_fields(
    joining: &Joining<'_>,
    fields: Vec<FieldValue>,
) -> (Vec<FieldValue>, Vec<(String, Value, Value)>) {
    let mut out = Vec::new();
    let mut kept = Vec::new();
    for field in fields {
        let Some(current) = joining.have.get(&field.name) else {
            out.push(field);
            continue;
        };
        if CATEGORY_LISTS.contains(&field.name.as_str())
            && let (Value::Array(a), Value::Array(b)) = (current, &field.value)
        {
            if !a.is_empty() {
                let mut ids: Vec<i64> = Vec::new();
                if !b.is_empty() {
                    ids = a.iter().chain(b).filter_map(v::as_i64).collect();
                    ids.sort_unstable();
                    ids.dedup();
                }
                out.push(FieldValue { name: field.name, value: Value::from(ids) });
            } else if !joining.same_application {
                out.push(field);
            }
            continue;
        }
        let (old, new) = (v::comparable(current), v::comparable(&field.value));
        if old == new || v::is_masked(current) {
            continue;
        }
        let unset = old.is_empty()
            || joining.schema.fields.iter().any(|f| f.name == field.name && v::comparable(&f.value) == old);
        if unset || joining.leads {
            out.push(field);
        } else {
            kept.push((field.name, field.value, current.clone()));
        }
    }
    (out, kept)
}

/// Stores an indexer that does not pass its checks without a secret the source kept back:
/// checked with something in its place, stored without it and, when new, switched off.
async fn save_unfinished(
    ctx: &Ctx,
    service: &Indexers,
    target: Option<&Present>,
    mut input: IndexerInput,
    missing: &[String],
) -> Result<IndexerResource> {
    input.enable = target.is_some_and(|p| p.enable);
    input.fields.retain(|f| !missing.contains(&f.name));
    input.fields.extend(
        missing.iter().map(|name| FieldValue { name: name.clone(), value: Value::from(v::STAND_IN) }),
    );
    let id = match target {
        Some(p) => service.update(p.id, input).await?.id,
        None => service.create(input).await?.id,
    };
    let row = indexer::Entity::find_by_id(id)
        .one(ctx.core.db().conn())
        .await?
        .ok_or_else(|| Error::not_found(format!("indexer {id}")))?;
    let mut settings = row.settings.clone();
    v::put(&mut settings, missing, "");
    let mut active: indexer::ActiveModel = row.into();
    active.settings = Set(settings);
    active.update(ctx.core.db().conn()).await?;
    let resource = service.get(id).await?;
    ctx.core.events().publish("indexer", Action::Updated, Some(id), &resource);
    Ok(resource)
}

/// What the indexers of an install are called here. A blocked release is told by the name of its
/// indexer, among other things, so records that name one have to name it as it is called here.
#[derive(Debug)]
pub struct NamesHere(HashMap<String, String>);

impl NamesHere {
    pub async fn of(ctx: &Ctx, src: &SourceData) -> Result<Self> {
        let here = indexers(ctx)?.list().await?;
        let mut names: HashMap<String, String> =
            here.iter().map(|i| (v::fold(&i.name), i.name.clone())).collect();
        for record in src.list("indexer") {
            let own = v::source_id(record).and_then(|id| ctx.mapped(src, "indexer", &id));
            if let Some(indexer) = here.iter().find(|i| Some(i.id) == own) {
                names.insert(v::fold(&v::name_of(record)), indexer.name.clone());
            }
        }
        Ok(Self(names))
    }

    /// The name here of the indexer called `there` at the install. One that Prowlarr synced into
    /// it is here under Prowlarr's name for it, or will be once Prowlarr is imported.
    pub fn name(&self, there: &str) -> String {
        let plain = there.strip_suffix("(Prowlarr)").unwrap_or(there).trim();
        let known = |name: &str| self.0.get(&v::fold(name));
        known(there).or_else(|| known(plain)).cloned().unwrap_or_else(|| plain.to_string())
    }
}

/// Why the import would not store an indexer. `current` is the one it would change, with an id
/// below zero when only this dry run would have stored it.
async fn refusal(
    service: &Indexers,
    schema: &IndexerSchema,
    mut input: IndexerInput,
    current: Option<&Present>,
    missing: &[String],
) -> Option<String> {
    let stored = current.map(|p| p.id).filter(|id| *id > 0);
    if let Some(planned) = current.filter(|p| p.id < 0) {
        // Not those nobody has set, which are not sent either.
        let usual = |(name, value): &(String, Value)| {
            schema.fields.iter().any(|f| f.name == *name && f.value == *value)
        };
        let mut all: Map<String, Value> =
            planned.fields.clone().into_iter().filter(|field| !usual(field)).collect();
        all.extend(input.fields.into_iter().map(|f| (f.name, f.value)));
        input.fields = all.into_iter().map(|(name, value)| FieldValue { name, value }).collect();
    }
    let why = service.check(&input, stored).await.err()?;
    // What the source kept back is stored empty, and what a dry run has of a secret is its mask:
    // neither is a reason, so both are tried with something in their place.
    let mut unknown = missing.to_vec();
    unknown.extend(input.fields.iter().filter(|f| v::is_masked(&f.value)).map(|f| f.name.clone()));
    if unknown.is_empty() {
        return Some(why.to_string());
    }
    input.fields.retain(|f| !unknown.contains(&f.name));
    input.fields.extend(unknown.into_iter().map(|name| FieldValue { name, value: Value::from(v::STAND_IN) }));
    service.check(&input, stored).await.err().map(|e| e.to_string())
}

/// The fingerprint of an indexer.
fn indexer_print(src: &SourceData, record: &Value) -> String {
    let named = [
        "name",
        "implementation",
        "definitionName",
        "enable",
        "enableRss",
        "enableAutomaticSearch",
        "enableInteractiveSearch",
        "appProfileId",
        "priority",
        "redirect",
        "seasonSearchMaximumSingleEpisodeAge",
    ];
    print::provider(src, record, &named)
}

pub async fn indexers_of(ctx: &mut Ctx, src: &SourceData, prowlarr: &ProwlarrSeen) -> Result<()> {
    let records = src.list("indexer");
    ctx.tally.found(&src.key, "indexer", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let is_prowlarr = src.app == Some(SourceApp::Prowlarr);
    let service = indexers(ctx)?;
    let mut schemas = service.schema();
    schemas.extend(service.retired_schema());
    let profiles = service.profiles().await?;
    let mut existing: Vec<Present> = match ctx.planned("indexer") {
        Some(present) => present,
        None => service.list().await?.into_iter().map(|r| Present::new(r, &profiles)).collect(),
    };
    // The indexers that are taken by records of this install, those it has not changed first.
    let mut given: HashSet<i64> = records
        .iter()
        .filter_map(|r| ctx.same(src, "indexer", &v::source_id(r)?, &indexer_print(src, r)))
        .collect();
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
        let unbundled = match (schema, &definition) {
            (None, Some(d)) => unbundled_schema(d),
            _ => None,
        };
        let Some(schema) = schema.or(unbundled.as_ref()) else {
            let what = match &definition {
                Some(d) => format!("indexer definition {d}"),
                None => format!("indexer of the kind {implementation}"),
            };
            ctx.tally.skipped(&src.key, "indexer", &name, format!("Mediarr has no {what}"));
            continue;
        };
        let print = indexer_print(src, record);
        let here = |t| existing.iter().any(|p| p.id == t);
        if ctx.since(src, "indexer", &id, &name, &print, here) != Since::Take {
            continue;
        }
        let mut fields = fields_for(Some(schema), &settings);
        if unbundled.is_some() {
            own_settings(&mut fields);
        }
        for (field, value) in chosen_options(schema, &mut fields.values) {
            ctx.tally.unmapped(
                &src.key,
                format!("indexer: {name}"),
                field.clone(),
                v::shown(&field, &value),
                "Mediarr's definition of this indexer has no option at this place; it uses its default",
            );
        }
        for field in &fields.masked {
            ctx.tally.masked(&src.key, format!("indexer: {name}"), field.clone());
        }
        for (field, value) in &fields.unknown {
            ctx.tally.unmapped(
                &src.key,
                format!("indexer: {name}"),
                field.clone(),
                v::shown(field, value),
                if unbundled.is_some() {
                    "it cannot be read without the indexer's definition; set it again once the definition is there"
                } else {
                    "Mediarr's indexer of this kind has no such setting"
                },
            );
        }
        let uses = Uses::of(record);
        let app_profile = match v::i(record, "appProfileId") {
            Some(p) if is_prowlarr => ctx.mapped(src, "appProfile", &p.to_string()).filter(|t| *t > 0),
            _ if !is_prowlarr => profile_for(ctx, &service, uses).await?.filter(|t| *t > 0),
            _ => None,
        };
        let enable = if is_prowlarr { v::b(record, "enable").unwrap_or(true) } else { uses.any() };
        let priority = v::i32_of(record, "priority").unwrap_or(25).clamp(1, 50);
        let fields_masked = fields.masked;
        let mut fields = fields.values;
        // Sonarr keeps this beside the indexer's settings.
        if let Some(days) = v::i(record, "seasonSearchMaximumSingleEpisodeAge").filter(|d| *d > 0) {
            fields.push(FieldValue { name: SINGLE_EPISODE_AGE.into(), value: Value::from(days) });
        }
        let tags = tags_for(ctx, src, record).await?;
        let mut input = IndexerInput {
            name: name.clone(),
            implementation: schema.implementation.clone(),
            definition: schema.definition.clone(),
            enable,
            redirect: v::flag(record, "redirect"),
            priority,
            app_profile_id: app_profile,
            fields,
            tags: real(tags.clone()),
        };
        let same_kind = |p: &Present| {
            !given.contains(&p.id)
                && p.implementation == input.implementation
                && p.definition == input.definition
        };
        let before = ctx
            .mapped(src, "indexer", &id)
            .filter(|t| !given.contains(t) && existing.iter().any(|p| p.id == *t));
        // Two entries of one install are two, also when they reach the same address.
        let others_here: HashSet<i64> = records
            .iter()
            .filter_map(v::source_id)
            .filter(|other| *other != id)
            .filter_map(|other| ctx.mapped(src, "indexer", &other))
            .collect();
        let target = before
            .or_else(|| {
                existing
                    .iter()
                    .find(|p| same_kind(p) && p.name.eq_ignore_ascii_case(&name) && p.reaches(&url))
                    .map(|p| p.id)
            })
            .or_else(|| {
                existing
                    .iter()
                    .find(|p| {
                        !url.is_empty()
                            && same_kind(p)
                            && !others_here.contains(&p.id)
                            && base_url(&p.fields) == url
                    })
                    .map(|p| p.id)
            });
        let mark = ctx.tally.mark();
        let area = format!("indexer: {name}");
        if let Some(missing) = unbundled.as_ref().and_then(|s| s.definition.as_deref()) {
            ctx.tally.unmapped(
                &src.key,
                area.clone(),
                "definition",
                Some(missing.to_string()),
                format!("{}; until then the indexer is not used", cardigann::missing_definition(missing)),
            );
        }
        let mut joined_uses = uses;
        let taken = |wanted: &str, own: Option<i64>| {
            existing.iter().any(|p| Some(p.id) != own && p.name.eq_ignore_ascii_case(wanted))
        };
        match target.and_then(|t| existing.iter().find(|p| p.id == t)) {
            Some(current) => {
                let owners = ctx.other_owners(src, "indexer", current.id);
                if before == Some(current.id) && owners.is_empty() {
                    // Imported from this record before: it follows the record.
                    if taken(&name, Some(current.id)) {
                        input.name = current.name.clone();
                    }
                } else {
                    let leads = before.is_some()
                        && owners
                            .iter()
                            .all(|(a, i)| rank(src.app.unwrap_or(*a), &src.instance) < rank(*a, i));
                    let joining = Joining {
                        have: &current.fields,
                        schema,
                        leads,
                        same_application: owners.iter().any(|(a, _)| Some(*a) == src.app),
                    };
                    let (fields, mut left) = join_fields(&joining, std::mem::take(&mut input.fields));
                    input.fields = fields;
                    if !leads && priority != current.priority {
                        input.priority = current.priority;
                        left.push(("priority".into(), Value::from(priority), Value::from(current.priority)));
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
                                v::shown(&key, &kept).unwrap_or_else(|| "its own".into())
                            ),
                        );
                    }
                    input.name = current.name.clone();
                    input.redirect |= current.redirect;
                    // It stays in use for whatever either of the two was used for.
                    joined_uses = match (current.enable, enable) {
                        (true, true) => current.uses.or(uses),
                        (false, true) => uses,
                        _ => current.uses,
                    };
                    input.enable = current.enable || enable;
                    input.app_profile_id = if is_prowlarr {
                        if current.enable { current.app_profile_id } else { input.app_profile_id }
                    } else if joined_uses == current.uses {
                        current.app_profile_id
                    } else {
                        profile_for(ctx, &service, joined_uses).await?.filter(|t| *t > 0)
                    };
                    let (mine, theirs) = (tags, current.tags.clone());
                    let mut all = if mine.is_empty() || theirs.is_empty() {
                        Vec::new()
                    } else {
                        mine.iter().chain(&theirs).copied().collect()
                    };
                    all.sort_unstable();
                    all.dedup();
                    if all.len() != mine.len() || all.len() != theirs.len() {
                        let why = if all.is_empty() {
                            "it was merged into an indexer of which one has no tags, so it is used for every title"
                        } else {
                            "it was merged into another indexer and now has the tags of both"
                        };
                        ctx.tally.unmapped(&src.key, area.clone(), "tags", None, why);
                    }
                    input.tags = if ctx.dry_run { all } else { real(all) };
                }
            }
            None => input.name = free_name(|wanted| taken(wanted, None), &name, &src.key),
        }
        let current = target.and_then(|t| existing.iter().find(|p| p.id == t)).cloned();
        let mut settings = current.as_ref().map(|p| p.fields.clone()).unwrap_or_default();
        settings.extend(input.fields.iter().map(|f| (f.name.clone(), f.value.clone())));
        let missing = v::unfilled(schema.fields.iter().map(|f| f.name.as_str()), &fields_masked, &settings);
        if ctx.dry_run {
            if let Some(why) = refusal(&service, schema, input.clone(), current.as_ref(), &missing).await {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "indexer", &name, why);
                continue;
            }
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
            given.insert(stand_in);
            ctx.remember_as(src, "indexer", &id, stand_in, &name, &print).await?;
            let present = Present::would_be(schema, current.as_ref(), stand_in, input, joined_uses);
            existing.retain(|p| p.id != stand_in);
            existing.push(present);
            continue;
        }
        let mut unfinished = false;
        let mut outcome = match target {
            Some(t) => service.update(t, input.clone()).await,
            None => service.create(input.clone()).await,
        };
        if outcome.is_err() && !missing.is_empty() {
            outcome = save_unfinished(ctx, &service, current.as_ref(), input, &missing).await;
            unfinished = true;
        }
        match outcome {
            Ok(resource) => {
                if target.is_none() {
                    ctx.tally.imported(&src.key, "indexer");
                } else {
                    ctx.tally.merged(&src.key, "indexer");
                }
                if unfinished && !resource.enable {
                    for key in &missing {
                        ctx.tally.unmapped(
                            &src.key,
                            format!("indexer: {name}"),
                            key.clone(),
                            None,
                            "the source kept it back, so the indexer was saved switched off; enter it and \
                             switch the indexer on",
                        );
                    }
                }
                given.insert(resource.id);
                ctx.remember_as(src, "indexer", &id, resource.id, &name, &print).await?;
                let mut present = Present::new(resource, &profiles);
                // A profile made just now is not among those read above.
                present.uses = joined_uses;
                existing.retain(|p| p.id != present.id);
                existing.push(present);
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "indexer", &name, e.to_string());
            }
        }
    }
    ctx.plan("indexer", existing);
    Ok(())
}

/// What is remembered of the download client an indexer is pinned to.
const PIN: &str = "indexerPin";

/// What stands for the indexer in it once the install sends the releases of its indexer to any
/// client again.
const UNPINNED: i64 = i64::MAX;

/// The download client an indexer is pinned to here, as a dry run has left it so far.
fn pinned_to(ctx: &Ctx, indexer: i64, current: Option<&IndexerResource>) -> Option<i64> {
    let stored = || current?.fields.iter().find(|f| f.name == DOWNLOAD_CLIENT_FIELD);
    ctx.planned_named(PIN, &indexer.to_string())
        .or_else(|| stored().and_then(|f| v::as_i64(&f.value)))
        .filter(|client| *client != 0)
}

/// An indexer as it is, but for its download client: 0 is any.
fn pinned(current: &IndexerResource, client: i64) -> IndexerInput {
    IndexerInput {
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
    }
}

/// Lets go of a pin the install does not have any more, when it is the one it gave: left alone,
/// the releases of the indexer would go on waiting for a client that may not even run any more.
async fn unpin(
    ctx: &mut Ctx,
    src: &SourceData,
    service: &Indexers,
    existing: &[IndexerResource],
    record: &Value,
) -> Result<()> {
    let Some(id) = v::source_id(record) else { return Ok(()) };
    let Some(indexer) = ctx.mapped(src, PIN, &id) else { return Ok(()) };
    let name = v::name_of(record);
    let current = existing.iter().find(|r| r.id == indexer);
    let now = pinned_to(ctx, indexer, current);
    // The clients of this install that became the one it is pinned to, and the one it named.
    let given = ctx.mapped_all(src, "downloadClient").into_iter().any(|(client, became)| {
        let print = client.parse::<i64>().map(|client| print::of(&Value::from(client)));
        now == Some(became) && print.is_ok_and(|print| !ctx.changed(src, PIN, &id, &print))
    });
    if given && !ctx.other_owners(src, PIN, indexer).is_empty() {
        ctx.tally.unmapped(
            &src.key,
            format!("indexer: {name}"),
            DOWNLOAD_CLIENT_FIELD,
            None,
            "another install pins this indexer to a download client too, so the one it has here was kept",
        );
    } else if given {
        if ctx.dry_run {
            ctx.plan_name(PIN, &indexer.to_string(), 0);
        } else if let Some(current) = current
            && let Err(e) = service.update(indexer, pinned(current, 0)).await
        {
            let area = format!("indexer: {name}");
            ctx.tally.unmapped(&src.key, area, DOWNLOAD_CLIENT_FIELD, None, e.to_string());
            return Ok(());
        }
        ctx.tally.updated(&src.key, "indexer", format!("{name} (any download client)"));
    }
    ctx.remember_quietly(src, PIN, &id, UNPINNED, &print::of(&Value::from(0))).await
}

/// An indexer pinned to one download client, pinned to what that client became. This comes
/// after the download clients, which the indexers are imported before.
pub async fn download_clients(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let was_pinned = |r: &Value| {
        let kept = v::source_id(r).and_then(|id| ctx.mapped(src, PIN, &id));
        kept.is_some_and(|indexer| indexer != UNPINNED)
    };
    let pins: Vec<(&Value, i64)> = src
        .list("indexer")
        .iter()
        .filter_map(|r| Some((r, v::i(r, "downloadClientId")?.max(0))))
        .filter(|(r, client)| *client > 0 || was_pinned(r))
        .collect();
    if pins.is_empty() {
        return Ok(());
    }
    let service = indexers(ctx)?;
    let existing = service.list().await?;
    // Those of this run are only planned in a dry run.
    let names: Vec<(i64, String)> = match ctx.planned::<Present>("indexer") {
        Some(present) => present.into_iter().map(|p| (p.id, p.name)).collect(),
        None => existing.iter().map(|r| (r.id, r.name.clone())).collect(),
    };
    for (record, wanted) in pins {
        if wanted == 0 {
            unpin(ctx, src, &service, &existing, record).await?;
            continue;
        }
        let Some(id) = v::source_id(record) else { continue };
        let name = v::name_of(record);
        let area = format!("indexer: {name}");
        let own = ctx.mapped(src, "indexer", &id);
        // A pin the install has not changed stays as it is here, unless its indexer is a new one.
        let print = print::of(&Value::from(wanted));
        if ctx.same(src, PIN, &id, &print).is_some_and(|kept| own.is_none_or(|own| own == kept)) {
            continue;
        }
        // One Prowlarr synced into this install is here under Prowlarr's name for it.
        let synced = || {
            let plain = v::fold(name.trim_end_matches("(Prowlarr)"));
            names.iter().find(|(_, name)| v::fold(name) == plain).map(|(id, _)| *id)
        };
        let Some(indexer) = own.or_else(synced) else {
            ctx.tally.unmapped(
                &src.key,
                area,
                DOWNLOAD_CLIENT_FIELD,
                Some(wanted.to_string()),
                "the indexer is not in Mediarr, so its download client was not set either",
            );
            continue;
        };
        let Some(client) = ctx.mapped(src, "downloadClient", &wanted.to_string()) else {
            ctx.tally.unmapped(
                &src.key,
                area,
                DOWNLOAD_CLIENT_FIELD,
                Some(wanted.to_string()),
                "its download client is not in Mediarr, so its releases go to a client picked as usual",
            );
            continue;
        };
        let current = existing.iter().find(|r| r.id == indexer);
        let now = pinned_to(ctx, indexer, current);
        if now == Some(client) {
            ctx.remember_quietly(src, PIN, &id, indexer, &print).await?;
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
            ctx.remember_quietly(src, PIN, &id, indexer, &print).await?;
            continue;
        }
        if ctx.dry_run {
            ctx.plan_name(PIN, &indexer.to_string(), client);
            continue;
        }
        let Some(current) = current else { continue };
        match service.update(indexer, pinned(current, client)).await {
            Ok(_) => ctx.remember_quietly(src, PIN, &id, indexer, &print).await?,
            Err(e) => ctx.tally.unmapped(
                &src.key,
                area,
                DOWNLOAD_CLIENT_FIELD,
                Some(wanted.to_string()),
                e.to_string(),
            ),
        }
    }
    Ok(())
}
