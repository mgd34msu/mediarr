//! Matching releases and files against custom formats, and checking formats before they are
//! stored. A port of upstream's `CustomFormatCalculationService`, `SpecificationMatchesGroup`
//! and the `*Specification` classes (reference/*/src/NzbDrone.Core/CustomFormats).

use std::sync::Arc;

use mediarr_indexers::cardigann::regexes;
use mediarr_indexers::model::IndexerFlag;

use super::model::{Condition, ConditionKind, CustomFormat, RELEASE_TYPES, Specification, indexer_flags};
use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::parser::model::{EpisodeReleaseType, ParsedRelease};
use crate::quality::{self, Modifier, Quality, QualitySource};

/// A gigabyte as upstream counts it.
const GIGABYTE: f64 = 1024.0 * 1024.0 * 1024.0;

/// What a release or a file is matched by.
#[derive(Debug, Clone, PartialEq)]
pub struct FormatInput {
    /// The title release title conditions look at: Radarr's simplified release title for films,
    /// the release title for the other kinds.
    pub release_title: String,
    /// The file name of a file, which release title conditions also look at.
    pub filename: Option<String>,
    /// The name a file had before, when that is another one. Release title conditions look at
    /// it as well: the new name need not say all that the old one did.
    pub original_filename: Option<String>,
    /// Bytes.
    pub size: i64,
    /// The indexer flags, as the kind's upstream bit mask (see [`indexer_flag_bits`]).
    pub indexer_flags: i32,
    pub languages: Vec<Language>,
    /// The title's original language, when it is known.
    pub original_language: Option<Language>,
    /// The year the release names, else the title's year.
    pub year: Option<i32>,
    pub quality: Option<Quality>,
    pub release_group: Option<String>,
    pub edition: Option<String>,
    pub release_type: EpisodeReleaseType,
}

impl FormatInput {
    /// The input of a parsed release: what the release says, with the size and flags of the
    /// indexer's listing, the languages it was found to be in (after aggregation), and the
    /// title's year and original language.
    pub fn from_release(
        parsed: &ParsedRelease,
        size: i64,
        indexer_flags: i32,
        languages: &[Language],
        original_language: Option<Language>,
        title_year: Option<i32>,
    ) -> Self {
        let release_title = match &parsed.movie {
            Some(movie) if parsed.kind == ReleaseKind::Movie && !movie.simple_release_title.is_empty() => {
                movie.simple_release_title.clone()
            }
            _ => parsed.release_title.clone(),
        };
        let parsed_year = match (&parsed.movie, &parsed.album) {
            (Some(movie), _) => movie.year,
            (_, Some(album)) => album.release_year,
            _ => parsed.episode.as_ref().and_then(|e| e.series_title_info.year),
        };
        Self {
            release_title,
            filename: None,
            original_filename: None,
            size,
            indexer_flags,
            languages: languages.to_vec(),
            original_language,
            year: parsed_year.filter(|y| *y > 0).or(title_year),
            quality: Some(parsed.quality.quality),
            release_group: parsed.release_group.clone(),
            edition: parsed.movie.as_ref().and_then(|m| m.edition.clone()),
            release_type: parsed.episode.as_ref().map(|e| e.release_type()).unwrap_or_default(),
        }
    }

    /// Adds the file name a file is known by.
    pub fn with_filename(mut self, filename: impl Into<String>) -> Self {
        self.filename = Some(filename.into());
        self
    }
}

/// The upstream bit mask of an indexer's flags for the kind, from the flags the indexer set
/// and the download and upload factors it gave (as upstream's Torznab parser reads them).
pub fn indexer_flag_bits(
    kind: ReleaseKind,
    flags: &[IndexerFlag],
    download_factor: Option<f64>,
    upload_factor: Option<f64>,
) -> i32 {
    let names: Vec<(i32, &str)> = indexer_flags(kind);
    let bit = |name: &str| names.iter().find(|(_, n)| *n == name).map_or(0, |(b, _)| *b);
    let movie = kind == ReleaseKind::Movie;
    let name = |plain: &'static str, radarr: &'static str| if movie { radarr } else { plain };
    let mut bits = 0;
    for flag in flags {
        bits |= match flag {
            IndexerFlag::FreeLeech => bit(name("Freeleech", "G_Freeleech")),
            IndexerFlag::HalfLeech => bit(name("Halfleech", "G_Halfleech")),
            IndexerFlag::DoubleUpload => bit(name("DoubleUpload", "G_DoubleUpload")),
            IndexerFlag::Internal => bit(name("Internal", "G_Internal")),
            IndexerFlag::Scene => bit(name("Scene", "G_Scene")),
            // Upstream has no bit for either. A neutral leech costs nothing to download, which
            // is what the freeleech bit says; an exclusive release has nothing to map to.
            IndexerFlag::NeutralLeech => bit(name("Freeleech", "G_Freeleech")),
            IndexerFlag::Exclusive => 0,
        };
    }
    if let Some(factor) = download_factor {
        if factor == 0.0 {
            bits |= bit(name("Freeleech", "G_Freeleech"));
        } else if (factor - 0.5).abs() < f64::EPSILON {
            bits |= bit(name("Halfleech", "G_Halfleech"));
        } else if (factor - 0.25).abs() < f64::EPSILON {
            bits |= bit(name("Freeleech75", "G_Freeleech75"));
        } else if (factor - 0.75).abs() < f64::EPSILON {
            bits |= bit(name("Freeleech25", "G_Freeleech25"));
        }
    }
    if upload_factor.is_some_and(|f| f >= 2.0) {
        bits |= bit(name("DoubleUpload", "G_DoubleUpload"));
    }
    bits
}

