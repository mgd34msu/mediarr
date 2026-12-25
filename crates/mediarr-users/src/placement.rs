//! An approved request in the library: the title and version it targets, monitoring what was
//! asked for, a search; and the request's status following what the media servers have.

use std::collections::{BTreeMap, HashMap, HashSet};

use mediarr_core::Action;
use mediarr_core::commands::{Priority, Trigger};
use mediarr_core::entity::{item, media_file, title, title_link, title_version, version_item};
use mediarr_core::media::library::{Item, ItemChange, NewVersion};
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::sea_query::Expr;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, QueryFilter, QueryOrder, QuerySelect,
};
use mediarr_mediaservers::entity::{item as server_item, library as server_library, server};
use mediarr_mediaservers::model::{MediaServerLibraryKind, MediaServerPresence, SeasonPresence};
use mediarr_mediaservers::service::TitleIds;
use mediarr_metadata::Kind;

use crate::entity::{media_status, request, request_item};
use crate::error::{Error, Result};
use crate::marks::{deleted_at, over};
use crate::media::{Part, Summary, is_anime, new_title, preferred_schemes};
use crate::model::{MediaAvailability, MediaRequestSeriesType, MediaRequestStatus, NotificationType};
use crate::service::Users;
use crate::settings::MediaRequestSettings;

/// The command that searches for the wanted items of a title, when the installation has one.
pub const SEARCH_COMMAND: &str = "TitleSearch";
/// The command that reads albums with their releases and tracks, when the installation has one.
const REFRESH_ALBUMS_COMMAND: &str = "RefreshAlbum";
/// The command that reads an artist and the albums that are due, when the installation has one.
const REFRESH_ARTIST_COMMAND: &str = "RefreshArtist";

/// The statuses of the requests that follow what there is of their titles: also of those that
/// nobody has decided yet, which end when all they ask for has come another way.
const FOLLOWED: [&str; 5] = ["pending", "approved", "partiallyAvailable", "available", "deleted"];

/// Whether an event says that a command which reads albums has ended.
pub(crate) fn albums_were_read(event: &serde_json::Value) -> bool {
    let text = |key: &str| event.get(key).and_then(serde_json::Value::as_str).unwrap_or_default();
    [REFRESH_ALBUMS_COMMAND, REFRESH_ARTIST_COMMAND, "BulkRefreshArtist"].contains(&text("name"))
        && !["queued", "started"].contains(&text("status"))
}

/// Asked between two requests whether to stop there.
pub type Stop<'a> = &'a (dyn Fn() -> bool + Send + Sync);

/// How a look at many requests went.
#[derive(Debug, Clone, Copy, Default)]
pub struct Looked {
    /// Requests whose status changed.
    pub changed: u64,
    /// Requests looked at, of `all` that were to be.
    pub done: usize,
    pub all: usize,
}

/// A request that was put into the library.
#[derive(Debug)]
pub(crate) struct Placed {
    pub title_id: i64,
    pub version_id: i64,
    pub note: Option<String>,
    /// The albums of the request that are looked at again once their tracks are known: whether
    /// they are there already, and are searched for if not.
    pub search_due: Vec<i64>,
}

pub(crate) fn library_kind(kind: Kind) -> MediaServerLibraryKind {
    match kind {
        Kind::Movie => MediaServerLibraryKind::Movie,
        Kind::Series => MediaServerLibraryKind::Show,
        Kind::Music => MediaServerLibraryKind::Artist,
    }
}

pub(crate) fn title_ids(ids: &BTreeMap<String, String>) -> TitleIds {
    TitleIds {
        tmdb: ids.get("tmdb").cloned(),
        tvdb: ids.get("tvdb").cloned(),
        imdb: ids.get("imdb").cloned(),
        musicbrainz: ids.get("musicbrainz").cloned(),
    }
}

/// The form a title is asked for in.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Form {
    pub four_k: bool,
    /// 4K cannot be asked for on its own, so a copy in 4K is as good as any other.
    pub four_k_counts: bool,
}

impl Form {
    /// What a fulfilled request of this form stays fulfilled by. For a normal one that is any
    /// copy: it may have been fulfilled by one in 4K, while 4K could not be asked for on its
    /// own.
    fn kept_by(self) -> Self {
        Self { four_k_counts: true, ..self }
    }

    /// Whether a server has the title in this form, of a series at least one episode.
    pub(crate) fn on(self, server: &MediaServerPresence) -> bool {
        if self.four_k { server.is_4k } else { self.four_k_counts || server.has_standard }
    }

    /// How many episodes of a season a server has in this form.
    fn episodes(self, season: &SeasonPresence) -> i32 {
        if self.four_k {
            season.four_k_episodes
        } else if self.four_k_counts {
            season.episodes
        } else {
            season.standard_episodes
        }
    }
}

/// How much of a season or album the servers have in a form: fully, partly or not at all. An
/// album is named by all ids a server may know it by.
pub(crate) fn part_status(
    kind: Kind,
    form: Form,
    number: Option<i32>,
    album: &[&str],
    expected: i32,
    presence: &[MediaServerPresence],
) -> MediaRequestStatus {
    let mut presence = presence.iter().filter(|server| form.on(server));
    match kind {
        Kind::Series => {
            let have = presence
                .flat_map(|p| p.seasons.iter())
                .filter(|s| Some(s.season) == number)
                .map(|s| form.episodes(s))
                .max()
                .unwrap_or(0);
            if have > 0 && have >= expected.max(1) {
                MediaRequestStatus::Available
            } else if have > 0 {
                MediaRequestStatus::PartiallyAvailable
            } else {
                MediaRequestStatus::Approved
            }
        }
        Kind::Music => {
            let same = |on_server: &String| album.iter().any(|id| same_album(Some(on_server), Some(id)));
            if presence.any(|p| p.albums.iter().any(same)) {
                MediaRequestStatus::Available
            } else {
                MediaRequestStatus::Approved
            }
        }
        Kind::Movie => MediaRequestStatus::Approved,
    }
}

/// What there is of a title in one form: on the media servers, and in the files of the
/// library. With no media server that can have such titles, the library is what says what is
/// available.
pub(crate) struct Holding {
    kind: Kind,
    form: Form,
    by_servers: bool,
    /// Every media server that can have the title has been read at least once, so what none of
    /// them lists is not there.
    servers_read: bool,
    presence: Vec<MediaServerPresence>,
    versions: Vec<Held>,
    /// The versions of the library that are not of this form, but are copies of the title.
    others: Vec<Held>,
    /// A media server that is turned off listed the title when it was last read, and nobody
    /// can say whether it is still there.
    on_silent_server: bool,
}

impl Holding {
    fn in_library(&self) -> bool {
        self.versions.iter().any(|version| version.newest_file.is_some())
    }

    /// Whether the library was given a file of this form after a moment.
    pub(crate) fn added_since(&self, moment: chrono::DateTime<chrono::Utc>) -> bool {
        self.versions.iter().filter_map(|version| version.newest_file).any(|added| added > moment)
    }

    /// Whether a copy of the film is left that lets a fulfilled request stay fulfilled.
    fn film_left(&self) -> bool {
        self.on_silent_server
            || self.in_library()
            || self.others.iter().any(|version| version.newest_file.is_some())
            || self.presence.iter().any(|server| self.form.kept_by().on(server))
    }

    /// The same for a season or album that is asked for.
    fn part_left(&self, number: Option<i32>, foreign_id: Option<&str>) -> bool {
        self.on_silent_server
            || self
                .versions
                .iter()
                .chain(&self.others)
                .flat_map(|version| version.parts.iter())
                .any(|part| part.have > 0 && part.is(number, foreign_id))
            || part_status(
                self.kind,
                self.form.kept_by(),
                number,
                &album_ids(self.versions.iter().chain(&self.others), foreign_id),
                1,
                &self.presence,
            ) != MediaRequestStatus::Approved
    }

    /// Whether the film is there.
    pub(crate) fn film(&self) -> bool {
        if self.by_servers {
            self.presence.iter().any(|server| self.form.on(server))
        } else {
            self.in_library()
        }
    }

