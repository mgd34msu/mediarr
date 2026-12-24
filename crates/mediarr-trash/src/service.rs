//! The guide sync: which guide is in use, what the user picked from it, what a sync would do,
//! applying it, and the record of applied syncs.

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;

use chrono::Utc;
use mediarr_core::announce::Body;
use mediarr_core::events::{Action, EventBus};
use mediarr_core::paging::{Page, Paging};
use mediarr_core::scheduler::Scheduler;
use mediarr_core::settings::{Section, SettingsStore};
use mediarr_core::{Error, Result};
use mediarr_db::Db;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder, QuerySelect,
};
use mediarr_http::HttpClient;
use mediarr_releases::profiles::FormatScore;
use mediarr_releases::service::{FormatScoreInput, QualityProfileInput, ReleaseMediaType, Releases};
use serde_json::{Value, json};
use tokio::sync::{Mutex, RwLock};

use crate::entity::{cache, history, link, pin, preview, selection};
use crate::guide::{App, Guide, Origin};
use crate::model::*;
use crate::plan::{
    self, Context, FORMAT_LINK, NAMING_LINK, PROFILE_FIELDS, PROFILE_LINK, Planned, SIZES_LINK, Work,
};
use crate::source::{self, Head};

/// Name of the scheduled command.
pub const COMMAND: &str = "TrashGuideSync";
/// Event resource of the sync.
pub const RESOURCE: &str = "trashSync";

/// What the service is built from.
#[derive(Debug, Clone)]
pub struct Parts {
    pub db: Db,
    pub http: HttpClient,
    pub events: EventBus,
    pub settings: SettingsStore,
    pub scheduler: Scheduler,
    pub releases: Arc<Releases>,
}

#[derive(Debug)]
struct Loaded {
    guide: Arc<Guide>,
    state: TrashGuideState,
    /// The settings it was loaded for.
    source: SourceKind,
    reference: String,
}

#[derive(Debug)]
struct Inner {
    parts: Parts,
    bundled: std::sync::OnceLock<Arc<Guide>>,
    loaded: RwLock<Option<Loaded>>,
    /// One sync at a time.
    applying: Mutex<()>,
    /// How often what a preview is made of was changed here, held while a preview is stored
    /// or discarded, so that one worked out before a change is not kept after it.
    changes: Mutex<u64>,
}

/// The guide sync, put into the core under its type.
#[derive(Debug, Clone)]
pub struct Trash {
    inner: Arc<Inner>,
}

fn json_error(error: serde_json::Error) -> Error {
    Error::Internal(format!("guide data could not be read: {error}"))
}

fn state_of(
    guide: &Guide,
    fetched_at: Option<chrono::DateTime<Utc>>,
    checked_at: Option<chrono::DateTime<Utc>>,
) -> TrashGuideState {
    TrashGuideState {
        origin: guide.origin,
        commit: guide.commit.clone(),
        fetched_at,
        checked_at,
        fallback_reason: None,
        problems: guide.problems.clone(),
    }
}

impl Trash {
    pub fn new(parts: Parts) -> Self {
        Self {
            inner: Arc::new(Inner {
                parts,
                bundled: std::sync::OnceLock::new(),
                loaded: RwLock::new(None),
                applying: Mutex::new(()),
                changes: Mutex::new(0),
            }),
        }
    }

    fn db(&self) -> &Db {
        &self.inner.parts.db
    }

    fn releases(&self) -> &Releases {
        &self.inner.parts.releases
    }

    pub fn settings(&self) -> TrashSettings {
        self.inner.parts.settings.get::<TrashSettings>()
    }

    fn bundled(&self) -> Arc<Guide> {
        self.inner.bundled.get_or_init(|| Arc::new(source::bundled())).clone()
    }

    // ----- settings ---------------------------------------------------------------------------

    pub async fn settings_view(&self) -> Result<TrashSettingsView> {
        let task = self.inner.parts.scheduler.get(COMMAND).await?;
        let (_, state) = self.guide(false).await?;
        Ok(TrashSettingsView {
            settings: self.settings(),
            interval_minutes: task.interval_secs / 60,
            min_interval_minutes: task.min_interval_secs / 60,
            max_interval_minutes: task.max_interval_secs / 60,
            guide: state,
        })
    }

    pub async fn set_settings(&self, input: TrashSettingsInput) -> Result<TrashSettingsView> {
        self.inner.parts.events.allow_change()?;
        let mut settings = input.settings;
        settings.reference = settings.reference.trim().to_string();
        let interval = input
            .interval_minutes
            .checked_mul(60)
            .ok_or_else(|| Error::invalid("that interval is too long"))?;
        settings.validate().map_err(Error::invalid)?;
        // The interval first: the task refuses one outside its limits, and then nothing of
        // what was sent may be saved.
        self.inner.parts.scheduler.set_interval(COMMAND, interval).await?;
        self.inner.parts.settings.set(&settings).await?;
        self.discard_preview().await?;
        self.settings_view().await
    }

    // ----- the guide --------------------------------------------------------------------------

    /// The guide in use. With `refresh`, GitHub is asked whether it changed (when the
    /// settings say to read it from there); otherwise what was read last is used.
    pub async fn guide(&self, refresh: bool) -> Result<(Arc<Guide>, TrashGuideState)> {
        let settings = self.settings();
        if !refresh
            && let Some(loaded) = self.inner.loaded.read().await.as_ref()
            && loaded.source == settings.source
            && loaded.reference == settings.reference
        {
            return Ok((loaded.guide.clone(), loaded.state.clone()));
        }
        let (guide, state) = match settings.source {
            SourceKind::Bundled => {
                let guide = self.bundled();
                let state = state_of(&guide, None, None);
                (guide, state)
            }
            SourceKind::Github => self.github_guide(&settings.reference, refresh).await?,
        };
        *self.inner.loaded.write().await = Some(Loaded {
            guide: guide.clone(),
            state: state.clone(),
            source: settings.source,
            reference: settings.reference.clone(),
        });
        Ok((guide, state))
    }

