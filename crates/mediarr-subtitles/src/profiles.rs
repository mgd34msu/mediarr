//! Language profiles: the subtitles a title should have, and from those and the subtitles a
//! media file has, the ones it is missing (Bazarr's subtitles/indexer/profile_requirements.py).

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::language::{Language, SubLang};

/// Whether a profile item wants subtitles for the hearing impaired.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema,
)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleHiMode)]
pub enum HiMode {
    /// Regular subtitles; ones for the hearing impaired do when there is nothing else.
    #[default]
    Normal,
    /// Only subtitles for the hearing impaired.
    Required,
    /// Never subtitles for the hearing impaired.
    Excluded,
}

/// One language a profile asks for.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProfileItem {
    pub id: i32,
    /// The two-letter code.
    pub language: String,
    #[serde(default)]
    pub forced: bool,
    #[serde(default)]
    pub hi: HiMode,
    /// Not wanted when an audio track is in this language.
    #[serde(default)]
    pub audio_exclude: bool,
    /// Wanted only when an audio track is in this language.
    #[serde(default)]
    pub audio_only_include: bool,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleGroupOperator)]
pub enum GroupOperator {
    /// Every item of the group.
    #[default]
    And,
    /// Any one item of the group.
    Or,
}

/// A group of items of an enhanced profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProfileGroup {
    pub id: i32,
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub operator: GroupOperator,
    pub items: Vec<SubtitleProfileItem>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = SubtitleProfileType)]
pub enum ProfileType {
    /// A list of languages.
    #[default]
    Basic,
    /// Groups of languages, each satisfied by all or by one of its items.
    Enhanced,
}

impl ProfileType {
    pub fn as_str(self) -> &'static str {
        match self {
            ProfileType::Basic => "basic",
            ProfileType::Enhanced => "enhanced",
        }
    }

    pub fn parse(text: &str) -> Self {
        if text == "enhanced" { ProfileType::Enhanced } else { ProfileType::Basic }
    }
}

/// The cutoff that is met as soon as any item (or group) is.
pub const ANY_CUTOFF: i32 = 65535;

/// A language profile.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProfile {
    pub id: i64,
    pub name: String,
    pub profile_type: ProfileType,
    /// The items of a basic profile; every item of an enhanced one.
    pub items: Vec<SubtitleProfileItem>,
    /// The groups of an enhanced profile.
    pub groups: Vec<SubtitleProfileGroup>,
    /// Once the item (or group) with this id is there, nothing more is searched for. 65535:
    /// any of them. None: never.
    #[schema(required = true)]
    pub cutoff: Option<i32>,
    /// Keep downloaded subtitles in their own format instead of turning them into SubRip.
    pub original_format: bool,
    /// Expressions a subtitle's release must match, each of them.
    pub must_contain: Vec<String>,
    /// Expressions a subtitle's release must not match.
    pub must_not_contain: Vec<String>,
    /// Titles with this tag get this profile.
    #[schema(required = true)]
    pub tag: Option<String>,
    /// How many titles have the profile.
    #[serde(default)]
    pub titles: u64,
}

/// A profile as it is created or changed.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleProfileInput {
    pub name: String,
    #[serde(default)]
    pub profile_type: ProfileType,
    #[serde(default)]
    pub items: Vec<SubtitleProfileItem>,
    #[serde(default)]
    pub groups: Vec<SubtitleProfileGroup>,
    #[serde(default)]
    pub cutoff: Option<i32>,
    #[serde(default)]
    pub original_format: bool,
    #[serde(default)]
    pub must_contain: Vec<String>,
    #[serde(default)]
    pub must_not_contain: Vec<String>,
    #[serde(default)]
    pub tag: Option<String>,
}

impl SubtitleProfileInput {
    /// Rejects what cannot be saved; the message says what to change.
    pub fn check(&self) -> Result<(), String> {
        let name = self.name.trim();
        if name.is_empty() || name.chars().count() > 200 {
            return Err("a profile needs a name of at most 200 characters".into());
        }
        let items: Vec<&SubtitleProfileItem> = match self.profile_type {
            ProfileType::Basic => self.items.iter().collect(),
            ProfileType::Enhanced => self.groups.iter().flat_map(|g| g.items.iter()).collect(),
        };
        if items.is_empty() {
            return Err("a profile asks for at least one language".into());
        }
        let mut ids = BTreeSet::new();
        for item in &items {
            if Language::from_code2(&item.language).is_none() {
                return Err(format!("{} is not a language code", item.language));
            }
            if item.forced && item.hi == HiMode::Required {
                return Err("a subtitle is either forced or for the hearing impaired, not both".into());
            }
            if item.audio_exclude && item.audio_only_include {
                return Err("an item cannot both exclude and require an audio language".into());
            }
            if self.profile_type == ProfileType::Basic && !ids.insert(item.id) {
                return Err(format!("item id {} is used twice", item.id));
            }
        }
        if let Some(cutoff) = self.cutoff.filter(|c| *c != ANY_CUTOFF) {
            let known = match self.profile_type {
                ProfileType::Basic => self.items.iter().any(|i| i.id == cutoff),
                ProfileType::Enhanced => self.groups.iter().any(|g| g.id == cutoff),
            };
            if !known {
                return Err(format!("the cutoff {cutoff} is not an item of the profile"));
            }
        }
        for pattern in self.must_contain.iter().chain(&self.must_not_contain) {
            if regex::RegexBuilder::new(pattern).case_insensitive(true).build().is_err() {
                return Err(format!("{pattern} is not a valid expression"));
            }
        }
        Ok(())
    }

