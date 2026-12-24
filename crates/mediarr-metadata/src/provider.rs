//! The interface a metadata provider is plugged in through.
//!
//! A provider is one outside source: a site with an API. It says what it is in [`Info`]: the
//! kinds of media it serves, the hosts it is read from, the credentials it wants from the
//! user, and how often it may be asked. What it can do it says by handing out one small
//! interface per ability, each of which it either has or has not:
//!
//! | ability | interface | what it gives |
//! |---|---|---|
//! | search | [`Search`] | titles, or items below a title, by words |
//! | lookup | [`Lookup`] | the title an identifier of another provider belongs to |
//! | details | [`MovieDetails`], [`SeriesDetails`], [`MusicDetails`] | one title in full, with what is below it |
//! | credits | [`Credits`] | the people of a title |
//! | artwork | [`Artwork`] | pictures of a title |
//! | cross-references | [`CrossReferences`] | the identifiers of a title at other providers |
//! | scene mappings | [`SceneMappings`] | how the release scene numbers and names a series |
//! | anime mappings | [`AnimeMappings`] | how AniDB's anime correspond to series and films elsewhere |
//!
//! A provider never talks to the network itself. It describes what it wants to read as an
//! [`Ask`] and hands it to the [`Session`] it was given, which answers from the cache or
//! from the provider's site, within the provider's rate limit. That is also how a provider
//! comes by the user's credentials, which it adds to a request in [`Provider::sign`] and
//! nowhere else, so that nothing identifying the user is ever part of a cache key.

use std::time::Duration;

use mediarr_http::StatusCode;

use crate::discover::{
    CollectionDetail, DiscoverCatalog, DiscoverCompany, DiscoverKeyword, DiscoverMedia, DiscoverOption,
    DiscoverPage, DiscoverQuery, PersonDetail,
};
use crate::error::Result;
use crate::fetch::{Ask, Session};
use crate::limiter::Limit;
use crate::model::{
    Album, AnimeEntry, Artist, Credit, Hit, Ids, Image, Movie, SceneName, SceneNumber, Series,
};
use crate::needs::Kind;

/// A host a provider is read from, as it is registered with the outbound HTTP gate.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Host {
    pub name: &'static str,
    /// Also every subdomain of the name.
    pub subdomains: bool,
    /// Only paths under this prefix; empty for the whole host.
    pub path: &'static str,
    /// The one path something is posted to: where a key is exchanged for a token, or where a
    /// question is asked that is too long to be an address.
    pub login: Option<&'static str>,
    /// Pictures are served from this host.
    pub images: bool,
}

impl Host {
    pub const fn api(name: &'static str, path: &'static str) -> Self {
        Self { name, subdomains: false, path, login: None, images: false }
    }

    pub const fn images(name: &'static str) -> Self {
        Self { name, subdomains: false, path: "", login: None, images: true }
    }

    pub const fn with_subdomains(mut self) -> Self {
        self.subdomains = true;
        self
    }

    pub const fn with_login(mut self, path: &'static str) -> Self {
        self.login = Some(path);
        self
    }

    /// Whether `host` is this host or, where they are covered, one of its subdomains.
    pub fn covers(&self, host: &str) -> bool {
        let host = host.trim_end_matches('.').to_ascii_lowercase();
        host == self.name
            || (self.subdomains && host.strip_suffix(self.name).is_some_and(|head| head.ends_with('.')))
    }
}

/// One thing a provider wants from the user before it answers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Credential {
    pub name: &'static str,
    pub label: &'static str,
    pub required: bool,
}

/// What a provider is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Info {
    /// Short name used in settings and addresses, for example `tmdb`.
    pub id: &'static str,
    pub name: &'static str,
    pub website: &'static str,
    pub kinds: &'static [Kind],
    pub hosts: &'static [Host],
    pub credentials: &'static [Credential],
    pub limit: Limit,
    /// The provider asks every client to say how its operator can be reached.
    pub asks_for_contact: bool,
}

/// What a provider can do.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, serde::Serialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub enum Capability {
    Search,
    Lookup,
    Details,
    Credits,
    Artwork,
    CrossReferences,
    SceneMappings,
    AnimeMappings,
    Discovery,
}

/// What is searched for: titles, or the items below them.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::ToSchema,
)]
#[serde(rename_all = "camelCase")]
pub enum Scope {
    /// Films, series, artists.
    #[default]
    Title,
    /// What is below a title and can be searched on its own: albums.
    Item,
}

