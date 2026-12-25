//! The library: titles, the items they consist of, and the versions tracked of each title.
//!
//! A title can be tracked in several versions at once, for example a 1080p copy and a 4K copy
//! of the same movie. Each version has its own profile, folder, settings, tags and monitored
//! state, and each item of the title (a season, an episode, a track) is monitored per version.
//!
//! The rules the model keeps, whatever arrives and however many requests arrive at once:
//!
//! - a title has at least one version;
//! - every item of a title has a state in every version of the title;
//! - no two versions of a title have the same name (in any case), and no two versions
//!   anywhere the same folder;
//! - no two items of one kind below the same parent have the same number, and no two items
//!   of a title the same foreign id;
//! - no two titles of a media type have the same foreign id (in any case);
//! - of the items of an exclusive kind below one parent (the releases of an album), exactly
//!   one is the monitored one in each version.
//!
//! Each change runs through [`mediarr_db::Db::write`], which keeps what a change read true
//! until it has written, on both database engines.

use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};
use std::path::Path;

use chrono::{DateTime, Utc};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::{Expr, ExprTrait, LikeExpr, Query, SubQueryStatement};
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, ConnectionTrait, DatabaseTransaction, EntityTrait, ModelTrait, Order,
    PaginatorTrait, QueryFilter, QueryOrder, QuerySelect, sea_query::NullOrdering,
};
use tokio::task::JoinSet;

use super::folders::{NAME_BYTES, Promises, candidates, fitting, name_length, names_used, refusal};
use super::{MediaModule, MediaRegistry, MediaTypeDescriptor, fields};
use crate::entity::{
    item, media_file, root_folder, title, title_link, title_sort, title_version, version_item,
};
use crate::error::{Error, Result, unique_as_conflict};
use crate::events::{Action, EventBus};
use crate::folders::{Folders, Relation};
pub use crate::paging::Page;
use crate::paging::Paging;
use crate::tags::Tags;
use crate::text;

/// Resource kind under which titles carry tags.
pub const TAG_KIND: &str = "title";
/// Resource kind under which versions carry tags of their own.
pub const VERSION_TAG_KIND: &str = "version";

/// The most characters the name of a title or of an item can have.
pub const NAME_MAX: usize = 500;
/// The most characters a foreign id can have.
pub const FOREIGN_ID_MAX: usize = 190;
/// The most characters the name of a version can have.
pub const VERSION_NAME_MAX: usize = 100;
/// The most characters the path of a version can have.
pub const PATH_MAX: usize = 1500;

/// What decides which quality profiles a version can have. The release pipeline provides
/// it; until it is set, versions have no profile and giving one is refused.
#[async_trait::async_trait]
pub trait VersionProfiles: std::fmt::Debug + Send + Sync + 'static {
    /// Refuses a profile that a version of the media type cannot have, as part of the
    /// transaction that stores the version.
    async fn check(&self, txn: &DatabaseTransaction, media_type: &str, profile_id: i64) -> Result<()>;

    /// The profile a new version of the media type gets when none is given.
    async fn default_profile(&self, txn: &DatabaseTransaction, media_type: &str) -> Result<Option<i64>>;
}

type ProfileHook = std::sync::Arc<std::sync::RwLock<Option<std::sync::Arc<dyn VersionProfiles>>>>;

/// A title to add from what a metadata provider knows of it: the "add" of every media type,
/// which import lists, collections, requests and people use alike.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AddFromSource {
    pub media_type: String,
    /// The provider the identifier is of: `tmdb`, `imdb`, `tvdb`, `musicbrainz`.
    pub source: String,
    pub id: String,
    pub root_folder_id: i64,
    /// The quality profile of the first version; the media type's first when left out.
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default = "yes")]
    pub monitored: bool,
    /// Settings of the first version (`versionFields` of the media type).
    #[serde(default)]
    pub version_data: serde_json::Value,
    /// The name of the first version; the media type's usual one when left out.
    #[serde(default)]
    pub version_name: Option<String>,
    /// The folder inside the root folder; built from the naming settings when left out.
    #[serde(default)]
    pub folder: Option<String>,
    #[serde(default)]
    pub tags: Vec<i64>,
    /// Look for releases right after adding.
    #[serde(default)]
    pub search: bool,
    /// What else the media type takes when adding, such as what to monitor.
    #[serde(default)]
    pub options: serde_json::Value,
}

/// Adds titles of one media type from what its metadata providers know.
#[async_trait::async_trait]
pub trait TitleAdder: std::fmt::Debug + Send + Sync + 'static {
    async fn add(&self, request: AddFromSource) -> Result<TitleDetail>;
}

type AdderHook = std::sync::Arc<std::sync::RwLock<HashMap<String, std::sync::Arc<dyn TitleAdder>>>>;

/// The profile a version is stored with: the one given, checked, or else the default.
async fn resolve_profile(
    hook: &ProfileHook,
    txn: &DatabaseTransaction,
    media_type: &str,
    given: Option<i64>,
) -> Result<Option<i64>> {
    let profiles = hook.read().unwrap_or_else(|e| e.into_inner()).clone();
    match (profiles, given) {
        (Some(profiles), Some(id)) => {
            profiles.check(txn, media_type, id).await?;
            Ok(Some(id))
        }
        (Some(profiles), None) => profiles.default_profile(txn, media_type).await,
        (None, Some(_)) => {
            Err(Error::invalid("this media type has no quality profiles: leave profileId out"))
        }
        (None, None) => Ok(None),
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewTitle {
    pub media_type: String,
    /// The id the title has at its metadata source, at most 190 characters. Compared without
    /// regard to case.
    pub foreign_id: String,
    /// At most 500 characters.
    pub name: String,
    /// The name the title is sorted by. Derived from the name when left out.
    #[serde(default)]
    pub sort_name: Option<String>,
    #[schema(minimum = 1, maximum = 9999)]
    #[serde(default)]
    pub year: Option<i32>,
    /// At most 20000 characters.
    #[serde(default)]
    pub overview: Option<String>,
    /// What only this media type knows about the title. The fields the media type declares
    /// (`titleFields`) must be of their kinds.
    #[serde(default)]
    pub data: serde_json::Value,
    #[serde(default)]
    pub items: Vec<NewItem>,
    pub versions: Vec<NewVersion>,
    #[serde(default)]
    pub tags: Vec<i64>,
    /// The title's identifiers at metadata providers, by provider (`tmdb`, `imdb`, `tvdb`).
    #[serde(default)]
    pub links: BTreeMap<String, String>,
}

/// What can change of a title itself when its metadata is refreshed.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct TitleChange {
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default)]
    pub sort_name: Option<String>,
    /// Given as null, the year is taken away.
    #[serde(default, with = "crate::media::library::present")]
    #[schema(value_type = Option<i32>)]
    pub year: Option<Option<i32>>,
    #[serde(default, with = "crate::media::library::present")]
    #[schema(value_type = Option<String>)]
    pub overview: Option<Option<String>>,
    /// The whole data of the title, replacing what was stored.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    /// Identifiers to add or replace, by provider.
    #[serde(default)]
    pub links: Option<BTreeMap<String, String>>,
}

/// A field that may be left out, given as null, or given a value.
pub mod present {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        value: &Option<Option<T>>,
        s: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(inner) => inner.serialize(s),
            None => s.serialize_none(),
        }
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        d: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::<T>::deserialize(d).map(Some)
    }
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewItem {
    pub kind: String,
    /// Unique among the items of the same kind below the same parent.
    #[schema(minimum = 0)]
    #[serde(default)]
    pub number: Option<i32>,
    /// At most 500 characters. An item needs a name or a number.
    pub name: String,
    /// At most 190 characters; unique within the title, without regard to case.
    #[serde(default)]
    pub foreign_id: Option<String>,
    #[serde(default)]
    pub data: serde_json::Value,
    // Items nest; the description names the type again here instead of unfolding it forever.
    #[schema(no_recursion)]
    #[serde(default)]
    pub children: Vec<NewItem>,
}

/// A change to an item that is already there; what is left out stays as it is.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ItemChange {
    pub id: i64,
    /// Another parent, of the kind the item's parent has.
    #[serde(default)]
    pub parent_id: Option<i64>,
    /// Given as null, the number is taken away.
    #[serde(default, with = "crate::media::library::present")]
    #[schema(value_type = Option<i32>)]
    pub number: Option<Option<i32>>,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(default, with = "crate::media::library::present")]
    #[schema(value_type = Option<String>)]
    pub foreign_id: Option<Option<String>>,
    /// The whole data of the item, replacing what was stored.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct NewVersion {
    /// At most 100 characters; unique within the title, without regard to case.
    pub name: String,
    pub root_folder_id: i64,
    /// Folder name inside the root folder. Derived from the title when left out.
    #[serde(default)]
    pub folder: Option<String>,
    /// The quality profile of the version. The media type's first profile when left out.
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default = "yes")]
    pub monitored: bool,
    /// The settings of this version that its media type declares (`versionFields`). Those
    /// left out get their defaults.
    #[serde(default)]
    pub data: serde_json::Value,
    /// Tags of this version alone, besides the tags of its title.
    #[serde(default)]
    pub tags: Vec<i64>,
    /// Never from the API: the whole path of a version brought over from another install
    /// whose folder no root folder here contains, such as one on a disk this machine does not
    /// have. The version is kept without a root folder at that path (`root_folder_id` is not
    /// looked at), and gets its root folder when one that contains the path is added.
    #[serde(skip)]
    pub detached_path: Option<String>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct VersionChange {
    #[serde(default)]
    pub name: Option<String>,
    /// The root folder the version lives under from now on. Without `folder`, the version
    /// keeps its folder name and moves to this root folder.
    #[serde(default)]
    pub root_folder_id: Option<i64>,
    /// The folder of the version: a name inside the root folder, or a whole path, which must
    /// lie inside the root folder (the one given, else the one of this media type that
    /// contains the path).
    #[serde(default)]
    pub folder: Option<String>,
    /// The quality profile the version uses from now on.
    #[serde(default)]
    pub profile_id: Option<i64>,
    #[serde(default)]
    pub monitored: Option<bool>,
    /// Settings to change. Those given replace the stored ones of the same name; the others
    /// stay as they are.
    #[serde(default)]
    pub data: Option<serde_json::Value>,
    /// The tags the version carries from now on.
    #[serde(default)]
    pub tags: Option<Vec<i64>>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Version {
    pub id: i64,
    pub title_id: i64,
    pub name: String,
    pub position: i32,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub profile_id: Option<i64>,
    /// Null when the root folder was removed; it comes back when a root folder that contains
    /// the path is added again.
    #[schema(required = true)]
    pub root_folder_id: Option<i64>,
    pub path: String,
    pub monitored: bool,
    /// The settings of this version, every one its media type declares.
    pub data: serde_json::Value,
    /// Tags of this version alone.
    pub tags: Vec<i64>,
    pub added_at: DateTime<Utc>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Title {
    pub id: i64,
    pub media_type: String,
    pub foreign_id: String,
    pub name: String,
    pub sort_name: String,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub year: Option<i32>,
    #[schema(required = true)]
    pub overview: Option<String>,
    pub data: serde_json::Value,
    pub added_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
    pub tags: Vec<i64>,
    /// The title's identifiers at metadata providers, by provider.
    pub links: BTreeMap<String, String>,
    pub versions: Vec<Version>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct Item {
    pub id: i64,
    pub title_id: i64,
    // Written as null when there is none, never left out; the same goes for the other
    // optional fields here.
    #[schema(required = true)]
    pub parent_id: Option<i64>,
    pub kind: String,
    #[schema(required = true)]
    pub number: Option<i32>,
    pub name: String,
    #[schema(required = true)]
    pub foreign_id: Option<String>,
    pub data: serde_json::Value,
    /// Ids of the versions in which this item is monitored.
    pub monitored_in: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize, utoipa::ToSchema)]
#[serde(rename_all = "camelCase")]
pub struct TitleDetail {
    #[serde(flatten)]
    pub title: Title,
    pub items: Vec<Item>,
}

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize, utoipa::IntoParams)]
#[serde(default, rename_all = "camelCase")]
#[into_params(parameter_in = Query)]
pub struct ListQuery {
    /// Page to return, counted from 1; 0 counts as 1. There is no page above the maximum.
    #[param(maximum = 1_000_000_000_000u64)]
    #[serde(deserialize_with = "crate::paging::count")]
    pub page: u64,
    /// Titles per page. 0 counts as 1, and anything above 1000 as 1000.
    #[serde(deserialize_with = "crate::paging::count")]
    pub page_size: u64,
    /// One of the media type's sort keys (`sortKeys` of the media type): `name`, `added`,
    /// `year`, or `data.<key>` for a sortable field of the title's data. Titles without a
    /// value for the key come first, and last when descending.
    pub sort_by: String,
    pub descending: bool,
    /// Text the name must contain. Case, accents and punctuation make no difference.
    // An address has no way to say null: the parameter is given or it is not.
    #[param(value_type = String, required = false)]
    pub search: Option<String>,
    /// Only titles with a monitored version (`true`), or with none (`false`).
    #[param(value_type = bool, required = false)]
    pub monitored: Option<bool>,
    /// Only titles whose data has this value for a sortable field: `<key>:<value>`, such as
    /// `status:ended`.
    #[param(value_type = String, required = false)]
    pub filter: Option<String>,
}

