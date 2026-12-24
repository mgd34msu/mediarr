//! Qualities: what a release is, as far as its source, resolution and encoding go.
//!
//! Each kind of release has its own catalog, faithful to the application it comes from:
//! films use Radarr's qualities, episodes Sonarr's and music Lidarr's, each with its own ids
//! and names (reference/{radarr,sonarr,lidarr}/src/NzbDrone.Core/Qualities/Quality.cs). An id
//! means something only together with the kind of release.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::kind::ReleaseKind;

/// Where a video release comes from. Radarr and Sonarr name these differently; both sets are
/// here, and each catalog uses the ones of its application.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum QualitySource {
    Unknown,
    Cam,
    Telesync,
    Telecine,
    Workprint,
    Dvd,
    Television,
    /// Sonarr's raw HD television capture.
    TelevisionRaw,
    Web,
    WebRip,
    Bluray,
    /// Sonarr's Blu-ray remux.
    BlurayRaw,
}

impl QualitySource {
    pub const ALL: [QualitySource; 12] = [
        QualitySource::Unknown,
        QualitySource::Cam,
        QualitySource::Telesync,
        QualitySource::Telecine,
        QualitySource::Workprint,
        QualitySource::Dvd,
        QualitySource::Television,
        QualitySource::TelevisionRaw,
        QualitySource::Web,
        QualitySource::WebRip,
        QualitySource::Bluray,
        QualitySource::BlurayRaw,
    ];

    /// The number upstream gives the source in the custom format specifications of the kind.
    pub fn upstream_id(self, kind: ReleaseKind) -> i32 {
        match kind {
            // Sonarr: Unknown, Television, TelevisionRaw, Web, WebRip, DVD, Bluray, BlurayRaw.
            ReleaseKind::Episode => match self {
                QualitySource::Television => 1,
                QualitySource::TelevisionRaw => 2,
                QualitySource::Web => 3,
                QualitySource::WebRip => 4,
                QualitySource::Dvd => 5,
                QualitySource::Bluray => 6,
                QualitySource::BlurayRaw => 7,
                _ => 0,
            },
            // Radarr: UNKNOWN, CAM, TELESYNC, TELECINE, WORKPRINT, DVD, TV, WEBDL, WEBRIP, BLURAY.
            _ => match self {
                QualitySource::Cam => 1,
                QualitySource::Telesync => 2,
                QualitySource::Telecine => 3,
                QualitySource::Workprint => 4,
                QualitySource::Dvd => 5,
                QualitySource::Television | QualitySource::TelevisionRaw => 6,
                QualitySource::Web => 7,
                QualitySource::WebRip => 8,
                QualitySource::Bluray | QualitySource::BlurayRaw => 9,
                QualitySource::Unknown => 0,
            },
        }
    }

    /// The source upstream numbers so for the kind.
    pub fn from_upstream_id(kind: ReleaseKind, id: i32) -> Option<Self> {
        Self::for_kind(kind).into_iter().find(|s| s.upstream_id(kind) == id)
    }

    /// The sources the kind's custom formats offer, in upstream order.
    pub fn for_kind(kind: ReleaseKind) -> Vec<QualitySource> {
        match kind {
            ReleaseKind::Episode => vec![
                QualitySource::Unknown,
                QualitySource::Television,
                QualitySource::TelevisionRaw,
                QualitySource::Web,
                QualitySource::WebRip,
                QualitySource::Dvd,
                QualitySource::Bluray,
                QualitySource::BlurayRaw,
            ],
            ReleaseKind::Movie => vec![
                QualitySource::Unknown,
                QualitySource::Cam,
                QualitySource::Telesync,
                QualitySource::Telecine,
                QualitySource::Workprint,
                QualitySource::Dvd,
                QualitySource::Television,
                QualitySource::Web,
                QualitySource::WebRip,
                QualitySource::Bluray,
            ],
            ReleaseKind::Music => Vec::new(),
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            QualitySource::Unknown => "Unknown",
            QualitySource::Cam => "CAM",
            QualitySource::Telesync => "TELESYNC",
            QualitySource::Telecine => "TELECINE",
            QualitySource::Workprint => "WORKPRINT",
            QualitySource::Dvd => "DVD",
            QualitySource::Television => "TV",
            QualitySource::TelevisionRaw => "Raw-HD",
            QualitySource::Web => "WEBDL",
            QualitySource::WebRip => "WEBRip",
            QualitySource::Bluray => "Bluray",
            QualitySource::BlurayRaw => "Bluray Remux",
        }
    }
}

