//! Working out what a sync would do for one media type: compares what the user picked from the
//! guide with what Mediarr has, value by value, and says for each custom format, profile, size
//! preset and naming preset what would be created, changed or deleted, and what is kept.
//!
//! A value is kept instead of taken from the guide when the user pinned it, or, with
//! "keep local edits" on, when it was changed in Mediarr since the sync last wrote it (the
//! sync keeps a snapshot of what it wrote in each link).

use std::collections::{BTreeMap, BTreeSet, HashMap};

use serde_json::{Value, json};

use mediarr_releases::ReleaseKind;
use mediarr_releases::custom_formats::{CustomFormat, Specification, import_json_for};
use mediarr_releases::language::Language;
use mediarr_releases::naming::NamingConfig;
use mediarr_releases::profiles::{FIRST_GROUP_ID, ProfileItem, QualityDefinition, QualityProfile};
use mediarr_releases::quality;
use mediarr_releases::service::{CustomFormatInput, QualityDefinitionInput};

use crate::entity::{link, pin};
use crate::guide::{AppGuide, GuideFormat, GuideProfile};
use crate::model::{
    KeptReason, PlanAction, PlanKind, TrashFieldChange, TrashKeptValue, TrashMediaSelection, TrashPlanItem,
    TrashProfileSelection, TrashSettings,
};

/// Link kind of custom formats.
pub const FORMAT_LINK: &str = "customFormat";
/// Link kind of quality profiles.
pub const PROFILE_LINK: &str = "qualityProfile";
/// Link kind, and the one entry, of what was last written to the quality sizes.
pub const SIZES_LINK: &str = "qualitySizes";
/// The same for the naming settings.
pub const NAMING_LINK: &str = "naming";

/// The fields of a profile that can be pinned besides the scores.
pub const PROFILE_FIELDS: [&str; 7] = [
    "upgradeAllowed",
    "cutoff",
    "minFormatScore",
    "cutoffFormatScore",
    "minUpgradeFormatScore",
    "language",
    "qualities",
];

/// What applying an item does, worked out in full.
#[derive(Debug, Clone)]
pub enum Work {
    /// Creates (without an id) or changes a custom format.
    Format {
        trash_id: String,
        id: Option<i64>,
        input: CustomFormatInput,
        snapshot: Value,
    },
    /// Deletes a custom format the sync created and nothing scores.
    DeleteFormat {
        trash_id: String,
        id: Option<i64>,
    },
    /// Creates (without an id) or changes a quality profile.
    Profile {
        trash_id: String,
        id: Option<i64>,
        target: ProfileTarget,
    },
    Sizes {
        changes: Vec<QualityDefinitionInput>,
        snapshot: Value,
    },
    /// Without a configuration only what counts as written is noted.
    Naming {
        config: Option<NamingConfig>,
        snapshot: Value,
    },
    /// Nothing to write.
    Nothing,
}

/// The values a profile is to have. Scores are by trash id: the ids of formats that are
/// created by the same sync are only known once they exist.
#[derive(Debug, Clone)]
pub struct ProfileTarget {
    pub name: String,
    pub upgrade_allowed: bool,
    pub cutoff: String,
    pub items: Vec<ProfileItem>,
    pub min_format_score: i32,
    pub cutoff_format_score: i32,
    pub min_upgrade_format_score: i32,
    pub language: Option<Language>,
    pub scores: BTreeMap<String, i32>,
    /// Formats the sync scored before that are no longer picked: their score goes back to 0.
    pub removed: Vec<String>,
    pub snapshot: Value,
}

/// An item of the plan with its work.
#[derive(Debug, Clone)]
pub struct Planned {
    pub item: TrashPlanItem,
    pub work: Work,
}

/// What Mediarr has for one media type, and what the user picked.
#[derive(Debug)]
pub struct Context<'a> {
    pub media_type: &'a str,
    pub kind: ReleaseKind,
    pub guide: &'a AppGuide,
    pub selection: &'a TrashMediaSelection,
    pub settings: &'a TrashSettings,
    pub formats: &'a [CustomFormat],
    pub profiles: &'a [QualityProfile],
    pub definitions: &'a [QualityDefinition],
    pub naming: &'a NamingConfig,
    pub links: &'a [link::Model],
    pub pins: &'a [pin::Model],
}

/// The custom formats a picked profile gets, by trash id.
pub fn formats_of(guide: &AppGuide, selection: &TrashProfileSelection) -> BTreeSet<String> {
    let mut out = BTreeSet::new();
    if let Some(profile) = guide.profile(&selection.trash_id) {
        out.extend(profile.formats.iter().map(|(id, _)| id.clone()));
    }
    let optional: BTreeSet<String> = selection.formats.iter().map(|id| id.to_ascii_lowercase()).collect();
    for group_id in &selection.groups {
        let Some(group) = guide.group(group_id) else { continue };
        for format in &group.formats {
            if format.required || optional.contains(&format.trash_id) {
                out.insert(format.trash_id.clone());
            }
        }
    }
    // Optional formats picked outside any group are taken too, when the guide has them.
    out.extend(optional.into_iter().filter(|id| guide.formats.contains_key(id)));
    out
}

/// The field of the naming settings a slot writes.
pub type NamingField = fn(&mut NamingConfig) -> &mut Option<String>;

/// The label of a naming place, and the setting it fills.
pub fn naming_slot(slot: &str) -> Option<(&'static str, NamingField)> {
    Some(match slot {
        "folder" => ("Movie folder", |c| &mut c.movie_folder_format),
        "file" => ("Movie file", |c| &mut c.standard_movie_format),
        "series" => ("Series folder", |c| &mut c.series_folder_format),
        "season" => ("Season folder", |c| &mut c.season_folder_format),
        "episodes.standard" => ("Standard episode", |c| &mut c.standard_episode_format),
        "episodes.daily" => ("Daily episode", |c| &mut c.daily_episode_format),
        "episodes.anime" => ("Anime episode", |c| &mut c.anime_episode_format),
        _ => return None,
    })
}

