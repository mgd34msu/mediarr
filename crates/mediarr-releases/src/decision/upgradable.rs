//! Whether a release is an upgrade over what is there (upstream's `UpgradableSpecification`).

use std::cmp::Ordering;

use crate::kind::ReleaseKind;
use crate::profiles::QualityProfile;
use crate::quality::{self, ProperDownloadType, QualityModel};

/// Why a release is not an upgrade (upstream's `UpgradeableRejectReason`, without `None`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UpgradeRejection {
    BetterQuality,
    BetterRevision,
    QualityCutoff,
    CustomFormatCutoff,
    CustomFormatScore,
    MinCustomFormatScore,
    UpgradesNotAllowed,
}

/// The upgrade rules of one profile.
#[derive(Debug, Clone, Copy)]
pub struct Upgradable<'a> {
    pub kind: ReleaseKind,
    pub profile: &'a QualityProfile,
    pub propers: ProperDownloadType,
}

impl<'a> Upgradable<'a> {
    pub fn new(kind: ReleaseKind, profile: &'a QualityProfile, propers: ProperDownloadType) -> Self {
        Self { kind, profile, propers }
    }

    fn compare_quality(&self, new: &QualityModel, current: &QualityModel) -> Ordering {
        self.profile.compare_qualities(new.quality.id, current.quality.id, false)
    }

    /// `None` when the new release is an upgrade, else why not.
    pub fn is_upgradable(
        &self,
        current: &QualityModel,
        current_score: i32,
        new: &QualityModel,
        new_score: i32,
    ) -> Option<UpgradeRejection> {
        let quality = self.compare_quality(new, current);
        if quality == Ordering::Greater && self.quality_cutoff_not_met(current, Some(new)) {
            return None;
        }
        if quality == Ordering::Less {
            return Some(UpgradeRejection::BetterQuality);
        }
        let revision = new.revision.compare(&current.revision);
        if self.propers != ProperDownloadType::DoNotPrefer && revision == Ordering::Greater {
            return None;
        }
        if !self.profile.upgrade_allowed {
            return Some(UpgradeRejection::UpgradesNotAllowed);
        }
        if self.propers != ProperDownloadType::DoNotPrefer && revision == Ordering::Less {
            return Some(UpgradeRejection::BetterRevision);
        }
        if quality == Ordering::Greater {
            return Some(UpgradeRejection::QualityCutoff);
        }
        if new_score <= current_score {
            return Some(UpgradeRejection::CustomFormatScore);
        }
        if current_score >= self.profile.cutoff_format_score {
            return Some(UpgradeRejection::CustomFormatCutoff);
        }
        if new_score < current_score.saturating_add(self.profile.min_upgrade_format_score) {
            return Some(UpgradeRejection::MinCustomFormatScore);
        }
        None
    }

    /// Lidarr's form of [`Self::is_upgradable`], for files that are replaced together: one that
    /// is better than the new release rules it out, and otherwise it is an upgrade when it is one
    /// for any of them. With the reason comes the quality it is about.
    pub fn is_upgradable_over(
        &self,
        current: &[QualityModel],
        current_score: i32,
        new: &QualityModel,
        new_score: i32,
    ) -> Option<(UpgradeRejection, QualityModel)> {
        let mut upgrade = false;
        let mut refused = None;
        for quality in current {
            match self.is_upgradable(quality, current_score, new, new_score) {
                None => upgrade = true,
                Some(reason) if self.is_better(quality, new) => return Some((reason, *quality)),
                Some(reason) => {
                    refused.get_or_insert((reason, *quality));
                }
            }
        }
        refused.filter(|_| !upgrade)
    }

    /// Whether what is there is of a better quality, or of a newer revision when those count.
    fn is_better(&self, current: &QualityModel, new: &QualityModel) -> bool {
        match self.compare_quality(current, new) {
            Ordering::Greater => true,
            Ordering::Equal => {
                self.propers != ProperDownloadType::DoNotPrefer
                    && current.revision.compare(&new.revision) == Ordering::Greater
            }
            Ordering::Less => false,
        }
    }

    /// The cutoff the profile upgrades to: its cutoff, or its first allowed quality when it
    /// does not upgrade.
    pub fn effective_cutoff(&self) -> i32 {
        if self.profile.upgrade_allowed {
            self.profile.cutoff
        } else {
            self.profile.first_allowed().unwrap_or(self.profile.cutoff)
        }
    }

    pub fn quality_cutoff_not_met(&self, current: &QualityModel, new: Option<&QualityModel>) -> bool {
        if self.profile.compare_qualities(current.quality.id, self.effective_cutoff(), false)
            == Ordering::Less
        {
            return true;
        }
        new.is_some_and(|n| self.is_revision_upgrade(current, n))
    }

    pub fn custom_format_cutoff_not_met(&self, current_score: i32) -> bool {
        let cutoff = if self.profile.upgrade_allowed {
            self.profile.cutoff_format_score
        } else {
            self.profile.min_format_score
        };
        current_score < cutoff
    }

    pub fn cutoff_not_met(
        &self,
        current: &QualityModel,
        current_score: i32,
        new: Option<&QualityModel>,
    ) -> bool {
        self.quality_cutoff_not_met(current, new) || self.custom_format_cutoff_not_met(current_score)
    }

    /// Lidarr's form: any of several qualities below the cutoff.
    pub fn any_cutoff_not_met(
        &self,
        current: &[QualityModel],
        current_score: i32,
        new: Option<&QualityModel>,
    ) -> bool {
        current.iter().any(|q| self.quality_cutoff_not_met(q, new))
            || self.custom_format_cutoff_not_met(current_score)
    }

    /// The same quality, in a newer revision.
    pub fn is_revision_upgrade(&self, current: &QualityModel, new: &QualityModel) -> bool {
        current.quality.id == new.quality.id && new.revision.compare(&current.revision) == Ordering::Greater
    }

    pub fn is_upgrade_allowed(
        &self,
        current: &QualityModel,
        current_score: i32,
        new: &QualityModel,
        new_score: i32,
    ) -> bool {
        let quality_upgrade = self.profile.compare(new, current, false) == Ordering::Greater;
        let format_upgrade = new_score > current_score;
        if self.is_revision_upgrade(current, new) {
            return true;
        }
        !((quality_upgrade || format_upgrade) && !self.profile.upgrade_allowed)
    }

    /// The name of the profile's entry holding a quality or group id, as upstream prints a
    /// profile item.
    pub fn entry_name(&self, id: i32) -> String {
        let index = self.profile.index_of(id, false);
        let Some(item) = usize::try_from(index.index).ok().and_then(|i| self.profile.items.get(i)) else {
            return quality::find(self.kind, id).map_or_else(|| id.to_string(), |q| q.name.to_string());
        };
        match (&item.name, item.quality) {
            (_, Some(q)) => quality::find(self.kind, q).map_or_else(|| q.to_string(), |q| q.name.to_string()),
            (Some(name), None) => name.clone(),
            (None, None) => id.to_string(),
        }
    }

    /// The name of the profile's cutoff entry.
    pub fn cutoff_name(&self) -> String {
        self.entry_name(self.profile.cutoff)
    }

    /// The name of the entry upgrading stops at (see [`Self::effective_cutoff`]).
    pub fn effective_cutoff_name(&self) -> String {
        self.entry_name(self.effective_cutoff())
    }
}
