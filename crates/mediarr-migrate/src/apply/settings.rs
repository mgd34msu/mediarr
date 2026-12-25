//! Naming and media management, and the download handling and release decision settings the
//! installs keep among their configuration.
//!
//! Mediarr keeps naming per media type and the other settings once for all. The first install
//! of a media type (the default one first) sets them; a later install whose value differs is
//! reported, with the value that was kept. A later run writes only the settings that were
//! changed at the install that set them. What a database does not mention is at its usual value
//! at that install: this is compared like any other value, but never written over another one.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::Arc;

use mediarr_core::{Error, Result};
use mediarr_releases::naming::NamingConfig;
use mediarr_releases::service::Releases;
use serde_json::{Map, Value, json};

use super::library::int_choice;
use crate::ctx::{Ctx, Turn};
use crate::model::SourceApp;
use crate::print;
use crate::source::SourceData;
use crate::value as v;

fn releases(ctx: &Ctx) -> Result<Arc<Releases>> {
    ctx.core
        .service::<Releases>()
        .ok_or_else(|| Error::Internal("the release pipeline is not running".into()))
}

fn colon(value: &Value) -> Option<&'static str> {
    let text = match value {
        Value::String(s) => s.to_ascii_lowercase(),
        other => match v::as_i64(other)? {
            0 => "delete".into(),
            1 => "dash".into(),
            2 => "spacedash".into(),
            3 => "spacedashspace".into(),
            4 => "smart".into(),
            5 => "custom".into(),
            _ => return None,
        },
    };
    Some(match text.as_str() {
        "delete" => "delete",
        "dash" => "dash",
        "spacedash" => "spaceDash",
        "spacedashspace" => "spaceDashSpace",
        "smart" => "smart",
        "custom" => "custom",
        _ => return None,
    })
}

fn multi_episode(value: &Value) -> Option<&'static str> {
    let text = match value {
        Value::String(s) => s.to_ascii_lowercase(),
        other => match v::as_i64(other)? {
            0 => "extend".into(),
            1 => "duplicate".into(),
            2 => "repeat".into(),
            3 => "scene".into(),
            4 => "range".into(),
            5 => "prefixedrange".into(),
            _ => return None,
        },
    };
    Some(match text.as_str() {
        "extend" => "extend",
        "duplicate" => "duplicate",
        "repeat" => "repeat",
        "scene" => "scene",
        "range" => "range",
        "prefixedrange" => "prefixedRange",
        _ => return None,
    })
}