fn change(
    field: impl Into<String>,
    label: impl Into<String>,
    before: Option<String>,
    after: Option<String>,
) -> TrashFieldChange {
    TrashFieldChange { field: field.into(), label: label.into(), before, after }
}

fn kept(
    field: impl Into<String>,
    label: impl Into<String>,
    local: Option<String>,
    guide: Option<String>,
    reason: KeptReason,
) -> TrashKeptValue {
    TrashKeptValue { field: field.into(), label: label.into(), local, guide, reason }
}

/// How a value is shown in the diff.
fn shown(value: &Value) -> String {
    match value {
        Value::Null => "none".into(),
        Value::String(s) => s.clone(),
        Value::Bool(true) => "yes".into(),
        Value::Bool(false) => "no".into(),
        other => other.to_string(),
    }
}

/// The outcome of weighing one value.
struct Decision {
    target: Value,
    change: Option<TrashFieldChange>,
    kept: Option<TrashKeptValue>,
    /// What the sync records as written: the snapshot stays as it was for a value kept as a
    /// local edit, so that it is still seen as one next time.
    written: Value,
}

/// Weighs a value: the pin, else the local edit (when edits are kept), else the guide.
#[allow(clippy::too_many_arguments)]
fn decide(
    field: &str,
    label: &str,
    local: Option<&Value>,
    guide: &Value,
    pinned: Option<&Value>,
    snapshot: Option<&Value>,
    keep_edits: bool,
    show: &dyn Fn(&Value) -> String,
) -> Decision {
    let before = local.map(show);
    if let Some(pinned) = pinned {
        return Decision {
            target: pinned.clone(),
            change: (local != Some(pinned)).then(|| change(field, label, before.clone(), Some(show(pinned)))),
            kept: (guide != pinned)
                .then(|| kept(field, label, Some(show(pinned)), Some(show(guide)), KeptReason::Pinned)),
            written: pinned.clone(),
        };
    }
    if keep_edits
        && let (Some(local), Some(snapshot)) = (local, snapshot)
        && local != snapshot
    {
        return Decision {
            target: local.clone(),
            change: None,
            kept: (local != guide)
                .then(|| kept(field, label, Some(show(local)), Some(show(guide)), KeptReason::EditedLocally)),
            written: snapshot.clone(),
        };
    }
    Decision {
        target: guide.clone(),
        change: (local != Some(guide)).then(|| change(field, label, before, Some(show(guide)))),
        kept: None,
        written: guide.clone(),
    }
}

fn conditions_text(specs: &[Specification]) -> String {
    if specs.is_empty() {
        return "no conditions".into();
    }
    specs
        .iter()
        .map(|s| {
            let mut text = format!("{} ({})", s.name, s.condition.kind().label());
            if s.negate {
                text.push_str(", negated");
            }
            if s.required {
                text.push_str(", required");
            }
            text
        })
        .collect::<Vec<_>>()
        .join("; ")
}

/// A quality list in a form that compares equal whatever ids the groups were given.
fn normal_items(items: &[ProfileItem]) -> Value {
    Value::Array(
        items
            .iter()
            .map(|item| {
                json!({
                    "name": item.name,
                    "qualities": item.qualities(),
                    "allowed": item.allowed,
                })
            })
            .collect(),
    )
}

fn quality_name(kind: ReleaseKind, id: i32) -> String {
    quality::find(kind, id).map(|q| q.name.to_string()).unwrap_or_else(|| format!("quality {id}"))
}

/// The allowed qualities, highest first.
fn items_text(kind: ReleaseKind, items: &[ProfileItem]) -> String {
    let allowed: Vec<String> = items
        .iter()
        .rev()
        .filter(|item| item.allowed)
        .map(|item| match (&item.name, item.quality) {
            (_, Some(id)) => quality_name(kind, id),
            (name, None) => format!(
                "{} ({})",
                name.clone().unwrap_or_default(),
                item.items
                    .iter()
                    .rev()
                    .filter_map(|i| i.quality)
                    .map(|id| quality_name(kind, id))
                    .collect::<Vec<_>>()
                    .join(", ")
            ),
        })
        .collect();
    if allowed.is_empty() { "nothing allowed".into() } else { allowed.join(", ") }
}

/// Builds a profile's quality list from the guide's: lowest first, groups numbered from 1000,
/// and the qualities the guide leaves out first and not allowed.
pub fn build_items(kind: ReleaseKind, profile: &GuideProfile) -> Result<Vec<ProfileItem>, String> {
    let catalog = quality::catalog(kind);
    let find = |name: &str| {
        catalog
            .iter()
            .find(|q| q.name.eq_ignore_ascii_case(name.trim()))
            .copied()
            .ok_or_else(|| format!("{}: Mediarr has no quality called {name:?}", profile.name))
    };
    let mut used = BTreeSet::new();
    let mut listed = Vec::new();
    let mut next_group = FIRST_GROUP_ID;
    for entry in profile.items.iter().rev() {
        if entry.items.is_empty() {
            let q = find(&entry.name)?;
            if !used.insert(q.id) {
                return Err(format!("{}: {} is listed twice", profile.name, q.name));
            }
            listed.push(ProfileItem::quality(q.id, entry.allowed));
        } else {
            let mut inner = Vec::new();
            for name in entry.items.iter().rev() {
                let q = find(name)?;
                if !used.insert(q.id) {
                    return Err(format!("{}: {} is listed twice", profile.name, q.name));
                }
                inner.push(ProfileItem::quality(q.id, entry.allowed));
            }
            listed.push(ProfileItem {
                id: Some(next_group),
                name: Some(entry.name.clone()),
                quality: None,
                items: inner,
                allowed: entry.allowed,
            });
            next_group += 1;
        }
    }
    let mut out: Vec<ProfileItem> =
        catalog.iter().filter(|q| !used.contains(&q.id)).map(|q| ProfileItem::quality(q.id, false)).collect();
    out.extend(listed);
    Ok(out)
}

