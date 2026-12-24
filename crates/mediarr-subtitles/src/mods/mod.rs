//! Subtitle modifications, as Sub-Zero's (custom_libs/subzero/modification) make them:
//! hearing-impaired removal, tag removal, OCR fixes, common fixes, colour, frame-rate change,
//! offset shift, right-to-left reversal, emoji removal, upper-case fixing and two-point fit.
//!
//! A modification is named as Bazarr names it, with its arguments in brackets where it takes
//! any: `remove_HI`, `shift_offset(h=0,m=0,s=2,ms=500)`, `change_FPS(from=25,to=23.976)`.
//! Line modifications run line by line in their order; whole-file ones before them, or after
//! them when they say so.

mod ocr;
mod text;

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::format::SubDoc;
use crate::language::Language;

/// One modification with its arguments.
#[derive(Debug, Clone, PartialEq)]
pub struct Mod {
    pub id: ModId,
    pub args: BTreeMap<String, String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[schema(as = SubtitleModId)]
pub enum ModId {
    #[serde(rename = "remove_HI")]
    RemoveHi,
    #[serde(rename = "remove_tags")]
    RemoveTags,
    #[serde(rename = "OCR_fixes")]
    OcrFixes,
    #[serde(rename = "common")]
    Common,
    #[serde(rename = "fix_uppercase")]
    FixUppercase,
    #[serde(rename = "reverse_rtl")]
    ReverseRtl,
    #[serde(rename = "emoji")]
    Emoji,
    #[serde(rename = "color")]
    Color,
    #[serde(rename = "change_FPS")]
    ChangeFps,
    #[serde(rename = "shift_offset")]
    ShiftOffset,
    #[serde(rename = "two_point_fit")]
    TwoPointFit,
}

/// What the API tells about a modification.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct SubtitleModInfo {
    pub id: ModId,
    pub name: String,
    pub description: String,
    /// Takes arguments, and so is applied by hand rather than to every download.
    pub advanced: bool,
    /// The arguments it takes.
    pub args: Vec<String>,
    /// The languages it applies to; empty for all.
    pub languages: Vec<String>,
}

impl ModId {
    pub const ALL: [ModId; 11] = [
        ModId::RemoveHi,
        ModId::RemoveTags,
        ModId::OcrFixes,
        ModId::Common,
        ModId::FixUppercase,
        ModId::ReverseRtl,
        ModId::Emoji,
        ModId::Color,
        ModId::ChangeFps,
        ModId::ShiftOffset,
        ModId::TwoPointFit,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            ModId::RemoveHi => "remove_HI",
            ModId::RemoveTags => "remove_tags",
            ModId::OcrFixes => "OCR_fixes",
            ModId::Common => "common",
            ModId::FixUppercase => "fix_uppercase",
            ModId::ReverseRtl => "reverse_rtl",
            ModId::Emoji => "emoji",
            ModId::Color => "color",
            ModId::ChangeFps => "change_FPS",
            ModId::ShiftOffset => "shift_offset",
            ModId::TwoPointFit => "two_point_fit",
        }
    }

    pub fn parse(text: &str) -> Option<ModId> {
        ModId::ALL.into_iter().find(|m| m.as_str() == text)
    }

    /// The order line modifications run in.
    fn order(self) -> i32 {
        match self {
            ModId::OcrFixes => 10,
            ModId::RemoveHi => 20,
            ModId::Common => 40,
            ModId::FixUppercase => 41,
            ModId::ReverseRtl => 50,
            _ => 100,
        }
    }

    fn whole_file(self) -> bool {
        matches!(
            self,
            ModId::RemoveTags
                | ModId::FixUppercase
                | ModId::Emoji
                | ModId::Color
                | ModId::ChangeFps
                | ModId::ShiftOffset
                | ModId::TwoPointFit
        )
    }

    fn apply_last(self) -> bool {
        matches!(self, ModId::FixUppercase | ModId::Color)
    }

    pub fn info(self) -> SubtitleModInfo {
        let (name, description, advanced, args, languages): (&str, &str, bool, &[&str], &[&str]) = match self
        {
            ModId::RemoveHi => (
                "Remove hearing impaired tags",
                "Removes tags, text and characters meant for hearing impaired people",
                false,
                &[],
                &[],
            ),
            ModId::RemoveTags => (
                "Remove all style tags",
                "Removes every style tag: font, bold, italic, colour",
                false,
                &[],
                &[],
            ),
            ModId::OcrFixes => (
                "Fix common OCR issues",
                "Fixes what goes wrong when a subtitle is turned from pictures into text",
                false,
                &[],
                &[],
            ),
            ModId::Common => {
                ("Basic common fixes", "Fixes common whitespace and punctuation issues", false, &[], &[])
            }
            ModId::FixUppercase => (
                "Fix all-uppercase subtitles",
                "Makes subtitles written in capitals only readable",
                false,
                &[],
                &[],
            ),
            ModId::ReverseRtl => (
                "Reverse punctuation in right-to-left languages",
                "Swaps punctuation for players that do not handle right-to-left marks",
                false,
                &[],
                &["he", "ar", "fa"],
            ),
            ModId::Emoji => ("Remove emoji", "Removes emoji characters", false, &[], &[]),
            ModId::Color => (
                "Change the colour",
                "Gives every line the colour named; whether it shows depends on the player",
                true,
                &["name"],
                &[],
            ),
            ModId::ChangeFps => (
                "Change the frame rate",
                "Re-times the subtitle from one frame rate to another",
                true,
                &["from", "to"],
                &[],
            ),
            ModId::ShiftOffset => (
                "Shift the timing",
                "Adds or subtracts time from the whole subtitle",
                true,
                &["h", "m", "s", "ms"],
                &[],
            ),
            ModId::TwoPointFit => (
                "Two-point fit",
                "Aligns the timing linearly from the first and last lines",
                true,
                &["rh", "rm", "rs", "rms", "from", "to", "oh", "om", "os", "oms"],
                &[],
            ),
        };
        SubtitleModInfo {
            id: self,
            name: name.into(),
            description: description.into(),
            advanced,
            args: args.iter().map(|a| a.to_string()).collect(),
            languages: languages.iter().map(|a| a.to_string()).collect(),
        }
    }
}

