//! Jellyseerr and Overseerr: request settings, users with their permissions, requests,
//! issues with their comments; and the media servers they and the other installs know.
//! Requests, issues and comments that were deleted here are never brought back.

use std::collections::{HashMap, HashSet};

use mediarr_core::commands::{Priority, Trigger};
use mediarr_core::{Core, Error, Result};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter};
use mediarr_mediaservers::entity::server as server_row;
use mediarr_releases::profiles::QualityProfile;
use mediarr_users::entity::{comment, issue, request, request_item, user};
use mediarr_users::names::by_number;
use mediarr_users::permissions;
use mediarr_users::settings::UserQuotaLimit;
use mediarr_users::tasks::AVAILABILITY_SYNC;
use serde_json::{Map, Value, json};

use super::basics::{root_at, root_folders_here};
use super::late_profile;
use super::library::version_name;
use crate::ctx::{Ctx, MapKey, Since, touch, upsert};
use crate::model::SourceApp;
use crate::print;
use crate::source::SourceData;
use crate::value as v;

fn media_type_of(raw: &str) -> Option<&'static str> {
    match raw {
        "movie" => Some("movie"),
        "tv" => Some("series"),
        _ => None,
    }
}

/// Titles of the library by their TMDB and TVDB ids, for naming requests and issues.
struct Known {
    by_tmdb: HashMap<(String, String), (i64, String, Option<i32>)>,
    by_tvdb: HashMap<String, (i64, String, Option<i32>)>,
}

async fn known(ctx: &Ctx) -> Result<Known> {
    let mut out = Known { by_tmdb: HashMap::new(), by_tvdb: HashMap::new() };
    // Those a dry run would have added.
    for ((media_type, link), title) in &ctx.planned_titles {
        let named = (title.id, title.name.clone(), title.year);
        match media_type.as_str() {
            "movie" => {
                out.by_tmdb.insert((media_type.clone(), link.clone()), named);
            }
            "series" => {
                out.by_tvdb.insert(link.clone(), named);
            }
            _ => {}
        }
    }
    for media_type in ["movie", "series"] {
        if ctx.core.library().registry().get(media_type).is_none() {
            continue;
        }
        for title in ctx.core.library().all_titles(media_type).await? {
            let named = (title.id, title.name.clone(), title.year);
            if let Some(tmdb) = title.links.get("tmdb") {
                out.by_tmdb.insert((media_type.to_string(), tmdb.clone()), named.clone());
            }
            if let Some(tvdb) = title.links.get("tvdb") {
                out.by_tvdb.insert(tvdb.clone(), named);
            }
        }
    }
    Ok(out)
}

fn find<'a>(known: &'a Known, media_type: &str, media: &Value) -> Option<&'a (i64, String, Option<i32>)> {
    let tmdb = v::i(media, "tmdbId").filter(|i| *i > 0).map(|i| i.to_string());
    let tvdb = v::i(media, "tvdbId").filter(|i| *i > 0).map(|i| i.to_string());
    tmdb.and_then(|t| known.by_tmdb.get(&(media_type.to_string(), t)))
        .or_else(|| if media_type == "series" { tvdb.and_then(|t| known.by_tvdb.get(&t)) } else { None })
}

fn ids_of(media: &Value) -> Map<String, Value> {
    let mut ids = Map::new();
    for (key, name) in [("tmdbId", "tmdb"), ("tvdbId", "tvdb")] {
        if let Some(id) = v::i(media, key).filter(|i| *i > 0) {
            ids.insert(name.into(), json!(id.to_string()));
        }
    }
    if let Some(imdb) = v::s(media, "imdbId").filter(|s| s.starts_with("tt")) {
        ids.insert("imdb".into(), json!(imdb));
    }
    ids
}

// ----- request limits ---------------------------------------------------------------------------

/// Seerr's two kinds of limit, and the media type each is of.
const QUOTAS: [(&str, &str); 2] = [("movie", "movie"), ("tv", "series")];

/// The limit of Seerr as Mediarr can hold it, and what of it had to be changed for that: which
/// of Seerr's two numbers, what it was and why.
fn quota_of(limit: i64, days: i64) -> (UserQuotaLimit, Option<(&'static str, i64, &'static str)>) {
    let kept = limit.clamp(0, 10_000);
    let (period, why) = match days {
        _ if kept == 0 => (days.clamp(0, 365), None),
        1..=365 => (days, None),
        ..=0 => (365, Some("a limit without a period counts over 365 days here, the longest there is")),
        _ => (365, Some("the longest period here is 365 days")),
    };
    let changed = why
        .map(|why| ("Days", days, why))
        .or_else(|| (kept != limit).then_some(("Limit", limit, "a limit here is between 0 and 10000")));
    (UserQuotaLimit { limit: kept as u32, days: period as u32 }, changed)
}

fn default_quota(main: Option<&Value>, seerr: &str, field: &str) -> Option<i64> {
    v::at(main?, &["defaultQuotas", seerr, field]).and_then(v::as_i64)
}

/// A limit of Seerr: its name there, the media type it is of, and its two numbers.
type Limit = (&'static str, &'static str, i64, i64);

/// The limits a user of Seerr has of their own. What they leave open is taken from the limits
/// everybody has, as Seerr does.
fn own_limits(src: &SourceData, record: &Value) -> Vec<Limit> {
    let main = src.object("settingsMain");
    let mut out = Vec::new();
    for (seerr, media_type) in QUOTAS {
        let limit = v::i(record, &format!("{seerr}QuotaLimit"));
        let days = v::i(record, &format!("{seerr}QuotaDays"));
        if limit.is_none() && days.is_none() {
            continue;
        }
        let limit_in_force = limit.or_else(|| default_quota(main, seerr, "quotaLimit")).unwrap_or(0);
        if limit.is_none() && limit_in_force == 0 {
            continue;
        }
        let days = days.or_else(|| default_quota(main, seerr, "quotaDays")).unwrap_or(0);
        out.push((seerr, media_type, limit_in_force, days));
    }
    out
}

/// The limits of a user as Mediarr holds them, by media type.
fn own_quotas(
    ctx: &mut Ctx,
    src: &SourceData,
    limits: &[Limit],
    name: &str,
) -> Vec<(&'static str, UserQuotaLimit)> {
    let mut out = Vec::new();
    for (seerr, media_type, limit, days) in limits {
        let (quota, changed) = quota_of(*limit, *days);
        if let Some((number, was, why)) = changed {
            ctx.tally.unmapped(
                &src.key,
                format!("user: {name}"),
                format!("{seerr}Quota{number}"),
                Some(was.to_string()),
                why,
            );
        }
        out.push((*media_type, quota));
    }
    out
}

/// A user's settings with the limits added for the media types that have none of their own.
/// `None` when there is nothing to add.
fn with_quotas(settings: &Value, quotas: &[(&str, UserQuotaLimit)]) -> Option<Value> {
    let mut settings = settings.as_object().cloned().unwrap_or_default();
    let mut all = settings.get("quotas").and_then(Value::as_object).cloned().unwrap_or_default();
    let before = all.len();
    for (media_type, quota) in quotas {
        all.entry((*media_type).to_string()).or_insert_with(|| json!(quota));
    }
    (all.len() != before).then(|| {
        settings.insert("quotas".into(), Value::Object(all));
        Value::Object(settings)
    })
}

// ----- request settings ------------------------------------------------------------------------

/// Seerr's settings for Discover and the blocklist that hold text: the name there (the older
/// one second), the name here and what a value has to be like.
const TEXTS: &[(&[&str], &str, Text)] = &[
    (&["discoverRegion", "region"], "discoverRegion", Text::Region),
    (&["streamingRegion"], "streamingRegion", Text::Region),
    (&["originalLanguage"], "originalLanguage", Text::Languages),
    (&["locale"], "discoverLanguage", Text::Locale),
    (&["youtubeUrl"], "youtubeUrl", Text::Address),
    (&["blocklistRegion", "blacklistRegion"], "blocklistRegion", Text::Region),
    (&["blocklistLanguage", "blacklistLanguage"], "blocklistLanguage", Text::Language),
];

#[derive(Debug, Clone, Copy)]
enum Text {
    Region,
    Locale,
    Language,
    Languages,
    Address,
}

impl Text {
    /// Why Mediarr's setting does not take `value`.
    fn refusal(self, value: &str) -> Option<&'static str> {
        let (takes, why) = match self {
            Text::Region => (value.len() <= 2, "Mediarr takes one region of two letters"),
            Text::Locale => (value.len() <= 10, "Mediarr takes a language code"),
            Text::Language => (value.len() <= 10 && !value.contains('|'), "Mediarr takes one language here"),
            Text::Languages => (value.len() <= 100, "the list of languages is too long"),
            Text::Address => (
                value.len() <= 500
                    && (value.starts_with("http://") || value.starts_with("https://"))
                    && !value.contains(char::is_whitespace),
                "Mediarr takes an http or https address",
            ),
        };
        (!takes).then_some(why)
    }
}

/// The settings of Seerr that are taken over, or used for something else than these.
const TAKEN: &[&str] = &[
    "partialRequestsEnabled",
    "enableSpecialEpisodes",
    "hideAvailable",
    "hideBlacklisted",
    "hideBlocklisted",
    "hideRequested",
    "blacklistedTags",
    "blocklistedTags",
    "blacklistedTagsLimit",
    "blocklistedTagsLimit",
    "defaultQuotas",
    "defaultPermissions",
    "localLogin",
    "newPlexLogin",
    "mediaServerLogin",
    "mediaServerType",
];

/// What Seerr's settings are remembered under, by their place here or their name there.
const SETTINGS: &str = "requestSettings";

/// The settings of Seerr that go into Mediarr's in this run, each with its place, its name for
/// the report and its fingerprint.
#[derive(Default)]
struct Taken(Vec<(String, String, String)>);

impl Taken {
    /// Whether a setting is taken: not when Seerr still says of it what it said in an earlier
    /// run, for then it stays as it is here.
    fn takes(&mut self, ctx: &Ctx, src: &SourceData, place: &str, name: &str, said: &Value) -> bool {
        let print = print::of(said);
        if ctx.same(src, SETTINGS, place, &print).is_some() {
            return false;
        }
        self.0.push((place.to_string(), name.to_string(), print));
        true
    }

