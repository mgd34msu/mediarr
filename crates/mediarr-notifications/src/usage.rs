//! What a media type tells the notifications about itself: the words its notifications use,
//! the names of the environment variables a script is given, and where its titles are found
//! at the services that are told about them. A media type puts one of these into its
//! declarations; the notifications never name a media type themselves.

/// A page about a title at a metadata provider, linked from messages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LinkTemplate {
    /// What a setting that picks links calls it: `tmdb`.
    pub id: &'static str,
    /// How a message names the link: `TMDb`.
    pub label: &'static str,
    /// The key of the title's identifiers (`TitleInfo::links`) the address is made from.
    pub source: &'static str,
    /// The address, with `{}` where the identifier goes.
    pub url: &'static str,
}

/// How a media type's titles are listed by Kodi, to find the one that was changed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct KodiLibrary {
    /// `VideoLibrary.GetMovies`.
    pub method: &'static str,
    /// The key of the result that holds the list: `movies`.
    pub list: &'static str,
    /// The key of each entry that holds the title's identifier at the provider: `imdbnumber`.
    pub identifier: &'static str,
    /// The key of the title's identifiers the Kodi value is compared with: `imdb`.
    pub source: &'static str,
}

/// How a media type's items are named in payloads and a script's variables, when messages
/// can be about some items of a title rather than the whole of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ItemNames {
    /// The key of the list of items in a webhook's payload: `episodes`.
    pub list: &'static str,
    /// What one item is called in a script's variables: `Episode`, giving
    /// `sonarr_release_episodenumbers` and `sonarr_episodefile_episodetitles`.
    pub env: &'static str,
    /// What the parent of an item is called in a script's variables: `Season`, giving
    /// `sonarr_release_seasonnumber`.
    pub parent_env: &'static str,
    /// What a file is named after, in place of the title's label: `Episode`, giving
    /// `sonarr_episodefile_path`, `episodeFile` and the `EpisodeFileDelete` event.
    pub file: &'static str,
    /// The event of a title that was added: `SeriesAdd` where upstream does not call it
    /// `<Label>Added`.
    pub added_event: &'static str,
}

/// A media type's use of the notifications.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct NotificationUse {
    /// What one title is called, capitalised: `Movie`. Titles of messages are built from it
    /// (`Movie Grabbed`), and so are the names in a webhook's payload.
    pub label: &'static str,
    /// What a script's environment variables begin with: `Radarr`. A script is given all their
    /// names in lower case: `radarr_eventtype`.
    pub env_prefix: &'static str,
    /// The part of a script's variables that names the title, and of its file: `Movie`,
    /// giving `radarr_movie_title` and `radarr_moviefile_path`.
    pub env_title: &'static str,
    /// The names of the date variables of a title (`radarr_movie_in_cinemas_date`), of which
    /// the first holds the title's release date.
    pub date_variables: &'static [&'static str],
    /// The type of library of a Plex server that holds the titles: `movie`.
    pub plex_section: &'static str,
    /// What Emby and Jellyfin call the titles: `Movie`.
    pub emby_item: &'static str,
    /// How Kodi lists the titles, when it holds them.
    pub kodi: Option<KodiLibrary>,
    /// The name of the list of titles in a Trakt collection payload, when Trakt has them.
    pub trakt_list: Option<&'static str>,
    /// What Notifiarr calls the application that sends: `radarr`.
    pub notifiarr_app: &'static str,
    /// The pages a message can link to.
    pub links: &'static [LinkTemplate],
    /// How the items are named, for media types whose messages can be about some of them.
    pub items: Option<ItemNames>,
}

impl NotificationUse {
    /// Whether scripts and receivers are written for upstream Lidarr, which names a title by
    /// its artist's fields and tells what happened by album, where the items are tracks.
    pub fn by_album(&self) -> bool {
        self.env_prefix == "Lidarr"
    }

    /// What files are named after: `Movie`, `Episode`.
    pub fn file_label(&self) -> &'static str {
        self.items.map(|i| i.file).unwrap_or(self.label)
    }

    /// The file label starting with a lower case letter: `movie`, `episode`.
    pub fn file_camel(&self) -> String {
        let label = self.file_label();
        let mut chars = label.chars();
        match chars.next() {
            Some(first) => first.to_lowercase().chain(chars).collect(),
            None => String::new(),
        }
    }

    /// The event of an added title: `MovieAdded`, `SeriesAdd`.
    pub fn added_event(&self) -> String {
        self.items.map(|i| i.added_event.to_string()).unwrap_or_else(|| format!("{}Added", self.label))
    }

    /// The label in lower case, for sentences.
    pub fn noun(&self) -> String {
        self.label.to_lowercase()
    }

    /// The label starting with a lower case letter, for the names in a payload.
    pub fn camel(&self) -> String {
        let mut chars = self.label.chars();
        match chars.next() {
            Some(first) => first.to_lowercase().chain(chars).collect(),
            None => String::new(),
        }
    }
}