/// The id of the quality or group called `name` in a quality list.
pub fn cutoff_id(kind: ReleaseKind, items: &[ProfileItem], name: &str) -> Option<i32> {
    let name = name.trim();
    for item in items {
        match (item.quality, &item.name, item.id) {
            (Some(id), _, _) if quality_name(kind, id).eq_ignore_ascii_case(name) => return Some(id),
            (None, Some(group), Some(id)) if group.eq_ignore_ascii_case(name) => return Some(id),
            _ => {}
        }
    }
    None
}

/// The name of the quality or group with id `id` in a quality list.
pub fn cutoff_name(kind: ReleaseKind, items: &[ProfileItem], id: i32) -> Option<String> {
    items.iter().find_map(|item| match (item.quality, &item.name, item.id) {
        (Some(q), _, _) if q == id => Some(quality_name(kind, q)),
        (None, Some(group), Some(g)) if g == id => Some(group.clone()),
        _ => None,
    })
}

fn language_value(language: Option<Language>) -> Value {
    language.map(|l| Value::String(l.name().to_string())).unwrap_or(Value::Null)
}

fn language_of(value: &Value) -> Option<Language> {
    value.as_str().and_then(Language::by_name)
}

/// The value of a profile field as the sync compares it.
pub fn profile_value(kind: ReleaseKind, profile: &QualityProfile, field: &str) -> Option<Value> {
    Some(match field {
        "upgradeAllowed" => json!(profile.upgrade_allowed),
        "cutoff" => json!(cutoff_name(kind, &profile.items, profile.cutoff)),
        "minFormatScore" => json!(profile.min_format_score),
        "cutoffFormatScore" => json!(profile.cutoff_format_score),
        "minUpgradeFormatScore" => json!(profile.min_upgrade_format_score),
        "language" => language_value(profile.language),
        "qualities" => normal_items(&profile.items),
        _ => return None,
    })
}

/// The quality list stored with a pin of `qualities`, as profile items.
fn items_of_value(value: &Value) -> Option<Vec<ProfileItem>> {
    let entries = value.as_array()?;
    let mut next_group = FIRST_GROUP_ID;
    let mut out = Vec::new();
    for entry in entries {
        let qualities: Vec<i32> = entry
            .get("qualities")?
            .as_array()?
            .iter()
            .filter_map(|q| q.as_i64())
            .filter_map(|q| i32::try_from(q).ok())
            .collect();
        let allowed = entry.get("allowed")?.as_bool()?;
        match entry.get("name").and_then(Value::as_str) {
            Some(name) => {
                out.push(ProfileItem {
                    id: Some(next_group),
                    name: Some(name.to_string()),
                    quality: None,
                    items: qualities.into_iter().map(|q| ProfileItem::quality(q, allowed)).collect(),
                    allowed,
                });
                next_group += 1;
            }
            None => out.push(ProfileItem::quality(*qualities.first()?, allowed)),
        }
    }
    Some(out)
}

/// Works out the plan for one media type. Problems that keep part of it from being planned
/// go into `problems`.
pub fn plan(cx: &Context<'_>, problems: &mut Vec<String>) -> Vec<Planned> {
    let mut out = Vec::new();
    let link_of = |kind: &str, trash_id: &str| {
        cx.links.iter().find(|l| l.kind == kind && l.trash_id.eq_ignore_ascii_case(trash_id))
    };

    // ----- custom formats ---------------------------------------------------------------------
    let mut wanted: BTreeSet<String> = BTreeSet::new();
    // What the guide no longer has of what was picked. Which formats came with it is not
    // known any more, so none counts as unused until the picks say what to use instead.
    let mut gone: Vec<String> = Vec::new();
    for selection in &cx.selection.profiles {
        let Some(profile) = cx.guide.profile(&selection.trash_id) else {
            gone.push(format!("profile {}", selection.trash_id));
            continue;
        };
        let groups = selection.groups.iter().filter(|id| cx.guide.group(id).is_none());
        gone.extend(groups.map(|id| format!("format group {id} (picked for {})", profile.name)));
        let formats = selection.formats.iter().map(|id| id.to_ascii_lowercase());
        let formats = formats.filter(|id| !cx.guide.formats.contains_key(id));
        gone.extend(formats.map(|id| format!("custom format {id} (picked for {})", profile.name)));
        wanted.extend(formats_of(cx.guide, selection));
    }
    let incomplete = !gone.is_empty();
    problems.extend(gone.into_iter().map(|what| format!("{}: the guide has no {what}", cx.media_type)));
    if incomplete {
        problems.push(format!(
            "{}: no custom format is deleted and no score is taken away until the picks no longer name what \
             the guide lacks",
            cx.media_type
        ));
    }
    // The local id of each wanted format: linked, else adopted by name, else none yet.
    let mut format_ids: HashMap<String, Option<i64>> = HashMap::new();
    // A format linked to an entry that is no longer picked can be taken over by another: the
    // guide replaces formats by new ones of the same name.
    let linked_ids: BTreeSet<i64> = cx
        .links
        .iter()
        .filter(|l| l.kind == FORMAT_LINK && wanted.contains(&l.trash_id))
        .map(|l| l.local_id)
        .collect();
    for trash_id in &wanted {
        let Some(guide_format) = cx.guide.formats.get(trash_id) else {
            problems.push(format!("{}: the guide has no custom format {trash_id}", cx.media_type));
            continue;
        };
        match plan_format(cx, guide_format, link_of(FORMAT_LINK, trash_id), &linked_ids) {
            Ok(planned) => {
                format_ids.insert(trash_id.clone(), planned.item.local_id);
                out.push(planned);
            }
            Err(error) => problems.push(format!("{}: {}: {error}", cx.media_type, guide_format.name)),
        }
    }
    // ----- quality profiles -------------------------------------------------------------------
    for selection in &cx.selection.profiles {
        let Some(guide_profile) = cx.guide.profile(&selection.trash_id) else { continue };
        match plan_profile(
            cx,
            selection,
            guide_profile,
            link_of(PROFILE_LINK, &guide_profile.trash_id),
            &format_ids,
            incomplete,
        ) {
            Ok(planned) => out.push(planned),
            Err(error) => problems.push(format!("{}: {}: {error}", cx.media_type, guide_profile.name)),
        }
    }

    // ----- formats no longer used -------------------------------------------------------------
    if cx.settings.delete_removed_formats && !incomplete {
        // Formats another entry of the guide has from now on.
        let taken: BTreeSet<i64> = format_ids.values().copied().flatten().collect();
        for link in cx.links.iter().filter(|l| l.kind == FORMAT_LINK && !wanted.contains(&l.trash_id)) {
            if taken.contains(&link.local_id) {
                continue;
            }
            let local = cx.formats.iter().find(|f| f.id == link.local_id);
            // The profiles of this sync that take its score away, which has to happen first.
            let mut requires = Vec::new();
            if let Some(local) = local {
                if !is_ours(cx, link, local) {
                    continue;
                }
                let scored = cx.profiles.iter().filter(|p| scores(p, local.id));
                let resetting: Vec<Option<&String>> =
                    scored.map(|p| resets(&out, p.id, &link.trash_id)).collect();
                if resetting.iter().any(Option::is_none) {
                    continue;
                }
                requires.extend(resetting.into_iter().flatten().cloned());
            }
            let name = local
                .map(|f| f.name.clone())
                .or_else(|| link.snapshot.get("name").and_then(Value::as_str).map(str::to_string))
                .unwrap_or_else(|| link.trash_id.clone());
            out.push(Planned {
                item: TrashPlanItem {
                    key: format!("{}/format-delete/{}", cx.media_type, link.trash_id),
                    media_type: cx.media_type.to_string(),
                    kind: PlanKind::CustomFormat,
                    action: PlanAction::Delete,
                    name,
                    trash_id: Some(link.trash_id.clone()),
                    local_id: local.map(|f| f.id),
                    changes: Vec::new(),
                    kept: Vec::new(),
                    requires,
                },
                work: Work::DeleteFormat { trash_id: link.trash_id.clone(), id: local.map(|f| f.id) },
            });
        }
    }

    // ----- quality sizes ----------------------------------------------------------------------
    if let Some(sizes_id) = &cx.selection.quality_sizes {
        match cx.guide.sizes(sizes_id) {
            Some(_) => out.push(plan_sizes(cx, sizes_id)),
            None => {
                problems.push(format!("{}: the guide has no quality size preset {sizes_id}", cx.media_type))
            }
        }
    }

    // ----- naming -----------------------------------------------------------------------------
    if !cx.selection.naming.is_empty() || cx.selection.rename.is_some() {
        out.push(plan_naming(cx, problems));
    }
    out
}