    /// Whether the library looks for something of the title.
    fn followed(&self) -> bool {
        self.versions.iter().any(|version| version.followed && !version.parts.is_empty())
    }

    /// What the library has of a season or album, and whether a request for the whole title
    /// counts it: not a season without episodes, nor an album that is neither followed nor
    /// begun.
    fn library_part(
        &self,
        number: Option<i32>,
        foreign_id: Option<&str>,
    ) -> Option<(MediaRequestStatus, bool)> {
        let parts: Vec<&HeldPart> = self
            .versions
            .iter()
            .flat_map(|version| version.parts.iter())
            .filter(|part| part.is(number, foreign_id))
            .collect();
        if parts.is_empty() {
            return None;
        }
        let status = if parts.iter().any(|part| part.full()) {
            MediaRequestStatus::Available
        } else if parts.iter().any(|part| part.have > 0) {
            MediaRequestStatus::PartiallyAvailable
        } else {
            MediaRequestStatus::Approved
        };
        let counted = parts.iter().any(|part| match self.kind {
            Kind::Music => part.followed || part.have > 0,
            _ => part.of > 0,
        });
        Some((status, counted))
    }

    /// The episodes or tracks the library knows of a season or album; 0 when it has none.
    fn length(&self, number: Option<i32>, foreign_id: Option<&str>) -> i32 {
        let parts = self.versions.iter().flat_map(|version| version.parts.iter());
        let longest = parts.filter(|part| part.is(number, foreign_id)).map(|part| part.of).max();
        i32::try_from(longest.unwrap_or(0)).unwrap_or(i32::MAX)
    }

    /// Where a season or album that is asked for stands.
    pub(crate) fn part(
        &self,
        number: Option<i32>,
        foreign_id: Option<&str>,
        expected: i32,
    ) -> MediaRequestStatus {
        if self.by_servers {
            // A request brought over from Seerr does not say how many episodes a season it
            // asks for has; the library does, when it has the series.
            let expected = if expected > 0 { expected } else { self.length(number, foreign_id) };
            let album = album_ids(self.versions.iter().chain(&self.others), foreign_id);
            part_status(self.kind, self.form, number, &album, expected, &self.presence)
        } else {
            self.library_part(number, foreign_id).map_or(MediaRequestStatus::Approved, |(status, _)| status)
        }
    }
}

/// Where something asked for stands, from where it stood and what is found now. What was
/// fulfilled stays so while a copy is left anywhere, in whatever form: a server that has yet
/// to read a new file, one that is turned off, 4K requests that are turned on or an episode
/// announced later take nothing back. With no copy `left`, and servers that can be believed,
/// it was removed.
fn settle(
    stored: MediaRequestStatus,
    found: MediaRequestStatus,
    left: bool,
    servers_read: bool,
) -> MediaRequestStatus {
    use MediaRequestStatus as Status;
    match stored {
        Status::Available | Status::PartiallyAvailable if found == Status::Approved => {
            if left || !servers_read { stored } else { Status::Deleted }
        }
        Status::Available => Status::Available,
        Status::Deleted if found == Status::Approved => Status::Deleted,
        _ => found,
    }
}

/// The status of a request from the status of what it asks for. Once fulfilled it stays so
/// until something of it is removed.
fn whole_status(stored: MediaRequestStatus, parts: &[MediaRequestStatus]) -> MediaRequestStatus {
    use MediaRequestStatus as Status;
    if parts.contains(&Status::Deleted) {
        if parts.iter().any(|s| matches!(s, Status::Available | Status::PartiallyAvailable)) {
            Status::PartiallyAvailable
        } else if parts.iter().any(|s| *s != Status::Deleted) {
            Status::Approved
        } else {
            Status::Deleted
        }
    } else if stored == Status::Available {
        Status::Available
    } else {
        overall(parts)
    }
}

/// The status of the whole from the status of its parts.
fn overall(parts: &[MediaRequestStatus]) -> MediaRequestStatus {
    if !parts.is_empty() && parts.iter().all(|s| *s == MediaRequestStatus::Available) {
        MediaRequestStatus::Available
    } else if parts
        .iter()
        .any(|s| matches!(s, MediaRequestStatus::Available | MediaRequestStatus::PartiallyAvailable))
    {
        MediaRequestStatus::PartiallyAvailable
    } else {
        MediaRequestStatus::Approved
    }
}

impl Users {
    /// Where the media servers have a title, in the standard or the 4K form.
    pub(crate) async fn presence_of(
        &self,
        kind: Kind,
        ids: &BTreeMap<String, String>,
    ) -> Result<Vec<MediaServerPresence>> {
        let Ok(servers) = self.servers() else { return Ok(Vec::new()) };
        Ok(servers.presence(&title_ids(ids), library_kind(kind)).await?)
    }

    /// The copies on the media servers that can be believed for one form of a title. One read
    /// before the title was marked deleted may be of the files that were deleted then: it
    /// counts again once the server was read since and still lists it.
    pub(crate) async fn believed(
        &self,
        presence: &[MediaServerPresence],
        set: &[media_status::Model],
        four_k: bool,
    ) -> Result<Vec<MediaServerPresence>> {
        let Some(deleted) = deleted_at(set, four_k) else { return Ok(presence.to_vec()) };
        let mut out = Vec::new();
        for copy in presence {
            let read_since = server_item::Entity::find()
                .filter(server_item::Column::ServerId.eq(copy.server_id))
                .filter(server_item::Column::ExternalId.eq(copy.external_id.clone()))
                .filter(server_item::Column::SyncedAt.gt(deleted))
                .one(self.conn())
                .await?;
            if read_since.is_some() {
                out.push(copy.clone());
            }
        }
        Ok(out)
    }

    /// The form a request of a media type is for. While 4K requests are turned off for it, a
    /// copy in 4K also fulfils a normal request.
    pub(crate) fn form(&self, media_type: &str, four_k: bool) -> Form {
        Form { four_k, four_k_counts: !self.request_settings().of(media_type).four_k_enabled }
    }

    /// What there is of a title, for a request of the standard or the 4K form that goes to
    /// `version`.
    pub(crate) async fn holding(
        &self,
        media_type: &str,
        kind: Kind,
        ids: &BTreeMap<String, String>,
        four_k: bool,
        version: &str,
    ) -> Result<Holding> {
        let servers = match self.servers() {
            Ok(servers) => servers.rows().await?,
            Err(_) => Vec::new(),
        };
        let asked = self.servers_for(kind, &servers).await?;
        let by_servers = !asked.is_empty();
        let servers_read = asked.iter().all(|row| row.last_sync_at.is_some());
        let form = self.form(media_type, four_k);
        let four_k_name = self.request_settings().of(media_type).four_k_version_name;
        let versions = match library_title_by_ids(self, media_type, kind, ids).await? {
            Some(id) => held(self, kind, &[id]).await?.remove(&id).unwrap_or_default(),
            None => Vec::new(),
        };
        let (versions, mut others): (Vec<Held>, Vec<Held>) = versions.into_iter().partition(|held| {
            in_form(&held.version, &four_k_name, form) || held.version.eq_ignore_ascii_case(version)
        });
        others.retain(|held| in_form(&held.version, &four_k_name, form.kept_by()));
        let presence = self.presence_of(kind, ids).await?;
        let presence = self.believed(&presence, &self.hand_set(media_type, ids).await?, four_k).await?;
        let silent: Vec<i64> = servers.iter().filter(|row| !row.enabled).map(|row| row.id).collect();
        let on_silent_server = self.listed_on(&silent, kind, ids, four_k).await?;
        Ok(Holding { kind, form, by_servers, servers_read, presence, versions, others, on_silent_server })
    }