/// The colours the colour modification knows.
pub const COLORS: &[(&str, &str)] = &[
    ("white", "FFFFFF"),
    ("light-grey", "C0C0C0"),
    ("red", "FF0000"),
    ("green", "00FF00"),
    ("yellow", "FFFF00"),
    ("blue", "0000FF"),
    ("magenta", "FF00FF"),
    ("cyan", "00FFFF"),
    ("black", "000000"),
    ("dark-red", "800000"),
    ("dark-green", "008000"),
    ("dark-yellow", "808000"),
    ("dark-blue", "000080"),
    ("dark-magenta", "800080"),
    ("dark-cyan", "008080"),
    ("dark-grey", "808080"),
];

impl Mod {
    /// Reads `name` or `name(key=value,...)`.
    pub fn parse(text: &str) -> Option<Mod> {
        let text = text.trim();
        let (name, args) = match text.split_once('(') {
            Some((name, rest)) => (name, rest.strip_suffix(')')?),
            None => (text, ""),
        };
        let id = ModId::parse(name.trim())?;
        let mut parsed = BTreeMap::new();
        for pair in args.split(',').filter(|p| !p.trim().is_empty()) {
            let (k, v) = pair.split_once('=')?;
            parsed.insert(k.trim().to_string(), v.trim().to_string());
        }
        let known = id.info().args;
        if parsed.keys().any(|k| !known.contains(k)) {
            return None;
        }
        match id {
            ModId::Color if !parsed.get("name").is_some_and(|n| COLORS.iter().any(|(c, _)| c == n)) => {
                return None;
            }
            ModId::ChangeFps | ModId::TwoPointFit
                if ["from", "to"]
                    .iter()
                    .any(|k| parsed.get(*k).and_then(|v| v.parse::<f64>().ok()).is_none_or(|v| v <= 0.0)) =>
            {
                return None;
            }
            _ => {}
        }
        if parsed.iter().any(|(k, v)| k != "name" && v.parse::<f64>().is_err()) {
            return None;
        }
        Some(Mod { id, args: parsed })
    }

    pub fn signature(&self) -> String {
        if self.args.is_empty() {
            return self.id.as_str().to_string();
        }
        let args: Vec<String> = self.args.iter().map(|(k, v)| format!("{k}={v}")).collect();
        format!("{}({})", self.id.as_str(), args.join(","))
    }

    fn num(&self, key: &str) -> f64 {
        self.args.get(key).and_then(|v| v.parse().ok()).unwrap_or(0.0)
    }

    fn offset_ms(&self, h: &str, m: &str, s: &str, ms: &str) -> i64 {
        ((self.num(h) * 3600.0 + self.num(m) * 60.0 + self.num(s)) * 1000.0 + self.num(ms)) as i64
    }
}