/// What was done to a video release besides its source (Radarr's `Modifier`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Modifier {
    None,
    Regional,
    Screener,
    RawHd,
    BrDisk,
    Remux,
}

impl Modifier {
    pub const ALL: [Modifier; 6] = [
        Modifier::None,
        Modifier::Regional,
        Modifier::Screener,
        Modifier::RawHd,
        Modifier::BrDisk,
        Modifier::Remux,
    ];

    /// Radarr's number for the modifier.
    pub fn upstream_id(self) -> i32 {
        self as i32
    }

    pub fn from_upstream_id(id: i32) -> Option<Self> {
        Self::ALL.into_iter().find(|m| m.upstream_id() == id)
    }

    pub fn label(self) -> &'static str {
        match self {
            Modifier::None => "None",
            Modifier::Regional => "REGIONAL",
            Modifier::Screener => "SCREENER",
            Modifier::RawHd => "RAWHD",
            Modifier::BrDisk => "BRDISK",
            Modifier::Remux => "REMUX",
        }
    }
}

/// The resolutions the custom formats of video offer (upstream's `Resolution`).
pub const RESOLUTIONS: [(i32, &str); 6] =
    [(360, "R360p"), (480, "R480p"), (540, "R540p"), (576, "R576p"), (720, "R720p"), (1080, "R1080p")];

/// Every resolution a custom format can name, with 2160p, in upstream order.
pub fn resolutions() -> Vec<(i32, &'static str)> {
    let mut all = RESOLUTIONS.to_vec();
    all.push((2160, "R2160p"));
    all
}

/// One quality of a catalog.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ReleaseQuality)]
pub struct Quality {
    pub id: i32,
    pub name: &'static str,
    pub source: QualitySource,
    /// Lines of the picture; 0 when unknown or not video.
    pub resolution: i32,
    pub modifier: Modifier,
}

const fn q(
    id: i32,
    name: &'static str,
    source: QualitySource,
    resolution: i32,
    modifier: Modifier,
) -> Quality {
    Quality { id, name, source, resolution, modifier }
}

const fn a(id: i32, name: &'static str) -> Quality {
    Quality { id, name, source: QualitySource::Unknown, resolution: 0, modifier: Modifier::None }
}

use Modifier as M;
use QualitySource as S;