    /// The media servers that can say whether titles of a kind are there: those turned on that
    /// have a library of the kind turned on, or whose libraries are not known yet.
    async fn servers_for<'a>(
        &self,
        kind: Kind,
        servers: &'a [server::Model],
    ) -> Result<Vec<&'a server::Model>> {
        let mut enabled: Vec<&server::Model> = servers.iter().filter(|row| row.enabled).collect();
        if enabled.is_empty() {
            return Ok(enabled);
        }
        let libraries = server_library::Entity::find()
            .filter(server_library::Column::ServerId.is_in(enabled.iter().map(|row| row.id)))
            .all(self.conn())
            .await?;
        enabled.retain(|row| {
            let mut of_server = libraries.iter().filter(|library| library.server_id == row.id).peekable();
            if of_server.peek().is_none() {
                return row.last_sync_at.is_none();
            }
            of_server.any(|library| {
                let has = MediaServerLibraryKind::parse(&library.kind);
                library.enabled
                    && (has == library_kind(kind)
                        || (has == MediaServerLibraryKind::Mixed && kind != Kind::Music))
            })
        });
        Ok(enabled)
    }

    /// Whether some media servers listed a title when they were last read, in 4K when that is
    /// asked for.
    async fn listed_on(
        &self,
        servers: &[i64],
        kind: Kind,
        ids: &BTreeMap<String, String>,
        four_k: bool,
    ) -> Result<bool> {
        let mut any = Condition::any();
        for (column, scheme) in [
            (server_item::Column::TmdbId, "tmdb"),
            (server_item::Column::TvdbId, "tvdb"),
            (server_item::Column::ImdbId, "imdb"),
            (server_item::Column::MusicbrainzId, "musicbrainz"),
        ] {
            if let Some(id) = ids.get(scheme) {
                any = any.add(column.eq(id.clone()));
            }
        }
        if servers.is_empty() || any.is_empty() {
            return Ok(false);
        }
        let mut found = server_item::Entity::find()
            .filter(server_item::Column::ServerId.is_in(servers.iter().copied()))
            .filter(server_item::Column::Kind.eq(library_kind(kind).as_str()))
            .filter(any);
        if four_k {
            found = found.filter(server_item::Column::Is4k.eq(true));
        }
        Ok(found.one(self.conn()).await?.is_some())
    }

    /// The seasons or albums a request for a whole series or artist leaves out: those that
    /// are there in full, which are not to be fetched again, and those another request asks
    /// for that nobody has decided yet.
    async fn left_out(
        &self,
        row: &request::Model,
        summary: &Summary,
        items: &[request_item::Model],
    ) -> Result<Vec<Part>> {
        if !row.whole || summary.kind == Kind::Movie {
            return Ok(Vec::new());
        }
        let ids: BTreeMap<String, String> = serde_json::from_value(row.ids.clone()).unwrap_or_default();
        let holding = self.holding(&row.media_type, summary.kind, &ids, row.is_4k, &row.version_name).await?;
        let undecided: Vec<i64> = self
            .beside(&row.media_type, &summary.ids, &row.version_name, Some(row.id))
            .await?
            .iter()
            .filter(|other| other.status == MediaRequestStatus::Pending.as_str())
            .map(|other| other.id)
            .collect();
        let elsewhere = request_item::Entity::find()
            .filter(request_item::Column::RequestId.is_in(undecided))
            .all(self.conn())
            .await?;
        let names = |items: &[request_item::Model], part: &Part| {
            items.iter().any(|item| item.number == part.number && item.foreign_id == part.foreign_id)
        };
        Ok(summary
            .parts
            .iter()
            .filter(|part| {
                let foreign_id = part.foreign_id.as_deref();
                !names(items, part)
                    && (names(&elsewhere, part)
                        || holding.part(part.number, foreign_id, part.expected)
                            == MediaRequestStatus::Available)
            })
            .cloned()
            .collect())
    }

    /// How a series added for a request is numbered: as the rule that fits says, else anime
    /// when the title is, so that releases named with absolute numbers are found.
    async fn series_type(
        &self,
        row: &request::Model,
        summary: &Summary,
    ) -> Result<Option<MediaRequestSeriesType>> {
        let rule = self.best_rule(&row.media_type, row.requested_by, &row.version_name, summary).await?;
        Ok(rule
            .and_then(|rule| rule.series_type)
            .or_else(|| is_anime(summary).then_some(MediaRequestSeriesType::Anime)))
    }

    /// The root folder with an id, which has to be one for titles of the media type.
    async fn root_folder_for(&self, media_type: &str, id: i64) -> Result<i64> {
        let folder = self.core().root_folders().get_without_unmapped(id).await?;
        if folder.media_type != media_type {
            return Err(Error::invalid(format!("root folder {} is not for {media_type}", folder.path)));
        }
        Ok(id)
    }

    /// Refuses quality profiles, root folders and tags that a title of the media type cannot
    /// have, for whoever keeps their ids to give them to requests: every request that got one
    /// would fail.
    pub(crate) async fn check_given(
        &self,
        media_type: &str,
        profiles: &[i64],
        root_folders: &[i64],
        tags: &[i64],
    ) -> Result<()> {
        let core = self.core();
        for id in profiles {
            core.library().check_profile(media_type, *id).await?;
        }
        for id in root_folders {
            match self.root_folder_for(media_type, *id).await {
                Err(Error::Core(mediarr_core::Error::NotFound(_))) => {
                    return Err(Error::invalid(format!("root folder {id} does not exist")));
                }
                other => other?,
            };
        }
        if !tags.is_empty() {
            let known = core.tags().list().await?;
            if let Some(id) = tags.iter().find(|id| !known.iter().any(|tag| tag.id == **id)) {
                return Err(Error::invalid(format!("tag {id} does not exist")));
            }
        }
        Ok(())
    }

    /// Refuses request settings that give requests what their media type cannot have. Only
    /// what is new is looked at: the settings are saved as a whole, and a root folder that was
    /// removed since must not keep the others from being changed.
    pub async fn check_request_settings(&self, new: &MediaRequestSettings) -> Result<()> {
        let saved = self.request_settings();
        for (media_type, given) in &new.media {
            let had = saved.of(media_type);
            let fresh = |pairs: [(Option<i64>, Option<i64>); 2]| -> Vec<i64> {
                pairs.into_iter().filter(|(new, old)| new != old).filter_map(|(new, _)| new).collect()
            };
            let profiles =
                fresh([(given.profile_id, had.profile_id), (given.four_k_profile_id, had.four_k_profile_id)]);
            let root_folders = fresh([
                (given.root_folder_id, had.root_folder_id),
                (given.four_k_root_folder_id, had.four_k_root_folder_id),
            ]);
            let tags: Vec<i64> = given
                .tags
                .iter()
                .filter(|id| !had.tags.contains(id))
                .chain(given.four_k_tags.iter().filter(|id| !had.four_k_tags.contains(id)))
                .copied()
                .collect();
            self.check_given(media_type, &profiles, &root_folders, &tags).await?;
        }
        Ok(())
    }

    /// Puts an approved request into the library: the title, made when it is not there, the
    /// request's version, made when the title lacks it, and what was asked for monitored in
    /// it. Then the title is searched for, when the installation can.
    pub(crate) async fn place(&self, row: &request::Model, summary: &Summary) -> Result<Placed> {
        let core = self.core();
        let library = core.library();
        let root_folder_id = match row.root_folder_id {
            Some(id) => self.root_folder_for(&row.media_type, id).await?,
            None => core
                .root_folders()
                .list(Some(&row.media_type))
                .await?
                .into_iter()
                .next()
                .map(|folder| folder.id)
                .ok_or_else(|| {
                    Error::invalid(format!(
                        "there is no root folder for {}; add one in the settings",
                        row.media_type
                    ))
                })?,
        };
        let tags: Vec<i64> = serde_json::from_value(row.tags.clone()).unwrap_or_default();
        // Albums asked for by name bring no others with them: neither those the artist has
        // nor those still to come.
        let named_albums = summary.kind == Kind::Music && !row.whole;
        let version_data = if named_albums {
            serde_json::json!({ "monitorNewItems": "none" })
        } else {
            serde_json::json!({})
        };
        let version = NewVersion {
            name: row.version_name.clone(),
            root_folder_id,
            folder: None,
            profile_id: row.profile_id,
            monitored: true,
            data: version_data.clone(),
            tags: tags.clone(),
            detached_path: None,
        };
        let items = request_item::Entity::find()
            .filter(request_item::Column::RequestId.eq(row.id))
            .all(self.conn())
            .await?;
        let existing = self.library_title(&row.media_type, summary).await?;
        let title_is_new = existing.is_none();
        let mut was_unmonitored = false;
        let mut new_albums = None;
        let left_out = self.left_out(row, summary, &items).await?;
        let (title_id, version_id, fresh_version) = match existing {
            None if library.can_add_from_source(&row.media_type) => {
                // The media type builds its own titles: data, items, the folder name.
                let scheme = preferred_schemes(summary.kind)
                    .iter()
                    .find(|scheme| summary.ids.contains_key(**scheme))
                    .ok_or_else(|| {
                        Error::invalid(format!("{} has no id the library can keep it by", summary.title))
                    })?;
                let mut options = serde_json::json!({ "addMethod": "request" });
                if named_albums || (summary.kind == Kind::Music && !left_out.is_empty()) {
                    // An artist is read in full after it was added, and what it was added
                    // with is applied then. This leaves its albums as they are set below.
                    options["monitor"] = serde_json::json!("unknown");
                }
                if summary.kind == Kind::Series
                    && let Some(series_type) = self.series_type(row, summary).await?
                {
                    options["seriesType"] = serde_json::json!(series_type.as_str());
                }
                let request = mediarr_core::media::library::AddFromSource {
                    media_type: row.media_type.clone(),
                    source: scheme.to_string(),
                    id: summary.ids[*scheme].clone(),
                    root_folder_id,
                    profile_id: row.profile_id,
                    monitored: true,
                    version_data,
                    version_name: Some(row.version_name.clone()),
                    folder: None,
                    tags: Vec::new(),
                    search: false,
                    options,
                };
                let detail = library.add_from_source(request).await?;
                let version = detail
                    .title
                    .versions
                    .first()
                    .ok_or_else(|| Error::Internal("the new title has no version".into()))?;
                if !tags.is_empty() {
                    library
                        .update_version(
                            version.id,
                            mediarr_core::media::library::VersionChange {
                                tags: Some(tags.clone()),
                                ..Default::default()
                            },
                        )
                        .await?;
                }
                (detail.title.id, version.id, true)
            }
            None => {
                let new = new_title(&row.media_type, summary, version, Vec::new())?;
                let detail = library.add_title(new).await?;
                let version = detail
                    .title
                    .versions
                    .first()
                    .ok_or_else(|| Error::Internal("the new title has no version".into()))?;
                (detail.title.id, version.id, true)
            }
            Some(title_id) => {
                let detail = library.get_title(title_id).await?;
                match detail.title.versions.iter().find(|v| v.name.eq_ignore_ascii_case(&row.version_name)) {
                    Some(version) => {
                        was_unmonitored = !version.monitored;
                        // A whole artist is followed from now on, also where an earlier
                        // request for some albums, or anybody else, had turned that off.
                        // Turned on for some albums, a version gets no more than those: as
                        // long as it was off, its choice for albums still to come had no say.
                        let none = version.data.get("monitorNewItems") == Some(&serde_json::json!("none"));
                        if summary.kind == Kind::Music && row.whole && none {
                            new_albums = Some("all");
                        } else if named_albums && was_unmonitored {
                            new_albums = Some("none");
                        }
                        (title_id, version.id, false)
                    }
                    None => {
                        let made = library.add_version(title_id, version).await?;
                        (title_id, made.id, true)
                    }
                }
            }
        };
        // Seasons or albums asked for that the library title does not have yet are added. All
        // of an artist is what its metadata profile keeps, so nothing is added to that.
        let mut asked: Vec<i64> = Vec::new();
        let mut added: Vec<i64> = Vec::new();
        let mut unread: Vec<i64> = Vec::new();
        let mut search_due: Vec<i64> = Vec::new();
        if summary.kind != Kind::Movie {
            let detail = library.get_title(title_id).await?;
            let missing: Vec<_> = items
                .iter()
                .filter(|item| {
                    !detail.items.iter().any(|have| have.parent_id.is_none() && same_part(item, have))
                })
                .filter(|_| summary.kind != Kind::Music || named_albums)
                .collect();
            if !missing.is_empty() {
                let made = new_title(
                    &row.media_type,
                    summary,
                    NewVersion {
                        name: row.version_name.clone(),
                        root_folder_id,
                        folder: None,
                        profile_id: row.profile_id,
                        monitored: true,
                        data: serde_json::json!({}),
                        tags: Vec::new(),
                        detached_path: None,
                    },
                    Vec::new(),
                )?;
                let wanted: Vec<_> = made
                    .items
                    .into_iter()
                    .filter(|new| {
                        missing.iter().any(|item| match item.kind.as_str() {
                            "season" => new.number == item.number,
                            _ => same_album(item.foreign_id.as_deref(), new.foreign_id.as_deref()),
                        })
                    })
                    .map(|mut new| {
                        if named_albums {
                            by_name(&mut new.data);
                        }
                        new
                    })
                    .collect();
                if !wanted.is_empty() {
                    added = library.add_items(title_id, None, wanted).await?;
                }
            }
            let detail = library.get_title(title_id).await?;
            let top: Vec<_> = detail.items.iter().filter(|item| item.parent_id.is_none()).collect();
            // Asking for all of a series does not take in its specials: those are part of a
            // request only when it names them, which the settings can refuse.
            let specials = |have: &Item| have.kind == "season" && have.number == Some(0);
            asked = top
                .iter()
                .filter(|have| {
                    (row.whole && !specials(have) && !left_out.iter().any(|part| is_part(part, have)))
                        || items.iter().any(|item| same_part(item, have))
                })
                .map(|item| item.id)
                .collect();
            if summary.kind == Kind::Music {
                let read = with_tracks(&detail.items);
                let later: Vec<_> =
                    top.iter().filter(|have| asked.contains(&have.id) && !read.contains(&have.id)).collect();
                unread = later.iter().map(|have| have.id).collect();
                search_due = items
                    .iter()
                    .filter(|item| later.iter().any(|have| same_part(item, have)))
                    .map(|item| item.id)
                    .collect();
            }
            if named_albums {
                let kept: Vec<ItemChange> = top
                    .iter()
                    .filter(|item| asked.contains(&item.id) && !added.contains(&item.id))
                    .map(|item| {
                        let mut data = item.data.clone();
                        by_name(&mut data);
                        ItemChange { id: item.id, data: Some(data), ..Default::default() }
                    })
                    .collect();
                library.update_items(title_id, &kept).await?;
            }
            // A version made just now starts with everything monitored, and of one that was
            // not monitored nothing was being fetched: in both, what was not asked for is
            // turned off. A version that was followed keeps what its owner chose.
            if fresh_version || was_unmonitored {
                let others: Vec<i64> =
                    top.iter().map(|item| item.id).filter(|id| !asked.contains(id)).collect();
                if !others.is_empty() {
                    library.set_items_monitored(version_id, &others, false, true).await?;
                }
            }
            if !asked.is_empty() {
                library.set_items_monitored(version_id, &asked, true, true).await?;
            }
        }
        // The search refuses every release for a version nobody monitors.
        if was_unmonitored || new_albums.is_some() {
            let change = mediarr_core::media::library::VersionChange {
                monitored: was_unmonitored.then_some(true),
                data: new_albums.map(|new| serde_json::json!({ "monitorNewItems": new })),
                ..Default::default()
            };
            library.update_version(version_id, change).await?;
        }
        // The tracks of albums added here come with a refresh. The one a new artist gets may
        // have looked at its albums before these were there, so another follows it, which
        // reads only what the first did not.
        if named_albums && !added.is_empty() {
            let (command, body) = if title_is_new {
                (REFRESH_ARTIST_COMMAND, serde_json::json!({ "artistId": title_id }))
            } else {
                (REFRESH_ALBUMS_COMMAND, serde_json::json!({ "albumIds": added }))
            };
            if core.commands().names().contains(&command) {
                core.commands().push(command, body, Priority::High, Trigger::System).await?;
            }
        }
        // The folder of a version added to a title may hold files already.
        let mut scan = fresh_version && !title_is_new;
        let mut note = None;
        if !self.request_settings().of(&row.media_type).search_on_approve {
            // What waits for its tracks may turn out to be there all the same.
        } else if named_albums && asked.is_empty() {
            note = Some("Nothing was searched for: MusicBrainz no longer lists the albums that were asked for under this artist.".to_string());
        } else if core.commands().names().contains(&SEARCH_COMMAND) {
            asked.retain(|id| !unread.contains(id));
            if unread.is_empty() || !asked.is_empty() {
                let mut body =
                    serde_json::json!({ "titleId": title_id, "versionIds": [version_id], "scan": scan });
                scan = false;
                if named_albums || !unread.is_empty() {
                    body["itemIds"] = serde_json::json!(asked);
                }
                core.commands().push(SEARCH_COMMAND, body, Priority::Normal, Trigger::System).await?;
            }
        } else {
            search_due.clear();
            note = Some("Added to the library. No search was started: this installation has no title search; the title is picked up by the next search of wanted items.".to_string());
        }
        if scan {
            let (command, key) = match summary.kind {
                Kind::Movie => ("RescanMovie", "movieId"),
                Kind::Series => ("RescanSeries", "seriesId"),
                Kind::Music => ("RescanFolders", "artistId"),
            };
            if core.commands().names().contains(&command) {
                let body = serde_json::json!({ key: title_id });
                core.commands().push(command, body, Priority::Normal, Trigger::System).await?;
            }
        }
        Ok(Placed { title_id, version_id, note, search_due })
    }

    /// Looks again at the requested albums that waited for their tracks, as far as those are
    /// known now, and searches for them. Without the length of its tracks every release of an
    /// album is refused.
    pub(crate) async fn search_read_albums(&self, stop: Stop<'_>) -> Result<()> {
        let requests: Vec<i64> = request_item::Entity::find()
            .select_only()
            .column(request_item::Column::RequestId)
            .distinct()
            .filter(request_item::Column::SearchDue.eq(true))
            .order_by_asc(request_item::Column::RequestId)
            .into_tuple()
            .all(self.conn())
            .await?;
        for id in requests {
            if stop() {
                break;
            }
            match self.search_albums_of(id).await {
                // It was removed meanwhile.
                Ok(()) | Err(Error::NotFound(_)) => {}
                Err(other) => return Err(other),
            }
        }
        Ok(())
    }

    async fn search_albums_of(&self, id: i64) -> Result<()> {
        // With its tracks came the ids of the releases of an album, and a media server may name
        // one it has by such an id: that album is there already.
        self.refresh_request(id).await?;
        let row = self.request_row(id).await?;
        let due = request_item::Entity::find()
            .filter(request_item::Column::RequestId.eq(id))
            .filter(request_item::Column::SearchDue.eq(true))
            .order_by_asc(request_item::Column::Id)
            .all(self.conn())
            .await?;
        let status = MediaRequestStatus::parse(&row.status);
        let waiting = matches!(status, MediaRequestStatus::Approved | MediaRequestStatus::PartiallyAvailable);
        let detail = match (row.title_id, waiting || status == MediaRequestStatus::Available) {
            (Some(title_id), true) => match self.core().library().get_title(title_id).await {
                Ok(detail) => Some(detail),
                Err(mediarr_core::Error::NotFound(_)) => None,
                Err(other) => return Err(other.into()),
            },
            _ => None,
        };
        let version = detail
            .as_ref()
            .and_then(|detail| detail.title.versions.iter().find(|have| Some(have.id) == row.version_id));
        let mut settled: Vec<i64> = due.iter().map(|item| item.id).collect();
        if let (Some(detail), Some(version)) = (&detail, version) {
            let title_id = detail.title.id;
            let album = |item| detail.items.iter().find(|have| same_part(item, have));
            let (there, missing): (Vec<_>, Vec<_>) = due
                .iter()
                .partition(|item| MediaRequestStatus::parse(&item.status) == MediaRequestStatus::Available);
            // As when a whole artist is asked for, what is there is not followed, or the next
            // release of it would be fetched. An album this version has files of stays followed.
            let held = held(self, Kind::Music, &[title_id]).await?.remove(&title_id).unwrap_or_default();
            let begun = |have: &Item| {
                held.iter()
                    .filter(|held| held.version == version.name)
                    .flat_map(|held| held.parts.iter())
                    .any(|part| part.have > 0 && part.is(None, have.foreign_id.as_deref()))
            };
            let elsewhere: Vec<i64> =
                there.into_iter().filter_map(album).filter(|have| !begun(have)).map(|have| have.id).collect();
            if !elsewhere.is_empty() {
                self.core().library().set_items_monitored(version.id, &elsewhere, false, true).await?;
            }
            if waiting {
                let read = with_tracks(&detail.items);
                let unread: Vec<i64> = missing
                    .iter()
                    .filter(|item| album(item).is_some_and(|have| !read.contains(&have.id)))
                    .map(|item| item.id)
                    .collect();
                settled.retain(|id| !unread.contains(id));
                let mut wanted: Vec<i64> =
                    missing.into_iter().filter_map(album).map(|have| have.id).collect();
                wanted.retain(|id| read.contains(id));
                if !wanted.is_empty() && self.request_settings().of(&row.media_type).search_on_approve {
                    let mut body = serde_json::json!({ "titleId": title_id, "versionIds": [version.id] });
                    if !row.whole || wanted.len() < due.len() {
                        body["itemIds"] = serde_json::json!(wanted);
                    }
                    self.core()
                        .commands()
                        .push(SEARCH_COMMAND, body, Priority::Normal, Trigger::System)
                        .await?;
                }
            }
        }
        if !settled.is_empty() {
            self.set_search_due(&settled, false).await?;
        }
        Ok(())
    }

    /// Notes for some albums of a request whether they are still to be searched for.
    pub(crate) async fn set_search_due(&self, items: &[i64], due: bool) -> Result<()> {
        request_item::Entity::update_many()
            .col_expr(request_item::Column::SearchDue, Expr::value(due))
            .filter(request_item::Column::Id.is_in(items.iter().copied()))
            .exec(self.conn())
            .await?;
        Ok(())
    }

    /// The library title a summary already is, found by any of its ids.
    pub(crate) async fn library_title(&self, media_type: &str, summary: &Summary) -> Result<Option<i64>> {
        library_title_by_ids(self, media_type, summary.kind, &summary.ids).await
    }

    /// Sets the status of an approved request from what the media servers have, or without
    /// one from the files of the library. One that nobody has decided yet becomes available
    /// too when all it asks for has come another way; until then it goes on waiting.
    pub(crate) async fn refresh_request(&self, id: i64) -> Result<()> {
        let row = self.request_row(id).await?;
        let status = MediaRequestStatus::parse(&row.status);
        let undecided = status == MediaRequestStatus::Pending;
        if !undecided && !status.approved() {
            return Ok(());
        }
        let kind = self.kind_of(&row.media_type)?;
        let ids: BTreeMap<String, String> = serde_json::from_value(row.ids.clone()).unwrap_or_default();
        let set = self.hand_set(&row.media_type, &ids).await?;
        let holding = self.holding(&row.media_type, kind, &ids, row.is_4k, &row.version_name).await?;
        // A server may still list what was deleted; that does not fulfil the request anew. A
        // file added to the library since then does.
        let ended = over(&row, &set);
        if ended && !deleted_at(&set, row.is_4k).is_some_and(|deleted| holding.added_since(deleted)) {
            return self.take_back(row).await;
        }
        // What was asked for after it was deleted is not there because a server still lists it.
        if undecided && deleted_at(&set, row.is_4k).is_some_and(|deleted| !holding.added_since(deleted)) {
            return Ok(());
        }
        let items = request_item::Entity::find()
            .filter(request_item::Column::RequestId.eq(id))
            .all(self.conn())
            .await?;
        let mut returned = status == MediaRequestStatus::Deleted;
        let mut changed = Vec::new();
        let next = if kind == Kind::Movie {
            let found =
                if holding.film() { MediaRequestStatus::Available } else { MediaRequestStatus::Approved };
            settle(status, found, holding.film_left(), holding.servers_read)
        } else {
            let lengths = self.missing_lengths(&row, kind, &holding, &items).await;
            let mut statuses = Vec::new();
            for item in &items {
                let foreign_id = item.foreign_id.as_deref();
                let stored = MediaRequestStatus::parse(&item.status);
                returned |= stored == MediaRequestStatus::Deleted;
                let library = holding.library_part(item.number, foreign_id);
                let expected = match lengths.get(&item.id) {
                    Some(length) => *length,
                    None => Some(item.expected),
                };
                let found = match expected {
                    Some(expected) => holding.part(item.number, foreign_id, expected),
                    None => MediaRequestStatus::PartiallyAvailable,
                };
                let left = holding.part_left(item.number, foreign_id);
                let part = settle(stored, found, left, holding.servers_read);
                // Of a whole artist that is followed only the albums that are followed are
                // waited for: nothing fetches what its metadata profile leaves out.
                let by_library = !holding.by_servers || (kind == Kind::Music && holding.followed());
                let counted = if undecided {
                    // The library does not follow yet what only this request asks for.
                    kind == Kind::Music || library.is_none_or(|(_, counted)| counted)
                } else {
                    library.is_some_and(|(_, counted)| counted)
                };
                if !by_library
                    || !matches!(part, MediaRequestStatus::Approved | MediaRequestStatus::Pending)
                    || !row.whole
                    || counted
                {
                    statuses.push(part);
                }
                let expected = expected.unwrap_or(item.expected);
                if stored != part || expected != item.expected {
                    let mut active: request_item::ActiveModel = item.clone().into();
                    active.status = Set(part.as_str().into());
                    active.expected = Set(expected);
                    changed.push(active);
                }
            }
            whole_status(status, &statuses)
        };
        let _claim = if undecided {
            if next != MediaRequestStatus::Available {
                return Ok(());
            }
            // Whoever decides or changes it at this moment has the say.
            let Ok(claim) = self.deciding(id) else { return Ok(()) };
            if self.request_row(id).await? != row {
                return Ok(());
            }
            Some(claim)
        } else {
            None
        };
        for item in changed {
            item.update(self.conn()).await?;
        }
        // One that is over says what came back, but stays over: nothing looks for the rest of
        // what it asked for, which has to be free to be asked for anew.
        let moved_at = if ended { row.updated_at } else { mediarr_db::now() };
        // What comes back after it was removed was announced when it first arrived.
        self.move_to(row, next, moved_at, returned).await
    }

    /// Marks as deleted what a request had been given of a title that was marked deleted. The
    /// time it last moved is left as it was: by that it is known to be over.
    async fn take_back(&self, row: request::Model) -> Result<()> {
        let given = [MediaRequestStatus::Available.as_str(), MediaRequestStatus::PartiallyAvailable.as_str()];
        if !given.contains(&row.status.as_str()) {
            return Ok(());
        }
        let deleted = MediaRequestStatus::Deleted.as_str();
        request_item::Entity::update_many()
            .col_expr(request_item::Column::Status, Expr::value(deleted))
            .filter(request_item::Column::RequestId.eq(row.id))
            .filter(request_item::Column::Status.is_in(given))
            .exec(self.conn())
            .await?;
        let moved = request::Entity::update_many()
            .col_expr(request::Column::Status, Expr::value(deleted))
            .filter(request::Column::Id.eq(row.id))
            .filter(request::Column::Status.eq(row.status))
            .exec(self.conn())
            .await?;
        if moved.rows_affected > 0 {
            let view = self.request_view(row.id).await?;
            self.core().events().publish("mediaRequest", Action::Updated, Some(row.id), &view);
        }
        Ok(())
    }

    /// How many episodes the seasons of a request have that neither it nor the library
    /// knows the length of, as those brought over from Seerr, by the id of what is asked for.
    /// The provider is asked once a media server has something of them; none when it does not
    /// answer, and nobody can say yet whether the season is all there.
    async fn missing_lengths(
        &self,
        row: &request::Model,
        kind: Kind,
        holding: &Holding,
        items: &[request_item::Model],
    ) -> HashMap<i64, Option<i32>> {
        let unknown: Vec<&request_item::Model> = items
            .iter()
            .filter(|item| kind == Kind::Series && holding.by_servers && item.expected <= 0)
            .filter(|item| holding.length(item.number, None) == 0)
            .filter(|item| holding.part(item.number, None, 0) != MediaRequestStatus::Approved)
            .collect();
        if unknown.is_empty() {
            return HashMap::new();
        }
        let parts = match self.summary(&row.media_type, &row.source, &row.foreign_id).await {
            Ok((summary, _)) => Some(summary.parts),
            Err(error) => {
                tracing::debug!(request = row.id, %error, "how long the seasons of the request are is not known");
                None
            }
        };
        let length = |item: &request_item::Model| {
            let parts = parts.as_ref()?;
            let part = parts.iter().find(|part| part.number == item.number);
            // What the provider knows nothing of is taken for complete, or it would never be.
            Some(part.map_or(1, |part| part.expected.max(1)))
        };
        unknown.into_iter().map(|item| (item.id, length(item))).collect()
    }

    /// Moves a request to a status, telling the requester when it became available unless
    /// `quiet`.
    async fn move_to(
        &self,
        row: request::Model,
        next: MediaRequestStatus,
        moved_at: chrono::DateTime<chrono::Utc>,
        quiet: bool,
    ) -> Result<()> {
        let id = row.id;
        if MediaRequestStatus::parse(&row.status) == next {
            return Ok(());
        }
        // Imports, media servers and the regular look at all requests may find the same at
        // once: only the first of them tells of it.
        let moved = request::Entity::update_many()
            .col_expr(request::Column::Status, Expr::value(next.as_str()))
            .col_expr(request::Column::UpdatedAt, Expr::value(moved_at))
            .filter(request::Column::Id.eq(id))
            .filter(request::Column::Status.eq(row.status))
            .exec(self.conn())
            .await?;
        if moved.rows_affected == 0 {
            return Ok(());
        }
        let view = self.request_view(id).await?;
        self.core().events().publish("mediaRequest", Action::Updated, Some(id), &view);
        if next == MediaRequestStatus::Available && !quiet {
            self.notify_request(NotificationType::RequestAvailable, &view).await;
        }
        Ok(())
    }

    /// Follows every approved request: what has arrived, and what was fulfilled and has been
    /// removed since.
    pub async fn refresh_availability(&self, stop: Stop<'_>) -> Result<Looked> {
        let rows = self.requests_in(&FOLLOWED).await?;
        Ok(self.refresh_all(rows, stop).await)
    }

    /// Follows the requests still waiting for something, for the many times a media server
    /// sync reports. Ends when Mediarr does.
    pub(crate) async fn refresh_waiting(&self) -> Result<u64> {
        let stop = || self.core().closing();
        self.refresh_undecided(&stop).await?;
        let rows = self.requests_in(&["approved", "partiallyAvailable"]).await?;
        Ok(self.refresh_all(rows, &stop).await.changed)
    }

    /// The status of a title was set or cleared by hand: its requests are looked at again at
    /// once. What cannot be read now is left to the regular look at all requests.
    pub(crate) async fn marked(&self, media_type: &str, source: &str, foreign_id: &str) {
        let mut rows = match self.requests_in(&FOLLOWED).await {
            Ok(rows) => rows,
            Err(error) => {
                tracing::warn!(media_type, source, foreign_id, %error, "the requests of a title could not be read");
                return;
            }
        };
        rows.retain(|row| {
            let ids: BTreeMap<String, String> = serde_json::from_value(row.ids.clone()).unwrap_or_default();
            row.media_type == media_type && ids.get(source).is_some_and(|id| id == foreign_id)
        });
        self.refresh_all(rows, &|| false).await;
    }

    async fn requests_in(&self, statuses: &[&str]) -> Result<Vec<request::Model>> {
        Ok(request::Entity::find()
            .filter(request::Column::Status.is_in(statuses.iter().copied()))
            .all(self.conn())
            .await?)
    }

    /// Looks at some requests again, one after the other until `stop`.
    async fn refresh_all(&self, rows: Vec<request::Model>, stop: Stop<'_>) -> Looked {
        let mut looked = Looked { all: rows.len(), ..Looked::default() };
        for row in rows {
            if stop() {
                break;
            }
            looked.done += 1;
            let before = row.status.clone();
            let id = row.id;
            if let Err(error) = self.refresh_request(id).await {
                tracing::warn!(request = id, %error, "the availability of the request could not be read");
                continue;
            }
            if self.request_row(id).await.map(|r| r.status != before).unwrap_or(false) {
                looked.changed += 1;
            }
        }
        looked
    }

    /// Files of a library title were imported: its requests are looked at again at once.
    pub(crate) async fn imported(&self, title_id: i64) -> Result<()> {
        let mut rows = request::Entity::find()
            .filter(request::Column::TitleId.eq(title_id))
            .filter(request::Column::Status.is_in(["approved", "partiallyAvailable"]))
            .all(self.conn())
            .await?;
        rows.extend(self.undecided_for(title_id).await?);
        for row in rows {
            self.refresh_request(row.id).await?;
        }
        Ok(())
    }

    /// Looks at the requests nobody has decided yet: whether all they ask for is there by now.
    async fn refresh_undecided(&self, stop: Stop<'_>) -> Result<()> {
        for row in self.requests_in(&["pending"]).await? {
            if stop() {
                break;
            }
            if let Err(error) = self.refresh_request(row.id).await {
                tracing::warn!(request = row.id, %error, "the availability of the request could not be read");
            }
        }
        Ok(())
    }

    /// The requests nobody has decided yet for a library title. They name it only by its ids:
    /// a request is given its title when it is approved.
    async fn undecided_for(&self, title_id: i64) -> Result<Vec<request::Model>> {
        let mut rows = self.requests_in(&["pending"]).await?;
        if rows.is_empty() {
            return Ok(rows);
        }
        let Some(title) = title::Entity::find_by_id(title_id).one(self.conn()).await? else {
            return Ok(Vec::new());
        };
        let links = title_link::Entity::find()
            .filter(title_link::Column::TitleId.eq(title_id))
            .all(self.conn())
            .await?;
        rows.retain(|row| {
            let ids: BTreeMap<String, String> = serde_json::from_value(row.ids.clone()).unwrap_or_default();
            row.media_type == title.media_type
                && ids.iter().any(|(scheme, id)| {
                    let key = mediarr_core::text::id_key(&format!("{scheme}:{id}"));
                    title.foreign_key.as_ref() == Some(&key)
                        || links.iter().any(|link| link.source == *scheme && link.value == *id)
                })
        });
        Ok(rows)
    }
}