    async fn cached(&self, reference: &str) -> Result<Option<cache::Model>> {
        Ok(cache::Entity::find().filter(cache::Column::Reference.eq(reference)).one(self.db().conn()).await?)
    }

    fn from_cache(row: &cache::Model) -> Option<Guide> {
        if row.format != i32::try_from(crate::guide::FORMAT).unwrap_or(0) {
            return None;
        }
        serde_json::from_str(&row.guide).ok()
    }

    /// The bundled guide in place of GitHub's, saying why.
    fn fallback(&self, reason: String) -> (Arc<Guide>, TrashGuideState) {
        let guide = self.bundled();
        let mut state = state_of(&guide, None, None);
        state.fallback_reason = Some(reason);
        (guide, state)
    }

    async fn github_guide(&self, reference: &str, refresh: bool) -> Result<(Arc<Guide>, TrashGuideState)> {
        if !source::valid_ref(reference) {
            return Ok(self.fallback(format!("{reference:?} is not a branch, tag or commit")));
        }
        let cached = self.cached(reference).await?;
        let cached_guide = cached.as_ref().and_then(Self::from_cache);
        if !refresh {
            return Ok(match (cached.as_ref(), cached_guide) {
                (Some(row), Some(guide)) => {
                    let state = state_of(&guide, Some(row.fetched_at), Some(row.checked_at));
                    (Arc::new(guide), state)
                }
                _ => self.fallback(
                    "the guide has not been read from GitHub yet; check for updates to read it".into(),
                ),
            });
        }
        let http = &self.inner.parts.http;
        let etag = cached.as_ref().filter(|_| cached_guide.is_some()).and_then(|row| row.etag.clone());
        let head = match source::head(http, reference, etag.as_deref()).await {
            Ok(head) => head,
            Err(error) => {
                tracing::warn!(%error, "GitHub could not be asked for the TRaSH guide");
                return Ok(self.unreachable(cached, cached_guide, error.to_string()));
            }
        };
        let now = mediarr_db::now();
        let (sha, new_etag) = match head {
            Head::Unchanged => (None, etag),
            Head::Commit { sha, etag } => (Some(sha), etag),
        };
        let same = match (&sha, cached.as_ref().and_then(|row| row.commit.as_deref())) {
            (None, _) => true,
            (Some(sha), Some(commit)) => cached_guide.is_some() && sha == commit,
            (Some(_), None) => false,
        };
        if same && let (Some(row), Some(guide)) = (cached.as_ref(), cached_guide.clone()) {
            let id = row.id;
            let new_etag = new_etag.clone();
            self.db()
                .write(|txn| {
                    let new_etag = new_etag.clone();
                    async move {
                        if let Some(row) = cache::Entity::find_by_id(id).one(&*txn).await? {
                            let mut active: cache::ActiveModel = row.into();
                            active.checked_at = Set(now);
                            active.etag = Set(new_etag);
                            active.update(&*txn).await?;
                        }
                        Ok::<_, Error>(())
                    }
                })
                .await?;
            let state = state_of(&guide, Some(row.fetched_at), Some(now));
            return Ok((Arc::new(guide), state));
        }
        let Some(sha) = sha else {
            return Ok(self.unreachable(
                cached,
                cached_guide,
                "GitHub said nothing changed, but no guide is kept".into(),
            ));
        };
        let guide = match source::download(http, &sha).await {
            Ok(guide) => guide,
            Err(error) => {
                tracing::warn!(%error, "the TRaSH guide could not be downloaded");
                return Ok(self.unreachable(cached, cached_guide, error.to_string()));
            }
        };
        let text = serde_json::to_string(&guide).map_err(json_error)?;
        let reference = reference.to_string();
        let commit = guide.commit.clone();
        self.db()
            .write(|txn| {
                let (text, reference, commit, etag) =
                    (text.clone(), reference.clone(), commit.clone(), new_etag.clone());
                async move {
                    let existing = cache::Entity::find()
                        .filter(cache::Column::Reference.eq(reference.clone()))
                        .one(&*txn)
                        .await?;
                    let mut active: cache::ActiveModel = match existing {
                        Some(row) => row.into(),
                        None => cache::ActiveModel { reference: Set(reference), ..Default::default() },
                    };
                    active.commit = Set(commit);
                    active.etag = Set(etag);
                    active.format = Set(i32::try_from(crate::guide::FORMAT).unwrap_or(0));
                    active.guide = Set(text);
                    active.fetched_at = Set(now);
                    active.checked_at = Set(now);
                    active.save(&*txn).await?;
                    Ok::<_, Error>(())
                }
            })
            .await?;
        tracing::info!(commit = %sha, "read the TRaSH guide from GitHub");
        let state = state_of(&guide, Some(now), Some(now));
        Ok((Arc::new(guide), state))
    }

    /// The guide to use when GitHub could not be read: the cached one, else the bundled one.
    fn unreachable(
        &self,
        cached: Option<cache::Model>,
        cached_guide: Option<Guide>,
        error: String,
    ) -> (Arc<Guide>, TrashGuideState) {
        match (cached, cached_guide) {
            (Some(row), Some(guide)) => {
                let mut state = state_of(&guide, Some(row.fetched_at), Some(row.checked_at));
                state.fallback_reason =
                    Some(format!("GitHub could not be read, so the guide read before is used: {error}"));
                (Arc::new(guide), state)
            }
            _ => self.fallback(format!("GitHub could not be read, so the bundled guide is used: {error}")),
        }
    }

    /// The media types that can be synced: those whose releases one half of the guide is for.
    pub fn media_types(&self) -> Vec<(ReleaseMediaType, App)> {
        self.releases()
            .media_types()
            .iter()
            .filter_map(|m| App::for_kind(m.kind).map(|app| (m.clone(), app)))
            .collect()
    }

    fn media(&self, media_type: &str) -> Result<(ReleaseMediaType, App)> {
        self.media_types()
            .into_iter()
            .find(|(m, _)| m.media_type == media_type)
            .ok_or_else(|| Error::not_found(format!("a media type {media_type:?} the guide is for")))
    }