/// Radarr's qualities, in the order of its `Quality.All`.
pub mod movie {
    use super::*;
    pub const UNKNOWN: Quality = q(0, "Unknown", S::Unknown, 0, M::None);
    pub const WORKPRINT: Quality = q(24, "WORKPRINT", S::Workprint, 0, M::None);
    pub const CAM: Quality = q(25, "CAM", S::Cam, 0, M::None);
    pub const TELESYNC: Quality = q(26, "TELESYNC", S::Telesync, 0, M::None);
    pub const TELECINE: Quality = q(27, "TELECINE", S::Telecine, 0, M::None);
    pub const DVDSCR: Quality = q(28, "DVDSCR", S::Dvd, 480, M::Screener);
    pub const REGIONAL: Quality = q(29, "REGIONAL", S::Dvd, 480, M::Regional);
    pub const SDTV: Quality = q(1, "SDTV", S::Television, 480, M::None);
    pub const DVD: Quality = q(2, "DVD", S::Dvd, 0, M::None);
    pub const DVDR: Quality = q(23, "DVD-R", S::Dvd, 480, M::Remux);
    pub const HDTV720P: Quality = q(4, "HDTV-720p", S::Television, 720, M::None);
    pub const HDTV1080P: Quality = q(9, "HDTV-1080p", S::Television, 1080, M::None);
    pub const HDTV2160P: Quality = q(16, "HDTV-2160p", S::Television, 2160, M::None);
    pub const WEBDL480P: Quality = q(8, "WEBDL-480p", S::Web, 480, M::None);
    pub const WEBDL720P: Quality = q(5, "WEBDL-720p", S::Web, 720, M::None);
    pub const WEBDL1080P: Quality = q(3, "WEBDL-1080p", S::Web, 1080, M::None);
    pub const WEBDL2160P: Quality = q(18, "WEBDL-2160p", S::Web, 2160, M::None);
    pub const WEBRIP480P: Quality = q(12, "WEBRip-480p", S::WebRip, 480, M::None);
    pub const WEBRIP720P: Quality = q(14, "WEBRip-720p", S::WebRip, 720, M::None);
    pub const WEBRIP1080P: Quality = q(15, "WEBRip-1080p", S::WebRip, 1080, M::None);
    pub const WEBRIP2160P: Quality = q(17, "WEBRip-2160p", S::WebRip, 2160, M::None);
    pub const BLURAY480P: Quality = q(20, "Bluray-480p", S::Bluray, 480, M::None);
    pub const BLURAY576P: Quality = q(21, "Bluray-576p", S::Bluray, 576, M::None);
    pub const BLURAY720P: Quality = q(6, "Bluray-720p", S::Bluray, 720, M::None);
    pub const BLURAY1080P: Quality = q(7, "Bluray-1080p", S::Bluray, 1080, M::None);
    pub const BLURAY2160P: Quality = q(19, "Bluray-2160p", S::Bluray, 2160, M::None);
    pub const REMUX1080P: Quality = q(30, "Remux-1080p", S::Bluray, 1080, M::Remux);
    pub const REMUX2160P: Quality = q(31, "Remux-2160p", S::Bluray, 2160, M::Remux);
    pub const BRDISK: Quality = q(22, "BR-DISK", S::Bluray, 1080, M::BrDisk);
    pub const RAWHD: Quality = q(10, "Raw-HD", S::Television, 1080, M::RawHd);

    pub const ALL: [Quality; 30] = [
        UNKNOWN,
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
        WEBDL720P,
        WEBDL1080P,
        WEBDL2160P,
        WEBRIP480P,
        WEBRIP720P,
        WEBRIP1080P,
        WEBRIP2160P,
        BLURAY480P,
        BLURAY576P,
        BLURAY720P,
        BLURAY1080P,
        BLURAY2160P,
        REMUX1080P,
        REMUX2160P,
        BRDISK,
        RAWHD,
    ];
}

/// Sonarr's qualities, in the order of its `Quality.All`.
pub mod episode {
    use super::*;
    pub const UNKNOWN: Quality = q(0, "Unknown", S::Unknown, 0, M::None);
    pub const SDTV: Quality = q(1, "SDTV", S::Television, 480, M::None);
    pub const DVD: Quality = q(2, "DVD", S::Dvd, 480, M::None);
    pub const WEBDL1080P: Quality = q(3, "WEBDL-1080p", S::Web, 1080, M::None);
    pub const HDTV720P: Quality = q(4, "HDTV-720p", S::Television, 720, M::None);
    pub const WEBDL720P: Quality = q(5, "WEBDL-720p", S::Web, 720, M::None);
    pub const BLURAY720P: Quality = q(6, "Bluray-720p", S::Bluray, 720, M::None);
    pub const BLURAY1080P: Quality = q(7, "Bluray-1080p", S::Bluray, 1080, M::None);
    pub const WEBDL480P: Quality = q(8, "WEBDL-480p", S::Web, 480, M::None);
    pub const HDTV1080P: Quality = q(9, "HDTV-1080p", S::Television, 1080, M::None);
    pub const RAWHD: Quality = q(10, "Raw-HD", S::TelevisionRaw, 1080, M::None);
    pub const WEBRIP480P: Quality = q(12, "WEBRip-480p", S::WebRip, 480, M::None);
    pub const BLURAY480P: Quality = q(13, "Bluray-480p", S::Bluray, 480, M::None);
    pub const WEBRIP720P: Quality = q(14, "WEBRip-720p", S::WebRip, 720, M::None);
    pub const WEBRIP1080P: Quality = q(15, "WEBRip-1080p", S::WebRip, 1080, M::None);
    pub const HDTV2160P: Quality = q(16, "HDTV-2160p", S::Television, 2160, M::None);
    pub const WEBRIP2160P: Quality = q(17, "WEBRip-2160p", S::WebRip, 2160, M::None);
    pub const WEBDL2160P: Quality = q(18, "WEBDL-2160p", S::Web, 2160, M::None);
    pub const BLURAY2160P: Quality = q(19, "Bluray-2160p", S::Bluray, 2160, M::None);
    pub const BLURAY1080P_REMUX: Quality = q(20, "Bluray-1080p Remux", S::BlurayRaw, 1080, M::None);
    pub const BLURAY2160P_REMUX: Quality = q(21, "Bluray-2160p Remux", S::BlurayRaw, 2160, M::None);
    pub const BLURAY576P: Quality = q(22, "Bluray-576p", S::Bluray, 576, M::None);