fn same_part(item: &request_item::Model, have: &Item) -> bool {
    match item.kind.as_str() {
        "season" => have.kind == "season" && have.number == item.number,
        _ => have.kind == "album" && same_album(item.foreign_id.as_deref(), have.foreign_id.as_deref()),
    }
}

fn is_part(part: &Part, have: &Item) -> bool {
    match part.kind {
        "season" => have.kind == "season" && have.number == part.number,
        _ => have.kind == "album" && same_album(part.foreign_id.as_deref(), have.foreign_id.as_deref()),
    }
}

/// The albums whose tracks are known, by the items of their artist.
fn with_tracks(items: &[Item]) -> HashSet<i64> {
    let album_of: HashMap<i64, i64> = items.iter().filter_map(|i| Some((i.id, i.parent_id?))).collect();
    items
        .iter()
        .filter(|item| item.kind == "track")
        .filter_map(|track| album_of.get(&track.parent_id?).copied())
        .collect()
}

/// Marks the data of an album as asked for by name: as one added by hand, it stays in the
/// library when the artist's metadata profile would leave it out.
fn by_name(data: &mut serde_json::Value) {
    data["addedManually"] = serde_json::json!(true);
}

/// Whether two MusicBrainz ids are of the same album.
pub(crate) fn same_album(a: Option<&str>, b: Option<&str>) -> bool {
    matches!((a, b), (Some(a), Some(b)) if a.eq_ignore_ascii_case(b))
}

