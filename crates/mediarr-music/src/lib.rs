//! Music. An artist has albums, and an album has tracks.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

use mediarr_core::media::{ItemKind, MediaModule, MediaTypeDescriptor};

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "artist";

#[derive(Debug, Default, Clone, Copy)]
pub struct Music;

impl MediaModule for Music {
    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "music".into(),
            label: "Music".into(),
            plural: "Music".into(),
            title_label: "Artist".into(),
            title_plural: "Artists".into(),
            icon: "music".into(),
            item_kinds: vec![
                ItemKind::new("album", "Album", "Albums", false),
                ItemKind::new("track", "Track", "Tracks", true),
            ],
            default_version_name: "Standard".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_is_one_the_core_accepts() {
        let descriptor = Music.descriptor();
        descriptor.validate().unwrap();
        assert_eq!(descriptor.id, MEDIA_TYPE);
    }
}