    /// Takes a setting of which Seerr says what it said before.
    fn again(&mut self, place: &str, name: &str, said: &Value) {
        self.0.push((place.to_string(), name.to_string(), print::of(said)));
    }

    /// Leaves out a setting that has no place here after all.
    fn leave(&mut self, place: &str) {
        self.0.retain(|(taken, _, _)| taken != place);
    }
}

/// Reports a setting of Seerr's that has no place here, once for each value it has.
fn not_here(
    ctx: &mut Ctx,
    src: &SourceData,
    area: impl Into<String>,
    (setting, said): (&str, &Value),
    shown: Option<String>,
    why: impl Into<String>,
) {
    let area = area.into();
    if !ctx.said(src, SETTINGS, &format!("elsewhere:{area}:{setting}"), said) {
        ctx.tally.unmapped(&src.key, area, setting, shown, why);
    }
}

/// Puts Seerr's main settings for Discover, requests and the blocklist into Mediarr's.
fn main_settings(
    ctx: &mut Ctx,
    src: &SourceData,
    main: &Value,
    requests: &mut Map<String, Value>,
    taken: &mut Taken,
) {
    for (from, to) in [
        ("partialRequestsEnabled", "partialRequests"),
        ("enableSpecialEpisodes", "allowSpecials"),
        ("hideAvailable", "hideAvailable"),
        ("hideRequested", "hideRequested"),
        ("hideBlacklisted", "hideBlocklisted"),
        ("hideBlocklisted", "hideBlocklisted"),
    ] {
        if let Some(b) = v::b(main, from)
            && taken.takes(ctx, src, from, from, &json!(b))
        {
            requests.insert(to.into(), json!(b));
        }
    }
    for (names, to, kind) in TEXTS {
        let Some((from, value)) = names.iter().find_map(|name| Some((*name, v::s(main, name)?))) else {
            continue;
        };
        match kind.refusal(&value) {
            None if taken.takes(ctx, src, from, from, &json!(value)) => {
                requests.insert((*to).into(), json!(value));
            }
            None => {}
            Some(why) => {
                not_here(ctx, src, "request settings", (from, &json!(value)), Some(value.clone()), why);
            }
        }
    }
    // Keywords whose titles are put on the blocklist, by their TMDB ids.
    let tags = v::s(main, "blocklistedTags").or_else(|| v::s(main, "blacklistedTags"));
    let pages = v::i(main, "blocklistedTagsLimit").or_else(|| v::i(main, "blacklistedTagsLimit"));
    if let Some(tags) = tags
        && taken.takes(ctx, src, "blocklistedTags", "blocklistedTags", &json!([tags, pages]))
    {
        let ids: Vec<i64> =
            tags.split(',').filter_map(|t| t.trim().parse().ok()).filter(|id| *id > 0).collect();
        if ids.len() > 200 {
            ctx.tally.unmapped(
                &src.key,
                "request settings",
                "blocklistedTags",
                Some(tags),
                "Mediarr takes at most 200 keywords; the first 200 were kept",
            );
        }
        requests.insert("blocklistedKeywords".into(), json!(ids.iter().take(200).collect::<Vec<_>>()));
        if let Some(pages) = pages {
            requests.insert("blocklistedKeywordPages".into(), json!(pages.clamp(1, 250)));
        }
    }
    let used = |key: &str| TAKEN.contains(&key) || TEXTS.iter().any(|(names, _, _)| names.contains(&key));
    for (key, value) in main.as_object().into_iter().flatten() {
        if used(key) || value.is_null() || value.as_str() == Some("") {
            continue;
        }
        let why = "Mediarr has this elsewhere or not at all";
        not_here(ctx, src, "request settings", (key, value), v::shown(key, value), why);
    }
}

/// The install of this run that a Radarr or Sonarr server of Seerr is: the one at its address,
/// else the only one that has both its folder and its profile.
fn install_of<'a>(
    ctx: &Ctx,
    installs: &[&'a SourceData],
    app: SourceApp,
    server: &Value,
) -> Option<&'a SourceData> {
    let of_app: Vec<&SourceData> = installs.iter().copied().filter(|s| s.app == Some(app)).collect();
    let (host, port) = (v::text(server, "hostname"), v::i(server, "port"));
    let base = v::text(server, "baseUrl");
    let at_address: Vec<&SourceData> = of_app
        .iter()
        .copied()
        .filter(|s| {
            ctx.addresses.get(&s.key).and_then(|a| url::Url::parse(a).ok()).is_some_and(|url| {
                url.host_str().is_some_and(|h| h.eq_ignore_ascii_case(&host))
                    && url.port_or_known_default().map(i64::from) == port
                    && url.path().trim_matches('/').eq_ignore_ascii_case(base.trim_matches('/'))
            })
        })
        .collect();
    if let [only] = at_address[..] {
        return Some(only);
    }
    let folder = v::text(server, "activeDirectory");
    let profile = v::text(server, "activeProfileName");
    let number = v::i(server, "activeProfileId");
    let folder = folder.trim_end_matches(['/', '\\']);
    let has_folder = |s: &SourceData| {
        s.list("rootFolder").iter().any(|r| v::text(r, "path").trim_end_matches(['/', '\\']) == folder)
    };
    let has_profile = |s: &SourceData, number: Option<i64>| {
        s.list("qualityProfile").iter().any(|p| {
            v::name_of(p).eq_ignore_ascii_case(&profile) && number.is_none_or(|n| v::i(p, "id") == Some(n))
        })
    };
    let holding: Vec<&SourceData> =
        of_app.iter().copied().filter(|s| has_folder(s) && has_profile(s, None)).collect();
    if let [only] = holding[..] {
        return Some(only);
    }
    // Installs that share folder and profile name may still number the profile differently.
    let numbered: Vec<&SourceData> = holding.into_iter().filter(|s| has_profile(s, number)).collect();
    match numbered[..] {
        [only] => Some(only),
        _ => None,
    }
}

