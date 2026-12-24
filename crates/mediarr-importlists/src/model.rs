//! What import lists are, in words the rest of the program shares.

use std::collections::BTreeMap;

use chrono::{DateTime, Utc};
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
                ("specificAlbum", "Only the albums the list names"),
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

/// The link a music list's item names its album by, when it knows the release group.
pub const ALBUM_LINK: &str = "musicbrainzAlbum";
/// The link a music list's item names its album by, when only the title is known.
pub const ALBUM_TITLE: &str = "albumTitle";

/// Whether a link says which title an item is, rather than which of the title's albums a
/// list named: albums of different artists share a name.
pub fn identifies(scheme: &str) -> bool {
    !matches!(scheme, ALBUM_LINK | ALBUM_TITLE)
}

/// A MusicBrainz id, written the one way MusicBrainz writes them.
pub fn mbid_of(text: &str) -> Option<String> {
    let id = text.trim().to_ascii_lowercase();
    let shaped = id.len() == 36
        && id
            .char_indices()
            .all(|(i, c)| if [8, 13, 18, 23].contains(&i) { c == '-' } else { c.is_ascii_hexdigit() });
    shaped.then_some(id)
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
    LastFm,
    Spotify,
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
    /// Other names the title goes by, for finding it at the providers.
    pub names: Vec<String>,
    /// Whether each part of the title is monitored, by its number (a series' seasons), when
    /// the list says: the title is added with these monitored and the others not.
    pub parts: Vec<(i32, bool)>,
    /// When the metadata providers were last asked for the title and did not know it.
    pub asked_at: Option<DateTime<Utc>>,
    /// The providers that could not be asked then, because they had no key.
    pub asked_without: Vec<String>,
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

    /// The links that say which title this is.
    pub fn identifiers(&self) -> BTreeMap<String, String> {
        self.links().into_iter().filter(|(scheme, _)| identifies(scheme)).collect()
    }

    /// The item as the store keeps it: from its ids by provider.
    pub fn from_links(
        links: &std::collections::HashMap<String, String>,
        title: String,
        year: Option<i32>,
    ) -> Self {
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
            ..Self::default()
        }
    }

    /// An artist of a music list: its name, and its MusicBrainz id when the list knows it.
    pub fn artist(name: &str, mbid: Option<&str>) -> Self {
        let mut item = Self { title: name.trim().to_string(), ..Self::default() };
        if let Some(id) = mbid.and_then(mbid_of) {
            item.others.insert("musicbrainz".into(), id);
        }
        item
    }

    /// The album of an artist a music list names: its MusicBrainz release group id when the
    /// list knows it, else its title. The artist is added with the albums lists name monitored.
    pub fn with_album(mut self, title: &str, group: Option<&str>) -> Self {
        match group.and_then(mbid_of) {
            Some(id) => {
                self.others.insert(ALBUM_LINK.into(), id);
            }
            None if !title.trim().is_empty() => {
                self.others.insert(ALBUM_TITLE.into(), title.trim().to_string());
            }
            None => {}
        }
        self
    }

    /// The item with the other names it goes by.
    pub fn with_names(mut self, names: impl IntoIterator<Item = String>) -> Self {
        for name in names {
            if !name.is_empty() && name != self.title && !self.names.contains(&name) {
                self.names.push(name);
            }
        }
        self
    }

    /// The item with a text id at another provider (a Spotify id).
    pub fn with_text(mut self, scheme: &str, id: &str) -> Self {
        if !id.trim().is_empty() {
            self.others.insert(scheme.to_string(), id.trim().to_string());
        }
        self
    }

    /// Whether the list said anything that tells the title apart.
    pub fn is_valid(&self) -> bool {
        self.tmdb_id.is_some()
            || self.imdb_id.is_some()
            || !self.others.is_empty()
            || !self.title.trim().is_empty()
    }
}