impl Default for ListQuery {
    fn default() -> Self {
        Self {
            page: 1,
            page_size: 50,
            sort_by: "name".into(),
            descending: false,
            search: None,
            monitored: None,
            filter: None,
        }
    }
}

/// The name a title is sorted by when none is given: see [`text::sort_name`].
pub fn sort_name(name: &str) -> String {
    text::sort_name(name)
}

/// A folder name that is valid on every supported filesystem.
pub fn clean_folder_name(name: &str) -> String {
    let mut out = String::with_capacity(name.len());
    for c in name.chars() {
        match c {
            ':' => out.push_str(" -"),
            '/' | '\\' => out.push('+'),
            '*' | '?' | '"' | '<' | '>' | '|' => {}
            c if c.is_control() => {}
            c => out.push(c),
        }
    }
    let collapsed = out.split_whitespace().collect::<Vec<_>>().join(" ");
    let trimmed = collapsed.trim_matches(|c: char| c == '.' || c == ' ').to_string();
    if trimmed.is_empty() { "Unnamed".to_string() } else { trimmed }
}

pub(super) fn check_folder(folder: &str) -> Result<()> {
    let bad = folder.is_empty()
        || folder == "."
        || folder == ".."
        || folder.contains(['/', '\\', '\0'])
        || folder != folder.trim()
        || name_length(folder) > NAME_BYTES;
    if bad {
        return Err(Error::invalid(format!(
            "{folder:?} is not a usable folder name: it must be a single folder, not a path"
        )));
    }
    Ok(())
}

/// Refuses a folder that cannot be one below a root folder. It is the name of one folder, or
/// several with `/` between them, which a folder name format of several levels makes, such as
/// `H/Heat (1995)`.
pub(super) fn check_folder_below(folder: &str) -> Result<()> {
    if folder.split('/').any(|part| name_length(part) > NAME_BYTES) {
        return Err(Error::invalid(format!(
            "{folder:?} is too long for a folder name: file systems take at most {NAME_BYTES} bytes"
        )));
    }
    if is_whole_path(folder) || folder.split('/').any(|part| check_folder(part).is_err()) {
        return Err(Error::invalid(format!(
            "{folder:?} is not a usable folder name: it must name a folder inside the root folder"
        )));
    }
    Ok(())
}

pub(super) fn join(root: &str, folder: &str) -> String {
    let sep = if root.contains('\\') && !root.contains('/') { '\\' } else { '/' };
    let folder = folder.replace('/', &sep.to_string());
    format!("{}{sep}{folder}", root.trim_end_matches(['/', '\\']))
}

/// The folder at `path` as it lies below the root folder `root`, with `/` between its levels;
/// nothing when it is not below it.
pub(super) fn below(path: &str, root: &str) -> Option<String> {
    let below = Path::new(path).strip_prefix(root).ok()?;
    let parts: Vec<_> = below.components().map(|part| part.as_os_str().to_string_lossy()).collect();
    (!parts.is_empty()).then(|| parts.join("/"))
}

/// Whether `folder` is written as a whole path and not as one folder name.
fn is_whole_path(folder: &str) -> bool {
    let bytes = folder.as_bytes();
    let drive = bytes.len() >= 3
        && bytes[0].is_ascii_alphabetic()
        && bytes[1] == b':'
        && matches!(bytes[2], b'/' | b'\\');
    folder.starts_with(['/', '\\']) || drive
}

/// The folder that is given for a version, checked as text; one that is empty counts as left
/// out. The name of a folder is stored like other text. A whole path names a folder that is
/// there already or is kept for the version, so not a letter of it may change: on many disks
/// the two ways of writing `é` are two folders.
pub(super) fn given_folder(folder: Option<&str>) -> Result<Option<String>> {
    const WHAT: &str = "the folder of a version";
    match folder.map(str::trim) {
        Some(path) if is_whole_path(path) => {
            text::check(WHAT, path, PATH_MAX)?;
            Ok(Some(path.to_string()))
        }
        folder => text::optional(WHAT, folder, PATH_MAX),
    }
}

/// One line of text that must be there; `missing` is what is said when it is not.
fn named(what: &str, value: &str, max: usize, missing: &str) -> Result<String> {
    let text = text::line(what, value, max)?;
    if text.is_empty() {
        return Err(Error::invalid(missing));
    }
    Ok(text)
}

/// An item as it will be stored: checked against the media type, with the forms its number
/// and foreign id are compared in.
#[derive(Debug)]
struct CheckedItem {
    kind: String,
    number: Option<i32>,
    name: String,
    foreign_id: Option<String>,
    data: serde_json::Value,
    children: Vec<CheckedItem>,
}

/// A version as it will be stored, but for the folder, which depends on the root folder and
/// on the title.
#[derive(Debug)]
struct CheckedVersion {
    name: String,
    root_folder_id: i64,
    detached_path: Option<String>,
    profile_id: Option<i64>,
    folder: Option<String>,
    monitored: bool,
    data: serde_json::Value,
    tags: Vec<i64>,
}

/// A title as it will be stored.
#[derive(Debug)]
struct CheckedTitle {
    name: String,
    foreign_id: String,
    sort_name: String,
    year: Option<i32>,
    overview: Option<String>,
    data: serde_json::Value,
    items: Vec<CheckedItem>,
    versions: Vec<CheckedVersion>,
    tags: Vec<i64>,
    links: BTreeMap<String, String>,
}

#[derive(Debug, Clone)]
pub struct Library {
    pub(super) db: Db,
    pub(super) folders: Folders,
    pub(super) promises: Promises,
    /// Held while versions are added, from looking whose their folders are until they are
    /// stored, so that two that are added at once see each other.
    adding: std::sync::Arc<tokio::sync::Mutex<()>>,
    events: EventBus,
    tags: Tags,
    registry: MediaRegistry,
    profiles: ProfileHook,
    adders: AdderHook,
}

impl Library {
    pub fn new(db: Db, folders: Folders, events: EventBus, tags: Tags, registry: MediaRegistry) -> Self {
        Self {
            db,
            folders,
            promises: Promises::default(),
            adding: Default::default(),
            events,
            tags,
            registry,
            profiles: ProfileHook::default(),
            adders: AdderHook::default(),
        }
    }

    /// Sets what adds titles of a media type from their metadata.
    pub fn set_adder(&self, media_type: &str, adder: std::sync::Arc<dyn TitleAdder>) {
        self.adders.write().unwrap_or_else(|e| e.into_inner()).insert(media_type.to_string(), adder);
    }

    /// Whether titles of a media type can be added from their metadata.
    pub fn can_add_from_source(&self, media_type: &str) -> bool {
        self.adders.read().unwrap_or_else(|e| e.into_inner()).contains_key(media_type)
    }

    /// Adds a title from what its metadata providers know of it.
    pub async fn add_from_source(&self, request: AddFromSource) -> Result<TitleDetail> {
        let adder = self
            .adders
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .get(&request.media_type)
            .cloned()
            .ok_or_else(|| {
            Error::invalid(format!("{} cannot be added from their metadata", request.media_type))
        })?;
        adder.add(request).await
    }

    /// Sets what decides the quality profiles of versions.
    pub fn set_profiles(&self, profiles: std::sync::Arc<dyn VersionProfiles>) {
        *self.profiles.write().unwrap_or_else(|e| e.into_inner()) = Some(profiles);
    }

    /// Refuses a quality profile that a version of the media type cannot have, for whoever
    /// keeps a profile's id to use it for a version later.
    pub async fn check_profile(&self, media_type: &str, profile_id: i64) -> Result<()> {
        let hook = &self.profiles;
        self.db
            .write(|txn| async move {
                resolve_profile(hook, &txn, media_type, Some(profile_id)).await?;
                Ok::<_, Error>(())
            })
            .await
    }

    /// Whether [`Library::check_profile`] accepts the profile.
    pub async fn profile_allowed(&self, media_type: &str, profile_id: i64) -> Result<bool> {
        match self.check_profile(media_type, profile_id).await {
            Ok(()) => Ok(true),
            Err(Error::Invalid(_)) => Ok(false),
            Err(error) => Err(error),
        }
    }

    pub fn registry(&self) -> &MediaRegistry {
        &self.registry
    }

    fn module(&self, descriptor: &MediaTypeDescriptor) -> Result<&dyn MediaModule> {
        self.registry
            .module(&descriptor.id)
            .map(|module| module.as_ref())
            .ok_or_else(|| Error::Internal(format!("the media type {} has no module", descriptor.id)))
    }

    /// Adds a title with its items and at least one version.
    pub async fn add_title(&self, new: NewTitle) -> Result<TitleDetail> {
        let descriptor = self.registry.require(&new.media_type)?.clone();
        let module = self.module(&descriptor)?;
        let name = named("the name of a title", &new.name, NAME_MAX, "a title needs a name")?;
        let foreign_id = named(
            "the id a title has at its metadata source",
            &new.foreign_id,
            FOREIGN_ID_MAX,
            "a title needs the id it has at its metadata source",
        )?;
        let sort_name = match text::optional("the sort name of a title", new.sort_name.as_deref(), NAME_MAX)?
        {
            Some(given) => given.to_lowercase(),
            None => text::sort_name(&name),
        };
        if let Some(year) = new.year.filter(|year| !(1..=9999).contains(year)) {
            return Err(Error::invalid(format!("{year} is not a year: years go from 1 to 9999")));
        }
        if new.versions.is_empty() {
            return Err(Error::invalid("a title needs at least one version to track"));
        }
        let data = object_or_empty(&new.data);
        text::json("the data of a title", &data)?;
        fields::check_data(&descriptor.title_fields, &data).map_err(Error::invalid)?;
        module.check_title_data(&data).map_err(Error::invalid)?;
        let checked = CheckedTitle {
            sort_name,
            year: new.year,
            overview: text::block("the overview of a title", new.overview.as_deref())?,
            data,
            items: check_items(&descriptor, module, &new.items, 0)?,
            versions: new
                .versions
                .iter()
                .map(|version| check_version(&descriptor, module, version))
                .collect::<Result<_>>()?,
            tags: new.tags.clone(),
            links: check_links(&new.links)?,
            name,
            foreign_id,
        };
        let mut seen = HashSet::new();
        check_foreign_ids(&checked.items, &mut seen)?;

        let (descriptor, checked) = (&descriptor, &checked);
        let (hook, promises) = (&self.profiles, &self.promises);
        let adding = self.adding.lock().await;
        for version in &checked.versions {
            let Err(taken) = self.check_given_folder(None, version).await else { continue };
            // Whose folder it is does not matter when the title is there already: that is said
            // instead.
            let there = title::Entity::find()
                .filter(title::Column::MediaType.eq(descriptor.id.clone()))
                .filter(title::Column::ForeignKey.eq(text::id_key(&checked.foreign_id)))
                .count(self.db.conn())
                .await?;
            if there == 0 {
                return Err(taken);
            }
        }
        let recording = promises.recording().await;
        let id = self
            .db
            .write(|txn| async move { store_title(&txn, hook, promises, descriptor, checked).await })
            .await?;
        drop(recording);
        drop(adding);
        let detail = self.get_title(id).await?;
        self.events.publish("title", Action::Created, Some(id), &detail.title);
        Ok(detail)
    }