pub async fn request_settings(ctx: &mut Ctx, src: &SourceData, installs: &[&SourceData]) -> Result<()> {
    for agent in src.list("seerrAgent") {
        not_here(
            ctx,
            src,
            "notifications",
            (&v::name_of(agent), &json!(true)),
            Some("enabled".into()),
            "Seerr's notifications are not imported; add a connection of this kind for requests and issues \
             under Settings, Connect",
        );
    }
    let Some(main) = src.object("settingsMain") else { return Ok(()) };
    ctx.tally.found(&src.key, "requestSettings", 1);
    let Ok(mut requests) = ctx.core.settings().get_named("requests") else {
        ctx.tally.skipped(&src.key, "requestSettings", "settings", "requests are not enabled in Mediarr");
        return Ok(());
    };
    let Ok(mut auth) = ctx.core.settings().get_named("auth") else { return Ok(()) };
    let mut taken = Taken::default();
    if let Some(obj) = requests.as_object_mut() {
        main_settings(ctx, src, main, obj, &mut taken);
        // The Radarr and Sonarr servers Seerr sends requests to: their folders and profiles
        // become the request defaults of each media type, a 4K server the 4K defaults.
        let roots = root_folders_here(ctx).await?;
        let releases = ctx.core.service::<mediarr_releases::service::Releases>();
        for (kind, media_type) in [("seerrRadarr", "movie"), ("seerrSonarr", "series")] {
            let Some(media) = obj.get_mut("media").and_then(Value::as_object_mut) else { break };
            let Some(defaults) = media.get_mut(media_type).and_then(Value::as_object_mut) else { continue };
            let planned = ctx.planned::<QualityProfile>(&format!("qualityProfile:{media_type}"));
            let profiles = match (planned, &releases) {
                (Some(planned), _) => planned,
                (None, Some(r)) => r.quality_profiles(media_type).await.unwrap_or_default(),
                (None, None) => Vec::new(),
            };
            let app = if kind == "seerrRadarr" { SourceApp::Radarr } else { SourceApp::Sonarr };
            // The version the media type's default install makes.
            let usual = ctx.core.library().registry().get(media_type).map(|d| d.default_version_name.clone());
            let names_before =
                (defaults.get("versionName").cloned(), defaults.get("fourKVersionName").cloned());
            for server in src.list(kind) {
                let four_k = v::flag(server, "is4k");
                let area = format!("request server: {}", v::name_of(server));
                if !v::flag(server, "isDefault") {
                    if four_k {
                        not_here(
                            ctx,
                            src,
                            area,
                            ("is4k", &json!("not the default")),
                            Some("true".into()),
                            "it is not the default 4K server, so Seerr sends it only what is chosen by hand",
                        );
                    }
                    continue;
                }
                let prefix = if four_k { "fourK" } else { "" };
                let key = |k: &str| {
                    if prefix.is_empty() {
                        k.to_string()
                    } else {
                        format!("{prefix}{}{}", k[..1].to_uppercase(), &k[1..])
                    }
                };
                let place = |k: &str| format!("{media_type}.{}", key(k));
                let called = |field: &str| format!("{area}: {field}");
                if let Some(dir) = v::s(server, "activeDirectory")
                    && taken.takes(
                        ctx,
                        src,
                        &place("rootFolderId"),
                        &called("activeDirectory"),
                        &json!(dir.trim_end_matches(['/', '\\'])),
                    )
                {
                    let root = root_at(ctx, &roots, media_type, &dir).await;
                    match root.filter(|r| r.media_type == media_type) {
                        Some(root) => {
                            defaults.insert(key("rootFolderId"), json!(root.id));
                        }
                        None => {
                            taken.leave(&place("rootFolderId"));
                            let why = "no root folder of Mediarr has this path";
                            ctx.tally.unmapped(&src.key, area.clone(), "activeDirectory", Some(dir), why);
                        }
                    }
                }
                if let Some(name) = v::s(server, "activeProfileName") {
                    let (at, called, said) = (place("profileId"), called("activeProfileName"), json!(name));
                    // The profiles of one name of two installs are two here when they differ.
                    let of = install_of(ctx, installs, app, server).zip(v::i(server, "activeProfileId"));
                    let own = of.and_then(|(at, id)| ctx.mapped(at, "qualityProfile", &id.to_string()));
                    let named = || profiles.iter().find(|p| p.name.eq_ignore_ascii_case(&name)).map(|p| p.id);
                    let current = defaults.get(&key("profileId")).and_then(Value::as_i64);
                    if taken.takes(ctx, src, &at, &called, &said) {
                        if let Some(id) = own.or_else(named) {
                            defaults.insert(key("profileId"), json!(id));
                        } else {
                            taken.leave(&at);
                            let why = "no quality profile of Mediarr has this name";
                            ctx.tally.unmapped(&src.key, area.clone(), "activeProfileName", Some(name), why);
                        }
                    } else if let Some((install, id)) = of
                        && let Some(id) = late_profile(ctx, install, Some(id), current, false)
                    {
                        taken.again(&at, &called, &said);
                        defaults.insert(key("profileId"), json!(id));
                    }
                }
                if four_k && taken.takes(ctx, src, &place("enabled"), &called("is4k"), &json!(true)) {
                    defaults.insert("fourKEnabled".into(), json!(true));
                }
                // Approved requests find or make their version by this name, so it has to be
                // the one the files of this server were imported under.
                match install_of(ctx, installs, app, server).zip(usual.as_deref()) {
                    Some((install, usual)) => {
                        let name = json!(version_name(install, usual));
                        if taken.takes(ctx, src, &place("versionName"), &called("version name"), &name) {
                            defaults.insert(key("versionName"), name);
                        }
                    }
                    None if four_k => not_here(
                        ctx,
                        src,
                        area.clone(),
                        ("is4k", &json!(true)),
                        Some("true".into()),
                        format!(
                            "no install of this run is this server, so 4K requests use the version {}; \
                             if your 4K files are in a version of another name, enter it in the request settings",
                            v::text(&Value::Object(defaults.clone()), "fourKVersionName")
                        ),
                    ),
                    None => {}
                }
                if v::get(server, "apiKey").is_some() {
                    not_here(
                        ctx,
                        src,
                        area,
                        ("apiKey", &json!(true)),
                        None,
                        "Mediarr sends requests to its own library; no connection to Radarr or Sonarr is needed",
                    );
                }
            }
            let name = |key: &str| defaults.get(key).and_then(Value::as_str).unwrap_or_default().trim();
            // The two versions need names of their own, or none of the request settings is taken.
            let both = json!([name("versionName"), name("fourKVersionName")]);
            if name("versionName").eq_ignore_ascii_case(name("fourKVersionName")) {
                for key in ["versionName", "fourKVersionName"] {
                    taken.leave(&format!("{media_type}.{key}"));
                }
                for (key, before) in [("versionName", names_before.0), ("fourKVersionName", names_before.1)] {
                    if let Some(before) = before {
                        defaults.insert(key.into(), before);
                    }
                }
                not_here(
                    ctx,
                    src,
                    "request settings",
                    (&format!("{media_type} versions"), &both),
                    None,
                    "Seerr's standard and 4K servers are one install here, so the version names were left as \
                     they were",
                );
            }
        }
    }
    for (seerr, media_type) in QUOTAS {
        let Some(limit) = default_quota(Some(main), seerr, "quotaLimit") else { continue };
        let days = default_quota(Some(main), seerr, "quotaDays").unwrap_or(0);
        let Some(defaults) =
            requests.get_mut("media").and_then(|m| m.get_mut(media_type)).and_then(Value::as_object_mut)
        else {
            continue;
        };
        let name = format!("defaultQuotas.{seerr}");
        if !taken.takes(ctx, src, &name, &name, &json!([limit, days])) {
            continue;
        }
        let (quota, changed) = quota_of(limit, days);
        defaults.insert("quota".into(), json!(quota));
        if let Some((number, was, why)) = changed {
            ctx.tally.unmapped(
                &src.key,
                "request settings",
                format!("defaultQuotas.{seerr}.quota{number}"),
                Some(was.to_string()),
                why,
            );
        }
    }
    if let (Some(obj), Some(permissions)) = (auth.as_object_mut(), v::i(main, "defaultPermissions"))
        && taken.takes(ctx, src, "defaultPermissions", "defaultPermissions", &json!(permissions))
    {
        obj.insert("defaultPermissions".into(), json!(permissions & !permissions::ADMIN));
    }
    if let Some(obj) = auth.as_object_mut() {
        for (from, to) in [
            ("localLogin", "localLogin"),
            ("newPlexLogin", "newMediaServerUsers"),
            ("mediaServerLogin", "jellyfinLogin"),
        ] {
            if let Some(b) = v::b(main, from)
                && taken.takes(ctx, src, from, from, &json!(b))
            {
                obj.insert(to.into(), json!(b));
            }
        }
    }
    if taken.0.is_empty() {
        ctx.tally.unchanged(&src.key, "requestSettings");
        return Ok(());
    }
    if !ctx.dry_run {
        let saved = ctx.core.settings().set_named("requests", requests).await;
        let saved_auth = ctx.core.settings().set_named("auth", auth).await;
        if let (Err(e), _) | (_, Err(e)) = (saved, saved_auth) {
            ctx.tally.failed(&src.key, "requestSettings", "settings", e.to_string());
            return Ok(());
        }
    }
    ctx.tally.merged(&src.key, "requestSettings");
    for (place, name, print) in taken.0 {
        ctx.remember_set(src, SETTINGS, &place, &name, &print).await?;
    }
    Ok(())
}

// ----- users ------------------------------------------------------------------------------------

/// What a user of Seerr may do in Mediarr. An import makes nobody but the owner an
/// administrator. Another one of Seerr, whose permissions often say nothing but that, gets
/// every other permission.
fn permissions_of(raw: i64) -> i64 {
    if raw & permissions::ADMIN != 0 { permissions::ALL & !permissions::ADMIN } else { raw }
}

fn user_type_of(record: &Value) -> (&'static str, Option<&'static str>) {
    match v::i(record, "userType") {
        Some(1) => ("plex", Some("plex")),
        Some(3) => ("jellyfin", Some("jellyfin")),
        Some(4) => ("emby", Some("emby")),
        _ => ("local", None),
    }
}

/// What of a user of Mediarr tells who a user of Seerr is.
#[derive(Debug, Clone)]
struct Account {
    id: i64,
    is_owner: bool,
    username_key: String,
    email_key: Option<String>,
    plex_id: Option<String>,
    server_user: Option<String>,
}

impl From<user::Model> for Account {
    fn from(row: user::Model) -> Self {
        Account {
            id: row.id,
            is_owner: row.is_owner,
            username_key: row.username_key,
            email_key: row.email_key,
            plex_id: row.plex_id,
            server_user: row.media_server_user_id,
        }
    }
}

/// Why nobody could sign in as the owner of a Mediarr nobody has set up yet once the users of
/// Seerr are in it, if so. The first user of Seerr becomes the owner, and with any user there
/// the page that creates the owner is no longer offered.
pub async fn nobody_can_sign_in(core: &Core, sources: &[SourceData]) -> Result<Option<String>> {
    let mut installs = super::ordered(sources);
    installs.retain(|s| super::is(s, super::SEERR) && !s.list("user").is_empty());
    let Some(first) = installs.first() else { return Ok(None) };
    let owner = user::Entity::find().filter(user::Column::IsOwner.eq(true)).one(core.db().conn()).await?;
    if owner.is_some() {
        return Ok(None);
    }
    let found =
        installs.iter().find_map(|s| Some((s, s.list("user").iter().find(|u| v::i(u, "id") == Some(1))?)));
    let why = match found {
        None => format!("{} did not say who its owner is", first.key),
        Some((src, owner)) => match user_type_of(owner).0 {
            "plex" if v::get(owner, "plexId").is_some_and(|id| !id.is_null()) => return Ok(None),
            // They sign in at the media server, which is known from the settings of Seerr alone.
            "jellyfin" | "emby"
                if v::s(owner, "jellyfinUserId").is_some()
                    && src.object("settingsJellyfin").is_some_and(|server| {
                        (v::s(server, "ip").is_some() || v::s(server, "hostname").is_some())
                            && v::s(server, "apiKey").is_some_and(|key| !v::is_masked(&json!(key)))
                    }) =>
            {
                return Ok(None);
            }
            "local" => format!("the owner of {} has a password there, which cannot be read", src.key),
            _ => format!("nothing here lets the owner of {} sign in", src.key),
        },
    };
    Ok(Some(format!(
        "Mediarr has no owner account yet, and {why}, so nobody could sign in as the owner afterwards; start \
         Mediarr once, create the owner account, and import again"
    )))
}

/// Whether both say something, and not the same.
fn differs(a: &Option<String>, b: &Option<String>) -> bool {
    a.is_some() && b.is_some() && a != b
}

