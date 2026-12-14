//! Quality profiles, release profiles, delay profiles and quality definitions: what the user
//! sets to say which releases are wanted. References:
//! reference/*/src/NzbDrone.Core/Profiles and reference/*/src/NzbDrone.Core/Qualities.

use std::cmp::Ordering;

use mediarr_indexers::model::Protocol;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::kind::ReleaseKind;
use crate::language::Language;
use crate::quality::{self, Quality, QualityModel};

/// The first id a group of qualities in a profile gets; qualities have ids below it.
pub const FIRST_GROUP_ID: i32 = 1000;

/// One entry of a quality profile: a quality, or a named group of qualities that count as
/// equal.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ProfileItem {
    /// The id of a group (1000 and up); absent for a single quality.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<i32>,
    /// The name of a group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
    /// The quality's id within the kind's catalog; absent for a group.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quality: Option<i32>,
    /// The qualities of a group.
    #[serde(default)]
    #[schema(no_recursion)]
    pub items: Vec<ProfileItem>,
    pub allowed: bool,
}

impl ProfileItem {
    pub fn quality(id: i32, allowed: bool) -> Self {
        Self { id: None, name: None, quality: Some(id), items: Vec::new(), allowed }
    }

    pub fn is_group(&self) -> bool {
        self.quality.is_none()
    }

    /// The ids of the qualities this entry stands for.
    pub fn qualities(&self) -> Vec<i32> {
        match self.quality {
            Some(id) => vec![id],
            None => self.items.iter().filter_map(|i| i.quality).collect(),
        }
    }
}

/// The score a profile gives a custom format.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct FormatScore {
    pub format: i64,
    /// The format's name, filled in when the profile is read.
    #[serde(default)]
    pub name: String,
    pub score: i32,
}

/// Which qualities are wanted, in which order, until when to upgrade, and how custom formats
/// count.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QualityProfile {
    pub id: i64,
    pub media_type: String,
    pub name: String,
    /// Whether a release better than what is there is taken in its place.
    pub upgrade_allowed: bool,
    /// The quality or group id at which upgrading stops.
    pub cutoff: i32,
    /// The qualities, lowest first.
    pub items: Vec<ProfileItem>,
    /// The least score a release needs.
    pub min_format_score: i32,
    /// The score at which upgrading for custom formats stops.
    pub cutoff_format_score: i32,
    /// The least by which a release's score must beat what is there to be an upgrade.
    pub min_upgrade_format_score: i32,
    pub format_items: Vec<FormatScore>,
    /// The language releases must be in (Radarr's profile language): a language, `Any` or
    /// `Original`. Kinds without a profile language have none.
    pub language: Option<Language>,
}

/// Where a quality stands in a profile: the entry, and the place within a group.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct QualityIndex {
    pub index: i32,
    pub group_index: i32,
}

impl QualityIndex {
    pub const NONE: QualityIndex = QualityIndex { index: -1, group_index: -1 };

    pub fn compare(&self, other: &QualityIndex, respect_group_order: bool) -> Ordering {
        let by_index = self.index.cmp(&other.index);
        if by_index != Ordering::Equal || !respect_group_order {
            return by_index;
        }
        self.group_index.cmp(&other.group_index)
    }
}

impl QualityProfile {
    /// Upstream's `GetIndex`: the entry holding the quality or group id.
    pub fn index_of(&self, id: i32, respect_group_order: bool) -> QualityIndex {
        for (i, item) in self.items.iter().enumerate() {
            if item.quality == Some(id) {
                return QualityIndex { index: i as i32, group_index: 0 };
            }
            if item.id.is_some_and(|g| g > 0 && g == id) {
                return QualityIndex { index: i as i32, group_index: 0 };
            }
            for (g, inner) in item.items.iter().enumerate() {
                if inner.quality == Some(id) {
                    return QualityIndex {
                        index: i as i32,
                        group_index: if respect_group_order { g as i32 } else { 0 },
                    };
                }
            }
        }
        QualityIndex::NONE
    }

    /// Compares two qualities by their place in the profile (upstream's `QualityModelComparer`
    /// on the quality alone).
    pub fn compare_qualities(&self, left: i32, right: i32, respect_group_order: bool) -> Ordering {
        self.index_of(left, respect_group_order)
            .compare(&self.index_of(right, respect_group_order), respect_group_order)
    }

