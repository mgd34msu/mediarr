//! The TRaSH guide as Mediarr reads it: for each app (Radarr's half for films, Sonarr's for
//! series) its custom formats with their scores, the groups formats are offered in, the
//! quality profiles, the quality size presets and the naming presets.
//!
//! The guide is read from files named as they are below `docs/json` in the guide's repository
//! (`radarr/cf/1080p.json`), whether they come from a tarball of GitHub or from the copy
//! bundled into the binary. A file that cannot be read is skipped and named in
//! [`Guide::problems`]; the rest of the guide is still used.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;
use utoipa::ToSchema;

use mediarr_releases::ReleaseKind;

/// Bumped when the stored shape of a parsed guide changes, so that a cached guide of an older
/// shape is read again from its files.
pub const FORMAT: u32 = 1;

/// The half of the guide a kind of release is described in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashApp)]
pub enum App {
    Radarr,
    Sonarr,
}

impl App {
    pub const ALL: [App; 2] = [App::Radarr, App::Sonarr];

    pub fn as_str(self) -> &'static str {
        match self {
            App::Radarr => "radarr",
            App::Sonarr => "sonarr",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|app| app.as_str() == text)
    }

    /// The half of the guide for releases of this kind; music has none.
    pub fn for_kind(kind: ReleaseKind) -> Option<Self> {
        match kind {
            ReleaseKind::Movie => Some(App::Radarr),
            ReleaseKind::Episode => Some(App::Sonarr),
            ReleaseKind::Music => None,
        }
    }
}

/// A custom format of the guide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuideFormat {
    pub trash_id: String,
    pub name: String,
    pub description: Option<String>,
    /// Scores by score set; `default` is the one used when a profile names no other.
    pub scores: BTreeMap<String, i32>,
    /// The format as the guide writes it, which the release pipeline's importer reads.
    pub document: Value,
}

impl GuideFormat {
    /// The score of the format in a score set, falling back to the default set.
    pub fn score(&self, set: &str) -> Option<i32> {
        self.scores.get(set).or_else(|| self.scores.get("default")).copied()
    }
}

/// A custom format offered by a group.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupFormat {
    pub trash_id: String,
    pub name: String,
    /// Added whenever the group is: not a choice of its own.
    pub required: bool,
    /// An optional format that is chosen until the user says otherwise.
    pub default: bool,
}

/// A group of custom formats the guide offers for some of its profiles.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuideGroup {
    pub trash_id: String,
    pub name: String,
    pub description: Option<String>,
    /// Chosen until the user says otherwise.
    pub default: bool,
    pub formats: Vec<GroupFormat>,
    /// The profiles the group is offered for, by trash id.
    pub profiles: Vec<String>,
}

/// One entry of a guide profile's quality list: a quality, or a group of qualities by name.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashQualityItem)]
pub struct GuideQualityItem {
    pub name: String,
    pub allowed: bool,
    /// The qualities of a group; empty for a single quality.
    pub items: Vec<String>,
}

/// A quality profile of the guide.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct GuideProfile {
    pub trash_id: String,
    pub name: String,
    pub description: Option<String>,
    pub url: Option<String>,
    /// The guide's ordering: 1–9 English, 11–19 German, 21–29 French, 81–89 anime, 91–99 SQP.
    pub group: i32,
    /// The score set of the profile; the default set when there is none.
    pub score_set: Option<String>,
    pub upgrade_allowed: bool,
    /// The quality or group name upgrades stop at.
    pub cutoff: String,
    pub min_format_score: i32,
    pub cutoff_format_score: i32,
    pub min_upgrade_format_score: i32,
    /// Radarr only: `Original`, `Any` or a language name.
    pub language: Option<String>,
    /// Highest first, as the guide lists them.
    pub items: Vec<GuideQualityItem>,
    /// The formats every user of the profile gets, by trash id, with the guide's name.
    pub formats: Vec<(String, String)>,
    /// The quality size preset the profile suggests, by trash id.
    pub quality_definition: Option<String>,
}