pub async fn naming(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    let (Some(app), Some(media_type)) = (src.app, src.app.and_then(|a| a.media_type())) else {
        return Ok(());
    };
    let Some(source) = src.object("naming") else { return Ok(()) };
    ctx.tally.found(&src.key, "naming", 1);
    let releases = releases(ctx)?;
    let sort = format!("naming:{media_type}");
    let current: NamingConfig = match ctx.planned(&sort).and_then(|kept| kept.into_iter().next()) {
        Some(config) => config,
        None => releases.naming(media_type).await?,
    };
    let mut doc = serde_json::to_value(&current).map_err(|e| Error::Internal(e.to_string()))?;
    let Some(obj) = doc.as_object_mut() else { return Ok(()) };
    let mut wanted: Vec<(&'static str, Value)> = Vec::new();
    let rename_key = match app {
        SourceApp::Radarr => "renameMovies",
        SourceApp::Sonarr => "renameEpisodes",
        _ => "renameTracks",
    };
    if let Some(rename) = v::b(source, rename_key) {
        wanted.push(("rename", json!(rename)));
    }
    if let Some(replace) = v::b(source, "replaceIllegalCharacters") {
        wanted.push(("replaceIllegalCharacters", json!(replace)));
    }
    if let Some(c) = v::get(source, "colonReplacementFormat").and_then(colon) {
        wanted.push(("colonReplacement", json!(c)));
    }
    if let Some(custom) = v::s(source, "customColonReplacementFormat") {
        wanted.push(("customColonReplacement", json!(custom)));
    }
    if let Some(style) = v::get(source, "multiEpisodeStyle").and_then(multi_episode) {
        wanted.push(("multiEpisodeStyle", json!(style)));
    }
    let formats: &[&'static str] = match app {
        SourceApp::Radarr => &["standardMovieFormat", "movieFolderFormat"],
        SourceApp::Sonarr => &[
            "standardEpisodeFormat",
            "dailyEpisodeFormat",
            "animeEpisodeFormat",
            "seriesFolderFormat",
            "seasonFolderFormat",
            "specialsFolderFormat",
        ],
        _ => &["standardTrackFormat", "multiDiscTrackFormat", "artistFolderFormat"],
    };
    for key in formats {
        if let Some(format) = v::s(source, key) {
            wanted.push((*key, json!(format)));
        }
    }
    let first = ctx.marks.insert(sort.clone());
    let others = ctx.set_by_others(src, "naming");
    let (mut set, mut left, mut differs) = (Vec::new(), Vec::new(), false);
    for (to, value) in wanted {
        let key = format!("{media_type}:{to}");
        let print = print::of(&value);
        match ctx.turn(src, "naming", &key, &print, first, &others) {
            Turn::Unchanged => {}
            Turn::Sets => {
                obj.insert(to.into(), value);
                set.push((key, to, print));
            }
            Turn::Others => {
                differs |= obj.get(to) != Some(&value);
                left.push((key, print));
            }
        }
    }
    if set.is_empty() && left.is_empty() {
        ctx.tally.unchanged(&src.key, "naming");
        return Ok(());
    }
    if differs {
        ctx.tally.unmapped(
            &src.key,
            "naming",
            "file and folder formats",
            None,
            "naming is kept once per media type; that of the install imported first was kept",
        );
    }
    for (key, print) in left {
        ctx.remember_left(src, "naming", &key, &print).await?;
    }
    if set.is_empty() {
        if differs {
            ctx.tally.skipped(
                &src.key,
                "naming",
                "naming",
                "another install of the same media type was imported first",
            );
        } else {
            ctx.tally.merged(&src.key, "naming");
        }
        return Ok(());
    }
    let config: NamingConfig = match serde_json::from_value(doc) {
        Ok(config) => config,
        Err(e) => {
            ctx.tally.failed(&src.key, "naming", "naming", e.to_string());
            return Ok(());
        }
    };
    if config == current {
        // Nothing to store, so nothing to check either.
    } else if ctx.dry_run {
        match releases.check_naming(media_type, config) {
            Ok(config) => ctx.plan(sort, vec![config]),
            Err(e) => {
                ctx.tally.failed(&src.key, "naming", "naming", e.to_string());
                return Ok(());
            }
        }
    } else if let Err(e) = releases.set_naming(media_type, config).await {
        ctx.tally.failed(&src.key, "naming", "naming", e.to_string());
        return Ok(());
    }
    ctx.tally.merged(&src.key, "naming");
    for (key, to, print) in set {
        ctx.remember_set(src, "naming", &key, to, &print).await?;
    }
    Ok(())
}

/// One setting of a source and where it goes: the section, the key there, and how the
/// value is turned into Mediarr's.
struct Rule {
    from: &'static [&'static str],
    section: &'static str,
    to: &'static str,
    convert: fn(&Value) -> Option<Value>,
}

fn as_bool(value: &Value) -> Option<Value> {
    match value {
        Value::Bool(b) => Some(json!(b)),
        Value::String(s) => match s.to_ascii_lowercase().as_str() {
            "true" | "1" => Some(json!(true)),
            "false" | "0" => Some(json!(false)),
            _ => None,
        },
        Value::Number(n) => n.as_i64().map(|n| json!(n != 0)),
        _ => None,
    }
}