/// The library titles one id at a provider names: the one kept by it, and those linked to
/// it. A series is kept by its TheTVDB id, so its TMDB id is only a link.
#[derive(Debug, Default, Clone)]
pub(crate) struct Named {
    pub kept: Option<i64>,
    pub linked: Vec<i64>,
}

impl Named {
    /// Every title named, the one kept by the id first.
    pub(crate) fn all(&self) -> Vec<i64> {
        let others = self.linked.iter().copied().filter(|id| Some(*id) != self.kept);
        self.kept.into_iter().chain(others).collect()
    }
}

/// The library titles of a media type that some ids at one provider name, by id.
pub(crate) async fn library_titles(
    users: &Users,
    media_type: &str,
    scheme: &str,
    ids: &[String],
) -> Result<HashMap<String, Named>> {
    let scheme = scheme.trim().to_ascii_lowercase();
    let mut out: HashMap<String, Named> = HashMap::new();
    for some in ids.chunks(500) {
        let keys: HashMap<String, &String> = some
            .iter()
            .map(|id| (mediarr_core::text::id_key(&format!("{scheme}:{}", id.trim())), id))
            .collect();
        let kept = title::Entity::find()
            .filter(title::Column::MediaType.eq(media_type))
            .filter(title::Column::ForeignKey.is_in(keys.keys().cloned()))
            .all(users.conn())
            .await?;
        for row in kept {
            if let Some(id) = row.foreign_key.as_ref().and_then(|key| keys.get(key)) {
                out.entry((*id).clone()).or_default().kept = Some(row.id);
            }
        }
        let values: HashMap<&str, &String> = some.iter().map(|id| (id.trim(), id)).collect();
        let linked = title_link::Entity::find()
            .filter(title_link::Column::MediaType.eq(media_type))
            .filter(title_link::Column::Source.eq(scheme.clone()))
            .filter(title_link::Column::Value.is_in(values.keys().copied()))
            .order_by_asc(title_link::Column::TitleId)
            .all(users.conn())
            .await?;
        for row in linked {
            if let Some(id) = values.get(row.value.as_str()) {
                out.entry((*id).clone()).or_default().linked.push(row.title_id);
            }
        }
    }
    Ok(out)
}

