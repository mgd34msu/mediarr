//! Requests: asking for a title (or seasons or albums of one), approving and declining,
//! changing, retrying and removing, with quotas, the blocklist and the rules that give a
//! request its profile, root folder and tags.

use std::collections::{BTreeMap, BTreeSet, HashSet};

use chrono::{DateTime, Duration, Utc};
use mediarr_core::Action;
use mediarr_core::paging::Paging;
use mediarr_core::text;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{
    ActiveModelTrait, ColumnTrait, Condition, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect,
};
use mediarr_metadata::Kind;

use crate::entity::{blocklist, request, request_item, rule, user};
use crate::error::{Error, Result};
use crate::marks::over;
use crate::media::{Summary, default_source, kept_id};
use crate::model::{
    MediaAvailability, MediaRequestApproval, MediaRequestBlock, MediaRequestBlockInput, MediaRequestChange,
    MediaRequestCounts, MediaRequestDecline, MediaRequestInput, MediaRequestItemView, MediaRequestPage,
    MediaRequestQuery, MediaRequestRule, MediaRequestRuleInput, MediaRequestSeriesType, MediaRequestStatus,
    MediaRequestView, NotificationType,
};
use crate::permissions::{self as p};
use crate::service::{Identity, Users};

/// What a request is for, worked out from what was asked and what the title has.
#[derive(Debug, Clone)]
struct Target {
    whole: bool,
    parts: Vec<crate::media::Part>,
}

/// The only hand on one request while it lasts. Deciding one reads its status, works for
/// seconds and writes: two at once would leave whatever the slower one found, such as an
/// added title marked as failed.
pub(crate) struct Deciding<'a> {
    users: &'a Users,
    id: i64,
}

impl Drop for Deciding<'_> {
    fn drop(&mut self) {
        self.users.inner.deciding.lock().unwrap_or_else(|e| e.into_inner()).remove(&self.id);
    }
}

/// The settings a request ends up with.
#[derive(Debug, Clone, Default)]
pub(crate) struct Placement {
    pub profile_id: Option<i64>,
    pub root_folder_id: Option<i64>,
    pub tags: Vec<i64>,
    pub auto_approve: bool,
}

fn json_list<T: serde::de::DeserializeOwned>(value: &serde_json::Value) -> Vec<T> {
    serde_json::from_value(value.clone()).unwrap_or_default()
}

fn rule_view(row: rule::Model) -> MediaRequestRule {
    MediaRequestRule {
        id: row.id,
        name: row.name,
        media_type: row.media_type,
        version_name: row.version_name,
        users: json_list(&row.users),
        genres: json_list(&row.genres),
        languages: json_list(&row.languages),
        keywords: json_list(&row.keywords),
        profile_id: row.profile_id,
        root_folder_id: row.root_folder_id,
        tags: json_list(&row.tags),
        auto_approve: row.auto_approve,
        series_type: row.series_type.as_deref().and_then(MediaRequestSeriesType::parse),
    }
}

/// How well a rule fits a request: none when one of its conditions does not hold, otherwise
/// how many conditions it has, so that the most specific rule wins.
fn rule_fit(rule: &MediaRequestRule, user_id: i64, version: &str, summary: &Summary) -> Option<usize> {
    let lower = |list: &[String]| list.iter().map(|g| g.to_lowercase()).collect::<HashSet<_>>();
    let mut fit = 0;
    if let Some(name) = &rule.version_name {
        if !name.eq_ignore_ascii_case(version) {
            return None;
        }
        fit += 1;
    }
    if !rule.users.is_empty() {
        if !rule.users.contains(&user_id) {
            return None;
        }
        fit += 1;
    }
    if !rule.genres.is_empty() {
        let genres = lower(&summary.genres);
        if !rule.genres.iter().any(|g| genres.contains(&g.to_lowercase())) {
            return None;
        }
        fit += 1;
    }
    if !rule.languages.is_empty() {
        let language = summary.language.clone().unwrap_or_default().to_lowercase();
        if !rule.languages.iter().any(|l| l.to_lowercase() == language) {
            return None;
        }
        fit += 1;
    }
    if !rule.keywords.is_empty() {
        let keywords = lower(&summary.keywords);
        if !rule.keywords.iter().any(|k| keywords.contains(&k.to_lowercase())) {
            return None;
        }
        fit += 1;
    }
    Some(fit)
}

/// How much a request of so many seasons or albums counts against a quota: one without any
/// is a film or a whole artist.
fn counts_as(parts: usize) -> u32 {
    u32::try_from(parts.max(1)).unwrap_or(u32::MAX)
}

/// Whether two lists name the same seasons or albums, in whatever order.
fn same_choice<T: Ord>(a: &[T], b: &[T]) -> bool {
    a.iter().collect::<BTreeSet<_>>() == b.iter().collect::<BTreeSet<_>>()
}

fn check_rule(input: &MediaRequestRuleInput) -> Result<()> {
    if input.users.len() + input.genres.len() + input.languages.len() + input.keywords.len() > 500 {
        return Err(Error::invalid("a rule has at most 500 conditions"));
    }
    if input.profile_id.is_none()
        && input.root_folder_id.is_none()
        && input.tags.is_empty()
        && !input.auto_approve
        && input.series_type.is_none()
    {
        return Err(Error::invalid("a rule gives a profile, a root folder, tags, a series type or approval"));
    }
    Ok(())
}

impl Users {
    // ---- reading ----

    pub(crate) async fn request_row(&self, id: i64) -> Result<request::Model> {
        request::Entity::find_by_id(id)
            .one(self.conn())
            .await?
            .ok_or_else(|| Error::not_found(format!("request {id}")))
    }

    pub(crate) async fn request_views(&self, rows: Vec<request::Model>) -> Result<Vec<MediaRequestView>> {
        let ids: Vec<i64> = rows.iter().map(|r| r.id).collect();
        let items = request_item::Entity::find()
            .filter(request_item::Column::RequestId.is_in(ids))
            .order_by_asc(request_item::Column::Number)
            .order_by_asc(request_item::Column::Id)
            .all(self.conn())
            .await?;
        let people = self
            .briefs(rows.iter().flat_map(|r| [Some(r.requested_by), r.modified_by]).flatten().collect())
            .await?;
        let mut by_request: BTreeMap<i64, Vec<MediaRequestItemView>> = BTreeMap::new();
        for item in items {
            by_request.entry(item.request_id).or_default().push(MediaRequestItemView {
                id: item.id,
                kind: item.kind,
                number: item.number,
                foreign_id: item.foreign_id,
                name: item.name,
                status: MediaRequestStatus::parse(&item.status),
            });
        }
        Ok(rows
            .into_iter()
            .map(|row| MediaRequestView {
                id: row.id,
                items: by_request.remove(&row.id).unwrap_or_default(),
                requested_by: people[&row.requested_by].clone(),
                modified_by: row.modified_by.map(|id| people[&id].clone()),
                media_type: row.media_type,
                source: row.source,
                foreign_id: row.foreign_id,
                ids: serde_json::from_value(row.ids).unwrap_or_default(),
                title: row.title,
                year: row.year,
                poster: row.poster,
                backdrop: row.backdrop,
                status: MediaRequestStatus::parse(&row.status),
                version_name: row.version_name,
                is_4k: row.is_4k,
                whole: row.whole,
                decline_reason: row.decline_reason,
                profile_id: row.profile_id,
                root_folder_id: row.root_folder_id,
                tags: json_list(&row.tags),
                title_id: row.title_id,
                version_id: row.version_id,
                auto_requested: row.auto_requested,
                note: row.note,
                created_at: row.created_at,
                updated_at: row.updated_at,
            })
            .collect())
    }