fn as_number(value: &Value) -> Option<Value> {
    v::as_i64(value).map(|n| json!(n.max(0)))
}

/// A number that may be below zero, also when written as text.
fn as_signed(value: &Value) -> Option<Value> {
    v::as_i64(value).map(|n| json!(n))
}

/// One of `names`, in the spelling Mediarr has it: the databases write them in lower case. What
/// is none of them is left as it is, for the section to refuse.
fn one_of(value: &Value, names: &[&str]) -> Option<Value> {
    let text = value.as_str()?;
    Some(json!(names.iter().find(|n| n.eq_ignore_ascii_case(text)).copied().unwrap_or(text)))
}

fn title_required(value: &Value) -> Option<Value> {
    one_of(value, &["always", "bulkSeasonReleases", "never"])
}

fn fingerprinting(value: &Value) -> Option<Value> {
    one_of(value, &["never", "newFiles", "allFiles"])
}

fn audio_tags(value: &Value) -> Option<Value> {
    one_of(value, &["no", "newFiles", "allFiles", "sync"])
}

fn lower_case(value: &Value) -> Option<Value> {
    value.as_str().map(|s| json!(s.to_ascii_lowercase()))
}

/// Radarr's number of a language, as the code of that language.
pub(super) fn language_code(value: &Value) -> Option<Value> {
    const CODES: &[(i64, &str)] = &[
        (1, "en"),
        (2, "fr"),
        (3, "es"),
        (4, "de"),
        (5, "it"),
        (6, "da"),
        (7, "nl"),
        (8, "ja"),
        (9, "is"),
        (10, "zh"),
        (11, "ru"),
        (12, "pl"),
        (13, "vi"),
        (14, "sv"),
        (15, "no"),
        (16, "fi"),
        (17, "tr"),
        (18, "pt"),
        (19, "nl"),
        (20, "el"),
        (21, "ko"),
        (22, "hu"),
        (23, "he"),
        (24, "lt"),
        (25, "cs"),
        (26, "hi"),
        (27, "ro"),
        (28, "th"),
        (29, "bg"),
        (30, "pt-BR"),
        (31, "ar"),
        (32, "uk"),
        (33, "fa"),
        (35, "sk"),
        (36, "lv"),
        (37, "es-419"),
        (38, "ca"),
        (39, "hr"),
        (40, "sr"),
        (42, "et"),
        (44, "id"),
        (47, "sl"),
    ];
    let id = v::as_i64(value)?;
    Some(CODES.iter().find(|(n, _)| *n == id).map_or_else(|| value.clone(), |(_, code)| json!(code)))
}

fn as_text(value: &Value) -> Option<Value> {
    match value {
        Value::String(s) => Some(json!(s)),
        Value::Number(n) => Some(json!(n.to_string())),
        _ => None,
    }
}

fn file_date(value: &Value) -> Option<Value> {
    let text = match value {
        Value::String(s) => s.to_ascii_lowercase(),
        other => match v::as_i64(other)? {
            0 => "none".into(),
            1 => "localairdate".into(),
            _ => "release".into(),
        },
    };
    Some(json!(match text.as_str() {
        "none" => "none",
        "localairdate" | "cinemas" => "localAirDate",
        _ => "release",
    }))
}

fn rescan(value: &Value) -> Option<Value> {
    let text = match value {
        Value::String(s) => s.to_ascii_lowercase(),
        other => match v::as_i64(other)? {
            0 => "always".into(),
            1 => "aftermanual".into(),
            _ => "never".into(),
        },
    };
    Some(json!(match text.as_str() {
        "always" => "always",
        "aftermanual" => "afterManual",
        _ => "never",
    }))
}

fn propers(value: &Value) -> Option<Value> {
    let text = match value {
        Value::String(s) => s.to_ascii_lowercase(),
        other => match v::as_i64(other)? {
            0 => "preferandupgrade".into(),
            1 => "donotupgrade".into(),
            _ => "donotprefer".into(),
        },
    };
    Some(json!(match text.as_str() {
        "preferandupgrade" => "preferAndUpgrade",
        "donotupgrade" => "doNotUpgrade",
        _ => "doNotPrefer",
    }))
}