/// A search.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Query {
    pub term: String,
    pub year: Option<i32>,
    pub scope: Scope,
    /// For a search of albums: the artist they are by.
    pub artist: Option<String>,
    /// The most results wanted.
    pub limit: usize,
}

/// Why a provider turned a request down.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Refusal {
    /// It does not accept the user's key.
    Key,
    /// The key is good and has been used as often as it may be; it is worth trying again after
    /// this long.
    UsedUp(Duration),
    /// It does not answer this one question, for the reason it gives. Its key and every other
    /// question are not concerned.
    Question(String),
    /// It wants something the user has not given it, which this says. The key that is set is
    /// not refused, and the provider shows as failing until it has what it wants.
    Incomplete(String),
}

#[async_trait::async_trait]
pub trait Provider: Send + Sync + 'static {
    fn info(&self) -> &Info;

    /// Adds what identifies the user to a request about to be sent: a key, a token. Fails
    /// with `Error::NoKey` when the user has not given what is needed.
    async fn sign(&self, _session: &Session, ask: Ask) -> Result<Ask> {
        Ok(ask)
    }

    /// Called when the provider refused a signed request. True when it has got itself a new
    /// token and the request is worth sending once more, false when it has no tokens. An
    /// error says why there is no new token: only `Error::KeyRejected` means that the key is
    /// not accepted, a sign-in that could not be reached says nothing about it.
    async fn renew(&self, _session: &Session) -> Result<bool> {
        Ok(false)
    }

    /// What the provider means by turning a request down, from the status and the body of its
    /// answer. None when it says nothing beyond the status; a 401 is then about the key.
    fn refusal(&self, _status: StatusCode, _body: &str) -> Option<Refusal> {
        None
    }

    /// Why the body of an answer with status 200 cannot be used, when the provider can tell.
    /// Such an answer is not kept, and what was kept before stays.
    fn unusable_answer(&self, _body: &[u8]) -> Option<String> {
        None
    }

    /// Asks the provider for something small to see that it answers and accepts the user's
    /// credentials. Says in a few words what it saw.
    async fn test(&self, session: &Session) -> Result<String>;

    fn search(&self) -> Option<&dyn Search> {
        None
    }

    fn lookup(&self) -> Option<&dyn Lookup> {
        None
    }

    fn movies(&self) -> Option<&dyn MovieDetails> {
        None
    }

    fn series(&self) -> Option<&dyn SeriesDetails> {
        None
    }

    fn music(&self) -> Option<&dyn MusicDetails> {
        None
    }

    fn credits(&self) -> Option<&dyn Credits> {
        None
    }

    fn artwork(&self) -> Option<&dyn Artwork> {
        None
    }

    fn cross_references(&self) -> Option<&dyn CrossReferences> {
        None
    }

    fn scene_mappings(&self) -> Option<&dyn SceneMappings> {
        None
    }

    fn anime_mappings(&self) -> Option<&dyn AnimeMappings> {
        None
    }

    fn discovery(&self) -> Option<&dyn Discovery> {
        None
    }
}

impl std::fmt::Debug for dyn Provider {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Provider").field("id", &self.info().id).finish()
    }
}

/// Whether the provider gives full details of titles of `kind`.
pub fn has_details(provider: &dyn Provider, kind: Kind) -> bool {
    provider.info().kinds.contains(&kind)
        && match kind {
            Kind::Movie => provider.movies().is_some(),
            Kind::Series => provider.series().is_some(),
            Kind::Music => provider.music().is_some(),
        }
}

/// Everything the provider can do, for any of its kinds.
pub fn capabilities(provider: &dyn Provider) -> Vec<Capability> {
    let details = provider.movies().is_some() || provider.series().is_some() || provider.music().is_some();
    [
        (provider.search().is_some(), Capability::Search),
        (provider.lookup().is_some(), Capability::Lookup),
        (details, Capability::Details),
        (provider.credits().is_some(), Capability::Credits),
        (provider.artwork().is_some(), Capability::Artwork),
        (provider.cross_references().is_some(), Capability::CrossReferences),
        (provider.scene_mappings().is_some(), Capability::SceneMappings),
        (provider.anime_mappings().is_some(), Capability::AnimeMappings),
        (provider.discovery().is_some(), Capability::Discovery),
    ]
    .into_iter()
    .filter_map(|(has, capability)| has.then_some(capability))
    .collect()
}

