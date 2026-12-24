//! What indexers return and how they describe themselves.

use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::categories::Category;

/// Who can use an indexer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Privacy {
    Public,
    SemiPrivate,
    Private,
}

impl Privacy {
    pub fn as_str(self) -> &'static str {
        match self {
            Privacy::Public => "public",
            Privacy::SemiPrivate => "semiPrivate",
            Privacy::Private => "private",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "public" => Some(Privacy::Public),
            "semiPrivate" => Some(Privacy::SemiPrivate),
            "private" => Some(Privacy::Private),
            _ => None,
        }
    }
}

/// How a release is downloaded.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Protocol {
    Torrent,
    Usenet,
}

impl Protocol {
    pub fn as_str(self) -> &'static str {
        match self {
            Protocol::Torrent => "torrent",
            Protocol::Usenet => "usenet",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        match s {
            "torrent" => Some(Protocol::Torrent),
            "usenet" => Some(Protocol::Usenet),
            _ => None,
        }
    }
}

/// A mark an indexer puts on a release.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum IndexerFlag {
    Internal,
    Exclusive,
    #[serde(rename = "freeleech")]
    FreeLeech,
    #[serde(rename = "neutralleech")]
    NeutralLeech,
    #[serde(rename = "halfleech")]
    HalfLeech,
    Scene,
    #[serde(rename = "doubleupload")]
    DoubleUpload,
}

impl IndexerFlag {
    pub const ALL: [IndexerFlag; 7] = [
        IndexerFlag::Internal,
        IndexerFlag::Exclusive,
        IndexerFlag::FreeLeech,
        IndexerFlag::NeutralLeech,
        IndexerFlag::HalfLeech,
        IndexerFlag::Scene,
        IndexerFlag::DoubleUpload,
    ];

    pub fn name(self) -> &'static str {
        match self {
            IndexerFlag::Internal => "internal",
            IndexerFlag::Exclusive => "exclusive",
            IndexerFlag::FreeLeech => "freeleech",
            IndexerFlag::NeutralLeech => "neutralleech",
            IndexerFlag::HalfLeech => "halfleech",
            IndexerFlag::Scene => "scene",
            IndexerFlag::DoubleUpload => "doubleupload",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            IndexerFlag::Internal => "Uploader is an internal release group",
            IndexerFlag::Exclusive => "An exclusive release that must not be uploaded anywhere else",
            IndexerFlag::FreeLeech => "Download doesn't count toward ratio",
            IndexerFlag::NeutralLeech => "Download and upload doesn't count toward ratio",
            IndexerFlag::HalfLeech => "Release counts 50% to ratio",
            IndexerFlag::Scene => "Uploader follows scene rules",
            IndexerFlag::DoubleUpload => "Seeding counts double for release",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.name().eq_ignore_ascii_case(name))
    }
}

/// A release found on an indexer.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = IndexerRelease)]
pub struct Release {
    pub guid: Option<String>,
    pub title: Option<String>,
    pub description: Option<String>,
    pub size: Option<i64>,
    pub download_url: Option<String>,
    pub magnet_url: Option<String>,
    pub info_hash: Option<String>,
    pub info_url: Option<String>,
    pub comment_url: Option<String>,
    pub poster_url: Option<String>,
    pub publish_date: Option<DateTime<Utc>>,
    pub grabs: Option<i32>,
    pub files: Option<i32>,
    pub seeders: Option<i32>,
    pub peers: Option<i32>,
    pub minimum_ratio: Option<f64>,
    pub minimum_seed_time: Option<i64>,
    pub download_volume_factor: Option<f64>,
    pub upload_volume_factor: Option<f64>,
    pub imdb_id: i64,
    pub tmdb_id: i64,
    pub tvdb_id: i64,
    pub tv_rage_id: i64,
    pub tv_maze_id: i64,
    pub trakt_id: i64,
    pub douban_id: i64,
    pub year: i32,
    pub author: Option<String>,
    pub book_title: Option<String>,
    pub publisher: Option<String>,
    pub artist: Option<String>,
    pub album: Option<String>,
    pub label: Option<String>,
    pub track: Option<String>,
    pub genres: Vec<String>,
    pub languages: Vec<String>,
    pub subs: Vec<String>,
    pub categories: Vec<Category>,
    pub indexer_flags: Vec<IndexerFlag>,
    pub scene: Option<bool>,
    /// The container of the video, when the indexer names it: `MKV`, `VOB`, `ISO`, `M2TS`.
    pub container: Option<String>,
}

impl Release {
    pub fn add_flag(&mut self, flag: IndexerFlag) {
        if !self.indexer_flags.contains(&flag) {
            self.indexer_flags.push(flag);
        }
    }