    /// Adds another tracked version to a title. The new version monitors the items the title's
    /// first version monitors, so that seasons and albums that were turned off are not fetched
    /// again for it. Whether anything is fetched at all is up to the version's own switch.
    pub async fn add_version(&self, title_id: i64, new: NewVersion) -> Result<Version> {
        let title = find_title(self.db.conn(), title_id).await?;
        let descriptor = self.registry.require(&title.media_type)?.clone();
        let checked = check_version(&descriptor, self.module(&descriptor)?, &new)?;
        let (descriptor, checked) = (&descriptor, &checked);
        let (hook, promises) = (&self.profiles, &self.promises);
        let adding = self.adding.lock().await;
        self.check_given_folder(Some(title_id), checked).await?;
        let recording = promises.recording().await;
        let row = self
            .db
            .write(|txn| async move {
                let title = find_title(&*txn, title_id).await?;
                let position = title_version::Entity::find()
                    .filter(title_version::Column::TitleId.eq(title_id))
                    .order_by_desc(title_version::Column::Position)
                    .one(&*txn)
                    .await?
                    .map(|v| v.position + 1)
                    .unwrap_or(0);
                let profile = resolve_profile(hook, &txn, &title.media_type, checked.profile_id).await?;
                let monitored = monitored_in_first(&txn, title_id).await?;
                let created = insert_version(&txn, promises, &title, checked, position, profile).await?;
                let items =
                    item::Entity::find().filter(item::Column::TitleId.eq(title_id)).all(&*txn).await?;
                insert_version_items(&txn, descriptor, &created, &items, monitored.as_ref()).await?;
                settle_exclusive(&txn, descriptor, title_id).await?;
                touch(&txn, title_id).await?;
                Ok::<_, Error>(created)
            })
            .await?;
        drop(recording);
        drop(adding);
        let title = self.announce(title_id).await?;
        title
            .versions
            .into_iter()
            .find(|v| v.id == row.id)
            .ok_or_else(|| Error::not_found(format!("version {}", row.id)))
    }

    /// Refuses the folder that was named for a new version of the title `title_id` when it is
    /// the folder of another version. The database refuses only the same path; the same folder
    /// can have two, where the disk ignores upper and lower case or a link leads to it.
    ///
    /// A folder that contains another version's is accepted, as it is when a version is
    /// changed: titles that are brought in from another program can lie inside each other.
    async fn check_given_folder(&self, title_id: Option<i64>, new: &CheckedVersion) -> Result<()> {
        let (Some(folder), None) = (&new.folder, &new.detached_path) else { return Ok(()) };
        let root = root_folder::Entity::find_by_id(new.root_folder_id).one(self.db.conn()).await?;
        let Some(root) = root else { return Ok(()) };
        let path = join(&root.path, folder);
        // Asked first, because looking at every version for every title that is added would
        // take longer with each of them.
        if self.folders.has_one_path(Path::new(&path)).await
            && !self.may_have_link_to(Path::new(&path)).await?
        {
            return Ok(());
        }
        let mut others = self.folders_related(Path::new(&path), |_, _| false).await?;
        others.retain(|other| other.relation == Relation::Is);
        if others.is_empty() { Ok(()) } else { Err(refusal(&path, &others, title_id.unwrap_or_default())) }
    }

    /// Whether a link in a root folder may lead to the folder at `path`, a path without links.
    async fn may_have_link_to(&self, path: &Path) -> Result<bool> {
        // At the same time, because several root folders can be on one share that is away.
        let mut asked = JoinSet::new();
        for root in root_folder::Entity::find().all(self.db.conn()).await? {
            let (folders, path) = (self.folders.clone(), path.to_path_buf());
            asked.spawn(async move { folders.links_in(Path::new(&root.path)).await.may_lead_to(&path) });
        }
        let mut found = false;
        while let Some(answer) = asked.join_next().await {
            found |= answer.unwrap_or(true);
        }
        Ok(found)
    }

    /// Changes a version: its name, where it lives, whether it is monitored, its settings and
    /// its tags. Nothing on disk is moved: the version is told where its folder is.
    pub async fn update_version(&self, version_id: i64, change: VersionChange) -> Result<Version> {
        let checked = CheckedChange::new(&change)?;
        let checked = &checked;
        let recording = self.promises.recording().await;
        let title_id =
            self.db.write(|txn| async move { self.change_version(&txn, version_id, checked).await }).await?;
        drop(recording);
        let title = self.announce(title_id).await?;
        title
            .versions
            .into_iter()
            .find(|v| v.id == version_id)
            .ok_or_else(|| Error::not_found(format!("version {version_id}")))
    }

    /// [`Library::update_version`] for many versions, a few hundred to a write: one write for
    /// each would take minutes for a large library. Versions that are gone are left out. A
    /// refused change takes back the others of its write; those written before it stay.
    pub async fn update_versions(&self, changes: &[(i64, VersionChange)]) -> Result<()> {
        let checked = changes
            .iter()
            .map(|(version_id, change)| Ok((*version_id, CheckedChange::new(change)?)))
            .collect::<Result<Vec<_>>>()?;
        for chunk in checked.chunks(WRITE_TOGETHER) {
            let recording = self.promises.recording().await;
            let title_ids = self
                .db
                .write(|txn| async move {
                    let mut title_ids = BTreeSet::new();
                    for (version_id, change) in chunk {
                        match self.change_version(&txn, *version_id, change).await {
                            Ok(title_id) => {
                                title_ids.insert(title_id);
                            }
                            Err(Error::NotFound(_)) => {}
                            Err(error) => return Err(error),
                        }
                    }
                    Ok::<_, Error>(title_ids)
                })
                .await?;
            drop(recording);
            for title_id in title_ids {
                self.announce(title_id).await?;
            }
        }
        Ok(())
    }

    /// Changes one version within a write; gives the id of its title.
    async fn change_version(
        &self,
        txn: &DatabaseTransaction,
        version_id: i64,
        checked: &CheckedChange<'_>,
    ) -> Result<i64> {
        let CheckedChange { name, folder, change } = checked;
        let promises = &self.promises;
        let existing = find_version(txn, version_id).await?;
        let title = find_title(txn, existing.title_id).await?;
        let descriptor = self.registry.require(&title.media_type)?;
        let mut active: title_version::ActiveModel = existing.clone().into();
        if let Some(name) = name {
            active.name = Set(name.clone());
            active.name_key = Set(text::id_key(name));
        }
        if change.root_folder_id.is_some() || folder.is_some() {
            let (root, path) =
                place(txn, &title, &existing, change.root_folder_id, folder.as_deref()).await?;
            if path != existing.path {
                promises.check(&path, Some(version_id))?;
            }
            active.root_folder_id = Set(Some(root));
            active.path = Set(path);
        }
        if let Some(monitored) = change.monitored {
            active.monitored = Set(monitored);
        }
        if let Some(profile) = change.profile_id {
            let profile = resolve_profile(&self.profiles, txn, &title.media_type, Some(profile)).await?;
            active.profile_id = Set(profile);
        }
        if let Some(given) = &change.data {
            // What is given replaces the stored setting of the same name; the rest
            // stays. The whole document is then checked as a new one would be.
            let mut merged = fields::stored_settings(&descriptor.version_fields, &existing.data);
            if let (Some(merged), Some(given)) = (merged.as_object_mut(), given.as_object()) {
                merged.extend(given.iter().map(|(key, value)| (key.clone(), value.clone())));
            }
            let data =
                fields::complete_settings(&descriptor.version_fields, &merged).map_err(Error::invalid)?;
            self.module(descriptor)?.check_version_data(&data).map_err(Error::invalid)?;
            active.data = Set(data);
        }
        let path = active.path.clone().unwrap();
        active.update(txn).await.map_err(unique_as_conflict(|| {
            format!(
                "{} already has a version with that name, or the folder {path} is used by another version",
                title.name
            )
        }))?;
        if let Some(tags) = &change.tags {
            crate::tags::replace_links(txn, VERSION_TAG_KIND, version_id, tags).await?;
        }
        touch(txn, title.id).await?;
        Ok(title.id)
    }

    /// Stops tracking a version. The last version of a title cannot be removed; delete the
    /// title instead.
    pub async fn delete_version(&self, version_id: i64) -> Result<()> {
        let removing = self.promises.removing();
        let title_id = self.db.write(|txn| async move { remove_version(&txn, version_id).await }).await?;
        drop(removing);
        self.announce(title_id).await?;
        Ok(())
    }

    /// Sets whether items are monitored in one version. With `with_descendants`, everything
    /// below each item follows.
    ///
    /// Items of a kind of which exactly one below each parent is the monitored one work
    /// differently: monitoring one takes the place of the one that was, giving one up is
    /// refused, and they are passed over when a change is carried down to descendants.
    pub async fn set_items_monitored(
        &self,
        version_id: i64,
        item_ids: &[i64],
        monitored: bool,
        with_descendants: bool,
    ) -> Result<()> {
        let title_id = self
            .db
            .write(|txn| async move {
                let version = find_version(&*txn, version_id).await?;
                let title = find_title(&*txn, version.title_id).await?;
                let descriptor = self.registry.require(&title.media_type)?;
                store_monitored(&txn, descriptor, &version, item_ids, monitored, with_descendants).await?;
                touch(&txn, title.id).await?;
                Ok::<_, Error>(title.id)
            })
            .await?;
        self.announce(title_id).await?;
        Ok(())
    }

    /// Changes items of a title that are already there, all together: what one change frees
    /// (a number, a foreign id) another can take in the same call, so that episodes can be
    /// renumbered or moved to another season at once. An item can move below another parent
    /// of the kind its parent has, never to another level.
    pub async fn update_items(&self, title_id: i64, changes: &[ItemChange]) -> Result<()> {
        if changes.is_empty() {
            return Ok(());
        }
        self.db
            .write(|txn| async move {
                let title = find_title(&*txn, title_id).await?;
                let descriptor = self.registry.require(&title.media_type)?;
                let module = self.module(descriptor)?;
                // Only the items that are named are read, with the parents they have and are to
                // have: those of an artist with many releases are tens of thousands.
                let named: Vec<i64> =
                    changes.iter().flat_map(|c| [Some(c.id), c.parent_id]).flatten().collect();
                let mut by_id = items_of_title(&txn, title_id, &named).await?;
                let parents: Vec<i64> = changes
                    .iter()
                    .filter(|c| c.parent_id.is_some())
                    .filter_map(|c| by_id.get(&c.id)?.parent_id)
                    .filter(|parent| !by_id.contains_key(parent))
                    .collect();
                by_id.extend(items_of_title(&txn, title_id, &parents).await?);
                let mut planned: Vec<item::Model> = Vec::with_capacity(changes.len());
                let mut seen = HashSet::new();
                for change in changes {
                    if !seen.insert(change.id) {
                        return Err(Error::invalid(format!("item {} is changed twice in one call", change.id)));
                    }
                    let Some(current) = by_id.get(&change.id) else {
                        return Err(Error::invalid(format!("item {} does not belong to this title", change.id)));
                    };
                    let kind = descriptor
                        .item_kinds
                        .iter()
                        .find(|k| k.id == current.kind)
                        .ok_or_else(|| Error::Internal(format!("item {} has an unknown kind", current.id)))?;
                    let mut next = current.clone();
                    if let Some(parent) = change.parent_id
                        && Some(parent) != current.parent_id
                    {
                        let old_kind = current.parent_id.and_then(|p| by_id.get(&p)).map(|p| p.kind.as_str());
                        let new_parent = by_id.get(&parent).ok_or_else(|| {
                            Error::invalid(format!("item {parent} does not belong to this title"))
                        })?;
                        if old_kind != Some(new_parent.kind.as_str()) {
                            return Err(Error::invalid(format!(
                                "a {} can only move below another item of the kind its parent has",
                                kind.id
                            )));
                        }
                        next.parent_id = Some(parent);
                        next.parent_key = parent;
                    }
                    if let Some(number) = change.number {
                        if number.is_some_and(|n| n < 0) {
                            return Err(Error::invalid(format!("a {} cannot have a negative number", kind.id)));
                        }
                        next.number = number;
                    }
                    if let Some(name) = &change.name {
                        next.name = text::line(&format!("the name of a {}", kind.id), name, NAME_MAX)?;
                    }
                    if next.name.is_empty() && next.number.is_none() {
                        return Err(Error::invalid(format!("a {} needs a name or a number", kind.id)));
                    }
                    if let Some(foreign_id) = &change.foreign_id {
                        next.foreign_id = text::optional(
                            &format!("the foreign id of a {}", kind.id),
                            foreign_id.as_deref(),
                            FOREIGN_ID_MAX,
                        )?;
                    }
                    next.foreign_key = next.foreign_id.as_deref().map(text::id_key);
                    next.number_key = next.number;
                    if let Some(data) = &change.data {
                        let data = object_or_empty(data);
                        text::json(&format!("the data of a {}", kind.id), &data)?;
                        fields::check_data(&kind.fields, &data).map_err(Error::invalid)?;
                        module.check_item_data(&kind.id, &data).map_err(Error::invalid)?;
                        next.data = data;
                    }
                    planned.push(next);
                }
                // First let go of every number and foreign id that changes, then take the new
                // ones: two items may trade places.
                for next in &planned {
                    let current = &by_id[&next.id];
                    if current.number_key != next.number_key
                        || current.parent_key != next.parent_key
                        || current.foreign_key != next.foreign_key
                    {
                        item::Entity::update_many()
                            .col_expr(item::Column::NumberKey, Expr::value(Option::<i32>::None))
                            .col_expr(item::Column::ForeignKey, Expr::value(Option::<String>::None))
                            .filter(item::Column::Id.eq(next.id))
                            .exec(&*txn)
                            .await?;
                    }
                }
                for next in planned {
                    let id = next.id;
                    let number = next.number;
                    let kind = next.kind.clone();
                    item::ActiveModel {
                        id: Set(next.id),
                        title_id: Set(next.title_id),
                        parent_id: Set(next.parent_id),
                        parent_key: Set(next.parent_key),
                        kind: Set(next.kind),
                        number: Set(next.number),
                        number_key: Set(next.number_key),
                        name: Set(next.name),
                        foreign_id: Set(next.foreign_id),
                        foreign_key: Set(next.foreign_key),
                        data: Set(next.data),
                    }
                    .update(&*txn)
                    .await
                    .map_err(unique_as_conflict(|| match number {
                        Some(number) => format!(
                            "item {id}: there is already a {kind} with the number {number} there, or another item has its foreign id"
                        ),
                        None => format!("item {id}: another item of the title has its foreign id"),
                    }))?;
                }
                touch(&txn, title_id).await
            })
            .await?;
        self.announce(title_id).await?;
        Ok(())
    }