    pub const ALL: [Quality; 22] = [
        UNKNOWN,
        SDTV,
        DVD,
        WEBRIP480P,
        WEBDL480P,
        BLURAY480P,
        BLURAY576P,
        HDTV720P,
        WEBRIP720P,
        WEBDL720P,
        BLURAY720P,
        BLURAY1080P,
        HDTV1080P,
        WEBRIP1080P,
        WEBDL1080P,
        RAWHD,
        HDTV2160P,
        WEBRIP2160P,
        WEBDL2160P,
        BLURAY2160P,
        BLURAY1080P_REMUX,
        BLURAY2160P_REMUX,
    ];
}

/// Lidarr's qualities, in the order of its `Quality.All`.
pub mod music {
    use super::*;
    pub const UNKNOWN: Quality = a(0, "Unknown");
    pub const MP3_192: Quality = a(1, "MP3-192");
    pub const MP3_VBR: Quality = a(2, "MP3-VBR-V0");
    pub const MP3_256: Quality = a(3, "MP3-256");
    pub const MP3_320: Quality = a(4, "MP3-320");
    pub const MP3_160: Quality = a(5, "MP3-160");
    pub const FLAC: Quality = a(6, "FLAC");
    pub const ALAC: Quality = a(7, "ALAC");
    pub const MP3_VBR_V2: Quality = a(8, "MP3-VBR-V2");
    pub const AAC_192: Quality = a(9, "AAC-192");
    pub const AAC_256: Quality = a(10, "AAC-256");
    pub const AAC_320: Quality = a(11, "AAC-320");
    pub const AAC_VBR: Quality = a(12, "AAC-VBR");
    pub const WAV: Quality = a(13, "WAV");
    pub const VORBIS_Q10: Quality = a(14, "OGG Vorbis Q10");
    pub const VORBIS_Q9: Quality = a(15, "OGG Vorbis Q9");
    pub const VORBIS_Q8: Quality = a(16, "OGG Vorbis Q8");
    pub const VORBIS_Q7: Quality = a(17, "OGG Vorbis Q7");
    pub const VORBIS_Q6: Quality = a(18, "OGG Vorbis Q6");
    pub const VORBIS_Q5: Quality = a(19, "OGG Vorbis Q5");
    pub const WMA: Quality = a(20, "WMA");
    pub const FLAC_24: Quality = a(21, "FLAC 24bit");
    pub const MP3_128: Quality = a(22, "MP3-128");
    pub const MP3_096: Quality = a(23, "MP3-96");
    pub const MP3_080: Quality = a(24, "MP3-80");
    pub const MP3_064: Quality = a(25, "MP3-64");
    pub const MP3_056: Quality = a(26, "MP3-56");
    pub const MP3_048: Quality = a(27, "MP3-48");
    pub const MP3_040: Quality = a(28, "MP3-40");
    pub const MP3_032: Quality = a(29, "MP3-32");
    pub const MP3_024: Quality = a(30, "MP3-24");
    pub const MP3_016: Quality = a(31, "MP3-16");
    pub const MP3_008: Quality = a(32, "MP3-8");
    pub const MP3_112: Quality = a(33, "MP3-112");
    pub const MP3_224: Quality = a(34, "MP3-224");
    pub const APE: Quality = a(35, "APE");
    pub const WAVPACK: Quality = a(36, "WavPack");
    pub const ALAC_24: Quality = a(37, "ALAC 24bit");