/// The library title with any of `ids`: one kept by such an id before one linked to it.
pub(crate) async fn library_title_by_ids(
    users: &Users,
    media_type: &str,
    kind: Kind,
    ids: &BTreeMap<String, String>,
) -> Result<Option<i64>> {
    let mut linked = None;
    for scheme in preferred_schemes(kind) {
        let Some(id) = ids.get(*scheme) else { continue };
        let found = library_titles(users, media_type, scheme, std::slice::from_ref(id)).await?;
        let Some(named) = found.get(id) else { continue };
        if named.kept.is_some() {
            return Ok(named.kept);
        }
        linked = linked.or_else(|| named.linked.first().copied());
    }
    Ok(linked)
}

/// Whether a version of a library title is of a form: the 4K version is known by its name,
/// and every other version is a normal one.
pub(crate) fn in_form(version: &str, four_k_name: &str, form: Form) -> bool {
    let four_k = version.trim().eq_ignore_ascii_case(four_k_name.trim());
    if form.four_k { four_k } else { !four_k || form.four_k_counts }
}

/// A season or album of a library title, in one version.
#[derive(Debug, Clone)]
pub(crate) struct HeldPart {
    pub kind: String,
    pub number: Option<i32>,
    pub foreign_id: Option<String>,
    pub followed: bool,
    /// The episodes or tracks that have a file, out of `of`.
    pub have: usize,
    pub of: usize,
    /// The MusicBrainz ids of the releases of an album.
    pub releases: Vec<String>,
}