/// Applies `mods` to the document, for a subtitle in `language`. Returns the signatures of
/// the modifications that were used.
pub fn apply(doc: &mut SubDoc, mods: &[Mod], language: Option<&Language>) -> Vec<String> {
    let uppercase = text::mostly_uppercase(doc);
    // Exclusive modifications appear once; offsets add up.
    let mut chosen: Vec<Mod> = Vec::new();
    let mut offset: Option<Mod> = None;
    for m in mods {
        let info = m.id.info();
        if !info.languages.is_empty()
            && !language.is_some_and(|l| info.languages.iter().any(|c| c == l.official_code2()))
        {
            continue;
        }
        if m.id == ModId::FixUppercase && !uppercase {
            continue;
        }
        if m.id == ModId::ShiftOffset {
            let total = offset.as_ref().map(|o| o.offset_ms("h", "m", "s", "ms")).unwrap_or(0)
                + m.offset_ms("h", "m", "s", "ms");
            let mut args = BTreeMap::new();
            args.insert("ms".to_string(), total.to_string());
            offset = Some(Mod { id: ModId::ShiftOffset, args });
            continue;
        }
        chosen.retain(|c| c.id != m.id || m.id == ModId::TwoPointFit);
        chosen.push(m.clone());
    }
    if let Some(offset) = offset.filter(|o| o.offset_ms("h", "m", "s", "ms") != 0) {
        chosen.push(offset);
    }
    let whole: Vec<&Mod> = chosen.iter().filter(|m| m.id.whole_file()).collect();
    let mut lines: Vec<&Mod> = chosen.iter().filter(|m| !m.id.whole_file()).collect();
    lines.sort_by_key(|m| m.id.order());
    for m in whole.iter().filter(|m| !m.id.apply_last()) {
        apply_whole(doc, m);
    }
    if !lines.is_empty() {
        let ids: Vec<ModId> = lines.iter().map(|m| m.id).collect();
        let ocr = if ids.contains(&ModId::OcrFixes) {
            language.and_then(|l| ocr::table(l.official_code3()))
        } else {
            None
        };
        text::apply_line_mods(doc, &ids, language, uppercase, ocr);
    }
    for m in whole.iter().filter(|m| m.id.apply_last()) {
        apply_whole(doc, m);
    }
    chosen.iter().map(Mod::signature).collect()
}

fn apply_whole(doc: &mut SubDoc, m: &Mod) {
    match m.id {
        ModId::RemoveTags => {
            for e in &mut doc.events {
                e.text = crate::format::strip_tags(&e.text);
            }
        }
        ModId::FixUppercase => {
            for e in &mut doc.events {
                e.text = text::capitalize(&crate::format::strip_tags(&e.text));
            }
        }
        ModId::Emoji => {
            let mut events = doc.events.clone();
            for e in &mut events {
                e.text = text::remove_emoji(&e.text);
            }
            text::keep_if_shown(doc, events);
        }
        ModId::Color => {
            if let Some((_, rgb)) =
                COLORS.iter().find(|(name, _)| Some(*name) == m.args.get("name").map(String::as_str))
            {
                let bgr = format!("{}{}{}", &rgb[4..6], &rgb[2..4], &rgb[0..2]);
                for e in &mut doc.events {
                    e.text = format!("{{\\c&H{bgr}&}}{}{{\\c}}", e.text);
                }
            }
        }
        ModId::ChangeFps => {
            let (from, to) = (m.num("from"), m.num("to"));
            if from > 0.0 && to > 0.0 {
                let ratio = from / to;
                doc.transform(|t| (t as f64 * ratio).round() as i64);
            }
        }
        ModId::ShiftOffset => doc.shift(m.offset_ms("h", "m", "s", "ms")),
        ModId::TwoPointFit => {
            // In one step: a line before the first reference point passes through times
            // below zero on the way, which a step of its own would cut off.
            let reference = m.offset_ms("rh", "rm", "rs", "rms");
            let wanted = m.offset_ms("oh", "om", "os", "oms");
            let (from, to) = (m.num("from"), m.num("to"));
            let ratio = if from > 0.0 && to > 0.0 { from / to } else { 1.0 };
            doc.transform(|t| ((t - reference) as f64 * ratio).round() as i64 + wanted);
        }
        _ => {}
    }
}

/// The modifications from their names, those that are not known left out.
pub fn parse_all(names: &[String]) -> Vec<Mod> {
    names.iter().filter_map(|n| Mod::parse(n)).collect()
}