const MEDIA: &str = "mediaManagement";
const DOWNLOADS: &str = "downloadHandling";
const DECISIONS: &str = "releases";
const WATCH: &str = "watchLibraryForChanges";

const RULES: &[Rule] = &[
    Rule { from: &["recycleBin"], section: MEDIA, to: "recycleBin", convert: as_text },
    Rule {
        from: &["recycleBinCleanupDays"],
        section: MEDIA,
        to: "recycleBinCleanupDays",
        convert: as_number,
    },
    Rule {
        from: &["createEmptyMovieFolders", "createEmptySeriesFolders", "createEmptyArtistFolders"],
        section: MEDIA,
        to: "createEmptyFolders",
        convert: as_bool,
    },
    Rule { from: &["deleteEmptyFolders"], section: MEDIA, to: "deleteEmptyFolders", convert: as_bool },
    Rule { from: &["fileDate"], section: MEDIA, to: "fileDate", convert: file_date },
    Rule { from: &["rescanAfterRefresh"], section: MEDIA, to: "rescanAfterRefresh", convert: rescan },
    Rule { from: &["autoRenameFolders"], section: MEDIA, to: "autoRenameFolders", convert: as_bool },
    Rule { from: &["pathsDefaultStatic"], section: MEDIA, to: "pathsDefaultStatic", convert: as_bool },
    Rule { from: &["setPermissionsLinux"], section: MEDIA, to: "setPermissionsLinux", convert: as_bool },
    Rule { from: &["chmodFolder"], section: MEDIA, to: "chmodFolder", convert: as_text },
    Rule { from: &["chownGroup"], section: MEDIA, to: "chownGroup", convert: as_text },
    Rule { from: &["importExtraFiles"], section: MEDIA, to: "importExtraFiles", convert: as_bool },
    Rule { from: &["extraFileExtensions"], section: MEDIA, to: "extraFileExtensions", convert: as_text },
    Rule { from: &["enableMediaInfo"], section: MEDIA, to: "enableMediaInfo", convert: as_bool },
    Rule { from: &["useScriptImport"], section: MEDIA, to: "useScriptImport", convert: as_bool },
    Rule { from: &["scriptImportPath"], section: MEDIA, to: "scriptImportPath", convert: as_text },
    Rule {
        from: &[
            "autoUnmonitorPreviouslyDownloadedMovies",
            "autoUnmonitorPreviouslyDownloadedEpisodes",
            "autoUnmonitorPreviouslyDownloadedTracks",
        ],
        section: MEDIA,
        to: "autoUnmonitorPreviouslyDownloaded",
        convert: as_bool,
    },
    Rule {
        from: &["skipFreeSpaceCheckWhenImporting"],
        section: MEDIA,
        to: "skipFreeSpaceCheckWhenImporting",
        convert: as_bool,
    },
    Rule {
        from: &["minimumFreeSpaceWhenImporting"],
        section: MEDIA,
        to: "minimumFreeSpaceWhenImporting",
        convert: as_number,
    },
    // The installs have one setting for the space a grab and an import need, Mediarr one each.
    Rule {
        from: &["skipFreeSpaceCheckWhenImporting"],
        section: DECISIONS,
        to: "skipFreeSpaceCheck",
        convert: as_bool,
    },
    Rule {
        from: &["minimumFreeSpaceWhenImporting"],
        section: DECISIONS,
        to: "minimumFreeSpace",
        convert: as_number,
    },
    Rule { from: &["copyUsingHardlinks"], section: MEDIA, to: "copyUsingHardlinks", convert: as_bool },
    Rule {
        from: &["downloadPropersAndRepacks"],
        section: DECISIONS,
        to: "downloadPropersAndRepacks",
        convert: propers,
    },
    Rule {
        from: &["enableCompletedDownloadHandling"],
        section: DOWNLOADS,
        to: "enableCompletedDownloadHandling",
        convert: as_bool,
    },
    Rule {
        from: &["autoRedownloadFailed"],
        section: DOWNLOADS,
        to: "autoRedownloadFailed",
        convert: as_bool,
    },
    Rule {
        from: &["autoRedownloadFailedFromInteractiveSearch"],
        section: DOWNLOADS,
        to: "autoRedownloadFailedFromInteractiveSearch",
        convert: as_bool,
    },
    Rule {
        from: &["downloadClientWorkingFolders"],
        section: DOWNLOADS,
        to: "downloadClientWorkingFolders",
        convert: as_text,
    },
    Rule { from: &["minimumAge"], section: DECISIONS, to: "minimumAge", convert: as_number },
    Rule { from: &["retention"], section: DECISIONS, to: "retention", convert: as_number },
    Rule { from: &["maximumSize"], section: DECISIONS, to: "maximumSize", convert: as_number },
    Rule { from: &["preferIndexerFlags"], section: DECISIONS, to: "preferIndexerFlags", convert: as_bool },
    Rule { from: &["availabilityDelay"], section: DECISIONS, to: "availabilityDelay", convert: as_signed },
    Rule { from: &["allowHardcodedSubs"], section: DECISIONS, to: "allowHardcodedSubs", convert: as_bool },
    Rule {
        from: &["whitelistedHardcodedSubs"],
        section: DECISIONS,
        to: "whitelistedHardcodedSubs",
        convert: as_text,
    },
    Rule {
        from: &["episodeTitleRequired"],
        section: "series",
        to: "episodeTitleRequired",
        convert: title_required,
    },
    Rule {
        from: &["allowFingerprinting"],
        section: "music",
        to: "allowFingerprinting",
        convert: fingerprinting,
    },
    Rule { from: &["writeAudioTags"], section: "music", to: "writeAudioTags", convert: audio_tags },
    Rule { from: &["scrubAudioTags"], section: "music", to: "scrubAudioTags", convert: as_bool },
    Rule { from: &["embedCoverArt"], section: "music", to: "embedCoverArt", convert: as_bool },
    Rule { from: &[WATCH], section: MEDIA, to: WATCH, convert: as_bool },
    Rule {
        from: &["certificationCountry"],
        section: "movie",
        to: "certificationCountry",
        convert: lower_case,
    },
    Rule { from: &["movieInfoLanguage"], section: "movie", to: "infoLanguage", convert: language_code },
];