#[async_trait::async_trait]
pub trait Search: Send + Sync {
    async fn search(&self, session: &Session, kind: Kind, query: &Query) -> Result<Vec<Hit>>;
}

#[async_trait::async_trait]
pub trait Lookup: Send + Sync {
    /// The schemes of identifiers this provider can find a title of `kind` by, its own first.
    fn schemes(&self, kind: Kind) -> &'static [&'static str];

    /// The titles that carry the identifier; none when the provider knows of none.
    async fn lookup(&self, session: &Session, kind: Kind, scheme: &str, id: &str) -> Result<Vec<Hit>>;
}

#[async_trait::async_trait]
pub trait MovieDetails: Send + Sync {
    /// The film with this identifier of the provider's own.
    async fn movie(&self, session: &Session, id: &str) -> Result<Movie>;
}

#[async_trait::async_trait]
pub trait SeriesDetails: Send + Sync {
    /// The series with this identifier of the provider's own, with its seasons and episodes.
    async fn series(&self, session: &Session, id: &str) -> Result<Series>;
}

#[async_trait::async_trait]
pub trait MusicDetails: Send + Sync {
    /// The artist with the list of their albums.
    async fn artist(&self, session: &Session, id: &str) -> Result<Artist>;

    /// One album with its releases, media and tracks.
    async fn album(&self, session: &Session, id: &str) -> Result<Album>;
}

#[async_trait::async_trait]
pub trait Credits: Send + Sync {
    /// The people of the title with this identifier of the provider's own.
    async fn credits(&self, session: &Session, kind: Kind, id: &str) -> Result<Vec<Credit>>;
}

#[async_trait::async_trait]
pub trait Artwork: Send + Sync {
    /// The scheme of the identifier pictures of a title of `kind` are found by.
    fn artwork_scheme(&self, kind: Kind) -> Option<&'static str>;

    /// Pictures of the title, or of the item below a title, with this identifier.
    async fn artwork(&self, session: &Session, kind: Kind, scope: Scope, id: &str) -> Result<Vec<Image>>;
}

#[async_trait::async_trait]
pub trait CrossReferences: Send + Sync {
    /// The schemes of identifiers this provider can start from, its own first.
    fn known_schemes(&self, kind: Kind) -> &'static [&'static str];

    /// Every identifier the provider knows for the title that carries this one.
    async fn cross_references(&self, session: &Session, kind: Kind, scheme: &str, id: &str) -> Result<Ids>;
}

#[async_trait::async_trait]
pub trait SceneMappings: Send + Sync {
    /// The scheme of the identifier series are found by.
    fn scene_scheme(&self) -> &'static str;

    /// Every episode that has a scene number, with both numbers.
    async fn scene_numbers(&self, session: &Session, id: &str) -> Result<Vec<SceneNumber>>;

    /// The names the scene uses for the series.
    async fn scene_names(&self, session: &Session, id: &str) -> Result<Vec<SceneName>>;
}

#[async_trait::async_trait]
pub trait AnimeMappings: Send + Sync {
    /// The schemes of identifiers an anime can be found by.
    fn anime_schemes(&self) -> &'static [&'static str];

    /// Every anime that carries the identifier: a series is often several of them.
    async fn anime(&self, session: &Session, scheme: &str, id: &str) -> Result<Vec<AnimeEntry>>;
}

/// Lists of titles to browse, and the people and collections they lead to.
#[async_trait::async_trait]
pub trait Discovery: Send + Sync {
    async fn list(&self, session: &Session, query: &DiscoverQuery) -> Result<DiscoverPage>;

    /// The choices of one catalog for a kind of title (`region` for those that depend on it).
    async fn catalog(
        &self,
        session: &Session,
        catalog: DiscoverCatalog,
        kind: DiscoverMedia,
        region: Option<&str>,
    ) -> Result<Vec<DiscoverOption>>;

    /// A studio (`network` false) or a network (`network` true).
    async fn company(&self, session: &Session, network: bool, id: i64) -> Result<DiscoverCompany>;

    async fn keyword(&self, session: &Session, id: i64) -> Result<DiscoverKeyword>;

    /// Keywords or studios whose names match words.
    async fn search_named(
        &self,
        session: &Session,
        keywords: bool,
        term: &str,
        page: u32,
    ) -> Result<(Vec<DiscoverOption>, u32)>;

    async fn person(&self, session: &Session, id: &str) -> Result<PersonDetail>;

    async fn collection(&self, session: &Session, id: &str) -> Result<CollectionDetail>;
}