impl HeldPart {
    /// Whether this is the season of a number, or the album of a MusicBrainz id.
    pub(crate) fn is(&self, number: Option<i32>, foreign_id: Option<&str>) -> bool {
        match number {
            Some(number) => self.kind == "season" && self.number == Some(number),
            None => self.kind == "album" && same_album(self.foreign_id.as_deref(), foreign_id),
        }
    }

    fn full(&self) -> bool {
        self.have > 0 && self.have >= self.of
    }

    /// Whether the title is all there only with this part: a season that has episodes, an
    /// album that is followed or was begun.
    fn counts(&self, kind: Kind, specials: bool) -> bool {
        match kind {
            Kind::Music => self.followed || self.have > 0,
            _ => self.of > 0 && (specials || self.number != Some(0)),
        }
    }

    pub(crate) fn availability(&self) -> MediaAvailability {
        if self.full() {
            MediaAvailability::Available
        } else if self.have > 0 {
            MediaAvailability::PartiallyAvailable
        } else if self.followed {
            MediaAvailability::Processing
        } else {
            MediaAvailability::Unknown
        }
    }
}

/// What one version of a library title has on disk and still looks for.
#[derive(Debug, Clone)]
pub(crate) struct Held {
    pub version: String,
    /// Monitored, itself and something in it.
    pub followed: bool,
    /// When its latest file was added; none without files.
    pub newest_file: Option<chrono::DateTime<chrono::Utc>>,
    pub parts: Vec<HeldPart>,
}