/// Whether a setting nobody changed at an install is at the usual value there. That goes for
/// what an application does not have as well, such as renaming the folder of a series: then it
/// never does it. The settings of one application alone say nothing of the others.
fn is_usual(app: Option<SourceApp>, rule: &Rule) -> bool {
    match (rule.section, rule.to) {
        (_, WATCH) => false,
        ("movie", _) | (_, "availabilityDelay" | "allowHardcodedSubs" | "whitelistedHardcodedSubs") => {
            app == Some(SourceApp::Radarr)
        }
        ("series", _) => app == Some(SourceApp::Sonarr),
        ("music", _) => app == Some(SourceApp::Lidarr),
        _ => true,
    }
}

/// Why a value was not taken, with the one that was kept.
fn why_kept(section: &str, key: &str, value: &Value, kept: Option<&Value>, never_changed: bool) -> String {
    let kept = kept.and_then(|kept| v::shown(key, kept)).filter(|kept| !kept.is_empty());
    let mut why = match section {
        _ if never_changed => "it was never changed there, so what is set in Mediarr was kept: ",
        MEDIA | DOWNLOADS | DECISIONS => {
            "Mediarr has this once, for films, series and music alike, and keeps the value it got first: "
        }
        _ => "Mediarr has this once for all installs of the application, and keeps the value it got first: ",
    }
    .to_string();
    why.push_str(kept.as_deref().unwrap_or("none"));
    if key == "recycleBin" && kept.is_none() && value.as_str().is_some_and(|bin| !bin.is_empty()) {
        why.push_str("; without a recycle bin, what is replaced or deleted is gone");
    }
    why
}