/// A regular expression of a condition, as upstream compiles it: .NET syntax, case ignored.
fn pattern(value: &str) -> Option<Arc<regexes::Regex>> {
    if value.trim().is_empty() {
        return None;
    }
    regexes::compile(&format!("(?i){value}")).ok()
}

/// The compiled pattern of a condition on text; none for the other conditions, and for a
/// pattern that is empty or cannot be compiled, which no text matches.
fn pattern_of(condition: &Condition) -> Option<Arc<regexes::Regex>> {
    match condition {
        Condition::ReleaseTitle(f) | Condition::Edition(f) | Condition::ReleaseGroup(f) => pattern(&f.value),
        _ => None,
    }
}

fn matches_text(pattern: Option<&regexes::Regex>, compared: Option<&str>) -> bool {
    let (Some(compared), Some(re)) = (compared, pattern) else { return false };
    re.is_match(compared).unwrap_or(false)
}

/// Whether one condition holds for the input, before `negate`. `pattern` is what
/// [`pattern_of`] gives for it.
fn condition_holds(
    condition: &Condition,
    pattern: Option<&regexes::Regex>,
    input: &FormatInput,
    kind: ReleaseKind,
) -> bool {
    match condition {
        Condition::ReleaseTitle(_) => {
            matches_text(pattern, Some(&input.release_title))
                || [&input.filename, &input.original_filename].into_iter().flatten().any(|name| {
                    // A file still named like its release needs no second look.
                    *name != input.release_title && matches_text(pattern, Some(name))
                })
        }
        Condition::Edition(_) => matches_text(pattern, input.edition.as_deref()),
        Condition::ReleaseGroup(_) => matches_text(pattern, input.release_group.as_deref()),
        Condition::Language(f) => {
            let compared = match input.original_language {
                Some(original) if f.value == Language::ORIGINAL.id && original != Language::UNKNOWN => {
                    original
                }
                _ => Language { id: f.value },
            };
            if f.except_language {
                input.languages.iter().any(|l| *l != compared)
            } else {
                input.languages.contains(&compared)
            }
        }
        Condition::IndexerFlag(f) => input.indexer_flags & f.value == f.value,
        Condition::Source(f) => {
            input.quality.map_or(QualitySource::Unknown, |q| q.source).upstream_id(kind) == f.value
        }
        Condition::Resolution(f) => input.quality.map_or(0, |q| q.resolution) == f.value,
        Condition::QualityModifier(f) => {
            input.quality.map_or(Modifier::None, |q| q.modifier).upstream_id() == f.value
        }
        Condition::Size(f) => {
            let size = input.size as f64;
            size > f.min * GIGABYTE && size <= f.max * GIGABYTE
        }
        Condition::Year(f) => input.year.is_some_and(|y| y >= f.min && y <= f.max),
        Condition::ReleaseType(f) => release_type_id(input.release_type) == f.value,
    }
}

fn release_type_id(t: EpisodeReleaseType) -> i32 {
    match t {
        EpisodeReleaseType::Unknown => 0,
        EpisodeReleaseType::SingleEpisode => 1,
        EpisodeReleaseType::MultiEpisode => 2,
        EpisodeReleaseType::SeasonPack => 3,
    }
}

/// Whether one condition is satisfied, `negate` applied (upstream's `IsSatisfiedBy`).
pub fn satisfied(spec: &Specification, input: &FormatInput, kind: ReleaseKind) -> bool {
    condition_holds(&spec.condition, pattern_of(&spec.condition).as_deref(), input, kind) != spec.negate
}

/// The conditions of a format with their patterns compiled, for looking at many releases or
/// files.
#[derive(Debug, Clone)]
pub(super) struct Prepared {
    /// The places of the conditions in the format, by implementation, those that only compare
    /// values first: most formats are ruled out without running a pattern.
    groups: Vec<Vec<(usize, Option<Arc<regexes::Regex>>)>>,
}

impl Prepared {
    pub(super) fn new(format: &CustomFormat) -> Self {
        let mut groups: Vec<(ConditionKind, Vec<_>)> = Vec::new();
        for (index, spec) in format.specifications.iter().enumerate() {
            let entry = (index, pattern_of(&spec.condition));
            match groups.iter_mut().find(|(k, _)| *k == spec.condition.kind()) {
                Some((_, list)) => list.push(entry),
                None => groups.push((spec.condition.kind(), vec![entry])),
            }
        }
        groups.sort_by_key(|(_, list)| list.iter().any(|(_, pattern)| pattern.is_some()));
        Self { groups: groups.into_iter().map(|(_, list)| list).collect() }
    }