    /// Removes items of a title, with everything below them. Files that held them keep
    /// their records; the media type decides what becomes of them.
    pub async fn remove_items(&self, title_id: i64, item_ids: &[i64]) -> Result<()> {
        if item_ids.is_empty() {
            return Ok(());
        }
        self.db
            .write(|txn| async move {
                let title = find_title(&*txn, title_id).await?;
                let descriptor = self.registry.require(&title.media_type)?;
                let all = item::Entity::find().filter(item::Column::TitleId.eq(title_id)).all(&*txn).await?;
                let mut doomed: HashSet<i64> = HashSet::new();
                for id in item_ids {
                    if !all.iter().any(|i| i.id == *id) {
                        return Err(Error::invalid(format!("item {id} does not belong to this title")));
                    }
                    doomed.insert(*id);
                }
                // Everything below, deepest first, so that no row is left pointing at a
                // parent that is gone whatever the database does with its foreign keys.
                let mut order: Vec<i64> = doomed.iter().copied().collect();
                let mut frontier = doomed.clone();
                while !frontier.is_empty() {
                    let children: Vec<i64> = all
                        .iter()
                        .filter(|i| i.parent_id.is_some_and(|p| frontier.contains(&p)))
                        .map(|i| i.id)
                        .filter(|id| doomed.insert(*id))
                        .collect();
                    order.extend(children.iter().copied());
                    frontier = children.into_iter().collect();
                }
                order.reverse();
                for chunk in order.chunks(500) {
                    version_item::Entity::delete_many()
                        .filter(version_item::Column::ItemId.is_in(chunk.iter().copied()))
                        .exec(&*txn)
                        .await?;
                }
                for id in order {
                    item::Entity::delete_many().filter(item::Column::Id.eq(id)).exec(&*txn).await?;
                }
                replace_exclusive(&txn, descriptor, title_id, &all, &doomed).await?;
                touch(&txn, title_id).await
            })
            .await?;
        self.announce(title_id).await?;
        Ok(())
    }

    /// Adds items to a title, below `parent_id` or directly below the title. They start in
    /// each version's own monitored state.
    pub async fn add_items(
        &self,
        title_id: i64,
        parent_id: Option<i64>,
        items: Vec<NewItem>,
    ) -> Result<Vec<i64>> {
        let items = &items;
        let ids = self
            .db
            .write(|txn| async move { self.store_items(&txn, title_id, parent_id, items).await })
            .await?;
        self.announce(title_id).await?;
        Ok(ids)
    }

    async fn store_items(
        &self,
        txn: &DatabaseTransaction,
        title_id: i64,
        parent_id: Option<i64>,
        items: &[NewItem],
    ) -> Result<Vec<i64>> {
        let title = find_title(txn, title_id).await?;
        let descriptor = self.registry.require(&title.media_type)?;
        let depth = match parent_id {
            None => 0,
            Some(parent_id) => {
                let parent = item::Entity::find_by_id(parent_id)
                    .one(txn)
                    .await?
                    .filter(|p| p.title_id == title_id)
                    .ok_or_else(|| {
                        Error::invalid(format!("item {parent_id} does not belong to this title"))
                    })?;
                descriptor.item_kinds.iter().position(|k| k.id == parent.kind).map(|p| p + 1).ok_or_else(
                    || Error::Internal(format!("item {parent_id} has the unknown kind {}", parent.kind)),
                )?
            }
        };
        let checked = check_items(descriptor, self.module(descriptor)?, items, depth)?;
        check_foreign_ids(&checked, &mut HashSet::new())?;
        let mut created = Vec::new();
        insert_items(txn, title_id, parent_id, &checked, &mut created).await?;
        let versions = title_version::Entity::find()
            .filter(title_version::Column::TitleId.eq(title_id))
            .all(txn)
            .await?;
        for version in &versions {
            insert_version_items(txn, descriptor, version, &created, None).await?;
        }
        settle_exclusive(txn, descriptor, title_id).await?;
        touch(txn, title_id).await?;
        Ok(created.into_iter().map(|item| item.id).collect())
    }

    pub async fn set_tags(&self, title_id: i64, tags: &[i64]) -> Result<()> {
        self.db
            .write(|txn| async move {
                find_title(&*txn, title_id).await?;
                crate::tags::replace_links(&txn, TAG_KIND, title_id, tags).await?;
                touch(&txn, title_id).await
            })
            .await?;
        self.announce(title_id).await?;
        Ok(())
    }

    /// [`Library::set_tags`] for many titles, a few hundred to a write. Titles that are gone
    /// are left out.
    pub async fn set_tags_of_many(&self, tags: &[(i64, Vec<i64>)]) -> Result<()> {
        for chunk in tags.chunks(WRITE_TOGETHER) {
            let title_ids = self
                .db
                .write(|txn| async move {
                    let mut title_ids = Vec::new();
                    for (title_id, tags) in chunk {
                        match find_title(&*txn, *title_id).await {
                            Ok(_) => {}
                            Err(Error::NotFound(_)) => continue,
                            Err(error) => return Err(error),
                        }
                        crate::tags::replace_links(&txn, TAG_KIND, *title_id, tags).await?;
                        touch(&txn, *title_id).await?;
                        title_ids.push(*title_id);
                    }
                    Ok::<_, Error>(title_ids)
                })
                .await?;
            for title_id in title_ids {
                self.announce(title_id).await?;
            }
        }
        Ok(())
    }

    /// Gives a title the tags `given` and takes those `taken` from it, in one write: a tag
    /// that was given or taken by someone else meanwhile stays as it is. Says whether anything
    /// changed.
    pub(crate) async fn change_tags(&self, title_id: i64, given: &[i64], taken: &[i64]) -> Result<bool> {
        let changed = self
            .db
            .write(|txn| async move {
                find_title(&*txn, title_id).await?;
                let changed = crate::tags::change_links(&txn, TAG_KIND, title_id, given, taken).await?;
                if changed {
                    touch(&txn, title_id).await?;
                }
                Ok::<_, Error>(changed)
            })
            .await?;
        if changed {
            self.announce(title_id).await?;
        }
        Ok(changed)
    }

    pub async fn delete_title(&self, title_id: i64) -> Result<()> {
        let removing = self.promises.removing();
        self.db.write(|txn| async move { remove_title(&txn, title_id).await }).await?;
        drop(removing);
        self.events.deleted("title", title_id);
        Ok(())
    }

    /// Gives a version whose root folder was removed its root folder back, once a root folder
    /// of its media type that contains its path exists again. Returns the titles that changed;
    /// an event goes out for each.
    pub async fn relink_versions(&self) -> Result<Vec<i64>> {
        let orphaned = title_version::Entity::find()
            .filter(title_version::Column::RootFolderId.is_null())
            .count(self.db.conn())
            .await?;
        if orphaned == 0 {
            return Ok(Vec::new());
        }
        let titles = self
            .db
            .write(|txn| async move {
                let roots = root_folder::Entity::find().all(&*txn).await?;
                let versions = title_version::Entity::find()
                    .filter(title_version::Column::RootFolderId.is_null())
                    .order_by_asc(title_version::Column::Id)
                    .all(&*txn)
                    .await?;
                let mut changed = Vec::new();
                for version in versions {
                    let title = find_title(&*txn, version.title_id).await?;
                    let Some(root) = containing_root(&roots, &title.media_type, &version.path) else {
                        continue;
                    };
                    let mut active: title_version::ActiveModel = version.into();
                    active.root_folder_id = Set(Some(root.id));
                    active.update(&*txn).await?;
                    if !changed.contains(&title.id) {
                        touch(&txn, title.id).await?;
                        changed.push(title.id);
                    }
                }
                Ok::<_, Error>(changed)
            })
            .await?;
        for title_id in &titles {
            self.announce(*title_id).await?;
        }
        Ok(titles)
    }

    /// Makes sure every title has an entry for each field its list can be sorted by. Titles
    /// stored before a field was declared sortable get theirs here; run when the application
    /// starts. Returns how many entries were written.
    pub async fn index_sort_fields(&self) -> Result<u64> {
        let mut written = 0;
        for descriptor in self.registry.descriptors() {
            for field in descriptor.title_fields.iter().filter(|f| f.sortable) {
                loop {
                    let have = Query::select()
                        .column(title_sort::Column::TitleId)
                        .from(title_sort::Entity)
                        .and_where(title_sort::Column::Field.eq(field.key.clone()))
                        .to_owned();
                    let missing = title::Entity::find()
                        .filter(title::Column::MediaType.eq(descriptor.id.clone()))
                        .filter(title::Column::Id.not_in_subquery(have))
                        .order_by_asc(title::Column::Id)
                        .limit(500)
                        .all(self.db.conn())
                        .await?;
                    if missing.is_empty() {
                        break;
                    }
                    let missing = &missing;
                    self.db
                        .write(|txn| async move {
                            let rows = missing.iter().map(|title| sort_row(title.id, field, &title.data));
                            title_sort::Entity::insert_many(rows)
                                .on_conflict(
                                    mediarr_db::sea_orm::sea_query::OnConflict::columns([
                                        title_sort::Column::TitleId,
                                        title_sort::Column::Field,
                                    ])
                                    .do_nothing()
                                    .to_owned(),
                                )
                                .exec_without_returning(&*txn)
                                .await?;
                            Ok::<_, Error>(())
                        })
                        .await?;
                    written += missing.len() as u64;
                }
            }
        }
        Ok(written)
    }

    /// Changes what is known of a title itself: its name, year, overview, data and
    /// identifiers. Its versions and items stay as they are.
    pub async fn update_title(&self, title_id: i64, change: TitleChange) -> Result<Title> {
        let name = match change.name.as_deref() {
            Some(name) => Some(named("the name of a title", name, NAME_MAX, "a title needs a name")?),
            None => None,
        };
        let sort_name = text::optional("the sort name of a title", change.sort_name.as_deref(), NAME_MAX)?;
        if let Some(Some(year)) = change.year.filter(|y| y.is_some_and(|y| !(1..=9999).contains(&y))) {
            return Err(Error::invalid(format!("{year} is not a year: years go from 1 to 9999")));
        }
        let overview = match &change.overview {
            Some(overview) => Some(text::block("the overview of a title", overview.as_deref())?),
            None => None,
        };
        let links = match &change.links {
            Some(links) => Some(check_links(links)?),
            None => None,
        };
        let (name, sort_name, overview, links, change) = (&name, &sort_name, &overview, &links, &change);
        self.db
            .write(|txn| async move {
                let existing = find_title(&*txn, title_id).await?;
                let descriptor = self.registry.require(&existing.media_type)?;
                let mut active: title::ActiveModel = existing.clone().into();
                if let Some(name) = name {
                    active.name = Set(name.clone());
                    active.search_key = Set(text::search_key(name));
                    if sort_name.is_none() {
                        let sort = text::sort_name(name);
                        active.sort_key = Set(text::sort_key(&sort));
                        active.sort_name = Set(sort);
                    }
                }
                if let Some(sort) = sort_name {
                    let sort = sort.to_lowercase();
                    active.sort_key = Set(text::sort_key(&sort));
                    active.sort_name = Set(sort);
                }
                if let Some(year) = change.year {
                    active.year = Set(year);
                }
                if let Some(overview) = overview {
                    active.overview = Set(overview.clone());
                }
                if let Some(data) = &change.data {
                    let data = object_or_empty(data);
                    text::json("the data of a title", &data)?;
                    fields::check_data(&descriptor.title_fields, &data).map_err(Error::invalid)?;
                    self.module(descriptor)?.check_title_data(&data).map_err(Error::invalid)?;
                    for field in descriptor.title_fields.iter().filter(|f| f.sortable) {
                        title_sort::Entity::delete_many()
                            .filter(title_sort::Column::TitleId.eq(title_id))
                            .filter(title_sort::Column::Field.eq(field.key.clone()))
                            .exec(&*txn)
                            .await?;
                        sort_row(title_id, field, &data).insert(&*txn).await?;
                    }
                    active.data = Set(data);
                }
                active.updated_at = Set(mediarr_db::now());
                active.update(&*txn).await?;
                if let Some(links) = links {
                    store_links(&txn, title_id, &existing.media_type, links).await?;
                }
                Ok::<_, Error>(())
            })
            .await?;
        self.announce(title_id).await
    }