/// Settings the installs have that Mediarr keeps elsewhere or not at all, with why.
const ELSEWHERE: &[(&str, &str)] = &[
    ("rssSyncInterval", "the RSS sync interval is a scheduled task in Mediarr; set it under System, Tasks"),
    ("checkForFinishedDownloadInterval", "Mediarr checks the download queue on its own schedule"),
    (
        "skipRedownload",
        "a removed failed download is searched for again according to the download handling settings",
    ),
    ("removeCompletedDownloads", "set on each download client in Mediarr"),
    ("removeFailedDownloads", "set on each download client in Mediarr"),
    ("userRejectedExtensions", "Mediarr does not use this setting"),
];

/// Saves the changes to a settings section: all together, and one by one when that is
/// refused, so that a value Mediarr does not take is reported alone and the rest is kept. What
/// is refused is tried again once the others are in, as some settings need another beside them.
/// Returns the settings that were refused.
async fn store(
    ctx: &mut Ctx,
    src: &SourceData,
    section: &str,
    mut doc: Map<String, Value>,
    mut changes: Vec<(&'static str, Value)>,
) -> Result<Vec<&'static str>> {
    if changes.is_empty() {
        return Ok(Vec::new());
    }
    let mut all = doc.clone();
    all.extend(changes.iter().map(|(key, value)| ((*key).to_string(), value.clone())));
    match ctx.core.settings().set_named(section, Value::Object(all)).await {
        Ok(_) => return Ok(Vec::new()),
        Err(Error::Invalid(_)) => {}
        Err(e) => return Err(e),
    }
    loop {
        let count = changes.len();
        let mut refused = Vec::new();
        for (key, value) in changes {
            let mut one = doc.clone();
            one.insert(key.to_string(), value.clone());
            match ctx.core.settings().set_named(section, Value::Object(one.clone())).await {
                Ok(_) => doc = one,
                Err(Error::Invalid(why)) => refused.push((key, value, why)),
                Err(e) => return Err(e),
            }
        }
        if refused.is_empty() || refused.len() == count {
            let keys = refused.iter().map(|(key, _, _)| *key).collect();
            for (key, value, why) in refused {
                ctx.tally.unmapped(
                    &src.key,
                    format!("settings: {section}"),
                    key,
                    v::shown(key, &value),
                    format!("Mediarr does not take this value: {why}"),
                );
            }
            return Ok(keys);
        }
        changes = refused.into_iter().map(|(key, value, _)| (key, value)).collect();
    }
}

/// Takes a recycle bin out of what is to be stored when Mediarr cannot use it as one, and
/// says when the folder named is not on this machine.
async fn recycle_bin(ctx: &mut Ctx, src: &SourceData, wanted: &mut Vec<(&'static str, &'static str, Value)>) {
    let Some(at) = wanted.iter().position(|(_, key, _)| *key == "recycleBin") else { return };
    let path = wanted[at].2.as_str().unwrap_or_default().trim().to_string();
    if path.is_empty() {
        return;
    }
    if let Err(e) = ctx.core.root_folders().check_recycle_bin(&path).await {
        wanted.remove(at);
        let own = ctx.core.settings().get_named(MEDIA).ok().and_then(|here| v::s(&here, "recycleBin"));
        ctx.tally.unmapped(
            &src.key,
            "settings",
            "recycleBin",
            Some(path),
            match own {
                Some(own) => format!("Mediarr cannot use this folder, so {own} was kept: {e}"),
                None => format!(
                    "Mediarr cannot use this folder, so no recycle bin was set and what is replaced or deleted \
                     is gone; set one before safe mode is lifted: {e}"
                ),
            },
        );
        return;
    }
    let folder = Path::new(&path);
    let there = |p: &Path| {
        let fs = ctx.core.fs().clone();
        let p = p.to_path_buf();
        async move { fs.exists(&p).await }
    };
    if !there(folder).await && !there(folder.parent().unwrap_or(folder)).await {
        ctx.tally.unmapped(
            &src.key,
            "settings",
            "recycleBin",
            Some(path),
            "this folder is not on this machine, and replaced and deleted files are moved into it first; \
             give a folder mapping or change it in the media management settings",
        );
    }
}

