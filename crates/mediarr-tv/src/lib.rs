//! Television. A series consists of seasons, and a season of episodes; specials are season 0.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

use mediarr_core::media::{ItemKind, MediaModule, MediaTypeDescriptor};

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "series";

#[derive(Debug, Default, Clone, Copy)]
pub struct Tv;

impl MediaModule for Tv {
    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "tv".into(),
            label: "TV".into(),
            plural: "TV".into(),
            title_label: "Series".into(),
            title_plural: "Series".into(),
            icon: "tv".into(),
            item_kinds: vec![
                ItemKind::new("season", "Season", "Seasons", true),
                ItemKind::new("episode", "Episode", "Episodes", true),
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
        let descriptor = Tv.descriptor();
        descriptor.validate().unwrap();
        assert_eq!(descriptor.id, MEDIA_TYPE);
    }
}
