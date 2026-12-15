//! What a search asks for.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::model::{Capabilities, Protocol};

/// The kind of search, in Newznab's terms.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum SearchType {
    #[default]
    Search,
    #[serde(rename = "tvsearch")]
    Tv,
    Movie,
    Music,
    Book,
}

impl SearchType {
    pub fn as_str(self) -> &'static str {
        match self {
            SearchType::Search => "search",
            SearchType::Tv => "tvsearch",
            SearchType::Movie => "movie",
            SearchType::Music => "music",
            SearchType::Book => "book",
        }
    }

    pub fn parse(s: &str) -> Option<Self> {
        Some(match s.trim().to_ascii_lowercase().as_str() {
            "search" => SearchType::Search,
            "tvsearch" | "tv-search" | "tv" => SearchType::Tv,
            "movie" | "movie-search" | "moviesearch" => SearchType::Movie,
            "music" | "music-search" | "audio" => SearchType::Music,
            "book" | "book-search" => SearchType::Book,
            _ => return None,
        })
    }
}

/// A search, as Newznab clients and the search page ask for one.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SearchQuery {
    #[serde(default)]
    pub kind: SearchType,
    #[serde(default)]
    pub term: Option<String>,
    #[serde(default)]
    pub categories: Vec<u32>,
    #[serde(default)]
    pub limit: Option<u32>,
    #[serde(default)]
    pub offset: Option<u32>,
    #[serde(default)]
    pub season: Option<i32>,
    #[serde(default)]
    pub episode: Option<String>,
    #[serde(default)]
    pub imdb_id: Option<String>,
    #[serde(default)]
    pub tvdb_id: Option<i64>,
    #[serde(default)]
    pub rage_id: Option<i64>,
    #[serde(default)]
    pub tvmaze_id: Option<i64>,
    #[serde(default)]
    pub trakt_id: Option<i64>,
    #[serde(default)]
    pub tmdb_id: Option<i64>,
    #[serde(default)]
    pub douban_id: Option<i64>,
    #[serde(default)]
    pub year: Option<i32>,
    #[serde(default)]
    pub genre: Option<String>,
    #[serde(default)]
    pub album: Option<String>,
    #[serde(default)]
    pub artist: Option<String>,
    #[serde(default)]
    pub label: Option<String>,
    #[serde(default)]
    pub track: Option<String>,
    #[serde(default)]
    pub title: Option<String>,
    #[serde(default)]
    pub author: Option<String>,
    #[serde(default)]
    pub publisher: Option<String>,
    /// A person searching, who wants to see releases without size or category too.
    #[serde(default)]
    pub interactive: bool,
    /// A search for an anime series: it goes to the indexers' anime categories.
    #[serde(default)]
    pub anime: bool,
    /// Only indexers of this kind are asked: Usenet or torrent. Both when left out.
    #[serde(default)]
    pub protocol: Option<Protocol>,
}

fn present(s: &Option<String>) -> bool {
    s.as_deref().is_some_and(|s| !s.trim().is_empty())
}

impl SearchQuery {
    pub fn term(&self) -> &str {
        self.term.as_deref().unwrap_or("")
    }

    pub fn is_id_search(&self) -> bool {
        match self.kind {
            SearchType::Tv => {
                present(&self.imdb_id)
                    || self.tvdb_id.is_some()
                    || self.rage_id.is_some()
                    || self.trakt_id.is_some()
                    || self.tvmaze_id.is_some()
                    || self.tmdb_id.is_some()
                    || self.douban_id.is_some()
            }
            SearchType::Movie => {
                present(&self.imdb_id)
                    || self.tmdb_id.is_some()
                    || self.trakt_id.is_some()
                    || self.douban_id.is_some()
            }
            _ => false,
        }
    }

    pub fn is_rss(&self) -> bool {
        match self.kind {
            SearchType::Music => {
                !present(&self.term)
                    && !present(&self.album)
                    && !present(&self.artist)
                    && !present(&self.label)
                    && !present(&self.track)
            }
            SearchType::Book => !present(&self.term) && !present(&self.author) && !present(&self.title),
            _ => !present(&self.term) && !self.is_id_search(),
        }
    }

    /// The IMDb id in its full form (`tt0000000`).
    pub fn full_imdb_id(&self) -> Option<String> {
        crate::parse_util::full_imdb_id(self.imdb_id.as_deref())
    }