pub async fn users(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("user");
    ctx.tally.found(&src.key, "user", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let conn = ctx.core.db().conn().clone();
    let mut all: Vec<Account> = match ctx.planned("user") {
        Some(accounts) => accounts,
        None => user::Entity::find().all(&conn).await?.into_iter().map(Account::from).collect(),
    };
    // The users records of this install are already.
    let mut claimed: HashSet<i64> = ctx.mapped_all(src, "user").into_values().collect();
    let mut warned_passwords = false;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let username = v::s(record, "username")
            .or_else(|| v::s(record, "plexUsername"))
            .or_else(|| v::s(record, "jellyfinUsername"))
            .or_else(|| v::s(record, "email").map(|e| e.split('@').next().unwrap_or("user").to_string()))
            .unwrap_or_else(|| format!("user{id}"));
        let email = v::s(record, "email").filter(|e| e.contains('@'));
        let email_key = email.as_deref().map(mediarr_core::text::id_key);
        let username_key = mediarr_core::text::id_key(&username);
        let plex_id = v::get(record, "plexId")
            .filter(|p| !p.is_null())
            .map(|p| p.as_str().map(str::to_string).unwrap_or_else(|| p.to_string()));
        let server_user = v::s(record, "jellyfinUserId").filter(|s| !s.is_empty());
        let owner = v::i(record, "id") == Some(1);
        let found = ctx
            .mapped(src, "user", &id)
            .and_then(|t| all.iter().find(|u| u.id == t))
            .or_else(|| if owner { all.iter().find(|u| u.is_owner) } else { None })
            .or_else(|| email_key.as_ref().and_then(|k| all.iter().find(|u| u.email_key.as_ref() == Some(k))))
            .or_else(|| plex_id.as_ref().and_then(|p| all.iter().find(|u| u.plex_id.as_ref() == Some(p))))
            .or_else(|| {
                server_user.as_ref().and_then(|s| all.iter().find(|u| u.server_user.as_ref() == Some(s)))
            })
            .or_else(|| {
                // A name alone says little: not the user another record of this install is, nor
                // one with another address, Plex account or media server account.
                all.iter().find(|u| {
                    u.username_key == username_key
                        && !claimed.contains(&u.id)
                        && !differs(&u.email_key, &email_key)
                        && !differs(&u.plex_id, &plex_id)
                        && !differs(&u.server_user, &server_user)
                })
            })
            .map(|u| u.id);
        let limits = own_limits(src, record);
        let said: Vec<_> = limits.iter().map(|(seerr, _, limit, days)| json!([seerr, limit, days])).collect();
        let print = print::of(&json!([v::i(record, "permissions"), said]));
        if ctx.same(src, "user", &id, &print).is_some() {
            match found {
                Some(existing) => {
                    ctx.tally.unchanged(&src.key, "user");
                    ctx.remember(src, "user", &id, existing).await?;
                    claimed.insert(existing);
                }
                None => {
                    ctx.tally.left_removed(&src.key, "user", &username);
                    ctx.set_aside(src, "user", &id);
                }
            }
            continue;
        }
        let quotas = own_quotas(ctx, src, &limits, &username);
        if let Some(existing) = found {
            claimed.insert(existing);
            let brought = if ctx.mapped(src, "user", &id) == Some(existing) {
                update_user(ctx, src, &id, existing, record, &quotas).await?
            } else {
                Brought::Nothing
            };
            // What Seerr says now is not remembered, so the next import tries again.
            if brought == Brought::Failed {
                continue;
            }
            // A user who was here before the import is limited too, unless they already are.
            if !ctx.dry_run
                && !quotas.is_empty()
                && ctx.mapped(src, "user", &id).is_none()
                && let Some(row) = user::Entity::find_by_id(existing).one(&conn).await?
                && !row.is_owner
                && let Some(settings) = with_quotas(&row.settings, &quotas)
            {
                let limited =
                    user::ActiveModel { id: Set(existing), settings: Set(settings), ..Default::default() };
                if let Err(e) = limited.update(&conn).await {
                    ctx.tally.failed(&src.key, "user", &username, e.to_string());
                    // Known for the rest of this run only, for what they asked for and wrote:
                    // the next import finds them as this one did, and limits them then.
                    ctx.note_key(Ctx::key(src, "user", &id), existing, None);
                    continue;
                }
            }
            ctx.tally.merged(&src.key, "user");
            if brought == Brought::Changed {
                ctx.remember_as(src, "user", &id, existing, &username, &print).await?;
            } else {
                ctx.remember_quietly(src, "user", &id, existing, &print).await?;
            }
            continue;
        }
        let raw_permissions = v::i(record, "permissions").unwrap_or(0);
        let make_owner = owner && !all.iter().any(|u| u.is_owner);
        if raw_permissions & permissions::ADMIN != 0 && !make_owner {
            ctx.tally.unmapped(
                &src.key,
                format!("user: {username}"),
                "permissions",
                Some("Admin".into()),
                "only the owner is made an administrator by the import; the user was given every other \
                 permission, and can be made an administrator in the user settings",
            );
        }
        let (user_type, server_kind) = user_type_of(record);
        if user_type == "local" && !warned_passwords {
            warned_passwords = true;
            ctx.tally.unmapped(
                &src.key,
                "users",
                "passwords",
                None,
                "passwords are not imported (they are stored in a form Mediarr does not use); local users set a new password",
            );
        }
        // A user name another user of Mediarr has gets the install's key added.
        let base: String = username.chars().take(150).collect();
        let username = std::iter::once(base.clone())
            .chain(std::iter::once(format!("{base}-{}", src.key)))
            .chain((2..).map(|n| format!("{base}-{}-{n}", src.key)))
            .find(|name| {
                let key = mediarr_core::text::id_key(name);
                !all.iter().any(|u| u.username_key == key)
            })
            .unwrap_or_else(|| base.clone());
        let mark = ctx.tally.mark();
        if username != base {
            ctx.tally.unmapped(
                &src.key,
                format!("user: {}", email.as_deref().unwrap_or(&base)),
                "username",
                Some(username.clone()),
                "another user has this name, so this one was added under another",
            );
        }
        let mut account = Account {
            id: 0,
            is_owner: make_owner,
            username_key: mediarr_core::text::id_key(&username),
            email_key: email_key.clone(),
            plex_id: plex_id.clone(),
            server_user: server_user.clone(),
        };
        if ctx.dry_run {
            ctx.tally.imported(&src.key, "user");
            account.id = ctx.placeholder();
            ctx.remember_quietly(src, "user", &id, account.id, &print).await?;
            claimed.insert(account.id);
            all.push(account);
            continue;
        }
        let now = mediarr_db::now();
        let row = user::ActiveModel {
            username_key: Set(account.username_key.clone()),
            username: Set(username.clone()),
            email_key: Set(email_key.clone()),
            email: Set(email.clone()),
            display_name: Set(v::s(record, "displayName").filter(|d| !d.is_empty())),
            // Seerr serves the pictures of Jellyfin's users itself, at a path only it has.
            avatar: Set(v::s(record, "avatar")
                .filter(|a| a.starts_with("https://") || a.starts_with("http://"))
                .map(|a| a.chars().take(1000).collect())),
            user_type: Set(user_type.into()),
            password_hash: Set(None),
            plex_id: Set(plex_id.clone()),
            plex_username: Set(v::s(record, "plexUsername")),
            plex_token: Set(None),
            media_server_kind: Set(server_kind.filter(|k| *k != "plex").map(str::to_string)),
            media_server_user_id: Set(server_user.clone()),
            media_server_username: Set(v::s(record, "jellyfinUsername")),
            permissions: Set(if make_owner { permissions::ADMIN } else { permissions_of(raw_permissions) }),
            is_owner: Set(make_owner),
            disabled: Set(false),
            settings: Set(with_quotas(&json!({}), &quotas).unwrap_or_else(|| json!({}))),
            created_at: Set(v::date(record, "createdAt").unwrap_or(now)),
            updated_at: Set(now),
            last_login_at: Set(None),
            ..Default::default()
        };
        let key = Ctx::key(src, "user", &id);
        let saved = ctx
            .core
            .db()
            .write(|txn| {
                let (row, key, print) = (row.clone(), key.clone(), print.clone());
                async move {
                    let saved = row.insert(&*txn).await?;
                    upsert(&txn, &key, saved.id, Some(&print)).await?;
                    Ok::<_, Error>(saved)
                }
            })
            .await;
        match saved {
            Ok(saved) => {
                ctx.tally.imported(&src.key, "user");
                ctx.note_key(key, saved.id, Some(&print));
                account.id = saved.id;
                claimed.insert(saved.id);
                all.push(account);
            }
            Err(e) => {
                ctx.tally.take_back(mark);
                ctx.tally.failed(&src.key, "user", &username, e.to_string());
            }
        }
    }
    ctx.plan("user", all);
    Ok(())
}

/// What became of bringing a user up to date.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Brought {
    Changed,
    /// There was nothing to change, or it is not for the import to change.
    Nothing,
    /// It could not be saved, which the report says.
    Failed,
}

/// Brings the permissions and limits of a user the import added up to what Seerr says now,
/// unless they were changed in Mediarr since.
async fn update_user(
    ctx: &mut Ctx,
    src: &SourceData,
    id: &str,
    target: i64,
    record: &Value,
    quotas: &[(&str, UserQuotaLimit)],
) -> Result<Brought> {
    let Some(row) = user::Entity::find_by_id(target).one(ctx.core.db().conn()).await? else {
        return Ok(Brought::Nothing);
    };
    // Only an account the import made carries the date Seerr made it.
    let added_by_import =
        v::date(record, "createdAt").is_some_and(|created| (row.created_at - created).num_seconds() == 0);
    if row.is_owner || !added_by_import {
        return Ok(Brought::Nothing);
    }
    let permissions = v::i(record, "permissions").map_or(row.permissions, permissions_of);
    let mut without = row.settings.clone();
    if let Some(all) = without.get_mut("quotas").and_then(Value::as_object_mut) {
        for (_, media_type) in QUOTAS {
            all.remove(media_type);
        }
    }
    let settings = with_quotas(&without, quotas).unwrap_or(without);
    let has_quota =
        |settings: &Value, media_type: &str| settings.get("quotas").and_then(|q| q.get(media_type)).cloned();
    if permissions == row.permissions
        && QUOTAS.iter().all(|(_, m)| has_quota(&settings, m) == has_quota(&row.settings, m))
    {
        return Ok(Brought::Nothing);
    }
    if !ctx.unchanged_since_import(src, "user", id, row.updated_at).await? {
        ctx.tally.unmapped(
            &src.key,
            format!("user: {}", row.username),
            "permissions",
            None,
            "the account was changed in Mediarr since it was imported, so its permissions and limits were left as they are",
        );
        return Ok(Brought::Nothing);
    }
    if ctx.dry_run {
        return Ok(Brought::Changed);
    }
    let changed = user::ActiveModel {
        id: Set(target),
        permissions: Set(permissions),
        settings: Set(settings),
        updated_at: Set(mediarr_db::now()),
        ..Default::default()
    };
    let key = Ctx::key(src, "user", id);
    let saved = ctx
        .core
        .db()
        .write(|txn| {
            let (changed, key) = (changed.clone(), key.clone());
            async move {
                changed.update(&*txn).await?;
                touch(&txn, &key).await
            }
        })
        .await;
    if let Err(e) = saved {
        ctx.tally.failed(&src.key, "user", &row.username, e.to_string());
        return Ok(Brought::Failed);
    }
    Ok(Brought::Changed)
}