    pub fn add_category(&mut self, category: Category) {
        if !self.categories.iter().any(|c| c.id == category.id) {
            self.categories.push(category);
        }
    }

    /// The category ids of the release.
    pub fn category_ids(&self) -> Vec<u32> {
        self.categories.iter().map(|c| c.id).collect()
    }

    /// Days since the release was published.
    pub fn age_days(&self, now: DateTime<Utc>) -> i64 {
        self.publish_date.map_or(0, |d| (now - d).num_days())
    }
}

/// The parameters an indexer takes for one kind of search.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum SearchParam {
    Q,
    Season,
    Ep,
    ImdbId,
    TvdbId,
    TmdbId,
    RId,
    TvMazeId,
    TraktId,
    DoubanId,
    Year,
    Genre,
    Album,
    Artist,
    Label,
    Track,
    Title,
    Author,
    Publisher,
    /// The IMDb title, which some Newznab indexers list among their movie search parameters.
    ImdbTitle,
    /// The IMDb year, likewise.
    ImdbYear,
}

impl SearchParam {
    /// The name Newznab and Cardigann give the parameter.
    pub fn name(self) -> &'static str {
        match self {
            SearchParam::Q => "q",
            SearchParam::Season => "season",
            SearchParam::Ep => "ep",
            SearchParam::ImdbId => "imdbid",
            SearchParam::TvdbId => "tvdbid",
            SearchParam::TmdbId => "tmdbid",
            SearchParam::RId => "rid",
            SearchParam::TvMazeId => "tvmazeid",
            SearchParam::TraktId => "traktid",
            SearchParam::DoubanId => "doubanid",
            SearchParam::Year => "year",
            SearchParam::Genre => "genre",
            SearchParam::Album => "album",
            SearchParam::Artist => "artist",
            SearchParam::Label => "label",
            SearchParam::Track => "track",
            SearchParam::Title => "title",
            SearchParam::Author => "author",
            SearchParam::Publisher => "publisher",
            SearchParam::ImdbTitle => "imdbtitle",
            SearchParam::ImdbYear => "imdbyear",
        }
    }

    pub fn by_name(name: &str) -> Option<Self> {
        const ALL: [SearchParam; 21] = [
            SearchParam::Q,
            SearchParam::Season,
            SearchParam::Ep,
            SearchParam::ImdbId,
            SearchParam::TvdbId,
            SearchParam::TmdbId,
            SearchParam::RId,
            SearchParam::TvMazeId,
            SearchParam::TraktId,
            SearchParam::DoubanId,
            SearchParam::Year,
            SearchParam::Genre,
            SearchParam::Album,
            SearchParam::Artist,
            SearchParam::Label,
            SearchParam::Track,
            SearchParam::Title,
            SearchParam::Author,
            SearchParam::Publisher,
            SearchParam::ImdbTitle,
            SearchParam::ImdbYear,
        ];
        let name = name.trim().to_ascii_lowercase();
        ALL.into_iter().find(|p| p.name() == name)
    }
}

/// What an indexer can search for and in which categories.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Capabilities {
    pub limits_max: Option<u32>,
    pub limits_default: Option<u32>,
    pub search: Vec<SearchParam>,
    pub tv_search: Vec<SearchParam>,
    pub movie_search: Vec<SearchParam>,
    pub music_search: Vec<SearchParam>,
    pub book_search: Vec<SearchParam>,
    pub supports_raw_search: bool,
    pub categories: Vec<Category>,
}

impl Capabilities {
    /// The parameters of a Cardigann `modes` block.
    pub fn from_modes(modes: &[(String, Vec<String>)]) -> Self {
        let mut caps = Capabilities::default();
        for (mode, params) in modes {
            let mut list: Vec<SearchParam> = Vec::new();
            for p in params {
                // Cardigann writes `imdbid`, `tvdbid` and so on; `rid` is TVRage.
                if let Some(param) = SearchParam::by_name(p)
                    && !list.contains(&param)
                {
                    list.push(param);
                }
            }
            match mode.as_str() {
                "search" => caps.search = list,
                "tv-search" => caps.tv_search = list,
                "movie-search" => caps.movie_search = list,
                "music-search" | "audio-search" => caps.music_search = list,
                "book-search" => caps.book_search = list,
                _ => {}
            }
        }
        caps
    }

    pub fn tv_search_available(&self) -> bool {
        !self.tv_search.is_empty()
    }

    pub fn movie_search_available(&self) -> bool {
        !self.movie_search.is_empty()
    }

    pub fn music_search_available(&self) -> bool {
        !self.music_search.is_empty()
    }

    pub fn book_search_available(&self) -> bool {
        !self.book_search.is_empty()
    }
}