    pub(crate) async fn request_view(&self, id: i64) -> Result<MediaRequestView> {
        let row = self.request_row(id).await?;
        Ok(self.request_views(vec![row]).await?.remove(0))
    }

    /// Claims a request for a decision. A second one is turned away rather than made to
    /// wait: what it was about to decide may no longer be there to decide.
    fn deciding(&self, id: i64) -> Result<Deciding<'_>> {
        if !self.inner.deciding.lock().unwrap_or_else(|e| e.into_inner()).insert(id) {
            return Err(Error::conflict(
                "this request is being approved or changed right now; look at it again in a moment",
            ));
        }
        Ok(Deciding { users: self, id })
    }

    /// Whether `who` may see the requests of everyone.
    fn sees_all(who: &Identity) -> bool {
        who.has_any(&[p::MANAGE_REQUESTS, p::REQUEST_VIEW])
    }

    pub async fn get_request(&self, id: i64, who: &Identity) -> Result<MediaRequestView> {
        let row = self.request_row(id).await?;
        if row.requested_by != who.id() && !Self::sees_all(who) {
            return Err(Error::not_found(format!("request {id}")));
        }
        Ok(self.request_views(vec![row]).await?.remove(0))
    }

    pub async fn list_requests(&self, query: &MediaRequestQuery, who: &Identity) -> Result<MediaRequestPage> {
        let paging = Paging::new(query.page, if query.page_size == 0 { 20 } else { query.page_size })?;
        let mut select = request::Entity::find();
        let only = if Self::sees_all(who) { query.requested_by } else { Some(who.id()) };
        if let Some(user_id) = only {
            select = select.filter(request::Column::RequestedBy.eq(user_id));
        }
        if let Some(media_type) = query.media_type.as_deref().filter(|m| !m.is_empty()) {
            select = select.filter(request::Column::MediaType.eq(media_type));
        }
        select = match query.filter.as_str() {
            "pending" => select.filter(request::Column::Status.eq("pending")),
            "approved" => select.filter(request::Column::Status.is_in([
                "approved",
                "partiallyAvailable",
                "available",
                "deleted",
            ])),
            "processing" => select.filter(request::Column::Status.is_in(["approved", "partiallyAvailable"])),
            "available" => select.filter(request::Column::Status.eq("available")),
            "unavailable" => select.filter(request::Column::Status.is_in([
                "pending",
                "approved",
                "partiallyAvailable",
                "failed",
            ])),
            "declined" => select.filter(request::Column::Status.eq("declined")),
            "failed" => select.filter(request::Column::Status.eq("failed")),
            "deleted" => select.filter(request::Column::Status.eq("deleted")),
            _ => select,
        };
        let total = select.clone().count(self.conn()).await?;
        let rows = match query.sort.as_str() {
            "modified" => select.order_by_desc(request::Column::UpdatedAt),
            _ => select.order_by_desc(request::Column::CreatedAt),
        }
        .order_by_desc(request::Column::Id)
        .offset(paging.offset())
        .limit(paging.page_size())
        .all(self.conn())
        .await?;
        let records = self.request_views(rows).await?;
        Ok(MediaRequestPage { page: paging.page(), page_size: paging.page_size(), total, records })
    }

    pub async fn request_counts(&self, who: &Identity) -> Result<MediaRequestCounts> {
        let mut select = request::Entity::find();
        if !Self::sees_all(who) {
            select = select.filter(request::Column::RequestedBy.eq(who.id()));
        }
        let rows: Vec<(String, String)> = select
            .select_only()
            .column(request::Column::Status)
            .column(request::Column::MediaType)
            .into_tuple()
            .all(self.conn())
            .await?;
        let mut counts = MediaRequestCounts::default();
        for (status, media) in rows {
            counts.total += 1;
            *counts.by_media_type.entry(media).or_default() += 1;
            match MediaRequestStatus::parse(&status) {
                MediaRequestStatus::Pending => counts.pending += 1,
                MediaRequestStatus::Approved | MediaRequestStatus::PartiallyAvailable => {
                    counts.approved += 1;
                    counts.processing += 1;
                }
                MediaRequestStatus::Available => {
                    counts.approved += 1;
                    counts.available += 1;
                }
                MediaRequestStatus::Deleted => counts.approved += 1,
                MediaRequestStatus::Declined => counts.declined += 1,
                MediaRequestStatus::Failed => counts.failed += 1,
            }
        }
        Ok(counts)
    }

    /// The requests of one title, as `who` may see them.
    pub(crate) async fn requests_of(
        &self,
        media_type: &str,
        ids: &BTreeMap<String, String>,
        who: &Identity,
    ) -> Result<Vec<request::Model>> {
        let mut condition = Condition::any();
        for (scheme, id) in ids {
            condition = condition.add(
                Condition::all()
                    .add(request::Column::Source.eq(scheme.clone()))
                    .add(request::Column::ForeignId.eq(id.clone())),
            );
        }
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let mut select =
            request::Entity::find().filter(request::Column::MediaType.eq(media_type)).filter(condition);
        if !Self::sees_all(who) {
            select = select.filter(request::Column::RequestedBy.eq(who.id()));
        }
        Ok(select.order_by_desc(request::Column::CreatedAt).all(self.conn()).await?)
    }

    // ---- making ----

    /// Fails unless `who` may request `kind`, and in 4K when asked.
    pub(crate) fn may_request(who: &Identity, kind: Kind, four_k: bool) -> Result<()> {
        let (base, four) = match kind {
            Kind::Movie => (p::REQUEST_MOVIE, p::REQUEST_4K_MOVIE),
            Kind::Series => (p::REQUEST_TV, p::REQUEST_4K_TV),
            Kind::Music => (p::REQUEST_MUSIC, 0),
        };
        who.require_any(&[p::REQUEST, base], "request this")?;
        if four_k {
            if kind == Kind::Music {
                return Err(Error::invalid("music has no 4K version"));
            }
            who.require_any(&[p::REQUEST_4K, four], "request 4K")?;
        }
        Ok(())
    }

    /// Whether a request of `user` is approved at once by their permissions.
    fn auto_approved(permissions: i64, kind: Kind, four_k: bool) -> bool {
        let wanted: &[i64] = match (kind, four_k) {
            (Kind::Movie, false) => &[p::AUTO_APPROVE, p::AUTO_APPROVE_MOVIE],
            (Kind::Series, false) => &[p::AUTO_APPROVE, p::AUTO_APPROVE_TV],
            (Kind::Music, _) => &[p::AUTO_APPROVE, p::AUTO_APPROVE_MUSIC],
            (Kind::Movie, true) => &[p::AUTO_APPROVE_4K, p::AUTO_APPROVE_4K_MOVIE],
            (Kind::Series, true) => &[p::AUTO_APPROVE_4K, p::AUTO_APPROVE_4K_TV],
        };
        p::has_any(permissions, wanted)
    }

    pub(crate) async fn blocked(&self, media_type: &str, ids: &BTreeMap<String, String>) -> Result<bool> {
        if ids.is_empty() {
            return Ok(false);
        }
        let mut condition = Condition::any();
        for (scheme, id) in ids {
            condition = condition.add(
                Condition::all()
                    .add(blocklist::Column::Source.eq(scheme.clone()))
                    .add(blocklist::Column::ForeignId.eq(id.clone())),
            );
        }
        Ok(blocklist::Entity::find()
            .filter(blocklist::Column::MediaType.eq(media_type))
            .filter(condition)
            .one(self.conn())
            .await?
            .is_some())
    }

    /// What the request asks for, from the seasons or albums named.
    fn target(&self, summary: &Summary, seasons: &[i32], albums: &[String]) -> Result<Target> {
        let settings = self.request_settings();
        match summary.kind {
            Kind::Movie => Ok(Target { whole: true, parts: Vec::new() }),
            Kind::Series => {
                let allowed: Vec<_> = summary
                    .parts
                    .iter()
                    .filter(|part| settings.allow_specials || part.number != Some(0))
                    .cloned()
                    .collect();
                if seasons.is_empty() {
                    return Ok(Target { whole: true, parts: allowed });
                }
                let mut parts = Vec::new();
                for number in seasons {
                    match allowed.iter().find(|part| part.number == Some(*number)) {
                        Some(part) if parts.contains(part) => {}
                        Some(part) => parts.push(part.clone()),
                        None => {
                            return Err(Error::invalid(format!(
                                "{} has no season {number} that can be requested",
                                summary.title
                            )));
                        }
                    }
                }
                let whole = parts.len() == allowed.len();
                Ok(Target { whole, parts })
            }
            Kind::Music => {
                if albums.is_empty() {
                    return Ok(Target { whole: true, parts: summary.parts.clone() });
                }
                let mut parts = Vec::new();
                for album in albums {
                    match summary.parts.iter().find(|part| {
                        part.foreign_id.as_deref().is_some_and(|f| f.eq_ignore_ascii_case(album))
                    }) {
                        Some(part) if parts.contains(part) => {}
                        Some(part) => parts.push(part.clone()),
                        None => {
                            return Err(Error::invalid(format!("{} has no album {album}", summary.title)));
                        }
                    }
                }
                // Naming albums asks for exactly those, even when the artist has no others yet:
                // only a request without names is for the artist, with what is still to come.
                Ok(Target { whole: false, parts })
            }
        }
    }

    /// The seasons a caller's choice asks for. Where seasons are not requested one by one, a
    /// choice that leaves some out is refused rather than widened without a word, and one that
    /// names them all asks for the series.
    fn named_seasons(&self, summary: &Summary, seasons: Vec<i32>) -> Result<Vec<i32>> {
        if summary.kind != Kind::Series || self.request_settings().partial_requests || seasons.is_empty() {
            return Ok(seasons);
        }
        let mut numbers = summary.parts.iter().filter_map(|part| part.number);
        if numbers.any(|number| number != 0 && !seasons.contains(&number)) {
            return Err(Error::invalid(format!(
                "seasons of {} cannot be requested one by one here: ask for all of them",
                summary.title
            )));
        }
        Ok(Vec::new())
    }

    async fn marked_deleted(
        &self,
        media_type: &str,
        ids: &BTreeMap<String, String>,
        four_k: bool,
    ) -> Result<bool> {
        let set = self.hand_set(media_type, ids).await?;
        let deleted = MediaAvailability::Deleted.as_str();
        Ok(set.iter().any(|mark| mark.is_4k == four_k && mark.status == deleted))
    }

    /// Drops the seasons or albums that are there already in the form asked for, and refuses
    /// a film that is; fails when nothing is left.
    async fn not_there_yet(
        &self,
        media_type: &str,
        summary: &Summary,
        ids: &BTreeMap<String, String>,
        four_k: bool,
        version: &str,
        mut target: Target,
    ) -> Result<Target> {
        let holding = self.holding(media_type, summary.kind, ids, four_k, version).await?;
        if summary.kind == Kind::Movie {
            if holding.film() {
                return Err(Error::conflict(format!("{} is already available", summary.title)));
            }
            return Ok(target);
        }
        target.parts.retain(|part| {
            holding.part(part.number, part.foreign_id.as_deref(), part.expected)
                != MediaRequestStatus::Available
        });
        if target.parts.is_empty() {
            return Err(Error::conflict(format!(
                "everything asked of {} is already available",
                summary.title
            )));
        }
        Ok(target)
    }

    /// Drops what other requests of the same version already ask for; fails when nothing is
    /// left. What was removed since it was fulfilled, or asked for before the title was marked
    /// deleted, counts for nothing, except to a watchlist (`by_itself`), which would fetch
    /// again what was just deleted.
    async fn not_requested_yet(
        &self,
        media_type: &str,
        summary: &Summary,
        version: &str,
        mut target: Target,
        except: Option<i64>,
        by_itself: bool,
    ) -> Result<Target> {
        let set = if by_itself { Vec::new() } else { self.hand_set(media_type, &summary.ids).await? };
        let gone = |status: &str| !by_itself && status == MediaRequestStatus::Deleted.as_str();
        let same: Vec<_> = self
            .beside(media_type, &summary.ids, version, except)
            .await?
            .into_iter()
            .filter(|row| !gone(&row.status) && !over(row, &set))
            .collect();
        if same.is_empty() {
            return Ok(target);
        }
        if summary.kind == Kind::Movie {
            return Err(Error::conflict(format!("{} was already requested", summary.title)));
        }
        let ids: Vec<i64> = same.iter().map(|r| r.id).collect();
        let taken = request_item::Entity::find()
            .filter(request_item::Column::RequestId.is_in(ids))
            .all(self.conn())
            .await?;
        target.parts.retain(|part| {
            !taken.iter().filter(|item| !gone(&item.status)).any(|item| {
                item.kind == part.kind
                    && item.number == part.number
                    && item.foreign_id.as_deref().map(str::to_lowercase)
                        == part.foreign_id.as_deref().map(str::to_lowercase)
            })
        });
        if target.parts.is_empty() {
            return Err(Error::conflict(format!(
                "everything asked of {} was already requested",
                summary.title
            )));
        }
        // The rest of a series is so many seasons. A whole artist stays one: it also asks for
        // what is still to come, and its albums are those its metadata profile keeps.
        target.whole &= summary.kind == Kind::Music;
        Ok(target)
    }

    /// The requests for one version of a title that were not turned down, without the one
    /// numbered `except`.
    pub(crate) async fn beside(
        &self,
        media_type: &str,
        ids: &BTreeMap<String, String>,
        version: &str,
        except: Option<i64>,
    ) -> Result<Vec<request::Model>> {
        let rows = request::Entity::find()
            .filter(request::Column::MediaType.eq(media_type))
            .filter(request::Column::Status.is_not_in(["declined", "failed"]))
            .all(self.conn())
            .await?;
        Ok(rows
            .into_iter()
            .filter(|row| Some(row.id) != except)
            .filter(|row| row.version_name.eq_ignore_ascii_case(version))
            .filter(|row| ids.get(&row.source) == Some(&row.foreign_id))
            .collect())
    }

    /// The rule that fits a request best: the one with the most conditions met, the oldest of
    /// equals.
    pub(crate) async fn best_rule(
        &self,
        media_type: &str,
        user_id: i64,
        version: &str,
        summary: &Summary,
    ) -> Result<Option<MediaRequestRule>> {
        let rules = rule::Entity::find()
            .filter(rule::Column::MediaType.eq(media_type))
            .order_by_asc(rule::Column::Id)
            .all(self.conn())
            .await?;
        Ok(rules
            .into_iter()
            .map(rule_view)
            .filter_map(|rule| rule_fit(&rule, user_id, version, summary).map(|fit| (fit, rule)))
            .fold(None::<(usize, MediaRequestRule)>, |best, (fit, rule)| match best {
                Some((top, _)) if top >= fit => best,
                _ => Some((fit, rule)),
            })
            .map(|(_, rule)| rule))
    }

    /// What a request gets: what was asked for, then the best fitting rule, then the user's
    /// defaults, then the media type's.
    pub(crate) async fn placement(
        &self,
        media_type: &str,
        four_k: bool,
        requester: &user::Model,
        summary: &Summary,
        version: &str,
    ) -> Result<Placement> {
        let settings = self.request_settings().of(media_type);
        let preferences = Self::preferences_of(requester);
        let mine = preferences.defaults.get(media_type).cloned().unwrap_or_default();
        let best = self.best_rule(media_type, requester.id, version, summary).await?;
        let (user_profile, user_root) = if four_k {
            (mine.four_k_profile_id, mine.four_k_root_folder_id)
        } else {
            (mine.profile_id, mine.root_folder_id)
        };
        let (base_profile, base_root, base_tags) = if four_k {
            (settings.four_k_profile_id, settings.four_k_root_folder_id, settings.four_k_tags.clone())
        } else {
            (settings.profile_id, settings.root_folder_id, settings.tags.clone())
        };
        let mut tags = base_tags;
        tags.extend(mine.tags.iter().copied());
        if let Some(rule) = &best {
            tags.extend(rule.tags.iter().copied());
        }
        tags.sort_unstable();
        tags.dedup();
        Ok(Placement {
            profile_id: best.as_ref().and_then(|r| r.profile_id).or(user_profile).or(base_profile),
            root_folder_id: best.as_ref().and_then(|r| r.root_folder_id).or(user_root).or(base_root),
            tags,
            auto_approve: best.is_some_and(|r| r.auto_approve),
        })
    }

    /// What a request would get, without making it: the best fitting rule and the placement
    /// that follows from it, the user's defaults and the media type's.
    pub async fn preview_request(
        &self,
        input: crate::model::MediaRequestPreviewInput,
        who: &Identity,
    ) -> Result<crate::model::MediaRequestPreview> {
        let kind = self.kind_of(&input.media_type)?;
        let user_id = match input.user_id {
            Some(id) if id != who.id() => {
                who.require_any(&[p::MANAGE_REQUESTS, p::REQUEST_ADVANCED], "see the requests of others")?;
                id
            }
            _ => who.id(),
        };
        let requester = self.user_row(user_id).await?;
        let source =
            input.source.filter(|s| !s.is_empty()).unwrap_or_else(|| default_source(kind).to_string());
        let (summary, _) = self.summary(&input.media_type, &source, input.foreign_id.trim()).await?;
        let version = self.version_for(&input.media_type, input.is_4k)?;
        let rule = self.best_rule(&input.media_type, requester.id, &version, &summary).await?;
        let placement =
            self.placement(&input.media_type, input.is_4k, &requester, &summary, &version).await?;
        Ok(crate::model::MediaRequestPreview {
            rule,
            profile_id: placement.profile_id,
            root_folder_id: placement.root_folder_id,
            tags: placement.tags,
            auto_approve: placement.auto_approve,
        })
    }

    /// The version a request goes to.
    pub(crate) fn version_for(&self, media_type: &str, four_k: bool) -> Result<String> {
        let defaults = self.request_settings().of(media_type);
        if four_k {
            if !defaults.four_k_enabled {
                return Err(Error::invalid(format!("4K requests of {media_type} are turned off")));
            }
            Ok(defaults.four_k_version_name.trim().to_string())
        } else {
            Ok(defaults.version_name.trim().to_string())
        }
    }

    /// Fails when the user has used up their quota for the media type. For a request of
    /// theirs that is being changed, `held` says when it was made and how much it counts:
    /// `adding` is then all of it as it will be.
    async fn check_quota(
        &self,
        requester: &user::Model,
        media_type: &str,
        adding: u32,
        held: Option<(DateTime<Utc>, u32)>,
    ) -> Result<()> {
        let quotas = self.quotas(requester).await?;
        if let Some(quota) = quotas.iter().find(|q| q.media_type == media_type && q.limit > 0)
            && held
                .filter(|(made, _)| *made >= Utc::now() - Duration::days(i64::from(quota.days)))
                .map_or(quota.used, |(_, counted)| quota.used.saturating_sub(counted))
                .saturating_add(adding)
                > quota.limit
        {
            return Err(Error::QuotaExceeded(format!(
                "{} may request {} of {media_type} in {} days and has {} left",
                Self::display_name(requester),
                quota.limit,
                quota.days,
                quota.limit.saturating_sub(quota.used)
            )));
        }
        Ok(())
    }

    /// Makes a request. It is approved at once when the requester's permissions or a rule say
    /// so, or when who makes it manages requests; otherwise those who do are told.
    pub async fn create_request(&self, input: MediaRequestInput, who: &Identity) -> Result<MediaRequestView> {
        self.core().events().allow_change()?;
        let kind = self.kind_of(&input.media_type)?;
        let defaults = self.request_settings().of(&input.media_type);
        if !defaults.enabled {
            return Err(Error::forbidden(format!("{} cannot be requested", input.media_type)));
        }
        Self::may_request(who, kind, input.is_4k)?;
        let requester = match input.user_id.filter(|id| *id != who.id()) {
            Some(id) => {
                who.require_any(&[p::MANAGE_REQUESTS, p::MANAGE_USERS], "request for someone else")?;
                self.user_row(id).await?
            }
            None => who.user.clone(),
        };
        let advanced = input.profile_id.is_some() || input.root_folder_id.is_some() || input.tags.is_some();
        if advanced {
            who.require_any(
                &[p::REQUEST_ADVANCED, p::MANAGE_REQUESTS],
                "choose the profile, root folder or tags",
            )?;
        }
        let source = input
            .source
            .clone()
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| default_source(kind).to_string());
        let (summary, _) = self.summary(&input.media_type, &source, input.foreign_id.trim()).await?;
        self.make_request(
            &input.media_type,
            summary,
            RequestAsk {
                source: source.clone(),
                foreign_id: input.foreign_id.trim().to_string(),
                four_k: input.is_4k,
                seasons: input.seasons,
                albums: input.albums,
                profile_id: input.profile_id,
                root_folder_id: input.root_folder_id,
                tags: input.tags,
                auto_requested: false,
            },
            &requester,
            who,
        )
        .await
    }

    pub(crate) async fn make_request(
        &self,
        media_type: &str,
        summary: Summary,
        ask: RequestAsk,
        requester: &user::Model,
        who: &Identity,
    ) -> Result<MediaRequestView> {
        let (source, foreign_id) = (ask.source.as_str(), ask.foreign_id.as_str());
        let mut ids = summary.ids.clone();
        ids.entry(source.to_string()).or_insert_with(|| foreign_id.to_string());
        let one_at_a_time = self.inner.requesting.lock().await;
        if self.blocked(media_type, &ids).await? {
            return Err(Error::forbidden(format!("{} is on the blocklist", summary.title)));
        }
        let version = self.version_for(media_type, ask.four_k)?;
        let seasons = self.named_seasons(&summary, ask.seasons.clone())?;
        let target = self.target(&summary, &seasons, &ask.albums)?;
        if summary.kind != Kind::Movie && target.parts.is_empty() {
            return Err(Error::invalid(format!("{} has nothing that can be requested yet", summary.title)));
        }
        // What was marked deleted can be asked for, although a server may still list it.
        let target = if !ask.auto_requested && self.marked_deleted(media_type, &ids, ask.four_k).await? {
            target
        } else {
            self.not_there_yet(media_type, &summary, &ids, ask.four_k, &version, target).await?
        };
        let target =
            self.not_requested_yet(media_type, &summary, &version, target, None, ask.auto_requested).await?;
        let unrestricted = who.has(p::MANAGE_REQUESTS) && who.id() != requester.id;
        if !unrestricted {
            self.check_quota(requester, media_type, counts_as(target.parts.len()), None).await?;
        }
        let placement = self.placement(media_type, ask.four_k, requester, &summary, &version).await?;
        let requester_permissions = if requester.is_owner { p::ALL } else { requester.permissions };
        let approved_as_asked =
            Self::auto_approved(requester_permissions, summary.kind, ask.four_k) || placement.auto_approve;
        // Who manages requests has nothing to wait for, asking for themselves or for another.
        let manager = who.has(p::MANAGE_REQUESTS);
        let approve = approved_as_asked || manager;
        let now = mediarr_db::now();
        let tags = ask.tags.clone().unwrap_or(placement.tags.clone());
        let row = request::ActiveModel {
            media_type: Set(media_type.to_string()),
            source: Set(source.to_string()),
            foreign_id: Set(foreign_id.to_string()),
            ids: Set(serde_json::to_value(&ids).unwrap_or_default()),
            title: Set(summary.title.chars().take(500).collect()),
            year: Set(summary.year),
            poster: Set(summary.poster.clone()),
            backdrop: Set(summary.backdrop.clone()),
            status: Set(MediaRequestStatus::Pending.as_str().into()),
            version_name: Set(version.clone()),
            is_4k: Set(ask.four_k),
            whole: Set(target.whole),
            requested_by: Set(requester.id),
            modified_by: Set(None),
            decline_reason: Set(None),
            profile_id: Set(ask.profile_id.or(placement.profile_id)),
            root_folder_id: Set(ask.root_folder_id.or(placement.root_folder_id)),
            tags: Set(serde_json::to_value(&tags).unwrap_or_default()),
            title_id: Set(None),
            version_id: Set(None),
            auto_requested: Set(ask.auto_requested),
            note: Set(None),
            created_at: Set(now),
            updated_at: Set(now),
            ..Default::default()
        };
        let parts = &target.parts;
        let id = self
            .core()
            .db()
            .write(|txn| {
                let row = row.clone();
                async move {
                    let saved = row.insert(&*txn).await?;
                    for part in parts {
                        request_item::ActiveModel {
                            request_id: Set(saved.id),
                            kind: Set(part.kind.into()),
                            number: Set(part.number),
                            foreign_id: Set(part.foreign_id.clone()),
                            name: Set(part.name.chars().take(500).collect()),
                            expected: Set(part.expected),
                            status: Set(MediaRequestStatus::Pending.as_str().into()),
                            ..Default::default()
                        }
                        .insert(&*txn)
                        .await?;
                    }
                    Ok::<_, Error>(saved.id)
                }
            })
            .await?;
        // Claimed before anyone hears of it, so that nobody decides what is about to be.
        let claim = if approve { self.deciding(id).ok() } else { None };
        drop(one_at_a_time);
        let view = self.request_view(id).await?;
        self.core().events().publish("mediaRequest", Action::Created, Some(id), &view);
        if view.auto_requested {
            self.notify_request(NotificationType::RequestAutoRequested, &view).await;
        }
        if claim.is_some() {
            // What a manager asked for on behalf of someone else was approved by them, and
            // the requester is told as for any other approval.
            let by = (manager && who.id() != requester.id).then(|| who.id());
            if by.is_none() {
                self.notify_request(NotificationType::RequestAutoApproved, &view).await;
            }
            return self.approve_inner(id, by, MediaRequestApproval::default(), &summary).await;
        }
        self.notify_request(NotificationType::RequestPending, &view).await;
        Ok(view)
    }

    // ---- deciding ----

    pub async fn approve_request(
        &self,
        id: i64,
        approval: MediaRequestApproval,
        who: &Identity,
    ) -> Result<MediaRequestView> {
        self.core().events().allow_change()?;
        who.require(p::MANAGE_REQUESTS, "approve requests")?;
        let _claim = self.deciding(id)?;
        let row = self.request_row(id).await?;
        if !matches!(
            MediaRequestStatus::parse(&row.status),
            MediaRequestStatus::Pending | MediaRequestStatus::Declined
        ) {
            return Err(Error::conflict("only a pending or declined request can be approved"));
        }
        let (summary, _) = self.summary(&row.media_type, &row.source, &row.foreign_id).await?;
        let view = self.approve_inner(id, Some(who.id()), approval, &summary).await?;
        Ok(view)
    }

    /// Approves a request and puts it into the library. A request that cannot be placed is
    /// marked failed with why.
    pub(crate) async fn approve_inner(
        &self,
        id: i64,
        by: Option<i64>,
        approval: MediaRequestApproval,
        summary: &Summary,
    ) -> Result<MediaRequestView> {
        let row = self.request_row(id).await?;
        let mut active: request::ActiveModel = row.clone().into();
        let default = if approval.profile_id == Some(None) || approval.root_folder_id == Some(None) {
            let owner = self.user_row(row.requested_by).await?;
            self.placement(&row.media_type, row.is_4k, &owner, summary, &row.version_name).await?
        } else {
            Placement::default()
        };
        if let Some(chosen) = approval.profile_id {
            active.profile_id = Set(chosen.or(default.profile_id));
        }
        if let Some(chosen) = approval.root_folder_id {
            active.root_folder_id = Set(chosen.or(default.root_folder_id));
        }
        if let Some(tags) = &approval.tags {
            active.tags = Set(serde_json::to_value(tags).unwrap_or_default());
        }
        active.modified_by = Set(by);
        active.decline_reason = Set(None);
        active.updated_at = Set(mediarr_db::now());
        let row = active.update(self.conn()).await?;
        let placed = {
            let _one_at_a_time = self.inner.placing.lock().await;
            self.place(&row, summary).await
        };
        match placed {
            Ok(placed) => {
                let mut active: request::ActiveModel = row.into();
                active.status = Set(MediaRequestStatus::Approved.as_str().into());
                active.title_id = Set(Some(placed.title_id));
                active.version_id = Set(Some(placed.version_id));
                active.note = Set(placed.note);
                active.update(self.conn()).await?;
                self.set_item_status(id, MediaRequestStatus::Approved).await?;
                // What the servers already have counts at once.
                self.refresh_request(id).await?;
                if !placed.search_due.is_empty() {
                    self.set_search_due(&placed.search_due, true).await?;
                    // The refresh that reads them may have ended before they were noted.
                    if let Err(error) = self.search_read_albums().await {
                        tracing::warn!(request = id, %error, "the albums of the request could not be searched for");
                    }
                }
                let view = self.request_view(id).await?;
                self.core().events().publish("mediaRequest", Action::Updated, Some(id), &view);
                if by.is_some() {
                    self.notify_request(NotificationType::RequestApproved, &view).await;
                }
                Ok(view)
            }
            Err(error) => {
                tracing::warn!(request = id, %error, "the request could not be put into the library");
                let mut active: request::ActiveModel = row.into();
                active.status = Set(MediaRequestStatus::Failed.as_str().into());
                active.note = Set(Some(error.to_string()));
                active.update(self.conn()).await?;
                self.set_item_status(id, MediaRequestStatus::Failed).await?;
                let view = self.request_view(id).await?;
                self.core().events().publish("mediaRequest", Action::Updated, Some(id), &view);
                self.notify_request(NotificationType::RequestFailed, &view).await;
                Ok(view)
            }
        }
    }

    pub(crate) async fn set_item_status(&self, request_id: i64, status: MediaRequestStatus) -> Result<()> {
        request_item::Entity::update_many()
            .col_expr(
                request_item::Column::Status,
                mediarr_db::sea_orm::sea_query::Expr::value(status.as_str()),
            )
            .filter(request_item::Column::RequestId.eq(request_id))
            .exec(self.conn())
            .await?;
        Ok(())
    }

    pub async fn decline_request(
        &self,
        id: i64,
        decline: MediaRequestDecline,
        who: &Identity,
    ) -> Result<MediaRequestView> {
        self.core().events().allow_change()?;
        who.require(p::MANAGE_REQUESTS, "decline requests")?;
        let _claim = self.deciding(id)?;
        let row = self.request_row(id).await?;
        if MediaRequestStatus::parse(&row.status) != MediaRequestStatus::Pending {
            return Err(Error::conflict("only a pending request can be declined"));
        }
        let reason = decline.reason.map(|r| text::fitted(r.trim(), 2000)).filter(|r| !r.is_empty());
        let mut active: request::ActiveModel = row.into();
        active.status = Set(MediaRequestStatus::Declined.as_str().into());
        active.decline_reason = Set(reason);
        active.modified_by = Set(Some(who.id()));
        active.updated_at = Set(mediarr_db::now());
        active.update(self.conn()).await?;
        self.set_item_status(id, MediaRequestStatus::Declined).await?;
        let view = self.request_view(id).await?;
        self.core().events().publish("mediaRequest", Action::Updated, Some(id), &view);
        self.notify_request(NotificationType::RequestDeclined, &view).await;
        Ok(view)
    }

    /// Tries a failed request again.
    pub async fn retry_request(&self, id: i64, who: &Identity) -> Result<MediaRequestView> {
        self.core().events().allow_change()?;
        who.require(p::MANAGE_REQUESTS, "retry requests")?;
        let _claim = self.deciding(id)?;
        let row = self.request_row(id).await?;
        if MediaRequestStatus::parse(&row.status) != MediaRequestStatus::Failed {
            return Err(Error::conflict("only a failed request is retried"));
        }
        let (summary, _) = self.summary(&row.media_type, &row.source, &row.foreign_id).await?;
        self.approve_inner(id, Some(who.id()), MediaRequestApproval::default(), &summary).await
    }

    /// Changes a pending request: its requester can change their own, those who manage
    /// requests any. Of a failed one they can change where it goes, before it is tried again.
    pub async fn update_request(
        &self,
        id: i64,
        change: MediaRequestChange,
        who: &Identity,
    ) -> Result<MediaRequestView> {
        self.core().events().allow_change()?;
        let _claim = self.deciding(id)?;
        let row = self.request_row(id).await?;
        let manager = who.has(p::MANAGE_REQUESTS);
        if !manager && row.requested_by != who.id() {
            return Err(Error::forbidden("you may only change your own requests"));
        }
        let failed = MediaRequestStatus::parse(&row.status) == MediaRequestStatus::Failed;
        if MediaRequestStatus::parse(&row.status) != MediaRequestStatus::Pending && !(failed && manager) {
            return Err(Error::conflict("only a pending request can be changed"));
        }
        let advanced =
            change.profile_id.is_some() || change.root_folder_id.is_some() || change.tags.is_some();
        if advanced {
            who.require_any(
                &[p::REQUEST_ADVANCED, p::MANAGE_REQUESTS],
                "choose the profile, root folder or tags",
            )?;
        }
        let kind = self.kind_of(&row.media_type)?;
        let four_k = change.is_4k.unwrap_or(row.is_4k);
        if four_k != row.is_4k {
            Self::may_request(who, kind, four_k)?;
        }
        let requester = match change.user_id {
            Some(user_id) if user_id != row.requested_by => {
                who.require_any(&[p::MANAGE_REQUESTS, p::MANAGE_USERS], "give a request to someone else")?;
                self.user_row(user_id).await?
            }
            _ => self.user_row(row.requested_by).await?,
        };
        let (summary, _) = self.summary(&row.media_type, &row.source, &row.foreign_id).await?;
        let version = self.version_for(&row.media_type, four_k)?;
        // Held to the end: the change is checked against the other requests, then written.
        let _one_at_a_time = self.inner.requesting.lock().await;
        let existing = request_item::Entity::find()
            .filter(request_item::Column::RequestId.eq(id))
            .all(self.conn())
            .await?;
        let asked_seasons: Vec<i32> = existing.iter().filter_map(|i| i.number).collect();
        let asked_albums: Vec<String> = existing.iter().filter_map(|i| i.foreign_id.clone()).collect();
        // The edit dialog sends the choice back as it stands: only another one changes it.
        let seasons = change.seasons.clone().filter(|chosen| !same_choice(chosen, &asked_seasons));
        let albums = change.albums.clone().filter(|chosen| !same_choice(chosen, &asked_albums));
        let other = seasons.is_some() || albums.is_some() || four_k != row.is_4k;
        if failed && (other || requester.id != row.requested_by) {
            return Err(Error::conflict(
                "of a failed request only the profile, root folder and tags can be changed",
            ));
        }
        let mut target = None;
        if other {
            let seasons = match seasons {
                Some(chosen) => self.named_seasons(&summary, chosen)?,
                None if row.whole => Vec::new(),
                None => asked_seasons,
            };
            let albums = albums.unwrap_or(if row.whole { Vec::new() } else { asked_albums });
            let mut wanted = self.target(&summary, &seasons, &albums)?;
            let mut ids: BTreeMap<String, String> =
                serde_json::from_value(row.ids.clone()).unwrap_or_default();
            ids.extend(summary.ids.clone());
            if !self.marked_deleted(&row.media_type, &ids, four_k).await? {
                wanted =
                    self.not_there_yet(&row.media_type, &summary, &ids, four_k, &version, wanted).await?;
            }
            target = Some(
                self.not_requested_yet(&row.media_type, &summary, &version, wanted, Some(id), false).await?,
            );
        }
        // More than the request holds, or all of it for another user, has to fit the quota,
        // with the same exception as when a request is made.
        let held = counts_as(existing.len());
        let parts = target.as_ref().map_or(held, |target| counts_as(target.parts.len()));
        let moved = requester.id != row.requested_by;
        if (moved || parts > held) && !(manager && who.id() != requester.id) {
            let held = (!moved).then_some((row.created_at, held));
            self.check_quota(&requester, &row.media_type, parts, held).await?;
        }
        let default = if change.profile_id == Some(None) || change.root_folder_id == Some(None) {
            self.placement(&row.media_type, four_k, &requester, &summary, &version).await?
        } else {
            Placement::default()
        };
        let mut profile_id = change.profile_id.map_or(row.profile_id, |chosen| chosen.or(default.profile_id));
        let mut root_folder_id =
            change.root_folder_id.map_or(row.root_folder_id, |chosen| chosen.or(default.root_folder_id));
        let stored_tags: Vec<i64> = json_list(&row.tags);
        let mut tags = change.tags.clone().unwrap_or_else(|| stored_tags.clone());
        // Switching between standard and 4K: what is still what the old form was given takes
        // what the new one is given. A choice of someone's own stays.
        if four_k != row.is_4k {
            let owner = self.user_row(row.requested_by).await?;
            let old = self.placement(&row.media_type, row.is_4k, &owner, &summary, &row.version_name).await?;
            let new = self.placement(&row.media_type, four_k, &requester, &summary, &version).await?;
            if profile_id == row.profile_id && row.profile_id == old.profile_id {
                profile_id = new.profile_id;
            }
            if root_folder_id == row.root_folder_id && row.root_folder_id == old.root_folder_id {
                root_folder_id = new.root_folder_id;
            }
            if same_choice(&tags, &stored_tags) && same_choice(&stored_tags, &old.tags) {
                tags = new.tags;
            }
        }
        let mut active: request::ActiveModel = row.clone().into();
        active.is_4k = Set(four_k);
        active.version_name = Set(version);
        active.requested_by = Set(requester.id);
        active.profile_id = Set(profile_id);
        active.root_folder_id = Set(root_folder_id);
        active.tags = Set(serde_json::to_value(&tags).unwrap_or_default());
        active.modified_by = Set(Some(who.id()));
        active.updated_at = Set(mediarr_db::now());
        if let Some(target) = &target {
            active.whole = Set(target.whole);
        }
        let parts = target.map(|t| t.parts);
        let parts = &parts;
        self.core()
            .db()
            .write(|txn| {
                let active = active.clone();
                async move {
                    active.update(&*txn).await?;
                    if let Some(parts) = parts {
                        request_item::Entity::delete_many()
                            .filter(request_item::Column::RequestId.eq(id))
                            .exec(&*txn)
                            .await?;
                        for part in parts {
                            request_item::ActiveModel {
                                request_id: Set(id),
                                kind: Set(part.kind.into()),
                                number: Set(part.number),
                                foreign_id: Set(part.foreign_id.clone()),
                                name: Set(part.name.chars().take(500).collect()),
                                expected: Set(part.expected),
                                status: Set(MediaRequestStatus::Pending.as_str().into()),
                                ..Default::default()
                            }
                            .insert(&*txn)
                            .await?;
                        }
                    }
                    Ok::<_, Error>(())
                }
            })
            .await?;
        let view = self.request_view(id).await?;
        self.core().events().publish("mediaRequest", Action::Updated, Some(id), &view);
        Ok(view)
    }

    /// Removes a request: its requester while it is pending, those who manage requests any
    /// time. What was put into the library stays there.
    pub async fn delete_request(&self, id: i64, who: &Identity) -> Result<()> {
        self.core().events().allow_change()?;
        let _claim = self.deciding(id)?;
        let row = self.request_row(id).await?;
        let own_pending = row.requested_by == who.id()
            && MediaRequestStatus::parse(&row.status) == MediaRequestStatus::Pending;
        if !own_pending && !who.has(p::MANAGE_REQUESTS) {
            return Err(Error::forbidden("you may only remove your own pending requests"));
        }
        self.core()
            .db()
            .write(|txn| async move {
                request_item::Entity::delete_many()
                    .filter(request_item::Column::RequestId.eq(id))
                    .exec(&*txn)
                    .await?;
                request::Entity::delete_by_id(id).exec(&*txn).await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.core().events().deleted("mediaRequest", id);
        Ok(())
    }

    /// Removes requests that ended (available, deleted, declined or failed) longer ago than
    /// the settings keep them.
    pub async fn prune_requests(&self) -> Result<u64> {
        let days = self.request_settings().cleanup_days;
        if days == 0 {
            return Ok(0);
        }
        let before = chrono::Utc::now() - chrono::Duration::days(i64::from(days));
        let ids: Vec<i64> = request::Entity::find()
            .filter(request::Column::Status.is_in(["available", "deleted", "declined", "failed"]))
            .filter(request::Column::UpdatedAt.lt(before))
            .select_only()
            .column(request::Column::Id)
            .into_tuple()
            .all(self.conn())
            .await?;
        if ids.is_empty() {
            return Ok(0);
        }
        let count = ids.len() as u64;
        let ids = &ids;
        self.core()
            .db()
            .write(|txn| async move {
                request_item::Entity::delete_many()
                    .filter(request_item::Column::RequestId.is_in(ids.clone()))
                    .exec(&*txn)
                    .await?;
                request::Entity::delete_many()
                    .filter(request::Column::Id.is_in(ids.clone()))
                    .exec(&*txn)
                    .await?;
                Ok::<_, Error>(())
            })
            .await?;
        self.core().events().publish("mediaRequest", Action::Sync, None, &serde_json::Value::Null);
        Ok(count)
    }

    // ---- rules ----

    pub async fn rules(&self) -> Result<Vec<MediaRequestRule>> {
        Ok(rule::Entity::find()
            .order_by_asc(rule::Column::Id)
            .all(self.conn())
            .await?
            .into_iter()
            .map(rule_view)
            .collect())
    }

    pub async fn save_rule(&self, id: Option<i64>, input: MediaRequestRuleInput) -> Result<MediaRequestRule> {
        self.core().events().allow_change()?;
        check_rule(&input)?;
        let name = text::required("the name of a rule", &input.name, 200)?;
        let version_name = text::optional("the version of a rule", input.version_name.as_deref(), 100)?;
        if self.kind_of(&input.media_type)? != Kind::Series && input.series_type.is_some() {
            return Err(Error::invalid("only series have a series type"));
        }
        let now = mediarr_db::now();
        let stored = match id {
            Some(id) => Some(
                rule::Entity::find_by_id(id)
                    .one(self.conn())
                    .await?
                    .ok_or_else(|| Error::not_found(format!("rule {id}")))?,
            ),
            None => None,
        };
        // A rule keeps naming what was removed since, a root folder as well as a user, or it
        // could not be changed any more: only what is new to it is looked at. Profiles and root
        // folders are of one media type, so for another one they are new.
        let had = stored.as_ref().filter(|row| row.media_type == input.media_type);
        let had_profile = had.and_then(|row| row.profile_id);
        let had_root_folder = had.and_then(|row| row.root_folder_id);
        let had_tags: Vec<i64> = stored.as_ref().map(|row| json_list(&row.tags)).unwrap_or_default();
        let had_users: Vec<i64> = stored.as_ref().map(|row| json_list(&row.users)).unwrap_or_default();
        let new_tags: Vec<i64> = input.tags.iter().copied().filter(|id| !had_tags.contains(id)).collect();
        self.check_given(
            &input.media_type,
            input.profile_id.filter(|id| had_profile != Some(*id)).as_slice(),
            input.root_folder_id.filter(|id| had_root_folder != Some(*id)).as_slice(),
            &new_tags,
        )
        .await?;
        let named: Vec<i64> = input.users.iter().copied().filter(|id| !had_users.contains(id)).collect();
        let known: Vec<i64> = user::Entity::find()
            .select_only()
            .column(user::Column::Id)
            .filter(user::Column::Id.is_in(named.iter().copied()))
            .into_tuple()
            .all(self.conn())
            .await?;
        if let Some(id) = named.iter().find(|id| !known.contains(id)) {
            return Err(Error::invalid(format!("user {id} does not exist")));
        }
        let list = |v: &[String]| -> Result<serde_json::Value> {
            let kept: Vec<&str> = v.iter().map(|s| s.trim()).filter(|s| !s.is_empty()).collect();
            let kept = serde_json::json!(kept);
            text::check_json("a rule", &kept)?;
            Ok(kept)
        };
        let mut active = match stored {
            Some(row) => row.into(),
            None => rule::ActiveModel { created_at: Set(now), ..Default::default() },
        };
        active.name = Set(name);
        active.media_type = Set(input.media_type.clone());
        active.version_name = Set(version_name);
        active.users = Set(serde_json::to_value(&input.users).unwrap_or_default());
        active.genres = Set(list(&input.genres)?);
        active.languages = Set(list(&input.languages)?);
        active.keywords = Set(list(&input.keywords)?);
        active.profile_id = Set(input.profile_id);
        active.root_folder_id = Set(input.root_folder_id);
        active.tags = Set(serde_json::to_value(&input.tags).unwrap_or_default());
        active.auto_approve = Set(input.auto_approve);
        active.series_type = Set(input.series_type.map(|t| t.as_str().to_string()));
        active.updated_at = Set(now);
        let saved = match id {
            Some(_) => active.update(self.conn()).await?,
            None => active.insert(self.conn()).await?,
        };
        let view = rule_view(saved);
        self.core().events().publish(
            "mediaRequestRule",
            if id.is_some() { Action::Updated } else { Action::Created },
            Some(view.id),
            &view,
        );
        Ok(view)
    }

    pub async fn delete_rule(&self, id: i64) -> Result<()> {
        self.core().events().allow_change()?;
        let deleted = rule::Entity::delete_by_id(id).exec(self.conn()).await?;
        if deleted.rows_affected == 0 {
            return Err(Error::not_found(format!("rule {id}")));
        }
        self.core().events().deleted("mediaRequestRule", id);
        Ok(())
    }

    // ---- blocklist ----

    pub async fn blocklist(&self) -> Result<Vec<MediaRequestBlock>> {
        let rows =
            blocklist::Entity::find().order_by_desc(blocklist::Column::CreatedAt).all(self.conn()).await?;
        let people = self.briefs(rows.iter().filter_map(|r| r.user_id).collect()).await?;
        Ok(rows
            .into_iter()
            .map(|row| MediaRequestBlock {
                id: row.id,
                user: row.user_id.map(|id| people[&id].clone()),
                media_type: row.media_type,
                source: row.source,
                foreign_id: row.foreign_id,
                title: row.title,
                reason: row.reason,
                created_at: row.created_at,
            })
            .collect())
    }

    pub async fn block(&self, input: MediaRequestBlockInput, who: &Identity) -> Result<MediaRequestBlock> {
        self.core().events().allow_change()?;
        let kind = self.kind_of(&input.media_type)?;
        let source =
            input.source.filter(|s| !s.is_empty()).unwrap_or_else(|| default_source(kind).to_string());
        if input.title.trim().is_empty() || input.foreign_id.trim().is_empty() {
            return Err(Error::invalid("name the title and its id"));
        }
        let (source, foreign_id) = kept_id(&source, &input.foreign_id)?;
        let ids = BTreeMap::from([(source.clone(), foreign_id.clone())]);
        if self.blocked(&input.media_type, &ids).await? {
            return Err(Error::conflict(format!("{} is already on the blocklist", input.title.trim())));
        }
        let row = blocklist::ActiveModel {
            media_type: Set(input.media_type),
            source: Set(source),
            foreign_id: Set(foreign_id),
            title: Set(text::fitted(input.title.trim(), 500)),
            user_id: Set(Some(who.id())),
            reason: Set(input.reason.map(|r| text::fitted(r.trim(), 2000)).filter(|r| !r.is_empty())),
            created_at: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(self.conn())
        .await?;
        let view = self
            .blocklist()
            .await?
            .into_iter()
            .find(|b| b.id == row.id)
            .ok_or_else(|| Error::not_found("the blocklist entry"))?;
        self.core().events().publish("mediaRequestBlock", Action::Created, Some(view.id), &view);
        Ok(view)
    }

    pub async fn unblock(&self, id: i64) -> Result<()> {
        self.core().events().allow_change()?;
        let deleted = blocklist::Entity::delete_by_id(id).exec(self.conn()).await?;
        if deleted.rows_affected == 0 {
            return Err(Error::not_found(format!("blocklist entry {id}")));
        }
        self.core().events().deleted("mediaRequestBlock", id);
        Ok(())
    }
}

/// What is asked of a request besides the title.
#[derive(Debug, Clone, Default)]
pub(crate) struct RequestAsk {
    /// The provider the foreign id is of.
    pub source: String,
    pub foreign_id: String,
    pub four_k: bool,
    pub seasons: Vec<i32>,
    pub albums: Vec<String>,
    pub profile_id: Option<i64>,
    pub root_folder_id: Option<i64>,
    pub tags: Option<Vec<i64>>,
    pub auto_requested: bool,
}