// ----- requests ---------------------------------------------------------------------------------

/// Why a change in Seerr was not applied.
const CHANGED_HERE: &str = "it was changed in Mediarr since it was imported, so it was left as it is here";

/// The seasons a request asks for, each with where it stands.
fn seasons_of(record: &Value, status: &'static str) -> Vec<(i32, &'static str)> {
    v::arr(record, "seasons")
        .iter()
        .filter_map(|s| {
            let number = v::i32_of(s, "seasonNumber")?;
            let status = match v::i(s, "status") {
                Some(1) => "pending",
                Some(3) => "declined",
                Some(4) => "failed",
                Some(5) => "available",
                Some(_) => "approved",
                None => status,
            };
            Some((number, status))
        })
        .collect()
}

/// How many episodes each season of a library title has. A season that is asked for is
/// available once the media servers have that many.
async fn episodes_of(ctx: &Ctx, title_id: i64) -> Result<HashMap<i32, i32>> {
    let items = ctx.core.library().get_title(title_id).await?.items;
    let seasons: HashMap<i64, i32> =
        items.iter().filter(|i| i.kind == "season").filter_map(|i| Some((i.id, i.number?))).collect();
    let mut out = HashMap::new();
    for season in items.iter().filter_map(|i| seasons.get(&i.parent_id?)) {
        *out.entry(*season).or_insert(0) += 1;
    }
    Ok(out)
}

fn season_item(request_id: i64, number: i32, status: &str, expected: i32) -> request_item::ActiveModel {
    request_item::ActiveModel {
        request_id: Set(request_id),
        kind: Set("season".into()),
        number: Set(Some(number)),
        foreign_id: Set(None),
        name: Set(if number == 0 { "Specials".into() } else { format!("Season {number}") }),
        expected: Set(expected),
        status: Set(status.into()),
        ..Default::default()
    }
}

/// Brings a request imported before up to where it stands in Seerr now.
async fn update_request(
    ctx: &mut Ctx,
    src: &SourceData,
    id: &str,
    target: i64,
    record: &Value,
    (media_type, tmdb, label): (&str, i64, &str),
) -> Result<()> {
    let conn = ctx.core.db().conn().clone();
    // One that was deleted here stays deleted.
    let Some(row) = request::Entity::find_by_id(target).one(&conn).await? else {
        ctx.tally.left_removed(&src.key, "request", label);
        return Ok(());
    };
    let print = request_print(record, media_type, tmdb);
    if ctx.same(src, "request", id, &print).is_some() {
        ctx.tally.unchanged(&src.key, "request");
        return Ok(());
    }
    if row.media_type != media_type || row.foreign_id != tmdb.to_string() {
        ctx.tally.skipped(&src.key, "request", label, "its number stands for another request here");
        return Ok(());
    }
    let status = request_status(record);
    let seasons = seasons_of(record, status);
    let items = request_item::Entity::find()
        .filter(request_item::Column::RequestId.eq(target))
        .filter(request_item::Column::Kind.eq("season"))
        .all(&conn)
        .await?;
    let added: Vec<(i32, &str)> = seasons
        .iter()
        .filter(|(number, _)| !items.iter().any(|i| i.number == Some(*number)))
        .copied()
        .collect();
    let mut moved: Vec<(i64, &str)> = Vec::new();
    let mut dropped: Vec<i64> = Vec::new();
    for item in &items {
        match seasons.iter().find(|(number, _)| item.number == Some(*number)) {
            // Mediarr finds files by itself, and Seerr may not have seen them yet.
            Some((_, new)) if item.status == "available" && matches!(*new, "pending" | "approved") => {}
            Some((_, new)) if item.status != *new => moved.push((item.id, new)),
            Some(_) => {}
            None if !seasons.is_empty() && item.status != "available" => dropped.push(item.id),
            None => {}
        }
    }
    if row.status == status && added.is_empty() && moved.is_empty() && dropped.is_empty() {
        ctx.tally.merged(&src.key, "request");
        return ctx.remember_quietly(src, "request", id, target, &print).await;
    }
    if !ctx.unchanged_since_import(src, "request", id, row.updated_at).await? {
        ctx.tally.skipped(&src.key, "request", label, CHANGED_HERE);
        return ctx.remember_quietly(src, "request", id, target, &print).await;
    }
    ctx.tally.merged(&src.key, "request");
    if ctx.dry_run {
        return ctx.remember_as(src, "request", id, target, label, &print).await;
    }
    let episodes = match row.title_id {
        Some(title) if !added.is_empty() => episodes_of(ctx, title).await.unwrap_or_default(),
        _ => HashMap::new(),
    };
    let now = mediarr_db::now();
    let changed = request::ActiveModel {
        id: Set(target),
        status: Set(status.into()),
        modified_by: Set(user_of(ctx, src, record, "modifiedBy").filter(|u| *u > 0).or(row.modified_by)),
        updated_at: Set(v::date(record, "updatedAt").map_or(now, |at| at.min(now))),
        ..Default::default()
    };
    let key = Ctx::key(src, "request", id);
    let (added, moved, dropped, episodes) = (&added, &moved, &dropped, &episodes);
    let saved = ctx
        .core
        .db()
        .write(|txn| {
            let (changed, key) = (changed.clone(), key.clone());
            async move {
                changed.update(&*txn).await?;
                for (number, status) in added {
                    let expected = episodes.get(number).copied().unwrap_or(0);
                    season_item(target, *number, status, expected).insert(&*txn).await?;
                }
                for (item, status) in moved {
                    let item = request_item::ActiveModel {
                        id: Set(*item),
                        status: Set((*status).into()),
                        ..Default::default()
                    };
                    item.update(&*txn).await?;
                }
                for item in dropped {
                    request_item::Entity::delete_by_id(*item).exec(&*txn).await?;
                }
                touch(&txn, &key).await
            }
        })
        .await;
    match saved {
        Ok(()) => ctx.remember_as(src, "request", id, target, label, &print).await,
        Err(e) => {
            ctx.tally.failed(&src.key, "request", label, e.to_string());
            Ok(())
        }
    }
}

/// The fingerprint of a request: what it is for and where it stands.
fn request_print(record: &Value, media_type: &str, tmdb: i64) -> String {
    let status = request_status(record);
    let mut seasons = seasons_of(record, status);
    seasons.sort_unstable();
    print::of(&json!([media_type, tmdb, v::flag(record, "is4k"), status, seasons]))
}

fn request_status(record: &Value) -> &'static str {
    let media_status = v::at(record, &["media", if v::flag(record, "is4k") { "status4k" } else { "status" }])
        .and_then(v::as_i64);
    match v::i(record, "status") {
        Some(1) => "pending",
        Some(3) => "declined",
        Some(4) => "failed",
        // Completed is over with, also when the title has been deleted since.
        Some(5) => "available",
        _ => match media_status {
            Some(5) => "available",
            Some(4) => "partiallyAvailable",
            _ => "approved",
        },
    }
}

/// Whether a request names every season there is of a series all of which is there: then
/// nothing of the series is missing, whichever seasons it was asked for by. Only of a series
/// that is all there does Seerr know every season.
fn names_every_season(record: &Value, seasons: &[(i32, &str)]) -> bool {
    let media = v::get(record, "media").unwrap_or(&Value::Null);
    let status = if v::flag(record, "is4k") { "status4k" } else { "status" };
    let known = v::arr(media, "seasons");
    v::i(media, status) == Some(5)
        && !known.is_empty()
        && known
            .iter()
            .filter_map(|s| v::i32_of(s, "seasonNumber"))
            .filter(|number| *number > 0)
            .all(|number| seasons.iter().any(|(asked, _)| *asked == number))
}

fn user_of(ctx: &Ctx, src: &SourceData, record: &Value, key: &str) -> Option<i64> {
    let id = v::at(record, &[key, "id"]).and_then(v::as_i64).or_else(|| v::i(record, &format!("{key}Id")))?;
    ctx.mapped(src, "user", &id.to_string())
}

async fn version_names(ctx: &Ctx) -> HashMap<(String, bool), String> {
    let mut out = HashMap::new();
    if let Ok(settings) = ctx.core.settings().get_named("requests")
        && let Some(media) = v::get(&settings, "media").and_then(Value::as_object)
    {
        for (media_type, defaults) in media {
            out.insert(
                (media_type.clone(), false),
                v::s(defaults, "versionName").unwrap_or_else(|| "Standard".into()),
            );
            out.insert(
                (media_type.clone(), true),
                v::s(defaults, "fourKVersionName").unwrap_or_else(|| "4K".into()),
            );
        }
    }
    out
}

