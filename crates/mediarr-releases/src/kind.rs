//! The kinds of release the pipeline understands, and how a media type says which it uses.
//!
//! The pipeline never names a media type. A media type puts a [`ReleasesUse`] into its
//! declarations; the kind in it decides which quality catalog, which title parser, which
//! decision rules and which naming tokens apply to its titles.

use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// What a release holds: a film, episodes of a series, or music.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = MediaReleaseKind)]
pub enum ReleaseKind {
    Movie,
    Episode,
    Music,
}

impl ReleaseKind {
    pub const ALL: [ReleaseKind; 3] = [ReleaseKind::Movie, ReleaseKind::Episode, ReleaseKind::Music];

    pub fn as_str(self) -> &'static str {
        match self {
            ReleaseKind::Movie => "movie",
            ReleaseKind::Episode => "episode",
            ReleaseKind::Music => "music",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|k| k.as_str() == s)
    }

    /// Whether releases of this kind are video, with a source and a resolution.
    pub fn is_video(self) -> bool {
        !matches!(self, ReleaseKind::Music)
    }
}

/// A media type's use of the release pipeline. A media type that does not declare one has
/// no profiles, custom formats or naming.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ReleasesUse {
    pub kind: ReleaseKind,
}

impl ReleasesUse {
    pub fn of(kind: ReleaseKind) -> Self {
        Self { kind }
    }
}
