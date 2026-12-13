//! Movies. A movie is tracked as a whole: there is nothing below the title.
//!
//! The core knows this media type only through [`MediaModule`]; everything specific to it
//! lives in this crate.

use mediarr_core::media::{MediaModule, MediaTypeDescriptor};

/// Identifier stored with every title of this media type.
pub const MEDIA_TYPE: &str = "movie";

#[derive(Debug, Default, Clone, Copy)]
pub struct Movies;

impl MediaModule for Movies {
    fn descriptor(&self) -> MediaTypeDescriptor {
        MediaTypeDescriptor {
            id: MEDIA_TYPE.into(),
            area: "movies".into(),
            label: "Movie".into(),
            plural: "Movies".into(),
            title_label: "Movie".into(),
            title_plural: "Movies".into(),
            icon: "film".into(),
            item_kinds: Vec::new(),
            default_version_name: "Standard".into(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_descriptor_is_one_the_core_accepts() {
        let descriptor = Movies.descriptor();
        descriptor.validate().unwrap();
        assert_eq!(descriptor.id, MEDIA_TYPE);
    }
}