/// Whether a linked format is still what the sync made: created by it, not taken over from
/// the user, and, with local edits kept, not changed since.
fn is_ours(cx: &Context<'_>, link: &link::Model, format: &CustomFormat) -> bool {
    let written = &link.snapshot;
    written["created"] == true
        && (!cx.settings.keep_local_edits
            || (written["name"] == format.name.as_str()
                && serde_json::to_value(&format.specifications)
                    .is_ok_and(|s| s == written["specifications"])
                && written["includeCustomFormatWhenRenaming"] == format.include_custom_format_when_renaming))
}

/// Whether a profile gives a custom format a score.
pub(crate) fn scores(profile: &QualityProfile, format: i64) -> bool {
    profile.format_items.iter().any(|f| f.format == format && f.score != 0)
}

/// The item of the plan that takes a format's score in this profile away, if one does.
fn resets<'a>(planned: &'a [Planned], profile_id: i64, trash_id: &str) -> Option<&'a String> {
    planned.iter().find_map(|p| match &p.work {
        Work::Profile { id: Some(id), target, .. }
            if *id == profile_id && target.removed.iter().any(|r| r == trash_id) =>
        {
            Some(&p.item.key)
        }
        _ => None,
    })
}

fn plan_format(
    cx: &Context<'_>,
    guide_format: &GuideFormat,
    link: Option<&link::Model>,
    linked_ids: &BTreeSet<i64>,
) -> Result<Planned, String> {
    // The guides for series number languages as Sonarr does, which is not how Mediarr does.
    let draft = import_json_for(&guide_format.document, cx.kind)?
        .into_iter()
        .next()
        .ok_or("the guide's format is empty")?;
    let linked_local = link.and_then(|l| cx.formats.iter().find(|f| f.id == l.local_id));
    let local = linked_local.or_else(|| {
        cx.formats.iter().find(|f| f.name.eq_ignore_ascii_case(&draft.name) && !linked_ids.contains(&f.id))
    });
    // What the sync wrote to it, under this entry of the guide or one no longer picked.
    let held = local.and_then(|f| cx.links.iter().find(|l| l.kind == FORMAT_LINK && l.local_id == f.id));
    let snapshot = held.map(|l| &l.snapshot);
    // Whether the sync made the format, and may delete it, or took over one of the user's.
    let created = local.is_none() || snapshot.is_some_and(|s| s["created"] == true);
    let key = format!("{}/format/{}", cx.media_type, guide_format.trash_id);
    let guide_specs = serde_json::to_value(&draft.specifications).map_err(|e| e.to_string())?;
    let mut item = TrashPlanItem {
        key,
        media_type: cx.media_type.to_string(),
        kind: PlanKind::CustomFormat,
        action: PlanAction::Unchanged,
        name: draft.name.clone(),
        trash_id: Some(guide_format.trash_id.clone()),
        local_id: local.map(|f| f.id),
        changes: Vec::new(),
        kept: Vec::new(),
        requires: Vec::new(),
    };
    let Some(local) = local else {
        item.action = PlanAction::Create;
        item.changes.push(change("name", "Name", None, Some(draft.name.clone())));
        item.changes.push(change(
            "conditions",
            "Conditions",
            None,
            Some(conditions_text(&draft.specifications)),
        ));
        item.changes.push(change(
            "includeCustomFormatWhenRenaming",
            "Include in renaming",
            None,
            Some(shown(&json!(draft.include_custom_format_when_renaming))),
        ));
        let snapshot = json!({
            "name": draft.name,
            "specifications": guide_specs,
            "includeCustomFormatWhenRenaming": draft.include_custom_format_when_renaming,
            "created": created,
        });
        return Ok(Planned {
            work: Work::Format {
                trash_id: guide_format.trash_id.clone(),
                id: None,
                input: CustomFormatInput {
                    name: draft.name,
                    include_custom_format_when_renaming: draft.include_custom_format_when_renaming,
                    specifications: draft.specifications,
                },
                snapshot,
            },
            item,
        });
    };
    item.name = local.name.clone();
    let keep = cx.settings.keep_local_edits;

    // A format renamed in Mediarr keeps its name and stays linked.
    let named = snapshot.and_then(|s| s.get("name")).and_then(Value::as_str);
    let renamed = named.filter(|name| *name != local.name);
    let name = if renamed.is_some() {
        if local.name != draft.name {
            item.kept.push(kept(
                "name",
                "Name",
                Some(local.name.clone()),
                Some(draft.name.clone()),
                KeptReason::Renamed,
            ));
        }
        local.name.clone()
    } else {
        if local.name != draft.name {
            item.changes.push(change("name", "Name", Some(local.name.clone()), Some(draft.name.clone())));
        }
        draft.name.clone()
    };

    let local_specs = serde_json::to_value(&local.specifications).map_err(|e| e.to_string())?;
    let specs = decide(
        "conditions",
        "Conditions",
        Some(&local_specs),
        &guide_specs,
        None,
        snapshot.and_then(|s| s.get("specifications")),
        keep,
        &|value| {
            let specs: Vec<Specification> = serde_json::from_value(value.clone()).unwrap_or_default();
            conditions_text(&specs)
        },
    );
    if let Some(mut c) = specs.change.clone() {
        if c.before == c.after {
            c.after = c.after.map(|after| format!("{after} (settings changed)"));
        }
        item.changes.push(c);
    }
    item.kept.extend(specs.kept.clone());
    let include = decide(
        "includeCustomFormatWhenRenaming",
        "Include in renaming",
        Some(&json!(local.include_custom_format_when_renaming)),
        &json!(draft.include_custom_format_when_renaming),
        None,
        snapshot.and_then(|s| s.get("includeCustomFormatWhenRenaming")),
        keep,
        &shown,
    );
    item.changes.extend(include.change.clone());
    item.kept.extend(include.kept.clone());
    if link.is_none_or(|l| l.local_id != local.id) {
        item.changes.push(change("link", "Linked to the guide", None, Some(guide_format.trash_id.clone())));
    }
    if !item.changes.is_empty() {
        item.action = PlanAction::Update;
    }
    let specifications: Vec<Specification> =
        serde_json::from_value(specs.target.clone()).map_err(|e| e.to_string())?;
    let include_written = include.written.clone();
    let include = include.target.as_bool().unwrap_or(local.include_custom_format_when_renaming);
    let snapshot = json!({
        // The name the sync gave it, so that a renamed format is still seen as one next time.
        "name": renamed.unwrap_or(&name),
        "specifications": specs.written,
        "includeCustomFormatWhenRenaming": include_written,
        "created": created,
    });
    Ok(Planned {
        work: Work::Format {
            trash_id: guide_format.trash_id.clone(),
            id: Some(local.id),
            input: CustomFormatInput { name, include_custom_format_when_renaming: include, specifications },
            snapshot,
        },
        item,
    })
}