pub async fn requests(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("request");
    ctx.tally.found(&src.key, "request", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let titles = known(ctx).await?;
    let versions = version_names(ctx).await;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let media = v::get(record, "media").cloned().unwrap_or(Value::Null);
        let kind = v::s(record, "type").or_else(|| v::s(&media, "mediaType")).unwrap_or_default();
        let Some(media_type) = media_type_of(&kind) else {
            ctx.tally.skipped(
                &src.key,
                "request",
                format!("#{id}"),
                format!("Mediarr takes no requests of {kind}"),
            );
            continue;
        };
        let Some(tmdb) = v::i(&media, "tmdbId").filter(|i| *i > 0) else {
            ctx.tally.skipped(&src.key, "request", format!("#{id}"), "it has no TMDB id");
            continue;
        };
        let library = find(&titles, media_type, &media);
        let label = library.map_or_else(|| by_number(tmdb), |t| t.1.clone());
        if let Some(target) = ctx.mapped(src, "request", &id) {
            update_request(ctx, src, &id, target, record, (media_type, tmdb, &label)).await?;
            continue;
        }
        let Some(requested_by) = user_of(ctx, src, record, "requestedBy") else {
            ctx.tally.skipped(&src.key, "request", &label, "the user who asked for it is not in Mediarr");
            continue;
        };
        ctx.tally.imported(&src.key, "request");
        if ctx.dry_run {
            continue;
        }
        let four_k = v::flag(record, "is4k");
        let status = request_status(record);
        let seasons = seasons_of(record, status);
        // A title that is not in the library leaves the numbers open.
        let episodes = match library {
            Some((title, _, _)) if !seasons.is_empty() => episodes_of(ctx, *title).await.unwrap_or_default(),
            _ => HashMap::new(),
        };
        let now = mediarr_db::now();
        let row = request::ActiveModel {
            media_type: Set(media_type.into()),
            source: Set("tmdb".into()),
            foreign_id: Set(tmdb.to_string()),
            ids: Set(Value::Object(ids_of(&media))),
            title: Set(label.chars().take(500).collect()),
            year: Set(library.and_then(|t| t.2)),
            poster: Set(None),
            backdrop: Set(None),
            status: Set(status.into()),
            version_name: Set(versions
                .get(&(media_type.to_string(), four_k))
                .cloned()
                .unwrap_or_else(|| if four_k { "4K".into() } else { "Standard".into() })),
            is_4k: Set(four_k),
            whole: Set(media_type == "movie" || seasons.is_empty() || names_every_season(record, &seasons)),
            requested_by: Set(requested_by),
            modified_by: Set(user_of(ctx, src, record, "modifiedBy").filter(|u| *u > 0)),
            decline_reason: Set(None),
            profile_id: Set(None),
            root_folder_id: Set(None),
            tags: Set(json!([])),
            title_id: Set(library.map(|t| t.0)),
            version_id: Set(None),
            auto_requested: Set(v::flag(record, "isAutoRequest")),
            note: Set(None),
            created_at: Set(v::date(record, "createdAt").unwrap_or(now)),
            updated_at: Set(v::date(record, "updatedAt").map_or(now, |at| at.min(now))),
            ..Default::default()
        };
        let key = Ctx::key(src, "request", &id);
        let print = request_print(record, media_type, tmdb);
        let (seasons, episodes, said) = (&seasons, &episodes, print.as_str());
        let saved = ctx
            .core
            .db()
            .write(|txn| {
                let (row, key) = (row.clone(), key.clone());
                async move {
                    let saved = row.insert(&*txn).await?;
                    for (number, status) in seasons {
                        let expected = episodes.get(number).copied().unwrap_or(0);
                        season_item(saved.id, *number, status, expected).insert(&*txn).await?;
                    }
                    upsert(&txn, &key, saved.id, Some(said)).await?;
                    Ok::<_, Error>(saved.id)
                }
            })
            .await;
        match saved {
            Ok(saved) => ctx.note_key(key, saved, Some(&print)),
            Err(e) => ctx.tally.failed(&src.key, "request", &label, e.to_string()),
        }
    }
    Ok(())
}

// ----- issues -----------------------------------------------------------------------------------

/// Has the names and pictures of the titles looked up, which Seerr does not hand out.
pub async fn name_soon(ctx: &Ctx, src: &SourceData) -> Result<()> {
    if ctx.dry_run || (src.list("request").is_empty() && src.list("issue").is_empty()) {
        return Ok(());
    }
    let commands = ctx.core.commands();
    commands.push(AVAILABILITY_SYNC, Value::Null, Priority::Normal, Trigger::System).await?;
    Ok(())
}

pub async fn issues(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let records = src.list("issue");
    ctx.tally.found(&src.key, "issue", records.len());
    if records.is_empty() {
        return Ok(());
    }
    let titles = known(ctx).await?;
    for record in records {
        let Some(id) = v::source_id(record) else { continue };
        let comments = v::arr(record, "comments");
        ctx.tally.found(&src.key, "issueComment", comments.len());
        let media = v::get(record, "media").cloned().unwrap_or(Value::Null);
        let Some(media_type) = v::s(&media, "mediaType").as_deref().and_then(media_type_of) else {
            ctx.tally.skipped(&src.key, "issue", format!("#{id}"), "its title is not a movie or a series");
            continue;
        };
        let Some(tmdb) = v::i(&media, "tmdbId").filter(|i| *i > 0) else {
            ctx.tally.skipped(&src.key, "issue", format!("#{id}"), "it has no TMDB id");
            continue;
        };
        let library = find(&titles, media_type, &media);
        let label = library.map_or_else(|| by_number(tmdb), |t| t.1.clone());
        if let Some(target) = ctx.mapped(src, "issue", &id) {
            update_issue(ctx, src, &id, target, record, (media_type, tmdb, &label)).await?;
            continue;
        }
        let Some(created_by) = user_of(ctx, src, record, "createdBy") else {
            ctx.tally.skipped(&src.key, "issue", &label, "the user who opened it is not in Mediarr");
            continue;
        };
        let mut kept = Vec::new();
        for c in comments {
            match user_of(ctx, src, c, "user") {
                Some(user) => kept.push((user, c)),
                None => ctx.tally.skipped(&src.key, "issueComment", &label, "its writer is not in Mediarr"),
            }
        }
        if ctx.dry_run {
            ctx.tally.imported(&src.key, "issue");
            for _ in &kept {
                ctx.tally.imported(&src.key, "issueComment");
            }
            continue;
        }
        let now = mediarr_db::now();
        let issue_type = match v::i(record, "issueType") {
            Some(1) => "video",
            Some(2) => "audio",
            Some(3) => "subtitles",
            _ => "other",
        };
        let row = issue::ActiveModel {
            media_type: Set(media_type.into()),
            source: Set("tmdb".into()),
            foreign_id: Set(tmdb.to_string()),
            title: Set(label.chars().take(500).collect()),
            poster: Set(None),
            issue_type: Set(issue_type.into()),
            status: Set(issue_status(record).into()),
            season: Set(v::i32_of(record, "problemSeason").filter(|s| *s > 0)),
            episode: Set(v::i32_of(record, "problemEpisode").filter(|e| *e > 0)),
            // Seerr does not say of an issue whether it is about the 4K copy.
            is_4k: Set(false),
            created_by: Set(created_by),
            modified_by: Set(user_of(ctx, src, record, "modifiedBy").filter(|u| *u > 0)),
            created_at: Set(v::date(record, "createdAt").unwrap_or(now)),
            updated_at: Set(v::date(record, "updatedAt").map_or(now, |at| at.min(now))),
            ..Default::default()
        };
        let comment_rows: Vec<(Option<MapKey>, String, comment::ActiveModel)> = kept
            .iter()
            .map(|(user, c)| {
                let key = v::source_id(c).map(|c| Ctx::key(src, "issueComment", &c));
                (key, comment_print(c), comment_of(c, *user))
            })
            .collect();
        let key = Ctx::key(src, "issue", &id);
        let print = issue_print(record, media_type, tmdb);
        let (comment_rows, said) = (&comment_rows, print.as_str());
        let saved = ctx
            .core
            .db()
            .write(|txn| {
                let (row, key) = (row.clone(), key.clone());
                async move {
                    let saved = row.insert(&*txn).await?;
                    let mut comments = Vec::new();
                    for (key, print, row) in comment_rows {
                        let mut row = row.clone();
                        row.issue_id = Set(saved.id);
                        let comment = row.insert(&*txn).await?;
                        if let Some(key) = key {
                            upsert(&txn, key, comment.id, Some(print)).await?;
                            comments.push((key.clone(), print.clone(), comment.id));
                        }
                    }
                    upsert(&txn, &key, saved.id, Some(said)).await?;
                    Ok::<_, Error>((saved.id, comments))
                }
            })
            .await;
        match saved {
            Ok((saved, comments)) => {
                ctx.tally.imported(&src.key, "issue");
                for _ in &kept {
                    ctx.tally.imported(&src.key, "issueComment");
                }
                ctx.note_key(key, saved, Some(&print));
                for (key, print, comment) in comments {
                    ctx.note_key(key, comment, Some(&print));
                }
            }
            Err(e) => ctx.tally.failed(&src.key, "issue", &label, e.to_string()),
        }
    }
    Ok(())
}

fn issue_status(record: &Value) -> &'static str {
    if v::i(record, "status") == Some(2) { "resolved" } else { "open" }
}

/// The fingerprint of an issue: what it is about and whether it is resolved. Its comments have
/// their own.
fn issue_print(record: &Value, media_type: &str, tmdb: i64) -> String {
    print::of(&json!([media_type, tmdb, issue_status(record)]))
}

fn comment_print(record: &Value) -> String {
    print::of(&json!(v::text(record, "message")))
}

/// A comment of Seerr written by `user`, for the issue the caller names.
fn comment_of(record: &Value, user: i64) -> comment::ActiveModel {
    let now = mediarr_db::now();
    comment::ActiveModel {
        user_id: Set(user),
        message: Set(v::text(record, "message")),
        created_at: Set(v::date(record, "createdAt").unwrap_or(now)),
        updated_at: Set(v::date(record, "updatedAt").map_or(now, |at| at.min(now))),
        ..Default::default()
    }
}