/// One quality of a size preset.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashQualitySize)]
pub struct GuideSize {
    pub quality: String,
    pub min: Option<f64>,
    pub preferred: Option<f64>,
    pub max: Option<f64>,
}

/// A quality size preset (`movie`, `anime`, `series`, `sqp-streaming`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct GuideSizes {
    pub trash_id: String,
    pub name: String,
    pub qualities: Vec<GuideSize>,
}

/// One place a naming preset fills, with the presets the guide offers for it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct NamingSlot {
    /// `folder`, `file`, `series`, `season`, `episodes.standard`, …
    pub slot: String,
    /// Preset key to format.
    pub options: BTreeMap<String, String>,
}

/// The guide's half for one app.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct AppGuide {
    pub formats: BTreeMap<String, GuideFormat>,
    pub groups: Vec<GuideGroup>,
    pub profiles: Vec<GuideProfile>,
    /// Names of profile groups (Standard, Anime, French, …) with their profiles in order.
    pub profile_groups: Vec<(String, Vec<String>)>,
    pub sizes: Vec<GuideSizes>,
    pub naming: Vec<NamingSlot>,
    /// Formats of which at most one should be scored, as sets of trash ids.
    pub conflicts: Vec<Vec<String>>,
}

impl AppGuide {
    pub fn profile(&self, trash_id: &str) -> Option<&GuideProfile> {
        self.profiles.iter().find(|p| p.trash_id.eq_ignore_ascii_case(trash_id))
    }

    pub fn group(&self, trash_id: &str) -> Option<&GuideGroup> {
        self.groups.iter().find(|g| g.trash_id.eq_ignore_ascii_case(trash_id))
    }

    /// The groups offered for a profile.
    pub fn groups_for<'a>(&'a self, profile: &'a str) -> impl Iterator<Item = &'a GuideGroup> + 'a {
        self.groups.iter().filter(move |g| g.profiles.iter().any(|p| p.eq_ignore_ascii_case(profile)))
    }

    pub fn sizes(&self, trash_id: &str) -> Option<&GuideSizes> {
        self.sizes.iter().find(|s| s.trash_id.eq_ignore_ascii_case(trash_id))
    }
}

/// Where a guide came from.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = TrashGuideOrigin)]
pub enum Origin {
    /// The copy built into this Mediarr.
    Bundled,
    /// Read from GitHub.
    Github,
}

/// The whole guide.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Guide {
    pub format: u32,
    pub origin: Origin,
    /// The commit of the guide's repository the files are from.
    pub commit: Option<String>,
    pub apps: BTreeMap<App, AppGuide>,
    /// Files that could not be read, with why.
    pub problems: Vec<String>,
}

impl Guide {
    pub fn app(&self, app: App) -> Option<&AppGuide> {
        self.apps.get(&app)
    }

    /// Reads the guide from its files, named relative to `docs/json`.
    pub fn parse(origin: Origin, commit: Option<String>, files: &BTreeMap<String, Vec<u8>>) -> Self {
        let mut guide = Guide { format: FORMAT, origin, commit, apps: BTreeMap::new(), problems: Vec::new() };
        for app in App::ALL {
            let prefix = format!("{}/", app.as_str());
            let mut half = AppGuide::default();
            for (path, bytes) in files.range(prefix.clone()..) {
                let Some(rest) = path.strip_prefix(&prefix) else { break };
                if !rest.ends_with(".json") {
                    continue;
                }
                let value: Value = match serde_json::from_slice(bytes) {
                    Ok(value) => value,
                    Err(error) => {
                        guide.problems.push(format!("{path}: not JSON: {error}"));
                        continue;
                    }
                };
                let (folder, _) = rest.split_once('/').unwrap_or(("", rest));
                let outcome = match folder {
                    "cf" => format_of(&value).map(|f| {
                        half.formats.insert(f.trash_id.clone(), f);
                    }),
                    "cf-groups" => group_of(&value).map(|g| half.groups.push(g)),
                    "quality-profiles" => profile_of(&value).map(|p| half.profiles.push(p)),
                    "quality-profile-groups" => {
                        profile_groups_of(&value).map(|g| half.profile_groups.extend(g))
                    }
                    "quality-size" => sizes_of(&value, rest).map(|s| half.sizes.push(s)),
                    "naming" => {
                        half.naming.extend(naming_of(&value));
                        Ok(())
                    }
                    "" if rest == "conflicts.json" => {
                        half.conflicts = conflicts_of(&value);
                        Ok(())
                    }
                    _ => Ok(()),
                };
                if let Err(error) = outcome {
                    guide.problems.push(format!("{path}: {error}"));
                }
            }
            half.groups.sort_by(|a, b| a.name.cmp(&b.name));
            half.profiles.sort_by(|a, b| a.group.cmp(&b.group).then_with(|| a.name.cmp(&b.name)));
            half.sizes.sort_by(|a, b| a.name.cmp(&b.name));
            if !half.formats.is_empty() || !half.profiles.is_empty() {
                guide.apps.insert(app, half);
            }
        }
        guide
    }
}