    /// Compares two quality models: the quality's place first, then the revision.
    pub fn compare(&self, left: &QualityModel, right: &QualityModel, respect_group_order: bool) -> Ordering {
        self.compare_qualities(left.quality.id, right.quality.id, respect_group_order)
            .then_with(|| left.revision.compare(&right.revision))
    }

    /// Whether the quality is allowed by the profile.
    pub fn allows(&self, id: i32) -> bool {
        self.items.iter().any(|item| {
            if item.quality == Some(id) {
                return item.allowed;
            }
            item.allowed && item.items.iter().any(|inner| inner.quality == Some(id))
        })
    }

    pub fn first_allowed(&self) -> Option<i32> {
        let item = self.items.iter().find(|i| i.allowed)?;
        item.quality.or_else(|| item.items.first().and_then(|i| i.quality))
    }

    pub fn last_allowed(&self) -> Option<i32> {
        let item = self.items.iter().rev().find(|i| i.allowed)?;
        item.quality.or_else(|| item.items.last().and_then(|i| i.quality))
    }

    /// The index of the cutoff entry.
    pub fn cutoff_index(&self) -> QualityIndex {
        self.index_of(self.cutoff, false)
    }

    /// Whether a quality is at or past the cutoff.
    pub fn meets_cutoff(&self, id: i32) -> bool {
        self.index_of(id, false).compare(&self.cutoff_index(), false) != Ordering::Less
    }

    /// The score of a set of matched custom formats (upstream's `CalculateCustomFormatScore`).
    pub fn format_score(&self, formats: &[i64]) -> i32 {
        self.format_items.iter().filter(|f| formats.contains(&f.format)).map(|f| f.score).sum()
    }

    /// The qualities of the profile that are allowed, lowest first.
    pub fn allowed_qualities(&self) -> Vec<i32> {
        self.items.iter().filter(|i| i.allowed).flat_map(ProfileItem::qualities).collect()
    }

    /// Every quality the profile lists, lowest first.
    pub fn all_qualities(&self) -> Vec<i32> {
        self.items.iter().flat_map(ProfileItem::qualities).collect()
    }

    /// Checks the profile against the kind's catalog: every quality is listed exactly once,
    /// groups have names, ids and qualities, the cutoff is an allowed entry, the scores are
    /// in order.
    pub fn validate(&self, kind: ReleaseKind) -> Result<(), String> {
        if self.name.trim().is_empty() {
            return Err("a quality profile needs a name".into());
        }
        let mut seen = std::collections::HashSet::new();
        let mut group_ids = std::collections::HashSet::new();
        for item in &self.items {
            if item.is_group() {
                let Some(id) = item.id else { return Err("every group needs an id of 1000 or more".into()) };
                if id < FIRST_GROUP_ID {
                    return Err(format!("the group id {id} is below {FIRST_GROUP_ID}"));
                }
                if !group_ids.insert(id) {
                    return Err(format!("the group id {id} is used twice"));
                }
                if item.name.as_deref().is_none_or(|n| n.trim().is_empty()) {
                    return Err("every group needs a name".into());
                }
                if item.items.is_empty() {
                    return Err(format!(
                        "the group {} holds no qualities",
                        item.name.as_deref().unwrap_or("")
                    ));
                }
                for inner in &item.items {
                    if inner.is_group() {
                        return Err("groups cannot hold groups".into());
                    }
                }
            } else if !item.items.is_empty() {
                return Err("a single quality cannot hold other qualities".into());
            }
            for id in item.qualities() {
                if quality::find(kind, id).is_none() {
                    return Err(format!("{id} is not a quality of this kind"));
                }
                if !seen.insert(id) {
                    return Err(format!("the quality {} is listed twice", quality_name(kind, id)));
                }
            }
        }
        for q in quality::catalog(kind) {
            if !seen.contains(&q.id) {
                return Err(format!("the quality {} is missing from the profile", q.name));
            }
        }
        if !self.items.iter().any(|i| i.allowed) {
            return Err("a quality profile must allow at least one quality".into());
        }
        let cutoff = self.items.iter().find(|i| i.quality == Some(self.cutoff) || i.id == Some(self.cutoff));
        match cutoff {
            None => return Err("the cutoff must be one of the profile's qualities or groups".into()),
            Some(item) if !item.allowed => {
                return Err("the cutoff must be an allowed quality or group".into());
            }
            _ => {}
        }
        if self.min_upgrade_format_score < 1 {
            return Err("the minimum custom format score increment is at least 1".into());
        }
        if self.upgrade_allowed && self.cutoff_format_score < self.min_format_score {
            return Err("the upgrade-until score cannot be below the minimum score".into());
        }
        match (kind, self.language) {
            (ReleaseKind::Movie, None) => {
                return Err("a film profile needs a language: a language, Any or Original".into());
            }
            (ReleaseKind::Movie, Some(_)) | (_, None) => {}
            (_, Some(_)) => return Err("only film profiles have a language; leave it out".into()),
        }
        Ok(())
    }