fn plan_profile(
    cx: &Context<'_>,
    selection: &TrashProfileSelection,
    guide: &GuideProfile,
    link: Option<&link::Model>,
    format_ids: &HashMap<String, Option<i64>>,
    incomplete: bool,
) -> Result<Planned, String> {
    let kind = cx.kind;
    let linked_local = link.and_then(|l| cx.profiles.iter().find(|p| p.id == l.local_id));
    let guide_name =
        selection.name.clone().filter(|n| !n.trim().is_empty()).unwrap_or_else(|| guide.name.clone());
    let local = linked_local.or_else(|| {
        let linked: BTreeSet<i64> =
            cx.links.iter().filter(|l| l.kind == PROFILE_LINK).map(|l| l.local_id).collect();
        cx.profiles.iter().find(|p| p.name.eq_ignore_ascii_case(&guide_name) && !linked.contains(&p.id))
    });
    let snapshot = linked_local.and(link).map(|l| &l.snapshot);
    let pins: HashMap<&str, &Value> = cx
        .pins
        .iter()
        .filter(|p| p.profile.eq_ignore_ascii_case(&guide.trash_id))
        .map(|p| (p.field.as_str(), &p.value))
        .collect();
    let keep = cx.settings.keep_local_edits;
    let snap = |field: &str| snapshot.and_then(|s| s.get(field));
    let mut item = TrashPlanItem {
        key: format!("{}/profile/{}", cx.media_type, guide.trash_id),
        media_type: cx.media_type.to_string(),
        kind: PlanKind::QualityProfile,
        action: if local.is_some() { PlanAction::Unchanged } else { PlanAction::Create },
        name: local.map(|p| p.name.clone()).unwrap_or_else(|| guide_name.clone()),
        trash_id: Some(guide.trash_id.clone()),
        local_id: local.map(|p| p.id),
        changes: Vec::new(),
        kept: Vec::new(),
        requires: Vec::new(),
    };

    // Name: a profile renamed in Mediarr keeps its name.
    let named = snap("name").and_then(Value::as_str);
    let renamed = named.filter(|name| local.is_some_and(|p| p.name != *name));
    let name = match local {
        Some(local) => {
            if renamed.is_some() || local.name == guide_name {
                if local.name != guide_name {
                    item.kept.push(kept(
                        "name",
                        "Name",
                        Some(local.name.clone()),
                        Some(guide_name.clone()),
                        KeptReason::Renamed,
                    ));
                }
                local.name.clone()
            } else {
                item.changes.push(change("name", "Name", Some(local.name.clone()), Some(guide_name.clone())));
                guide_name.clone()
            }
        }
        None => {
            item.changes.push(change("name", "Name", None, Some(guide_name.clone())));
            guide_name.clone()
        }
    };

    // What the sync records as written, field by field.
    let mut written = serde_json::Map::new();

    // Qualities.
    let guide_items = build_items(kind, guide)?;
    let qualities = decide(
        "qualities",
        "Qualities",
        local.map(|p| normal_items(&p.items)).as_ref(),
        &normal_items(&guide_items),
        pins.get("qualities").copied(),
        snap("qualities"),
        keep,
        &|value| items_of_value(value).map(|items| items_text(kind, &items)).unwrap_or_else(|| shown(value)),
    );
    let items = if qualities.target == normal_items(&guide_items) {
        guide_items.clone()
    } else if let Some(local) = local.filter(|p| normal_items(&p.items) == qualities.target) {
        local.items.clone()
    } else {
        items_of_value(&qualities.target).ok_or("the pinned qualities cannot be read")?
    };
    written.insert("qualities".into(), qualities.written);
    if let Some(mut c) = qualities.change {
        if c.before == c.after {
            c.after = c.after.map(|after| format!("{after} (order changed)"));
        }
        item.changes.push(c);
    }
    item.kept.extend(qualities.kept);

    // Cutoff, which must be one of the qualities the profile ends up with.
    let local_cutoff = local.and_then(|p| profile_value(kind, p, "cutoff"));
    let cutoff = decide(
        "cutoff",
        "Upgrade until",
        local_cutoff.as_ref(),
        &json!(guide.cutoff),
        pins.get("cutoff").copied(),
        snap("cutoff"),
        keep,
        &shown,
    );
    let mut cutoff_target = cutoff.target.as_str().unwrap_or(&guide.cutoff).to_string();
    let mut cutoff_written = cutoff.written;
    let mut cutoff_change = cutoff.change;
    let mut cutoff_kept = cutoff.kept;
    if cutoff_id(kind, &items, &cutoff_target).is_none() {
        let fallback = local_cutoff
            .as_ref()
            .and_then(Value::as_str)
            .filter(|name| cutoff_id(kind, &items, name).is_some())
            .map(str::to_string)
            .or_else(|| {
                items.iter().rev().find(|i| i.allowed).and_then(|i| match (&i.name, i.quality) {
                    (_, Some(q)) => Some(quality_name(kind, q)),
                    (name, None) => name.clone(),
                })
            })
            .ok_or("no quality of the profile is allowed")?;
        cutoff_kept = Some(kept(
            "cutoff",
            "Upgrade until",
            Some(fallback.clone()),
            Some(cutoff_target.clone()),
            KeptReason::NotApplicable,
        ));
        cutoff_change =
            (local_cutoff.as_ref().and_then(Value::as_str) != Some(fallback.as_str())).then(|| {
                change("cutoff", "Upgrade until", local_cutoff.as_ref().map(shown), Some(fallback.clone()))
            });
        cutoff_written = json!(fallback);
        cutoff_target = fallback;
    }
    written.insert("cutoff".into(), cutoff_written);
    item.changes.extend(cutoff_change);
    item.kept.extend(cutoff_kept);

    // The plain settings.
    let mut number = |field: &str, label: &str, guide_value: Value| -> Value {
        let decided = decide(
            field,
            label,
            local.and_then(|p| profile_value(kind, p, field)).as_ref(),
            &guide_value,
            pins.get(field).copied(),
            snap(field),
            keep,
            &shown,
        );
        item.changes.extend(decided.change);
        item.kept.extend(decided.kept);
        written.insert(field.to_string(), decided.written);
        decided.target
    };
    let upgrade_allowed = number("upgradeAllowed", "Upgrades allowed", json!(guide.upgrade_allowed))
        .as_bool()
        .unwrap_or(guide.upgrade_allowed);
    let as_i32 =
        |value: Value, fallback: i32| value.as_i64().and_then(|n| i32::try_from(n).ok()).unwrap_or(fallback);
    let min_format_score = as_i32(
        number("minFormatScore", "Minimum format score", json!(guide.min_format_score)),
        guide.min_format_score,
    );
    let cutoff_format_score = as_i32(
        number("cutoffFormatScore", "Upgrade until format score", json!(guide.cutoff_format_score)),
        guide.cutoff_format_score,
    );
    let min_upgrade_format_score = as_i32(
        number(
            "minUpgradeFormatScore",
            "Minimum format score increment",
            json!(guide.min_upgrade_format_score),
        ),
        guide.min_upgrade_format_score,
    );
    let mut unknown_language = None;
    let language = if kind == ReleaseKind::Movie {
        let guide_language = match guide.language.as_deref() {
            None => local.and_then(|p| p.language).or(Some(Language::ANY)),
            Some(name) if name.eq_ignore_ascii_case("any") => Some(Language::ANY),
            Some(name) if name.eq_ignore_ascii_case("original") => Some(Language::ORIGINAL),
            Some(name) => match Language::by_name(name) {
                Some(language) => Some(language),
                None => {
                    unknown_language = Some(kept(
                        "language",
                        "Language",
                        local.and_then(|p| p.language).map(|l| l.name().to_string()),
                        Some(name.to_string()),
                        KeptReason::NotApplicable,
                    ));
                    local.and_then(|p| p.language).or(Some(Language::ANY))
                }
            },
        };
        let target = number("language", "Language", language_value(guide_language));
        language_of(&target).or(guide_language)
    } else {
        None
    };
    item.kept.extend(unknown_language);

    // Scores.
    let set = selection
        .score_set
        .clone()
        .filter(|s| !s.trim().is_empty())
        .or_else(|| guide.score_set.clone())
        .unwrap_or_else(|| "default".into());
    let wanted = formats_of(cx.guide, selection);
    let local_score = |trash_id: &str| -> Option<i32> {
        let local = local?;
        let id = format_ids.get(trash_id).copied().flatten().or_else(|| {
            cx.links.iter().find(|l| l.kind == FORMAT_LINK && l.trash_id == trash_id).map(|l| l.local_id)
        });
        // A format that is not there has no score of the user's: the guide's applies when it
        // is created (again).
        let id = id.filter(|id| cx.formats.iter().any(|f| f.id == *id))?;
        Some(local.format_items.iter().find(|f| f.format == id).map_or(0, |f| f.score))
    };
    let mut scores = BTreeMap::new();
    let mut snapshot_scores = serde_json::Map::new();
    for trash_id in &wanted {
        let Some(format) = cx.guide.formats.get(trash_id) else { continue };
        if !format_ids.contains_key(trash_id) {
            // The format itself could not be planned; its problem is already listed.
            continue;
        }
        let guide_score = format.score(&set).unwrap_or(0);
        let field = format!("score:{trash_id}");
        let local_value = local_score(trash_id).map(|s| json!(s));
        let decided = decide(
            &field,
            &format!("Score: {}", format.name),
            local_value.as_ref(),
            &json!(guide_score),
            pins.get(field.as_str()).copied(),
            snap("scores").and_then(|s| s.get(trash_id)),
            keep,
            &shown,
        );
        let score = as_i32(decided.target.clone(), guide_score);
        // On a new profile a score of 0 is no change worth listing.
        if local_value.is_some() || score != 0 {
            item.changes.extend(decided.change);
        }
        item.kept.extend(decided.kept);
        scores.insert(trash_id.clone(), score);
        snapshot_scores.insert(trash_id.clone(), decided.written);
        // Applying the profile finds its formats by their links, so one that is only there
        // by name has to be linked along with it.
        let id = format_ids.get(trash_id).copied().flatten();
        let linked = cx
            .links
            .iter()
            .any(|l| l.kind == FORMAT_LINK && l.trash_id == *trash_id && Some(l.local_id) == id);
        if !linked {
            item.requires.push(format!("{}/format/{trash_id}", cx.media_type));
        }
    }
    let mut removed = Vec::new();
    if let Some(previous) = snap("scores").and_then(Value::as_object) {
        for (trash_id, before) in previous {
            if wanted.contains(trash_id) {
                continue;
            }
            // Its format can be the one another entry of the guide has from now on.
            let held = cx.links.iter().find(|l| l.kind == FORMAT_LINK && l.trash_id == *trash_id);
            if held.is_some_and(|l| format_ids.values().any(|id| *id == Some(l.local_id))) {
                continue;
            }
            if incomplete {
                // Remembered as written, to be taken away once the picks are whole again.
                snapshot_scores.insert(trash_id.clone(), before.clone());
                continue;
            }
            let label = format!(
                "Score: {} (no longer picked)",
                cx.guide.formats.get(trash_id).map(|f| f.name.as_str()).unwrap_or(trash_id)
            );
            let now = local_score(trash_id).unwrap_or(0);
            if keep && Some(i64::from(now)) != before.as_i64() {
                if now != 0 {
                    item.kept.push(kept(
                        format!("score:{trash_id}"),
                        label,
                        Some(now.to_string()),
                        Some("0".into()),
                        KeptReason::EditedLocally,
                    ));
                }
                continue;
            }
            if now != 0 {
                item.changes.push(change(
                    format!("score:{trash_id}"),
                    label,
                    Some(now.to_string()),
                    Some("0".into()),
                ));
            }
            removed.push(trash_id.clone());
        }
    }
    if let Some(local) = local
        && link.is_none_or(|l| l.local_id != local.id)
    {
        item.changes.push(change("link", "Linked to the guide", None, Some(guide.trash_id.clone())));
    }
    if local.is_some() && !item.changes.is_empty() {
        item.action = PlanAction::Update;
    }
    // The name the sync gave it, so that a renamed profile is still seen as one next time.
    written.insert("name".into(), json!(renamed.unwrap_or(&name)));
    written.insert("scores".into(), Value::Object(snapshot_scores));
    if kind != ReleaseKind::Movie {
        written.remove("language");
    }
    let snapshot = Value::Object(written);
    Ok(Planned {
        work: Work::Profile {
            trash_id: guide.trash_id.clone(),
            id: local.map(|p| p.id),
            target: ProfileTarget {
                name,
                upgrade_allowed,
                cutoff: cutoff_target,
                items,
                min_format_score,
                cutoff_format_score,
                min_upgrade_format_score,
                language,
                scores,
                removed,
                snapshot,
            },
        },
        item,
    })
}