impl Held {
    /// What this version has of the whole title. A series is all there when every episode
    /// has a file, an artist when every album that is followed or was begun is complete.
    pub(crate) fn availability(&self, kind: Kind, specials: bool) -> MediaAvailability {
        if self.newest_file.is_none() {
            return if self.followed { MediaAvailability::Processing } else { MediaAvailability::Unknown };
        }
        if kind == Kind::Movie || all_there(kind, specials, &[self], &[]) {
            MediaAvailability::Available
        } else {
            MediaAvailability::PartiallyAvailable
        }
    }
}

/// Whether some versions of a series or artist have all of it between them, together with
/// what has `arrived` for its requests, which also tells what is only on the media servers.
pub(crate) fn all_there(
    kind: Kind,
    specials: bool,
    versions: &[&Held],
    arrived: &[&request_item::Model],
) -> bool {
    let parts = || versions.iter().flat_map(|version| version.parts.iter());
    let mut counted = parts().filter(|part| part.counts(kind, specials)).peekable();
    counted.peek().is_some()
        && counted.all(|part| {
            parts().any(|have| have.full() && have.is(part.number, part.foreign_id.as_deref()))
                || arrived.iter().any(|item| part.is(item.number, item.foreign_id.as_deref()))
        })
}

/// The ids a media server may know an album by: its own at MusicBrainz, and those of its
/// releases that the library knows, for a server that names the release of its files.
pub(crate) fn album_ids<'a>(
    versions: impl IntoIterator<Item = &'a Held>,
    foreign_id: Option<&'a str>,
) -> Vec<&'a str> {
    let releases = versions
        .into_iter()
        .flat_map(|version| version.parts.iter())
        .filter(|part| part.kind == "album" && same_album(part.foreign_id.as_deref(), foreign_id))
        .flat_map(|part| part.releases.iter().map(String::as_str));
    foreign_id.into_iter().chain(releases).collect()
}

/// What each version of some library titles has and follows, by title.
pub(crate) async fn held(users: &Users, kind: Kind, title_ids: &[i64]) -> Result<HashMap<i64, Vec<Held>>> {
    let mut out: HashMap<i64, Vec<Held>> = HashMap::new();
    for some in title_ids.chunks(200) {
        let versions = title_version::Entity::find()
            .filter(title_version::Column::TitleId.is_in(some.iter().copied()))
            .all(users.conn())
            .await?;
        let mut filed: HashMap<i64, HashSet<i64>> = HashMap::new();
        let mut newest: HashMap<i64, chrono::DateTime<chrono::Utc>> = HashMap::new();
        let files: Vec<(i64, serde_json::Value, chrono::DateTime<chrono::Utc>)> = media_file::Entity::find()
            .filter(media_file::Column::TitleId.is_in(some.iter().copied()))
            .select_only()
            .column(media_file::Column::VersionId)
            .column(media_file::Column::ItemIds)
            .column(media_file::Column::AddedAt)
            .into_tuple()
            .all(users.conn())
            .await?;
        for (version, items, added) in files {
            let items: Vec<i64> = serde_json::from_value(items).unwrap_or_default();
            filed.entry(version).or_default().extend(items);
            let latest = newest.entry(version).or_insert(added);
            *latest = added.max(*latest);
        }
        // A film has no parts.
        let mut items = Vec::new();
        let mut monitored: HashSet<(i64, i64)> = HashSet::new();
        if kind != Kind::Movie {
            items = item::Entity::find()
                .filter(item::Column::TitleId.is_in(some.iter().copied()))
                .all(users.conn())
                .await?;
            monitored = version_item::Entity::find()
                .filter(version_item::Column::VersionId.is_in(versions.iter().map(|v| v.id)))
                .filter(version_item::Column::Monitored.eq(true))
                .select_only()
                .column(version_item::Column::VersionId)
                .column(version_item::Column::ItemId)
                .into_tuple::<(i64, i64)>()
                .all(users.conn())
                .await?
                .into_iter()
                .collect();
        }
        let mut below: HashMap<i64, Vec<i64>> = HashMap::new();
        let mut releases: HashMap<i64, Vec<String>> = HashMap::new();
        let mut parts: HashMap<i64, Vec<&item::Model>> = HashMap::new();
        for item in &items {
            if let ("release", Some(album), Some(id)) = (item.kind.as_str(), item.parent_id, &item.foreign_id)
            {
                releases.entry(album).or_default().push(id.clone());
            }
            match item.parent_id {
                Some(parent) => below.entry(parent).or_default().push(item.id),
                None => parts.entry(item.title_id).or_default().push(item),
            }
        }
        let below = |id: i64| below.get(&id).map(Vec::as_slice).unwrap_or_default();
        for version in versions {
            let files = filed.get(&version.id);
            let has = |id: &i64| files.is_some_and(|f| f.contains(id));
            let on = |id: i64| monitored.contains(&(version.id, id));
            let count = |units: &[i64]| (units.iter().filter(|id| has(id)).count(), units.len());
            let parts: Vec<HeldPart> = parts
                .get(&version.title_id)
                .into_iter()
                .flatten()
                .map(|part| {
                    let (have, of, followed) = if part.kind == "album" {
                        // An album is complete when one of its releases has every track.
                        let (have, of) = below(part.id)
                            .iter()
                            .map(|release| count(below(*release)))
                            .max_by_key(|(have, of)| (*have > 0 && have == of, *have))
                            .unwrap_or_default();
                        (have, of, on(part.id))
                    } else {
                        let (have, of) = count(below(part.id));
                        (have, of, on(part.id) || below(part.id).iter().any(|id| on(*id)))
                    };
                    HeldPart {
                        kind: part.kind.clone(),
                        number: part.number,
                        foreign_id: part.foreign_id.clone(),
                        followed: version.monitored && followed,
                        have,
                        of,
                        releases: releases.get(&part.id).cloned().unwrap_or_default(),
                    }
                })
                .collect();
            out.entry(version.title_id).or_default().push(Held {
                followed: version.monitored
                    && (kind == Kind::Movie || parts.is_empty() || parts.iter().any(|p| p.followed)),
                newest_file: newest.get(&version.id).copied(),
                version: version.name,
                parts,
            });
        }
    }
    Ok(out)
}
