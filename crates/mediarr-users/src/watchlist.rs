//! Watchlists: titles a user keeps for later, kept here and read from their Plex watchlist,
//! and requested by themselves for users who allow it.

use mediarr_core::Action;
use mediarr_db::sea_orm::ActiveValue::Set;
use mediarr_db::sea_orm::{ActiveModelTrait, ColumnTrait, EntityTrait, QueryFilter, QueryOrder};
use mediarr_metadata::Kind;

use crate::entity::{request, user, watchlist};
use crate::error::{Error, Result};
use crate::media::{default_source, kept_id};
use crate::model::MediaRequestStatus;
use crate::model::{UserWatchlistEntry, UserWatchlistInput};
use crate::permissions as p;
use crate::requests::RequestAsk;
use crate::service::{Identity, Users};

/// What one watchlist sync did.
#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WatchlistSync {
    pub users: u32,
    pub entries: u32,
    pub requested: u32,
    pub failures: Vec<String>,
}

fn entry_view(row: watchlist::Model) -> UserWatchlistEntry {
    UserWatchlistEntry {
        id: row.id,
        user_id: row.user_id,
        media_type: row.media_type,
        source: row.source,
        foreign_id: row.foreign_id,
        title: row.title,
        created_at: row.created_at,
    }
}

impl Users {
    pub async fn watchlist(&self, user_id: i64, who: &Identity) -> Result<Vec<UserWatchlistEntry>> {
        if user_id != who.id() {
            who.require(p::WATCHLIST_VIEW, "see the watchlists of others")?;
        }
        Ok(watchlist::Entity::find()
            .filter(watchlist::Column::UserId.eq(user_id))
            .order_by_desc(watchlist::Column::CreatedAt)
            .all(self.conn())
            .await?
            .into_iter()
            .map(entry_view)
            .collect())
    }

    pub async fn add_watchlist(
        &self,
        who: &Identity,
        input: UserWatchlistInput,
    ) -> Result<UserWatchlistEntry> {
        self.core().events().allow_change()?;
        let kind = self.kind_of(&input.media_type)?;
        let source =
            input.source.filter(|s| !s.is_empty()).unwrap_or_else(|| default_source(kind).to_string());
        let title = input.title.trim();
        if title.is_empty() || input.foreign_id.trim().is_empty() {
            return Err(Error::invalid("name the title and its id"));
        }
        let (source, foreign_id) = kept_id(&source, &input.foreign_id)?;
        let existing = watchlist::Entity::find()
            .filter(watchlist::Column::UserId.eq(who.id()))
            .filter(watchlist::Column::MediaType.eq(input.media_type.clone()))
            .filter(watchlist::Column::Source.eq(source.clone()))
            .filter(watchlist::Column::ForeignId.eq(foreign_id.clone()))
            .one(self.conn())
            .await?;
        if let Some(existing) = existing {
            return Ok(entry_view(existing));
        }
        let row = watchlist::ActiveModel {
            user_id: Set(who.id()),
            media_type: Set(input.media_type),
            source: Set(source),
            foreign_id: Set(foreign_id),
            title: Set(mediarr_core::text::fitted(title, 500)),
            created_at: Set(mediarr_db::now()),
            ..Default::default()
        }
        .insert(self.conn())
        .await?;
        let view = entry_view(row);
        self.core().events().publish("userWatchlist", Action::Created, Some(view.id), &view);
        Ok(view)
    }

    pub async fn remove_watchlist(&self, who: &Identity, id: i64) -> Result<()> {
        self.core().events().allow_change()?;
        let deleted = watchlist::Entity::delete_many()
            .filter(watchlist::Column::Id.eq(id))
            .filter(watchlist::Column::UserId.eq(who.id()))
            .exec(self.conn())
            .await?;
        if deleted.rows_affected == 0 {
            return Err(Error::not_found(format!("watchlist entry {id}")));
        }
        // The owner is named, as in the entry itself: the event is theirs alone to hear.
        let gone = serde_json::json!({ "id": id, "userId": who.id() });
        self.core().events().publish("userWatchlist", Action::Deleted, Some(id), &gone);
        Ok(())
    }