    /// Upstream's `GetDefaultProfile`: every quality of the kind grouped as the default
    /// definitions group them, the given ones allowed, `cutoff` the cutoff.
    pub fn default_for(
        kind: ReleaseKind,
        media_type: &str,
        name: &str,
        cutoff: Quality,
        allowed: &[Quality],
    ) -> Self {
        let definitions = quality::default_definitions(kind);
        let mut groups: Vec<(i32, Vec<quality::DefaultDefinition>)> = Vec::new();
        for def in definitions {
            match groups.iter_mut().find(|(w, _)| *w == def.group_weight) {
                Some((_, list)) => list.push(def),
                None => groups.push((def.group_weight, vec![def])),
            }
        }
        let allowed_ids: Vec<i32> = allowed.iter().map(|q| q.id).collect();
        let mut items = Vec::new();
        let mut group_id = FIRST_GROUP_ID;
        let mut profile_cutoff = cutoff.id;
        for (_, group) in groups {
            if group.len() == 1 {
                let id = group[0].quality.id;
                items.push(ProfileItem::quality(id, allowed_ids.contains(&id)));
                continue;
            }
            let group_allowed = group.iter().any(|d| allowed_ids.contains(&d.quality.id));
            items.push(ProfileItem {
                id: Some(group_id),
                name: Some(group[0].group_name.unwrap_or("Group").to_string()),
                quality: None,
                items: group.iter().map(|d| ProfileItem::quality(d.quality.id, group_allowed)).collect(),
                allowed: group_allowed,
            });
            if group.iter().any(|d| d.quality.id == cutoff.id) {
                profile_cutoff = group_id;
            }
            group_id += 1;
        }
        Self {
            id: 0,
            media_type: media_type.to_string(),
            name: name.to_string(),
            upgrade_allowed: false,
            cutoff: profile_cutoff,
            items,
            min_format_score: 0,
            cutoff_format_score: 0,
            min_upgrade_format_score: 1,
            format_items: Vec::new(),
            language: matches!(kind, ReleaseKind::Movie).then_some(Language::ORIGINAL),
        }
    }

