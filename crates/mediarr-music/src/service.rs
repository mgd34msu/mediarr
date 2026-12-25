//! Artists in the library: adding them (and single albums) from MusicBrainz, the monitoring
//! options, new-album monitoring, refreshing artists and albums with their releases and
//! tracks and the choice of the wanted release, deleting artists and albums, the artist and
//! album editors, and taking in folders already on disk (upstream Lidarr's
//! `AddArtistService`, `AddAlbumService`, `AlbumMonitoredService`, `MonitorNewAlbumService`,
//! `RefreshArtistService`, `RefreshAlbumService`, `RefreshAlbumReleaseService`,
//! `ArtistService`, `ArtistEditorController`, `AlbumController` and the import of existing
//! artists).

use std::cmp::Reverse;
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex, PoisonError};

use chrono::{DateTime, Duration, Utc};
use mediarr_core::announce::{Body, DeleteReason};
use mediarr_core::commands::{CommandContext, Priority, Trigger};
use mediarr_core::media::library::{
    AddFromSource, Item, ItemChange, NewItem, NewTitle, NewVersion, Title, TitleAdder, TitleChange,
    TitleDetail, Version, VersionChange,
};
use mediarr_core::root_folders::RootFolder;
use mediarr_core::{Core, Error, Result};
use mediarr_import::{Pipeline, Work};
use mediarr_metadata::Gateway;
use mediarr_metadata::fetch::Mode;
use mediarr_metadata::model::{Album, Artist, Hit, Release};
use mediarr_metadata::provider::{Query, Scope};
use mediarr_releases::naming::build_folder_name;
use mediarr_releases::service::Releases;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::task::JoinSet;
use utoipa::ToSchema;

use crate::profiles::{MetadataProfile, MetadataProfiles};
use crate::{MEDIA_TYPE, commands, data, retag};

/// Which albums of an artist to monitor (upstream's `MonitorTypes`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ArtistMonitorType)]
pub enum MonitorType {
    #[default]
    All,
    /// Albums not out yet.
    Future,
    /// Albums out that have no file.
    Missing,
    /// Albums that have files.
    Existing,
    /// The first album.
    First,
    /// The newest album.
    Latest,
    None,
    /// Leave the albums as they are.
    Unknown,
}

impl MonitorType {
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_value(Value::String(text.to_string())).ok()
    }

    pub fn of(options: &Value) -> Self {
        match options.get("monitor").and_then(Value::as_str) {
            // An import list's "only the albums the list names" (upstream's
            // `ImportListMonitorType.SpecificAlbum`): those come as `albumsToMonitor`.
            Some("specificAlbum") => Self::None,
            other => other.and_then(Self::parse).unwrap_or_default(),
        }
    }
}

/// What becomes of albums that appear later (upstream's `NewItemMonitorTypes`).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ArtistNewItemMonitor)]
pub enum NewItemMonitor {
    #[default]
    All,
    None,
    /// Only albums released on or after the newest one known.
    New,
}

impl NewItemMonitor {
    pub fn parse(text: &str) -> Option<Self> {
        serde_json::from_value(Value::String(text.to_string())).ok()
    }

    pub fn of(version_data: &Value) -> Self {
        version_data.get("monitorNewItems").and_then(Value::as_str).and_then(Self::parse).unwrap_or_default()
    }

    /// Upstream's `ShouldMonitorNewAlbum`.
    pub fn monitors(self, added: Option<DateTime<Utc>>, newest_existing: Option<DateTime<Utc>>) -> bool {
        match self {
            NewItemMonitor::None => false,
            NewItemMonitor::All => true,
            NewItemMonitor::New => match (added, newest_existing) {
                (None, None) => true,
                (None, Some(_)) => false,
                (Some(_), None) => true,
                (Some(added), Some(newest)) => added >= newest,
            },
        }
    }
}

/// The albums a change of what is monitored is for.
#[derive(Debug, Clone, Copy)]
enum Which<'a> {
    All,
    These(&'a [i64]),
    /// Those that are still as the same change left them when the artist was added, before any
    /// file of it was known. One that is not was changed since then, by a person, a request or
    /// an added album, and stays as it is.
    Untouched,
}

/// What an artist whose first refresh is not over was added with: which albums to monitor, and
/// those that were named.
fn added_with(detail: &TitleDetail, options: &Value) -> (MonitorType, Vec<String>) {
    let albums = data::albums(detail);
    let known = albums.iter().filter_map(|a| a.foreign_id.clone().map(|id| (id, a.name.as_str())));
    (MonitorType::of(options), named_albums(options, known))
}

/// The MusicBrainz ids of the albums the add options name in `albumsToMonitor`, as album items
/// keep them: named by id (plain or behind `musicbrainz:`), as `{ "id": ... }`, or, by an import
/// list that knows no more, as `{ "title": ... }`. `albums` are the artist's, by id and title;
/// of several with the same title the first is meant.
fn named_albums<'a>(options: &Value, albums: impl Iterator<Item = (String, &'a str)> + Clone) -> Vec<String> {
    // An import list names the albums it holds whatever it is set to monitor.
    let from_list = options.get("addMethod").and_then(Value::as_str) == Some("importList");
    if from_list && options.get("monitor").and_then(Value::as_str) != Some("specificAlbum") {
        return Vec::new();
    }
    let mut out: Vec<String> = Vec::new();
    for named in options.get("albumsToMonitor").and_then(Value::as_array).into_iter().flatten() {
        let id = named.as_str().or_else(|| named.get("id").and_then(Value::as_str)).map(str::trim);
        let found = match (id.filter(|id| !id.is_empty()), named.get("title").and_then(Value::as_str)) {
            (Some(id), _) => {
                let id = id.to_ascii_lowercase();
                Some(id.strip_prefix("musicbrainz:").map(str::to_string).unwrap_or(id))
            }
            (None, Some(title)) => {
                let written = crate::identify::clean(title);
                let found = albums
                    .clone()
                    .find(|(_, name)| crate::identify::clean(name) == written)
                    .or_else(|| albums.clone().find(|(_, name)| crate::identify::same_title(title, name)));
                if found.is_none() {
                    tracing::info!(album = title, "MusicBrainz lists no album of the artist by this name");
                }
                found.map(|(id, _)| id)
            }
            (None, None) => None,
        };
        out.extend(found.filter(|id| !out.contains(id)));
    }
    out
}

/// Whether two names of versions are one, as the library compares them.
fn same_name(a: &str, b: &str) -> bool {
    mediarr_core::text::id_key(a) == mediarr_core::text::id_key(b)
}

/// The versions of an artist that an [`EditorChange`] is for: each has settings of its own, which
/// a change for another one must not overwrite.
fn chosen_versions<'a>(title: &'a Title, change: &'a EditorChange) -> impl Iterator<Item = &'a Version> {
    let default = title.versions.iter().min_by_key(|v| v.position).map(|v| v.id);
    title.versions.iter().filter(move |version| {
        change.all_versions
            || match &change.version {
                Some(name) => same_name(&version.name, name),
                None => default == Some(version.id),
            }
    })
}

fn of_music(root: RootFolder) -> Result<RootFolder> {
    if root.media_type != MEDIA_TYPE {
        return Err(Error::invalid("that root folder is not for music"));
    }
    Ok(root)
}

/// The artists MusicBrainz finds for the name of a folder. It fails when it could not be asked,
/// which says nothing about the folder.
async fn artists_named(gateway: &Gateway, folder: &str) -> Result<Vec<Hit>> {
    let term = folder.replace(['.', '_'], " ");
    let term = term.split_whitespace().collect::<Vec<_>>().join(" ");
    let query = Query { term, year: None, scope: Scope::Title, artist: None, limit: 10 };
    match gateway.search(MEDIA_TYPE, &query).await {
        Ok((matches, _)) => Ok(matches),
        // The name has no word to search for.
        Err(mediarr_metadata::Error::NotFound(_) | mediarr_metadata::Error::Invalid(_)) => Ok(Vec::new()),
        Err(error) => {
            tracing::debug!(%folder, %error, "no artist could be looked up for a folder");
            Err(error.into())
        }
    }
}

/// The first of those that failed, each with its reason, for the answer to a person.
fn named(failed: &[(String, Error)]) -> String {
    const NAMED: usize = 10;
    let mut reasons: Vec<String> =
        failed.iter().take(NAMED).map(|(name, error)| format!("{name}: {error}")).collect();
    if failed.len() > NAMED {
        reasons.push(format!("and {} more", failed.len() - NAMED));
    }
    reasons.join("; ")
}

fn now_text() -> String {
    Utc::now().to_rfc3339_opts(chrono::SecondsFormat::Secs, true)
}

/// How to delete artists.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize, ToSchema, utoipa::IntoParams)]
#[serde(rename_all = "camelCase", default)]
#[into_params(parameter_in = Query)]
#[schema(as = ArtistDeleteOptions)]
pub struct DeleteOptions {
    /// Delete the artist's folders (or the album's files) too, into the recycle bin when one
    /// is set.
    pub delete_files: bool,
    /// Keep import lists from adding the artist (or the album) again.
    pub add_import_exclusion: bool,
}

/// Many artists changed at once (upstream's artist editor).
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
#[schema(as = ArtistEditorChange)]
pub struct EditorChange {
    pub title_ids: Vec<i64>,
    #[schema(required = false)]
    pub monitored: Option<bool>,
    #[schema(required = false)]
    pub monitor_new_items: Option<NewItemMonitor>,
    /// Quality profile.
    #[schema(required = false)]
    pub profile_id: Option<i64>,
    #[schema(required = false)]
    pub metadata_profile_id: Option<i64>,
    /// Moves every version to this root folder, keeping its folder name.
    #[schema(required = false)]
    pub root_folder_id: Option<i64>,
    /// With a new root folder: move the files along. The command `BulkMoveArtist` does that once
    /// the rest is saved, and each version has its new folder when its files are there.
    pub move_files: bool,
    #[schema(required = false)]
    pub tags: Option<Vec<i64>>,
    /// `add`, `remove` or `replace` (the default).
    #[schema(required = false)]
    pub apply_tags: Option<String>,
    /// The version, by its name, that the quality profile, the monitored state, the choice for
    /// new albums and the root folder are for. Without a name they are for the default version of
    /// each artist, except that turning monitoring off reaches every version.
    #[schema(required = false)]
    pub version: Option<String>,
    /// Makes those changes to every version.
    #[schema(required = false)]
    pub all_versions: bool,
}

/// Many albums monitored or not at once (upstream's `PUT album/monitor`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AlbumsMonitored {
    pub album_ids: Vec<i64>,
    pub monitored: bool,
    /// The version the change is for; every version when left out.
    #[serde(default)]
    pub version_id: Option<i64>,
}

/// One album's monitoring in the album studio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AlbumStudioAlbum {
    pub album_id: i64,
    pub monitored: bool,
}

/// One artist in the album studio.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AlbumStudioArtist {
    pub title_id: i64,
    /// The version the change is for; every version of the artist when left out.
    #[serde(default)]
    pub version_id: Option<i64>,
    #[serde(default)]
    pub monitored: Option<bool>,
    #[serde(default)]
    pub albums: Vec<AlbumStudioAlbum>,
}

/// The album studio: albums monitored for many artists at once, or a monitoring option and
/// the monitoring of new albums applied to them (upstream's `AlbumStudioResource`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AlbumStudio {
    pub artists: Vec<AlbumStudioArtist>,
    #[serde(default)]
    pub monitor: Option<MonitorType>,
    #[serde(default)]
    pub monitor_new_items: Option<NewItemMonitor>,
}

/// An album changed (upstream's `PUT album/{id}`): its monitoring, whether any release is
/// good enough, and which release is wanted.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", default, deny_unknown_fields)]
pub struct AlbumChange {
    #[schema(required = false)]
    pub monitored: Option<bool>,
    #[schema(required = false)]
    pub any_release_ok: Option<bool>,
    /// The release that becomes the wanted one.
    #[schema(required = false)]
    pub release_id: Option<i64>,
    /// The version the change is for; every version when left out.
    #[schema(required = false)]
    pub version_id: Option<i64>,
}

