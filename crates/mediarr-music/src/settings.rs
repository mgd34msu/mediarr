//! The settings only music has (upstream Lidarr's media management `WriteAudioTags`,
//! `ScrubAudioTags`, `EmbedCoverArt` and `AllowFingerprinting`).

use mediarr_core::settings::Section;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

/// When the library writes its metadata into the tags of audio files (upstream's
/// `WriteAudioTagsType`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum WriteAudioTags {
    /// Never.
    #[default]
    No,
    /// Files being imported.
    NewFiles,
    /// Files being imported and files renamed or retagged.
    AllFiles,
    /// Every file, again whenever the metadata changes.
    Sync,
}

/// When files are fingerprinted to identify them (upstream's `AllowFingerprinting`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum AllowFingerprinting {
    Never,
    /// Only files being imported.
    #[default]
    NewFiles,
    /// Files being imported and files already in the library.
    AllFiles,
}

/// How music files are handled.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default)]
pub struct MusicSettings {
    pub write_audio_tags: WriteAudioTags,
    /// Take out tags the library does not write when writing tags.
    pub scrub_audio_tags: bool,
    /// Put the album's cover into the files when their tags are written.
    pub embed_cover_art: bool,
    pub allow_fingerprinting: AllowFingerprinting,
    /// The `fpcalc` program of Chromaprint; looked for on the path when empty.
    pub fpcalc_path: String,
}

impl Default for MusicSettings {
    fn default() -> Self {
        Self {
            write_audio_tags: WriteAudioTags::default(),
            scrub_audio_tags: false,
            embed_cover_art: true,
            allow_fingerprinting: AllowFingerprinting::default(),
            fpcalc_path: String::new(),
        }
    }
}

impl Section for MusicSettings {
    const KEY: &'static str = "music";
}

impl MusicSettings {
    /// Whether files being imported (`new`) or already in the library get their tags written.
    pub fn writes_tags(&self, new: bool) -> bool {
        match self.write_audio_tags {
            WriteAudioTags::No => false,
            WriteAudioTags::NewFiles => new,
            WriteAudioTags::AllFiles | WriteAudioTags::Sync => true,
        }
    }

    /// Whether files being imported (`new`) or already in the library may be fingerprinted.
    pub fn fingerprints(&self, new: bool) -> bool {
        match self.allow_fingerprinting {
            AllowFingerprinting::Never => false,
            AllowFingerprinting::NewFiles => new,
            AllowFingerprinting::AllFiles => true,
        }
    }
}
