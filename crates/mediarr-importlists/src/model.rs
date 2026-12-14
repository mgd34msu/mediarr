//! What import lists are, in words the rest of the program shares.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

/// What a list is made of, which decides the media types it can add to. Each media type that
/// takes lists declares one ([`ImportListUse`]); a list kind says which kinds it serves.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ImportListMediaKind)]
pub enum ListKind {
    Movie,
    Series,
}

impl ListKind {
    /// What can be monitored of a title that a list adds, with the words the interface shows.
    /// The first is the default.
    pub fn monitor_options(self) -> &'static [(&'static str, &'static str)] {
        match self {
            ListKind::Movie => &[
                ("movieOnly", "Movie only"),
                ("movieAndCollection", "Movie and collection"),
                ("none", "None"),
            ],
            ListKind::Series => &[
                ("all", "All episodes"),
                ("future", "Future episodes"),
                ("missing", "Missing episodes"),
                ("existing", "Existing episodes"),
                ("firstSeason", "First season"),
                ("lastSeason", "Last season"),
                ("pilot", "Pilot episode"),
                ("none", "None"),
            ],
        }
    }

    pub fn default_monitor(self) -> &'static str {
        self.monitor_options()[0].0
    }
}

/// A media type's declaration that it takes import lists, of this kind. Put into its
/// declarations by the media type's module; the lists offered for it are those that serve
/// the kind.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ImportListUse {
    pub kind: ListKind,
}

/// How the interface groups kinds of list (upstream `ImportListType`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum ListType {
    /// Another program of the same family.
    Program,
    Tmdb,
    Trakt,
    Plex,
    Simkl,
    Other,
    Advanced,
}

/// One title a list returned, as far as the list says who it is.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ListItem {
    pub tmdb_id: Option<i64>,
    pub imdb_id: Option<String>,
    pub title: String,
    pub year: Option<i32>,
}

impl ListItem {
    pub fn tmdb(id: i64, title: &str, year: Option<i32>) -> Option<Self> {
        (id > 0).then(|| Self { tmdb_id: Some(id), imdb_id: None, title: title.to_string(), year })
    }

    /// The identifiers this item has, by provider.
    pub fn links(&self) -> BTreeMap<String, String> {
        let mut links = BTreeMap::new();
        if let Some(id) = self.tmdb_id {
            links.insert("tmdb".to_string(), id.to_string());
        }
        if let Some(id) = &self.imdb_id {
            links.insert("imdb".to_string(), id.clone());
        }
        links
    }

    /// Whether the list said anything that tells the title apart.
    pub fn is_valid(&self) -> bool {
        self.tmdb_id.is_some() || self.imdb_id.is_some() || !self.title.trim().is_empty()
    }
}