fn text(value: &Value, key: &str) -> Option<String> {
    value.get(key).and_then(Value::as_str).map(str::trim).filter(|s| !s.is_empty()).map(str::to_string)
}

fn required_text(value: &Value, key: &str) -> Result<String, String> {
    text(value, key).ok_or_else(|| format!("no {key}"))
}

fn trash_id(value: &Value) -> Result<String, String> {
    let id = required_text(value, "trash_id")?;
    if id.len() == 32 && id.chars().all(|c| c.is_ascii_hexdigit()) {
        Ok(id.to_ascii_lowercase())
    } else {
        Err(format!("{id:?} is not a trash id"))
    }
}

fn int(value: &Value, key: &str) -> Option<i32> {
    value.get(key).and_then(Value::as_i64).and_then(|n| i32::try_from(n).ok())
}

fn truthy(value: Option<&Value>) -> bool {
    match value {
        Some(Value::Bool(b)) => *b,
        Some(Value::String(s)) => s.eq_ignore_ascii_case("true"),
        _ => false,
    }
}

fn format_of(value: &Value) -> Result<GuideFormat, String> {
    let trash_id = trash_id(value)?;
    let name = required_text(value, "name")?;
    let scores = value
        .get("trash_scores")
        .and_then(Value::as_object)
        .map(|scores| {
            scores
                .iter()
                .filter_map(|(set, score)| Some((set.clone(), i32::try_from(score.as_i64()?).ok()?)))
                .collect()
        })
        .unwrap_or_default();
    if !value.get("specifications").is_some_and(Value::is_array) {
        return Err(format!("{name}: no specifications"));
    }
    Ok(GuideFormat {
        trash_id,
        name,
        description: text(value, "trash_description"),
        scores,
        document: value.clone(),
    })
}