    pub const ALL: [Quality; 38] = [
        UNKNOWN, MP3_008, MP3_016, MP3_024, MP3_032, MP3_040, MP3_048, MP3_056, MP3_064, MP3_080, MP3_096,
        MP3_112, MP3_128, MP3_160, MP3_192, MP3_224, MP3_VBR, MP3_256, MP3_320, MP3_VBR_V2, AAC_192, AAC_256,
        AAC_320, AAC_VBR, WMA, VORBIS_Q10, VORBIS_Q9, VORBIS_Q8, VORBIS_Q7, VORBIS_Q6, VORBIS_Q5, FLAC, ALAC,
        APE, WAVPACK, FLAC_24, ALAC_24, WAV,
    ];
}

/// The qualities of a kind of release, in upstream order.
pub fn catalog(kind: ReleaseKind) -> &'static [Quality] {
    match kind {
        ReleaseKind::Movie => &movie::ALL,
        ReleaseKind::Episode => &episode::ALL,
        ReleaseKind::Music => &music::ALL,
    }
}

/// The quality of the kind with this id.
pub fn find(kind: ReleaseKind, id: i32) -> Option<Quality> {
    catalog(kind).iter().copied().find(|q| q.id == id)
}

/// The unknown quality of the kind (id 0 in every catalog).
pub fn unknown(kind: ReleaseKind) -> Quality {
    catalog(kind)[0]
}

/// The quality of the kind with this source, resolution and modifier; where there is none,
/// the nearest one (upstream's `QualityFinder.FindBySourceAndResolution` of Radarr and
/// Sonarr). A source whose quality states no resolution (DVD, CAM, TELESYNC) keeps it.
/// Unknown for music.
pub fn find_by_source_and_resolution(
    kind: ReleaseKind,
    source: QualitySource,
    resolution: i32,
    modifier: Modifier,
) -> Quality {
    let all = catalog(kind);
    let order = |s: QualitySource| s.upstream_id(kind);
    match kind {
        ReleaseKind::Movie => {
            if let Some(found) = all
                .iter()
                .find(|q| q.source == source && q.resolution == resolution && q.modifier == modifier)
            {
                return *found;
            }
            let unknown_resolution: Vec<&Quality> = all
                .iter()
                .filter(|q| q.source == source && q.resolution == 0 && q.modifier == modifier && q.id != 0)
                .collect();
            if unknown_resolution.len() == 1 {
                return *unknown_resolution[0];
            }
            if let Some(found) = unknown_resolution.iter().find(|q| order(q.source) >= order(source)) {
                return **found;
            }
            let mut same: Vec<&Quality> =
                all.iter().filter(|q| q.modifier == modifier && q.resolution == resolution).collect();
            same.sort_by_key(|q| order(q.source));
            same.iter().find(|q| order(q.source) >= order(source)).map_or(movie::UNKNOWN, |q| **q)
        }
        ReleaseKind::Episode => {
            if let Some(found) = all.iter().find(|q| q.source == source && q.resolution == resolution) {
                return *found;
            }
            // Standard definition of television, web or DVD sources is not rolled up to
            // Blu-ray 576p.
            if resolution < 720 {
                match source {
                    QualitySource::Television => return episode::SDTV,
                    QualitySource::Web => return episode::WEBDL480P,
                    QualitySource::WebRip => return episode::WEBRIP480P,
                    QualitySource::Dvd => return episode::DVD,
                    _ => {}
                }
            }
            let mut same: Vec<&Quality> = all.iter().filter(|q| q.resolution == resolution).collect();
            same.sort_by_key(|q| order(q.source));
            same.iter().find(|q| order(q.source) >= order(source)).map_or(episode::UNKNOWN, |q| **q)
        }
        ReleaseKind::Music => unknown(kind),
    }
}

/// How a part of a quality was found.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum DetectionSource {
    #[default]
    Unknown,
    Name,
    Extension,
    MediaInfo,
}

/// Which copy of a release this is: version 2 is a proper or repack, `real` counts REAL tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Revision {
    pub version: i32,
    pub real: i32,
    pub is_repack: bool,
}