    /// Records when a title was added, for one that is brought over from another program,
    /// where it has been for longer than here: lists sort by that date, and rules go by how
    /// old a title is.
    pub async fn set_added_at(&self, title_id: i64, added_at: DateTime<Utc>) -> Result<()> {
        self.db
            .write(|txn| async move {
                find_title(&*txn, title_id).await?;
                title::Entity::update_many()
                    .col_expr(title::Column::AddedAt, added_at.into())
                    .filter(title::Column::Id.eq(title_id))
                    .exec(&*txn)
                    .await?;
                touch(&txn, title_id).await
            })
            .await?;
        self.announce(title_id).await?;
        Ok(())
    }

    /// The title of a media type that has this identifier at a provider, if one has.
    pub async fn find_by_link(&self, media_type: &str, source: &str, value: &str) -> Result<Option<i64>> {
        let found = title_link::Entity::find()
            .filter(title_link::Column::MediaType.eq(media_type))
            .filter(title_link::Column::Source.eq(source.trim().to_ascii_lowercase()))
            .filter(title_link::Column::Value.eq(value.trim()))
            .one(self.db.conn())
            .await?;
        Ok(found.map(|link| link.title_id))
    }

    /// Every identifier of one provider the titles of a media type have, with their titles.
    pub async fn links_of(&self, media_type: &str, source: &str) -> Result<HashMap<String, i64>> {
        Ok(title_link::Entity::find()
            .filter(title_link::Column::MediaType.eq(media_type))
            .filter(title_link::Column::Source.eq(source))
            .all(self.db.conn())
            .await?
            .into_iter()
            .map(|link| (link.value, link.title_id))
            .collect())
    }

    /// The title each of some items belongs to, with the item's kind: (item, title, kind).
    /// Items that are gone are left out.
    pub async fn titles_of_items(&self, item_ids: &[i64]) -> Result<Vec<(i64, i64, String)>> {
        // In parts: one question can only name so many, and a search command can name more.
        let mut ids = item_ids.to_vec();
        ids.sort_unstable();
        ids.dedup();
        let mut out = Vec::new();
        for chunk in ids.chunks(500) {
            let found = item::Entity::find()
                .filter(item::Column::Id.is_in(chunk.iter().copied()))
                .all(self.db.conn())
                .await?;
            out.extend(found.into_iter().map(|i| (i.id, i.title_id, i.kind)));
        }
        Ok(out)
    }

    /// Some items of the library and the items directly above them, each once. A title can have
    /// thousands of items: this reads none of the others.
    pub async fn items_with_parents(&self, item_ids: &[i64]) -> Result<Vec<Item>> {
        let mut ids: BTreeSet<i64> = item_ids.iter().copied().collect();
        let mut rows = self.item_rows(&ids).await?;
        let parents: BTreeSet<i64> =
            rows.iter().filter_map(|i| i.parent_id).filter(|id| ids.insert(*id)).collect();
        rows.extend(self.item_rows(&parents).await?);
        let mut monitored: HashMap<i64, Vec<i64>> = HashMap::new();
        for chunk in ids.into_iter().collect::<Vec<_>>().chunks(500) {
            let states = version_item::Entity::find()
                .filter(version_item::Column::ItemId.is_in(chunk.iter().copied()))
                .filter(version_item::Column::Monitored.eq(true))
                .order_by_asc(version_item::Column::VersionId)
                .all(self.db.conn())
                .await?;
            for state in states {
                monitored.entry(state.item_id).or_default().push(state.version_id);
            }
        }
        Ok(rows
            .into_iter()
            .map(|item| {
                let monitored_in = monitored.remove(&item.id).unwrap_or_default();
                item_view(item, monitored_in)
            })
            .collect())
    }

    async fn item_rows(&self, ids: &BTreeSet<i64>) -> Result<Vec<item::Model>> {
        let mut rows = Vec::with_capacity(ids.len());
        for chunk in ids.iter().copied().collect::<Vec<_>>().chunks(500) {
            rows.extend(
                item::Entity::find()
                    .filter(item::Column::Id.is_in(chunk.iter().copied()))
                    .all(self.db.conn())
                    .await?,
            );
        }
        Ok(rows)
    }

    /// How many items are directly below an item.
    pub async fn count_below(&self, item_id: i64) -> Result<u64> {
        Ok(item::Entity::find().filter(item::Column::ParentId.eq(item_id)).count(self.db.conn()).await?)
    }

    /// The ids of every title of a media type, oldest first.
    pub async fn title_ids(&self, media_type: &str) -> Result<Vec<i64>> {
        Ok(title::Entity::find()
            .select_only()
            .column(title::Column::Id)
            .filter(title::Column::MediaType.eq(media_type))
            .order_by_asc(title::Column::Id)
            .into_tuple()
            .all(self.db.conn())
            .await?)
    }

    /// Several titles, without their items, in the order asked for; those that are gone are
    /// left out.
    pub async fn titles(&self, ids: &[i64]) -> Result<Vec<Title>> {
        let mut rows = Vec::with_capacity(ids.len());
        for chunk in ids.chunks(500) {
            rows.extend(
                title::Entity::find()
                    .filter(title::Column::Id.is_in(chunk.iter().copied()))
                    .all(self.db.conn())
                    .await?,
            );
        }
        let mut found: HashMap<i64, Title> =
            self.hydrate(rows).await?.into_iter().map(|t| (t.id, t)).collect();
        Ok(ids.iter().filter_map(|id| found.remove(id)).collect())
    }

    /// Every title of a media type, without their items.
    pub async fn all_titles(&self, media_type: &str) -> Result<Vec<Title>> {
        let rows = title::Entity::find()
            .filter(title::Column::MediaType.eq(media_type))
            .order_by_asc(title::Column::SortKey)
            .all(self.db.conn())
            .await?;
        self.hydrate(rows).await
    }

    /// The title a version belongs to, and the version.
    pub async fn version(&self, version_id: i64) -> Result<(Title, Version)> {
        let row = find_version(self.db.conn(), version_id).await?;
        let title = self
            .titles(&[row.title_id])
            .await?
            .pop()
            .ok_or_else(|| Error::not_found(format!("title {}", row.title_id)))?;
        let version = title
            .versions
            .iter()
            .find(|v| v.id == version_id)
            .cloned()
            .ok_or_else(|| Error::not_found(format!("version {version_id}")))?;
        Ok((title, version))
    }

    pub async fn get_title(&self, title_id: i64) -> Result<TitleDetail> {
        let conn = self.db.conn();
        let row = find_title(conn, title_id).await?;
        let title = self
            .hydrate(vec![row])
            .await?
            .pop()
            .ok_or_else(|| Error::not_found(format!("title {title_id}")))?;
        let items = item::Entity::find()
            .filter(item::Column::TitleId.eq(title_id))
            .order_by_asc(item::Column::ParentKey)
            .order_by_with_nulls(item::Column::Number, Order::Asc, NullOrdering::First)
            .order_by_asc(item::Column::Id)
            .all(conn)
            .await?;
        let version_ids: Vec<i64> = title.versions.iter().map(|v| v.id).collect();
        let mut monitored: HashMap<i64, Vec<i64>> = HashMap::new();
        if !version_ids.is_empty() {
            let states = version_item::Entity::find()
                .filter(version_item::Column::VersionId.is_in(version_ids))
                .filter(version_item::Column::Monitored.eq(true))
                .order_by_asc(version_item::Column::VersionId)
                .all(conn)
                .await?;
            for state in states {
                monitored.entry(state.item_id).or_default().push(state.version_id);
            }
        }
        let items = items
            .into_iter()
            .map(|item| {
                let monitored_in = monitored.remove(&item.id).unwrap_or_default();
                item_view(item, monitored_in)
            })
            .collect();
        Ok(TitleDetail { title, items })
    }

    /// Several titles with their items, as [`Library::get_title`] gives each, in the order
    /// asked for; those that are gone are left out. However many titles, few questions are put
    /// to the database.
    pub async fn details(&self, ids: &[i64]) -> Result<Vec<TitleDetail>> {
        let titles = self.titles(ids).await?;
        let versions: Vec<i64> = titles.iter().flat_map(|t| t.versions.iter().map(|v| v.id)).collect();
        let conn = self.db.conn();
        let mut monitored: HashMap<i64, Vec<i64>> = HashMap::new();
        for chunk in versions.chunks(500) {
            let states = version_item::Entity::find()
                .filter(version_item::Column::VersionId.is_in(chunk.iter().copied()))
                .filter(version_item::Column::Monitored.eq(true))
                .all(conn)
                .await?;
            for state in states {
                monitored.entry(state.item_id).or_default().push(state.version_id);
            }
        }
        let title_ids: Vec<i64> = titles.iter().map(|t| t.id).collect();
        let mut items: HashMap<i64, Vec<Item>> = HashMap::new();
        for chunk in title_ids.chunks(500) {
            let rows = item::Entity::find()
                .filter(item::Column::TitleId.is_in(chunk.iter().copied()))
                .order_by_asc(item::Column::ParentKey)
                .order_by_with_nulls(item::Column::Number, Order::Asc, NullOrdering::First)
                .order_by_asc(item::Column::Id)
                .all(conn)
                .await?;
            for row in rows {
                let mut monitored_in = monitored.remove(&row.id).unwrap_or_default();
                monitored_in.sort_unstable();
                items.entry(row.title_id).or_default().push(item_view(row, monitored_in));
            }
        }
        Ok(titles
            .into_iter()
            .map(|title| TitleDetail { items: items.remove(&title.id).unwrap_or_default(), title })
            .collect())
    }