    /// See [`matches`]. `format` is the one this was made of.
    pub(super) fn matches(&self, format: &CustomFormat, input: &FormatInput, kind: ReleaseKind) -> bool {
        let specs = &format.specifications;
        !self.groups.is_empty()
            && self.groups.iter().all(|group| {
                let mut any = false;
                for (index, pattern) in group {
                    let spec = &specs[*index];
                    // One that holds is enough, so the rest matter only when they must hold.
                    if any && !spec.required {
                        continue;
                    }
                    let holds =
                        condition_holds(&spec.condition, pattern.as_deref(), input, kind) != spec.negate;
                    if !holds && spec.required {
                        return false;
                    }
                    any |= holds;
                }
                any
            })
    }
}

/// Whether the format matches: in every group of conditions of one implementation, no
/// required condition fails and at least one condition holds (upstream's
/// `SpecificationMatchesGroup.DidMatch`). A format without conditions matches nothing.
pub fn matches(format: &CustomFormat, input: &FormatInput, kind: ReleaseKind) -> bool {
    Prepared::new(format).matches(format, input, kind)
}

/// The formats that match, ordered by name as upstream orders them.
pub fn matching<'f>(
    formats: &'f [CustomFormat],
    input: &FormatInput,
    kind: ReleaseKind,
) -> Vec<&'f CustomFormat> {
    let mut found: Vec<&CustomFormat> = formats.iter().filter(|f| matches(f, input, kind)).collect();
    found.sort_by(|a, b| a.name.cmp(&b.name));
    found
}

/// Checks a format's conditions for the kind: each implementation is one the kind offers, its
/// pattern compiles, its value is one of those offered, its range is in order. The message
/// names the condition at fault.
pub fn validate_specifications(specs: &[Specification], kind: ReleaseKind) -> Result<(), String> {
    if specs.is_empty() {
        return Err("a custom format must contain at least one condition".into());
    }
    let allowed = ConditionKind::for_kind(kind);
    for spec in specs {
        if spec.name.trim().is_empty() {
            return Err("condition names cannot be empty or consist only of spaces".into());
        }
        let what = || format!("condition {}", spec.name);
        if !allowed.contains(&spec.condition.kind()) {
            return Err(format!(
                "{}: {} conditions are not available for this media type",
                what(),
                spec.condition.kind().label()
            ));
        }
        match &spec.condition {
            Condition::ReleaseTitle(f) | Condition::Edition(f) | Condition::ReleaseGroup(f) => {
                if f.value.trim().is_empty() {
                    return Err(format!("{}: the regular expression must not be empty", what()));
                }
                if let Err(e) = regexes::compile(&format!("(?i){}", f.value)) {
                    return Err(format!("{}: the regular expression is not valid: {e}", what()));
                }
            }
            Condition::Language(f) => {
                if Language::find(f.value).is_none() {
                    return Err(format!("{}: {} is not a known language", what(), f.value));
                }
            }
            Condition::IndexerFlag(f) => {
                if !indexer_flags(kind).iter().any(|(bit, _)| *bit == f.value) {
                    return Err(format!("{}: {} is not an indexer flag", what(), f.value));
                }
            }
            Condition::Source(f) => {
                if QualitySource::from_upstream_id(kind, f.value).is_none() {
                    return Err(format!("{}: {} is not a source", what(), f.value));
                }
                if kind == ReleaseKind::Episode && f.value == 0 {
                    return Err(format!("{}: choose a source", what()));
                }
            }
            Condition::Resolution(f) => {
                let known = f.value == 0 || quality::resolutions().iter().any(|(r, _)| *r == f.value);
                if !known || (kind == ReleaseKind::Episode && f.value == 0) {
                    return Err(format!("{}: {} is not a resolution", what(), f.value));
                }
            }
            Condition::QualityModifier(f) => {
                if Modifier::from_upstream_id(f.value).is_none() {
                    return Err(format!("{}: {} is not a quality modifier", what(), f.value));
                }
            }
            Condition::Size(f) => {
                if !f.min.is_finite() || !f.max.is_finite() || f.min < 0.0 {
                    return Err(format!("{}: the minimum size must be 0 or more", what()));
                }
                if f.max <= f.min {
                    return Err(format!("{}: the maximum size must be above the minimum", what()));
                }
            }
            Condition::Year(f) => {
                if f.min <= 0 {
                    return Err(format!("{}: the minimum year must be above 0", what()));
                }
                if f.max < f.min {
                    return Err(format!("{}: the maximum year cannot be below the minimum", what()));
                }
            }
            Condition::ReleaseType(f) => {
                if !RELEASE_TYPES.iter().any(|(id, _)| *id == f.value) {
                    return Err(format!("{}: {} is not a release type", what(), f.value));
                }
            }
        }
    }
    Ok(())
}

/// Checks a whole format: a name and valid conditions.
pub fn validate(format: &CustomFormat, kind: ReleaseKind) -> Result<(), String> {
    if format.name.trim().is_empty() {
        return Err("a custom format needs a name".into());
    }
    validate_specifications(&format.specifications, kind)
}