fn group_of(value: &Value) -> Result<GuideGroup, String> {
    let formats = value
        .get("custom_formats")
        .and_then(Value::as_array)
        .ok_or("no custom_formats")?
        .iter()
        .map(|f| {
            Ok(GroupFormat {
                trash_id: trash_id(f)?,
                name: text(f, "name").unwrap_or_default(),
                required: truthy(f.get("required")),
                default: truthy(f.get("default")),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let profiles = value
        .get("quality_profiles")
        .and_then(|q| q.get("include"))
        .and_then(Value::as_object)
        .map(|include| include.values().filter_map(Value::as_str).map(str::to_ascii_lowercase).collect())
        .unwrap_or_default();
    Ok(GuideGroup {
        trash_id: trash_id(value)?,
        name: required_text(value, "name")?,
        description: text(value, "trash_description"),
        default: truthy(value.get("default")),
        formats,
        profiles,
    })
}

fn profile_of(value: &Value) -> Result<GuideProfile, String> {
    let items = value
        .get("items")
        .and_then(Value::as_array)
        .ok_or("no items")?
        .iter()
        .map(|item| {
            Ok(GuideQualityItem {
                name: required_text(item, "name")?,
                allowed: truthy(item.get("allowed")),
                items: item
                    .get("items")
                    .and_then(Value::as_array)
                    .map(|inner| inner.iter().filter_map(Value::as_str).map(str::to_string).collect())
                    .unwrap_or_default(),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let formats = value
        .get("formatItems")
        .and_then(Value::as_object)
        .map(|map| {
            map.iter()
                .filter_map(|(name, id)| Some((id.as_str()?.to_ascii_lowercase(), name.clone())))
                .collect()
        })
        .unwrap_or_default();
    let quality_definition = value
        .get("trash_quality_definition")
        .and_then(Value::as_object)
        .and_then(|map| map.values().find_map(Value::as_str))
        .map(str::to_ascii_lowercase);
    Ok(GuideProfile {
        trash_id: trash_id(value)?,
        name: required_text(value, "name")?,
        description: text(value, "trash_description"),
        url: text(value, "trash_url"),
        group: int(value, "group").unwrap_or(0),
        score_set: text(value, "trash_score_set"),
        upgrade_allowed: truthy(value.get("upgradeAllowed")),
        cutoff: required_text(value, "cutoff")?,
        min_format_score: int(value, "minFormatScore").unwrap_or(0),
        cutoff_format_score: int(value, "cutoffFormatScore").unwrap_or(0),
        min_upgrade_format_score: int(value, "minUpgradeFormatScore").unwrap_or(1),
        language: text(value, "language"),
        items,
        formats,
        quality_definition,
    })
}

fn profile_groups_of(value: &Value) -> Result<Vec<(String, Vec<String>)>, String> {
    value
        .as_array()
        .ok_or("not a list of groups")?
        .iter()
        .map(|group| {
            let name = required_text(group, "name")?;
            let profiles = group
                .get("profiles")
                .and_then(Value::as_object)
                .map(|map| map.values().filter_map(Value::as_str).map(str::to_ascii_lowercase).collect())
                .unwrap_or_default();
            Ok((name, profiles))
        })
        .collect()
}

fn number(value: &Value, key: &str) -> Option<f64> {
    value.get(key).and_then(Value::as_f64)
}

fn sizes_of(value: &Value, path: &str) -> Result<GuideSizes, String> {
    let file = path.rsplit('/').next().unwrap_or(path).trim_end_matches(".json");
    let qualities = value
        .get("qualities")
        .and_then(Value::as_array)
        .ok_or("no qualities")?
        .iter()
        .map(|q| {
            Ok(GuideSize {
                quality: required_text(q, "quality")?,
                min: number(q, "min"),
                preferred: number(q, "preferred"),
                max: number(q, "max"),
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    Ok(GuideSizes {
        trash_id: trash_id(value)?,
        name: text(value, "type").unwrap_or_else(|| file.to_string()),
        qualities,
    })
}

/// Every object of strings in the naming document is a slot; nested objects name their slot
/// with a dot (`episodes.standard`).
fn naming_of(value: &Value) -> Vec<NamingSlot> {
    fn walk(prefix: &str, value: &Value, out: &mut Vec<NamingSlot>) {
        let Some(map) = value.as_object() else { return };
        let mut options = BTreeMap::new();
        for (key, inner) in map {
            if key.starts_with('$') {
                continue;
            }
            match inner {
                Value::String(format) => {
                    options.insert(key.clone(), format.clone());
                }
                Value::Object(_) => {
                    let slot = if prefix.is_empty() { key.clone() } else { format!("{prefix}.{key}") };
                    walk(&slot, inner, out);
                }
                _ => {}
            }
        }
        if !options.is_empty() && !prefix.is_empty() {
            out.push(NamingSlot { slot: prefix.to_string(), options });
        }
    }
    let mut out = Vec::new();
    walk("", value, &mut out);
    out
}

fn conflicts_of(value: &Value) -> Vec<Vec<String>> {
    value
        .get("custom_formats")
        .and_then(Value::as_array)
        .map(|sets| {
            sets.iter()
                .filter_map(Value::as_object)
                .map(|set| set.keys().map(|k| k.to_ascii_lowercase()).collect())
                .collect()
        })
        .unwrap_or_default()
}