    /// Every item, of the groups too.
    pub fn all_items(&self) -> Vec<SubtitleProfileItem> {
        match self.profile_type {
            ProfileType::Basic => self.items.clone(),
            ProfileType::Enhanced => self.groups.iter().flat_map(|g| g.items.clone()).collect(),
        }
    }
}

/// `pt:pb`, `en@hi:en`: two languages counted as one another. Returns both sides as
/// (language, forced, hi).
pub fn parse_language_equal(text: &str) -> Option<(SubLang, SubLang)> {
    let (from, to) = text.split_once(':')?;
    Some((parse_equal_side(from)?, parse_equal_side(to)?))
}

fn parse_equal_side(text: &str) -> Option<SubLang> {
    let (code, mark) = match text.split_once('@') {
        Some((c, m)) => (c, m),
        None => (text, ""),
    };
    let language = Language::parse(code.trim())?;
    Some(SubLang { language, forced: mark == "forced", hi: mark == "hi" })
}

/// One wanted or present subtitle as the calculation compares them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Entry {
    pub language: &'static str,
    pub forced: bool,
    pub hi: HiMode,
}

impl Entry {
    fn present(language: &'static str, forced: bool, hi: bool) -> Self {
        Entry { language, forced, hi: if hi { HiMode::Required } else { HiMode::Normal } }
    }

    /// What is searched for: the language with its marks.
    pub fn search_lang(&self) -> Option<SubLang> {
        Some(SubLang {
            language: Language::from_code2(self.language)?,
            forced: self.forced,
            hi: self.hi == HiMode::Required,
        })
    }

    /// `en`, `en:forced`, `en:hi`.
    pub fn key(&self) -> String {
        match (self.forced, self.hi) {
            (true, _) => format!("{}:forced", self.language),
            (false, HiMode::Required) => format!("{}:hi", self.language),
            _ => self.language.to_string(),
        }
    }
}

/// Everything the missing subtitles are worked out from.
#[derive(Debug)]
pub struct Requirements<'a> {
    pub profile: &'a SubtitleProfile,
    /// The languages of the media file's audio tracks.
    pub audio: &'a [Language],
    /// What the media file has: language, forced, for the hearing impaired.
    pub present: &'a [SubLang],
    pub equals: &'a [(SubLang, SubLang)],
}