/// An album to add on its own (upstream's `POST album`): to its artist when the artist is in
/// the library, else with the artist, which then keeps only the albums asked for.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddAlbum {
    /// MusicBrainz id of the release group.
    pub album_mbid: String,
    #[serde(default = "yes")]
    pub monitored: bool,
    /// Look for the album right after.
    #[serde(default)]
    pub search: bool,
    /// Where an artist not in the library goes.
    #[serde(default)]
    pub root_folder_id: Option<i64>,
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default)]
    pub metadata_profile_id: Option<i64>,
    #[serde(default)]
    pub tags: Vec<i64>,
}

/// A folder of a root folder that no artist uses, with what MusicBrainz thinks it is.
#[derive(Debug, Clone, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
#[schema(as = ArtistImportCandidate)]
pub struct ImportCandidate {
    pub name: String,
    pub path: String,
    /// The artists that fit the folder's name, the likeliest first.
    pub matches: Vec<Hit>,
    /// An artist of the library already uses the first match's id.
    #[schema(required = true)]
    pub existing_title_id: Option<i64>,
}

/// One folder to take in.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
#[schema(as = ArtistImportExisting)]
pub struct ImportExisting {
    pub root_folder_id: i64,
    /// The folder's name inside the root folder.
    pub folder: String,
    /// The provider the id is of; only `musicbrainz`.
    #[serde(default)]
    #[schema(required = false)]
    pub source: Option<String>,
    /// MusicBrainz id of the artist.
    pub id: String,
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default)]
    pub metadata_profile_id: Option<i64>,
    #[serde(default = "yes")]
    pub monitored: bool,
    #[serde(default)]
    pub monitor: MonitorType,
    #[serde(default)]
    pub monitor_new_items: NewItemMonitor,
    #[serde(default)]
    pub tags: Vec<i64>,
    /// Look for missing albums right after.
    #[serde(default)]
    pub search: bool,
    /// The same as `search`, as the add options name it.
    #[serde(default)]
    pub search_for_missing_albums: bool,
}

fn yes() -> bool {
    true
}

/// What changed of an artist's albums in a refresh.
#[derive(Debug, Clone, Default, PartialEq, Serialize, ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct AlbumRefresh {
    pub added: usize,
    pub updated: usize,
    pub removed: usize,
}

/// How asking for covers has been going.
#[derive(Debug, Default)]
struct CoverSource {
    /// How many albums in a row nobody answered for.
    unanswered: u32,
    /// Until when no covers are asked for.
    rest_until: Option<DateTime<Utc>>,
}

/// What became of the pictures of an album.
enum Covers {
    Found(Vec<Value>),
    /// Nobody answered.
    Unanswered,
    /// Not asked for, because nobody answered for the albums before.
    Skipped,
}

/// After so many albums in a row nobody answered for, it is not the albums. One alone says
/// nothing: the archive has albums it cannot answer for.
const UNANSWERED_COVERS: u32 = 5;

/// Folders looked up side by side: MusicBrainz often takes longer to answer than the second
/// after which it may be asked again. More would only keep a person's search waiting behind them.
const LOOKUPS_AT_ONCE: usize = 3;

/// Artists of a bulk change that are read and written together.
const CHANGED_AT_ONCE: usize = 200;

/// What the library knows of artists besides the core.
#[derive(Debug, Clone)]
pub struct ArtistService {
    core: Core,
    profiles: MetadataProfiles,
    cover_source: Arc<Mutex<CoverSource>>,
}

impl ArtistService {
    pub fn new(core: Core) -> Self {
        let profiles = MetadataProfiles::new(core.clone());
        Self { core, profiles, cover_source: Arc::default() }
    }

    pub fn core(&self) -> &Core {
        &self.core
    }

    pub fn profiles(&self) -> &MetadataProfiles {
        &self.profiles
    }

    fn gateway(&self) -> Result<Arc<Gateway>> {
        self.core
            .service::<Gateway>()
            .ok_or_else(|| Error::Internal("the metadata service is not running".into()))
    }

    fn pipeline(&self) -> Option<Arc<Pipeline>> {
        self.core.service::<Pipeline>()
    }

    /// An artist from MusicBrainz, with the list of its albums.
    pub async fn fetch_artist(&self, id: &str, mode: Mode) -> Result<Artist> {
        let (title, _) = self.gateway()?.title(MEDIA_TYPE, "musicbrainz", id, mode).await?;
        match title {
            mediarr_metadata::gateway::Title::Artist(artist) => Ok(*artist),
            _ => Err(Error::Internal(
                "the metadata service answered with something that is not an artist".into(),
            )),
        }
    }

    /// An album from MusicBrainz, with its releases and their tracks.
    pub async fn fetch_album(&self, id: &str, mode: Mode) -> Result<Album> {
        let (album, _) = self.gateway()?.album(MEDIA_TYPE, "musicbrainz", id, mode).await?;
        Ok(album)
    }

    /// An artist of the library, in full.
    pub async fn detail(&self, title_id: i64) -> Result<TitleDetail> {
        let detail = self.core.library().get_title(title_id).await?;
        if detail.title.media_type != MEDIA_TYPE {
            return Err(Error::invalid(format!("title {title_id} is not an artist")));
        }
        Ok(detail)
    }

    /// The artist and the album an album item belongs to.
    pub async fn album_detail(&self, album_id: i64) -> Result<(TitleDetail, Item)> {
        let owners = self.core.library().titles_of_items(&[album_id]).await?;
        let title_id = owners
            .first()
            .map(|(_, title, _)| *title)
            .ok_or_else(|| Error::not_found(format!("album {album_id}")))?;
        let detail = self.detail(title_id).await?;
        let album = detail
            .items
            .iter()
            .find(|i| i.id == album_id && i.kind == "album")
            .cloned()
            .ok_or_else(|| Error::not_found(format!("album {album_id}")))?;
        Ok((detail, album))
    }

    /// The folder name the naming settings give an artist.
    async fn folder_name(&self, artist: &Artist) -> Result<String> {
        let releases = self
            .core
            .service::<Releases>()
            .ok_or_else(|| Error::Internal("the release pipeline is not running".into()))?;
        let config = releases.naming(MEDIA_TYPE).await?;
        let title = Title {
            id: 0,
            media_type: MEDIA_TYPE.into(),
            foreign_id: data::foreign_id(artist).unwrap_or_default(),
            name: artist.name.clone(),
            sort_name: artist.sort_name.clone().unwrap_or_else(|| artist.name.to_lowercase()),
            year: None,
            overview: None,
            data: data::title_data(artist),
            added_at: Utc::now(),
            updated_at: Utc::now(),
            tags: Vec::new(),
            links: data::links_of(artist),
            versions: Vec::new(),
        };
        build_folder_name(mediarr_releases::ReleaseKind::Music, &config, &data::naming_title(&title))
            .map_err(|e| Error::invalid(format!("the folder name could not be built: {e}")))
    }

    /// The title of the library an artist is already in.
    async fn existing(&self, mbid: &str) -> Result<Option<i64>> {
        self.core.library().find_by_link(MEDIA_TYPE, "musicbrainz", mbid).await
    }

