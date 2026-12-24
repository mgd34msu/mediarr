//! Custom formats: named sets of conditions a release or file is matched against, each worth
//! a score in a quality profile. Reference: reference/*/src/NzbDrone.Core/CustomFormats.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::kind::ReleaseKind;

/// A custom format of one media type.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct CustomFormat {
    pub id: i64,
    pub media_type: String,
    pub name: String,
    /// Whether the `{Custom Formats}` naming token includes this format.
    pub include_custom_format_when_renaming: bool,
    pub specifications: Vec<Specification>,
}

/// One condition of a custom format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = CustomFormatSpecification)]
pub struct Specification {
    pub name: String,
    /// The condition holds when it does not match.
    #[serde(default)]
    pub negate: bool,
    /// The format matches only when this condition holds. Of the conditions that are not
    /// required, at least one of each implementation must hold.
    #[serde(default)]
    pub required: bool,
    #[serde(flatten)]
    pub condition: Condition,
}

/// What a condition looks at, with its settings. Written as upstream exports formats:
/// `"implementation": "ReleaseTitleSpecification", "fields": { "value": "..." }`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(tag = "implementation", content = "fields")]
#[schema(as = CustomFormatCondition)]
pub enum Condition {
    /// The release title matches a regular expression.
    #[serde(rename = "ReleaseTitleSpecification")]
    ReleaseTitle(PatternField),
    /// The edition of a film matches a regular expression.
    #[serde(rename = "EditionSpecification")]
    Edition(PatternField),
    /// The release is in a language (or, with `exceptLanguage`, in any other).
    #[serde(rename = "LanguageSpecification")]
    Language(LanguageField),
    /// The indexer put this flag on the release.
    #[serde(rename = "IndexerFlagSpecification")]
    IndexerFlag(NumberField),
    /// The quality's source is this one (the kind's upstream number).
    #[serde(rename = "SourceSpecification")]
    Source(NumberField),
    /// The quality's resolution is this one.
    #[serde(rename = "ResolutionSpecification")]
    Resolution(NumberField),
    /// The quality's modifier is this one.
    #[serde(rename = "QualityModifierSpecification")]
    QualityModifier(NumberField),
    /// The size lies between the two, in gigabytes.
    #[serde(rename = "SizeSpecification")]
    Size(RangeField),
    /// The release group matches a regular expression.
    #[serde(rename = "ReleaseGroupSpecification")]
    ReleaseGroup(PatternField),
    /// The film's year lies between the two.
    #[serde(rename = "YearSpecification")]
    Year(YearField),
    /// The release is a single episode, several, or a season pack.
    #[serde(rename = "ReleaseTypeSpecification")]
    ReleaseType(NumberField),
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PatternField {
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct NumberField {
    pub value: i32,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct LanguageField {
    pub value: i32,
    #[serde(default)]
    pub except_language: bool,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct RangeField {
    pub min: f64,
    pub max: f64,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct YearField {
    pub min: i32,
    pub max: i32,
}

/// The implementations of conditions, as upstream names them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
pub enum ConditionKind {
    #[serde(rename = "ReleaseTitleSpecification")]
    ReleaseTitle,
    #[serde(rename = "EditionSpecification")]
    Edition,
    #[serde(rename = "LanguageSpecification")]
    Language,
    #[serde(rename = "IndexerFlagSpecification")]
    IndexerFlag,
    #[serde(rename = "SourceSpecification")]
    Source,
    #[serde(rename = "ResolutionSpecification")]
    Resolution,
    #[serde(rename = "QualityModifierSpecification")]
    QualityModifier,
    #[serde(rename = "SizeSpecification")]
    Size,
    #[serde(rename = "ReleaseGroupSpecification")]
    ReleaseGroup,
    #[serde(rename = "YearSpecification")]
    Year,
    #[serde(rename = "ReleaseTypeSpecification")]
    ReleaseType,
}

impl ConditionKind {
    /// Every implementation, of every kind.
    pub const ALL: [ConditionKind; 11] = [
        ConditionKind::ReleaseTitle,
        ConditionKind::Edition,
        ConditionKind::Language,
        ConditionKind::IndexerFlag,
        ConditionKind::Source,
        ConditionKind::Resolution,
        ConditionKind::QualityModifier,
        ConditionKind::Size,
        ConditionKind::ReleaseGroup,
        ConditionKind::Year,
        ConditionKind::ReleaseType,
    ];

    /// Upstream's implementation name.
    pub fn implementation(self) -> &'static str {
        match self {
            ConditionKind::ReleaseTitle => "ReleaseTitleSpecification",
            ConditionKind::Edition => "EditionSpecification",
            ConditionKind::Language => "LanguageSpecification",
            ConditionKind::IndexerFlag => "IndexerFlagSpecification",
            ConditionKind::Source => "SourceSpecification",
            ConditionKind::Resolution => "ResolutionSpecification",
            ConditionKind::QualityModifier => "QualityModifierSpecification",
            ConditionKind::Size => "SizeSpecification",
            ConditionKind::ReleaseGroup => "ReleaseGroupSpecification",
            ConditionKind::Year => "YearSpecification",
            ConditionKind::ReleaseType => "ReleaseTypeSpecification",
        }
    }

    /// Upstream's label for it.
    pub fn label(self) -> &'static str {
        match self {
            ConditionKind::ReleaseTitle => "Release Title",
            ConditionKind::Edition => "Edition",
            ConditionKind::Language => "Language",
            ConditionKind::IndexerFlag => "Indexer Flag",
            ConditionKind::Source => "Source",
            ConditionKind::Resolution => "Resolution",
            ConditionKind::QualityModifier => "Quality Modifier",
            ConditionKind::Size => "Size",
            ConditionKind::ReleaseGroup => "Release Group",
            ConditionKind::Year => "Year",
            ConditionKind::ReleaseType => "Release Type",
        }
    }

    /// Upstream's order of the implementations in its list.
    pub fn order(self) -> i32 {
        match self {
            ConditionKind::ReleaseTitle => 1,
            ConditionKind::Edition => 2,
            ConditionKind::Language => 3,
            ConditionKind::IndexerFlag => 4,
            ConditionKind::Source => 5,
            ConditionKind::Resolution => 6,
            ConditionKind::QualityModifier => 7,
            ConditionKind::Size => 8,
            ConditionKind::ReleaseGroup => 9,
            ConditionKind::Year | ConditionKind::ReleaseType => 10,
        }
    }

    /// The implementations a kind of release offers, as its upstream application does.
    pub fn for_kind(kind: ReleaseKind) -> Vec<ConditionKind> {
        use ConditionKind::*;
        let mut all = match kind {
            ReleaseKind::Movie => vec![
                ReleaseTitle,
                Edition,
                Language,
                IndexerFlag,
                Source,
                Resolution,
                QualityModifier,
                Size,
                ReleaseGroup,
                Year,
            ],
            ReleaseKind::Episode => {
                vec![ReleaseTitle, Language, IndexerFlag, Source, Resolution, Size, ReleaseGroup, ReleaseType]
            }
            ReleaseKind::Music => vec![ReleaseTitle, IndexerFlag, Size, ReleaseGroup],
        };
        all.sort_by_key(|k| k.order());
        all
    }
}

impl Condition {
    pub fn kind(&self) -> ConditionKind {
        match self {
            Condition::ReleaseTitle(_) => ConditionKind::ReleaseTitle,
            Condition::Edition(_) => ConditionKind::Edition,
            Condition::Language(_) => ConditionKind::Language,
            Condition::IndexerFlag(_) => ConditionKind::IndexerFlag,
            Condition::Source(_) => ConditionKind::Source,
            Condition::Resolution(_) => ConditionKind::Resolution,
            Condition::QualityModifier(_) => ConditionKind::QualityModifier,
            Condition::Size(_) => ConditionKind::Size,
            Condition::ReleaseGroup(_) => ConditionKind::ReleaseGroup,
            Condition::Year(_) => ConditionKind::Year,
            Condition::ReleaseType(_) => ConditionKind::ReleaseType,
        }
    }
}

/// The indexer flags custom formats can name, numbered as the kind's upstream application
/// numbers them (its `IndexerFlags`), with their names.
pub fn indexer_flags(kind: ReleaseKind) -> Vec<(i32, &'static str)> {
    match kind {
        ReleaseKind::Movie => vec![
            (1, "G_Freeleech"),
            (2, "G_Halfleech"),
            (4, "G_DoubleUpload"),
            (8, "PTP_Golden"),
            (16, "PTP_Approved"),
            (32, "G_Internal"),
            (64, "AHD_Internal"),
            (128, "G_Scene"),
            (256, "G_Freeleech75"),
            (512, "G_Freeleech25"),
            (1024, "AHD_UserRelease"),
            (2048, "Nuked"),
        ],
        _ => vec![
            (1, "Freeleech"),
            (2, "Halfleech"),
            (4, "DoubleUpload"),
            (8, "Internal"),
            (16, "Scene"),
            (32, "Freeleech75"),
            (64, "Freeleech25"),
            (128, "Nuked"),
        ],
    }
}

/// The release types custom formats of episodes can name (Sonarr's `ReleaseType`).
pub const RELEASE_TYPES: [(i32, &str); 5] =
    [(0, "Unknown"), (1, "SingleEpisode"), (2, "MultiEpisode"), (3, "SeasonPack"), (4, "MultiSeasonPack")];
