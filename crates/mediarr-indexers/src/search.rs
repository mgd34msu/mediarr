//! What a search asks for.

use std::sync::LazyLock;

use regex::Regex;
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use crate::model::{Capabilities, Protocol, SearchParam};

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
    /// A search for a daily series, whose episodes are named by their date: its season is the
    /// year of the dates, which releases write as `2024` and not as `S2024`.
    #[serde(default)]
    pub daily: bool,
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

    /// Whether the season asked for is a year, without a day of it. A daily series is asked for
    /// that way, and some other series number their seasons by the year.
    pub fn season_is_year(&self) -> bool {
        self.season.is_some_and(|s| s > 999) && !present(&self.episode)
    }

    /// Whether a whole year of a daily series is asked for.
    fn is_daily_year(&self) -> bool {
        self.daily && self.season_is_year()
    }

    /// The season and episode as releases name them: `S01E02`, `S01`, or for a daily series
    /// `2024.01.31`, and `2024` for a whole year.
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
        if self.is_daily_year() {
            return season.to_string();
        }
        if episode.is_empty() {
            return format!("S{season:02}");
        }
        match crate::parse_util::coerce_int(episode) {
            Some(e) => format!("S{season:02}E{e:02}"),
            None => format!("S{season:02}E{episode}"),
        }
    }

    /// The season and episode as words of a search; specials are named `S00E05`.
    pub fn episode_words(&self) -> String {
        if self.season != Some(0) {
            return self.episode_search_string();
        }
        let episode = self.episode.as_deref().unwrap_or("").trim();
        match crate::parse_util::coerce_int(episode) {
            Some(e) => format!("S00E{e:02}"),
            None => "S00".into(),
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

    /// The searches that look for a title of the library on an indexer that can do this much,
    /// in the order they are tried: by the best id the indexer knows, then by the title's name.
    /// The library fills in all it knows about a title, and few indexers take all of it, so each
    /// search holds only what the indexer takes. None when there is nothing it can be asked.
    /// `differ` says whether two searches reach the site as different ones. Some indexers list
    /// an id that they do not send. Many send the id without the season and episode, and get
    /// the first page of the whole series, where an older episode is not found: these are asked
    /// by name first.
    pub fn for_indexer(
        &self,
        caps: &Capabilities,
        differ: impl Fn(&SearchQuery, &SearchQuery) -> bool,
    ) -> Vec<SearchQuery> {
        if self.is_rss() || matches!(self.kind, SearchType::Search | SearchType::Book) {
            return if self.supported_by(caps) { vec![self.clone()] } else { Vec::new() };
        }
        let mut by_id = self.by_id(caps);
        by_id.retain(|search| differ(search, &search.for_another_title()));
        let exact = by_id
            .iter()
            .position(|search| search.for_other_episodes().iter().all(|other| differ(search, other)));
        let (first, last) = match exact {
            Some(n) => (Some(by_id.swap_remove(n)), None),
            None => (None, by_id.into_iter().next()),
        };
        let mut out: Vec<SearchQuery> = Vec::new();
        for search in first.into_iter().chain(self.by_name(caps)).chain(last) {
            if out.iter().all(|asked| differ(asked, &search)) {
                out.push(search);
            }
        }
        out
    }

    /// The same search by id for another title, or by artist for another album. An indexer that
    /// sends the same for both does not send what the title is found by.
    pub fn for_another_title(&self) -> SearchQuery {
        let mut out = self.clone();
        if let Some(number) = crate::parse_util::imdb_id(self.imdb_id.as_deref()).filter(|n| *n > 0) {
            out.imdb_id = Some(format!("tt{:07}", number + 1));
        }
        for id in [
            &mut out.tmdb_id,
            &mut out.tvdb_id,
            &mut out.rage_id,
            &mut out.tvmaze_id,
            &mut out.trakt_id,
            &mut out.douban_id,
        ] {
            *id = id.map(|id| id.saturating_add(1));
        }
        // By the artist alone the album may be missing among all the artist's releases.
        let name = if present(&self.album) { &mut out.album } else { &mut out.artist };
        if let Some(name) = name {
            name.push('x');
        }
        out
    }

    /// The same search for another season, and for another episode when it is for one.
    fn for_other_episodes(&self) -> Vec<SearchQuery> {
        let mut out = Vec::new();
        if let Some(season) = self.season {
            out.push(SearchQuery { season: Some(season.saturating_add(1)), ..self.clone() });
        }
        if let Some(episode) = self.episode.as_deref().map(str::trim).filter(|e| !e.is_empty()) {
            let other = match episode {
                "01/01" => "01/02".to_string(),
                day if day.contains('/') => "01/01".to_string(),
                number => crate::parse_util::coerce_int(number).unwrap_or(0).saturating_add(1).to_string(),
            };
            out.push(SearchQuery { episode: Some(other), ..self.clone() });
        }
        out
    }

    /// What the search is, without anything it could be found by.
    fn bare(&self) -> SearchQuery {
        SearchQuery {
            kind: self.kind,
            categories: self.categories.clone(),
            limit: self.limit,
            offset: self.offset,
            interactive: self.interactive,
            anime: self.anime,
            daily: self.daily,
            protocol: self.protocol,
            ..SearchQuery::default()
        }
    }

    /// The searches by an id the indexer knows, the best one first, or by artist and album. Each
    /// has one id: more at once would leave out releases the site gave only one of them.
    fn by_id(&self, caps: &Capabilities) -> Vec<SearchQuery> {
        use SearchParam as P;
        let bare = self.bare();
        let (listed, searches) = match self.kind {
            SearchType::Movie => (
                &caps.movie_search,
                vec![
                    (P::TmdbId, SearchQuery { tmdb_id: self.tmdb_id, ..bare.clone() }),
                    (P::ImdbId, SearchQuery { imdb_id: self.imdb_id.clone(), ..bare }),
                ],
            ),
            SearchType::Tv => {
                let has = |p: P| caps.tv_search.contains(&p);
                // By the id alone, without the season, the answer is the whole series.
                if (self.season.is_some() && !has(P::Season)) || (present(&self.episode) && !has(P::Ep)) {
                    return Vec::new();
                }
                let bare = SearchQuery { season: self.season, episode: self.episode.clone(), ..bare };
                (
                    &caps.tv_search,
                    vec![
                        (P::TvdbId, SearchQuery { tvdb_id: self.tvdb_id, ..bare.clone() }),
                        (P::ImdbId, SearchQuery { imdb_id: self.imdb_id.clone(), ..bare.clone() }),
                        (P::RId, SearchQuery { rage_id: self.rage_id, ..bare.clone() }),
                        (P::TvMazeId, SearchQuery { tvmaze_id: self.tvmaze_id, ..bare.clone() }),
                        (P::TmdbId, SearchQuery { tmdb_id: self.tmdb_id, ..bare }),
                    ],
                )
            }
            SearchType::Music => {
                let has = |p: P| caps.music_search.contains(&p);
                if !present(&self.artist) || !has(P::Artist) || (present(&self.album) && !has(P::Album)) {
                    return Vec::new();
                }
                return vec![SearchQuery { artist: self.artist.clone(), album: self.album.clone(), ..bare }];
            }
            SearchType::Search | SearchType::Book => return Vec::new(),
        };
        searches
            .into_iter()
            .filter(|(id, search)| listed.contains(id) && search.is_id_search())
            .map(|(_, search)| search)
            .collect()
    }

    /// The searches by the title's name: a movie's with its year, a series' with the season and
    /// episode. A year of a daily series is looked for both as the season's number and as a word:
    /// indexers know the one or the other.
    fn by_name(&self, caps: &Capabilities) -> Vec<SearchQuery> {
        let takes_words = |list: &[SearchParam]| list.contains(&SearchParam::Q);
        let name = self.term().trim();
        if name.is_empty() {
            return Vec::new();
        }
        let mut searches = Vec::new();
        let mut out = self.bare();
        let own_kind = match self.kind {
            SearchType::Movie => &caps.movie_search,
            SearchType::Tv => &caps.tv_search,
            SearchType::Music => &caps.music_search,
            SearchType::Search | SearchType::Book => return Vec::new(),
        };
        if self.kind == SearchType::Tv && self.season.is_some() && takes_words(own_kind) {
            searches.push(SearchQuery {
                term: Some(name.to_string()),
                season: self.season,
                episode: self.episode.clone(),
                ..out.clone()
            });
            if !self.is_daily_year() {
                return searches;
            }
        }
        if takes_words(&caps.search) {
            out.kind = SearchType::Search;
        } else if !takes_words(own_kind) {
            return searches;
        }
        let mut words = name.to_string();
        let addition = match self.kind {
            SearchType::Movie => {
                self.year.map(|y| y.to_string()).filter(|y| !name.contains(y.as_str())).unwrap_or_default()
            }
            SearchType::Tv => self.episode_words(),
            _ => String::new(),
        };
        if !addition.is_empty() {
            words.push(' ');
            words.push_str(&addition);
        }
        out.term = Some(words);
        searches.push(out);
        searches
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