fn size_text(min: Option<f64>, preferred: Option<f64>, max: Option<f64>) -> String {
    let one = |v: Option<f64>| v.map(|v| format!("{v}")).unwrap_or_else(|| "none".into());
    format!("{} / {} / {}", one(min), one(preferred), one(max))
}

/// A quality's sizes as the sync compares them.
fn size_value(min: Option<f64>, preferred: Option<f64>, max: Option<f64>) -> Value {
    let round = |v: Option<f64>| v.map(|v| (v * 1000.0).round() / 1000.0);
    json!([round(min), round(preferred), round(max)])
}

fn size_value_text(value: &Value) -> String {
    size_text(value[0].as_f64(), value[1].as_f64(), value[2].as_f64())
}

/// What the sync noted as written under a link without a guide entry of its own.
fn written_before<'a>(cx: &'a Context<'_>, kind: &str) -> Option<&'a serde_json::Map<String, Value>> {
    cx.links.iter().find(|l| l.kind == kind).and_then(|l| l.snapshot.as_object())
}

/// Until what is there has been noted as written, a change by hand could not be told from an
/// older value of the guide, so noting it is something to apply.
fn link_change(guide_id: Option<&str>) -> TrashFieldChange {
    change("link", "Linked to the guide", None, Some(guide_id.unwrap_or("naming").to_string()))
}