/// What the settings Mediarr has once are remembered under, by section and key. Those it has
/// elsewhere are kept there too, so that they are reported once.
const SETTING: &str = "mediaManagement";

/// The key a setting is remembered under.
fn setting_key(section: &str, key: &str) -> String {
    format!("{section}:{key}")
}

pub async fn configuration(ctx: &mut Ctx, src: &SourceData) -> Result<()> {
    if src.app.and_then(|a| a.media_type()).is_none() {
        return Ok(());
    }
    let mut documents: Vec<&Value> = Vec::new();
    for kind in ["mediaManagement", "downloadClientConfig", "indexerConfig", "metadataConfig", "uiConfig"] {
        if let Some(doc) = src.object(kind)
            && !documents.iter().any(|d| std::ptr::eq(*d, doc) || *d == doc)
        {
            documents.push(doc);
        }
    }
    if documents.is_empty() {
        return Ok(());
    }
    ctx.tally.found(&src.key, "mediaManagement", 1);
    let mut wanted: Vec<(&'static str, &'static str, Value)> = Vec::new();
    let mut never_changed: HashSet<(&str, &str)> = HashSet::new();
    let mut defaults: HashMap<&str, Value> = HashMap::new();
    for rule in RULES {
        let value = documents.iter().find_map(|doc| rule.from.iter().find_map(|k| v::get(doc, k)).cloned());
        let value = value.filter(|value| !value.is_null());
        if let Some(value) = value.as_ref().and_then(|v| (rule.convert)(v)) {
            wanted.push((rule.section, rule.to, value));
        } else if value.is_none() && src.from_database && is_usual(src.app, rule) {
            let settings = ctx.core.settings();
            let usual = defaults
                .entry(rule.section)
                .or_insert_with(|| settings.defaults_named(rule.section).unwrap_or_default());
            if let Some(value) = usual.get(rule.to) {
                never_changed.insert((rule.section, rule.to));
                wanted.push((rule.section, rule.to, value.clone()));
            }
        }
    }
    // Lidarr watches its folders unless that was switched off, and a database says nothing of
    // what was never changed.
    if src.app == Some(SourceApp::Lidarr) && !wanted.iter().any(|(_, key, _)| *key == WATCH) {
        wanted.push((MEDIA, WATCH, json!(true)));
    }
    // What the install still says as it did stays as it is here.
    let count = wanted.len();
    wanted.retain(|(section, key, value)| {
        ctx.same(src, SETTING, &setting_key(section, key), &print::of(value)).is_none()
    });
    // A recycle bin that cannot be used is tried again each time, and said again.
    recycle_bin(ctx, src, &mut wanted).await;
    let settled = wanted.is_empty() && count > 0;
    if settled {
        ctx.tally.unchanged(&src.key, "mediaManagement");
    }
    for (key, why) in ELSEWHERE {
        if let Some(value) = documents.iter().find_map(|doc| v::get(doc, key)).filter(|v| !v.is_null())
            && !ctx.said(src, SETTING, &setting_key("elsewhere", key), value)
        {
            ctx.tally.unmapped(&src.key, "settings", *key, v::shown(key, value), *why);
        }
    }
    // Sonarr's usual choice, a pack that is better for all it replaces, is how it goes here.
    let packs = documents.iter().find_map(|doc| {
        let choice = int_choice(v::get(doc, "seasonPackUpgrade"), &["all", "threshold", "any"])?;
        Some((choice, v::f(doc, "seasonPackUpgradeThreshold")))
    });
    if let Some((choice, threshold)) = packs.filter(|(choice, _)| *choice != "all")
        && !ctx.said(src, SETTING, "elsewhere:seasonPackUpgrade", &json!([choice, threshold]))
    {
        ctx.tally.unmapped(
            &src.key,
            "settings",
            "seasonPackUpgrade",
            Some(match threshold.filter(|_| choice == "threshold") {
                Some(percent) => format!("{choice}, {percent}%"),
                None => choice.to_string(),
            }),
            "Mediarr takes a season pack only when it is better for every file it replaces",
        );
    }
    let mut sections: Vec<&'static str> = wanted.iter().map(|(s, _, _)| *s).collect();
    sections.sort_unstable();
    sections.dedup();
    let others = ctx.set_by_others(src, SETTING);
    let mut failed = false;
    for section in sections {
        let sort = format!("settings:{section}");
        let planned = ctx.planned::<Value>(&sort).and_then(|docs| docs.into_iter().next());
        let Ok(stored) = planned.map_or_else(|| ctx.core.settings().get_named(section), Ok) else {
            for (_, key, value) in wanted.iter().filter(|(s, _, _)| *s == section) {
                ctx.tally.unmapped(
                    &src.key,
                    "settings",
                    *key,
                    v::shown(key, value),
                    "this part of Mediarr is not running",
                );
            }
            continue;
        };
        let mut doc: Map<String, Value> = stored.as_object().cloned().unwrap_or_default();
        let first = ctx.marks.insert(sort.clone());
        let mut changes = Vec::new();
        let mut set = Vec::new();
        for (_, key, value) in wanted.iter().filter(|(s, _, _)| *s == section) {
            // Only one of the applications has this one, so the others cannot have set it.
            let first = if *key == WATCH { ctx.marks.insert(format!("{sort}:{key}")) } else { first };
            let (place, print) = (setting_key(section, key), print::of(value));
            let its_turn = ctx.turn(src, SETTING, &place, &print, first, &others) == Turn::Sets;
            let differs = doc.get(*key) != Some(value);
            // Nobody chose the usual value there, so it does not replace what somebody chose here.
            let left_alone = its_turn && differs && never_changed.contains(&(section, *key));
            let sets = its_turn && !left_alone;
            if sets {
                set.push((*key, place, print));
            } else {
                ctx.remember_left(src, SETTING, &place, &print).await?;
            }
            if !differs {
                continue;
            }
            if sets {
                changes.push((*key, value.clone()));
            } else {
                ctx.tally.unmapped(
                    &src.key,
                    format!("settings: {section}"),
                    *key,
                    v::shown(key, value),
                    why_kept(section, key, value, doc.get(*key), left_alone),
                );
            }
        }
        let mut refused = Vec::new();
        if ctx.dry_run {
            doc.extend(changes.into_iter().map(|(key, value)| (key.to_string(), value)));
            ctx.plan(sort, vec![Value::Object(doc)]);
        } else {
            match store(ctx, src, section, doc, changes).await {
                Ok(keys) => refused = keys,
                Err(e) => {
                    failed = true;
                    let what = format!("settings: {section}");
                    ctx.tally.failed(&src.key, "mediaManagement", what, e.to_string());
                    continue;
                }
            }
        }
        for (key, place, print) in set {
            if refused.contains(&key) {
                ctx.remember_left(src, SETTING, &place, &print).await?;
            } else {
                ctx.remember_set(src, SETTING, &place, key, &print).await?;
            }
        }
    }
    if !failed && !settled {
        ctx.tally.merged(&src.key, "mediaManagement");
    }
    Ok(())
}