    /// The profiles upstream creates on first start, for the kind.
    pub fn defaults(kind: ReleaseKind, media_type: &str) -> Vec<Self> {
        let make = |name: &str, cutoff: Quality, allowed: &[Quality]| {
            Self::default_for(kind, media_type, name, cutoff, allowed)
        };
        match kind {
            ReleaseKind::Movie => {
                use quality::movie::*;
                vec![
                    make(
                        "Any",
                        BLURAY480P,
                        &[
                            WORKPRINT,
                            CAM,
                            TELESYNC,
                            TELECINE,
                            DVDSCR,
                            REGIONAL,
                            SDTV,
                            DVD,
                            DVDR,
                            HDTV720P,
                            HDTV1080P,
                            HDTV2160P,
                            WEBDL480P,
                            WEBRIP480P,
                            WEBDL720P,
                            WEBRIP720P,
                            WEBDL1080P,
                            WEBRIP1080P,
                            WEBDL2160P,
                            WEBRIP2160P,
                            BLURAY480P,
                            BLURAY576P,
                            BLURAY720P,
                            BLURAY1080P,
                            BLURAY2160P,
                            REMUX1080P,
                            REMUX2160P,
                            BRDISK,
                        ],
                    ),
                    make(
                        "SD",
                        BLURAY480P,
                        &[
                            WORKPRINT, CAM, TELESYNC, TELECINE, DVDSCR, REGIONAL, SDTV, DVD, WEBDL480P,
                            WEBRIP480P, BLURAY480P, BLURAY576P,
                        ],
                    ),
                    make("HD-720p", BLURAY720P, &[HDTV720P, WEBDL720P, WEBRIP720P, BLURAY720P]),
                    make(
                        "HD-1080p",
                        BLURAY1080P,
                        &[HDTV1080P, WEBDL1080P, WEBRIP1080P, BLURAY1080P, REMUX1080P],
                    ),
                    make(
                        "Ultra-HD",
                        REMUX2160P,
                        &[HDTV2160P, WEBDL2160P, WEBRIP2160P, BLURAY2160P, REMUX2160P],
                    ),
                    make(
                        "HD - 720p/1080p",
                        BLURAY720P,
                        &[
                            HDTV720P,
                            HDTV1080P,
                            WEBDL720P,
                            WEBRIP720P,
                            WEBDL1080P,
                            WEBRIP1080P,
                            BLURAY720P,
                            BLURAY1080P,
                            REMUX1080P,
                        ],
                    ),
                ]
            }
            ReleaseKind::Episode => {
                use quality::episode::*;
                vec![
                    make(
                        "Any",
                        SDTV,
                        &[
                            SDTV,
                            WEBRIP480P,
                            WEBDL480P,
                            DVD,
                            BLURAY480P,
                            BLURAY576P,
                            HDTV720P,
                            HDTV1080P,
                            WEBRIP720P,
                            WEBDL720P,
                            WEBRIP1080P,
                            WEBDL1080P,
                            BLURAY720P,
                            BLURAY1080P,
                        ],
                    ),
                    make("SD", SDTV, &[SDTV, WEBRIP480P, WEBDL480P, DVD, BLURAY480P, BLURAY576P]),
                    make("HD-720p", HDTV720P, &[HDTV720P, WEBRIP720P, WEBDL720P, BLURAY720P]),
                    make("HD-1080p", HDTV1080P, &[HDTV1080P, WEBRIP1080P, WEBDL1080P, BLURAY1080P]),
                    make("Ultra-HD", HDTV2160P, &[HDTV2160P, WEBRIP2160P, WEBDL2160P, BLURAY2160P]),
                    make(
                        "HD - 720p/1080p",
                        HDTV720P,
                        &[
                            HDTV720P,
                            HDTV1080P,
                            WEBRIP720P,
                            WEBDL720P,
                            WEBRIP1080P,
                            WEBDL1080P,
                            BLURAY720P,
                            BLURAY1080P,
                        ],
                    ),
                ]
            }
            ReleaseKind::Music => {
                use quality::music::*;
                vec![
                    make(
                        "Any",
                        UNKNOWN,
                        &[
                            UNKNOWN, MP3_008, MP3_016, MP3_024, MP3_032, MP3_040, MP3_048, MP3_056, MP3_064,
                            MP3_080, MP3_096, MP3_112, MP3_128, MP3_160, MP3_192, MP3_224, MP3_256, MP3_320,
                            MP3_VBR, MP3_VBR_V2, AAC_192, AAC_256, AAC_320, AAC_VBR, VORBIS_Q5, VORBIS_Q6,
                            VORBIS_Q7, VORBIS_Q8, VORBIS_Q9, VORBIS_Q10, WMA, FLAC, ALAC, FLAC_24, ALAC_24,
                        ],
                    ),
                    make("Lossless", FLAC, &[FLAC, ALAC, FLAC_24, ALAC_24]),
                    make("Standard", MP3_192, &[MP3_192, MP3_256, MP3_320]),
                ]
            }
        }
    }
}

fn quality_name(kind: ReleaseKind, id: i32) -> String {
    quality::find(kind, id).map_or_else(|| id.to_string(), |q| q.name.to_string())
}

/// A term of a release profile that adds to (or takes from) a release's score.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct PreferredTerm {
    /// A word, or a regular expression written `/.../i`.
    pub term: String,
    pub score: i32,
}

/// Words a release must contain, must not contain, or is preferred for, for the titles with a
/// tag in common with it (all titles when it has no tags), on one indexer or all.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseProfile {
    pub id: i64,
    pub media_type: String,
    pub name: String,
    pub enabled: bool,
    /// The release must contain at least one of these. A term written `/.../` is a regular
    /// expression; a plain term is matched without regard to case.
    pub required: Vec<String>,
    /// The release must contain none of these.
    pub ignored: Vec<String>,
    pub preferred: Vec<PreferredTerm>,
    /// Whether the `{Preferred Words}` naming token includes the preferred terms that matched.
    pub include_preferred_when_renaming: bool,
    /// The indexer the profile is limited to; none for all.
    pub indexer_id: Option<i64>,
    pub tags: Vec<i64>,
}