fn plan_sizes(cx: &Context<'_>, sizes_id: &str) -> Planned {
    let limit = quality::size_limit(cx.kind);
    let mut item = TrashPlanItem {
        key: format!("{}/sizes", cx.media_type),
        media_type: cx.media_type.to_string(),
        kind: PlanKind::QualitySizes,
        action: PlanAction::Unchanged,
        name: String::new(),
        trash_id: Some(sizes_id.to_string()),
        local_id: None,
        changes: Vec::new(),
        kept: Vec::new(),
        requires: Vec::new(),
    };
    let mut changes = Vec::new();
    let before = written_before(cx, SIZES_LINK);
    let mut written = before.cloned().unwrap_or_default();
    let mut unrecorded = false;
    if let Some(sizes) = cx.guide.sizes(sizes_id) {
        item.name = format!("Quality sizes: {}", sizes.name);
        for size in &sizes.qualities {
            let Some(local) =
                cx.definitions.iter().find(|d| d.quality_name.eq_ignore_ascii_case(&size.quality))
            else {
                item.kept.push(kept(
                    format!("size:{}", size.quality),
                    size.quality.clone(),
                    None,
                    Some(size_text(size.min, size.preferred, size.max)),
                    KeptReason::NotApplicable,
                ));
                continue;
            };
            let clamp = |v: Option<f64>| v.map(|v| v.clamp(0.0, limit));
            let (min, mut max) = (clamp(size.min), clamp(size.max));
            let mut preferred = clamp(size.preferred);
            if let (Some(min), Some(m)) = (min, max)
                && m < min
            {
                max = Some(min);
            }
            if let (Some(p), Some(m)) = (preferred, max)
                && p > m
            {
                preferred = Some(m);
            }
            if let (Some(p), Some(m)) = (preferred, min)
                && p < m
            {
                preferred = Some(m);
            }
            let key = local.quality.to_string();
            let last = before.and_then(|b| b.get(&key));
            unrecorded |= last.is_none();
            let decided = decide(
                &format!("size:{}", local.quality_name),
                &local.quality_name,
                Some(&size_value(local.min_size, local.preferred_size, local.max_size)),
                &size_value(min, preferred, max),
                None,
                last,
                cx.settings.keep_local_edits,
                &size_value_text,
            );
            item.kept.extend(decided.kept);
            written.insert(key, decided.written);
            let Some(changed) = decided.change else { continue };
            item.changes.push(changed);
            changes.push(QualityDefinitionInput {
                quality: local.quality,
                title: local.title.clone(),
                min_size: min,
                max_size: max,
                preferred_size: preferred,
            });
        }
    }
    if item.changes.is_empty() && unrecorded {
        item.changes.push(link_change(Some(sizes_id)));
    }
    if !item.changes.is_empty() {
        item.action = PlanAction::Update;
    }
    let work = if item.changes.is_empty() {
        Work::Nothing
    } else {
        Work::Sizes { changes, snapshot: Value::Object(written) }
    };
    Planned { item, work }
}