    /// The albums of an artist a metadata profile keeps.
    fn kept_albums<'a>(artist: &'a Artist, profile: &MetadataProfile, always: &[String]) -> Vec<&'a Album> {
        let mut seen = HashSet::new();
        artist
            .albums
            .iter()
            .filter(|album| {
                let id = data::foreign_of(&album.ids).unwrap_or_default();
                always.contains(&id)
                    || profile.keeps_album(album.kind.as_deref().unwrap_or("Other"), &album.secondary_types)
            })
            .filter(|album| seen.insert(data::foreign_of(&album.ids).unwrap_or_default()))
            .collect()
    }

    /// Adds an artist from MusicBrainz with the albums its metadata profile keeps; their
    /// releases and tracks follow in the refresh queued right after, when the albums are
    /// monitored as the options say and missing ones searched for.
    pub async fn add_artist(&self, request: AddFromSource) -> Result<TitleDetail> {
        self.add_with_albums(request, &[]).await
    }

    /// [`Self::add_artist`] with albums that are kept, whatever the metadata profile says of
    /// them, without being monitored for that.
    async fn add_with_albums(&self, request: AddFromSource, by_hand: &[String]) -> Result<TitleDetail> {
        self.core.events().allow_change()?;
        if request.media_type != MEDIA_TYPE {
            return Err(Error::invalid(format!("this adds artists, not {}", request.media_type)));
        }
        if !matches!(request.source.as_str(), "musicbrainz" | "mb") {
            return Err(Error::invalid("artists are added by their MusicBrainz id"));
        }
        let artist = self.fetch_artist(&request.id, Mode::Normal).await?;
        let mbid = data::foreign_of(&artist.ids).unwrap_or_else(|| request.id.clone());
        if let Some(existing) = self.existing(&mbid).await? {
            return Err(Error::Conflict(format!(
                "{} is already in the library (title {existing})",
                artist.name
            )));
        }
        let options = if request.options.is_object() { request.options.clone() } else { json!({}) };
        let monitor = MonitorType::of(&options);
        // 0 is the setting's own default, which a form sends when nobody chose another one.
        let profile = match data::int(&options, "metadataProfileId").filter(|id| *id != 0) {
            Some(id) => self.profiles.get(id).await?,
            None => self.profiles.default_profile().await?,
        };
        // Where an album and a single have the same title, the one the profile keeps is meant.
        let kept = Self::kept_albums(&artist, &profile, &[]);
        let known = kept.into_iter().chain(&artist.albums);
        let albums_to_monitor = named_albums(
            &options,
            known.filter_map(|a| data::foreign_of(&a.ids).map(|id| (id, a.title.as_str()))),
        );
        // A name the program makes itself may be another artist's; a second one of that name is
        // told apart by what MusicBrainz says of it. The folder stays reserved until the artist
        // is recorded.
        let mut reserved = None;
        let folder = match &request.folder {
            Some(folder) if !folder.trim().is_empty() => folder.trim().to_string(),
            _ => {
                let wanted = self.folder_name(&artist).await?;
                let free = self
                    .core
                    .library()
                    .free_folder(request.root_folder_id, &wanted, artist.disambiguation.as_deref())
                    .await?;
                let name = free.name();
                reserved = Some(free);
                name
            }
        };
        let descriptor = self.core.library().registry().require(MEDIA_TYPE)?.clone();
        let mut version_data = json!({});
        if let Some(object) = request.version_data.as_object() {
            for (key, value) in object {
                if descriptor.version_fields.iter().any(|f| &f.key == key) {
                    version_data[key] = value.clone();
                }
            }
        }
        if version_data.get("monitorNewItems").is_none() {
            let new_items = options
                .get("monitorNewItems")
                .and_then(Value::as_str)
                .and_then(NewItemMonitor::parse)
                .unwrap_or(
                    if albums_to_monitor.is_empty()
                        && options.get("monitor").and_then(Value::as_str) != Some("specificAlbum")
                    {
                        NewItemMonitor::All
                    } else {
                        NewItemMonitor::None
                    },
                );
            version_data["monitorNewItems"] = json!(new_items);
        }
        let mut title_data = data::title_data(&artist);
        title_data["metadataProfileId"] = json!(profile.id);
        title_data["addOptions"] = json!({
            "monitor": monitor,
            "albumsToMonitor": albums_to_monitor,
            "searchForMissingAlbums": request.search
                || options.get("searchForMissingAlbums").and_then(Value::as_bool).unwrap_or(false),
        });
        if let Some(method) = options.get("addMethod").and_then(Value::as_str) {
            title_data["addMethod"] = json!(method);
        }
        let named: Vec<String> = albums_to_monitor.iter().chain(by_hand).cloned().collect();
        let albums = Self::kept_albums(&artist, &profile, &named);
        let mut items: Vec<NewItem> = albums
            .iter()
            .map(|album| {
                let mut item = data::new_album(album, &[]);
                if named.iter().any(|id| Some(id) == item.foreign_id.as_ref()) {
                    item.data["addedManually"] = json!(true);
                }
                item
            })
            .collect();
        let held = self.held_by_merged(None, &artist, &items).await?;
        items.retain(|i| i.foreign_id.as_ref().is_none_or(|id| named.contains(id) || !held.contains(id)));
        let new = NewTitle {
            media_type: MEDIA_TYPE.into(),
            foreign_id: data::foreign_id(&artist).unwrap_or_else(|| format!("musicbrainz:{mbid}")),
            name: artist.name.clone(),
            sort_name: artist.sort_name.clone(),
            year: None,
            overview: artist.overview.clone(),
            data: title_data,
            items,
            versions: vec![NewVersion {
                name: request.version_name.clone().unwrap_or_else(|| descriptor.default_version_name.clone()),
                root_folder_id: request.root_folder_id,
                folder: Some(folder),
                profile_id: request.profile_id,
                monitored: request.monitored,
                data: version_data,
                tags: Vec::new(),
                detached_path: None,
            }],
            tags: request.tags.clone(),
            links: data::links_of(&artist),
        };
        let detail = self.core.library().add_title(new).await?;
        drop(reserved);
        let title_id = detail.title.id;
        tracing::info!(artist = %artist.name, title_id, albums = albums.len(), "added an artist");
        if let Some(version) = detail.title.versions.first() {
            self.apply_monitoring(title_id, version.id, monitor, &albums_to_monitor).await?;
        }
        let detail = self.core.library().get_title(title_id).await?;
        let info =
            mediarr_import::announce::title_info(&self.core, &detail.title, detail.title.versions.first())
                .await;
        self.core.events().announce(Body::TitleAdded { title: info });
        if let Err(error) = self.core.apply_auto_tags(&[title_id]).await {
            tracing::debug!(%error, "auto tags could not be applied to an added artist");
        }
        self.core
            .commands()
            .push(
                commands::REFRESH_ARTIST,
                json!({ "artistId": title_id, "isNewArtist": true }),
                Priority::High,
                Trigger::System,
            )
            .await?;
        Ok(detail)
    }

    /// Adds one album: to its artist when the artist is in the library, else with the
    /// artist, monitoring at most that album.
    pub async fn add_album(&self, request: AddAlbum) -> Result<TitleDetail> {
        self.core.events().allow_change()?;
        let album = self.fetch_album(&request.album_mbid, Mode::Normal).await?;
        let album_mbid = data::foreign_of(&album.ids).unwrap_or_else(|| request.album_mbid.clone());
        let artist_mbid = album
            .artists
            .iter()
            .find_map(|a| data::foreign_of(&a.ids))
            .ok_or_else(|| Error::invalid(format!("MusicBrainz names no artist for {}", album.title)))?;
        if let Some(title_id) = self.existing(&artist_mbid).await? {
            let detail = self.detail(title_id).await?;
            let album_id = match detail
                .items
                .iter()
                .find(|i| i.kind == "album" && i.foreign_id.as_deref() == Some(album_mbid.as_str()))
            {
                Some(found) => found.id,
                None => {
                    let mut item = data::new_album(&album, &[]);
                    item.data["addedManually"] = json!(true);
                    self.core.library().add_items(title_id, None, vec![item]).await?[0]
                }
            };
            for version in &detail.title.versions {
                self.core
                    .library()
                    .set_items_monitored(version.id, &[album_id], request.monitored, true)
                    .await?;
            }
            self.refresh_album(title_id, album_id, false).await?;
            if request.search && request.monitored {
                self.core
                    .commands()
                    .push(
                        commands::ALBUM_SEARCH,
                        json!({ "albumIds": [album_id] }),
                        Priority::Normal,
                        Trigger::System,
                    )
                    .await?;
            }
            return self.core.library().get_title(title_id).await;
        }
        let root_folder_id = request
            .root_folder_id
            .ok_or_else(|| Error::invalid("the artist is not in the library yet: a root folder is needed"))?;
        let metadata_profile_id = match request.metadata_profile_id.filter(|id| *id != 0) {
            Some(id) => id,
            None => self.profiles.none_profile().await?.id,
        };
        let search = request.search && request.monitored;
        let to_monitor = if request.monitored { vec![album_mbid.clone()] } else { Vec::new() };
        let artist = AddFromSource {
            media_type: MEDIA_TYPE.into(),
            source: "musicbrainz".into(),
            id: artist_mbid,
            root_folder_id,
            profile_id: request.profile_id,
            monitored: true,
            version_data: json!({ "monitorNewItems": "none" }),
            version_name: None,
            folder: None,
            tags: request.tags,
            search,
            options: json!({
                "monitor": "none",
                "albumsToMonitor": to_monitor,
                "metadataProfileId": metadata_profile_id,
                "searchForMissingAlbums": search,
            }),
        };
        self.add_with_albums(artist, &[album_mbid]).await
    }

    /// The tracks that have a file in a version.
    async fn with_files(&self, version_id: i64) -> Result<HashSet<i64>> {
        Ok(self.core.files().of_version(version_id).await?.into_iter().flat_map(|f| f.item_ids).collect())
    }

    /// The albums that have a file in a version.
    fn albums_with_files(detail: &TitleDetail, tracks_with_files: &HashSet<i64>) -> HashSet<i64> {
        detail
            .items
            .iter()
            .filter(|i| i.kind == "track" && tracks_with_files.contains(&i.id))
            .filter_map(|t| data::album_of_track(detail, t).map(|(album, _)| album.id))
            .collect()
    }

    /// Sets which albums are monitored in a version (upstream's
    /// `AlbumMonitoredService.SetAlbumMonitoredStatus`). Albums named in `albums_to_monitor`
    /// (by MusicBrainz id) take the place of the option.
    pub async fn apply_monitoring(
        &self,
        title_id: i64,
        version_id: i64,
        monitor: MonitorType,
        albums_to_monitor: &[String],
    ) -> Result<()> {
        self.monitor_albums(title_id, version_id, monitor, albums_to_monitor, Which::All).await
    }

    async fn monitor_albums(
        &self,
        title_id: i64,
        version_id: i64,
        monitor: MonitorType,
        albums_to_monitor: &[String],
        which: Which<'_>,
    ) -> Result<()> {
        if monitor == MonitorType::Unknown && albums_to_monitor.is_empty() {
            return Ok(());
        }
        let detail = self.detail(title_id).await?;
        let albums = data::albums(&detail);
        let now = Utc::now();
        let with_files = Self::albums_with_files(&detail, &self.with_files(version_id).await?);
        let released = |album: &Item| data::release_date(album).is_some_and(|d| d <= now);
        let first = albums
            .iter()
            .filter(|a| data::release_date(a).is_some())
            .min_by_key(|a| data::release_date(a))
            .map(|a| a.id);
        let latest = albums
            .iter()
            .filter(|a| data::release_date(a).is_some())
            .max_by_key(|a| data::release_date(a))
            .map(|a| a.id);
        let wanted = |album: &Item, has_files: bool| {
            if !albums_to_monitor.is_empty() {
                return Some(album.foreign_id.as_ref().is_some_and(|f| albums_to_monitor.contains(f)));
            }
            match monitor {
                MonitorType::All => Some(true),
                // Upstream unmonitors what is out and leaves the rest as it was added.
                MonitorType::Future => Some(!has_files && !released(album)),
                MonitorType::Missing if has_files => Some(false),
                MonitorType::Missing => released(album).then_some(true),
                MonitorType::Existing if has_files => Some(true),
                MonitorType::Existing => released(album).then_some(false),
                MonitorType::Latest => Some(Some(album.id) == latest),
                MonitorType::First => Some(Some(album.id) == first),
                MonitorType::None => Some(false),
                MonitorType::Unknown => None,
            }
        };
        let mut on = Vec::new();
        let mut off = Vec::new();
        for album in &albums {
            let meant = match which {
                Which::All => true,
                Which::These(ids) => ids.contains(&album.id),
                Which::Untouched => wanted(album, false)
                    .is_none_or(|at_first| at_first == album.monitored_in.contains(&version_id)),
            };
            if !meant {
                continue;
            }
            match wanted(album, with_files.contains(&album.id)) {
                Some(true) => on.push(album.id),
                Some(false) => off.push(album.id),
                None => {}
            }
        }
        let library = self.core.library();
        if !on.is_empty() {
            library.set_items_monitored(version_id, &on, true, true).await?;
        }
        if !off.is_empty() {
            library.set_items_monitored(version_id, &off, false, true).await?;
        }
        Ok(())
    }

    /// Reads an artist from MusicBrainz again with the list of its albums, and the albums
    /// that are due with their releases and tracks (upstream's `RefreshArtistService`). A
    /// newly added artist then gets the monitoring and search it was added with.
    pub async fn refresh(&self, title_id: i64, trigger: Trigger, force_albums: bool) -> Result<Title> {
        if trigger == Trigger::Manual {
            self.end_covers_rest();
        }
        self.refresh_until(title_id, trigger, force_albums, &|| false).await
    }

    /// [`Self::refresh`] that reads no further album when `stop` says so. What the artist was
    /// added with then waits for the next refresh.
    pub(crate) async fn refresh_until(
        &self,
        title_id: i64,
        trigger: Trigger,
        force_albums: bool,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Title> {
        let before = retag::wanted_now(&self.core, title_id).await?;
        let refreshed = self.read_artist(title_id, trigger, force_albums, stop).await;
        // Also after a failure half way: what was read by then is in the library.
        retag::sync(&self.core, title_id, before).await;
        refreshed
    }

    async fn read_artist(
        &self,
        title_id: i64,
        trigger: Trigger,
        force_albums: bool,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<Title> {
        let mbid = data::artist_mbid(&self.detail(title_id).await?.title)
            .ok_or_else(|| Error::invalid("the artist has no MusicBrainz id"))?;
        let fetched = self.fetch_artist(&mbid, Mode::Refresh).await;
        let pictures = match &fetched {
            Ok(artist) if data::stored_images(&data::title_data(artist)).is_empty() => {
                self.pictures(Scope::Title, &mbid).await
            }
            _ => None,
        };
        // Read after all that was waited for: a metadata profile chosen meanwhile is kept.
        let detail = self.detail(title_id).await?;
        let title = &detail.title;
        let artist = match fetched {
            Ok(artist) => artist,
            Err(Error::NotFound(what)) => {
                if data::text(&title.data, "status").as_deref() != Some("deleted") {
                    let mut kept = title.data.clone();
                    kept["status"] = json!("deleted");
                    self.core
                        .library()
                        .update_title(title_id, TitleChange { data: Some(kept), ..Default::default() })
                        .await?;
                }
                return Err(Error::NotFound(what));
            }
            Err(other) => return Err(other),
        };
        if let Some(now) = data::foreign_of(&artist.ids)
            && let Some((first, other)) = data::known_as(&self.core, &now).await?.first()
            && *first != title_id
        {
            self.note_merged(title_id, &now).await?;
            return Err(Error::conflict(format!(
                "MusicBrainz merged {} into {other}, which is in the library too; it stays as it is until one of the two is deleted",
                title.name
            )));
        }
        let mut new_data = data::title_data(&artist);
        if let Some(images) = pictures {
            new_data["images"] = json!(images);
        }
        keep_images(&mut new_data, &title.data);
        new_data["lastInfoSync"] = json!(now_text());
        if let (Some(object), Some(old)) = (new_data.as_object_mut(), title.data.as_object()) {
            for (key, value) in old {
                if (!object.contains_key(key) && key != data::MERGED_INTO)
                    || matches!(key.as_str(), "metadataProfileId" | "addOptions" | "addMethod")
                {
                    object.insert(key.clone(), value.clone());
                }
            }
        }
        let change = TitleChange {
            name: Some(artist.name.clone()),
            sort_name: artist.sort_name.clone(),
            year: None,
            overview: Some(artist.overview.clone()),
            data: Some(new_data),
            links: Some(data::links_of(&artist)),
        };
        self.core.library().update_title(title_id, change).await?;
        let outcome = self.albums_until(title_id, &artist, force_albums, stop).await?;
        self.show_newest_cover(title_id).await?;
        tracing::info!(
            artist = %artist.name,
            added = outcome.added,
            updated = outcome.updated,
            removed = outcome.removed,
            "refreshed an artist"
        );
        if stop() {
            return Ok(self.core.library().get_title(title_id).await?.title);
        }
        let settings = self.core.settings().get::<mediarr_core::media_settings::MediaManagementSettings>();
        use mediarr_core::media_settings::RescanAfterRefresh;
        let pending =
            self.detail(title_id).await?.title.data.get("addOptions").cloned().filter(Value::is_object);
        let rescan = pending.is_some()
            || match settings.rescan_after_refresh {
                RescanAfterRefresh::Always => true,
                RescanAfterRefresh::AfterManual => trigger == Trigger::Manual,
                RescanAfterRefresh::Never => false,
            };
        if let Some(pipeline) = self.pipeline()
            && let Err(error) = pipeline.follow_folder_names(title_id).await
        {
            tracing::warn!(%error, "the folder of a refreshed artist could not be renamed");
        }
        if rescan && let Some(pipeline) = self.pipeline() {
            match pipeline.rescan_title(title_id).await {
                Ok(_) => {}
                // Its files are being worked on. The artist is read all the same; what it was
                // added with waits for a refresh whose scan says which albums have files.
                Err(Error::Conflict(why)) => {
                    tracing::warn!(artist = %artist.name, %why, "a refreshed artist could not be scanned");
                    return Ok(self.core.library().get_title(title_id).await?.title);
                }
                Err(error) => return Err(error),
            }
        } else if let Err(error) = self.core.apply_auto_tags(&[title_id]).await {
            tracing::debug!(%error, "auto tags could not be applied to a refreshed artist");
        }
        if let Some(options) = pending {
            self.finish_add(title_id, &options).await?;
        }
        Ok(self.core.library().get_title(title_id).await?.title)
    }

    /// Marks an artist that MusicBrainz merged into another one of the library, whose id is
    /// `mbid`. All else stays as it is: with the name and the albums of the other one, every album
    /// would be wanted and downloaded twice, and no release would count as either artist's. Which
    /// of the two goes is for a person to say, and `MergedArtistCheck` asks for it.
    async fn note_merged(&self, title_id: i64, mbid: &str) -> Result<()> {
        let title = self.detail(title_id).await?.title;
        if data::text(&title.data, data::MERGED_INTO).as_deref() == Some(mbid) {
            return Ok(());
        }
        let mut marked = title.data;
        marked[data::MERGED_INTO] = json!(mbid);
        let change = TitleChange { data: Some(marked), ..Default::default() };
        self.core.library().update_title(title_id, change).await?;
        Ok(())
    }

    /// Which of the albums new to an artist another artist of the library has, one that
    /// MusicBrainz merged into this one. Added here as well, they would be wanted a second time;
    /// they come with a later refresh, once the other artist is deleted.
    async fn held_by_merged(
        &self,
        title_id: Option<i64>,
        artist: &Artist,
        albums: &[NewItem],
    ) -> Result<HashSet<String>> {
        let mut held = HashSet::new();
        let Some(mbid) = data::foreign_of(&artist.ids) else { return Ok(held) };
        let albums: Vec<String> = albums.iter().filter_map(|a| a.foreign_id.clone()).collect();
        for (holder, albums) in data::holders(&self.core, title_id, &albums).await? {
            // Deleted since it was found.
            let Ok(other) = self.detail(holder).await else { continue };
            let merged = match data::text(&other.title.data, data::MERGED_INTO) {
                Some(into) => into == mbid,
                // Its own refresh may be days away. Mostly the two made the album together.
                None => match data::artist_mbid(&other.title) {
                    Some(id) if id != mbid => match self.fetch_artist(&id, Mode::Refresh).await {
                        Ok(now) => data::foreign_of(&now.ids).as_ref() == Some(&mbid),
                        Err(_) => false,
                    },
                    same => same.is_some(),
                },
            };
            if merged {
                tracing::warn!(
                    artist = %artist.name,
                    merged = %other.title.name,
                    albums = albums.len(),
                    "albums were not added: an artist that MusicBrainz merged into this one has them; delete one of the two artists"
                );
                self.note_merged(holder, &mbid).await?;
                held.extend(albums);
            }
        }
        Ok(held)
    }

    /// The pictures the providers have of an artist or album; nothing when they could not be
    /// asked.
    async fn pictures(&self, scope: Scope, mbid: &str) -> Option<Vec<Value>> {
        let gateway = self.gateway().ok()?;
        match gateway.artwork(MEDIA_TYPE, scope, "musicbrainz", mbid).await {
            Ok((images, _)) => Some(data::images_data(&images)),
            Err(error) => {
                tracing::debug!(%mbid, %error, "no provider of pictures answered");
                None
            }
        }
    }

    /// The pictures of an album. After nobody answered for several in a row, no more are asked
    /// for during ten minutes: an artist can have hundreds of albums, and each would wait for the
    /// timeout.
    async fn covers(&self, mbid: &str) -> Covers {
        if self.covers_rest() {
            return Covers::Skipped;
        }
        let found = self.pictures(Scope::Item, mbid).await;
        let mut source = self.cover_source.lock().unwrap_or_else(PoisonError::into_inner);
        match found {
            Some(images) => {
                *source = CoverSource::default();
                Covers::Found(images)
            }
            None => {
                source.unanswered += 1;
                if source.unanswered >= UNANSWERED_COVERS {
                    let rest_until = Some(Utc::now() + Duration::minutes(10));
                    *source = CoverSource { unanswered: 0, rest_until };
                }
                Covers::Unanswered
            }
        }
    }

    /// Whether no covers are asked for at the moment.
    fn covers_rest(&self) -> bool {
        let source = self.cover_source.lock().unwrap_or_else(PoisonError::into_inner);
        source.rest_until.is_some_and(|until| Utc::now() < until)
    }

    /// Has covers asked for again at once: for a refresh a person starts.
    pub(crate) fn end_covers_rest(&self) {
        *self.cover_source.lock().unwrap_or_else(PoisonError::into_inner) = CoverSource::default();
    }

    /// Shows an artist nobody has a picture of with the cover of its newest album, a studio
    /// album when one has a cover.
    async fn show_newest_cover(&self, title_id: i64) -> Result<()> {
        let detail = self.detail(title_id).await?;
        let old = &detail.title.data;
        let mut images: Vec<Value> = data::stored_images(old)
            .iter()
            .filter(|i| i.get("kind").and_then(Value::as_str) != Some("cover"))
            .cloned()
            .collect();
        if data::image_of(old, &["poster", "thumb"]).is_none() {
            let studio = |album: &Item| {
                data::text(&album.data, "albumType").as_deref() == Some("Album")
                    && data::strings(&album.data, "secondaryTypes").is_empty()
            };
            let newest = data::albums(&detail)
                .into_iter()
                .filter_map(|album| Some((album, data::image_of(&album.data, &["cover"])?)))
                .max_by_key(|(album, _)| (studio(album), data::release_date(album)));
            images.extend(newest.map(|(_, cover)| cover.clone()));
        }
        if images != data::stored_images(old) {
            let mut kept = old.clone();
            kept["images"] = json!(images);
            let change = TitleChange { data: Some(kept), ..Default::default() };
            self.core.library().update_title(title_id, change).await?;
        }
        Ok(())
    }

    /// What an artist was added with, once its albums are known and its folder scanned
    /// (upstream's `ArtistScannedHandler`).
    async fn finish_add(&self, title_id: i64, options: &Value) -> Result<()> {
        let detail = self.detail(title_id).await?;
        let (monitor, named) = added_with(&detail, options);
        for version in &detail.title.versions {
            self.monitor_albums(title_id, version.id, monitor, &named, Which::Untouched).await?;
        }
        let mut kept = detail.title.data.clone();
        if let Some(object) = kept.as_object_mut() {
            object.remove("addOptions");
        }
        self.core
            .library()
            .update_title(title_id, TitleChange { data: Some(kept), ..Default::default() })
            .await?;
        let search = options.get("searchForMissingAlbums").and_then(Value::as_bool).unwrap_or(false);
        if search && detail.title.versions.iter().any(|v| v.monitored) {
            self.core
                .commands()
                .push(
                    commands::MISSING_ALBUM_SEARCH,
                    json!({ "artistId": title_id }),
                    Priority::Normal,
                    Trigger::System,
                )
                .await?;
        }
        Ok(())
    }

    /// Brings the albums of an artist in line with MusicBrainz and its metadata profile: new
    /// ones added and monitored as each version's new-album choice says, those gone or no
    /// longer kept removed unless they have files or were added by hand, and every album
    /// that is due refreshed with its releases.
    pub async fn refresh_albums(&self, title_id: i64, artist: &Artist, force: bool) -> Result<AlbumRefresh> {
        self.albums_until(title_id, artist, force, &|| false).await
    }

    async fn albums_until(
        &self,
        title_id: i64,
        artist: &Artist,
        force: bool,
        stop: &(dyn Fn() -> bool + Sync),
    ) -> Result<AlbumRefresh> {
        let library = self.core.library();
        // Before anything is added or removed: an album no longer listed may have been merged
        // into one that is.
        let listed: HashSet<String> = artist.albums.iter().filter_map(|a| data::foreign_of(&a.ids)).collect();
        let unanswered = self.follow_merges(title_id, &listed).await?;
        let detail = self.detail(title_id).await?;
        let profile = self.profiles.of_title(&detail.title).await?;
        let excluded = self.excluded_albums().await;
        let manual: Vec<String> = data::albums(&detail)
            .iter()
            .filter(|a| data::flag(&a.data, "addedManually") == Some(true))
            .filter_map(|a| a.foreign_id.clone())
            .collect();
        let remote: Vec<&Album> = Self::kept_albums(artist, &profile, &manual)
            .into_iter()
            .filter(|a| !data::foreign_of(&a.ids).is_some_and(|id| excluded.contains(&id)))
            .collect();
        let mut outcome = AlbumRefresh::default();
        let existing = data::albums(&detail);
        let newest_existing = existing.iter().filter_map(|a| data::release_date(a)).max();
        let by_foreign: HashMap<String, &Item> =
            existing.iter().filter_map(|a| a.foreign_id.clone().map(|f| (f, *a))).collect();
        let mut changes = Vec::new();
        let mut added = Vec::new();
        let mut seen = HashSet::new();
        for album in &remote {
            let Some(foreign) = data::foreign_of(&album.ids) else { continue };
            seen.insert(foreign.clone());
            match by_foreign.get(&foreign) {
                Some(current) => {
                    let mut new_data = data::album_data(album);
                    keep_own(&mut new_data, &current.data);
                    keep_unlisted(&mut new_data, &current.data);
                    changes.push(ItemChange {
                        id: current.id,
                        name: Some(album.title.clone()),
                        data: Some(new_data),
                        ..Default::default()
                    });
                }
                None => added.push(data::new_album(album, &[])),
            }
        }
        outcome.updated = changes.len();
        library.update_items(title_id, &changes).await?;
        let held = self.held_by_merged(Some(title_id), artist, &added).await?;
        added.retain(|album| !album.foreign_id.as_ref().is_some_and(|id| held.contains(id)));
        let with_files: HashSet<i64> = {
            let mut tracks = HashSet::new();
            for version in &detail.title.versions {
                tracks.extend(self.with_files(version.id).await?);
            }
            Self::albums_with_files(&detail, &tracks)
        };
        let gone: Vec<i64> = existing
            .iter()
            .filter(|a| !a.foreign_id.as_ref().is_some_and(|f| seen.contains(f)))
            .filter(|a| !with_files.contains(&a.id) && data::flag(&a.data, "addedManually") != Some(true))
            .filter(|a| !unanswered.contains(&a.id))
            .map(|a| a.id)
            .collect();
        if !gone.is_empty() {
            outcome.removed = gone.len();
            library.remove_items(title_id, &gone).await?;
        }
        if !added.is_empty() {
            let dates: Vec<Option<DateTime<Utc>>> =
                added.iter().map(|a| data::moment(&a.data, "releaseDate")).collect();
            let ids = library.add_items(title_id, None, added).await?;
            outcome.added = ids.len();
            for version in &detail.title.versions {
                let rule = NewItemMonitor::of(&version.data);
                let mut on: Vec<i64> = Vec::new();
                let mut off: Vec<i64> = Vec::new();
                for (id, date) in ids.iter().zip(&dates) {
                    if version.monitored && rule.monitors(*date, newest_existing) {
                        on.push(*id);
                    } else {
                        off.push(*id);
                    }
                }
                if !on.is_empty() {
                    library.set_items_monitored(version.id, &on, true, true).await?;
                }
                if !off.is_empty() {
                    library.set_items_monitored(version.id, &off, false, true).await?;
                }
            }
            // Until the first refresh is over, what the artist was added with says it for these too.
            if let Some(options) = detail.title.data.get("addOptions").filter(|o| o.is_object()) {
                let (monitor, named) = added_with(&self.detail(title_id).await?, options);
                for version in &detail.title.versions {
                    self.monitor_albums(title_id, version.id, monitor, &named, Which::These(&ids)).await?;
                }
            }
        }
        // Every album that is due, with its releases.
        let detail = self.detail(title_id).await?;
        let now = Utc::now();
        let mut covers = Vec::new();
        let mut albums = data::albums(&detail);
        // Those nobody had an answer for last time come last, the longest ago first: an album that
        // never gets one must not stand in the way of the others.
        albums.sort_by_key(|a| data::moment(&a.data, "lastImageTry"));
        for album in albums {
            if stop() {
                break;
            }
            let fresh = !data::releases_of(&detail, album.id).is_empty();
            if !force && fresh && !should_refresh_album(album, now) {
                if data::moment(&album.data, "lastImageSync").is_none()
                    && let Some(mbid) = &album.foreign_id
                {
                    covers.push((album.id, self.covers(mbid).await));
                }
                continue;
            }
            if let Err(error) = self.read_album(title_id, album.id).await {
                tracing::warn!(album = %album.name, %error, "an album could not be refreshed");
            }
        }
        // The covers of albums that are not due and were never asked for, or without an answer.
        covers.retain(|(_, found)| !matches!(found, Covers::Skipped));
        if !covers.is_empty() {
            let detail = self.detail(title_id).await?;
            let mut changes = Vec::new();
            for (id, found) in covers {
                let Some(album) = detail.items.iter().find(|i| i.id == id) else { continue };
                let mut new_data = album.data.clone();
                put_covers(&mut new_data, found);
                changes.push(ItemChange { id, data: Some(new_data), ..Default::default() });
            }
            library.update_items(title_id, &changes).await?;
        }
        Ok(outcome)
    }

    /// Albums MusicBrainz no longer lists for the artist are asked for one by one: one merged
    /// into another answers with that one's id, which the library's album then takes. Returns
    /// the albums MusicBrainz could not be asked about, which are not to be removed.
    async fn follow_merges(&self, title_id: i64, listed: &HashSet<String>) -> Result<HashSet<i64>> {
        let detail = self.detail(title_id).await?;
        let mut unanswered = HashSet::new();
        for album in data::albums(&detail) {
            let Some(mbid) = album.foreign_id.as_ref().filter(|id| !listed.contains(*id)) else { continue };
            match self.fetch_album(mbid, Mode::Refresh).await {
                Ok(found) => {
                    if let Some(now) = data::foreign_of(&found.ids).filter(|now| now != mbid) {
                        self.merge_album(title_id, album.id, &now).await?;
                    }
                }
                Err(Error::NotFound(_)) => {}
                Err(error) => {
                    tracing::warn!(album = %album.name, %error, "an album no longer listed could not be looked up");
                    unanswered.insert(album.id);
                }
            }
        }
        Ok(unanswered)
    }

    /// Gives an album the id MusicBrainz now answers with for it (upstream's
    /// `RefreshAlbumService.MergeEntity`). When the artist already has an album with that id,
    /// the two become one: the releases, and with them their tracks and files, go to the one
    /// that stays. Returns the album that stays.
    async fn merge_album(&self, title_id: i64, album_id: i64, now: &str) -> Result<i64> {
        let library = self.core.library();
        let detail = self.detail(title_id).await?;
        // Gone since it was looked up: taken into another one.
        let Some(album) = detail.items.iter().find(|i| i.id == album_id && i.kind == "album") else {
            return Ok(album_id);
        };
        let twin = detail
            .items
            .iter()
            .find(|i| i.kind == "album" && i.id != album_id && i.foreign_id.as_deref() == Some(now));
        let (kept, other) = match twin {
            None => (album, None),
            Some(twin) => {
                // The one with more files stays, and its history with it.
                let mut files = HashSet::new();
                for version in &detail.title.versions {
                    files.extend(self.with_files(version.id).await?);
                }
                let weight = |album: &Item| {
                    let releases = data::releases_of(&detail, album.id);
                    let held = releases
                        .iter()
                        .flat_map(|r| data::tracks_of(&detail, r.id))
                        .filter(|t| files.contains(&t.id))
                        .count();
                    (held, !releases.is_empty())
                };
                if weight(twin) > weight(album) { (twin, Some(album)) } else { (album, Some(twin)) }
            }
        };
        let mut kept_data = kept.data.clone();
        if let Some(other) = other {
            let moved: Vec<ItemChange> = data::releases_of(&detail, other.id)
                .iter()
                .map(|r| ItemChange { id: r.id, parent_id: Some(kept.id), ..Default::default() })
                .collect();
            library.update_items(title_id, &moved).await?;
            for version in &detail.title.versions {
                if other.monitored_in.contains(&version.id) && !kept.monitored_in.contains(&version.id) {
                    library.set_items_monitored(version.id, &[kept.id], true, true).await?;
                }
            }
            if data::flag(&other.data, "addedManually") == Some(true) {
                kept_data["addedManually"] = json!(true);
            }
            library.remove_items(title_id, &[other.id]).await?;
            tracing::info!(album = %kept.name, "MusicBrainz merged two albums of the library");
        }
        kept_data["mbId"] = json!(now);
        // Its releases are read again at the next chance.
        if let Some(object) = kept_data.as_object_mut() {
            object.remove("lastInfoSync");
        }
        let change = ItemChange {
            id: kept.id,
            foreign_id: Some(Some(now.to_string())),
            data: Some(kept_data),
            ..Default::default()
        };
        library.update_items(title_id, &[change]).await?;
        self.settle_release(title_id, kept.id).await?;
        Ok(kept.id)
    }

    /// The albums import lists are kept from adding, by MusicBrainz id.
    async fn excluded_albums(&self) -> HashSet<String> {
        let Some(lists) = self.core.service::<mediarr_importlists::ImportLists>() else {
            return HashSet::new();
        };
        match lists.exclusions().all(Some(MEDIA_TYPE)).await {
            // Exclusions keep the names of their identifiers in lower case.
            Ok(found) => found.into_iter().filter_map(|mut e| e.links.remove("musicbrainzalbum")).collect(),
            Err(_) => HashSet::new(),
        }
    }

    /// Reads an album from MusicBrainz again with its releases and their tracks (upstream's
    /// `RefreshAlbumService` and `RefreshAlbumReleaseService`). Releases the metadata profile
    /// does not keep are left out, as are those listed without tracks when others have them.
    /// One release of the album stays the wanted one in each version: the one that was, else
    /// the one with most files, then most tracks. `force` is for a person who asks for it: the
    /// cover is asked for although nobody answered for others just before.
    pub async fn refresh_album(&self, title_id: i64, album_id: i64, force: bool) -> Result<()> {
        if force {
            self.end_covers_rest();
        }
        let before = retag::wanted_now(&self.core, title_id).await?;
        let refreshed = self.read_album(title_id, album_id).await;
        retag::sync(&self.core, title_id, before).await;
        refreshed
    }

    async fn read_album(&self, title_id: i64, album_id: i64) -> Result<()> {
        let library = self.core.library();
        let detail = self.detail(title_id).await?;
        let find = |detail: &TitleDetail, id: i64| {
            detail
                .items
                .iter()
                .find(|i| i.id == id && i.kind == "album")
                .cloned()
                .ok_or_else(|| Error::not_found(format!("album {id}")))
        };
        let mbid = find(&detail, album_id)?
            .foreign_id
            .ok_or_else(|| Error::invalid("the album has no MusicBrainz id"))?;
        let (album, covers) = tokio::join!(self.fetch_album(&mbid, Mode::Refresh), self.covers(&mbid));
        let album = album?;
        let (album_id, detail) = match data::foreign_of(&album.ids).filter(|now| *now != mbid) {
            Some(now) => {
                let kept = self.merge_album(title_id, album_id, &now).await?;
                (kept, self.detail(title_id).await?)
            }
            None => (album_id, detail),
        };
        let album_item = &find(&detail, album_id)?;
        let profile = self.profiles.of_title(&detail.title).await?;
        let mut kept: Vec<&Release> =
            album.releases.iter().filter(|r| profile.keeps_release(r.status.as_deref())).collect();
        if kept.is_empty() && data::flag(&album_item.data, "addedManually") == Some(true) {
            // An album asked for by hand keeps every release.
            kept = album.releases.iter().collect();
        }
        // An announced or half entered release has no track list yet.
        let has_tracks = |release: &&Release| release.media.iter().any(|m| !m.tracks.is_empty());
        if kept.iter().any(has_tracks) {
            kept.retain(has_tracks);
        }
        let mut album_data = data::album_data(&album);
        keep_own(&mut album_data, &album_item.data);
        // Said to be read only once all of it is: a refresh that breaks off, also by the program
        // being stopped, is done again at the next one.
        if let Some(object) = album_data.as_object_mut() {
            object.remove("lastInfoSync");
        }
        put_covers(&mut album_data, covers);
        let change = ItemChange {
            id: album_id,
            name: Some(album.title.clone()),
            data: Some(album_data.clone()),
            ..Default::default()
        };
        library.update_items(title_id, &[change]).await?;
        match self.read_releases(title_id, &detail, album_item, &kept).await {
            Ok(true) => {
                album_data["lastInfoSync"] = json!(now_text());
                let change = ItemChange { id: album_id, data: Some(album_data), ..Default::default() };
                library.update_items(title_id, &[change]).await
            }
            // The album went with its releases.
            Ok(false) => Ok(()),
            Err(error) => {
                // What was changed by then is in the library, where the album must not stay
                // without a wanted release.
                if let Err(settling) = self.settle_release(title_id, album_id).await {
                    tracing::warn!(album = %album.title, error = %settling, "no release could be chosen for an album");
                }
                Err(error)
            }
        }
    }

    /// Brings the releases of an album in line with what MusicBrainz lists, of which `kept`
    /// are those the library takes, and chooses the wanted one. `false` when the album itself
    /// was removed, having no release left.
    async fn read_releases(
        &self,
        title_id: i64,
        detail: &TitleDetail,
        album_item: &Item,
        kept: &[&Release],
    ) -> Result<bool> {
        let library = self.core.library();
        let album_id = album_item.id;
        let tracks_with_files: HashSet<i64> = {
            let mut tracks = HashSet::new();
            for version in &detail.title.versions {
                tracks.extend(self.with_files(version.id).await?);
            }
            tracks
        };
        let current: Vec<&Item> = data::releases_of(detail, album_id);
        // Releases the album gets for the first time have none to stay with: the library has
        // only taken the first of them.
        let first_releases = current.is_empty();
        let by_foreign: HashMap<String, &Item> =
            current.iter().filter_map(|r| r.foreign_id.clone().map(|f| (f, *r))).collect();
        let mut seen = HashSet::new();
        let mut new_releases = Vec::new();
        let mut changes = ReleaseChanges::default();
        for release in kept {
            let Some(foreign) = data::foreign_of(&release.ids) else { continue };
            // Listed twice, it would be changed twice.
            if !seen.insert(foreign.clone()) {
                continue;
            }
            let item = match by_foreign.get(&foreign) {
                Some(item) => Some(*item),
                // MusicBrainz lists it here now and the library under another album: it comes
                // over with its tracks and files.
                None => {
                    let elsewhere = detail
                        .items
                        .iter()
                        .find(|i| i.kind == "release" && i.foreign_id.as_deref() == Some(foreign.as_str()));
                    if let Some(item) = elsewhere {
                        let change =
                            ItemChange { id: item.id, parent_id: Some(album_id), ..Default::default() };
                        library.update_items(title_id, &[change]).await?;
                        // At once: what follows may fail, and the other album must not stay
                        // without a wanted release.
                        if let Some(other) = item.parent_id {
                            self.settle_release(title_id, other).await?;
                        }
                    }
                    elsewhere
                }
            };
            match item {
                Some(item) => changes.add_release(detail, item, release),
                None => new_releases.push(data::new_release(release)),
            }
        }
        if !changes.gone.is_empty() {
            if changes.gone.iter().any(|t| tracks_with_files.contains(t)) {
                self.unlink_files(detail, &changes.gone).await?;
            }
            library.remove_items(title_id, &changes.gone).await?;
        }
        library.update_items(title_id, &changes.changed).await?;
        for (release, tracks) in changes.added {
            library.add_items(title_id, Some(release), tracks).await?;
        }
        // Releases gone: their files lose their tracks.
        let gone: Vec<&Item> = current
            .iter()
            .copied()
            .filter(|r| !r.foreign_id.as_ref().is_some_and(|f| seen.contains(f)))
            .collect();
        if !gone.is_empty() {
            let gone_tracks: Vec<i64> =
                gone.iter().flat_map(|r| data::tracks_of(detail, r.id)).map(|t| t.id).collect();
            self.unlink_files(detail, &gone_tracks).await?;
            let gone_ids: Vec<i64> = gone.iter().map(|r| r.id).collect();
            // The wanted release cannot be given up while it is the only one; new ones go in
            // first.
            if !new_releases.is_empty() {
                library.add_items(title_id, Some(album_id), std::mem::take(&mut new_releases)).await?;
            }
            library.remove_items(title_id, &gone_ids).await?;
        }
        if !new_releases.is_empty() {
            library.add_items(title_id, Some(album_id), new_releases).await?;
        }
        if kept.is_empty() && data::flag(&album_item.data, "addedManually") != Some(true) {
            // No release the profile keeps: the album goes unless it has files.
            let detail = self.detail(title_id).await?;
            let has_files = data::releases_of(&detail, album_id)
                .iter()
                .flat_map(|r| data::tracks_of(&detail, r.id))
                .any(|t| tracks_with_files.contains(&t.id));
            if !has_files {
                library.remove_items(title_id, &[album_id]).await?;
                return Ok(false);
            }
        }
        self.settle(title_id, album_id, first_releases).await?;
        Ok(true)
    }

    /// Makes one release of an album the wanted one in each version (upstream's
    /// `MonitorSingleRelease`), and has its tracks follow the album's monitoring.
    pub async fn settle_release(&self, title_id: i64, album_id: i64) -> Result<()> {
        self.settle(title_id, album_id, false).await
    }

    /// [`Self::settle_release`]; with `anew`, whichever release is wanted now does not count.
    async fn settle(&self, title_id: i64, album_id: i64, anew: bool) -> Result<()> {
        let library = self.core.library();
        let detail = self.detail(title_id).await?;
        let releases = data::releases_of(&detail, album_id);
        if releases.is_empty() {
            return Ok(());
        }
        let Some(album) = detail.items.iter().find(|i| i.id == album_id) else { return Ok(()) };
        for version in &detail.title.versions {
            let files = self.with_files(version.id).await?;
            // Releases that came from two albums can both be wanted: one of them stays so.
            let wanted: Vec<&Item> =
                releases.iter().copied().filter(|r| !anew && r.monitored_in.contains(&version.id)).collect();
            let current = (wanted.len() == 1).then(|| wanted[0]);
            let chosen = match current {
                Some(release) => release,
                // The first of those with most files, then most tracks.
                None => if wanted.is_empty() { &releases } else { &wanted }
                    .iter()
                    .min_by_key(|r| {
                        let tracks = data::tracks_of(&detail, r.id);
                        Reverse((tracks.iter().filter(|t| files.contains(&t.id)).count(), tracks.len()))
                    })
                    .copied()
                    .unwrap_or(releases[0]),
            };
            if current.is_none() {
                library.set_items_monitored(version.id, &[chosen.id], true, false).await?;
                let others: Vec<i64> = wanted
                    .iter()
                    .filter(|r| r.id != chosen.id)
                    .flat_map(|r| data::tracks_of(&detail, r.id))
                    .map(|t| t.id)
                    .collect();
                if !others.is_empty() {
                    library.set_items_monitored(version.id, &others, false, false).await?;
                }
            }
            let monitored = album.monitored_in.contains(&version.id);
            let tracks: Vec<i64> = data::tracks_of(&detail, chosen.id).iter().map(|t| t.id).collect();
            let out_of_step: Vec<i64> = tracks
                .iter()
                .copied()
                .filter(|t| {
                    detail
                        .items
                        .iter()
                        .find(|i| i.id == *t)
                        .is_some_and(|i| i.monitored_in.contains(&version.id) != monitored)
                })
                .collect();
            if !out_of_step.is_empty() {
                library.set_items_monitored(version.id, &out_of_step, monitored, false).await?;
            }
        }
        Ok(())
    }

    /// Takes tracks that are about to go out of the files that hold them; a file left with
    /// none is no longer the library's, though it stays on disk.
    async fn unlink_files(&self, detail: &TitleDetail, gone: &[i64]) -> Result<()> {
        let files = self.core.files().of_title(detail.title.id).await?;
        for file in files.into_iter().filter(|f| f.item_ids.iter().any(|i| gone.contains(i))) {
            let left: Vec<i64> = file.item_ids.iter().copied().filter(|i| !gone.contains(i)).collect();
            if left.is_empty() {
                let version = detail.title.versions.iter().find(|v| v.id == file.version_id);
                let title = mediarr_import::announce::title_info(&self.core, &detail.title, version).await;
                let info = mediarr_import::announce::file_info(&file, &[], None);
                let items = mediarr_import::announce::item_infos(&detail.items, &file.item_ids);
                self.core.files().remove(file.id).await?;
                self.core.events().announce(Body::FileDelete {
                    title,
                    items,
                    file: info,
                    reason: DeleteReason::NoLinkedEpisodes,
                });
            } else {
                let mut new = mediarr_core::files::MediaFiles::as_new(&file);
                new.item_ids = left;
                self.core.files().update(file.id, new).await?;
            }
        }
        Ok(())
    }

    /// Refreshes the artists that are due (upstream's `ShouldRefreshArtist`); all of them
    /// when `force` is set.
    pub async fn refresh_due(&self, force: bool, ctx: &CommandContext) -> Result<String> {
        let now = Utc::now();
        let mut refreshed = 0;
        let mut failed = 0;
        let stop = || ctx.is_cancelled();
        let titles = self.core.library().all_titles(MEDIA_TYPE).await?;
        for (index, title) in titles.iter().enumerate() {
            if stop() {
                break;
            }
            if index.is_multiple_of(10) {
                ctx.progress(format!("Refreshing artists ({index} of {} looked at)", titles.len())).await;
            }
            if !force && !self.should_refresh(title, now).await {
                continue;
            }
            match self.refresh_until(title.id, ctx.trigger, false, &stop).await {
                Ok(_) => refreshed += 1,
                Err(error) => {
                    failed += 1;
                    tracing::warn!(artist = %title.name, %error, "an artist could not be refreshed");
                }
            }
        }
        Ok(format!(
            "Refreshed {refreshed} artists{}",
            if failed > 0 { format!(", {failed} failed") } else { String::new() }
        ))
    }

    async fn should_refresh(&self, title: &Title, now: DateTime<Utc>) -> bool {
        let Some(synced) = data::moment(&title.data, "lastInfoSync") else { return true };
        if synced < now - Duration::days(30) {
            return true;
        }
        if synced >= now - Duration::hours(12) {
            return false;
        }
        if data::text(&title.data, "status").as_deref() != Some("ended") && synced < now - Duration::days(2) {
            return true;
        }
        let Ok(detail) = self.core.library().get_title(title.id).await else { return true };
        let albums = data::albums(&detail);
        if !self.covers_rest() && albums.iter().any(|a| awaits_covers(a, now)) {
            return true;
        }
        albums
            .iter()
            .filter_map(|a| data::release_date(a))
            .max()
            .is_some_and(|last| last > now - Duration::days(30))
    }

    /// Deletes an artist from the library.
    pub async fn delete(&self, title_id: i64, options: &DeleteOptions) -> Result<()> {
        self.core.events().allow_change()?;
        let deleted = self.delete_in_turn(title_id, options);
        // Nothing may be imported between the folders going and the artist going: it would lie
        // in a folder of no artist.
        match self.pipeline() {
            Some(pipeline) => pipeline.for_title(title_id, Work::Deleting, deleted).await,
            None => deleted.await,
        }
    }

    async fn delete_in_turn(&self, title_id: i64, options: &DeleteOptions) -> Result<()> {
        let detail = self.detail(title_id).await?;
        let info =
            mediarr_import::announce::title_info(&self.core, &detail.title, detail.title.versions.first())
                .await;
        let mut size = 0;
        for version in &detail.title.versions {
            size += self.core.files().of_version(version.id).await?.iter().map(|f| f.size).sum::<i64>();
        }
        if options.delete_files {
            let pipeline = self
                .pipeline()
                .ok_or_else(|| Error::Internal("the import pipeline is not running".into()))?;
            pipeline.delete_title_folders(title_id).await?;
        }
        if options.add_import_exclusion
            && let Some(lists) = self.core.service::<mediarr_importlists::ImportLists>()
        {
            lists
                .add_exclusion(MEDIA_TYPE, &detail.title.links, &detail.title.name, detail.title.year)
                .await?;
        }
        self.core.library().delete_title(title_id).await?;
        self.core.events().announce(Body::TitleDelete {
            title: info,
            deleted_files: options.delete_files,
            size,
        });
        tracing::info!(artist = %detail.title.name, files = options.delete_files, "deleted an artist");
        Ok(())
    }

    /// Deletes an album from the library (upstream's `DELETE album/{id}`): with its files
    /// when asked; it comes back at the next refresh unless excluded.
    pub async fn delete_album(&self, album_id: i64, options: &DeleteOptions) -> Result<()> {
        self.core.events().allow_change()?;
        let (detail, album) = self.album_detail(album_id).await?;
        let tracks: HashSet<i64> = data::releases_of(&detail, album_id)
            .iter()
            .flat_map(|r| data::tracks_of(&detail, r.id))
            .map(|t| t.id)
            .collect();
        let files: Vec<_> = self
            .core
            .files()
            .of_title(detail.title.id)
            .await?
            .into_iter()
            .filter(|f| f.item_ids.iter().any(|i| tracks.contains(i)))
            .collect();
        let size: i64 = files.iter().map(|f| f.size).sum();
        if options.delete_files {
            let pipeline = self
                .pipeline()
                .ok_or_else(|| Error::Internal("the import pipeline is not running".into()))?;
            for file in &files {
                pipeline.delete_file(file.id, DeleteReason::Manual).await?;
            }
        } else {
            let gone: Vec<i64> = tracks.iter().copied().collect();
            self.unlink_files(&detail, &gone).await?;
        }
        if options.add_import_exclusion
            && let Some(lists) = self.core.service::<mediarr_importlists::ImportLists>()
            && let Some(mbid) = &album.foreign_id
        {
            let ids = [("musicbrainzAlbum".to_string(), mbid.clone())].into_iter().collect();
            lists
                .add_exclusion(
                    MEDIA_TYPE,
                    &ids,
                    &album.name,
                    data::release_date(&album).map(|d| d.format("%Y").to_string().parse().unwrap_or(0)),
                )
                .await?;
        }
        self.core.library().remove_items(detail.title.id, &[album_id]).await?;
        let version = detail.title.versions.first();
        let title = mediarr_import::announce::title_info(&self.core, &detail.title, version).await;
        let items = mediarr_import::announce::item_infos(&detail.items, &[album_id]);
        self.core.events().announce(Body::ItemDelete {
            title,
            items,
            deleted_files: options.delete_files,
            size,
        });
        tracing::info!(album = %album.name, files = options.delete_files, "deleted an album");
        Ok(())
    }

    /// Refuses a version name that none of the artists has: it was mistyped.
    pub async fn check_version(&self, title_ids: &[i64], name: &str) -> Result<()> {
        let titles = self.core.library().titles(title_ids).await?;
        if titles.iter().flat_map(|t| &t.versions).any(|v| same_name(&v.name, name)) {
            return Ok(());
        }
        Err(Error::invalid(format!("no artist of the selection has a version named {name}")))
    }

    /// Changes many artists at once. Everything that can be refused is refused before the first
    /// artist is changed; one that cannot be changed then does not keep the others from it, and
    /// the error names it.
    pub async fn edit(&self, change: EditorChange) -> Result<Vec<Title>> {
        self.core.events().allow_change()?;
        let root = self.check_change(&change).await?;
        let found = self.core.library().titles(&change.title_ids).await?;
        for id in &change.title_ids {
            match found.iter().find(|t| t.id == *id) {
                None => return Err(Error::not_found(format!("title {id}"))),
                Some(title) if title.media_type != MEDIA_TYPE => {
                    return Err(Error::invalid(format!("title {id} is not an artist")));
                }
                Some(_) => {}
            }
        }
        // Asked for one artist at a time, one without the version keeps its versions as they
        // are; whoever asks that way checks the name once, with check_version.
        if let Some(name) = &change.version
            && found.len() > 1
        {
            self.check_version(&change.title_ids, name).await?;
        }
        let ids: Vec<i64> = found.iter().map(|t| t.id).collect();
        // Moving the files may take hours, longer than anybody waits for an answer: a command
        // does that once everything else is saved.
        let mut to_move = Vec::new();
        let mut changed = Vec::new();
        let mut failed = Vec::new();
        let mut stopped = None;
        for some in ids.chunks(CHANGED_AT_ONCE) {
            match self.edit_some(some, &change, root.as_ref(), &mut failed).await {
                Ok((done, moves)) => {
                    changed.extend(done);
                    to_move.extend(moves);
                }
                // Those before are changed, and their folders are still to move.
                Err(error) => {
                    stopped = Some(error);
                    break;
                }
            }
        }
        if let Some(root) = root.filter(|_| !to_move.is_empty()) {
            let body = json!({ "destinationRootFolder": root.path, "moveFiles": true, "artist": to_move });
            self.core
                .commands()
                .push(commands::BULK_MOVE_ARTIST, body, Priority::Normal, Trigger::Manual)
                .await?;
        }
        if let Some(error) = stopped {
            return Err(error);
        }
        match failed.pop() {
            None => self.core.library().titles(&changed).await,
            Some((_, error)) if ids.len() == 1 => Err(error),
            Some(last) => {
                failed.push(last);
                Err(Error::Conflict(format!(
                    "Changed {} of {}. Not changed: {}",
                    changed.len(),
                    ids.len(),
                    named(&failed)
                )))
            }
        }
    }

    /// Refuses a change that asks for something that does not exist or makes no sense, and
    /// gives the root folder it names.
    async fn check_change(&self, change: &EditorChange) -> Result<Option<RootFolder>> {
        if let Some(id) = change.metadata_profile_id {
            self.profiles.get(id).await?;
        }
        if change.version.is_some() && change.all_versions {
            return Err(Error::invalid("name one version or choose all of them, not both"));
        }
        if let Some(tags) = &change.tags {
            match change.apply_tags.as_deref().unwrap_or("replace") {
                "add" | "replace" => {
                    let known = self.core.tags().list().await?;
                    if let Some(id) = tags.iter().find(|id| !known.iter().any(|t| t.id == **id)) {
                        return Err(Error::invalid(format!("tag {id} does not exist")));
                    }
                }
                "remove" => {}
                other => {
                    return Err(Error::invalid(format!(
                        "{other:?} is not a way to apply tags (add, remove, replace)"
                    )));
                }
            }
        }
        if let Some(id) = change.profile_id
            && let Some(releases) = self.core.service::<Releases>()
            && releases.quality_profile(id).await?.media_type != MEDIA_TYPE
        {
            return Err(Error::invalid("that quality profile is not for music"));
        }
        match change.root_folder_id {
            Some(id) => self.music_root(id).await.map(Some),
            None => Ok(None),
        }
    }

    /// Changes some artists of [`Self::edit`], all in a few writes. Gives those that are changed
    /// and the versions whose files are to move; `failed` gets those that cannot be changed, with
    /// the reason. They are read shortly before they are changed: tags are added to and taken from
    /// what an artist has at that moment.
    async fn edit_some(
        &self,
        ids: &[i64],
        change: &EditorChange,
        root: Option<&RootFolder>,
        failed: &mut Vec<(String, Error)>,
    ) -> Result<(Vec<i64>, Vec<Value>)> {
        let library = self.core.library();
        let mut titles = library.titles(ids).await?;
        let mut to_move = Vec::new();
        if let Some(root) = root {
            let mut placed = Vec::new();
            for title in titles {
                if change.move_files {
                    to_move.extend(
                        chosen_versions(&title, change)
                            .filter(|v| v.root_folder_id != Some(root.id))
                            .map(|v| json!({ "artistId": title.id, "versionId": v.id })),
                    );
                    placed.push(title.id);
                    continue;
                }
                match self.place_in(title.id, change, root).await {
                    Ok(()) => placed.push(title.id),
                    // The trouble of this one alone, such as a folder another artist uses, or
                    // files that are being moved.
                    Err(error @ (Error::Invalid(_) | Error::Conflict(_) | Error::NotFound(_))) => {
                        failed.push((title.name, error));
                    }
                    Err(error) => return Err(error),
                }
            }
            // Read again: others may have given artists tags while this waited for its turn.
            titles = library.titles(&placed).await?;
        }
        let mut versions = Vec::new();
        let mut tags = Vec::new();
        for title in &titles {
            let settings = VersionChange {
                monitored: change.monitored,
                profile_id: change.profile_id,
                data: change.monitor_new_items.map(|m| json!({ "monitorNewItems": m })),
                ..Default::default()
            };
            if settings != VersionChange::default() {
                versions.extend(chosen_versions(title, change).map(|v| (v.id, settings.clone())));
            }
            if change.version.is_none() && !change.all_versions && change.monitored == Some(false) {
                let off = VersionChange { monitored: Some(false), ..Default::default() };
                let default = chosen_versions(title, change).next().map(|v| v.id);
                let others = title.versions.iter().filter(|v| Some(v.id) != default);
                versions.extend(others.map(|v| (v.id, off.clone())));
            }
            if let Some(given) = &change.tags {
                let mut current = title.tags.clone();
                match change.apply_tags.as_deref() {
                    Some("add") => current.extend(given.iter().copied()),
                    Some("remove") => current.retain(|t| !given.contains(t)),
                    _ => current = given.clone(),
                }
                current.sort_unstable();
                current.dedup();
                tags.push((title.id, current));
            }
        }
        library.update_versions(&versions).await?;
        library.set_tags_of_many(&tags).await?;
        if let Some(profile) = change.metadata_profile_id {
            for title in &titles {
                self.set_metadata_profile(title.id, profile).await?;
            }
        }
        Ok((titles.into_iter().map(|t| t.id).collect(), to_move))
    }

    /// Records another root folder for the chosen versions of an artist, whose files are there
    /// already or stay behind. Only while nothing is being imported into the folder or moved.
    async fn place_in(&self, title_id: i64, change: &EditorChange, root: &RootFolder) -> Result<()> {
        let placing = async {
            let library = self.core.library();
            // Read here: the folders may have changed while it was someone else's turn.
            let title = library.titles(&[title_id]).await?.pop();
            let title = title.ok_or_else(|| Error::not_found(format!("title {title_id}")))?;
            let there = VersionChange { root_folder_id: Some(root.id), ..Default::default() };
            let versions: Vec<_> = chosen_versions(&title, change)
                .filter(|v| v.root_folder_id != Some(root.id))
                .map(|v| (v.id, there.clone()))
                .collect();
            library.update_versions(&versions).await
        };
        match self.pipeline() {
            Some(pipeline) => pipeline.for_title(title_id, Work::Changing, placing).await,
            None => placing.await,
        }
    }

    async fn set_metadata_profile(&self, title_id: i64, profile: i64) -> Result<()> {
        let library = self.core.library();
        let Some(title) = library.titles(&[title_id]).await?.pop() else { return Ok(()) };
        if data::int(&title.data, "metadataProfileId") == Some(profile) {
            return Ok(());
        }
        let mut data = title.data;
        data["metadataProfileId"] = json!(profile);
        library.update_title(title_id, TitleChange { data: Some(data), ..Default::default() }).await?;
        Ok(())
    }

    /// The album studio: for each artist, its monitoring, its albums' and the option given.
    pub async fn album_studio(&self, studio: AlbumStudio) -> Result<Vec<Title>> {
        self.core.events().allow_change()?;
        let library = self.core.library();
        let mut out = Vec::new();
        for entry in &studio.artists {
            let detail = self.detail(entry.title_id).await?;
            let versions: Vec<i64> = detail
                .title
                .versions
                .iter()
                .filter(|v| entry.version_id.is_none_or(|id| id == v.id))
                .map(|v| v.id)
                .collect();
            if versions.is_empty() {
                return Err(Error::invalid(format!(
                    "version {:?} is not of artist {}",
                    entry.version_id, entry.title_id
                )));
            }
            let albums = data::albums(&detail);
            for album in &entry.albums {
                if !albums.iter().any(|a| a.id == album.album_id) {
                    return Err(Error::invalid(format!(
                        "{} has no album {}",
                        detail.title.name, album.album_id
                    )));
                }
            }
            for version_id in &versions {
                let data = studio.monitor_new_items.map(|m| json!({ "monitorNewItems": m }));
                if entry.monitored.is_some() || data.is_some() {
                    library
                        .update_version(
                            *version_id,
                            VersionChange { monitored: entry.monitored, data, ..Default::default() },
                        )
                        .await?;
                }
                for album in &entry.albums {
                    library
                        .set_items_monitored(*version_id, &[album.album_id], album.monitored, true)
                        .await?;
                }
                if let Some(monitor) = studio.monitor {
                    self.apply_monitoring(entry.title_id, *version_id, monitor, &[]).await?;
                }
            }
            for album in &entry.albums {
                self.settle_release(entry.title_id, album.album_id).await?;
            }
            out.push(library.get_title(entry.title_id).await?.title);
        }
        Ok(out)
    }

    /// Monitors or stops monitoring albums, of any artists.
    pub async fn set_albums_monitored(&self, change: &AlbumsMonitored) -> Result<()> {
        self.core.events().allow_change()?;
        let owners = self.core.library().titles_of_items(&change.album_ids).await?;
        let mut by_title: HashMap<i64, Vec<i64>> = HashMap::new();
        for (item, title, _) in owners {
            by_title.entry(title).or_default().push(item);
        }
        for (title_id, albums) in by_title {
            let detail = self.detail(title_id).await?;
            for version in
                detail.title.versions.iter().filter(|v| change.version_id.is_none_or(|id| id == v.id))
            {
                self.core.library().set_items_monitored(version.id, &albums, change.monitored, true).await?;
            }
            for album in albums {
                self.settle_release(title_id, album).await?;
            }
        }
        Ok(())
    }

    /// Changes an album: its monitoring, whether any release is good enough, the wanted
    /// release.
    pub async fn update_album(&self, album_id: i64, change: &AlbumChange) -> Result<Item> {
        self.core.events().allow_change()?;
        let (detail, album) = self.album_detail(album_id).await?;
        let title_id = detail.title.id;
        let versions: Vec<i64> = detail
            .title
            .versions
            .iter()
            .filter(|v| change.version_id.is_none_or(|id| id == v.id))
            .map(|v| v.id)
            .collect();
        if let Some(any) = change.any_release_ok {
            let mut data = album.data.clone();
            data["anyReleaseOk"] = json!(any);
            self.core
                .library()
                .update_items(
                    title_id,
                    &[ItemChange { id: album_id, data: Some(data), ..Default::default() }],
                )
                .await?;
        }
        if let Some(release_id) = change.release_id {
            if !data::releases_of(&detail, album_id).iter().any(|r| r.id == release_id) {
                return Err(Error::invalid(format!("release {release_id} is not of album {album_id}")));
            }
            // The tracks of the release that was wanted stop being monitored with it.
            for version in &versions {
                if let Some(old) =
                    data::monitored_release(&detail, album_id, *version).filter(|r| r.id != release_id)
                {
                    let tracks: Vec<i64> = data::tracks_of(&detail, old.id).iter().map(|t| t.id).collect();
                    if !tracks.is_empty() {
                        self.core.library().set_items_monitored(*version, &tracks, false, false).await?;
                    }
                }
                self.core.library().set_items_monitored(*version, &[release_id], true, false).await?;
            }
        }
        if let Some(monitored) = change.monitored {
            for version in &versions {
                self.core.library().set_items_monitored(*version, &[album_id], monitored, true).await?;
            }
        }
        self.settle_release(title_id, album_id).await?;
        let detail = self.detail(title_id).await?;
        detail
            .items
            .into_iter()
            .find(|i| i.id == album_id)
            .ok_or_else(|| Error::not_found(format!("album {album_id}")))
    }

    /// The folders of a root folder no artist uses, not looked up yet: there at once, however
    /// many they are. [`Self::look_up_folders`] then finds the artists, a few folders at a time.
    pub async fn unmapped_folders(&self, root_folder_id: i64) -> Result<Vec<ImportCandidate>> {
        let root = of_music(self.core.root_folders().get(root_folder_id).await?)?;
        Ok(root
            .unmapped_folders
            .into_iter()
            .map(|f| ImportCandidate {
                name: f.name,
                path: f.path,
                matches: Vec::new(),
                existing_title_id: None,
            })
            .collect())
    }

    /// The artists that fit the names of folders of a root folder. MusicBrainz takes one
    /// request a second, so each folder costs that long. A folder it could not be asked about
    /// has no matches. When none of the others has any either, as when only one is looked up,
    /// it fails with the reason.
    pub async fn look_up_folders(
        &self,
        root_folder_id: i64,
        names: &[String],
    ) -> Result<Vec<ImportCandidate>> {
        let root = self.music_root(root_folder_id).await?;
        if let Some(name) = names.iter().find(|name| Path::new(name).file_name() != Some(name.as_ref())) {
            return Err(Error::invalid(format!("{name:?} is not the name of a folder")));
        }
        let gateway = self.gateway()?;
        let links = self.core.library().links_of(MEDIA_TYPE, "musicbrainz").await?;
        let mut waiting = names.iter().cloned().enumerate();
        let mut running = JoinSet::new();
        let mut found = Vec::new();
        loop {
            while running.len() < LOOKUPS_AT_ONCE
                && let Some((place, name)) = waiting.next()
            {
                let gateway = gateway.clone();
                running.spawn(async move { (place, artists_named(&gateway, &name).await, name) });
            }
            match running.join_next().await {
                Some(done) => found.push(done.map_err(|e| Error::Internal(e.to_string()))?),
                None => break,
            }
        }
        if !found.iter().any(|(_, matches, _)| matches!(matches, Ok(some) if !some.is_empty()))
            && let Some(failed) = found.iter().position(|(_, matches, _)| matches.is_err())
            && let (_, Err(error), _) = found.swap_remove(failed)
        {
            return Err(error);
        }
        found.sort_by_key(|(place, ..)| *place);
        Ok(found
            .into_iter()
            .map(|(_, matches, name)| {
                let matches = matches.unwrap_or_default();
                ImportCandidate {
                    path: Path::new(&root.path).join(&name).display().to_string(),
                    existing_title_id: matches
                        .first()
                        .and_then(|hit| hit.ids.get("musicbrainz"))
                        .and_then(|id| links.get(id).copied()),
                    name,
                    matches,
                }
            })
            .collect())
    }

    async fn music_root(&self, id: i64) -> Result<RootFolder> {
        of_music(self.core.root_folders().get_without_unmapped(id).await?)
    }

    /// The folders of a root folder no artist uses, each with the artists its name fits.
    pub async fn import_candidates(&self, root_folder_id: i64) -> Result<Vec<ImportCandidate>> {
        let names: Vec<String> =
            self.unmapped_folders(root_folder_id).await?.into_iter().map(|f| f.name).collect();
        self.look_up_folders(root_folder_id, &names).await
    }

    /// Takes in folders already on disk as artists of the library. One that fails does not stop
    /// the others; the error then says how many were added and why the rest were not.
    pub async fn import_existing(&self, folders: Vec<ImportExisting>) -> Result<Vec<TitleDetail>> {
        self.core.events().allow_change()?;
        let total = folders.len();
        let mut added = Vec::new();
        let mut failed = Vec::new();
        for folder in folders {
            let name = folder.folder.clone();
            match self.import_folder(folder).await {
                Ok(detail) => added.push(detail),
                Err(error) => failed.push((name, error)),
            }
        }
        match failed.pop() {
            None => Ok(added),
            Some((_, error)) if total == 1 => Err(error),
            Some(last) => {
                failed.push(last);
                Err(Error::Conflict(format!(
                    "Added {} of {total} folders. Not added: {}",
                    added.len(),
                    named(&failed)
                )))
            }
        }
    }

    async fn import_folder(&self, folder: ImportExisting) -> Result<TitleDetail> {
        let mut options = json!({ "monitor": folder.monitor, "addMethod": "import" });
        if let Some(profile) = folder.metadata_profile_id {
            options["metadataProfileId"] = json!(profile);
        }
        let request = AddFromSource {
            media_type: MEDIA_TYPE.into(),
            source: "musicbrainz".into(),
            id: folder.id,
            root_folder_id: folder.root_folder_id,
            profile_id: folder.profile_id,
            monitored: folder.monitored,
            version_data: json!({ "monitorNewItems": folder.monitor_new_items }),
            version_name: None,
            folder: Some(folder.folder),
            tags: folder.tags,
            search: folder.search || folder.search_for_missing_albums,
            options,
        };
        self.add_artist(request).await
    }
}

/// What a refresh changes of the releases of an album the library knows, gathered to be written
/// at once: every write reads all items of the artist, who may have thousands.
#[derive(Default)]
struct ReleaseChanges {
    changed: Vec<ItemChange>,
    /// Tracks the releases no longer have.
    gone: Vec<i64>,
    /// Tracks that are new, by the release they are of.
    added: Vec<(i64, Vec<NewItem>)>,
}

impl ReleaseChanges {
    /// Brings a release known to the library in line with MusicBrainz, its tracks matched by
    /// their id, else by their place.
    fn add_release(&mut self, detail: &TitleDetail, item: &Item, release: &Release) {
        self.changed.push(ItemChange {
            id: item.id,
            name: Some(release.title.clone()),
            data: Some(data::release_data(release)),
            ..Default::default()
        });
        let existing = data::tracks_of(detail, item.id);
        let by_foreign: HashMap<String, usize> = existing
            .iter()
            .enumerate()
            .filter_map(|(i, t)| t.foreign_id.as_ref().map(|f| (f.to_lowercase(), i)))
            .collect();
        let by_number: HashMap<i32, usize> =
            existing.iter().enumerate().filter_map(|(i, t)| t.number.map(|n| (n, i))).collect();
        let mut taken = HashSet::new();
        let mut added = Vec::new();
        for (absolute, medium, track) in data::release_tracks(release) {
            let foreign = data::foreign_of(&track.ids);
            let found = foreign
                .as_ref()
                .and_then(|f| by_foreign.get(&f.to_lowercase()))
                .copied()
                .filter(|i| !taken.contains(i))
                .or_else(|| by_number.get(&absolute).copied().filter(|i| !taken.contains(i)));
            match found {
                Some(index) => {
                    taken.insert(index);
                    let current = existing[index];
                    self.changed.push(ItemChange {
                        id: current.id,
                        number: (current.number != Some(absolute)).then_some(Some(absolute)),
                        name: Some(if track.title.trim().is_empty() {
                            format!("Track {absolute}")
                        } else {
                            track.title.clone()
                        }),
                        foreign_id: (current.foreign_id != foreign).then(|| foreign.clone()),
                        data: Some(data::track_data(track, medium, absolute)),
                        ..Default::default()
                    });
                }
                None => added.push(data::new_track(track, medium, absolute)),
            }
        }
        self.gone.extend(existing.iter().enumerate().filter(|(i, _)| !taken.contains(i)).map(|(_, t)| t.id));
        if !added.is_empty() {
            self.added.push((item.id, added));
        }
    }
}

/// Keeps what is the library's own in an item's data when MusicBrainz's is written over it.
fn keep_own(new: &mut Value, old: &Value) {
    for key in
        ["anyReleaseOk", "addedManually", "lastInfoSync", "lastImageSync", "lastImageTry", "lastSearchTime"]
    {
        if let Some(value) = old.get(key) {
            new[key] = value.clone();
        }
    }
    keep_images(new, old);
    if new.get("anyReleaseOk").is_none() {
        new["anyReleaseOk"] = json!(true);
    }
}

/// The list of an artist's albums says nothing of who an album is credited to or what it
/// links to; only the album itself does, which is not read at every refresh of the artist.
fn keep_unlisted(new: &mut Value, old: &Value) {
    for key in ["artistCredit", "artistMbIds", "links", "overview"] {
        let empty = new[key].is_null() || new[key].as_array().is_some_and(Vec::is_empty);
        if empty && let Some(value) = old.get(key) {
            new[key] = value.clone();
        }
    }
}

/// Keeps the stored pictures when there are no new ones.
fn keep_images(new: &mut Value, old: &Value) {
    if data::stored_images(new).is_empty() && !data::stored_images(old).is_empty() {
        new["images"] = old["images"].clone();
    }
}

/// Puts the pictures found into an album's data, with when they were asked for. Without an
/// answer the next refresh of the artist asks again.
fn put_covers(album: &mut Value, covers: Covers) {
    let Some(album) = album.as_object_mut() else { return };
    album.remove("lastImageSync");
    match covers {
        Covers::Found(images) => {
            if !images.is_empty() {
                album.insert("images".into(), json!(images));
            }
            album.insert("lastImageSync".into(), json!(now_text()));
            album.remove("lastImageTry");
        }
        Covers::Unanswered => {
            album.insert("lastImageTry".into(), json!(now_text()));
        }
        Covers::Skipped => {}
    }
}

/// Whether the pictures of an album are still to be asked for: nobody has been yet, because
/// nobody answered for the albums before it, or it is two days ago that nobody answered.
fn awaits_covers(album: &Item, now: DateTime<Utc>) -> bool {
    album.foreign_id.is_some()
        && data::moment(&album.data, "lastInfoSync").is_some()
        && data::moment(&album.data, "lastImageSync").is_none()
        && data::moment(&album.data, "lastImageTry").is_none_or(|tried| tried < now - Duration::days(2))
}

/// Upstream's `ShouldRefreshAlbum`.
fn should_refresh_album(album: &Item, now: DateTime<Utc>) -> bool {
    let Some(synced) = data::moment(&album.data, "lastInfoSync") else { return true };
    if synced < now - Duration::days(60) {
        return true;
    }
    if synced >= now - Duration::hours(12) {
        return false;
    }
    data::release_date(album).is_some_and(|d| d > now - Duration::days(30))
}

#[async_trait::async_trait]
impl mediarr_importlists::AlbumAdder for ArtistService {
    async fn add(&self, album_mbid: &str, search: bool) -> Result<()> {
        let album = self.fetch_album(album_mbid, Mode::Normal).await?;
        let current = data::foreign_of(&album.ids);
        let excluded = self.excluded_albums().await;
        if current.as_ref().is_some_and(|id| excluded.contains(id)) {
            // The list names it by an id that MusicBrainz merged into the one that is excluded.
            tracing::debug!(%album_mbid, album = %album.title, "an album of an import list is excluded by another id");
            return Ok(());
        }
        if let Some(artist) = album.artists.iter().find_map(|a| data::foreign_of(&a.ids))
            && let Some(title_id) = self.existing(&artist).await?
            && data::albums(&self.detail(title_id).await?).iter().any(|a| a.foreign_id == current)
        {
            // The list names it by an id that MusicBrainz merged into this one. Whether it is
            // monitored has been decided, and is not decided again each time the list is read.
            tracing::debug!(%album_mbid, album = %album.title, "an album of an import list is in the library by another id");
            return Ok(());
        }
        let wanted = AddAlbum {
            album_mbid: album_mbid.to_string(),
            monitored: true,
            search,
            root_folder_id: None,
            profile_id: None,
            metadata_profile_id: None,
            tags: Vec::new(),
        };
        self.add_album(wanted).await.map(|_| ())
    }
}

#[async_trait::async_trait]
impl TitleAdder for ArtistService {
    async fn add(&self, request: AddFromSource) -> Result<TitleDetail> {
        self.add_artist(request).await
    }
}