impl Requirements<'_> {
    fn matches_audio(&self, item: &SubtitleProfileItem) -> bool {
        let Some(language) = Language::from_code2(&item.language) else { return false };
        self.audio.iter().any(|a| a.official_code2() == language.official_code2())
    }

    fn desired(&self, items: &[SubtitleProfileItem]) -> Vec<Entry> {
        let mut out = Vec::new();
        for item in items {
            let Some(language) = Language::from_code2(&item.language) else { continue };
            if item.audio_exclude && self.matches_audio(item) {
                continue;
            }
            if item.audio_only_include && !self.matches_audio(item) {
                continue;
            }
            out.push(Entry { language: language.code2, forced: item.forced, hi: item.hi });
        }
        out
    }

    fn actual(&self) -> Vec<Entry> {
        self.present.iter().map(|s| Entry::present(s.language.code2, s.forced, s.hi)).collect()
    }

    /// The present subtitles with what the language equivalences add to them.
    fn expanded(&self, actual: &[Entry]) -> Vec<Entry> {
        let mut out: Vec<Entry> = Vec::new();
        for (from, to) in self.equals {
            for a in actual {
                let a_hi = a.hi == HiMode::Required;
                if a.language == from.language.code2 && a.forced == from.forced && a_hi == from.hi {
                    let entry = Entry::present(to.language.code2, to.forced, to.hi);
                    if !out.contains(&entry) {
                        out.push(entry);
                    }
                }
            }
        }
        out
    }

    fn non_hi_languages(items: &[SubtitleProfileItem]) -> BTreeSet<String> {
        items.iter().filter(|i| !i.forced && i.hi == HiMode::Excluded).map(|i| i.language.clone()).collect()
    }

    fn unsatisfied(
        desired: &[Entry],
        actual: &[Entry],
        expanded: &[Entry],
        non_hi: &BTreeSet<String>,
    ) -> Vec<Entry> {
        let mut missing: Vec<Entry> =
            desired.iter().filter(|d| !actual.contains(d) && !expanded.contains(d)).copied().collect();
        for item in actual {
            if item.hi == HiMode::Required && !item.forced && !non_hi.contains(item.language) {
                missing
                    .retain(|m| *m != Entry { language: item.language, forced: false, hi: HiMode::Normal });
            } else if item.hi == HiMode::Normal && !item.forced && non_hi.contains(item.language) {
                missing
                    .retain(|m| *m != Entry { language: item.language, forced: false, hi: HiMode::Excluded });
            }
        }
        missing
    }

    fn cutoff_met(
        &self,
        cutoff_items: &[SubtitleProfileItem],
        actual: &[Entry],
        expanded: &[Entry],
        non_hi: &BTreeSet<String>,
    ) -> bool {
        for item in cutoff_items {
            let Some(language) = Language::from_code2(&item.language) else { continue };
            let wanted = Entry { language: language.code2, forced: item.forced, hi: item.hi };
            if item.audio_only_include && !self.matches_audio(item) {
                continue;
            }
            let met = (item.audio_exclude && self.matches_audio(item))
                || actual.contains(&wanted)
                || expanded.contains(&wanted)
                || (wanted.hi == HiMode::Normal
                    && !wanted.forced
                    && !non_hi.contains(wanted.language)
                    && actual.contains(&Entry {
                        language: wanted.language,
                        forced: false,
                        hi: HiMode::Required,
                    }))
                || (wanted.hi == HiMode::Excluded
                    && actual.contains(&Entry {
                        language: wanted.language,
                        forced: wanted.forced,
                        hi: HiMode::Normal,
                    }));
            if met {
                return true;
            }
        }
        false
    }

    /// The subtitles the media file is missing; nothing once the cutoff is met.
    pub fn missing(&self) -> Vec<Entry> {
        let actual = self.actual();
        let expanded = self.expanded(&actual);
        match self.profile.profile_type {
            ProfileType::Basic => {
                let items = &self.profile.items;
                let non_hi = Self::non_hi_languages(items);
                let cutoff_items: Vec<SubtitleProfileItem> = match self.profile.cutoff {
                    None => Vec::new(),
                    Some(ANY_CUTOFF) => items.clone(),
                    Some(id) => items.iter().filter(|i| i.id == id).cloned().collect(),
                };
                if self.cutoff_met(&cutoff_items, &actual, &expanded, &non_hi) {
                    return Vec::new();
                }
                Self::unsatisfied(&self.desired(items), &actual, &expanded, &non_hi)
            }
            ProfileType::Enhanced => {
                let all: Vec<SubtitleProfileItem> =
                    self.profile.groups.iter().flat_map(|g| g.items.clone()).collect();
                let non_hi = Self::non_hi_languages(&all);
                let mut satisfied = BTreeSet::new();
                let mut missing: Vec<Entry> = Vec::new();
                for group in &self.profile.groups {
                    let entries = self.desired(&group.items);
                    if entries.is_empty() {
                        satisfied.insert(group.id);
                        continue;
                    }
                    let each: Vec<bool> = entries
                        .iter()
                        .map(|e| {
                            Self::unsatisfied(std::slice::from_ref(e), &actual, &expanded, &non_hi).is_empty()
                        })
                        .collect();
                    let ok = match group.operator {
                        GroupOperator::Or => each.iter().any(|b| *b),
                        GroupOperator::And => each.iter().all(|b| *b),
                    };
                    if ok {
                        satisfied.insert(group.id);
                        continue;
                    }
                    for (entry, done) in entries.iter().zip(each) {
                        if !done && !missing.contains(entry) {
                            missing.push(*entry);
                        }
                    }
                }
                let met = match self.profile.cutoff {
                    None => false,
                    Some(ANY_CUTOFF) => !satisfied.is_empty(),
                    Some(id) => satisfied.contains(&id),
                };
                if met { Vec::new() } else { missing }
            }
        }
    }
}

/// How hard the hearing-impaired mark is held to when searching for an entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HiPreference {
    DontPrefer,
    ForceHi,
    ForceNonHi,
}

impl HiPreference {
    pub fn of(hi: HiMode) -> Self {
        match hi {
            HiMode::Normal => HiPreference::DontPrefer,
            HiMode::Required => HiPreference::ForceHi,
            HiMode::Excluded => HiPreference::ForceNonHi,
        }
    }

    /// The hearing-impaired value that earns the match point.
    pub fn scored(self) -> bool {
        self == HiPreference::ForceHi
    }
}

/// Whether a release passes a profile's must-contain and must-not-contain expressions.
pub fn release_allowed(release: &str, must_contain: &[String], must_not_contain: &[String]) -> bool {
    if release.is_empty() {
        return true;
    }
    let found = |p: &String| {
        regex::RegexBuilder::new(p)
            .case_insensitive(true)
            .build()
            .map(|r| r.is_match(release))
            .unwrap_or(false)
    };
    !must_not_contain.iter().any(found) && must_contain.iter().all(found)
}