impl Default for Revision {
    fn default() -> Self {
        Self { version: 1, real: 0, is_repack: false }
    }
}

impl Revision {
    /// Upstream's comparison: REAL first, then the version. Repack does not count.
    pub fn compare(&self, other: &Revision) -> std::cmp::Ordering {
        self.real.cmp(&other.real).then(self.version.cmp(&other.version))
    }

    /// Equal as upstream compares them: version and real.
    pub fn same(&self, other: &Revision) -> bool {
        self.version == other.version && self.real == other.real
    }
}

/// The quality of a release or a file: its quality and revision, and how each part of it
/// was found.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct QualityModel {
    pub quality: Quality,
    pub revision: Revision,
    pub source_detection: DetectionSource,
    pub resolution_detection: DetectionSource,
    pub modifier_detection: DetectionSource,
    pub revision_detection: DetectionSource,
}

impl QualityModel {
    pub fn new(quality: Quality) -> Self {
        Self {
            quality,
            revision: Revision::default(),
            source_detection: DetectionSource::Unknown,
            resolution_detection: DetectionSource::Unknown,
            modifier_detection: DetectionSource::Unknown,
            revision_detection: DetectionSource::Unknown,
        }
    }

    pub fn with_revision(quality: Quality, revision: Revision) -> Self {
        Self { revision, ..Self::new(quality) }
    }

    pub fn unknown(kind: ReleaseKind) -> Self {
        Self::new(unknown(kind))
    }

    /// The stored form: the quality's id and the revision.
    pub fn stored(&self) -> StoredQuality {
        StoredQuality { quality: self.quality.id, revision: self.revision }
    }

    /// Upstream's `QualityModel.Equals`: the same quality and the same revision.
    pub fn same(&self, other: &QualityModel) -> bool {
        self.quality.id == other.quality.id && self.revision.same(&other.revision)
    }
}

impl std::fmt::Display for QualityModel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} v{}", self.quality.name, self.revision.version)?;
        if self.revision.real > 0 {
            write!(f, " Real:{}", self.revision.real)?;
        }
        Ok(())
    }
}

/// A quality as it is stored and accepted: the id within the kind's catalog and the revision.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct StoredQuality {
    pub quality: i32,
    #[serde(default)]
    pub revision: Revision,
}

impl StoredQuality {
    pub fn resolve(&self, kind: ReleaseKind) -> QualityModel {
        QualityModel::with_revision(find(kind, self.quality).unwrap_or_else(|| unknown(kind)), self.revision)
    }
}

/// How propers and repacks are treated (upstream's `ProperDownloadTypes`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ProperDownloadType {
    #[default]
    PreferAndUpgrade,
    DoNotUpgrade,
    DoNotPrefer,
}

/// What upstream ships as the definition of a quality: its weight, the group it is offered
/// in, and its sizes in megabytes per minute of runtime.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DefaultDefinition {
    pub quality: Quality,
    pub weight: i32,
    /// The weight by which default profiles group qualities: Lidarr's group weight, the
    /// weight itself for video.
    pub group_weight: i32,
    pub group_name: Option<&'static str>,
    pub min_size: f64,
    pub max_size: Option<f64>,
    pub preferred_size: Option<f64>,
}

const fn d(
    quality: Quality,
    weight: i32,
    min: f64,
    max: Option<f64>,
    preferred: Option<f64>,
    group: Option<&'static str>,
) -> DefaultDefinition {
    DefaultDefinition {
        quality,
        weight,
        group_weight: weight,
        group_name: group,
        min_size: min,
        max_size: max,
        preferred_size: preferred,
    }
}

const fn dm(
    quality: Quality,
    weight: i32,
    max: Option<f64>,
    preferred: f64,
    group: Option<&'static str>,
    group_weight: i32,
) -> DefaultDefinition {
    DefaultDefinition {
        quality,
        weight,
        group_weight,
        group_name: group,
        min_size: 0.0,
        max_size: max,
        preferred_size: Some(preferred),
    }
}