/// Brings an issue imported before up to Seerr: whether it is resolved, its new comments and
/// the comments edited there.
async fn update_issue(
    ctx: &mut Ctx,
    src: &SourceData,
    id: &str,
    target: i64,
    record: &Value,
    (media_type, tmdb, label): (&str, i64, &str),
) -> Result<()> {
    let conn = ctx.core.db().conn().clone();
    let comments = v::arr(record, "comments");
    let row = issue::Entity::find_by_id(target).one(&conn).await?;
    // One that was deleted here stays deleted.
    let Some(row) = row else {
        ctx.tally.left_removed(&src.key, "issue", label);
        ctx.tally.left_with_theirs(&src.key, "issueComment", comments.len(), 0);
        return Ok(());
    };
    if row.media_type != media_type || row.foreign_id != tmdb.to_string() {
        ctx.tally.skipped(&src.key, "issue", label, "its number stands for another issue here");
        return Ok(());
    }
    let status = issue_status(record);
    let print = issue_print(record, media_type, tmdb);
    if ctx.same(src, "issue", id, &print).is_some() {
        ctx.tally.unchanged(&src.key, "issue");
    } else if row.status == status {
        ctx.tally.merged(&src.key, "issue");
        ctx.remember_quietly(src, "issue", id, target, &print).await?;
    } else if !ctx.unchanged_since_import(src, "issue", id, row.updated_at).await? {
        ctx.tally.skipped(&src.key, "issue", label, CHANGED_HERE);
        ctx.remember_quietly(src, "issue", id, target, &print).await?;
    } else {
        ctx.tally.merged(&src.key, "issue");
        if ctx.dry_run {
            ctx.remember_as(src, "issue", id, target, label, &print).await?;
        } else {
            let now = mediarr_db::now();
            let changed = issue::ActiveModel {
                id: Set(target),
                status: Set(status.into()),
                modified_by: Set(user_of(ctx, src, record, "modifiedBy")
                    .filter(|u| *u > 0)
                    .or(row.modified_by)),
                updated_at: Set(v::date(record, "updatedAt").map_or(now, |at| at.min(now))),
                ..Default::default()
            };
            let key = Ctx::key(src, "issue", id);
            let saved = ctx
                .core
                .db()
                .write(|txn| {
                    let (changed, key) = (changed.clone(), key.clone());
                    async move {
                        changed.update(&*txn).await?;
                        touch(&txn, &key).await
                    }
                })
                .await;
            match saved {
                Ok(()) => ctx.remember_as(src, "issue", id, target, label, &print).await?,
                Err(e) => ctx.tally.failed(&src.key, "issue", label, e.to_string()),
            }
        }
    }

    let here = comment::Entity::find().filter(comment::Column::IssueId.eq(target)).all(&conn).await?;
    for c in comments {
        let Some(comment_id) = v::source_id(c) else { continue };
        let message = v::text(c, "message");
        let print = comment_print(c);
        let key = Ctx::key(src, "issueComment", &comment_id);
        if let Some(known) = ctx.mapped(src, "issueComment", &comment_id) {
            let Some(old) = here.iter().find(|h| h.id == known) else {
                ctx.tally.left_removed(&src.key, "issueComment", label);
                continue;
            };
            if ctx.same(src, "issueComment", &comment_id, &print).is_some() {
                ctx.tally.unchanged(&src.key, "issueComment");
                continue;
            }
            let written_here = old.message != message
                && !ctx.unchanged_since_import(src, "issueComment", &comment_id, old.updated_at).await?;
            if written_here {
                ctx.tally.skipped(&src.key, "issueComment", label, CHANGED_HERE);
            } else {
                ctx.tally.merged(&src.key, "issueComment");
            }
            if written_here || old.message == message {
                ctx.remember_quietly(src, "issueComment", &comment_id, known, &print).await?;
                continue;
            }
            if ctx.dry_run {
                ctx.remember_as(src, "issueComment", &comment_id, known, label, &print).await?;
                continue;
            }
            let mut changed = comment_of(c, user_of(ctx, src, c, "user").unwrap_or(old.user_id));
            changed.id = Set(known);
            let saved = ctx
                .core
                .db()
                .write(|txn| {
                    let (changed, key) = (changed.clone(), key.clone());
                    async move {
                        changed.update(&*txn).await?;
                        touch(&txn, &key).await
                    }
                })
                .await;
            match saved {
                Ok(()) => {
                    ctx.remember_as(src, "issueComment", &comment_id, known, label, &print).await?;
                }
                Err(e) => ctx.tally.failed(&src.key, "issueComment", label, e.to_string()),
            }
            continue;
        }
        let Some(user) = user_of(ctx, src, c, "user") else {
            ctx.tally.skipped(&src.key, "issueComment", label, "its writer is not in Mediarr");
            continue;
        };
        // One imported without its number being kept is known by writer, time and words.
        let written = v::date(c, "createdAt");
        if let Some(old) = here.iter().find(|h| {
            h.user_id == user
                && h.message == message
                && written.is_some_and(|at| (h.created_at - at).num_seconds() == 0)
        }) {
            ctx.tally.merged(&src.key, "issueComment");
            ctx.remember_quietly(src, "issueComment", &comment_id, old.id, &print).await?;
            continue;
        }
        ctx.tally.imported(&src.key, "issueComment");
        if ctx.dry_run {
            continue;
        }
        let mut new = comment_of(c, user);
        new.issue_id = Set(target);
        let said = print.as_str();
        let saved = ctx
            .core
            .db()
            .write(|txn| {
                let (new, key) = (new.clone(), key.clone());
                async move {
                    let saved = new.insert(&*txn).await?;
                    upsert(&txn, &key, saved.id, Some(said)).await?;
                    Ok::<_, Error>(saved.id)
                }
            })
            .await;
        match saved {
            Ok(saved) => ctx.note_key(key, saved, Some(&print)),
            Err(e) => ctx.tally.failed(&src.key, "issueComment", label, e.to_string()),
        }
    }
    Ok(())
}

// ----- media servers ----------------------------------------------------------------------------

/// A media server an install knows: Seerr's Plex and Jellyfin settings, or the Plex, Emby and
/// Jellyfin notifications of Radarr, Sonarr and Lidarr.
struct Found {
    source_id: String,
    name: String,
    kind: &'static str,
    /// Whether the install says what the server is, rather than its kind being a guess.
    kind_known: bool,
    host: String,
    port: i32,
    use_ssl: bool,
    url_base: String,
    token: Option<String>,
    /// Where the install hides the token, when it does.
    hidden: Option<(String, &'static str)>,
    external_url: Option<String>,
    scan_on_import: bool,
}

/// The kinds under which the address and the token are remembered that an install gave for a media
/// server, so that a later import can tell them from what was entered here.
const ADDRESS: &str = "mediaServerAddress";
const TOKEN: &str = "mediaServerToken";

/// The fingerprint of where a media server is.
fn address_print(host: &str, port: i32, use_ssl: bool, url_base: &str) -> String {
    let host = host.trim().to_lowercase();
    print::of(&json!([host, port, use_ssl, url_base.trim().trim_matches('/')]))
}

/// The fingerprint of where Mediarr has a media server.
fn place_of(server: &server_row::Model) -> String {
    address_print(&server.host, server.port, server.use_ssl, &server.url_base)
}

/// Whether an install gave this address or token of a media server when it was last imported.
fn given_before(ctx: &Ctx, src: &SourceData, kind: &str, id: &str, print: &str) -> bool {
    ctx.mapped(src, kind, id).is_some() && !ctx.changed(src, kind, id, print)
}

/// Remembers the address and the token an install gives for the media server `target`.
async fn remember_given(ctx: &mut Ctx, src: &SourceData, server: &Found, target: i64) -> Result<()> {
    let id = &server.source_id;
    ctx.remember_quietly(src, ADDRESS, id, target, &server.address()).await?;
    if let Some(token) = &server.token {
        ctx.remember_quietly(src, TOKEN, id, target, &print::of(&json!(token))).await?;
    }
    Ok(())
}

/// Whether every other install that has the media server `target` says it is where `server` says.
/// `all` are the installs of the run: one that is not among them says nothing.
fn all_say(ctx: &Ctx, src: &SourceData, all: &[&SourceData], server: &Found, target: i64) -> bool {
    ctx.others_behind(src, "mediaServer", target).into_iter().all(|(app, instance, id)| {
        let Some(of) = all.iter().find(|s| s.app == Some(app) && s.instance == instance) else {
            return false;
        };
        match found_servers(of).into_iter().find(|s| s.source_id == id) {
            Some(theirs) => theirs.host.eq_ignore_ascii_case(&server.host) && theirs.port == server.port,
            // It was removed there.
            None => of.problems.is_empty(),
        }
    })
}

impl Found {
    fn address(&self) -> String {
        address_print(&self.host, self.port, self.use_ssl, &self.url_base)
    }