/// How long to wait before grabbing, by protocol, for the titles with a tag in common with it.
/// The profile without tags is the default and always exists.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct DelayProfile {
    pub id: i64,
    pub media_type: String,
    pub enable_usenet: bool,
    pub enable_torrent: bool,
    pub preferred_protocol: Protocol,
    /// Minutes to wait after a usenet release appears.
    pub usenet_delay: i32,
    /// Minutes to wait after a torrent release appears.
    pub torrent_delay: i32,
    /// Its place among the delay profiles: the first that applies to a title is used.
    pub order: i32,
    /// No wait when the release is of the profile's best allowed quality.
    pub bypass_if_highest_quality: bool,
    /// No wait when the release's custom format score reaches `minimumCustomFormatScore`.
    pub bypass_if_above_custom_format_score: bool,
    pub minimum_custom_format_score: i32,
    pub tags: Vec<i64>,
}

impl DelayProfile {
    /// The order of the default profile: after every other.
    pub const DEFAULT_ORDER: i32 = i32::MAX;

    pub fn is_default(&self) -> bool {
        self.order == Self::DEFAULT_ORDER
    }

    pub fn allows(&self, protocol: Protocol) -> bool {
        match protocol {
            Protocol::Usenet => self.enable_usenet,
            Protocol::Torrent => self.enable_torrent,
        }
    }

    /// Minutes to wait for a release of the protocol.
    pub fn delay(&self, protocol: Protocol) -> i32 {
        match protocol {
            Protocol::Usenet => self.usenet_delay,
            Protocol::Torrent => self.torrent_delay,
        }
    }

    /// Upstream's default: both protocols, usenet preferred, no delay.
    pub fn default_for(media_type: &str) -> Self {
        Self {
            id: 0,
            media_type: media_type.to_string(),
            enable_usenet: true,
            enable_torrent: true,
            preferred_protocol: Protocol::Usenet,
            usenet_delay: 0,
            torrent_delay: 0,
            order: Self::DEFAULT_ORDER,
            bypass_if_highest_quality: false,
            bypass_if_above_custom_format_score: false,
            minimum_custom_format_score: 0,
            tags: Vec::new(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        if !self.enable_usenet && !self.enable_torrent {
            return Err("a delay profile must allow usenet, torrents or both".into());
        }
        if self.usenet_delay < 0 || self.torrent_delay < 0 {
            return Err("delays cannot be negative".into());
        }
        if !self.is_default() && self.tags.is_empty() {
            return Err("a delay profile other than the default needs at least one tag".into());
        }
        Ok(())
    }
}

/// The definition of one quality: its title in names, its weight, and the sizes a release of
/// it may have per minute of runtime (kilobits per second for music).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QualityDefinition {
    pub id: i64,
    pub media_type: String,
    pub quality: i32,
    /// The quality's catalog name.
    #[serde(default)]
    pub quality_name: String,
    /// What the quality is called in names (`{Quality Title}`).
    pub title: String,
    pub weight: i32,
    pub min_size: Option<f64>,
    pub max_size: Option<f64>,
    pub preferred_size: Option<f64>,
}

impl QualityDefinition {
    pub fn validate(&self, kind: ReleaseKind) -> Result<(), String> {
        if self.title.trim().is_empty() {
            return Err("a quality definition needs a title".into());
        }
        let limit = quality::size_limit(kind);
        for (what, v) in
            [("minimum", self.min_size), ("maximum", self.max_size), ("preferred", self.preferred_size)]
        {
            if let Some(v) = v
                && !(0.0..=limit).contains(&v)
            {
                return Err(format!("the {what} size of {} must be between 0 and {limit}", self.title));
            }
        }
        if let (Some(min), Some(max)) = (self.min_size, self.max_size)
            && min > max
        {
            return Err(format!("the minimum size of {} is above its maximum", self.title));
        }
        if let (Some(p), Some(max)) = (self.preferred_size, self.max_size)
            && p > max
        {
            return Err(format!("the preferred size of {} is above its maximum", self.title));
        }
        if let (Some(p), Some(min)) = (self.preferred_size, self.min_size)
            && p < min
        {
            return Err(format!("the preferred size of {} is below its minimum", self.title));
        }
        Ok(())
    }
}