    /// Reads the Plex watchlist of every user who signed in with Plex, keeps it, and
    /// requests what is on it for those who allow it and may.
    pub async fn sync_watchlists(&self) -> Result<WatchlistSync> {
        let mut result = WatchlistSync::default();
        let users = user::Entity::find()
            .filter(user::Column::PlexToken.is_not_null())
            .filter(user::Column::Disabled.eq(false))
            .all(self.conn())
            .await?;
        if users.is_empty() {
            return Ok(result);
        }
        let plex_tv = self.servers()?.plex_tv()?;
        for row in users {
            let token = match self.plex_token(&row).await {
                Ok(Some(token)) => token,
                Ok(None) => continue,
                Err(error) => {
                    result.failures.push(format!("{}: {error}", Self::display_name(&row)));
                    continue;
                }
            };
            result.users += 1;
            let entries = match plex_tv.watchlist(&token).await {
                Ok(entries) => entries,
                Err(error) => {
                    result.failures.push(format!("{}: {error}", Self::display_name(&row)));
                    continue;
                }
            };
            let preferences = Self::preferences_of(&row);
            let identity = Identity { user: row.clone(), via: "watchlist", session: None };
            for entry in entries {
                let kind = if entry.kind == "movie" { Kind::Movie } else { Kind::Series };
                let Some(media_type) = self.media_type_of(kind) else { continue };
                let (source, id) = match (&entry.tmdb_id, &entry.tvdb_id) {
                    (Some(tmdb), _) => ("tmdb", tmdb.clone()),
                    (None, Some(tvdb)) => ("tvdb", tvdb.clone()),
                    _ => continue,
                };
                result.entries += 1;
                let stored = watchlist::Entity::find()
                    .filter(watchlist::Column::UserId.eq(row.id))
                    .filter(watchlist::Column::MediaType.eq(media_type.clone()))
                    .filter(watchlist::Column::Source.eq(source))
                    .filter(watchlist::Column::ForeignId.eq(id.clone()))
                    .one(self.conn())
                    .await?;
                let listed = match stored {
                    Some(listed) => listed,
                    None => {
                        watchlist::ActiveModel {
                            user_id: Set(row.id),
                            media_type: Set(media_type.clone()),
                            source: Set(source.into()),
                            foreign_id: Set(id.clone()),
                            title: Set(entry.title.chars().take(500).collect()),
                            created_at: Set(mediarr_db::now()),
                            ..Default::default()
                        }
                        .insert(self.conn())
                        .await?
                    }
                };
                let (wants, may) = match kind {
                    Kind::Movie => (
                        preferences.watchlist_sync_movies,
                        identity.has_any(&[p::AUTO_REQUEST, p::AUTO_REQUEST_MOVIE]),
                    ),
                    _ => (
                        preferences.watchlist_sync_series,
                        identity.has_any(&[p::AUTO_REQUEST, p::AUTO_REQUEST_TV]),
                    ),
                };
                // The same switches as for a request made by hand.
                let open = self.request_settings().of(&media_type).enabled
                    && Self::may_request(&identity, kind, false).is_ok();
                if !wants || !may || !open {
                    continue;
                }
                // A watchlist asks for a title once: not again after it was declined or
                // failed, nor after the request was removed, by hand or as an old one.
                if listed.requested_at.is_some() {
                    continue;
                }
                if self.asked_before(row.id, &media_type, source, &id).await? {
                    self.note_requested(listed).await?;
                    continue;
                }
                let summary = match self.summary(&media_type, source, &id).await {
                    Ok((summary, _)) => summary,
                    Err(error) => {
                        result.failures.push(format!("{}: {error}", entry.title));
                        continue;
                    }
                };
                let ask = RequestAsk {
                    source: source.into(),
                    foreign_id: id.clone(),
                    auto_requested: true,
                    ..RequestAsk::default()
                };
                match self.make_request(&media_type, summary, ask, &row, &identity).await {
                    Ok(_) => {
                        result.requested += 1;
                        self.note_requested(listed).await?;
                    }
                    // Already requested, available, blocklisted or over the quota: the next
                    // sync asks again, nothing to tell.
                    Err(Error::Conflict(_) | Error::Forbidden(_) | Error::QuotaExceeded(_)) => {}
                    Err(error) => result.failures.push(format!("{}: {error}", entry.title)),
                }
            }
        }
        if result.users > 0 {
            self.core().events().publish("userWatchlist", Action::Sync, None, &result);
        }
        Ok(result)
    }

    /// Whether a title was already requested for this user by itself, or a request of theirs
    /// for it was declined.
    async fn asked_before(&self, user_id: i64, media_type: &str, source: &str, id: &str) -> Result<bool> {
        let rows = request::Entity::find()
            .filter(request::Column::RequestedBy.eq(user_id))
            .filter(request::Column::MediaType.eq(media_type))
            .filter(request::Column::Is4k.eq(false))
            .all(self.conn())
            .await?;
        Ok(rows.into_iter().any(|row| {
            (row.auto_requested || row.status == MediaRequestStatus::Declined.as_str())
                && ((row.source == source && row.foreign_id == id)
                    || row.ids.get(source).and_then(serde_json::Value::as_str) == Some(id))
        }))
    }

    async fn note_requested(&self, listed: watchlist::Model) -> Result<()> {
        let mut active: watchlist::ActiveModel = listed.into();
        active.requested_at = Set(Some(mediarr_db::now()));
        active.update(self.conn()).await?;
        Ok(())
    }
}