    /// One page of a media type's titles.
    pub async fn list(&self, media_type: &str, query: &ListQuery) -> Result<Page<Title>> {
        let descriptor = self.registry.require(media_type)?;
        let paging = Paging::new(query.page, query.page_size)?;
        if !descriptor.sort_keys.iter().any(|key| key.id == query.sort_by) {
            return Err(Error::invalid(format!(
                "{} cannot be sorted by {:?}; the sort keys are: {}",
                descriptor.title_plural.to_lowercase(),
                query.sort_by,
                descriptor.sort_keys.iter().map(|key| key.id.as_str()).collect::<Vec<_>>().join(", ")
            )));
        }
        let mut find = title::Entity::find().filter(title::Column::MediaType.eq(descriptor.id.clone()));
        if let Some(search) = text::optional("the search text", query.search.as_deref(), NAME_MAX)? {
            // The name is searched by its key: lower case, without accents or punctuation,
            // computed here for both sides, so both engines find the same titles. A search
            // for punctuation alone has no key and is looked for in the name as it is written.
            let key = text::search_key(&search);
            find = if key.is_empty() {
                let needle = search.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                find.filter(title::Column::Name.like(LikeExpr::new(format!("%{needle}%")).escape('\\')))
            } else {
                find.filter(title::Column::SearchKey.like(format!("%{key}%")))
            };
        }
        if let Some(monitored) = query.monitored {
            let watched = Query::select()
                .column(title_version::Column::TitleId)
                .from(title_version::Entity)
                .and_where(title_version::Column::Monitored.eq(true))
                .to_owned();
            find = if monitored {
                find.filter(title::Column::Id.in_subquery(watched))
            } else {
                find.filter(title::Column::Id.not_in_subquery(watched))
            };
        }
        if let Some(filter) = query.filter.as_deref().filter(|f| !f.trim().is_empty()) {
            let (key, value) = filter
                .split_once(':')
                .ok_or_else(|| Error::invalid("a filter is written <field>:<value>, such as status:ended"))?;
            let field =
                descriptor.title_fields.iter().find(|f| f.key == key && f.sortable).ok_or_else(|| {
                    Error::invalid(format!("{key} is not a field titles can be filtered by"))
                })?;
            let typed = match field.kind {
                fields::DataKind::Integer => value.trim().parse::<i64>().map(serde_json::Value::from).ok(),
                fields::DataKind::Boolean => value.trim().parse::<bool>().map(serde_json::Value::from).ok(),
                fields::DataKind::Text | fields::DataKind::Date => {
                    Some(serde_json::Value::String(value.to_string()))
                }
            };
            let bytes = typed
                .and_then(|v| field.sort_value(&v))
                .ok_or_else(|| Error::invalid(format!("{value:?} is not a value of {key}")))?;
            let matching = Query::select()
                .column(title_sort::Column::TitleId)
                .from(title_sort::Entity)
                .and_where(title_sort::Column::Field.eq(field.key.clone()))
                .and_where(title_sort::Column::Value.eq(bytes))
                .to_owned();
            find = find.filter(title::Column::Id.in_subquery(matching));
        }
        let total = find.clone().count(self.db.conn()).await?;
        // Whatever the key, a title without a value for it comes before those that have one,
        // and after them when descending: as upstream orders a year that is not known.
        let (order, nulls) = match query.descending {
            false => (Order::Asc, NullOrdering::First),
            true => (Order::Desc, NullOrdering::Last),
        };
        find = match (query.sort_by.as_str(), descriptor.sort_field(&query.sort_by)) {
            (_, Some(field)) => {
                let value = Query::select()
                    .column(title_sort::Column::Value)
                    .from(title_sort::Entity)
                    .and_where(
                        Expr::col((title_sort::Entity, title_sort::Column::TitleId))
                            .equals((title::Entity, title::Column::Id)),
                    )
                    .and_where(title_sort::Column::Field.eq(field.key.clone()))
                    .to_owned();
                let value = Expr::SubQuery(None, Box::new(SubQueryStatement::SelectStatement(value)));
                find.order_by_with_nulls(value, order, nulls)
            }
            ("added", _) => find.order_by(title::Column::AddedAt, order),
            ("year", _) => find.order_by_with_nulls(title::Column::Year, order, nulls),
            _ => find.order_by(title::Column::SortKey, order),
        };
        // Titles that are equal by the key are ordered by name, and titles of one name by
        // when they were added.
        if query.sort_by != "name" {
            find = find.order_by_asc(title::Column::SortKey);
        }
        find = find.order_by_asc(title::Column::Id);
        let rows = find.offset(paging.offset()).limit(paging.page_size()).all(self.db.conn()).await?;
        Ok(paging.page_of(total, self.hydrate(rows).await?))
    }

    /// How many titles each media type has.
    pub async fn counts(&self) -> Result<BTreeMap<String, u64>> {
        let mut out = BTreeMap::new();
        for descriptor in self.registry.descriptors() {
            let n = title::Entity::find()
                .filter(title::Column::MediaType.eq(descriptor.id.clone()))
                .count(self.db.conn())
                .await?;
            out.insert(descriptor.id, n);
        }
        Ok(out)
    }

    /// Paths of every tracked version, for telling which folders of a root folder are in use.
    pub async fn version_paths(&self) -> Result<Vec<String>> {
        Ok(title_version::Entity::find()
            .select_only()
            .column(title_version::Column::Path)
            .into_tuple()
            .all(self.db.conn())
            .await?)
    }

    async fn hydrate(&self, rows: Vec<title::Model>) -> Result<Vec<Title>> {
        if rows.is_empty() {
            return Ok(Vec::new());
        }
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let mut found = Vec::new();
        for chunk in ids.chunks(500) {
            found.extend(
                title_version::Entity::find()
                    .filter(title_version::Column::TitleId.is_in(chunk.iter().copied()))
                    .order_by_asc(title_version::Column::Position)
                    .order_by_asc(title_version::Column::Id)
                    .all(self.db.conn())
                    .await?,
            );
        }
        let version_ids: Vec<i64> = found.iter().map(|v| v.id).collect();
        let mut version_tags = self.tags.of_many(VERSION_TAG_KIND, &version_ids).await?;
        let mut tags = self.tags.of_many(TAG_KIND, &ids).await?;
        let mut links: HashMap<i64, BTreeMap<String, String>> = HashMap::new();
        for chunk in ids.chunks(500) {
            for link in title_link::Entity::find()
                .filter(title_link::Column::TitleId.is_in(chunk.iter().copied()))
                .all(self.db.conn())
                .await?
            {
                links.entry(link.title_id).or_default().insert(link.source, link.value);
            }
        }
        let mut versions: HashMap<i64, Vec<title_version::Model>> = HashMap::new();
        for version in found {
            versions.entry(version.title_id).or_default().push(version);
        }
        let mut out = Vec::with_capacity(rows.len());
        for row in rows {
            // A title of a media type that is not built in any more is still listed; its
            // versions then show the settings as they are stored.
            let declared = self.registry.get(&row.media_type).map(|d| d.version_fields.as_slice());
            let versions = versions
                .remove(&row.id)
                .unwrap_or_default()
                .into_iter()
                .map(|v| Version {
                    data: match declared {
                        Some(declared) => fields::stored_settings(declared, &v.data),
                        None => v.data,
                    },
                    tags: version_tags.remove(&v.id).unwrap_or_default(),
                    id: v.id,
                    title_id: v.title_id,
                    name: v.name,
                    position: v.position,
                    profile_id: v.profile_id,
                    root_folder_id: v.root_folder_id,
                    path: v.path,
                    monitored: v.monitored,
                    added_at: v.added_at,
                })
                .collect();
            out.push(Title {
                tags: tags.remove(&row.id).unwrap_or_default(),
                links: links.remove(&row.id).unwrap_or_default(),
                versions,
                id: row.id,
                media_type: row.media_type,
                foreign_id: row.foreign_id,
                name: row.name,
                sort_name: row.sort_name,
                year: row.year,
                overview: row.overview,
                data: row.data,
                added_at: row.added_at,
                updated_at: row.updated_at,
            });
        }
        Ok(out)
    }

    /// Tells everyone listening how the title is now, and returns it.
    async fn announce(&self, title_id: i64) -> Result<Title> {
        let row = find_title(self.db.conn(), title_id).await?;
        let title = self
            .hydrate(vec![row])
            .await?
            .pop()
            .ok_or_else(|| Error::not_found(format!("title {title_id}")))?;
        self.events.publish("title", Action::Updated, Some(title_id), &title);
        Ok(title)
    }
}

fn item_view(item: item::Model, monitored_in: Vec<i64>) -> Item {
    Item {
        monitored_in,
        id: item.id,
        title_id: item.title_id,
        parent_id: item.parent_id,
        kind: item.kind,
        number: item.number,
        name: item.name,
        foreign_id: item.foreign_id,
        data: item.data,
    }
}

fn object_or_empty(value: &serde_json::Value) -> serde_json::Value {
    if value.is_null() { serde_json::json!({}) } else { value.clone() }
}

/// Checks a version as it was given, apart from where it will live.
fn check_version(
    descriptor: &MediaTypeDescriptor,
    module: &dyn MediaModule,
    new: &NewVersion,
) -> Result<CheckedVersion> {
    let name = named(
        "the name of a version",
        &new.name,
        VERSION_NAME_MAX,
        "a version needs a name of at most 100 characters",
    )?;
    let folder = text::optional("the folder of a version", new.folder.as_deref(), PATH_MAX)?;
    if let Some(folder) = &folder {
        check_folder_below(folder)?;
    }
    text::json("the settings of a version", &new.data)?;
    let data = fields::complete_settings(&descriptor.version_fields, &new.data).map_err(Error::invalid)?;
    module.check_version_data(&data).map_err(Error::invalid)?;
    let detached_path = match new.detached_path.as_deref().map(str::trim).filter(|p| !p.is_empty()) {
        Some(path) => {
            let path = crate::root_folders::normalize(path)?.display().to_string();
            check_path_length(&path)?;
            Some(path)
        }
        None => None,
    };
    Ok(CheckedVersion {
        name,
        root_folder_id: new.root_folder_id,
        detached_path,
        profile_id: new.profile_id,
        folder,
        monitored: new.monitored,
        data,
        tags: new.tags.clone(),
    })
}

/// Every item must be of the kind its depth calls for, and no two beside each other may have
/// the same number.
fn check_items(
    descriptor: &MediaTypeDescriptor,
    module: &dyn MediaModule,
    items: &[NewItem],
    depth: usize,
) -> Result<Vec<CheckedItem>> {
    if items.is_empty() {
        return Ok(Vec::new());
    }
    let Some(expected) = descriptor.kind_at(depth) else {
        return Err(Error::invalid(match depth {
            0 => format!("{} have no items below the title", descriptor.plural),
            _ => {
                format!("{} have no items below a {}", descriptor.plural, descriptor.item_kinds[depth - 1].id)
            }
        }));
    };
    let mut numbers = HashSet::new();
    let mut checked = Vec::with_capacity(items.len());
    for item in items {
        if item.kind != expected.id {
            // The kind is shown as the program writes it, whatever was sent.
            return Err(Error::invalid(format!("expected a {} here, found a {:?}", expected.id, item.kind)));
        }
        let name = text::line(&format!("the name of a {}", expected.id), &item.name, NAME_MAX)?;
        if name.is_empty() && item.number.is_none() {
            return Err(Error::invalid(format!("a {} needs a name or a number", expected.id)));
        }
        if let Some(number) = item.number {
            if number < 0 {
                return Err(Error::invalid(format!("a {} cannot have the number {number}", expected.id)));
            }
            if !numbers.insert(number) {
                return Err(Error::conflict(format!(
                    "two {} here have the number {number}",
                    expected.plural.to_lowercase()
                )));
            }
        }
        let data = object_or_empty(&item.data);
        text::json(&format!("the data of a {}", expected.id), &data)?;
        fields::check_data(&expected.fields, &data).map_err(Error::invalid)?;
        module.check_item_data(&expected.id, &data).map_err(Error::invalid)?;
        checked.push(CheckedItem {
            kind: expected.id.clone(),
            number: item.number,
            name,
            foreign_id: text::optional(
                &format!("the foreign id of a {}", expected.id),
                item.foreign_id.as_deref(),
                FOREIGN_ID_MAX,
            )?,
            data,
            children: check_items(descriptor, module, &item.children, depth + 1)?,
        });
    }
    Ok(checked)
}

/// No two items sent together may have the same foreign id, wherever they are in the tree.
fn check_foreign_ids(items: &[CheckedItem], seen: &mut HashSet<String>) -> Result<()> {
    for item in items {
        if let Some(foreign_id) = &item.foreign_id
            && !seen.insert(text::id_key(foreign_id))
        {
            return Err(Error::conflict(format!("two items here have the foreign id {foreign_id}")));
        }
        check_foreign_ids(&item.children, seen)?;
    }
    Ok(())
}

fn sort_row(title_id: i64, field: &fields::DataField, data: &serde_json::Value) -> title_sort::ActiveModel {
    title_sort::ActiveModel {
        title_id: Set(title_id),
        field: Set(field.key.clone()),
        value: Set(data.get(&field.key).and_then(|value| field.sort_value(value))),
    }
}

async fn store_title(
    txn: &DatabaseTransaction,
    hook: &ProfileHook,
    promises: &Promises,
    descriptor: &MediaTypeDescriptor,
    new: &CheckedTitle,
) -> Result<i64> {
    let now = mediarr_db::now();
    let row = title::ActiveModel {
        media_type: Set(descriptor.id.clone()),
        foreign_id: Set(new.foreign_id.clone()),
        foreign_key: Set(Some(text::id_key(&new.foreign_id))),
        name: Set(new.name.clone()),
        sort_name: Set(new.sort_name.clone()),
        search_key: Set(text::search_key(&new.name)),
        sort_key: Set(text::sort_key(&new.sort_name)),
        year: Set(new.year),
        overview: Set(new.overview.clone()),
        data: Set(new.data.clone()),
        added_at: Set(now),
        updated_at: Set(now),
        ..Default::default()
    }
    .insert(txn)
    .await
    .map_err(unique_as_conflict(|| {
        format!("{} is already in the {} library", new.name, descriptor.plural.to_lowercase())
    }))?;

    let sortable: Vec<_> = descriptor.title_fields.iter().filter(|f| f.sortable).collect();
    if !sortable.is_empty() {
        title_sort::Entity::insert_many(sortable.iter().map(|field| sort_row(row.id, field, &row.data)))
            .exec_without_returning(txn)
            .await?;
    }
    let mut items = Vec::new();
    insert_items(txn, row.id, None, &new.items, &mut items).await?;
    for (position, version) in new.versions.iter().enumerate() {
        let profile = resolve_profile(hook, txn, &row.media_type, version.profile_id).await?;
        let created = insert_version(txn, promises, &row, version, position as i32, profile).await?;
        insert_version_items(txn, descriptor, &created, &items, None).await?;
    }
    settle_exclusive(txn, descriptor, row.id).await?;
    crate::tags::replace_links(txn, TAG_KIND, row.id, &new.tags).await?;
    store_links(txn, row.id, &row.media_type, &new.links).await?;
    Ok(row.id)
}