    // ----- catalog ----------------------------------------------------------------------------

    /// What the guide offers, per media type.
    pub async fn catalogs(&self) -> Result<Vec<TrashCatalog>> {
        let (guide, _) = self.guide(false).await?;
        Ok(self
            .media_types()
            .into_iter()
            .filter_map(|(media, app)| Some(catalog(&media, app, guide.app(app)?)))
            .collect())
    }

    // ----- selections -------------------------------------------------------------------------

    async fn selection_of(
        &self,
        media_type: &str,
    ) -> Result<(TrashMediaSelection, Option<chrono::DateTime<Utc>>)> {
        let row = selection::Entity::find_by_id(media_type.to_string()).one(self.db().conn()).await?;
        Ok(match row {
            Some(row) => (serde_json::from_value(row.selection).unwrap_or_default(), Some(row.updated_at)),
            None => (TrashMediaSelection::default(), None),
        })
    }

    pub async fn selections(&self) -> Result<Vec<TrashMediaSelectionView>> {
        let mut out = Vec::new();
        for (media, _) in self.media_types() {
            let (selection, updated_at) = self.selection_of(&media.media_type).await?;
            out.push(TrashMediaSelectionView { media_type: media.media_type, selection, updated_at });
        }
        Ok(out)
    }

    pub async fn set_selection(
        &self,
        media_type: &str,
        mut selection: TrashMediaSelection,
    ) -> Result<TrashMediaSelectionView> {
        self.inner.parts.events.allow_change()?;
        let (_, app) = self.media(media_type)?;
        let (guide, _) = self.guide(false).await?;
        let half = guide
            .app(app)
            .ok_or_else(|| Error::conflict("the guide in use has nothing for this media type"))?;
        // What was picked already may have left the guide since. It can be saved again as it
        // is, or the other picks could not be changed; the sync says what is missing.
        let (before, _) = self.selection_of(media_type).await?;
        let mut seen = std::collections::BTreeSet::new();
        for profile in &mut selection.profiles {
            profile.trash_id = profile.trash_id.trim().to_ascii_lowercase();
            let had = before.profiles.iter().find(|p| p.trash_id == profile.trash_id);
            if had.is_none() && half.profile(&profile.trash_id).is_none() {
                return Err(Error::invalid(format!("the guide has no profile {}", profile.trash_id)));
            }
            if !seen.insert(profile.trash_id.clone()) {
                return Err(Error::invalid(format!("profile {} is picked twice", profile.trash_id)));
            }
            if let Some(name) = &profile.name
                && name.chars().count() > mediarr_releases::service::NAME_MAX
            {
                return Err(Error::invalid(format!("the name {name:?} is too long")));
            }
            profile.name = profile.name.take().map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
            profile.groups = profile.groups.iter().map(|g| g.trim().to_ascii_lowercase()).collect();
            profile.groups.sort();
            profile.groups.dedup();
            for group in &profile.groups {
                if half.group(group).is_none() && !had.is_some_and(|p| p.groups.contains(group)) {
                    return Err(Error::invalid(format!("the guide has no format group {group}")));
                }
            }
            profile.formats = profile.formats.iter().map(|f| f.trim().to_ascii_lowercase()).collect();
            profile.formats.sort();
            profile.formats.dedup();
            for format in &profile.formats {
                if !half.formats.contains_key(format) && !had.is_some_and(|p| p.formats.contains(format)) {
                    return Err(Error::invalid(format!("the guide has no custom format {format}")));
                }
            }
        }
        let names: Vec<String> = selection
            .profiles
            .iter()
            .filter_map(|p| p.name.clone().or_else(|| half.profile(&p.trash_id).map(|g| g.name.clone())))
            .map(|name| name.to_lowercase())
            .collect();
        if names.iter().enumerate().any(|(i, n)| names[..i].contains(n)) {
            return Err(Error::invalid("two picked profiles would have the same name"));
        }
        if let Some(sizes) = &selection.quality_sizes
            && half.sizes(sizes).is_none()
            && before.quality_sizes.as_ref() != Some(sizes)
        {
            return Err(Error::invalid(format!("the guide has no quality size preset {sizes}")));
        }
        for (slot, preset) in &selection.naming {
            if plan::naming_slot(slot).is_none()
                || !half.naming.iter().any(|s| &s.slot == slot && s.options.contains_key(preset))
                    && before.naming.get(slot) != Some(preset)
            {
                return Err(Error::invalid(format!("the guide has no {slot} naming preset {preset:?}")));
            }
        }
        let value = serde_json::to_value(&selection).map_err(json_error)?;
        let now = mediarr_db::now();
        let key = media_type.to_string();
        self.db()
            .write(|txn| {
                let (value, key) = (value.clone(), key.clone());
                async move {
                    let existing = selection::Entity::find_by_id(key.clone()).one(&*txn).await?;
                    match existing {
                        Some(row) => {
                            let mut active: selection::ActiveModel = row.into();
                            active.selection = Set(value);
                            active.updated_at = Set(now);
                            active.update(&*txn).await?;
                        }
                        None => {
                            selection::ActiveModel {
                                media_type: Set(key),
                                selection: Set(value),
                                updated_at: Set(now),
                            }
                            .insert(&*txn)
                            .await?;
                        }
                    }
                    Ok::<_, Error>(())
                }
            })
            .await?;
        self.discard_preview().await?;
        let view =
            TrashMediaSelectionView { media_type: media_type.to_string(), selection, updated_at: Some(now) };
        self.inner.parts.events.publish("trashSelection", Action::Updated, None, &view);
        Ok(view)
    }

    // ----- pinned values ----------------------------------------------------------------------

    fn override_view(row: pin::Model) -> TrashOverride {
        TrashOverride {
            id: row.id,
            media_type: row.media_type,
            profile: row.profile,
            field: row.field,
            value: row.value,
            created_at: row.created_at,
        }
    }

