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
    Music,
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
            ListKind::Music => &[
                ("all", "All albums"),
                ("future", "Future albums"),
                ("missing", "Missing albums"),
                ("existing", "Existing albums"),
                ("first", "Only the first album"),
                ("latest", "Only the latest album"),
                ("none", "None"),
            ],
        }
    }

    pub fn default_monitor(self) -> &'static str {
        self.monitor_options()[0].0
    }

    /// The provider whose ids the titles of this kind are added by: TMDb for movies,
    /// TheTVDB for series, MusicBrainz for artists.
    pub fn primary(self) -> &'static str {
        match self {
            ListKind::Movie => "tmdb",
            ListKind::Series => "tvdb",
            ListKind::Music => "musicbrainz",
        }
    }

    /// What the services call the titles in their addresses: `movies`, `shows`.
    pub fn segment(self) -> &'static str {
        match self {
            ListKind::Movie => "movies",
            ListKind::Series => "shows",
            ListKind::Music => "artists",
        }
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
    /// Ids at other providers, by provider: `tvdb`, `tvmaze`, `mal`, `anilist`.
    pub others: BTreeMap<String, String>,
    /// Whether each part of the title is monitored, by its number (a series' seasons), when
    /// the list says: the title is added with these monitored and the others not.
    pub parts: Vec<(i32, bool)>,
}

impl ListItem {
    pub fn tmdb(id: i64, title: &str, year: Option<i32>) -> Option<Self> {
        (id > 0).then(|| Self { tmdb_id: Some(id), title: title.to_string(), year, ..Self::default() })
    }

    /// The item with an id at another provider, when there is one.
    pub fn with(mut self, scheme: &str, id: Option<i64>) -> Self {
        if let Some(id) = id.filter(|id| *id > 0) {
            self.others.insert(scheme.to_string(), id.to_string());
        }
        self
    }

    /// The id at a provider, whichever field holds it.
    pub fn id_at(&self, scheme: &str) -> Option<String> {
        match scheme {
            "tmdb" => self.tmdb_id.map(|i| i.to_string()),
            "imdb" => self.imdb_id.clone(),
            other => self.others.get(other).cloned(),
        }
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
        for (scheme, id) in &self.others {
            links.insert(scheme.clone(), id.clone());
        }
        links
    }

    /// The item as the store keeps it: from its ids by provider.
    pub fn from_links(links: &std::collections::HashMap<String, String>, title: String, year: Option<i32>) -> Self {
        let mut others = BTreeMap::new();
        for (scheme, id) in links {
            if scheme != "tmdb" && scheme != "imdb" {
                others.insert(scheme.clone(), id.clone());
            }
        }
        Self {
            tmdb_id: links.get("tmdb").and_then(|v| v.parse().ok()),
            imdb_id: links.get("imdb").cloned(),
            title,
            year,
            others,
            parts: Vec::new(),
        }
    }

    /// Whether the list said anything that tells the title apart.
    pub fn is_valid(&self) -> bool {
        self.tmdb_id.is_some()
            || self.imdb_id.is_some()
            || !self.others.is_empty()
            || !self.title.trim().is_empty()
    }
}