    fn print(&self) -> String {
        print::of(&json!([
            self.kind,
            self.kind_known,
            self.name,
            self.host,
            self.port,
            self.use_ssl,
            self.url_base,
            self.token,
            self.hidden.is_some(),
            self.external_url,
            self.scan_on_import,
        ]))
    }
}

/// A token as the install gives it, or where it hides it.
fn token_of(
    area: &str,
    value: Option<&Value>,
    field: &'static str,
) -> (Option<String>, Option<(String, &'static str)>) {
    match value {
        Some(v) if v::is_masked(v) => (None, Some((area.to_string(), field))),
        Some(Value::String(s)) if !s.is_empty() => (Some(s.clone()), None),
        _ => (None, None),
    }
}

fn found_servers(src: &SourceData) -> Vec<Found> {
    let mut out = Vec::new();
    if let Some(plex) = src.object("settingsPlex")
        && let Some(host) = v::s(plex, "ip").filter(|h| !h.is_empty())
    {
        let (token, hidden) = token_of("Plex", v::get(plex, "token"), "token");
        out.push(Found {
            source_id: "plex".into(),
            name: v::s(plex, "name").filter(|n| !n.is_empty()).unwrap_or_else(|| "Plex".into()),
            kind: "plex",
            kind_known: true,
            host,
            port: v::i32_of(plex, "port").unwrap_or(32400),
            use_ssl: v::flag(plex, "useSsl"),
            url_base: String::new(),
            token,
            hidden,
            external_url: v::s(plex, "webAppUrl").filter(|u| !u.is_empty()),
            scan_on_import: false,
        });
    }
    if let Some(jf) = src.object("settingsJellyfin")
        && let Some(host) = v::s(jf, "ip").or_else(|| v::s(jf, "hostname")).filter(|h| !h.is_empty())
    {
        // Seerr says which of the two it signs in to; the server's name is all there is when
        // that was not read.
        let said = src.object("settingsMain").and_then(|main| match v::i(main, "mediaServerType") {
            Some(2) => Some("jellyfin"),
            Some(3) => Some("emby"),
            _ => None,
        });
        let kind = said.unwrap_or_else(|| {
            let emby = src.app == Some(SourceApp::Jellyseerr)
                && v::s(jf, "name").is_some_and(|n| n.to_lowercase().contains("emby"));
            if emby { "emby" } else { "jellyfin" }
        });
        let (token, hidden) = token_of("Jellyfin", v::get(jf, "apiKey"), "apiKey");
        out.push(Found {
            source_id: "jellyfin".into(),
            name: v::s(jf, "name").filter(|n| !n.is_empty()).unwrap_or_else(|| "Jellyfin".into()),
            kind,
            kind_known: said.is_some(),
            host,
            port: v::i32_of(jf, "port").unwrap_or(8096),
            use_ssl: v::flag(jf, "useSsl"),
            url_base: v::text(jf, "urlBase"),
            token,
            hidden,
            external_url: v::s(jf, "externalHostname").filter(|u| !u.is_empty()),
            scan_on_import: false,
        });
    }
    for n in src.list("notification") {
        let implementation = v::text(n, "implementation");
        let kind = match implementation.as_str() {
            "PlexServer" => "plex",
            "MediaBrowser" | "Emby" | "Jellyfin" => "jellyfin",
            _ => continue,
        };
        let Some(id) = v::source_id(n) else { continue };
        let settings = v::settings_of(n);
        let field = |k: &str| settings.get(k).cloned();
        let Some(host) = field("host").and_then(|h| h.as_str().map(str::to_string)).filter(|h| !h.is_empty())
        else {
            continue;
        };
        let area = format!("media server: {}", v::name_of(n));
        let field_of_token = if kind == "plex" { "authToken" } else { "apiKey" };
        let (token, hidden) = token_of(&area, settings.get(field_of_token), field_of_token);
        out.push(Found {
            source_id: format!("notification:{id}"),
            name: v::name_of(n),
            kind,
            kind_known: kind == "plex",
            host,
            port: field("port")
                .and_then(|p| v::as_i64(&p))
                .and_then(|p| i32::try_from(p).ok())
                .unwrap_or(if kind == "plex" { 32400 } else { 8096 }),
            use_ssl: field("useSsl").and_then(|b| b.as_bool()).unwrap_or(false),
            url_base: field("urlBase").and_then(|u| u.as_str().map(str::to_string)).unwrap_or_default(),
            token,
            hidden,
            external_url: None,
            scan_on_import: field("updateLibrary").and_then(|b| b.as_bool()).unwrap_or(true),
        });
    }
    out
}

/// Brings over the media servers an install knows. `all` are the installs of the run.
pub async fn media_servers(ctx: &mut Ctx, src: &SourceData, all: &[&SourceData]) -> Result<()> {
    let found = found_servers(src);
    ctx.tally.found(&src.key, "mediaServer", found.len());
    if found.is_empty() {
        return Ok(());
    }
    let conn = ctx.core.db().conn().clone();
    let mut existing = server_row::Entity::find().all(&conn).await?;
    for server in found {
        let print = server.print();
        let id = server.source_id.clone();
        let here = |t| existing.iter().any(|s| s.id == t);
        match ctx.since(src, "mediaServer", &id, &server.name, &print, here) {
            Since::Take => {}
            Since::Same(target) => {
                remember_given(ctx, src, &server, target).await?;
                continue;
            }
            Since::Removed => continue,
        }
        if let Some((area, field)) = &server.hidden {
            ctx.tally.masked(&src.key, area.clone(), *field);
        }
        if id == "plex" && server.token.is_none() {
            ctx.tally.unmapped(
                &src.key,
                "media server: Plex",
                "token",
                None,
                "Seerr signs in to Plex with its owner's account; sign in to Plex again in Mediarr's media server settings",
            );
        }
        // Jellyfin and Emby cannot both answer at one address, and the notifications of the
        // other applications do not tell them apart.
        let plex = server.kind == "plex";
        let same = existing.iter().position(|s| {
            (s.kind == "plex") == plex && s.host.eq_ignore_ascii_case(&server.host) && s.port == server.port
        });
        let address = format!("{plex}|{}|{}", server.host, server.port);
        if let Some(planned) = ctx.planned_named("mediaServer", &address) {
            ctx.tally.merged(&src.key, "mediaServer");
            ctx.remember_quietly(src, "mediaServer", &id, planned, &print).await?;
            continue;
        }
        // One whose address was corrected here is still the same server, and so is one that has
        // moved for every install that has it.
        let before = ctx.mapped(src, "mediaServer", &id);
        let was = before.and_then(|t| existing.iter().position(|s| s.id == t && (s.kind == "plex") == plex));
        let from_there =
            |s: &server_row::Model| ctx.overwrite || given_before(ctx, src, ADDRESS, &id, &place_of(s));
        let moves = |s: &server_row::Model| from_there(s) && all_say(ctx, src, all, &server, s.id);
        let same = same.or(was.filter(|n| !from_there(&existing[*n]) || moves(&existing[*n])));
        if let Some(n) = same {
            let known = before == Some(existing[n].id);
            let moved = known && place_of(&existing[n]) != server.address() && moves(&existing[n]);
            let address_changed = known && !given_before(ctx, src, ADDRESS, &id, &server.address());
            ctx.tally.merged(&src.key, "mediaServer");
            let same = &mut existing[n];
            let mut kind = None;
            if server.kind_known && same.kind != server.kind {
                // One Mediarr has talked to already stays as the owner set it up.
                if same.server_id.is_none() && same.last_sync_at.is_none() {
                    kind = Some(server.kind.to_string());
                } else {
                    ctx.tally.unmapped(
                        &src.key,
                        format!("media server: {}", same.name),
                        "mediaServerType",
                        Some(server.kind.into()),
                        format!(
                            "Mediarr has this server as {}; if that is wrong, remove it and add it again",
                            same.kind
                        ),
                    );
                }
            }
            // A token the server lacked is filled in, and one an install gave follows it.
            let held = ctx.core.tokens().open(&same.token).await.ok();
            let other = server.token.as_ref().filter(|token| held.as_ref() != Some(*token));
            let alone = ctx.other_owners(src, "mediaServer", same.id).is_empty();
            let ours =
                held.as_ref().is_some_and(|t| given_before(ctx, src, TOKEN, &id, &print::of(&json!(t))));
            let token = other.filter(|_| same.token.is_empty() || known && (ours || alone && ctx.overwrite));
            // Another install that has it may have brought the change already.
            let mut news = Vec::new();
            let here_already = place_of(same) == server.address();
            if moved || here_already && ctx.changed(src, ADDRESS, &id, &server.address()) {
                news.push("its address");
            } else if address_changed && !here_already {
                ctx.tally.unmapped(
                    &src.key,
                    format!("media server: {}", same.name),
                    "address",
                    Some(format!("{}:{}", server.host, server.port)),
                    format!("Mediarr has this server at {}:{} and keeps that", same.host, same.port),
                );
            }
            let renewed =
                server.token.as_ref().is_some_and(|t| ctx.changed(src, TOKEN, &id, &print::of(&json!(t))));
            if known && (token.is_some() || other.is_none() && renewed) {
                news.push("its key");
            } else if let Some(other) = other.filter(|_| known && token.is_none())
                && !given_before(ctx, src, TOKEN, &id, &print::of(&json!(other)))
            {
                ctx.tally.unmapped(
                    &src.key,
                    format!("media server: {}", same.name),
                    "token or API key",
                    None,
                    "it is another one than Mediarr has for this server, which keeps its own; enter this one in \
                     the media server settings when Mediarr's is not accepted any more",
                );
            }
            if !news.is_empty() {
                ctx.tally.updated(&src.key, "mediaServer", format!("{} ({})", same.name, news.join(", ")));
            }
            if !ctx.dry_run && (kind.is_some() || token.is_some() || moved) {
                let mut active: server_row::ActiveModel = same.clone().into();
                if let Some(kind) = kind {
                    active.kind = Set(kind);
                }
                if let Some(token) = token {
                    active.token = Set(ctx.core.tokens().seal(token).await?);
                }
                if moved {
                    active.host = Set(server.host.clone());
                    active.port = Set(server.port);
                    active.use_ssl = Set(server.use_ssl);
                    active.url_base = Set(server.url_base.clone());
                    // Nothing was read there yet, so the next sync reads all of it.
                    active.admin_user_id = Set(None);
                    active.last_sync_at = Set(None);
                    active.watch_synced_at = Set(None);
                }
                active.updated_at = Set(mediarr_db::now());
                *same = active.update(&conn).await?;
            }
            // Of one that was set up here only what it lacks is filled in.
            let target = same.id;
            ctx.remember_quietly(src, "mediaServer", &id, target, &print).await?;
            remember_given(ctx, src, &server, target).await?;
            continue;
        }
        let Some(token) = server.token.clone() else {
            ctx.tally.skipped(
                &src.key,
                "mediaServer",
                &server.name,
                "its token or API key could not be read; add it in Mediarr's media server settings",
            );
            continue;
        };
        if ctx.dry_run {
            ctx.tally.imported(&src.key, "mediaServer");
            let stand_in = ctx.placeholder();
            ctx.plan_name("mediaServer", &address, stand_in);
            continue;
        }
        let taken = server_row::Entity::find()
            .filter(server_row::Column::Name.eq(server.name.clone()))
            .one(&conn)
            .await?
            .is_some();
        let name = if taken { format!("{} ({})", server.name, src.key) } else { server.name.clone() };
        let now = mediarr_db::now();
        let row = server_row::ActiveModel {
            name: Set(name),
            kind: Set(server.kind.into()),
            host: Set(server.host.clone()),
            port: Set(server.port),
            use_ssl: Set(server.use_ssl),
            url_base: Set(server.url_base.clone()),
            token: Set(ctx.core.tokens().seal(&token).await?),
            external_url: Set(server.external_url.clone()),
            enabled: Set(true),
            sync_watch_status: Set(false),
            scan_on_import: Set(server.scan_on_import),
            server_id: Set(None),
            server_name: Set(None),
            version: Set(None),
            admin_user_id: Set(None),
            last_sync_at: Set(None),
            last_error: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        };
        match row.insert(&conn).await {
            Ok(saved) => {
                ctx.tally.imported(&src.key, "mediaServer");
                ctx.remember_quietly(src, "mediaServer", &id, saved.id, &print).await?;
                remember_given(ctx, src, &server, saved.id).await?;
                existing.push(saved);
            }
            Err(e) => ctx.tally.failed(&src.key, "mediaServer", &server.name, e.to_string()),
        }
    }
    Ok(())
}