    pub async fn overrides(&self) -> Result<Vec<TrashOverride>> {
        Ok(pin::Entity::find()
            .order_by_asc(pin::Column::MediaType)
            .order_by_asc(pin::Column::Profile)
            .order_by_asc(pin::Column::Field)
            .all(self.db().conn())
            .await?
            .into_iter()
            .map(Self::override_view)
            .collect())
    }

    /// Pins a value of a synced profile; without a value, the one Mediarr has now.
    pub async fn set_override(&self, input: TrashOverrideInput) -> Result<TrashOverride> {
        self.inner.parts.events.allow_change()?;
        let (media, _) = self.media(&input.media_type)?;
        let profile = input.profile.trim().to_ascii_lowercase();
        let field = input.field.trim().to_string();
        let score_of = field.strip_prefix("score:").map(str::to_ascii_lowercase);
        if score_of.is_none() && !PROFILE_FIELDS.contains(&field.as_str()) {
            return Err(Error::invalid(format!("{field:?} is not a value of a profile that can be kept")));
        }
        let value = match input.value {
            Some(value) => value,
            None => self.current_value(&media, &profile, &field, score_of.as_deref()).await?,
        };
        let ok = match (&score_of, field.as_str()) {
            (Some(_), _) => value.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
            (None, "upgradeAllowed") => value.is_boolean(),
            (None, "cutoff" | "language") => value.is_string(),
            (None, "qualities") => value.is_array(),
            (None, _) => value.as_i64().is_some_and(|n| i32::try_from(n).is_ok()),
        };
        if !ok {
            return Err(Error::invalid(format!("{value} cannot be kept as {field}")));
        }
        let field = match score_of {
            Some(id) => format!("score:{id}"),
            None => field,
        };
        let now = mediarr_db::now();
        let media_type = media.media_type.clone();
        let id = self
            .db()
            .write(|txn| {
                let (media_type, profile, field, value) =
                    (media_type.clone(), profile.clone(), field.clone(), value.clone());
                async move {
                    let existing = pin::Entity::find()
                        .filter(pin::Column::MediaType.eq(media_type.clone()))
                        .filter(pin::Column::Profile.eq(profile.clone()))
                        .filter(pin::Column::Field.eq(field.clone()))
                        .one(&*txn)
                        .await?;
                    let row = match existing {
                        Some(row) => {
                            let mut active: pin::ActiveModel = row.into();
                            active.value = Set(value);
                            active.update(&*txn).await?
                        }
                        None => {
                            pin::ActiveModel {
                                media_type: Set(media_type),
                                profile: Set(profile),
                                field: Set(field),
                                value: Set(value),
                                created_at: Set(now),
                                ..Default::default()
                            }
                            .insert(&*txn)
                            .await?
                        }
                    };
                    Ok::<_, Error>(row.id)
                }
            })
            .await?;
        let row = pin::Entity::find_by_id(id)
            .one(self.db().conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("pinned value {id}")))?;
        let view = Self::override_view(row);
        self.discard_preview().await?;
        self.inner.parts.events.publish("trashOverride", Action::Created, Some(id), &view);
        Ok(view)
    }

    /// The value a synced profile has now for a field.
    async fn current_value(
        &self,
        media: &ReleaseMediaType,
        profile: &str,
        field: &str,
        score_of: Option<&str>,
    ) -> Result<Value> {
        let links = link::Entity::find()
            .filter(link::Column::MediaType.eq(media.media_type.clone()))
            .all(self.db().conn())
            .await?;
        // What a sync would write to. Before the first one nothing is linked, and the plan
        // takes over a profile or format of the same name. The link counts for what is no
        // longer picked.
        let (planned, _) = self.planned(false).await?;
        let local_of = |kind: PlanKind, link_kind: &str, trash_id: &str| {
            planned
                .iter()
                .map(|p| &p.item)
                .filter(|i| i.media_type == media.media_type && i.kind == kind)
                .find(|i| i.trash_id.as_deref().is_some_and(|id| id.eq_ignore_ascii_case(trash_id)))
                .and_then(|i| i.local_id)
                .or_else(|| {
                    links.iter().find(|l| l.kind == link_kind && l.trash_id == trash_id).map(|l| l.local_id)
                })
        };
        let profile_id = local_of(PlanKind::QualityProfile, PROFILE_LINK, profile).ok_or_else(|| {
            Error::invalid("Mediarr does not have that profile yet, so give the value to keep")
        })?;
        let local = self.releases().quality_profile(profile_id).await?;
        if let Some(trash_id) = score_of {
            let format = local_of(PlanKind::CustomFormat, FORMAT_LINK, trash_id).ok_or_else(|| {
                Error::invalid("Mediarr does not have that custom format yet, so give the score to keep")
            })?;
            return Ok(json!(local.format_items.iter().find(|f| f.format == format).map_or(0, |f| f.score)));
        }
        plan::profile_value(media.kind, &local, field)
            .ok_or_else(|| Error::invalid(format!("{field:?} is not a value of a profile")))
    }

    pub async fn delete_override(&self, id: i64) -> Result<()> {
        self.inner.parts.events.allow_change()?;
        self.db()
            .write(|txn| async move {
                let deleted = pin::Entity::delete_by_id(id).exec(&*txn).await?;
                if deleted.rows_affected == 0 {
                    return Err(Error::not_found(format!("pinned value {id}")));
                }
                Ok::<_, Error>(())
            })
            .await?;
        self.discard_preview().await?;
        self.inner.parts.events.deleted("trashOverride", id);
        Ok(())
    }

    // ----- plan -------------------------------------------------------------------------------

    /// Works out everything a sync would do with the guide in use.
    async fn planned(&self, refresh: bool) -> Result<(Vec<Planned>, TrashSyncPlan)> {
        let (guide, state) = self.guide(refresh).await?;
        let settings = self.settings();
        let mut problems: Vec<String> = Vec::new();
        let mut all = Vec::new();
        for (media, app) in self.media_types() {
            let (selection, _) = self.selection_of(&media.media_type).await?;
            let links = link::Entity::find()
                .filter(link::Column::MediaType.eq(media.media_type.clone()))
                .order_by_asc(link::Column::Id)
                .all(self.db().conn())
                .await?;
            // With nothing picked any more there can still be formats of the sync to delete.
            if selection == TrashMediaSelection::default() && !to_delete(&settings, &links) {
                continue;
            }
            let Some(half) = guide.app(app) else {
                problems.push(format!("{}: the guide in use has nothing for {}", media.label, app.as_str()));
                continue;
            };
            let releases = self.releases();
            let formats = releases.custom_formats(&media.media_type).await?;
            let profiles = releases.quality_profiles(&media.media_type).await?;
            let definitions = releases.definitions(&media.media_type).await?;
            let naming = releases.naming(&media.media_type).await?;
            let pins = pin::Entity::find()
                .filter(pin::Column::MediaType.eq(media.media_type.clone()))
                .all(self.db().conn())
                .await?;
            let cx = Context {
                media_type: &media.media_type,
                kind: media.kind,
                guide: half,
                selection: &selection,
                settings: &settings,
                formats: &formats,
                profiles: &profiles,
                definitions: &definitions,
                naming: &naming,
                links: &links,
                pins: &pins,
            };
            all.extend(plan::plan(&cx, &mut problems));
        }
        let items: Vec<TrashPlanItem> = all.iter().map(|p| p.item.clone()).collect();
        let pending = items.iter().filter(|i| i.action != PlanAction::Unchanged).count();
        let plan = TrashSyncPlan {
            generated_at: mediarr_db::now(),
            guide: state,
            items,
            problems,
            pending: i32::try_from(pending).unwrap_or(i32::MAX),
        };
        Ok((all, plan))
    }

    /// Works out what a sync would do and keeps it as the preview.
    pub async fn preview(&self, refresh: bool, trigger: &str) -> Result<TrashSyncPlan> {
        let seen = *self.inner.changes.lock().await;
        let (_, plan) = self.planned(refresh).await?;
        self.store_preview(&plan, trigger, seen).await?;
        Ok(plan)
    }

    /// Forgets the stored preview: it no longer says what a sync would do. The next look
    /// works it out again.
    async fn discard_preview(&self) -> Result<()> {
        let mut changes = self.inner.changes.lock().await;
        *changes += 1;
        preview::Entity::delete_many().exec(self.db().conn()).await?;
        Ok(())
    }

    /// Keeps a plan as the preview, unless something changed since `seen` was noted.
    async fn store_preview(&self, plan: &TrashSyncPlan, trigger: &str, seen: u64) -> Result<()> {
        let changes = self.inner.changes.lock().await;
        if *changes != seen {
            return Ok(());
        }
        let value = serde_json::to_value(plan).map_err(json_error)?;
        let trigger = trigger.to_string();
        let pending = plan.pending;
        let now = mediarr_db::now();
        self.db()
            .write(|txn| {
                let (value, trigger) = (value.clone(), trigger.clone());
                async move {
                    preview::Entity::delete_many().exec(&*txn).await?;
                    preview::ActiveModel {
                        created_at: Set(now),
                        trigger: Set(trigger),
                        plan: Set(value),
                        pending: Set(pending),
                        ..Default::default()
                    }
                    .insert(&*txn)
                    .await?;
                    Ok::<_, Error>(())
                }
            })
            .await?;
        self.inner.parts.events.publish(RESOURCE, Action::Sync, None, &json!({ "pending": pending }));
        Ok(())
    }

    /// The preview kept last, if there is one.
    pub async fn last_preview(&self) -> Result<Option<TrashSyncPlan>> {
        let row = preview::Entity::find().order_by_desc(preview::Column::Id).one(self.db().conn()).await?;
        Ok(row.and_then(|row| serde_json::from_value(row.plan).ok()))
    }

    // ----- apply ------------------------------------------------------------------------------

    /// Applies the plan items with the given keys, with what they require; every item when no
    /// key is given. The plan is worked out again first, so what is applied is what is true
    /// now; a request that names the preview it was made from is refused when that is no
    /// longer it. Every apply is recorded.
    pub async fn apply(&self, request: TrashApplyRequest, trigger: &str) -> Result<TrashSyncRecord> {
        self.inner.parts.events.allow_change()?;
        let _one = self.inner.applying.lock().await;
        let started_at = mediarr_db::now();
        let seen = *self.inner.changes.lock().await;
        let (planned, plan) = self.planned(false).await?;
        if let Some(shown_at) = request.previewed_at {
            let shown = self.last_preview().await?;
            if !shown.is_some_and(|s| s.generated_at == shown_at && waiting(&s) == waiting(&plan)) {
                self.store_preview(&plan, "manual", seen).await?;
                return Err(Error::conflict(
                    "What a sync would change is no longer what the preview showed. Look at it again.",
                ));
            }
        }
        let by_key: HashMap<&str, &Planned> = planned.iter().map(|p| (p.item.key.as_str(), p)).collect();
        let mut chosen: std::collections::BTreeSet<String> = std::collections::BTreeSet::new();
        if request.keys.is_empty() {
            chosen.extend(
                planned.iter().filter(|p| p.item.action != PlanAction::Unchanged).map(|p| p.item.key.clone()),
            );
        } else {
            let mut queue: Vec<String> = request.keys.clone();
            while let Some(key) = queue.pop() {
                let Some(item) = by_key.get(key.as_str()) else {
                    return Err(Error::invalid(format!(
                        "{key} is not part of what a sync would do now; look at the preview again"
                    )));
                };
                if chosen.insert(key.clone()) {
                    queue.extend(item.item.requires.iter().cloned());
                }
            }
        }
        let mut results: Vec<TrashAppliedItem> = Vec::new();
        // Formats first, then the profiles that score them, then sizes and naming, and the
        // formats to delete last.
        let order = |work: &Work| match work {
            Work::Format { .. } => 0,
            Work::Profile { .. } => 1,
            Work::Sizes { .. } | Work::Naming { .. } | Work::Nothing => 2,
            Work::DeleteFormat { .. } => 3,
        };
        let mut todo: Vec<&Planned> = planned.iter().filter(|p| chosen.contains(&p.item.key)).collect();
        todo.sort_by_key(|p| order(&p.work));
        for item in todo {
            let outcome = self.apply_one(item).await;
            if let Err(error) = &outcome {
                tracing::warn!(item = %item.item.key, %error, "a TRaSH guide sync item could not be applied");
            }
            results.push(TrashAppliedItem {
                key: item.item.key.clone(),
                media_type: item.item.media_type.clone(),
                kind: item.item.kind,
                action: item.item.action,
                name: item.item.name.clone(),
                changes: item.item.changes.clone(),
                error: outcome.err().map(|e| e.to_string()),
            });
        }
        let applied = results.iter().filter(|r| r.error.is_none()).count();
        let failed = results.len() - applied;
        let summary = summary_of(&results);
        let record = self.record(started_at, trigger, &plan.guide, results, applied, failed, summary).await?;
        // The preview no longer says what is true.
        let seen = *self.inner.changes.lock().await;
        if let Ok((_, fresh)) = self.planned(false).await {
            self.store_preview(&fresh, "afterApply", seen).await?;
        }
        self.inner.parts.events.publish("trashHistory", Action::Created, Some(record.id), &record);
        Ok(record)
    }

    #[allow(clippy::too_many_arguments)]
    async fn record(
        &self,
        started_at: chrono::DateTime<Utc>,
        trigger: &str,
        guide: &TrashGuideState,
        results: Vec<TrashAppliedItem>,
        applied: usize,
        failed: usize,
        summary: String,
    ) -> Result<TrashSyncRecord> {
        let items = serde_json::to_value(&results).map_err(json_error)?;
        let origin = match guide.origin {
            Origin::Bundled => "bundled",
            Origin::Github => "github",
        };
        let finished_at = mediarr_db::now();
        let (trigger, commit) = (trigger.to_string(), guide.commit.clone());
        let applied = i32::try_from(applied).unwrap_or(i32::MAX);
        let failed = i32::try_from(failed).unwrap_or(i32::MAX);
        let id = self
            .db()
            .write(|txn| {
                let (items, trigger, commit, summary) =
                    (items.clone(), trigger.clone(), commit.clone(), summary.clone());
                async move {
                    let row = history::ActiveModel {
                        started_at: Set(started_at),
                        finished_at: Set(finished_at),
                        trigger: Set(trigger),
                        origin: Set(origin.to_string()),
                        commit: Set(commit),
                        applied: Set(applied),
                        failed: Set(failed),
                        items: Set(items),
                        summary: Set(summary),
                        ..Default::default()
                    }
                    .insert(&*txn)
                    .await?;
                    Ok::<_, Error>(row.id)
                }
            })
            .await?;
        self.history_entry(id).await
    }

    async fn apply_one(&self, planned: &Planned) -> Result<()> {
        let media_type = planned.item.media_type.as_str();
        let releases = self.releases();
        match &planned.work {
            Work::Nothing => Ok(()),
            Work::Format { trash_id, id, input, snapshot } => {
                let format = match id {
                    Some(id) => releases.update_custom_format(*id, input.clone()).await?,
                    None => releases.create_custom_format(media_type, input.clone()).await?,
                };
                self.link(media_type, FORMAT_LINK, trash_id, format.id, snapshot.clone()).await
            }
            Work::DeleteFormat { trash_id, id } => {
                if let Some(id) = id
                    && releases.custom_format(*id).await.is_ok()
                {
                    // The profile that was to give up its score may not have been written.
                    let profiles = releases.quality_profiles(media_type).await?;
                    if let Some(profile) = profiles.iter().find(|p| plan::scores(p, *id)) {
                        return Err(Error::conflict(format!("the profile {} still scores it", profile.name)));
                    }
                    releases.delete_custom_formats(&[*id]).await?;
                }
                self.unlink(media_type, FORMAT_LINK, trash_id).await
            }
            Work::Profile { trash_id, id, target } => {
                let links = link::Entity::find()
                    .filter(link::Column::MediaType.eq(media_type))
                    .filter(link::Column::Kind.eq(FORMAT_LINK))
                    .all(self.db().conn())
                    .await?;
                let format_id: HashMap<&str, i64> =
                    links.iter().map(|l| (l.trash_id.as_str(), l.local_id)).collect();
                let existing = match id {
                    Some(id) => Some(releases.quality_profile(*id).await?),
                    None => None,
                };
                // Scores of formats the sync does not manage stay as they are.
                let mut scores: BTreeMap<i64, i32> = existing
                    .as_ref()
                    .map(|p| p.format_items.iter().map(|f: &FormatScore| (f.format, f.score)).collect())
                    .unwrap_or_default();
                for (trash_id, score) in &target.scores {
                    let Some(format) = format_id.get(trash_id.as_str()) else {
                        return Err(Error::conflict(format!(
                            "the custom format {trash_id} is not in Mediarr yet; apply it first"
                        )));
                    };
                    scores.insert(*format, *score);
                }
                for trash_id in &target.removed {
                    if let Some(format) = format_id.get(trash_id.as_str()) {
                        scores.insert(*format, 0);
                    }
                }
                let kind = releases.kind_of(media_type)?;
                let cutoff = plan::cutoff_id(kind, &target.items, &target.cutoff).ok_or_else(|| {
                    Error::invalid(format!("{} is not one of the profile's qualities", target.cutoff))
                })?;
                let input = QualityProfileInput {
                    name: target.name.clone(),
                    upgrade_allowed: target.upgrade_allowed,
                    cutoff,
                    items: target.items.clone(),
                    min_format_score: target.min_format_score,
                    cutoff_format_score: target.cutoff_format_score,
                    min_upgrade_format_score: target.min_upgrade_format_score,
                    format_items: scores
                        .into_iter()
                        .map(|(format, score)| FormatScoreInput { format, score })
                        .collect(),
                    language: target.language.or(existing.as_ref().and_then(|p| p.language)),
                };
                let profile = match id {
                    Some(id) => releases.update_quality_profile(*id, input).await?,
                    None => releases.create_quality_profile(media_type, input).await?,
                };
                self.link(media_type, PROFILE_LINK, trash_id, profile.id, target.snapshot.clone()).await
            }
            Work::Sizes { changes, snapshot } => {
                if !changes.is_empty() {
                    releases.update_definitions(media_type, changes.clone()).await?;
                }
                self.link(media_type, SIZES_LINK, SIZES_LINK, 0, snapshot.clone()).await
            }
            Work::Naming { config, snapshot } => {
                if let Some(config) = config {
                    releases.set_naming(media_type, config.clone()).await?;
                }
                self.link(media_type, NAMING_LINK, NAMING_LINK, 0, snapshot.clone()).await
            }
        }
    }

    async fn link(
        &self,
        media_type: &str,
        kind: &str,
        trash_id: &str,
        local_id: i64,
        snapshot: Value,
    ) -> Result<()> {
        let now = mediarr_db::now();
        let (media_type, kind, trash_id) = (media_type.to_string(), kind.to_string(), trash_id.to_string());
        self.db()
            .write(|txn| {
                let (media_type, kind, trash_id, snapshot) =
                    (media_type.clone(), kind.clone(), trash_id.clone(), snapshot.clone());
                async move {
                    // A local format or profile is linked to one entry of the guide at most.
                    link::Entity::delete_many()
                        .filter(link::Column::MediaType.eq(media_type.clone()))
                        .filter(link::Column::Kind.eq(kind.clone()))
                        .filter(link::Column::LocalId.eq(local_id))
                        .filter(link::Column::TrashId.ne(trash_id.clone()))
                        .exec(&*txn)
                        .await?;
                    let existing = link::Entity::find()
                        .filter(link::Column::MediaType.eq(media_type.clone()))
                        .filter(link::Column::Kind.eq(kind.clone()))
                        .filter(link::Column::TrashId.eq(trash_id.clone()))
                        .one(&*txn)
                        .await?;
                    let mut active: link::ActiveModel = match existing {
                        Some(row) => row.into(),
                        None => link::ActiveModel {
                            media_type: Set(media_type),
                            kind: Set(kind),
                            trash_id: Set(trash_id),
                            ..Default::default()
                        },
                    };
                    active.local_id = Set(local_id);
                    active.snapshot = Set(snapshot);
                    active.synced_at = Set(now);
                    active.save(&*txn).await?;
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    async fn unlink(&self, media_type: &str, kind: &str, trash_id: &str) -> Result<()> {
        let (media_type, kind, trash_id) = (media_type.to_string(), kind.to_string(), trash_id.to_string());
        self.db()
            .write(|txn| {
                let (media_type, kind, trash_id) = (media_type.clone(), kind.clone(), trash_id.clone());
                async move {
                    link::Entity::delete_many()
                        .filter(link::Column::MediaType.eq(media_type))
                        .filter(link::Column::Kind.eq(kind))
                        .filter(link::Column::TrashId.eq(trash_id))
                        .exec(&*txn)
                        .await?;
                    Ok::<_, Error>(())
                }
            })
            .await
    }

    // ----- history ----------------------------------------------------------------------------

    fn record_of(row: history::Model) -> TrashSyncRecord {
        TrashSyncRecord {
            id: row.id,
            started_at: row.started_at,
            finished_at: row.finished_at,
            trigger: row.trigger,
            origin: if row.origin == "github" { Origin::Github } else { Origin::Bundled },
            commit: row.commit,
            applied: row.applied,
            failed: row.failed,
            items: serde_json::from_value(row.items).unwrap_or_default(),
            summary: row.summary,
        }
    }

    pub async fn history(&self, paging: Paging) -> Result<Page<TrashSyncRecord>> {
        let total = history::Entity::find().count(self.db().conn()).await?;
        let rows = history::Entity::find()
            .order_by_desc(history::Column::StartedAt)
            .order_by_desc(history::Column::Id)
            .offset(paging.offset())
            .limit(paging.page_size())
            .all(self.db().conn())
            .await?;
        Ok(paging.page_of(total, rows.into_iter().map(Self::record_of).collect()))
    }

    pub async fn history_entry(&self, id: i64) -> Result<TrashSyncRecord> {
        history::Entity::find_by_id(id)
            .one(self.db().conn())
            .await?
            .map(Self::record_of)
            .ok_or_else(|| Error::not_found(format!("sync {id}")))
    }

    // ----- scheduled sync ---------------------------------------------------------------------

    /// What the scheduled sync does: reads the guide again, previews, and applies when
    /// auto-apply is on. A notification tells about what is waiting or what was done.
    pub async fn scheduled(&self) -> Result<String> {
        let settings = self.settings();
        let mut picked = false;
        for (media, _) in self.media_types() {
            picked |= self.selection_of(&media.media_type).await?.0 != TrashMediaSelection::default();
        }
        let links = link::Entity::find().all(self.db().conn()).await?;
        if !picked && !to_delete(&settings, &links) {
            return Ok("Nothing is picked from the guide".into());
        }
        let before = self.last_preview().await?.map(|plan| waiting(&plan));
        // GitHub is asked only while something is picked: what is no longer used is deleted
        // without a newer guide.
        let plan = self.preview(picked, "scheduled").await?;
        if plan.pending == 0 {
            return Ok(format!("Nothing to change ({})", guide_label(&plan.guide)));
        }
        if settings.auto_apply {
            let record = self.apply(TrashApplyRequest::default(), "auto").await?;
            if settings.notify {
                self.inner.parts.events.announce(Body::Maintenance {
                    source: "TRaSH Guides".into(),
                    subject: format!("TRaSH guide sync applied {} changes", record.applied),
                    lines: record
                        .items
                        .iter()
                        .map(|i| match &i.error {
                            None => format!("{}: {} {}", i.media_type, action_word(i.action), i.name),
                            Some(error) => format!("{}: {} failed: {error}", i.media_type, i.name),
                        })
                        .collect(),
                });
            }
            return Ok(record.summary);
        }
        // The same changes still waiting were told about already.
        if settings.notify && before.as_ref() != Some(&waiting(&plan)) {
            self.inner.parts.events.announce(Body::Maintenance {
                source: "TRaSH Guides".into(),
                subject: format!("TRaSH guide sync: {} changes waiting for review", plan.pending),
                lines: plan
                    .items
                    .iter()
                    .filter(|i| i.action != PlanAction::Unchanged)
                    .map(|i| {
                        format!(
                            "{}: {} {} ({} changes)",
                            i.media_type,
                            action_word(i.action),
                            i.name,
                            i.changes.len()
                        )
                    })
                    .collect(),
            });
        }
        Ok(format!("{} changes waiting for review ({})", plan.pending, guide_label(&plan.guide)))
    }
}

/// Whether formats the sync linked may be waiting to be deleted as unused.
fn to_delete(settings: &TrashSettings, links: &[link::Model]) -> bool {
    settings.delete_removed_formats && links.iter().any(|l| l.kind == FORMAT_LINK)
}

/// What a preview has waiting, by key, to tell one preview from the next: the order of the
/// items says nothing.
fn waiting(plan: &TrashSyncPlan) -> BTreeMap<String, Vec<TrashFieldChange>> {
    plan.items
        .iter()
        .filter(|i| i.action != PlanAction::Unchanged)
        .map(|i| (i.key.clone(), i.changes.clone()))
        .collect()
}

fn action_word(action: PlanAction) -> &'static str {
    match action {
        PlanAction::Create => "create",
        PlanAction::Update => "change",
        PlanAction::Delete => "delete",
        PlanAction::Unchanged => "keep",
    }
}

fn guide_label(state: &TrashGuideState) -> String {
    let commit = state.commit.as_deref().map(|c| c.chars().take(7).collect::<String>()).unwrap_or_default();
    match state.origin {
        Origin::Bundled => format!("bundled guide {commit}"),
        Origin::Github => format!("guide {commit} from GitHub"),
    }
}

fn summary_of(results: &[TrashAppliedItem]) -> String {
    if results.is_empty() {
        return "Nothing to apply".into();
    }
    let count =
        |action: PlanAction| results.iter().filter(|r| r.error.is_none() && r.action == action).count();
    let failed = results.iter().filter(|r| r.error.is_some()).count();
    let mut parts = Vec::new();
    for (action, word) in
        [(PlanAction::Create, "created"), (PlanAction::Update, "changed"), (PlanAction::Delete, "deleted")]
    {
        let n = count(action);
        if n > 0 {
            parts.push(format!("{n} {word}"));
        }
    }
    if failed > 0 {
        parts.push(format!("{failed} failed"));
    }
    if parts.is_empty() { "Nothing changed".into() } else { parts.join(", ") }
}

fn naming_label(slot: &str) -> String {
    plan::naming_slot(slot).map(|(label, _)| label.to_string()).unwrap_or_else(|| slot.to_string())
}

/// The guide's offer for one media type.
fn catalog(media: &ReleaseMediaType, app: App, half: &crate::guide::AppGuide) -> TrashCatalog {
    let mut score_sets: Vec<String> = half
        .formats
        .values()
        .flat_map(|f| f.scores.keys().cloned())
        .collect::<std::collections::BTreeSet<_>>()
        .into_iter()
        .collect();
    score_sets.sort();
    TrashCatalog {
        media_type: media.media_type.clone(),
        label: media.label.clone(),
        app,
        profile_groups: half
            .profile_groups
            .iter()
            .map(|(name, profiles)| TrashCatalogProfileGroup {
                name: name.clone(),
                profiles: profiles.clone(),
            })
            .collect(),
        profiles: half
            .profiles
            .iter()
            .map(|p| TrashCatalogProfile {
                trash_id: p.trash_id.clone(),
                name: p.name.clone(),
                description: p.description.clone(),
                url: p.url.clone(),
                group: p.group,
                score_set: p.score_set.clone(),
                upgrade_allowed: p.upgrade_allowed,
                cutoff: p.cutoff.clone(),
                min_format_score: p.min_format_score,
                cutoff_format_score: p.cutoff_format_score,
                min_upgrade_format_score: p.min_upgrade_format_score,
                language: p.language.clone(),
                qualities: p.items.clone(),
                formats: p.formats.iter().map(|(id, _)| id.clone()).collect(),
                groups: half.groups_for(&p.trash_id).map(|g| g.trash_id.clone()).collect(),
                quality_sizes: p.quality_definition.clone(),
            })
            .collect(),
        groups: half
            .groups
            .iter()
            .map(|g| TrashCatalogGroup {
                trash_id: g.trash_id.clone(),
                name: g.name.clone(),
                description: g.description.clone(),
                default: g.default,
                formats: g
                    .formats
                    .iter()
                    .map(|f| TrashCatalogGroupFormat {
                        trash_id: f.trash_id.clone(),
                        name: f.name.clone(),
                        required: f.required,
                        default: f.default,
                    })
                    .collect(),
                profiles: g.profiles.clone(),
            })
            .collect(),
        formats: half
            .formats
            .values()
            .map(|f| TrashCatalogFormat {
                trash_id: f.trash_id.clone(),
                name: f.name.clone(),
                description: f.description.clone(),
                scores: f.scores.clone(),
            })
            .collect(),
        quality_sizes: half
            .sizes
            .iter()
            .map(|s| TrashCatalogSizes {
                trash_id: s.trash_id.clone(),
                name: s.name.clone(),
                qualities: s.qualities.clone(),
            })
            .collect(),
        naming: half
            .naming
            .iter()
            .filter(|s| plan::naming_slot(&s.slot).is_some())
            .map(|s| TrashCatalogNamingSlot {
                slot: s.slot.clone(),
                label: naming_label(&s.slot),
                options: s.options.clone(),
            })
            .collect(),
        conflicts: half.conflicts.clone(),
        score_sets,
    }
}