/// Identifiers as they are stored: provider names in lower case, values trimmed, none empty.
fn check_links(links: &BTreeMap<String, String>) -> Result<BTreeMap<String, String>> {
    let mut out = BTreeMap::new();
    for (source, value) in links {
        let source = source.trim().to_ascii_lowercase();
        let value = value.trim();
        if source.is_empty() || value.is_empty() {
            continue;
        }
        if source.len() > 60 || !source.chars().all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            return Err(Error::invalid(format!("{source:?} is not the name of a metadata provider")));
        }
        text::check("an identifier", value, FOREIGN_ID_MAX)?;
        out.insert(source, value.to_string());
    }
    Ok(out)
}

/// Adds or replaces the given identifiers of a title.
async fn store_links(
    txn: &DatabaseTransaction,
    title_id: i64,
    media_type: &str,
    links: &BTreeMap<String, String>,
) -> Result<()> {
    for (source, value) in links {
        title_link::Entity::delete_many()
            .filter(title_link::Column::TitleId.eq(title_id))
            .filter(title_link::Column::Source.eq(source.clone()))
            .exec(txn)
            .await?;
        title_link::ActiveModel {
            title_id: Set(title_id),
            source: Set(source.clone()),
            value: Set(value.clone()),
            media_type: Set(media_type.to_string()),
        }
        .insert(txn)
        .await?;
    }
    Ok(())
}

async fn insert_version(
    txn: &DatabaseTransaction,
    promises: &Promises,
    title: &title::Model,
    new: &CheckedVersion,
    position: i32,
    profile_id: Option<i64>,
) -> Result<title_version::Model> {
    let name = &new.name;
    let (root_id, path) = match &new.detached_path {
        Some(path) => (None, path.clone()),
        None => {
            let root = find_root(txn, new.root_folder_id, &title.media_type).await?;
            (Some(root.id), version_folder(txn, promises, title, new, position, &root).await?)
        }
    };
    promises.check(&path, None)?;
    let row = title_version::ActiveModel {
        title_id: Set(title.id),
        name: Set(name.clone()),
        name_key: Set(text::id_key(name)),
        position: Set(position),
        profile_id: Set(profile_id),
        root_folder_id: Set(root_id),
        path: Set(path.clone()),
        monitored: Set(new.monitored),
        data: Set(new.data.clone()),
        added_at: Set(mediarr_db::now()),
        ..Default::default()
    }
    .insert(txn)
    .await
    .map_err(unique_as_conflict(|| {
        format!(
            "{} already has a version named {name}, or the folder {path} is used by another version",
            title.name
        )
    }))?;
    crate::tags::replace_links(txn, VERSION_TAG_KIND, row.id, &new.tags).await?;
    Ok(row)
}

/// The path of a new version inside its root folder. A name made here is one that no other
/// version's folder has; a name that was given is taken as it is.
async fn version_folder(
    txn: &DatabaseTransaction,
    promises: &Promises,
    title: &title::Model,
    new: &CheckedVersion,
    position: i32,
    root: &root_folder::Model,
) -> Result<String> {
    let name = &new.name;
    let folder = match &new.folder {
        Some(folder) => {
            // Several levels could lead into the folder of another title.
            if folder.contains('/') && names_used(txn, &root.path).await?.is_inside(folder) {
                return Err(Error::conflict(format!(
                    "{} is inside the folder of another title",
                    join(&root.path, folder)
                )));
            }
            folder.clone()
        }
        None => {
            let base = match title.year {
                Some(year) => format!("{} ({year})", title.name),
                None => title.name.clone(),
            };
            // Later versions in the same root folder get their own folder.
            let long = if position == 0 {
                clean_folder_name(&base)
            } else {
                clean_folder_name(&format!("{base} [{name}]"))
            };
            // A name too long for a folder is cut to what the file systems take. Of a later
            // version the title is cut and not what tells the version apart.
            let end = format!(" {}", clean_folder_name(&format!("[{name}]")));
            let wanted = if position > 0 && long.len() > NAME_BYTES && end.len() < NAME_BYTES / 2 {
                fitting(&clean_folder_name(&base), &end)
            } else {
                fitting(&long, "")
            };
            let used = names_used(txn, &root.path).await?;
            candidates(&wanted, None)
                .find(|name| !used.is_taken(name) && !promises.is_promised(&join(&root.path, name)))
                .ok_or_else(|| Error::Internal(format!("there is no free folder name for {wanted}")))?
        }
    };
    check_folder_below(&folder)?;
    let path = join(&root.path, &folder);
    check_path_length(&path)?;
    Ok(path)
}

fn check_path_length(path: &str) -> Result<()> {
    if path.chars().count() > PATH_MAX {
        return Err(Error::invalid(format!("the path of a version can be at most {PATH_MAX} characters")));
    }
    Ok(())
}

/// The root folder with this id, which must be one of the title's media type.
async fn find_root<C: ConnectionTrait>(txn: &C, id: i64, media_type: &str) -> Result<root_folder::Model> {
    let root = root_folder::Entity::find_by_id(id)
        .one(txn)
        .await?
        .ok_or_else(|| Error::invalid(format!("root folder {id} does not exist")))?;
    if root.media_type != media_type {
        return Err(Error::invalid(format!(
            "root folder {} belongs to {}, not to {}",
            root.path, root.media_type, media_type
        )));
    }
    Ok(root)
}

/// The root folder of the media type that contains `path` and is not `path` itself: the
/// innermost one when root folders lie inside each other.
fn containing_root<'r>(
    roots: &'r [root_folder::Model],
    media_type: &str,
    path: &str,
) -> Option<&'r root_folder::Model> {
    roots
        .iter()
        .filter(|root| root.media_type == media_type)
        .filter(|root| Path::new(path) != Path::new(&root.path) && Path::new(path).starts_with(&root.path))
        .max_by_key(|root| root.path.len())
}

/// Where a version lives after a change: the root folder and the path.
///
/// `folder` is a folder inside the root folder, as a new version may be given one, or a whole
/// path, which must lie inside the root folder: the one given, else the one of the title's
/// media type that contains it. With a root folder and no folder, the version keeps its folder
/// as it lies below the root folder it is in.
pub(super) async fn place<C: ConnectionTrait>(
    txn: &C,
    title: &title::Model,
    existing: &title_version::Model,
    root_folder_id: Option<i64>,
    folder: Option<&str>,
) -> Result<(i64, String)> {
    let given_root = match root_folder_id {
        Some(id) => Some(find_root(txn, id, &title.media_type).await?),
        None => None,
    };
    let (root, path) = match folder {
        Some(whole) if is_whole_path(whole) => {
            let path = crate::root_folders::normalize(whole)?.display().to_string();
            let root = match given_root {
                Some(root) => root,
                None => {
                    let roots = root_folder::Entity::find().all(txn).await?;
                    containing_root(&roots, &title.media_type, &path).cloned().ok_or_else(|| {
                        Error::invalid(format!("{path} is not inside a root folder of this media type"))
                    })?
                }
            };
            if containing_root(std::slice::from_ref(&root), &title.media_type, &path).is_none() {
                return Err(Error::invalid(format!("{path} is not inside the root folder {}", root.path)));
            }
            (root, path)
        }
        folder => {
            let root = match (given_root, existing.root_folder_id) {
                (Some(root), _) => root,
                (None, Some(current)) => find_root(txn, current, &title.media_type).await?,
                (None, None) => {
                    return Err(Error::invalid(
                        "this version has no root folder: give rootFolderId, or the folder as a whole path",
                    ));
                }
            };
            let name = match folder {
                Some(name) => name.to_string(),
                None => {
                    // With a folder name format of several levels this is more than its name.
                    let current = match existing.root_folder_id {
                        Some(id) => root_folder::Entity::find_by_id(id).one(txn).await?,
                        None => None,
                    };
                    current
                        .and_then(|current| below(&existing.path, &current.path))
                        .or_else(|| {
                            let name = Path::new(&existing.path).file_name()?;
                            Some(name.to_string_lossy().into_owned())
                        })
                        .ok_or_else(|| {
                            Error::Internal(format!("the path {} has no folder name", existing.path))
                        })?
                }
            };
            check_folder_below(&name)?;
            let path = join(&root.path, &name);
            (root, path)
        }
    };
    check_path_length(&path)?;
    Ok((root.id, path))
}

/// Those of the given items that are of the title, by id.
async fn items_of_title(
    txn: &DatabaseTransaction,
    title_id: i64,
    ids: &[i64],
) -> Result<HashMap<i64, item::Model>> {
    let mut found = HashMap::new();
    for chunk in ids.chunks(500) {
        // Asked by id alone and looked at here: with the title in the question as well, a
        // database may go through all items of the title to answer it.
        let rows =
            item::Entity::find().filter(item::Column::Id.is_in(chunk.iter().copied())).all(txn).await?;
        found.extend(rows.into_iter().filter(|item| item.title_id == title_id).map(|item| (item.id, item)));
    }
    Ok(found)
}

async fn insert_items(
    txn: &DatabaseTransaction,
    title_id: i64,
    parent_id: Option<i64>,
    items: &[CheckedItem],
    created: &mut Vec<item::Model>,
) -> Result<()> {
    for new in items {
        let row = item::ActiveModel {
            title_id: Set(title_id),
            parent_id: Set(parent_id),
            parent_key: Set(parent_id.unwrap_or(0)),
            kind: Set(new.kind.clone()),
            number: Set(new.number),
            number_key: Set(new.number),
            name: Set(new.name.clone()),
            foreign_id: Set(new.foreign_id.clone()),
            foreign_key: Set(new.foreign_id.as_deref().map(text::id_key)),
            data: Set(new.data.clone()),
            ..Default::default()
        }
        .insert(txn)
        .await
        .map_err(unique_as_conflict(|| match (new.number, &new.foreign_id) {
            (Some(number), Some(foreign_id)) => format!(
                "there is already a {} with the number {number} here, or the title already has an item with the foreign id {foreign_id}",
                new.kind
            ),
            (Some(number), None) => format!("there is already a {} with the number {number} here", new.kind),
            (None, Some(foreign_id)) => {
                format!("the title already has an item with the foreign id {foreign_id}")
            }
            (None, None) => format!("this {} is already there", new.kind),
        }))?;
        let id = row.id;
        created.push(row);
        Box::pin(insert_items(txn, title_id, Some(id), &new.children, created)).await?;
    }
    Ok(())
}

/// The items the title's first version monitors; nothing when the title has no version.
async fn monitored_in_first(txn: &DatabaseTransaction, title_id: i64) -> Result<Option<HashSet<i64>>> {
    let first = title_version::Entity::find()
        .filter(title_version::Column::TitleId.eq(title_id))
        .order_by_asc(title_version::Column::Position)
        .order_by_asc(title_version::Column::Id)
        .one(txn)
        .await?;
    let Some(first) = first else { return Ok(None) };
    let states = version_item::Entity::find()
        .filter(version_item::Column::VersionId.eq(first.id))
        .filter(version_item::Column::Monitored.eq(true))
        .all(txn)
        .await?;
    Ok(Some(states.into_iter().map(|state| state.item_id).collect()))
}

/// How many titles or versions are written together.
const WRITE_TOGETHER: usize = 200;

/// A change to a version, with what can be checked without the database looked at.
struct CheckedChange<'a> {
    name: Option<String>,
    folder: Option<String>,
    change: &'a VersionChange,
}

impl<'a> CheckedChange<'a> {
    fn new(change: &'a VersionChange) -> Result<Self> {
        let name = match change.name.as_deref() {
            Some(name) => Some(named(
                "the name of a version",
                name,
                VERSION_NAME_MAX,
                "a version needs a name of at most 100 characters",
            )?),
            None => None,
        };
        let folder = given_folder(change.folder.as_deref())?;
        if let Some(data) = &change.data {
            text::json("the settings of a version", data)?;
            if !data.is_object() {
                return Err(Error::invalid("settings are given as an object"));
            }
        }
        Ok(Self { name, folder, change })
    }
}