fn plan_naming(cx: &Context<'_>, problems: &mut Vec<String>) -> Planned {
    let mut config = cx.naming.clone();
    let mut item = TrashPlanItem {
        key: format!("{}/naming", cx.media_type),
        media_type: cx.media_type.to_string(),
        kind: PlanKind::Naming,
        action: PlanAction::Unchanged,
        name: "Naming".into(),
        trash_id: None,
        local_id: None,
        changes: Vec::new(),
        kept: Vec::new(),
        requires: Vec::new(),
    };
    let before = written_before(cx, NAMING_LINK);
    let mut written = before.cloned().unwrap_or_default();
    let mut unrecorded = false;
    let mut rewrites = false;
    let mut weigh = |key: &str,
                     field: &str,
                     label: &str,
                     local: Option<Value>,
                     guide: Value,
                     item: &mut TrashPlanItem| {
        let last = before.and_then(|b| b.get(key));
        unrecorded |= last.is_none();
        let keep = cx.settings.keep_local_edits;
        let decided = decide(field, label, local.as_ref(), &guide, None, last, keep, &shown);
        item.kept.extend(decided.kept);
        written.insert(key.to_string(), decided.written);
        let changes = decided.change.is_some();
        item.changes.extend(decided.change);
        rewrites |= changes;
        changes
    };
    if let Some(rename) = cx.selection.rename
        && weigh("rename", "rename", "Rename files", Some(json!(config.rename)), json!(rename), &mut item)
    {
        config.rename = rename;
    }
    for (slot, preset) in &cx.selection.naming {
        let Some((label, field)) = naming_slot(slot) else {
            problems
                .push(format!("{}: Mediarr has no naming setting for the guide's {slot:?}", cx.media_type));
            continue;
        };
        let Some(format) =
            cx.guide.naming.iter().find(|s| &s.slot == slot).and_then(|s| s.options.get(preset))
        else {
            problems.push(format!("{}: the guide has no {slot} naming preset {preset:?}", cx.media_type));
            continue;
        };
        let target = field(&mut config);
        let local = target.clone().map(Value::String);
        let name = format!("naming:{slot}");
        if weigh(slot, &name, &format!("{label} ({preset})"), local, json!(format), &mut item) {
            *target = Some(format.clone());
        }
    }
    if item.changes.is_empty() && unrecorded {
        item.changes.push(link_change(None));
    }
    if !item.changes.is_empty() {
        item.action = PlanAction::Update;
    }
    let work = if item.changes.is_empty() {
        Work::Nothing
    } else {
        Work::Naming { config: rewrites.then_some(config), snapshot: Value::Object(written) }
    };
    Planned { work, item }
}