    /// The season and episode as releases name them: `S01E02`, `S01`, or `2024.01.31` for a
    /// show that numbers its episodes by date.
    pub fn episode_search_string(&self) -> String {
        let Some(season) = self.season.filter(|s| *s != 0) else { return String::new() };
        let episode = self.episode.as_deref().unwrap_or("").trim();
        if let Some((month, day)) = episode.split_once('/')
            && season > 999
            && let (Ok(m), Ok(d)) = (month.parse::<u32>(), day.parse::<u32>())
            && chrono::NaiveDate::from_ymd_opt(season, m, d).is_some()
            && month.len() == 2
            && day.len() == 2
        {
            return format!("{season:04}.{m:02}.{d:02}");
        }
        if episode.is_empty() {
            return format!("S{season:02}");
        }
        match crate::parse_util::coerce_int(episode) {
            Some(e) => format!("S{season:02}E{e:02}"),
            None => format!("S{season:02}E{episode}"),
        }
    }

    /// The term with only the characters trackers search well, dashes and quotes made plain.
    pub fn sanitized_term(&self) -> String {
        static DASHES: LazyLock<Regex> =
            LazyLock::new(|| Regex::new(r"\p{Pd}+").unwrap_or_else(|e| panic!("{e}")));
        static QUOTES: LazyLock<Regex> = LazyLock::new(|| {
            Regex::new("[\u{0060}\u{00B4}\u{2018}\u{2019}]").unwrap_or_else(|e| panic!("{e}"))
        });
        let term = DASHES.replace_all(self.term(), "-");
        let term = QUOTES.replace_all(&term, "'");
        term.chars()
            .filter(|c| c.is_alphanumeric() || c.is_whitespace() || "-._()@/'[]+%".contains(*c))
            .collect()
    }

    /// Whether the indexer can answer the search at all: a search by an id or a field the
    /// indexer does not know is not sent to it.
    pub fn supported_by(&self, caps: &Capabilities) -> bool {
        use crate::model::SearchParam as P;
        let has = |list: &[P], p: P| list.contains(&p);
        match self.kind {
            SearchType::Search => true,
            SearchType::Movie => {
                let l = &caps.movie_search;
                !((present(&self.imdb_id) && !has(l, P::ImdbId))
                    || (self.tmdb_id.is_some() && !has(l, P::TmdbId))
                    || (self.trakt_id.is_some() && !has(l, P::TraktId))
                    || (self.douban_id.is_some() && !has(l, P::DoubanId))
                    || (present(&self.genre) && !has(l, P::Genre))
                    || (self.year.is_some() && !has(l, P::Year)))
            }
            SearchType::Tv => {
                let l = &caps.tv_search;
                !((present(&self.imdb_id) && !has(l, P::ImdbId))
                    || (self.tvdb_id.is_some() && !has(l, P::TvdbId))
                    || (self.rage_id.is_some() && !has(l, P::RId))
                    || (self.tvmaze_id.is_some() && !has(l, P::TvMazeId))
                    || (self.trakt_id.is_some() && !has(l, P::TraktId))
                    || (self.tmdb_id.is_some() && !has(l, P::TmdbId))
                    || (self.douban_id.is_some() && !has(l, P::DoubanId))
                    || (present(&self.genre) && !has(l, P::Genre))
                    || (self.year.is_some() && !has(l, P::Year)))
            }
            SearchType::Music => {
                let l = &caps.music_search;
                !((present(&self.album) && !has(l, P::Album))
                    || (present(&self.artist) && !has(l, P::Artist))
                    || (present(&self.label) && !has(l, P::Label))
                    || (present(&self.track) && !has(l, P::Track))
                    || (present(&self.genre) && !has(l, P::Genre))
                    || (self.year.is_some() && !has(l, P::Year)))
            }
            SearchType::Book => {
                let l = &caps.book_search;
                !((present(&self.title) && !has(l, P::Title))
                    || (present(&self.author) && !has(l, P::Author))
                    || (present(&self.publisher) && !has(l, P::Publisher))
                    || (present(&self.genre) && !has(l, P::Genre))
                    || (self.year.is_some() && !has(l, P::Year)))
            }
        }
    }
}