/// Gives each item its state in a version: monitored when it is among `like`, or without such
/// a list as the version itself is. Items of a kind of which one is the monitored one start
/// unmonitored and are settled afterwards.
async fn insert_version_items(
    txn: &DatabaseTransaction,
    descriptor: &MediaTypeDescriptor,
    version: &title_version::Model,
    items: &[item::Model],
    like: Option<&HashSet<i64>>,
) -> Result<()> {
    let exclusive = exclusive_kinds(descriptor);
    for chunk in items.chunks(500) {
        let rows = chunk.iter().map(|item| version_item::ActiveModel {
            version_id: Set(version.id),
            item_id: Set(item.id),
            monitored: Set(like.map_or(version.monitored, |like| like.contains(&item.id))
                && !exclusive.contains(item.kind.as_str())),
        });
        version_item::Entity::insert_many(rows).exec_without_returning(txn).await?;
    }
    Ok(())
}

fn exclusive_kinds(descriptor: &MediaTypeDescriptor) -> HashSet<&str> {
    descriptor.item_kinds.iter().filter(|kind| kind.exclusive).map(|kind| kind.id.as_str()).collect()
}

/// Sets whether the given items of one version are monitored. All of them must change: an
/// item without a state in the version would mean the library is not whole.
async fn set_states(
    txn: &DatabaseTransaction,
    version_id: i64,
    items: &[i64],
    monitored: bool,
) -> Result<()> {
    for chunk in items.chunks(500) {
        let changed = version_item::Entity::update_many()
            .col_expr(version_item::Column::Monitored, monitored.into())
            .filter(version_item::Column::VersionId.eq(version_id))
            .filter(version_item::Column::ItemId.is_in(chunk.iter().copied()))
            .exec(txn)
            .await?;
        mediarr_db::expect_rows(
            changed.rows_affected,
            chunk.len() as u64,
            &format!("the state of items in version {version_id}"),
        )?;
    }
    Ok(())
}

/// Makes the rule of exclusive kinds hold in every version of a title: of the items of such
/// a kind below one parent, exactly one is monitored. Where none is, the one the title's
/// first version has is taken, and failing that the first that was added; where several are,
/// the first that was added stays.
async fn settle_exclusive(
    txn: &DatabaseTransaction,
    descriptor: &MediaTypeDescriptor,
    title_id: i64,
) -> Result<()> {
    let kinds = exclusive_kinds(descriptor);
    if kinds.is_empty() {
        return Ok(());
    }
    let items = item::Entity::find()
        .filter(item::Column::TitleId.eq(title_id))
        .filter(item::Column::Kind.is_in(kinds.iter().copied()))
        .order_by_asc(item::Column::Id)
        .all(txn)
        .await?;
    if items.is_empty() {
        return Ok(());
    }
    let mut groups: BTreeMap<(i64, &str), Vec<i64>> = BTreeMap::new();
    for item in &items {
        groups.entry((item.parent_key, item.kind.as_str())).or_default().push(item.id);
    }
    let ids: Vec<i64> = items.iter().map(|item| item.id).collect();
    let versions = title_version::Entity::find()
        .filter(title_version::Column::TitleId.eq(title_id))
        .order_by_asc(title_version::Column::Position)
        .order_by_asc(title_version::Column::Id)
        .all(txn)
        .await?;
    let mut preferred: HashMap<(i64, &str), i64> = HashMap::new();
    for version in &versions {
        let mut on: HashSet<i64> = HashSet::new();
        for chunk in ids.chunks(500) {
            let states = version_item::Entity::find()
                .filter(version_item::Column::VersionId.eq(version.id))
                .filter(version_item::Column::ItemId.is_in(chunk.iter().copied()))
                .filter(version_item::Column::Monitored.eq(true))
                .all(txn)
                .await?;
            on.extend(states.into_iter().map(|state| state.item_id));
        }
        let (mut turn_on, mut turn_off) = (Vec::new(), Vec::new());
        for (group, members) in &groups {
            let selected: Vec<i64> = members.iter().copied().filter(|id| on.contains(id)).collect();
            let keep = match selected.first() {
                Some(first) => *first,
                None => preferred.get(group).copied().unwrap_or(members[0]),
            };
            if selected.is_empty() {
                turn_on.push(keep);
            }
            turn_off.extend(selected.into_iter().filter(|id| *id != keep));
            preferred.entry(*group).or_insert(keep);
        }
        set_states(txn, version.id, &turn_on, true).await?;
        set_states(txn, version.id, &turn_off, false).await?;
    }
    Ok(())
}

/// After the items `gone` were removed from `all` items of a title: where the monitored one of
/// an exclusive kind went, another one below the same parent takes its place. In each version
/// that is the one with most items that a file of the version holds, of several the one with
/// most items below it, and of those the first that was added: an album goes on with the
/// release that is on disk, or else with the most complete one.
///
/// Where one is still monitored nothing changes. That there are several happens when items were
/// moved below another parent, and who moved them says which one stays.
async fn replace_exclusive(
    txn: &DatabaseTransaction,
    descriptor: &MediaTypeDescriptor,
    title_id: i64,
    all: &[item::Model],
    gone: &HashSet<i64>,
) -> Result<()> {
    let kinds = exclusive_kinds(descriptor);
    let mut groups: BTreeMap<(i64, &str), Vec<i64>> = all
        .iter()
        .filter(|item| gone.contains(&item.id) && kinds.contains(item.kind.as_str()))
        .map(|item| ((item.parent_key, item.kind.as_str()), Vec::new()))
        .collect();
    if groups.is_empty() {
        return Ok(());
    }
    let mut below: HashMap<i64, Vec<i64>> = HashMap::new();
    for item in all.iter().filter(|item| !gone.contains(&item.id)) {
        if let Some(group) = groups.get_mut(&(item.parent_key, item.kind.as_str())) {
            group.push(item.id);
        }
        if let Some(parent) = item.parent_id {
            below.entry(parent).or_default().push(item.id);
        }
    }
    groups.retain(|_, members| !members.is_empty());
    let mut holds: HashMap<i64, Vec<i64>> = HashMap::new();
    for member in groups.values().flatten() {
        let mut inside = below.get(member).cloned().unwrap_or_default();
        let mut next = 0;
        while let Some(id) = inside.get(next).copied() {
            inside.extend(below.get(&id).into_iter().flatten());
            next += 1;
        }
        holds.insert(*member, inside);
    }
    let versions =
        title_version::Entity::find().filter(title_version::Column::TitleId.eq(title_id)).all(txn).await?;
    let members: Vec<i64> = holds.keys().copied().collect();
    for version in versions {
        let mut on: HashSet<i64> = HashSet::new();
        for chunk in members.chunks(500) {
            let states: Vec<i64> = version_item::Entity::find()
                .select_only()
                .column(version_item::Column::ItemId)
                .filter(version_item::Column::VersionId.eq(version.id))
                .filter(version_item::Column::ItemId.is_in(chunk.iter().copied()))
                .filter(version_item::Column::Monitored.eq(true))
                .into_tuple()
                .all(txn)
                .await?;
            on.extend(states);
        }
        let left: Vec<&Vec<i64>> =
            groups.values().filter(|members| !members.iter().any(|id| on.contains(id))).collect();
        if left.is_empty() {
            continue;
        }
        let held: Vec<serde_json::Value> = media_file::Entity::find()
            .select_only()
            .column(media_file::Column::ItemIds)
            .filter(media_file::Column::VersionId.eq(version.id))
            .into_tuple()
            .all(txn)
            .await?;
        let held: HashSet<i64> = held.iter().flat_map(crate::files::ids).collect();
        let chosen: Vec<i64> = left
            .into_iter()
            .filter_map(|members| {
                members.iter().copied().max_by_key(|id| {
                    let inside = &holds[id];
                    let on_disk = inside.iter().filter(|id| held.contains(id)).count();
                    (on_disk, inside.len(), std::cmp::Reverse(*id))
                })
            })
            .collect();
        set_states(txn, version.id, &chosen, true).await?;
    }
    Ok(())
}

async fn remove_title(txn: &DatabaseTransaction, title_id: i64) -> Result<()> {
    let existing = find_title(txn, title_id).await?;
    let versions =
        title_version::Entity::find().filter(title_version::Column::TitleId.eq(title_id)).all(txn).await?;
    for version in versions {
        crate::tags::replace_links(txn, VERSION_TAG_KIND, version.id, &[]).await?;
    }
    let removed = existing.delete(txn).await?;
    mediarr_db::expect_rows(removed.rows_affected, 1, &format!("removing title {title_id}"))?;
    crate::tags::replace_links(txn, TAG_KIND, title_id, &[]).await
}

async fn remove_version(txn: &DatabaseTransaction, version_id: i64) -> Result<i64> {
    let existing = find_version(txn, version_id).await?;
    let title_id = existing.title_id;
    let count =
        title_version::Entity::find().filter(title_version::Column::TitleId.eq(title_id)).count(txn).await?;
    if count <= 1 {
        return Err(Error::conflict(
            "this is the title's only version; delete the title to stop tracking it",
        ));
    }
    let removed = existing.delete(txn).await?;
    mediarr_db::expect_rows(removed.rows_affected, 1, &format!("removing version {version_id}"))?;
    crate::tags::replace_links(txn, VERSION_TAG_KIND, version_id, &[]).await?;
    touch(txn, title_id).await?;
    Ok(title_id)
}

async fn store_monitored(
    txn: &DatabaseTransaction,
    descriptor: &MediaTypeDescriptor,
    version: &title_version::Model,
    item_ids: &[i64],
    monitored: bool,
    with_descendants: bool,
) -> Result<()> {
    let exclusive = exclusive_kinds(descriptor);
    let all = item::Entity::find().filter(item::Column::TitleId.eq(version.title_id)).all(txn).await?;
    let by_id: HashMap<i64, &item::Model> = all.iter().map(|item| (item.id, item)).collect();
    let mut targets: Vec<i64> = Vec::new();
    // The items of an exclusive kind that were named themselves, by the group they are in.
    let mut chosen: HashMap<(i64, &str), i64> = HashMap::new();
    for id in item_ids {
        let Some(item) = by_id.get(id) else {
            return Err(Error::invalid(format!("item {id} does not belong to this title")));
        };
        if exclusive.contains(item.kind.as_str()) {
            if !monitored {
                return Err(Error::conflict(format!(
                    "one {} is always the monitored one: monitor another {} instead of giving this one up",
                    item.kind, item.kind
                )));
            }
            if chosen
                .insert((item.parent_key, item.kind.as_str()), item.id)
                .is_some_and(|other| other != item.id)
            {
                return Err(Error::invalid(format!(
                    "only one {} below the same parent can be the monitored one",
                    item.kind
                )));
            }
        }
        targets.push(*id);
    }
    if with_descendants {
        let mut frontier: HashSet<i64> = targets.iter().copied().collect();
        while !frontier.is_empty() {
            let children: Vec<&item::Model> =
                all.iter().filter(|i| i.parent_id.is_some_and(|p| frontier.contains(&p))).collect();
            // The change passes through an exclusive item to what is below it and leaves
            // the item itself as it is.
            targets.extend(children.iter().filter(|i| !exclusive.contains(i.kind.as_str())).map(|i| i.id));
            frontier = children.iter().map(|i| i.id).collect();
        }
    }
    targets.sort_unstable();
    targets.dedup();
    set_states(txn, version.id, &targets, monitored).await?;
    let replaced: Vec<i64> = all
        .iter()
        .filter(|item| {
            chosen.get(&(item.parent_key, item.kind.as_str())).is_some_and(|kept| *kept != item.id)
        })
        .map(|item| item.id)
        .collect();
    set_states(txn, version.id, &replaced, false).await
}

pub(super) async fn find_title<C: ConnectionTrait>(conn: &C, id: i64) -> Result<title::Model> {
    title::Entity::find_by_id(id).one(conn).await?.ok_or_else(|| Error::not_found(format!("title {id}")))
}

pub(super) async fn find_version<C: ConnectionTrait>(conn: &C, id: i64) -> Result<title_version::Model> {
    title_version::Entity::find_by_id(id)
        .one(conn)
        .await?
        .ok_or_else(|| Error::not_found(format!("version {id}")))
}

/// Marks the title as changed now. The title is there: every caller has just read it in the
/// same transaction.
async fn touch(txn: &DatabaseTransaction, title_id: i64) -> Result<()> {
    let changed = title::Entity::update_many()
        .col_expr(title::Column::UpdatedAt, mediarr_db::now().into())
        .filter(title::Column::Id.eq(title_id))
        .exec(txn)
        .await?;
    mediarr_db::expect_rows(changed.rows_affected, 1, &format!("marking title {title_id} as changed"))?;
    Ok(())
}