/// Upstream's `DefaultQualityDefinitions` of the kind, in upstream order.
pub fn default_definitions(kind: ReleaseKind) -> Vec<DefaultDefinition> {
    match kind {
        ReleaseKind::Movie => {
            use movie::*;
            let x = Some(100.0);
            let p = Some(95.0);
            vec![
                d(UNKNOWN, 1, 0.0, x, p, None),
                d(WORKPRINT, 2, 0.0, x, p, None),
                d(CAM, 3, 0.0, x, p, None),
                d(TELESYNC, 4, 0.0, x, p, None),
                d(TELECINE, 5, 0.0, x, p, None),
                d(REGIONAL, 6, 0.0, x, p, None),
                d(DVDSCR, 7, 0.0, x, p, None),
                d(SDTV, 8, 0.0, x, p, None),
                d(DVD, 9, 0.0, x, p, None),
                d(DVDR, 10, 0.0, x, p, None),
                d(WEBDL480P, 11, 0.0, x, p, Some("WEB 480p")),
                d(WEBRIP480P, 11, 0.0, x, p, Some("WEB 480p")),
                d(BLURAY480P, 12, 0.0, x, p, None),
                d(BLURAY576P, 13, 0.0, x, p, None),
                d(HDTV720P, 14, 0.0, x, p, None),
                d(WEBDL720P, 15, 0.0, x, p, Some("WEB 720p")),
                d(WEBRIP720P, 15, 0.0, x, p, Some("WEB 720p")),
                d(BLURAY720P, 16, 0.0, x, p, None),
                d(HDTV1080P, 17, 0.0, x, p, None),
                d(WEBDL1080P, 18, 0.0, x, p, Some("WEB 1080p")),
                d(WEBRIP1080P, 18, 0.0, x, p, Some("WEB 1080p")),
                d(BLURAY1080P, 19, 0.0, None, None, None),
                d(REMUX1080P, 20, 0.0, None, None, None),
                d(HDTV2160P, 21, 0.0, None, None, None),
                d(WEBDL2160P, 22, 0.0, None, None, Some("WEB 2160p")),
                d(WEBRIP2160P, 22, 0.0, None, None, Some("WEB 2160p")),
                d(BLURAY2160P, 23, 0.0, None, None, None),
                d(REMUX2160P, 24, 0.0, None, None, None),
                d(BRDISK, 25, 0.0, None, None, None),
                d(RAWHD, 26, 0.0, None, None, None),
            ]
        }
        ReleaseKind::Episode => {
            use episode::*;
            let p = Some(95.0);
            vec![
                d(UNKNOWN, 1, 1.0, Some(199.9), p, None),
                d(SDTV, 2, 2.0, Some(100.0), p, None),
                d(WEBRIP480P, 3, 2.0, Some(100.0), p, Some("WEB 480p")),
                d(WEBDL480P, 3, 2.0, Some(100.0), p, Some("WEB 480p")),
                d(DVD, 4, 2.0, Some(100.0), p, None),
                d(BLURAY480P, 5, 2.0, Some(100.0), p, None),
                d(BLURAY576P, 6, 2.0, Some(100.0), p, None),
                d(HDTV720P, 7, 3.0, Some(125.0), p, None),
                d(HDTV1080P, 8, 4.0, Some(125.0), p, None),
                d(RAWHD, 9, 4.0, None, p, None),
                d(WEBRIP720P, 10, 3.0, Some(130.0), p, Some("WEB 720p")),
                d(WEBDL720P, 10, 3.0, Some(130.0), p, Some("WEB 720p")),
                d(BLURAY720P, 11, 4.0, Some(130.0), p, None),
                d(WEBRIP1080P, 12, 4.0, Some(130.0), p, Some("WEB 1080p")),
                d(WEBDL1080P, 12, 4.0, Some(130.0), p, Some("WEB 1080p")),
                d(BLURAY1080P, 13, 4.0, Some(155.0), p, None),
                d(BLURAY1080P_REMUX, 14, 35.0, None, p, None),
                d(HDTV2160P, 15, 35.0, Some(199.9), p, None),
                d(WEBRIP2160P, 16, 35.0, None, p, Some("WEB 2160p")),
                d(WEBDL2160P, 16, 35.0, None, p, Some("WEB 2160p")),
                d(BLURAY2160P, 17, 35.0, None, p, None),
                d(BLURAY2160P_REMUX, 18, 35.0, None, p, None),
            ]
        }
        ReleaseKind::Music => {
            use music::*;
            let trash = Some("Trash Quality Lossy");
            let poor = Some("Poor Quality Lossy");
            let low = Some("Low Quality Lossy");
            let mid = Some("Mid Quality Lossy");
            let high = Some("High Quality Lossy");
            let lossless = Some("Lossless");
            vec![
                dm(UNKNOWN, 1, Some(350.0), 195.0, None, 1),
                dm(MP3_008, 2, Some(10.0), 5.0, trash, 2),
                dm(MP3_016, 3, Some(20.0), 15.0, trash, 2),
                dm(MP3_024, 4, Some(30.0), 25.0, trash, 2),
                dm(MP3_032, 5, Some(40.0), 35.0, trash, 2),
                dm(MP3_040, 6, Some(45.0), 40.0, trash, 2),
                dm(MP3_048, 7, Some(55.0), 50.0, trash, 2),
                dm(MP3_056, 8, Some(65.0), 60.0, trash, 2),
                dm(MP3_064, 9, Some(75.0), 70.0, trash, 2),
                dm(MP3_080, 10, Some(95.0), 90.0, trash, 2),
                dm(MP3_096, 11, Some(110.0), 95.0, poor, 3),
                dm(MP3_112, 12, Some(125.0), 95.0, poor, 3),
                dm(MP3_128, 13, Some(140.0), 95.0, poor, 3),
                dm(VORBIS_Q5, 14, Some(175.0), 95.0, poor, 3),
                dm(MP3_160, 14, Some(175.0), 95.0, poor, 3),
                dm(MP3_192, 15, Some(210.0), 95.0, low, 4),
                dm(VORBIS_Q6, 15, Some(210.0), 95.0, low, 4),
                dm(AAC_192, 15, Some(210.0), 95.0, low, 4),
                dm(WMA, 15, Some(350.0), 195.0, low, 4),
                dm(MP3_224, 16, Some(245.0), 95.0, low, 4),
                dm(VORBIS_Q7, 17, Some(245.0), 95.0, mid, 5),
                dm(MP3_VBR_V2, 18, Some(280.0), 95.0, mid, 5),
                dm(MP3_256, 18, Some(280.0), 95.0, mid, 5),
                dm(VORBIS_Q8, 18, Some(280.0), 95.0, mid, 5),
                dm(AAC_256, 18, Some(280.0), 95.0, mid, 5),
                dm(MP3_VBR, 19, Some(350.0), 195.0, high, 6),
                dm(AAC_VBR, 19, Some(350.0), 195.0, high, 6),
                dm(MP3_320, 20, Some(350.0), 195.0, high, 6),
                dm(VORBIS_Q9, 20, Some(350.0), 195.0, high, 6),
                dm(AAC_320, 20, Some(350.0), 195.0, high, 6),
                dm(VORBIS_Q10, 21, Some(550.0), 295.0, high, 6),
                dm(FLAC, 22, None, 895.0, lossless, 7),
                dm(ALAC, 22, None, 895.0, lossless, 7),
                dm(APE, 22, None, 895.0, lossless, 7),
                dm(WAVPACK, 22, None, 895.0, lossless, 7),
                dm(FLAC_24, 23, None, 895.0, lossless, 7),
                dm(ALAC_24, 23, None, 895.0, lossless, 7),
                dm(WAV, 24, None, 895.0, None, 8),
            ]
        }
    }
}

/// The largest size a definition can be given (upstream's `QualityDefinitionLimits`):
/// Radarr 2000 and Sonarr 1000 megabytes per minute; Lidarr's sizes are kilobits per second
/// and limited to what its interface offers, 1500.
pub fn size_limit(kind: ReleaseKind) -> f64 {
    match kind {
        ReleaseKind::Movie => 2000.0,
        ReleaseKind::Episode => 1000.0,
        ReleaseKind::Music => 1500.0,
    }
}

/// The unit definition sizes of the kind are in.
pub fn size_unit(kind: ReleaseKind) -> &'static str {
    match kind {
        ReleaseKind::Music => "kbps",
        _ => "MB/min",
    }
}
